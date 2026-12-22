//! Google sign-in (OAuth 2.0 for desktop apps, with PKCE).
//!
//! How it works:
//! 1. Tanner makes a free "Desktop app" OAuth client in Google Cloud and
//!    pastes its client ID and secret into Settings. Both go to Windows
//!    Credential Manager.
//! 2. "Connect" opens Google's sign-in page in the browser. Google sends
//!    the browser back to a one-time local address (127.0.0.1) that MyLife
//!    listens on for a few minutes.
//! 3. MyLife trades the one-time code for a refresh token and keeps it in
//!    Credential Manager. Short-lived access tokens stay in memory only.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{http, secrets, util};

pub const SCOPE_CALENDAR: &str = "https://www.googleapis.com/auth/calendar.events";
pub const SCOPE_GMAIL: &str = "https://www.googleapis.com/auth/gmail.modify";

const KEY_CLIENT_ID: &str = "google.client_id";
const KEY_CLIENT_SECRET: &str = "google.client_secret";
const KEY_REFRESH: &str = "google.refresh_token";
const KEY_SCOPES: &str = "google.scopes";

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";

/// How long the local sign-in address waits for the browser.
const CONNECT_WAIT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", content = "message", rename_all = "snake_case")]
pub enum ConnectState {
    Idle,
    Waiting,
    Done,
    Failed(String),
}

static CONNECT: Mutex<ConnectState> = Mutex::new(ConnectState::Idle);
/// Access token and when it expires. Memory only.
static ACCESS: Mutex<Option<(String, Instant)>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
pub struct GoogleStatus {
    pub has_client: bool,
    pub connected: bool,
    pub calendar: bool,
    pub gmail: bool,
    pub connect: ConnectState,
}

pub fn status() -> GoogleStatus {
    let scopes = secrets::get(KEY_SCOPES).ok().flatten().unwrap_or_default();
    GoogleStatus {
        has_client: secrets::get(KEY_CLIENT_ID).ok().flatten().is_some(),
        connected: secrets::get(KEY_REFRESH).ok().flatten().is_some(),
        calendar: scopes.contains(SCOPE_CALENDAR),
        gmail: scopes.contains(SCOPE_GMAIL),
        connect: CONNECT.lock().unwrap().clone(),
    }
}

pub fn save_client(client_id: &str, client_secret: &str) -> Result<(), String> {
    let (id, secret) = (client_id.trim(), client_secret.trim());
    if !id.ends_with(".apps.googleusercontent.com") {
        return Err("That doesn't look like a Google client ID. It ends with .apps.googleusercontent.com.".into());
    }
    if secret.is_empty() {
        return Err("Paste the client secret too.".into());
    }
    secrets::set(KEY_CLIENT_ID, id)?;
    secrets::set(KEY_CLIENT_SECRET, secret)
}

fn client() -> Result<(String, String), String> {
    let id = secrets::get(KEY_CLIENT_ID)?.ok_or("Add your Google client ID in Settings first.")?;
    let secret = secrets::get(KEY_CLIENT_SECRET)?.ok_or("Add your Google client secret in Settings first.")?;
    Ok((id, secret))
}

/// The sign-in page address. Pure, so it can be tested.
pub fn auth_url(client_id: &str, redirect: &str, scopes: &[&str], challenge: &str, state: &str) -> String {
    format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        util::url_encode(client_id),
        util::url_encode(redirect),
        util::url_encode(&scopes.join(" ")),
        challenge,
        state
    )
}

/// Starts sign-in in the background. The UI polls `status()` to see how it went.
/// Asks for every scope MyLife already has plus the new ones.
pub fn begin_connect(extra_scopes: &[&str]) -> Result<(), String> {
    let (client_id, client_secret) = client()?;
    {
        let mut c = CONNECT.lock().unwrap();
        if *c == ConnectState::Waiting {
            return Err("Sign-in is already open in your browser.".into());
        }
        *c = ConnectState::Waiting;
    }
    let mut scopes: Vec<String> = secrets::get(KEY_SCOPES)?
        .unwrap_or_default()
        .split(' ')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    for s in extra_scopes {
        if !scopes.iter().any(|x| x == s) {
            scopes.push(s.to_string());
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| {
        *CONNECT.lock().unwrap() = ConnectState::Idle;
        e.to_string()
    })?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = util::base64url(&util::random_bytes(48));
    let state = util::base64url(&util::random_bytes(16));
    let scope_refs: Vec<&str> = scopes.iter().map(String::as_str).collect();
    let url = auth_url(&client_id, &redirect, &scope_refs, &util::sha256_b64url(verifier.as_bytes()), &state);
    std::thread::spawn(move || {
        let result = wait_for_code(&listener, &state).and_then(|code| {
            exchange_code(&client_id, &client_secret, &code, &verifier, &redirect)?;
            secrets::set(KEY_SCOPES, &scopes.join(" "))
        });
        *CONNECT.lock().unwrap() = match result {
            Ok(()) => ConnectState::Done,
            Err(e) => ConnectState::Failed(e),
        };
    });
    util::open_in_browser(&url)
}

/// Waits for the browser to come back to the local address with `?code=`.
fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + CONNECT_WAIT;
    loop {
        if Instant::now() > deadline {
            return Err("Sign-in timed out. Try Connect again.".into());
        }
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = stream.set_nonblocking(false);
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).map_err(|e| e.to_string())?;
        // "GET /?code=...&state=... HTTP/1.1"
        let query = line.split_whitespace().nth(1).and_then(|p| p.split_once('?')).map(|(_, q)| q).unwrap_or("");
        let code = util::query_param(query, "code");
        let ok = code.is_some() && util::query_param(query, "state").as_deref() == Some(state);
        let body = if ok {
            "<h2>MyLife is connected to Google.</h2><p>You can close this tab.</p>"
        } else {
            "<h2>Sign-in did not finish.</h2><p>Go back to MyLife and try again.</p>"
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        // Browsers also ask for /favicon.ico. Ignore anything without a code.
        if query.is_empty() {
            continue;
        }
        return match (ok, code) {
            (true, Some(c)) => Ok(c),
            _ if util::query_param(query, "error").is_some() => Err("Google sign-in was cancelled.".into()),
            _ => Err("Sign-in reply did not match. Try again.".into()),
        };
    }
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

fn exchange_code(id: &str, secret: &str, code: &str, verifier: &str, redirect: &str) -> Result<(), String> {
    let reply: TokenReply = http::client()
        .post(TOKEN_URL)
        .form(&[
            ("client_id", id),
            ("client_secret", secret),
            ("code", code),
            ("code_verifier", verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect),
        ])
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| http::short_error("Google", &e))?;
    let refresh = reply.refresh_token.ok_or("Google did not send a long-term login. Try Connect again.")?;
    secrets::set(KEY_REFRESH, &refresh)?;
    cache(reply.access_token, reply.expires_in);
    Ok(())
}

fn cache(token: String, expires_in: u64) {
    // Refresh a minute early.
    let until = Instant::now() + Duration::from_secs(expires_in.saturating_sub(60));
    *ACCESS.lock().unwrap() = Some((token, until));
}

/// A current access token, refreshed when needed.
pub fn access_token() -> Result<String, String> {
    if let Some((t, until)) = ACCESS.lock().unwrap().as_ref() {
        if Instant::now() < *until {
            return Ok(t.clone());
        }
    }
    let (id, secret) = client()?;
    let refresh = secrets::get(KEY_REFRESH)?.ok_or("Google is not connected.")?;
    let resp = http::client()
        .post(TOKEN_URL)
        .form(&[("client_id", id.as_str()), ("client_secret", &secret), ("refresh_token", &refresh), ("grant_type", "refresh_token")])
        .send()
        .map_err(|e| http::short_error("Google", &e))?;
    if resp.status().as_u16() == 400 || resp.status().as_u16() == 401 {
        // The login was revoked or expired. Spec risk: show a clear reconnect prompt.
        return Err("Google login expired. Click Connect in Settings.".into());
    }
    let reply: TokenReply = resp.error_for_status().and_then(|r| r.json()).map_err(|e| http::short_error("Google", &e))?;
    let token = reply.access_token.clone();
    cache(reply.access_token, reply.expires_in);
    Ok(token)
}

pub fn has_scope(scope: &str) -> bool {
    secrets::get(KEY_SCOPES).ok().flatten().is_some_and(|s| s.contains(scope))
        && secrets::get(KEY_REFRESH).ok().flatten().is_some()
}

/// Signs out: tells Google to drop the login, then forgets it here.
pub fn disconnect() -> Result<(), String> {
    if let Some(t) = secrets::get(KEY_REFRESH)? {
        // Best effort. Forget it locally even if Google can't be reached.
        let _ = http::client().post(REVOKE_URL).form(&[("token", t.as_str())]).send();
    }
    *ACCESS.lock().unwrap() = None;
    *CONNECT.lock().unwrap() = ConnectState::Idle;
    secrets::delete(KEY_REFRESH)?;
    secrets::delete(KEY_SCOPES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_url_has_pkce_and_offline() {
        let u = auth_url("abc.apps.googleusercontent.com", "http://127.0.0.1:5000", &[SCOPE_CALENDAR], "CH", "ST");
        assert!(u.starts_with(AUTH_URL));
        assert!(u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5000"));
        assert!(u.contains("code_challenge=CH&code_challenge_method=S256"));
        assert!(u.contains("access_type=offline"));
        assert!(u.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.events"));
    }
}

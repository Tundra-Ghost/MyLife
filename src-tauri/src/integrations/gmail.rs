//! Gmail through the official API (needs the Gmail permission in Settings).
//!
//! Reads headers and Gmail's short preview only, never full bodies. Changes
//! it makes: archive (remove from Inbox) and the "Read later" label. It
//! never sends or deletes mail. Unsubscribe uses the sender's own link.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::Utc;
use serde::Serialize;
use serde_json::{json, Value};

use super::{google, http, with_conn};
use crate::db::{settings, DbError};
use crate::modules::email::{self, Mail};
use crate::AppState;

const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const LATER_LABEL: &str = "Read later";
const K_PICKUP_AT: &str = "email.pickup_at";
const K_ERR: &str = "email.error";
/// Smart pickup looks back this far, and runs at most this often.
const PICKUP_QUERY: &str = "newer_than:14d -in:sent (bill OR statement OR invoice OR receipt OR order OR shipped OR delivered OR \"payment due\" OR reservation OR itinerary OR confirmation)";
const PICKUP_MINUTES: i64 = 30;

/// An unsubscribe link: (url, is mailto, one-click allowed).
type Unsub = (String, bool, bool);

/// Unsubscribe links from the last sender scan, by sender address.
static UNSUB: Mutex<Option<HashMap<String, Unsub>>> = Mutex::new(None);

pub fn connected() -> bool {
    google::has_scope(google::SCOPE_GMAIL)
}

fn get(url: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    let token = google::access_token()?;
    http::client()
        .get(url)
        .bearer_auth(token)
        .query(query)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| http::short_error("Gmail", &e))?
        .json()
        .map_err(|_| "Gmail sent something odd.".to_string())
}

fn post(url: &str, body: &Value) -> Result<Value, String> {
    let token = google::access_token()?;
    let r = http::client().post(url).bearer_auth(token).json(body).send().and_then(|r| r.error_for_status()).map_err(|e| http::short_error("Gmail", &e))?;
    Ok(r.json().unwrap_or(Value::Null))
}

fn header(m: &Value, name: &str) -> Option<String> {
    m["payload"]["headers"].as_array()?.iter().find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))).and_then(|h| h["value"].as_str()).map(String::from)
}

pub fn parse_mail(m: &Value) -> Mail {
    let unsub = header(m, "List-Unsubscribe").and_then(|h| email::unsubscribe_link(&h));
    Mail {
        id: m["id"].as_str().unwrap_or_default().into(),
        thread_id: m["threadId"].as_str().unwrap_or_default().into(),
        from: header(m, "From").unwrap_or_default(),
        subject: header(m, "Subject").unwrap_or_else(|| "(no subject)".into()),
        snippet: m["snippet"].as_str().unwrap_or_default().replace("&#39;", "'").replace("&amp;", "&").replace("&quot;", "\""),
        date: header(m, "Date").unwrap_or_default(),
        unread: m["labelIds"].as_array().is_some_and(|l| l.iter().any(|x| x == "UNREAD")),
        one_click: unsub.as_ref().is_some_and(|(_, mailto)| !mailto) && header(m, "List-Unsubscribe-Post").is_some_and(|h| h.contains("One-Click")),
        unsubscribe: unsub.map(|(l, _)| l),
    }
}

fn list(q: &str, max: usize) -> Result<Vec<Mail>, String> {
    let max_s = max.min(100).to_string();
    let ids = get(&format!("{API}/messages"), &[("q", q), ("maxResults", &max_s)])?;
    let mut out = Vec::new();
    for m in ids["messages"].as_array().cloned().unwrap_or_default() {
        let Some(id) = m["id"].as_str() else { continue };
        let full = get(
            &format!("{API}/messages/{id}"),
            &[("format", "metadata"), ("metadataHeaders", "From"), ("metadataHeaders", "Subject"), ("metadataHeaders", "Date"), ("metadataHeaders", "List-Unsubscribe"), ("metadataHeaders", "List-Unsubscribe-Post")],
        )?;
        out.push(parse_mail(&full));
    }
    Ok(out)
}

/// Inbox, newest first, for three-pile triage.
pub fn inbox(max: usize) -> Result<Vec<Mail>, String> {
    list("in:inbox", max)
}

fn modify(id: &str, add: &[&str], remove: &[&str]) -> Result<(), String> {
    post(&format!("{API}/messages/{id}/modify"), &json!({ "addLabelIds": add, "removeLabelIds": remove })).map(|_| ())
}

fn later_label_id() -> Result<String, String> {
    let labels = get(&format!("{API}/labels"), &[])?;
    if let Some(id) = labels["labels"].as_array().and_then(|a| a.iter().find(|l| l["name"] == LATER_LABEL)).and_then(|l| l["id"].as_str()) {
        return Ok(id.to_string());
    }
    let made = post(&format!("{API}/labels"), &json!({ "name": LATER_LABEL, "labelListVisibility": "labelShow", "messageListVisibility": "show" }))?;
    made["id"].as_str().map(String::from).ok_or_else(|| "Could not make the Read later label.".into())
}

/// Archive: out of the Inbox, still in All Mail.
pub fn archive(id: &str) -> Result<(), String> {
    modify(id, &[], &["INBOX"])
}

/// Read later: label it and take it out of the Inbox.
pub fn read_later(id: &str) -> Result<(), String> {
    modify(id, &[&later_label_id()?], &["INBOX"])
}

#[derive(Debug, Serialize)]
pub struct Sender {
    pub name: String,
    pub address: String,
    pub count: usize,
    pub can_unsubscribe: bool,
}

/// Newsletters and lists from the last 60 days, most mail first.
pub fn senders() -> Result<Vec<Sender>, String> {
    let mails = list("newer_than:60d unsubscribe -in:sent", 100)?;
    let mut by: HashMap<String, (String, usize, Option<Unsub>)> = HashMap::new();
    for m in mails {
        let (name, addr) = email::split_from(&m.from);
        let e = by.entry(addr).or_insert((name, 0, None));
        e.1 += 1;
        if e.2.is_none() {
            if let Some(link) = &m.unsubscribe {
                e.2 = Some((link.clone(), link.starts_with("mailto:"), m.one_click));
            }
        }
    }
    let mut map = HashMap::new();
    let mut out: Vec<Sender> = by
        .into_iter()
        .map(|(addr, (name, count, link))| {
            let can = link.is_some();
            if let Some(l) = link {
                map.insert(addr.clone(), l);
            }
            Sender { name, address: addr, count, can_unsubscribe: can }
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
    *UNSUB.lock().unwrap() = Some(map);
    Ok(out)
}

/// Unsubscribes from one sender with their own link. One-click links are
/// done here; other web links and mailto open for you to finish.
/// Returns what happened, in plain words.
pub fn unsubscribe(address: &str) -> Result<String, String> {
    let link = UNSUB.lock().unwrap().as_ref().and_then(|m| m.get(address).cloned()).ok_or("Scan senders again first.")?;
    let (url, mailto, one_click) = link;
    if one_click {
        http::client()
            .post(&url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body("List-Unsubscribe=One-Click")
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| http::short_error("That sender", &e))?;
        return Ok("Unsubscribed.".into());
    }
    super::util::open_in_browser(&url)?;
    Ok(if mailto { "Your mail app opened with the unsubscribe email. Send it to finish." } else { "The sender's unsubscribe page opened in your browser." }.into())
}

/// Archives everything from one sender in the Inbox.
pub fn archive_all_from(address: &str) -> Result<usize, String> {
    if address.contains(' ') || !address.contains('@') {
        return Err("That doesn't look like an email address.".into());
    }
    let ids = get(&format!("{API}/messages"), &[("q", &format!("in:inbox from:{address}")), ("maxResults", "500")])?;
    let list: Vec<String> = ids["messages"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()).unwrap_or_default();
    if !list.is_empty() {
        post(&format!("{API}/messages/batchModify"), &json!({ "ids": list, "removeLabelIds": ["INBOX"] }))?;
    }
    Ok(list.len())
}

/// Messages in a thread, for "waiting on a reply".
pub fn thread_count(thread_id: &str) -> Result<i64, String> {
    let t = get(&format!("{API}/threads/{thread_id}"), &[("format", "minimal")])?;
    Ok(t["messages"].as_array().map(|a| a.len() as i64).unwrap_or(0))
}

/// Agent sync: smart pickup every 30 minutes, then waiting threads.
pub fn sync(state: &AppState) -> Result<usize, String> {
    if !connected() {
        return Ok(0);
    }
    let now = Utc::now();
    let due = with_conn(state, |c| {
        let last = settings::get(c, K_PICKUP_AT)?.and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok());
        Ok(last.is_none_or(|l| now - l.with_timezone(&Utc) >= chrono::Duration::minutes(PICKUP_MINUTES)))
    })?;
    if !due {
        return Ok(0);
    }
    let result = (|| {
        let mails = list(PICKUP_QUERY, 30)?;
        let waits = with_conn(state, email::waiting)?;
        let mut counts = Vec::new();
        for w in waits {
            counts.push((w.thread_id.clone(), thread_count(&w.thread_id)?));
        }
        with_conn(state, |c| {
            let mut n = 0;
            for m in &mails {
                if let Some(kind) = email::save_find(c, m, now)? {
                    n += 1;
                    crate::rules::runner::run_inbox(c, kind, &m.subject, now)?;
                }
            }
            n += email::check_waiting(c, &counts, now)?;
            settings::set(c, K_PICKUP_AT, &crate::db::ids::to_iso(now))?;
            settings::set(c, K_ERR, "")?;
            Ok::<usize, DbError>(n)
        })
    })();
    if let Err(e) = &result {
        let _ = with_conn(state, |c| settings::set(c, K_ERR, e));
    }
    result
}

pub fn last_error(conn: &rusqlite::Connection) -> Result<Option<String>, DbError> {
    Ok(settings::get(conn, K_ERR)?.filter(|e| !e.is_empty()))
}

/// Forces the next sync to run pickup now.
pub fn reset_pickup(conn: &rusqlite::Connection) -> Result<(), DbError> {
    settings::set(conn, K_PICKUP_AT, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metadata() {
        let m = json!({"id": "a1", "threadId": "t1", "snippet": "Amount due &#39;now&#39;", "labelIds": ["INBOX", "UNREAD"], "payload": {"headers": [
            {"name": "From", "value": "Chugach <b@chugach.com>"}, {"name": "Subject", "value": "Your bill"},
            {"name": "List-Unsubscribe", "value": "<https://x.com/u>"}, {"name": "List-Unsubscribe-Post", "value": "List-Unsubscribe=One-Click"}
        ]}});
        let p = parse_mail(&m);
        assert_eq!(p.subject, "Your bill");
        assert!(p.unread && p.one_click);
        assert_eq!(p.snippet, "Amount due 'now'");
        assert_eq!(p.unsubscribe.as_deref(), Some("https://x.com/u"));
    }
}

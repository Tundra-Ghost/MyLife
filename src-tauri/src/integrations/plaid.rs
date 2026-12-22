//! Plaid bank feeds (spec: Plaid free Trial, up to 10 connections).
//!
//! How it works, with no server of our own:
//! 1. You paste your own Plaid client ID and secret once. They go to
//!    Windows Credential Manager, never the database.
//! 2. "Connect a bank" asks Plaid for a Hosted Link page and opens it in
//!    your browser. You sign in to your bank there, on Plaid's site.
//! 3. MyLife checks Plaid every few seconds (`/link/token/get`) until you
//!    finish, then trades the one-time token for an access token, which
//!    also goes to Credential Manager.
//! 4. Every sync reads balances (`/accounts/get`) and new transactions
//!    (`/transactions/sync`). A broken link marks its accounts "Reconnect"
//!    and never hides how old the balance is.
//!
//! Money: Plaid sends dollars as JSON numbers, and positive means money
//! out. We turn the number's text into cents (no float math) and flip it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{http, secrets, util, with_conn};
use crate::db::{ids, settings, DbError};
use crate::modules::money::accounts::{self, AccountInput};
use crate::modules::money::csv::parse_amount;
use crate::modules::money::txns;
use crate::AppState;

const KEY_CLIENT_ID: &str = "plaid.client_id";
const KEY_SECRET: &str = "plaid.secret";
const KEY_ENV: &str = "plaid.env";
const KEY_ITEMS: &str = "plaid.items";
const KEY_LAST_SYNC: &str = "plaid.last_sync_at";
const KEY_LAST_ERROR: &str = "plaid.last_error";
/// How long we wait for you to finish in the browser.
const LINK_WAIT: Duration = Duration::from_secs(30 * 60);
const POLL_EVERY: Duration = Duration::from_secs(3);

fn access_key(item_id: &str) -> String {
    format!("plaid.access.{item_id}")
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Env {
    Sandbox,
    Production,
}

impl Env {
    fn base(self) -> &'static str {
        match self {
            Env::Sandbox => "https://sandbox.plaid.com",
            Env::Production => "https://production.plaid.com",
        }
    }
}

/// A connected bank. Saved in settings: no secrets here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub item_id: String,
    pub institution: String,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LinkState {
    Idle,
    Waiting,
    Done { institution: String },
    Failed { message: String },
}

static LINK: Mutex<LinkState> = Mutex::new(LinkState::Idle);

fn set_link(s: LinkState) {
    if let Ok(mut l) = LINK.lock() {
        *l = s;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub configured: bool,
    pub env: Option<Env>,
    pub items: Vec<Item>,
    pub link: LinkState,
    pub last_sync_at: Option<String>,
    pub last_error: Option<String>,
}

fn env(conn: &Connection) -> Result<Option<Env>, DbError> {
    Ok(match settings::get(conn, KEY_ENV)?.as_deref() {
        Some("production") => Some(Env::Production),
        Some("sandbox") => Some(Env::Sandbox),
        _ => None,
    })
}

pub fn items(conn: &Connection) -> Result<Vec<Item>, DbError> {
    Ok(settings::get(conn, KEY_ITEMS)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

fn save_items(conn: &Connection, items: &[Item]) -> Result<(), DbError> {
    settings::set(conn, KEY_ITEMS, &serde_json::to_string(items).unwrap())
}

pub fn status(conn: &Connection) -> Result<Status, DbError> {
    let configured = secrets::get(KEY_CLIENT_ID).ok().flatten().is_some() && secrets::get(KEY_SECRET).ok().flatten().is_some();
    Ok(Status {
        configured,
        env: env(conn)?,
        items: items(conn)?,
        link: LINK.lock().map(|l| l.clone()).unwrap_or(LinkState::Idle),
        last_sync_at: settings::get(conn, KEY_LAST_SYNC)?,
        last_error: settings::get(conn, KEY_LAST_ERROR)?.filter(|s| !s.is_empty()),
    })
}

pub fn save_keys(conn: &Connection, client_id: &str, secret: &str, env: Env) -> Result<(), String> {
    let (id, sec) = (client_id.trim(), secret.trim());
    if id.len() < 10 || sec.len() < 10 || !id.chars().all(|c| c.is_ascii_alphanumeric()) || !sec.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Those don't look like Plaid keys. Copy them from the Plaid dashboard, Developers, Keys.".into());
    }
    secrets::set(KEY_CLIENT_ID, id)?;
    secrets::set(KEY_SECRET, sec)?;
    settings::set(conn, KEY_ENV, if env == Env::Production { "production" } else { "sandbox" }).map_err(|e| e.to_string())
}

struct Api {
    base: &'static str,
    client_id: String,
    secret: zeroize::Zeroizing<String>,
    http: reqwest::blocking::Client,
}

impl Api {
    fn new(env: Env) -> Result<Self, String> {
        let client_id = secrets::get(KEY_CLIENT_ID)?.ok_or("Add your Plaid keys first.")?;
        let secret = zeroize::Zeroizing::new(secrets::get(KEY_SECRET)?.ok_or("Add your Plaid keys first.")?);
        Ok(Api { base: env.base(), client_id, secret, http: http::client() })
    }

    /// POSTs to Plaid with our keys added. Errors carry Plaid's error code only.
    fn post(&self, path: &str, mut body: Value) -> Result<Value, PlaidError> {
        body["client_id"] = json!(self.client_id);
        body["secret"] = json!(self.secret.as_str());
        let resp = self.http.post(format!("{}{}", self.base, path)).json(&body).send().map_err(|e| PlaidError::Other(http::short_error("Plaid", &e)))?;
        let ok = resp.status().is_success();
        let v: Value = resp.json().map_err(|_| PlaidError::Other("Plaid sent a reply MyLife can't read.".into()))?;
        if ok {
            Ok(v)
        } else {
            let code = v["error_code"].as_str().unwrap_or("UNKNOWN").to_string();
            Err(PlaidError::Api(code))
        }
    }
}

#[derive(Debug)]
enum PlaidError {
    Api(String),
    Other(String),
}

impl PlaidError {
    fn text(&self) -> String {
        match self {
            PlaidError::Api(c) if c == "ITEM_LOGIN_REQUIRED" => "A bank needs you to sign in again. Press Reconnect.".into(),
            PlaidError::Api(c) if c == "INVALID_API_KEYS" => "Plaid says the keys are wrong. Check them in Settings.".into(),
            PlaidError::Api(c) => format!("Plaid error: {c}."),
            PlaidError::Other(s) => s.clone(),
        }
    }
}

/// Starts "Connect a bank" (or "Reconnect" for `update_item`). Opens the
/// browser, then waits in the background for you to finish.
pub fn begin_link(app: tauri::AppHandle, update_item: Option<String>) -> Result<(), String> {
    use tauri::Manager;
    let env = with_conn(&app.state::<AppState>(), env)?.ok_or("Add your Plaid keys first.")?;
    let api = Api::new(env)?;
    let mut body = json!({
        "client_name": "MyLife",
        "language": "en",
        "country_codes": ["US"],
        "user": { "client_user_id": "mylife-local-user" },
        "hosted_link": { "url_lifetime_seconds": LINK_WAIT.as_secs() },
    });
    match &update_item {
        Some(item) => {
            let token = secrets::get(&access_key(item))?.ok_or("That bank isn't connected anymore.")?;
            body["access_token"] = json!(token);
        }
        None => body["products"] = json!(["transactions"]),
    }
    let v = api.post("/link/token/create", body).map_err(|e| e.text())?;
    let url = v["hosted_link_url"].as_str().ok_or("Plaid didn't send a link page.")?.to_string();
    let link_token = zeroize::Zeroizing::new(v["link_token"].as_str().unwrap_or_default().to_string());
    util::open_in_browser(&url)?;
    set_link(LinkState::Waiting);
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let result = wait_for_link(&api, &link_token, &state, update_item.as_deref());
        set_link(match result {
            Ok(institution) => LinkState::Done { institution },
            Err(message) => LinkState::Failed { message },
        });
        let _ = sync(&state);
        use tauri::Emitter;
        let _ = app.emit(crate::agent::CHANGED_EVENT, ());
    });
    Ok(())
}

/// What a finished Link session gave us.
#[derive(Debug, PartialEq)]
pub enum LinkResult {
    Pending,
    Added { public_token: String, institution: String },
    /// Update mode finishes without a new token.
    Finished,
    Exited,
}

/// Reads `/link/token/get`: link_sessions[].finished_at and results.item_add_results[].
pub fn read_link_result(v: &Value) -> LinkResult {
    let Some(sessions) = v["link_sessions"].as_array() else { return LinkResult::Pending };
    for s in sessions {
        if let Some(add) = s["results"]["item_add_results"].as_array().and_then(|a| a.first()) {
            if let Some(pt) = add["public_token"].as_str() {
                let inst = add["institution"]["name"].as_str().unwrap_or("Your bank").to_string();
                return LinkResult::Added { public_token: pt.to_string(), institution: inst };
            }
        }
    }
    let finished: Vec<&Value> = sessions.iter().filter(|s| !s["finished_at"].is_null()).collect();
    if finished.is_empty() {
        return LinkResult::Pending;
    }
    if finished.iter().any(|s| s["exit"].is_object() || s["on_exit"].is_object()) {
        LinkResult::Exited
    } else {
        LinkResult::Finished
    }
}

fn wait_for_link(api: &Api, link_token: &str, state: &AppState, update_item: Option<&str>) -> Result<String, String> {
    let start = Instant::now();
    while start.elapsed() < LINK_WAIT {
        std::thread::sleep(POLL_EVERY);
        let v = match api.post("/link/token/get", json!({ "link_token": link_token })) {
            Ok(v) => v,
            Err(PlaidError::Other(_)) => continue, // network blip: keep waiting
            Err(e) => return Err(e.text()),
        };
        match read_link_result(&v) {
            LinkResult::Pending => continue,
            LinkResult::Exited => return Err("Connect was closed before it finished.".into()),
            LinkResult::Finished => {
                // Reconnect done: clear the flag on that bank's accounts.
                if let Some(item) = update_item {
                    with_conn(state, |c| {
                        c.execute("UPDATE accounts SET needs_reconnect = 0 WHERE plaid_item_id = ?1", params![item])?;
                        Ok(())
                    })?;
                }
                return Ok("Your bank".into());
            }
            LinkResult::Added { public_token, institution } => {
                let ex = api.post("/item/public_token/exchange", json!({ "public_token": public_token })).map_err(|e| e.text())?;
                let item_id = ex["item_id"].as_str().ok_or("Plaid didn't send an item.")?.to_string();
                let access = zeroize::Zeroizing::new(ex["access_token"].as_str().ok_or("Plaid didn't send a token.")?.to_string());
                secrets::set(&access_key(&item_id), &access)?;
                with_conn(state, |c| {
                    let mut all = items(c)?;
                    if !all.iter().any(|i| i.item_id == item_id) {
                        all.push(Item { item_id: item_id.clone(), institution: institution.clone(), cursor: None });
                    }
                    save_items(c, &all)?;
                    crate::modules::timeline::log(c, None, "bank_connected", None)
                })?;
                return Ok(institution);
            }
        }
    }
    Err("Connect timed out. Try again.".into())
}

/// Plaid account type and subtype to our kind.
pub fn kind_of(kind: &str, subtype: &str) -> &'static str {
    match (kind, subtype) {
        ("credit", _) => "credit_card",
        ("loan", "mortgage" | "home equity") => "mortgage",
        ("loan", _) => "loan",
        ("depository", "savings" | "money market" | "cd" | "hsa") => "savings",
        _ => "checking",
    }
}

/// A JSON dollar number to cents, through its text, so 19.99 stays 1999.
pub fn cents(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => parse_amount(&n.to_string()).or_else(|| n.as_f64().map(|f| (f * 100.0).round() as i64)),
        _ => None,
    }
}

/// "FOOD_AND_DRINK" to "Food and drink".
pub fn pretty_category(s: &str) -> String {
    let lower = s.replace('_', " ").to_lowercase();
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Links Plaid accounts to ours. A manual account with the same last 4 and
/// kind is switched to Plaid (history kept). Anything else is added.
fn upsert_accounts(c: &Connection, item_id: &str, accts: &[Value]) -> Result<(), DbError> {
    for a in accts {
        let Some(pid) = a["account_id"].as_str() else { continue };
        let kind = kind_of(a["type"].as_str().unwrap_or(""), a["subtype"].as_str().unwrap_or(""));
        let mask = a["mask"].as_str().map(|s| s.to_string());
        let name = a["name"].as_str().unwrap_or("Bank account").to_string();
        let current = cents(&a["balances"]["current"]);
        let limit = cents(&a["balances"]["limit"]);
        let existing: Option<String> = c.query_row("SELECT id FROM accounts WHERE plaid_account_id = ?1 AND archived_at IS NULL", params![pid], |r| r.get(0)).optional()?;
        let existing = match existing {
            Some(id) => Some(id),
            None => match &mask {
                Some(m) => c
                    .query_row(
                        "SELECT id FROM accounts WHERE plaid_account_id IS NULL AND last4 = ?1 AND kind = ?2 AND archived_at IS NULL",
                        params![m, kind],
                        |r| r.get(0),
                    )
                    .optional()?,
                None => None,
            },
        };
        let id = match existing {
            Some(id) => id,
            None => {
                let input = AccountInput {
                    name,
                    kind: kind.into(),
                    institution: None,
                    last4: mask.clone(),
                    credit_limit_cents: limit,
                    include_in_debt_free: None,
                    balance_cents: current.unwrap_or(0).max(0),
                    // APR, minimum, and due day aren't in Plaid's free data.
                    // The account screen asks for them once.
                    apr_bp: Some(0),
                    min_payment_cents: Some(0),
                    due_day: Some(1),
                    promo_apr_bp: None,
                    promo_ends_on: None,
                    statement_day: None,
                    payoff_order: None,
                };
                accounts::create(c, &input)?.id
            }
        };
        c.execute(
            "UPDATE accounts SET source = 'plaid', plaid_account_id = ?2, plaid_item_id = ?3, needs_reconnect = 0,
               credit_limit_cents = coalesce(?4, credit_limit_cents), updated_at = ?5 WHERE id = ?1",
            params![id, pid, item_id, limit, ids::now_iso()],
        )?;
        if let Some(bal) = current {
            let acct = accounts::get(c, &id)?;
            let bal = if accounts::is_debt(&acct.kind) { bal.max(0) } else { bal };
            if bal != acct.balance_cents || acct.balance_as_of.is_none() {
                accounts::set_balance(c, &id, bal)?;
            }
        }
    }
    Ok(())
}

/// Saves added or changed transactions and archives removed ones.
fn apply_txns(c: &Connection, added: &[Value], removed: &[Value]) -> Result<usize, DbError> {
    let mut n = 0;
    for t in added {
        let (Some(tid), Some(pid), Some(amount), Some(date)) = (t["transaction_id"].as_str(), t["account_id"].as_str(), cents(&t["amount"]), t["date"].as_str()) else {
            continue;
        };
        let Some(account_id): Option<String> = c.query_row("SELECT id FROM accounts WHERE plaid_account_id = ?1", params![pid], |r| r.get(0)).optional()? else {
            continue;
        };
        let merchant = t["merchant_name"].as_str().or(t["name"].as_str()).unwrap_or("").to_string();
        let plaid_cat = t["personal_finance_category"]["primary"].as_str().map(pretty_category);
        let tag = txns::auto_tag(c, &merchant)?;
        let (cat, rental) = match tag {
            Some((cat, rental)) => (cat, rental),
            None => (plaid_cat, false),
        };
        let ext = format!("plaid:{tid}");
        let pending = t["pending"].as_bool().unwrap_or(false);
        // Plaid: positive = money out. Ours: negative = money out.
        let ours = -amount;
        let updated = c.execute(
            "UPDATE transactions SET posted_on = ?2, amount_cents = ?3, merchant = ?4, pending = ?5, archived_at = NULL WHERE external_id = ?1",
            params![ext, date, ours, merchant, pending as i64],
        )?;
        if updated == 0 {
            c.execute(
                "INSERT INTO transactions (id, account_id, posted_on, amount_cents, merchant, category, is_rental, external_id, source, pending, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'plaid', ?9, ?10)",
                params![ids::new_id(), account_id, date, ours, merchant, cat, rental as i64, ext, pending as i64, ids::now_iso()],
            )?;
            n += 1;
        }
    }
    for r in removed {
        if let Some(tid) = r["transaction_id"].as_str() {
            c.execute("UPDATE transactions SET archived_at = ?2 WHERE external_id = ?1", params![format!("plaid:{tid}"), ids::now_iso()])?;
        }
    }
    Ok(n)
}

/// One sync of every connected bank. Safe to call when nothing is set up.
pub fn sync(state: &AppState) -> Result<usize, String> {
    let (env, list) = with_conn(state, |c| Ok((env(c)?, items(c)?)))?;
    let Some(env) = env else { return Ok(0) };
    if list.is_empty() {
        return Ok(0);
    }
    let api = Api::new(env)?;
    let mut added = 0;
    let mut errors = Vec::new();
    for item in list {
        match sync_item(&api, state, &item) {
            Ok(n) => added += n,
            Err(e) => {
                if matches!(&e, PlaidError::Api(c) if c == "ITEM_LOGIN_REQUIRED") {
                    let _ = with_conn(state, |c| {
                        c.execute("UPDATE accounts SET needs_reconnect = 1 WHERE plaid_item_id = ?1", params![item.item_id])?;
                        Ok(())
                    });
                }
                errors.push(format!("{}: {}", item.institution, e.text()));
            }
        }
    }
    let err = errors.join(" ");
    let _ = with_conn(state, |c| {
        settings::set(c, KEY_LAST_SYNC, &ids::now_iso())?;
        settings::set(c, KEY_LAST_ERROR, &err)
    });
    if errors.is_empty() {
        Ok(added)
    } else {
        Err(err)
    }
}

fn sync_item(api: &Api, state: &AppState, item: &Item) -> Result<usize, PlaidError> {
    let token = zeroize::Zeroizing::new(secrets::get(&access_key(&item.item_id)).map_err(PlaidError::Other)?.ok_or(PlaidError::Api("ITEM_LOGIN_REQUIRED".into()))?);
    let accts = api.post("/accounts/get", json!({ "access_token": token.as_str() }))?;
    let list = accts["accounts"].as_array().cloned().unwrap_or_default();
    with_conn(state, |c| upsert_accounts(c, &item.item_id, &list)).map_err(PlaidError::Other)?;

    let mut cursor = item.cursor.clone();
    let mut total = 0;
    // Spec risk list: never loop forever on a bad reply.
    for _ in 0..50 {
        let mut body = json!({ "access_token": token.as_str(), "count": 500 });
        if let Some(cur) = &cursor {
            body["cursor"] = json!(cur);
        }
        let v = api.post("/transactions/sync", body)?;
        let mut changed: Vec<Value> = v["added"].as_array().cloned().unwrap_or_default();
        changed.extend(v["modified"].as_array().cloned().unwrap_or_default());
        let removed = v["removed"].as_array().cloned().unwrap_or_default();
        total += with_conn(state, |c| apply_txns(c, &changed, &removed)).map_err(PlaidError::Other)?;
        cursor = v["next_cursor"].as_str().map(|s| s.to_string());
        // Save the cursor after each page so a crash never re-pulls.
        let (id, cur) = (item.item_id.clone(), cursor.clone());
        with_conn(state, |c| {
            let mut all = items(c)?;
            if let Some(i) = all.iter_mut().find(|i| i.item_id == id) {
                i.cursor = cur;
            }
            save_items(c, &all)
        })
        .map_err(PlaidError::Other)?;
        if !v["has_more"].as_bool().unwrap_or(false) {
            break;
        }
    }
    Ok(total)
}

/// Disconnects a bank. Its accounts switch to manual and keep all history.
pub fn disconnect(state: &AppState, item_id: &str) -> Result<(), String> {
    let env = with_conn(state, env)?;
    if let (Some(env), Ok(Some(token))) = (env, secrets::get(&access_key(item_id))) {
        if let Ok(api) = Api::new(env) {
            // Best effort: tell Plaid to drop the link too.
            let _ = api.post("/item/remove", json!({ "access_token": token }));
        }
    }
    secrets::delete(&access_key(item_id))?;
    with_conn(state, |c| {
        c.execute(
            "UPDATE accounts SET source = 'manual', plaid_account_id = NULL, plaid_item_id = NULL, needs_reconnect = 0, updated_at = ?2 WHERE plaid_item_id = ?1",
            params![item_id, ids::now_iso()],
        )?;
        let rest: Vec<Item> = items(c)?.into_iter().filter(|i| i.item_id != item_id).collect();
        save_items(c, &rest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;

    #[test]
    fn money_from_json() {
        assert_eq!(cents(&json!(19.99)), Some(1999));
        assert_eq!(cents(&json!(-0.1)), Some(-10));
        assert_eq!(cents(&json!(1200)), Some(120_000));
        assert_eq!(cents(&Value::Null), None);
    }

    #[test]
    fn kinds_and_categories() {
        assert_eq!(kind_of("credit", "credit card"), "credit_card");
        assert_eq!(kind_of("depository", "savings"), "savings");
        assert_eq!(kind_of("loan", "mortgage"), "mortgage");
        assert_eq!(kind_of("loan", "auto"), "loan");
        assert_eq!(pretty_category("FOOD_AND_DRINK"), "Food and drink");
    }

    #[test]
    fn link_results() {
        assert_eq!(read_link_result(&json!({ "link_sessions": [] })), LinkResult::Pending);
        assert_eq!(read_link_result(&json!({ "link_sessions": [{ "finished_at": null }] })), LinkResult::Pending);
        let added = json!({ "link_sessions": [{ "finished_at": "2026-12-22T00:00:00Z",
            "results": { "item_add_results": [{ "public_token": "public-x", "institution": { "name": "Chase" } }] } }] });
        assert_eq!(read_link_result(&added), LinkResult::Added { public_token: "public-x".into(), institution: "Chase".into() });
        let exited = json!({ "link_sessions": [{ "finished_at": "2026-12-22T00:00:00Z", "exit": { "status": "requires_credentials" } }] });
        assert_eq!(read_link_result(&exited), LinkResult::Exited);
        let update = json!({ "link_sessions": [{ "finished_at": "2026-12-22T00:00:00Z", "results": {} }] });
        assert_eq!(read_link_result(&update), LinkResult::Finished);
    }

    #[test]
    fn accounts_link_to_manual_and_transactions_flip_sign() {
        let c = test_conn();
        let mut card = crate::modules::money::accounts::card("Chase Sapphire", 100_000, 2499, 3_000, 15);
        card.last4 = Some("1234".into());
        let manual = accounts::create(&c, &card).unwrap();
        let accts = vec![
            json!({ "account_id": "p1", "name": "Sapphire", "mask": "1234", "type": "credit", "subtype": "credit card",
                    "balances": { "current": 950.25, "limit": 5000 } }),
            json!({ "account_id": "p2", "name": "Checking", "mask": "9999", "type": "depository", "subtype": "checking",
                    "balances": { "current": 1850.5 } }),
        ];
        upsert_accounts(&c, "item1", &accts).unwrap();
        let a = accounts::get(&c, &manual.id).unwrap();
        assert_eq!((a.source.as_str(), a.balance_cents), ("plaid", 95_025));
        assert_eq!(a.debt.unwrap().apr_bp, 2499, "manual details kept");
        assert_eq!(accounts::list(&c).unwrap().len(), 2);
        let tx = vec![
            json!({ "transaction_id": "t1", "account_id": "p1", "amount": 15.49, "date": "2026-12-14", "name": "NETFLIX",
                    "merchant_name": "Netflix", "pending": false, "personal_finance_category": { "primary": "ENTERTAINMENT" } }),
            json!({ "transaction_id": "t2", "account_id": "p2", "amount": -1500.0, "date": "2026-12-15", "name": "PAYROLL" }),
        ];
        assert_eq!(apply_txns(&c, &tx, &[]).unwrap(), 2);
        assert_eq!(apply_txns(&c, &tx, &[]).unwrap(), 0, "second pull updates, never duplicates");
        let all = txns::list(&c, &txns::Filter::default()).unwrap();
        let nf = all.iter().find(|t| t.merchant.as_deref() == Some("Netflix")).unwrap();
        assert_eq!((nf.amount_cents, nf.category.as_deref()), (-1549, Some("Entertainment")));
        apply_txns(&c, &[], &[json!({ "transaction_id": "t1" })]).unwrap();
        assert_eq!(txns::list(&c, &txns::Filter::default()).unwrap().len(), 1);
    }
}

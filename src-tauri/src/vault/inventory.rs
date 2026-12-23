//! Joins the vault (secrets) with the account list in mylife.db (no secrets).
//! Account items hold only true/false flags about their password.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Map, Value};

use super::health::{self, Flags};
use super::{import, Secret, Session, VaultError};
use crate::db::{ids, DbError};
use crate::modules::life::{self, items};
use crate::modules::tasks;

fn db(e: DbError) -> VaultError {
    VaultError::Invalid(e.to_string())
}

#[derive(Debug, Default, Serialize)]
pub struct ImportResult {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
}

fn input(title: &str, data: Map<String, Value>) -> items::ItemInput {
    items::ItemInput { module: "accounts".into(), kind: "account".into(), title: title.into(), data }
}

/// Sets app-owned keys that `items::save` keeps but won't accept from forms.
fn set_app_key(conn: &Connection, id: &str, key: &str, value: Value) -> Result<(), VaultError> {
    let item = items::get(conn, id, Utc::now()).map_err(db)?;
    let mut data = item.data.as_object().cloned().unwrap_or_default();
    data.insert(key.into(), value);
    conn.execute("UPDATE items SET data = ?2, updated_at = ?3 WHERE id = ?1", rusqlite::params![id, Value::Object(data).to_string(), ids::now_iso()])
        .map_err(|_| VaultError::Damaged)?;
    Ok(())
}

/// Imports rows into the vault and the account list. Same site and same
/// username updates the existing account instead of adding a new one.
pub fn import_rows(conn: &Connection, v: &Session, rows: &[import::Row], now: DateTime<Utc>) -> Result<ImportResult, VaultError> {
    let mut res = ImportResult::default();
    // site|username -> account id, from what's already saved.
    let mut known: HashMap<String, String> = HashMap::new();
    for a in items::list(conn, "accounts", Some("account"), false, now).map_err(db)? {
        let site = import::host(a.data.get("url").and_then(|u| u.as_str()).unwrap_or_default());
        let user = v.get(&a.id)?.map(|s| s.username.clone()).unwrap_or_default();
        known.insert(format!("{site}|{}", user.to_lowercase()), a.id);
    }
    for r in rows {
        let key = format!("{}|{}", import::host(&r.url), r.username.to_lowercase());
        let secret = Secret { username: r.username.clone(), password: r.password.to_string(), notes: r.notes.clone() };
        let id = match known.get(&key) {
            Some(id) => id.clone(),
            None => {
                let mut data = Map::new();
                if !r.url.is_empty() {
                    data.insert("url".into(), json!(r.url));
                }
                if r.username.contains('@') {
                    data.insert("email_used".into(), json!(r.username));
                }
                if let Some(d) = &r.last_used_on {
                    data.insert("last_used_on".into(), json!(d));
                }
                if let Some(d) = &r.changed_on {
                    data.insert("password_changed_on".into(), json!(d));
                }
                let item = items::save(conn, None, &input(&r.name, data), now).map_err(db)?;
                known.insert(key, item.id.clone());
                res.added += 1;
                v.put(&item.id, &secret, &ids::now_iso())?;
                set_app_key(conn, &item.id, "has_password", json!(true))?;
                continue;
            }
        };
        if v.put(&id, &secret, &ids::now_iso())? {
            res.updated += 1;
        } else {
            res.unchanged += 1;
        }
        set_app_key(conn, &id, "has_password", json!(true))?;
    }
    Ok(res)
}

/// Saves one account's login. A new password stamps "Password changed" today.
pub fn save_secret(conn: &Connection, v: &Session, account_id: &str, s: &Secret, now: DateTime<Utc>) -> Result<(), VaultError> {
    let item = items::get(conn, account_id, now).map_err(db)?;
    if item.module != "accounts" {
        return Err(VaultError::Invalid("That's not an account.".into()));
    }
    let had_one = v.get(account_id)?.is_some_and(|o| !o.password.is_empty());
    // Only a real change (not the first save) stamps "Password changed".
    if v.put(account_id, s, &ids::now_iso())? && had_one {
        items::set_field(conn, account_id, "password_changed_on", json!(life::ymd(ids::local_today(now))), now).map_err(db)?;
        // A new password clears old flags until the next check.
        set_app_key(conn, account_id, "pw_health", Value::Null)?;
        life::forget_alerts(conn, &format!("pw:{account_id}:")).map_err(db)?;
    }
    set_app_key(conn, account_id, "has_password", json!(!s.password.is_empty()))?;
    Ok(())
}

pub fn delete_secret(conn: &Connection, v: &Session, account_id: &str) -> Result<(), VaultError> {
    v.delete(account_id)?;
    set_app_key(conn, account_id, "has_password", json!(false))?;
    set_app_key(conn, account_id, "pw_health", Value::Null)
}

fn rank(importance: Option<&str>) -> u8 {
    match importance {
        Some("Critical") => 0,
        Some("High") => 1,
        Some("Low") => 3,
        _ => 2,
    }
}

/// Saves flags on each account and makes "Change password" tasks for weak,
/// reused, or leaked ones, most important first (spec: email and bank first).
pub fn apply_flags(conn: &Connection, flags: &HashMap<String, Flags>, now: DateTime<Utc>) -> Result<usize, VaultError> {
    let today = life::ymd(ids::local_today(now));
    let mut list: Vec<(u8, String, String, Flags)> = Vec::new();
    for (id, f) in flags {
        let Ok(item) = items::get(conn, id, now) else { continue };
        let mut f = f.clone();
        f.checked_on = Some(today.clone());
        set_app_key(conn, id, "pw_health", serde_json::to_value(&f).unwrap_or(Value::Null))?;
        list.push((rank(item.data.get("importance").and_then(|v| v.as_str())), item.title.clone(), id.clone(), f));
    }
    list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut made = 0;
    for (r, title, id, f) in list {
        let why = if f.leaked == Some(true) {
            "leaked"
        } else if f.reused {
            "reused"
        } else if f.weak {
            "weak"
        } else {
            continue;
        };
        if life::mark_seen(conn, &format!("pw:{id}:{why}")).map_err(db)? {
            tasks::create(
                conn,
                &tasks::NewTask {
                    title: format!("Change password: {title} ({why})"),
                    energy: Some(tasks::Energy::Low),
                    est_minutes: Some(10),
                    data: tasks::TaskData { due_on: Some(life::ymd(ids::local_today(now) + Duration::days(r as i64 * 3))), ..Default::default() },
                },
            )
            .map_err(db)?;
            made += 1;
        }
    }
    Ok(made)
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountRow {
    pub id: String,
    pub title: String,
    pub url: Option<String>,
    pub importance: Option<String>,
    pub twofa: Option<String>,
    pub has_password: bool,
    pub flags: Option<Flags>,
    /// Important account without 2FA on.
    pub needs_2fa: bool,
    /// Not used in 2+ years: maybe close it.
    pub unused: bool,
    /// Important and the password is over a year old.
    pub old_password: bool,
}

pub fn overview(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<AccountRow>, DbError> {
    let today = ids::local_today(now);
    let mut out: Vec<AccountRow> = items::list(conn, "accounts", Some("account"), false, now)?
        .into_iter()
        .map(|a| {
            let s = |k: &str| a.data.get(k).and_then(|v| v.as_str()).map(String::from);
            let importance = s("importance");
            let important = matches!(importance.as_deref(), Some("Critical") | Some("High"));
            let older = |k: &str, days: i64| s(k).and_then(|d| life::date(&d)).is_some_and(|d| (today - d).num_days() > days);
            AccountRow {
                needs_2fa: important && s("twofa").as_deref() != Some("On"),
                unused: older("last_used_on", 730),
                old_password: important && older("password_changed_on", 365),
                has_password: a.data.get("has_password").and_then(|v| v.as_bool()).unwrap_or(false),
                flags: a.data.get("pw_health").and_then(|v| serde_json::from_value(v.clone()).ok()),
                url: s("url"),
                twofa: s("twofa"),
                importance,
                id: a.id,
                title: a.title,
            }
        })
        .collect();
    out.sort_by(|a, b| rank(a.importance.as_deref()).cmp(&rank(b.importance.as_deref())).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    Ok(out)
}

/// Local part of the health check (weak and reused). Leak results are
/// merged in by the caller after the network step.
pub fn local_flags(v: &Session) -> Result<HashMap<String, Flags>, VaultError> {
    Ok(health::local_check(&v.all()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::tests::FAST;
    use chrono::TimeZone;

    #[test]
    fn import_then_check() {
        let c = crate::modules::life::test_util::conn();
        let dir = tempfile::tempdir().unwrap();
        let (v, _) = crate::vault::create(&dir.path().join("v.db"), "correct horse battery", FAST).unwrap();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let rows = import::parse("name,url,username,password,note\nGmail,https://mail.google.com,me@gmail.com,Same-Pass-123,\nBank,https://bank.com,me,Same-Pass-123,\nShop,https://shop.com,me,short,\n").unwrap();
        let r = import_rows(&c, &v, &rows, now).unwrap();
        assert_eq!((r.added, r.updated), (3, 0));
        // Importing again changes nothing.
        let r = import_rows(&c, &v, &rows, now).unwrap();
        assert_eq!((r.added, r.unchanged), (0, 3));
        // No password ever lands in mylife.db.
        let leaks: i64 = c.query_row("SELECT count(*) FROM items WHERE data LIKE '%Same-Pass%' OR data LIKE '%short%'", [], |r| r.get(0)).unwrap();
        assert_eq!(leaks, 0);
        let rows_list = overview(&c, now).unwrap();
        let bank = rows_list.iter().find(|a| a.title == "Bank").unwrap();
        items::set_field(&c, &bank.id, "importance", json!("Critical"), now).unwrap();
        let flags = local_flags(&v).unwrap();
        let made = apply_flags(&c, &flags, now).unwrap();
        assert_eq!(made, 3);
        assert_eq!(apply_flags(&c, &flags, now).unwrap(), 0);
        let first: String = c.query_row("SELECT title FROM items WHERE module = 'tasks' ORDER BY json_extract(data, '$.due_on'), created_at LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(first, "Change password: Bank (reused)");
        let o = overview(&c, now).unwrap();
        assert_eq!(o[0].title, "Bank");
        assert!(o[0].needs_2fa);
        assert!(o[0].flags.as_ref().unwrap().reused);
    }
}

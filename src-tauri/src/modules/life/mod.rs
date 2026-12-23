//! Life modules (Phase 3): home, vehicles, health, people, documents,
//! rentals, receipts, preparedness, career, meals, digital life, journal,
//! goals and habits, travel.
//!
//! They share one engine. Each module is a list of item types with fields,
//! described in `src/modules/life/catalog.json` (the UI reads the same
//! file). Items live in the `items` table with their fields in `data`.
//! Dates in fields can remind ("30 days before expiry"). Anything that
//! repeats is an upkeep schedule (see `upkeep.rs`).
//!
//! Privacy: health items are private. They never go to the AI, and the
//! agent never puts med names in logs.

pub mod alerts;
pub mod dashboard;
pub mod habits;
pub mod health;
pub mod items;
pub mod meals;
pub mod people;
pub mod rentals;
pub mod travel;
pub mod upkeep;
pub mod vehicles;

use std::sync::OnceLock;

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::{ids, DbError};
use crate::scheduler::reminders::{self, NewReminder};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Catalog {
    pub modules: Vec<ModuleDef>,
    pub templates: Vec<Template>,
    pub checklists: Vec<ChecklistDef>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModuleDef {
    pub id: String,
    pub name: String,
    pub blurb: String,
    #[serde(default)]
    pub private: bool,
    pub types: Vec<TypeDef>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TypeDef {
    pub id: String,
    pub name: String,
    pub plural: String,
    #[serde(default)]
    pub hint: Option<String>,
    /// Unit of this item's meter ("mi", "hours"), if it has one.
    #[serde(default)]
    pub meter: Option<String>,
    /// Library templates that fit this type (shown on the item page).
    #[serde(default)]
    pub templates: Vec<String>,
    pub fields: Vec<FieldDef>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FieldDef {
    pub key: String,
    pub label: String,
    /// text, longtext, date, datetime, number, money, phone, email, url, select, bool
    pub kind: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    /// Remind this many days before a date field.
    #[serde(default)]
    pub remind_days: Option<i64>,
    /// Remind this many hours before a datetime field.
    #[serde(default)]
    pub remind_hours: Option<i64>,
    /// The date repeats every year (birthdays, fees).
    #[serde(default)]
    pub yearly: bool,
    #[serde(default)]
    pub remind_text: Option<String>,
    /// Also make a task this many days before.
    #[serde(default)]
    pub task_days: Option<i64>,
    #[serde(default)]
    pub task_text: Option<String>,
    /// Start this checklist on the item when the reminder fires.
    #[serde(default)]
    pub checklist: Option<String>,
    /// How high the reminder may climb (default 2).
    #[serde(default)]
    pub ladder: Option<u8>,
    /// Filled in by the app, not typed (receipt return-by date).
    #[serde(default)]
    pub derived: bool,
    #[serde(default)]
    pub copy: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Template {
    pub id: String,
    pub group: String,
    pub module: String,
    pub title: String,
    #[serde(default)]
    pub every_days: Option<i64>,
    #[serde(default)]
    pub every_meter: Option<f64>,
    #[serde(default)]
    pub meter_unit: Option<String>,
    #[serde(default)]
    pub month: Option<u32>,
    #[serde(default)]
    pub day: Option<u32>,
    /// Several yearly dates (quarterly taxes). One schedule per date.
    #[serde(default)]
    pub dates: Vec<(u32, u32)>,
    #[serde(default)]
    pub lead_days: Option<i64>,
    #[serde(default)]
    pub ladder: Option<u8>,
    #[serde(default)]
    pub est_minutes: Option<i64>,
    #[serde(default)]
    pub needs_type: Option<String>,
    #[serde(default)]
    pub confirm_yearly: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChecklistDef {
    pub id: String,
    pub name: String,
    pub steps: Vec<String>,
}

pub fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| serde_json::from_str(include_str!("../../../../src/modules/life/catalog.json")).expect("catalog.json"))
}

pub fn module_def(id: &str) -> Option<&'static ModuleDef> {
    catalog().modules.iter().find(|m| m.id == id)
}

pub fn type_def(module: &str, kind: &str) -> Option<&'static TypeDef> {
    module_def(module)?.types.iter().find(|t| t.id == kind)
}

pub fn template(id: &str) -> Option<&'static Template> {
    catalog().templates.iter().find(|t| t.id == id)
}

pub fn checklist_def(id: &str) -> Option<&'static ChecklistDef> {
    catalog().checklists.iter().find(|c| c.id == id)
}

/// True when `module` is one of the life modules.
pub fn is_life_module(module: &str) -> bool {
    module_def(module).is_some()
}

/// Modules the user turned off (setting `life.off`, a JSON list).
pub fn modules_off(conn: &Connection) -> Result<Vec<String>, DbError> {
    Ok(crate::db::settings::get(conn, "life.off")?
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub fn set_module_on(conn: &Connection, module: &str, on: bool) -> Result<(), DbError> {
    if !is_life_module(module) {
        return Err(DbError::Invalid("Unknown module.".into()));
    }
    let mut off = modules_off(conn)?;
    off.retain(|m| m != module);
    if !on {
        off.push(module.to_string());
    }
    crate::db::settings::set(conn, "life.off", &serde_json::to_string(&off).unwrap_or_default())
}

/// Parses a local `YYYY-MM-DD`.
pub fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

pub fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// "Wed, Dec 30".
pub fn short_date(d: NaiveDate) -> String {
    d.format("%a, %b %-d").to_string()
}

/// 9 AM local on `d`, the time day-level reminders go out.
pub fn morning(d: NaiveDate) -> DateTime<Utc> {
    reminders::local_midnight(d) + chrono::Duration::hours(9)
}

/// Raises a reminder once per `key`. Returns the new reminder id, if new.
pub fn alert_once(
    conn: &Connection,
    key: &str,
    title: &str,
    fire_at: DateTime<Utc>,
    max_ladder: u8,
    urgent: bool,
    item_id: Option<&str>,
) -> Result<Option<String>, DbError> {
    if seen(conn, key)? {
        return Ok(None);
    }
    let r = reminders::create(conn, &NewReminder { rule_id: None, item_id, title, fire_at, max_ladder, urgent })?;
    conn.execute("INSERT INTO life_alerts (key, reminder_id, at) VALUES (?1, ?2, ?3)", params![key, r.id, ids::now_iso()])?;
    Ok(Some(r.id))
}

/// Marks a key as handled without a reminder (like a task that was made).
pub fn mark_seen(conn: &Connection, key: &str) -> Result<bool, DbError> {
    let n = conn.execute("INSERT OR IGNORE INTO life_alerts (key, reminder_id, at) VALUES (?1, NULL, ?2)", params![key, ids::now_iso()])?;
    Ok(n > 0)
}

pub fn seen(conn: &Connection, key: &str) -> Result<bool, DbError> {
    Ok(conn.query_row("SELECT 1 FROM life_alerts WHERE key = ?1", params![key], |_| Ok(())).optional()?.is_some())
}

/// Closes open reminders raised under keys that start with `prefix`.
pub fn close_alerts(conn: &Connection, prefix: &str) -> Result<(), DbError> {
    let mut stmt = conn.prepare("SELECT reminder_id FROM life_alerts WHERE key LIKE ?1 || '%' AND reminder_id IS NOT NULL")?;
    let list: Vec<String> = stmt.query_map(params![prefix], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for id in list {
        conn.execute(
            "UPDATE reminders SET state = 'done', updated_at = ?2 WHERE id = ?1 AND state IN ('pending','fired','snoozed')",
            params![id, ids::now_iso()],
        )?;
    }
    Ok(())
}

/// Forgets keys under `prefix` so they can alert again (after a date changes).
pub fn forget_alerts(conn: &Connection, prefix: &str) -> Result<(), DbError> {
    close_alerts(conn, prefix)?;
    conn.execute("DELETE FROM life_alerts WHERE key LIKE ?1 || '%'", params![prefix])?;
    Ok(())
}

/// The life-alert key a reminder was raised under, if any.
pub fn key_for_reminder(conn: &Connection, reminder_id: &str) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row("SELECT key FROM life_alerts WHERE reminder_id = ?1", params![reminder_id], |r| r.get(0))
        .optional()?)
}

/// Called when a reminder is marked done. An upkeep reminder logs the job
/// as done today, so one click in the reminder list is enough.
pub fn on_reminder_done(conn: &Connection, reminder_id: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    if let Some(key) = key_for_reminder(conn, reminder_id)? {
        if let Some(rest) = key.strip_prefix("up:") {
            let id = rest.split(':').next().unwrap_or_default();
            if upkeep::get(conn, id, now).is_ok() {
                upkeep::mark_done(conn, id, &upkeep::DoneInput::default(), now)?;
            }
        } else if let Some(rest) = key.strip_prefix("dose:") {
            // dose:<med>:<date>:<HH:MM>. Only today's dose counts as taken.
            let parts: Vec<&str> = rest.splitn(3, ':').collect();
            if let [med, day, time] = parts[..] {
                if day == ymd(ids::local_today(now)) {
                    health::take_dose(conn, med, time, now)?;
                }
            }
        }
    }
    Ok(())
}

/// Fills `{title}`, `{date}` and `{time}` in a reminder text.
pub fn fill(text: &str, title: &str, date: Option<NaiveDate>, time: Option<&str>) -> String {
    let mut s = text.replace("{title}", title);
    if let Some(d) = date {
        s = s.replace("{date}", &short_date(d));
    }
    if let Some(t) = time {
        s = s.replace("{time}", t);
    }
    s
}

#[cfg(test)]
pub(crate) mod test_util {
    use rusqlite::Connection;

    pub fn conn() -> Connection {
        let c = crate::db::test_conn();
        c.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_loads_and_templates_exist() {
        let c = catalog();
        assert!(c.modules.len() >= 14);
        for m in &c.modules {
            for t in &m.types {
                for id in &t.templates {
                    assert!(template(id).is_some(), "missing template {id}");
                }
                for f in &t.fields {
                    if let Some(cl) = &f.checklist {
                        assert!(checklist_def(cl).is_some(), "missing checklist {cl}");
                    }
                }
            }
        }
        for t in &c.templates {
            assert!(module_def(&t.module).is_some(), "bad module on {}", t.id);
            let kinds = t.every_days.is_some() as u8 + t.every_meter.is_some() as u8 + t.month.is_some() as u8 + (!t.dates.is_empty()) as u8;
            assert!(kinds >= 1, "template {} has no schedule", t.id);
        }
    }
}

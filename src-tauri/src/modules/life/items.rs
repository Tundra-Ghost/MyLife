//! Life items: one row in `items` per car, appliance, person, document...
//! Fields live in `data` as JSON, checked against the catalog.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::{date, type_def, upkeep, FieldDef};
use crate::db::ids::{self, USER_TZ};
use crate::db::DbError;
use crate::modules::timeline;

#[derive(Debug, Clone, Serialize)]
pub struct LifeItem {
    pub id: String,
    pub module: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub status: String,
    pub data: Value,
    pub created_at: String,
    pub updated_at: String,
    /// Upcoming dates from fields that remind, soonest first.
    pub dates: Vec<FieldDate>,
    /// Latest meter reading (miles, hours), if the type has a meter.
    pub meter: Option<Reading>,
    /// Upkeep jobs on this item that are due now or overdue.
    pub due: usize,
    pub files: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FieldDate {
    pub key: String,
    pub label: String,
    pub on: String,
    pub days_left: i64,
    /// Inside the reminder window.
    pub soon: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reading {
    pub id: String,
    pub value: f64,
    pub unit: String,
    pub on: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Attached {
    pub id: String,
    pub path: String,
    pub name: String,
    pub created_at: String,
    /// Text read from the image, when it has been read.
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryLine {
    pub on: String,
    pub text: String,
    pub cost_cents: Option<i64>,
}

const SELECT: &str = "SELECT id, module, type, title, status, data, created_at, updated_at FROM items";

type Raw = (String, String, String, String, String, String, String, String);

fn raw(r: &Row) -> rusqlite::Result<Raw> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
}

fn build(conn: &Connection, r: Raw, today: NaiveDate, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let (id, module, kind, title, status, data, created_at, updated_at) = r;
    let data: Value = serde_json::from_str(&data).unwrap_or_else(|_| Value::Object(Map::new()));
    let dates = field_dates(&module, &kind, &data, today, now);
    let meter = if type_def(&module, &kind).and_then(|t| t.meter.as_ref()).is_some() { latest_reading(conn, &id)? } else { None };
    let due = upkeep::for_item(conn, &id, now)?.iter().filter(|u| u.status == "due" || u.status == "overdue").count();
    let files: i64 = conn.query_row("SELECT count(*) FROM files WHERE item_id = ?1", params![id], |r| r.get(0))?;
    Ok(LifeItem { id, module, kind, title, status, data, created_at, updated_at, dates, meter, due, files: files as usize })
}

/// Next time a field date comes around. Yearly dates roll to this year or next.
pub fn next_occurrence(on: NaiveDate, yearly: bool, today: NaiveDate) -> NaiveDate {
    if !yearly {
        return on;
    }
    let this_year = with_year(on, today.year());
    if this_year >= today { this_year } else { with_year(on, today.year() + 1) }
}

/// Feb 29 becomes Feb 28 in years without it.
pub fn with_year(d: NaiveDate, year: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, d.month(), d.day()).unwrap_or_else(|| NaiveDate::from_ymd_opt(year, d.month(), 28).unwrap())
}

/// Parses a local "YYYY-MM-DDTHH:MM" into UTC.
pub fn local_datetime(s: &str) -> Option<DateTime<Utc>> {
    let t = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M").ok()?;
    USER_TZ.from_local_datetime(&t).earliest().map(|d| d.with_timezone(&Utc))
}

/// Upcoming reminding dates for an item, soonest first. Past one-time dates
/// show for 30 days (as negative days left) and then drop off.
pub fn field_dates(module: &str, kind: &str, data: &Value, today: NaiveDate, now: DateTime<Utc>) -> Vec<FieldDate> {
    let Some(t) = type_def(module, kind) else { return vec![] };
    let mut out = Vec::new();
    for f in &t.fields {
        let Some(v) = data.get(&f.key).and_then(|v| v.as_str()) else { continue };
        let (on, window) = match f.kind.as_str() {
            "date" if f.remind_days.is_some() || f.yearly => {
                let Some(d) = date(v) else { continue };
                (next_occurrence(d, f.yearly, today), f.remind_days.unwrap_or(0))
            }
            "datetime" if f.remind_hours.is_some() => {
                let Some(at) = local_datetime(v) else { continue };
                if at < now - Duration::days(1) {
                    continue;
                }
                (ids::local_today(at), 1)
            }
            _ => continue,
        };
        let days_left = (on - today).num_days();
        if days_left < -30 {
            continue;
        }
        out.push(FieldDate { key: f.key.clone(), label: f.label.clone(), on: super::ymd(on), days_left, soon: days_left <= window });
    }
    out.sort_by_key(|d| d.days_left);
    out
}

pub fn list(conn: &Connection, module: &str, kind: Option<&str>, archived: bool, now: DateTime<Utc>) -> Result<Vec<LifeItem>, DbError> {
    let today = ids::local_today(now);
    let status = if archived { "status = 'archived'" } else { "status != 'archived'" };
    let sql = format!("{SELECT} WHERE module = ?1 AND (?2 IS NULL OR type = ?2) AND {status} ORDER BY title COLLATE NOCASE");
    let mut stmt = conn.prepare(&sql)?;
    let rows: Vec<Raw> = stmt.query_map(params![module, kind], raw)?.collect::<Result<_, _>>()?;
    rows.into_iter().map(|r| build(conn, r, today, now)).collect()
}

pub fn get(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let r = conn.query_row(&format!("{SELECT} WHERE id = ?1"), params![id], raw).optional()?.ok_or(DbError::NotFound)?;
    if !super::is_life_module(&r.1) {
        return Err(DbError::NotFound);
    }
    build(conn, r, ids::local_today(now), now)
}

/// Checks one field value. Returns the cleaned value, or None to drop it.
fn clean(f: &FieldDef, v: &Value) -> Result<Option<Value>, DbError> {
    let bad = |what: &str| DbError::Invalid(format!("{}: {what}", f.label));
    if v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()) {
        return Ok(None);
    }
    Ok(Some(match f.kind.as_str() {
        "date" => {
            let s = v.as_str().ok_or_else(|| bad("use a date"))?;
            date(s).ok_or_else(|| bad("use a date"))?;
            Value::String(s.trim().into())
        }
        "datetime" => {
            let s = v.as_str().ok_or_else(|| bad("use a date and time"))?;
            local_datetime(s).ok_or_else(|| bad("use a date and time"))?;
            Value::String(s.trim().into())
        }
        "number" => {
            let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().replace(',', "").parse().ok())).ok_or_else(|| bad("use a number"))?;
            if !n.is_finite() || n < 0.0 {
                return Err(bad("use a number 0 or more"));
            }
            serde_json::json!(n)
        }
        // Money is whole cents, already converted by the UI.
        "money" => {
            let n = v.as_i64().ok_or_else(|| bad("use an amount"))?;
            if n < 0 {
                return Err(bad("use an amount 0 or more"));
            }
            serde_json::json!(n)
        }
        "bool" => Value::Bool(v.as_bool().unwrap_or(false)),
        "select" => {
            let s = v.as_str().ok_or_else(|| bad("pick one"))?;
            if !f.options.iter().any(|o| o == s) {
                return Err(bad("pick one from the list"));
            }
            Value::String(s.into())
        }
        _ => {
            let s = v.as_str().ok_or_else(|| bad("use text"))?;
            let max = if f.kind == "longtext" { 20_000 } else { 500 };
            if s.chars().count() > max {
                return Err(bad("too long"));
            }
            Value::String(s.trim().into())
        }
    }))
}

/// Fills derived fields (receipt return-by and warranty end).
fn derive(module: &str, kind: &str, data: &mut Map<String, Value>) {
    if module == "receipts" && kind == "receipt" {
        let bought = data.get("bought_on").and_then(|v| v.as_str()).and_then(date);
        let num = |k: &str| data.get(k).and_then(|v| v.as_f64()).map(|n| n.round() as i64);
        let (return_days, warranty_months) = (num("return_days"), num("warranty_months"));
        match (bought, return_days) {
            (Some(b), Some(d)) if d > 0 => {
                data.insert("return_by".into(), Value::String(super::ymd(b + Duration::days(d))));
            }
            _ => {
                data.remove("return_by");
            }
        }
        match (bought, warranty_months) {
            (Some(b), Some(m)) if m > 0 => {
                let end = b.checked_add_months(chrono::Months::new(m as u32)).unwrap_or(b);
                data.insert("warranty_ends_on".into(), Value::String(super::ymd(end)));
            }
            _ => {
                data.remove("warranty_ends_on");
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ItemInput {
    pub module: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub data: Map<String, Value>,
}

/// Creates or updates an item. Only fields in the catalog are kept, plus
/// the app's own keys (checklist). A changed date resets its reminders.
pub fn save(conn: &Connection, id: Option<&str>, input: &ItemInput, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let t = type_def(&input.module, &input.kind).ok_or_else(|| DbError::Invalid("Unknown kind of item.".into()))?;
    let title = input.title.trim();
    if title.is_empty() {
        return Err(DbError::Invalid("Give it a name.".into()));
    }
    if title.chars().count() > 200 {
        return Err(DbError::Invalid("That name is too long.".into()));
    }
    let old = match id {
        Some(id) => Some(get(conn, id, now)?),
        None => None,
    };
    let mut data = Map::new();
    // Keep app-owned keys from the old copy.
    if let Some(Value::Object(o)) = old.as_ref().map(|o| &o.data) {
        for k in ["checklist", "checklist_name", "pills_as_of", "pw_health", "has_password"] {
            if let Some(v) = o.get(k) {
                data.insert(k.into(), v.clone());
            }
        }
    }
    for f in &t.fields {
        if f.derived {
            continue;
        }
        if let Some(v) = input.data.get(&f.key) {
            if let Some(v) = clean(f, v)? {
                data.insert(f.key.clone(), v);
            }
        }
    }
    derive(&input.module, &input.kind, &mut data);
    // Pill counts count down from the day they were typed in.
    if input.module == "health" && input.kind == "med" {
        let changed = old.as_ref().is_none_or(|o| o.data.get("pills_left") != data.get("pills_left"));
        if changed && data.contains_key("pills_left") {
            data.insert("pills_as_of".into(), Value::String(super::ymd(ids::local_today(now))));
        }
    }
    let json = Value::Object(data.clone()).to_string();
    let now_s = ids::to_iso(now);
    let id = match &old {
        Some(o) => {
            conn.execute("UPDATE items SET title = ?2, data = ?3, updated_at = ?4 WHERE id = ?1", params![o.id, title, json, now_s])?;
            // A changed date gets fresh reminders.
            for f in &t.fields {
                if o.data.get(&f.key) != data.get(&f.key) {
                    super::forget_alerts(conn, &format!("f:{}:{}:", o.id, f.key))?;
                }
            }
            o.id.clone()
        }
        None => {
            let id = ids::new_id();
            conn.execute(
                "INSERT INTO items (id, module, type, title, data, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![id, input.module, input.kind, title, json, now_s],
            )?;
            timeline::log(conn, Some(&id), "created", Some(&t.name))?;
            id
        }
    };
    get(conn, &id, now)
}

/// Sets one field (used by buttons like "Talked today" or "Refilled").
pub fn set_field(conn: &Connection, id: &str, key: &str, value: Value, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let item = get(conn, id, now)?;
    let mut data = item.data.as_object().cloned().unwrap_or_default();
    data.insert(key.into(), value);
    save(conn, Some(id), &ItemInput { module: item.module, kind: item.kind, title: item.title, data }, now)
}

/// Soft delete. Reminders and upkeep for the item stop.
pub fn archive(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    get(conn, id, now)?;
    let n = ids::now_iso();
    conn.execute("UPDATE items SET status = 'archived', archived_at = ?2, updated_at = ?2 WHERE id = ?1", params![id, n])?;
    super::close_alerts(conn, &format!("f:{id}:"))?;
    for u in upkeep::for_item(conn, id, now)? {
        upkeep::archive(conn, &u.id)?;
    }
    crate::scheduler::reminders::close_for_item(conn, id)?;
    timeline::log(conn, Some(id), "archived", None)?;
    Ok(())
}

pub fn restore(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    conn.execute("UPDATE items SET status = 'active', archived_at = NULL, updated_at = ?2 WHERE id = ?1", params![id, ids::now_iso()])?;
    get(conn, id, now)
}

// ---------- Checklists ----------

pub fn checklist(item: &LifeItem) -> Vec<Step> {
    item.data.get("checklist").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

fn save_checklist(conn: &Connection, id: &str, name: Option<&str>, steps: &[Step], now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let item = get(conn, id, now)?;
    let mut data = item.data.as_object().cloned().unwrap_or_default();
    if steps.is_empty() {
        data.remove("checklist");
        data.remove("checklist_name");
    } else {
        data.insert("checklist".into(), serde_json::to_value(steps).unwrap_or_default());
        if let Some(n) = name {
            data.insert("checklist_name".into(), Value::String(n.into()));
        }
    }
    conn.execute("UPDATE items SET data = ?2, updated_at = ?3 WHERE id = ?1", params![id, Value::Object(data).to_string(), ids::now_iso()])?;
    get(conn, id, now)
}

/// Starts a checklist from a template. Steps already there are kept.
pub fn start_checklist(conn: &Connection, id: &str, template: &str, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let def = super::checklist_def(template).ok_or_else(|| DbError::Invalid("Unknown checklist.".into()))?;
    let item = get(conn, id, now)?;
    let mut steps = checklist(&item);
    for s in &def.steps {
        if !steps.iter().any(|x| &x.text == s) {
            steps.push(Step { text: s.clone(), done: false });
        }
    }
    save_checklist(conn, id, Some(&def.name), &steps, now)
}

pub fn checklist_edit(conn: &Connection, id: &str, op: &str, index: Option<usize>, text: Option<&str>, now: DateTime<Utc>) -> Result<LifeItem, DbError> {
    let item = get(conn, id, now)?;
    let mut steps = checklist(&item);
    match op {
        "toggle" => {
            let s = index.and_then(|i| steps.get_mut(i)).ok_or(DbError::NotFound)?;
            s.done = !s.done;
        }
        "add" => {
            let t = text.map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| DbError::Invalid("Type a step.".into()))?;
            steps.push(Step { text: t.chars().take(300).collect(), done: false });
        }
        "remove" => {
            let i = index.filter(|i| *i < steps.len()).ok_or(DbError::NotFound)?;
            steps.remove(i);
        }
        "clear_done" => steps.retain(|s| !s.done),
        "reset" => steps.iter_mut().for_each(|s| s.done = false),
        _ => return Err(DbError::Invalid("Unknown checklist action.".into())),
    }
    save_checklist(conn, id, None, &steps, now)
}

// ---------- Meters ----------

pub fn latest_reading(conn: &Connection, item_id: &str) -> Result<Option<Reading>, DbError> {
    Ok(conn
        .query_row(
            "SELECT id, value, unit, read_at FROM meters WHERE item_id = ?1 ORDER BY read_at DESC, value DESC LIMIT 1",
            params![item_id],
            |r| Ok(Reading { id: r.get(0)?, value: r.get(1)?, unit: r.get(2)?, on: r.get(3)? }),
        )
        .optional()?)
}

pub fn readings(conn: &Connection, item_id: &str) -> Result<Vec<Reading>, DbError> {
    let mut stmt = conn.prepare("SELECT id, value, unit, read_at FROM meters WHERE item_id = ?1 ORDER BY read_at DESC, value DESC LIMIT 100")?;
    let out = stmt
        .query_map(params![item_id], |r| Ok(Reading { id: r.get(0)?, value: r.get(1)?, unit: r.get(2)?, on: r.get(3)? }))?
        .collect::<Result<_, _>>()?;
    Ok(out)
}

/// Logs a meter reading. Readings can't go down (that's almost always a typo).
pub fn add_reading(conn: &Connection, item_id: &str, value: f64, on: &str, now: DateTime<Utc>) -> Result<Reading, DbError> {
    let item = get(conn, item_id, now)?;
    let unit = type_def(&item.module, &item.kind).and_then(|t| t.meter.clone()).ok_or_else(|| DbError::Invalid("This item has no meter.".into()))?;
    let d = date(on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    if !value.is_finite() || value < 0.0 {
        return Err(DbError::Invalid("Use a number 0 or more.".into()));
    }
    if let Some(prev) = latest_reading(conn, item_id)? {
        if value < prev.value && date(&prev.on).is_some_and(|p| p <= d) {
            return Err(DbError::Invalid(format!("That's lower than the last reading ({} {}).", fmt_num(prev.value), prev.unit)));
        }
    }
    let id = ids::new_id();
    conn.execute("INSERT INTO meters (id, item_id, value, unit, read_at) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, item_id, value, unit, super::ymd(d)])?;
    Ok(Reading { id, value, unit, on: super::ymd(d) })
}

pub fn delete_reading(conn: &Connection, reading_id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM meters WHERE id = ?1", params![reading_id])?;
    Ok(())
}

/// Average meter use per day over the last 180 days. Needs 2 readings 7+ days apart.
pub fn rate_per_day(conn: &Connection, item_id: &str, today: NaiveDate) -> Result<Option<f64>, DbError> {
    let since = super::ymd(today - Duration::days(180));
    let mut stmt = conn.prepare("SELECT value, read_at FROM meters WHERE item_id = ?1 AND read_at >= ?2 ORDER BY read_at, value")?;
    let rows: Vec<(f64, String)> = stmt.query_map(params![item_id, since], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return Ok(None) };
    let (Some(a), Some(b)) = (date(&first.1), date(&last.1)) else { return Ok(None) };
    let days = (b - a).num_days();
    if days < 7 || last.0 <= first.0 {
        return Ok(None);
    }
    Ok(Some((last.0 - first.0) / days as f64))
}

pub fn fmt_num(n: f64) -> String {
    let whole = n.round() as i64;
    let s = whole.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if whole < 0 { format!("-{out}") } else { out }
}

// ---------- Files ----------

/// Links a file on disk to an item. The file stays where it is; we keep
/// its path and a SHA-256 so a moved or changed file can be spotted.
pub fn attach(conn: &Connection, item_id: &str, path: &str, now: DateTime<Utc>) -> Result<Attached, DbError> {
    get(conn, item_id, now)?;
    let bytes = std::fs::read(path).map_err(|_| DbError::Invalid("Could not read that file.".into()))?;
    let sha = format!("{:x}", Sha256::digest(&bytes));
    let id = ids::new_id();
    let at = ids::now_iso();
    conn.execute("INSERT INTO files (id, item_id, path, sha256, created_at) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, item_id, path, sha, at])?;
    Ok(Attached { id, name: file_name(path), path: path.into(), created_at: at, text: None })
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.into())
}

pub fn files(conn: &Connection, item_id: &str) -> Result<Vec<Attached>, DbError> {
    let mut stmt = conn.prepare("SELECT id, path, created_at, ocr_text FROM files WHERE item_id = ?1 ORDER BY created_at")?;
    let out = stmt
        .query_map(params![item_id], |r| {
            let path: String = r.get(1)?;
            Ok(Attached { id: r.get(0)?, name: file_name(&path), path, created_at: r.get(2)?, text: r.get(3)? })
        })?
        .collect::<Result<_, _>>()?;
    Ok(out)
}

pub fn file_path(conn: &Connection, file_id: &str) -> Result<String, DbError> {
    conn.query_row("SELECT path FROM files WHERE id = ?1", params![file_id], |r| r.get(0)).optional()?.ok_or(DbError::NotFound)
}

/// Saves text read from a file so search can find it.
pub fn set_file_text(conn: &Connection, file_id: &str, text: &str) -> Result<(), DbError> {
    let n = conn.execute("UPDATE files SET ocr_text = ?2 WHERE id = ?1", params![file_id, text])?;
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Removes the link only. The file on disk is not touched.
pub fn detach(conn: &Connection, file_id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM files WHERE id = ?1", params![file_id])?;
    Ok(())
}

// ---------- History ----------

pub fn history(conn: &Connection, item_id: &str) -> Result<Vec<HistoryLine>, DbError> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT l.done_on, u.title, l.meter, l.cost_cents, l.note, u.meter_unit FROM upkeep_log l JOIN upkeep u ON u.id = l.upkeep_id
         WHERE l.item_id = ?1 ORDER BY l.done_on DESC LIMIT 200",
    )?;
    let rows = stmt.query_map(params![item_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<f64>>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<String>>(5)?))
    })?;
    for row in rows {
        let (on, title, meter, cost, note, unit) = row?;
        let mut text = title;
        if let Some(m) = meter {
            text.push_str(&format!(" at {} {}", fmt_num(m), unit.unwrap_or_default()));
        }
        if let Some(n) = note.filter(|n| !n.is_empty()) {
            text.push_str(&format!(". {n}"));
        }
        out.push(HistoryLine { on, text, cost_cents: cost });
    }
    let mut stmt = conn.prepare("SELECT at, action, details FROM timeline WHERE item_id = ?1 ORDER BY at DESC LIMIT 50")?;
    let rows = stmt.query_map(params![item_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))?;
    for row in rows {
        let (at, action, details) = row?;
        let on = DateTime::parse_from_rfc3339(&at).map(|d| super::ymd(ids::local_today(d.with_timezone(&Utc)))).unwrap_or(at);
        let text = match details {
            Some(d) if !d.is_empty() => format!("{} ({d})", capital(&action)),
            _ => capital(&action),
        };
        out.push(HistoryLine { on, text, cost_cents: None });
    }
    out.sort_by(|a, b| b.on.cmp(&a.on));
    Ok(out)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::test_util::conn;
    use serde_json::json;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 3, 1, 20, 0, 0).unwrap()
    }

    pub fn input(module: &str, kind: &str, title: &str, data: Value) -> ItemInput {
        ItemInput { module: module.into(), kind: kind.into(), title: title.into(), data: data.as_object().cloned().unwrap_or_default() }
    }

    #[test]
    fn saves_and_checks_fields() {
        let c = conn();
        let car = save(&c, None, &input("vehicles", "vehicle", "Tacoma", json!({"year": "2018", "make": "Toyota", "registration_expires_on": "2027-03-20", "bogus": 1})), now()).unwrap();
        assert_eq!(car.data["year"], json!(2018.0));
        assert!(car.data.get("bogus").is_none());
        assert_eq!(car.dates[0].key, "registration_expires_on");
        assert_eq!(car.dates[0].days_left, 19);
        assert!(car.dates[0].soon);
        let bad = save(&c, None, &input("vehicles", "vehicle", "X", json!({"registration_expires_on": "soon"})), now());
        assert!(bad.is_err());
        let bad = save(&c, None, &input("documents", "id_card", "X", json!({"kind": "Library card"})), now());
        assert!(bad.is_err());
    }

    #[test]
    fn yearly_dates_roll_forward() {
        let today = NaiveDate::from_ymd_opt(2027, 3, 1).unwrap();
        let bday = NaiveDate::from_ymd_opt(1990, 2, 10).unwrap();
        assert_eq!(next_occurrence(bday, true, today), NaiveDate::from_ymd_opt(2028, 2, 10).unwrap());
        let leap = NaiveDate::from_ymd_opt(2000, 2, 29).unwrap();
        assert_eq!(next_occurrence(leap, true, NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()), NaiveDate::from_ymd_opt(2027, 2, 28).unwrap());
    }

    #[test]
    fn receipt_dates_are_derived() {
        let c = conn();
        let r = save(&c, None, &input("receipts", "receipt", "Drill", json!({"bought_on": "2027-02-20", "return_days": 30, "warranty_months": 24, "price_cents": 12999})), now()).unwrap();
        assert_eq!(r.data["return_by"], json!("2027-03-22"));
        assert_eq!(r.data["warranty_ends_on"], json!("2029-02-20"));
    }

    #[test]
    fn checklist_from_template() {
        let c = conn();
        let t = save(&c, None, &input("rentals", "tenant", "Sam", json!({})), now()).unwrap();
        let t = start_checklist(&c, &t.id, "turnover", now()).unwrap();
        assert_eq!(checklist(&t).len(), 7);
        let t = checklist_edit(&c, &t.id, "toggle", Some(0), None, now()).unwrap();
        assert!(checklist(&t)[0].done);
        // Editing fields keeps the checklist.
        let t = save(&c, Some(&t.id), &input("rentals", "tenant", "Sam B", json!({"phone": "555"})), now()).unwrap();
        assert_eq!(checklist(&t).len(), 7);
    }

    #[test]
    fn meter_readings() {
        let c = conn();
        let car = save(&c, None, &input("vehicles", "vehicle", "Car", json!({})), now()).unwrap();
        add_reading(&c, &car.id, 50_000.0, "2027-01-01", now()).unwrap();
        add_reading(&c, &car.id, 51_000.0, "2027-01-21", now()).unwrap();
        assert!(add_reading(&c, &car.id, 40_000.0, "2027-02-01", now()).is_err());
        let rate = rate_per_day(&c, &car.id, NaiveDate::from_ymd_opt(2027, 3, 1).unwrap()).unwrap().unwrap();
        assert!((rate - 50.0).abs() < 0.01);
        assert_eq!(get(&c, &car.id, now()).unwrap().meter.unwrap().value, 51_000.0);
        assert_eq!(fmt_num(51234.4), "51,234");
    }
}

//! Upkeep: jobs that repeat. Change the furnace filter every 90 days. Oil
//! change every 5,000 miles or 6 months, whichever comes first. Check
//! gutters every fall. Each job knows when it was last done and works out
//! when it is next due.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::items::{self, fmt_num};
use super::{date, template, type_def, ymd};
use crate::db::{ids, DbError};
use crate::modules::{rewards, timeline};

/// When a job has never been done and you don't know when it last was,
/// it comes due this many days after you add it, so a batch of new jobs
/// doesn't all land on today. (DECISIONS.md #61)
pub const UNKNOWN_LAST_DONE_DAYS: i64 = 7;
/// A yearly job missed by more than this rolls to next year.
pub const SEASON_GRACE_DAYS: i64 = 60;
/// "Due soon" window when the job has no lead time of its own.
pub const SOON_DAYS: i64 = 7;
pub const UPKEEP_XP: i64 = 10;

#[derive(Debug, Clone, Serialize)]
pub struct Upkeep {
    pub id: String,
    pub item_id: Option<String>,
    pub item_title: Option<String>,
    pub module: String,
    pub title: String,
    pub template_id: Option<String>,
    pub every_days: Option<i64>,
    pub every_meter: Option<f64>,
    pub meter_unit: Option<String>,
    pub month: Option<u32>,
    pub day: Option<u32>,
    pub first_due_on: Option<String>,
    pub lead_days: i64,
    pub last_done_on: Option<String>,
    pub last_done_meter: Option<f64>,
    pub max_ladder: i64,
    pub est_minutes: Option<i64>,
    pub notes: Option<String>,
    pub source: Option<String>,
    /// The dates depend on law. Confirm them once a year.
    pub needs_confirm: bool,
    // Worked out:
    pub next_due_on: Option<String>,
    pub days_left: Option<i64>,
    pub meter_due_at: Option<f64>,
    pub meter_left: Option<f64>,
    /// overdue, due, soon, ok
    pub status: String,
    /// "Every 90 days", "Every 5,000 mi or 6 months".
    pub schedule: String,
}

const SELECT: &str = "SELECT u.id, u.item_id, i.title, u.module, u.title, u.template_id, u.every_days, u.every_meter, u.meter_unit, u.month, u.day,
  u.first_due_on, u.lead_days, u.last_done_on, u.last_done_meter, u.max_ladder, u.est_minutes, u.notes, u.source, u.confirm_yearly, u.confirmed_year, u.created_at
  FROM upkeep u LEFT JOIN items i ON i.id = u.item_id";

struct RawRow {
    u: Upkeep,
    confirm_yearly: bool,
    confirmed_year: Option<i32>,
    created_on: NaiveDate,
}

fn row(r: &Row) -> rusqlite::Result<RawRow> {
    let created: String = r.get(21)?;
    let created_on = DateTime::parse_from_rfc3339(&created).map(|d| ids::local_today(d.with_timezone(&Utc))).unwrap_or_else(|_| ids::local_today(Utc::now()));
    Ok(RawRow {
        u: Upkeep {
            id: r.get(0)?,
            item_id: r.get(1)?,
            item_title: r.get(2)?,
            module: r.get(3)?,
            title: r.get(4)?,
            template_id: r.get(5)?,
            every_days: r.get(6)?,
            every_meter: r.get(7)?,
            meter_unit: r.get(8)?,
            month: r.get(9)?,
            day: r.get(10)?,
            first_due_on: r.get(11)?,
            lead_days: r.get(12)?,
            last_done_on: r.get(13)?,
            last_done_meter: r.get(14)?,
            max_ladder: r.get(15)?,
            est_minutes: r.get(16)?,
            notes: r.get(17)?,
            source: r.get(18)?,
            needs_confirm: false,
            next_due_on: None,
            days_left: None,
            meter_due_at: None,
            meter_left: None,
            status: "ok".into(),
            schedule: String::new(),
        },
        confirm_yearly: r.get::<_, i64>(19)? != 0,
        confirmed_year: r.get(20)?,
        created_on,
    })
}

/// The yearly date in `year`. Feb 29 becomes Feb 28.
fn yearly_on(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).or_else(|| NaiveDate::from_ymd_opt(year, month, 28)).unwrap_or_else(|| NaiveDate::from_ymd_opt(year, 1, 1).unwrap())
}

/// Next due date for a yearly job.
pub fn yearly_due(month: u32, day: u32, last_done: Option<NaiveDate>, today: NaiveDate) -> NaiveDate {
    let mut due = yearly_on(today.year() - 1, month, day);
    // Walk forward until we find a season that still needs doing.
    for _ in 0..3 {
        let done_this_season = last_done.is_some_and(|l| l >= due - Duration::days(SEASON_GRACE_DAYS));
        let missed_long_ago = today > due + Duration::days(SEASON_GRACE_DAYS);
        if done_this_season || missed_long_ago {
            due = yearly_on(due.year() + 1, month, day);
        } else {
            break;
        }
    }
    due
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// "90 days", "6 months", "year".
fn days_text(d: i64) -> String {
    match d {
        7 => "week".into(),
        14 => "2 weeks".into(),
        30 | 31 => "month".into(),
        91 | 92 => "3 months".into(),
        182 | 183 => "6 months".into(),
        365 => "year".into(),
        3650 => "10 years".into(),
        _ if d % 365 == 0 => plural(d / 365, "year", "years"),
        _ => plural(d, "day", "days"),
    }
}

fn schedule_text(u: &Upkeep) -> String {
    let unit = u.meter_unit.clone().unwrap_or_default();
    match (u.every_days, u.every_meter, u.month, u.day) {
        (Some(d), Some(m), _, _) => format!("Every {} {unit} or {}, whichever first", fmt_num(m), days_text(d)),
        (None, Some(m), _, _) => format!("Every {} {unit}", fmt_num(m)),
        (Some(d), None, _, _) => format!("Every {}", days_text(d)),
        (None, None, Some(m), Some(day)) => format!("Every year on {}", yearly_on(2001, m, day).format("%b %-d")),
        _ => "Once".into(),
    }
}

fn finish(conn: &Connection, mut raw: RawRow, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    let today = ids::local_today(now);
    let u = &mut raw.u;
    let last = u.last_done_on.as_deref().and_then(date);
    let mut due: Option<NaiveDate> = None;
    if let Some(every) = u.every_days {
        due = Some(match last {
            Some(l) => l + Duration::days(every),
            None => u.first_due_on.as_deref().and_then(date).unwrap_or(raw.created_on + Duration::days(UNKNOWN_LAST_DONE_DAYS)),
        });
    } else if let (Some(m), Some(d)) = (u.month, u.day) {
        due = Some(yearly_due(m, d, last, today));
    } else if u.every_meter.is_none() {
        due = u.first_due_on.as_deref().and_then(date);
    }
    // Meter: due at last-done reading plus the interval.
    if let (Some(every), Some(item)) = (u.every_meter, u.item_id.as_deref()) {
        let current = items::latest_reading(conn, item)?.map(|r| r.value);
        let base = u.last_done_meter.or(current);
        if let (Some(base), Some(cur)) = (base, current) {
            let at = base + every;
            let left = at - cur;
            u.meter_due_at = Some(at);
            u.meter_left = Some(left);
            // Guess the date from how much you drive.
            let by_meter = if left <= 0.0 {
                Some(today)
            } else {
                items::rate_per_day(conn, item, today)?.map(|rate| today + Duration::days((left / rate).ceil() as i64))
            };
            if let Some(m) = by_meter {
                due = Some(due.map_or(m, |d| d.min(m)));
            }
        }
    }
    let window = if u.lead_days > 0 { u.lead_days } else { SOON_DAYS };
    if let Some(d) = due {
        let left = (d - today).num_days();
        u.next_due_on = Some(ymd(d));
        u.days_left = Some(left);
        u.status = if left < 0 { "overdue" } else if left == 0 { "due" } else if left <= window { "soon" } else { "ok" }.into();
    }
    if let (Some(left), Some(every)) = (u.meter_left, u.every_meter) {
        if left < 0.0 {
            u.status = "overdue".into();
        } else if left <= every * 0.1 && u.status == "ok" {
            u.status = "soon".into();
        }
    }
    u.needs_confirm = raw.confirm_yearly && raw.confirmed_year != Some(today.year());
    u.schedule = schedule_text(u);
    Ok(raw.u)
}

fn query(conn: &Connection, where_sql: &str, p: &[&dyn rusqlite::ToSql], now: DateTime<Utc>) -> Result<Vec<Upkeep>, DbError> {
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE u.archived_at IS NULL AND {where_sql}"))?;
    let rows: Vec<RawRow> = stmt.query_map(p, row)?.collect::<Result<_, _>>()?;
    let mut out: Vec<Upkeep> = rows.into_iter().map(|r| finish(conn, r, now)).collect::<Result<_, _>>()?;
    out.sort_by(|a, b| a.next_due_on.as_deref().unwrap_or("9999").cmp(b.next_due_on.as_deref().unwrap_or("9999")).then(a.title.cmp(&b.title)));
    Ok(out)
}

pub fn get(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    query(conn, "u.id = ?1", &[&id], now)?.into_iter().next().ok_or(DbError::NotFound)
}

pub fn for_item(conn: &Connection, item_id: &str, now: DateTime<Utc>) -> Result<Vec<Upkeep>, DbError> {
    query(conn, "u.item_id = ?1", &[&item_id], now)
}

/// Every active job, or one module's. Jobs on archived items are left out.
pub fn list(conn: &Connection, module: Option<&str>, now: DateTime<Utc>) -> Result<Vec<Upkeep>, DbError> {
    query(conn, "(?1 IS NULL OR u.module = ?1) AND (u.item_id IS NULL OR i.status != 'archived')", &[&module], now)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpkeepInput {
    pub item_id: Option<String>,
    pub module: String,
    pub title: String,
    pub every_days: Option<i64>,
    pub every_meter: Option<f64>,
    pub month: Option<u32>,
    pub day: Option<u32>,
    /// For a one-time job, or the first time of a repeating one.
    pub first_due_on: Option<String>,
    #[serde(default)]
    pub lead_days: i64,
    pub last_done_on: Option<String>,
    pub last_done_meter: Option<f64>,
    pub max_ladder: Option<u8>,
    pub est_minutes: Option<i64>,
    pub notes: Option<String>,
}

fn check(conn: &Connection, u: &UpkeepInput, now: DateTime<Utc>) -> Result<Option<String>, DbError> {
    if u.title.trim().is_empty() {
        return Err(DbError::Invalid("Give the job a name.".into()));
    }
    if !super::is_life_module(&u.module) {
        return Err(DbError::Invalid("Unknown module.".into()));
    }
    if u.every_days.is_some_and(|d| !(1..=36500).contains(&d)) {
        return Err(DbError::Invalid("Days must be 1 or more.".into()));
    }
    if u.every_meter.is_some_and(|m| !m.is_finite() || m <= 0.0) {
        return Err(DbError::Invalid("Miles or hours must be more than 0.".into()));
    }
    match (u.month, u.day) {
        (Some(m), Some(d)) if NaiveDate::from_ymd_opt(2000, m, d).is_none() => return Err(DbError::Invalid("That date doesn't exist.".into())),
        (Some(_), None) | (None, Some(_)) => return Err(DbError::Invalid("Pick a month and a day.".into())),
        _ => {}
    }
    for d in [&u.first_due_on, &u.last_done_on].into_iter().flatten() {
        date(d).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    }
    if !(0..=365).contains(&u.lead_days) {
        return Err(DbError::Invalid("Remind-early days must be 0 to 365.".into()));
    }
    let schedules = u.every_days.is_some() as u8 + u.every_meter.is_some() as u8 + u.month.is_some() as u8;
    if schedules == 0 && u.first_due_on.is_none() {
        return Err(DbError::Invalid("Say how often, or pick a date.".into()));
    }
    if u.month.is_some() && (u.every_days.is_some() || u.every_meter.is_some()) {
        return Err(DbError::Invalid("A yearly date can't also repeat by days or miles.".into()));
    }
    let mut unit = None;
    if let Some(item_id) = &u.item_id {
        let item = items::get(conn, item_id, now)?;
        if u.every_meter.is_some() {
            unit = type_def(&item.module, &item.kind).and_then(|t| t.meter.clone());
            if unit.is_none() {
                return Err(DbError::Invalid("This item has no meter.".into()));
            }
        }
    } else if u.every_meter.is_some() {
        return Err(DbError::Invalid("Miles or hours need an item with a meter.".into()));
    }
    Ok(unit)
}

pub fn create(conn: &Connection, u: &UpkeepInput, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    create_full(conn, u, None, None, false, now)
}

fn create_full(conn: &Connection, u: &UpkeepInput, template_id: Option<&str>, source: Option<&str>, confirm_yearly: bool, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    let unit = check(conn, u, now)?;
    let id = ids::new_id();
    let n = ids::to_iso(now);
    // A meter job with no "last done at" starts from today's reading.
    let last_meter = match (u.every_meter, u.last_done_meter, &u.item_id) {
        (Some(_), None, Some(item)) => items::latest_reading(conn, item)?.map(|r| r.value),
        (_, m, _) => m,
    };
    conn.execute(
        "INSERT INTO upkeep (id, item_id, module, title, template_id, every_days, every_meter, meter_unit, month, day, first_due_on, lead_days,
           last_done_on, last_done_meter, max_ladder, est_minutes, notes, source, confirm_yearly, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?20)",
        params![
            id,
            u.item_id,
            u.module,
            u.title.trim(),
            template_id,
            u.every_days,
            u.every_meter,
            unit,
            u.month,
            u.day,
            u.first_due_on,
            u.lead_days,
            u.last_done_on,
            last_meter,
            u.max_ladder.unwrap_or(2).clamp(1, 4),
            u.est_minutes,
            u.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            source,
            confirm_yearly as i64,
            n
        ],
    )?;
    get(conn, &id, now)
}

pub fn update(conn: &Connection, id: &str, u: &UpkeepInput, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    let old = get(conn, id, now)?;
    let mut u = u.clone();
    u.item_id = old.item_id.clone();
    let unit = check(conn, &u, now)?;
    conn.execute(
        "UPDATE upkeep SET title = ?2, every_days = ?3, every_meter = ?4, meter_unit = ?5, month = ?6, day = ?7, first_due_on = ?8, lead_days = ?9,
           last_done_on = ?10, last_done_meter = COALESCE(?11, last_done_meter), max_ladder = ?12, est_minutes = ?13, notes = ?14, updated_at = ?15 WHERE id = ?1",
        params![
            id,
            u.title.trim(),
            u.every_days,
            u.every_meter,
            unit,
            u.month,
            u.day,
            u.first_due_on,
            u.lead_days,
            u.last_done_on,
            u.last_done_meter,
            u.max_ladder.unwrap_or(2).clamp(1, 4),
            u.est_minutes,
            u.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            ids::now_iso()
        ],
    )?;
    // The schedule may have moved, so alerts start fresh.
    super::forget_alerts(conn, &format!("up:{id}:"))?;
    get(conn, id, now)
}

pub fn archive(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("UPDATE upkeep SET archived_at = ?2, updated_at = ?2 WHERE id = ?1 AND archived_at IS NULL", params![id, ids::now_iso()])?;
    super::close_alerts(conn, &format!("up:{id}:"))?;
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct DoneInput {
    pub on: Option<String>,
    pub meter: Option<f64>,
    pub cost_cents: Option<i64>,
    pub note: Option<String>,
}

/// Logs the job as done. A meter reading given here is saved too.
pub fn mark_done(conn: &Connection, id: &str, d: &DoneInput, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    let u = get(conn, id, now)?;
    let today = ids::local_today(now);
    let on = match &d.on {
        Some(s) => date(s).ok_or_else(|| DbError::Invalid("Use a date.".into()))?,
        None => today,
    };
    if on > today {
        return Err(DbError::Invalid("That date is in the future.".into()));
    }
    if d.cost_cents.is_some_and(|c| c < 0) {
        return Err(DbError::Invalid("Cost can't be below 0.".into()));
    }
    let mut meter = d.meter;
    if let (Some(item), Some(m)) = (&u.item_id, d.meter) {
        let latest = items::latest_reading(conn, item)?;
        if latest.as_ref().is_none_or(|r| m > r.value) {
            items::add_reading(conn, item, m, &ymd(on), now)?;
        }
    }
    if meter.is_none() && u.every_meter.is_some() {
        meter = u.item_id.as_deref().map(|i| items::latest_reading(conn, i)).transpose()?.flatten().map(|r| r.value);
    }
    conn.execute(
        "INSERT INTO upkeep_log (id, upkeep_id, item_id, done_on, meter, cost_cents, note, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![ids::new_id(), id, u.item_id, ymd(on), meter, d.cost_cents, d.note.as_deref().map(str::trim).filter(|s| !s.is_empty()), ids::now_iso()],
    )?;
    // Keep the newest done date (logging an old job doesn't move it back).
    let newer = u.last_done_on.as_deref().and_then(date).is_none_or(|l| on >= l);
    if newer {
        conn.execute(
            "UPDATE upkeep SET last_done_on = ?2, last_done_meter = COALESCE(?3, last_done_meter), updated_at = ?4 WHERE id = ?1",
            params![id, ymd(on), meter, ids::now_iso()],
        )?;
    }
    super::close_alerts(conn, &format!("up:{id}:"))?;
    rewards::award(conn, Some(id), "upkeep", UPKEEP_XP)?;
    timeline::log(conn, u.item_id.as_deref(), "upkeep done", Some(&u.title))?;
    get(conn, id, now)
}

/// Confirms a law-based date for this year (studded tires, PFD).
pub fn confirm_year(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<Upkeep, DbError> {
    conn.execute("UPDATE upkeep SET confirmed_year = ?2, updated_at = ?3 WHERE id = ?1", params![id, ids::local_today(now).year(), ids::now_iso()])?;
    get(conn, id, now)
}

#[derive(Debug, Clone, Serialize)]
pub struct LogLine {
    pub id: String,
    pub done_on: String,
    pub meter: Option<f64>,
    pub cost_cents: Option<i64>,
    pub note: Option<String>,
}

pub fn log(conn: &Connection, id: &str) -> Result<Vec<LogLine>, DbError> {
    let mut stmt = conn.prepare("SELECT id, done_on, meter, cost_cents, note FROM upkeep_log WHERE upkeep_id = ?1 ORDER BY done_on DESC, created_at DESC LIMIT 100")?;
    let out = stmt
        .query_map(params![id], |r| Ok(LogLine { id: r.get(0)?, done_on: r.get(1)?, meter: r.get(2)?, cost_cents: r.get(3)?, note: r.get(4)? }))?
        .collect::<Result<_, _>>()?;
    Ok(out)
}

// ---------- Reminder library ----------

#[derive(Debug, Clone, Serialize)]
pub struct LibraryEntry {
    pub template: super::Template,
    /// Jobs made from this template (one per item for vehicle ones).
    pub on: Vec<Upkeep>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryGroup {
    pub group: String,
    pub entries: Vec<LibraryEntry>,
}

pub fn library(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<LibraryGroup>, DbError> {
    let all = list(conn, None, now)?;
    let mut groups: Vec<LibraryGroup> = Vec::new();
    for t in &super::catalog().templates {
        let on: Vec<Upkeep> = all.iter().filter(|u| u.template_id.as_deref() == Some(&t.id)).cloned().collect();
        let entry = LibraryEntry { template: t.clone(), on };
        match groups.iter_mut().find(|g| g.group == t.group) {
            Some(g) => g.entries.push(entry),
            None => groups.push(LibraryGroup { group: t.group.clone(), entries: vec![entry] }),
        }
    }
    Ok(groups)
}

/// Turns on a library template. Returns the job(s) it made, or the ones
/// already on for that item.
pub fn enable_template(conn: &Connection, template_id: &str, item_id: Option<&str>, last_done_on: Option<&str>, now: DateTime<Utc>) -> Result<Vec<Upkeep>, DbError> {
    let t = template(template_id).ok_or_else(|| DbError::Invalid("Unknown template.".into()))?;
    if let Some(kind) = &t.needs_type {
        let Some(item) = item_id else { return Err(DbError::Invalid("Pick which one this is for.".into())) };
        let it = items::get(conn, item, now)?;
        if &it.kind != kind {
            return Err(DbError::Invalid("That template doesn't fit this item.".into()));
        }
    }
    let existing: Vec<Upkeep> = list(conn, None, now)?
        .into_iter()
        .filter(|u| u.template_id.as_deref() == Some(template_id) && u.item_id.as_deref() == item_id)
        .collect();
    if !existing.is_empty() {
        return Ok(existing);
    }
    let module = match item_id {
        Some(i) => items::get(conn, i, now)?.module,
        None => t.module.clone(),
    };
    // Meter jobs only on items that have a meter. Otherwise keep the days part.
    let has_meter = item_id.map(|i| items::get(conn, i, now)).transpose()?.and_then(|it| type_def(&it.module, &it.kind).and_then(|d| d.meter.clone())).is_some();
    let every_meter = if has_meter && t.meter_unit.is_some() { t.every_meter } else { None };
    let dates: Vec<(Option<u32>, Option<u32>)> = if t.dates.is_empty() { vec![(t.month, t.day)] } else { t.dates.iter().map(|(m, d)| (Some(*m), Some(*d))).collect() };
    let mut out = Vec::new();
    for (month, day) in dates {
        let title = if t.dates.is_empty() { t.title.clone() } else { format!("{} ({})", t.title, yearly_on(2001, month.unwrap_or(1), day.unwrap_or(1)).format("%b %-d")) };
        let input = UpkeepInput {
            item_id: item_id.map(String::from),
            module: module.clone(),
            title,
            every_days: t.every_days,
            every_meter,
            month,
            day,
            first_due_on: None,
            lead_days: t.lead_days.unwrap_or(0),
            last_done_on: last_done_on.map(String::from),
            last_done_meter: None,
            max_ladder: t.ladder,
            est_minutes: t.est_minutes,
            notes: t.note.clone(),
        };
        if input.every_days.is_none() && input.every_meter.is_none() && input.month.is_none() {
            return Err(DbError::Invalid("That template needs an item with a meter.".into()));
        }
        out.push(create_full(conn, &input, Some(template_id), t.source.as_deref(), t.confirm_yearly, now)?);
    }
    Ok(out)
}

/// Turns a template off for an item (or the general one). History stays.
pub fn disable_template(conn: &Connection, template_id: &str, item_id: Option<&str>, now: DateTime<Utc>) -> Result<(), DbError> {
    for u in list(conn, None, now)?.into_iter().filter(|u| u.template_id.as_deref() == Some(template_id) && u.item_id.as_deref() == item_id) {
        archive(conn, &u.id)?;
    }
    Ok(())
}

/// Jobs due or overdue today, across all modules that are on.
pub fn due_now(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Upkeep>, DbError> {
    let off = super::modules_off(conn)?;
    Ok(list(conn, None, now)?.into_iter().filter(|u| (u.status == "due" || u.status == "overdue") && !off.contains(&u.module)).collect())
}

/// Total spent on upkeep for an item (service history cost).
pub fn spent_on(conn: &Connection, item_id: &str) -> Result<i64, DbError> {
    Ok(conn.query_row("SELECT COALESCE(SUM(cost_cents), 0) FROM upkeep_log WHERE item_id = ?1", params![item_id], |r| r.get(0))?)
}

pub fn last_log_id(conn: &Connection, id: &str) -> Result<Option<String>, DbError> {
    Ok(conn.query_row("SELECT id FROM upkeep_log WHERE upkeep_id = ?1 ORDER BY created_at DESC LIMIT 1", params![id], |r| r.get(0)).optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{add_reading, save, ItemInput};
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;
    use serde_json::json;

    fn at(y: i32, m: u32, d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, 20, 0, 0).unwrap()
    }
    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn yearly_due_rolls_by_season() {
        // Not done yet this fall.
        assert_eq!(yearly_due(9, 20, None, day(2027, 9, 1)), day(2027, 9, 20));
        // Done on time: next year.
        assert_eq!(yearly_due(9, 20, Some(day(2027, 9, 18)), day(2027, 9, 25)), day(2028, 9, 20));
        // A bit late but not done: still this season.
        assert_eq!(yearly_due(9, 20, Some(day(2026, 9, 20)), day(2027, 10, 5)), day(2027, 9, 20));
        // Missed by months: skip to next year.
        assert_eq!(yearly_due(9, 20, None, day(2027, 12, 30)), day(2028, 9, 20));
        // Jan job seen in December is next month's.
        assert_eq!(yearly_due(1, 15, Some(day(2027, 1, 10)), day(2027, 12, 22)), day(2028, 1, 15));
    }

    #[test]
    fn interval_job_and_done() {
        let c = conn();
        let now = at(2027, 3, 1);
        let u = create(&c, &UpkeepInput { module: "home".into(), title: "Filter".into(), every_days: Some(90), last_done_on: Some("2026-12-15".into()), ..Default::default() }, now).unwrap();
        assert_eq!(u.next_due_on.as_deref(), Some("2027-03-15"));
        assert_eq!(u.status, "ok");
        assert_eq!(u.schedule, "Every 90 days");
        let u = mark_done(&c, &u.id, &DoneInput { cost_cents: Some(1299), ..Default::default() }, now).unwrap();
        assert_eq!(u.next_due_on.as_deref(), Some("2027-05-30"));
        // An unknown last-done date comes due in a week.
        let u2 = create(&c, &UpkeepInput { module: "home".into(), title: "Vent".into(), every_days: Some(365), ..Default::default() }, now).unwrap();
        assert_eq!(u2.days_left, Some(UNKNOWN_LAST_DONE_DAYS));
    }

    #[test]
    fn oil_change_whichever_first() {
        let c = conn();
        let now = at(2027, 3, 1);
        let car = save(&c, None, &ItemInput { module: "vehicles".into(), kind: "vehicle".into(), title: "Truck".into(), data: json!({}).as_object().cloned().unwrap() }, now).unwrap();
        add_reading(&c, &car.id, 60_000.0, "2027-01-01", now).unwrap();
        let jobs = enable_template(&c, "oil_change", Some(&car.id), Some("2027-01-01"), now).unwrap();
        let u = &jobs[0];
        assert_eq!(u.meter_due_at, Some(65_000.0));
        assert_eq!(u.schedule, "Every 5,000 mi or 6 months, whichever first");
        // Turning it on twice doesn't double it.
        assert_eq!(enable_template(&c, "oil_change", Some(&car.id), None, now).unwrap()[0].id, u.id);
        // Drive 100 mi a day: 4,000 mi by Feb 10, so the miles win.
        add_reading(&c, &car.id, 64_000.0, "2027-02-10", now).unwrap();
        let u = get(&c, &u.id, now).unwrap();
        assert_eq!(u.meter_left, Some(1000.0));
        assert_eq!(u.next_due_on.as_deref(), Some("2027-03-11"));
        assert_eq!(u.status, "ok");
        add_reading(&c, &car.id, 65_200.0, "2027-02-28", now).unwrap();
        assert_eq!(get(&c, &u.id, now).unwrap().status, "overdue");
        let u = mark_done(&c, &u.id, &DoneInput { meter: Some(65_300.0), ..Default::default() }, now).unwrap();
        assert_eq!(u.meter_due_at, Some(70_300.0));
        assert_eq!(items::latest_reading(&c, &car.id).unwrap().unwrap().value, 65_300.0);
    }

    #[test]
    fn library_and_quarterly_dates() {
        let c = conn();
        let now = at(2027, 3, 1);
        let jobs = enable_template(&c, "est_taxes", None, None, now).unwrap();
        assert_eq!(jobs.len(), 4);
        assert!(jobs.iter().all(|j| j.needs_confirm));
        let lib = library(&c, now).unwrap();
        let money = lib.iter().find(|g| g.group == "Money").unwrap();
        assert_eq!(money.entries.iter().find(|e| e.template.id == "est_taxes").unwrap().on.len(), 4);
        assert!(enable_template(&c, "oil_change", None, None, now).is_err());
        disable_template(&c, "est_taxes", None, now).unwrap();
        assert!(list(&c, None, now).unwrap().is_empty());
    }
}

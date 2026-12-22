//! Daily chores (Phase 2, first module).
//!
//! A chore is a row in `items` with module 'chores' and type 'chore'.
//! Each chore repeats daily, weekly, or monthly and belongs to a zone
//! (a room or area). Extra fields live in `data` (see `ChoreData`).
//!
//! "No pile-up" (spec): a chore is either done for its current period or
//! not. Missing Monday's dishes does not add a second "dishes" on Tuesday.
//! Periods are the local day, the week (Sunday to Saturday), and the month.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{rewards, timeline};
use crate::db::{ids, settings, DbError};

/// Spec: the 10-minute reset.
pub const RESET_MINUTES: i64 = 10;
/// Used when a chore has no time estimate.
pub const DEFAULT_CHORE_MINUTES: i64 = 5;
/// XP for one chore (spec: rewards, on by default).
pub const CHORE_XP: i64 = 5;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ChoreData {
    pub frequency: Option<Frequency>,
    #[serde(default)]
    pub zone: String,
    /// Weekly chores: 0 = Sunday ... 6 = Saturday. Shows from that day on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<u32>,
    /// Monthly chores: day of month (1 to 28). Shows from that day on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month_day: Option<u32>,
    /// Part of the zone's deeper clean (zone of the week), not the regular list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deep: bool,
    /// Common-area chore that goes on the printable chart for renters.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// Local date it was last done, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_done_on: Option<String>,
    /// The date before that, so "undo" can put it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_done_on: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Chore {
    pub id: String,
    pub title: String,
    pub est_minutes: Option<i64>,
    pub data: ChoreData,
    /// Not done yet in this period, and its day has come.
    pub due: bool,
    /// Done in the current period.
    pub done: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChoreInput {
    pub title: String,
    pub est_minutes: Option<i64>,
    pub frequency: Frequency,
    #[serde(default)]
    pub zone: String,
    pub weekday: Option<u32>,
    pub month_day: Option<u32>,
    #[serde(default)]
    pub deep: bool,
    #[serde(default)]
    pub shared: bool,
}

fn parse_day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// First day of the period that contains `day`.
pub fn period_start(freq: Frequency, day: NaiveDate) -> NaiveDate {
    match freq {
        Frequency::Daily => day,
        Frequency::Weekly => day - Duration::days(day.weekday().num_days_from_sunday() as i64),
        Frequency::Monthly => day.with_day(1).unwrap(),
    }
}

/// Works out `due` and `done` for today.
fn status(d: &ChoreData, today: NaiveDate) -> (bool, bool) {
    let freq = d.frequency.unwrap_or(Frequency::Weekly);
    let start = period_start(freq, today);
    let done = d.last_done_on.as_deref().and_then(parse_day).is_some_and(|l| l >= start);
    // Its day in the period has come (weekly on a set weekday, monthly on a set date).
    let day_reached = match freq {
        Frequency::Daily => true,
        Frequency::Weekly => d.weekday.is_none_or(|w| today.weekday().num_days_from_sunday() >= w),
        Frequency::Monthly => d.month_day.is_none_or(|m| today.day() >= m),
    };
    (!done && day_reached && !d.deep, done)
}

const SELECT: &str = "SELECT id, title, est_minutes, data FROM items
    WHERE module = 'chores' AND type = 'chore' AND archived_at IS NULL AND status != 'archived'";

fn row(r: &Row) -> rusqlite::Result<(String, String, Option<i64>, String)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}

fn to_chore(t: (String, String, Option<i64>, String), today: NaiveDate) -> Chore {
    let data: ChoreData = serde_json::from_str(&t.3).unwrap_or_default();
    let (due, done) = status(&data, today);
    Chore { id: t.0, title: t.1, est_minutes: t.2, data, due, done }
}

/// Every chore, sorted by zone then title, with today's status.
pub fn list(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Chore>, DbError> {
    let today = ids::local_today(now);
    let mut stmt = conn.prepare(&format!("{SELECT} ORDER BY title"))?;
    let rows: Vec<_> = stmt.query_map([], row)?.collect::<Result<_, _>>()?;
    let mut out: Vec<Chore> = rows.into_iter().map(|t| to_chore(t, today)).collect();
    out.sort_by(|a, b| a.data.zone.to_lowercase().cmp(&b.data.zone.to_lowercase()).then(a.title.cmp(&b.title)));
    Ok(out)
}

pub fn get(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<Chore, DbError> {
    let t = conn.query_row(&format!("{SELECT} AND id = ?1"), params![id], row).optional()?.ok_or(DbError::NotFound)?;
    Ok(to_chore(t, ids::local_today(now)))
}

fn validate(c: &ChoreInput) -> Result<(), DbError> {
    if c.title.trim().is_empty() {
        return Err(DbError::Invalid("Name the chore.".into()));
    }
    if matches!(c.est_minutes, Some(m) if m <= 0) {
        return Err(DbError::Invalid("Time must be more than 0 minutes.".into()));
    }
    if matches!(c.weekday, Some(w) if w > 6) {
        return Err(DbError::Invalid("Pick a day of the week.".into()));
    }
    if matches!(c.month_day, Some(d) if !(1..=28).contains(&d)) {
        return Err(DbError::Invalid("Day of month must be 1 to 28.".into()));
    }
    Ok(())
}

fn data_from(c: &ChoreInput, keep: Option<&ChoreData>) -> ChoreData {
    ChoreData {
        frequency: Some(c.frequency),
        zone: c.zone.trim().to_string(),
        weekday: c.weekday.filter(|_| c.frequency == Frequency::Weekly),
        month_day: c.month_day.filter(|_| c.frequency == Frequency::Monthly),
        deep: c.deep,
        shared: c.shared,
        last_done_on: keep.and_then(|k| k.last_done_on.clone()),
        prev_done_on: keep.and_then(|k| k.prev_done_on.clone()),
    }
}

pub fn create(conn: &Connection, c: &ChoreInput) -> Result<Chore, DbError> {
    validate(c)?;
    let id = ids::new_id();
    let now = ids::now_iso();
    conn.execute(
        "INSERT INTO items (id, module, type, title, est_minutes, data, created_at, updated_at)
         VALUES (?1, 'chores', 'chore', ?2, ?3, ?4, ?5, ?5)",
        params![id, c.title.trim(), c.est_minutes, serde_json::to_string(&data_from(c, None))?, now],
    )?;
    get(conn, &id, Utc::now())
}

pub fn update(conn: &Connection, id: &str, c: &ChoreInput) -> Result<Chore, DbError> {
    validate(c)?;
    let old = get(conn, id, Utc::now())?;
    conn.execute(
        "UPDATE items SET title = ?2, est_minutes = ?3, data = ?4, updated_at = ?5 WHERE id = ?1",
        params![id, c.title.trim(), c.est_minutes, serde_json::to_string(&data_from(c, Some(&old.data)))?, ids::now_iso()],
    )?;
    get(conn, id, Utc::now())
}

/// Soft delete (spec hard rule).
pub fn archive(conn: &Connection, id: &str) -> Result<(), DbError> {
    get(conn, id, Utc::now())?;
    let now = ids::now_iso();
    conn.execute("UPDATE items SET status = 'archived', archived_at = ?2, updated_at = ?2 WHERE id = ?1", params![id, now])?;
    Ok(())
}

/// Marks a chore done for today's period, or undoes that.
pub fn set_done(conn: &Connection, id: &str, done: bool, now: DateTime<Utc>) -> Result<Chore, DbError> {
    let mut c = get(conn, id, now)?;
    let today = ids::local_today(now).format("%Y-%m-%d").to_string();
    if done && !c.done {
        c.data.prev_done_on = c.data.last_done_on.take();
        c.data.last_done_on = Some(today);
        timeline::log(conn, Some(id), "chore_done", None)?;
        rewards::award(conn, Some(id), "chore", CHORE_XP)?;
    } else if !done && c.done {
        c.data.last_done_on = c.data.prev_done_on.take();
        timeline::log(conn, Some(id), "chore_undone", None)?;
        rewards::take_back(conn, id, "chore")?;
    }
    conn.execute(
        "UPDATE items SET data = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, serde_json::to_string(&c.data)?, ids::now_iso()],
    )?;
    get(conn, id, now)
}

/// How long a chore takes, for the 10-minute reset.
fn minutes(c: &Chore) -> i64 {
    c.est_minutes.unwrap_or(DEFAULT_CHORE_MINUTES)
}

/// Spec: "Each day the app picks chores that fit 10 minutes."
/// Picks due chores, daily ones first, then the ones waiting longest,
/// and adds each one that still fits in the time left.
pub fn reset_pick(conn: &Connection, budget: i64, now: DateTime<Utc>) -> Result<Vec<Chore>, DbError> {
    let mut due: Vec<Chore> = list(conn, now)?.into_iter().filter(|c| c.due).collect();
    let rank = |c: &Chore| match c.data.frequency {
        Some(Frequency::Daily) => 0,
        Some(Frequency::Weekly) | None => 1,
        Some(Frequency::Monthly) => 2,
    };
    due.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            // Never done counts as the oldest.
            .then(a.data.last_done_on.clone().unwrap_or_default().cmp(&b.data.last_done_on.clone().unwrap_or_default()))
            .then(minutes(a).cmp(&minutes(b)))
    });
    let mut left = budget;
    let mut picked = Vec::new();
    for c in due {
        if minutes(&c) <= left {
            left -= minutes(&c);
            picked.push(c);
        }
    }
    Ok(picked)
}

/// Spec: chore roulette. A random due chore, or any regular chore if none are due.
pub fn roulette(conn: &Connection, now: DateTime<Utc>, seed: u64) -> Result<Option<Chore>, DbError> {
    let all = list(conn, now)?;
    let due: Vec<&Chore> = all.iter().filter(|c| c.due).collect();
    let pool: Vec<&Chore> = if due.is_empty() { all.iter().filter(|c| !c.data.deep).collect() } else { due };
    if pool.is_empty() {
        return Ok(None);
    }
    Ok(Some(pool[(seed % pool.len() as u64) as usize].clone()))
}

/// Zones in a stable order: the saved order first, then any new ones A to Z.
pub fn zones(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut found: Vec<String> = Vec::new();
    for c in list(conn, Utc::now())? {
        let z = c.data.zone.trim().to_string();
        if !z.is_empty() && !found.iter().any(|f| f.eq_ignore_ascii_case(&z)) {
            found.push(z);
        }
    }
    found.sort_by_key(|z| z.to_lowercase());
    Ok(found)
}

#[derive(Debug, Clone, Serialize)]
pub struct ZoneOfWeek {
    pub zone: Option<String>,
    pub chores: Vec<Chore>,
}

/// Spec: "One area gets a deeper clean each week, on rotation."
/// The zone changes every Sunday and walks through the zones in order.
pub fn zone_of_week(conn: &Connection, now: DateTime<Utc>) -> Result<ZoneOfWeek, DbError> {
    let zs = zones(conn)?;
    if zs.is_empty() {
        return Ok(ZoneOfWeek { zone: None, chores: vec![] });
    }
    let week_start = period_start(Frequency::Weekly, ids::local_today(now));
    // Weeks since a fixed Sunday, so the rotation never jumps.
    let epoch = NaiveDate::from_ymd_opt(2026, 1, 4).unwrap();
    let n = ((week_start - epoch).num_days() / 7).rem_euclid(zs.len() as i64) as usize;
    let zone = zs[n].clone();
    let chores = list(conn, now)?.into_iter().filter(|c| c.data.zone.eq_ignore_ascii_case(&zone)).collect();
    Ok(ZoneOfWeek { zone: Some(zone), chores })
}

/// Starter list: (title, how often, zone, minutes, part of the deep clean).
pub const STARTER_CHORES: &[(&str, Frequency, &str, i64, bool)] = &[
    ("Do the dishes", Frequency::Daily, "Kitchen", 10, false),
    ("Wipe counters", Frequency::Daily, "Kitchen", 3, false),
    ("Make the bed", Frequency::Daily, "Bedroom", 2, false),
    ("5-minute tidy", Frequency::Daily, "Living room", 5, false),
    ("Vacuum floors", Frequency::Weekly, "Living room", 15, false),
    ("Clean the bathroom", Frequency::Weekly, "Bathroom", 15, false),
    ("Take out trash and recycling", Frequency::Weekly, "Kitchen", 5, false),
    ("Do laundry", Frequency::Weekly, "Laundry", 10, false),
    ("Change the sheets", Frequency::Weekly, "Bedroom", 10, false),
    ("Mop floors", Frequency::Weekly, "Kitchen", 15, false),
    ("Clean out the fridge", Frequency::Monthly, "Kitchen", 15, false),
    ("Clean the microwave and oven", Frequency::Monthly, "Kitchen", 15, false),
    ("Dust blinds and shelves", Frequency::Monthly, "Living room", 15, false),
    ("Wash shower curtain and bath mats", Frequency::Monthly, "Bathroom", 10, false),
    ("Scrub tub and tile grout", Frequency::Weekly, "Bathroom", 25, true),
    ("Wipe cabinet fronts and handles", Frequency::Weekly, "Kitchen", 15, true),
    ("Vacuum under furniture", Frequency::Weekly, "Living room", 20, true),
    ("Wash pillows and flip mattress", Frequency::Weekly, "Bedroom", 20, true),
];

/// Adds the starter chores once. Safe to call again.
pub fn seed_starters(conn: &Connection) -> Result<usize, DbError> {
    if settings::get(conn, "chores.starters_seeded")?.is_some() {
        return Ok(0);
    }
    for (title, freq, zone, mins, deep) in STARTER_CHORES {
        create(
            conn,
            &ChoreInput {
                title: title.to_string(),
                est_minutes: Some(*mins),
                frequency: *freq,
                zone: zone.to_string(),
                weekday: None,
                month_day: None,
                deep: *deep,
                shared: false,
            },
        )?;
    }
    settings::set(conn, "chores.starters_seeded", &ids::now_iso())?;
    Ok(STARTER_CHORES.len())
}

pub const KEY_TRASH_DAY: &str = "chores.trash_day";
const KEY_TRASH_RULE: &str = "chores.trash_rule";
/// Trash night reminder time, local (7 PM the night before pickup).
pub const TRASH_REMINDER_HOUR: u32 = 19;

/// Spec: "Trash night. Reminder the night before pickup."
/// `pickup` is 0 = Sunday ... 6 = Saturday, or `None` to turn it off.
/// Replaces the old trash rule so there is only ever one.
pub fn set_trash_day(conn: &Connection, pickup: Option<u32>, now: DateTime<Utc>) -> Result<(), DbError> {
    use crate::rules::{store, Action, Rule, Trigger};
    if let Some(old) = settings::get(conn, KEY_TRASH_RULE)?.filter(|s| !s.is_empty()) {
        let _ = store::delete(conn, &old);
    }
    settings::set(conn, KEY_TRASH_RULE, "")?;
    settings::set(conn, KEY_TRASH_DAY, &pickup.map(|d| d.to_string()).unwrap_or_default())?;
    let Some(pickup) = pickup else { return Ok(()) };
    if pickup > 6 {
        return Err(DbError::Invalid("Pick a day of the week.".into()));
    }
    // The night before pickup, at 7 PM, from today on.
    let night = (pickup + 6) % 7;
    let today = ids::local_today(now);
    let ahead = (night as i64 - today.weekday().num_days_from_sunday() as i64).rem_euclid(7);
    let first = crate::scheduler::reminders::local_midnight(today + Duration::days(ahead)) + Duration::hours(TRASH_REMINDER_HOUR as i64);
    let mut actions = serde_json::Map::new();
    actions.insert("text".into(), "Trash night. Take the bins out.".into());
    let rule = Rule {
        name: "Trash night".into(),
        trigger: Trigger::Time { at: Some(ids::to_iso(first)), rrule: Some("FREQ=WEEKLY".into()) },
        conditions: vec![],
        actions: vec![Action::Notify(actions)],
        max_ladder: 2,
    };
    let saved = store::create(conn, "chores", &rule)?;
    settings::set(conn, KEY_TRASH_RULE, &saved.id)
}

pub fn trash_day(conn: &Connection) -> Result<Option<u32>, DbError> {
    Ok(settings::get(conn, KEY_TRASH_DAY)?.and_then(|s| s.parse().ok()))
}

/// Count of chores still due today. Shown on the Today view.
pub fn due_count(conn: &Connection, now: DateTime<Utc>) -> Result<usize, DbError> {
    Ok(list(conn, now)?.iter().filter(|c| c.due).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use chrono::TimeZone;

    /// Noon Anchorage time on a day in October 2026 (Oct 4 is a Sunday).
    fn ak(d: u32) -> DateTime<Utc> {
        ids::USER_TZ.with_ymd_and_hms(2026, 10, d, 12, 0, 0).earliest().unwrap().with_timezone(&Utc)
    }

    fn add(c: &Connection, title: &str, f: Frequency, zone: &str, mins: i64) -> Chore {
        create(
            c,
            &ChoreInput { title: title.into(), est_minutes: Some(mins), frequency: f, zone: zone.into(), weekday: None, month_day: None, deep: false, shared: false },
        )
        .unwrap()
    }

    #[test]
    fn missed_daily_chores_reset_not_stack() {
        let c = test_conn();
        let d = add(&c, "Dishes", Frequency::Daily, "Kitchen", 10);
        set_done(&c, &d.id, true, ak(5)).unwrap();
        assert!(get(&c, &d.id, ak(5)).unwrap().done);
        // Skipped Oct 6 and 7. On Oct 8 it is one chore, due once.
        let all = list(&c, ak(8)).unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].due && !all[0].done);
    }

    #[test]
    fn weekly_and_monthly_periods() {
        let c = test_conn();
        let w = add(&c, "Vacuum", Frequency::Weekly, "Living", 15);
        let m = add(&c, "Fridge", Frequency::Monthly, "Kitchen", 15);
        set_done(&c, &w.id, true, ak(5)).unwrap(); // Monday
        set_done(&c, &m.id, true, ak(5)).unwrap();
        assert!(get(&c, &w.id, ak(10)).unwrap().done); // same week (Saturday)
        assert!(get(&c, &w.id, ak(11)).unwrap().due); // next Sunday
        assert!(get(&c, &m.id, ak(31)).unwrap().done);
        let nov1 = ids::USER_TZ.with_ymd_and_hms(2026, 11, 1, 12, 0, 0).earliest().unwrap().with_timezone(&Utc);
        assert!(get(&c, &m.id, nov1).unwrap().due);
    }

    #[test]
    fn weekday_waits_for_its_day() {
        let c = test_conn();
        let mut input = ChoreInput {
            title: "Mop".into(),
            est_minutes: None,
            frequency: Frequency::Weekly,
            zone: "".into(),
            weekday: Some(3), // Wednesday
            month_day: None,
            deep: false,
            shared: false,
        };
        let ch = create(&c, &input).unwrap();
        assert!(!get(&c, &ch.id, ak(6)).unwrap().due); // Tuesday
        assert!(get(&c, &ch.id, ak(7)).unwrap().due); // Wednesday
        input.weekday = Some(9);
        assert!(update(&c, &ch.id, &input).is_err());
    }

    #[test]
    fn undo_puts_the_old_date_back() {
        let c = test_conn();
        let d = add(&c, "Dishes", Frequency::Daily, "Kitchen", 10);
        set_done(&c, &d.id, true, ak(5)).unwrap();
        set_done(&c, &d.id, true, ak(6)).unwrap();
        let back = set_done(&c, &d.id, false, ak(6)).unwrap();
        assert!(back.due);
        assert_eq!(back.data.last_done_on.as_deref(), Some("2026-10-05"));
        assert_eq!(rewards::total(&c).unwrap(), CHORE_XP);
    }

    #[test]
    fn ten_minute_reset_fits_the_budget() {
        let c = test_conn();
        add(&c, "Dishes", Frequency::Daily, "Kitchen", 6);
        add(&c, "Counters", Frequency::Daily, "Kitchen", 3);
        add(&c, "Vacuum", Frequency::Weekly, "Living", 15);
        add(&c, "Bed", Frequency::Weekly, "Bedroom", 1);
        let picked = reset_pick(&c, RESET_MINUTES, ak(6)).unwrap();
        let total: i64 = picked.iter().map(minutes).sum();
        assert!(total <= RESET_MINUTES);
        let names: Vec<_> = picked.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(names, vec!["Counters", "Dishes", "Bed"]);
    }

    #[test]
    fn zone_rotates_weekly() {
        let c = test_conn();
        add(&c, "A", Frequency::Weekly, "Bathroom", 5);
        add(&c, "B", Frequency::Weekly, "Kitchen", 5);
        add(&c, "C", Frequency::Weekly, "kitchen", 5);
        assert_eq!(zones(&c).unwrap(), vec!["Bathroom", "Kitchen"]);
        let w1 = zone_of_week(&c, ak(5)).unwrap().zone;
        let w2 = zone_of_week(&c, ak(12)).unwrap().zone;
        assert_ne!(w1, w2);
        assert_eq!(zone_of_week(&c, ak(19)).unwrap().zone, w1);
        // Case-insensitive zone match.
        let k = zone_of_week(&c, if w1.as_deref() == Some("Kitchen") { ak(5) } else { ak(12) }).unwrap();
        assert_eq!(k.chores.len(), 2);
    }

    #[test]
    fn trash_night_is_one_rule_the_night_before() {
        let c = test_conn();
        set_trash_day(&c, Some(3), ak(5)).unwrap(); // Wednesday pickup, set on Monday
        set_trash_day(&c, Some(4), ak(5)).unwrap(); // changed to Thursday
        let rules = crate::rules::store::list(&c).unwrap();
        assert_eq!(rules.len(), 1);
        match &rules[0].rule.trigger {
            crate::rules::Trigger::Time { at: Some(at), .. } => {
                // Wednesday Oct 7, 7 PM Anchorage = Oct 8 03:00 UTC.
                assert_eq!(at, "2026-10-08T03:00:00Z");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(trash_day(&c).unwrap(), Some(4));
        set_trash_day(&c, None, ak(5)).unwrap();
        assert!(crate::rules::store::list(&c).unwrap().is_empty());
    }

    #[test]
    fn starters_seed_once_and_roulette() {
        let c = test_conn();
        assert_eq!(seed_starters(&c).unwrap(), STARTER_CHORES.len());
        assert_eq!(seed_starters(&c).unwrap(), 0);
        let pick = roulette(&c, ak(6), 7).unwrap().unwrap();
        assert!(pick.due);
        assert!(!pick.data.deep);
    }
}

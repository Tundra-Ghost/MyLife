//! Health: meds (dose times, pill count, refill alerts) and a daily
//! check-in (sleep, energy, water).
//!
//! Private. Health data never goes to the AI and never into logs.

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

use super::{date, items, ymd};
use crate::db::ids::{self, USER_TZ};
use crate::db::DbError;

/// Spec: "Medication count drops below 7 days" makes a refill task.
pub const REFILL_DAYS: f64 = 7.0;

#[derive(Debug, Clone, Serialize)]
pub struct MedStatus {
    pub id: String,
    pub title: String,
    pub dose: Option<String>,
    pub times: Vec<String>,
    pub pills_now: Option<f64>,
    pub days_left: Option<f64>,
    pub refill_soon: bool,
    /// Doses taken today, by time.
    pub taken_today: Vec<String>,
    pub pharmacy: Option<String>,
    pub pharmacy_phone: Option<String>,
}

/// Reads "8:00, 20:00", "8am, 8:30 pm" into 24-hour times.
pub fn parse_times(s: &str) -> Vec<NaiveTime> {
    let mut out: Vec<NaiveTime> = s
        .split([',', ';'])
        .filter_map(|p| {
            let p = p.trim().to_ascii_lowercase().replace(' ', "");
            if p.is_empty() {
                return None;
            }
            let (body, pm, am) = if let Some(b) = p.strip_suffix("pm") { (b.to_string(), true, false) } else if let Some(b) = p.strip_suffix("am") { (b.to_string(), false, true) } else { (p.clone(), false, false) };
            let (h, m) = match body.split_once(':') {
                Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
                None => (body.parse::<u32>().ok()?, 0),
            };
            let h = match (pm, am, h) {
                (true, _, 12) => 12,
                (true, _, h) => h + 12,
                (_, true, 12) => 0,
                (_, _, h) => h,
            };
            NaiveTime::from_hms_opt(h, m, 0)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn hhmm(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

/// "8:00 AM".
pub fn clock(t: NaiveTime) -> String {
    t.format("%-I:%M %p").to_string()
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

/// Pills left today, counting down from the day the count was typed in.
pub fn pills_now(data: &Value, today: NaiveDate) -> Option<f64> {
    let left = num(data, "pills_left")?;
    let per_day = num(data, "per_day").filter(|p| *p > 0.0);
    let as_of = data.get("pills_as_of").and_then(|v| v.as_str()).and_then(date).unwrap_or(today);
    let used = per_day.map_or(0.0, |p| p * (today - as_of).num_days().max(0) as f64);
    Some((left - used).max(0.0))
}

pub fn meds(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<MedStatus>, DbError> {
    let today = ids::local_today(now);
    let taken = doses_on(conn, today)?;
    Ok(items::list(conn, "health", Some("med"), false, now)?
        .into_iter()
        .map(|m| {
            let pills = pills_now(&m.data, today);
            let per_day = num(&m.data, "per_day").filter(|p| *p > 0.0);
            let days_left = match (pills, per_day) {
                (Some(p), Some(d)) => Some((p / d * 10.0).floor() / 10.0),
                _ => None,
            };
            let s = |k: &str| m.data.get(k).and_then(|v| v.as_str()).map(String::from);
            MedStatus {
                times: parse_times(&s("times").unwrap_or_default()).into_iter().map(hhmm).collect(),
                taken_today: taken.iter().filter(|(id, _)| id == &m.id).map(|(_, t)| t.clone()).collect(),
                pills_now: pills,
                days_left,
                refill_soon: days_left.is_some_and(|d| d < REFILL_DAYS),
                dose: s("dose"),
                pharmacy: s("pharmacy"),
                pharmacy_phone: s("pharmacy_phone"),
                id: m.id,
                title: m.title,
            }
        })
        .collect())
}

fn doses_on(conn: &Connection, d: NaiveDate) -> Result<Vec<(String, String)>, DbError> {
    let mut stmt = conn.prepare("SELECT item_id, note FROM life_logs WHERE kind = 'dose' AND on_date = ?1")?;
    let out = stmt.query_map(params![ymd(d)], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?.collect::<Result<_, _>>()?;
    Ok(out)
}

/// Logs a dose as taken. Taking it twice is a no-op.
pub fn take_dose(conn: &Connection, med_id: &str, time: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    items::get(conn, med_id, now)?;
    let today = ymd(ids::local_today(now));
    conn.execute(
        "INSERT OR IGNORE INTO life_logs (id, kind, item_id, on_date, value, note, created_at) VALUES (?1, 'dose', ?2, ?3, 1, ?4, ?5)",
        params![ids::new_id(), med_id, today, time, ids::now_iso()],
    )?;
    super::close_alerts(conn, &format!("dose:{med_id}:{today}:{time}"))?;
    Ok(())
}

pub fn untake_dose(conn: &Connection, med_id: &str, time: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ymd(ids::local_today(now));
    conn.execute("DELETE FROM life_logs WHERE kind = 'dose' AND item_id = ?1 AND on_date = ?2 AND note = ?3", params![med_id, today, time])?;
    Ok(())
}

/// Adds pills from a refill to today's count.
pub fn refilled(conn: &Connection, med_id: &str, added: f64, now: DateTime<Utc>) -> Result<items::LifeItem, DbError> {
    if !added.is_finite() || added <= 0.0 {
        return Err(DbError::Invalid("How many pills did you get?".into()));
    }
    let med = items::get(conn, med_id, now)?;
    let current = pills_now(&med.data, ids::local_today(now)).unwrap_or(0.0);
    let item = items::set_field(conn, med_id, "pills_left", json!(current + added), now)?;
    super::close_alerts(conn, &format!("refill:{med_id}:"))?;
    Ok(item)
}

/// Makes today's dose reminders and any refill task. Runs from the agent.
pub fn run(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ids::local_today(now);
    for m in meds(conn, now)? {
        for t in &m.times {
            if m.taken_today.contains(t) {
                continue;
            }
            let Some(time) = NaiveTime::parse_from_str(t, "%H:%M").ok() else { continue };
            let Some(at) = USER_TZ.from_local_datetime(&today.and_time(time)).earliest().map(|d| d.with_timezone(&Utc)) else { continue };
            // Don't make reminders for doses more than 2 hours past.
            if at < now - Duration::hours(2) {
                continue;
            }
            let title = match &m.dose {
                Some(d) => format!("Take {} ({d})", m.title),
                None => format!("Take {}", m.title),
            };
            // Meds are urgent: they keep their time even in quiet hours.
            super::alert_once(conn, &format!("dose:{}:{}:{t}", m.id, ymd(today)), &title, at, 3, true, Some(&m.id))?;
        }
        if m.refill_soon {
            let item = items::get(conn, &m.id, now)?;
            let as_of = item.data.get("pills_as_of").and_then(|v| v.as_str()).unwrap_or("start").to_string();
            let key = format!("refill:{}:{as_of}", m.id);
            if super::mark_seen(conn, &key)? {
                let mut title = format!("Request refill: {}", m.title);
                if let Some(p) = &m.pharmacy_phone {
                    title.push_str(&format!(" (call {p})"));
                }
                crate::modules::tasks::create(
                    conn,
                    &crate::modules::tasks::NewTask {
                        title,
                        energy: Some(crate::modules::tasks::Energy::Low),
                        est_minutes: Some(5),
                        data: crate::modules::tasks::TaskData { due_on: Some(ymd(today)), ..Default::default() },
                    },
                )?;
            }
        }
    }
    Ok(())
}

// ---------- Daily check-in ----------

#[derive(Debug, Clone, Serialize)]
pub struct CheckIn {
    pub on: String,
    pub sleep: Option<f64>,
    pub energy: Option<f64>,
    pub water: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckInSummary {
    pub days: Vec<CheckIn>,
    /// Average energy after 7+ hours of sleep, and after less.
    pub energy_rested: Option<f64>,
    pub energy_short: Option<f64>,
}

const CHECKIN_KINDS: [&str; 3] = ["sleep", "energy", "water"];

pub fn set_checkin(conn: &Connection, on: &str, kind: &str, value: Option<f64>) -> Result<(), DbError> {
    if !CHECKIN_KINDS.contains(&kind) {
        return Err(DbError::Invalid("Unknown check-in.".into()));
    }
    let d = date(on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    let ok = match (kind, value) {
        (_, None) => true,
        ("sleep", Some(v)) => (0.0..=24.0).contains(&v),
        ("energy", Some(v)) => (1.0..=5.0).contains(&v),
        (_, Some(v)) => (0.0..=50.0).contains(&v),
    };
    if !ok {
        return Err(DbError::Invalid("That number is out of range.".into()));
    }
    conn.execute("DELETE FROM life_logs WHERE kind = ?1 AND item_id IS NULL AND on_date = ?2", params![kind, ymd(d)])?;
    if let Some(v) = value {
        conn.execute(
            "INSERT INTO life_logs (id, kind, item_id, on_date, value, created_at) VALUES (?1, ?2, NULL, ?3, ?4, ?5)",
            params![ids::new_id(), kind, ymd(d), v, ids::now_iso()],
        )?;
    }
    Ok(())
}

fn avg(v: &[f64]) -> Option<f64> {
    if v.is_empty() { None } else { Some((v.iter().sum::<f64>() / v.len() as f64 * 10.0).round() / 10.0) }
}

pub fn checkins(conn: &Connection, days: i64, now: DateTime<Utc>) -> Result<CheckInSummary, DbError> {
    let today = ids::local_today(now);
    let mut out = Vec::new();
    for i in 0..days {
        let d = today - Duration::days(i);
        let get = |k: &str| -> Result<Option<f64>, DbError> {
            Ok(conn
                .query_row("SELECT value FROM life_logs WHERE kind = ?1 AND item_id IS NULL AND on_date = ?2", params![k, ymd(d)], |r| r.get(0))
                .optional()?)
        };
        out.push(CheckIn { on: ymd(d), sleep: get("sleep")?, energy: get("energy")?, water: get("water")? });
    }
    let rested: Vec<f64> = out.iter().filter(|c| c.sleep.is_some_and(|s| s >= 7.0)).filter_map(|c| c.energy).collect();
    let short: Vec<f64> = out.iter().filter(|c| c.sleep.is_some_and(|s| s < 7.0)).filter_map(|c| c.energy).collect();
    Ok(CheckInSummary { days: out, energy_rested: avg(&rested), energy_short: avg(&short) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;

    fn now() -> DateTime<Utc> {
        // 7 AM Anchorage on Mar 10, 2027.
        Utc.with_ymd_and_hms(2027, 3, 10, 15, 0, 0).unwrap()
    }

    #[test]
    fn times_parse() {
        let t = parse_times("8:00, 8pm; 12am, 7:30 AM, 8:00");
        let s: Vec<String> = t.into_iter().map(hhmm).collect();
        assert_eq!(s, vec!["00:00", "07:30", "08:00", "20:00"]);
    }

    #[test]
    fn pills_count_down_and_refill_task() {
        let c = conn();
        let earlier = now() - Duration::days(20);
        let m = save(&c, None, &ItemInput { module: "health".into(), kind: "med".into(), title: "Vitamin D".into(), data: json!({"per_day": 2, "pills_left": 50, "times": "8:00, 20:00"}).as_object().cloned().unwrap() }, earlier).unwrap();
        let list = meds(&c, now()).unwrap();
        assert_eq!(list[0].pills_now, Some(10.0));
        assert_eq!(list[0].days_left, Some(5.0));
        assert!(list[0].refill_soon);
        run(&c, now()).unwrap();
        run(&c, now()).unwrap();
        let tasks: i64 = c.query_row("SELECT count(*) FROM items WHERE module = 'tasks' AND title LIKE 'Request refill%'", [], |r| r.get(0)).unwrap();
        assert_eq!(tasks, 1);
        // Two dose reminders today.
        let n: i64 = c.query_row("SELECT count(*) FROM reminders WHERE item_id = ?1", params![m.id], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
        take_dose(&c, &m.id, "08:00", now()).unwrap();
        assert_eq!(meds(&c, now()).unwrap()[0].taken_today, vec!["08:00"]);
        refilled(&c, &m.id, 60.0, now()).unwrap();
        assert_eq!(meds(&c, now()).unwrap()[0].pills_now, Some(70.0));
    }

    #[test]
    fn checkin_links_sleep_and_energy() {
        let c = conn();
        set_checkin(&c, "2027-03-10", "sleep", Some(8.0)).unwrap();
        set_checkin(&c, "2027-03-10", "energy", Some(4.0)).unwrap();
        set_checkin(&c, "2027-03-09", "sleep", Some(5.0)).unwrap();
        set_checkin(&c, "2027-03-09", "energy", Some(2.0)).unwrap();
        assert!(set_checkin(&c, "2027-03-09", "energy", Some(9.0)).is_err());
        let s = checkins(&c, 14, now()).unwrap();
        assert_eq!(s.energy_rested, Some(4.0));
        assert_eq!(s.energy_short, Some(2.0));
    }
}

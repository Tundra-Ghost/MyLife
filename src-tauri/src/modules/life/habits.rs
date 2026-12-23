//! Habits (daily checks and streaks) and study time on skills.

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc, Weekday};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::{date, items, ymd};
use crate::db::ids::{self, USER_TZ};
use crate::db::DbError;
use crate::modules::rewards;

pub const HABIT_XP: i64 = 5;

#[derive(Debug, Clone, Serialize)]
pub struct HabitDay {
    pub on: String,
    pub scheduled: bool,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Habit {
    pub id: String,
    pub title: String,
    pub days: String,
    pub goal: Option<String>,
    pub streak: u32,
    pub done_today: bool,
    pub due_today: bool,
    /// Last 7 days, oldest first.
    pub week: Vec<HabitDay>,
}

/// True when the habit is meant for this day. "3 times a week" counts any day.
pub fn scheduled(days: &str, d: NaiveDate) -> bool {
    let weekend = matches!(d.weekday(), Weekday::Sat | Weekday::Sun);
    match days {
        "Weekdays" => !weekend,
        "Weekends" => weekend,
        _ => true,
    }
}

fn done_on(conn: &Connection, id: &str, d: NaiveDate) -> Result<bool, DbError> {
    Ok(conn
        .query_row("SELECT 1 FROM life_logs WHERE kind = 'habit' AND item_id = ?1 AND on_date = ?2", params![id, ymd(d)], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Days in a row. Today doesn't break a streak until it is over.
/// For "3 times a week", the streak counts weeks (Mon to Sun) with 3+ checks.
pub fn streak(conn: &Connection, id: &str, days: &str, today: NaiveDate) -> Result<u32, DbError> {
    let mut n = 0;
    if days == "3 times a week" {
        let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
        for w in 0..520 {
            let start = monday - Duration::weeks(w);
            let mut count = 0;
            for i in 0..7 {
                if done_on(conn, id, start + Duration::days(i))? {
                    count += 1;
                }
            }
            if count >= 3 {
                n += 1;
            } else if w > 0 {
                break;
            }
        }
        return Ok(n);
    }
    let mut d = today;
    if !done_on(conn, id, today)? {
        d = today - Duration::days(1);
    }
    for _ in 0..3650 {
        if scheduled(days, d) {
            if done_on(conn, id, d)? {
                n += 1;
            } else {
                break;
            }
        }
        d -= Duration::days(1);
    }
    Ok(n)
}

pub fn list(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Habit>, DbError> {
    let today = ids::local_today(now);
    let mut out = Vec::new();
    for h in items::list(conn, "goals", Some("habit"), false, now)? {
        let days = h.data.get("days").and_then(|v| v.as_str()).unwrap_or("Every day").to_string();
        let mut week = Vec::new();
        for i in (0..7).rev() {
            let d = today - Duration::days(i);
            week.push(HabitDay { on: ymd(d), scheduled: scheduled(&days, d), done: done_on(conn, &h.id, d)? });
        }
        out.push(Habit {
            streak: streak(conn, &h.id, &days, today)?,
            done_today: done_on(conn, &h.id, today)?,
            due_today: scheduled(&days, today),
            goal: h.data.get("goal").and_then(|v| v.as_str()).map(String::from),
            week,
            days,
            id: h.id,
            title: h.title,
        });
    }
    Ok(out)
}

/// Checks or unchecks a habit for a day (today or the last 7 days).
pub fn check(conn: &Connection, id: &str, on: &str, done: bool, now: DateTime<Utc>) -> Result<(), DbError> {
    let h = items::get(conn, id, now)?;
    if h.kind != "habit" {
        return Err(DbError::NotFound);
    }
    let d = date(on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    let today = ids::local_today(now);
    if d > today || d < today - Duration::days(7) {
        return Err(DbError::Invalid("You can check the last 7 days.".into()));
    }
    let source = format!("habit:{}", ymd(d));
    if done {
        let n = conn.execute(
            "INSERT OR IGNORE INTO life_logs (id, kind, item_id, on_date, value, created_at) VALUES (?1, 'habit', ?2, ?3, 1, ?4)",
            params![ids::new_id(), id, ymd(d), ids::now_iso()],
        )?;
        if n > 0 {
            rewards::award(conn, Some(id), &source, HABIT_XP)?;
        }
        super::close_alerts(conn, &format!("habit:{id}:{}", ymd(d)))?;
    } else {
        conn.execute("DELETE FROM life_logs WHERE kind = 'habit' AND item_id = ?1 AND on_date = ?2", params![id, ymd(d)])?;
        rewards::take_back(conn, id, &source)?;
    }
    Ok(())
}

/// Habit reminders at their "remind at" time, if not done yet.
pub fn run(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ids::local_today(now);
    for h in items::list(conn, "goals", Some("habit"), false, now)? {
        let days = h.data.get("days").and_then(|v| v.as_str()).unwrap_or("Every day");
        if !scheduled(days, today) || done_on(conn, &h.id, today)? {
            continue;
        }
        let Some(t) = h.data.get("remind_at").and_then(|v| v.as_str()).and_then(|s| super::health::parse_times(s).into_iter().next()) else { continue };
        let Some(at) = USER_TZ.from_local_datetime(&today.and_time(t)).earliest().map(|d| d.with_timezone(&Utc)) else { continue };
        if at < now - Duration::hours(3) {
            continue;
        }
        super::alert_once(conn, &format!("habit:{}:{}", h.id, ymd(today)), &format!("Habit: {}", h.title), at, 2, false, Some(&h.id))?;
    }
    Ok(())
}

// ---------- Study time ----------

#[derive(Debug, Clone, Serialize)]
pub struct Study {
    pub id: String,
    pub title: String,
    pub minutes_week: i64,
    pub goal_minutes_week: Option<i64>,
    pub minutes_total: i64,
    /// Days in a row with any study.
    pub streak: u32,
}

pub fn log_study(conn: &Connection, skill_id: &str, minutes: i64, on: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    items::get(conn, skill_id, now)?;
    if !(1..=1440).contains(&minutes) {
        return Err(DbError::Invalid("Minutes must be 1 to 1,440.".into()));
    }
    let d = date(on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    let existing: Option<String> = conn
        .query_row("SELECT id FROM life_logs WHERE kind = 'study' AND item_id = ?1 AND on_date = ?2", params![skill_id, ymd(d)], |r| r.get(0))
        .optional()?;
    match existing {
        Some(id) => conn.execute("UPDATE life_logs SET value = value + ?2 WHERE id = ?1", params![id, minutes as f64])?,
        None => conn.execute(
            "INSERT INTO life_logs (id, kind, item_id, on_date, value, created_at) VALUES (?1, 'study', ?2, ?3, ?4, ?5)",
            params![ids::new_id(), skill_id, ymd(d), minutes as f64, ids::now_iso()],
        )?,
    };
    Ok(())
}

pub fn study(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Study>, DbError> {
    let today = ids::local_today(now);
    let week_start = ymd(today - Duration::days(6));
    let mut out = Vec::new();
    for s in items::list(conn, "career", Some("skill"), false, now)? {
        let sum = |since: &str| -> Result<i64, DbError> {
            Ok(conn.query_row(
                "SELECT COALESCE(SUM(value), 0) FROM life_logs WHERE kind = 'study' AND item_id = ?1 AND on_date >= ?2",
                params![s.id, since],
                |r| r.get::<_, f64>(0),
            )? as i64)
        };
        let mut streak = 0;
        let mut d = today;
        let has = |d: NaiveDate| -> Result<bool, DbError> {
            Ok(conn.query_row("SELECT 1 FROM life_logs WHERE kind = 'study' AND item_id = ?1 AND on_date = ?2", params![s.id, ymd(d)], |_| Ok(())).optional()?.is_some())
        };
        if !has(today)? {
            d = today - Duration::days(1);
        }
        while has(d)? && streak < 3650 {
            streak += 1;
            d -= Duration::days(1);
        }
        out.push(Study {
            minutes_week: sum(&week_start)?,
            minutes_total: sum("0000-00-00")?,
            goal_minutes_week: s.data.get("goal_minutes_week").and_then(|v| v.as_f64()).map(|v| v as i64),
            streak,
            id: s.id,
            title: s.title,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;
    use serde_json::json;

    #[test]
    fn habit_streaks() {
        let c = conn();
        // Wed Mar 10, 2027, noon local.
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let h = save(&c, None, &ItemInput { module: "goals".into(), kind: "habit".into(), title: "Duolingo".into(), data: json!({"days": "Weekdays"}).as_object().cloned().unwrap() }, now).unwrap();
        for d in ["2027-03-05", "2027-03-08", "2027-03-09"] {
            check(&c, &h.id, d, true, now).unwrap();
        }
        // Fri, (weekend skipped), Mon, Tue. Today not done yet: still 3.
        assert_eq!(list(&c, now).unwrap()[0].streak, 3);
        check(&c, &h.id, "2027-03-10", true, now).unwrap();
        assert_eq!(list(&c, now).unwrap()[0].streak, 4);
        assert!(check(&c, &h.id, "2027-02-01", true, now).is_err());
        check(&c, &h.id, "2027-03-10", false, now).unwrap();
        assert_eq!(list(&c, now).unwrap()[0].streak, 3);
    }

    #[test]
    fn study_adds_up() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let s = save(&c, None, &ItemInput { module: "career".into(), kind: "skill".into(), title: "Spanish".into(), data: Default::default() }, now).unwrap();
        log_study(&c, &s.id, 20, "2027-03-10", now).unwrap();
        log_study(&c, &s.id, 15, "2027-03-10", now).unwrap();
        log_study(&c, &s.id, 30, "2027-03-09", now).unwrap();
        let st = &study(&c, now).unwrap()[0];
        assert_eq!(st.minutes_week, 65);
        assert_eq!(st.streak, 2);
    }
}

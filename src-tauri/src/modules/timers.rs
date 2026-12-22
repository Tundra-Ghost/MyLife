//! Timers: "start the washer, tap one button, get a reminder to move it."
//!
//! A timer is a reminder with `kind = 'timer'`. It is urgent, because you
//! started it yourself, so it rings even in quiet hours. It climbs to
//! level 3, so it keeps asking until you tap Done.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::db::{ids, DbError};
use crate::scheduler::reminders::{self, NewReminder, Reminder};

/// Preset timers (spec: laundry and dishwasher). Minutes are editable in the UI.
pub const PRESETS: &[(&str, i64)] = &[("Move laundry to the dryer", 45), ("Take laundry out of the dryer", 60), ("Empty the dishwasher", 120)];

#[derive(Debug, Serialize)]
pub struct Timer {
    pub id: String,
    pub title: String,
    pub fire_at: String,
}

pub fn start(conn: &Connection, title: &str, minutes: i64, now: DateTime<Utc>) -> Result<Reminder, DbError> {
    if title.trim().is_empty() {
        return Err(DbError::Invalid("Name the timer.".into()));
    }
    if !(1..=24 * 60).contains(&minutes) {
        return Err(DbError::Invalid("Timer must be 1 minute to 24 hours.".into()));
    }
    let r = reminders::create(
        conn,
        &NewReminder { rule_id: None, item_id: None, title: title.trim(), fire_at: now + Duration::minutes(minutes), max_ladder: 3, urgent: true },
    )?;
    conn.execute("UPDATE reminders SET kind = 'timer' WHERE id = ?1", params![r.id])?;
    Ok(r)
}

/// Timers still counting down.
pub fn running(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Timer>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, title, fire_at FROM reminders WHERE kind = 'timer' AND state = 'pending' AND fire_at > ?1 ORDER BY fire_at",
    )?;
    let rows = stmt.query_map(params![ids::to_iso(now)], |r| Ok(Timer { id: r.get(0)?, title: r.get(1)?, fire_at: r.get(2)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn cancel(conn: &Connection, id: &str) -> Result<(), DbError> {
    reminders::set_state(conn, id, "dismissed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;

    #[test]
    fn timer_runs_then_rings() {
        let c = test_conn();
        let now = Utc::now();
        let r = start(&c, "Move laundry", 45, now).unwrap();
        assert_eq!(running(&c, now).unwrap().len(), 1);
        assert!(r.urgent);
        let later = now + Duration::minutes(46);
        assert!(running(&c, later).unwrap().is_empty());
        assert_eq!(reminders::active(&c, later).unwrap().len(), 1);
        assert!(start(&c, "x", 0, now).is_err());
        cancel(&c, &r.id).unwrap();
        assert!(reminders::active(&c, later).unwrap().is_empty());
    }
}

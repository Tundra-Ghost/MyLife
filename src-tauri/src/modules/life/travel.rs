//! Travel: away mode. While a trip with away mode is on, chores and gym
//! reminders pause and home upkeep waits until you're back.

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use super::{date, items};
use crate::db::{ids, DbError};

#[derive(Debug, Clone, Serialize)]
pub struct Away {
    pub trip_id: String,
    pub title: String,
    pub back_on: String,
}

/// The trip you're on now with away mode, if any.
pub fn away_now(conn: &Connection, now: DateTime<Utc>) -> Result<Option<Away>, DbError> {
    let today = ids::local_today(now);
    for t in items::list(conn, "travel", Some("trip"), false, now)? {
        if !t.data.get("away_mode").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let start = t.data.get("starts_on").and_then(|v| v.as_str()).and_then(date);
        let end = t.data.get("ends_on").and_then(|v| v.as_str()).and_then(date);
        if let (Some(s), Some(e)) = (start, end) {
            if s <= today && today <= e {
                return Ok(Some(Away { trip_id: t.id, title: t.title, back_on: super::ymd(e) }));
            }
        }
    }
    Ok(None)
}

/// Modules whose upkeep waits while you're away.
pub const WAITS_WHILE_AWAY: [&str; 1] = ["home"];

/// While away, chores and gym reminders that come due are set aside.
/// Runs every tick, before reminders are shown. Returns how many.
pub fn sweep(conn: &Connection, now: DateTime<Utc>) -> Result<usize, DbError> {
    if away_now(conn, now)?.is_none() {
        return Ok(0);
    }
    let n = conn.execute(
        "UPDATE reminders SET state = 'dismissed', updated_at = ?2
         WHERE state IN ('pending','fired','snoozed') AND fire_at <= ?1
           AND (rule_id IN (SELECT id FROM rules WHERE module IN ('chores','gym'))
                OR item_id IN (SELECT id FROM items WHERE module IN ('chores','gym')))",
        params![ids::to_iso(now), ids::now_iso()],
    )?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;
    use serde_json::json;

    #[test]
    fn away_mode_window() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        save(&c, None, &ItemInput { module: "travel".into(), kind: "trip".into(), title: "Hawaii".into(), data: json!({"starts_on": "2027-03-08", "ends_on": "2027-03-15", "away_mode": true}).as_object().cloned().unwrap() }, now).unwrap();
        assert_eq!(away_now(&c, now).unwrap().unwrap().back_on, "2027-03-15");
        let later = Utc.with_ymd_and_hms(2027, 3, 20, 21, 0, 0).unwrap();
        assert!(away_now(&c, later).unwrap().is_none());
    }
}

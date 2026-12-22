//! Rewards: XP for finished things, levels, and wins (spec: ADHD support).
//!
//! On by default. Turning rewards off hides them in the UI; XP is still
//! counted so nothing is lost if they are turned back on.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::db::{ids, settings, DbError};

pub const KEY_ENABLED: &str = "rewards.enabled";
/// XP needed per level. Flat, so progress always feels close.
pub const XP_PER_LEVEL: i64 = 100;

pub fn award(conn: &Connection, item_id: Option<&str>, source: &str, points: i64) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO xp_log (id, item_id, source, points, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ids::new_id(), item_id, source, points, ids::now_iso()],
    )?;
    Ok(())
}

/// Removes the newest award for an item, when a "done" is undone.
pub fn take_back(conn: &Connection, item_id: &str, source: &str) -> Result<(), DbError> {
    conn.execute(
        "DELETE FROM xp_log WHERE id = (SELECT id FROM xp_log WHERE item_id = ?1 AND source = ?2 ORDER BY at DESC, id DESC LIMIT 1)",
        params![item_id, source],
    )?;
    Ok(())
}

pub fn total(conn: &Connection) -> Result<i64, DbError> {
    Ok(conn.query_row("SELECT coalesce(sum(points), 0) FROM xp_log", [], |r| r.get(0))?)
}

#[derive(Debug, Serialize)]
pub struct Rewards {
    pub enabled: bool,
    pub total_xp: i64,
    pub level: i64,
    /// XP inside the current level, 0 to 99.
    pub level_xp: i64,
    pub today_xp: i64,
    pub week_xp: i64,
    /// Finished things in the last 30 days, by source.
    pub month_wins: Vec<(String, i64)>,
}

pub fn summary(conn: &Connection, now: DateTime<Utc>) -> Result<Rewards, DbError> {
    let total = total(conn)?;
    let since = |d: Duration| -> Result<i64, DbError> {
        Ok(conn.query_row("SELECT coalesce(sum(points), 0) FROM xp_log WHERE at >= ?1", params![ids::to_iso(now - d)], |r| r.get(0))?)
    };
    let day_start = crate::scheduler::reminders::local_midnight(ids::local_today(now));
    let today_xp: i64 =
        conn.query_row("SELECT coalesce(sum(points), 0) FROM xp_log WHERE at >= ?1", params![ids::to_iso(day_start)], |r| r.get(0))?;
    let mut stmt = conn.prepare("SELECT source, count(*) FROM xp_log WHERE at >= ?1 GROUP BY source ORDER BY count(*) DESC")?;
    let month_wins = stmt
        .query_map(params![ids::to_iso(now - Duration::days(30))], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(Rewards {
        enabled: settings::get(conn, KEY_ENABLED)?.as_deref() != Some("0"),
        total_xp: total,
        level: total / XP_PER_LEVEL + 1,
        level_xp: total % XP_PER_LEVEL,
        today_xp,
        week_xp: since(Duration::days(7))?,
        month_wins,
    })
}

pub fn set_enabled(conn: &Connection, on: bool) -> Result<(), DbError> {
    settings::set(conn, KEY_ENABLED, if on { "1" } else { "0" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;

    #[test]
    fn award_take_back_and_levels() {
        let c = test_conn();
        for _ in 0..21 {
            award(&c, Some("a"), "chore", 5).unwrap();
        }
        take_back(&c, "a", "chore").unwrap();
        let s = summary(&c, Utc::now()).unwrap();
        assert_eq!(s.total_xp, 100);
        assert_eq!(s.level, 2);
        assert_eq!(s.level_xp, 0);
        assert!(s.enabled);
        set_enabled(&c, false).unwrap();
        assert!(!summary(&c, Utc::now()).unwrap().enabled);
    }
}

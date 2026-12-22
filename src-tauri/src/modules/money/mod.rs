//! Money (Phase 2, module 3): accounts, debts, bills, transactions,
//! budgets, subscriptions, savings goals, the 72-hour wish list,
//! safe-to-spend, and the debt-free tracker.
//!
//! Hard rules from the spec, kept everywhere in here:
//! - Money is integer cents (i64). APR is basis points. No floats for money.
//! - Dates the user sees are local (Anchorage) `YYYY-MM-DD`.
//! - Never log amounts, merchants, or account numbers.

pub mod accounts;
pub mod alerts;
pub mod bills;
pub mod csv;
pub mod goals;
pub mod payoff;
pub mod plan;
pub mod safe;
pub mod subs;
pub mod txns;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::db::{ids, DbError};
use crate::scheduler;
use crate::scheduler::reminders::{self, NewReminder};

pub use payoff::dollars;

/// Parses a local `YYYY-MM-DD`.
pub fn date(s: &str) -> Result<NaiveDate, DbError> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| DbError::Invalid(format!("Bad date: {s}")))
}

pub fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// "Wed, Dec 30" for reminder text.
pub fn short_date(d: NaiveDate) -> String {
    d.format("%a, %b %-d").to_string()
}

/// A monthly RRULE on day `day`. Days 29 to 31 fall back to the month's
/// last day in short months (BYSETPOS=-1 picks the latest day that exists).
pub fn monthly_rrule(day: u32) -> String {
    let day = day.clamp(1, 31);
    if day <= 28 {
        format!("FREQ=MONTHLY;BYMONTHDAY={day}")
    } else {
        let days: Vec<String> = (28..=day).map(|d| d.to_string()).collect();
        format!("FREQ=MONTHLY;BYMONTHDAY={};BYSETPOS=-1", days.join(","))
    }
}

/// Dates an RRULE hits from `from` to `to` (both inclusive), counting from `first`.
pub fn dates_between(rrule: &str, first: NaiveDate, from: NaiveDate, to: NaiveDate) -> Vec<NaiveDate> {
    let start = reminders::local_midnight(first);
    let mut out = Vec::new();
    // Our rules are built from the first due date, so it is always a hit.
    if first >= from && first <= to {
        out.push(first);
    }
    let mut after = reminders::local_midnight(from.max(first)) - chrono::Duration::seconds(1);
    for _ in 0..400 {
        match scheduler::next_after(rrule, start, after) {
            Ok(Some(t)) => {
                let d = ids::local_today(t);
                if d > to {
                    break;
                }
                if !out.contains(&d) {
                    out.push(d);
                }
                after = t;
            }
            _ => break,
        }
    }
    out.sort();
    out
}

/// The first day of `d`'s month.
pub fn month_first(d: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap()
}

/// Raises a reminder once per `key`. Returns true if it was new.
pub fn alert_once(conn: &Connection, key: &str, title: &str, fire_at: DateTime<Utc>, max_ladder: u8, urgent: bool, item_id: Option<&str>) -> Result<bool, DbError> {
    let seen: Option<String> = conn.query_row("SELECT key FROM money_alerts WHERE key = ?1", params![key], |r| r.get(0)).optional()?;
    if seen.is_some() {
        return Ok(false);
    }
    let r = reminders::create(conn, &NewReminder { rule_id: None, item_id, title, fire_at, max_ladder, urgent })?;
    conn.execute("INSERT INTO money_alerts (key, reminder_id, at) VALUES (?1, ?2, ?3)", params![key, r.id, ids::now_iso()])?;
    Ok(true)
}

/// Closes open reminders raised under keys that start with `prefix`.
pub fn close_alerts(conn: &Connection, prefix: &str) -> Result<(), DbError> {
    let mut stmt = conn.prepare("SELECT reminder_id FROM money_alerts WHERE key LIKE ?1 || '%' AND reminder_id IS NOT NULL")?;
    let ids: Vec<String> = stmt.query_map(params![prefix], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for id in ids {
        conn.execute(
            "UPDATE reminders SET state = 'done', updated_at = ?2 WHERE id = ?1 AND state IN ('pending','fired','snoozed')",
            params![id, ids::now_iso()],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn monthly_day_31_falls_back() {
        let r = monthly_rrule(31);
        let got = dates_between(&r, d(2027, 1, 31), d(2027, 1, 1), d(2027, 4, 30));
        assert_eq!(got, vec![d(2027, 1, 31), d(2027, 2, 28), d(2027, 3, 31), d(2027, 4, 30)]);
    }

    #[test]
    fn dates_between_window() {
        let got = dates_between("FREQ=WEEKLY;INTERVAL=2", d(2027, 1, 1), d(2027, 1, 10), d(2027, 2, 10));
        assert_eq!(got, vec![d(2027, 1, 15), d(2027, 1, 29)]);
        let got = dates_between(&monthly_rrule(15), d(2027, 1, 15), d(2026, 12, 1), d(2027, 1, 31));
        assert_eq!(got, vec![d(2027, 1, 15)]);
    }
}

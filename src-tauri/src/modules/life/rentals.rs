//! Rentals: a rent ledger per tenant, late reminders, and a polite late
//! notice you review before sending. Lease end starts the turnover
//! checklist (a field reminder in the catalog).
//!
//! Late fees and deposit rules depend on the lease and the law, so the app
//! doesn't work them out. It only tracks what you typed.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::{date, items, ymd};
use crate::db::{ids, DbError};
use crate::modules::money;

#[derive(Debug, Clone, Serialize)]
pub struct RentRow {
    pub id: String,
    pub tenant_id: String,
    pub tenant: String,
    pub due_on: String,
    pub amount_cents: i64,
    pub paid_on: Option<String>,
    pub paid_cents: Option<i64>,
    pub days_late: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RentYear {
    pub year: i32,
    pub received_cents: i64,
    pub by_tenant: Vec<(String, i64)>,
}

fn money_cents(item: &items::LifeItem, key: &str) -> Option<i64> {
    item.data.get(key).and_then(|v| v.as_i64())
}

/// Makes ledger rows for rent due from the lease start (or the day the
/// tenant was added, if later) through the next 31 days.
pub fn ensure_ledger(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ids::local_today(now);
    for t in items::list(conn, "rentals", Some("tenant"), false, now)? {
        let Some(amount) = money_cents(&t, "rent_cents").filter(|a| *a > 0) else { continue };
        let Some(day) = t.data.get("rent_day").and_then(|v| v.as_f64()).map(|d| d as u32).filter(|d| (1..=31).contains(d)) else { continue };
        let added = DateTime::parse_from_rfc3339(&t.created_at).map(|d| ids::local_today(d.with_timezone(&Utc))).unwrap_or(today);
        let lease_start = t.data.get("lease_start").and_then(|v| v.as_str()).and_then(date);
        // Older rent than the day you added the tenant is history, not "late".
        let from = lease_start.map_or(added, |l| l.max(added - Duration::days(added.day0() as i64)));
        let lease_end = t.data.get("lease_end").and_then(|v| v.as_str()).and_then(date);
        let to = (today + Duration::days(31)).min(lease_end.unwrap_or(NaiveDate::MAX));
        if to < from {
            continue;
        }
        let rule = money::monthly_rrule(day);
        // The first due date on or after `from`.
        let first = money::dates_between(&rule, money::month_first(from) - Duration::days(1), from, from + Duration::days(62)).into_iter().find(|d| *d >= from);
        let Some(first) = first else { continue };
        for d in money::dates_between(&rule, first, first, to) {
            conn.execute(
                "INSERT OR IGNORE INTO rent_ledger (id, tenant_id, due_on, amount_cents, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![ids::new_id(), t.id, ymd(d), amount, ids::now_iso()],
            )?;
        }
    }
    Ok(())
}

pub fn ledger(conn: &Connection, tenant_id: Option<&str>, now: DateTime<Utc>) -> Result<Vec<RentRow>, DbError> {
    let today = ids::local_today(now);
    let mut stmt = conn.prepare(
        "SELECT r.id, r.tenant_id, i.title, r.due_on, r.amount_cents, r.paid_on, r.paid_cents FROM rent_ledger r JOIN items i ON i.id = r.tenant_id
         WHERE (?1 IS NULL OR r.tenant_id = ?1) AND i.status != 'archived' ORDER BY r.due_on DESC LIMIT 200",
    )?;
    let rows = stmt.query_map(params![tenant_id], |r| {
        Ok(RentRow {
            id: r.get(0)?,
            tenant_id: r.get(1)?,
            tenant: r.get(2)?,
            due_on: r.get(3)?,
            amount_cents: r.get(4)?,
            paid_on: r.get(5)?,
            paid_cents: r.get(6)?,
            days_late: 0,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        let mut r = r?;
        if r.paid_on.is_none() {
            if let Some(d) = date(&r.due_on) {
                r.days_late = (today - d).num_days().max(0);
            }
        }
        out.push(r);
    }
    Ok(out)
}

pub fn mark_paid(conn: &Connection, row_id: &str, paid_on: &str, paid_cents: i64) -> Result<(), DbError> {
    date(paid_on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    if paid_cents <= 0 {
        return Err(DbError::Invalid("Amount must be more than $0.".into()));
    }
    conn.execute("UPDATE rent_ledger SET paid_on = ?2, paid_cents = ?3 WHERE id = ?1", params![row_id, paid_on, paid_cents])?;
    super::close_alerts(conn, &format!("rent:{row_id}:"))?;
    Ok(())
}

pub fn unmark_paid(conn: &Connection, row_id: &str) -> Result<(), DbError> {
    conn.execute("UPDATE rent_ledger SET paid_on = NULL, paid_cents = NULL WHERE id = ?1", params![row_id])?;
    Ok(())
}

/// Spec: remind 1 day after due. On day 3, a late notice draft is ready.
pub fn run(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    ensure_ledger(conn, now)?;
    let today = ids::local_today(now);
    for r in ledger(conn, None, now)?.into_iter().filter(|r| r.paid_on.is_none()) {
        let Some(due) = date(&r.due_on) else { continue };
        let at = super::morning(today).max(now);
        if r.days_late >= 1 {
            super::alert_once(conn, &format!("rent:{}:1", r.id), &format!("Check rent from {} (due {})", r.tenant, super::short_date(due)), at, 2, false, Some(&r.tenant_id))?;
        }
        if r.days_late >= 3 {
            super::alert_once(conn, &format!("rent:{}:3", r.id), &format!("Rent from {} is {} days late. A late notice draft is ready in Rentals.", r.tenant, r.days_late), at, 3, false, Some(&r.tenant_id))?;
        }
    }
    Ok(())
}

/// A polite note for you to review and send yourself. Never sent by the app.
pub fn late_notice(conn: &Connection, row_id: &str, now: DateTime<Utc>) -> Result<String, DbError> {
    let r = ledger(conn, None, now)?.into_iter().find(|r| r.id == row_id).ok_or(DbError::NotFound)?;
    let due = date(&r.due_on).map(|d| d.format("%B %-d").to_string()).unwrap_or(r.due_on.clone());
    Ok(format!(
        "Hi {},\n\nJust a friendly note that rent of {} was due on {} and I haven't seen it yet. If you already sent it, thank you, and please ignore this. If something came up, let me know and we can figure it out.\n\nThanks,",
        r.tenant,
        money::dollars(r.amount_cents),
        due
    ))
}

pub fn years(conn: &Connection) -> Result<Vec<RentYear>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT substr(r.paid_on, 1, 4), i.title, SUM(r.paid_cents) FROM rent_ledger r JOIN items i ON i.id = r.tenant_id
         WHERE r.paid_on IS NOT NULL GROUP BY 1, 2 ORDER BY 1 DESC, 2",
    )?;
    let rows: Vec<(String, String, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let mut out: Vec<RentYear> = Vec::new();
    for (y, t, c) in rows {
        let year: i32 = y.parse().unwrap_or(0);
        match out.iter_mut().find(|r| r.year == year) {
            Some(r) => {
                r.received_cents += c;
                r.by_tenant.push((t, c));
            }
            None => out.push(RentYear { year, received_cents: c, by_tenant: vec![(t, c)] }),
        }
    }
    Ok(out)
}

pub fn row_tenant(conn: &Connection, row_id: &str) -> Result<Option<String>, DbError> {
    Ok(conn.query_row("SELECT tenant_id FROM rent_ledger WHERE id = ?1", params![row_id], |r| r.get(0)).optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;
    use serde_json::json;

    #[test]
    fn ledger_and_late_alerts() {
        let c = conn();
        let added = Utc.with_ymd_and_hms(2027, 1, 20, 20, 0, 0).unwrap();
        let t = save(&c, None, &ItemInput { module: "rentals".into(), kind: "tenant".into(), title: "Sam".into(), data: json!({"rent_cents": 75000, "rent_day": 1, "lease_start": "2026-06-01"}).as_object().cloned().unwrap() }, added).unwrap();
        let now = Utc.with_ymd_and_hms(2027, 3, 4, 20, 0, 0).unwrap();
        ensure_ledger(&c, now).unwrap();
        let rows = ledger(&c, Some(&t.id), now).unwrap();
        // Jan 1 (month the tenant was added), Feb 1, Mar 1, Apr 1.
        let dues: Vec<&str> = rows.iter().map(|r| r.due_on.as_str()).collect();
        assert_eq!(dues, vec!["2027-04-01", "2027-03-01", "2027-02-01", "2027-01-01"]);
        for r in rows.iter().filter(|r| r.due_on.as_str() < "2027-03-01") {
            mark_paid(&c, &r.id, &r.due_on, 75000).unwrap();
        }
        run(&c, now).unwrap();
        run(&c, now).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM reminders WHERE item_id = ?1", params![t.id], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
        let march = ledger(&c, Some(&t.id), now).unwrap().into_iter().find(|r| r.due_on == "2027-03-01").unwrap();
        assert_eq!(march.days_late, 3);
        assert!(late_notice(&c, &march.id, now).unwrap().contains("$750.00"));
        assert_eq!(years(&c).unwrap()[0].received_cents, 150000);
    }
}

//! US public holidays from Nager.Date (spec: free, for scheduling).
//! Saved as all-day events with `source = 'holiday'`. They stay local:
//! they are never pushed to Google Calendar.

use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use rusqlite::{params, Connection};
use serde_json::Value;

use super::http;
use crate::db::{ids, settings, DbError};
use crate::AppState;

pub const K_ON: &str = "holidays.on";
/// Last year fetched, so we ask once a year (plus next year in December).
const K_DONE: &str = "holidays.years";

#[derive(Debug, Clone, PartialEq)]
pub struct Holiday {
    pub date: NaiveDate,
    pub name: String,
}

/// Reads Nager.Date's list. Only nationwide holidays (no state-only ones).
pub fn parse(v: &Value) -> Vec<Holiday> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter(|h| h["global"].as_bool().unwrap_or(true))
                .filter_map(|h| {
                    let date = NaiveDate::parse_from_str(h["date"].as_str()?, "%Y-%m-%d").ok()?;
                    let name = h["name"].as_str().or(h["localName"].as_str())?.trim().to_string();
                    (!name.is_empty()).then_some(Holiday { date, name })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn local_midnight(d: NaiveDate) -> chrono::DateTime<Utc> {
    ids::USER_TZ
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .with_timezone(&Utc)
}

/// Saves holidays as all-day events. Keyed by date and name, so running
/// twice adds nothing. A holiday you archived stays archived.
pub fn save(conn: &Connection, list: &[Holiday]) -> Result<usize, DbError> {
    let now = ids::now_iso();
    let mut added = 0;
    for h in list {
        let key = format!("holiday:{}:{}", h.date, h.name);
        let exists: bool = conn.query_row(
            "SELECT count(*) FROM events WHERE source = 'holiday' AND external_id = ?1",
            params![key],
            |r| r.get::<_, i64>(0),
        )? > 0;
        if exists {
            continue;
        }
        let start = local_midnight(h.date);
        let end = local_midnight(h.date + chrono::Duration::days(1)) - chrono::Duration::minutes(1);
        conn.execute(
            "INSERT INTO events (id, title, starts_at, ends_at, all_day, source, external_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 1, 'holiday', ?5, ?6, ?6)",
            params![ids::new_id(), h.name, ids::to_iso(start), ids::to_iso(end), key, now],
        )?;
        added += 1;
    }
    Ok(added)
}

/// Turning holidays off hides the ones already saved. On brings them back.
pub fn set_on(conn: &Connection, on: bool) -> Result<(), DbError> {
    settings::set(conn, K_ON, if on { "1" } else { "0" })?;
    if on {
        conn.execute(
            "UPDATE events SET archived_at = NULL, updated_at = ?1 WHERE source = 'holiday' AND archived_at IS NOT NULL",
            params![ids::now_iso()],
        )?;
    } else {
        conn.execute(
            "UPDATE events SET archived_at = ?1, updated_at = ?1 WHERE source = 'holiday' AND archived_at IS NULL",
            params![ids::now_iso()],
        )?;
        settings::set(conn, K_DONE, "")?;
    }
    Ok(())
}

pub fn is_on(conn: &Connection) -> Result<bool, DbError> {
    Ok(settings::get(conn, K_ON)?.as_deref() != Some("0"))
}

/// Years to fetch now: this year, and next year from December on.
fn wanted(today: NaiveDate, done: &str) -> Vec<i32> {
    let mut y = vec![today.year()];
    if today.month() == 12 {
        y.push(today.year() + 1);
    }
    y.retain(|y| !done.split(',').any(|d| d == y.to_string()));
    y
}

fn fetch(year: i32) -> Result<Vec<Holiday>, String> {
    let url = format!("https://date.nager.at/api/v3/PublicHolidays/{year}/US");
    let r = http::client().get(url).send().and_then(|r| r.error_for_status()).map_err(|e| http::short_error("Nager.Date", &e))?;
    let v: Value = r.json().map_err(|_| "Nager.Date sent something odd.".to_string())?;
    Ok(parse(&v))
}

/// Fetches missing years. The lock is held only to read and save.
pub fn sync(state: &AppState) -> Result<usize, String> {
    let today = ids::local_today(Utc::now());
    let (on, done) = super::with_conn(state, |c| Ok((is_on(c)?, settings::get(c, K_DONE)?.unwrap_or_default())))?;
    if !on {
        return Ok(0);
    }
    let mut added = 0;
    for year in wanted(today, &done) {
        let list = fetch(year)?;
        added += super::with_conn(state, |c| {
            let n = save(c, &list)?;
            let done = settings::get(c, K_DONE)?.unwrap_or_default();
            let mut all: Vec<&str> = done.split(',').filter(|s| !s.is_empty()).collect();
            let ys = year.to_string();
            all.push(&ys);
            settings::set(c, K_DONE, &all.join(","))?;
            Ok(n)
        })?;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::calendar;

    #[test]
    fn parses_saves_once_and_stays_local() {
        let v: Value = serde_json::from_str(
            r#"[{"date":"2027-07-05","localName":"Independence Day","name":"Independence Day","global":true},
                {"date":"2027-03-29","localName":"Seward's Day","name":"Seward's Day","global":false,"counties":["US-AK"]}]"#,
        )
        .unwrap();
        let list = parse(&v);
        assert_eq!(list.len(), 1);
        let c = crate::db::test_conn();
        assert_eq!(save(&c, &list).unwrap(), 1);
        assert_eq!(save(&c, &list).unwrap(), 0);
        let from = local_midnight(NaiveDate::from_ymd_opt(2027, 7, 5).unwrap());
        let occ = calendar::occurrences(&c, from, from + chrono::Duration::days(1)).unwrap();
        assert_eq!(occ.len(), 1);
        assert!(occ[0].all_day);
        assert!(crate::integrations::gcal::pending_pushes(&c, from).unwrap().is_empty());
        set_on(&c, false).unwrap();
        assert!(calendar::occurrences(&c, from, from + chrono::Duration::days(1)).unwrap().is_empty());
    }

    #[test]
    fn asks_for_next_year_in_december() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert_eq!(wanted(d, ""), vec![2026, 2027]);
        assert_eq!(wanted(d, "2026"), vec![2027]);
        assert!(wanted(NaiveDate::from_ymd_opt(2027, 5, 1).unwrap(), "2026,2027").is_empty());
    }
}

//! People: "talked today" and "you haven't talked to X in 60 days" nudges.
//! Birthdays use the shared field reminders (14 days out, gift task at 10).

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;

use super::{date, items, ymd};
use crate::db::{ids, DbError};

#[derive(Debug, Clone, Serialize)]
pub struct Nudge {
    pub id: String,
    pub title: String,
    pub days: i64,
}

pub fn talked_today(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<items::LifeItem, DbError> {
    let item = items::set_field(conn, id, "last_contact_on", json!(ymd(ids::local_today(now))), now)?;
    super::close_alerts(conn, &format!("nudge:{id}:"))?;
    Ok(item)
}

/// People past their "check in every" days.
pub fn nudges(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Nudge>, DbError> {
    let today = ids::local_today(now);
    let mut out = Vec::new();
    for p in items::list(conn, "people", Some("person"), false, now)? {
        let Some(every) = p.data.get("contact_every_days").and_then(|v| v.as_f64()).filter(|d| *d >= 1.0) else { continue };
        let last = p.data.get("last_contact_on").and_then(|v| v.as_str()).and_then(date);
        // Without a last-talked date, count from when they were added.
        let since = last.unwrap_or_else(|| DateTime::parse_from_rfc3339(&p.created_at).map(|d| ids::local_today(d.with_timezone(&Utc))).unwrap_or(today));
        let days = (today - since).num_days();
        if days >= every as i64 {
            out.push(Nudge { id: p.id, title: p.title, days });
        }
    }
    out.sort_by_key(|n| -n.days);
    Ok(out)
}

pub fn run(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ids::local_today(now);
    for n in nudges(conn, now)? {
        let item = items::get(conn, &n.id, now)?;
        let last = item.data.get("last_contact_on").and_then(|v| v.as_str()).unwrap_or("never").to_string();
        let title = format!("You haven't talked to {} in {} days", n.title, n.days);
        super::alert_once(conn, &format!("nudge:{}:{last}", n.id), &title, super::morning(today).max(now), 1, false, Some(&n.id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;

    #[test]
    fn nudge_after_days() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 20, 0, 0).unwrap();
        let p = save(&c, None, &ItemInput { module: "people".into(), kind: "person".into(), title: "Mom".into(), data: json!({"contact_every_days": 14, "last_contact_on": "2027-02-01"}).as_object().cloned().unwrap() }, now).unwrap();
        assert_eq!(nudges(&c, now).unwrap()[0].days, 37);
        run(&c, now).unwrap();
        run(&c, now).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM reminders WHERE item_id = ?1 AND state = 'pending'", rusqlite::params![p.id], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        talked_today(&c, &p.id, now).unwrap();
        assert!(nudges(&c, now).unwrap().is_empty());
        let n: i64 = c.query_row("SELECT count(*) FROM reminders WHERE item_id = ?1 AND state = 'pending'", rusqlite::params![p.id], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }
}

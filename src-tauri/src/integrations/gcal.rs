//! Two-way Google Calendar sync (spec decision: Google Calendar, two-way).
//!
//! Each pass:
//! 1. Push: local events that are new, changed, or deleted since the last
//!    sync go to the Google "primary" calendar.
//! 2. Pull: Google sends only what changed since last time (a "sync token").
//!    New and changed Google events are saved here with `source = 'google'`.
//!
//! Conflicts: if an event changed on both sides since the last sync, the
//! MyLife copy wins and is pushed. See docs/DECISIONS.md.
//!
//! Limits (also in DECISIONS): only the primary calendar; edits to a single
//! occurrence of a repeating Google event are skipped, the series is kept.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

use super::{google, http, with_conn};
use crate::db::ids::{self, USER_TZ};
use crate::db::{settings, DbError};
use crate::AppState;

const EVENTS_URL: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
const KEY_SYNC_TOKEN: &str = "gcal.sync_token";
pub const KEY_LAST_SYNC: &str = "gcal.last_sync_at";
pub const KEY_LAST_ERROR: &str = "gcal.last_error";
/// First sync reads Google events from this many days back.
const FIRST_SYNC_DAYS: i64 = 60;
/// Old one-off local events are not pushed.
const PUSH_FROM_DAYS: i64 = 30;

/// A Google event, reduced to the fields MyLife keeps.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteEvent {
    pub id: String,
    pub cancelled: bool,
    pub title: String,
    pub starts_at: String,
    pub ends_at: Option<String>,
    pub all_day: bool,
    pub rrule: Option<String>,
    /// Set when MyLife made this event (so a lost reply can't make a duplicate).
    pub mylife_id: Option<String>,
}

fn local_midnight(d: NaiveDate) -> DateTime<Utc> {
    USER_TZ.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc)
}

/// Reads one item from Google's events list. `None` means "skip it".
pub fn parse_remote(v: &Value) -> Option<RemoteEvent> {
    let id = v["id"].as_str()?.to_string();
    let mylife_id = v["extendedProperties"]["private"]["mylife_id"].as_str().map(String::from);
    if v["status"] == "cancelled" {
        // A changed single occurrence of a series arrives as its own item. Skip those.
        if v["recurringEventId"].is_string() {
            return None;
        }
        return Some(RemoteEvent {
            id,
            cancelled: true,
            title: String::new(),
            starts_at: String::new(),
            ends_at: None,
            all_day: false,
            rrule: None,
            mylife_id,
        });
    }
    if v["recurringEventId"].is_string() {
        return None;
    }
    let title = v["summary"].as_str().unwrap_or("(No title)").to_string();
    let rrule = v["recurrence"]
        .as_array()
        .and_then(|a| a.iter().filter_map(|l| l.as_str()).find(|l| l.starts_with("RRULE:")))
        .map(|l| l.trim_start_matches("RRULE:").to_string());
    let (start, end, all_day) = if let Some(d) = v["start"]["date"].as_str() {
        // All-day. Google's end date is the day after the last day.
        let s = NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?;
        let e = v["end"]["date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or(s + Duration::days(1));
        (local_midnight(s), Some(local_midnight(e) - Duration::minutes(1)), true)
    } else {
        let s = DateTime::parse_from_rfc3339(v["start"]["dateTime"].as_str()?).ok()?.with_timezone(&Utc);
        let e = v["end"]["dateTime"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&Utc));
        (s, e, false)
    };
    Some(RemoteEvent {
        id,
        cancelled: false,
        title,
        starts_at: ids::to_iso(start),
        ends_at: end.map(ids::to_iso),
        all_day,
        rrule,
        mylife_id,
    })
}

/// A local event, as Google wants it.
pub fn to_google(local_id: &str, title: &str, starts_at: &str, ends_at: Option<&str>, all_day: bool, rrule: Option<&str>) -> Value {
    let parse = |s: &str| DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&Utc)).unwrap_or_else(|_| Utc::now());
    let start = parse(starts_at);
    let end = ends_at.map(parse).filter(|e| *e > start);
    let mut body = if all_day {
        let first = start.with_timezone(&USER_TZ).date_naive();
        let last = end.map(|e| e.with_timezone(&USER_TZ).date_naive()).unwrap_or(first).max(first);
        json!({
            "start": { "date": first.format("%Y-%m-%d").to_string() },
            "end": { "date": (last + Duration::days(1)).format("%Y-%m-%d").to_string() },
        })
    } else {
        // Google needs an end. Default to one hour.
        let end = end.unwrap_or(start + Duration::hours(1));
        json!({
            "start": { "dateTime": ids::to_iso(start), "timeZone": USER_TZ.name() },
            "end": { "dateTime": ids::to_iso(end), "timeZone": USER_TZ.name() },
        })
    };
    body["summary"] = json!(title);
    body["extendedProperties"] = json!({ "private": { "mylife_id": local_id } });
    body["recurrence"] = match rrule {
        Some(r) => json!([format!("RRULE:{}", r.trim_start_matches("RRULE:"))]),
        None => json!([]),
    };
    body
}

/// Saves one Google change locally.
pub fn apply_remote(conn: &Connection, r: &RemoteEvent) -> Result<(), DbError> {
    // Find the local copy by Google id, or by the MyLife id we stamped on it.
    let local: Option<(String, String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT id, updated_at, synced_at, archived_at FROM events WHERE external_id = ?1
             UNION ALL SELECT id, updated_at, synced_at, archived_at FROM events WHERE id = ?2 AND external_id IS NULL
             LIMIT 1",
            params![r.id, r.mylife_id.as_deref().unwrap_or("")],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let now = ids::now_iso();
    match local {
        Some((id, updated, synced, archived)) => {
            let changed_here = synced.as_deref().is_none_or(|s| updated.as_str() > s);
            if r.cancelled {
                if archived.is_none() {
                    conn.execute(
                        "UPDATE events SET archived_at = ?2, updated_at = ?2, synced_at = ?2, external_id = ?3 WHERE id = ?1",
                        params![id, now, r.id],
                    )?;
                }
                return Ok(());
            }
            if changed_here && synced.is_some() {
                // Changed on both sides: MyLife wins, the push sends it back.
                return Ok(());
            }
            conn.execute(
                "UPDATE events SET title = ?2, starts_at = ?3, ends_at = ?4, all_day = ?5, rrule = ?6, external_id = ?7,
                 archived_at = NULL, updated_at = ?8, synced_at = ?8 WHERE id = ?1",
                params![id, r.title, r.starts_at, r.ends_at, r.all_day as i64, r.rrule, r.id, now],
            )?;
        }
        None if !r.cancelled => {
            conn.execute(
                "INSERT INTO events (id, title, starts_at, ends_at, all_day, rrule, source, external_id, created_at, updated_at, synced_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'google', ?7, ?8, ?8, ?8)",
                params![ids::new_id(), r.title, r.starts_at, r.ends_at, r.all_day as i64, r.rrule, r.id, now],
            )?;
        }
        None => {}
    }
    Ok(())
}

/// One local change waiting to go to Google.
#[derive(Debug, Clone, PartialEq)]
pub struct Push {
    pub local_id: String,
    pub external_id: Option<String>,
    pub delete: bool,
    pub updated_at: String,
    pub body: Value,
}

pub fn pending_pushes(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Push>, DbError> {
    let cutoff = ids::to_iso(now - Duration::days(PUSH_FROM_DAYS));
    let mut stmt = conn.prepare(
        "SELECT id, external_id, archived_at, updated_at, title, starts_at, ends_at, all_day, rrule FROM events
         WHERE source != 'holiday' AND (external_id IS NULL AND archived_at IS NULL AND (rrule IS NOT NULL OR coalesce(ends_at, starts_at) >= ?1))
            OR source != 'holiday' AND (external_id IS NOT NULL AND (synced_at IS NULL OR updated_at > synced_at))",
    )?;
    let rows = stmt.query_map(params![cutoff], |r| {
        let id: String = r.get(0)?;
        let ends: Option<String> = r.get(6)?;
        let rr: Option<String> = r.get(8)?;
        Ok(Push {
            body: to_google(&id, &r.get::<_, String>(4)?, &r.get::<_, String>(5)?, ends.as_deref(), r.get::<_, i64>(7)? != 0, rr.as_deref()),
            local_id: id,
            external_id: r.get(1)?,
            delete: r.get::<_, Option<String>>(2)?.is_some(),
            updated_at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Records that a push went through. Uses the event's `updated_at` from
/// when it was read, so an edit made during the push is sent next time.
pub fn mark_pushed(conn: &Connection, p: &Push, external_id: &str) -> Result<(), DbError> {
    conn.execute(
        "UPDATE events SET external_id = ?2, synced_at = ?3 WHERE id = ?1",
        params![p.local_id, external_id, p.updated_at],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncReport {
    pub pushed: usize,
    pub pulled: usize,
}

/// Runs one full sync. Safe to call any time. Does nothing if not connected.
pub fn sync(state: &AppState) -> Result<SyncReport, String> {
    if !google::has_scope(google::SCOPE_CALENDAR) {
        return Ok(SyncReport::default());
    }
    let result = sync_inner(state);
    let _ = with_conn(state, |c| {
        match &result {
            Ok(_) => {
                settings::set(c, KEY_LAST_SYNC, &ids::now_iso())?;
                settings::set(c, KEY_LAST_ERROR, "")
            }
            Err(e) => settings::set(c, KEY_LAST_ERROR, e),
        }
    });
    result
}

fn sync_inner(state: &AppState) -> Result<SyncReport, String> {
    let token = google::access_token()?;
    let http = http::client();
    let mut report = SyncReport::default();

    // 1. Push local changes.
    let pushes = with_conn(state, |c| pending_pushes(c, Utc::now()))?;
    for p in pushes {
        let req = match (&p.external_id, p.delete) {
            (Some(ext), true) => http.delete(format!("{EVENTS_URL}/{ext}")),
            (None, true) => continue,
            (Some(ext), false) => http.patch(format!("{EVENTS_URL}/{ext}")).json(&p.body),
            (None, false) => http.post(EVENTS_URL).json(&p.body),
        };
        let resp = req.bearer_auth(&token).send().map_err(|e| http::short_error("Google Calendar", &e))?;
        let code = resp.status().as_u16();
        // 404/410 on change or delete: it's already gone on Google's side.
        let ext = if p.delete || code == 404 || code == 410 {
            p.external_id.clone().unwrap_or_default()
        } else {
            let v: Value = resp.error_for_status().and_then(|r| r.json()).map_err(|e| http::short_error("Google Calendar", &e))?;
            v["id"].as_str().unwrap_or_default().to_string()
        };
        if (code == 404 || code == 410) && !p.delete {
            // Deleted on Google while changed here. Treat Google's delete as the answer.
            with_conn(state, |c| {
                c.execute("UPDATE events SET archived_at = ?2, synced_at = ?2, updated_at = ?2 WHERE id = ?1", params![p.local_id, ids::now_iso()])?;
                Ok(())
            })?;
            continue;
        }
        with_conn(state, |c| mark_pushed(c, &p, &ext))?;
        report.pushed += 1;
    }

    // 2. Pull Google changes.
    let mut sync_token = with_conn(state, |c| settings::get(c, KEY_SYNC_TOKEN))?.filter(|t| !t.is_empty());
    let mut page: Option<String> = None;
    loop {
        let mut req = http.get(EVENTS_URL).bearer_auth(&token).query(&[("maxResults", "250"), ("showDeleted", "true")]);
        req = match &sync_token {
            Some(t) => req.query(&[("syncToken", t)]),
            None => req.query(&[("timeMin", ids::to_iso(Utc::now() - Duration::days(FIRST_SYNC_DAYS)))]),
        };
        if let Some(p) = &page {
            req = req.query(&[("pageToken", p)]);
        }
        let resp = req.send().map_err(|e| http::short_error("Google Calendar", &e))?;
        if resp.status().as_u16() == 410 {
            // Google says start over (the sync token is too old).
            sync_token = None;
            page = None;
            with_conn(state, |c| settings::set(c, KEY_SYNC_TOKEN, ""))?;
            continue;
        }
        let v: Value = resp.error_for_status().and_then(|r| r.json()).map_err(|e| http::short_error("Google Calendar", &e))?;
        let remote: Vec<RemoteEvent> = v["items"].as_array().map(|a| a.iter().filter_map(parse_remote).collect()).unwrap_or_default();
        report.pulled += remote.len();
        with_conn(state, |c| {
            for r in &remote {
                apply_remote(c, r)?;
            }
            Ok(())
        })?;
        match (v["nextPageToken"].as_str(), v["nextSyncToken"].as_str()) {
            (Some(p), _) => page = Some(p.to_string()),
            (None, Some(t)) => {
                with_conn(state, |c| settings::set(c, KEY_SYNC_TOKEN, t))?;
                break;
            }
            (None, None) => break,
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::calendar::{self, EventInput};

    fn input(title: &str) -> EventInput {
        EventInput {
            title: title.into(),
            starts_at: ids::to_iso(Utc::now() + Duration::days(1)),
            ends_at: Some(ids::to_iso(Utc::now() + Duration::days(1) + Duration::hours(1))),
            all_day: false,
            rrule: None,
            item_id: None,
        }
    }

    #[test]
    fn parses_timed_all_day_and_repeating() {
        let t = parse_remote(&json!({
            "id": "g1", "status": "confirmed", "summary": "Dentist",
            "start": {"dateTime": "2026-10-07T15:00:00-08:00"}, "end": {"dateTime": "2026-10-07T16:00:00-08:00"},
            "recurrence": ["EXDATE:20261014T150000", "RRULE:FREQ=WEEKLY;COUNT=3"]
        }))
        .unwrap();
        assert_eq!(t.starts_at, "2026-10-07T23:00:00Z");
        assert_eq!(t.rrule.as_deref(), Some("FREQ=WEEKLY;COUNT=3"));

        let a = parse_remote(&json!({"id": "g2", "summary": "Trip", "start": {"date": "2026-10-10"}, "end": {"date": "2026-10-12"}})).unwrap();
        assert!(a.all_day);
        // Local midnight Oct 10 (UTC-8) to 23:59 on Oct 11.
        assert_eq!(a.starts_at, "2026-10-10T08:00:00Z");
        assert_eq!(a.ends_at.as_deref(), Some("2026-10-12T07:59:00Z"));

        // Changed single occurrences are skipped.
        assert!(parse_remote(&json!({"id": "g3", "recurringEventId": "g1", "start": {"dateTime": "2026-10-14T15:00:00-08:00"}})).is_none());
        assert!(parse_remote(&json!({"id": "g4", "status": "cancelled"})).unwrap().cancelled);
    }

    #[test]
    fn all_day_round_trips_to_google_dates() {
        let b = to_google("x", "Trip", "2026-10-10T08:00:00Z", Some("2026-10-12T07:59:00Z"), true, None);
        assert_eq!(b["start"]["date"], "2026-10-10");
        assert_eq!(b["end"]["date"], "2026-10-12");
        let t = to_google("x", "Call", "2026-10-07T23:00:00Z", None, false, Some("FREQ=DAILY"));
        assert_eq!(t["end"]["dateTime"], "2026-10-08T00:00:00Z");
        assert_eq!(t["recurrence"][0], "RRULE:FREQ=DAILY");
        assert_eq!(t["extendedProperties"]["private"]["mylife_id"], "x");
    }

    #[test]
    fn push_then_pull_does_not_loop() {
        let c = test_conn();
        let e = calendar::create(&c, &input("Gym")).unwrap();
        let p = pending_pushes(&c, Utc::now()).unwrap();
        assert_eq!(p.len(), 1);
        mark_pushed(&c, &p[0], "g-gym").unwrap();
        assert!(pending_pushes(&c, Utc::now()).unwrap().is_empty());

        // Google echoes it back on the next pull: no new copy.
        let echo = RemoteEvent {
            id: "g-gym".into(),
            cancelled: false,
            title: "Gym".into(),
            starts_at: e.starts_at.clone(),
            ends_at: e.ends_at.clone(),
            all_day: false,
            rrule: None,
            mylife_id: Some(e.id.clone()),
        };
        apply_remote(&c, &echo).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM events", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert!(pending_pushes(&c, Utc::now()).unwrap().is_empty());

        // A local edit is pushed as a change, and a delete as a delete.
        c.execute("UPDATE events SET updated_at = '2999-01-01T00:00:00Z' WHERE id = ?1", params![e.id]).unwrap();
        let p = pending_pushes(&c, Utc::now()).unwrap();
        assert_eq!(p[0].external_id.as_deref(), Some("g-gym"));
        assert!(!p[0].delete);
        calendar::archive(&c, &e.id).unwrap();
        c.execute("UPDATE events SET updated_at = '2999-01-02T00:00:00Z' WHERE id = ?1", params![e.id]).unwrap();
        assert!(pending_pushes(&c, Utc::now()).unwrap()[0].delete);
    }

    #[test]
    fn google_changes_and_deletes_apply() {
        let c = test_conn();
        let mut r = RemoteEvent {
            id: "g9".into(),
            cancelled: false,
            title: "Flight".into(),
            starts_at: ids::to_iso(Utc::now() + Duration::days(2)),
            ends_at: None,
            all_day: false,
            rrule: None,
            mylife_id: None,
        };
        apply_remote(&c, &r).unwrap();
        let (id, src): (String, String) = c.query_row("SELECT id, source FROM events", [], |x| Ok((x.get(0)?, x.get(1)?))).unwrap();
        assert_eq!(src, "google");
        // Pulled events are not pushed back.
        assert!(pending_pushes(&c, Utc::now()).unwrap().is_empty());
        r.title = "Flight to SEA".into();
        apply_remote(&c, &r).unwrap();
        assert_eq!(calendar::get(&c, &id).unwrap().title, "Flight to SEA");
        r.cancelled = true;
        apply_remote(&c, &r).unwrap();
        assert!(calendar::get(&c, &id).is_err());
    }

    #[test]
    fn local_wins_when_both_changed() {
        let c = test_conn();
        let r = RemoteEvent {
            id: "g5".into(),
            cancelled: false,
            title: "Old".into(),
            starts_at: ids::to_iso(Utc::now() + Duration::days(2)),
            ends_at: None,
            all_day: false,
            rrule: None,
            mylife_id: None,
        };
        apply_remote(&c, &r).unwrap();
        c.execute("UPDATE events SET title = 'Mine', updated_at = '2999-01-01T00:00:00Z'", []).unwrap();
        apply_remote(&c, &RemoteEvent { title: "Theirs".into(), ..r }).unwrap();
        let t: String = c.query_row("SELECT title FROM events", [], |x| x.get(0)).unwrap();
        assert_eq!(t, "Mine");
    }
}

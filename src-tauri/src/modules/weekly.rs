//! Weekly review (spec: guided, 15 minutes). Shows wins, slipped items,
//! money in and out, and the week ahead. Everything is read-only here.
//! The steps (move slipped tasks, pick next week's focus) reuse task commands.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use super::tasks::{self, Task};
use crate::db::{ids, settings, DbError};

#[derive(Debug, Serialize, Default)]
pub struct Wins {
    pub tasks: i64,
    pub chores: i64,
    pub workouts: i64,
    pub upkeep: i64,
    pub habits: i64,
    pub xp: i64,
    /// Up to 7 finished task titles, newest first.
    pub task_titles: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Ahead {
    pub when: String,
    pub title: String,
    pub kind: String,
}

#[derive(Debug, Serialize)]
pub struct Weekly {
    pub from: String,
    pub to: String,
    pub wins: Wins,
    /// Open tasks whose due date has passed.
    pub slipped: Vec<Task>,
    pub catch_up: usize,
    /// Money in and out over the last 7 days. Transfers and card payments don't count.
    pub money_in_cents: i64,
    pub money_out_cents: i64,
    /// The next 7 days: events, bills, upkeep due. Sorted by date.
    pub ahead: Vec<Ahead>,
    /// When you last finished a weekly review.
    pub last_done: Option<String>,
    /// Doom pile: open tasks untouched for 30+ days. You keep or archive each.
    pub stale: Vec<Task>,
}

/// Spec: old, untouched tasks get a one-time check after 30 days.
pub const STALE_DAYS: i64 = 30;

const LAST_KEY: &str = "weekly_review_done";

pub fn build(conn: &Connection, now: DateTime<Utc>) -> Result<Weekly, DbError> {
    let today = ids::local_today(now);
    let since = ids::to_iso(now - Duration::days(7));
    let today_s = today.format("%Y-%m-%d").to_string();

    let mut wins = Wins::default();
    let mut q = conn.prepare("SELECT source, count(*), sum(points) FROM xp_log WHERE at >= ?1 GROUP BY source")?;
    for r in q.query_map(params![since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?.unwrap_or(0))))? {
        let (src, n, pts) = r?;
        wins.xp += pts;
        match src.as_str() {
            "task" => wins.tasks += n,
            "chore" => wins.chores += n,
            "workout" => wins.workouts += n,
            "upkeep" => wins.upkeep += n,
            s if s.starts_with("habit") || s.starts_with("study") => wins.habits += n,
            _ => {}
        }
    }
    let mut q = conn.prepare("SELECT title FROM items WHERE module = 'tasks' AND status = 'done' AND updated_at >= ?1 ORDER BY updated_at DESC LIMIT 7")?;
    wins.task_titles = q.query_map(params![since], |r| r.get(0))?.collect::<Result<_, _>>()?;

    let mut open = tasks::list(conn, tasks::TaskView::Active, now)?;
    let catch = tasks::list(conn, tasks::TaskView::CatchUp, now)?;
    let catch_up = catch.len();
    open.extend(catch);
    let mut slipped: Vec<Task> = open.into_iter().filter(|t| t.data.due_on.as_deref().is_some_and(|d| d < today_s.as_str())).collect();
    slipped.sort_by(|a, b| a.data.due_on.cmp(&b.data.due_on));

    let cutoff = ids::to_iso(now - Duration::days(STALE_DAYS));
    let mut stale: Vec<Task> = slipped_pool(conn, now)?.into_iter().filter(|t| t.updated_at < cutoff && t.parent_id.is_none()).collect();
    stale.sort_by(|a, b| a.updated_at.cmp(&b.updated_at));
    stale.truncate(20);

    let since_day = (today - Duration::days(7)).format("%Y-%m-%d").to_string();
    let (money_in_cents, money_out_cents): (i64, i64) = conn.query_row(
        "SELECT coalesce(sum(CASE WHEN amount_cents > 0 THEN amount_cents END), 0),
                coalesce(-sum(CASE WHEN amount_cents < 0 THEN amount_cents END), 0)
         FROM transactions WHERE posted_on >= ?1 AND coalesce(category, '') NOT IN ('Transfer', 'Debt payment')",
        params![since_day],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let mut ahead = Vec::new();
    // Bills already sit on the calendar as all-day events, so the calendar covers them.
    for o in super::calendar::occurrences(conn, now, now + Duration::days(7))? {
        let when = if o.all_day {
            DateTime::parse_from_rfc3339(&o.starts_at).map(|d| ids::local_today(d.with_timezone(&Utc)).format("%Y-%m-%d").to_string()).unwrap_or(o.starts_at)
        } else {
            o.starts_at
        };
        ahead.push(Ahead { when, title: o.title, kind: "event".into() });
    }
    let week = (today + Duration::days(7)).format("%Y-%m-%d").to_string();
    for u in super::life::upkeep::list(conn, None, now)? {
        if let Some(d) = u.next_due_on.as_deref().filter(|d| *d >= today_s.as_str() && *d <= week.as_str()) {
            let title = match &u.item_title {
                Some(i) => format!("{}: {}", i, u.title),
                None => u.title.clone(),
            };
            ahead.push(Ahead { when: d.to_string(), title, kind: "upkeep".into() });
        }
    }
    ahead.sort_by(|a, b| a.when.cmp(&b.when));

    Ok(Weekly {
        from: since_day,
        to: today_s,
        wins,
        slipped,
        catch_up,
        money_in_cents,
        money_out_cents,
        ahead,
        last_done: settings::get(conn, LAST_KEY)?,
        stale,
    })
}

fn slipped_pool(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Task>, DbError> {
    let mut v = tasks::list(conn, tasks::TaskView::Active, now)?;
    v.extend(tasks::list(conn, tasks::TaskView::CatchUp, now)?);
    Ok(v)
}

/// "Keep it": resets the 30-day clock so it isn't asked about again soon.
pub fn keep(conn: &Connection, task_id: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    let n = conn.execute("UPDATE items SET updated_at = ?2 WHERE id = ?1 AND module = 'tasks'", params![task_id, ids::to_iso(now)])?;
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub fn mark_done(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    settings::set(conn, LAST_KEY, &ids::to_iso(now))
}

/// True on Sundays (or later) when no review was done in the last 6 days.
pub fn due(conn: &Connection, now: DateTime<Utc>) -> Result<bool, DbError> {
    use chrono::Datelike;
    let last = settings::get(conn, LAST_KEY)?.and_then(|s| DateTime::parse_from_rfc3339(&s).ok()).map(|d| d.with_timezone(&Utc));
    let sunday = ids::local_today(now).weekday() == chrono::Weekday::Sun;
    Ok(match last {
        Some(l) => now - l > Duration::days(6) && (sunday || now - l > Duration::days(8)),
        None => sunday,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::tasks::{create, NewTask, TaskData};

    #[test]
    fn counts_wins_and_slips() {
        let c = crate::modules::life::test_util::conn();
        let now = Utc::now();
        let t = create(&c, &NewTask { title: "Fix fence".into(), ..Default::default() }).unwrap();
        tasks::set_done(&c, &t.id, true).unwrap();
        let old = (ids::local_today(now) - Duration::days(3)).format("%Y-%m-%d").to_string();
        create(&c, &NewTask { title: "Call dentist".into(), data: TaskData { due_on: Some(old), ..Default::default() }, ..Default::default() }).unwrap();
        let w = build(&c, now).unwrap();
        assert_eq!(w.wins.tasks, 1);
        assert_eq!(w.wins.task_titles, vec!["Fix fence".to_string()]);
        assert_eq!(w.slipped.len(), 1);
        // A task untouched for 31 days lands in the doom pile until kept.
        let old_t = create(&c, &NewTask { title: "Sort garage".into(), ..Default::default() }).unwrap();
        c.execute("UPDATE items SET updated_at = ?2 WHERE id = ?1", params![old_t.id, ids::to_iso(now - Duration::days(31))]).unwrap();
        assert_eq!(build(&c, now).unwrap().stale.len(), 1);
        keep(&c, &old_t.id, now).unwrap();
        assert!(build(&c, now).unwrap().stale.is_empty());
        mark_done(&c, now).unwrap();
        assert!(!due(&c, now).unwrap());
    }
}

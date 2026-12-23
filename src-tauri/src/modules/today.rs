//! The Today view: one screen to start the day.
//!
//! Spec: top 3 tasks, today's events with countdown bars, and due items.
//! No more than 7 items per list by default. The UI shows "show more" when
//! the `*_more` counts are above 0.

use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;
use serde::Serialize;

use super::{calendar, review};
use super::tasks::{self, Task, TaskView};
use crate::db::{ids, settings, DbError};

pub const LIST_LIMIT: usize = 7;
pub const TOP_COUNT: usize = 3;

#[derive(Debug, Serialize)]
pub struct TodayEvent {
    pub id: String,
    pub title: String,
    pub starts_at: String,
    pub ends_at: Option<String>,
    pub all_day: bool,
}

#[derive(Debug, Serialize)]
pub struct Today {
    /// Local date shown at the top, `YYYY-MM-DD`.
    pub date: String,
    pub top: Vec<Task>,
    pub due_today: Vec<Task>,
    pub due_today_more: usize,
    pub events: Vec<TodayEvent>,
    pub events_more: usize,
    /// How many tasks wait in Catch-up. Shown as a calm count, never a red list.
    pub catch_up_count: usize,
    pub inbox_count: usize,
    /// The one must-do from the morning brief, if picked. It is also first in `top`.
    pub must_do_id: Option<String>,
    pub brief_done: bool,
    pub shutdown_done: bool,
    /// Calm counts from other modules, like "3 chores to do". Each opens its screen.
    pub elsewhere: Vec<DueCount>,
    /// Spec: the safe-to-spend number lives on Today. `None` until money is set up.
    pub safe_to_spend: Option<super::money::safe::SafeToSpend>,
}

#[derive(Debug, Serialize)]
pub struct DueCount {
    /// Screen id in the UI (src/core/Layout.tsx).
    pub screen: String,
    pub label: String,
}

/// Each module adds a line here when it has something due today.
fn elsewhere(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<DueCount>, DbError> {
    let mut out = Vec::new();
    let chores = super::chores::due_count(conn, now)?;
    if chores > 0 {
        out.push(DueCount { screen: "chores".into(), label: format!("{chores} {} to do", if chores == 1 { "chore" } else { "chores" }) });
    }
    // Bills due in the next 5 days, overdue ones included.
    let today = ids::local_today(now);
    let bills = super::money::bills::due_before(conn, today, today + Duration::days(super::money::alerts::BILL_LEAD_DAYS + 1))?;
    let bills: Vec<_> = bills.iter().filter(|b| !b.autopay).collect();
    if !bills.is_empty() {
        let overdue = bills.iter().filter(|b| b.due_on < super::money::ymd(today)).count();
        let label = if overdue > 0 {
            format!("{overdue} {} past due", if overdue == 1 { "bill" } else { "bills" })
        } else {
            format!("{} {} due soon", bills.len(), if bills.len() == 1 { "bill" } else { "bills" })
        };
        out.push(DueCount { screen: "money".into(), label });
    }
    for (screen, label) in super::life::dashboard::today_lines(conn, now)? {
        out.push(DueCount { screen, label });
    }
    if let Some(line) = super::gym::today_line(conn, now)? {
        out.push(DueCount { screen: "gym".into(), label: line });
    }
    Ok(out)
}

pub fn build(conn: &Connection, now: DateTime<Utc>) -> Result<Today, DbError> {
    let today = ids::local_today(now);
    let today_str = today.format("%Y-%m-%d").to_string();

    // Active list is already sorted: soonest due first, then oldest.
    let active = tasks::list(conn, TaskView::Active, now)?;
    // Pinned tasks (must-do, then last night's top 3) come first if still open.
    let pins = review::pinned(conn, today)?;
    let mut top: Vec<Task> = Vec::new();
    for id in &pins {
        if let Ok(t) = tasks::get(conn, id) {
            if t.status == "active" && top.len() < TOP_COUNT {
                top.push(t);
            }
        }
    }
    for t in &active {
        if top.len() >= TOP_COUNT {
            break;
        }
        if !top.iter().any(|x| x.id == t.id) {
            top.push(t.clone());
        }
    }
    let must_do_id = settings::get(conn, &format!("must_do:{today_str}"))?;
    let flags = review::flags(conn, today)?;

    // Due today, minus anything already in the top 3.
    let due: Vec<Task> = active
        .iter()
        .filter(|t| t.data.due_on.as_deref() == Some(today_str.as_str()))
        .filter(|t| !top.iter().any(|x| x.id == t.id))
        .cloned()
        .collect();
    let due_today_more = due.len().saturating_sub(LIST_LIMIT);

    // Events that overlap today's local day.
    let day_start = ids::USER_TZ
        .from_local_datetime(&today.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .with_timezone(&Utc);
    let day_end = day_start + Duration::days(1);
    // Uses the calendar so repeating events and deletes are handled the same way.
    let events: Vec<TodayEvent> = calendar::occurrences(conn, day_start, day_end)?
        .into_iter()
        .map(|o| TodayEvent { id: o.event_id, title: o.title, starts_at: o.starts_at, ends_at: o.ends_at, all_day: o.all_day })
        .collect();
    let events_more = events.len().saturating_sub(LIST_LIMIT);

    Ok(Today {
        date: today_str,
        top,
        due_today: due.into_iter().take(LIST_LIMIT).collect(),
        due_today_more,
        events: events.into_iter().take(LIST_LIMIT).collect(),
        events_more,
        catch_up_count: tasks::list(conn, TaskView::CatchUp, now)?.len(),
        inbox_count: tasks::list(conn, TaskView::Inbox, now)?.len(),
        must_do_id,
        elsewhere: elsewhere(conn, now)?,
        safe_to_spend: {
            let s = super::money::safe::compute(conn)?;
            // Only show it once there's at least a checking account.
            (s.checking_cents != 0 || s.ready).then_some(s)
        },
        brief_done: flags.brief_done,
        shutdown_done: flags.shutdown_done,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::tasks::{create, NewTask, TaskData};
    use rusqlite::params;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 6, 20, 0, 0).unwrap() // noon in Anchorage
    }

    fn task(c: &Connection, title: &str, due: Option<&str>) {
        create(
            c,
            &NewTask { title: title.into(), data: TaskData { due_on: due.map(Into::into), ..Default::default() }, ..Default::default() },
        )
        .unwrap();
    }

    #[test]
    fn top_three_and_limits() {
        let c = test_conn();
        task(&c, "Missed", Some("2026-10-01"));
        for i in 0..12 {
            task(&c, &format!("Due {i}"), Some("2026-10-06"));
        }
        task(&c, "Tomorrow", Some("2026-10-07"));
        let t = build(&c, now()).unwrap();
        assert_eq!(t.date, "2026-10-06");
        assert_eq!(t.top.len(), 3);
        assert_eq!(t.top[0].title, "Due 0");
        assert_eq!(t.due_today.len(), LIST_LIMIT);
        assert_eq!(t.due_today_more, 12 - 3 - LIST_LIMIT);
        assert_eq!(t.catch_up_count, 1);
    }

    #[test]
    fn pinned_tasks_lead_the_top_three() {
        let c = test_conn();
        task(&c, "Soon", Some("2026-10-06"));
        task(&c, "Later", Some("2026-10-20"));
        let pick = create(&c, &NewTask { title: "Picked".into(), ..Default::default() }).unwrap();
        review::set_must_do(&c, ids::local_today(now()), &pick.id).unwrap();
        let t = build(&c, now()).unwrap();
        let titles: Vec<_> = t.top.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(titles, vec!["Picked", "Soon", "Later"]);
        assert_eq!(t.must_do_id.as_deref(), Some(pick.id.as_str()));
        assert!(t.brief_done);
    }

    #[test]
    fn events_for_local_day_only() {
        let c = test_conn();
        let ins = |title: &str, start: &str| {
            c.execute(
                "INSERT INTO events (id, title, starts_at, created_at, updated_at) VALUES (?1, ?2, ?3, 't', 't')",
                params![ids::new_id(), title, start],
            )
            .unwrap();
        };
        ins("Late last night", "2026-10-06T07:30:00Z"); // 23:30 Oct 5 local
        ins("Gym", "2026-10-06T16:00:00Z"); // 08:00 local
        ins("Dinner", "2026-10-07T03:00:00Z"); // 19:00 Oct 6 local
        let t = build(&c, now()).unwrap();
        let titles: Vec<_> = t.events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["Gym", "Dinner"]);
    }
}

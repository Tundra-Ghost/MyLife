//! Savings goals and the 72-hour wish list.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::safe::Line;
use super::{date, dates_between, monthly_rrule, ymd};
use crate::db::{ids, DbError};
use crate::modules::timeline;

/// Spec: after 3 days the app asks, "Still want it?"
pub const WISH_PAUSE_HOURS: i64 = 72;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Goal {
    pub id: String,
    pub name: String,
    pub target_cents: i64,
    pub saved_cents: i64,
    pub contribution_cents: i64,
    pub contribution_day: Option<u32>,
    pub target_on: Option<String>,
    /// Months to go at the current monthly amount.
    pub months_left: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoalInput {
    pub name: String,
    pub target_cents: i64,
    #[serde(default)]
    pub saved_cents: i64,
    #[serde(default)]
    pub contribution_cents: i64,
    pub contribution_day: Option<u32>,
    pub target_on: Option<String>,
}

fn goal_row(r: &Row) -> rusqlite::Result<Goal> {
    let target: i64 = r.get(2)?;
    let saved: i64 = r.get(3)?;
    let contrib: i64 = r.get(4)?;
    let left = (target - saved).max(0);
    Ok(Goal {
        id: r.get(0)?,
        name: r.get(1)?,
        target_cents: target,
        saved_cents: saved,
        contribution_cents: contrib,
        contribution_day: r.get(5)?,
        target_on: r.get(6)?,
        months_left: (contrib > 0).then(|| (left + contrib - 1) / contrib),
    })
}

const GOAL_SELECT: &str = "SELECT id, name, target_cents, saved_cents, contribution_cents, contribution_day, target_on FROM savings_goals";

pub fn goals(conn: &Connection) -> Result<Vec<Goal>, DbError> {
    let mut stmt = conn.prepare(&format!("{GOAL_SELECT} WHERE archived_at IS NULL ORDER BY created_at"))?;
    let rows = stmt.query_map([], goal_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn validate(g: &GoalInput) -> Result<(), DbError> {
    if g.name.trim().is_empty() || g.target_cents <= 0 {
        return Err(DbError::Invalid("Give the goal a name and a target amount.".into()));
    }
    if g.saved_cents < 0 || g.contribution_cents < 0 {
        return Err(DbError::Invalid("Amounts can't be negative.".into()));
    }
    if let Some(d) = g.contribution_day {
        if !(1..=31).contains(&d) {
            return Err(DbError::Invalid("Pick a day from 1 to 31.".into()));
        }
    }
    if let Some(t) = g.target_on.as_ref().filter(|t| !t.is_empty()) {
        date(t)?;
    }
    Ok(())
}

pub fn save_goal(conn: &Connection, id: Option<&str>, g: &GoalInput) -> Result<Goal, DbError> {
    validate(g)?;
    let now = ids::now_iso();
    let target_on = g.target_on.clone().filter(|t| !t.is_empty());
    let id = match id {
        Some(id) => {
            conn.execute(
                "UPDATE savings_goals SET name = ?2, target_cents = ?3, saved_cents = ?4, contribution_cents = ?5,
                   contribution_day = ?6, target_on = ?7, updated_at = ?8 WHERE id = ?1",
                params![id, g.name.trim(), g.target_cents, g.saved_cents, g.contribution_cents, g.contribution_day, target_on, now],
            )?;
            id.to_string()
        }
        None => {
            let id = ids::new_id();
            conn.execute(
                "INSERT INTO savings_goals (id, name, target_cents, saved_cents, contribution_cents, contribution_day, target_on, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![id, g.name.trim(), g.target_cents, g.saved_cents, g.contribution_cents, g.contribution_day, target_on, now],
            )?;
            id
        }
    };
    conn.query_row(&format!("{GOAL_SELECT} WHERE id = ?1"), params![id], goal_row).optional()?.ok_or(DbError::NotFound)
}

/// Adds (or with a negative amount, takes out) money saved toward a goal.
pub fn add_to_goal(conn: &Connection, id: &str, cents: i64) -> Result<Goal, DbError> {
    let n = conn.execute(
        "UPDATE savings_goals SET saved_cents = max(0, saved_cents + ?2), updated_at = ?3 WHERE id = ?1",
        params![id, cents, ids::now_iso()],
    )?;
    if n == 0 {
        return Err(DbError::NotFound);
    }
    let g = conn.query_row(&format!("{GOAL_SELECT} WHERE id = ?1"), params![id], goal_row)?;
    if cents > 0 && g.saved_cents >= g.target_cents {
        timeline::log(conn, None, "goal_reached", None)?;
    }
    Ok(g)
}

pub fn archive_goal(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("UPDATE savings_goals SET archived_at = ?2, updated_at = ?2 WHERE id = ?1", params![id, ids::now_iso()])?;
    Ok(())
}

/// Contributions due on or after today and before payday, for safe-to-spend.
pub fn contributions_before(conn: &Connection, today: NaiveDate, payday: NaiveDate) -> Result<Vec<Line>, DbError> {
    let mut out = Vec::new();
    for g in goals(conn)? {
        let (Some(day), true) = (g.contribution_day, g.contribution_cents > 0 && g.saved_cents < g.target_cents) else { continue };
        let rule = monthly_rrule(day);
        let anchor = super::month_first(today) - chrono::Months::new(1);
        let first = dates_between(&rule, anchor, anchor, anchor + Duration::days(40)).into_iter().next().unwrap_or(anchor);
        for d in dates_between(&rule, first, today, payday - Duration::days(1)) {
            out.push(Line { name: g.name.clone(), on: ymd(d), cents: g.contribution_cents.min(g.target_cents - g.saved_cents) });
        }
    }
    Ok(out)
}

// ---- Wish list ----

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct WishData {
    pub price_cents: Option<i64>,
    pub url: Option<String>,
    pub note: Option<String>,
    /// bought or skipped
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Wish {
    pub id: String,
    pub title: String,
    pub data: WishData,
    pub created_at: String,
    /// When the 72 hours are up.
    pub ask_at: String,
    pub ready: bool,
}

fn wish_row(r: &Row) -> rusqlite::Result<Wish> {
    let created: String = r.get(3)?;
    let ask = DateTime::parse_from_rfc3339(&created).map(|d| d.with_timezone(&Utc)).unwrap_or_else(|_| Utc::now()) + Duration::hours(WISH_PAUSE_HOURS);
    Ok(Wish {
        id: r.get(0)?,
        title: r.get(1)?,
        data: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
        created_at: created,
        ask_at: ids::to_iso(ask),
        ready: Utc::now() >= ask,
    })
}

pub fn wishes(conn: &Connection) -> Result<Vec<Wish>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, title, data, created_at FROM items WHERE module = 'money' AND type = 'wish' AND status = 'active' ORDER BY created_at",
    )?;
    let rows = stmt.query_map([], wish_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn add_wish(conn: &Connection, title: &str, data: &WishData) -> Result<Wish, DbError> {
    if title.trim().is_empty() {
        return Err(DbError::Invalid("What do you want to buy?".into()));
    }
    if data.price_cents.unwrap_or(0) < 0 {
        return Err(DbError::Invalid("The price can't be negative.".into()));
    }
    let id = ids::new_id();
    let now = ids::now_iso();
    conn.execute(
        "INSERT INTO items (id, module, type, title, data, created_at, updated_at) VALUES (?1, 'money', 'wish', ?2, ?3, ?4, ?4)",
        params![id, title.trim(), serde_json::to_string(data).unwrap(), now],
    )?;
    timeline::log(conn, Some(&id), "wish_added", None)?;
    Ok(conn.query_row("SELECT id, title, data, created_at FROM items WHERE id = ?1", params![id], wish_row)?)
}

/// "Still want it?" Yes: bought (done). No: skipped (archived). Both close the reminder.
pub fn decide_wish(conn: &Connection, id: &str, bought: bool) -> Result<(), DbError> {
    let data: String = conn.query_row("SELECT data FROM items WHERE id = ?1", params![id], |r| r.get(0)).optional()?.ok_or(DbError::NotFound)?;
    let mut d: WishData = serde_json::from_str(&data).unwrap_or_default();
    d.decided = Some(if bought { "bought" } else { "skipped" }.into());
    let now = ids::now_iso();
    if bought {
        conn.execute("UPDATE items SET status = 'done', data = ?2, updated_at = ?3 WHERE id = ?1", params![id, serde_json::to_string(&d).unwrap(), now])?;
    } else {
        conn.execute(
            "UPDATE items SET status = 'archived', archived_at = ?3, data = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, serde_json::to_string(&d).unwrap(), now],
        )?;
    }
    crate::scheduler::reminders::close_for_item(conn, id)?;
    timeline::log(conn, Some(id), if bought { "wish_bought" } else { "wish_skipped" }, None)?;
    Ok(())
}

/// Money not spent thanks to the pause: skipped wishes with a price.
pub fn saved_by_pause(conn: &Connection) -> Result<i64, DbError> {
    let mut stmt = conn.prepare("SELECT data FROM items WHERE module = 'money' AND type = 'wish' AND status = 'archived'")?;
    let mut total = 0;
    for d in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let d: WishData = serde_json::from_str(&d?).unwrap_or_default();
        if d.decided.as_deref() == Some("skipped") {
            total += d.price_cents.unwrap_or(0);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;

    #[test]
    fn goal_math_and_contributions() {
        let c = test_conn();
        let today = ids::local_today(Utc::now());
        let g = save_goal(&c, None, &GoalInput { name: "Emergency fund".into(), target_cents: 100_000, saved_cents: 10_000, contribution_cents: 20_000, contribution_day: Some(1), target_on: None }).unwrap();
        assert_eq!(g.months_left, Some(5));
        // A window that holds exactly one 1st of the month.
        let next_first = super::super::month_first(today) + chrono::Months::new(1);
        let got = contributions_before(&c, next_first - Duration::days(1), next_first + Duration::days(1)).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].cents, 20_000);
        add_to_goal(&c, &g.id, 95_000).unwrap();
        assert!(contributions_before(&c, next_first - Duration::days(1), next_first + Duration::days(1)).unwrap().is_empty());
    }

    #[test]
    fn wish_pause() {
        let c = test_conn();
        let w = add_wish(&c, "New headphones", &WishData { price_cents: Some(29_900), ..Default::default() }).unwrap();
        assert!(!w.ready);
        decide_wish(&c, &w.id, false).unwrap();
        assert!(wishes(&c).unwrap().is_empty());
        assert_eq!(saved_by_pause(&c).unwrap(), 29_900);
    }
}

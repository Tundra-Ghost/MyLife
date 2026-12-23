//! The agent's pass over the life modules. Runs every 15 minutes.
//! Each alert is raised once per key (see `alert_once`), so running often
//! is safe.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};

use super::items::{self, local_datetime, next_occurrence};
use super::{catalog, date, fill, health, modules_off, morning, travel, upkeep, ymd};
use crate::db::{ids, settings, DbError};
use crate::modules::tasks;

pub const EVERY_MINUTES: i64 = 15;
/// Past dates older than this don't alert (an old expiry typed in late).
pub const STALE_DAYS: i64 = 7;

pub fn run_if_due(conn: &Connection, now: DateTime<Utc>) -> Result<bool, DbError> {
    let last = settings::get(conn, "life.alerts_at")?.and_then(|s| DateTime::parse_from_rfc3339(&s).ok()).map(|d| d.with_timezone(&Utc));
    if last.is_some_and(|l| now - l < Duration::minutes(EVERY_MINUTES) && l <= now) {
        return Ok(false);
    }
    run(conn, now)?;
    settings::set(conn, "life.alerts_at", &ids::to_iso(now))?;
    Ok(true)
}

pub fn run(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let off = modules_off(conn)?;
    let away = travel::away_now(conn, now)?.is_some();
    let waits = |m: &str| off.iter().any(|o| o == m) || (away && travel::WAITS_WHILE_AWAY.contains(&m));
    upkeep_alerts(conn, now, &waits)?;
    field_alerts(conn, now, &|m: &str| off.iter().any(|o| o == m))?;
    if !off.iter().any(|m| m == "health") {
        health::run(conn, now)?;
    }
    if !off.iter().any(|m| m == "people") {
        super::people::run(conn, now)?;
    }
    if !off.iter().any(|m| m == "goals") {
        super::habits::run(conn, now)?;
    }
    if !off.iter().any(|m| m == "rentals") {
        super::rentals::run(conn, now)?;
    }
    Ok(())
}

fn upkeep_alerts(conn: &Connection, now: DateTime<Utc>, skip: &dyn Fn(&str) -> bool) -> Result<(), DbError> {
    let today = ids::local_today(now);
    for u in upkeep::list(conn, None, now)? {
        if skip(&u.module) {
            continue;
        }
        let Some(left) = u.days_left else { continue };
        let in_window = left <= 0 || (u.lead_days > 0 && left <= u.lead_days) || u.meter_left.is_some_and(|m| m <= 0.0);
        if !in_window {
            continue;
        }
        let mut title = u.title.clone();
        if let Some(i) = &u.item_title {
            title.push_str(&format!(" ({i})"));
        }
        if let (Some(at), Some(unit)) = (u.meter_due_at, &u.meter_unit) {
            title.push_str(&format!(", due at {} {unit}", items::fmt_num(at)));
        } else if left > 0 {
            if let Some(d) = u.next_due_on.as_deref().and_then(date) {
                title.push_str(&format!(", due {}", super::short_date(d)));
            }
        }
        if u.needs_confirm {
            title.push_str(". Check this year's dates.");
        }
        let cycle = u.last_done_on.clone().unwrap_or_else(|| "new".into());
        super::alert_once(conn, &format!("up:{}:{cycle}", u.id), &title, morning(today).max(now), u.max_ladder as u8, false, u.item_id.as_deref())?;
    }
    Ok(())
}

fn field_alerts(conn: &Connection, now: DateTime<Utc>, skip: &dyn Fn(&str) -> bool) -> Result<(), DbError> {
    let today = ids::local_today(now);
    for m in &catalog().modules {
        if skip(&m.id) {
            continue;
        }
        for t in &m.types {
            let fields: Vec<_> = t.fields.iter().filter(|f| f.remind_days.is_some() || f.remind_hours.is_some()).collect();
            if fields.is_empty() {
                continue;
            }
            for item in items::list(conn, &m.id, Some(&t.id), false, now)? {
                for f in &fields {
                    let Some(v) = item.data.get(&f.key).and_then(|v| v.as_str()) else { continue };
                    let ladder = f.ladder.unwrap_or(2);
                    let text = f.remind_text.clone().unwrap_or_else(|| format!("{{title}}: {} {{date}}", f.label.to_lowercase()));
                    if f.kind == "datetime" {
                        let (Some(at), Some(hours)) = (local_datetime(v), f.remind_hours) else { continue };
                        let fire = at - Duration::hours(hours);
                        // Make it ahead of time; skip ones already over.
                        if at < now || fire > now + Duration::days(2) {
                            continue;
                        }
                        let time = at.with_timezone(&ids::USER_TZ).format("%-I:%M %p").to_string();
                        let title = fill(&text, &item.title, Some(ids::local_today(at)), Some(&time));
                        super::alert_once(conn, &format!("f:{}:{}:{v}", item.id, f.key), &title, fire, ladder, false, Some(&item.id))?;
                        continue;
                    }
                    let (Some(d), Some(days)) = (date(v), f.remind_days) else { continue };
                    let on = next_occurrence(d, f.yearly, today);
                    let left = (on - today).num_days();
                    if left < -STALE_DAYS {
                        continue;
                    }
                    if left <= days {
                        let title = fill(&text, &item.title, Some(on), None);
                        let key = format!("f:{}:{}:{}", item.id, f.key, ymd(on));
                        let new = super::alert_once(conn, &key, &title, morning(today).max(now), ladder, false, Some(&item.id))?;
                        if new.is_some() {
                            if let Some(cl) = &f.checklist {
                                items::start_checklist(conn, &item.id, cl, now)?;
                            }
                        }
                    }
                    if let (Some(task_days), Some(task_text)) = (f.task_days, &f.task_text) {
                        if left <= task_days && left >= 0 && super::mark_seen(conn, &format!("t:{}:{}:{}", item.id, f.key, ymd(on)))? {
                            tasks::create(
                                conn,
                                &tasks::NewTask {
                                    title: fill(task_text, &item.title, Some(on), None),
                                    energy: Some(tasks::Energy::Low),
                                    est_minutes: Some(15),
                                    data: tasks::TaskData { due_on: Some(ymd(today + Duration::days(2).min(Duration::days(left)))), ..Default::default() },
                                },
                            )?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// How many life reminders are open (for tests and the dashboard).
pub fn open_count(conn: &Connection) -> Result<i64, DbError> {
    Ok(conn.query_row(
        "SELECT count(*) FROM life_alerts a JOIN reminders r ON r.id = a.reminder_id WHERE r.state IN ('pending','fired','snoozed')",
        params![],
        |r| r.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;
    use serde_json::json;

    fn input(module: &str, kind: &str, title: &str, data: serde_json::Value) -> ItemInput {
        ItemInput { module: module.into(), kind: kind.into(), title: title.into(), data: data.as_object().cloned().unwrap() }
    }

    #[test]
    fn birthday_reminder_and_gift_task() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let p = save(&c, None, &input("people", "person", "Jake", json!({"birthday": "1992-03-19"})), now).unwrap();
        run(&c, now).unwrap();
        run(&c, now).unwrap();
        let titles: Vec<String> = c.prepare("SELECT title FROM reminders WHERE item_id = ?1").unwrap().query_map(params![p.id], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(titles, vec!["Jake's birthday is Fri, Mar 19. Gift ideas are saved."]);
        let tasks: i64 = c.query_row("SELECT count(*) FROM items WHERE module = 'tasks' AND title = 'Order gift for Jake'", [], |r| r.get(0)).unwrap();
        assert_eq!(tasks, 1);
    }

    #[test]
    fn lease_end_starts_turnover() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let t = save(&c, None, &input("rentals", "tenant", "Sam", json!({"lease_end": "2027-04-15"})), now).unwrap();
        run(&c, now).unwrap();
        let t = items::get(&c, &t.id, now).unwrap();
        assert_eq!(items::checklist(&t).len(), 7);
        assert_eq!(t.data["checklist_name"], json!("Room turnover"));
    }

    #[test]
    fn flight_check_in_and_upkeep_and_off_modules() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        save(&c, None, &input("travel", "booking", "AS 123", json!({"at": "2027-03-11T18:30"})), now).unwrap();
        upkeep::create(&c, &upkeep::UpkeepInput { module: "home".into(), title: "Filter".into(), every_days: Some(90), last_done_on: Some("2026-12-01".into()), ..Default::default() }, now).unwrap();
        run(&c, now).unwrap();
        let titles: Vec<String> = c.prepare("SELECT title FROM reminders ORDER BY title").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(titles, vec!["Check in for AS 123 (6:30 PM tomorrow)".to_string(), "Filter".to_string()]);
        // Turning a module off stops new alerts.
        crate::modules::life::set_module_on(&c, "documents", false).unwrap();
        save(&c, None, &input("documents", "id_card", "Passport", json!({"expires_on": "2027-06-01"})), now).unwrap();
        run(&c, now).unwrap();
        assert_eq!(open_count(&c).unwrap(), 2);
    }
}

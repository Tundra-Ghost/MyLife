//! Life dashboard: one tile per module with a calm health line, like
//! "Home: 2 items due soon". Spec: Key screens, Life dashboard.

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use super::{catalog, health, items, modules_off, people, rentals, travel, upkeep};
use crate::db::DbError;

#[derive(Debug, Clone, Serialize)]
pub struct ModuleTile {
    pub id: String,
    pub name: String,
    pub blurb: String,
    pub on: bool,
    pub items: usize,
    pub overdue: usize,
    pub soon: usize,
    /// "All good", "2 due soon", "1 overdue".
    pub line: String,
    /// Extra notes like "Coffee is low" or "Mom: 40 days".
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Dashboard {
    pub tiles: Vec<ModuleTile>,
    pub away: Option<travel::Away>,
    pub shopping: usize,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn build(conn: &Connection, now: DateTime<Utc>) -> Result<Dashboard, DbError> {
    let off = modules_off(conn)?;
    let jobs = upkeep::list(conn, None, now)?;
    let mut tiles = Vec::new();
    for m in &catalog().modules {
        let list = items::list(conn, &m.id, None, false, now)?;
        let mine: Vec<_> = jobs.iter().filter(|u| u.module == m.id).collect();
        let mut overdue = mine.iter().filter(|u| u.status == "overdue" || u.status == "due").count();
        let mut soon = mine.iter().filter(|u| u.status == "soon").count();
        for i in &list {
            for d in &i.dates {
                if d.days_left < 0 {
                    overdue += 1;
                } else if d.soon {
                    soon += 1;
                }
            }
        }
        let mut notes = Vec::new();
        match m.id.as_str() {
            "health" => {
                for med in health::meds(conn, now)?.into_iter().filter(|m| m.refill_soon) {
                    notes.push(format!("Refill {} soon", med.title));
                    soon += 1;
                }
            }
            "people" => {
                for n in people::nudges(conn, now)?.into_iter().take(3) {
                    notes.push(format!("{}: {} days", n.title, n.days));
                }
            }
            "rentals" => {
                let late = rentals::ledger(conn, None, now)?.into_iter().filter(|r| r.paid_on.is_none() && r.days_late > 0).count();
                if late > 0 {
                    notes.push(format!("{} late", plural(late, "rent payment", "rent payments")));
                    overdue += late;
                }
            }
            "meals" => {
                let low = list.iter().filter(|i| {
                    let q = i.data.get("qty").and_then(|v| v.as_f64());
                    let l = i.data.get("low_at").and_then(|v| v.as_f64());
                    matches!((q, l), (Some(q), Some(l)) if q <= l)
                });
                for i in low.take(3) {
                    notes.push(format!("{} is low", i.title));
                }
            }
            _ => {}
        }
        let line = if overdue > 0 {
            format!("{} due", plural(overdue, "item", "items"))
        } else if soon > 0 {
            format!("{} due soon", plural(soon, "item", "items"))
        } else if list.is_empty() && mine.is_empty() {
            "Nothing added yet".into()
        } else {
            "All good".into()
        };
        tiles.push(ModuleTile { id: m.id.clone(), name: m.name.clone(), blurb: m.blurb.clone(), on: !off.contains(&m.id), items: list.len(), overdue, soon, line, notes });
    }
    let shopping: i64 = conn.query_row("SELECT count(*) FROM shopping WHERE done_at IS NULL", params![], |r| r.get(0))?;
    Ok(Dashboard { tiles, away: travel::away_now(conn, now)?, shopping: shopping as usize })
}

/// Lines for the Today view, one per module with something due today.
pub fn today_lines(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<(String, String)>, DbError> {
    let off = modules_off(conn)?;
    let mut out = Vec::new();
    for m in &catalog().modules {
        if off.contains(&m.id) {
            continue;
        }
        let due = upkeep::list(conn, Some(&m.id), now)?.iter().filter(|u| u.status == "due" || u.status == "overdue").count();
        let dates = items::list(conn, &m.id, None, false, now)?.iter().flat_map(|i| i.dates.clone()).filter(|d| d.days_left <= 0 && d.days_left >= -1).count();
        let n = due + dates;
        if n > 0 {
            out.push((m.id.clone(), format!("{}: {}", m.name, plural(n, "thing due", "things due"))));
        }
    }
    if !off.iter().any(|m| m == "health") {
        let refills = health::meds(conn, now)?.into_iter().filter(|m| m.refill_soon).count();
        if refills > 0 {
            out.push(("health".into(), format!("{} to refill", plural(refills, "med", "meds"))));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;

    #[test]
    fn tiles_for_every_module() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        upkeep::create(&c, &upkeep::UpkeepInput { module: "home".into(), title: "Filter".into(), every_days: Some(90), last_done_on: Some("2026-12-01".into()), ..Default::default() }, now).unwrap();
        let d = build(&c, now).unwrap();
        assert_eq!(d.tiles.len(), catalog().modules.len());
        let home = d.tiles.iter().find(|t| t.id == "home").unwrap();
        assert_eq!(home.line, "1 item due");
        assert_eq!(today_lines(&c, now).unwrap(), vec![("home".to_string(), "Home: 1 thing due".to_string())]);
    }
}

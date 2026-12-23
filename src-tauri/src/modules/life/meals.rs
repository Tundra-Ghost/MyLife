//! Meals: shopping list, pantry counts, recipes, and the meal plan.
//! Low pantry items go on the list. A recipe or the week's plan can add
//! its ingredients to the list.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::json;

use super::{date, items, ymd};
use crate::db::{ids, DbError};

#[derive(Debug, Clone, Serialize)]
pub struct ShopItem {
    pub id: String,
    pub name: String,
    pub qty: Option<String>,
    pub store: Option<String>,
    pub from_item_id: Option<String>,
    pub done: bool,
}

pub fn shopping(conn: &Connection, include_done: bool) -> Result<Vec<ShopItem>, DbError> {
    let sql = if include_done {
        "SELECT id, name, qty, store, from_item_id, done_at FROM shopping WHERE done_at IS NULL OR done_at >= ?1 ORDER BY done_at IS NOT NULL, store, name COLLATE NOCASE"
    } else {
        "SELECT id, name, qty, store, from_item_id, done_at FROM shopping WHERE done_at IS NULL AND ?1 IS NOT NULL ORDER BY store, name COLLATE NOCASE"
    };
    // Checked-off items stay visible for a day so a mis-tap is easy to undo.
    let since = ids::to_iso(Utc::now() - Duration::days(1));
    let mut stmt = conn.prepare(sql)?;
    let out = stmt
        .query_map(params![since], |r| {
            Ok(ShopItem { id: r.get(0)?, name: r.get(1)?, qty: r.get(2)?, store: r.get(3)?, from_item_id: r.get(4)?, done: r.get::<_, Option<String>>(5)?.is_some() })
        })?
        .collect::<Result<_, _>>()?;
    Ok(out)
}

/// Adds to the list. The same open item isn't added twice.
pub fn add(conn: &Connection, name: &str, qty: Option<&str>, store: Option<&str>, from_item_id: Option<&str>) -> Result<Option<String>, DbError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(DbError::Invalid("Type what to buy.".into()));
    }
    let name: String = name.chars().take(200).collect();
    let dupe: Option<String> = conn
        .query_row("SELECT id FROM shopping WHERE done_at IS NULL AND lower(name) = lower(?1)", params![name], |r| r.get(0))
        .optional()?;
    if dupe.is_some() {
        return Ok(None);
    }
    let id = ids::new_id();
    let clean = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    conn.execute(
        "INSERT INTO shopping (id, name, qty, store, from_item_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, name, clean(qty), clean(store), from_item_id, ids::now_iso()],
    )?;
    Ok(Some(id))
}

pub fn set_done(conn: &Connection, id: &str, done: bool) -> Result<(), DbError> {
    let at = if done { Some(ids::now_iso()) } else { None };
    conn.execute("UPDATE shopping SET done_at = ?2 WHERE id = ?1", params![id, at])?;
    Ok(())
}

pub fn remove(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM shopping WHERE id = ?1", params![id])?;
    Ok(())
}

/// Clears checked-off items for good. They were only list lines.
pub fn clear_done(conn: &Connection) -> Result<usize, DbError> {
    Ok(conn.execute("DELETE FROM shopping WHERE done_at IS NOT NULL", [])?)
}

/// Changes a pantry count by `delta`. At or below "add to list at", the
/// item goes on the shopping list.
pub fn pantry_adjust(conn: &Connection, id: &str, delta: f64, now: DateTime<Utc>) -> Result<items::LifeItem, DbError> {
    let item = items::get(conn, id, now)?;
    if item.kind != "pantry" {
        return Err(DbError::NotFound);
    }
    let qty = item.data.get("qty").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let new = (qty + delta).max(0.0);
    let item = items::set_field(conn, id, "qty", json!(new), now)?;
    check_low(conn, &item)?;
    Ok(item)
}

/// Puts a low pantry item on the list.
pub fn check_low(conn: &Connection, item: &items::LifeItem) -> Result<(), DbError> {
    let qty = item.data.get("qty").and_then(|v| v.as_f64());
    let low = item.data.get("low_at").and_then(|v| v.as_f64());
    if let (Some(q), Some(l)) = (qty, low) {
        if q <= l {
            let store = item.data.get("store").and_then(|v| v.as_str());
            add(conn, &item.title, None, store, Some(&item.id))?;
        }
    }
    Ok(())
}

/// Ingredient lines from a recipe.
pub fn ingredients(item: &items::LifeItem) -> Vec<String> {
    item.data
        .get("ingredients")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', '•']).trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Adds a recipe's ingredients to the list. Returns how many were new.
pub fn recipe_to_list(conn: &Connection, recipe_id: &str, now: DateTime<Utc>) -> Result<usize, DbError> {
    let r = items::get(conn, recipe_id, now)?;
    if r.kind != "recipe" {
        return Err(DbError::NotFound);
    }
    let mut n = 0;
    for line in ingredients(&r) {
        if add(conn, &line, None, None, Some(recipe_id))?.is_some() {
            n += 1;
        }
    }
    Ok(n)
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanSlot {
    pub on: String,
    pub slot: String,
    pub recipe_id: Option<String>,
    pub recipe_title: Option<String>,
    pub text: Option<String>,
}

pub const SLOTS: [&str; 3] = ["breakfast", "lunch", "dinner"];

/// Seven days of meals from `start`.
pub fn plan(conn: &Connection, start: &str) -> Result<Vec<PlanSlot>, DbError> {
    let s = date(start).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    let end = ymd(s + Duration::days(6));
    let mut stmt = conn.prepare(
        "SELECT p.on_date, p.slot, p.recipe_id, i.title, p.text FROM meal_plan p LEFT JOIN items i ON i.id = p.recipe_id
         WHERE p.on_date >= ?1 AND p.on_date <= ?2 ORDER BY p.on_date",
    )?;
    let out = stmt
        .query_map(params![ymd(s), end], |r| Ok(PlanSlot { on: r.get(0)?, slot: r.get(1)?, recipe_id: r.get(2)?, recipe_title: r.get(3)?, text: r.get(4)? }))?
        .collect::<Result<_, _>>()?;
    Ok(out)
}

/// Sets or clears one meal. Give a recipe, or free text ("leftovers").
pub fn set_meal(conn: &Connection, on: &str, slot: &str, recipe_id: Option<&str>, text: Option<&str>) -> Result<(), DbError> {
    let d = date(on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    if !SLOTS.contains(&slot) {
        return Err(DbError::Invalid("Pick breakfast, lunch, or dinner.".into()));
    }
    conn.execute("DELETE FROM meal_plan WHERE on_date = ?1 AND slot = ?2", params![ymd(d), slot])?;
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    if recipe_id.is_some() || text.is_some() {
        conn.execute(
            "INSERT INTO meal_plan (id, on_date, slot, recipe_id, text, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ids::new_id(), ymd(d), slot, recipe_id, text, ids::now_iso()],
        )?;
    }
    Ok(())
}

/// Spec: the meal plan builds the grocery list.
pub fn plan_to_list(conn: &Connection, start: &str, now: DateTime<Utc>) -> Result<usize, DbError> {
    let mut n = 0;
    let mut seen = Vec::new();
    for p in plan(conn, start)? {
        if let Some(r) = p.recipe_id {
            if !seen.contains(&r) {
                n += recipe_to_list(conn, &r, now)?;
                seen.push(r);
            }
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::life::test_util::conn;
    use chrono::TimeZone;

    #[test]
    fn pantry_low_goes_on_list() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let p = save(&c, None, &ItemInput { module: "meals".into(), kind: "pantry".into(), title: "Coffee".into(), data: json!({"qty": 2, "low_at": 1}).as_object().cloned().unwrap() }, now).unwrap();
        pantry_adjust(&c, &p.id, -1.0, now).unwrap();
        pantry_adjust(&c, &p.id, -1.0, now).unwrap();
        let list = shopping(&c, false).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Coffee");
    }

    #[test]
    fn plan_builds_list() {
        let c = conn();
        let now = Utc.with_ymd_and_hms(2027, 3, 10, 21, 0, 0).unwrap();
        let r = save(&c, None, &ItemInput { module: "meals".into(), kind: "recipe".into(), title: "Tacos".into(), data: json!({"ingredients": "- tortillas\n- beef\n\n* salsa"}).as_object().cloned().unwrap() }, now).unwrap();
        set_meal(&c, "2027-03-10", "dinner", Some(&r.id), None).unwrap();
        set_meal(&c, "2027-03-12", "dinner", Some(&r.id), None).unwrap();
        set_meal(&c, "2027-03-11", "lunch", None, Some("Leftovers")).unwrap();
        assert_eq!(plan(&c, "2027-03-10").unwrap().len(), 3);
        add(&c, "Salsa", None, None, None).unwrap();
        // Salsa is already there, so 2 new.
        assert_eq!(plan_to_list(&c, "2027-03-10", now).unwrap(), 2);
        assert_eq!(shopping(&c, false).unwrap().len(), 3);
    }
}

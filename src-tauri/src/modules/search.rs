//! Global search (spec screen 8: one box for every module).
//!
//! The FTS5 `search_index` is rebuilt from the real tables when the search
//! box opens. Rebuilding is fast for a personal database and means the
//! index can never drift out of date. Vault data is never indexed: it lives
//! in a different file, and account items hold no secrets.

use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;

use crate::db::DbError;

/// App-owned keys on items that are not useful to search.
const SKIP_KEYS: &[&str] = &["pw_health", "has_password", "pills_as_of", "checklist_name"];

/// Pulls searchable text out of an item's JSON data.
fn flatten(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if !s.is_empty() => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| flatten(x, out)),
        Value::Object(o) => o.iter().filter(|(k, _)| !SKIP_KEYS.contains(&k.as_str())).for_each(|(_, x)| flatten(x, out)),
        _ => {}
    }
}

/// Rebuilds the whole index. Returns how many rows it holds.
pub fn rebuild(conn: &Connection) -> Result<usize, DbError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM search_index", [])?;
    {
        let mut ins = tx.prepare("INSERT INTO search_index (item_id, module, title, body) VALUES (?1, ?2, ?3, ?4)")?;
        // Items: tasks, chores, and every life section.
        let mut q = tx.prepare(
            "SELECT i.id, i.module, i.title, i.data,
                    (SELECT group_concat(f.path || ' ' || coalesce(f.ocr_text, ''), ' ') FROM files f WHERE f.item_id = i.id)
             FROM items i WHERE i.archived_at IS NULL AND i.status != 'archived'",
        )?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?)))?;
        for row in rows {
            let (id, module, title, data, files) = row?;
            let mut body = Vec::new();
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                flatten(&v, &mut body);
            }
            if let Some(f) = files {
                body.push(f);
            }
            ins.execute(params![format!("item:{id}"), module, title, body.join(" ")])?;
        }
        // Upkeep jobs, under the section they belong to.
        let mut q = tx.prepare("SELECT id, module, title, coalesce(notes, ''), item_id FROM upkeep WHERE archived_at IS NULL")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?)))?;
        for row in rows {
            let (id, module, title, notes, item) = row?;
            let key = item.map(|i| format!("item:{i}")).unwrap_or(format!("upkeep:{id}"));
            ins.execute(params![key, module, title, notes])?;
        }
        // Calendar events.
        let mut q = tx.prepare("SELECT id, title FROM events WHERE archived_at IS NULL")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, title) = row?;
            ins.execute(params![format!("event:{id}"), "calendar", title, ""])?;
        }
        // Money: bills, accounts, savings goals. Names only, no numbers.
        for (sql, kind) in [
            ("SELECT id, name FROM bills", "bill"),
            ("SELECT id, name || ' ' || coalesce(institution, '') FROM accounts WHERE archived_at IS NULL", "account"),
            ("SELECT id, name FROM savings_goals", "goal"),
        ] {
            let mut q = tx.prepare(sql)?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (id, title) = row?;
                ins.execute(params![format!("{kind}:{id}"), "money", title, ""])?;
            }
        }
        // Shopping list.
        let mut q = tx.prepare("SELECT id, name FROM shopping WHERE done_at IS NULL")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, title) = row?;
            ins.execute(params![format!("shopping:{id}"), "meals", title, "grocery list"])?;
        }
    }
    tx.commit()?;
    Ok(conn.query_row("SELECT count(*) FROM search_index", [], |r| r.get::<_, i64>(0))? as usize)
}

/// Turns what you typed into a safe FTS5 query: every word must match,
/// and the last word can be the start of a word.
pub fn to_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(8)
        .map(|w| format!("\"{}\"*", w.to_lowercase()))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[derive(Debug, Serialize)]
pub struct Hit {
    /// "item", "event", "bill", "account", "goal", "upkeep", or "shopping".
    pub kind: String,
    pub id: String,
    pub module: String,
    pub title: String,
    /// Matching text around the hit, with the match in [brackets].
    pub snippet: String,
}

/// Best matches first. Title matches count 5 times more than body text.
pub fn search(conn: &Connection, text: &str, limit: usize) -> Result<Vec<Hit>, DbError> {
    let Some(q) = to_query(text) else { return Ok(vec![]) };
    let mut stmt = conn.prepare(
        "SELECT item_id, module, title, snippet(search_index, 3, '[', ']', '...', 10)
         FROM search_index WHERE search_index MATCH ?1
         ORDER BY bm25(search_index, 0.0, 0.0, 5.0, 1.0) LIMIT ?2",
    )?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in stmt.query_map(params![q, limit as i64 * 2], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))? {
        let (key, module, title, snippet) = r?;
        // An item can match through itself and its upkeep jobs. Show it once.
        if !seen.insert(key.clone()) {
            continue;
        }
        let (kind, id) = key.split_once(':').unwrap_or(("item", &key));
        out.push(Hit { kind: kind.into(), id: id.into(), module, title, snippet });
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use chrono::Utc;
    use serde_json::json;

    #[test]
    fn finds_items_by_title_and_fields() {
        let c = crate::modules::life::test_util::conn();
        let now = Utc::now();
        save(&c, None, &ItemInput { module: "vehicles".into(), kind: "vehicle".into(), title: "Tacoma".into(), data: json!({"make": "Toyota", "vin": "5TF"}).as_object().cloned().unwrap() }, now).unwrap();
        save(&c, None, &ItemInput { module: "accounts".into(), kind: "account".into(), title: "Gmail".into(), data: json!({"has_password": true}).as_object().cloned().unwrap() }, now).unwrap();
        assert_eq!(rebuild(&c).unwrap(), 2);
        let hits = search(&c, "toyo", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Tacoma");
        assert!(hits[0].snippet.contains("[Toyota]"));
        // Odd characters can't break the query.
        assert!(search(&c, "\"(*) OR", 10).unwrap().is_empty());
        assert!(search(&c, "true", 10).unwrap().is_empty());
    }
}

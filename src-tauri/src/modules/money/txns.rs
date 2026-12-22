//! Transactions, CSV import, tags, tag rules, budgets, and the rental report.
//!
//! Negative amounts are money out. Positive amounts are money in
//! (on a card, a positive amount is a payment or refund).

use std::collections::HashMap;

use chrono::{Datelike, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::csv::{self, Mapping};
use super::{accounts, date, ymd};
use crate::db::{ids, DbError};
use crate::integrations::util::sha256_hex;

/// Starter categories. Anything you type becomes a category too.
pub const CATEGORIES: [&str; 22] = [
    "Groceries", "Dining", "Gas", "Car", "Home", "Utilities", "Phone and internet", "Insurance",
    "Health", "Subscriptions", "Shopping", "Entertainment", "Travel", "Gifts", "Pets", "Kids",
    "Personal care", "Fees", "Income", "Transfer", "Debt payment", "Rental",
];
/// These move money around; they don't count as spending in budgets.
pub const NOT_SPENDING: [&str; 3] = ["Transfer", "Debt payment", "Income"];
/// Spec risk list: keep imports small enough to stay fast. 20 MB is years of history.
pub const MAX_CSV_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Txn {
    pub id: String,
    pub account_id: String,
    pub account_name: String,
    pub posted_on: String,
    pub amount_cents: i64,
    pub merchant: Option<String>,
    pub category: Option<String>,
    pub is_rental: bool,
    pub note: Option<String>,
    pub source: String,
    pub pending: bool,
}

const SELECT: &str = "SELECT t.id, t.account_id, a.name, t.posted_on, t.amount_cents, t.merchant, t.category, t.is_rental, t.note, t.source, t.pending
    FROM transactions t JOIN accounts a ON a.id = t.account_id WHERE t.archived_at IS NULL";

fn row(r: &Row) -> rusqlite::Result<Txn> {
    Ok(Txn {
        id: r.get(0)?,
        account_id: r.get(1)?,
        account_name: r.get(2)?,
        posted_on: r.get(3)?,
        amount_cents: r.get(4)?,
        merchant: r.get(5)?,
        category: r.get(6)?,
        is_rental: r.get::<_, i64>(7)? != 0,
        note: r.get(8)?,
        source: r.get(9)?,
        pending: r.get::<_, i64>(10)? != 0,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Filter {
    pub account_id: Option<String>,
    /// `YYYY-MM`
    pub month: Option<String>,
    #[serde(default)]
    pub untagged: bool,
    #[serde(default)]
    pub rental: bool,
    pub category: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
}

pub fn list(conn: &Connection, f: &Filter) -> Result<Vec<Txn>, DbError> {
    let mut sql = SELECT.to_string();
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    if let Some(a) = &f.account_id {
        args.push(Box::new(a.clone()));
        sql += &format!(" AND t.account_id = ?{}", args.len());
    }
    if let Some(m) = &f.month {
        args.push(Box::new(format!("{m}%")));
        sql += &format!(" AND t.posted_on LIKE ?{}", args.len());
    }
    if f.untagged {
        sql += " AND (t.category IS NULL OR t.category = '')";
    }
    if f.rental {
        sql += " AND t.is_rental = 1";
    }
    if let Some(c) = &f.category {
        args.push(Box::new(c.clone()));
        sql += &format!(" AND t.category = ?{}", args.len());
    }
    if let Some(s) = f.search.as_ref().filter(|s| !s.trim().is_empty()) {
        args.push(Box::new(format!("%{}%", s.trim())));
        sql += &format!(" AND (t.merchant LIKE ?{0} OR t.note LIKE ?{0})", args.len());
    }
    sql += &format!(" ORDER BY t.posted_on DESC, t.created_at DESC LIMIT {}", f.limit.unwrap_or(500).clamp(1, 5000));
    let mut stmt = conn.prepare(&sql)?;
    let refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|b| b.as_ref()).collect();
    let rows = stmt.query_map(refs.as_slice(), row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get(conn: &Connection, id: &str) -> Result<Txn, DbError> {
    conn.query_row(&format!("{SELECT} AND t.id = ?1"), params![id], row).optional()?.ok_or(DbError::NotFound)
}

#[derive(Debug, Clone, Deserialize)]
pub struct TxnInput {
    pub account_id: String,
    pub posted_on: String,
    pub amount_cents: i64,
    pub merchant: Option<String>,
    pub category: Option<String>,
    #[serde(default)]
    pub is_rental: bool,
    pub note: Option<String>,
}

pub fn add(conn: &Connection, t: &TxnInput) -> Result<Txn, DbError> {
    accounts::get(conn, &t.account_id)?;
    let d = date(&t.posted_on)?;
    let id = ids::new_id();
    let (cat, rental) = match t.category.as_ref().filter(|c| !c.is_empty()) {
        Some(c) => (Some(c.clone()), t.is_rental),
        None => auto_tag(conn, t.merchant.as_deref().unwrap_or(""))?.unwrap_or((None, t.is_rental)),
    };
    conn.execute(
        "INSERT INTO transactions (id, account_id, posted_on, amount_cents, merchant, category, is_rental, note, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'manual', ?9)",
        params![id, t.account_id, ymd(d), t.amount_cents, t.merchant, cat, (rental || t.is_rental) as i64, t.note, ids::now_iso()],
    )?;
    get(conn, &id)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tag {
    pub category: Option<String>,
    pub is_rental: Option<bool>,
    pub note: Option<String>,
    /// Also make a rule: tag this merchant the same way from now on.
    #[serde(default)]
    pub remember: bool,
}

/// Tags one or more transactions.
pub fn tag(conn: &Connection, ids_: &[String], t: &Tag) -> Result<usize, DbError> {
    let mut n = 0;
    for id in ids_ {
        let cur = get(conn, id)?;
        let cat = t.category.clone().or(cur.category.clone()).filter(|c| !c.trim().is_empty());
        let rental = t.is_rental.unwrap_or(cur.is_rental);
        let note = t.note.clone().or(cur.note.clone());
        n += conn.execute(
            "UPDATE transactions SET category = ?2, is_rental = ?3, note = ?4 WHERE id = ?1",
            params![id, cat, rental as i64, note],
        )?;
        if t.remember {
            if let Some(m) = &cur.merchant {
                let pattern = merchant_key(m);
                if !pattern.is_empty() {
                    add_rule(conn, &pattern, cat.as_deref(), rental)?;
                }
            }
        }
    }
    Ok(n)
}

/// Soft delete.
pub fn archive(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("UPDATE transactions SET archived_at = ?2 WHERE id = ?1", params![id, ids::now_iso()])?;
    Ok(())
}

/// A merchant name without store numbers and noise, for matching:
/// "SQ *FRED MEYER #0123 ANCHORAGE" -> "fred meyer anchorage".
pub fn merchant_key(m: &str) -> String {
    let lower = m.to_lowercase();
    let mut s = lower.as_str();
    for p in ["sq *", "sq*", "tst*", "tst* ", "paypal *", "pp*", "sp *", "dd *", "purchase authorized on"] {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest;
        }
    }
    let words: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '&')
        .filter(|w| !w.is_empty() && !w.chars().any(|c| c.is_ascii_digit()))
        .map(|w| w.to_string())
        .collect();
    words.into_iter().take(3).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TagRule {
    pub id: String,
    pub pattern: String,
    pub category: Option<String>,
    pub is_rental: bool,
}

pub fn rules(conn: &Connection) -> Result<Vec<TagRule>, DbError> {
    let mut stmt = conn.prepare("SELECT id, pattern, category, is_rental FROM tag_rules ORDER BY length(pattern) DESC, pattern")?;
    let rows = stmt
        .query_map([], |r| Ok(TagRule { id: r.get(0)?, pattern: r.get(1)?, category: r.get(2)?, is_rental: r.get::<_, i64>(3)? != 0 }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn add_rule(conn: &Connection, pattern: &str, category: Option<&str>, is_rental: bool) -> Result<(), DbError> {
    let p = pattern.trim().to_lowercase();
    if p.is_empty() {
        return Err(DbError::Invalid("Type some text to match.".into()));
    }
    conn.execute("DELETE FROM tag_rules WHERE pattern = ?1", params![p])?;
    conn.execute(
        "INSERT INTO tag_rules (id, pattern, category, is_rental, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ids::new_id(), p, category, is_rental as i64, ids::now_iso()],
    )?;
    Ok(())
}

/// Rules are settings, not records, so they are removed for real.
pub fn delete_rule(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM tag_rules WHERE id = ?1", params![id])?;
    Ok(())
}

/// The longest matching rule wins.
pub fn auto_tag(conn: &Connection, merchant: &str) -> Result<Option<(Option<String>, bool)>, DbError> {
    let m = merchant.to_lowercase();
    Ok(rules(conn)?.into_iter().find(|r| m.contains(&r.pattern) || merchant_key(merchant).contains(&r.pattern)).map(|r| (r.category, r.is_rental)))
}

/// Tags every untagged transaction that a rule now matches.
pub fn apply_rules(conn: &Connection) -> Result<usize, DbError> {
    let untagged = list(conn, &Filter { untagged: true, limit: Some(5000), ..Default::default() })?;
    let mut n = 0;
    for t in untagged {
        if let Some((cat, rental)) = auto_tag(conn, t.merchant.as_deref().unwrap_or(""))? {
            n += conn.execute("UPDATE transactions SET category = ?2, is_rental = max(is_rental, ?3) WHERE id = ?1", params![t.id, cat, rental as i64])?;
        }
    }
    Ok(n)
}

// ---- CSV import ----

#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub mapping: Mapping,
    /// The first rows as they would be saved, so you can check the signs.
    pub parsed: Vec<csv::Parsed>,
    pub bad_rows: usize,
}

fn read(path: &str) -> Result<Vec<Vec<String>>, DbError> {
    let meta = std::fs::metadata(path).map_err(|_| DbError::Invalid("Can't open that file.".into()))?;
    if meta.len() > MAX_CSV_BYTES {
        return Err(DbError::Invalid("That file is over 20 MB. Export a shorter date range.".into()));
    }
    let bytes = std::fs::read(path).map_err(|_| DbError::Invalid("Can't read that file.".into()))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(csv::parse(&text))
}

pub fn preview(path: &str, mapping: Option<Mapping>) -> Result<Preview, DbError> {
    let rows = read(path)?;
    if rows.is_empty() {
        return Err(DbError::Invalid("That file is empty.".into()));
    }
    let mapping = mapping.unwrap_or_else(|| csv::guess(&rows));
    let (parsed, bad) = csv::apply(&rows, &mapping);
    Ok(Preview { rows: rows.iter().take(8).cloned().collect(), total_rows: rows.len(), parsed: parsed.into_iter().take(8).collect(), bad_rows: bad, mapping })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImportResult {
    pub added: usize,
    pub duplicates: usize,
    pub bad_rows: usize,
    pub tagged: usize,
}

/// Imports a CSV into one account. Running it twice adds nothing new:
/// each row gets an id from its content, and repeats of the same row in
/// one file are told apart by a counter.
pub fn import(conn: &Connection, path: &str, account_id: &str, mapping: &Mapping) -> Result<ImportResult, DbError> {
    accounts::get(conn, account_id)?;
    let rows = read(path)?;
    let (parsed, bad) = csv::apply(&rows, mapping);
    import_parsed(conn, account_id, &parsed, bad)
}

pub fn import_parsed(conn: &Connection, account_id: &str, parsed: &[csv::Parsed], bad: usize) -> Result<ImportResult, DbError> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut res = ImportResult { added: 0, duplicates: 0, bad_rows: bad, tagged: 0 };
    let now = ids::now_iso();
    for p in parsed {
        let base = format!("{account_id}|{}|{}|{}", ymd(p.posted_on), p.amount_cents, p.merchant);
        let n = seen.entry(base.clone()).or_insert(0);
        *n += 1;
        let ext = format!("csv:{}", sha256_hex(format!("{base}|{n}").as_bytes()));
        // A rule wins. Otherwise use the bank's category, if any.
        let tag = auto_tag(conn, &p.merchant)?.or_else(|| p.category.clone().map(|c| (Some(c), false)));
        let added = conn.execute(
            "INSERT OR IGNORE INTO transactions (id, account_id, posted_on, amount_cents, merchant, category, is_rental, external_id, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'csv', ?9)",
            params![ids::new_id(), account_id, ymd(p.posted_on), p.amount_cents, p.merchant,
                tag.as_ref().and_then(|t| t.0.clone()), tag.as_ref().map(|t| t.1).unwrap_or(false) as i64, ext, now],
        )?;
        if added == 1 {
            res.added += 1;
            if tag.as_ref().is_some_and(|t| t.0.is_some()) {
                res.tagged += 1;
            }
        } else {
            res.duplicates += 1;
        }
    }
    Ok(res)
}

// ---- Categories and budgets ----

pub fn categories(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut out: Vec<String> = CATEGORIES.iter().map(|s| s.to_string()).collect();
    let mut stmt = conn.prepare(
        "SELECT DISTINCT category FROM transactions WHERE category IS NOT NULL AND category != ''
         UNION SELECT category FROM budgets UNION SELECT category FROM tag_rules WHERE category IS NOT NULL",
    )?;
    for c in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let c = c?;
        if !out.contains(&c) {
            out.push(c);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BudgetLine {
    pub category: String,
    pub monthly_cents: i64,
    /// Spent this month (positive).
    pub spent_cents: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BudgetView {
    pub month: String,
    pub lines: Vec<BudgetLine>,
    /// Spending in categories with no budget.
    pub other_cents: i64,
    pub untagged_count: i64,
    pub income_cents: i64,
}

/// Spending per category in a month (positive cents). Refunds count against spending.
fn spending(conn: &Connection, month: &str) -> Result<HashMap<String, i64>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT coalesce(t.category, ''), -sum(t.amount_cents) FROM transactions t JOIN accounts a ON a.id = t.account_id
         WHERE t.archived_at IS NULL AND t.posted_on LIKE ?1 GROUP BY coalesce(t.category, '')",
    )?;
    let rows = stmt.query_map(params![format!("{month}%")], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out = HashMap::new();
    for r in rows {
        let (c, v) = r?;
        out.insert(c, v);
    }
    Ok(out)
}

pub fn budget_view(conn: &Connection, month: Option<String>) -> Result<BudgetView, DbError> {
    let today = ids::local_today(Utc::now());
    let month = month.unwrap_or_else(|| format!("{:04}-{:02}", today.year(), today.month()));
    let spent = spending(conn, &month)?;
    let mut stmt = conn.prepare("SELECT category, monthly_cents FROM budgets ORDER BY category")?;
    let lines: Vec<BudgetLine> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|(c, m)| BudgetLine { spent_cents: spent.get(&c).copied().unwrap_or(0).max(0), category: c, monthly_cents: m })
        .collect();
    let other = spent
        .iter()
        .filter(|(c, _)| !c.is_empty() && !NOT_SPENDING.contains(&c.as_str()) && !lines.iter().any(|l| &l.category == *c))
        .map(|(_, v)| (*v).max(0))
        .sum();
    let untagged_count = conn.query_row(
        "SELECT count(*) FROM transactions WHERE archived_at IS NULL AND (category IS NULL OR category = '') AND posted_on LIKE ?1",
        params![format!("{month}%")],
        |r| r.get(0),
    )?;
    Ok(BudgetView { income_cents: -spent.get("Income").copied().unwrap_or(0), month, lines, other_cents: other, untagged_count })
}

pub fn set_budget(conn: &Connection, category: &str, monthly_cents: Option<i64>) -> Result<(), DbError> {
    let c = category.trim();
    if c.is_empty() {
        return Err(DbError::Invalid("Pick a category.".into()));
    }
    match monthly_cents {
        Some(m) if m >= 0 => {
            conn.execute(
                "INSERT INTO budgets (category, monthly_cents, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(category) DO UPDATE SET monthly_cents = ?2, updated_at = ?3",
                params![c, m, ids::now_iso()],
            )?;
        }
        Some(_) => return Err(DbError::Invalid("A budget can't be negative.".into())),
        // A budget line is a setting, so removing it is a real delete.
        None => {
            conn.execute("DELETE FROM budgets WHERE category = ?1", params![c])?;
        }
    }
    Ok(())
}

// ---- Rental report ----

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RentalReport {
    pub year: i32,
    pub income_cents: i64,
    pub expenses_cents: i64,
    pub by_category: Vec<(String, i64)>,
    pub rows: Vec<Txn>,
}

pub fn rental_report(conn: &Connection, year: i32) -> Result<RentalReport, DbError> {
    let mut stmt = conn.prepare(&format!("{SELECT} AND t.is_rental = 1 AND t.posted_on LIKE ?1 ORDER BY t.posted_on"))?;
    let rows = stmt.query_map(params![format!("{year:04}-%")], row)?.collect::<Result<Vec<_>, _>>()?;
    let income = rows.iter().filter(|t| t.amount_cents > 0).map(|t| t.amount_cents).sum();
    let expenses = rows.iter().filter(|t| t.amount_cents < 0).map(|t| -t.amount_cents).sum();
    let mut cats: HashMap<String, i64> = HashMap::new();
    for t in rows.iter().filter(|t| t.amount_cents < 0) {
        *cats.entry(t.category.clone().unwrap_or_else(|| "Untagged".into())).or_default() += -t.amount_cents;
    }
    let mut by_category: Vec<(String, i64)> = cats.into_iter().collect();
    by_category.sort_by_key(|c| std::cmp::Reverse(c.1));
    Ok(RentalReport { year, income_cents: income, expenses_cents: expenses, by_category, rows })
}

/// Writes the rental report as a CSV for tax time. Amounts as plain dollars.
pub fn export_rental_csv(conn: &Connection, year: i32, path: &str) -> Result<usize, DbError> {
    let r = rental_report(conn, year)?;
    let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = String::from("Date,Account,Merchant,Category,Amount,Note\n");
    for t in &r.rows {
        let neg = t.amount_cents < 0;
        let a = t.amount_cents.unsigned_abs();
        out += &format!(
            "{},{},{},{},{}{}.{:02},{}\n",
            t.posted_on,
            esc(&t.account_name),
            esc(t.merchant.as_deref().unwrap_or("")),
            esc(t.category.as_deref().unwrap_or("")),
            if neg { "-" } else { "" },
            a / 100,
            a % 100,
            esc(t.note.as_deref().unwrap_or(""))
        );
    }
    std::fs::write(path, out).map_err(|_| DbError::Invalid("Can't save the file there.".into()))?;
    Ok(r.rows.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::money::accounts::{checking, create};
    use chrono::NaiveDate;

    fn p(d: &str, a: i64, m: &str) -> csv::Parsed {
        csv::Parsed { posted_on: NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap(), amount_cents: a, merchant: m.into(), category: None }
    }

    #[test]
    fn merchant_keys() {
        assert_eq!(merchant_key("SQ *FRED MEYER #0123 ANCHORAGE AK"), "fred meyer anchorage");
        assert_eq!(merchant_key("NETFLIX.COM 866-579-7172"), "netflix com");
        assert_eq!(merchant_key("PURCHASE AUTHORIZED ON 12/19 CARRS"), "carrs");
    }

    #[test]
    fn import_twice_adds_nothing_and_keeps_true_repeats() {
        let c = test_conn();
        let a = create(&c, &checking(0)).unwrap();
        let rows = vec![p("2026-12-01", -500, "Coffee"), p("2026-12-01", -500, "Coffee"), p("2026-12-02", -2000, "Gas")];
        let r = import_parsed(&c, &a.id, &rows, 0).unwrap();
        assert_eq!(r.added, 3);
        let r = import_parsed(&c, &a.id, &rows, 0).unwrap();
        assert_eq!((r.added, r.duplicates), (0, 3));
    }

    #[test]
    fn rules_tag_on_import_and_remember() {
        let c = test_conn();
        let a = create(&c, &checking(0)).unwrap();
        add_rule(&c, "fred meyer", Some("Groceries"), false).unwrap();
        let r = import_parsed(&c, &a.id, &[p("2026-12-01", -5000, "FRED MEYER #12"), p("2026-12-03", -1500, "HOME DEPOT 44")], 0).unwrap();
        assert_eq!(r.tagged, 1);
        let hd = list(&c, &Filter { untagged: true, ..Default::default() }).unwrap();
        assert_eq!(hd.len(), 1);
        tag(&c, &[hd[0].id.clone()], &Tag { category: Some("Rental".into()), is_rental: Some(true), note: None, remember: true }).unwrap();
        let r = import_parsed(&c, &a.id, &[p("2026-12-09", -2500, "HOME DEPOT 99")], 0).unwrap();
        assert_eq!(r.tagged, 1);
        let rep = rental_report(&c, 2026).unwrap();
        assert_eq!(rep.expenses_cents, 4000);
    }

    #[test]
    fn budget_math() {
        let c = test_conn();
        let a = create(&c, &checking(0)).unwrap();
        for (amt, cat) in [(-4000, "Groceries"), (-1000, "Groceries"), (500, "Groceries"), (-3000, "Dining"), (200_000, "Income"), (-50_000, "Transfer")] {
            add(&c, &TxnInput { account_id: a.id.clone(), posted_on: "2026-12-05".into(), amount_cents: amt, merchant: None, category: Some(cat.into()), is_rental: false, note: None }).unwrap();
        }
        set_budget(&c, "Groceries", Some(40_000)).unwrap();
        let v = budget_view(&c, Some("2026-12".into())).unwrap();
        assert_eq!(v.lines[0].spent_cents, 4500);
        assert_eq!(v.other_cents, 3000);
        assert_eq!(v.income_cents, 200_000);
        set_budget(&c, "Groceries", None).unwrap();
        assert!(budget_view(&c, Some("2026-12".into())).unwrap().lines.is_empty());
    }
}

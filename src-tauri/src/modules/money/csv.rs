//! Bank CSV import, with our own small parser (spec: start simple, CSV first).
//!
//! Banks all export a little differently. `guess` looks at the first rows
//! and picks the date, description, and amount columns. The import screen
//! shows a preview so you can fix the guess before anything is saved.
//!
//! Amounts are parsed from text straight to cents. No floating point.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// Splits CSV text into rows of fields. Handles quotes, "" inside quotes,
/// commas and newlines inside quotes, CRLF, and a UTF-8 BOM.
pub fn parse(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                if row.iter().any(|f| !f.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            _ => field.push(c),
        }
    }
    row.push(field);
    if row.iter().any(|f| !f.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

/// "$1,234.56", "-12.5", "(40.00)", "12" to cents. `None` if it isn't money.
pub fn parse_amount(s: &str) -> Option<i64> {
    let mut t: String = s.trim().chars().filter(|c| !matches!(c, '$' | ',' | ' ')).collect();
    if t.is_empty() {
        return None;
    }
    let mut neg = false;
    if t.starts_with('(') && t.ends_with(')') {
        neg = true;
        t = t[1..t.len() - 1].to_string();
    }
    if let Some(rest) = t.strip_prefix('-') {
        neg = !neg;
        t = rest.to_string();
    } else if let Some(rest) = t.strip_prefix('+') {
        t = rest.to_string();
    }
    let (whole, frac) = match t.split_once('.') {
        Some((w, f)) => (w, f),
        None => (t.as_str(), ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) || frac.len() > 2 {
        return None;
    }
    let w: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let f: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse().ok()?,
    };
    let cents = w.checked_mul(100)?.checked_add(f)?;
    Some(if neg { -cents } else { cents })
}

/// Dates banks use: 2026-12-22, 12/22/2026, 12/22/26, 1/5/2026.
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    // Some banks add a time: keep only the date part.
    let s = s.split([' ', 'T']).next().unwrap_or(s);
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d);
    }
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() == 3 {
        let m: u32 = parts[0].parse().ok()?;
        let d: u32 = parts[1].parse().ok()?;
        let mut y: i32 = parts[2].parse().ok()?;
        if parts[2].len() == 2 {
            y += 2000;
        }
        return NaiveDate::from_ymd_opt(y, m, d);
    }
    None
}

/// Which column holds what. Indexes are 0-based.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Mapping {
    pub has_header: bool,
    pub date_col: Option<usize>,
    pub desc_col: Option<usize>,
    /// One signed amount column.
    pub amount_col: Option<usize>,
    /// Or two columns: money out and money in (both usually positive).
    pub debit_col: Option<usize>,
    pub credit_col: Option<usize>,
    /// The bank's own category, used as the tag when no rule matches.
    #[serde(default)]
    pub category_col: Option<usize>,
    /// Flip the sign of `amount_col`. Some card exports show purchases as positive.
    #[serde(default)]
    pub flip: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Parsed {
    pub posted_on: NaiveDate,
    /// Negative = money out.
    pub amount_cents: i64,
    pub merchant: String,
    /// The bank's category, if the file has one.
    pub category: Option<String>,
}

fn find(header: &[String], names: &[&str]) -> Option<usize> {
    let lower: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
    for n in names {
        if let Some(i) = lower.iter().position(|h| h == n) {
            return Some(i);
        }
    }
    for n in names {
        if let Some(i) = lower.iter().position(|h| h.contains(n)) {
            return Some(i);
        }
    }
    None
}

/// Guesses the mapping from the first rows.
pub fn guess(rows: &[Vec<String>]) -> Mapping {
    let mut m = Mapping::default();
    let Some(first) = rows.first() else { return m };
    let looks_like_header = first.iter().all(|f| parse_amount(f).is_none() && parse_date(f).is_none());
    if looks_like_header {
        m.has_header = true;
        m.date_col = find(first, &["posting date", "transaction date", "trans. date", "post date", "posted date", "date"]);
        m.desc_col = find(first, &["description", "merchant", "payee", "name", "memo", "details"]);
        m.debit_col = find(first, &["debit", "withdrawal", "money out"]);
        m.credit_col = find(first, &["credit", "deposit", "money in"]);
        m.amount_col = find(first, &["amount"]);
        m.category_col = find(first, &["category"]);
        if m.amount_col.is_some() {
            m.debit_col = None;
            m.credit_col = None;
        }
        return m;
    }
    // No header (Wells Fargo does this): find columns by what they hold.
    let sample = &rows[..rows.len().min(10)];
    let cols = first.len();
    let all = |pred: &dyn Fn(&str) -> bool, c: usize| sample.iter().all(|r| r.get(c).map(|f| pred(f)).unwrap_or(false));
    m.date_col = (0..cols).find(|&c| all(&|f| parse_date(f).is_some(), c));
    m.amount_col = (0..cols).find(|&c| Some(c) != m.date_col && all(&|f| parse_amount(f).is_some(), c));
    // Description: the column with the longest text on average.
    m.desc_col = (0..cols)
        .filter(|&c| Some(c) != m.date_col && Some(c) != m.amount_col)
        .max_by_key(|&c| sample.iter().map(|r| r.get(c).map(|f| f.len()).unwrap_or(0)).sum::<usize>());
    m
}

/// Turns rows into transactions. Rows that don't parse are counted, not saved.
pub fn apply(rows: &[Vec<String>], m: &Mapping) -> (Vec<Parsed>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    let body = if m.has_header { &rows[1.min(rows.len())..] } else { rows };
    for r in body {
        let date = m.date_col.and_then(|c| r.get(c)).and_then(|f| parse_date(f));
        let amount = if let Some(c) = m.amount_col {
            r.get(c).and_then(|f| parse_amount(f)).map(|a| if m.flip { -a } else { a })
        } else {
            let out_amt = m.debit_col.and_then(|c| r.get(c)).and_then(|f| parse_amount(f));
            let in_amt = m.credit_col.and_then(|c| r.get(c)).and_then(|f| parse_amount(f));
            match (out_amt, in_amt) {
                (Some(o), _) if o != 0 => Some(-o.abs()),
                (_, Some(i)) => Some(i.abs()),
                (Some(0), None) => Some(0),
                _ => None,
            }
        };
        let merchant = m.desc_col.and_then(|c| r.get(c)).map(|s| s.trim().to_string()).unwrap_or_default();
        let category = m.category_col.and_then(|c| r.get(c)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        match (date, amount) {
            (Some(d), Some(a)) => out.push(Parsed { posted_on: d, amount_cents: a, merchant, category }),
            _ => bad += 1,
        }
    }
    (out, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts() {
        assert_eq!(parse_amount("$1,234.56"), Some(123_456));
        assert_eq!(parse_amount("-12.5"), Some(-1250));
        assert_eq!(parse_amount("(40.00)"), Some(-4000));
        assert_eq!(parse_amount("12"), Some(1200));
        assert_eq!(parse_amount(".99"), Some(99));
        assert_eq!(parse_amount("+3.10"), Some(310));
        assert_eq!(parse_amount("1.234"), None);
        assert_eq!(parse_amount("abc"), None);
        assert_eq!(parse_amount(""), None);
        assert_eq!(parse_amount("12/22/2026"), None);
    }

    #[test]
    fn dates() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 22);
        assert_eq!(parse_date("2026-12-22"), d);
        assert_eq!(parse_date("12/22/2026"), d);
        assert_eq!(parse_date("12/22/26"), d);
        assert_eq!(parse_date("2026-12-22T00:00:00"), d);
        assert_eq!(parse_date("1/5/2026"), NaiveDate::from_ymd_opt(2026, 1, 5));
        assert_eq!(parse_date("Groceries"), None);
    }

    #[test]
    fn quotes_and_newlines() {
        let rows = parse("\u{feff}a,\"b, c\",\"say \"\"hi\"\"\"\r\n1,\"two\nlines\",3\n\n");
        assert_eq!(rows, vec![vec!["a", "b, c", "say \"hi\""], vec!["1", "two\nlines", "3"]]);
    }

    #[test]
    fn chase_style_header() {
        let text = "Transaction Date,Post Date,Description,Category,Type,Amount,Memo\n12/20/2026,12/21/2026,FRED MEYER #123,Groceries,Sale,-54.20,\n12/18/2026,12/19/2026,Payment Thank You,,Payment,200.00,\n";
        let rows = parse(text);
        let m = guess(&rows);
        assert!(m.has_header);
        assert_eq!((m.date_col, m.desc_col, m.amount_col), (Some(0), Some(2), Some(5)));
        let (t, bad) = apply(&rows, &m);
        assert_eq!(bad, 0);
        assert_eq!(t[0].amount_cents, -5420);
        assert_eq!(t[0].merchant, "FRED MEYER #123");
        assert_eq!(t[0].category.as_deref(), Some("Groceries"));
        assert_eq!(t[1].category, None);
        assert_eq!(t[1].amount_cents, 20_000);
    }

    #[test]
    fn debit_credit_columns() {
        let text = "Transaction Date,Posted Date,Card No.,Description,Category,Debit,Credit\n2026-12-20,2026-12-21,1234,NETFLIX.COM,Entertainment,15.49,\n2026-12-15,2026-12-16,1234,CAPITAL ONE AUTOPAY,Payment,,100.00\n";
        let rows = parse(text);
        let m = guess(&rows);
        assert_eq!((m.debit_col, m.credit_col, m.amount_col), (Some(5), Some(6), None));
        let (t, _) = apply(&rows, &m);
        assert_eq!(t[0].amount_cents, -1549);
        assert_eq!(t[1].amount_cents, 10_000);
    }

    #[test]
    fn no_header_wells_fargo_style() {
        let text = "\"12/20/2026\",\"-54.20\",\"*\",\"\",\"PURCHASE AUTHORIZED ON 12/19 CARRS\"\n\"12/19/2026\",\"1500.00\",\"*\",\"\",\"PAYROLL DEPOSIT\"\n";
        let rows = parse(text);
        let m = guess(&rows);
        assert!(!m.has_header);
        assert_eq!((m.date_col, m.amount_col, m.desc_col), (Some(0), Some(1), Some(4)));
        let (t, _) = apply(&rows, &m);
        assert_eq!(t[1].amount_cents, 150_000);
    }

    #[test]
    fn flip_and_bad_rows() {
        let rows = parse("Date,Description,Amount\n2026-12-01,Shop,25.00\nnot a date,X,1\n");
        let mut m = guess(&rows);
        m.flip = true;
        let (t, bad) = apply(&rows, &m);
        assert_eq!((t[0].amount_cents, bad), (-2500, 1));
    }
}

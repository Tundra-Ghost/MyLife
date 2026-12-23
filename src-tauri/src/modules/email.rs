//! Email logic that doesn't need the network: sorting what Gmail sends
//! into bills, receipts, shipping, and bookings, pulling out an amount and
//! a date, reading unsubscribe headers, and the "waiting on a reply" list.
//! Only the subject, sender, and what was pulled out are saved. Never the body.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::db::{ids, DbError};

/// Spec: "No reply in 3 days" alerts.
pub const WAIT_DAYS: i64 = 3;

/// One message's headers and preview, as read from Gmail.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Mail {
    pub id: String,
    pub thread_id: String,
    pub from: String,
    pub subject: String,
    pub snippet: String,
    pub date: String,
    pub unread: bool,
    #[serde(skip)]
    pub unsubscribe: Option<String>,
    #[serde(skip)]
    pub one_click: bool,
}

/// "Jane Doe <jane@x.com>" -> ("Jane Doe", "jane@x.com").
pub fn split_from(from: &str) -> (String, String) {
    match (from.find('<'), from.rfind('>')) {
        (Some(a), Some(b)) if b > a => {
            let name = from[..a].trim().trim_matches('"').to_string();
            let addr = from[a + 1..b].trim().to_lowercase();
            (if name.is_empty() { addr.clone() } else { name }, addr)
        }
        _ => (from.trim().to_string(), from.trim().to_lowercase()),
    }
}

/// Bill, receipt, shipping, or booking, by words in the subject and preview.
pub fn classify(subject: &str, snippet: &str) -> Option<&'static str> {
    let t = format!("{} {}", subject, snippet).to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if any(&["shipped", "out for delivery", "has been delivered", "tracking number", "on its way"]) {
        Some("shipping")
    } else if any(&["payment due", "bill is ready", "statement is ready", "amount due", "minimum payment", "autopay", "your bill", "invoice"]) {
        Some("bill")
    } else if any(&["reservation", "itinerary", "booking confirmation", "check-in", "flight", "confirmation number"]) {
        Some("booking")
    } else if any(&["receipt", "order confirmation", "your order", "thanks for your order", "order #", "purchase"]) {
        Some("receipt")
    } else {
        None
    }
}

/// The first dollar amount, like "$1,234.56", in cents.
pub fn amount_cents(text: &str) -> Option<i64> {
    let i = text.find('$')?;
    let num: String = text[i + 1..].chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').filter(|c| *c != ',').collect();
    let num = num.trim_end_matches('.');
    let (whole, frac) = num.split_once('.').unwrap_or((num, "0"));
    let w: i64 = whole.parse().ok()?;
    let f: i64 = format!("{:0<2}", &frac[..frac.len().min(2)]).parse().ok()?;
    Some(w * 100 + f)
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// A date like "Jan 15", "January 15, 2027", or "1/15/2027" in the text.
/// A month and day with no year means the next one on or after `today`.
pub fn find_date(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    let words: Vec<String> = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/').to_lowercase()).collect();
    for (i, w) in words.iter().enumerate() {
        // 1/15 or 1/15/2027
        let parts: Vec<&str> = w.split('/').collect();
        if parts.len() >= 2 && parts.len() <= 3 {
            if let (Ok(m), Ok(d)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                let y = parts.get(2).and_then(|y| y.parse::<i32>().ok()).map(|y| if y < 100 { 2000 + y } else { y });
                if let Some(x) = build(y, m, d, today) {
                    return Some(x);
                }
            }
        }
        // Jan 15 [2027]
        if let Some(m) = MONTHS.iter().position(|mm| w.starts_with(mm)).filter(|_| w.len() >= 3 && w.chars().all(|c| c.is_alphabetic())) {
            if let Some(d) = words.get(i + 1).and_then(|d| d.trim_end_matches(|c: char| c.is_alphabetic()).parse::<u32>().ok()) {
                let y = words.get(i + 2).and_then(|y| y.parse::<i32>().ok()).filter(|y| (2000..2100).contains(y));
                if let Some(x) = build(y, m as u32 + 1, d, today) {
                    return Some(x);
                }
            }
        }
    }
    None
}

fn build(y: Option<i32>, m: u32, d: u32, today: NaiveDate) -> Option<NaiveDate> {
    match y {
        Some(y) => NaiveDate::from_ymd_opt(y, m, d),
        None => {
            let this = NaiveDate::from_ymd_opt(today.year(), m, d)?;
            if this >= today - Duration::days(7) {
                Some(this)
            } else {
                NaiveDate::from_ymd_opt(today.year() + 1, m, d)
            }
        }
    }
}

/// Picks the best unsubscribe link from a List-Unsubscribe header.
/// Web links beat mailto. Returns (link, is_mailto).
pub fn unsubscribe_link(header: &str) -> Option<(String, bool)> {
    let links: Vec<&str> = header.split(',').map(|s| s.trim().trim_start_matches('<').trim_end_matches('>')).collect();
    links.iter().find(|l| l.starts_with("https://")).map(|l| (l.to_string(), false)).or_else(|| links.iter().find(|l| l.starts_with("mailto:")).map(|l| (l.to_string(), true)))
}

#[derive(Debug, Serialize)]
pub struct Find {
    pub msg_id: String,
    pub kind: String,
    pub sender: String,
    pub subject: String,
    pub amount_cents: Option<i64>,
    pub date_on: Option<String>,
}

/// Saves a find if it's new. Returns true if it was new.
pub fn save_find(conn: &Connection, m: &Mail, now: DateTime<Utc>) -> Result<Option<&'static str>, DbError> {
    let seen: Option<i64> = conn.query_row("SELECT 1 FROM email_finds WHERE msg_id = ?1", params![m.id], |r| r.get(0)).optional()?;
    if seen.is_some() {
        return Ok(None);
    }
    let Some(kind) = classify(&m.subject, &m.snippet) else { return Ok(None) };
    let text = format!("{} {}", m.subject, m.snippet);
    let date = find_date(&text, ids::local_today(now)).map(|d| d.format("%Y-%m-%d").to_string());
    conn.execute(
        "INSERT INTO email_finds (msg_id, kind, sender, subject, amount_cents, date_on, found_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![m.id, kind, split_from(&m.from).0, m.subject, amount_cents(&text), date, ids::to_iso(now)],
    )?;
    Ok(Some(kind))
}

pub fn finds(conn: &Connection) -> Result<Vec<Find>, DbError> {
    let mut q = conn.prepare("SELECT msg_id, kind, sender, subject, amount_cents, date_on FROM email_finds WHERE status = 'new' ORDER BY found_at DESC LIMIT 50")?;
    let v = q
        .query_map([], |r| Ok(Find { msg_id: r.get(0)?, kind: r.get(1)?, sender: r.get(2)?, subject: r.get(3)?, amount_cents: r.get(4)?, date_on: r.get(5)? }))?
        .collect::<Result<_, _>>()?;
    Ok(v)
}

pub fn get_find(conn: &Connection, msg_id: &str) -> Result<Find, DbError> {
    conn.query_row("SELECT msg_id, kind, sender, subject, amount_cents, date_on FROM email_finds WHERE msg_id = ?1", params![msg_id], |r| {
        Ok(Find { msg_id: r.get(0)?, kind: r.get(1)?, sender: r.get(2)?, subject: r.get(3)?, amount_cents: r.get(4)?, date_on: r.get(5)? })
    })
    .optional()?
    .ok_or(DbError::NotFound)
}

pub fn set_find_status(conn: &Connection, msg_id: &str, status: &str) -> Result<(), DbError> {
    conn.execute("UPDATE email_finds SET status = ?2 WHERE msg_id = ?1", params![msg_id, status])?;
    Ok(())
}

/// A link that opens the message in Gmail.
pub fn gmail_link(msg_id: &str) -> String {
    format!("https://mail.google.com/mail/u/0/#all/{msg_id}")
}

/// Turns a find into the right thing: a task to pay a bill, a receipt,
/// a travel booking, or a reminder for a package.
pub fn add_find(conn: &Connection, msg_id: &str, now: DateTime<Utc>) -> Result<String, DbError> {
    use crate::modules::life::items::{save, ItemInput};
    use crate::modules::tasks;
    use serde_json::{json, Map};
    let f = get_find(conn, msg_id)?;
    let money = f.amount_cents.map(|c| format!(" ${}.{:02}", c / 100, c % 100)).unwrap_or_default();
    let note = format!("From email: {}\n{}", f.subject, gmail_link(&f.msg_id));
    let made = match f.kind.as_str() {
        "bill" => {
            tasks::create(
                conn,
                &tasks::NewTask {
                    title: format!("Pay {}{}", f.sender, money),
                    energy: Some(tasks::Energy::Low),
                    est_minutes: Some(5),
                    data: tasks::TaskData { due_on: f.date_on.clone(), notes: Some(note), ..Default::default() },
                },
            )?;
            "Added a task to pay it."
        }
        "receipt" => {
            let mut d = Map::new();
            d.insert("store".into(), json!(f.sender));
            d.insert("bought_on".into(), json!(ids::local_today(now).format("%Y-%m-%d").to_string()));
            if let Some(c) = f.amount_cents {
                d.insert("price_cents".into(), json!(c));
            }
            d.insert("notes".into(), json!(note));
            save(conn, None, &ItemInput { module: "receipts".into(), kind: "receipt".into(), title: f.subject.chars().take(80).collect(), data: d }, now)?;
            "Added to Receipts."
        }
        "booking" => {
            let mut d = Map::new();
            d.insert("notes".into(), json!(note));
            save(conn, None, &ItemInput { module: "travel".into(), kind: "booking".into(), title: f.subject.chars().take(80).collect(), data: d }, now)?;
            "Added to Travel bookings. Add the date there."
        }
        _ => {
            tasks::create(
                conn,
                &tasks::NewTask {
                    title: format!("Watch for package: {}", f.sender),
                    energy: Some(tasks::Energy::Low),
                    est_minutes: Some(2),
                    data: tasks::TaskData { due_on: f.date_on.clone(), notes: Some(note), ..Default::default() },
                },
            )?;
            "Added a task to watch for it."
        }
    };
    set_find_status(conn, msg_id, "added")?;
    Ok(made.to_string())
}

#[derive(Debug, Serialize)]
pub struct Waiting {
    pub thread_id: String,
    pub subject: String,
    pub since: String,
    pub msg_count: i64,
}

pub fn wait_on(conn: &Connection, thread_id: &str, subject: &str, msg_count: i64, now: DateTime<Utc>) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO email_waiting (thread_id, subject, msg_count, since) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(thread_id) DO UPDATE SET msg_count = ?3, since = ?4, done_at = NULL",
        params![thread_id, subject, msg_count, ids::to_iso(now)],
    )?;
    Ok(())
}

pub fn waiting(conn: &Connection) -> Result<Vec<Waiting>, DbError> {
    let mut q = conn.prepare("SELECT thread_id, subject, since, msg_count FROM email_waiting WHERE done_at IS NULL ORDER BY since")?;
    let v = q.query_map([], |r| Ok(Waiting { thread_id: r.get(0)?, subject: r.get(1)?, since: r.get(2)?, msg_count: r.get(3)? }))?.collect::<Result<_, _>>()?;
    Ok(v)
}

pub fn stop_waiting(conn: &Connection, thread_id: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    conn.execute("UPDATE email_waiting SET done_at = ?2 WHERE thread_id = ?1", params![thread_id, ids::to_iso(now)])?;
    Ok(())
}

/// After a check of each thread: a reply clears it, and 3 quiet days alert once.
pub fn check_waiting(conn: &Connection, counts: &[(String, i64)], now: DateTime<Utc>) -> Result<usize, DbError> {
    let mut alerts = 0;
    for w in waiting(conn)? {
        let Some((_, n)) = counts.iter().find(|(t, _)| *t == w.thread_id) else { continue };
        if *n > w.msg_count {
            stop_waiting(conn, &w.thread_id, now)?;
            continue;
        }
        let since = DateTime::parse_from_rfc3339(&w.since).map(|d| d.with_timezone(&Utc)).unwrap_or(now);
        if now - since >= Duration::days(WAIT_DAYS)
            && crate::modules::life::alert_once(conn, &format!("mail:wait:{}:{}", w.thread_id, w.since), &format!("No reply yet: {}", w.subject), now, 2, false, None)?.is_some()
        {
            alerts += 1;
        }
    }
    Ok(alerts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn sorts_mail() {
        assert_eq!(classify("Your Chugach Electric bill is ready", "Amount due $84.12"), Some("bill"));
        assert_eq!(classify("Your order has shipped", ""), Some("shipping"));
        assert_eq!(classify("Thanks for your order", "Order #123 total $19.99"), Some("receipt"));
        assert_eq!(classify("Your flight to SEA", "Confirmation number ABC123"), Some("booking"));
        assert_eq!(classify("Weekly newsletter", "Top stories"), None);
    }

    #[test]
    fn pulls_amounts_and_dates() {
        assert_eq!(amount_cents("Amount due $1,234.56 by Jan 15"), Some(123456));
        assert_eq!(amount_cents("Total $20."), Some(2000));
        assert_eq!(amount_cents("$5.5 off"), Some(550));
        assert_eq!(amount_cents("no money"), None);
        let today = d("2026-12-23");
        assert_eq!(find_date("Payment due Jan 15", today), Some(d("2027-01-15")));
        assert_eq!(find_date("due December 28, 2026.", today), Some(d("2026-12-28")));
        assert_eq!(find_date("Pay by 1/5/2027", today), Some(d("2027-01-05")));
        assert_eq!(find_date("Mayor says hi", today), None);
    }

    #[test]
    fn senders_and_unsubscribe() {
        assert_eq!(split_from("\"Jane Doe\" <Jane@X.com>"), ("Jane Doe".into(), "jane@x.com".into()));
        assert_eq!(unsubscribe_link("<mailto:u@x.com>, <https://x.com/u?id=1>"), Some(("https://x.com/u?id=1".into(), false)));
        assert_eq!(unsubscribe_link("<mailto:u@x.com>"), Some(("mailto:u@x.com".into(), true)));
        assert_eq!(unsubscribe_link("<http://insecure.com>"), None);
    }

    #[test]
    fn finds_and_waiting() {
        let c = crate::modules::life::test_util::conn();
        let now = Utc::now();
        let m = Mail { id: "m1".into(), from: "Chugach Electric <bills@chugach.com>".into(), subject: "Your bill is ready".into(), snippet: "Amount due $84.12".into(), ..Default::default() };
        assert_eq!(save_find(&c, &m, now).unwrap(), Some("bill"));
        assert_eq!(save_find(&c, &m, now).unwrap(), None);
        assert_eq!(finds(&c).unwrap().len(), 1);
        add_find(&c, "m1", now).unwrap();
        assert!(finds(&c).unwrap().is_empty());
        let t: String = c.query_row("SELECT title FROM items WHERE module = 'tasks'", [], |r| r.get(0)).unwrap();
        assert_eq!(t, "Pay Chugach Electric $84.12");

        wait_on(&c, "t1", "Lease question", 1, now - Duration::days(4)).unwrap();
        wait_on(&c, "t2", "Quote", 2, now).unwrap();
        assert_eq!(check_waiting(&c, &[("t1".into(), 1), ("t2".into(), 3)], now).unwrap(), 1);
        assert_eq!(waiting(&c).unwrap().len(), 1, "t2 got a reply");
        assert_eq!(check_waiting(&c, &[("t1".into(), 1)], now).unwrap(), 0, "alerts once");
    }
}

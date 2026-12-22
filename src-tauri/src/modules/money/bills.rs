//! Bills: every bill is a calendar event with a 5-day reminder and a
//! one-tap "paid" (spec: Bills on the calendar).
//!
//! A bill repeats by an RRULE counted from its first due date. Payments
//! are recorded per due date in `bill_payments`, so missing one month never
//! hides the next. Card and loan payments are bills too: their amount
//! comes from the payoff plan.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::accounts::{self, Account, BalanceChange};
use super::{close_alerts, date, dates_between, monthly_rrule, plan, ymd};
use crate::db::{ids, DbError};
use crate::modules::calendar::{self, EventInput};
use crate::scheduler::reminders::local_midnight;

/// Unpaid bills older than this stop showing as overdue.
pub const OVERDUE_DAYS: i64 = 35;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    Once,
    Weekly,
    Biweekly,
    Monthly,
    Quarterly,
    Yearly,
}

pub fn rrule_for(repeat: Repeat, first: NaiveDate) -> String {
    match repeat {
        Repeat::Once => "FREQ=DAILY;COUNT=1".into(),
        Repeat::Weekly => "FREQ=WEEKLY".into(),
        Repeat::Biweekly => "FREQ=WEEKLY;INTERVAL=2".into(),
        Repeat::Monthly => monthly_rrule(first.day()),
        Repeat::Quarterly => format!("{};INTERVAL=3", monthly_rrule(first.day())),
        Repeat::Yearly => "FREQ=YEARLY".into(),
    }
}

pub fn repeat_of(rrule: &str) -> Repeat {
    if rrule.contains("COUNT=1") {
        Repeat::Once
    } else if rrule.contains("WEEKLY") {
        if rrule.contains("INTERVAL=2") { Repeat::Biweekly } else { Repeat::Weekly }
    } else if rrule.contains("YEARLY") {
        Repeat::Yearly
    } else if rrule.contains("INTERVAL=3") {
        Repeat::Quarterly
    } else {
        Repeat::Monthly
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Bill {
    pub id: String,
    pub name: String,
    /// `None` = it changes each time (like power).
    pub amount_cents: Option<i64>,
    pub account_id: Option<String>,
    pub repeat: Repeat,
    pub rrule: String,
    pub first_due_on: String,
    pub autopay: bool,
    pub category: Option<String>,
    pub is_rental: bool,
    pub debt_account_id: Option<String>,
    /// Next unpaid due date on or after today.
    pub next_due_on: Option<String>,
    /// Unpaid past due dates (last 35 days).
    pub overdue: Vec<String>,
    /// For card payments: what the plan says to pay this month.
    pub planned_cents: Option<i64>,
    pub last_paid_on: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BillInput {
    pub name: String,
    pub amount_cents: Option<i64>,
    #[serde(default)]
    pub account_id: Option<String>,
    pub repeat: Repeat,
    pub first_due_on: String,
    #[serde(default)]
    pub autopay: bool,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub is_rental: bool,
}

struct Raw {
    id: String,
    name: String,
    amount_cents: Option<i64>,
    account_id: Option<String>,
    rrule: String,
    first_due_on: Option<String>,
    autopay: bool,
    category: Option<String>,
    is_rental: bool,
    debt_account_id: Option<String>,
    created_at: String,
}

const SELECT: &str = "SELECT id, name, amount_cents, account_id, rrule, first_due_on, autopay, category, is_rental, debt_account_id, created_at FROM bills";

fn raw(r: &Row) -> rusqlite::Result<Raw> {
    Ok(Raw {
        id: r.get(0)?,
        name: r.get(1)?,
        amount_cents: r.get(2)?,
        account_id: r.get(3)?,
        rrule: r.get(4)?,
        first_due_on: r.get(5)?,
        autopay: r.get::<_, i64>(6)? != 0,
        category: r.get(7)?,
        is_rental: r.get::<_, i64>(8)? != 0,
        debt_account_id: r.get(9)?,
        created_at: r.get(10)?,
    })
}

fn first_due(r: &Raw) -> NaiveDate {
    r.first_due_on
        .as_deref()
        .and_then(|s| date(s).ok())
        .unwrap_or_else(|| ids::local_today(DateTime::parse_from_rfc3339(&r.created_at).map(|d| d.with_timezone(&Utc)).unwrap_or_else(|_| Utc::now())))
}

fn paid_dates(conn: &Connection, bill_id: &str) -> Result<Vec<String>, DbError> {
    let mut stmt = conn.prepare("SELECT due_on FROM bill_payments WHERE bill_id = ?1")?;
    let rows = stmt.query_map(params![bill_id], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
    Ok(rows)
}

/// Unpaid due dates from 35 days ago up to `to`.
pub fn unpaid_between(conn: &Connection, bill_id: &str, rrule: &str, first: NaiveDate, today: NaiveDate, to: NaiveDate) -> Result<Vec<NaiveDate>, DbError> {
    let paid = paid_dates(conn, bill_id)?;
    Ok(dates_between(rrule, first, today - Duration::days(OVERDUE_DAYS), to)
        .into_iter()
        .filter(|d| !paid.contains(&ymd(*d)))
        .collect())
}

fn build(conn: &Connection, r: Raw, today: NaiveDate, planned: &plan::PlannedPayments) -> Result<Bill, DbError> {
    let first = first_due(&r);
    let unpaid = unpaid_between(conn, &r.id, &r.rrule, first, today, today + Duration::days(400))?;
    let overdue: Vec<String> = unpaid.iter().filter(|d| **d < today).map(|d| ymd(*d)).collect();
    let next = unpaid.iter().find(|d| **d >= today).map(|d| ymd(*d));
    let last_paid_on: Option<String> = conn
        .query_row("SELECT max(paid_on) FROM bill_payments WHERE bill_id = ?1", params![r.id], |x| x.get(0))
        .optional()?
        .flatten();
    let planned_cents = r.debt_account_id.as_ref().and_then(|a| planned.get(a).copied());
    Ok(Bill {
        repeat: repeat_of(&r.rrule),
        first_due_on: ymd(first),
        id: r.id,
        name: r.name,
        amount_cents: r.amount_cents,
        account_id: r.account_id,
        rrule: r.rrule,
        autopay: r.autopay,
        category: r.category,
        is_rental: r.is_rental,
        debt_account_id: r.debt_account_id,
        next_due_on: next,
        overdue,
        planned_cents,
        last_paid_on,
    })
}

/// Every active bill, soonest due first.
pub fn list(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Bill>, DbError> {
    let today = ids::local_today(now);
    let planned = plan::planned_payments(conn)?;
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE archived_at IS NULL"))?;
    let raws = stmt.query_map([], raw)?.collect::<Result<Vec<_>, _>>()?;
    let mut out = raws.into_iter().map(|r| build(conn, r, today, &planned)).collect::<Result<Vec<_>, _>>()?;
    out.sort_by(|a, b| {
        let ka = a.overdue.first().or(a.next_due_on.as_ref()).cloned().unwrap_or_else(|| "9999".into());
        let kb = b.overdue.first().or(b.next_due_on.as_ref()).cloned().unwrap_or_else(|| "9999".into());
        ka.cmp(&kb).then(a.name.cmp(&b.name))
    });
    Ok(out)
}

pub fn get(conn: &Connection, id: &str) -> Result<Bill, DbError> {
    let r = conn.query_row(&format!("{SELECT} WHERE id = ?1"), params![id], raw).optional()?.ok_or(DbError::NotFound)?;
    build(conn, r, ids::local_today(Utc::now()), &plan::planned_payments(conn)?)
}

fn validate(b: &BillInput) -> Result<NaiveDate, DbError> {
    if b.name.trim().is_empty() {
        return Err(DbError::Invalid("Give the bill a name.".into()));
    }
    if b.amount_cents.unwrap_or(0) < 0 {
        return Err(DbError::Invalid("Enter the amount as a positive number.".into()));
    }
    date(&b.first_due_on)
}

fn event_input(name: &str, first: NaiveDate, rrule: &str) -> EventInput {
    EventInput {
        title: format!("Bill: {name}"),
        starts_at: ids::to_iso(local_midnight(first)),
        ends_at: Some(ids::to_iso(local_midnight(first + Duration::days(1)))),
        all_day: true,
        rrule: Some(rrule.to_string()),
        item_id: None,
    }
}

fn event_id(conn: &Connection, id: &str) -> Result<Option<String>, DbError> {
    Ok(conn.query_row("SELECT event_id FROM bills WHERE id = ?1", params![id], |r| r.get(0)).optional()?.flatten())
}

fn sync_event(conn: &Connection, id: &str, name: &str, first: NaiveDate, rrule: &str) -> Result<(), DbError> {
    let input = event_input(name, first, rrule);
    match event_id(conn, id)? {
        Some(e) if calendar::get(conn, &e).is_ok() => {
            calendar::update(conn, &e, &input)?;
        }
        _ => {
            let ev = calendar::create(conn, &input)?;
            conn.execute("UPDATE bills SET event_id = ?2 WHERE id = ?1", params![id, ev.id])?;
        }
    }
    Ok(())
}

pub fn create(conn: &Connection, b: &BillInput) -> Result<Bill, DbError> {
    let first = validate(b)?;
    let id = ids::new_id();
    let now = ids::now_iso();
    let rrule = rrule_for(b.repeat, first);
    conn.execute(
        "INSERT INTO bills (id, name, amount_cents, account_id, rrule, autopay, first_due_on, category, is_rental, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
        params![id, b.name.trim(), b.amount_cents, b.account_id, rrule, b.autopay as i64, ymd(first), b.category, b.is_rental as i64, now],
    )?;
    sync_event(conn, &id, b.name.trim(), first, &rrule)?;
    get(conn, &id)
}

pub fn update(conn: &Connection, id: &str, b: &BillInput) -> Result<Bill, DbError> {
    let first = validate(b)?;
    let old = get(conn, id)?;
    if old.debt_account_id.is_some() {
        return Err(DbError::Invalid("Change card payments on the account itself.".into()));
    }
    let rrule = rrule_for(b.repeat, first);
    conn.execute(
        "UPDATE bills SET name = ?2, amount_cents = ?3, account_id = ?4, rrule = ?5, autopay = ?6, first_due_on = ?7,
           category = ?8, is_rental = ?9, updated_at = ?10 WHERE id = ?1",
        params![id, b.name.trim(), b.amount_cents, b.account_id, rrule, b.autopay as i64, ymd(first), b.category, b.is_rental as i64, ids::now_iso()],
    )?;
    sync_event(conn, id, b.name.trim(), first, &rrule)?;
    get(conn, id)
}

/// Soft delete. Its calendar event goes too. Payment history stays.
pub fn archive(conn: &Connection, id: &str) -> Result<(), DbError> {
    if let Some(e) = event_id(conn, id)? {
        let _ = calendar::archive(conn, &e);
    }
    conn.execute("UPDATE bills SET archived_at = ?2, updated_at = ?2 WHERE id = ?1", params![id, ids::now_iso()])?;
    close_alerts(conn, &format!("bill:{id}:"))?;
    Ok(())
}

/// Creates or updates the "Pay <card>" bill for a debt account.
pub fn sync_debt_bill(conn: &Connection, a: &Account, due_day: u32) -> Result<(), DbError> {
    let today = ids::local_today(Utc::now());
    let rrule = monthly_rrule(due_day);
    // First due date: this month's due day, or next month's if it passed.
    let first = dates_between(&rrule, super::month_first(today), today, today + Duration::days(62))
        .into_iter()
        .next()
        .unwrap_or(today);
    let name = format!("Pay {}", a.name);
    let existing: Option<(String, String)> = conn
        .query_row("SELECT id, rrule FROM bills WHERE debt_account_id = ?1 AND archived_at IS NULL", params![a.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let id = match existing {
        Some((id, old_rrule)) => {
            // Keep the original first due date unless the due day changed.
            if old_rrule != rrule {
                conn.execute("UPDATE bills SET rrule = ?2, first_due_on = ?3 WHERE id = ?1", params![id, rrule, ymd(first)])?;
            }
            conn.execute("UPDATE bills SET name = ?2, updated_at = ?3 WHERE id = ?1", params![id, name, ids::now_iso()])?;
            id
        }
        None => {
            let id = ids::new_id();
            let now = ids::now_iso();
            conn.execute(
                "INSERT INTO bills (id, name, amount_cents, account_id, rrule, autopay, first_due_on, category, debt_account_id, created_at, updated_at)
                 VALUES (?1, ?2, NULL, NULL, ?3, 0, ?4, 'Debt payment', ?5, ?6, ?6)",
                params![id, name, rrule, ymd(first), a.id, now],
            )?;
            id
        }
    };
    let (rrule, first): (String, String) = conn.query_row("SELECT rrule, first_due_on FROM bills WHERE id = ?1", params![id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    sync_event(conn, &id, &name, date(&first)?, &rrule)
}

pub fn archive_debt_bill(conn: &Connection, account_id: &str) -> Result<(), DbError> {
    let id: Option<String> = conn
        .query_row("SELECT id FROM bills WHERE debt_account_id = ?1 AND archived_at IS NULL", params![account_id], |r| r.get(0))
        .optional()?;
    if let Some(id) = id {
        archive(conn, &id)?;
    }
    Ok(())
}

/// Marks one due date paid. For a card or loan with no bank link, the
/// amount also comes off the balance and is logged as a payment.
pub fn mark_paid(conn: &Connection, id: &str, due_on: &str, amount_cents: Option<i64>) -> Result<BalanceChange, DbError> {
    let bill = get(conn, id)?;
    let due = date(due_on)?;
    let today = ids::local_today(Utc::now());
    let amount = amount_cents.or(bill.amount_cents).or(bill.planned_cents);
    if amount.unwrap_or(0) < 0 {
        return Err(DbError::Invalid("Enter the amount as a positive number.".into()));
    }
    let pay_id = ids::new_id();
    let n = conn.execute(
        "INSERT OR IGNORE INTO bill_payments (id, bill_id, due_on, paid_on, amount_cents, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![pay_id, id, ymd(due), ymd(today), amount, ids::now_iso()],
    )?;
    close_alerts(conn, &format!("bill:{id}:{}", ymd(due)))?;
    let mut change = BalanceChange::default();
    if n == 1 {
        if let (Some(acct_id), Some(amt)) = (&bill.debt_account_id, amount) {
            let acct = accounts::get(conn, acct_id)?;
            if acct.source != "plaid" && amt > 0 {
                change = accounts::set_balance(conn, acct_id, (acct.balance_cents - amt).max(0))?;
                conn.execute(
                    "INSERT INTO transactions (id, account_id, posted_on, amount_cents, merchant, category, external_id, source, created_at)
                     VALUES (?1, ?2, ?3, ?4, 'Payment', 'Debt payment', ?5, 'manual', ?6)",
                    params![ids::new_id(), acct_id, ymd(today), amt, format!("billpay:{pay_id}"), ids::now_iso()],
                )?;
            }
        }
    }
    Ok(change)
}

/// Undoes "paid". A card payment that lowered the balance is put back.
pub fn unmark_paid(conn: &Connection, id: &str, due_on: &str) -> Result<(), DbError> {
    let bill = get(conn, id)?;
    let pay: Option<(String, Option<i64>)> = conn
        .query_row("SELECT id, amount_cents FROM bill_payments WHERE bill_id = ?1 AND due_on = ?2", params![id, due_on], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((pay_id, amount)) = pay else { return Ok(()) };
    if let Some(acct_id) = &bill.debt_account_id {
        let ext = format!("billpay:{pay_id}");
        let logged = conn.execute("DELETE FROM transactions WHERE external_id = ?1", params![ext])?;
        if logged == 1 {
            let acct = accounts::get(conn, acct_id)?;
            accounts::set_balance(conn, acct_id, acct.balance_cents + amount.unwrap_or(0))?;
        }
    }
    conn.execute("DELETE FROM bill_payments WHERE id = ?1", params![pay_id])?;
    Ok(())
}

/// Bills due from today through `days` ahead, unpaid, for Today and safe-to-spend.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Due {
    pub bill_id: String,
    pub name: String,
    pub due_on: String,
    pub amount_cents: Option<i64>,
    pub autopay: bool,
    /// Paid from a credit card, so it doesn't come out of checking.
    pub on_card: bool,
}

/// Unpaid due dates before `before` (exclusive), overdue ones included.
pub fn due_before(conn: &Connection, today: NaiveDate, before: NaiveDate) -> Result<Vec<Due>, DbError> {
    let planned = plan::planned_payments(conn)?;
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE archived_at IS NULL"))?;
    let raws = stmt.query_map([], raw)?.collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for r in raws {
        let first = first_due(&r);
        let on_card = match &r.account_id {
            Some(a) => accounts::get(conn, a).map(|x| x.kind == "credit_card").unwrap_or(false),
            None => false,
        };
        for d in unpaid_between(conn, &r.id, &r.rrule, first, today, before - Duration::days(1))? {
            out.push(Due {
                bill_id: r.id.clone(),
                name: r.name.clone(),
                due_on: ymd(d),
                amount_cents: r.amount_cents.or_else(|| r.debt_account_id.as_ref().and_then(|a| planned.get(a).copied())),
                autopay: r.autopay,
                on_card,
            });
        }
    }
    out.sort_by(|a, b| a.due_on.cmp(&b.due_on));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::money::accounts::card;

    fn input(name: &str, cents: i64, repeat: Repeat, first: &str) -> BillInput {
        BillInput { name: name.into(), amount_cents: Some(cents), account_id: None, repeat, first_due_on: first.into(), autopay: false, category: None, is_rental: false }
    }

    #[test]
    fn bill_on_calendar_and_paid_moves_next() {
        let c = test_conn();
        let today = ids::local_today(Utc::now());
        let b = create(&c, &input("Power", 12_000, Repeat::Monthly, &ymd(today))).unwrap();
        assert_eq!(b.next_due_on, Some(ymd(today)));
        let ev = calendar::get(&c, &event_id(&c, &b.id).unwrap().unwrap()).unwrap();
        assert!(ev.all_day && ev.title == "Bill: Power");
        mark_paid(&c, &b.id, &ymd(today), None).unwrap();
        let b = get(&c, &b.id).unwrap();
        assert!(b.next_due_on.unwrap() > ymd(today));
        unmark_paid(&c, &b.id, &ymd(today)).unwrap();
        assert_eq!(get(&c, &b.id).unwrap().next_due_on, Some(ymd(today)));
    }

    #[test]
    fn overdue_shows_and_does_not_stack_past_35_days() {
        let c = test_conn();
        let today = ids::local_today(Utc::now());
        let b = create(&c, &input("Phone", 5_000, Repeat::Weekly, &ymd(today - Duration::days(70)))).unwrap();
        assert!(b.overdue.len() <= 5 && !b.overdue.is_empty());
    }

    #[test]
    fn card_payment_lowers_balance_and_undo_restores() {
        let c = test_conn();
        let a = accounts::create(&c, &card("Chase", 100_000, 2000, 5_000, 10)).unwrap();
        let b = list(&c, Utc::now()).unwrap().into_iter().find(|b| b.debt_account_id.is_some()).unwrap();
        let due = b.next_due_on.clone().unwrap();
        mark_paid(&c, &b.id, &due, Some(20_000)).unwrap();
        assert_eq!(accounts::get(&c, &a.id).unwrap().balance_cents, 80_000);
        unmark_paid(&c, &b.id, &due).unwrap();
        assert_eq!(accounts::get(&c, &a.id).unwrap().balance_cents, 100_000);
        assert!(update(&c, &b.id, &input("x", 1, Repeat::Monthly, &due)).is_err());
    }

    #[test]
    fn repeat_round_trip() {
        let d = NaiveDate::from_ymd_opt(2027, 1, 31).unwrap();
        for r in [Repeat::Once, Repeat::Weekly, Repeat::Biweekly, Repeat::Monthly, Repeat::Quarterly, Repeat::Yearly] {
            assert_eq!(repeat_of(&rrule_for(r, d)), r);
        }
    }
}

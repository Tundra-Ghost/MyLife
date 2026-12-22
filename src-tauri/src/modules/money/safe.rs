//! Safe-to-spend (spec): one number on Today.
//!
//! safe = checking balance - bills due before next payday
//!        - savings contributions due before next payday - buffer.
//! A negative result is never shown as dollars: "Tight. Hold spending."

use chrono::{Duration, NaiveDate, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{accounts, bills, date, dates_between, goals, ymd};
use crate::db::{ids, settings, DbError};

pub const KEY_PAYDAY_RRULE: &str = "money.payday_rrule";
pub const KEY_PAYDAY_FIRST: &str = "money.payday_first";
pub const KEY_BUFFER: &str = "money.buffer_cents";
/// Spec default buffer: $100.
pub const DEFAULT_BUFFER_CENTS: i64 = 10_000;
pub const TIGHT_TEXT: &str = "Tight. Hold spending.";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PayRepeat {
    Weekly,
    Biweekly,
    /// The 1st and the 15th.
    Semimonthly,
    Monthly,
}

pub fn pay_rrule(r: PayRepeat, first: NaiveDate) -> String {
    match r {
        PayRepeat::Weekly => "FREQ=WEEKLY".into(),
        PayRepeat::Biweekly => "FREQ=WEEKLY;INTERVAL=2".into(),
        PayRepeat::Semimonthly => "FREQ=MONTHLY;BYMONTHDAY=1,15".into(),
        PayRepeat::Monthly => super::monthly_rrule(chrono::Datelike::day(&first)),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Line {
    pub name: String,
    pub on: String,
    pub cents: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SafeToSpend {
    /// False until there's a checking account and a payday.
    pub ready: bool,
    pub missing: Vec<String>,
    /// Never negative. Check `tight`.
    pub amount_cents: i64,
    pub tight: bool,
    pub text: String,
    pub checking_cents: i64,
    /// Oldest "as of" date among checking accounts (spec: always show it).
    pub as_of: Option<String>,
    pub next_payday: Option<String>,
    pub bills: Vec<Line>,
    pub bills_cents: i64,
    /// Bills with no set amount (like power) that are due. Counted as $0.
    pub unknown_amounts: Vec<String>,
    pub goals: Vec<Line>,
    pub goals_cents: i64,
    pub buffer_cents: i64,
}

/// The formula, alone, so it can be checked by hand.
pub fn formula(checking: i64, bills: i64, goals: i64, buffer: i64) -> (i64, bool) {
    let v = checking - bills - goals - buffer;
    (v.max(0), v < 0)
}

pub fn next_payday(conn: &Connection, today: NaiveDate) -> Result<Option<NaiveDate>, DbError> {
    let (Some(rule), Some(first)) = (settings::get(conn, KEY_PAYDAY_RRULE)?, settings::get(conn, KEY_PAYDAY_FIRST)?) else {
        return Ok(None);
    };
    let first = date(&first)?;
    Ok(dates_between(&rule, first, today + Duration::days(1), today + Duration::days(400)).into_iter().next())
}

pub fn set_payday(conn: &Connection, repeat: PayRepeat, recent: &str, buffer_cents: Option<i64>) -> Result<(), DbError> {
    let d = date(recent)?;
    settings::set(conn, KEY_PAYDAY_RRULE, &pay_rrule(repeat, d))?;
    settings::set(conn, KEY_PAYDAY_FIRST, &ymd(d))?;
    if let Some(b) = buffer_cents {
        if b < 0 {
            return Err(DbError::Invalid("The buffer can't be negative.".into()));
        }
        settings::set(conn, KEY_BUFFER, &b.to_string())?;
    }
    Ok(())
}

pub fn payday_settings(conn: &Connection) -> Result<(Option<PayRepeat>, Option<String>, i64), DbError> {
    let rule = settings::get(conn, KEY_PAYDAY_RRULE)?;
    let repeat = rule.map(|r| {
        if r.contains("1,15") {
            PayRepeat::Semimonthly
        } else if r.contains("INTERVAL=2") {
            PayRepeat::Biweekly
        } else if r.contains("WEEKLY") {
            PayRepeat::Weekly
        } else {
            PayRepeat::Monthly
        }
    });
    Ok((repeat, settings::get(conn, KEY_PAYDAY_FIRST)?, buffer(conn)?))
}

fn buffer(conn: &Connection) -> Result<i64, DbError> {
    Ok(settings::get(conn, KEY_BUFFER)?.and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_BUFFER_CENTS))
}

pub fn compute(conn: &Connection) -> Result<SafeToSpend, DbError> {
    let today = ids::local_today(Utc::now());
    let checking: Vec<accounts::Account> = accounts::list(conn)?.into_iter().filter(|a| a.kind == "checking").collect();
    let payday = next_payday(conn, today)?;
    let mut missing = Vec::new();
    if checking.is_empty() {
        missing.push("Add your checking account.".to_string());
    }
    if payday.is_none() {
        missing.push("Set your payday.".to_string());
    }
    let buffer = buffer(conn)?;
    let checking_cents: i64 = checking.iter().map(|a| a.balance_cents).sum();
    let as_of = checking.iter().filter_map(|a| a.balance_as_of.clone()).min();
    let mut out = SafeToSpend {
        ready: missing.is_empty(),
        missing,
        amount_cents: 0,
        tight: false,
        text: String::new(),
        checking_cents,
        as_of,
        next_payday: payday.map(ymd),
        bills: vec![],
        bills_cents: 0,
        unknown_amounts: vec![],
        goals: vec![],
        goals_cents: 0,
        buffer_cents: buffer,
    };
    let Some(payday) = payday else { return Ok(out) };
    for d in bills::due_before(conn, today, payday)? {
        if d.on_card {
            continue; // charged to a card, so it doesn't leave checking now
        }
        match d.amount_cents {
            Some(c) => {
                out.bills_cents += c;
                out.bills.push(Line { name: d.name, on: d.due_on, cents: c });
            }
            None => out.unknown_amounts.push(d.name),
        }
    }
    for g in goals::contributions_before(conn, today, payday)? {
        out.goals_cents += g.cents;
        out.goals.push(g);
    }
    let (amount, tight) = formula(checking_cents, out.bills_cents, out.goals_cents, buffer);
    out.amount_cents = amount;
    out.tight = tight;
    out.text = if tight { TIGHT_TEXT.into() } else { super::dollars(amount) };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::money::accounts::{checking, create};
    use crate::modules::money::bills::{BillInput, Repeat};

    #[test]
    fn formula_by_hand() {
        // $1,850.00 - $1,200.00 rent - $95.40 phone - $150 goal - $100 buffer = $304.60
        assert_eq!(formula(185_000, 129_540, 15_000, 10_000), (30_460, false));
        assert_eq!(formula(10_000, 5_000, 0, 10_000), (0, true));
        assert_eq!(formula(10_000, 0, 0, 10_000), (0, false));
    }

    #[test]
    fn end_to_end_matches_hand_math() {
        let c = test_conn();
        let today = ids::local_today(Utc::now());
        assert!(!compute(&c).unwrap().ready);
        create(&c, &checking(185_000)).unwrap();
        // Paid every 2 weeks; last payday was yesterday, so the next is 13 days out.
        set_payday(&c, PayRepeat::Biweekly, &ymd(today - Duration::days(1)), None).unwrap();
        assert_eq!(next_payday(&c, today).unwrap(), Some(today + Duration::days(13)));
        let bill = |name: &str, cents: Option<i64>, days: i64| BillInput {
            name: name.into(), amount_cents: cents, account_id: None, repeat: Repeat::Monthly,
            first_due_on: ymd(today + Duration::days(days)), autopay: false, category: None, is_rental: false,
        };
        bills::create(&c, &bill("Rent", Some(120_000), 3)).unwrap();
        bills::create(&c, &bill("Phone", Some(9_540), 12)).unwrap();
        bills::create(&c, &bill("Car insurance", Some(15_000), 13)).unwrap(); // payday itself: not before
        bills::create(&c, &bill("Power", None, 5)).unwrap();
        let s = compute(&c).unwrap();
        assert!(s.ready);
        assert_eq!(s.bills_cents, 129_540);
        assert_eq!(s.unknown_amounts, vec!["Power".to_string()]);
        assert_eq!(s.amount_cents, 185_000 - 129_540 - 10_000);
        assert_eq!(s.text, "$454.60");
    }

    #[test]
    fn tight_text() {
        let c = test_conn();
        let today = ids::local_today(Utc::now());
        create(&c, &checking(5_000)).unwrap();
        set_payday(&c, PayRepeat::Weekly, &ymd(today), None).unwrap();
        let s = compute(&c).unwrap();
        assert!(s.tight);
        assert_eq!(s.text, TIGHT_TEXT);
        assert_eq!(s.amount_cents, 0);
    }
}

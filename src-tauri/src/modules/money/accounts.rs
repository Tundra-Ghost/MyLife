//! Accounts: checking, savings, cards, loans, and the mortgage.
//!
//! Every account works by hand ("manual"). Plaid links come later and use
//! the same rows, so switching between manual and Plaid keeps history.
//! Cards and loans also get a `debts` row with APR, minimum, and due day.

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{bills, date, monthly_rrule, plan, ymd};
use crate::db::{ids, DbError};
use crate::modules::{rewards, timeline};
use crate::rules::store as rule_store;
use crate::rules::{Action, Rule, Trigger};
use crate::scheduler::reminders;

pub const KINDS: [&str; 5] = ["checking", "savings", "credit_card", "loan", "mortgage"];
/// XP when a debt hits $0 (spec: celebrate each card paid off).
pub const PAID_OFF_XP: i64 = 50;
/// Spec: flag cards using more than 30% of their limit.
pub const UTILIZATION_FLAG_BP: i64 = 3000;

pub fn is_debt(kind: &str) -> bool {
    matches!(kind, "credit_card" | "loan" | "mortgage")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DebtInfo {
    pub apr_bp: i64,
    pub min_payment_cents: i64,
    pub due_day: u32,
    pub promo_apr_bp: Option<i64>,
    pub promo_ends_on: Option<String>,
    pub start_balance_cents: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source: String,
    pub institution: Option<String>,
    pub last4: Option<String>,
    pub credit_limit_cents: Option<i64>,
    pub include_in_debt_free: bool,
    /// Cash: money in the account. Debts: amount owed (positive).
    pub balance_cents: i64,
    pub balance_as_of: Option<String>,
    pub statement_day: Option<u32>,
    pub payoff_order: Option<i64>,
    pub needs_reconnect: bool,
    pub debt: Option<DebtInfo>,
    /// Share of the credit limit used, in basis points (3000 = 30%).
    pub utilization_bp: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AccountInput {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub institution: Option<String>,
    #[serde(default)]
    pub last4: Option<String>,
    #[serde(default)]
    pub credit_limit_cents: Option<i64>,
    /// `None` = the default (mortgage out, everything else in).
    #[serde(default)]
    pub include_in_debt_free: Option<bool>,
    pub balance_cents: i64,
    #[serde(default)]
    pub apr_bp: Option<i64>,
    #[serde(default)]
    pub min_payment_cents: Option<i64>,
    #[serde(default)]
    pub due_day: Option<u32>,
    #[serde(default)]
    pub promo_apr_bp: Option<i64>,
    #[serde(default)]
    pub promo_ends_on: Option<String>,
    #[serde(default)]
    pub statement_day: Option<u32>,
    #[serde(default)]
    pub payoff_order: Option<i64>,
}

const SELECT: &str = "SELECT a.id, a.name, a.kind, a.source, a.institution, a.last4, a.credit_limit_cents,
    a.include_in_debt_free, a.balance_cents, a.balance_as_of, a.statement_day, a.payoff_order, a.needs_reconnect,
    d.balance_cents, d.apr_bp, d.min_payment_cents, d.due_day, d.promo_apr_bp, d.promo_ends_on, d.start_balance_cents, d.balance_as_of
    FROM accounts a LEFT JOIN debts d ON d.account_id = a.id";

fn row(r: &Row) -> rusqlite::Result<Account> {
    let kind: String = r.get(2)?;
    let debt_bal: Option<i64> = r.get(13)?;
    let debt = match debt_bal {
        Some(_) => Some(DebtInfo {
            apr_bp: r.get(14)?,
            min_payment_cents: r.get(15)?,
            due_day: r.get(16)?,
            promo_apr_bp: r.get(17)?,
            promo_ends_on: r.get(18)?,
            start_balance_cents: r.get::<_, Option<i64>>(19)?.unwrap_or(0),
        }),
        None => None,
    };
    let balance = debt_bal.or(r.get(8)?).unwrap_or(0);
    let limit: Option<i64> = r.get(6)?;
    let utilization_bp = match (kind.as_str(), limit) {
        ("credit_card", Some(l)) if l > 0 => Some(balance.max(0) * 10_000 / l),
        _ => None,
    };
    Ok(Account {
        id: r.get(0)?,
        name: r.get(1)?,
        source: r.get(3)?,
        institution: r.get(4)?,
        last4: r.get(5)?,
        credit_limit_cents: limit,
        include_in_debt_free: r.get::<_, i64>(7)? != 0,
        balance_cents: balance,
        balance_as_of: if debt_bal.is_some() { r.get(20)? } else { r.get(9)? },
        statement_day: r.get(10)?,
        payoff_order: r.get(11)?,
        needs_reconnect: r.get::<_, i64>(12)? != 0,
        debt,
        utilization_bp,
        kind,
    })
}

pub fn list(conn: &Connection) -> Result<Vec<Account>, DbError> {
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE a.archived_at IS NULL ORDER BY a.kind, a.name"))?;
    let rows = stmt.query_map([], row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get(conn: &Connection, id: &str) -> Result<Account, DbError> {
    conn.query_row(&format!("{SELECT} WHERE a.id = ?1"), params![id], row).optional()?.ok_or(DbError::NotFound)
}

fn validate(a: &AccountInput) -> Result<(), DbError> {
    if a.name.trim().is_empty() {
        return Err(DbError::Invalid("Give the account a name.".into()));
    }
    if !KINDS.contains(&a.kind.as_str()) {
        return Err(DbError::Invalid("Pick an account type.".into()));
    }
    if let Some(l4) = &a.last4 {
        if !l4.is_empty() && (l4.len() != 4 || !l4.chars().all(|c| c.is_ascii_digit())) {
            return Err(DbError::Invalid("Last 4 must be 4 digits.".into()));
        }
    }
    if is_debt(&a.kind) {
        if a.balance_cents < 0 {
            return Err(DbError::Invalid("Enter what you owe as a positive number.".into()));
        }
        let apr = a.apr_bp.unwrap_or(0);
        if !(0..=10_000).contains(&apr) {
            return Err(DbError::Invalid("APR must be 0% to 100%.".into()));
        }
        if a.min_payment_cents.unwrap_or(0) < 0 {
            return Err(DbError::Invalid("Minimum payment can't be negative.".into()));
        }
        if !(1..=31).contains(&a.due_day.unwrap_or(0)) {
            return Err(DbError::Invalid("Pick the due day (1 to 31).".into()));
        }
        if let Some(p) = &a.promo_ends_on {
            if !p.is_empty() {
                date(p)?;
            }
        }
    }
    if let Some(d) = a.statement_day {
        if !(1..=31).contains(&d) {
            return Err(DbError::Invalid("Statement day must be 1 to 31.".into()));
        }
    }
    Ok(())
}

fn clean(s: &Option<String>) -> Option<String> {
    s.as_ref().map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

pub fn create(conn: &Connection, a: &AccountInput) -> Result<Account, DbError> {
    validate(a)?;
    let id = ids::new_id();
    let now = ids::now_iso();
    let today = ymd(ids::local_today(Utc::now()));
    let include = a.include_in_debt_free.unwrap_or(a.kind != "mortgage");
    let cash_balance = (!is_debt(&a.kind)).then_some(a.balance_cents);
    conn.execute(
        "INSERT INTO accounts (id, name, kind, source, institution, last4, credit_limit_cents, include_in_debt_free,
           balance_cents, balance_as_of, statement_day, payoff_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'manual', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
        params![id, a.name.trim(), a.kind, clean(&a.institution), clean(&a.last4), a.credit_limit_cents, include as i64,
            cash_balance, today, a.statement_day, a.payoff_order, now],
    )?;
    if is_debt(&a.kind) {
        conn.execute(
            "INSERT INTO debts (account_id, balance_cents, apr_bp, min_payment_cents, due_day, promo_apr_bp, promo_ends_on,
               balance_as_of, updated_at, start_balance_cents)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?2)",
            params![id, a.balance_cents, a.apr_bp.unwrap_or(0), a.min_payment_cents.unwrap_or(0), a.due_day.unwrap_or(1),
                a.promo_apr_bp, clean(&a.promo_ends_on), today, now],
        )?;
    }
    snapshot(conn, &id, a.balance_cents, &today)?;
    sync_extras(conn, &id)?;
    timeline::log(conn, None, "account_added", None)?;
    get(conn, &id)
}

pub fn update(conn: &Connection, id: &str, a: &AccountInput) -> Result<Account, DbError> {
    validate(a)?;
    let old = get(conn, id)?;
    if is_debt(&old.kind) != is_debt(&a.kind) {
        return Err(DbError::Invalid("Can't switch between a debt and a cash account. Add a new account instead.".into()));
    }
    let now = ids::now_iso();
    let include = a.include_in_debt_free.unwrap_or(old.include_in_debt_free);
    conn.execute(
        "UPDATE accounts SET name = ?2, kind = ?3, institution = ?4, last4 = ?5, credit_limit_cents = ?6,
           include_in_debt_free = ?7, statement_day = ?8, payoff_order = ?9, updated_at = ?10 WHERE id = ?1",
        params![id, a.name.trim(), a.kind, clean(&a.institution), clean(&a.last4), a.credit_limit_cents, include as i64,
            a.statement_day, a.payoff_order, now],
    )?;
    if is_debt(&a.kind) {
        conn.execute(
            "UPDATE debts SET apr_bp = ?2, min_payment_cents = ?3, due_day = ?4, promo_apr_bp = ?5, promo_ends_on = ?6,
               updated_at = ?7 WHERE account_id = ?1",
            params![id, a.apr_bp.unwrap_or(0), a.min_payment_cents.unwrap_or(0), a.due_day.unwrap_or(1), a.promo_apr_bp,
                clean(&a.promo_ends_on), now],
        )?;
    }
    if a.balance_cents != old.balance_cents {
        set_balance(conn, id, a.balance_cents)?;
    }
    sync_extras(conn, id)?;
    get(conn, id)
}

/// What happened when a balance changed.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct BalanceChange {
    /// A debt just hit $0. Time to celebrate.
    pub paid_off: bool,
    /// A debt went up and pushed the debt-free date out by this many weeks.
    pub setback_weeks: Option<i64>,
}

/// Sets today's balance. Keeps the old one in `balance_history`.
pub fn set_balance(conn: &Connection, id: &str, cents: i64) -> Result<BalanceChange, DbError> {
    let acct = get(conn, id)?;
    let today = ymd(ids::local_today(Utc::now()));
    let now = ids::now_iso();
    let mut change = BalanceChange::default();
    if is_debt(&acct.kind) {
        if cents < 0 {
            return Err(DbError::Invalid("Enter what you owe as a positive number.".into()));
        }
        let before = (cents > acct.balance_cents && acct.include_in_debt_free).then(|| plan::months_exact(conn)).flatten();
        conn.execute(
            "UPDATE debts SET balance_cents = ?2, balance_as_of = ?3, updated_at = ?4,
               start_balance_cents = max(coalesce(start_balance_cents, 0), ?2) WHERE account_id = ?1",
            params![id, cents, today, now],
        )?;
        if acct.balance_cents > 0 && cents == 0 {
            change.paid_off = true;
            rewards::award(conn, None, "debt_paid_off", PAID_OFF_XP)?;
            timeline::log(conn, None, "debt_paid_off", None)?;
        }
        if let (Some(b), Some(a)) = (before, plan::months_exact(conn)) {
            // Months to weeks: 52 weeks / 12 months.
            let weeks = ((a - b) * 52.0 / 12.0).round() as i64;
            if weeks >= 1 {
                change.setback_weeks = Some(weeks);
                let title = format!("New charges on {} moved your debt-free date +{} {}.", acct.name, weeks, if weeks == 1 { "week" } else { "weeks" });
                reminders::create(conn, &reminders::NewReminder { rule_id: None, item_id: None, title: &title, fire_at: Utc::now(), max_ladder: 1, urgent: false })?;
            }
        }
    } else {
        conn.execute(
            "UPDATE accounts SET balance_cents = ?2, balance_as_of = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, cents, today, now],
        )?;
    }
    snapshot(conn, id, cents, &today)?;
    // A statement-day reminder for this account is now answered.
    if let Some(rule_id) = statement_rule(conn, id)? {
        conn.execute(
            "UPDATE reminders SET state = 'done', updated_at = ?2 WHERE rule_id = ?1 AND state IN ('pending','fired','snoozed')",
            params![rule_id, now],
        )?;
    }
    Ok(change)
}

/// One snapshot per account per day; a second change that day replaces it.
fn snapshot(conn: &Connection, id: &str, cents: i64, day: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM balance_history WHERE account_id = ?1 AND as_of = ?2", params![id, day])?;
    conn.execute(
        "INSERT INTO balance_history (id, account_id, balance_cents, as_of, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ids::new_id(), id, cents, day, ids::now_iso()],
    )?;
    Ok(())
}

fn statement_rule(conn: &Connection, id: &str) -> Result<Option<String>, DbError> {
    Ok(conn.query_row("SELECT statement_rule_id FROM accounts WHERE id = ?1", params![id], |r| r.get(0)).optional()?.flatten())
}

/// Keeps the payment bill (for debts) and the statement-day reminder in step.
fn sync_extras(conn: &Connection, id: &str) -> Result<(), DbError> {
    let a = get(conn, id)?;
    if let Some(d) = &a.debt {
        bills::sync_debt_bill(conn, &a, d.due_day)?;
    }
    // Statement day: "Update the balance" once a month, for accounts without a bank link.
    if let Some(old) = statement_rule(conn, id)? {
        let _ = rule_store::delete(conn, &old);
        conn.execute("UPDATE accounts SET statement_rule_id = NULL WHERE id = ?1", params![id])?;
    }
    if let (Some(day), "manual" | "csv") = (a.statement_day, a.source.as_str()) {
        let mut m = serde_json::Map::new();
        m.insert("text".into(), format!("Statement day for {}. Update the balance (takes 10 seconds).", a.name).into());
        let first = super::dates_between(&monthly_rrule(day), super::month_first(ids::local_today(Utc::now())), ids::local_today(Utc::now()), ids::local_today(Utc::now()) + chrono::Duration::days(62));
        if let Some(first) = first.first() {
            let at = crate::rules::offset_fire(*first, 0);
            let rule = Rule {
                name: format!("Update {} balance", a.name),
                trigger: Trigger::Time { at: Some(ids::to_iso(at)), rrule: Some(monthly_rrule(day)) },
                conditions: vec![],
                actions: vec![Action::Notify(m)],
                max_ladder: 2,
            };
            let saved = rule_store::create(conn, "money", &rule)?;
            conn.execute("UPDATE accounts SET statement_rule_id = ?2 WHERE id = ?1", params![id, saved.id])?;
        }
    }
    Ok(())
}

/// Soft delete. History and transactions stay.
pub fn archive(conn: &Connection, id: &str) -> Result<(), DbError> {
    get(conn, id)?;
    conn.execute("UPDATE accounts SET archived_at = ?2, updated_at = ?2 WHERE id = ?1", params![id, ids::now_iso()])?;
    if let Some(old) = statement_rule(conn, id)? {
        let _ = rule_store::delete(conn, &old);
    }
    bills::archive_debt_bill(conn, id)?;
    Ok(())
}

/// Balance history for one account, oldest first.
pub fn history(conn: &Connection, id: &str) -> Result<Vec<(String, i64)>, DbError> {
    let mut stmt = conn.prepare("SELECT as_of, balance_cents FROM balance_history WHERE account_id = ?1 ORDER BY as_of")?;
    let rows = stmt.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NetWorthPoint {
    /// Last day of the month, or today for the current month.
    pub on: String,
    pub assets_cents: i64,
    pub debts_cents: i64,
    pub net_cents: i64,
}

/// Net worth at the end of each of the last `months` months, from the
/// last known balance of each account at that date.
pub fn net_worth(conn: &Connection, months: u32) -> Result<Vec<NetWorthPoint>, DbError> {
    let today = ids::local_today(Utc::now());
    let accts = list(conn)?;
    let mut out = Vec::new();
    for back in (0..months).rev() {
        let first = super::month_first(today) - chrono::Months::new(back);
        let end = if back == 0 { today } else { first + chrono::Months::new(1) - chrono::Duration::days(1) };
        let mut assets = 0;
        let mut debts = 0;
        let mut any = false;
        for a in &accts {
            let bal: Option<i64> = conn
                .query_row(
                    "SELECT balance_cents FROM balance_history WHERE account_id = ?1 AND as_of <= ?2 ORDER BY as_of DESC LIMIT 1",
                    params![a.id, ymd(end)],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(b) = bal {
                any = true;
                if is_debt(&a.kind) {
                    debts += b;
                } else {
                    assets += b;
                }
            }
        }
        if any {
            out.push(NetWorthPoint { on: ymd(end), assets_cents: assets, debts_cents: debts, net_cents: assets - debts });
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) fn card(name: &str, bal: i64, apr: i64, min: i64, due: u32) -> AccountInput {
    AccountInput {
        name: name.into(),
        kind: "credit_card".into(),
        institution: None,
        last4: None,
        credit_limit_cents: Some(500_000),
        include_in_debt_free: None,
        balance_cents: bal,
        apr_bp: Some(apr),
        min_payment_cents: Some(min),
        due_day: Some(due),
        promo_apr_bp: None,
        promo_ends_on: None,
        statement_day: None,
        payoff_order: None,
    }
}

#[cfg(test)]
pub(crate) fn checking(bal: i64) -> AccountInput {
    AccountInput { kind: "checking".into(), name: "Checking".into(), apr_bp: None, min_payment_cents: None, due_day: None, credit_limit_cents: None, ..card("", bal, 0, 0, 1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;

    #[test]
    fn create_card_makes_payment_bill_and_utilization() {
        let c = test_conn();
        let a = create(&c, &card("Chase", 200_000, 2499, 6_000, 15)).unwrap();
        assert_eq!(a.utilization_bp, Some(4000));
        assert_eq!(a.debt.as_ref().unwrap().apr_bp, 2499);
        let b = bills::list(&c, Utc::now()).unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].debt_account_id.as_deref(), Some(a.id.as_str()));
    }

    #[test]
    fn mortgage_out_of_debt_free_by_default() {
        let c = test_conn();
        let mut m = card("House", 20_000_000, 600, 150_000, 1);
        m.kind = "mortgage".into();
        let a = create(&c, &m).unwrap();
        assert!(!a.include_in_debt_free);
    }

    #[test]
    fn paid_off_celebrates_and_keeps_history() {
        let c = test_conn();
        let a = create(&c, &card("Credit One", 52_000, 2949, 3_000, 5)).unwrap();
        let ch = set_balance(&c, &a.id, 0).unwrap();
        assert!(ch.paid_off);
        assert_eq!(history(&c, &a.id).unwrap().len(), 1, "same day replaces the snapshot");
        assert_eq!(get(&c, &a.id).unwrap().debt.unwrap().start_balance_cents, 52_000);
    }

    #[test]
    fn bad_input_is_refused() {
        let c = test_conn();
        let mut x = card("X", 100, 2000, 10, 40);
        assert!(create(&c, &x).is_err());
        x.due_day = Some(5);
        x.last4 = Some("12a4".into());
        assert!(create(&c, &x).is_err());
        assert!(update(&c, &create(&c, &checking(100)).unwrap().id, &card("X", 1, 1, 1, 1)).is_err());
    }

    #[test]
    fn statement_day_rule() {
        let c = test_conn();
        let mut x = card("Wells", 1000, 2000, 100, 5);
        x.statement_day = Some(28);
        let a = create(&c, &x).unwrap();
        assert!(statement_rule(&c, &a.id).unwrap().is_some());
        archive(&c, &a.id).unwrap();
        assert!(list(&c).unwrap().is_empty());
    }
}

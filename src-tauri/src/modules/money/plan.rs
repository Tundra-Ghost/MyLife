//! The debt-free tracker, built on `payoff::project` with your real accounts.
//!
//! Settings: `money.debt_budget_cents` (what you can put on debt each month)
//! and `money.strategy` (avalanche, snowball, custom).

use std::collections::HashMap;

use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::accounts::{self, Account, UTILIZATION_FLAG_BP};
use super::payoff::{self, DebtIn, Lump, Projection, Strategy};
use super::{date, ymd};
use crate::db::{ids, settings, DbError};

pub const KEY_BUDGET: &str = "money.debt_budget_cents";
pub const KEY_STRATEGY: &str = "money.strategy";
/// Spec: promo watch alerts 60 and 30 days before the rate ends.
pub const PROMO_ALERT_DAYS: [i64; 2] = [60, 30];

pub type PlannedPayments = HashMap<String, i64>;

pub fn strategy(conn: &Connection) -> Result<Strategy, DbError> {
    Ok(match settings::get(conn, KEY_STRATEGY)?.as_deref() {
        Some("snowball") => Strategy::Snowball,
        Some("custom") => Strategy::Custom,
        _ => Strategy::Avalanche,
    })
}

/// The monthly debt budget. Defaults to the sum of minimums, so a new user sees a date right away.
pub fn budget(conn: &Connection) -> Result<i64, DbError> {
    if let Some(v) = settings::get(conn, KEY_BUDGET)?.and_then(|s| s.parse().ok()) {
        return Ok(v);
    }
    Ok(debts_in(conn)?.iter().map(|d| d.min_payment_cents.min(d.balance_cents)).sum())
}

pub fn set_plan(conn: &Connection, budget_cents: i64, strategy: Strategy) -> Result<(), DbError> {
    if budget_cents < 0 {
        return Err(DbError::Invalid("The budget can't be negative.".into()));
    }
    settings::set(conn, KEY_BUDGET, &budget_cents.to_string())?;
    let s = match strategy {
        Strategy::Avalanche => "avalanche",
        Strategy::Snowball => "snowball",
        Strategy::Custom => "custom",
    };
    settings::set(conn, KEY_STRATEGY, s)
}

fn to_debt_in(a: &Account) -> Option<DebtIn> {
    let d = a.debt.as_ref()?;
    Some(DebtIn {
        id: a.id.clone(),
        name: a.name.clone(),
        balance_cents: a.balance_cents,
        apr_bp: d.apr_bp,
        min_payment_cents: d.min_payment_cents,
        promo_apr_bp: d.promo_apr_bp,
        promo_ends_on: d.promo_ends_on.as_deref().and_then(|s| date(s).ok()),
        order: a.payoff_order,
    })
}

/// Debts switched into the debt-free date, with a balance.
pub fn debts_in(conn: &Connection) -> Result<Vec<DebtIn>, DbError> {
    Ok(accounts::list(conn)?
        .iter()
        .filter(|a| a.include_in_debt_free && a.balance_cents > 0)
        .filter_map(to_debt_in)
        .collect())
}

/// Planned windfalls from this month on.
pub fn lumps(conn: &Connection) -> Result<Vec<Lump>, DbError> {
    let first = super::month_first(ids::local_today(Utc::now()));
    let mut stmt = conn.prepare("SELECT expected_on, amount_cents, account_id FROM windfalls WHERE expected_on >= ?1")?;
    let rows = stmt
        .query_map(params![ymd(first)], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(on, amt, acct)| date(&on).ok().map(|d| Lump { month: d, amount_cents: amt, debt_id: acct }))
        .collect())
}

pub fn current(conn: &Connection) -> Result<Projection, DbError> {
    let today = ids::local_today(Utc::now());
    Ok(payoff::project(&debts_in(conn)?, budget(conn)?, strategy(conn)?, today, &lumps(conn)?))
}

/// Months to debt free as a decimal, for "+2 weeks". `None` if there's no date.
pub fn months_exact(conn: &Connection) -> Option<f64> {
    let p = current(conn).ok()?;
    p.months.map(|_| p.months_exact)
}

/// This month's plan payment for each debt, keyed by account id.
/// Debts left out of the plan fall back to their minimum.
pub fn planned_payments(conn: &Connection) -> Result<PlannedPayments, DbError> {
    let mut out: PlannedPayments = HashMap::new();
    for a in accounts::list(conn)? {
        if let Some(d) = &a.debt {
            out.insert(a.id.clone(), d.min_payment_cents.min(a.balance_cents.max(0)));
        }
    }
    let p = current(conn)?;
    if p.warning.is_none() {
        for pay in p.first_month {
            out.insert(pay.debt_id, pay.amount_cents);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct StrategyResult {
    pub strategy: Strategy,
    pub months: Option<u32>,
    pub debt_free_month: Option<NaiveDate>,
    pub total_interest_cents: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Promo {
    pub account_id: String,
    pub name: String,
    pub promo_apr_bp: i64,
    pub ends_on: String,
    pub days_left: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Board {
    pub budget_cents: i64,
    pub min_sum_cents: i64,
    pub strategy: Strategy,
    pub projection: Projection,
    pub compare: Vec<StrategyResult>,
    pub accounts: Vec<Account>,
    /// Total paid off since we started tracking.
    pub paid_cents: i64,
    pub start_cents: i64,
    pub owed_cents: i64,
    pub promos: Vec<Promo>,
    /// Over all cards with a limit.
    pub utilization_bp: Option<i64>,
    pub over_30: Vec<String>,
    pub windfalls: Vec<Windfall>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Windfall {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub amount_cents: i64,
    pub expected_on: String,
    pub account_id: Option<String>,
}

pub fn windfalls(conn: &Connection) -> Result<Vec<Windfall>, DbError> {
    let mut stmt = conn.prepare("SELECT id, name, amount_cents, expected_on, account_id FROM windfalls ORDER BY expected_on")?;
    let rows = stmt
        .query_map([], |r| Ok(Windfall { id: r.get(0)?, name: r.get(1)?, amount_cents: r.get(2)?, expected_on: r.get(3)?, account_id: r.get(4)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn add_windfall(conn: &Connection, w: &Windfall) -> Result<(), DbError> {
    if w.name.trim().is_empty() || w.amount_cents <= 0 {
        return Err(DbError::Invalid("Give it a name and an amount.".into()));
    }
    date(&w.expected_on)?;
    conn.execute(
        "INSERT INTO windfalls (id, name, amount_cents, expected_on, account_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![ids::new_id(), w.name.trim(), w.amount_cents, w.expected_on, w.account_id, ids::now_iso()],
    )?;
    Ok(())
}

/// Planned windfalls are plans, not records, so removing one needs no backup.
pub fn delete_windfall(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM windfalls WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn board(conn: &Connection) -> Result<Board, DbError> {
    let today = ids::local_today(Utc::now());
    let debts = debts_in(conn)?;
    let budget = budget(conn)?;
    let strategy = strategy(conn)?;
    let lumps = lumps(conn)?;
    let compare = [Strategy::Avalanche, Strategy::Snowball, Strategy::Custom]
        .into_iter()
        .map(|s| {
            let p = payoff::project(&debts, budget, s, today, &lumps);
            StrategyResult { strategy: s, months: p.months, debt_free_month: p.debt_free_month, total_interest_cents: p.total_interest_cents }
        })
        .collect();
    let accts: Vec<Account> = accounts::list(conn)?.into_iter().filter(|a| a.debt.is_some()).collect();
    let included: Vec<&Account> = accts.iter().filter(|a| a.include_in_debt_free).collect();
    let start: i64 = included.iter().map(|a| a.debt.as_ref().unwrap().start_balance_cents.max(a.balance_cents)).sum();
    let owed: i64 = included.iter().map(|a| a.balance_cents).sum();
    let promos = accts
        .iter()
        .filter_map(|a| {
            let d = a.debt.as_ref()?;
            let ends = date(d.promo_ends_on.as_deref()?).ok()?;
            let left = (ends - today).num_days();
            (left >= 0).then(|| Promo { account_id: a.id.clone(), name: a.name.clone(), promo_apr_bp: d.promo_apr_bp.unwrap_or(0), ends_on: ymd(ends), days_left: left })
        })
        .collect();
    let cards: Vec<&Account> = accts.iter().filter(|a| a.kind == "credit_card" && a.credit_limit_cents.unwrap_or(0) > 0).collect();
    let limit: i64 = cards.iter().map(|a| a.credit_limit_cents.unwrap_or(0)).sum();
    let used: i64 = cards.iter().map(|a| a.balance_cents.max(0)).sum();
    Ok(Board {
        budget_cents: budget,
        min_sum_cents: debts.iter().map(|d| d.min_payment_cents.min(d.balance_cents)).sum(),
        strategy,
        projection: payoff::project(&debts, budget, strategy, today, &lumps),
        compare,
        paid_cents: (start - owed).max(0),
        start_cents: start,
        owed_cents: owed,
        promos,
        utilization_bp: (limit > 0).then(|| used * 10_000 / limit),
        over_30: cards.iter().filter(|a| a.utilization_bp.unwrap_or(0) > UTILIZATION_FLAG_BP).map(|a| a.name.clone()).collect(),
        windfalls: windfalls(conn)?,
        accounts: accts,
    })
}

/// "What if": the same plan with extra each month and/or a one-time lump.
#[derive(Debug, Clone, Deserialize)]
pub struct WhatIf {
    #[serde(default)]
    pub extra_monthly_cents: i64,
    #[serde(default)]
    pub lump: Option<Windfall>,
    #[serde(default)]
    pub strategy: Option<Strategy>,
}

pub fn what_if(conn: &Connection, w: &WhatIf) -> Result<Projection, DbError> {
    let today = ids::local_today(Utc::now());
    let mut lumps = lumps(conn)?;
    if let Some(l) = &w.lump {
        lumps.push(Lump { month: date(&l.expected_on)?, amount_cents: l.amount_cents.max(0), debt_id: l.account_id.clone() });
    }
    let strategy = w.strategy.unwrap_or(strategy(conn)?);
    Ok(payoff::project(&debts_in(conn)?, budget(conn)? + w.extra_monthly_cents.max(0), strategy, today, &lumps))
}

/// Debts with a promo rate ending in exactly `days` or fewer, for alerts.
pub fn promos_ending(conn: &Connection, within_days: i64) -> Result<Vec<Promo>, DbError> {
    Ok(board(conn)?.promos.into_iter().filter(|p| p.days_left <= within_days).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::money::accounts::{card, create};

    #[test]
    fn board_defaults_to_minimums_and_counts_wins() {
        let c = test_conn();
        let a = create(&c, &card("Chase", 100_000, 2400, 5_000, 10)).unwrap();
        create(&c, &card("Star", 50_000, 1000, 2_500, 20)).unwrap();
        assert_eq!(budget(&c).unwrap(), 7_500);
        let b = board(&c).unwrap();
        assert!(b.projection.months.is_some());
        accounts::set_balance(&c, &a.id, 60_000).unwrap();
        let b = board(&c).unwrap();
        assert_eq!(b.paid_cents, 40_000);
        assert_eq!(b.compare.len(), 3);
    }

    #[test]
    fn what_if_extra_is_sooner() {
        let c = test_conn();
        create(&c, &card("Chase", 300_000, 2400, 9_000, 10)).unwrap();
        set_plan(&c, 15_000, Strategy::Avalanche).unwrap();
        let base = current(&c).unwrap().months.unwrap();
        let more = what_if(&c, &WhatIf { extra_monthly_cents: 10_000, lump: None, strategy: None }).unwrap().months.unwrap();
        assert!(more < base);
        let pfd = Windfall { id: String::new(), name: "PFD".into(), amount_cents: 100_000, expected_on: ymd(ids::local_today(Utc::now())), account_id: None };
        let lump = what_if(&c, &WhatIf { extra_monthly_cents: 0, lump: Some(pfd), strategy: None }).unwrap().months.unwrap();
        assert!(lump < base);
    }

    #[test]
    fn setback_on_new_charges() {
        let c = test_conn();
        let a = create(&c, &card("Chase", 300_000, 2400, 9_000, 10)).unwrap();
        set_plan(&c, 20_000, Strategy::Avalanche).unwrap();
        let ch = accounts::set_balance(&c, &a.id, 340_000).unwrap();
        assert!(ch.setback_weeks.unwrap() >= 1);
    }

    #[test]
    fn planned_payment_used_for_card_bill() {
        let c = test_conn();
        let a = create(&c, &card("Chase", 300_000, 2400, 9_000, 10)).unwrap();
        set_plan(&c, 20_000, Strategy::Avalanche).unwrap();
        assert_eq!(planned_payments(&c).unwrap()[&a.id], 20_000);
    }
}

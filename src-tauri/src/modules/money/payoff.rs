//! Debt payoff projection (spec: "Debt payoff projection").
//!
//! A pure monthly simulation, no database. Steps per month, from the spec:
//! 1. Add interest to each debt: balance * APR / 12, rounded to the cent.
//!    Use the promo APR while the month starts before `promo_ends_on`.
//! 2. Pay the minimum on every debt (or the whole balance if smaller).
//! 3. Put the rest of the monthly budget on the target debt.
//!    Avalanche: highest APR. Snowball: smallest balance. Custom: your order.
//! 4. A paid-off debt's minimum stays in the budget, so it rolls to the next target.
//! 5. Stop when every debt is $0 (the debt-free month) or after 600 months.
//! 6. A budget below the minimums, or interest above a minimum, gives a warning, not a date.
//!
//! Money is integer cents. APR is basis points (24.99% = 2499).
//! Card issuers compute interest daily, so real numbers can differ by a few dollars.

use chrono::{Datelike, Months, NaiveDate};
use serde::{Deserialize, Serialize};

/// Spec: stop after 600 months (50 years).
pub const MAX_MONTHS: u32 = 600;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    #[default]
    Avalanche,
    Snowball,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DebtIn {
    pub id: String,
    pub name: String,
    pub balance_cents: i64,
    pub apr_bp: i64,
    pub min_payment_cents: i64,
    pub promo_apr_bp: Option<i64>,
    /// The promo rate applies to months that start before this date.
    pub promo_ends_on: Option<NaiveDate>,
    /// Custom order position, 1 = pay first.
    pub order: Option<i64>,
}

/// A one-time extra payment, like the PFD.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Lump {
    /// First day of the month it lands in.
    pub month: NaiveDate,
    pub amount_cents: i64,
    /// Put it on this debt. `None` = the plan's current target.
    pub debt_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Payment {
    pub debt_id: String,
    pub amount_cents: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PaidOff {
    pub debt_id: String,
    /// First day of the month it hits $0.
    pub month: NaiveDate,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MonthRow {
    pub month: NaiveDate,
    pub interest_cents: i64,
    pub paid_cents: i64,
    /// Total owed at the end of the month.
    pub balance_cents: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Projection {
    /// Months until debt free, counting the first month as 1. `None` with a warning.
    pub months: Option<u32>,
    /// First day of the debt-free month.
    pub debt_free_month: Option<NaiveDate>,
    pub total_interest_cents: i64,
    pub warning: Option<String>,
    /// What to pay on each debt in the first month.
    pub first_month: Vec<Payment>,
    pub paid_off: Vec<PaidOff>,
    pub rows: Vec<MonthRow>,
    /// Months as a decimal (the last month is partial). Used to say "+2 weeks".
    pub months_exact: f64,
}

/// Interest for one month, rounded half up to the cent.
/// balance * (apr_bp / 10000) / 12 = balance * apr_bp / 120000.
pub fn monthly_interest(balance_cents: i64, apr_bp: i64) -> i64 {
    if balance_cents <= 0 || apr_bp <= 0 {
        return 0;
    }
    let num = balance_cents as i128 * apr_bp as i128;
    ((num + 60_000) / 120_000) as i64
}

/// First day of the month `n` months after `start` (n = 0 is `start`'s month).
pub fn month_start(start: NaiveDate, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(start.year(), start.month(), 1).unwrap();
    first + Months::new(n)
}

fn effective_apr(d: &DebtIn, month: NaiveDate) -> i64 {
    match (d.promo_apr_bp, d.promo_ends_on) {
        (Some(p), Some(end)) if month < end => p,
        _ => d.apr_bp,
    }
}

/// Runs the plan. `start` is any day in the first month.
pub fn project(debts: &[DebtIn], budget_cents: i64, strategy: Strategy, start: NaiveDate, lumps: &[Lump]) -> Projection {
    let first = month_start(start, 0);
    let mut out = Projection {
        months: None,
        debt_free_month: None,
        total_interest_cents: 0,
        warning: None,
        first_month: Vec::new(),
        paid_off: Vec::new(),
        rows: Vec::new(),
        months_exact: 0.0,
    };
    let debts: Vec<&DebtIn> = debts.iter().filter(|d| d.balance_cents > 0).collect();
    if debts.is_empty() {
        out.months = Some(0);
        return out;
    }

    // Step 6: warnings instead of a date.
    let min_sum: i64 = debts.iter().map(|d| d.min_payment_cents.min(d.balance_cents)).sum();
    if budget_cents < min_sum {
        out.warning = Some(format!("Your budget is less than the minimums ({}). Raise it to get a date.", dollars(min_sum)));
        return out;
    }
    for d in &debts {
        let interest = monthly_interest(d.balance_cents, effective_apr(d, first));
        if interest > d.min_payment_cents && interest < d.balance_cents {
            out.warning = Some(format!("{}: interest ({}) is more than the minimum payment. Check the numbers.", d.name, dollars(interest)));
            return out;
        }
    }

    let mut bal: Vec<i64> = debts.iter().map(|d| d.balance_cents).collect();
    // Snowball uses the starting balances, so the order stays put.
    let snowball_order: Vec<usize> = {
        let mut ix: Vec<usize> = (0..debts.len()).collect();
        ix.sort_by(|&a, &b| bal[a].cmp(&bal[b]).then(debts[b].apr_bp.cmp(&debts[a].apr_bp)).then(debts[a].name.cmp(&debts[b].name)));
        ix
    };

    for m in 1..=MAX_MONTHS {
        let month = month_start(first, m - 1);
        let mut interest_sum = 0;
        let mut paid = vec![0i64; debts.len()];

        // Step 1: interest.
        for (i, d) in debts.iter().enumerate() {
            if bal[i] > 0 {
                let int = monthly_interest(bal[i], effective_apr(d, month));
                bal[i] += int;
                interest_sum += int;
            }
        }
        // Step 2: minimums.
        let mut avail = budget_cents;
        for (i, d) in debts.iter().enumerate() {
            if bal[i] > 0 {
                let p = d.min_payment_cents.min(bal[i]);
                bal[i] -= p;
                paid[i] += p;
                avail -= p;
            }
        }
        // Lumps for this month. A named debt gets it first; the rest joins the budget.
        let mut month_money = budget_cents;
        for l in lumps.iter().filter(|l| month_start(l.month, 0) == month) {
            let mut amt = l.amount_cents.max(0);
            month_money += amt;
            if let Some(id) = &l.debt_id {
                if let Some(i) = debts.iter().position(|d| &d.id == id) {
                    let p = amt.min(bal[i]);
                    bal[i] -= p;
                    paid[i] += p;
                    amt -= p;
                }
            }
            avail += amt;
        }
        // Steps 3 and 4: everything left goes to the target, then the next one.
        let order = target_order(&debts, &bal, strategy, month, &snowball_order);
        for i in order {
            if avail <= 0 {
                break;
            }
            if bal[i] > 0 {
                let p = avail.min(bal[i]);
                bal[i] -= p;
                paid[i] += p;
                avail -= p;
            }
        }

        if m == 1 {
            out.first_month = debts
                .iter()
                .enumerate()
                .map(|(i, d)| Payment { debt_id: d.id.clone(), amount_cents: paid[i] })
                .collect();
        }
        for (i, d) in debts.iter().enumerate() {
            if bal[i] == 0 && paid[i] > 0 && !out.paid_off.iter().any(|p| p.debt_id == d.id) {
                out.paid_off.push(PaidOff { debt_id: d.id.clone(), month });
            }
        }
        let paid_sum: i64 = paid.iter().sum();
        out.total_interest_cents += interest_sum;
        out.rows.push(MonthRow { month, interest_cents: interest_sum, paid_cents: paid_sum, balance_cents: bal.iter().sum() });

        if bal.iter().all(|b| *b == 0) {
            out.months = Some(m);
            out.debt_free_month = Some(month);
            out.months_exact = (m - 1) as f64 + (paid_sum as f64 / month_money.max(1) as f64).min(1.0);
            return out;
        }
    }
    out.warning = Some("This plan does not pay off the debt in 50 years. Raise the budget.".into());
    out
}

fn target_order(debts: &[&DebtIn], bal: &[i64], strategy: Strategy, month: NaiveDate, snowball: &[usize]) -> Vec<usize> {
    let mut ix: Vec<usize> = (0..debts.len()).collect();
    let avalanche = |a: &usize, b: &usize| {
        effective_apr(debts[*b], month)
            .cmp(&effective_apr(debts[*a], month))
            .then(bal[*a].cmp(&bal[*b]))
            .then(debts[*a].name.cmp(&debts[*b].name))
    };
    match strategy {
        Strategy::Avalanche => ix.sort_by(avalanche),
        Strategy::Snowball => return snowball.to_vec(),
        Strategy::Custom => ix.sort_by(|a, b| {
            let oa = debts[*a].order.unwrap_or(i64::MAX);
            let ob = debts[*b].order.unwrap_or(i64::MAX);
            oa.cmp(&ob).then_with(|| avalanche(a, b))
        }),
    }
    ix
}

/// "$1,234.56" for messages.
pub fn dollars(cents: i64) -> String {
    let neg = cents < 0;
    let c = cents.unsigned_abs();
    let whole = (c / 100).to_string();
    let mut grouped = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{}${}.{:02}", if neg { "-" } else { "" }, grouped, c % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(id: &str, bal: i64, apr: i64, min: i64) -> DebtIn {
        DebtIn { id: id.into(), name: id.into(), balance_cents: bal, apr_bp: apr, min_payment_cents: min, promo_apr_bp: None, promo_ends_on: None, order: None }
    }
    fn jan() -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, 15).unwrap()
    }

    #[test]
    fn interest_rounds_half_up() {
        // $1,000 at 24% = $20.00 a month.
        assert_eq!(monthly_interest(100_000, 2400), 2000);
        // $123.45 at 19.99%: 12345*1999/120000 = 205.647... -> 206 cents.
        assert_eq!(monthly_interest(12_345, 1999), 206);
        // Exactly half a cent rounds up: 60000/120000 = 0.5.
        assert_eq!(monthly_interest(60_000, 1), 1);
        assert_eq!(monthly_interest(0, 2000), 0);
    }

    #[test]
    fn dollars_format() {
        assert_eq!(dollars(123_456), "$1,234.56");
        assert_eq!(dollars(5), "$0.05");
        assert_eq!(dollars(-100_000_000), "-$1,000,000.00");
    }

    #[test]
    fn single_debt_no_interest() {
        let p = project(&[d("a", 100_000, 0, 10_000)], 25_000, Strategy::Avalanche, jan(), &[]);
        assert_eq!(p.months, Some(4));
        assert_eq!(p.total_interest_cents, 0);
        assert_eq!(p.debt_free_month, NaiveDate::from_ymd_opt(2027, 4, 1));
        assert_eq!(p.first_month[0].amount_cents, 25_000);
    }

    #[test]
    fn budget_below_minimums_warns() {
        let p = project(&[d("a", 100_000, 2000, 5_000), d("b", 50_000, 2000, 5_000)], 9_000, Strategy::Avalanche, jan(), &[]);
        assert!(p.months.is_none());
        assert!(p.warning.unwrap().contains("less than the minimums"));
    }

    #[test]
    fn interest_above_minimum_warns() {
        // $10,000 at 30% = $250 interest, minimum $100.
        let p = project(&[d("a", 1_000_000, 3000, 10_000)], 50_000, Strategy::Avalanche, jan(), &[]);
        assert!(p.months.is_none());
        assert!(p.warning.unwrap().contains("more than the minimum"));
    }

    #[test]
    fn avalanche_targets_high_apr_snowball_small_balance() {
        let debts = [d("big_high", 300_000, 2999, 9_000), d("small_low", 50_000, 999, 2_500)];
        let av = project(&debts, 30_000, Strategy::Avalanche, jan(), &[]);
        let sb = project(&debts, 30_000, Strategy::Snowball, jan(), &[]);
        // Avalanche puts the extra on the 29.99% card.
        assert_eq!(av.first_month.iter().find(|p| p.debt_id == "big_high").unwrap().amount_cents, 27_500);
        // Snowball puts it on the smallest balance.
        assert_eq!(sb.first_month.iter().find(|p| p.debt_id == "small_low").unwrap().amount_cents, 21_000);
        assert!(av.total_interest_cents <= sb.total_interest_cents);
        assert_eq!(sb.paid_off[0].debt_id, "small_low");
    }

    #[test]
    fn promo_rate_until_end() {
        let mut x = d("a", 120_000, 2400, 10_000);
        x.promo_apr_bp = Some(0);
        x.promo_ends_on = NaiveDate::from_ymd_opt(2027, 3, 1);
        let p = project(&[x], 10_000, Strategy::Avalanche, jan(), &[]);
        // Jan and Feb: 0%. March: 24% on what is left.
        assert_eq!(p.rows[0].interest_cents, 0);
        assert_eq!(p.rows[1].interest_cents, 0);
        assert_eq!(p.rows[2].interest_cents, monthly_interest(100_000, 2400));
    }

    #[test]
    fn lump_goes_to_named_debt() {
        let debts = [d("a", 200_000, 2000, 5_000), d("b", 100_000, 1000, 5_000)];
        let lump = Lump { month: NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(), amount_cents: 80_000, debt_id: Some("b".into()) };
        let p = project(&debts, 10_000, Strategy::Avalanche, jan(), &[lump]);
        assert_eq!(p.first_month.iter().find(|x| x.debt_id == "b").unwrap().amount_cents, 85_000);
        let base = project(&debts, 10_000, Strategy::Avalanche, jan(), &[]);
        assert!(p.months.unwrap() < base.months.unwrap());
    }

    #[test]
    fn custom_order() {
        let mut a = d("a", 200_000, 2500, 5_000);
        let mut b = d("b", 100_000, 1000, 5_000);
        a.order = Some(2);
        b.order = Some(1);
        let p = project(&[a, b], 20_000, Strategy::Custom, jan(), &[]);
        assert_eq!(p.first_month.iter().find(|x| x.debt_id == "b").unwrap().amount_cents, 15_000);
    }

    /// Checked against an independent spreadsheet-style model
    /// (docs/money/payoff-check.csv, built with Python Decimal, ROUND_HALF_UP).
    #[test]
    fn matches_spreadsheet() {
        let debts = [
            d("chase", 450_000, 2499, 13_500),
            d("wells", 210_000, 2024, 6_300),
            d("capone", 98_000, 2899, 3_500),
            d("star", 160_000, 1049, 4_800),
            d("creditone", 52_000, 2949, 3_000),
        ];
        let av = project(&debts, 60_000, Strategy::Avalanche, jan(), &[]);
        let sb = project(&debts, 60_000, Strategy::Snowball, jan(), &[]);
        assert_eq!((av.months, av.total_interest_cents), (SHEET_AV.0, SHEET_AV.1));
        assert_eq!((sb.months, sb.total_interest_cents), (SHEET_SB.0, SHEET_SB.1));
    }
    const SHEET_AV: (Option<u32>, i64) = (Some(20), 174_907);
    const SHEET_SB: (Option<u32>, i64) = (Some(20), 198_385);
}

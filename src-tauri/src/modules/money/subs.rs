//! Subscription hunter (spec): finds repeat charges, flags price hikes,
//! and reminds before renewals.
//!
//! A subscription is 2 or more charges at the same merchant, at a steady
//! rhythm (weekly, every 2 weeks, monthly, quarterly, or yearly), with
//! amounts close to each other.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use super::txns::merchant_key;
use super::{date, ymd};
use crate::db::{ids, DbError};

/// How far back we look.
pub const LOOKBACK_DAYS: i64 = 400;
/// Amounts more than this far from the typical charge aren't the same subscription.
pub const AMOUNT_TOLERANCE_PCT: i64 = 25;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Cadence {
    Weekly,
    Biweekly,
    Monthly,
    Quarterly,
    Yearly,
}

impl Cadence {
    fn from_days(d: i64) -> Option<Self> {
        match d {
            6..=8 => Some(Self::Weekly),
            13..=16 => Some(Self::Biweekly),
            26..=35 => Some(Self::Monthly),
            85..=96 => Some(Self::Quarterly),
            350..=380 => Some(Self::Yearly),
            _ => None,
        }
    }
    pub fn next(self, last: NaiveDate) -> NaiveDate {
        match self {
            Self::Weekly => last + Duration::days(7),
            Self::Biweekly => last + Duration::days(14),
            Self::Monthly => last + chrono::Months::new(1),
            Self::Quarterly => last + chrono::Months::new(3),
            Self::Yearly => last + chrono::Months::new(12),
        }
    }
    pub fn per_year(self) -> i64 {
        match self {
            Self::Weekly => 52,
            Self::Biweekly => 26,
            Self::Monthly => 12,
            Self::Quarterly => 4,
            Self::Yearly => 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Subscription {
    pub key: String,
    pub name: String,
    pub cadence: Cadence,
    /// Latest charge (positive).
    pub amount_cents: i64,
    pub previous_cents: i64,
    pub last_on: String,
    pub next_on: String,
    pub yearly_cents: i64,
    pub charges: usize,
    /// active, ignored, cancelled
    pub status: String,
    pub price_went_up: bool,
}

/// Pure detection over (date, amount out as positive cents, merchant) rows.
pub fn detect(rows: &[(NaiveDate, i64, String)]) -> Vec<Subscription> {
    let mut groups: BTreeMap<String, Vec<(NaiveDate, i64, String)>> = BTreeMap::new();
    for r in rows {
        let k = merchant_key(&r.2);
        if !k.is_empty() && r.1 > 0 {
            groups.entry(k).or_default().push(r.clone());
        }
    }
    let mut out = Vec::new();
    for (key, mut g) in groups {
        g.sort_by_key(|r| r.0);
        g.dedup_by_key(|r| r.0); // two charges on one day count once
        if g.len() < 2 {
            continue;
        }
        let mut gaps: Vec<i64> = g.windows(2).map(|w| (w[1].0 - w[0].0).num_days()).collect();
        gaps.sort();
        let Some(cadence) = Cadence::from_days(gaps[gaps.len() / 2]) else { continue };
        let mut amounts: Vec<i64> = g.iter().map(|r| r.1).collect();
        amounts.sort();
        let typical = amounts[amounts.len() / 2];
        let close = |a: i64| (a - typical).abs() * 100 <= typical * AMOUNT_TOLERANCE_PCT;
        if !g.iter().all(|r| close(r.1)) {
            continue;
        }
        let last = g.last().unwrap();
        let prev = &g[g.len() - 2];
        out.push(Subscription {
            name: last.2.clone(),
            cadence,
            amount_cents: last.1,
            previous_cents: prev.1,
            last_on: ymd(last.0),
            next_on: ymd(cadence.next(last.0)),
            yearly_cents: last.1 * cadence.per_year(),
            charges: g.len(),
            status: "active".into(),
            price_went_up: last.1 > prev.1,
            key,
        });
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.yearly_cents));
    out
}

pub fn list(conn: &Connection) -> Result<Vec<Subscription>, DbError> {
    let since = ymd(ids::local_today(Utc::now()) - Duration::days(LOOKBACK_DAYS));
    let mut stmt = conn.prepare(
        "SELECT posted_on, -amount_cents, coalesce(merchant, '') FROM transactions
         WHERE archived_at IS NULL AND amount_cents < 0 AND posted_on >= ?1
           AND coalesce(category, '') NOT IN ('Transfer', 'Debt payment', 'Income')",
    )?;
    let rows: Vec<(NaiveDate, i64, String)> = stmt
        .query_map(params![since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|(d, a, m)| date(&d).ok().map(|d| (d, a, m)))
        .collect();
    let mut subs = detect(&rows);
    let mut stmt = conn.prepare("SELECT merchant_key, status FROM subscriptions")?;
    let statuses: BTreeMap<String, String> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for s in &mut subs {
        if let Some(st) = statuses.get(&s.key) {
            s.status = st.clone();
        }
    }
    Ok(subs)
}

pub fn set_status(conn: &Connection, key: &str, status: &str) -> Result<(), DbError> {
    if !["active", "ignored", "cancelled"].contains(&status) {
        return Err(DbError::Invalid("Unknown status.".into()));
    }
    conn.execute(
        "INSERT INTO subscriptions (merchant_key, status, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(merchant_key) DO UPDATE SET status = ?2, updated_at = ?3",
        params![key, status, ids::now_iso()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(d: &str, a: i64, m: &str) -> (NaiveDate, i64, String) {
        (NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap(), a, m.into())
    }

    #[test]
    fn two_monthly_charges_make_a_subscription() {
        let s = detect(&[r("2026-10-14", 1549, "NETFLIX.COM 866"), r("2026-11-14", 1549, "NETFLIX.COM 866")]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].cadence, Cadence::Monthly);
        assert_eq!(s[0].next_on, "2026-12-14");
        assert_eq!(s[0].yearly_cents, 1549 * 12);
        assert!(!s[0].price_went_up);
    }

    #[test]
    fn price_hike_flagged() {
        let s = detect(&[r("2026-09-03", 1099, "Spotify USA"), r("2026-10-03", 1099, "Spotify USA"), r("2026-11-03", 1199, "Spotify USA")]);
        assert!(s[0].price_went_up);
        assert_eq!((s[0].previous_cents, s[0].amount_cents), (1099, 1199));
    }

    #[test]
    fn groceries_are_not_a_subscription() {
        let s = detect(&[r("2026-11-01", 8_000, "CARRS 1805"), r("2026-11-08", 3_000, "CARRS 1805"), r("2026-11-15", 12_000, "CARRS 1805")]);
        assert!(s.is_empty());
        let s = detect(&[r("2026-11-01", 999, "Random"), r("2026-11-21", 999, "Random")]);
        assert!(s.is_empty(), "20 days is no known rhythm");
    }

    #[test]
    fn yearly() {
        let s = detect(&[r("2025-12-20", 13_900, "AMAZON PRIME"), r("2026-12-20", 13_900, "AMAZON PRIME")]);
        assert_eq!(s[0].cadence, Cadence::Yearly);
    }
}

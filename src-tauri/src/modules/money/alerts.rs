//! Money alerts, run by the agent (at most every 15 minutes):
//! bill reminders 5 days out and on the due day, autopay bills marked
//! paid, promo APR ending in 60 and 30 days, "Still want it?" after 72
//! hours, price hikes, and renewals coming up.
//!
//! Each alert is raised once (see `money_alerts`).

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};

use super::{alert_once, bills, date, dollars, goals, plan, short_date, subs, ymd};
use crate::db::{ids, settings, DbError};
use crate::rules::offset_fire;

/// Spec: bill reminder 5 days out.
pub const BILL_LEAD_DAYS: i64 = 5;
/// Renewal heads-up for subscriptions.
pub const RENEWAL_LEAD_DAYS: i64 = 3;
pub const KEY_LAST_RUN: &str = "money.alerts_at";
pub const EVERY_MINUTES: i64 = 15;

pub fn run_if_due(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let last = settings::get(conn, KEY_LAST_RUN)?.and_then(|s| DateTime::parse_from_rfc3339(&s).ok()).map(|d| d.with_timezone(&Utc));
    if last.is_some_and(|l| now - l < Duration::minutes(EVERY_MINUTES)) {
        return Ok(());
    }
    run(conn, now)?;
    settings::set(conn, KEY_LAST_RUN, &ids::to_iso(now))
}

pub fn run(conn: &Connection, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ids::local_today(now);

    // Bills.
    for b in bills::list(conn, now)? {
        let first = date(&b.first_due_on)?;
        for due in bills::unpaid_between(conn, &b.id, &b.rrule, first, today, today + Duration::days(BILL_LEAD_DAYS))? {
            let amount = b.amount_cents.or(b.planned_cents).map(|c| format!(" {}", dollars(c))).unwrap_or_default();
            if b.autopay {
                // Autopay: no nagging. Mark it paid on the due day.
                if due <= today {
                    bills::mark_paid(conn, &b.id, &ymd(due), None)?;
                }
                continue;
            }
            let ahead = offset_fire(due, BILL_LEAD_DAYS).max(now - Duration::minutes(1));
            alert_once(conn, &format!("bill:{}:{}:5d", b.id, ymd(due)), &format!("{} is due {}.{}", b.name, short_date(due), amount), ahead, 2, false, None)?;
            // Spec: a bill due today is urgent and may break quiet hours.
            alert_once(conn, &format!("bill:{}:{}:due", b.id, ymd(due)), &format!("{} is due today.{}", b.name, amount), offset_fire(due, 0), 3, true, None)?;
        }
    }

    // Promo APR ending.
    for p in plan::board(conn)?.promos {
        let ends = date(&p.ends_on)?;
        for days in plan::PROMO_ALERT_DAYS {
            if p.days_left <= days {
                let title = format!("The promo rate on {} ends {} ({} days). Pay it down or plan for the new rate.", p.name, short_date(ends), p.days_left);
                alert_once(conn, &format!("promo:{}:{}:{days}", p.account_id, p.ends_on), &title, now, 2, false, None)?;
            }
        }
    }

    // 72-hour pause.
    for w in goals::wishes(conn)? {
        let at = DateTime::parse_from_rfc3339(&w.ask_at).map(|d| d.with_timezone(&Utc)).unwrap_or(now);
        if at <= now + Duration::days(1) {
            alert_once(conn, &format!("wish:{}", w.id), &format!("Still want it? {}", w.title), at, 1, false, Some(&w.id))?;
        }
    }

    // Subscriptions.
    for s in subs::list(conn)? {
        if s.status != "active" {
            continue;
        }
        if s.price_went_up {
            let title = format!("{} went up: {} to {}.", s.name, dollars(s.previous_cents), dollars(s.amount_cents));
            alert_once(conn, &format!("subhike:{}:{}", s.key, s.amount_cents), &title, now, 2, false, None)?;
            conn.execute("UPDATE subscriptions SET alerted_amount_cents = ?2 WHERE merchant_key = ?1", params![s.key, s.amount_cents])?;
        }
        let next = date(&s.next_on)?;
        let days = (next - today).num_days();
        if matches!(s.cadence, subs::Cadence::Monthly | subs::Cadence::Quarterly | subs::Cadence::Yearly) && (0..=RENEWAL_LEAD_DAYS).contains(&days) {
            let title = format!("{} renews {} ({}). Still using it?", s.name, short_date(next), dollars(s.amount_cents));
            alert_once(conn, &format!("subrenew:{}:{}", s.key, s.next_on), &title, offset_fire(next, RENEWAL_LEAD_DAYS).max(now - Duration::minutes(1)), 1, false, None)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;
    use crate::modules::money::bills::{BillInput, Repeat};
    use crate::modules::money::txns::{self, TxnInput};
    use crate::modules::money::accounts::{checking, create};

    fn open_titles(c: &Connection) -> Vec<String> {
        let mut s = c.prepare("SELECT title FROM reminders WHERE state = 'pending' ORDER BY title").unwrap();
        s.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    #[test]
    fn bill_alerts_once_and_close_when_paid() {
        let c = test_conn();
        let now = Utc::now();
        let today = ids::local_today(now);
        let due = today + Duration::days(4);
        let b = bills::create(&c, &BillInput { name: "Rent".into(), amount_cents: Some(120_000), account_id: None, repeat: Repeat::Monthly, first_due_on: ymd(due), autopay: false, category: None, is_rental: false }).unwrap();
        run(&c, now).unwrap();
        run(&c, now).unwrap();
        let t = open_titles(&c);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t.iter().any(|x| x.contains("$1,200.00")));
        bills::mark_paid(&c, &b.id, &ymd(due), None).unwrap();
        assert!(open_titles(&c).is_empty());
    }

    #[test]
    fn autopay_marks_paid_quietly() {
        let c = test_conn();
        let now = Utc::now();
        let today = ids::local_today(now);
        let b = bills::create(&c, &BillInput { name: "Netflix".into(), amount_cents: Some(1549), account_id: None, repeat: Repeat::Monthly, first_due_on: ymd(today), autopay: true, category: None, is_rental: false }).unwrap();
        run(&c, now).unwrap();
        assert!(open_titles(&c).is_empty());
        assert_eq!(bills::get(&c, &b.id).unwrap().last_paid_on, Some(ymd(today)));
    }

    #[test]
    fn price_hike_alert() {
        let c = test_conn();
        let now = Utc::now();
        let today = ids::local_today(now);
        let a = create(&c, &checking(0)).unwrap();
        for (back, amt) in [(62, -1099), (31, -1199)] {
            txns::add(&c, &TxnInput { account_id: a.id.clone(), posted_on: ymd(today - Duration::days(back)), amount_cents: amt, merchant: Some("SPOTIFY USA".into()), category: None, is_rental: false, note: None }).unwrap();
        }
        run(&c, now).unwrap();
        assert!(open_titles(&c).iter().any(|t| t.contains("went up: $10.99 to $11.99")));
    }
}

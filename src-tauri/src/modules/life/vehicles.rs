//! Vehicles: fuel log and miles per gallon. Mileage readings and service
//! schedules use the shared meter and upkeep code.

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::{date, items, upkeep, ymd};
use crate::db::{ids, DbError};

#[derive(Debug, Clone, Serialize)]
pub struct Fill {
    pub id: String,
    pub filled_on: String,
    pub odometer: Option<f64>,
    /// Thousandths of a gallon.
    pub gallons_milli: i64,
    pub cost_cents: Option<i64>,
    pub full_tank: bool,
    /// MPG since the last full tank, when it can be worked out.
    pub mpg: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VehicleStats {
    pub fills: Vec<Fill>,
    pub avg_mpg: Option<f64>,
    pub fuel_cents_year: i64,
    pub service_cents_total: i64,
    pub miles_per_day: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FillInput {
    pub filled_on: String,
    pub odometer: Option<f64>,
    pub gallons_milli: i64,
    pub cost_cents: Option<i64>,
    #[serde(default = "yes")]
    pub full_tank: bool,
}

fn yes() -> bool {
    true
}

pub fn add_fill(conn: &Connection, item_id: &str, f: &FillInput, now: DateTime<Utc>) -> Result<Fill, DbError> {
    let item = items::get(conn, item_id, now)?;
    if item.kind != "vehicle" {
        return Err(DbError::Invalid("Fuel goes on a vehicle.".into()));
    }
    let d = date(&f.filled_on).ok_or_else(|| DbError::Invalid("Use a date.".into()))?;
    if f.gallons_milli <= 0 || f.gallons_milli > 500_000 {
        return Err(DbError::Invalid("Gallons must be more than 0.".into()));
    }
    if f.cost_cents.is_some_and(|c| c < 0) {
        return Err(DbError::Invalid("Cost can't be below 0.".into()));
    }
    // The odometer also counts as a mileage reading.
    if let Some(odo) = f.odometer {
        let latest = items::latest_reading(conn, item_id)?;
        if latest.as_ref().is_none_or(|r| odo > r.value) {
            items::add_reading(conn, item_id, odo, &ymd(d), now)?;
        }
    }
    let id = ids::new_id();
    conn.execute(
        "INSERT INTO fuel_log (id, item_id, filled_on, odometer, gallons_milli, cost_cents, full_tank, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, item_id, ymd(d), f.odometer, f.gallons_milli, f.cost_cents, f.full_tank as i64, ids::now_iso()],
    )?;
    stats(conn, item_id, now)?.fills.into_iter().find(|x| x.id == id).ok_or(DbError::NotFound)
}

pub fn delete_fill(conn: &Connection, id: &str) -> Result<(), DbError> {
    conn.execute("DELETE FROM fuel_log WHERE id = ?1", params![id])?;
    Ok(())
}

/// MPG between full tanks: miles since the last full fill divided by all
/// gallons added since then (partial fills included).
pub fn with_mpg(mut fills: Vec<Fill>) -> Vec<Fill> {
    fills.sort_by(|a, b| a.filled_on.cmp(&b.filled_on).then(a.odometer.partial_cmp(&b.odometer).unwrap_or(std::cmp::Ordering::Equal)));
    let mut last_full: Option<f64> = None;
    let mut gallons_since: i64 = 0;
    for f in fills.iter_mut() {
        gallons_since += f.gallons_milli;
        if f.full_tank {
            if let (Some(start), Some(end)) = (last_full, f.odometer) {
                if end > start && gallons_since > 0 {
                    let mpg = (end - start) / (gallons_since as f64 / 1000.0);
                    f.mpg = Some((mpg * 10.0).round() / 10.0);
                }
            }
            if f.odometer.is_some() {
                last_full = f.odometer;
            }
            gallons_since = 0;
        }
    }
    fills.reverse();
    fills
}

pub fn stats(conn: &Connection, item_id: &str, now: DateTime<Utc>) -> Result<VehicleStats, DbError> {
    let mut stmt = conn.prepare("SELECT id, filled_on, odometer, gallons_milli, cost_cents, full_tank FROM fuel_log WHERE item_id = ?1 ORDER BY filled_on")?;
    let fills: Vec<Fill> = stmt
        .query_map(params![item_id], |r| {
            Ok(Fill { id: r.get(0)?, filled_on: r.get(1)?, odometer: r.get(2)?, gallons_milli: r.get(3)?, cost_cents: r.get(4)?, full_tank: r.get::<_, i64>(5)? != 0, mpg: None })
        })?
        .collect::<Result<_, _>>()?;
    let fills = with_mpg(fills);
    let mpgs: Vec<f64> = fills.iter().filter_map(|f| f.mpg).take(10).collect();
    let avg_mpg = if mpgs.is_empty() { None } else { Some((mpgs.iter().sum::<f64>() / mpgs.len() as f64 * 10.0).round() / 10.0) };
    let today = ids::local_today(now);
    let year_ago = ymd(today - chrono::Duration::days(365));
    let fuel_cents_year = fills.iter().filter(|f| f.filled_on >= year_ago).filter_map(|f| f.cost_cents).sum();
    Ok(VehicleStats {
        fills: fills.into_iter().take(50).collect(),
        avg_mpg,
        fuel_cents_year,
        service_cents_total: upkeep::spent_on(conn, item_id)?,
        miles_per_day: items::rate_per_day(conn, item_id, today)?.map(|r| r.round()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(on: &str, odo: f64, gal: i64, full: bool) -> Fill {
        Fill { id: on.into(), filled_on: on.into(), odometer: Some(odo), gallons_milli: gal, cost_cents: None, full_tank: full, mpg: None }
    }

    #[test]
    fn mpg_between_full_tanks() {
        let got = with_mpg(vec![
            fill("2027-01-01", 10_000.0, 12_000, true),
            fill("2027-01-08", 10_150.0, 5_000, false),
            fill("2027-01-15", 10_300.0, 10_000, true),
        ]);
        // 300 miles on 15 gallons.
        assert_eq!(got[0].mpg, Some(20.0));
        assert_eq!(got[1].mpg, None);
        assert_eq!(got[2].mpg, None);
    }
}

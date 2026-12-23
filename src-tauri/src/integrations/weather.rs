//! Weather from the National Weather Service (free, no key).
//!
//! Every 3 hours the agent fetches the 7-day forecast for your location
//! (default Anchorage). Freeze, heavy snow, and heat in the forecast turn
//! into reminders, once each. The forecast is cached so Today and the daily
//! brief work offline. Only the location is sent, never anything personal.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::http;
use crate::db::{ids, settings, DbError};
use crate::modules::{life, tasks};
use crate::AppState;

pub const DEFAULT_LAT: f64 = 61.2181;
pub const DEFAULT_LON: f64 = -149.9003;
/// How often to fetch the forecast.
pub const REFRESH_HOURS: i64 = 3;
/// Spec: "first hard freeze". 28°F is the usual hard freeze line.
pub const HARD_FREEZE_F: i64 = 28;
/// Snow this deep or more in one period counts as heavy.
pub const HEAVY_SNOW_IN: u32 = 6;
/// Hot for Southcentral Alaska.
pub const HEAT_F: i64 = 80;

const K_ON: &str = "weather.on";
const K_LAT: &str = "weather.lat";
const K_LON: &str = "weather.lon";
const K_URL: &str = "weather.forecast_url";
const K_CACHE: &str = "weather.cache";
const K_AT: &str = "weather.fetched_at";
const K_ERR: &str = "weather.error";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Period {
    pub name: String,
    /// Local start time from NWS, with its offset.
    pub start: String,
    pub day: bool,
    pub temp_f: i64,
    pub short: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WeatherSettings {
    pub on: bool,
    pub lat: f64,
    pub lon: f64,
    pub fetched_at: Option<String>,
    pub error: Option<String>,
}

pub fn get_settings(conn: &Connection) -> Result<WeatherSettings, DbError> {
    let num = |k: &str, d: f64| -> Result<f64, DbError> { Ok(settings::get(conn, k)?.and_then(|v| v.parse().ok()).unwrap_or(d)) };
    Ok(WeatherSettings {
        on: settings::get(conn, K_ON)?.as_deref() != Some("0"),
        lat: num(K_LAT, DEFAULT_LAT)?,
        lon: num(K_LON, DEFAULT_LON)?,
        fetched_at: settings::get(conn, K_AT)?,
        error: settings::get(conn, K_ERR)?.filter(|e| !e.is_empty()),
    })
}

pub fn save_settings(conn: &Connection, on: bool, lat: f64, lon: f64) -> Result<(), DbError> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err(DbError::Invalid("That location doesn't look right.".into()));
    }
    settings::set(conn, K_ON, if on { "1" } else { "0" })?;
    // NWS wants at most 4 decimals. A new place needs a new forecast link.
    settings::set(conn, K_LAT, &format!("{lat:.4}"))?;
    settings::set(conn, K_LON, &format!("{lon:.4}"))?;
    settings::set(conn, K_URL, "")?;
    settings::set(conn, K_AT, "")
}

/// The cached forecast, newest fetch.
pub fn cached(conn: &Connection) -> Result<Vec<Period>, DbError> {
    Ok(settings::get(conn, K_CACHE)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

pub fn parse_periods(body: &Value) -> Vec<Period> {
    body["properties"]["periods"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let mut t = p["temperature"].as_i64()?;
                    if p["temperatureUnit"].as_str() == Some("C") {
                        t = t * 9 / 5 + 32;
                    }
                    Some(Period {
                        name: p["name"].as_str()?.to_string(),
                        start: p["startTime"].as_str()?.to_string(),
                        day: p["isDaytime"].as_bool().unwrap_or(true),
                        temp_f: t,
                        short: p["shortForecast"].as_str().unwrap_or_default().to_string(),
                        detail: p["detailedForecast"].as_str().unwrap_or_default().to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn word_num(w: &str) -> Option<u32> {
    let w = w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    w.parse().ok().or(match w.as_str() {
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        "ten" => Some(10),
        "eleven" => Some(11),
        "twelve" => Some(12),
        _ => None,
    })
}

/// Most snow NWS expects in a period, from text like "New snow
/// accumulation of 6 to 10 inches possible."
pub fn snow_inches(detail: &str) -> Option<u32> {
    let lower = detail.to_lowercase();
    let i = lower.find("snow accumulation")?;
    let rest = &lower[i..];
    let end = rest.find("inch")?;
    rest[..end].split_whitespace().filter_map(word_num).max()
}

fn date_of(p: &Period) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(&p.start).ok().map(|d| d.date_naive())
}

#[derive(Debug, PartialEq)]
pub struct Alert {
    pub key: String,
    pub title: String,
    /// Set for a freeze: make a "Winterize" task due that day.
    pub winterize_by: Option<NaiveDate>,
}

/// What the forecast calls for. Keys make each one fire once.
pub fn alerts(periods: &[Period]) -> Vec<Alert> {
    let mut out = Vec::new();
    if let Some(p) = periods.iter().find(|p| p.temp_f <= HARD_FREEZE_F) {
        if let Some(d) = date_of(p) {
            // Seasons run July to June, so one freeze alert per winter.
            let season = if d.month() >= 7 { d.year() } else { d.year() - 1 };
            out.push(Alert {
                key: format!("wx:freeze:{season}"),
                title: format!("First hard freeze {} ({}°F). Time to winterize.", p.name, p.temp_f),
                winterize_by: Some(d),
            });
        }
    }
    for p in periods {
        let Some(d) = date_of(p) else { continue };
        if let Some(n) = snow_inches(&p.detail).filter(|n| *n >= HEAVY_SNOW_IN) {
            out.push(Alert {
                key: format!("wx:snow:{d}"),
                title: format!("Heavy snow {}: up to {n} inches. Plug in the car and check the shovel.", p.name),
                winterize_by: None,
            });
        }
        if p.day && p.temp_f >= HEAT_F {
            out.push(Alert { key: format!("wx:heat:{d}"), title: format!("Hot {}: {}°F. Water, shade, and check on pets.", p.name, p.temp_f), winterize_by: None });
        }
    }
    // One snow alert per day even if day and night both match.
    out.dedup_by(|a, b| a.key == b.key);
    out
}

/// Saves the forecast and turns it into reminders and a winterize task.
pub fn apply(conn: &Connection, periods: &[Period], now: DateTime<Utc>) -> Result<usize, DbError> {
    settings::set(conn, K_CACHE, &serde_json::to_string(periods).unwrap_or_default())?;
    settings::set(conn, K_AT, &ids::to_iso(now))?;
    settings::set(conn, K_ERR, "")?;
    let mut made = 0;
    for a in alerts(periods) {
        if let Some(d) = a.winterize_by {
            if life::mark_seen(conn, &format!("{}:task", a.key))? {
                let t = tasks::create(
                    conn,
                    &tasks::NewTask {
                        title: "Winterize".into(),
                        energy: Some(tasks::Energy::Medium),
                        est_minutes: Some(90),
                        data: tasks::TaskData { due_on: Some(life::ymd(d)), ..Default::default() },
                    },
                )?;
                if let Some(c) = life::checklist_def("winterize") {
                    tasks::add_steps(conn, &t.id, &c.steps)?;
                }
            }
        }
        if life::alert_once(conn, &a.key, &a.title, now, 2, false, None)?.is_some() {
            made += 1;
        }
    }
    Ok(made)
}

fn fetch(lat: f64, lon: f64, url: Option<String>) -> Result<(String, Vec<Period>), String> {
    let c = http::client();
    let get = |u: &str| -> Result<Value, String> {
        c.get(u)
            .header("Accept", "application/geo+json")
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| http::short_error("NWS weather", &e))?
            .json::<Value>()
            .map_err(|_| "NWS weather sent something odd.".to_string())
    };
    let url = match url.filter(|u| u.starts_with("https://api.weather.gov/")) {
        Some(u) => u,
        None => {
            let p = get(&format!("https://api.weather.gov/points/{lat:.4},{lon:.4}"))?;
            p["properties"]["forecast"].as_str().ok_or("No NWS forecast for that location. NWS covers the US only.")?.to_string()
        }
    };
    let body = get(&url)?;
    Ok((url, parse_periods(&body)))
}

/// Called by the agent's sync loop. Network work runs without the lock.
/// `force` skips the 3-hour wait (the Refresh button).
pub fn sync(state: &AppState, force: bool) -> Result<usize, String> {
    let now = Utc::now();
    let (s, url) = super::with_conn(state, |c| Ok((get_settings(c)?, settings::get(c, K_URL)?.filter(|u| !u.is_empty()))))?;
    if !s.on {
        return Ok(0);
    }
    let fresh = s.fetched_at.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).is_some_and(|t| now - t.with_timezone(&Utc) < Duration::hours(REFRESH_HOURS));
    if fresh && !force {
        return Ok(0);
    }
    match fetch(s.lat, s.lon, url) {
        Ok((url, periods)) => super::with_conn(state, |c| {
            settings::set(c, K_URL, &url)?;
            apply(c, &periods, now)
        }),
        Err(e) => {
            let _ = super::with_conn(state, |c| settings::set(c, K_ERR, &e));
            Err(e)
        }
    }
}

/// One plain line for Today and the brief, like "Today: 18°F, Light Snow. Tonight: 5°F."
pub fn today_line(conn: &Connection) -> Result<Option<String>, DbError> {
    let p = cached(conn)?;
    let parts: Vec<String> = p.iter().take(2).map(|x| format!("{}: {}°F, {}", x.name, x.temp_f, x.short)).collect();
    Ok((!parts.is_empty()).then(|| parts.join(". ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(name: &str, start: &str, day: bool, t: i64, detail: &str) -> Period {
        Period { name: name.into(), start: start.into(), day, temp_f: t, short: "Snow".into(), detail: detail.into() }
    }

    #[test]
    fn parses_nws() {
        let body = json!({"properties": {"periods": [
            {"name": "Tonight", "startTime": "2026-10-20T18:00:00-08:00", "isDaytime": false, "temperature": 25, "temperatureUnit": "F", "shortForecast": "Clear", "detailedForecast": "Clear, with a low around 25."}
        ]}});
        let v = parse_periods(&body);
        assert_eq!(v[0].temp_f, 25);
        assert!(!v[0].day);
    }

    #[test]
    fn snow_amounts() {
        assert_eq!(snow_inches("Snow. New snow accumulation of 6 to 10 inches possible."), Some(10));
        assert_eq!(snow_inches("New snow accumulation of around one inch possible."), Some(1));
        assert_eq!(snow_inches("Cloudy, with a high near 30."), None);
    }

    #[test]
    fn freeze_snow_heat() {
        let v = vec![
            p("Tonight", "2026-10-20T18:00:00-08:00", false, 30, ""),
            p("Wednesday Night", "2026-10-21T18:00:00-08:00", false, 26, "New snow accumulation of 8 to 12 inches possible."),
            p("Thursday Night", "2026-10-22T18:00:00-08:00", false, 20, ""),
        ];
        let a = alerts(&v);
        assert_eq!(a[0].key, "wx:freeze:2026");
        assert_eq!(a[0].winterize_by, NaiveDate::from_ymd_opt(2026, 10, 21));
        assert_eq!(a[1].key, "wx:snow:2026-10-21");
        assert_eq!(a.len(), 2);
        // Spring freezes count toward last winter's season.
        let spring = alerts(&[p("Tonight", "2027-03-01T18:00:00-09:00", false, 10, "")]);
        assert_eq!(spring[0].key, "wx:freeze:2026");
        let hot = alerts(&[p("Monday", "2027-07-01T06:00:00-08:00", true, 82, "")]);
        assert_eq!(hot[0].key, "wx:heat:2027-07-01");
    }

    #[test]
    fn apply_fires_once_and_makes_task() {
        let c = crate::modules::life::test_util::conn();
        let v = vec![p("Tonight", "2026-10-20T18:00:00-08:00", false, 20, "")];
        let now = Utc::now();
        assert_eq!(apply(&c, &v, now).unwrap(), 1);
        assert_eq!(apply(&c, &v, now).unwrap(), 0);
        let steps: i64 = c.query_row("SELECT count(*) FROM links WHERE relation = 'step_of'", [], |r| r.get(0)).unwrap();
        assert!(steps >= 5);
        assert!(today_line(&c).unwrap().unwrap().starts_with("Tonight: 20°F"));
    }
}

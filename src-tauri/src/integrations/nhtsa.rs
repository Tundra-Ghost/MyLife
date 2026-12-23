//! NHTSA: free US government vehicle data. No key needed.
//! - VIN decode: vpic.nhtsa.dot.gov
//! - Recalls by make, model, year: api.nhtsa.gov
//!
//! Only runs when you press a button. The VIN or make/model/year is the
//! only thing sent.

use serde::Serialize;
use serde_json::Value;

const VPIC: &str = "https://vpic.nhtsa.dot.gov/api/vehicles/DecodeVinValues";
const RECALLS: &str = "https://api.nhtsa.gov/recalls/recallsByVehicle";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Decoded {
    pub year: Option<String>,
    pub make: Option<String>,
    pub model: Option<String>,
    pub trim: Option<String>,
    pub engine: Option<String>,
    pub fuel: Option<String>,
    pub drive: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Recall {
    pub campaign: String,
    pub date: Option<String>,
    pub component: String,
    pub summary: String,
    pub remedy: String,
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("MyLife desktop app")
        .build()
        .map_err(|_| "Could not start the web client.".to_string())
}

/// A VIN is 17 letters and digits, never I, O, or Q.
pub fn valid_vin(vin: &str) -> bool {
    vin.len() == 17 && vin.chars().all(|c| c.is_ascii_alphanumeric() && !matches!(c.to_ascii_uppercase(), 'I' | 'O' | 'Q'))
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty() && *s != "Not Applicable").map(String::from)
}

pub fn parse_decode(body: &Value) -> Option<Decoded> {
    let r = body.get("Results")?.as_array()?.first()?;
    let engine = match (text(r, "DisplacementL"), text(r, "EngineCylinders")) {
        (Some(l), Some(c)) => Some(format!("{l} L, {c} cyl")),
        (Some(l), None) => Some(format!("{l} L")),
        _ => None,
    };
    let d = Decoded {
        year: text(r, "ModelYear"),
        make: text(r, "Make"),
        model: text(r, "Model"),
        trim: text(r, "Trim"),
        engine,
        fuel: text(r, "FuelTypePrimary"),
        drive: text(r, "DriveType"),
    };
    if d.make.is_none() && d.model.is_none() { None } else { Some(d) }
}

pub fn decode_vin(vin: &str) -> Result<Decoded, String> {
    let vin = vin.trim().to_ascii_uppercase();
    if !valid_vin(&vin) {
        return Err("A VIN is 17 letters and numbers (no I, O, or Q).".into());
    }
    let body: Value = client()?
        .get(format!("{VPIC}/{vin}"))
        .query(&[("format", "json")])
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| "Could not reach NHTSA. Check your internet.".to_string())?
        .json()
        .map_err(|_| "NHTSA sent back something odd.".to_string())?;
    parse_decode(&body).ok_or_else(|| "NHTSA didn't know that VIN.".into())
}

pub fn parse_recalls(body: &Value) -> Vec<Recall> {
    let Some(list) = body.get("results").and_then(|r| r.as_array()) else { return vec![] };
    list.iter()
        .map(|r| Recall {
            campaign: text(r, "NHTSACampaignNumber").unwrap_or_default(),
            date: text(r, "ReportReceivedDate"),
            component: text(r, "Component").unwrap_or_default(),
            summary: text(r, "Summary").unwrap_or_default(),
            remedy: text(r, "Remedy").unwrap_or_default(),
        })
        .collect()
}

pub fn recalls(make: &str, model: &str, year: &str) -> Result<Vec<Recall>, String> {
    if make.trim().is_empty() || model.trim().is_empty() || year.trim().is_empty() {
        return Err("Add the year, make, and model first.".into());
    }
    let body: Value = client()?
        .get(RECALLS)
        .query(&[("make", make.trim()), ("model", model.trim()), ("modelYear", year.trim())])
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|_| "Could not reach NHTSA. Check your internet.".to_string())?
        .json()
        .map_err(|_| "NHTSA sent back something odd.".to_string())?;
    Ok(parse_recalls(&body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn vin_check() {
        assert!(valid_vin("1HGCM82633A004352"));
        assert!(!valid_vin("1HGCM82633A00435"));
        assert!(!valid_vin("1HGCM82633A00435O"));
    }

    #[test]
    fn parses_decode_and_recalls() {
        let d = parse_decode(&json!({"Results": [{"ModelYear": "2003", "Make": "HONDA", "Model": "Accord", "Trim": "", "DisplacementL": "3.0", "EngineCylinders": "6", "DriveType": "Not Applicable"}]})).unwrap();
        assert_eq!(d.make.as_deref(), Some("HONDA"));
        assert_eq!(d.engine.as_deref(), Some("3.0 L, 6 cyl"));
        assert_eq!(d.trim, None);
        assert_eq!(d.drive, None);
        let r = parse_recalls(&json!({"results": [{"NHTSACampaignNumber": "20V123000", "Component": "AIR BAGS", "Summary": "S", "Remedy": "R"}]}));
        assert_eq!(r[0].campaign, "20V123000");
    }
}

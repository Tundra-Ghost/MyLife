//! One HTTP client for every outside service (spec: reqwest with rustls).

use std::time::Duration;

/// A generic name, so requests carry no personal details.
pub const USER_AGENT: &str = "MyLife-desktop/1.0";

pub fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .build()
        .expect("HTTP client")
}

/// Turns a failed request into short plain text. Never includes the body,
/// which could hold personal data.
pub fn short_error(service: &str, e: &reqwest::Error) -> String {
    if e.is_timeout() {
        format!("{service} did not answer. Try again later.")
    } else if e.is_connect() {
        format!("Can't reach {service}. Check the internet connection.")
    } else if let Some(s) = e.status() {
        format!("{service} said no (error {}).", s.as_u16())
    } else {
        format!("{service} request failed.")
    }
}

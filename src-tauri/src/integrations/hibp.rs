//! Have I Been Pwned, Pwned Passwords range API (free, no key).
//!
//! k-anonymity: only the first 5 characters of the password's SHA-1 hash
//! are sent. The password and the full hash never leave the PC. SHA-1 is
//! used only because this API requires it.

use sha1::{Digest, Sha1};
use zeroize::Zeroizing;

const RANGE: &str = "https://api.pwnedpasswords.com/range/";

/// Upper-case hex SHA-1 of a password.
pub fn sha1_hex(password: &str) -> Zeroizing<String> {
    let d = Sha1::digest(password.as_bytes());
    Zeroizing::new(d.iter().map(|b| format!("{b:02X}")).collect())
}

/// Finds `suffix` in a range response ("SUFFIX:COUNT" per line). Padding
/// lines have a count of 0 and are ignored.
pub fn count_in(body: &str, suffix: &str) -> u64 {
    body.lines()
        .filter_map(|l| l.trim().split_once(':'))
        .find(|(s, _)| s.eq_ignore_ascii_case(suffix))
        .and_then(|(_, n)| n.trim().parse().ok())
        .unwrap_or(0)
}

/// Fetches one range. `prefix` must be 5 hex characters.
pub fn range(prefix: &str) -> Result<String, String> {
    if prefix.len() != 5 || !prefix.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Bad hash prefix.".into());
    }
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("MyLife desktop app")
        .build()
        .map_err(|_| "Could not start the web client.".to_string())?
        .get(format!("{RANGE}{prefix}"))
        .header("Add-Padding", "true")
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .map_err(|_| "Could not reach the leak check service. Check your internet.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_lookup() {
        // SHA-1("password") is well known.
        assert_eq!(sha1_hex("password").as_str(), "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8");
        let body = "1E4C9B93F3F0682250B6CF8331B7EE68FD8:9545824\r\nAAAA:0\n";
        assert_eq!(count_in(body, "1E4C9B93F3F0682250B6CF8331B7EE68FD8"), 9545824);
        assert_eq!(count_in(body, "BBBB"), 0);
    }
}

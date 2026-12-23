//! Password health: weak, reused, leaked, and old. Runs in memory only.
//! Results saved on each account are true/false flags, never the password.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::Secret;
use crate::integrations::hibp;

/// A handful of the most common passwords. Anything here is weak.
const COMMON: &[&str] = &[
    "password", "123456", "12345678", "123456789", "qwerty", "abc123", "111111", "letmein", "iloveyou", "admin", "welcome", "monkey",
    "dragon", "football", "baseball", "sunshine", "princess", "master", "shadow", "superman", "trustno1", "passw0rd", "password1",
    "qwerty123", "1q2w3e4r", "starwars", "whatever", "hello123",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Flags {
    #[serde(default)]
    pub weak: bool,
    #[serde(default)]
    pub reused: bool,
    /// Seen in a known breach (from the leak check). None until checked.
    #[serde(default)]
    pub leaked: Option<bool>,
    #[serde(default)]
    pub checked_on: Option<String>,
}

/// Weak: short, a common password, or only one kind of character.
pub fn is_weak(p: &str) -> bool {
    let n = p.chars().count();
    if n < 10 {
        return true;
    }
    let lower = p.to_lowercase();
    if COMMON.iter().any(|c| lower == *c || lower.trim_end_matches(|c: char| c.is_ascii_digit() || c == '!') == *c) {
        return true;
    }
    let kinds = [p.chars().any(|c| c.is_ascii_lowercase()), p.chars().any(|c| c.is_ascii_uppercase()), p.chars().any(|c| c.is_ascii_digit()), p.chars().any(|c| !c.is_ascii_alphanumeric())]
        .iter()
        .filter(|k| **k)
        .count();
    kinds < 2 && n < 16
}

/// Weak and reused flags for every account, by account id.
pub fn local_check(secrets: &[(String, Secret)]) -> HashMap<String, Flags> {
    let mut by_hash: HashMap<String, usize> = HashMap::new();
    for (_, s) in secrets.iter().filter(|(_, s)| !s.password.is_empty()) {
        *by_hash.entry(hibp::sha1_hex(&s.password).to_string()).or_default() += 1;
    }
    secrets
        .iter()
        .filter(|(_, s)| !s.password.is_empty())
        .map(|(id, s)| {
            let h = hibp::sha1_hex(&s.password);
            (id.clone(), Flags { weak: is_weak(&s.password), reused: by_hash.get(h.as_str()).copied().unwrap_or(0) > 1, leaked: None, checked_on: None })
        })
        .collect()
}

/// The 5-character prefixes and full hashes to check, by account id. The
/// caller sends only the prefixes over the network.
pub fn leak_queries(secrets: &[(String, Secret)]) -> Vec<(String, zeroize::Zeroizing<String>)> {
    secrets.iter().filter(|(_, s)| !s.password.is_empty()).map(|(id, s)| (id.clone(), hibp::sha1_hex(&s.password))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(p: &str) -> Secret {
        Secret { username: String::new(), password: p.into(), notes: String::new() }
    }

    #[test]
    fn weak_rules() {
        assert!(is_weak("short1!"));
        assert!(is_weak("password123"));
        assert!(is_weak("alllowercaseletters".get(..12).unwrap()));
        assert!(!is_weak("alllowercaseletters"));
        assert!(!is_weak("Tr0ub4dor&3xyz"));
    }

    #[test]
    fn reuse() {
        let f = local_check(&[("a".into(), s("Same-Pass-123")), ("b".into(), s("Same-Pass-123")), ("c".into(), s("Other-Pass-456"))]);
        assert!(f["a"].reused && f["b"].reused);
        assert!(!f["c"].reused);
    }
}

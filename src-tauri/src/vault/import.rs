//! Reads password CSV exports from Google Password Manager and Firefox.
//!
//! Google: name,url,username,password,note
//! Firefox: url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged
//!
//! The file holds every password in plain text, so rows live in memory
//! only, and errors never quote the file.

use zeroize::Zeroizing;

use crate::modules::money::csv;

pub struct Row {
    pub name: String,
    pub url: String,
    pub username: String,
    pub password: Zeroizing<String>,
    pub notes: String,
    /// Firefox: last used and changed, as YYYY-MM-DD.
    pub last_used_on: Option<String>,
    pub changed_on: Option<String>,
}

/// "https://accounts.google.com/signin" -> "accounts.google.com".
pub fn host(url: &str) -> String {
    let s = url.trim();
    let s = s.split_once("://").map(|(_, r)| r).unwrap_or(s);
    let s = s.split(['/', '?', '#']).next().unwrap_or("");
    let s = s.rsplit_once('@').map(|(_, h)| h).unwrap_or(s);
    s.split(':').next().unwrap_or("").trim_start_matches("www.").to_lowercase()
}

/// A friendly name from a host: "accounts.google.com" -> "Google".
pub fn name_from_host(h: &str) -> String {
    let parts: Vec<&str> = h.split('.').filter(|p| !p.is_empty()).collect();
    let base = if parts.len() >= 2 { parts[parts.len() - 2] } else { parts.first().copied().unwrap_or("Account") };
    let mut c = base.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "Account".into(),
    }
}

/// Firefox times are Unix milliseconds.
fn ms_to_date(s: &str) -> Option<String> {
    let ms: i64 = s.trim().parse().ok()?;
    let t = chrono::DateTime::from_timestamp_millis(ms)?;
    Some(crate::db::ids::local_today(t).format("%Y-%m-%d").to_string())
}

pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    let rows = Zeroizing::new(csv::parse(text));
    let Some(head) = rows.first() else { return Err("That file is empty.".into()) };
    let head: Vec<String> = head.iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |n: &str| head.iter().position(|h| h == n);
    let (Some(url), Some(user), Some(pass)) = (col("url"), col("username"), col("password")) else {
        return Err("That doesn't look like a Google or Firefox password export.".into());
    };
    let name = col("name");
    let note = col("note").or(col("notes"));
    let used = col("timelastused");
    let changed = col("timepasswordchanged");
    let get = |r: &Vec<String>, i: Option<usize>| i.and_then(|i| r.get(i)).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut out = Vec::new();
    for r in rows.iter().skip(1) {
        let password = Zeroizing::new(get(r, Some(pass)));
        let url_v = get(r, Some(url));
        if password.is_empty() && url_v.is_empty() {
            continue;
        }
        let h = host(&url_v);
        let nm = get(r, name);
        out.push(Row {
            name: if nm.is_empty() { name_from_host(&h) } else { nm },
            url: url_v,
            username: get(r, Some(user)),
            password,
            notes: get(r, note),
            last_used_on: used.and_then(|i| r.get(i)).and_then(|s| ms_to_date(s)),
            changed_on: changed.and_then(|i| r.get(i)).and_then(|s| ms_to_date(s)),
        });
    }
    Ok(out)
}

/// Overwrites the file with zeros, then deletes it. Only after you confirm.
/// On SSDs the old blocks may linger, so the app also reminds you to empty
/// the Recycle Bin and check Downloads.
pub fn wipe_file(path: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    let len = std::fs::metadata(path).map_err(|_| "Could not find the file to delete.".to_string())?.len();
    {
        let mut f = std::fs::OpenOptions::new().write(true).open(path).map_err(|_| "Could not open the file to delete it.".to_string())?;
        let zeros = vec![0u8; 64 * 1024];
        let mut left = len;
        while left > 0 {
            let n = left.min(zeros.len() as u64) as usize;
            f.write_all(&zeros[..n]).map_err(|_| "Could not overwrite the file.".to_string())?;
            left -= n as u64;
        }
        f.sync_all().ok();
    }
    std::fs::remove_file(path).map_err(|_| "Could not delete the file.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_and_firefox() {
        let g = parse("name,url,username,password,note\nGitHub,https://github.com/login,me,Secret-1,\n,https://www.netflix.com/,me@x.com,pw2,hi\n").unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "GitHub");
        assert_eq!(g[1].name, "Netflix");
        assert_eq!(g[1].notes, "hi");
        let f = parse("\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\"https://accounts.google.com\",\"me\",\"x\",,\"\",\"{a}\",\"1600000000000\",\"1700000000000\",\"1650000000000\"\n").unwrap();
        assert_eq!(f[0].name, "Google");
        assert_eq!(f[0].last_used_on.as_deref(), Some("2023-11-14"));
        assert!(parse("a,b\n1,2").is_err());
    }

    #[test]
    fn hosts() {
        assert_eq!(host("https://user@www.Example.com:8443/path?q"), "example.com");
        assert_eq!(host("android://abc@com.app"), "com.app");
    }

    #[test]
    fn wipe() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("pw.csv");
        std::fs::write(&p, "secret stuff").unwrap();
        wipe_file(&p).unwrap();
        assert!(!p.exists());
    }
}

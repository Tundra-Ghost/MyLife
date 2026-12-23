//! Phone push with ntfy (spec default for phone alerts).
//!
//! Install the ntfy app on your phone and subscribe to the topic MyLife
//! shows. The topic works like a password, so it lives in Windows
//! Credential Manager. Reminders from private sections (Health, Accounts)
//! go out as "Health reminder" with no details.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::{http, secrets, util};
use crate::db::{settings, DbError};
use crate::scheduler::reminders::Notice;

pub const DEFAULT_SERVER: &str = "https://ntfy.sh";
const K_ON: &str = "push.on";
const K_SERVER: &str = "push.server";
const K_ERR: &str = "push.error";
const S_TOPIC: &str = "ntfy.topic";

#[derive(Debug, Serialize)]
pub struct PushSettings {
    pub on: bool,
    pub server: String,
    /// Shown so you can subscribe on the phone.
    pub topic: Option<String>,
    pub error: Option<String>,
}

pub fn get_settings(conn: &Connection) -> Result<PushSettings, DbError> {
    Ok(PushSettings {
        on: settings::get(conn, K_ON)?.as_deref() == Some("1"),
        server: settings::get(conn, K_SERVER)?.filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_SERVER.into()),
        topic: secrets::get(S_TOPIC).ok().flatten(),
        error: settings::get(conn, K_ERR)?.filter(|s| !s.is_empty()),
    })
}

/// Turns push on or off. Turning it on the first time makes a random topic.
pub fn save_settings(conn: &Connection, on: bool, server: &str) -> Result<(), String> {
    let server = server.trim().trim_end_matches('/');
    if !server.starts_with("https://") {
        return Err("The server must start with https://".into());
    }
    if on && secrets::get(S_TOPIC)?.is_none() {
        new_topic()?;
    }
    settings::set(conn, K_ON, if on { "1" } else { "0" }).map_err(|e| e.to_string())?;
    settings::set(conn, K_SERVER, server).map_err(|e| e.to_string())
}

/// Makes a new random topic. The old one stops getting messages.
pub fn new_topic() -> Result<String, String> {
    let t = format!("mylife-{}", util::hex(&util::random_bytes(12)));
    secrets::set(S_TOPIC, &t)?;
    Ok(t)
}

/// One message ready to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Push {
    pub title: String,
    pub body: String,
    pub urgent: bool,
}

/// Builds pushes for delivered reminders. Runs while the database is open.
/// Private sections get a generic line.
pub fn prepare(conn: &Connection, notices: &[Notice]) -> Result<Vec<Push>, DbError> {
    if settings::get(conn, K_ON)?.as_deref() != Some("1") {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    for n in notices {
        let module: Option<String> = conn
            .query_row("SELECT i.module FROM reminders r JOIN items i ON i.id = r.item_id WHERE r.id = ?1", params![n.reminder_id], |r| r.get(0))
            .optional()?;
        let private = module.as_deref().and_then(crate::modules::life::module_def).is_some_and(|m| m.private);
        let body = if private { format!("{} reminder. Open MyLife.", crate::modules::life::module_def(module.as_deref().unwrap_or_default()).map(|m| m.name.as_str()).unwrap_or("Private")) } else { n.title.clone() };
        out.push(Push { title: if n.level >= 3 { "MyLife: still waiting on this".into() } else { "MyLife".into() }, body, urgent: n.level >= 3 });
    }
    Ok(out)
}

/// Sends pushes. Runs without the database lock. Returns an error line.
pub fn send(server: &str, pushes: &[Push]) -> Result<(), String> {
    if pushes.is_empty() {
        return Ok(());
    }
    let topic = secrets::get(S_TOPIC)?.ok_or("No push topic yet.")?;
    let c = http::client();
    for p in pushes {
        c.post(format!("{server}/{topic}"))
            .header("Title", &p.title)
            .header("Priority", if p.urgent { "high" } else { "default" })
            .body(p.body.clone())
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| http::short_error("ntfy", &e))?;
    }
    Ok(())
}

/// Saves the last send result for Settings.
pub fn record(conn: &Connection, result: &Result<(), String>) -> Result<(), DbError> {
    settings::set(conn, K_ERR, result.as_ref().err().map(|s| s.as_str()).unwrap_or(""))
}

pub fn server(conn: &Connection) -> Result<String, DbError> {
    Ok(get_settings(conn)?.server)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::life::items::{save, ItemInput};
    use crate::scheduler::reminders::{self, NewReminder};
    use chrono::Utc;

    #[test]
    fn private_sections_hide_details() {
        let c = crate::modules::life::test_util::conn();
        let now = Utc::now();
        let med = save(&c, None, &ItemInput { module: "health".into(), kind: "med".into(), title: "Lisinopril".into(), data: Default::default() }, now).unwrap();
        let r1 = reminders::create(&c, &NewReminder { rule_id: None, item_id: Some(&med.id), title: "Take Lisinopril", fire_at: now, max_ladder: 2, urgent: false }).unwrap();
        let r2 = reminders::create(&c, &NewReminder { rule_id: None, item_id: None, title: "Change furnace filter", fire_at: now, max_ladder: 2, urgent: false }).unwrap();
        let n = vec![Notice { reminder_id: r1.id, title: "Take Lisinopril".into(), level: 1 }, Notice { reminder_id: r2.id, title: "Change furnace filter".into(), level: 3 }];
        assert!(prepare(&c, &n).unwrap().is_empty(), "off by default");
        settings::set(&c, K_ON, "1").unwrap();
        let p = prepare(&c, &n).unwrap();
        assert_eq!(p[0].body, "Health reminder. Open MyLife.");
        assert_eq!(p[1].body, "Change furnace filter");
        assert!(p[1].urgent);
    }
}

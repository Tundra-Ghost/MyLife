//! Optional local AI through Ollama (runs on your PC, nothing leaves it).
//!
//! Off by default. Used for three things only: breaking a task into small
//! steps, a short weekly review note, and turning a plain-English sentence
//! into a rule you check before saving. It never gets health, money,
//! vault, or account data: callers pass only task titles or your sentence.

use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

use crate::db::{settings, DbError};

pub const DEFAULT_URL: &str = "http://localhost:11434";
/// Fits the spec's "about 8 GB of free RAM".
pub const DEFAULT_MODEL: &str = "llama3.1:8b";
const K_ON: &str = "ai.on";
const K_URL: &str = "ai.url";
const K_MODEL: &str = "ai.model";

#[derive(Debug, Serialize, Clone)]
pub struct AiSettings {
    pub on: bool,
    pub url: String,
    pub model: String,
}

pub fn get_settings(conn: &Connection) -> Result<AiSettings, DbError> {
    Ok(AiSettings {
        on: settings::get(conn, K_ON)?.as_deref() == Some("1"),
        url: settings::get(conn, K_URL)?.filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_URL.into()),
        model: settings::get(conn, K_MODEL)?.filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_MODEL.into()),
    })
}

/// Only local addresses are allowed, so nothing can be sent off the PC.
pub fn is_local(url: &str) -> bool {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")).unwrap_or("");
    let host = rest.split(['/', ':']).next().unwrap_or("");
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

pub fn save_settings(conn: &Connection, on: bool, url: &str, model: &str) -> Result<(), DbError> {
    let url = url.trim().trim_end_matches('/');
    if !is_local(url) {
        return Err(DbError::Invalid("The AI must run on this PC (localhost).".into()));
    }
    settings::set(conn, K_ON, if on { "1" } else { "0" })?;
    settings::set(conn, K_URL, url)?;
    settings::set(conn, K_MODEL, model.trim())
}

/// Asks the model for JSON. Long timeout: local models can be slow.
fn ask_json(s: &AiSettings, prompt: &str) -> Result<Value, String> {
    if !s.on {
        return Err("Turn on the local AI in Settings first.".into());
    }
    if !is_local(&s.url) {
        return Err("The AI must run on this PC.".into());
    }
    let c = reqwest::blocking::Client::builder().timeout(Duration::from_secs(120)).build().map_err(|_| "AI client failed.".to_string())?;
    let r = c
        .post(format!("{}/api/generate", s.url))
        .json(&json!({ "model": s.model, "prompt": prompt, "stream": false, "format": "json", "options": { "temperature": 0.3 } }))
        .send()
        .map_err(|e| if e.is_connect() { "Ollama isn't running. Start it, then try again.".to_string() } else { "The local AI didn't answer.".to_string() })?;
    if r.status().as_u16() == 404 {
        return Err(format!("Model {} isn't installed. Run: ollama pull {}", s.model, s.model));
    }
    let body: Value = r.json().map_err(|_| "The local AI sent something odd.".to_string())?;
    let text = body["response"].as_str().ok_or("The local AI sent something odd.")?;
    serde_json::from_str(text).map_err(|_| "The AI's answer wasn't usable. Try again.".to_string())
}

/// Cleans up a list of steps: trims, drops blanks and numbering, max 8.
pub fn clean_steps(v: &Value) -> Vec<String> {
    v["steps"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|x| x.trim().trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')' || c == '-').trim().to_string())
                .filter(|x| !x.is_empty() && x.len() <= 120)
                .take(8)
                .collect()
        })
        .unwrap_or_default()
}

/// "Break it down": small steps, the first under 5 minutes.
pub fn breakdown(s: &AiSettings, title: &str) -> Result<Vec<String>, String> {
    let prompt = format!(
        "Break this task into 3 to 7 small, concrete steps for someone with ADHD. \
         The first step must take under 5 minutes and be easy to start. \
         Each step is a short action starting with a verb, under 10 words. \
         Answer only JSON like {{\"steps\": [\"...\"]}}.\n\nTask: {title}"
    );
    let steps = clean_steps(&ask_json(s, &prompt)?);
    if steps.is_empty() {
        return Err("The AI didn't suggest any steps. Try again.".into());
    }
    Ok(steps)
}

/// A short, kind note for the weekly review. Gets task titles only.
pub fn weekly_note(s: &AiSettings, done: &[String], slipped: &[String]) -> Result<String, String> {
    let prompt = format!(
        "Write a short weekly review note for someone with ADHD. Be warm and plain. \
         2 or 3 short sentences: name one win, then suggest one small focus for next week. \
         No lists, no emojis. Answer only JSON like {{\"note\": \"...\"}}.\n\nDone this week: {}\nSlipped: {}",
        if done.is_empty() { "nothing logged".into() } else { done.join("; ") },
        if slipped.is_empty() { "nothing".into() } else { slipped.join("; ") }
    );
    let v = ask_json(s, &prompt)?;
    v["note"].as_str().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).ok_or_else(|| "The AI didn't write a note. Try again.".into())
}

/// Turns a sentence into a rule. The result is checked by the rule parser
/// and shown to you before anything is saved.
pub fn rule_from_text(s: &AiSettings, text: &str) -> Result<crate::rules::Rule, String> {
    let prompt = format!(
        "Turn this request into a MyLife rule as JSON. Use only these shapes.\n\
         Trigger, one of:\n\
         {{\"type\":\"time\",\"rrule\":\"FREQ=WEEKLY;BYDAY=MO;BYHOUR=9;BYMINUTE=0\"}} (iCal RRULE, local time)\n\
         {{\"type\":\"weather\",\"condition\":\"freeze\"|\"snow_in\"|\"heat\",\"threshold\":number}} (freeze and heat in F, snow in inches)\n\
         {{\"type\":\"pattern\",\"item_type\":\"workout\"|\"chore\"|\"task\"|\"habit\",\"absent_days\":number}} (nothing happened for N days)\n\
         Actions, a list of: {{\"type\":\"notify\",\"text\":\"...\"}} or {{\"type\":\"create_task\",\"title\":\"...\",\"est_minutes\":number}}\n\
         Answer only JSON like {{\"name\":\"short name\",\"trigger\":{{...}},\"actions\":[...],\"max_ladder\":2}}.\n\nRequest: {text}"
    );
    let v = ask_json(s, &prompt)?;
    let rule = crate::rules::parse(&v.to_string()).map_err(|_| "The AI's rule didn't make sense. Try saying it another way.".to_string())?;
    if let crate::rules::Trigger::Time { rrule: Some(r), .. } = &rule.trigger {
        let now = chrono::Utc::now();
        crate::scheduler::next_after(r, now, now).map_err(|_| "The AI's repeat pattern didn't make sense. Try again.".to_string())?;
    }
    match rule.trigger {
        crate::rules::Trigger::Time { .. } | crate::rules::Trigger::Weather { .. } | crate::rules::Trigger::Pattern { .. } => Ok(rule),
        _ => Err("That kind of rule isn't supported yet. Try a time, weather, or \"if I haven't\" rule.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_only() {
        assert!(is_local("http://localhost:11434"));
        assert!(is_local("http://127.0.0.1:11434/"));
        assert!(!is_local("https://api.example.com"));
        assert!(!is_local("http://localhost.evil.com"));
    }

    #[test]
    fn steps_are_cleaned() {
        let v = json!({"steps": ["1. Grab a trash bag", "", "  - Clear one shelf ", 5]});
        assert_eq!(clean_steps(&v), vec!["Grab a trash bag", "Clear one shelf"]);
    }
}

//! Weather and phone push settings (Phase 4).

use chrono::Utc;
use serde::Serialize;
use tauri::State;

use crate::integrations::{ntfy, ollama, weather, with_conn};
use crate::modules::{tasks, weekly};
use crate::{with_db, AppState, CmdResult};

#[derive(Serialize)]
pub struct Forecast {
    pub settings: weather::WeatherSettings,
    pub periods: Vec<weather::Period>,
    pub line: Option<String>,
}

#[tauri::command]
pub fn weather_get(state: State<AppState>) -> CmdResult<Forecast> {
    with_db(&state, |c| Ok(Forecast { settings: weather::get_settings(c)?, periods: weather::cached(c)?, line: weather::today_line(c)? }))
}

#[tauri::command]
pub fn weather_save(state: State<AppState>, on: bool, lat: f64, lon: f64) -> CmdResult<()> {
    with_db(&state, |c| weather::save_settings(c, on, lat, lon))
}

/// Fetches now, skipping the 3-hour wait.
#[tauri::command]
pub async fn weather_refresh(app: tauri::AppHandle) -> CmdResult<usize> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || weather::sync(&app.state::<AppState>(), true)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn push_get(state: State<AppState>) -> CmdResult<ntfy::PushSettings> {
    with_db(&state, ntfy::get_settings)
}

#[tauri::command]
pub fn push_save(state: State<AppState>, on: bool, server: String) -> CmdResult<()> {
    with_conn(&state, |c| Ok(ntfy::save_settings(c, on, &server)))?
}

#[tauri::command]
pub fn push_new_topic() -> CmdResult<String> {
    ntfy::new_topic()
}

/// Sends one test message to the phone.
#[tauri::command]
pub async fn push_test(app: tauri::AppHandle) -> CmdResult<()> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let server = with_conn(&state, ntfy::server)?;
        let r = ntfy::send(&server, &[ntfy::Push { title: "MyLife".into(), body: format!("Test push at {}", Utc::now().format("%H:%M UTC")), urgent: false }]);
        let _ = with_conn(&state, |c| ntfy::record(c, &r));
        r
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn ai_get(state: State<AppState>) -> CmdResult<ollama::AiSettings> {
    with_db(&state, ollama::get_settings)
}

#[tauri::command]
pub fn ai_save(state: State<AppState>, on: bool, url: String, model: String) -> CmdResult<()> {
    with_db(&state, |c| ollama::save_settings(c, on, &url, &model))
}

/// Suggests steps for one task. Only the task's title goes to the AI.
/// Nothing is saved until you accept the steps.
#[tauri::command]
pub async fn ai_breakdown(app: tauri::AppHandle, task_id: String) -> CmdResult<Vec<String>> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let (s, title) = with_conn(&state, |c| Ok((ollama::get_settings(c)?, tasks::get(c, &task_id)?.title)))?;
        ollama::breakdown(&s, &title)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Turns a sentence into a rule for you to check. Not saved here.
#[tauri::command]
pub async fn ai_rule(app: tauri::AppHandle, text: String) -> CmdResult<crate::rules::Rule> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let s = with_conn(&app.state::<AppState>(), ollama::get_settings)?;
        ollama::rule_from_text(&s, &text)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn weekly_get(state: State<AppState>) -> CmdResult<weekly::Weekly> {
    with_db(&state, |c| weekly::build(c, Utc::now()))
}

#[tauri::command]
pub fn weekly_done(state: State<AppState>) -> CmdResult<()> {
    with_db(&state, |c| weekly::mark_done(c, Utc::now()))
}

#[tauri::command]
pub fn weekly_due(state: State<AppState>) -> CmdResult<bool> {
    with_db(&state, |c| weekly::due(c, Utc::now()))
}

/// A short AI note from this week's task titles. Nothing else is sent.
#[tauri::command]
pub async fn ai_weekly_note(app: tauri::AppHandle) -> CmdResult<String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let (s, w) = with_conn(&app.state::<AppState>(), |c| Ok((ollama::get_settings(c)?, weekly::build(c, Utc::now())?)))?;
        let slipped: Vec<String> = w.slipped.iter().take(7).map(|t| t.title.clone()).collect();
        ollama::weekly_note(&s, &w.wins.task_titles, &slipped)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Shows a desktop notification now (focus timer and hyperfocus guard).
#[tauri::command]
pub fn notify_now(app: tauri::AppHandle, text: String) -> CmdResult<()> {
    use tauri_plugin_notification::NotificationExt;
    app.notification().builder().title("MyLife").body(text.chars().take(200).collect::<String>()).show().map_err(|_| "Could not show a notification.".to_string())
}

/// Doom pile: keep an old task (resets its 30-day clock).
#[tauri::command]
pub fn weekly_keep(state: State<AppState>, task_id: String) -> CmdResult<()> {
    with_db(&state, |c| weekly::keep(c, &task_id, Utc::now()))
}

#[tauri::command]
pub fn holidays_get(state: State<AppState>) -> CmdResult<bool> {
    with_db(&state, crate::integrations::holidays::is_on)
}

/// Turns US holidays on or off. On fetches them right away.
#[tauri::command]
pub async fn holidays_set(app: tauri::AppHandle, on: bool) -> CmdResult<usize> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        crate::integrations::with_conn(&state, |c| crate::integrations::holidays::set_on(c, on))?;
        if on {
            crate::integrations::holidays::sync(&state)
        } else {
            Ok(0)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

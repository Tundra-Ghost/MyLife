//! Email commands (Gmail). Network calls run on a worker, never under the DB lock.

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::integrations::{gmail, with_conn};
use crate::modules::{email, tasks};
use crate::{with_db, AppState, CmdResult};

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct EmailStatus {
    pub connected: bool,
    pub error: Option<String>,
}

#[tauri::command]
pub fn email_status(state: State<AppState>) -> CmdResult<EmailStatus> {
    Ok(EmailStatus { connected: gmail::connected(), error: with_db(&state, gmail::last_error)? })
}

#[tauri::command]
pub async fn email_inbox() -> CmdResult<Vec<email::Mail>> {
    blocking(|| gmail::inbox(25)).await
}

/// Three-pile triage. "act" makes a task with a link to the email, "wait"
/// watches for a reply, and both then archive it like "archive" does.
#[tauri::command]
pub async fn email_triage(app: AppHandle, id: String, thread_id: String, subject: String, pile: String) -> CmdResult<()> {
    blocking(move || {
        let state = app.state::<AppState>();
        match pile.as_str() {
            "later" => return gmail::read_later(&id),
            "archive" => {}
            "act" => with_conn(&state, |c| {
                tasks::create(
                    c,
                    &tasks::NewTask {
                        title: format!("Email: {}", subject.chars().take(80).collect::<String>()),
                        data: tasks::TaskData { notes: Some(email::gmail_link(&id)), ..Default::default() },
                        ..Default::default()
                    },
                )
                .map(|_| ())
            })?,
            "wait" => {
                let n = gmail::thread_count(&thread_id)?;
                with_conn(&state, |c| email::wait_on(c, &thread_id, &subject, n, Utc::now()))?;
            }
            _ => return Err("Unknown pile.".into()),
        }
        gmail::archive(&id)
    })
    .await
}

#[tauri::command]
pub async fn email_senders() -> CmdResult<Vec<gmail::Sender>> {
    blocking(gmail::senders).await
}

#[tauri::command]
pub async fn email_unsubscribe(address: String) -> CmdResult<String> {
    blocking(move || gmail::unsubscribe(&address)).await
}

#[tauri::command]
pub async fn email_archive_from(address: String) -> CmdResult<usize> {
    blocking(move || gmail::archive_all_from(&address)).await
}

#[tauri::command]
pub fn email_finds(state: State<AppState>) -> CmdResult<Vec<email::Find>> {
    with_db(&state, email::finds)
}

#[tauri::command]
pub fn email_find_add(state: State<AppState>, msg_id: String) -> CmdResult<String> {
    with_db(&state, |c| email::add_find(c, &msg_id, Utc::now()))
}

#[tauri::command]
pub fn email_find_dismiss(state: State<AppState>, msg_id: String) -> CmdResult<()> {
    with_db(&state, |c| email::set_find_status(c, &msg_id, "dismissed"))
}

#[tauri::command]
pub fn email_waiting(state: State<AppState>) -> CmdResult<Vec<email::Waiting>> {
    with_db(&state, email::waiting)
}

#[tauri::command]
pub fn email_stop_waiting(state: State<AppState>, thread_id: String) -> CmdResult<()> {
    with_db(&state, |c| email::stop_waiting(c, &thread_id, Utc::now()))
}

/// Runs smart pickup now instead of waiting for the next 30-minute pass.
#[tauri::command]
pub async fn email_check_now(app: AppHandle) -> CmdResult<usize> {
    blocking(move || {
        let state = app.state::<AppState>();
        with_conn(&state, gmail::reset_pickup)?;
        gmail::sync(&state)
    })
    .await
}

#[tauri::command]
pub fn open_link(url: String) -> CmdResult<()> {
    if !url.starts_with("https://mail.google.com/") {
        return Err("Only Gmail links open from here.".into());
    }
    crate::integrations::util::open_in_browser(&url)
}

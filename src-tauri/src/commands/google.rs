//! Google sign-in and Calendar sync commands.

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::db::settings;
use crate::integrations::{gcal, google};
use crate::{with_db, AppState, CmdResult};

#[derive(Serialize)]
pub struct GoogleInfo {
    #[serde(flatten)]
    status: google::GoogleStatus,
    last_sync_at: Option<String>,
    last_error: Option<String>,
}

#[tauri::command]
pub fn google_info(state: State<AppState>) -> CmdResult<GoogleInfo> {
    let (last_sync_at, last_error) = with_db(&state, |c| {
        Ok((settings::get(c, gcal::KEY_LAST_SYNC)?, settings::get(c, gcal::KEY_LAST_ERROR)?.filter(|e| !e.is_empty())))
    })?;
    Ok(GoogleInfo { status: google::status(), last_sync_at, last_error })
}

#[tauri::command]
pub fn google_save_client(client_id: String, client_secret: String) -> CmdResult<()> {
    google::save_client(&client_id, &client_secret)
}

/// Opens Google sign-in in the browser. `gmail` adds email access too.
#[tauri::command]
pub fn google_connect(gmail: bool) -> CmdResult<()> {
    let mut scopes = vec![google::SCOPE_CALENDAR];
    if gmail {
        scopes.push(google::SCOPE_GMAIL);
    }
    google::begin_connect(&scopes)
}

#[tauri::command]
pub fn google_disconnect(state: State<AppState>) -> CmdResult<()> {
    google::disconnect()?;
    // Forget the sync token so a later reconnect starts clean.
    with_db(&state, |c| settings::set(c, "gcal.sync_token", ""))
}

/// Runs a calendar sync now. Slow network work runs off the UI thread.
#[tauri::command]
pub async fn gcal_sync_now(app: AppHandle) -> CmdResult<gcal::SyncReport> {
    let report = tauri::async_runtime::spawn_blocking(move || {
        let state = tauri::Manager::state::<AppState>(&app);
        let r = gcal::sync(&state);
        let _ = app.emit(crate::agent::CHANGED_EVENT, ());
        r
    })
    .await
    .map_err(|e| e.to_string())?;
    report
}

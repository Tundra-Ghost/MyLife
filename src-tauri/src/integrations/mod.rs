//! Outside services: plaid, google, nws, ntfy, hibp, nhtsa, wger.
//!
//! Spec hard rules that apply to every file in here:
//! - Tokens and API keys live only in Windows Credential Manager (`secrets`).
//!   Never in the database, logs, or files.
//! - Logs never contain passwords, tokens, account numbers, or transaction details.
//! - Network calls never run while the database lock is held, so a slow
//!   service can't freeze the app.

pub mod gcal;
pub mod gmail;
pub mod google;
pub mod http;
pub mod hibp;
pub mod holidays;
pub mod nhtsa;
pub mod ntfy;
pub mod ocr;
pub mod ollama;
pub mod plaid;
pub mod secrets;
pub mod util;
pub mod weather;

use rusqlite::Connection;

use crate::db::DbError;
use crate::AppState;

/// Runs `f` with the open database. Fails with "Locked." if the app is locked.
/// Holds the lock only for `f`, never across a network call.
pub fn with_conn<T>(state: &AppState, f: impl FnOnce(&Connection) -> Result<T, DbError>) -> Result<T, String> {
    let guard = state.conn.lock().map_err(|_| "App state is broken. Restart MyLife.".to_string())?;
    match guard.as_ref() {
        Some(c) => f(c).map_err(|e| e.to_string()),
        None => Err("Locked.".into()),
    }
}

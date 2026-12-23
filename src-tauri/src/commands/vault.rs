//! Vault and account commands. Secrets cross to the UI only when you ask
//! to show one, and copies clear from the clipboard after 30 seconds.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use zeroize::Zeroizing;

use crate::integrations::hibp;
use crate::vault::{self, crypto, health, import, inventory, Secret, Session, VaultError};
use crate::{with_db, AppState, CmdResult};

/// Spec: copied passwords are wiped from the clipboard after 30 seconds.
pub const CLIPBOARD_CLEAR: Duration = Duration::from_secs(30);
/// Spec: re-check before revealing if the vault has been open a while.
/// Without Windows Hello yet, that check is the master password. (DECISIONS.md #73)
pub const REVEAL_FRESH: Duration = Duration::from_secs(120);

fn e(err: VaultError) -> String {
    err.to_string()
}

fn path(state: &State<AppState>) -> std::path::PathBuf {
    state.paths.db_file.with_file_name("vault.db")
}

/// Runs `f` with the open vault and the app database. Touches the idle timer.
fn with_vault<T>(state: &State<AppState>, f: impl FnOnce(&rusqlite::Connection, &mut Session) -> Result<T, VaultError>) -> CmdResult<T> {
    let mut v = state.vault.lock().map_err(|_| "App state is broken. Restart MyLife.".to_string())?;
    let s = v.as_mut().ok_or_else(|| e(VaultError::Locked))?;
    if s.idle_too_long() {
        *v = None;
        return Err(e(VaultError::Locked));
    }
    s.touch();
    let c = state.conn.lock().map_err(|_| "App state is broken. Restart MyLife.".to_string())?;
    let c = c.as_ref().ok_or("Locked.")?;
    f(c, s).map_err(e)
}

#[derive(Serialize)]
pub struct VaultStatus {
    pub exists: bool,
    pub unlocked: bool,
    /// Seconds until auto-lock.
    pub locks_in: Option<u64>,
}

#[tauri::command]
pub fn vault_status(state: State<AppState>) -> CmdResult<VaultStatus> {
    let mut v = state.vault.lock().map_err(|_| "App state is broken.".to_string())?;
    if v.as_ref().is_some_and(|s| s.idle_too_long()) {
        *v = None;
    }
    Ok(VaultStatus {
        exists: vault::exists(&path(&state)),
        unlocked: v.is_some(),
        locks_in: v.as_ref().map(|s| vault::IDLE_LOCK.saturating_sub(s.last_used.elapsed()).as_secs()),
    })
}

/// Sets up the vault. Returns the recovery key to print. It is shown once.
#[tauri::command]
pub async fn vault_create(state: State<'_, AppState>, master: String) -> CmdResult<String> {
    let master = Zeroizing::new(master);
    let p = path(&state);
    let (s, rk) = tauri::async_runtime::spawn_blocking(move || vault::create(&p, &master, crypto::DEFAULT_KDF)).await.map_err(|x| x.to_string())?.map_err(e)?;
    *state.vault.lock().map_err(|_| "App state is broken.".to_string())? = Some(s);
    Ok(rk.to_string())
}

#[tauri::command]
pub async fn vault_unlock(state: State<'_, AppState>, master: String) -> CmdResult<()> {
    let master = Zeroizing::new(master);
    let p = path(&state);
    let s = tauri::async_runtime::spawn_blocking(move || vault::unlock(&p, &master)).await.map_err(|x| x.to_string())?.map_err(e)?;
    *state.vault.lock().map_err(|_| "App state is broken.".to_string())? = Some(s);
    Ok(())
}

#[tauri::command]
pub async fn vault_recover(state: State<'_, AppState>, recovery: String, master: String) -> CmdResult<()> {
    let (recovery, master) = (Zeroizing::new(recovery), Zeroizing::new(master));
    let p = path(&state);
    let s = tauri::async_runtime::spawn_blocking(move || vault::recover(&p, &recovery, &master)).await.map_err(|x| x.to_string())?.map_err(e)?;
    *state.vault.lock().map_err(|_| "App state is broken.".to_string())? = Some(s);
    Ok(())
}

#[tauri::command]
pub fn vault_lock(state: State<AppState>) -> CmdResult<()> {
    *state.vault.lock().map_err(|_| "App state is broken.".to_string())? = None;
    Ok(())
}

#[tauri::command]
pub fn vault_change_master(state: State<AppState>, old: String, new: String) -> CmdResult<()> {
    let (old, new) = (Zeroizing::new(old), Zeroizing::new(new));
    with_vault(&state, |_, s| {
        s.verify_master(&old)?;
        s.set_master(&new)
    })
}

#[derive(Serialize)]
pub struct Login {
    pub username: String,
    pub password: String,
    pub notes: String,
}

/// Shows one login. After 2 minutes open, it asks for the master password again.
#[tauri::command]
pub fn vault_reveal(state: State<AppState>, account_id: String, master: Option<String>) -> CmdResult<Option<Login>> {
    let master = master.map(Zeroizing::new);
    with_vault(&state, |_, s| {
        if s.opened_at.elapsed() > REVEAL_FRESH {
            match &master {
                Some(m) => {
                    s.verify_master(m)?;
                    s.opened_at = Instant::now();
                }
                None => return Err(VaultError::Invalid("CONFIRM".into())),
            }
        }
        Ok(s.get(&account_id)?.map(|x| Login { username: x.username.clone(), password: x.password.clone(), notes: x.notes.clone() }))
    })
}

/// Copies the username or password, then clears the clipboard after 30
/// seconds if it still holds the same text.
#[tauri::command]
pub fn vault_copy(app: AppHandle, state: State<AppState>, account_id: String, field: String, master: Option<String>) -> CmdResult<()> {
    let master = master.map(Zeroizing::new);
    let text: Zeroizing<String> = with_vault(&state, |_, s| {
        if field == "password" && s.opened_at.elapsed() > REVEAL_FRESH {
            match &master {
                Some(m) => {
                    s.verify_master(m)?;
                    s.opened_at = Instant::now();
                }
                None => return Err(VaultError::Invalid("CONFIRM".into())),
            }
        }
        let x = s.get(&account_id)?.ok_or_else(|| VaultError::Invalid("No login saved for this account.".into()))?;
        Ok(Zeroizing::new(if field == "password" { x.password.clone() } else { x.username.clone() }))
    })?;
    app.clipboard().write_text(text.as_str()).map_err(|_| "Could not copy.".to_string())?;
    std::thread::spawn(move || {
        std::thread::sleep(CLIPBOARD_CLEAR);
        let cb = app.clipboard();
        if cb.read_text().map(Zeroizing::new).is_ok_and(|t| t.as_str() == text.as_str()) {
            let _ = cb.write_text("");
        }
    });
    Ok(())
}

#[derive(Deserialize)]
pub struct LoginInput {
    pub username: String,
    pub password: String,
    pub notes: String,
}

#[tauri::command]
pub fn vault_save(state: State<AppState>, account_id: String, login: LoginInput) -> CmdResult<()> {
    let s = Secret { username: login.username, password: login.password, notes: login.notes };
    with_vault(&state, |c, v| inventory::save_secret(c, v, &account_id, &s, Utc::now()))
}

/// Deletes a saved login. The UI asks first.
#[tauri::command]
pub fn vault_delete(state: State<AppState>, account_id: String) -> CmdResult<()> {
    with_vault(&state, |c, v| inventory::delete_secret(c, v, &account_id))
}

#[tauri::command]
pub fn vault_generate(options: crypto::GenOptions) -> CmdResult<String> {
    crypto::generate(options).map(|p| p.to_string())
}

#[derive(Serialize)]
pub struct ImportDone {
    pub result: inventory::ImportResult,
    pub deleted: bool,
}

/// Imports a Google or Firefox password CSV. With `delete_after`, the file
/// is overwritten and deleted once the import worked.
#[tauri::command]
pub fn vault_import(state: State<AppState>, path: String, delete_after: bool) -> CmdResult<ImportDone> {
    let p = std::path::PathBuf::from(&path);
    let meta = std::fs::metadata(&p).map_err(|_| "Could not read that file.".to_string())?;
    if meta.len() > 20 * 1024 * 1024 {
        return Err("That file is too big for a password export.".into());
    }
    let text = Zeroizing::new(std::fs::read_to_string(&p).map_err(|_| "Could not read that file.".to_string())?);
    let rows = import::parse(&text)?;
    if rows.is_empty() {
        return Err("No logins found in that file.".into());
    }
    let result = with_vault(&state, |c, v| inventory::import_rows(c, v, &rows, Utc::now()))?;
    let deleted = delete_after && import::wipe_file(&p).is_ok();
    Ok(ImportDone { result, deleted })
}

#[tauri::command]
pub fn accounts_overview(state: State<AppState>) -> CmdResult<Vec<inventory::AccountRow>> {
    with_db(&state, |c| inventory::overview(c, Utc::now()))
}

#[derive(Serialize)]
pub struct CheckDone {
    pub checked: usize,
    pub weak: usize,
    pub reused: usize,
    pub leaked: usize,
    pub tasks: usize,
    /// False if the leak check couldn't reach the service.
    pub leak_checked: bool,
}

/// Health check: weak and reused locally, leaked through the k-anonymity
/// range API (only 5 hash characters are sent), then flags and tasks.
#[tauri::command]
pub async fn vault_check(state: State<'_, AppState>) -> CmdResult<CheckDone> {
    // Step 1, with the vault open: local flags and the hashes to look up.
    let (mut flags, queries) = with_vault(&state, |_, v| {
        let all = v.all()?;
        Ok((health::local_check(&all), health::leak_queries(&all)))
    })?;
    // Step 2, nothing locked: one request per distinct prefix.
    let (found, ok) = tauri::async_runtime::spawn_blocking(move || {
        let mut by_prefix: HashMap<String, String> = HashMap::new();
        let mut found: HashMap<String, bool> = HashMap::new();
        let mut ok = true;
        for (id, hash) in &queries {
            let (prefix, suffix) = hash.split_at(5);
            if !by_prefix.contains_key(prefix) {
                match hibp::range(prefix) {
                    Ok(body) => {
                        by_prefix.insert(prefix.to_string(), body);
                    }
                    Err(_) => {
                        ok = false;
                        continue;
                    }
                }
            }
            found.insert(id.clone(), by_prefix.get(prefix).is_some_and(|b| hibp::count_in(b, suffix) > 0));
        }
        (found, ok)
    })
    .await
    .map_err(|x| x.to_string())?;
    for (id, f) in flags.iter_mut() {
        f.leaked = found.get(id).copied();
    }
    let tasks = with_db(&state, |c| inventory::apply_flags(c, &flags, Utc::now()).map_err(|x| crate::db::DbError::Invalid(x.to_string())))?;
    Ok(CheckDone {
        checked: flags.len(),
        weak: flags.values().filter(|f| f.weak).count(),
        reused: flags.values().filter(|f| f.reused).count(),
        leaked: flags.values().filter(|f| f.leaked == Some(true)).count(),
        tasks,
        leak_checked: ok,
    })
}

/// Locks the vault if it sat idle too long. Called by the agent each tick.
pub fn auto_lock(app: &AppHandle, force: bool) {
    let state = app.state::<AppState>();
    let Ok(mut v) = state.vault.lock() else { return };
    if force || v.as_ref().is_some_and(|s| s.idle_too_long()) {
        *v = None;
    }
}

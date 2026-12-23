//! MyLife backend. The UI calls the `#[tauri::command]` functions below.
//!
//! The database stays locked (no connection) until the user enters the
//! app password. Every command that reads data fails with "Locked." until then.

pub mod agent;
pub mod commands;
pub mod db;
pub mod integrations;
pub mod modules;
pub mod rules;
pub mod scheduler;
pub mod vault;

use std::sync::Mutex;

use chrono::{NaiveDate, Utc};
use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use zeroize::Zeroizing;

use db::{DbError, DbPaths};
use modules::calendar::{self, Event, EventInput, Occurrence};
use modules::tasks::{self, NewTask, Task, TaskPatch, TaskView};
use modules::today::{self, Today};
use rules::store::SavedRule;
use scheduler::reminders::{self, Reminder, Snooze};

pub struct AppState {
    pub(crate) paths: DbPaths,
    pub(crate) conn: Mutex<Option<Connection>>,
    /// The open password vault, if unlocked. Separate from the app lock.
    pub(crate) vault: Mutex<Option<vault::Session>>,
}

/// Commands return plain text errors the UI can show as-is.
pub(crate) type CmdResult<T> = Result<T, String>;

fn err(e: DbError) -> String {
    e.to_string()
}

/// Runs `f` with the open database, or fails with "Locked." if it is locked.
pub(crate) fn with_db<T>(state: &State<AppState>, f: impl FnOnce(&Connection) -> Result<T, DbError>) -> CmdResult<T> {
    let guard = state.conn.lock().map_err(|_| "App state is broken. Restart MyLife.".to_string())?;
    match guard.as_ref() {
        Some(c) => f(c).map_err(err),
        None => Err("Locked.".into()),
    }
}

#[derive(Serialize)]
struct AppStatus {
    /// False on first run, before an app password exists.
    created: bool,
    unlocked: bool,
}

#[tauri::command]
fn app_status(state: State<AppState>) -> CmdResult<AppStatus> {
    let unlocked = state.conn.lock().map(|c| c.is_some()).unwrap_or(false);
    Ok(AppStatus { created: state.paths.exists(), unlocked })
}

/// After the database opens: add starter rules, then run the agent once
/// so anything missed while locked shows right away.
fn opened(app: &AppHandle, state: &State<AppState>, conn: Connection) -> CmdResult<()> {
    rules::store::seed_starters(&conn).map_err(err)?;
    *state.conn.lock().unwrap() = Some(conn);
    agent::tick(app);
    Ok(())
}

#[tauri::command]
fn create_password(app: AppHandle, state: State<AppState>, password: String) -> CmdResult<()> {
    let password = Zeroizing::new(password);
    let conn = db::create(&state.paths, &password).map_err(err)?;
    opened(&app, &state, conn)
}

#[tauri::command]
fn unlock(app: AppHandle, state: State<AppState>, password: String) -> CmdResult<()> {
    let password = Zeroizing::new(password);
    let conn = db::unlock(&state.paths, &password).map_err(err)?;
    opened(&app, &state, conn)
}

#[tauri::command]
fn lock(state: State<AppState>) -> CmdResult<()> {
    // Dropping the connection closes the file. The key is gone from memory.
    *state.conn.lock().unwrap() = None;
    // Locking the app locks the vault too.
    *state.vault.lock().unwrap() = None;
    Ok(())
}

#[tauri::command]
fn today(state: State<AppState>) -> CmdResult<Today> {
    with_db(&state, |c| today::build(c, Utc::now()))
}

#[tauri::command]
fn tasks_list(state: State<AppState>, view: TaskView) -> CmdResult<Vec<Task>> {
    with_db(&state, |c| tasks::list(c, view, Utc::now()))
}

#[tauri::command]
fn task_create(state: State<AppState>, task: NewTask) -> CmdResult<Task> {
    with_db(&state, |c| tasks::create(c, &task))
}

#[tauri::command]
fn task_update(state: State<AppState>, id: String, patch: TaskPatch) -> CmdResult<Task> {
    with_db(&state, |c| tasks::update(c, &id, &patch))
}

#[tauri::command]
fn task_set_done(state: State<AppState>, id: String, done: bool) -> CmdResult<Task> {
    with_db(&state, |c| tasks::set_done(c, &id, done))
}

#[tauri::command]
fn task_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| tasks::archive(c, &id))
}

#[tauri::command]
fn task_add_steps(state: State<AppState>, id: String, titles: Vec<String>) -> CmdResult<Vec<Task>> {
    with_db(&state, |c| tasks::add_steps(c, &id, &titles))
}

#[tauri::command]
fn task_steps(state: State<AppState>, id: String) -> CmdResult<Vec<Task>> {
    with_db(&state, |c| tasks::steps(c, &id))
}

/// Moves a task to a new day. With no date, moves it to today.
#[tauri::command]
fn task_reschedule(state: State<AppState>, id: String, date: Option<String>) -> CmdResult<Task> {
    let day = match date {
        Some(d) => NaiveDate::parse_from_str(&d, "%Y-%m-%d").map_err(|_| "Date must be YYYY-MM-DD.".to_string())?,
        None => db::ids::local_today(Utc::now()),
    };
    with_db(&state, |c| tasks::reschedule(c, &id, day))
}

/// All event occurrences that overlap `[from, to)`. Times are UTC ISO strings.
#[tauri::command]
fn events_range(state: State<AppState>, from: String, to: String) -> CmdResult<Vec<Occurrence>> {
    let parse = |s: &str| {
        chrono::DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&Utc)).map_err(|_| format!("Bad time: {s}"))
    };
    let (from, to) = (parse(&from)?, parse(&to)?);
    with_db(&state, |c| calendar::occurrences(c, from, to))
}

#[tauri::command]
fn event_get(state: State<AppState>, id: String) -> CmdResult<Event> {
    with_db(&state, |c| calendar::get(c, &id))
}

#[tauri::command]
fn event_create(state: State<AppState>, event: EventInput) -> CmdResult<Event> {
    with_db(&state, |c| calendar::create(c, &event))
}

#[tauri::command]
fn event_update(state: State<AppState>, id: String, event: EventInput) -> CmdResult<Event> {
    with_db(&state, |c| calendar::update(c, &id, &event))
}

#[tauri::command]
fn event_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| calendar::archive(c, &id))
}

/// Drag a task onto the calendar: makes a time block for it.
#[tauri::command]
fn task_block(state: State<AppState>, id: String, starts_at: String) -> CmdResult<Event> {
    with_db(&state, |c| calendar::block_task(c, &id, &starts_at))
}

#[tauri::command]
fn reminders_active(state: State<AppState>) -> CmdResult<Vec<Reminder>> {
    with_db(&state, |c| reminders::active(c, Utc::now()))
}

/// Marks a reminder done. If it belongs to a task, the task stays as is.
#[tauri::command]
fn reminder_done(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| {
        reminders::set_state(c, &id, "done")?;
        // An upkeep or med reminder also logs the job or dose.
        modules::life::on_reminder_done(c, &id, Utc::now())
    })
}

#[tauri::command]
fn reminder_snooze(state: State<AppState>, id: String, option: Snooze) -> CmdResult<Reminder> {
    with_db(&state, |c| reminders::snooze(c, &id, option, Utc::now()))
}

#[tauri::command]
fn rules_list(state: State<AppState>) -> CmdResult<Vec<SavedRule>> {
    with_db(&state, rules::store::list)
}

#[tauri::command]
fn rule_create(app: AppHandle, state: State<AppState>, rule: rules::Rule) -> CmdResult<SavedRule> {
    let saved = with_db(&state, |c| rules::store::create(c, "tasks", &rule))?;
    agent::tick(&app);
    Ok(saved)
}

#[tauri::command]
fn rule_set_enabled(state: State<AppState>, id: String, enabled: bool) -> CmdResult<SavedRule> {
    with_db(&state, |c| rules::store::set_enabled(c, &id, enabled))
}

#[tauri::command]
fn rule_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| rules::store::delete(c, &id))
}

#[derive(Serialize)]
struct BackupInfo {
    dir: String,
    last_backup_at: Option<String>,
    files: Vec<db::backup::BackupFile>,
}

#[tauri::command]
fn backup_info(state: State<AppState>) -> CmdResult<BackupInfo> {
    with_db(&state, |c| {
        let dir = db::backup::backup_dir(c, &state.paths)?;
        Ok(BackupInfo {
            dir: dir.to_string_lossy().to_string(),
            last_backup_at: db::backup::last_backup_at(c)?,
            files: db::backup::list(&dir)?,
        })
    })
}

#[tauri::command]
fn backup_now(state: State<AppState>) -> CmdResult<()> {
    with_db(&state, |c| db::backup::backup_now(c, &state.paths, "manual").map(|_| ()))
}

#[tauri::command]
fn backup_set_dir(state: State<AppState>, dir: String) -> CmdResult<()> {
    with_db(&state, |c| db::backup::set_backup_dir(c, std::path::Path::new(&dir)))
}

/// Restores a backup by file name from the backup folder.
#[tauri::command]
fn backup_restore(state: State<AppState>, name: String, password: String) -> CmdResult<()> {
    let password = Zeroizing::new(password);
    let mut guard = state.conn.lock().map_err(|_| "App state is broken. Restart MyLife.".to_string())?;
    let conn = guard.as_ref().ok_or("Locked.")?;
    let dir = db::backup::backup_dir(conn, &state.paths).map_err(err)?;
    // Only a plain file name, so the path can't point outside the folder.
    if name.contains(['/', '\\']) || name.contains("..") {
        return Err("That isn't a MyLife backup.".into());
    }
    db::backup::restore(&mut guard, &state.paths, &dir.join(name), &password).map_err(err)
}

#[tauri::command]
fn review_set_must_do(state: State<AppState>, task_id: String) -> CmdResult<()> {
    with_db(&state, |c| modules::review::set_must_do(c, db::ids::local_today(Utc::now()), &task_id))
}

#[tauri::command]
fn review_skip_brief(state: State<AppState>) -> CmdResult<()> {
    with_db(&state, |c| modules::review::skip_brief(c, db::ids::local_today(Utc::now())))
}

#[tauri::command]
fn review_shutdown(state: State<AppState>) -> CmdResult<modules::review::Shutdown> {
    with_db(&state, |c| modules::review::shutdown(c, Utc::now()))
}

#[tauri::command]
fn review_set_top3(state: State<AppState>, task_ids: Vec<String>) -> CmdResult<()> {
    with_db(&state, |c| modules::review::set_top3(c, db::ids::local_today(Utc::now()), &task_ids))
}

/// Spec: Ctrl+Shift+Space opens quick capture from any app.
fn quick_capture_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Space)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() == ShortcutState::Pressed && shortcut == &quick_capture_shortcut() {
                        agent::open_quick_capture(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            app.manage(AppState { paths: DbPaths::in_dir(&dir), conn: Mutex::new(None), vault: Mutex::new(None) });
            agent::setup_tray(app.handle())?;
            agent::start(app.handle().clone());
            // Spec: the agent starts at Windows login. Only for installed builds.
            #[cfg(not(debug_assertions))]
            {
                use tauri_plugin_autostart::ManagerExt;
                let _ = app.autolaunch().enable();
            }
            // If another app already owns the hotkey, keep running without it.
            if let Err(e) = app.global_shortcut().register(quick_capture_shortcut()) {
                eprintln!("Quick capture hotkey not available: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_status,
            create_password,
            unlock,
            lock,
            today,
            tasks_list,
            task_create,
            task_update,
            task_set_done,
            task_archive,
            task_add_steps,
            task_steps,
            task_reschedule,
            events_range,
            event_get,
            event_create,
            event_update,
            event_archive,
            task_block,
            reminders_active,
            reminder_done,
            reminder_snooze,
            rules_list,
            rule_create,
            rule_set_enabled,
            rule_delete,
            backup_info,
            backup_now,
            backup_set_dir,
            backup_restore,
            review_set_must_do,
            review_skip_brief,
            review_shutdown,
            review_set_top3,
            commands::google::google_info,
            commands::google::google_save_client,
            commands::google::google_connect,
            commands::google::google_disconnect,
            commands::google::gcal_sync_now,
            commands::chores::chores_board,
            commands::chores::chore_create,
            commands::chores::chore_update,
            commands::chores::chore_archive,
            commands::chores::chore_set_done,
            commands::chores::chores_reset_pick,
            commands::chores::chores_roulette,
            commands::chores::chores_seed_starters,
            commands::chores::chores_set_trash_day,
            commands::chores::timer_start,
            commands::chores::timers_running,
            commands::chores::timer_cancel,
            commands::chores::rewards_summary,
            commands::chores::rewards_set_enabled,
            commands::life::life_catalog,
            commands::life::life_dashboard,
            commands::life::life_set_module,
            commands::life::life_modules_off,
            commands::life::life_items,
            commands::life::life_item,
            commands::life::life_item_save,
            commands::life::life_item_archive,
            commands::life::life_item_restore,
            commands::life::life_set_field,
            commands::life::life_checklist_start,
            commands::life::life_checklist_edit,
            commands::life::life_reading_add,
            commands::life::life_reading_delete,
            commands::life::life_attach,
            commands::life::life_detach,
            commands::life::life_open_file,
            commands::life::upkeep_list,
            commands::life::upkeep_save,
            commands::life::upkeep_done,
            commands::life::upkeep_archive,
            commands::life::upkeep_confirm,
            commands::life::upkeep_log,
            commands::life::library,
            commands::life::library_enable,
            commands::life::library_disable,
            commands::life::vehicle_stats,
            commands::life::fuel_add,
            commands::life::fuel_delete,
            commands::life::vin_decode,
            commands::life::vehicle_recalls,
            commands::life::meds,
            commands::life::dose_set,
            commands::life::med_refilled,
            commands::life::checkins,
            commands::life::checkin_set,
            commands::life::people_talked,
            commands::life::people_nudges,
            commands::life::habits_list,
            commands::life::habit_check,
            commands::life::study_list,
            commands::life::study_log,
            commands::life::shopping_list,
            commands::life::shop_add,
            commands::life::shop_done,
            commands::life::shop_remove,
            commands::life::shop_clear_done,
            commands::life::pantry_adjust,
            commands::life::recipe_to_list,
            commands::life::meal_plan,
            commands::life::meal_set,
            commands::life::plan_to_list,
            commands::life::rent_ledger,
            commands::life::rent_paid,
            commands::life::rent_notice,
            commands::life::rent_years,
            commands::life::away_now,
            commands::vault::vault_status,
            commands::vault::vault_create,
            commands::vault::vault_unlock,
            commands::vault::vault_recover,
            commands::vault::vault_lock,
            commands::vault::vault_change_master,
            commands::vault::vault_reveal,
            commands::vault::vault_copy,
            commands::vault::vault_save,
            commands::vault::vault_delete,
            commands::vault::vault_generate,
            commands::vault::vault_import,
            commands::vault::accounts_overview,
            commands::vault::vault_check,
            commands::life::search_prepare,
            commands::life::search,
            commands::extras::weather_get,
            commands::extras::weather_save,
            commands::extras::weather_refresh,
            commands::extras::push_get,
            commands::extras::push_save,
            commands::extras::push_new_topic,
            commands::extras::push_test,
            commands::extras::ai_get,
            commands::extras::ai_save,
            commands::extras::ai_breakdown,
            commands::extras::ai_rule,
            commands::extras::weekly_get,
            commands::extras::weekly_done,
            commands::extras::weekly_due,
            commands::extras::ai_weekly_note,
            commands::extras::notify_now,
            commands::extras::weekly_keep,
            commands::email::email_status,
            commands::email::email_inbox,
            commands::email::email_triage,
            commands::email::email_senders,
            commands::email::email_unsubscribe,
            commands::email::email_archive_from,
            commands::email::email_finds,
            commands::email::email_find_add,
            commands::email::email_find_dismiss,
            commands::email::email_waiting,
            commands::email::email_stop_waiting,
            commands::email::email_check_now,
            commands::email::open_link,
            commands::extras::holidays_get,
            commands::extras::holidays_set,
            commands::life::life_file_read,
            commands::gym::gym_board,
            commands::gym::gym_library,
            commands::gym::gym_create_plan,
            commands::gym::gym_set_schedule,
            commands::gym::gym_swap,
            commands::gym::gym_save_profile,
            commands::gym::gym_start,
            commands::gym::gym_log_set,
            commands::gym::gym_delete_set,
            commands::gym::gym_finish,
            commands::gym::gym_discard,
            commands::gym::gym_answer_missed,
            commands::gym::gym_checkin,
            commands::gym::gym_stats,
            commands::gym::gym_lift_history,
            commands::money::account_create,
            commands::money::account_update,
            commands::money::account_set_balance,
            commands::money::account_archive,
            commands::money::account_history,
            commands::money::bill_create,
            commands::money::bill_update,
            commands::money::bill_archive,
            commands::money::bill_mark_paid,
            commands::money::bill_unmark_paid,
            commands::money::txns_list,
            commands::money::txn_add,
            commands::money::txns_tag,
            commands::money::txn_archive,
            commands::money::money_categories,
            commands::money::tag_rules,
            commands::money::tag_rule_add,
            commands::money::tag_rule_delete,
            commands::money::csv_preview,
            commands::money::csv_import,
            commands::money::budget_view,
            commands::money::budget_set,
            commands::money::rental_report,
            commands::money::rental_export,
            commands::money::subscriptions,
            commands::money::subscription_set_status,
            commands::money::debt_board,
            commands::money::debt_set_plan,
            commands::money::debt_what_if,
            commands::money::windfall_add,
            commands::money::windfall_delete,
            commands::money::goals_list,
            commands::money::goal_save,
            commands::money::goal_add,
            commands::money::goal_archive,
            commands::money::wishes_list,
            commands::money::wish_add,
            commands::money::wish_decide,
            commands::money::money_overview,
            commands::money::money_set_payday,
            commands::money::plaid_status,
            commands::money::plaid_save_keys,
            commands::money::plaid_connect,
            commands::money::plaid_sync_now,
            commands::money::plaid_disconnect,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MyLife");
}

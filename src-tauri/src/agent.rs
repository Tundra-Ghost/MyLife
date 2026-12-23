//! The tray agent: keeps MyLife alive in the system tray.
//!
//! Closing the main window hides it instead of quitting, so reminders keep
//! firing. Every 60 seconds the agent runs the rules and shows any
//! reminders that are due. It needs the database unlocked, so after a
//! restart it waits until the app password is entered.

use chrono::Utc;
use tauri_plugin_notification::NotificationExt;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};

use crate::db::backup;
use crate::rules::runner;
use crate::scheduler::reminders;
use crate::AppState;

/// Event the UI listens for to open quick capture.
pub const QUICK_CAPTURE_EVENT: &str = "quick-capture";
/// Event the UI listens for to refresh reminders and tasks.
pub const CHANGED_EVENT: &str = "data-changed";
/// Spec: check rules and reminders every 60 seconds.
pub const TICK_SECONDS: u64 = 60;

/// Outside services (Google, bank feeds, weather) sync this often.
pub const SYNC_SECONDS: u64 = 300;

/// Starts the background loops. They run for the life of the app.
/// Rules and reminders run every minute. Network syncs run on their own
/// thread, so a slow service never delays a reminder.
pub fn start(app: AppHandle) {
    let a = app.clone();
    std::thread::spawn(move || loop {
        tick(&a);
        std::thread::sleep(std::time::Duration::from_secs(TICK_SECONDS));
    });
    std::thread::spawn(move || {
        // Give the user a moment to unlock before the first sync.
        std::thread::sleep(std::time::Duration::from_secs(20));
        loop {
            sync_all(&app);
            std::thread::sleep(std::time::Duration::from_secs(SYNC_SECONDS));
        }
    });
}

/// One pass over every connected service. Errors are saved per service
/// and shown in Settings, never logged with details.
pub fn sync_all(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.conn.lock().map(|c| c.is_some()).unwrap_or(false) {
        return;
    }
    let mut changed = false;
    if let Ok(r) = crate::integrations::gcal::sync(&state) {
        changed |= r.pulled + r.pushed > 0;
    }
    if let Ok(n) = crate::integrations::plaid::sync(&state) {
        changed |= n > 0;
    }
    // Gmail pickup and reply checks, at most every 30 minutes.
    if let Ok(n) = crate::integrations::gmail::sync(&state) {
        changed |= n > 0;
    }
    // US holidays, once a year (next year too from December).
    if let Ok(n) = crate::integrations::holidays::sync(&state) {
        changed |= n > 0;
    }
    // Weather fetches itself at most every 3 hours.
    if let Ok(n) = crate::integrations::weather::sync(&state, false) {
        changed |= n > 0;
    }
    if changed {
        let _ = app.emit(CHANGED_EVENT, ());
    }
}

/// When the last tick ran. A long gap means the PC was asleep.
static LAST_TICK: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// One pass: run rules, then show due reminders. Does nothing while locked.
pub fn tick(app: &AppHandle) {
    // Spec: the vault locks after 5 minutes idle and when the PC sleeps.
    let slept = LAST_TICK
        .lock()
        .map(|mut t| {
            let gap = t.map(|t| t.elapsed() > std::time::Duration::from_secs(TICK_SECONDS * 3)).unwrap_or(false);
            *t = Some(std::time::Instant::now());
            gap
        })
        .unwrap_or(false);
    crate::commands::vault::auto_lock(app, slept);
    let state = app.state::<AppState>();
    let notices = {
        let Ok(guard) = state.conn.lock() else { return };
        let Some(conn) = guard.as_ref() else { return };
        let now = Utc::now();
        // Spec: daily encrypted backup. A failed backup must not stop reminders.
        if let Err(e) = backup::daily_if_due(conn, &state.paths, now) {
            eprintln!("Daily backup failed: {e}");
        }
        // Money alerts (bills, promos, wish list, subscriptions). Never blocks reminders.
        if let Err(e) = crate::modules::money::alerts::run_if_due(conn, now) {
            eprintln!("Money alerts failed: {}", e.to_string().chars().take(80).collect::<String>());
        }
        // Life modules: upkeep, expiry dates, birthdays, meds, rent.
        if let Err(e) = crate::modules::life::alerts::run_if_due(conn, now) {
            eprintln!("Life alerts failed: {}", e.to_string().chars().take(80).collect::<String>());
        }
        // Away mode sets chores and gym reminders aside before they show.
        if let Err(e) = crate::modules::life::travel::sweep(conn, now) {
            eprintln!("Away sweep failed: {}", e.to_string().chars().take(80).collect::<String>());
        }
        let result = runner::run(conn, now).and_then(|_| reminders::deliver(conn, now));
        match result {
            Ok(n) => {
                // Phone push copies, built now, sent after the lock is released.
                let pushes = crate::integrations::ntfy::prepare(conn, &n).unwrap_or_default();
                let server = crate::integrations::ntfy::server(conn).unwrap_or_default();
                (n, pushes, server)
            }
            Err(e) => {
                // Never log reminder text here (spec: no personal details in logs).
                eprintln!("Agent tick failed: {}", e.to_string().chars().take(80).collect::<String>());
                return;
            }
        }
    };
    let (notices, pushes, server) = notices;
    if !pushes.is_empty() {
        let a = app.clone();
        std::thread::spawn(move || {
            let r = crate::integrations::ntfy::send(&server, &pushes);
            let _ = crate::integrations::with_conn(&a.state::<AppState>(), |c| crate::integrations::ntfy::record(c, &r));
        });
    }
    for n in &notices {
        let mut b = app.notification().builder().title("MyLife").body(&n.title);
        if n.level >= 3 {
            b = b.title("MyLife: still waiting on this");
        }
        let _ = b.show();
    }
    let _ = app.emit(CHANGED_EVENT, ());
}

/// Brings the main window to the front.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Shows the window and asks the UI to open quick capture.
pub fn open_quick_capture(app: &AppHandle) {
    show_main(app);
    let _ = app.emit(QUICK_CAPTURE_EVENT, ());
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open MyLife", true, None::<&str>)?;
    let capture = MenuItem::with_id(app, "capture", "Quick capture", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &capture, &quit])?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("MyLife")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "capture" => open_quick_capture(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;

    // Close button hides to tray instead of quitting.
    if let Some(w) = app.get_webview_window("main") {
        let w2 = w.clone();
        w.on_window_event(move |e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                let _ = w2.hide();
            }
        });
    }
    Ok(())
}

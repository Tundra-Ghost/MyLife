//! Chores, timers and rewards commands.

use chrono::Utc;
use serde::Serialize;
use tauri::State;

use crate::modules::chores::{self, Chore, ChoreInput, ZoneOfWeek};
use crate::modules::rewards::{self, Rewards};
use crate::modules::timers::{self, Timer};
use crate::scheduler::reminders::Reminder;
use crate::{with_db, AppState, CmdResult};

#[derive(Serialize)]
pub struct ChoresBoard {
    chores: Vec<Chore>,
    zones: Vec<String>,
    zone_of_week: ZoneOfWeek,
    trash_day: Option<u32>,
}

#[tauri::command]
pub fn chores_board(state: State<AppState>) -> CmdResult<ChoresBoard> {
    with_db(&state, |c| {
        let now = Utc::now();
        Ok(ChoresBoard {
            chores: chores::list(c, now)?,
            zones: chores::zones(c)?,
            zone_of_week: chores::zone_of_week(c, now)?,
            trash_day: chores::trash_day(c)?,
        })
    })
}

#[tauri::command]
pub fn chore_create(state: State<AppState>, chore: ChoreInput) -> CmdResult<Chore> {
    with_db(&state, |c| chores::create(c, &chore))
}

#[tauri::command]
pub fn chore_update(state: State<AppState>, id: String, chore: ChoreInput) -> CmdResult<Chore> {
    with_db(&state, |c| chores::update(c, &id, &chore))
}

#[tauri::command]
pub fn chore_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| chores::archive(c, &id))
}

#[tauri::command]
pub fn chore_set_done(state: State<AppState>, id: String, done: bool) -> CmdResult<Chore> {
    with_db(&state, |c| chores::set_done(c, &id, done, Utc::now()))
}

#[tauri::command]
pub fn chores_reset_pick(state: State<AppState>, minutes: Option<i64>) -> CmdResult<Vec<Chore>> {
    with_db(&state, |c| chores::reset_pick(c, minutes.unwrap_or(chores::RESET_MINUTES), Utc::now()))
}

#[tauri::command]
pub fn chores_roulette(state: State<AppState>) -> CmdResult<Option<Chore>> {
    // The clock's nanoseconds are random enough to pick a chore.
    let seed = Utc::now().timestamp_subsec_nanos() as u64;
    with_db(&state, |c| chores::roulette(c, Utc::now(), seed))
}

#[tauri::command]
pub fn chores_seed_starters(state: State<AppState>) -> CmdResult<usize> {
    with_db(&state, chores::seed_starters)
}

#[tauri::command]
pub fn chores_set_trash_day(state: State<AppState>, day: Option<u32>) -> CmdResult<()> {
    with_db(&state, |c| chores::set_trash_day(c, day, Utc::now()))
}

#[tauri::command]
pub fn timer_start(state: State<AppState>, title: String, minutes: i64) -> CmdResult<Reminder> {
    with_db(&state, |c| timers::start(c, &title, minutes, Utc::now()))
}

#[tauri::command]
pub fn timers_running(state: State<AppState>) -> CmdResult<Vec<Timer>> {
    with_db(&state, |c| timers::running(c, Utc::now()))
}

#[tauri::command]
pub fn timer_cancel(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| timers::cancel(c, &id))
}

#[tauri::command]
pub fn rewards_summary(state: State<AppState>) -> CmdResult<Rewards> {
    with_db(&state, |c| rewards::summary(c, Utc::now()))
}

#[tauri::command]
pub fn rewards_set_enabled(state: State<AppState>, on: bool) -> CmdResult<()> {
    with_db(&state, |c| rewards::set_enabled(c, on))
}

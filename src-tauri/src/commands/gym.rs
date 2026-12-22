//! Gym commands.

use chrono::Utc;
use serde::Serialize;
use tauri::State;

use crate::modules::gym::{self, Answers, Exercise, GymBoard, GymProfile, LiftPoint, Plan, ScheduleInput, StartKind, WeekAttendance, Workout};
use crate::{with_db, AppState, CmdResult};

#[tauri::command]
pub fn gym_board(state: State<AppState>) -> CmdResult<GymBoard> {
    with_db(&state, |c| gym::board(c, Utc::now()))
}

#[tauri::command]
pub fn gym_library() -> CmdResult<Vec<Exercise>> {
    Ok(gym::library().to_vec())
}

#[tauri::command]
pub fn gym_create_plan(state: State<AppState>, answers: Answers) -> CmdResult<Plan> {
    with_db(&state, |c| gym::create_plan(c, &answers, Utc::now()))
}

#[tauri::command]
pub fn gym_set_schedule(state: State<AppState>, schedule: ScheduleInput) -> CmdResult<Plan> {
    with_db(&state, |c| gym::set_schedule(c, &schedule, Utc::now()))
}

#[tauri::command]
pub fn gym_swap(state: State<AppState>, template_id: String, slot_index: usize, exercise_id: Option<String>) -> CmdResult<Plan> {
    with_db(&state, |c| gym::swap_exercise(c, &template_id, slot_index, exercise_id.as_deref()))
}

#[tauri::command]
pub fn gym_save_profile(state: State<AppState>, id: Option<String>, name: String, equipment: Vec<String>) -> CmdResult<GymProfile> {
    with_db(&state, |c| gym::profile_save(c, id.as_deref(), &name, &equipment))
}

#[tauri::command]
pub fn gym_start(state: State<AppState>, gym_profile_id: String, kind: StartKind) -> CmdResult<Workout> {
    with_db(&state, |c| gym::start_workout(c, &gym_profile_id, kind, Utc::now()))
}

#[tauri::command]
pub fn gym_log_set(state: State<AppState>, workout_id: String, exercise_id: String, weight_lb: Option<f64>, reps: Option<i64>) -> CmdResult<Workout> {
    with_db(&state, |c| gym::log_set(c, &workout_id, &exercise_id, weight_lb, reps))
}

#[tauri::command]
pub fn gym_delete_set(state: State<AppState>, workout_id: String, set_id: String) -> CmdResult<Workout> {
    with_db(&state, |c| gym::delete_set(c, &workout_id, &set_id))
}

#[tauri::command]
pub fn gym_finish(state: State<AppState>, workout_id: String) -> CmdResult<Workout> {
    with_db(&state, |c| gym::finish_workout(c, &workout_id, Utc::now()))
}

#[tauri::command]
pub fn gym_discard(state: State<AppState>, workout_id: String) -> CmdResult<()> {
    with_db(&state, |c| gym::discard_workout(c, &workout_id))
}

#[tauri::command]
pub fn gym_answer_missed(state: State<AppState>, reason: String) -> CmdResult<()> {
    with_db(&state, |c| gym::answer_missed(c, &reason, Utc::now()))
}

#[tauri::command]
pub fn gym_checkin(state: State<AppState>, good: String, bad: String) -> CmdResult<()> {
    with_db(&state, |c| gym::save_checkin(c, &good, &bad, Utc::now()))
}

#[derive(Serialize)]
pub struct GymStats {
    attendance: Vec<WeekAttendance>,
    exercises: Vec<Exercise>,
}

#[tauri::command]
pub fn gym_stats(state: State<AppState>) -> CmdResult<GymStats> {
    with_db(&state, |c| {
        let attendance = match gym::current_plan(c)? {
            Some(p) => gym::attendance(c, &p.data, Utc::now(), 12)?,
            None => vec![],
        };
        Ok(GymStats { attendance, exercises: gym::logged_exercises(c)? })
    })
}

#[tauri::command]
pub fn gym_lift_history(state: State<AppState>, exercise_id: String) -> CmdResult<Vec<LiftPoint>> {
    with_db(&state, |c| gym::lift_history(c, &exercise_id))
}

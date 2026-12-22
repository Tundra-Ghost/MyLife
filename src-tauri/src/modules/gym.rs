//! Gym (Phase 2, second module).
//!
//! Pieces:
//! - Exercise library: bundled in `src/modules/gym/exercises.json`. Each
//!   exercise has a movement pattern (squat, hinge, push_h, ...) and the
//!   equipment it needs.
//! - Gym profiles: what equipment each gym has. Planet Fitness has no
//!   free barbell racks, so a "squat" slot becomes a Smith machine squat there.
//! - Plan: made by the 5-question routine builder. Saved as an item
//!   (module 'gym', type 'plan'). It holds workout templates made of slots
//!   ("3 x 8 of a squat"), the gym days, and the time.
//! - Workouts and sets: the spec's `workouts` and `workout_sets` tables.
//!
//! Auto progression (spec): when every set of an exercise hit its reps last
//! time, the suggested weight goes up next time.

use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{calendar, rewards, timeline};
use crate::db::ids::{self, USER_TZ};
use crate::db::{settings, DbError};
use crate::rules::{store as rule_store, Action, Rule, Trigger};

/// Spec: "Phase 0: just show up" for the first 2 weeks.
pub const PHASE0_DAYS: i64 = 14;
/// Spec: 4-week check-in.
pub const CHECKIN_DAYS: i64 = 28;
/// Spec: after 2 misses in a row, ask why.
pub const MISSES_BEFORE_ASK: usize = 2;
/// Spec: "leave in 15 minutes" alert.
pub const LEAVE_LEAD_MINUTES: i64 = 15;
/// Bag check fires at this local hour the evening before.
pub const BAG_CHECK_HOUR: i64 = 20;
pub const WORKOUT_XP: i64 = 20;
pub const MINIMUM_XP: i64 = 10;

// ---------- Exercise library ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Exercise {
    pub id: String,
    pub name: String,
    pub pattern: String,
    /// Everything listed must be at the gym. Empty means bodyweight.
    pub equipment: Vec<String>,
    pub muscles: Vec<String>,
    pub howto: String,
}

pub fn library() -> &'static [Exercise] {
    static LIB: OnceLock<Vec<Exercise>> = OnceLock::new();
    LIB.get_or_init(|| serde_json::from_str(include_str!("../../../src/modules/gym/exercises.json")).expect("exercises.json"))
}

pub fn exercise(id: &str) -> Option<&'static Exercise> {
    library().iter().find(|e| e.id == id)
}

fn fits(e: &Exercise, equipment: &[String]) -> bool {
    e.equipment.iter().all(|need| equipment.iter().any(|have| have == need))
}

/// The exercise to do for a slot at a gym. A pinned (swapped-in) exercise
/// wins if the gym has what it needs. Otherwise the first library exercise
/// with the same pattern that fits. The library lists the best choice first.
pub fn resolve(slot: &Slot, equipment: &[String]) -> Option<&'static Exercise> {
    if let Some(e) = slot.exercise_id.as_deref().and_then(exercise) {
        if fits(e, equipment) {
            return Some(e);
        }
    }
    library().iter().find(|e| e.pattern == slot.pattern && fits(e, equipment))
}

// ---------- Gym profiles ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GymProfile {
    pub id: String,
    pub name: String,
    pub equipment: Vec<String>,
}

/// Every kind of equipment the library knows, for the profile editor.
pub const ALL_EQUIPMENT: &[&str] = &["barbell", "rack", "bench", "dumbbell", "smith", "machine", "cable"];

/// Spec: two gyms. Planet Fitness usually has dumbbells, machines, and Smith
/// machines but no free barbell racks. The local gym has full equipment.
pub fn ensure_profiles(conn: &Connection) -> Result<(), DbError> {
    if settings::get(conn, "gym.profiles_seeded")?.is_some() {
        return Ok(());
    }
    let seeds: [(&str, &[&str]); 2] = [
        ("Planet Fitness", &["bench", "dumbbell", "smith", "machine", "cable"]),
        ("Local gym", ALL_EQUIPMENT),
    ];
    for (name, eq) in seeds {
        conn.execute(
            "INSERT INTO gym_profiles (id, name, equipment) VALUES (?1, ?2, ?3)",
            params![ids::new_id(), name, serde_json::to_string(eq)?],
        )?;
    }
    settings::set(conn, "gym.profiles_seeded", &ids::now_iso())
}

pub fn profiles(conn: &Connection) -> Result<Vec<GymProfile>, DbError> {
    let mut stmt = conn.prepare("SELECT id, name, equipment FROM gym_profiles ORDER BY rowid")?;
    let rows = stmt.query_map([], |r| {
        let eq: String = r.get(2)?;
        Ok(GymProfile { id: r.get(0)?, name: r.get(1)?, equipment: serde_json::from_str(&eq).unwrap_or_default() })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn profile(conn: &Connection, id: &str) -> Result<GymProfile, DbError> {
    profiles(conn)?.into_iter().find(|p| p.id == id).ok_or(DbError::NotFound)
}

pub fn profile_save(conn: &Connection, id: Option<&str>, name: &str, equipment: &[String]) -> Result<GymProfile, DbError> {
    if name.trim().is_empty() {
        return Err(DbError::Invalid("Name the gym.".into()));
    }
    let eq: Vec<String> = equipment.iter().filter(|e| ALL_EQUIPMENT.contains(&e.as_str())).cloned().collect();
    let id = match id {
        Some(id) => {
            profile(conn, id)?;
            conn.execute("UPDATE gym_profiles SET name = ?2, equipment = ?3 WHERE id = ?1", params![id, name.trim(), serde_json::to_string(&eq)?])?;
            id.to_string()
        }
        None => {
            let id = ids::new_id();
            conn.execute("INSERT INTO gym_profiles (id, name, equipment) VALUES (?1, ?2, ?3)", params![id, name.trim(), serde_json::to_string(&eq)?])?;
            id
        }
    };
    profile(conn, &id)
}

// ---------- Plan (routine builder) ----------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    Strength,
    Muscle,
    General,
    FatLoss,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Experience {
    New,
    Some,
    Experienced,
}

/// The spec's 5 questions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Answers {
    pub goal: Goal,
    pub days_per_week: u32,
    pub minutes: u32,
    /// The gym you go to most. Its equipment picks the starting exercises.
    pub gym_profile_id: String,
    pub experience: Experience,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub pattern: String,
    pub sets: u32,
    pub reps: u32,
    /// Set when you swap in a specific exercise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exercise_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanData {
    pub answers: Answers,
    /// 0 = Sunday ... 6 = Saturday.
    pub weekdays: Vec<u32>,
    /// Local start time, "HH:MM".
    pub time: String,
    /// Drive time, added to the "leave in 15 minutes" alert.
    pub drive_minutes: i64,
    /// Rotated in order: A, B, A, B...
    pub templates: Vec<Template>,
    /// Spec: every workout has a 10-minute fallback.
    pub minimum: Template,
    /// Local date Phase 0 ends.
    pub phase0_until: String,
    #[serde(default)]
    pub last_checkin_on: Option<String>,
    /// The last missed gym day you answered "why" for.
    #[serde(default)]
    pub missed_ack_on: Option<String>,
    #[serde(default)]
    pub event_id: Option<String>,
    #[serde(default)]
    pub rule_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub id: String,
    pub data: PlanData,
    pub created_at: String,
}

fn slot(pattern: &str, sets: u32, reps: u32) -> Slot {
    Slot { pattern: pattern.into(), sets, reps, exercise_id: None }
}

/// Default gym days for a number of days per week.
pub fn default_weekdays(days: u32) -> Vec<u32> {
    match days {
        0 | 1 => vec![1],
        2 => vec![1, 4],
        3 => vec![1, 3, 5],
        4 => vec![1, 2, 4, 5],
        5 => vec![1, 2, 3, 4, 5],
        _ => vec![1, 2, 3, 4, 5, 6],
    }
}

/// Turns the 5 answers into a plan. Beginner-friendly by design:
/// 2 or 3 days is full body (A/B), 4 is upper/lower, 5+ is upper/lower/full.
pub fn build_plan(a: &Answers, today: NaiveDate) -> PlanData {
    let reps = match a.goal {
        Goal::Strength => 5,
        Goal::Muscle | Goal::General => 10,
        Goal::FatLoss => 12,
    };
    let sets = match a.experience {
        Experience::New => 2,
        Experience::Some => 3,
        Experience::Experienced => 4,
    };
    // Exercises per session from the time you have.
    let per = match a.minutes {
        0..=34 => 4,
        35..=50 => 5,
        _ => 6,
    };
    let make = |id: &str, name: &str, patterns: &[&str]| Template {
        id: id.into(),
        name: name.into(),
        slots: patterns.iter().take(per).map(|p| slot(p, sets, if *p == "core" || *p == "calf" { 12.max(reps) } else { reps })).collect(),
    };
    let full_a = make("full_a", "Full body A", &["squat", "push_h", "pull_h", "push_v", "core", "biceps"]);
    let full_b = make("full_b", "Full body B", &["hinge", "pull_v", "push_h", "lunge", "triceps", "calf"]);
    let upper = make("upper", "Upper body", &["push_h", "pull_h", "push_v", "pull_v", "biceps", "triceps"]);
    let lower = make("lower", "Lower body", &["squat", "hinge", "lunge", "leg_curl", "calf", "core"]);
    let templates = match a.days_per_week {
        0..=3 => vec![full_a, full_b],
        4 => vec![upper, lower],
        _ => vec![upper, lower, full_a],
    };
    PlanData {
        answers: a.clone(),
        weekdays: default_weekdays(a.days_per_week),
        time: "17:30".into(),
        drive_minutes: 10,
        templates,
        minimum: Template {
            id: "minimum".into(),
            name: "10-minute version".into(),
            slots: vec![slot("squat", 2, 10), slot("push_h", 2, 10), slot("cardio", 1, 5)],
        },
        phase0_until: (today + Duration::days(PHASE0_DAYS)).format("%Y-%m-%d").to_string(),
        last_checkin_on: None,
        missed_ack_on: None,
        event_id: None,
        rule_ids: vec![],
    }
}

pub fn current_plan(conn: &Connection) -> Result<Option<Plan>, DbError> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT id, data, created_at FROM items WHERE module = 'gym' AND type = 'plan' AND status = 'active'
             ORDER BY created_at DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(match row {
        Some((id, data, created_at)) => Some(Plan { id, data: serde_json::from_str(&data)?, created_at }),
        None => None,
    })
}

fn save_data(conn: &Connection, id: &str, d: &PlanData) -> Result<(), DbError> {
    conn.execute("UPDATE items SET data = ?2, updated_at = ?3 WHERE id = ?1", params![id, serde_json::to_string(d)?, ids::now_iso()])?;
    Ok(())
}

fn validate_answers(a: &Answers) -> Result<(), DbError> {
    if !(1..=6).contains(&a.days_per_week) {
        return Err(DbError::Invalid("Pick 1 to 6 days a week.".into()));
    }
    if !(10..=180).contains(&a.minutes) {
        return Err(DbError::Invalid("Pick 10 to 180 minutes.".into()));
    }
    Ok(())
}

/// Routine builder: makes a new plan from the answers. An older plan is
/// archived (kept for history), and its calendar blocks and alerts removed.
pub fn create_plan(conn: &Connection, a: &Answers, now: DateTime<Utc>) -> Result<Plan, DbError> {
    validate_answers(a)?;
    profile(conn, &a.gym_profile_id)?;
    if let Some(old) = current_plan(conn)? {
        clear_schedule(conn, &old.data)?;
        conn.execute("UPDATE items SET status = 'archived', archived_at = ?2, updated_at = ?2 WHERE id = ?1", params![old.id, ids::now_iso()])?;
    }
    let mut data = build_plan(a, ids::local_today(now));
    let id = ids::new_id();
    let ts = ids::now_iso();
    conn.execute(
        "INSERT INTO items (id, module, type, title, est_minutes, data, created_at, updated_at) VALUES (?1, 'gym', 'plan', 'Gym plan', ?2, ?3, ?4, ?4)",
        params![id, a.minutes, serde_json::to_string(&data)?, ts],
    )?;
    sync_schedule(conn, &id, &mut data, now)?;
    save_data(conn, &id, &data)?;
    timeline::log(conn, Some(&id), "gym_plan_created", None)?;
    current_plan(conn)?.ok_or(DbError::NotFound)
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScheduleInput {
    pub weekdays: Vec<u32>,
    pub time: String,
    pub drive_minutes: i64,
}

/// Changes the gym days or time. Moves the calendar blocks and alerts too.
pub fn set_schedule(conn: &Connection, s: &ScheduleInput, now: DateTime<Utc>) -> Result<Plan, DbError> {
    let mut plan = current_plan(conn)?.ok_or(DbError::Invalid("Make a plan first.".into()))?;
    let mut days: Vec<u32> = s.weekdays.iter().copied().filter(|d| *d <= 6).collect();
    days.sort();
    days.dedup();
    if days.is_empty() {
        return Err(DbError::Invalid("Pick at least one gym day.".into()));
    }
    NaiveTime::parse_from_str(&s.time, "%H:%M").map_err(|_| DbError::Invalid("Time must be like 17:30.".into()))?;
    if !(0..=180).contains(&s.drive_minutes) {
        return Err(DbError::Invalid("Drive time must be 0 to 180 minutes.".into()));
    }
    clear_schedule(conn, &plan.data)?;
    plan.data.weekdays = days;
    plan.data.time = s.time.clone();
    plan.data.drive_minutes = s.drive_minutes;
    sync_schedule(conn, &plan.id, &mut plan.data, now)?;
    save_data(conn, &plan.id, &plan.data)?;
    current_plan(conn)?.ok_or(DbError::NotFound)
}

/// Swaps the exercise in one slot of a template (or clears the swap).
pub fn swap_exercise(conn: &Connection, template_id: &str, slot_index: usize, exercise_id: Option<&str>) -> Result<Plan, DbError> {
    let mut plan = current_plan(conn)?.ok_or(DbError::Invalid("Make a plan first.".into()))?;
    let tpl = if template_id == "minimum" {
        &mut plan.data.minimum
    } else {
        plan.data.templates.iter_mut().find(|t| t.id == template_id).ok_or(DbError::NotFound)?
    };
    let slot = tpl.slots.get_mut(slot_index).ok_or(DbError::NotFound)?;
    if let Some(e) = exercise_id {
        let ex = exercise(e).ok_or(DbError::Invalid("Unknown exercise.".into()))?;
        // A swap can change the pattern too, so "any exercise" is allowed.
        slot.pattern = ex.pattern.clone();
    }
    slot.exercise_id = exercise_id.map(String::from);
    save_data(conn, &plan.id, &plan.data)?;
    current_plan(conn)?.ok_or(DbError::NotFound)
}

const BYDAY: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

fn byday(days: &[u32]) -> String {
    days.iter().map(|d| BYDAY[*d as usize % 7]).collect::<Vec<_>>().join(",")
}

/// The first gym day on or after `from` (local), at the plan's time, in UTC.
fn first_session(d: &PlanData, from: NaiveDate) -> DateTime<Utc> {
    let t = NaiveTime::parse_from_str(&d.time, "%H:%M").unwrap_or(NaiveTime::from_hms_opt(17, 30, 0).unwrap());
    let mut day = from;
    for _ in 0..7 {
        if d.weekdays.contains(&day.weekday().num_days_from_sunday()) {
            break;
        }
        day += Duration::days(1);
    }
    USER_TZ.from_local_datetime(&day.and_time(t)).earliest().unwrap().with_timezone(&Utc)
}

/// Spec: gym blocks on the calendar, a "leave in 15 minutes" alert, and a
/// bag check the night before.
fn sync_schedule(conn: &Connection, plan_id: &str, d: &mut PlanData, now: DateTime<Utc>) -> Result<(), DbError> {
    let today = ids::local_today(now);
    // Start from tomorrow if today's session time has already passed.
    let mut start = first_session(d, today);
    if start <= now {
        start = first_session(d, today + Duration::days(1));
    }
    let ev = calendar::create(
        conn,
        &calendar::EventInput {
            title: "Gym".into(),
            starts_at: ids::to_iso(start),
            ends_at: Some(ids::to_iso(start + Duration::minutes(d.answers.minutes as i64))),
            all_day: false,
            rrule: Some(format!("FREQ=WEEKLY;BYDAY={}", byday(&d.weekdays))),
            item_id: Some(plan_id.to_string()),
        },
    )?;
    d.event_id = Some(ev.id);

    let notify = |text: &str| {
        let mut m = serde_json::Map::new();
        m.insert("text".into(), text.into());
        Action::Notify(m)
    };
    let leave = start - Duration::minutes(LEAVE_LEAD_MINUTES + d.drive_minutes);
    let leave_rule = Rule {
        name: "Leave for the gym".into(),
        trigger: Trigger::Time { at: Some(ids::to_iso(leave)), rrule: Some(format!("FREQ=WEEKLY;BYDAY={}", byday(&d.weekdays))) },
        conditions: vec![],
        actions: vec![notify(&format!("Leave for the gym in {LEAVE_LEAD_MINUTES} minutes."))],
        max_ladder: 2,
    };
    // Bag check: 8 PM the evening before each gym day.
    let eves: Vec<u32> = d.weekdays.iter().map(|w| (w + 6) % 7).collect();
    let mut bag_first = crate::scheduler::reminders::local_midnight(ids::local_today(start) - Duration::days(1)) + Duration::hours(BAG_CHECK_HOUR);
    if bag_first <= now {
        // That evening passed. Count from the next gym day's eve instead.
        let next = first_session(d, ids::local_today(start) + Duration::days(1));
        bag_first = crate::scheduler::reminders::local_midnight(ids::local_today(next) - Duration::days(1)) + Duration::hours(BAG_CHECK_HOUR);
    }
    let bag_rule = Rule {
        name: "Gym bag check".into(),
        trigger: Trigger::Time { at: Some(ids::to_iso(bag_first)), rrule: Some(format!("FREQ=WEEKLY;BYDAY={}", byday(&eves))) },
        conditions: vec![],
        actions: vec![notify("Gym tomorrow. Pack the bag: shoes, water, towel, headphones, lock.")],
        max_ladder: 1,
    };
    d.rule_ids = vec![rule_store::create(conn, "gym", &leave_rule)?.id, rule_store::create(conn, "gym", &bag_rule)?.id];
    Ok(())
}

fn clear_schedule(conn: &Connection, d: &PlanData) -> Result<(), DbError> {
    if let Some(e) = &d.event_id {
        let _ = calendar::archive(conn, e);
    }
    for r in &d.rule_ids {
        let _ = rule_store::delete(conn, r);
    }
    Ok(())
}

// ---------- Workouts ----------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SetRow {
    pub id: String,
    pub set_no: i64,
    pub weight_lb: Option<f64>,
    pub reps: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LastSession {
    pub date: String,
    pub sets: Vec<SetRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkoutExercise {
    pub exercise: Exercise,
    pub slot_index: usize,
    pub sets: u32,
    pub reps: u32,
    /// Auto progression's pick for today. `None` for bodyweight.
    pub suggested_weight: Option<f64>,
    /// True when the weight went up since last time.
    pub went_up: bool,
    pub last: Option<LastSession>,
    pub logged: Vec<SetRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Workout {
    pub id: String,
    pub gym_profile_id: Option<String>,
    pub gym_name: String,
    pub template_id: Option<String>,
    pub template_name: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub is_minimum: bool,
    pub exercises: Vec<WorkoutExercise>,
}

/// How much to add when every rep was hit. Dumbbells go up in 5 lb steps.
fn increment(e: &Exercise) -> f64 {
    let lower = matches!(e.pattern.as_str(), "squat" | "hinge" | "lunge" | "leg_curl" | "leg_ext" | "calf");
    let dumbbell = e.equipment.iter().any(|x| x == "dumbbell");
    if lower && !dumbbell {
        10.0
    } else {
        5.0
    }
}

/// Sets from the last finished workout that had this exercise (not counting `except`).
fn last_session(conn: &Connection, exercise_id: &str, except: &str) -> Result<Option<LastSession>, DbError> {
    let w: Option<(String, String)> = conn
        .query_row(
            "SELECT w.id, w.started_at FROM workouts w
             WHERE w.id != ?2 AND w.ended_at IS NOT NULL
               AND EXISTS (SELECT 1 FROM workout_sets s WHERE s.workout_id = w.id AND s.exercise_id = ?1)
             ORDER BY w.started_at DESC LIMIT 1",
            params![exercise_id, except],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((wid, started)) = w else { return Ok(None) };
    let date = DateTime::parse_from_rfc3339(&started)
        .map(|d| ids::local_today(d.with_timezone(&Utc)).format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    Ok(Some(LastSession { date, sets: sets_for(conn, &wid, exercise_id)? }))
}

fn sets_for(conn: &Connection, workout_id: &str, exercise_id: &str) -> Result<Vec<SetRow>, DbError> {
    let mut stmt = conn.prepare("SELECT id, set_no, weight_lb, reps FROM workout_sets WHERE workout_id = ?1 AND exercise_id = ?2 ORDER BY set_no")?;
    let rows = stmt.query_map(params![workout_id, exercise_id], |r| Ok(SetRow { id: r.get(0)?, set_no: r.get(1)?, weight_lb: r.get(2)?, reps: r.get(3)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Spec: "When you hit all your reps, the app raises the weight next time."
/// Returns (weight, went_up). Bodyweight exercises have no weight.
pub fn progression(e: &Exercise, last: Option<&LastSession>, target_sets: u32, target_reps: u32) -> (Option<f64>, bool) {
    if e.equipment.is_empty() {
        return (None, false);
    }
    let Some(last) = last else { return (None, false) };
    let top = last.sets.iter().filter_map(|s| s.weight_lb).fold(None, |m: Option<f64>, w| Some(m.map_or(w, |m| m.max(w))));
    let Some(top) = top else { return (None, false) };
    // Every planned set was done at the top weight with all its reps.
    let at_top: Vec<&SetRow> = last.sets.iter().filter(|s| s.weight_lb == Some(top)).collect();
    let all_hit = at_top.len() as u32 >= target_sets && at_top.iter().all(|s| s.reps.unwrap_or(0) >= target_reps as i64);
    if all_hit {
        (Some(top + increment(e)), true)
    } else {
        (Some(top), false)
    }
}

fn template_for<'a>(plan: &'a PlanData, id: &str) -> Option<&'a Template> {
    if id == "minimum" {
        Some(&plan.minimum)
    } else {
        plan.templates.iter().find(|t| t.id == id)
    }
}

/// The next template in the A/B rotation, after the last full workout.
pub fn next_template(conn: &Connection, plan: &PlanData) -> Result<Template, DbError> {
    let last: Option<String> = conn
        .query_row(
            "SELECT template_id FROM workouts WHERE is_minimum = 0 AND template_id IS NOT NULL AND template_id != 'checkin'
             ORDER BY started_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let n = plan.templates.len().max(1);
    let i = last.and_then(|l| plan.templates.iter().position(|t| t.id == l)).map(|i| (i + 1) % n).unwrap_or(0);
    Ok(plan.templates.get(i).cloned().unwrap_or_else(|| plan.minimum.clone()))
}

pub fn get_workout(conn: &Connection, id: &str) -> Result<Workout, DbError> {
    let (gym_id, tpl_id, started, ended, minimum): (Option<String>, Option<String>, String, Option<String>, i64) = conn
        .query_row("SELECT gym_profile_id, template_id, started_at, ended_at, is_minimum FROM workouts WHERE id = ?1", params![id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?
        .ok_or(DbError::NotFound)?;
    let gym = gym_id.as_deref().and_then(|g| profile(conn, g).ok());
    let equipment = gym.as_ref().map(|g| g.equipment.clone()).unwrap_or_default();
    let plan = current_plan(conn)?;
    let tpl = plan.as_ref().zip(tpl_id.as_deref()).and_then(|(p, t)| template_for(&p.data, t)).cloned();
    let mut exercises = Vec::new();
    if let Some(t) = &tpl {
        for (i, s) in t.slots.iter().enumerate() {
            let Some(e) = resolve(s, &equipment) else { continue };
            let last = last_session(conn, &e.id, id)?;
            let (suggested_weight, went_up) = progression(e, last.as_ref(), s.sets, s.reps);
            exercises.push(WorkoutExercise {
                exercise: e.clone(),
                slot_index: i,
                sets: s.sets,
                reps: s.reps,
                suggested_weight,
                went_up,
                last,
                logged: sets_for(conn, id, &e.id)?,
            });
        }
    }
    Ok(Workout {
        id: id.into(),
        gym_profile_id: gym_id,
        gym_name: gym.map(|g| g.name).unwrap_or_default(),
        template_name: match tpl_id.as_deref() {
            Some("checkin") => "Check-in".into(),
            _ => tpl.as_ref().map(|t| t.name.clone()).unwrap_or_default(),
        },
        template_id: tpl_id,
        started_at: started,
        ended_at: ended,
        is_minimum: minimum != 0,
        exercises,
    })
}

/// A workout started in the last 12 hours and not finished yet.
pub fn active_workout(conn: &Connection, now: DateTime<Utc>) -> Result<Option<Workout>, DbError> {
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM workouts WHERE ended_at IS NULL AND started_at >= ?1 ORDER BY started_at DESC LIMIT 1",
            params![ids::to_iso(now - Duration::hours(12))],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|i| get_workout(conn, &i)).transpose()
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StartKind {
    /// The next template in the rotation.
    Full,
    /// Spec: the 10-minute fallback. Still keeps the streak.
    Minimum,
    /// Phase 0: "I went." Any visit counts.
    CheckIn,
}

pub fn start_workout(conn: &Connection, gym_profile_id: &str, kind: StartKind, now: DateTime<Utc>) -> Result<Workout, DbError> {
    profile(conn, gym_profile_id)?;
    if let Some(w) = active_workout(conn, now)? {
        return Ok(w);
    }
    let plan = current_plan(conn)?.ok_or(DbError::Invalid("Make a plan first.".into()))?;
    let tpl_id = match kind {
        StartKind::Full => next_template(conn, &plan.data)?.id,
        StartKind::Minimum => "minimum".into(),
        StartKind::CheckIn => "checkin".into(),
    };
    let id = ids::new_id();
    conn.execute(
        "INSERT INTO workouts (id, gym_profile_id, template_id, started_at, is_minimum) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, gym_profile_id, tpl_id, ids::to_iso(now), (kind == StartKind::Minimum) as i64],
    )?;
    if kind == StartKind::CheckIn {
        return finish_workout(conn, &id, now);
    }
    get_workout(conn, &id)
}

/// Spec: "Log a set in one tap."
pub fn log_set(conn: &Connection, workout_id: &str, exercise_id: &str, weight_lb: Option<f64>, reps: Option<i64>) -> Result<Workout, DbError> {
    exercise(exercise_id).ok_or(DbError::Invalid("Unknown exercise.".into()))?;
    if matches!(weight_lb, Some(w) if !(0.0..=2000.0).contains(&w)) || matches!(reps, Some(r) if !(0..=1000).contains(&r)) {
        return Err(DbError::Invalid("Check the weight and reps.".into()));
    }
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM workout_sets WHERE workout_id = ?1 AND exercise_id = ?2",
        params![workout_id, exercise_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO workout_sets (id, workout_id, exercise_id, set_no, weight_lb, reps) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![ids::new_id(), workout_id, exercise_id, n + 1, weight_lb, reps],
    )?;
    get_workout(conn, workout_id)
}

pub fn delete_set(conn: &Connection, workout_id: &str, set_id: &str) -> Result<Workout, DbError> {
    // A logged set is the user's own entry, removed by their tap. It is
    // small and re-enterable, so no backup is needed (see DECISIONS).
    conn.execute("DELETE FROM workout_sets WHERE id = ?1 AND workout_id = ?2", params![set_id, workout_id])?;
    get_workout(conn, workout_id)
}

pub fn finish_workout(conn: &Connection, id: &str, now: DateTime<Utc>) -> Result<Workout, DbError> {
    let w = get_workout(conn, id)?;
    if w.ended_at.is_none() {
        conn.execute("UPDATE workouts SET ended_at = ?2 WHERE id = ?1", params![id, ids::to_iso(now)])?;
        rewards::award(conn, Some(id), "workout", if w.is_minimum { MINIMUM_XP } else { WORKOUT_XP })?;
        timeline::log(conn, None, "workout_done", Some(&w.template_name))?;
    }
    get_workout(conn, id)
}

/// Throws away a workout that was started by mistake (it has no sets).
pub fn discard_workout(conn: &Connection, id: &str) -> Result<(), DbError> {
    let n: i64 = conn.query_row("SELECT count(*) FROM workout_sets WHERE workout_id = ?1", params![id], |r| r.get(0))?;
    if n > 0 {
        return Err(DbError::Invalid("This workout has sets. Finish it instead.".into()));
    }
    conn.execute("DELETE FROM workouts WHERE id = ?1 AND ended_at IS NULL", params![id])?;
    Ok(())
}

// ---------- Stats ----------

/// Local dates with a finished workout (any kind, minimum and check-ins too).
fn workout_days(conn: &Connection) -> Result<Vec<NaiveDate>, DbError> {
    let mut stmt = conn.prepare("SELECT started_at FROM workouts WHERE ended_at IS NOT NULL")?;
    let rows: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut days: Vec<NaiveDate> = rows
        .iter()
        .filter_map(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| ids::local_today(d.with_timezone(&Utc)))
        .collect();
    days.sort();
    days.dedup();
    Ok(days)
}

/// Spec: minimum workouts keep the streak. The streak counts gym days in a
/// row that had any workout. Today doesn't break it until it's over.
pub fn streak(conn: &Connection, plan: &PlanData, now: DateTime<Utc>, since: NaiveDate) -> Result<u32, DbError> {
    let done = workout_days(conn)?;
    let today = ids::local_today(now);
    let mut day = today;
    let mut n = 0;
    while day >= since {
        if plan.weekdays.contains(&day.weekday().num_days_from_sunday()) {
            if done.contains(&day) {
                n += 1;
            } else if day != today {
                break;
            }
        } else if done.contains(&day) {
            // An extra visit on a rest day counts too, and never breaks it.
            n += 1;
        }
        day -= Duration::days(1);
    }
    Ok(n)
}

/// Gym days in a row (most recent first, before today) with no workout.
pub fn missed_in_row(conn: &Connection, plan: &PlanData, now: DateTime<Utc>, since: NaiveDate) -> Result<(usize, Option<NaiveDate>), DbError> {
    let done = workout_days(conn)?;
    let mut day = ids::local_today(now) - Duration::days(1);
    let mut n = 0;
    let mut latest = None;
    while day >= since {
        if plan.weekdays.contains(&day.weekday().num_days_from_sunday()) {
            if done.contains(&day) {
                break;
            }
            n += 1;
            latest.get_or_insert(day);
        }
        day -= Duration::days(1);
    }
    Ok((n, latest))
}

#[derive(Debug, Serialize)]
pub struct WeekAttendance {
    /// Sunday the week starts, `YYYY-MM-DD`.
    pub week: String,
    pub done: u32,
    pub planned: u32,
}

pub fn attendance(conn: &Connection, plan: &PlanData, now: DateTime<Utc>, weeks: i64) -> Result<Vec<WeekAttendance>, DbError> {
    let done = workout_days(conn)?;
    let today = ids::local_today(now);
    let this_week = today - Duration::days(today.weekday().num_days_from_sunday() as i64);
    Ok((0..weeks)
        .rev()
        .map(|i| {
            let start = this_week - Duration::weeks(i);
            let count = done.iter().filter(|d| **d >= start && **d < start + Duration::days(7)).count() as u32;
            WeekAttendance { week: start.format("%Y-%m-%d").to_string(), done: count, planned: plan.weekdays.len() as u32 }
        })
        .collect())
}

#[derive(Debug, Serialize)]
pub struct LiftPoint {
    pub date: String,
    pub top_weight: f64,
}

/// Top weight per session for one exercise, oldest first. For the lift chart.
pub fn lift_history(conn: &Connection, exercise_id: &str) -> Result<Vec<LiftPoint>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT w.started_at, max(s.weight_lb) FROM workout_sets s JOIN workouts w ON w.id = s.workout_id
         WHERE s.exercise_id = ?1 AND s.weight_lb IS NOT NULL AND w.ended_at IS NOT NULL
         GROUP BY w.id ORDER BY w.started_at",
    )?;
    let rows = stmt.query_map(params![exercise_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?;
    let mut out = Vec::new();
    for r in rows {
        let (t, w) = r?;
        let date = DateTime::parse_from_rfc3339(&t).map(|d| ids::local_today(d.with_timezone(&Utc)).format("%Y-%m-%d").to_string()).unwrap_or(t);
        out.push(LiftPoint { date, top_weight: w });
    }
    Ok(out)
}

/// Exercises that have logged weights, for the chart picker.
pub fn logged_exercises(conn: &Connection) -> Result<Vec<Exercise>, DbError> {
    let mut stmt = conn.prepare("SELECT DISTINCT exercise_id FROM workout_sets WHERE weight_lb IS NOT NULL")?;
    let ids: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(ids.iter().filter_map(|i| exercise(i)).cloned().collect())
}

#[derive(Debug, Serialize)]
pub struct RecentWorkout {
    pub id: String,
    pub date: String,
    pub name: String,
    pub gym_name: String,
    pub is_minimum: bool,
    pub sets: i64,
}

pub fn recent(conn: &Connection, limit: i64) -> Result<Vec<RecentWorkout>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT w.id, w.started_at, w.template_id, coalesce(g.name, ''), w.is_minimum,
                (SELECT count(*) FROM workout_sets s WHERE s.workout_id = w.id)
         FROM workouts w LEFT JOIN gym_profiles g ON g.id = w.gym_profile_id
         WHERE w.ended_at IS NOT NULL ORDER BY w.started_at DESC LIMIT ?1",
    )?;
    let plan = current_plan(conn)?;
    let rows = stmt.query_map(params![limit], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?))
    })?;
    let mut out = Vec::new();
    for r in rows {
        let (id, t, tpl, gym_name, min, sets) = r?;
        let name = match tpl.as_deref() {
            Some("checkin") => "Check-in".to_string(),
            Some(t) => plan.as_ref().and_then(|p| template_for(&p.data, t)).map(|t| t.name.clone()).unwrap_or_else(|| "Workout".into()),
            None => "Workout".into(),
        };
        let date = DateTime::parse_from_rfc3339(&t).map(|d| ids::local_today(d.with_timezone(&Utc)).format("%Y-%m-%d").to_string()).unwrap_or(t);
        out.push(RecentWorkout { id, date, name, gym_name, is_minimum: min != 0, sets });
    }
    Ok(out)
}

/// Everything the Gym screen needs in one call.
#[derive(Debug, Serialize)]
pub struct GymBoard {
    pub plan: Option<Plan>,
    pub profiles: Vec<GymProfile>,
    pub active: Option<Workout>,
    pub next_template: Option<Template>,
    pub phase0: bool,
    pub streak: u32,
    /// Spec: after 2 misses in a row, ask why.
    pub ask_missed: bool,
    pub missed: usize,
    pub checkin_due: bool,
    pub today_is_gym_day: bool,
    pub worked_out_today: bool,
    pub recent: Vec<RecentWorkout>,
}

pub fn board(conn: &Connection, now: DateTime<Utc>) -> Result<GymBoard, DbError> {
    ensure_profiles(conn)?;
    let plan = current_plan(conn)?;
    let today = ids::local_today(now);
    let mut b = GymBoard {
        profiles: profiles(conn)?,
        active: active_workout(conn, now)?,
        next_template: None,
        phase0: false,
        streak: 0,
        ask_missed: false,
        missed: 0,
        checkin_due: false,
        today_is_gym_day: false,
        worked_out_today: workout_days(conn)?.contains(&today),
        recent: recent(conn, 7)?,
        plan: None,
    };
    if let Some(p) = &plan {
        // The plan's first day (Phase 0 starts the day the plan was made).
        let created = NaiveDate::parse_from_str(&p.data.phase0_until, "%Y-%m-%d").map(|d| d - Duration::days(PHASE0_DAYS)).unwrap_or(today);
        b.next_template = Some(next_template(conn, &p.data)?);
        b.phase0 = today.format("%Y-%m-%d").to_string() < p.data.phase0_until;
        b.streak = streak(conn, &p.data, now, created)?;
        let (missed, latest) = missed_in_row(conn, &p.data, now, created)?;
        b.missed = missed;
        b.ask_missed = missed >= MISSES_BEFORE_ASK
            && latest.map(|l| l.format("%Y-%m-%d").to_string()) > p.data.missed_ack_on.clone();
        let last_check = p.data.last_checkin_on.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or(created);
        b.checkin_due = (today - last_check).num_days() >= CHECKIN_DAYS;
        b.today_is_gym_day = p.data.weekdays.contains(&today.weekday().num_days_from_sunday());
    }
    b.plan = plan;
    Ok(b)
}

/// Answers the "missed 2 in a row" question. The reason goes to the timeline.
pub fn answer_missed(conn: &Connection, reason: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    let mut plan = current_plan(conn)?.ok_or(DbError::NotFound)?;
    plan.data.missed_ack_on = Some((ids::local_today(now) - Duration::days(1)).format("%Y-%m-%d").to_string());
    save_data(conn, &plan.id, &plan.data)?;
    timeline::log(conn, Some(&plan.id), "gym_missed_reason", Some(reason))
}

/// Saves the 4-week check-in. Notes go to the timeline.
pub fn save_checkin(conn: &Connection, good: &str, bad: &str, now: DateTime<Utc>) -> Result<(), DbError> {
    let mut plan = current_plan(conn)?.ok_or(DbError::NotFound)?;
    plan.data.last_checkin_on = Some(ids::local_today(now).format("%Y-%m-%d").to_string());
    save_data(conn, &plan.id, &plan.data)?;
    timeline::log(conn, Some(&plan.id), "gym_checkin", Some(&format!("Good: {good}\nBad: {bad}")))
}

/// Line for the Today view, or `None`.
pub fn today_line(conn: &Connection, now: DateTime<Utc>) -> Result<Option<String>, DbError> {
    let Some(p) = current_plan(conn)? else { return Ok(None) };
    let today = ids::local_today(now);
    if !p.data.weekdays.contains(&today.weekday().num_days_from_sunday()) || workout_days(conn)?.contains(&today) {
        return Ok(None);
    }
    let t = NaiveTime::parse_from_str(&p.data.time, "%H:%M").map(|t| t.format("%-I:%M %p").to_string()).unwrap_or_default();
    Ok(Some(format!("Gym today at {t}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_conn;

    fn ak(m: u32, d: u32, h: u32) -> DateTime<Utc> {
        USER_TZ.with_ymd_and_hms(2026, m, d, h, 0, 0).earliest().unwrap().with_timezone(&Utc)
    }

    fn answers(c: &Connection, gym: usize) -> Answers {
        ensure_profiles(c).unwrap();
        Answers {
            goal: Goal::Muscle,
            days_per_week: 3,
            minutes: 45,
            gym_profile_id: profiles(c).unwrap()[gym].id.clone(),
            experience: Experience::New,
        }
    }

    #[test]
    fn library_loads_and_every_pattern_has_a_bodyweight_or_planet_fitness_option() {
        let lib = library();
        assert!(lib.len() > 40);
        let pf: Vec<String> = ["bench", "dumbbell", "smith", "machine", "cable"].iter().map(|s| s.to_string()).collect();
        for p in ["squat", "hinge", "lunge", "push_h", "push_v", "pull_h", "pull_v", "core", "calf", "biceps", "triceps", "cardio"] {
            assert!(resolve(&slot(p, 3, 8), &pf).is_some(), "{p}");
        }
    }

    #[test]
    fn planet_fitness_swaps_barbell_squat_for_smith() {
        let c = test_conn();
        ensure_profiles(&c).unwrap();
        let ps = profiles(&c).unwrap();
        let pf = &ps[0];
        let local = &ps[1];
        assert_eq!(resolve(&slot("squat", 3, 8), &local.equipment).unwrap().id, "barbell_back_squat");
        assert_eq!(resolve(&slot("squat", 3, 8), &pf.equipment).unwrap().id, "smith_squat");
        // A pinned barbell exercise also falls back at Planet Fitness.
        let pinned = Slot { exercise_id: Some("barbell_bench".into()), ..slot("push_h", 3, 8) };
        assert_eq!(resolve(&pinned, &pf.equipment).unwrap().id, "smith_bench");
        assert_eq!(resolve(&pinned, &local.equipment).unwrap().id, "barbell_bench");
    }

    #[test]
    fn routine_builder_makes_a_beginner_plan() {
        let c = test_conn();
        let a = answers(&c, 0);
        let p = build_plan(&a, NaiveDate::from_ymd_opt(2026, 10, 5).unwrap());
        assert_eq!(p.weekdays, vec![1, 3, 5]);
        assert_eq!(p.templates.len(), 2);
        assert_eq!(p.templates[0].slots.len(), 5);
        assert_eq!(p.templates[0].slots[0].sets, 2);
        assert_eq!(p.templates[0].slots[0].reps, 10);
        assert_eq!(p.phase0_until, "2026-10-19");
        let four = build_plan(&Answers { days_per_week: 4, ..a }, NaiveDate::from_ymd_opt(2026, 10, 5).unwrap());
        assert_eq!(four.templates[0].id, "upper");
    }

    #[test]
    fn plan_puts_gym_on_the_calendar_with_alerts() {
        let c = test_conn();
        let a = answers(&c, 0);
        let p = create_plan(&c, &a, ak(10, 5, 9)).unwrap(); // Monday 9 AM
        let ev = calendar::get(&c, p.data.event_id.as_ref().unwrap()).unwrap();
        // Monday 5:30 PM Anchorage = 01:30 UTC Tuesday.
        assert_eq!(ev.starts_at, "2026-10-06T01:30:00Z");
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO,WE,FR"));
        let rules = rule_store::list(&c).unwrap();
        assert_eq!(rules.len(), 2);
        // Changing days replaces, not adds.
        set_schedule(&c, &ScheduleInput { weekdays: vec![2, 4], time: "06:00".into(), drive_minutes: 5 }, ak(10, 5, 9)).unwrap();
        assert_eq!(rule_store::list(&c).unwrap().len(), 2);
        let occ = calendar::occurrences(&c, ak(10, 5, 0), ak(10, 12, 0)).unwrap();
        assert_eq!(occ.len(), 2);
        // A new plan archives the old one and its alerts.
        create_plan(&c, &a, ak(10, 5, 9)).unwrap();
        assert_eq!(rule_store::list(&c).unwrap().len(), 2);
    }

    #[test]
    fn auto_progression_raises_weight_only_when_all_reps_hit() {
        let e = exercise("smith_squat").unwrap();
        let row = |w: f64, r: i64| SetRow { id: String::new(), set_no: 0, weight_lb: Some(w), reps: Some(r) };
        let all = LastSession { date: String::new(), sets: vec![row(95.0, 10), row(95.0, 10)] };
        assert_eq!(progression(e, Some(&all), 2, 10), (Some(105.0), true));
        let missed = LastSession { date: String::new(), sets: vec![row(95.0, 10), row(95.0, 8)] };
        assert_eq!(progression(e, Some(&missed), 2, 10), (Some(95.0), false));
        let short = LastSession { date: String::new(), sets: vec![row(95.0, 10)] };
        assert_eq!(progression(e, Some(&short), 2, 10), (Some(95.0), false));
        let db = exercise("dumbbell_shoulder_press").unwrap();
        let d = LastSession { date: String::new(), sets: vec![row(25.0, 10), row(25.0, 10)] };
        assert_eq!(progression(db, Some(&d), 2, 10), (Some(30.0), true));
        assert_eq!(progression(exercise("push_up").unwrap(), Some(&all), 2, 10), (None, false));
    }

    #[test]
    fn log_sets_rotate_templates_and_show_last_time() {
        let c = test_conn();
        let a = answers(&c, 0);
        create_plan(&c, &a, ak(10, 5, 9)).unwrap();
        let gym = a.gym_profile_id.clone();
        let w = start_workout(&c, &gym, StartKind::Full, ak(10, 5, 17)).unwrap();
        assert_eq!(w.template_name, "Full body A");
        let squat = &w.exercises[0];
        assert_eq!(squat.exercise.id, "smith_squat");
        log_set(&c, &w.id, "smith_squat", Some(95.0), Some(10)).unwrap();
        let w = log_set(&c, &w.id, "smith_squat", Some(95.0), Some(10)).unwrap();
        assert_eq!(w.exercises[0].logged.len(), 2);
        finish_workout(&c, &w.id, ak(10, 5, 18)).unwrap();

        // Next time: template B, then A again with the weight raised.
        let b = start_workout(&c, &gym, StartKind::Full, ak(10, 7, 17)).unwrap();
        assert_eq!(b.template_name, "Full body B");
        finish_workout(&c, &b.id, ak(10, 7, 18)).unwrap();
        let a2 = start_workout(&c, &gym, StartKind::Full, ak(10, 9, 17)).unwrap();
        assert_eq!(a2.template_name, "Full body A");
        assert_eq!(a2.exercises[0].suggested_weight, Some(105.0));
        assert_eq!(a2.exercises[0].last.as_ref().unwrap().sets.len(), 2);
        // Discard only works with no sets.
        discard_workout(&c, &a2.id).unwrap();
        assert!(active_workout(&c, ak(10, 9, 17)).unwrap().is_none());
        assert_eq!(rewards::total(&c).unwrap(), 2 * WORKOUT_XP);
    }

    #[test]
    fn minimum_workouts_keep_the_streak_and_misses_ask_why() {
        let c = test_conn();
        let a = answers(&c, 0);
        create_plan(&c, &a, ak(10, 4, 9)).unwrap(); // Sunday
        let gym = a.gym_profile_id.clone();
        let since = NaiveDate::from_ymd_opt(2026, 10, 4).unwrap();
        // Mon full, Wed minimum, Fri check-in.
        let w = start_workout(&c, &gym, StartKind::Full, ak(10, 5, 17)).unwrap();
        finish_workout(&c, &w.id, ak(10, 5, 18)).unwrap();
        let m = start_workout(&c, &gym, StartKind::Minimum, ak(10, 7, 17)).unwrap();
        finish_workout(&c, &m.id, ak(10, 7, 17)).unwrap();
        start_workout(&c, &gym, StartKind::CheckIn, ak(10, 9, 17)).unwrap();
        let plan = current_plan(&c).unwrap().unwrap();
        assert_eq!(streak(&c, &plan.data, ak(10, 10, 12), since).unwrap(), 3);
        // Monday the 12th, before going: today doesn't break it.
        assert_eq!(streak(&c, &plan.data, ak(10, 12, 9), since).unwrap(), 3);
        // Miss Mon 12 and Wed 14.
        assert_eq!(missed_in_row(&c, &plan.data, ak(10, 15, 9), since).unwrap().0, 2);
        assert!(board(&c, ak(10, 15, 9)).unwrap().ask_missed);
        answer_missed(&c, "No time", ak(10, 15, 9)).unwrap();
        assert!(!board(&c, ak(10, 15, 9)).unwrap().ask_missed);
        assert_eq!(streak(&c, &plan.data, ak(10, 15, 9), since).unwrap(), 0);
        let att = attendance(&c, &plan.data, ak(10, 15, 9), 2).unwrap();
        assert_eq!(att[0].done, 3);
        assert_eq!(att[1].done, 0);
    }

    #[test]
    fn swap_and_profiles() {
        let c = test_conn();
        let a = answers(&c, 1);
        create_plan(&c, &a, ak(10, 5, 9)).unwrap();
        let p = swap_exercise(&c, "full_a", 0, Some("leg_press")).unwrap();
        assert_eq!(p.data.templates[0].slots[0].exercise_id.as_deref(), Some("leg_press"));
        assert!(swap_exercise(&c, "full_a", 0, Some("nope")).is_err());
        let g = profile_save(&c, None, "Hotel gym", &["dumbbell".into(), "laser".into()]).unwrap();
        assert_eq!(g.equipment, vec!["dumbbell"]);
        assert_eq!(profiles(&c).unwrap().len(), 3);
    }
}

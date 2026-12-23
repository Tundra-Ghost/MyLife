//! Life module commands (Phase 3).

use chrono::Utc;
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::integrations::nhtsa;
use crate::modules::life::{
    self, dashboard, habits, health, items, meals, people, rentals, travel, upkeep, vehicles, Catalog,
};
use crate::{with_db, AppState, CmdResult};

#[tauri::command]
pub fn life_catalog() -> CmdResult<Catalog> {
    Ok(life::catalog().clone())
}

#[tauri::command]
pub fn life_dashboard(state: State<AppState>) -> CmdResult<dashboard::Dashboard> {
    with_db(&state, |c| dashboard::build(c, Utc::now()))
}

#[tauri::command]
pub fn life_set_module(state: State<AppState>, module: String, on: bool) -> CmdResult<()> {
    with_db(&state, |c| life::set_module_on(c, &module, on))
}

#[tauri::command]
pub fn life_modules_off(state: State<AppState>) -> CmdResult<Vec<String>> {
    with_db(&state, life::modules_off)
}

#[tauri::command]
pub fn life_items(state: State<AppState>, module: String, kind: Option<String>, archived: Option<bool>) -> CmdResult<Vec<items::LifeItem>> {
    with_db(&state, |c| items::list(c, &module, kind.as_deref(), archived.unwrap_or(false), Utc::now()))
}

#[derive(Serialize)]
pub struct ItemDetail {
    pub item: items::LifeItem,
    pub checklist: Vec<items::Step>,
    pub upkeep: Vec<upkeep::Upkeep>,
    pub files: Vec<items::Attached>,
    pub history: Vec<items::HistoryLine>,
    pub readings: Vec<items::Reading>,
    pub spent_cents: i64,
}

#[tauri::command]
pub fn life_item(state: State<AppState>, id: String) -> CmdResult<ItemDetail> {
    with_db(&state, |c| {
        let now = Utc::now();
        let item = items::get(c, &id, now)?;
        Ok(ItemDetail {
            checklist: items::checklist(&item),
            upkeep: upkeep::for_item(c, &id, now)?,
            files: items::files(c, &id)?,
            history: items::history(c, &id)?,
            readings: items::readings(c, &id)?,
            spent_cents: upkeep::spent_on(c, &id)?,
            item,
        })
    })
}

#[tauri::command]
pub fn life_item_save(state: State<AppState>, id: Option<String>, input: items::ItemInput) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| {
        let item = items::save(c, id.as_deref(), &input, Utc::now())?;
        if item.kind == "pantry" {
            meals::check_low(c, &item)?;
        }
        Ok(item)
    })
}

#[tauri::command]
pub fn life_item_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| items::archive(c, &id, Utc::now()))
}

#[tauri::command]
pub fn life_item_restore(state: State<AppState>, id: String) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| items::restore(c, &id, Utc::now()))
}

#[tauri::command]
pub fn life_set_field(state: State<AppState>, id: String, key: String, value: Value) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| items::set_field(c, &id, &key, value, Utc::now()))
}

#[tauri::command]
pub fn life_checklist_start(state: State<AppState>, id: String, template: String) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| items::start_checklist(c, &id, &template, Utc::now()))
}

#[tauri::command]
pub fn life_checklist_edit(state: State<AppState>, id: String, op: String, index: Option<usize>, text: Option<String>) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| items::checklist_edit(c, &id, &op, index, text.as_deref(), Utc::now()))
}

#[tauri::command]
pub fn life_reading_add(state: State<AppState>, item_id: String, value: f64, on: String) -> CmdResult<items::Reading> {
    with_db(&state, |c| items::add_reading(c, &item_id, value, &on, Utc::now()))
}

#[tauri::command]
pub fn life_reading_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| items::delete_reading(c, &id))
}

#[tauri::command]
pub fn life_attach(state: State<AppState>, item_id: String, path: String) -> CmdResult<items::Attached> {
    with_db(&state, |c| items::attach(c, &item_id, &path, Utc::now()))
}

#[tauri::command]
pub fn life_detach(state: State<AppState>, file_id: String) -> CmdResult<()> {
    with_db(&state, |c| items::detach(c, &file_id))
}

#[tauri::command]
pub fn life_open_file(state: State<AppState>, file_id: String) -> CmdResult<()> {
    let path = with_db(&state, |c| items::file_path(c, &file_id))?;
    crate::integrations::util::open_path(&path)
}

#[derive(serde::Serialize)]
pub struct FileText {
    pub text: String,
    pub receipt: crate::integrations::ocr::ReceiptGuess,
}

/// Reads the text in a linked photo or scan, offline, and saves it for
/// search. Runs outside the database lock because it can take a moment.
#[tauri::command]
pub async fn life_file_read(app: tauri::AppHandle, file_id: String) -> CmdResult<FileText> {
    use crate::integrations::{ocr, with_conn};
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let path = with_conn(&state, |c| items::file_path(c, &file_id))?;
        let text = ocr::read_image(&path)?;
        if text.trim().is_empty() {
            return Err("No text found in that image.".to_string());
        }
        with_conn(&state, |c| items::set_file_text(c, &file_id, &text))?;
        let receipt = ocr::guess_receipt(&text, crate::db::ids::local_today(Utc::now()));
        Ok(FileText { text, receipt })
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- Upkeep and the library ----------

#[tauri::command]
pub fn upkeep_list(state: State<AppState>, module: Option<String>) -> CmdResult<Vec<upkeep::Upkeep>> {
    with_db(&state, |c| upkeep::list(c, module.as_deref(), Utc::now()))
}

#[tauri::command]
pub fn upkeep_save(state: State<AppState>, id: Option<String>, input: upkeep::UpkeepInput) -> CmdResult<upkeep::Upkeep> {
    with_db(&state, |c| match &id {
        Some(id) => upkeep::update(c, id, &input, Utc::now()),
        None => upkeep::create(c, &input, Utc::now()),
    })
}

#[tauri::command]
pub fn upkeep_done(state: State<AppState>, id: String, input: upkeep::DoneInput) -> CmdResult<upkeep::Upkeep> {
    with_db(&state, |c| upkeep::mark_done(c, &id, &input, Utc::now()))
}

#[tauri::command]
pub fn upkeep_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| upkeep::archive(c, &id))
}

#[tauri::command]
pub fn upkeep_confirm(state: State<AppState>, id: String) -> CmdResult<upkeep::Upkeep> {
    with_db(&state, |c| upkeep::confirm_year(c, &id, Utc::now()))
}

#[tauri::command]
pub fn upkeep_log(state: State<AppState>, id: String) -> CmdResult<Vec<upkeep::LogLine>> {
    with_db(&state, |c| upkeep::log(c, &id))
}

#[tauri::command]
pub fn library(state: State<AppState>) -> CmdResult<Vec<upkeep::LibraryGroup>> {
    with_db(&state, |c| upkeep::library(c, Utc::now()))
}

#[tauri::command]
pub fn library_enable(state: State<AppState>, template_id: String, item_id: Option<String>, last_done_on: Option<String>) -> CmdResult<Vec<upkeep::Upkeep>> {
    with_db(&state, |c| upkeep::enable_template(c, &template_id, item_id.as_deref(), last_done_on.as_deref(), Utc::now()))
}

#[tauri::command]
pub fn library_disable(state: State<AppState>, template_id: String, item_id: Option<String>) -> CmdResult<()> {
    with_db(&state, |c| upkeep::disable_template(c, &template_id, item_id.as_deref(), Utc::now()))
}

// ---------- Vehicles ----------

#[tauri::command]
pub fn vehicle_stats(state: State<AppState>, item_id: String) -> CmdResult<vehicles::VehicleStats> {
    with_db(&state, |c| vehicles::stats(c, &item_id, Utc::now()))
}

#[tauri::command]
pub fn fuel_add(state: State<AppState>, item_id: String, input: vehicles::FillInput) -> CmdResult<vehicles::Fill> {
    with_db(&state, |c| vehicles::add_fill(c, &item_id, &input, Utc::now()))
}

#[tauri::command]
pub fn fuel_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| vehicles::delete_fill(c, &id))
}

#[tauri::command]
pub async fn vin_decode(vin: String) -> CmdResult<nhtsa::Decoded> {
    tauri::async_runtime::spawn_blocking(move || nhtsa::decode_vin(&vin)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn vehicle_recalls(make: String, model: String, year: String) -> CmdResult<Vec<nhtsa::Recall>> {
    tauri::async_runtime::spawn_blocking(move || nhtsa::recalls(&make, &model, &year)).await.map_err(|e| e.to_string())?
}

// ---------- Health ----------

#[tauri::command]
pub fn meds(state: State<AppState>) -> CmdResult<Vec<health::MedStatus>> {
    with_db(&state, |c| health::meds(c, Utc::now()))
}

#[tauri::command]
pub fn dose_set(state: State<AppState>, id: String, time: String, taken: bool) -> CmdResult<()> {
    with_db(&state, |c| if taken { health::take_dose(c, &id, &time, Utc::now()) } else { health::untake_dose(c, &id, &time, Utc::now()) })
}

#[tauri::command]
pub fn med_refilled(state: State<AppState>, id: String, added: f64) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| health::refilled(c, &id, added, Utc::now()))
}

#[tauri::command]
pub fn checkins(state: State<AppState>, days: Option<i64>) -> CmdResult<health::CheckInSummary> {
    with_db(&state, |c| health::checkins(c, days.unwrap_or(14).clamp(1, 90), Utc::now()))
}

#[tauri::command]
pub fn checkin_set(state: State<AppState>, on: String, kind: String, value: Option<f64>) -> CmdResult<()> {
    with_db(&state, |c| health::set_checkin(c, &on, &kind, value))
}

// ---------- People, habits, study ----------

#[tauri::command]
pub fn people_talked(state: State<AppState>, id: String) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| people::talked_today(c, &id, Utc::now()))
}

#[tauri::command]
pub fn people_nudges(state: State<AppState>) -> CmdResult<Vec<people::Nudge>> {
    with_db(&state, |c| people::nudges(c, Utc::now()))
}

#[tauri::command]
pub fn habits_list(state: State<AppState>) -> CmdResult<Vec<habits::Habit>> {
    with_db(&state, |c| habits::list(c, Utc::now()))
}

#[tauri::command]
pub fn habit_check(state: State<AppState>, id: String, on: String, done: bool) -> CmdResult<()> {
    with_db(&state, |c| habits::check(c, &id, &on, done, Utc::now()))
}

#[tauri::command]
pub fn study_list(state: State<AppState>) -> CmdResult<Vec<habits::Study>> {
    with_db(&state, |c| habits::study(c, Utc::now()))
}

#[tauri::command]
pub fn study_log(state: State<AppState>, id: String, minutes: i64, on: String) -> CmdResult<()> {
    with_db(&state, |c| habits::log_study(c, &id, minutes, &on, Utc::now()))
}

// ---------- Meals ----------

#[tauri::command]
pub fn shopping_list(state: State<AppState>, include_done: Option<bool>) -> CmdResult<Vec<meals::ShopItem>> {
    with_db(&state, |c| meals::shopping(c, include_done.unwrap_or(true)))
}

#[tauri::command]
pub fn shop_add(state: State<AppState>, name: String, qty: Option<String>, store: Option<String>) -> CmdResult<()> {
    with_db(&state, |c| meals::add(c, &name, qty.as_deref(), store.as_deref(), None).map(|_| ()))
}

#[tauri::command]
pub fn shop_done(state: State<AppState>, id: String, done: bool) -> CmdResult<()> {
    with_db(&state, |c| meals::set_done(c, &id, done))
}

#[tauri::command]
pub fn shop_remove(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| meals::remove(c, &id))
}

#[tauri::command]
pub fn shop_clear_done(state: State<AppState>) -> CmdResult<usize> {
    with_db(&state, meals::clear_done)
}

#[tauri::command]
pub fn pantry_adjust(state: State<AppState>, id: String, delta: f64) -> CmdResult<items::LifeItem> {
    with_db(&state, |c| meals::pantry_adjust(c, &id, delta, Utc::now()))
}

#[tauri::command]
pub fn recipe_to_list(state: State<AppState>, id: String) -> CmdResult<usize> {
    with_db(&state, |c| meals::recipe_to_list(c, &id, Utc::now()))
}

#[tauri::command]
pub fn meal_plan(state: State<AppState>, start: String) -> CmdResult<Vec<meals::PlanSlot>> {
    with_db(&state, |c| meals::plan(c, &start))
}

#[tauri::command]
pub fn meal_set(state: State<AppState>, on: String, slot: String, recipe_id: Option<String>, text: Option<String>) -> CmdResult<()> {
    with_db(&state, |c| meals::set_meal(c, &on, &slot, recipe_id.as_deref(), text.as_deref()))
}

#[tauri::command]
pub fn plan_to_list(state: State<AppState>, start: String) -> CmdResult<usize> {
    with_db(&state, |c| meals::plan_to_list(c, &start, Utc::now()))
}

// ---------- Rentals and travel ----------

#[tauri::command]
pub fn rent_ledger(state: State<AppState>, tenant_id: Option<String>) -> CmdResult<Vec<rentals::RentRow>> {
    with_db(&state, |c| {
        rentals::ensure_ledger(c, Utc::now())?;
        rentals::ledger(c, tenant_id.as_deref(), Utc::now())
    })
}

#[tauri::command]
pub fn rent_paid(state: State<AppState>, id: String, paid_on: Option<String>, paid_cents: Option<i64>) -> CmdResult<()> {
    with_db(&state, |c| match (paid_on, paid_cents) {
        (Some(on), Some(cents)) => rentals::mark_paid(c, &id, &on, cents),
        _ => rentals::unmark_paid(c, &id),
    })
}

#[tauri::command]
pub fn rent_notice(state: State<AppState>, id: String) -> CmdResult<String> {
    with_db(&state, |c| rentals::late_notice(c, &id, Utc::now()))
}

#[tauri::command]
pub fn rent_years(state: State<AppState>) -> CmdResult<Vec<rentals::RentYear>> {
    with_db(&state, rentals::years)
}

#[tauri::command]
pub fn away_now(state: State<AppState>) -> CmdResult<Option<travel::Away>> {
    with_db(&state, |c| travel::away_now(c, Utc::now()))
}

/// Refreshes the search index. Called when the search box opens.
#[tauri::command]
pub fn search_prepare(state: State<AppState>) -> CmdResult<usize> {
    with_db(&state, crate::modules::search::rebuild)
}

#[tauri::command]
pub fn search(state: State<AppState>, text: String) -> CmdResult<Vec<crate::modules::search::Hit>> {
    with_db(&state, |c| crate::modules::search::search(c, &text, 20))
}

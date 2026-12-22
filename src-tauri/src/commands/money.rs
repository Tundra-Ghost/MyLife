//! Money commands. Thin wrappers: the logic lives in `modules::money`.

use chrono::Utc;
use serde::Serialize;
use tauri::State;

use crate::modules::money::accounts::{self, Account, AccountInput, BalanceChange, NetWorthPoint};
use crate::modules::money::bills::{self, Bill, BillInput};
use crate::modules::money::csv::Mapping;
use crate::modules::money::goals::{self, Goal, GoalInput, Wish, WishData};
use crate::modules::money::payoff::{Projection, Strategy};
use crate::modules::money::plan::{self, Board, WhatIf, Windfall};
use crate::modules::money::safe::{self, PayRepeat, SafeToSpend};
use crate::modules::money::subs::{self, Subscription};
use crate::modules::money::txns::{self, BudgetView, Filter, ImportResult, Preview, RentalReport, Tag, TagRule, Txn, TxnInput};
use crate::{with_db, AppState, CmdResult};

#[derive(Serialize)]
pub struct Overview {
    safe: SafeToSpend,
    accounts: Vec<Account>,
    bills: Vec<Bill>,
    net_worth: Vec<NetWorthPoint>,
    untagged: usize,
    payday: (Option<PayRepeat>, Option<String>, i64),
    saved_by_pause: i64,
}

#[tauri::command]
pub fn money_overview(state: State<AppState>) -> CmdResult<Overview> {
    with_db(&state, |c| {
        Ok(Overview {
            safe: safe::compute(c)?,
            accounts: accounts::list(c)?,
            bills: bills::list(c, Utc::now())?,
            net_worth: accounts::net_worth(c, 12)?,
            untagged: txns::list(c, &Filter { untagged: true, limit: Some(5000), ..Default::default() })?.len(),
            payday: safe::payday_settings(c)?,
            saved_by_pause: goals::saved_by_pause(c)?,
        })
    })
}

#[tauri::command]
pub fn money_set_payday(state: State<AppState>, repeat: PayRepeat, recent: String, buffer_cents: Option<i64>) -> CmdResult<()> {
    with_db(&state, |c| safe::set_payday(c, repeat, &recent, buffer_cents))
}

#[tauri::command]
pub fn account_create(state: State<AppState>, account: AccountInput) -> CmdResult<Account> {
    with_db(&state, |c| accounts::create(c, &account))
}

#[tauri::command]
pub fn account_update(state: State<AppState>, id: String, account: AccountInput) -> CmdResult<Account> {
    with_db(&state, |c| accounts::update(c, &id, &account))
}

#[tauri::command]
pub fn account_set_balance(state: State<AppState>, id: String, cents: i64) -> CmdResult<BalanceChange> {
    with_db(&state, |c| accounts::set_balance(c, &id, cents))
}

#[tauri::command]
pub fn account_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| accounts::archive(c, &id))
}

#[tauri::command]
pub fn account_history(state: State<AppState>, id: String) -> CmdResult<Vec<(String, i64)>> {
    with_db(&state, |c| accounts::history(c, &id))
}

#[tauri::command]
pub fn bill_create(state: State<AppState>, bill: BillInput) -> CmdResult<Bill> {
    with_db(&state, |c| bills::create(c, &bill))
}

#[tauri::command]
pub fn bill_update(state: State<AppState>, id: String, bill: BillInput) -> CmdResult<Bill> {
    with_db(&state, |c| bills::update(c, &id, &bill))
}

#[tauri::command]
pub fn bill_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| bills::archive(c, &id))
}

#[tauri::command]
pub fn bill_mark_paid(state: State<AppState>, id: String, due_on: String, amount_cents: Option<i64>) -> CmdResult<BalanceChange> {
    with_db(&state, |c| bills::mark_paid(c, &id, &due_on, amount_cents))
}

#[tauri::command]
pub fn bill_unmark_paid(state: State<AppState>, id: String, due_on: String) -> CmdResult<()> {
    with_db(&state, |c| bills::unmark_paid(c, &id, &due_on))
}

#[tauri::command]
pub fn txns_list(state: State<AppState>, filter: Filter) -> CmdResult<Vec<Txn>> {
    with_db(&state, |c| txns::list(c, &filter))
}

#[tauri::command]
pub fn txn_add(state: State<AppState>, txn: TxnInput) -> CmdResult<Txn> {
    with_db(&state, |c| txns::add(c, &txn))
}

#[tauri::command]
pub fn txns_tag(state: State<AppState>, ids: Vec<String>, tag: Tag) -> CmdResult<usize> {
    with_db(&state, |c| txns::tag(c, &ids, &tag))
}

#[tauri::command]
pub fn txn_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| txns::archive(c, &id))
}

#[tauri::command]
pub fn money_categories(state: State<AppState>) -> CmdResult<Vec<String>> {
    with_db(&state, txns::categories)
}

#[tauri::command]
pub fn tag_rules(state: State<AppState>) -> CmdResult<Vec<TagRule>> {
    with_db(&state, txns::rules)
}

#[tauri::command]
pub fn tag_rule_add(state: State<AppState>, pattern: String, category: Option<String>, is_rental: bool) -> CmdResult<usize> {
    with_db(&state, |c| {
        txns::add_rule(c, &pattern, category.as_deref(), is_rental)?;
        txns::apply_rules(c)
    })
}

#[tauri::command]
pub fn tag_rule_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| txns::delete_rule(c, &id))
}

/// Reads the file outside the database lock.
#[tauri::command]
pub async fn csv_preview(path: String, mapping: Option<Mapping>) -> CmdResult<Preview> {
    tauri::async_runtime::spawn_blocking(move || txns::preview(&path, mapping).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn csv_import(state: State<AppState>, path: String, account_id: String, mapping: Mapping) -> CmdResult<ImportResult> {
    with_db(&state, |c| txns::import(c, &path, &account_id, &mapping))
}

#[tauri::command]
pub fn budget_view(state: State<AppState>, month: Option<String>) -> CmdResult<BudgetView> {
    with_db(&state, |c| txns::budget_view(c, month))
}

#[tauri::command]
pub fn budget_set(state: State<AppState>, category: String, monthly_cents: Option<i64>) -> CmdResult<()> {
    with_db(&state, |c| txns::set_budget(c, &category, monthly_cents))
}

#[tauri::command]
pub fn rental_report(state: State<AppState>, year: i32) -> CmdResult<RentalReport> {
    with_db(&state, |c| txns::rental_report(c, year))
}

#[tauri::command]
pub fn rental_export(state: State<AppState>, year: i32, path: String) -> CmdResult<usize> {
    with_db(&state, |c| txns::export_rental_csv(c, year, &path))
}

#[tauri::command]
pub fn subscriptions(state: State<AppState>) -> CmdResult<Vec<Subscription>> {
    with_db(&state, subs::list)
}

#[tauri::command]
pub fn subscription_set_status(state: State<AppState>, key: String, status: String) -> CmdResult<()> {
    with_db(&state, |c| subs::set_status(c, &key, &status))
}

#[tauri::command]
pub fn debt_board(state: State<AppState>) -> CmdResult<Board> {
    with_db(&state, plan::board)
}

#[tauri::command]
pub fn debt_set_plan(state: State<AppState>, budget_cents: i64, strategy: Strategy) -> CmdResult<()> {
    with_db(&state, |c| plan::set_plan(c, budget_cents, strategy))
}

#[tauri::command]
pub fn debt_what_if(state: State<AppState>, what_if: WhatIf) -> CmdResult<Projection> {
    with_db(&state, |c| plan::what_if(c, &what_if))
}

#[tauri::command]
pub fn windfall_add(state: State<AppState>, windfall: Windfall) -> CmdResult<()> {
    with_db(&state, |c| plan::add_windfall(c, &windfall))
}

#[tauri::command]
pub fn windfall_delete(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| plan::delete_windfall(c, &id))
}

#[tauri::command]
pub fn goals_list(state: State<AppState>) -> CmdResult<Vec<Goal>> {
    with_db(&state, goals::goals)
}

#[tauri::command]
pub fn goal_save(state: State<AppState>, id: Option<String>, goal: GoalInput) -> CmdResult<Goal> {
    with_db(&state, |c| goals::save_goal(c, id.as_deref(), &goal))
}

#[tauri::command]
pub fn goal_add(state: State<AppState>, id: String, cents: i64) -> CmdResult<Goal> {
    with_db(&state, |c| goals::add_to_goal(c, &id, cents))
}

#[tauri::command]
pub fn goal_archive(state: State<AppState>, id: String) -> CmdResult<()> {
    with_db(&state, |c| goals::archive_goal(c, &id))
}

#[tauri::command]
pub fn wishes_list(state: State<AppState>) -> CmdResult<Vec<Wish>> {
    with_db(&state, goals::wishes)
}

#[tauri::command]
pub fn wish_add(state: State<AppState>, title: String, data: WishData) -> CmdResult<Wish> {
    with_db(&state, |c| goals::add_wish(c, &title, &data))
}

#[tauri::command]
pub fn wish_decide(state: State<AppState>, id: String, bought: bool) -> CmdResult<()> {
    with_db(&state, |c| goals::decide_wish(c, &id, bought))
}

// ---- Plaid ----

use crate::integrations::plaid::{self, Env, Status as PlaidStatus};

#[tauri::command]
pub fn plaid_status(state: State<AppState>) -> CmdResult<PlaidStatus> {
    with_db(&state, plaid::status)
}

#[tauri::command]
pub fn plaid_save_keys(state: State<AppState>, client_id: String, secret: String, env: Env) -> CmdResult<()> {
    let guard = state.conn.lock().map_err(|_| "App state is broken.".to_string())?;
    let c = guard.as_ref().ok_or("Locked.")?;
    plaid::save_keys(c, &client_id, &secret, env)
}

/// Opens Plaid in the browser. `update_item` reconnects a bank instead.
#[tauri::command]
pub async fn plaid_connect(app: tauri::AppHandle, update_item: Option<String>) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || plaid::begin_link(app, update_item)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn plaid_sync_now(app: tauri::AppHandle) -> CmdResult<usize> {
    use tauri::{Emitter, Manager};
    tauri::async_runtime::spawn_blocking(move || {
        let r = plaid::sync(&app.state::<AppState>());
        let _ = app.emit(crate::agent::CHANGED_EVENT, ());
        r
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn plaid_disconnect(app: tauri::AppHandle, item_id: String) -> CmdResult<()> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || plaid::disconnect(&app.state::<AppState>(), &item_id)).await.map_err(|e| e.to_string())?
}

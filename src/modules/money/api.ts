// Money. Matches src-tauri/src/commands/money.rs and modules/money/*.rs.
// All money is integer cents. APR is basis points (24.99% = 2499).
import { invoke } from "@tauri-apps/api/core";

export type Kind = "checking" | "savings" | "credit_card" | "loan" | "mortgage";
export type Strategy = "avalanche" | "snowball" | "custom";
export type Repeat = "once" | "weekly" | "biweekly" | "monthly" | "quarterly" | "yearly";
export type PayRepeat = "weekly" | "biweekly" | "semimonthly" | "monthly";

export interface DebtInfo {
  apr_bp: number;
  min_payment_cents: number;
  due_day: number;
  promo_apr_bp: number | null;
  promo_ends_on: string | null;
  start_balance_cents: number;
}

export interface Account {
  id: string;
  name: string;
  kind: Kind;
  source: string;
  institution: string | null;
  last4: string | null;
  credit_limit_cents: number | null;
  include_in_debt_free: boolean;
  balance_cents: number;
  balance_as_of: string | null;
  statement_day: number | null;
  payoff_order: number | null;
  needs_reconnect: boolean;
  debt: DebtInfo | null;
  utilization_bp: number | null;
}

export interface AccountInput {
  name: string;
  kind: Kind;
  institution?: string | null;
  last4?: string | null;
  credit_limit_cents?: number | null;
  include_in_debt_free?: boolean | null;
  balance_cents: number;
  apr_bp?: number | null;
  min_payment_cents?: number | null;
  due_day?: number | null;
  promo_apr_bp?: number | null;
  promo_ends_on?: string | null;
  statement_day?: number | null;
  payoff_order?: number | null;
}

export interface BalanceChange {
  paid_off: boolean;
  setback_weeks: number | null;
}

export interface Bill {
  id: string;
  name: string;
  amount_cents: number | null;
  account_id: string | null;
  repeat: Repeat;
  rrule: string;
  first_due_on: string;
  autopay: boolean;
  category: string | null;
  is_rental: boolean;
  debt_account_id: string | null;
  next_due_on: string | null;
  overdue: string[];
  planned_cents: number | null;
  last_paid_on: string | null;
}

export interface BillInput {
  name: string;
  amount_cents: number | null;
  account_id?: string | null;
  repeat: Repeat;
  first_due_on: string;
  autopay: boolean;
  category?: string | null;
  is_rental: boolean;
}

export interface Line {
  name: string;
  on: string;
  cents: number;
}

export interface SafeToSpend {
  ready: boolean;
  missing: string[];
  amount_cents: number;
  tight: boolean;
  text: string;
  checking_cents: number;
  as_of: string | null;
  next_payday: string | null;
  bills: Line[];
  bills_cents: number;
  unknown_amounts: string[];
  goals: Line[];
  goals_cents: number;
  buffer_cents: number;
}

export interface NetWorthPoint {
  on: string;
  assets_cents: number;
  debts_cents: number;
  net_cents: number;
}

export interface Overview {
  safe: SafeToSpend;
  accounts: Account[];
  bills: Bill[];
  net_worth: NetWorthPoint[];
  untagged: number;
  payday: [PayRepeat | null, string | null, number];
  saved_by_pause: number;
}

export interface Txn {
  id: string;
  account_id: string;
  account_name: string;
  posted_on: string;
  amount_cents: number;
  merchant: string | null;
  category: string | null;
  is_rental: boolean;
  note: string | null;
  source: string;
  pending: boolean;
}

export interface Filter {
  account_id?: string | null;
  month?: string | null;
  untagged?: boolean;
  rental?: boolean;
  category?: string | null;
  search?: string | null;
  limit?: number | null;
}

export interface TxnInput {
  account_id: string;
  posted_on: string;
  amount_cents: number;
  merchant: string | null;
  category: string | null;
  is_rental: boolean;
  note: string | null;
}

export interface Tag {
  category?: string | null;
  is_rental?: boolean | null;
  note?: string | null;
  remember?: boolean;
}

export interface TagRule {
  id: string;
  pattern: string;
  category: string | null;
  is_rental: boolean;
}

export interface Mapping {
  has_header: boolean;
  date_col: number | null;
  desc_col: number | null;
  amount_col: number | null;
  debit_col: number | null;
  credit_col: number | null;
  category_col: number | null;
  flip: boolean;
}

export interface Parsed {
  posted_on: string;
  amount_cents: number;
  merchant: string;
  category: string | null;
}

export interface Preview {
  rows: string[][];
  total_rows: number;
  mapping: Mapping;
  parsed: Parsed[];
  bad_rows: number;
}

export interface ImportResult {
  added: number;
  duplicates: number;
  bad_rows: number;
  tagged: number;
}

export interface BudgetLine {
  category: string;
  monthly_cents: number;
  spent_cents: number;
}

export interface BudgetView {
  month: string;
  lines: BudgetLine[];
  other_cents: number;
  untagged_count: number;
  income_cents: number;
}

export interface RentalReport {
  year: number;
  income_cents: number;
  expenses_cents: number;
  by_category: [string, number][];
  rows: Txn[];
}

export interface Subscription {
  key: string;
  name: string;
  cadence: "weekly" | "biweekly" | "monthly" | "quarterly" | "yearly";
  amount_cents: number;
  previous_cents: number;
  last_on: string;
  next_on: string;
  yearly_cents: number;
  charges: number;
  status: "active" | "ignored" | "cancelled";
  price_went_up: boolean;
}

export interface Payment {
  debt_id: string;
  amount_cents: number;
}

export interface MonthRow {
  month: string;
  interest_cents: number;
  paid_cents: number;
  balance_cents: number;
}

export interface Projection {
  months: number | null;
  debt_free_month: string | null;
  total_interest_cents: number;
  warning: string | null;
  first_month: Payment[];
  paid_off: { debt_id: string; month: string }[];
  rows: MonthRow[];
  months_exact: number;
}

export interface Windfall {
  id?: string;
  name: string;
  amount_cents: number;
  expected_on: string;
  account_id: string | null;
}

export interface DebtBoard {
  budget_cents: number;
  min_sum_cents: number;
  strategy: Strategy;
  projection: Projection;
  compare: { strategy: Strategy; months: number | null; debt_free_month: string | null; total_interest_cents: number }[];
  accounts: Account[];
  paid_cents: number;
  start_cents: number;
  owed_cents: number;
  promos: { account_id: string; name: string; promo_apr_bp: number; ends_on: string; days_left: number }[];
  utilization_bp: number | null;
  over_30: string[];
  windfalls: Windfall[];
}

export interface SavingsGoal {
  id: string;
  name: string;
  target_cents: number;
  saved_cents: number;
  contribution_cents: number;
  contribution_day: number | null;
  target_on: string | null;
  months_left: number | null;
}

export interface GoalInput {
  name: string;
  target_cents: number;
  saved_cents: number;
  contribution_cents: number;
  contribution_day: number | null;
  target_on: string | null;
}

export interface Wish {
  id: string;
  title: string;
  data: { price_cents?: number | null; url?: string | null; note?: string | null; decided?: string };
  created_at: string;
  ask_at: string;
  ready: boolean;
}

export const moneyApi = {
  overview: () => invoke<Overview>("money_overview"),
  setPayday: (repeat: PayRepeat, recent: string, bufferCents: number | null) =>
    invoke<void>("money_set_payday", { repeat, recent, bufferCents }),
  createAccount: (account: AccountInput) => invoke<Account>("account_create", { account }),
  updateAccount: (id: string, account: AccountInput) => invoke<Account>("account_update", { id, account }),
  setBalance: (id: string, cents: number) => invoke<BalanceChange>("account_set_balance", { id, cents }),
  archiveAccount: (id: string) => invoke<void>("account_archive", { id }),
  history: (id: string) => invoke<[string, number][]>("account_history", { id }),
  createBill: (bill: BillInput) => invoke<Bill>("bill_create", { bill }),
  updateBill: (id: string, bill: BillInput) => invoke<Bill>("bill_update", { id, bill }),
  archiveBill: (id: string) => invoke<void>("bill_archive", { id }),
  markPaid: (id: string, dueOn: string, amountCents: number | null) =>
    invoke<BalanceChange>("bill_mark_paid", { id, dueOn, amountCents }),
  unmarkPaid: (id: string, dueOn: string) => invoke<void>("bill_unmark_paid", { id, dueOn }),
  txns: (filter: Filter) => invoke<Txn[]>("txns_list", { filter }),
  addTxn: (txn: TxnInput) => invoke<Txn>("txn_add", { txn }),
  tag: (ids: string[], tag: Tag) => invoke<number>("txns_tag", { ids, tag }),
  archiveTxn: (id: string) => invoke<void>("txn_archive", { id }),
  categories: () => invoke<string[]>("money_categories"),
  rules: () => invoke<TagRule[]>("tag_rules"),
  addRule: (pattern: string, category: string | null, isRental: boolean) =>
    invoke<number>("tag_rule_add", { pattern, category, isRental }),
  deleteRule: (id: string) => invoke<void>("tag_rule_delete", { id }),
  csvPreview: (path: string, mapping: Mapping | null) => invoke<Preview>("csv_preview", { path, mapping }),
  csvImport: (path: string, accountId: string, mapping: Mapping) =>
    invoke<ImportResult>("csv_import", { path, accountId, mapping }),
  budget: (month: string | null) => invoke<BudgetView>("budget_view", { month }),
  setBudget: (category: string, monthlyCents: number | null) => invoke<void>("budget_set", { category, monthlyCents }),
  rental: (year: number) => invoke<RentalReport>("rental_report", { year }),
  rentalExport: (year: number, path: string) => invoke<number>("rental_export", { year, path }),
  subs: () => invoke<Subscription[]>("subscriptions"),
  setSubStatus: (key: string, status: string) => invoke<void>("subscription_set_status", { key, status }),
  debtBoard: () => invoke<DebtBoard>("debt_board"),
  setPlan: (budgetCents: number, strategy: Strategy) => invoke<void>("debt_set_plan", { budgetCents, strategy }),
  whatIf: (w: { extra_monthly_cents: number; lump: Windfall | null; strategy?: Strategy | null }) =>
    invoke<Projection>("debt_what_if", { whatIf: w }),
  addWindfall: (windfall: Windfall) => invoke<void>("windfall_add", { windfall: { id: "", ...windfall } }),
  deleteWindfall: (id: string) => invoke<void>("windfall_delete", { id }),
  goals: () => invoke<SavingsGoal[]>("goals_list"),
  saveGoal: (id: string | null, goal: GoalInput) => invoke<SavingsGoal>("goal_save", { id, goal }),
  addToGoal: (id: string, cents: number) => invoke<SavingsGoal>("goal_add", { id, cents }),
  archiveGoal: (id: string) => invoke<void>("goal_archive", { id }),
  wishes: () => invoke<Wish[]>("wishes_list"),
  addWish: (title: string, data: Wish["data"]) => invoke<Wish>("wish_add", { title, data }),
  decideWish: (id: string, bought: boolean) => invoke<void>("wish_decide", { id, bought }),
};

export type PlaidEnv = "sandbox" | "production";
export interface PlaidStatus {
  configured: boolean;
  env: PlaidEnv | null;
  items: { item_id: string; institution: string }[];
  link: { state: "idle" | "waiting" | "done" | "failed"; institution?: string; message?: string };
  last_sync_at: string | null;
  last_error: string | null;
}

export const plaidApi = {
  status: () => invoke<PlaidStatus>("plaid_status"),
  saveKeys: (clientId: string, secret: string, env: PlaidEnv) => invoke<void>("plaid_save_keys", { clientId, secret, env }),
  connect: (updateItem: string | null) => invoke<void>("plaid_connect", { updateItem }),
  syncNow: () => invoke<number>("plaid_sync_now"),
  disconnect: (itemId: string) => invoke<void>("plaid_disconnect", { itemId }),
};

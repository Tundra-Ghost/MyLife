// Life modules. Matches src-tauri/src/commands/life.rs.
import { invoke } from "@tauri-apps/api/core";

export type FieldKind = "text" | "longtext" | "date" | "datetime" | "number" | "money" | "phone" | "email" | "url" | "select" | "bool";

export interface FieldDef {
  key: string;
  label: string;
  kind: FieldKind;
  options: string[];
  placeholder: string | null;
  remind_days: number | null;
  remind_hours: number | null;
  yearly: boolean;
  derived: boolean;
  copy: boolean;
  checklist: string | null;
}

export interface TypeDef {
  id: string;
  name: string;
  plural: string;
  hint: string | null;
  meter: string | null;
  templates: string[];
  fields: FieldDef[];
}

export interface ModuleDef {
  id: string;
  name: string;
  blurb: string;
  private: boolean;
  types: TypeDef[];
}

export interface Template {
  id: string;
  group: string;
  module: string;
  title: string;
  every_days: number | null;
  every_meter: number | null;
  meter_unit: string | null;
  month: number | null;
  day: number | null;
  dates: [number, number][];
  lead_days: number | null;
  est_minutes: number | null;
  needs_type: string | null;
  confirm_yearly: boolean;
  source: string | null;
  note: string | null;
}

export interface ChecklistDef {
  id: string;
  name: string;
  steps: string[];
}

export interface Catalog {
  modules: ModuleDef[];
  templates: Template[];
  checklists: ChecklistDef[];
}

export type Data = Record<string, unknown>;

export interface FieldDate {
  key: string;
  label: string;
  on: string;
  days_left: number;
  soon: boolean;
}

export interface Reading {
  id: string;
  value: number;
  unit: string;
  on: string;
}

export interface LifeItem {
  id: string;
  module: string;
  type: string;
  title: string;
  status: string;
  data: Data;
  created_at: string;
  updated_at: string;
  dates: FieldDate[];
  meter: Reading | null;
  due: number;
  files: number;
}

export interface Step {
  text: string;
  done: boolean;
}

export interface Attached {
  id: string;
  path: string;
  name: string;
  created_at: string;
  /** Text read from the image, once read. */
  text: string | null;
}

export interface FileText {
  text: string;
  receipt: {
    store: string | null;
    total_cents: number | null;
    bought_on: string | null;
  };
}

const IMAGE = /\.(png|jpe?g|bmp|gif|tiff?)$/i;
export const isImage = (path: string) => IMAGE.test(path);

export interface HistoryLine {
  on: string;
  text: string;
  cost_cents: number | null;
}

export type UpkeepStatus = "overdue" | "due" | "soon" | "ok";

export interface Upkeep {
  id: string;
  item_id: string | null;
  item_title: string | null;
  module: string;
  title: string;
  template_id: string | null;
  every_days: number | null;
  every_meter: number | null;
  meter_unit: string | null;
  month: number | null;
  day: number | null;
  first_due_on: string | null;
  lead_days: number;
  last_done_on: string | null;
  last_done_meter: number | null;
  max_ladder: number;
  est_minutes: number | null;
  notes: string | null;
  source: string | null;
  needs_confirm: boolean;
  next_due_on: string | null;
  days_left: number | null;
  meter_due_at: number | null;
  meter_left: number | null;
  status: UpkeepStatus;
  schedule: string;
}

export interface UpkeepInput {
  item_id: string | null;
  module: string;
  title: string;
  every_days: number | null;
  every_meter: number | null;
  month: number | null;
  day: number | null;
  first_due_on: string | null;
  lead_days: number;
  last_done_on: string | null;
  last_done_meter: number | null;
  max_ladder: number | null;
  est_minutes: number | null;
  notes: string | null;
}

export interface DoneInput {
  on?: string | null;
  meter?: number | null;
  cost_cents?: number | null;
  note?: string | null;
}

export interface LogLine {
  id: string;
  done_on: string;
  meter: number | null;
  cost_cents: number | null;
  note: string | null;
}

export interface ItemDetail {
  item: LifeItem;
  checklist: Step[];
  upkeep: Upkeep[];
  files: Attached[];
  history: HistoryLine[];
  readings: Reading[];
  spent_cents: number;
}

export interface LibraryGroup {
  group: string;
  entries: { template: Template; on: Upkeep[] }[];
}

export interface ModuleTile {
  id: string;
  name: string;
  blurb: string;
  on: boolean;
  items: number;
  overdue: number;
  soon: number;
  line: string;
  notes: string[];
}

export interface Away {
  trip_id: string;
  title: string;
  back_on: string;
}

export interface Dashboard {
  tiles: ModuleTile[];
  away: Away | null;
  shopping: number;
}

export interface Fill {
  id: string;
  filled_on: string;
  odometer: number | null;
  gallons_milli: number;
  cost_cents: number | null;
  full_tank: boolean;
  mpg: number | null;
}

export interface VehicleStats {
  fills: Fill[];
  avg_mpg: number | null;
  fuel_cents_year: number;
  service_cents_total: number;
  miles_per_day: number | null;
}

export interface Decoded {
  year: string | null;
  make: string | null;
  model: string | null;
  trim: string | null;
  engine: string | null;
  fuel: string | null;
  drive: string | null;
}

export interface Recall {
  campaign: string;
  date: string | null;
  component: string;
  summary: string;
  remedy: string;
}

export interface MedStatus {
  id: string;
  title: string;
  dose: string | null;
  times: string[];
  pills_now: number | null;
  days_left: number | null;
  refill_soon: boolean;
  taken_today: string[];
  pharmacy: string | null;
  pharmacy_phone: string | null;
}

export interface CheckIn {
  on: string;
  sleep: number | null;
  energy: number | null;
  water: number | null;
}

export interface CheckInSummary {
  days: CheckIn[];
  energy_rested: number | null;
  energy_short: number | null;
}

export interface Nudge {
  id: string;
  title: string;
  days: number;
}

export interface Habit {
  id: string;
  title: string;
  days: string;
  goal: string | null;
  streak: number;
  done_today: boolean;
  due_today: boolean;
  week: { on: string; scheduled: boolean; done: boolean }[];
}

export interface Study {
  id: string;
  title: string;
  minutes_week: number;
  goal_minutes_week: number | null;
  minutes_total: number;
  streak: number;
}

export interface ShopItem {
  id: string;
  name: string;
  qty: string | null;
  store: string | null;
  from_item_id: string | null;
  done: boolean;
}

export interface PlanSlot {
  on: string;
  slot: string;
  recipe_id: string | null;
  recipe_title: string | null;
  text: string | null;
}

export interface RentRow {
  id: string;
  tenant_id: string;
  tenant: string;
  due_on: string;
  amount_cents: number;
  paid_on: string | null;
  paid_cents: number | null;
  days_late: number;
}

export interface RentYear {
  year: number;
  received_cents: number;
  by_tenant: [string, number][];
}

export const lifeApi = {
  catalog: () => invoke<Catalog>("life_catalog"),
  dashboard: () => invoke<Dashboard>("life_dashboard"),
  setModule: (module: string, on: boolean) => invoke<void>("life_set_module", { module, on }),
  modulesOff: () => invoke<string[]>("life_modules_off"),
  items: (module: string, kind?: string | null, archived = false) => invoke<LifeItem[]>("life_items", { module, kind: kind ?? null, archived }),
  item: (id: string) => invoke<ItemDetail>("life_item", { id }),
  save: (id: string | null, input: { module: string; type: string; title: string; data: Data }) => invoke<LifeItem>("life_item_save", { id, input }),
  archive: (id: string) => invoke<void>("life_item_archive", { id }),
  restore: (id: string) => invoke<LifeItem>("life_item_restore", { id }),
  setField: (id: string, key: string, value: unknown) => invoke<LifeItem>("life_set_field", { id, key, value }),
  checklistStart: (id: string, template: string) => invoke<LifeItem>("life_checklist_start", { id, template }),
  checklistEdit: (id: string, op: "toggle" | "add" | "remove" | "clear_done" | "reset", index?: number, text?: string) =>
    invoke<LifeItem>("life_checklist_edit", { id, op, index: index ?? null, text: text ?? null }),
  addReading: (itemId: string, value: number, on: string) => invoke<Reading>("life_reading_add", { itemId, value, on }),
  deleteReading: (id: string) => invoke<void>("life_reading_delete", { id }),
  attach: (itemId: string, path: string) => invoke<Attached>("life_attach", { itemId, path }),
  detach: (fileId: string) => invoke<void>("life_detach", { fileId }),
  openFile: (fileId: string) => invoke<void>("life_open_file", { fileId }),
  readFile: (fileId: string) => invoke<FileText>("life_file_read", { fileId }),

  upkeep: (module?: string | null) => invoke<Upkeep[]>("upkeep_list", { module: module ?? null }),
  saveUpkeep: (id: string | null, input: UpkeepInput) => invoke<Upkeep>("upkeep_save", { id, input }),
  done: (id: string, input: DoneInput = {}) => invoke<Upkeep>("upkeep_done", { id, input }),
  archiveUpkeep: (id: string) => invoke<void>("upkeep_archive", { id }),
  confirmUpkeep: (id: string) => invoke<Upkeep>("upkeep_confirm", { id }),
  upkeepLog: (id: string) => invoke<LogLine[]>("upkeep_log", { id }),
  library: () => invoke<LibraryGroup[]>("library"),
  enable: (templateId: string, itemId: string | null, lastDoneOn: string | null) => invoke<Upkeep[]>("library_enable", { templateId, itemId, lastDoneOn }),
  disable: (templateId: string, itemId: string | null) => invoke<void>("library_disable", { templateId, itemId }),

  vehicleStats: (itemId: string) => invoke<VehicleStats>("vehicle_stats", { itemId }),
  addFuel: (itemId: string, input: { filled_on: string; odometer: number | null; gallons_milli: number; cost_cents: number | null; full_tank: boolean }) =>
    invoke<Fill>("fuel_add", { itemId, input }),
  deleteFuel: (id: string) => invoke<void>("fuel_delete", { id }),
  vinDecode: (vin: string) => invoke<Decoded>("vin_decode", { vin }),
  recalls: (make: string, model: string, year: string) => invoke<Recall[]>("vehicle_recalls", { make, model, year }),

  meds: () => invoke<MedStatus[]>("meds"),
  dose: (id: string, time: string, taken: boolean) => invoke<void>("dose_set", { id, time, taken }),
  refilled: (id: string, added: number) => invoke<LifeItem>("med_refilled", { id, added }),
  checkins: (days = 14) => invoke<CheckInSummary>("checkins", { days }),
  setCheckin: (on: string, kind: "sleep" | "energy" | "water", value: number | null) => invoke<void>("checkin_set", { on, kind, value }),

  talked: (id: string) => invoke<LifeItem>("people_talked", { id }),
  nudges: () => invoke<Nudge[]>("people_nudges"),
  habits: () => invoke<Habit[]>("habits_list"),
  habitCheck: (id: string, on: string, done: boolean) => invoke<void>("habit_check", { id, on, done }),
  study: () => invoke<Study[]>("study_list"),
  logStudy: (id: string, minutes: number, on: string) => invoke<void>("study_log", { id, minutes, on }),

  shopping: () => invoke<ShopItem[]>("shopping_list", { includeDone: true }),
  shopAdd: (name: string, qty?: string | null, store?: string | null) => invoke<void>("shop_add", { name, qty: qty ?? null, store: store ?? null }),
  shopDone: (id: string, done: boolean) => invoke<void>("shop_done", { id, done }),
  shopRemove: (id: string) => invoke<void>("shop_remove", { id }),
  shopClearDone: () => invoke<number>("shop_clear_done"),
  pantryAdjust: (id: string, delta: number) => invoke<LifeItem>("pantry_adjust", { id, delta }),
  recipeToList: (id: string) => invoke<number>("recipe_to_list", { id }),
  mealPlan: (start: string) => invoke<PlanSlot[]>("meal_plan", { start }),
  setMeal: (on: string, slot: string, recipeId: string | null, text: string | null) => invoke<void>("meal_set", { on, slot, recipeId, text }),
  planToList: (start: string) => invoke<number>("plan_to_list", { start }),

  rentLedger: (tenantId?: string | null) => invoke<RentRow[]>("rent_ledger", { tenantId: tenantId ?? null }),
  rentPaid: (id: string, paidOn: string | null, paidCents: number | null) => invoke<void>("rent_paid", { id, paidOn, paidCents }),
  rentNotice: (id: string) => invoke<string>("rent_notice", { id }),
  rentYears: () => invoke<RentYear[]>("rent_years"),
  away: () => invoke<Away | null>("away_now"),
};

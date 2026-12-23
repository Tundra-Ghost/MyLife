-- 0007_life.sql
-- Phase 3: the "life" modules (home, vehicles, health, people, documents,
-- rentals, receipts, preparedness, career, meals, digital life, journal,
-- goals and habits, travel). Items live in `items` (module + type + JSON
-- data). This file adds what does not fit there.

-- Upkeep: anything that repeats. By days, by a yearly date, by a meter
-- (miles, hours), or both ("5,000 miles or 6 months, whichever first").
CREATE TABLE upkeep (
  id TEXT PRIMARY KEY,
  item_id TEXT REFERENCES items(id),      -- the car, the furnace. NULL for general jobs.
  module TEXT NOT NULL,
  title TEXT NOT NULL,
  template_id TEXT,                        -- from the reminder library, if any
  every_days INTEGER,
  every_meter REAL,
  meter_unit TEXT,
  month INTEGER, day INTEGER,              -- yearly on this local date
  first_due_on TEXT,                       -- used until it is done once
  lead_days INTEGER NOT NULL DEFAULT 0,    -- remind this many days early
  last_done_on TEXT,
  last_done_meter REAL,
  max_ladder INTEGER NOT NULL DEFAULT 2,
  est_minutes INTEGER,
  notes TEXT,
  source TEXT,                             -- where a law-based date comes from
  confirm_yearly INTEGER NOT NULL DEFAULT 0,
  confirmed_year INTEGER,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, archived_at TEXT
);
CREATE INDEX upkeep_item ON upkeep (item_id);
CREATE INDEX upkeep_module ON upkeep (module, archived_at);

CREATE TABLE upkeep_log (
  id TEXT PRIMARY KEY,
  upkeep_id TEXT NOT NULL REFERENCES upkeep(id),
  item_id TEXT,
  done_on TEXT NOT NULL,
  meter REAL,
  cost_cents INTEGER,
  note TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX upkeep_log_upkeep ON upkeep_log (upkeep_id, done_on);
CREATE INDEX upkeep_log_item ON upkeep_log (item_id, done_on);

-- One reminder per key, so the agent never raises the same alert twice.
CREATE TABLE life_alerts (key TEXT PRIMARY KEY, reminder_id TEXT, at TEXT NOT NULL);
CREATE INDEX life_alerts_reminder ON life_alerts (reminder_id);

-- Fuel fill-ups. Gallons are stored in thousandths so math stays exact.
CREATE TABLE fuel_log (
  id TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items(id),
  filled_on TEXT NOT NULL,
  odometer REAL,
  gallons_milli INTEGER NOT NULL,
  cost_cents INTEGER,
  full_tank INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL
);
CREATE INDEX fuel_log_item ON fuel_log (item_id, filled_on);

-- Daily logs: health check-ins (sleep, energy, water), study minutes,
-- med doses taken, habit checks. One row per (kind, item, day) at most.
CREATE TABLE life_logs (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,           -- sleep, energy, water, study, dose, habit
  item_id TEXT,
  on_date TEXT NOT NULL,
  value REAL NOT NULL,
  note TEXT,
  created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX life_logs_one ON life_logs (kind, COALESCE(item_id, ''), on_date, COALESCE(note, ''));
CREATE INDEX life_logs_day ON life_logs (on_date);

-- Shopping list. Items can come from the pantry or a recipe.
CREATE TABLE shopping (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  qty TEXT,
  store TEXT,
  from_item_id TEXT,
  done_at TEXT,
  created_at TEXT NOT NULL
);

-- Meal plan: one line per day and meal.
CREATE TABLE meal_plan (
  id TEXT PRIMARY KEY,
  on_date TEXT NOT NULL,
  slot TEXT NOT NULL,           -- breakfast, lunch, dinner
  recipe_id TEXT,
  text TEXT,
  created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX meal_plan_slot ON meal_plan (on_date, slot);

-- Rent owed and paid, per tenant and due date.
CREATE TABLE rent_ledger (
  id TEXT PRIMARY KEY,
  tenant_id TEXT NOT NULL REFERENCES items(id),
  due_on TEXT NOT NULL,
  amount_cents INTEGER NOT NULL,
  paid_on TEXT,
  paid_cents INTEGER,
  note TEXT,
  created_at TEXT NOT NULL,
  UNIQUE (tenant_id, due_on)
);

CREATE INDEX meters_item ON meters (item_id, read_at);
CREATE INDEX files_item ON files (item_id);

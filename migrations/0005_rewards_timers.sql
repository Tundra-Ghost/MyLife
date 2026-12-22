-- 0005_rewards_timers.sql
-- XP for finished things (spec: rewards, on by default, can be turned off).
CREATE TABLE xp_log (
  id TEXT PRIMARY KEY,
  item_id TEXT,
  source TEXT NOT NULL,          -- task, chore, workout, habit, ...
  points INTEGER NOT NULL,
  at TEXT NOT NULL
);
CREATE INDEX xp_log_at ON xp_log (at);
CREATE INDEX items_module_type ON items (module, type, status);
-- Reminders can be "timers" (washer, dryer, dishwasher) the user started.
ALTER TABLE reminders ADD COLUMN kind TEXT NOT NULL DEFAULT 'reminder';

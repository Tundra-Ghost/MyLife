-- 0006_money.sql
-- Money module (Phase 2). Adds what the spec's finance tables need to run:
-- balances for cash accounts, bill payments, budgets, tag rules,
-- savings goals, subscriptions, planned windfalls, and alert de-duplication.
-- All money is integer cents. All APRs are basis points.

-- Cash accounts (checking, savings) keep their balance here.
-- Debts (cards, loans, mortgage) keep theirs in `debts`.
ALTER TABLE accounts ADD COLUMN balance_cents INTEGER;
ALTER TABLE accounts ADD COLUMN balance_as_of TEXT;
-- Day of month the statement closes. Manual accounts get an "update the balance" reminder.
ALTER TABLE accounts ADD COLUMN statement_day INTEGER;
ALTER TABLE accounts ADD COLUMN statement_rule_id TEXT;
-- Position in a custom payoff order (1 = first).
ALTER TABLE accounts ADD COLUMN payoff_order INTEGER;
ALTER TABLE accounts ADD COLUMN plaid_item_id TEXT;
-- Set when a bank link breaks. The UI shows "Reconnect" and never hides stale balances.
ALTER TABLE accounts ADD COLUMN needs_reconnect INTEGER NOT NULL DEFAULT 0;

-- Highest balance we have seen, for the "total paid off" progress bar.
ALTER TABLE debts ADD COLUMN start_balance_cents INTEGER;

ALTER TABLE transactions ADD COLUMN note TEXT;
ALTER TABLE transactions ADD COLUMN pending INTEGER NOT NULL DEFAULT 0;
ALTER TABLE transactions ADD COLUMN source TEXT NOT NULL DEFAULT 'manual';  -- manual, csv, plaid
ALTER TABLE transactions ADD COLUMN archived_at TEXT;
CREATE INDEX transactions_account_date ON transactions (account_id, posted_on);
CREATE INDEX transactions_date ON transactions (posted_on);

-- First due date (local YYYY-MM-DD). The bill's RRULE counts from here.
ALTER TABLE bills ADD COLUMN first_due_on TEXT;
ALTER TABLE bills ADD COLUMN category TEXT;
ALTER TABLE bills ADD COLUMN is_rental INTEGER NOT NULL DEFAULT 0;
-- A card or loan payment. Its amount comes from the payoff plan.
ALTER TABLE bills ADD COLUMN debt_account_id TEXT;
ALTER TABLE bills ADD COLUMN event_id TEXT;
ALTER TABLE bills ADD COLUMN archived_at TEXT;

CREATE TABLE bill_payments (
  id TEXT PRIMARY KEY,
  bill_id TEXT NOT NULL REFERENCES bills(id),
  due_on TEXT NOT NULL,        -- the occurrence this pays, local date
  paid_on TEXT NOT NULL,
  amount_cents INTEGER,
  created_at TEXT NOT NULL,
  UNIQUE (bill_id, due_on)
);

-- Balance snapshots. Every balance change adds one, so history is kept
-- and the net worth trend can be drawn.
CREATE TABLE balance_history (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  balance_cents INTEGER NOT NULL,
  as_of TEXT NOT NULL,         -- local date
  created_at TEXT NOT NULL
);
CREATE INDEX balance_history_account ON balance_history (account_id, as_of);

CREATE TABLE budgets (
  category TEXT PRIMARY KEY,
  monthly_cents INTEGER NOT NULL,
  updated_at TEXT NOT NULL
);

-- "Anything with this text in the merchant gets this tag."
CREATE TABLE tag_rules (
  id TEXT PRIMARY KEY,
  pattern TEXT NOT NULL,
  category TEXT,
  is_rental INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL
);

CREATE TABLE savings_goals (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  target_cents INTEGER NOT NULL,
  saved_cents INTEGER NOT NULL DEFAULT 0,
  contribution_cents INTEGER NOT NULL DEFAULT 0,  -- set aside each month
  contribution_day INTEGER,                       -- day of month, 1 to 28
  target_on TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, archived_at TEXT
);

-- Detected repeat charges the user has seen, ignored, or cancelled.
CREATE TABLE subscriptions (
  merchant_key TEXT PRIMARY KEY,
  status TEXT NOT NULL DEFAULT 'active',   -- active, ignored, cancelled
  alerted_amount_cents INTEGER,            -- last price we warned about
  updated_at TEXT NOT NULL
);

-- Planned lump sums: PFD, tax refund, bonus.
CREATE TABLE windfalls (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  amount_cents INTEGER NOT NULL,
  expected_on TEXT NOT NULL,
  account_id TEXT,              -- debt to put it on; NULL = the plan's target
  created_at TEXT NOT NULL
);

-- One row per alert already raised, so each fires once.
CREATE TABLE money_alerts (
  key TEXT PRIMARY KEY,
  reminder_id TEXT,
  at TEXT NOT NULL
);

-- 0008_email.sql
-- Email (Gmail): things found in email, and threads waiting on a reply.
-- Only subject, sender, and what was pulled out are kept. Never the body.

CREATE TABLE email_finds (
  msg_id TEXT PRIMARY KEY,           -- Gmail message id
  kind TEXT NOT NULL,                -- bill, receipt, shipping, booking
  sender TEXT NOT NULL,
  subject TEXT NOT NULL,
  amount_cents INTEGER,              -- the first dollar amount, if any
  date_on TEXT,                      -- a due or event date found in the text, YYYY-MM-DD
  status TEXT NOT NULL DEFAULT 'new',-- new, added, dismissed
  found_at TEXT NOT NULL
);
CREATE INDEX email_finds_status ON email_finds(status);

CREATE TABLE email_waiting (
  thread_id TEXT PRIMARY KEY,
  subject TEXT NOT NULL,
  msg_count INTEGER NOT NULL,        -- messages in the thread when you marked it
  since TEXT NOT NULL,               -- UTC ISO
  remind_days INTEGER NOT NULL DEFAULT 3,
  done_at TEXT
);

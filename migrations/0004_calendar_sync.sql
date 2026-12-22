-- 0004_calendar_sync.sql
-- Google Calendar two-way sync: when each event last matched Google.
-- An event needs a push when updated_at is newer than synced_at.
ALTER TABLE events ADD COLUMN synced_at TEXT;
CREATE INDEX events_external_id ON events (external_id);

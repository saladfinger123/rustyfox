-- RustyFox v23 incremental migration: lightweight per-message iCalendar index for
-- same-account UID update/cancellation tracking. Populated lazily on ingest and message open;
-- no full-database scan is performed on upgrade.
CREATE TABLE IF NOT EXISTS message_calendar_events (
    message_id      TEXT PRIMARY KEY NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    account_id      TEXT NOT NULL,
    ics_uid         TEXT NOT NULL,
    recurrence_id   TEXT NOT NULL DEFAULT '',
    method          TEXT NOT NULL DEFAULT '',
    status          TEXT NOT NULL DEFAULT '',
    sequence        INTEGER NOT NULL DEFAULT 0,
    dtstamp_ts      INTEGER,
    organizer_email TEXT NOT NULL DEFAULT '',
    sender_email    TEXT NOT NULL DEFAULT '',
    summary         TEXT NOT NULL DEFAULT '',
    start_ts        INTEGER,
    indexed_at      INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_cal_events_acct_uid
    ON message_calendar_events(account_id, ics_uid, recurrence_id);

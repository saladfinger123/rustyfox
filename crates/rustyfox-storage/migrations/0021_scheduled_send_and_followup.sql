-- RustyFox v21 incremental migration: User-scheduled send & No-reply follow-up reminders.
-- Preserves existing undo-send outbox rows as schedule_kind = 'undo'.

ALTER TABLE outbox_messages ADD COLUMN schedule_kind TEXT NOT NULL DEFAULT 'undo';
ALTER TABLE outbox_messages ADD COLUMN interrupted_reason TEXT NOT NULL DEFAULT '';
ALTER TABLE outbox_messages ADD COLUMN followup_delay_secs INTEGER;
ALTER TABLE outbox_messages ADD COLUMN followup_remind_at INTEGER;

CREATE INDEX IF NOT EXISTS idx_outbox_kind_status_not_before
    ON outbox_messages(schedule_kind, status, not_before ASC);

-- Persist compose follow-up reminder selection on drafts and when moving scheduled outbox back to drafts.
ALTER TABLE drafts ADD COLUMN followup_delay_secs INTEGER;
ALTER TABLE drafts ADD COLUMN followup_remind_at INTEGER;

-- Flag auto-replies (Auto-Submitted != no, X-Autoreply) and bounces/DSN so reply detection
-- for follow-up reminders never treats automated responses as human replies.
-- -1 = legacy/unchecked (probe <=64 KiB header lazily only if matched by a reminder),
--  0 = verified non-auto-reply, 1 = verified auto-reply/bounce.
ALTER TABLE messages ADD COLUMN is_auto_reply INTEGER NOT NULL DEFAULT -1;

-- Normalized Message-ID (stripped angle brackets, trimmed, lowercased) for O(log N) lookup
-- when resolving follow-up reminder targets across Sent merges and rebuild-index.
ALTER TABLE messages ADD COLUMN rfc_message_id_norm TEXT NOT NULL DEFAULT '';

CREATE INDEX IF NOT EXISTS idx_messages_account_rfc_norm
    ON messages(account_id, rfc_message_id_norm)
    WHERE rfc_message_id_norm != '';

-- Indexed normalized reply-reference mapping (`In-Reply-To` + `References`) so follow-up
-- reply detection runs via B-tree point lookups instead of scanning all account messages.
CREATE TABLE IF NOT EXISTS message_reply_refs (
    account_id   TEXT NOT NULL,
    ref_id_norm  TEXT NOT NULL,
    message_id   TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    date_ts      INTEGER NOT NULL,
    PRIMARY KEY (account_id, ref_id_norm, message_id)
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS idx_message_reply_refs_msg
    ON message_reply_refs(message_id);

-- No-reply follow-up reminders keyed by (account_id, rfc_message_id_norm) so local Sent
-- copies merging with server Sent copies and `rebuild-index` never lose or duplicate them.
CREATE TABLE IF NOT EXISTS followup_reminders (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    rfc_message_id      TEXT NOT NULL,
    rfc_message_id_norm TEXT NOT NULL,
    message_id          TEXT,
    subject             TEXT NOT NULL DEFAULT '',
    to_addrs            TEXT NOT NULL DEFAULT '',
    sent_at             INTEGER NOT NULL,
    remind_at           INTEGER NOT NULL,
    status              TEXT NOT NULL DEFAULT 'pending',
    notified_at         INTEGER,
    replied_msg_id      TEXT,
    replied_at          INTEGER,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL,
    UNIQUE(account_id, rfc_message_id_norm)
);

CREATE INDEX IF NOT EXISTS idx_followup_status_remind_at
    ON followup_reminders(status, remind_at ASC);

CREATE INDEX IF NOT EXISTS idx_followup_account_status
    ON followup_reminders(account_id, status);

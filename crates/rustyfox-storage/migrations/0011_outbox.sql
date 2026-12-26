-- Persistent Outbox table (A2): SQLite stores delivery state & metadata only;
-- raw RFC 5322 MIME payload lives on disk under <data_dir>/Outbox/<account>/<id>.eml.
CREATE TABLE IF NOT EXISTS outbox_messages (
    id                TEXT PRIMARY KEY,
    account_id        TEXT NOT NULL,
    rfc_message_id    TEXT NOT NULL,
    subject           TEXT NOT NULL DEFAULT '',
    to_addrs          TEXT NOT NULL DEFAULT '',
    cc_addrs          TEXT NOT NULL DEFAULT '',
    bcc_addrs         TEXT NOT NULL DEFAULT '',
    eml_rel_path      TEXT NOT NULL,
    content_sha256    TEXT NOT NULL,
    status            TEXT NOT NULL,
    not_before        INTEGER NOT NULL,
    draft_id          TEXT,
    sent_message_id   TEXT,
    sent_folder_imap  TEXT,
    append_claimed_by TEXT,
    append_claimed_at INTEGER,
    attempts          INTEGER NOT NULL DEFAULT 0,
    last_error        TEXT NOT NULL DEFAULT '',
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_outbox_status_not_before
    ON outbox_messages(status, not_before ASC);

CREATE INDEX IF NOT EXISTS idx_outbox_account_status
    ON outbox_messages(account_id, status);

-- RustyFox v3 incremental migration: IMAP writeback retry queue, trusted remote-image senders, account signatures

CREATE TABLE IF NOT EXISTS imap_pending_ops (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    op_kind TEXT NOT NULL,
    src_folder_imap TEXT NOT NULL,
    target_folder_imap TEXT,
    uid INTEGER NOT NULL,
    payload_json TEXT NOT NULL DEFAULT '{}',
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_imap_pending_ops_acct
    ON imap_pending_ops(account_id, id ASC);

CREATE TABLE IF NOT EXISTS trusted_remote_senders (
    sender_addr TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS account_signatures (
    account_id TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    signature_text TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL
);

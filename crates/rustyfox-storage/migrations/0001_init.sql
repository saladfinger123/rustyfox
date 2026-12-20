-- RustyFox v1 SQLite Schema
-- Open standard `.eml` directory tree is the Single Source of Truth (SSOT).
-- SQLite holds metadata, state flags, dual-path CJK FTS5 search index, and MCP audit log.
-- Strictly IMAP + SMTP + LocalArchive (no POP3 or Tencent Exmail columns).

CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL DEFAULT 'imap',
    email TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    imap_host TEXT NOT NULL DEFAULT '',
    imap_port INTEGER NOT NULL DEFAULT 0,
    imap_tls TEXT NOT NULL DEFAULT 'implicit_tls',
    smtp_host TEXT NOT NULL DEFAULT '',
    smtp_port INTEGER NOT NULL DEFAULT 0,
    smtp_tls TEXT NOT NULL DEFAULT 'implicit_tls',
    username TEXT NOT NULL DEFAULT '',
    send_imap_id INTEGER NOT NULL DEFAULT 0,
    auto_append_sent INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    imap_name TEXT NOT NULL,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL,
    uid_validity INTEGER,
    last_uid INTEGER NOT NULL DEFAULT 0,
    unread_count INTEGER NOT NULL DEFAULT 0,
    UNIQUE(account_id, imap_name)
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    imap_uid INTEGER,
    rfc_message_id TEXT,
    in_reply_to TEXT,
    references_json TEXT NOT NULL DEFAULT '[]',
    thread_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    from_name TEXT,
    from_addr TEXT NOT NULL,
    to_addrs TEXT NOT NULL,
    cc_addrs TEXT NOT NULL DEFAULT '',
    date_ts INTEGER NOT NULL,
    snippet TEXT NOT NULL DEFAULT '',
    is_read INTEGER NOT NULL DEFAULT 0,
    is_starred INTEGER NOT NULL DEFAULT 0,
    has_attachment INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    eml_rel_path TEXT NOT NULL DEFAULT '',
    content_sha256 TEXT NOT NULL DEFAULT '',
    -- Pre-lowercased concatenated searchable text for 1-2 char CJK / short LIKE fallback
    search_norm TEXT NOT NULL DEFAULT ''
);

-- Partial unique index: online IMAP UIDs are unique per folder while offline imports leave imap_uid NULL.
CREATE UNIQUE INDEX IF NOT EXISTS idx_messages_folder_uid
    ON messages(folder_id, imap_uid) WHERE imap_uid IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_messages_acct_msgid
    ON messages(account_id, rfc_message_id) WHERE rfc_message_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_messages_dedup_fallback
    ON messages(folder_id, subject, date_ts);
CREATE INDEX IF NOT EXISTS idx_messages_folder_date
    ON messages(folder_id, date_ts DESC);
CREATE INDEX IF NOT EXISTS idx_messages_thread
    ON messages(thread_id, date_ts ASC);
CREATE INDEX IF NOT EXISTS idx_messages_unread
    ON messages(account_id, is_read, date_ts DESC);

CREATE TABLE IF NOT EXISTS message_bodies (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    text_body TEXT NOT NULL,
    html_body TEXT
);

CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    content_id TEXT,
    part_index INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS labels (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    color TEXT NOT NULL DEFAULT '#78716c'
);

CREATE TABLE IF NOT EXISTS message_labels (
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    label_id TEXT NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    PRIMARY KEY(message_id, label_id)
);

CREATE TABLE IF NOT EXISTS drafts (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    to_addrs TEXT NOT NULL DEFAULT '',
    cc_addrs TEXT NOT NULL DEFAULT '',
    bcc_addrs TEXT NOT NULL DEFAULT '',
    subject TEXT NOT NULL DEFAULT '',
    html_body TEXT NOT NULL DEFAULT '',
    text_body TEXT NOT NULL DEFAULT '',
    in_reply_to TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mcp_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL,
    transport TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    account_id TEXT,
    args_digest TEXT NOT NULL,
    allowed INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT ''
);

CREATE INDEX IF NOT EXISTS idx_mcp_audit_send_window ON mcp_audit_log(tool_name, allowed, ts DESC);

-- Trigram FTS5 virtual table for >=3 character CJK and Latin substring queries.
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    message_id UNINDEXED,
    subject,
    from_addr,
    to_addrs,
    text_body,
    attachment_names,
    tokenize = 'trigram case_sensitive 0'
);

CREATE TABLE IF NOT EXISTS account_sync_policies (
    account_id TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    policy_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

ALTER TABLE messages ADD COLUMN sync_state TEXT NOT NULL DEFAULT 'full';
ALTER TABLE attachments ADD COLUMN imap_section TEXT;
ALTER TABLE attachments ADD COLUMN is_cached INTEGER NOT NULL DEFAULT 1;

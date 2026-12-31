-- Migration 0019: Persistent folder sync divergence protection & per-message missing set.
-- Migration 0018 is already released and frozen; all Batch-2 schema additions live here.

CREATE TABLE IF NOT EXISTS folder_sync_divergences (
    folder_id TEXT PRIMARY KEY REFERENCES folders(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    local_synced_count INTEGER NOT NULL DEFAULT 0,
    missing_count INTEGER NOT NULL DEFAULT 0,
    server_count INTEGER NOT NULL DEFAULT 0,
    detected_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_folder_sync_divergences_account
    ON folder_sync_divergences(account_id);

CREATE TABLE IF NOT EXISTS folder_divergence_messages (
    folder_id TEXT NOT NULL REFERENCES folder_sync_divergences(folder_id) ON DELETE CASCADE,
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    PRIMARY KEY (folder_id, message_id)
);

CREATE INDEX IF NOT EXISTS idx_folder_divergence_messages_msg
    ON folder_divergence_messages(message_id);

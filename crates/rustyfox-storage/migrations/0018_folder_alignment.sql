-- Migration 0018: Folder alignment metadata (IMAP namespace prefix, SPECIAL-USE flag),
-- manual special-folder role overrides, persistent old->new folder ID redirects for frontend
-- localStorage reconciliation, and crash-recoverable post-commit .eml relocation queue.
ALTER TABLE accounts ADD COLUMN imap_namespace_prefix TEXT NOT NULL DEFAULT '';
ALTER TABLE folders ADD COLUMN is_special_use INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS folder_role_overrides (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (account_id, role),
    UNIQUE (account_id, folder_id)
);

CREATE TABLE IF NOT EXISTS folder_id_redirects (
    old_folder_id TEXT PRIMARY KEY,
    new_folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_folder_id_redirects_account
    ON folder_id_redirects(account_id);

CREATE TABLE IF NOT EXISTS pending_eml_relocations (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    target_folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    planned_rel_path TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_pending_eml_relocations_account
    ON pending_eml_relocations(account_id);

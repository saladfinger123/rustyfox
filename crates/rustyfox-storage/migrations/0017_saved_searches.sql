-- Migration 0017: Saved search filter presets with explicit scope preservation.
-- `account_id` and `folder_id` intentionally avoid ON DELETE SET NULL so deleting
-- an account or folder never silently widens a saved preset to search all mail.

CREATE TABLE IF NOT EXISTS saved_searches (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    query TEXT NOT NULL DEFAULT '',
    account_id TEXT,
    folder_id TEXT,
    account_label TEXT NOT NULL DEFAULT '',
    folder_label TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_saved_searches_order
    ON saved_searches(sort_order ASC, created_at ASC);

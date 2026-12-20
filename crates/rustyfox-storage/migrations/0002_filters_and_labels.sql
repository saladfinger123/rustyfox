-- RustyFox v2 incremental migration: Mail Filters & Label Lookup Indexes

CREATE INDEX IF NOT EXISTS idx_message_labels_label_id
    ON message_labels(label_id, message_id);

CREATE TABLE IF NOT EXISTS filters (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    priority INTEGER NOT NULL DEFAULT 0,
    match_mode TEXT NOT NULL DEFAULT 'all',
    account_id TEXT,
    conditions_json TEXT NOT NULL DEFAULT '[]',
    actions_json TEXT NOT NULL DEFAULT '[]',
    stop_processing INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_filters_priority
    ON filters(enabled, priority ASC, created_at ASC);

-- Migration 0013: threading reply flag, sender authentication status, and resumable maintenance tasks.
-- Deliberately DDL-only so schema upgrade never runs a full-table rethread under the migration lock.
ALTER TABLE messages ADD COLUMN subject_is_reply INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN sender_auth TEXT NOT NULL DEFAULT 'unverifiable';

CREATE INDEX IF NOT EXISTS idx_messages_acct_thread
    ON messages(account_id, thread_id);

CREATE TABLE IF NOT EXISTS maintenance_tasks (
    task_name TEXT NOT NULL,
    account_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    progress INTEGER NOT NULL DEFAULT 0,
    total INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (task_name, account_id)
);

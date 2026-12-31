-- Migration 0015: enforce ON DELETE CASCADE on maintenance_tasks.account_id and clean
-- any pre-existing orphaned account-scoped rows left behind by prior versions.
-- Note: mcp_audit_log is intentionally NOT pruned because it serves as the immutable
-- security audit trail and rolling 1-hour send rate-limit ledger.

CREATE TABLE IF NOT EXISTS maintenance_tasks_new (
    task_name TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending',
    progress INTEGER NOT NULL DEFAULT 0,
    total INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (task_name, account_id)
);

INSERT INTO maintenance_tasks_new (task_name, account_id, status, progress, total, updated_at)
SELECT m.task_name, m.account_id, m.status, m.progress, m.total, m.updated_at
FROM maintenance_tasks m
WHERE m.account_id IN (SELECT id FROM accounts);

DROP TABLE maintenance_tasks;
ALTER TABLE maintenance_tasks_new RENAME TO maintenance_tasks;

DELETE FROM outbox_messages
WHERE account_id NOT IN (SELECT id FROM accounts);

DELETE FROM filters
WHERE account_id IS NOT NULL
  AND TRIM(account_id) != ''
  AND account_id NOT IN (SELECT id FROM accounts);

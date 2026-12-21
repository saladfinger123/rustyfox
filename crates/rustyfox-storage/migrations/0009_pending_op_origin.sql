-- RustyFox v9 incremental migration (Batch 2A):
-- Link queued IMAP writebacks to local message IDs for chained offline moves/flags/hydration,
-- and mark manually fetched older messages so retention pruning preserves them.
ALTER TABLE imap_pending_ops ADD COLUMN message_id TEXT;
CREATE INDEX IF NOT EXISTS idx_imap_pending_ops_msg
    ON imap_pending_ops(message_id) WHERE message_id IS NOT NULL;
ALTER TABLE messages ADD COLUMN manually_fetched INTEGER NOT NULL DEFAULT 0;

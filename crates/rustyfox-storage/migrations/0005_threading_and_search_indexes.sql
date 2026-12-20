-- RustyFox v5 SQLite Schema Migration
-- 1. Persist pre-normalized lowercase subject (`norm_subject`) for O(log N) subject-fallback threading.
-- 2. Index `(account_id, in_reply_to)` and `(account_id, norm_subject, date_ts ASC)` to eliminate
--    O(N^2) table scans during streaming mbox imports and incremental IMAP syncs.
-- (Backfill of `norm_subject` and rowid alignment of `messages_fts` execute in `StorageStore::init`.)

ALTER TABLE messages ADD COLUMN norm_subject TEXT NOT NULL DEFAULT '';

CREATE INDEX IF NOT EXISTS idx_messages_acct_in_reply_to
    ON messages(account_id, in_reply_to) WHERE in_reply_to IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_messages_acct_norm_subject
    ON messages(account_id, norm_subject, date_ts ASC);

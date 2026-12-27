-- Migration 0014: discardable folder STATUS snapshot & CONDSTORE modseq state (B1/B2).
ALTER TABLE folders ADD COLUMN status_messages INTEGER;
ALTER TABLE folders ADD COLUMN status_uidnext INTEGER;
ALTER TABLE folders ADD COLUMN status_unseen INTEGER;
ALTER TABLE folders ADD COLUMN highest_modseq INTEGER;
ALTER TABLE folders ADD COLUMN sync_complete INTEGER NOT NULL DEFAULT 0;
ALTER TABLE folders ADD COLUMN last_full_reconcile_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE folders ADD COLUMN sync_policy_fingerprint TEXT NOT NULL DEFAULT '';

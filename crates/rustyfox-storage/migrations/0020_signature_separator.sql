-- RustyFox v20 incremental migration: Per-signature separator toggle
-- Existing signatures default to 1 (preserving legacy separator behavior);
-- newly created or imported HTML signatures set 0 explicitly.

ALTER TABLE signatures ADD COLUMN include_separator INTEGER NOT NULL DEFAULT 1;

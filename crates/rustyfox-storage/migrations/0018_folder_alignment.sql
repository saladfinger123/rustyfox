-- Migration 0018: Persist server IMAP personal namespace prefix (e.g. 'INBOX.')
-- for folder alignment and create-on-use naming.
ALTER TABLE accounts ADD COLUMN imap_namespace_prefix TEXT NOT NULL DEFAULT '';

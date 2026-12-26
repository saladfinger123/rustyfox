-- A5: Persist server-reported IMAP hierarchy delimiter (e.g. '/' or '.') per account.
ALTER TABLE accounts ADD COLUMN imap_delimiter TEXT NOT NULL DEFAULT '/';

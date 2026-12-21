-- RustyFox v6 SQLite Schema Migration
-- Add missing high-impact indexes for 100k+ message mailboxes:
-- 1. Attachments lookup/delete by message_id (avoids full scans on open/insert/delete/cascade).
-- 2. Partial unread index per folder for fast targeted unread badge updates.
-- 3. Global date ordering index for contact autocomplete & All Mail views.
-- 4. Folder + rfc_message_id index for O(log N) UID rebinding after UIDVALIDITY reset or rebuild.

CREATE INDEX IF NOT EXISTS idx_attachments_message_id
    ON attachments(message_id, part_index);

CREATE INDEX IF NOT EXISTS idx_messages_folder_unread
    ON messages(folder_id) WHERE is_read = 0;

CREATE INDEX IF NOT EXISTS idx_messages_date_desc
    ON messages(date_ts DESC);

CREATE INDEX IF NOT EXISTS idx_messages_folder_msgid
    ON messages(folder_id, rfc_message_id) WHERE rfc_message_id IS NOT NULL;

ALTER TABLE folders ADD COLUMN sync_initialized INTEGER NOT NULL DEFAULT 0;

UPDATE folders
SET sync_initialized = 1
WHERE uid_validity IS NOT NULL
   OR last_uid > 0
   OR EXISTS (SELECT 1 FROM messages m WHERE m.folder_id = folders.id);

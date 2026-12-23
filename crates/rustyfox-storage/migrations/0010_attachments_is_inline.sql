ALTER TABLE attachments ADD COLUMN is_inline INTEGER NOT NULL DEFAULT 0;

UPDATE attachments
SET is_inline = 1
WHERE content_id IS NOT NULL
  AND TRIM(content_id) != ''
  AND (
    LOWER(content_type) LIKE 'image/%'
    OR (
      (TRIM(content_type) = '' OR LOWER(content_type) = 'application/octet-stream')
      AND (
        LOWER(filename) LIKE '%.png'
        OR LOWER(filename) LIKE '%.jpg'
        OR LOWER(filename) LIKE '%.jpeg'
        OR LOWER(filename) LIKE '%.gif'
        OR LOWER(filename) LIKE '%.webp'
        OR LOWER(filename) LIKE '%.bmp'
        OR LOWER(filename) LIKE '%.svg'
        OR LOWER(filename) LIKE '%.ico'
        OR LOWER(filename) LIKE '%.tif'
        OR LOWER(filename) LIKE '%.tiff'
        OR LOWER(filename) LIKE '%.avif'
        OR LOWER(filename) LIKE '%.heic'
      )
    )
  );

UPDATE messages
SET has_attachment = CASE
  WHEN EXISTS (
    SELECT 1 FROM attachments a
    WHERE a.message_id = messages.id AND a.is_inline = 0
  ) THEN 1
  ELSE 0
END;

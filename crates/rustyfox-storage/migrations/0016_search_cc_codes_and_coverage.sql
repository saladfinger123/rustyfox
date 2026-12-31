-- Migration 0016: Add cc_addrs and bounded code_tokens to messages_fts, normalize
-- full-width alphanumerics in indexed FTS/search_norm text, and add partial index
-- on headers_only messages for fast local search coverage checks.

DROP TABLE IF EXISTS messages_fts;

CREATE VIRTUAL TABLE messages_fts USING fts5(
    message_id UNINDEXED,
    subject,
    from_addr,
    to_addrs,
    cc_addrs,
    text_body,
    attachment_names,
    code_tokens,
    tokenize = 'trigram case_sensitive 0'
);

INSERT INTO messages_fts (
    rowid,
    message_id,
    subject,
    from_addr,
    to_addrs,
    cc_addrs,
    text_body,
    attachment_names,
    code_tokens
)
SELECT
    m.rowid,
    m.id,
    rf_norm_fw(m.subject),
    rf_norm_fw(
        CASE
            WHEN m.from_name IS NOT NULL AND m.from_name != ''
                THEN m.from_name || ' ' || m.from_addr
            ELSE m.from_addr
        END
    ),
    rf_norm_fw(m.to_addrs),
    rf_norm_fw(m.cc_addrs),
    rf_norm_fw(COALESCE(b.text_body, '')),
    rf_norm_fw(
        COALESCE(
            (SELECT GROUP_CONCAT(a.filename, ' ') FROM attachments a WHERE a.message_id = m.id AND a.is_inline = 0),
            ''
        )
    ),
    rf_code_tokens(
        m.subject,
        COALESCE(b.text_body, ''),
        COALESCE(
            (SELECT GROUP_CONCAT(a.filename, ' ') FROM attachments a WHERE a.message_id = m.id AND a.is_inline = 0),
            ''
        )
    )
FROM messages m
LEFT JOIN message_bodies b ON b.message_id = m.id;

UPDATE messages
SET search_norm = rf_norm_fw(search_norm)
WHERE rf_has_fw(search_norm) = 1;

CREATE INDEX IF NOT EXISTS idx_messages_headers_only
    ON messages(account_id, folder_id) WHERE sync_state = 'headers_only';

-- RustyFox v22 incremental migration: Cached auth/OTP message classification for MCP privacy.
-- -1 = unchecked (legacy pre-v22 messages outside the 30-day backfill window),
--  0 = verified non-auth message,
--  1 = verified auth message (verification code, login link, or password-reset link).
ALTER TABLE messages ADD COLUMN is_auth_message INTEGER NOT NULL DEFAULT -1;

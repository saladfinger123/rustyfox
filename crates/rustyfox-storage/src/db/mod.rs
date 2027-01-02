use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, Months, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, params};
use rustyfox_core::model::{
    Account, AccountKind, FolderRole, MessageHeader, MessageSyncState, SenderAuthStatus, TlsMode,
};
use thiserror::Error;

use crate::eml_store::EmlStore;

mod accounts_folders;
mod calendar;
mod contacts_signatures;
mod divergence;
mod drafts_imap;
mod filters_labels;
mod followup;
mod mcp_audit;
mod messages_search;
mod outbox;

#[cfg(test)]
mod tests;

pub use accounts_folders::{
    FolderIdRedirect, FolderStats, FolderSyncSnapshot, GhostFolderMergeItem,
    GhostFolderReconcileReport, ListedServerFolder, RebuildMessageRow, ResolvedRoleFolder,
};
pub use contacts_signatures::ContactMergeStats;
pub use divergence::{
    DIVERGENCE_MASS_MISSING_MIN_COUNT, DIVERGENCE_MASS_MISSING_MIN_PERCENT,
    DIVERGENCE_SERVER_EMPTY_MIN_LOCAL, DivergenceUploadCandidate, ExpungedClassification,
    PRESERVED_LOCAL_ARCHIVE_ACCOUNT_ID, evaluate_mass_disappearance_trigger,
};
pub use drafts_imap::PendingImapOp;
pub use rustyfox_core::model::RolledBackMoveOp;
pub use filters_labels::{FilterMatchPreview, FilterRunReport};
pub use followup::{
    FollowupReconcileReport, FollowupReminder, FollowupStatus, FollowupTargetLocation,
    UpsertFollowupInput,
};
pub use mcp_audit::{AuditLogEntry, McpAuditRecord, SendSlotReservation};
pub use messages_search::PendingEmlMove;
pub use outbox::{
    MISSED_SCHEDULE_GRACE_SECS, NewOutboxMessage, OutboxMessage, OutboxScheduleKind, OutboxStatus,
};

const MIGRATION_0001: &str = include_str!("../../migrations/0001_init.sql");
const MIGRATION_0002: &str = include_str!("../../migrations/0002_filters_and_labels.sql");
const MIGRATION_0003: &str = include_str!("../../migrations/0003_phase2_sync_and_prefs.sql");
const MIGRATION_0004: &str = include_str!("../../migrations/0004_signatures_contacts_draft_atts.sql");
const MIGRATION_0005: &str = include_str!("../../migrations/0005_threading_and_search_indexes.sql");
const MIGRATION_0006: &str = include_str!("../../migrations/0006_perf_indexes.sql");
const MIGRATION_0007: &str = include_str!("../../migrations/0007_account_sync_policy.sql");
const MIGRATION_0008: &str = include_str!("../../migrations/0008_folders_sync_init.sql");
const MIGRATION_0009: &str = include_str!("../../migrations/0009_pending_op_origin.sql");
const MIGRATION_0010: &str = include_str!("../../migrations/0010_attachments_is_inline.sql");
const MIGRATION_0011: &str = include_str!("../../migrations/0011_outbox.sql");
const MIGRATION_0012: &str = include_str!("../../migrations/0012_account_delimiter.sql");
const MIGRATION_0013: &str = include_str!("../../migrations/0013_thread_rules_and_sender_auth.sql");
const MIGRATION_0014: &str = include_str!("../../migrations/0014_folder_sync_snapshot.sql");
const MIGRATION_0015: &str = include_str!("../../migrations/0015_maintenance_tasks_fk_and_orphan_cleanup.sql");
const MIGRATION_0016: &str = include_str!("../../migrations/0016_search_cc_codes_and_coverage.sql");
const MIGRATION_0017: &str = include_str!("../../migrations/0017_saved_searches.sql");
const MIGRATION_0018: &str = include_str!("../../migrations/0018_folder_alignment.sql");
const MIGRATION_0019: &str = include_str!("../../migrations/0019_sync_divergence.sql");
const MIGRATION_0020: &str = include_str!("../../migrations/0020_signature_separator.sql");
const MIGRATION_0021: &str = include_str!("../../migrations/0021_scheduled_send_and_followup.sql");
const MIGRATION_0022: &str = include_str!("../../migrations/0022_auth_message_privacy.sql");
const MIGRATION_0023: &str = include_str!("../../migrations/0023_calendar_events.sql");
const LATEST_SCHEMA_VERSION: i64 = 23;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid input: {0}")]
    InvalidInput(String),
}

pub struct StorageStore {
    pub(super) conn: Connection,
    pub(super) data_dir: Option<PathBuf>,
}

impl StorageStore {
    pub fn open_file(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let data_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf);
        let conn = Connection::open(path)?;
        Self::init(conn, data_dir)
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn, None)
    }

    fn init(conn: Connection, data_dir: Option<PathBuf>) -> Result<Self, StorageError> {
        // Override SQLite's ASCII-only built-in LOWER() with Unicode-aware lowercasing so
        // non-ASCII queries (e.g. Über/Müller, Cyrillic, Greek) match case-insensitively.
        conn.create_scalar_function(
            "lower",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| {
                let val = ctx.get_raw(0);
                match val {
                    rusqlite::types::ValueRef::Null => Ok(rusqlite::types::Value::Null),
                    rusqlite::types::ValueRef::Integer(i) => Ok(rusqlite::types::Value::Integer(i)),
                    rusqlite::types::ValueRef::Real(f) => Ok(rusqlite::types::Value::Real(f)),
                    rusqlite::types::ValueRef::Blob(b) => Ok(rusqlite::types::Value::Blob(b.to_vec())),
                    rusqlite::types::ValueRef::Text(bytes) => {
                        let s = std::str::from_utf8(bytes)
                            .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
                        Ok(rusqlite::types::Value::Text(s.to_lowercase()))
                    }
                }
            },
        )?;
        let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
            | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
        conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
            match ctx.get_raw(0) {
                rusqlite::types::ValueRef::Null => Ok(rusqlite::types::Value::Null),
                rusqlite::types::ValueRef::Integer(i) => Ok(rusqlite::types::Value::Integer(i)),
                rusqlite::types::ValueRef::Real(f) => Ok(rusqlite::types::Value::Real(f)),
                rusqlite::types::ValueRef::Blob(b) => Ok(rusqlite::types::Value::Blob(b.to_vec())),
                rusqlite::types::ValueRef::Text(bytes) => {
                    let s = std::str::from_utf8(bytes)
                        .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
                    Ok(rusqlite::types::Value::Text(
                        rustyfox_core::search::normalize_fullwidth_alnum(s),
                    ))
                }
            }
        })?;
        conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
            match ctx.get_raw(0) {
                rusqlite::types::ValueRef::Text(bytes) => {
                    let s = std::str::from_utf8(bytes)
                        .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
                    Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(s)))
                }
                _ => Ok(0i32),
            }
        })?;
        conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
            let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
            let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
            let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
            Ok(rustyfox_core::search::format_code_tokens_column(&[
                s0.as_str(),
                s1.as_str(),
                s2.as_str(),
            ]))
        })?;
        conn.create_scalar_function("rf_has_code", 2, det_utf8, |ctx| {
            let text = ctx.get::<Option<String>>(0)?.unwrap_or_default();
            let canon = ctx.get::<Option<String>>(1)?.unwrap_or_default();
            Ok(i32::from(rustyfox_core::search::text_contains_canonical_code(
                &text, &canon,
            )))
        })?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -64000;",
        )?;
        if data_dir.is_some() {
            conn.execute_batch("PRAGMA mmap_size = 268435456;")?;
        }
        let version: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
        if version < LATEST_SCHEMA_VERSION {
            conn.execute_batch("BEGIN IMMEDIATE;")?;
            let migrate = (|| -> Result<(), rusqlite::Error> {
                let cur: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
                if cur < 1 {
                    conn.execute_batch(MIGRATION_0001)?;
                    conn.execute_batch("PRAGMA user_version = 1;")?;
                }
                if cur < 2 {
                    conn.execute_batch(MIGRATION_0002)?;
                    conn.execute_batch("PRAGMA user_version = 2;")?;
                }
                if cur < 3 {
                    conn.execute_batch(MIGRATION_0003)?;
                    conn.execute_batch("PRAGMA user_version = 3;")?;
                }
                if cur < 4 {
                    conn.execute_batch(MIGRATION_0004)?;
                    // Migrate any existing non-empty legacy account_signatures rows into `signatures`.
                    let mut legacy_rows: Vec<(String, String, i64)> = Vec::new();
                    {
                        let mut stmt = conn.prepare(
                            "SELECT account_id, signature_text, updated_at FROM account_signatures WHERE TRIM(signature_text) != ''",
                        )?;
                        let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                        for row in mapped {
                            legacy_rows.push(row?);
                        }
                    }
                    for (acct_id, text_body, updated_at) in legacy_rows {
                        let sig_id = format!("sig_legacy_{acct_id}");
                        let html_body = format!(
                            "<p>{}</p>",
                            text_body
                                .replace('&', "&amp;")
                                .replace('<', "&lt;")
                                .replace('>', "&gt;")
                                .replace("\r\n", "\n")
                                .replace('\n', "<br/>")
                        );
                        conn.execute(
                            "INSERT OR IGNORE INTO signatures (
                                id, name, account_id, html_body, text_body, is_default_new, is_default_reply, updated_at
                             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 1, ?6)",
                            params![sig_id, "默认签名", acct_id, html_body, text_body, updated_at],
                        )?;
                    }
                    conn.execute_batch("PRAGMA user_version = 4;")?;
                }
                if cur < 5 {
                    conn.execute_batch(MIGRATION_0005)?;
                    let mut backfill_rows: Vec<(i64, String)> = Vec::new();
                    {
                        let mut stmt = conn
                            .prepare("SELECT rowid, subject FROM messages WHERE subject != ''")?;
                        let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                        for row in mapped {
                            let (rowid, subj): (i64, String) = row?;
                            let norm =
                                rustyfox_core::threading::normalize_subject(&subj).to_lowercase();
                            if !norm.is_empty() {
                                backfill_rows.push((rowid, norm));
                            }
                        }
                    }
                    {
                        let mut upd = conn
                            .prepare("UPDATE messages SET norm_subject = ?1 WHERE rowid = ?2")?;
                        for (rowid, norm) in backfill_rows {
                            upd.execute(params![norm, rowid])?;
                        }
                    }
                    conn.execute_batch(
                        "DELETE FROM messages_fts;
                         INSERT INTO messages_fts (
                             rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names
                         )
                         SELECT
                             m.rowid,
                             m.id,
                             m.subject,
                             CASE
                                 WHEN m.from_name IS NOT NULL AND m.from_name != ''
                                     THEN m.from_name || ' ' || m.from_addr
                                 ELSE m.from_addr
                             END,
                             m.to_addrs,
                             COALESCE(b.text_body, ''),
                             COALESCE(
                                 (SELECT GROUP_CONCAT(a.filename, ' ') FROM attachments a WHERE a.message_id = m.id),
                                 ''
                             )
                         FROM messages m
                         LEFT JOIN message_bodies b ON b.message_id = m.id;
                         PRAGMA user_version = 5;",
                    )?;
                }
                if cur < 6 {
                    conn.execute_batch(MIGRATION_0006)?;
                    conn.execute_batch("PRAGMA user_version = 6;")?;
                }
                if cur < 7 {
                    conn.execute_batch(MIGRATION_0007)?;
                    conn.execute_batch("PRAGMA user_version = 7;")?;
                }
                if cur < 8 {
                    conn.execute_batch(MIGRATION_0008)?;
                    conn.execute_batch("PRAGMA user_version = 8;")?;
                }
                if cur < 9 {
                    conn.execute_batch(MIGRATION_0009)?;
                    conn.execute_batch("PRAGMA user_version = 9;")?;
                }
                if cur < 10 {
                    conn.execute_batch(MIGRATION_0010)?;
                    conn.execute_batch("PRAGMA user_version = 10;")?;
                }
                if cur < 11 {
                    conn.execute_batch(MIGRATION_0011)?;
                    conn.execute_batch("PRAGMA user_version = 11;")?;
                }
                if cur < 12 {
                    conn.execute_batch(MIGRATION_0012)?;
                    conn.execute_batch("PRAGMA user_version = 12;")?;
                }
                if cur < 13 {
                    conn.execute_batch(MIGRATION_0013)?;
                    conn.execute_batch("PRAGMA user_version = 13;")?;
                }
                if cur < 14 {
                    conn.execute_batch(MIGRATION_0014)?;
                    conn.execute_batch("PRAGMA user_version = 14;")?;
                }
                if cur < 15 {
                    conn.execute_batch(MIGRATION_0015)?;
                    conn.execute_batch("PRAGMA user_version = 15;")?;
                }
                if cur < 16 {
                    conn.execute_batch(MIGRATION_0016)?;
                    conn.execute_batch("PRAGMA user_version = 16;")?;
                }
                if cur < 17 {
                    conn.execute_batch(MIGRATION_0017)?;
                    conn.execute_batch("PRAGMA user_version = 17;")?;
                }
                if cur < 18 {
                    conn.execute_batch(MIGRATION_0018)?;
                    conn.execute_batch("PRAGMA user_version = 18;")?;
                }
                if cur < 19 {
                    conn.execute_batch(MIGRATION_0019)?;
                    conn.execute_batch("PRAGMA user_version = 19;")?;
                }
                if cur < 20 {
                    let has_col: bool = conn
                        .prepare("PRAGMA table_info(signatures)")?
                        .query_map([], |r| r.get::<_, String>(1))?
                        .filter_map(Result::ok)
                        .any(|col| col == "include_separator");
                    if !has_col {
                        conn.execute_batch(MIGRATION_0020)?;
                    }
                    conn.execute_batch("PRAGMA user_version = 20;")?;
                }
                if cur < 21 {
                    let has_col = |table: &str, col_name: &str| -> Result<bool, rusqlite::Error> {
                        Ok(conn
                            .prepare(&format!("PRAGMA table_info({table})"))?
                            .query_map([], |r| r.get::<_, String>(1))?
                            .filter_map(Result::ok)
                            .any(|col| col == col_name))
                    };
                    if !has_col("outbox_messages", "schedule_kind")?
                        && !has_col("messages", "is_auto_reply")?
                        && !has_col("drafts", "followup_delay_secs")?
                        && !has_col("messages", "rfc_message_id_norm")?
                    {
                        conn.execute_batch(MIGRATION_0021)?;
                    } else {
                        if !has_col("outbox_messages", "schedule_kind")? {
                            conn.execute_batch(
                                "ALTER TABLE outbox_messages ADD COLUMN schedule_kind TEXT NOT NULL DEFAULT 'undo';",
                            )?;
                        }
                        if !has_col("outbox_messages", "interrupted_reason")? {
                            conn.execute_batch(
                                "ALTER TABLE outbox_messages ADD COLUMN interrupted_reason TEXT NOT NULL DEFAULT '';",
                            )?;
                        }
                        if !has_col("outbox_messages", "followup_delay_secs")? {
                            conn.execute_batch(
                                "ALTER TABLE outbox_messages ADD COLUMN followup_delay_secs INTEGER;",
                            )?;
                        }
                        if !has_col("outbox_messages", "followup_remind_at")? {
                            conn.execute_batch(
                                "ALTER TABLE outbox_messages ADD COLUMN followup_remind_at INTEGER;",
                            )?;
                        }
                        if !has_col("drafts", "followup_delay_secs")? {
                            conn.execute_batch(
                                "ALTER TABLE drafts ADD COLUMN followup_delay_secs INTEGER;",
                            )?;
                        }
                        if !has_col("drafts", "followup_remind_at")? {
                            conn.execute_batch(
                                "ALTER TABLE drafts ADD COLUMN followup_remind_at INTEGER;",
                            )?;
                        }
                        if !has_col("messages", "is_auto_reply")? {
                            conn.execute_batch(
                                "ALTER TABLE messages ADD COLUMN is_auto_reply INTEGER NOT NULL DEFAULT -1;",
                            )?;
                        }
                        if !has_col("messages", "rfc_message_id_norm")? {
                            conn.execute_batch(
                                "ALTER TABLE messages ADD COLUMN rfc_message_id_norm TEXT NOT NULL DEFAULT '';",
                            )?;
                        }
                        conn.execute_batch(
                            "CREATE INDEX IF NOT EXISTS idx_outbox_kind_status_not_before
                                ON outbox_messages(schedule_kind, status, not_before ASC);
                             CREATE INDEX IF NOT EXISTS idx_messages_account_rfc_norm
                                ON messages(account_id, rfc_message_id_norm)
                                WHERE rfc_message_id_norm != '';
                             CREATE TABLE IF NOT EXISTS message_reply_refs (
                                account_id   TEXT NOT NULL,
                                ref_id_norm  TEXT NOT NULL,
                                message_id   TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                                date_ts      INTEGER NOT NULL,
                                PRIMARY KEY (account_id, ref_id_norm, message_id)
                             ) WITHOUT ROWID;
                             CREATE INDEX IF NOT EXISTS idx_message_reply_refs_msg
                                ON message_reply_refs(message_id);
                             CREATE TABLE IF NOT EXISTS followup_reminders (
                                id                  TEXT PRIMARY KEY,
                                account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                                rfc_message_id      TEXT NOT NULL,
                                rfc_message_id_norm TEXT NOT NULL,
                                message_id          TEXT,
                                subject             TEXT NOT NULL DEFAULT '',
                                to_addrs            TEXT NOT NULL DEFAULT '',
                                sent_at             INTEGER NOT NULL,
                                remind_at           INTEGER NOT NULL,
                                status              TEXT NOT NULL DEFAULT 'pending',
                                notified_at         INTEGER,
                                replied_msg_id      TEXT,
                                replied_at          INTEGER,
                                created_at          INTEGER NOT NULL,
                                updated_at          INTEGER NOT NULL,
                                UNIQUE(account_id, rfc_message_id_norm)
                             );
                             CREATE INDEX IF NOT EXISTS idx_followup_status_remind_at
                                ON followup_reminders(status, remind_at ASC);
                             CREATE INDEX IF NOT EXISTS idx_followup_account_status
                                ON followup_reminders(account_id, status);",
                        )?;
                    }
                    // Backfill normalized Message-ID and indexed reply references ONLY for
                    // messages from the last 365 days using `idx_messages_date_desc`, streaming
                    // rows without loading them into memory. Keeps first-launch v20->v21
                    // upgrade fast and bounded even for multi-year 100k+ message archives.
                    // Older (>365d) pre-v21 messages fall back safely to indexed
                    // `idx_messages_acct_msgid` lookups; all newly ingested, re-imported, or
                    // `rebuild-index` messages are indexed unconditionally regardless of age.
                    const V21_BACKFILL_WINDOW_SECS: i64 = 365 * 86_400;
                    let cutoff_ts = chrono::Utc::now()
                        .timestamp()
                        .saturating_sub(V21_BACKFILL_WINDOW_SECS);
                    conn.execute(
                        "UPDATE messages
                         SET rfc_message_id_norm = LOWER(TRIM(TRIM(TRIM(rfc_message_id), '<>'), ' ' || char(9) || char(10) || char(13)))
                         WHERE date_ts >= ?1
                           AND rfc_message_id IS NOT NULL
                           AND TRIM(rfc_message_id) != ''
                           AND rfc_message_id_norm = ''",
                        params![cutoff_ts],
                    )?;
                    {
                        let mut sel = conn.prepare(
                            "SELECT id, account_id, in_reply_to, references_json, date_ts
                             FROM messages
                             WHERE date_ts >= ?1
                               AND (
                                   (in_reply_to IS NOT NULL AND TRIM(in_reply_to) != '')
                                   OR (references_json IS NOT NULL AND references_json != '' AND references_json != '[]')
                               )",
                        )?;
                        let mut ins_ref = conn.prepare(
                            "INSERT OR IGNORE INTO message_reply_refs (account_id, ref_id_norm, message_id, date_ts)
                             VALUES (?1, ?2, ?3, ?4)",
                        )?;
                        let mut rows = sel.query(params![cutoff_ts])?;
                        let mut seen: Vec<String> = Vec::new();
                        while let Some(r) = rows.next()? {
                            let msg_id: String = r.get(0)?;
                            let acct_id: String = r.get(1)?;
                            let in_reply_to: Option<String> = r.get(2)?;
                            let refs_json: String = r.get(3)?;
                            let date_ts: i64 = r.get(4)?;
                            seen.clear();
                            if let Some(ref irt) = in_reply_to {
                                for key in rustyfox_core::eml::extract_canonical_message_ids_from_header(irt) {
                                    if !seen.contains(&key) {
                                        seen.push(key);
                                    }
                                }
                            }
                            if !refs_json.is_empty() && refs_json != "[]" {
                                for token in serde_json::from_str::<Vec<String>>(&refs_json).unwrap_or_default() {
                                    for key in rustyfox_core::eml::extract_canonical_message_ids_from_header(&token) {
                                        if !seen.contains(&key) {
                                            seen.push(key);
                                        }
                                    }
                                }
                            }
                            for key in &seen {
                                ins_ref.execute(params![acct_id, key, msg_id, date_ts])?;
                            }
                        }
                    }
                    conn.execute_batch("PRAGMA user_version = 21;")?;
                }
                if cur < 22 {
                    let has_is_auth_col = conn
                        .prepare("PRAGMA table_info(messages)")?
                        .query_map([], |r| r.get::<_, String>(1))?
                        .filter_map(Result::ok)
                        .any(|col| col == "is_auth_message");
                    if !has_is_auth_col {
                        conn.execute_batch(MIGRATION_0022)?;
                    }
                    // Backfill ONLY messages from the last 30 days using `idx_messages_date_desc`,
                    // streaming rows so upgrading a 100k+ message archive stays well under 1 second.
                    let cutoff_ts = chrono::Utc::now()
                        .timestamp()
                        .saturating_sub(rustyfox_core::otp::AUTH_MESSAGE_HIDE_WINDOW_SECS);
                    {
                        let mut sel = conn.prepare(
                            "SELECT m.id, m.subject, b.text_body, b.html_body
                             FROM messages m
                             LEFT JOIN message_bodies b ON b.message_id = m.id
                             WHERE m.date_ts >= ?1 AND m.is_auth_message = -1",
                        )?;
                        let mut upd = conn.prepare(
                            "UPDATE messages SET is_auth_message = ?1 WHERE id = ?2",
                        )?;
                        let mut rows = sel.query(params![cutoff_ts])?;
                        while let Some(r) = rows.next()? {
                            let msg_id: String = r.get(0)?;
                            let subject: String = r.get(1)?;
                            let text_body: String = r.get::<_, Option<String>>(2)?.unwrap_or_default();
                            let html_body: Option<String> = r.get(3)?;
                            let flag = i32::from(rustyfox_core::otp::is_auth_message(
                                &subject,
                                &text_body,
                                html_body.as_deref(),
                            ));
                            upd.execute(params![flag, msg_id])?;
                        }
                    }
                    conn.execute_batch("PRAGMA user_version = 22;")?;
                }
                if cur < 23 {
                    conn.execute_batch(MIGRATION_0023)?;
                    conn.execute_batch("PRAGMA user_version = 23;")?;
                }
                Ok(())
            })();
            match migrate {
                Ok(()) => conn.execute_batch("COMMIT;")?,
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    return Err(e.into());
                }
            }
        }
        Ok(Self { conn, data_dir })
    }

    fn eml_store(&self) -> Option<EmlStore> {
        self.data_dir
            .as_ref()
            .and_then(|dir| EmlStore::new(dir).ok())
    }

    pub fn read_eml_bytes(&self, eml_rel_path: &str) -> Result<Option<Vec<u8>>, StorageError> {
        if eml_rel_path.trim().is_empty() {
            return Ok(None);
        }
        let Some(eml_store) = self.eml_store() else {
            return Ok(None);
        };
        match eml_store.read_eml(eml_rel_path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(StorageError::Io(ref e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Read ONLY the RFC 5322 header prefix of an `.eml` (capped at `max_bytes`), avoiding
    /// reading message bodies and attachments from disk.
    pub fn read_eml_header_bytes(
        &self,
        eml_rel_path: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        if eml_rel_path.trim().is_empty() {
            return Ok(None);
        }
        let Some(eml_store) = self.eml_store() else {
            return Ok(None);
        };
        match eml_store.read_eml_header(eml_rel_path, max_bytes) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(StorageError::Io(ref e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn is_autocommit(&self) -> bool {
        self.conn.is_autocommit()
    }

    pub fn begin_tx(&self) -> Result<(), StorageError> {
        self.conn.execute_batch("BEGIN IMMEDIATE;")?;
        Ok(())
    }

    pub fn commit_tx(&self) -> Result<(), StorageError> {
        self.conn.execute_batch("COMMIT;")?;
        Ok(())
    }

    pub fn rollback_tx(&self) -> Result<(), StorageError> {
        let _ = self.conn.execute_batch("ROLLBACK;");
        Ok(())
    }

    pub fn get_maintenance_task_status(
        &self,
        task_name: &str,
        account_id: &str,
    ) -> Result<Option<String>, StorageError> {
        use rusqlite::OptionalExtension;
        let mut stmt = self.conn.prepare_cached(
            "SELECT status FROM maintenance_tasks WHERE task_name = ?1 AND account_id = ?2",
        )?;
        Ok(stmt
            .query_row(params![task_name, account_id], |r| r.get::<_, String>(0))
            .optional()?)
    }

    pub fn upsert_maintenance_task(
        &self,
        task_name: &str,
        account_id: &str,
        status: &str,
        progress: i64,
        total: i64,
    ) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO maintenance_tasks (task_name, account_id, status, progress, total, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(task_name, account_id) DO UPDATE SET
                status = excluded.status,
                progress = excluded.progress,
                total = excluded.total,
                updated_at = excluded.updated_at",
            params![task_name, account_id, status, progress, total, now],
        )?;
        Ok(())
    }
}

pub(super) fn row_to_account(r: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: r.get(0)?,
        kind: str_to_kind(&r.get::<_, String>(1)?),
        email: r.get(2)?,
        display_name: r.get(3)?,
        imap_host: r.get(4)?,
        imap_port: r.get(5)?,
        imap_tls: str_to_tls(&r.get::<_, String>(6)?),
        smtp_host: r.get(7)?,
        smtp_port: r.get(8)?,
        smtp_tls: str_to_tls(&r.get::<_, String>(9)?),
        username: r.get(10)?,
        send_imap_id: r.get::<_, i32>(11)? != 0,
        auto_append_sent: r.get::<_, i32>(12)? != 0,
    })
}

pub(super) fn row_to_message_header(r: &rusqlite::Row<'_>) -> rusqlite::Result<MessageHeader> {
    let refs_raw: String = r.get(6)?;
    let references: Vec<String> = serde_json::from_str(&refs_raw).unwrap_or_default();
    Ok(MessageHeader {
        id: r.get(0)?,
        account_id: r.get(1)?,
        folder_id: r.get(2)?,
        imap_uid: r.get(3)?,
        rfc_message_id: r.get(4)?,
        in_reply_to: r.get(5)?,
        references,
        thread_id: r.get(7)?,
        subject: r.get(8)?,
        from_name: r.get(9)?,
        from_addr: r.get(10)?,
        to_addrs: r.get(11)?,
        cc_addrs: r.get(12)?,
        date_ts: r.get(13)?,
        snippet: r.get(14)?,
        is_read: r.get::<_, i32>(15)? != 0,
        is_starred: r.get::<_, i32>(16)? != 0,
        has_attachment: r.get::<_, i32>(17)? != 0,
        size_bytes: r.get::<_, i64>(18)?.max(0) as u64,
        eml_rel_path: r.get(19)?,
        content_sha256: r.get(20)?,
        sync_state: str_to_sync_state(&r.get::<_, String>(21)?),
        sender_auth: str_to_sender_auth(&r.get::<_, String>(22)?),
    })
}

pub(super) fn sender_auth_to_str(s: SenderAuthStatus) -> &'static str {
    match s {
        SenderAuthStatus::Pass => "pass",
        SenderAuthStatus::Fail => "fail",
        SenderAuthStatus::Unverifiable => "unverifiable",
    }
}

pub(super) fn str_to_sender_auth(s: &str) -> SenderAuthStatus {
    match s {
        "pass" => SenderAuthStatus::Pass,
        "fail" => SenderAuthStatus::Fail,
        _ => SenderAuthStatus::Unverifiable,
    }
}

pub(super) fn sync_state_to_str(s: MessageSyncState) -> &'static str {
    match s {
        MessageSyncState::HeadersOnly => "headers_only",
        MessageSyncState::BodyOnly => "body_only",
        MessageSyncState::Full => "full",
    }
}

pub(super) fn str_to_sync_state(s: &str) -> MessageSyncState {
    match s {
        "headers_only" => MessageSyncState::HeadersOnly,
        "body_only" => MessageSyncState::BodyOnly,
        _ => MessageSyncState::Full,
    }
}

pub(super) fn like_contains(term: &str) -> String {
    let escaped = rustyfox_core::search::normalize_fullwidth_alnum(term)
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub(super) fn like_suffix(ext: &str) -> String {
    let escaped = ext
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%.{escaped}")
}

fn relative_cutoff_ts(spec: &str, now: DateTime<Local>) -> Option<i64> {
    let (n, unit) = rustyfox_core::search::parse_relative_date_spec(spec)?;
    match unit {
        'd' => Some(now.timestamp().saturating_sub(i64::from(n) * 86_400)),
        'w' => Some(now.timestamp().saturating_sub(i64::from(n) * 7 * 86_400)),
        'm' => now
            .checked_sub_months(Months::new(n))
            .map(|dt| dt.timestamp())
            .or_else(|| Some(now.timestamp().saturating_sub(i64::from(n) * 30 * 86_400))),
        'y' => now
            .checked_sub_months(Months::new(n.saturating_mul(12)))
            .map(|dt| dt.timestamp())
            .or_else(|| Some(now.timestamp().saturating_sub(i64::from(n) * 365 * 86_400))),
        _ => None,
    }
}

/// Resolve an `after:` date condition (either `YYYY-MM-DD` or relative `<n><d|w|m|y>`) to
/// `(timestamp, is_inclusive)` (`>=`).
pub(super) fn resolve_after_date_ts(val: &str, now: DateTime<Local>) -> Option<i64> {
    if let Some(ts) = relative_cutoff_ts(val, now) {
        return Some(ts);
    }
    iso_date_start_ts(val)
}

/// Resolve a `before:` date condition (either `YYYY-MM-DD` or relative `<n><d|w|m|y>`) to
/// `(timestamp, inclusive)`:
/// - ISO date `YYYY-MM-DD`: `<=` end of that local day (`23:59:59`).
/// - Relative date (e.g. `7d`): strictly `<` cutoff (`now - 7d`), complementing `after:7d` (`>=`).
pub(super) fn resolve_before_date_ts(val: &str, now: DateTime<Local>) -> Option<(i64, bool)> {
    if let Some(ts) = relative_cutoff_ts(val, now) {
        return Some((ts, false));
    }
    iso_date_end_ts(val).map(|ts| (ts, true))
}

pub(super) fn iso_date_start_ts_in_tz<Tz: TimeZone>(iso: &str, tz: &Tz) -> Option<i64> {
    let d = NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok()?;
    let naive = d.and_hms_opt(0, 0, 0)?;
    tz.from_local_datetime(&naive)
        .earliest()
        .or_else(|| tz.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp())
        .or_else(|| Some(Utc.from_utc_datetime(&naive).timestamp()))
}

pub(super) fn iso_date_end_ts_in_tz<Tz: TimeZone>(iso: &str, tz: &Tz) -> Option<i64> {
    let d = NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok()?;
    let naive = d.and_hms_opt(23, 59, 59)?;
    tz.from_local_datetime(&naive)
        .latest()
        .or_else(|| tz.from_local_datetime(&naive).earliest())
        .map(|dt| dt.timestamp())
        .or_else(|| Some(Utc.from_utc_datetime(&naive).timestamp()))
}

pub(super) fn iso_date_start_ts(iso: &str) -> Option<i64> {
    iso_date_start_ts_in_tz(iso, &Local)
}

pub(super) fn iso_date_end_ts(iso: &str) -> Option<i64> {
    iso_date_end_ts_in_tz(iso, &Local)
}

pub(super) fn kind_to_str(k: AccountKind) -> &'static str {
    match k {
        AccountKind::Imap => "imap",
        AccountKind::LocalArchive => "local_archive",
    }
}

pub(super) fn str_to_kind(s: &str) -> AccountKind {
    match s {
        "local_archive" => AccountKind::LocalArchive,
        _ => AccountKind::Imap,
    }
}

pub(super) fn tls_to_str(t: TlsMode) -> &'static str {
    match t {
        TlsMode::ImplicitTls => "implicit_tls",
        TlsMode::StartTls => "start_tls",
    }
}

pub(super) fn str_to_tls(s: &str) -> TlsMode {
    match s {
        "start_tls" => TlsMode::StartTls,
        _ => TlsMode::ImplicitTls,
    }
}

pub(super) fn role_to_str(r: FolderRole) -> &'static str {
    match r {
        FolderRole::Inbox => "inbox",
        FolderRole::Sent => "sent",
        FolderRole::Drafts => "drafts",
        FolderRole::Trash => "trash",
        FolderRole::Junk => "junk",
        FolderRole::Archive => "archive",
        FolderRole::Custom => "custom",
    }
}

pub(super) fn str_to_role(s: &str) -> FolderRole {
    match s {
        "inbox" => FolderRole::Inbox,
        "sent" => FolderRole::Sent,
        "drafts" => FolderRole::Drafts,
        "trash" => FolderRole::Trash,
        "junk" => FolderRole::Junk,
        "archive" => FolderRole::Archive,
        _ => FolderRole::Custom,
    }
}

pub(super) fn extract_email_pairs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for segment in raw.split([',', ';']) {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        if let (Some(lt), Some(gt)) = (seg.rfind('<'), seg.rfind('>'))
            && lt < gt
        {
            let email = seg[lt + 1..gt].trim().to_lowercase();
            let name = seg[..lt].trim().trim_matches('"').trim().to_string();
            if email.contains('@') && !email.contains(char::is_whitespace) {
                out.push((name, email));
            }
        } else {
            let email = seg.trim_matches(['"', '<', '>']).trim().to_lowercase();
            if email.contains('@') && !email.contains(char::is_whitespace) {
                out.push((String::new(), email));
            }
        }
    }
    out
}

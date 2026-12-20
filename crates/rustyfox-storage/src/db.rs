use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, params, types::Value};
use rustyfox_core::{
    filters::{
        FilterAction, FilterCondition, FilterEvalPlan, FilterMatchMode, FilterRule,
        evaluate_filters,
    },
    model::{
        Account, AccountKind, AttachmentCenterItem, AttachmentCenterPage, AttachmentMeta, Contact,
        ContactSuggestion, Draft, DraftAttachmentMeta, Folder, FolderRole, Label, LabelWithCounts,
        MessageDetail, MessageHeader, MessageSortBy, Signature, ThreadSummary, TlsMode,
    },
    search::{compile_fts5_trigram_match, parse_search_query},
    threading::normalize_subject,
    vcard::ParsedVcardContact,
};
use thiserror::Error;

use crate::eml_store::EmlStore;

const MIGRATION_0001: &str = include_str!("../migrations/0001_init.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_filters_and_labels.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_phase2_sync_and_prefs.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_signatures_contacts_draft_atts.sql");

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub struct StorageStore {
    conn: Connection,
    data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct PendingImapOp {
    pub id: i64,
    pub account_id: String,
    pub op_kind: String,
    pub src_folder_imap: String,
    pub target_folder_imap: Option<String>,
    pub uid: u32,
    pub payload_json: String,
    pub attempts: u32,
    pub last_error: String,
    pub created_at: i64,
}

pub struct McpAuditRecord<'a> {
    pub ts: i64,
    pub transport: &'a str,
    pub tool_name: &'a str,
    pub account_id: Option<&'a str>,
    pub args_digest: &'a str,
    pub allowed: bool,
    pub outcome: &'a str,
    pub detail: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendSlotReservation {
    Reserved { audit_id: i64 },
    RateLimited { recent_sends: u32 },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct AuditLogEntry {
    pub id: i64,
    pub ts: i64,
    pub transport: String,
    pub tool_name: String,
    pub account_id: Option<String>,
    pub args_digest: String,
    pub allowed: bool,
    pub outcome: String,
    pub detail: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FilterMatchPreview {
    pub message_id: String,
    pub subject: String,
    pub from_addr: String,
    pub matched_rules: Vec<String>,
    pub actions_summary: Vec<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FilterRunReport {
    pub scanned: usize,
    pub matched: usize,
    pub dry_run: bool,
    pub previews: Vec<FilterMatchPreview>,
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
        if version < 4 {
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

    pub fn upsert_account(&self, acct: &Account) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO accounts (
                id, kind, email, display_name, imap_host, imap_port, imap_tls,
                smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET
                kind = excluded.kind,
                display_name = excluded.display_name,
                imap_host = excluded.imap_host,
                imap_port = excluded.imap_port,
                imap_tls = excluded.imap_tls,
                smtp_host = excluded.smtp_host,
                smtp_port = excluded.smtp_port,
                smtp_tls = excluded.smtp_tls,
                username = excluded.username,
                send_imap_id = excluded.send_imap_id,
                auto_append_sent = excluded.auto_append_sent",
            params![
                acct.id,
                kind_to_str(acct.kind),
                acct.email,
                acct.display_name,
                acct.imap_host,
                acct.imap_port,
                tls_to_str(acct.imap_tls),
                acct.smtp_host,
                acct.smtp_port,
                tls_to_str(acct.smtp_tls),
                acct.username,
                i32::from(acct.send_imap_id),
                i32::from(acct.auto_append_sent),
                now
            ],
        )?;
        Ok(())
    }

    pub fn get_account(&self, account_id: &str) -> Result<Option<Account>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, email, display_name, imap_host, imap_port, imap_tls,
                    smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent
             FROM accounts WHERE id = ?1",
        )?;
        stmt.query_row(params![account_id], row_to_account)
            .optional()
            .map_err(Into::into)
    }

    pub fn list_accounts(&self) -> Result<Vec<Account>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, email, display_name, imap_host, imap_port, imap_tls,
                    smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent
             FROM accounts ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], row_to_account)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn delete_account(
        &self,
        account_id: &str,
        delete_local_emls: bool,
    ) -> Result<bool, StorageError> {
        self.begin_tx()?;
        let op = (|| -> Result<bool, StorageError> {
            self.conn.execute(
                "DELETE FROM messages_fts WHERE message_id IN (SELECT id FROM messages WHERE account_id = ?1)",
                params![account_id],
            )?;
            self.conn
                .execute("DELETE FROM filters WHERE account_id = ?1", params![account_id])?;
            let n = self
                .conn
                .execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
            Ok(n > 0)
        })();
        match op {
            Ok(deleted) => {
                self.commit_tx()?;
                if deleted
                    && delete_local_emls
                    && let Some(eml_store) = self.eml_store()
                {
                    eml_store.delete_account_dir(account_id)?;
                }
                Ok(deleted)
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn rename_folder(
        &self,
        folder_id: &str,
        new_imap_name: &str,
        new_display_name: &str,
    ) -> Result<Folder, StorageError> {
        let mut folder = self.get_folder(folder_id)?.ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("folder not found: {folder_id}"),
            ))
        })?;
        if folder.role != FolderRole::Custom {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot rename built-in system folder",
            )));
        }

        let old_imap_name = folder.imap_name.clone();
        let old_folder_seg = if !folder.display_name.trim().is_empty() {
            folder.display_name.clone()
        } else {
            folder.imap_name.clone()
        };
        let new_folder_seg = if !new_display_name.trim().is_empty() {
            new_display_name
        } else {
            new_imap_name
        };

        let msg_rows: Vec<(String, i64, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, date_ts, eml_rel_path FROM messages WHERE folder_id = ?1",
            )?;
            let rows = stmt.query_map(params![folder_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut moved_pairs: Vec<(String, String, String)> = Vec::new();
        if let Some(eml_store) = self.eml_store() {
            for (mid, date_ts, old_rel) in msg_rows {
                if old_rel.is_empty() {
                    continue;
                }
                if !eml_store
                    .resolve_rel_path(&old_rel)
                    .is_ok_and(|p| p.is_file())
                {
                    continue;
                }
                match eml_store.move_eml(&old_rel, &folder.account_id, new_folder_seg, date_ts, &mid) {
                    Ok(new_rel) => moved_pairs.push((mid, old_rel, new_rel)),
                    Err(e) => {
                        for (_, orig_rel, cur_rel) in moved_pairs.iter().rev() {
                            eml_store.rollback_move_eml(cur_rel, orig_rel);
                        }
                        return Err(e);
                    }
                }
            }
        }

        self.begin_tx()?;
        let db_res = (|| -> Result<(), StorageError> {
            self.conn.execute(
                "UPDATE folders SET imap_name = ?1, display_name = ?2 WHERE id = ?3",
                params![new_imap_name, new_display_name, folder_id],
            )?;
            for (mid, _, new_rel) in &moved_pairs {
                self.conn.execute(
                    "UPDATE messages SET eml_rel_path = ?1 WHERE id = ?2",
                    params![new_rel, mid],
                )?;
            }
            self.conn.execute(
                "UPDATE imap_pending_ops SET src_folder_imap = ?1 WHERE account_id = ?2 AND src_folder_imap = ?3",
                params![new_imap_name, folder.account_id, old_imap_name],
            )?;
            self.conn.execute(
                "UPDATE imap_pending_ops SET target_folder_imap = ?1 WHERE account_id = ?2 AND target_folder_imap = ?3",
                params![new_imap_name, folder.account_id, old_imap_name],
            )?;
            Ok(())
        })();
        if let Err(e) = db_res {
            let _ = self.rollback_tx();
            if let Some(eml_store) = self.eml_store() {
                for (_, orig_rel, cur_rel) in moved_pairs.iter().rev() {
                    eml_store.rollback_move_eml(cur_rel, orig_rel);
                }
            }
            return Err(e);
        }
        self.commit_tx()?;

        if let Some(eml_store) = self.eml_store() {
            eml_store.prune_empty_folder_dirs(&folder.account_id, &old_folder_seg);
        }
        folder.imap_name = new_imap_name.to_string();
        folder.display_name = new_display_name.to_string();
        Ok(folder)
    }

    pub fn delete_folder(&self, folder_id: &str) -> Result<usize, StorageError> {
        let folder = self.get_folder(folder_id)?.ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("folder not found: {folder_id}"),
            ))
        })?;
        if folder.role != FolderRole::Custom {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "cannot delete built-in system folder",
            )));
        }

        let old_folder_seg = if !folder.display_name.trim().is_empty() {
            folder.display_name.clone()
        } else {
            folder.imap_name.clone()
        };
        let eml_paths: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT eml_rel_path FROM messages WHERE folder_id = ?1")?;
            let rows = stmt.query_map(params![folder_id], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let removed_count = eml_paths.len();

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            self.conn.execute(
                "DELETE FROM messages_fts WHERE message_id IN (SELECT id FROM messages WHERE folder_id = ?1)",
                params![folder_id],
            )?;
            self.conn.execute(
                "DELETE FROM imap_pending_ops WHERE account_id = ?1 AND (src_folder_imap = ?2 OR target_folder_imap = ?2)",
                params![folder.account_id, folder.imap_name],
            )?;
            self.conn
                .execute("DELETE FROM folders WHERE id = ?1", params![folder_id])?;
            Ok(())
        })();
        match op {
            Ok(()) => self.commit_tx()?,
            Err(e) => {
                let _ = self.rollback_tx();
                return Err(e);
            }
        }

        if let Some(eml_store) = self.eml_store() {
            for rel in eml_paths {
                if !rel.is_empty() {
                    let _ = eml_store.delete_eml(&rel);
                }
            }
            eml_store.prune_empty_folder_dirs(&folder.account_id, &old_folder_seg);
        }
        self.refresh_folder_unread_counts()?;
        Ok(removed_count)
    }

    pub fn mark_folder_all_read(&self, folder_id: &str) -> Result<(usize, Vec<u32>), StorageError> {
        let uids: Vec<u32> = {
            let mut stmt = self.conn.prepare(
                "SELECT imap_uid FROM messages WHERE folder_id = ?1 AND is_read = 0 AND imap_uid IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![folder_id], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let updated = self.conn.execute(
            "UPDATE messages SET is_read = 1 WHERE folder_id = ?1 AND is_read = 0",
            params![folder_id],
        )?;
        if updated > 0 {
            self.refresh_folder_unread_counts()?;
        }
        Ok((updated, uids))
    }

    pub fn empty_trash_folder(&self, folder_id: &str) -> Result<(usize, Vec<u32>), StorageError> {
        let folder = self.get_folder(folder_id)?.ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("folder not found: {folder_id}"),
            ))
        })?;
        if folder.role != FolderRole::Trash {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "only Trash folders can be emptied",
            )));
        }

        let trash_seg = if !folder.display_name.trim().is_empty() {
            folder.display_name.clone()
        } else {
            folder.imap_name.clone()
        };
        let rows: Vec<(Option<u32>, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT imap_uid, eml_rel_path FROM messages WHERE folder_id = ?1")?;
            let mapped = stmt.query_map(params![folder_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };
        let deleted_count = rows.len();
        let uids: Vec<u32> = rows.iter().filter_map(|(uid, _)| *uid).collect();

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            self.conn.execute(
                "DELETE FROM messages_fts WHERE message_id IN (SELECT id FROM messages WHERE folder_id = ?1)",
                params![folder_id],
            )?;
            self.conn
                .execute("DELETE FROM messages WHERE folder_id = ?1", params![folder_id])?;
            Ok(())
        })();
        match op {
            Ok(()) => self.commit_tx()?,
            Err(e) => {
                let _ = self.rollback_tx();
                return Err(e);
            }
        }

        if let Some(eml_store) = self.eml_store() {
            for (_, rel) in rows {
                if !rel.is_empty() {
                    let _ = eml_store.delete_eml(&rel);
                }
            }
            eml_store.prune_empty_folder_dirs(&folder.account_id, &trash_seg);
        }
        self.refresh_folder_unread_counts()?;
        Ok((deleted_count, uids))
    }

    pub fn upsert_folder(&self, folder: &Folder) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(account_id, imap_name) DO UPDATE SET
                display_name = excluded.display_name,
                role = excluded.role,
                uid_validity = excluded.uid_validity,
                last_uid = excluded.last_uid,
                unread_count = excluded.unread_count",
            params![
                folder.id,
                folder.account_id,
                folder.imap_name,
                folder.display_name,
                role_to_str(folder.role),
                folder.uid_validity,
                folder.last_uid,
                folder.unread_count
            ],
        )?;
        Ok(())
    }

    pub fn list_folders(&self, account_id: &str) -> Result<Vec<Folder>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders WHERE account_id = ?1 ORDER BY display_name ASC",
        )?;
        let rows = stmt.query_map(params![account_id], |r| {
            Ok(Folder {
                id: r.get(0)?,
                account_id: r.get(1)?,
                imap_name: r.get(2)?,
                display_name: r.get(3)?,
                role: str_to_role(&r.get::<_, String>(4)?),
                uid_validity: r.get(5)?,
                last_uid: r.get(6)?,
                unread_count: r.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_folder(&self, folder_id: &str) -> Result<Option<Folder>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders WHERE id = ?1",
        )?;
        stmt.query_row(params![folder_id], |r| {
            Ok(Folder {
                id: r.get(0)?,
                account_id: r.get(1)?,
                imap_name: r.get(2)?,
                display_name: r.get(3)?,
                role: str_to_role(&r.get::<_, String>(4)?),
                uid_validity: r.get(5)?,
                last_uid: r.get(6)?,
                unread_count: r.get(7)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    pub fn find_folder_by_role(
        &self,
        account_id: &str,
        role: FolderRole,
    ) -> Result<Option<Folder>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders
             WHERE account_id = ?1 AND role = ?2
             ORDER BY (uid_validity IS NOT NULL) DESC, last_uid DESC, id ASC
             LIMIT 1",
        )?;
        stmt.query_row(params![account_id, role_to_str(role)], |r| {
            Ok(Folder {
                id: r.get(0)?,
                account_id: r.get(1)?,
                imap_name: r.get(2)?,
                display_name: r.get(3)?,
                role: str_to_role(&r.get::<_, String>(4)?),
                uid_validity: r.get(5)?,
                last_uid: r.get(6)?,
                unread_count: r.get(7)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    pub fn list_folder_uid_states(
        &self,
        folder_id: &str,
    ) -> Result<Vec<(String, u32, bool, bool)>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, imap_uid, is_read, is_starred
             FROM messages
             WHERE folder_id = ?1 AND imap_uid IS NOT NULL",
        )?;
        let rows = stmt.query_map(params![folder_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, i64>(2)? != 0,
                r.get::<_, i64>(3)? != 0,
            ))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn clear_folder_imap_uids(
        &self,
        folder_id: &str,
        new_uid_validity: Option<u32>,
    ) -> Result<usize, StorageError> {
        let cleared = self.conn.execute(
            "UPDATE messages SET imap_uid = NULL WHERE folder_id = ?1",
            params![folder_id],
        )?;
        self.conn.execute(
            "UPDATE folders SET uid_validity = ?1, last_uid = 0 WHERE id = ?2",
            params![new_uid_validity, folder_id],
        )?;
        Ok(cleared)
    }

    pub fn rebind_imap_uid_if_duplicate(
        &self,
        folder_id: &str,
        rfc_message_id: Option<&str>,
        new_uid: u32,
        is_read: bool,
        is_starred: bool,
    ) -> Result<bool, StorageError> {
        let Some(mid) = rfc_message_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(false);
        };
        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM messages
                 WHERE folder_id = ?1 AND rfc_message_id = ?2 AND imap_uid IS NULL
                 LIMIT 1",
                params![folder_id, mid],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = existing_id else {
            return Ok(false);
        };
        self.conn.execute(
            "UPDATE messages SET imap_uid = ?1, is_read = ?2, is_starred = ?3 WHERE id = ?4",
            params![new_uid, i32::from(is_read), i32::from(is_starred), id],
        )?;
        Ok(true)
    }

    pub fn get_or_create_folder(
        &self,
        account_id: &str,
        folder_path: &str,
        role: FolderRole,
    ) -> Result<Folder, StorageError> {
        let existing: Option<Folder> = self
            .conn
            .prepare(
                "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
                 FROM folders WHERE account_id = ?1 AND imap_name = ?2",
            )?
            .query_row(params![account_id, folder_path], |r| {
                Ok(Folder {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    imap_name: r.get(2)?,
                    display_name: r.get(3)?,
                    role: str_to_role(&r.get::<_, String>(4)?),
                    uid_validity: r.get(5)?,
                    last_uid: r.get(6)?,
                    unread_count: r.get(7)?,
                })
            })
            .optional()?;
        if let Some(f) = existing {
            return Ok(f);
        }
        let folder = Folder {
            id: format!("fld_{}", uuid::Uuid::new_v4().simple()),
            account_id: account_id.to_string(),
            imap_name: folder_path.to_string(),
            display_name: folder_path.to_string(),
            role,
            uid_validity: None,
            last_uid: 0,
            unread_count: 0,
        };
        self.upsert_folder(&folder)?;
        Ok(folder)
    }

    /// Check whether a message already exists in this account/folder using
    /// `rfc_message_id` first, then `(folder_id, subject, date_ts)` fallback.
    pub fn is_duplicate_message(
        &self,
        account_id: &str,
        folder_id: &str,
        rfc_message_id: Option<&str>,
        subject: &str,
        date_ts: i64,
    ) -> Result<bool, StorageError> {
        if let Some(mid) = rfc_message_id
            && !mid.trim().is_empty()
        {
            let found: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM messages WHERE account_id = ?1 AND rfc_message_id = ?2 LIMIT 1",
                    params![account_id, mid],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_some() {
                return Ok(true);
            }
        }
        let fallback: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM messages WHERE folder_id = ?1 AND subject = ?2 AND date_ts = ?3 LIMIT 1",
                params![folder_id, subject, date_ts],
                |r| r.get(0),
            )
            .optional()?;
        Ok(fallback.is_some())
    }

    pub fn clear_message_index(&self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            "DELETE FROM attachments;
             DELETE FROM message_bodies;
             DELETE FROM message_labels;
             DELETE FROM messages_fts;
             DELETE FROM messages;
             DELETE FROM folders;",
        )?;
        Ok(())
    }

    pub fn refresh_folder_unread_counts(&self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            "UPDATE folders
             SET unread_count = (
                 SELECT COUNT(*) FROM messages m
                 WHERE m.folder_id = folders.id AND m.is_read = 0
             );",
        )?;
        Ok(())
    }

    pub fn resolve_thread_id(
        &self,
        account_id: &str,
        rfc_message_id: Option<&str>,
        in_reply_to: Option<&str>,
        references: &[String],
        subject: &str,
        fallback_thread_id: &str,
    ) -> Result<String, StorageError> {
        if let Some(irt) = in_reply_to.map(str::trim).filter(|s| !s.is_empty())
            && let Some(tid) = self
                .conn
                .query_row(
                    "SELECT thread_id FROM messages
                     WHERE account_id = ?1 AND rfc_message_id = ?2
                     ORDER BY date_ts ASC LIMIT 1",
                    params![account_id, irt],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            return Ok(tid);
        }

        for r in references.iter().rev() {
            let trimmed = r.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(tid) = self
                .conn
                .query_row(
                    "SELECT thread_id FROM messages
                     WHERE account_id = ?1 AND rfc_message_id = ?2
                     ORDER BY date_ts ASC LIMIT 1",
                    params![account_id, trimmed],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                return Ok(tid);
            }
        }

        if let Some(mid) = rfc_message_id.map(str::trim).filter(|s| !s.is_empty())
            && let Some(tid) = self
                .conn
                .query_row(
                    "SELECT thread_id FROM messages
                     WHERE account_id = ?1 AND in_reply_to = ?2
                     ORDER BY date_ts ASC LIMIT 1",
                    params![account_id, mid],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
        {
            return Ok(tid);
        }

        let norm = normalize_subject(subject).to_lowercase();
        if !norm.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT thread_id, subject FROM messages
                 WHERE account_id = ?1 AND LOWER(subject) LIKE ?2 ESCAPE '\\'
                 ORDER BY date_ts ASC LIMIT 50",
            )?;
            let pattern = like_contains(&norm);
            let mut rows = stmt.query(params![account_id, pattern])?;
            while let Some(row) = rows.next()? {
                let tid: String = row.get(0)?;
                let subj: String = row.get(1)?;
                if normalize_subject(&subj).to_lowercase() == norm {
                    return Ok(tid);
                }
            }
        }

        Ok(fallback_thread_id.to_string())
    }

    pub fn insert_message(&self, detail: &MessageDetail) -> Result<(), StorageError> {
        let h = &detail.header;
        let resolved_thread_id = self.resolve_thread_id(
            &h.account_id,
            h.rfc_message_id.as_deref(),
            h.in_reply_to.as_deref(),
            &h.references,
            &h.subject,
            &h.thread_id,
        )?;
        let refs_json = serde_json::to_string(&h.references)?;
        let att_names: String = detail
            .attachments
            .iter()
            .map(|a| a.filename.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let search_norm = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}",
            h.subject,
            h.from_name.as_deref().unwrap_or(""),
            h.from_addr,
            h.to_addrs,
            h.cc_addrs,
            detail.text_body,
            att_names
        )
        .to_lowercase();

        self.conn.execute(
            "INSERT OR REPLACE INTO messages (
                id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to,
                references_json, thread_id, subject, from_name, from_addr, to_addrs,
                cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment,
                size_bytes, eml_rel_path, content_sha256, search_norm
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22
             )",
            params![
                h.id,
                h.account_id,
                h.folder_id,
                h.imap_uid,
                h.rfc_message_id,
                h.in_reply_to,
                refs_json,
                resolved_thread_id,
                h.subject,
                h.from_name,
                h.from_addr,
                h.to_addrs,
                h.cc_addrs,
                h.date_ts,
                h.snippet,
                i32::from(h.is_read),
                i32::from(h.is_starred),
                i32::from(h.has_attachment),
                h.size_bytes as i64,
                h.eml_rel_path,
                h.content_sha256,
                search_norm,
            ],
        )?;
        if let Some(mid) = h.rfc_message_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            self.conn.execute(
                "UPDATE messages SET thread_id = ?1
                 WHERE account_id = ?2 AND in_reply_to = ?3 AND thread_id != ?1",
                params![resolved_thread_id, h.account_id, mid],
            )?;
        }

        self.conn.execute(
            "INSERT OR REPLACE INTO message_bodies (message_id, text_body, html_body)
             VALUES (?1, ?2, ?3)",
            params![h.id, detail.text_body, detail.html_body],
        )?;

        self.conn
            .execute("DELETE FROM attachments WHERE message_id = ?1", params![h.id])?;
        for att in &detail.attachments {
            self.conn.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    att.id,
                    att.message_id,
                    att.filename,
                    att.content_type,
                    att.size_bytes as i64,
                    att.content_id,
                    att.part_index as i64
                ],
            )?;
        }

        // Sync FTS5 trigram row
        self.conn
            .execute("DELETE FROM messages_fts WHERE message_id = ?1", params![h.id])?;
        let from_combined = match &h.from_name {
            Some(n) if !n.is_empty() => format!("{n} {}", h.from_addr),
            _ => h.from_addr.clone(),
        };
        self.conn.execute(
            "INSERT INTO messages_fts (message_id, subject, from_addr, to_addrs, text_body, attachment_names)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                h.id,
                h.subject,
                from_combined,
                h.to_addrs,
                detail.text_body,
                att_names
            ],
        )?;

        Ok(())
    }

    pub fn get_message_detail(&self, message_id: &str) -> Result<Option<MessageDetail>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256,
                    b.text_body, b.html_body
             FROM messages m
             LEFT JOIN message_bodies b ON b.message_id = m.id
             WHERE m.id = ?1",
        )?;
        let row = stmt
            .query_row(params![message_id], |r| {
                let header = row_to_message_header(r)?;
                let text_body: String = r.get::<_, Option<String>>(21)?.unwrap_or_default();
                let html_body: Option<String> = r.get(22)?;
                Ok((header, text_body, html_body))
            })
            .optional()?;
        let Some((header, text_body, html_body)) = row else {
            return Ok(None);
        };
        let attachments = self.list_attachments(&header.id)?;
        Ok(Some(MessageDetail {
            header,
            text_body,
            html_body,
            attachments,
        }))
    }

    pub fn list_folder_messages(
        &self,
        folder_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<MessageHeader>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to,
                    references_json, thread_id, subject, from_name, from_addr,
                    to_addrs, cc_addrs, date_ts, snippet, is_read, is_starred,
                    has_attachment, size_bytes, eml_rel_path, content_sha256
             FROM messages
             WHERE folder_id = ?1
             ORDER BY date_ts DESC
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt.query_map(
            params![folder_id, limit.max(1) as i64, offset as i64],
            row_to_message_header,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn count_folder_messages(&self, folder_id: &str) -> Result<usize, StorageError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
            params![folder_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn set_message_flags_quiet(
        &self,
        message_id: &str,
        is_read: Option<bool>,
        is_starred: Option<bool>,
    ) -> Result<bool, StorageError> {
        let updated = match (is_read, is_starred) {
            (Some(r), Some(s)) => self.conn.execute(
                "UPDATE messages SET is_read = ?1, is_starred = ?2 WHERE id = ?3",
                params![i32::from(r), i32::from(s), message_id],
            )?,
            (Some(r), None) => self.conn.execute(
                "UPDATE messages SET is_read = ?1 WHERE id = ?2",
                params![i32::from(r), message_id],
            )?,
            (None, Some(s)) => self.conn.execute(
                "UPDATE messages SET is_starred = ?1 WHERE id = ?2",
                params![i32::from(s), message_id],
            )?,
            (None, None) => 0,
        };
        Ok(updated > 0)
    }

    pub fn set_message_flags(
        &self,
        message_id: &str,
        is_read: Option<bool>,
        is_starred: Option<bool>,
    ) -> Result<bool, StorageError> {
        let updated = self.set_message_flags_quiet(message_id, is_read, is_starred)?;
        if updated {
            self.refresh_folder_unread_counts()?;
        }
        Ok(updated)
    }

    pub fn move_message_to_folder(
        &self,
        message_id: &str,
        target_folder_id: &str,
    ) -> Result<bool, StorageError> {
        let current: Option<(String, String, i64, String)> = self
            .conn
            .query_row(
                "SELECT account_id, folder_id, date_ts, eml_rel_path FROM messages WHERE id = ?1",
                params![message_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((account_id, old_folder_id, date_ts, old_eml_rel_path)) = current else {
            return Ok(false);
        };
        if old_folder_id == target_folder_id {
            return Ok(true);
        }
        let Some(target_folder) = self.get_folder(target_folder_id)? else {
            return Ok(false);
        };

        let target_folder_seg = if !target_folder.display_name.trim().is_empty() {
            target_folder.display_name.as_str()
        } else {
            target_folder.imap_name.as_str()
        };

        let moved_disk_rel = if let Some(eml_store) = self.eml_store()
            && !old_eml_rel_path.is_empty()
            && eml_store
                .resolve_rel_path(&old_eml_rel_path)
                .is_ok_and(|p| p.is_file())
        {
            Some((
                eml_store.clone(),
                eml_store.move_eml(
                    &old_eml_rel_path,
                    &account_id,
                    target_folder_seg,
                    date_ts,
                    message_id,
                )?,
            ))
        } else {
            None
        };

        let new_rel = moved_disk_rel
            .as_ref()
            .map(|(_, rel)| rel.as_str())
            .unwrap_or(old_eml_rel_path.as_str());

        let db_res = self.conn.execute(
            "UPDATE messages SET folder_id = ?1, eml_rel_path = ?2, imap_uid = NULL WHERE id = ?3",
            params![target_folder_id, new_rel, message_id],
        );
        let updated = match db_res {
            Ok(n) => n,
            Err(e) => {
                if let Some((ref store, ref rel)) = moved_disk_rel {
                    store.rollback_move_eml(rel, &old_eml_rel_path);
                }
                return Err(e.into());
            }
        };
        if updated > 0 {
            self.refresh_folder_unread_counts()?;
        }
        Ok(updated > 0)
    }

    fn build_search_filter(
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
    ) -> (String, String, Vec<Value>) {
        let q = parse_search_query(raw_query);
        let mut joins = String::new();
        let mut wheres: Vec<String> = Vec::new();
        let mut args: Vec<Value> = Vec::new();

        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(aid.to_string()));
            wheres.push(format!("m.account_id = ?{}", args.len()));
        }
        if let Some(fid) = folder_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(fid.to_string()));
            wheres.push(format!("m.folder_id = ?{}", args.len()));
        }

        let fts_expr = compile_fts5_trigram_match(&q.fts_terms);
        if !fts_expr.is_empty() {
            joins.push_str(" INNER JOIN messages_fts f ON f.message_id = m.id");
            args.push(Value::Text(fts_expr));
            wheres.push(format!("messages_fts MATCH ?{}", args.len()));
        }

        if let Some(ref folder) = q.folder {
            joins.push_str(" INNER JOIN folders fld ON fld.id = m.folder_id");
            args.push(Value::Text(folder.to_lowercase()));
            wheres.push(format!(
                "(LOWER(fld.display_name) = ?{n} OR LOWER(fld.imap_name) = ?{n} OR LOWER(fld.role) = ?{n})",
                n = args.len()
            ));
        }

        if let Some(ref label) = q.label {
            joins.push_str(
                " INNER JOIN message_labels ml ON ml.message_id = m.id
                  INNER JOIN labels lb ON lb.id = ml.label_id",
            );
            args.push(Value::Text(label.to_lowercase()));
            wheres.push(format!("LOWER(lb.name) = ?{}", args.len()));
        }

        for term in &q.short_terms {
            args.push(Value::Text(like_contains(term)));
            wheres.push(format!("m.search_norm LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for term in &q.exclude_terms {
            args.push(Value::Text(like_contains(term)));
            wheres.push(format!("m.search_norm NOT LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for from in &q.from {
            args.push(Value::Text(like_contains(from)));
            wheres.push(format!(
                "(LOWER(m.from_addr) LIKE ?{n} ESCAPE '\\' OR LOWER(COALESCE(m.from_name, '')) LIKE ?{n} ESCAPE '\\')",
                n = args.len()
            ));
        }

        for ex_from in &q.exclude_from {
            args.push(Value::Text(like_contains(ex_from)));
            wheres.push(format!(
                "LOWER(m.from_addr) NOT LIKE ?{} ESCAPE '\\'",
                args.len()
            ));
        }

        for to in &q.to {
            args.push(Value::Text(like_contains(to)));
            wheres.push(format!("LOWER(m.to_addrs) LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for cc in &q.cc {
            args.push(Value::Text(like_contains(cc)));
            wheres.push(format!("LOWER(m.cc_addrs) LIKE ?{} ESCAPE '\\'", args.len()));
        }

        for subj in &q.subject {
            args.push(Value::Text(like_contains(subj)));
            wheres.push(format!("LOWER(m.subject) LIKE ?{} ESCAPE '\\'", args.len()));
        }

        if let Some(has_att) = q.has_attachment {
            args.push(Value::Integer(i64::from(has_att)));
            wheres.push(format!("m.has_attachment = ?{}", args.len()));
        }

        if let Some(is_unread) = q.is_unread {
            args.push(Value::Integer(i64::from(!is_unread)));
            wheres.push(format!("m.is_read = ?{}", args.len()));
        }

        if let Some(is_starred) = q.is_starred {
            args.push(Value::Integer(i64::from(is_starred)));
            wheres.push(format!("m.is_starred = ?{}", args.len()));
        }

        if let Some(ref after) = q.after
            && let Some(ts) = iso_date_start_ts(after)
        {
            args.push(Value::Integer(ts));
            wheres.push(format!("m.date_ts >= ?{}", args.len()));
        }

        if let Some(ref before) = q.before
            && let Some(ts) = iso_date_end_ts(before)
        {
            args.push(Value::Integer(ts));
            wheres.push(format!("m.date_ts <= ?{}", args.len()));
        }

        let where_clause = if wheres.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", wheres.join(" AND "))
        };
        (joins, where_clause, args)
    }

    pub fn search_messages(
        &self,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<MessageHeader>, StorageError> {
        self.search_messages_page(raw_query, None, None, limit, 0)
            .map(|(rows, _)| rows)
    }

    pub fn search_messages_page(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<MessageHeader>, usize), StorageError> {
        self.search_messages_page_sorted(
            raw_query,
            account_id,
            folder_id,
            MessageSortBy::DateDesc,
            limit,
            offset,
        )
    }

    pub fn search_messages_page_sorted(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        sort_by: MessageSortBy,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<MessageHeader>, usize), StorageError> {
        let select_cols = "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256
             FROM messages m";
        let (joins, where_clause, mut args) =
            Self::build_search_filter(raw_query, account_id, folder_id);

        let count_sql = format!("SELECT COUNT(*) FROM messages m{joins}{where_clause}");
        let total_i64: i64 = self
            .conn
            .query_row(&count_sql, rusqlite::params_from_iter(args.clone()), |r| r.get(0))?;
        let total = total_i64.max(0) as usize;

        let order_clause = match sort_by {
            MessageSortBy::DateDesc => "ORDER BY m.date_ts DESC, m.id DESC",
            MessageSortBy::DateAsc => "ORDER BY m.date_ts ASC, m.id ASC",
            MessageSortBy::FromAsc => {
                "ORDER BY LOWER(COALESCE(NULLIF(m.from_name, ''), m.from_addr)) ASC, m.date_ts DESC"
            }
            MessageSortBy::SubjectAsc => "ORDER BY LOWER(m.subject) ASC, m.date_ts DESC",
            MessageSortBy::SizeDesc => "ORDER BY m.size_bytes DESC, m.date_ts DESC",
        };

        args.push(Value::Integer(limit.max(1) as i64));
        let limit_idx = args.len();
        args.push(Value::Integer(offset as i64));
        let offset_idx = args.len();
        let page_sql = format!(
            "{select_cols}{joins}{where_clause} {order_clause} LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );

        let mut stmt = self.conn.prepare(&page_sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((rows, total))
    }

    /// Conversation Mode: aggregate matching messages by `thread_id` with full pagination,
    /// sorting, unread counts, participants list, and member message IDs.
    pub fn search_threads_page(
        &self,
        raw_query: &str,
        account_id: Option<&str>,
        folder_id: Option<&str>,
        sort_by: MessageSortBy,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<ThreadSummary>, usize), StorageError> {
        let (joins, where_clause, mut args) =
            Self::build_search_filter(raw_query, account_id, folder_id);

        let count_sql =
            format!("SELECT COUNT(DISTINCT m.thread_id) FROM messages m{joins}{where_clause}");
        let total_i64: i64 = self
            .conn
            .query_row(&count_sql, rusqlite::params_from_iter(args.clone()), |r| r.get(0))?;
        let total = total_i64.max(0) as usize;
        if total == 0 {
            return Ok((Vec::new(), 0));
        }

        let order_clause = match sort_by {
            MessageSortBy::DateDesc => "ORDER BY MAX(m.date_ts) DESC, m.thread_id DESC",
            MessageSortBy::DateAsc => "ORDER BY MAX(m.date_ts) ASC, m.thread_id ASC",
            MessageSortBy::FromAsc => {
                "ORDER BY MIN(LOWER(COALESCE(NULLIF(m.from_name, ''), m.from_addr))) ASC, MAX(m.date_ts) DESC"
            }
            MessageSortBy::SubjectAsc => "ORDER BY MIN(LOWER(m.subject)) ASC, MAX(m.date_ts) DESC",
            MessageSortBy::SizeDesc => "ORDER BY SUM(m.size_bytes) DESC, MAX(m.date_ts) DESC",
        };

        args.push(Value::Integer(limit.max(1) as i64));
        let limit_idx = args.len();
        args.push(Value::Integer(offset as i64));
        let offset_idx = args.len();

        let thread_ids_sql = format!(
            "SELECT m.thread_id FROM messages m{joins}{where_clause}
             GROUP BY m.thread_id {order_clause} LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );
        let mut id_stmt = self.conn.prepare(&thread_ids_sql)?;
        let thread_ids: Vec<String> = id_stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if thread_ids.is_empty() {
            return Ok((Vec::new(), total));
        }

        // Fetch all messages belonging to the selected page of threads (ordered ascending by date).
        // When scoped to a specific folder/account, restrict membership to that scope if folder_id
        // is Trash/Junk/Drafts, otherwise include full thread rows within the account so replies in
        // Sent & Inbox unify cleanly.
        let placeholders = (1..=thread_ids.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut fetch_args: Vec<Value> = thread_ids.iter().cloned().map(Value::Text).collect();
        let mut extra_filter = String::new();
        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            fetch_args.push(Value::Text(aid.to_string()));
            extra_filter.push_str(&format!(" AND m.account_id = ?{}", fetch_args.len()));
        }
        let member_sql = format!(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256
             FROM messages m
             WHERE m.thread_id IN ({placeholders}){extra_filter}
             ORDER BY m.date_ts ASC, m.id ASC"
        );
        let mut member_stmt = self.conn.prepare(&member_sql)?;
        let members = member_stmt
            .query_map(rusqlite::params_from_iter(fetch_args), row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;

        let mut grouped: HashMap<String, Vec<MessageHeader>> = HashMap::new();
        for msg in members {
            grouped.entry(msg.thread_id.clone()).or_default().push(msg);
        }

        let mut out = Vec::with_capacity(thread_ids.len());
        for tid in thread_ids {
            let Some(mut msgs) = grouped.remove(&tid) else {
                continue;
            };
            if msgs.is_empty() {
                continue;
            }
            // If folder_id is specified and there are messages in that folder, prefer the latest
            // message in that folder as the display representative, otherwise the absolute latest.
            let latest_message = if let Some(fid) = folder_id.map(str::trim).filter(|s| !s.is_empty()) {
                msgs.iter()
                    .rev()
                    .find(|m| m.folder_id == fid)
                    .cloned()
                    .unwrap_or_else(|| msgs.last().expect("non-empty").clone())
            } else {
                msgs.last().expect("non-empty").clone()
            };
            let thread_count = msgs.len() as u32;
            let unread_count = msgs.iter().filter(|m| !m.is_read).count() as u32;
            let has_attachment = msgs.iter().any(|m| m.has_attachment);
            let any_starred = msgs.iter().any(|m| m.is_starred);
            let mut participants: Vec<String> = Vec::new();
            let mut seen_parts: Vec<String> = Vec::new();
            for m in &msgs {
                let label = m
                    .from_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(m.from_addr.as_str())
                    .to_string();
                let key = m.from_addr.trim().to_lowercase();
                if !seen_parts.contains(&key) {
                    seen_parts.push(key);
                    participants.push(label);
                }
            }
            let message_ids = msgs.drain(..).map(|m| m.id).collect();
            out.push(ThreadSummary {
                thread_id: tid,
                latest_message,
                thread_count,
                unread_count,
                participants,
                has_attachment,
                any_starred,
                message_ids,
            });
        }
        Ok((out, total))
    }

    pub fn list_thread_headers(&self, thread_id: &str) -> Result<Vec<MessageHeader>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.account_id, m.folder_id, m.imap_uid, m.rfc_message_id, m.in_reply_to,
                    m.references_json, m.thread_id, m.subject, m.from_name, m.from_addr,
                    m.to_addrs, m.cc_addrs, m.date_ts, m.snippet, m.is_read, m.is_starred,
                    m.has_attachment, m.size_bytes, m.eml_rel_path, m.content_sha256
             FROM messages m
             WHERE m.thread_id = ?1
             ORDER BY m.date_ts ASC, m.id ASC",
        )?;
        let rows = stmt
            .query_map(params![thread_id], row_to_message_header)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Global Attachment Management Center query across all indexed messages.
    pub fn list_attachments_center(
        &self,
        query: &str,
        kind: Option<&str>,
        account_id: Option<&str>,
        sort_by: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<AttachmentCenterPage, StorageError> {
        let mut wheres: Vec<String> = vec![
            // Exclude tiny inline CID logos/icons (< 4 KB), while keeping real attachments and large pasted screenshots.
            "(a.content_id IS NULL OR a.size_bytes >= 4096)".to_string(),
        ];
        let mut args: Vec<Value> = Vec::new();

        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(aid.to_string()));
            wheres.push(format!("m.account_id = ?{}", args.len()));
        }

        let trimmed_q = query.trim();
        if !trimmed_q.is_empty() {
            let pat = like_contains(trimmed_q);
            args.push(Value::Text(pat));
            let n = args.len();
            wheres.push(format!(
                "(LOWER(a.filename) LIKE ?{n} ESCAPE '\\' OR LOWER(m.subject) LIKE ?{n} ESCAPE '\\' OR LOWER(m.from_addr) LIKE ?{n} ESCAPE '\\' OR LOWER(COALESCE(m.from_name, '')) LIKE ?{n} ESCAPE '\\')"
            ));
        }

        let pdf_cond = "(LOWER(a.content_type) LIKE '%pdf%' OR LOWER(a.filename) LIKE '%.pdf')";
        let doc_cond = "(LOWER(a.filename) LIKE '%.doc' OR LOWER(a.filename) LIKE '%.docx' OR LOWER(a.filename) LIKE '%.odt' OR LOWER(a.filename) LIKE '%.rtf' OR LOWER(a.filename) LIKE '%.txt' OR LOWER(a.filename) LIKE '%.md' OR LOWER(a.filename) LIKE '%.ppt' OR LOWER(a.filename) LIKE '%.pptx' OR LOWER(a.content_type) LIKE '%word%' OR LOWER(a.content_type) LIKE '%presentation%')";
        let sheet_cond = "(LOWER(a.filename) LIKE '%.xls' OR LOWER(a.filename) LIKE '%.xlsx' OR LOWER(a.filename) LIKE '%.csv' OR LOWER(a.filename) LIKE '%.ods' OR LOWER(a.content_type) LIKE '%excel%' OR LOWER(a.content_type) LIKE '%spreadsheet%')";
        let image_cond = "(LOWER(a.content_type) LIKE 'image/%' OR LOWER(a.filename) LIKE '%.png' OR LOWER(a.filename) LIKE '%.jpg' OR LOWER(a.filename) LIKE '%.jpeg' OR LOWER(a.filename) LIKE '%.gif' OR LOWER(a.filename) LIKE '%.webp' OR LOWER(a.filename) LIKE '%.bmp')";
        let archive_cond = "(LOWER(a.filename) LIKE '%.zip' OR LOWER(a.filename) LIKE '%.rar' OR LOWER(a.filename) LIKE '%.7z' OR LOWER(a.filename) LIKE '%.tar' OR LOWER(a.filename) LIKE '%.gz' OR LOWER(a.filename) LIKE '%.tgz' OR LOWER(a.content_type) LIKE '%zip%' OR LOWER(a.content_type) LIKE '%compressed%')";

        match kind.map(str::trim).unwrap_or("all") {
            "pdf" => wheres.push(pdf_cond.to_string()),
            "doc" => wheres.push(doc_cond.to_string()),
            "sheet" => wheres.push(sheet_cond.to_string()),
            "image" => wheres.push(image_cond.to_string()),
            "archive" => wheres.push(archive_cond.to_string()),
            "other" => wheres.push(format!(
                "NOT ({pdf_cond} OR {doc_cond} OR {sheet_cond} OR {image_cond} OR {archive_cond})"
            )),
            _ => {}
        }

        let where_clause = format!(" WHERE {}", wheres.join(" AND "));
        let count_sql = format!(
            "SELECT COUNT(*) FROM attachments a INNER JOIN messages m ON m.id = a.message_id{where_clause}"
        );
        let total_i64: i64 = self
            .conn
            .query_row(&count_sql, rusqlite::params_from_iter(args.clone()), |r| r.get(0))?;
        let total = total_i64.max(0) as usize;

        let order_clause = match sort_by.map(str::trim).unwrap_or("date_desc") {
            "date_asc" => "ORDER BY m.date_ts ASC, a.id ASC",
            "size_desc" => "ORDER BY a.size_bytes DESC, m.date_ts DESC",
            "size_asc" => "ORDER BY a.size_bytes ASC, m.date_ts DESC",
            "name_asc" => "ORDER BY LOWER(a.filename) ASC, m.date_ts DESC",
            _ => "ORDER BY m.date_ts DESC, a.id DESC",
        };

        args.push(Value::Integer(limit.max(1) as i64));
        let limit_idx = args.len();
        args.push(Value::Integer(offset as i64));
        let offset_idx = args.len();

        let sql = format!(
            "SELECT a.id, a.message_id, m.account_id, m.folder_id, a.filename, a.content_type,
                    a.size_bytes, a.content_id, a.part_index, m.subject, m.from_name, m.from_addr, m.date_ts
             FROM attachments a
             INNER JOIN messages m ON m.id = a.message_id
             {where_clause}
             {order_clause}
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let items = stmt
            .query_map(rusqlite::params_from_iter(args), |r| {
                Ok(AttachmentCenterItem {
                    id: r.get(0)?,
                    message_id: r.get(1)?,
                    account_id: r.get(2)?,
                    folder_id: r.get(3)?,
                    filename: r.get(4)?,
                    content_type: r.get(5)?,
                    size_bytes: r.get::<_, i64>(6)?.max(0) as u64,
                    content_id: r.get(7)?,
                    part_index: r.get::<_, i64>(8)?.max(0) as usize,
                    subject: r.get(9)?,
                    from_name: r.get(10)?,
                    from_addr: r.get(11)?,
                    date_ts: r.get(12)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let has_more = offset.saturating_add(items.len()) < total;
        Ok(AttachmentCenterPage {
            items,
            total,
            offset,
            has_more,
        })
    }

    pub fn count_recent_mcp_sends(&self, since_ts: i64) -> Result<u32, StorageError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM mcp_audit_log
             WHERE tool_name IN ('send_email', 'reply_email', 'forward_email')
               AND allowed = 1
               AND ts >= ?1",
            params![since_ts],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    pub fn record_mcp_audit(&self, rec: &McpAuditRecord<'_>) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                rec.ts,
                rec.transport,
                rec.tool_name,
                rec.account_id,
                rec.args_digest,
                i32::from(rec.allowed),
                rec.outcome,
                rec.detail
            ],
        )?;
        Ok(())
    }

    pub fn reserve_mcp_send_slot(
        &self,
        since_ts: i64,
        max_sends_per_hour: u32,
        rec: &McpAuditRecord<'_>,
    ) -> Result<SendSlotReservation, StorageError> {
        self.begin_tx()?;
        let res = (|| -> Result<SendSlotReservation, StorageError> {
            let count: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM mcp_audit_log
                 WHERE tool_name IN ('send_email', 'reply_email', 'forward_email')
                   AND allowed = 1
                   AND ts >= ?1",
                params![since_ts],
                |r| r.get(0),
            )?;
            let recent_sends = count.max(0) as u32;
            if recent_sends >= max_sends_per_hour {
                self.conn.execute(
                    "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 'rate_limited', 'max_sends_per_hour')",
                    params![
                        rec.ts,
                        rec.transport,
                        rec.tool_name,
                        rec.account_id,
                        rec.args_digest
                    ],
                )?;
                return Ok(SendSlotReservation::RateLimited { recent_sends });
            }
            self.conn.execute(
                "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 'pending', ?6)",
                params![
                    rec.ts,
                    rec.transport,
                    rec.tool_name,
                    rec.account_id,
                    rec.args_digest,
                    rec.detail
                ],
            )?;
            let audit_id = self.conn.last_insert_rowid();
            Ok(SendSlotReservation::Reserved { audit_id })
        })();
        match res {
            Ok(slot) => {
                self.commit_tx()?;
                Ok(slot)
            }
            Err(e) => {
                self.rollback_tx()?;
                Err(e)
            }
        }
    }

    pub fn update_mcp_audit_outcome(
        &self,
        audit_id: i64,
        allowed: bool,
        outcome: &str,
        detail: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE mcp_audit_log SET allowed = ?1, outcome = ?2, detail = ?3 WHERE id = ?4",
            params![i32::from(allowed), outcome, detail, audit_id],
        )?;
        Ok(())
    }

    pub fn list_attachments(&self, message_id: &str) -> Result<Vec<AttachmentMeta>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, message_id, filename, content_type, size_bytes, content_id, part_index
             FROM attachments WHERE message_id = ?1 ORDER BY part_index ASC",
        )?;
        let rows = stmt.query_map(params![message_id], |r| {
            Ok(AttachmentMeta {
                id: r.get(0)?,
                message_id: r.get(1)?,
                filename: r.get(2)?,
                content_type: r.get(3)?,
                size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                content_id: r.get(5)?,
                part_index: r.get::<_, i64>(6)?.max(0) as usize,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_thread_messages(&self, thread_id: &str) -> Result<Vec<MessageDetail>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM messages WHERE thread_id = ?1 ORDER BY date_ts ASC",
        )?;
        let ids: Vec<String> = stmt
            .query_map(params![thread_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(detail) = self.get_message_detail(&id)? {
                out.push(detail);
            }
        }
        Ok(out)
    }

    pub fn save_draft(&self, draft: &Draft) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO drafts (id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body, in_reply_to, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                to_addrs = excluded.to_addrs,
                cc_addrs = excluded.cc_addrs,
                bcc_addrs = excluded.bcc_addrs,
                subject = excluded.subject,
                html_body = excluded.html_body,
                text_body = excluded.text_body,
                in_reply_to = excluded.in_reply_to,
                updated_at = excluded.updated_at",
            params![
                draft.id,
                draft.account_id,
                draft.to_addrs,
                draft.cc_addrs,
                draft.bcc_addrs,
                draft.subject,
                draft.html_body,
                draft.text_body,
                draft.in_reply_to,
                draft.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_draft(&self, draft_id: &str) -> Result<Option<Draft>, StorageError> {
        self.conn
            .prepare(
                "SELECT id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body, in_reply_to, updated_at
                 FROM drafts WHERE id = ?1",
            )?
            .query_row(params![draft_id], |r| {
                Ok(Draft {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    to_addrs: r.get(2)?,
                    cc_addrs: r.get(3)?,
                    bcc_addrs: r.get(4)?,
                    subject: r.get(5)?,
                    html_body: r.get(6)?,
                    text_body: r.get(7)?,
                    in_reply_to: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })
            .optional()
            .map_err(Into::into)
    }

    pub fn list_drafts(&self, account_id: Option<&str>) -> Result<Vec<Draft>, StorageError> {
        let mut out = Vec::new();
        if let Some(aid) = account_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body, in_reply_to, updated_at
                 FROM drafts WHERE account_id = ?1 ORDER BY updated_at DESC",
            )?;
            let rows = stmt.query_map(params![aid], |r| {
                Ok(Draft {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    to_addrs: r.get(2)?,
                    cc_addrs: r.get(3)?,
                    bcc_addrs: r.get(4)?,
                    subject: r.get(5)?,
                    html_body: r.get(6)?,
                    text_body: r.get(7)?,
                    in_reply_to: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body, in_reply_to, updated_at
                 FROM drafts ORDER BY updated_at DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(Draft {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    to_addrs: r.get(2)?,
                    cc_addrs: r.get(3)?,
                    bcc_addrs: r.get(4)?,
                    subject: r.get(5)?,
                    html_body: r.get(6)?,
                    text_body: r.get(7)?,
                    in_reply_to: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn delete_draft(&self, draft_id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM drafts WHERE id = ?1", params![draft_id])?;
        if let Some(eml_store) = self.eml_store() {
            let _ = eml_store.delete_draft_staging_dir(draft_id);
        }
        Ok(n > 0)
    }

    pub fn list_draft_attachments(
        &self,
        draft_id: &str,
    ) -> Result<Vec<DraftAttachmentMeta>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, draft_id, filename, content_type, size_bytes, staging_rel_path, content_id, is_inline
             FROM draft_attachments
             WHERE draft_id = ?1
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map(params![draft_id], |r| {
            Ok(DraftAttachmentMeta {
                id: r.get(0)?,
                draft_id: r.get(1)?,
                filename: r.get(2)?,
                content_type: r.get(3)?,
                size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                staging_rel_path: r.get(5)?,
                content_id: r.get(6)?,
                is_inline: r.get::<_, i32>(7)? != 0,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_draft_attachment(
        &self,
        att_id: &str,
    ) -> Result<Option<DraftAttachmentMeta>, StorageError> {
        self.conn
            .query_row(
                "SELECT id, draft_id, filename, content_type, size_bytes, staging_rel_path, content_id, is_inline
                 FROM draft_attachments
                 WHERE id = ?1",
                params![att_id],
                |r| {
                    Ok(DraftAttachmentMeta {
                        id: r.get(0)?,
                        draft_id: r.get(1)?,
                        filename: r.get(2)?,
                        content_type: r.get(3)?,
                        size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                        staging_rel_path: r.get(5)?,
                        content_id: r.get(6)?,
                        is_inline: r.get::<_, i32>(7)? != 0,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn replace_draft_attachments(
        &self,
        draft_id: &str,
        attachments: &[DraftAttachmentMeta],
    ) -> Result<(), StorageError> {
        let old = self.list_draft_attachments(draft_id)?;
        let keep_paths: std::collections::HashSet<&str> = attachments
            .iter()
            .map(|a| a.staging_rel_path.as_str())
            .collect();

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            self.conn.execute(
                "DELETE FROM draft_attachments WHERE draft_id = ?1",
                params![draft_id],
            )?;
            for att in attachments {
                self.conn.execute(
                    "INSERT INTO draft_attachments (
                        id, draft_id, filename, content_type, size_bytes, staging_rel_path, content_id, is_inline
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        att.id,
                        draft_id,
                        att.filename,
                        att.content_type,
                        att.size_bytes as i64,
                        att.staging_rel_path,
                        att.content_id,
                        i32::from(att.is_inline),
                    ],
                )?;
            }
            Ok(())
        })();
        match op {
            Ok(()) => self.commit_tx()?,
            Err(e) => {
                let _ = self.rollback_tx();
                return Err(e);
            }
        }

        if let Some(eml_store) = self.eml_store() {
            for item in old {
                if !keep_paths.contains(item.staging_rel_path.as_str()) {
                    let _ = eml_store.delete_draft_attachment(&item.staging_rel_path);
                }
            }
            if attachments.is_empty() {
                let _ = eml_store.delete_draft_staging_dir(draft_id);
            }
        }
        Ok(())
    }

    pub fn delete_message_permanently(&self, message_id: &str) -> Result<bool, StorageError> {
        let eml_rel_path: Option<String> = self
            .conn
            .query_row(
                "SELECT eml_rel_path FROM messages WHERE id = ?1",
                params![message_id],
                |r| r.get(0),
            )
            .optional()?;
        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let op = (|| -> Result<bool, StorageError> {
            self.conn
                .execute("DELETE FROM messages_fts WHERE message_id = ?1", params![message_id])?;
            let n = self
                .conn
                .execute("DELETE FROM messages WHERE id = ?1", params![message_id])?;
            if n > 0
                && let Some(ref rel) = eml_rel_path
                && !rel.is_empty()
                && let Some(eml_store) = self.eml_store()
            {
                eml_store.delete_eml(rel)?;
            }
            Ok(n > 0)
        })();
        match op {
            Ok(deleted) => {
                if own_tx {
                    self.commit_tx()?;
                }
                if deleted && own_tx {
                    self.refresh_folder_unread_counts()?;
                }
                Ok(deleted)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_imap_op(
        &self,
        account_id: &str,
        op_kind: &str,
        src_folder_imap: &str,
        target_folder_imap: Option<&str>,
        uid: u32,
        payload_json: &str,
        last_error: &str,
    ) -> Result<(), StorageError> {
        let initial_attempts: i64 = if last_error.trim().is_empty() { 0 } else { 1 };
        self.conn.execute(
            "INSERT INTO imap_pending_ops (
                account_id, op_kind, src_folder_imap, target_folder_imap, uid, payload_json, attempts, last_error, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                account_id,
                op_kind,
                src_folder_imap,
                target_folder_imap,
                uid,
                payload_json,
                initial_attempts,
                last_error,
                Utc::now().timestamp()
            ],
        )?;
        Ok(())
    }

    pub fn list_pending_imap_ops(&self, account_id: &str) -> Result<Vec<PendingImapOp>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, op_kind, src_folder_imap, target_folder_imap, uid, payload_json, attempts, last_error, created_at
             FROM imap_pending_ops
             WHERE account_id = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![account_id], |r| {
            Ok(PendingImapOp {
                id: r.get(0)?,
                account_id: r.get(1)?,
                op_kind: r.get(2)?,
                src_folder_imap: r.get(3)?,
                target_folder_imap: r.get(4)?,
                uid: r.get(5)?,
                payload_json: r.get(6)?,
                attempts: r.get::<_, i64>(7)?.max(0) as u32,
                last_error: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn delete_pending_imap_op(&self, id: i64) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM imap_pending_ops WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn mark_pending_imap_op_failed(&self, id: i64, err: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE imap_pending_ops SET attempts = attempts + 1, last_error = ?1 WHERE id = ?2",
            params![err, id],
        )?;
        Ok(())
    }

    pub fn list_trusted_remote_senders(&self) -> Result<Vec<String>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT sender_addr FROM trusted_remote_senders ORDER BY sender_addr ASC")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn trust_remote_sender(&self, sender_addr: &str) -> Result<(), StorageError> {
        let clean = sender_addr.trim().to_lowercase();
        if clean.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO trusted_remote_senders (sender_addr, created_at) VALUES (?1, ?2)",
            params![clean, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub fn untrust_remote_sender(&self, sender_addr: &str) -> Result<(), StorageError> {
        let clean = sender_addr.trim().to_lowercase();
        self.conn.execute(
            "DELETE FROM trusted_remote_senders WHERE sender_addr = ?1",
            params![clean],
        )?;
        Ok(())
    }

    pub fn get_account_signature(&self, account_id: &str) -> Result<String, StorageError> {
        let sig: Option<String> = self
            .conn
            .query_row(
                "SELECT signature_text FROM account_signatures WHERE account_id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(sig.unwrap_or_default())
    }

    pub fn set_account_signature(
        &self,
        account_id: &str,
        signature_text: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO account_signatures (account_id, signature_text, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET
                signature_text = excluded.signature_text,
                updated_at = excluded.updated_at",
            params![account_id, signature_text, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub fn list_account_signatures(&self) -> Result<HashMap<String, String>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT account_id, signature_text FROM account_signatures")?;
        let mut map = HashMap::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            map.insert(r.get::<_, String>(0)?, r.get::<_, String>(1)?);
        }
        Ok(map)
    }

    pub fn list_signatures(&self) -> Result<Vec<Signature>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, account_id, html_body, text_body, is_default_new, is_default_reply, updated_at
             FROM signatures
             ORDER BY is_default_new DESC, is_default_reply DESC, updated_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Signature {
                id: r.get(0)?,
                name: r.get(1)?,
                account_id: r.get(2)?,
                html_body: r.get(3)?,
                text_body: r.get(4)?,
                is_default_new: r.get::<_, i32>(5)? != 0,
                is_default_reply: r.get::<_, i32>(6)? != 0,
                updated_at: r.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_signature(&self, sig: &Signature) -> Result<Signature, StorageError> {
        let mut saved = sig.clone();
        if saved.id.trim().is_empty() {
            saved.id = format!("sig_{}", uuid::Uuid::new_v4().simple());
        }
        saved.name = saved.name.trim().to_string();
        if saved.name.is_empty() {
            saved.name = "未命名签名".to_string();
        }
        saved.account_id = saved
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        saved.updated_at = Utc::now().timestamp();

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            if saved.is_default_new {
                if let Some(ref aid) = saved.account_id {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_new = 0 WHERE account_id = ?1 AND id != ?2",
                        params![aid, saved.id],
                    )?;
                } else {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_new = 0 WHERE account_id IS NULL AND id != ?1",
                        params![saved.id],
                    )?;
                }
            }
            if saved.is_default_reply {
                if let Some(ref aid) = saved.account_id {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_reply = 0 WHERE account_id = ?1 AND id != ?2",
                        params![aid, saved.id],
                    )?;
                } else {
                    self.conn.execute(
                        "UPDATE signatures SET is_default_reply = 0 WHERE account_id IS NULL AND id != ?1",
                        params![saved.id],
                    )?;
                }
            }
            self.conn.execute(
                "INSERT INTO signatures (
                    id, name, account_id, html_body, text_body, is_default_new, is_default_reply, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    account_id = excluded.account_id,
                    html_body = excluded.html_body,
                    text_body = excluded.text_body,
                    is_default_new = excluded.is_default_new,
                    is_default_reply = excluded.is_default_reply,
                    updated_at = excluded.updated_at",
                params![
                    saved.id,
                    saved.name,
                    saved.account_id,
                    saved.html_body,
                    saved.text_body,
                    i32::from(saved.is_default_new),
                    i32::from(saved.is_default_reply),
                    saved.updated_at,
                ],
            )?;
            Ok(())
        })();
        match op {
            Ok(()) => {
                self.commit_tx()?;
                Ok(saved)
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn delete_signature(&self, id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM signatures WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    pub fn set_default_signature(
        &self,
        account_id: Option<&str>,
        kind: &str,
        signature_id: Option<&str>,
    ) -> Result<(), StorageError> {
        let col = match kind {
            "new" => "is_default_new",
            "reply" => "is_default_reply",
            _ => {
                return Err(StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsupported signature default kind: {kind}"),
                )));
            }
        };
        let clean_acct = account_id.map(str::trim).filter(|s| !s.is_empty());
        let clean_sig = signature_id.map(str::trim).filter(|s| !s.is_empty());

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            if let Some(aid) = clean_acct {
                self.conn.execute(
                    &format!("UPDATE signatures SET {col} = 0 WHERE account_id = ?1"),
                    params![aid],
                )?;
            } else {
                self.conn.execute(
                    &format!("UPDATE signatures SET {col} = 0 WHERE account_id IS NULL"),
                    [],
                )?;
            }
            if let Some(sid) = clean_sig {
                self.conn.execute(
                    &format!("UPDATE signatures SET {col} = 1, updated_at = ?1 WHERE id = ?2"),
                    params![Utc::now().timestamp(), sid],
                )?;
            }
            Ok(())
        })();
        match op {
            Ok(()) => self.commit_tx(),
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn list_contacts(
        &self,
        query: Option<&str>,
        group_name: Option<&str>,
    ) -> Result<Vec<Contact>, StorageError> {
        let mut wheres: Vec<String> = Vec::new();
        let mut args: Vec<Value> = Vec::new();

        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(like_contains(q)));
            let n = args.len();
            wheres.push(format!(
                "(LOWER(display_name) LIKE ?{n} ESCAPE '\\' OR LOWER(email) LIKE ?{n} ESCAPE '\\' OR LOWER(group_name) LIKE ?{n} ESCAPE '\\' OR LOWER(notes) LIKE ?{n} ESCAPE '\\')"
            ));
        }
        if let Some(g) = group_name.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(Value::Text(g.to_string()));
            wheres.push(format!("group_name = ?{}", args.len()));
        }

        let where_sql = if wheres.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", wheres.join(" AND "))
        };
        let sql = format!(
            "SELECT id, display_name, email, group_name, notes, frequency, last_used_at, created_at
             FROM contacts{where_sql}
             ORDER BY frequency DESC, last_used_at DESC, LOWER(display_name) ASC, email ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok(Contact {
                id: r.get(0)?,
                display_name: r.get(1)?,
                email: r.get(2)?,
                group_name: r.get(3)?,
                notes: r.get(4)?,
                frequency: r.get::<_, i64>(5)?.max(0) as u32,
                last_used_at: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_contact(&self, contact: &Contact) -> Result<Contact, StorageError> {
        let clean_email = contact.email.trim().to_lowercase();
        if !clean_email.contains('@') || clean_email.contains(char::is_whitespace) {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid contact email: {}", contact.email),
            )));
        }
        let now = Utc::now().timestamp();
        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM contacts WHERE LOWER(email) = LOWER(?1)",
                params![clean_email],
                |r| r.get(0),
            )
            .optional()?;
        let id = if !contact.id.trim().is_empty() {
            contact.id.trim().to_string()
        } else if let Some(eid) = existing_id {
            eid
        } else {
            format!("cnt_{}", uuid::Uuid::new_v4().simple())
        };
        let display_name = if contact.display_name.trim().is_empty() {
            clean_email
                .split('@')
                .next()
                .unwrap_or(&clean_email)
                .to_string()
        } else {
            contact.display_name.trim().to_string()
        };
        let group_name = contact.group_name.trim().to_string();
        let notes = contact.notes.trim().to_string();

        self.conn.execute(
            "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(email) DO UPDATE SET
                display_name = excluded.display_name,
                group_name = excluded.group_name,
                notes = excluded.notes",
            params![
                id,
                display_name,
                clean_email,
                group_name,
                notes,
                i64::from(contact.frequency),
                contact.last_used_at,
                if contact.created_at > 0 { contact.created_at } else { now },
            ],
        )?;
        self.conn
            .query_row(
                "SELECT id, display_name, email, group_name, notes, frequency, last_used_at, created_at
                 FROM contacts WHERE email = ?1",
                params![clean_email],
                |r| {
                    Ok(Contact {
                        id: r.get(0)?,
                        display_name: r.get(1)?,
                        email: r.get(2)?,
                        group_name: r.get(3)?,
                        notes: r.get(4)?,
                        frequency: r.get::<_, i64>(5)?.max(0) as u32,
                        last_used_at: r.get(6)?,
                        created_at: r.get(7)?,
                    })
                },
            )
            .map_err(Into::into)
    }

    pub fn delete_contact(&self, id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM contacts WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    pub fn import_contacts_batch(
        &self,
        entries: &[ParsedVcardContact],
    ) -> Result<(usize, usize), StorageError> {
        let now = Utc::now().timestamp();
        let mut imported = 0usize;
        let mut updated = 0usize;
        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
            for entry in entries {
                let clean_email = entry.email.trim().to_lowercase();
                if !clean_email.contains('@') || clean_email.contains(char::is_whitespace) {
                    continue;
                }
                let existed: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT id FROM contacts WHERE email = ?1",
                        params![clean_email],
                        |r| r.get(0),
                    )
                    .optional()?;
                let display = if entry.display_name.trim().is_empty() {
                    clean_email
                        .split('@')
                        .next()
                        .unwrap_or(&clean_email)
                        .to_string()
                } else {
                    entry.display_name.trim().to_string()
                };
                if existed.is_some() {
                    self.conn.execute(
                        "UPDATE contacts SET
                            display_name = CASE WHEN TRIM(?1) != '' THEN ?1 ELSE display_name END,
                            group_name = CASE WHEN TRIM(?2) != '' THEN ?2 ELSE group_name END,
                            notes = CASE WHEN TRIM(?3) != '' THEN ?3 ELSE notes END
                         WHERE email = ?4",
                        params![display, entry.group_name.trim(), entry.notes.trim(), clean_email],
                    )?;
                    updated += 1;
                } else {
                    let id = format!("cnt_{}", uuid::Uuid::new_v4().simple());
                    self.conn.execute(
                        "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                        params![id, display, clean_email, entry.group_name.trim(), entry.notes.trim(), now],
                    )?;
                    imported += 1;
                }
            }
            Ok(())
        })();
        match op {
            Ok(()) => {
                self.commit_tx()?;
                Ok((imported, updated))
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn record_contact_usage(&self, raw_addrs: &[String]) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        for raw in raw_addrs {
            for (name, email) in extract_email_pairs(raw) {
                let existed: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT id FROM contacts WHERE email = ?1",
                        params![email],
                        |r| r.get(0),
                    )
                    .optional()?;
                if existed.is_some() {
                    self.conn.execute(
                        "UPDATE contacts
                         SET frequency = frequency + 1,
                             last_used_at = ?1,
                             display_name = CASE WHEN TRIM(display_name) = '' AND TRIM(?2) != '' THEN ?2 ELSE display_name END
                         WHERE email = ?3",
                        params![now, name, email],
                    )?;
                } else {
                    let id = format!("cnt_{}", uuid::Uuid::new_v4().simple());
                    let display = if name.trim().is_empty() {
                        email.split('@').next().unwrap_or(&email).to_string()
                    } else {
                        name
                    };
                    self.conn.execute(
                        "INSERT INTO contacts (id, display_name, email, group_name, notes, frequency, last_used_at, created_at)
                         VALUES (?1, ?2, ?3, '', '', 1, ?4, ?4)",
                        params![id, display, email, now],
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn suggest_contacts(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ContactSuggestion>, StorageError> {
        let q = query.trim().to_lowercase();
        let cap = limit.clamp(1, 50);
        let mut by_email: HashMap<String, ContactSuggestion> = HashMap::new();

        // 1. Saved contacts
        for c in self.list_contacts(None, None)? {
            let key = c.email.trim().to_lowercase();
            if key.is_empty() {
                continue;
            }
            by_email.insert(
                key.clone(),
                ContactSuggestion {
                    display_name: c.display_name,
                    email: key,
                    group_name: c.group_name,
                    frequency: c.frequency.saturating_add(1),
                    last_used_at: c.last_used_at,
                    is_saved_contact: true,
                },
            );
        }

        // 2. Historical message addresses (from / to / cc)
        let mut stmt = self.conn.prepare(
            "SELECT from_name, from_addr, to_addrs, cc_addrs, date_ts
             FROM messages
             ORDER BY date_ts DESC
             LIMIT 3000",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let from_name: Option<String> = r.get(0)?;
            let from_addr: String = r.get(1)?;
            let to_addrs: String = r.get(2)?;
            let cc_addrs: String = r.get(3)?;
            let date_ts: i64 = r.get(4)?;

            let mut pairs: Vec<(String, String)> = Vec::new();
            let clean_from = from_addr.trim().trim_matches(['<', '>']).to_lowercase();
            if clean_from.contains('@') && !clean_from.contains(char::is_whitespace) {
                pairs.push((from_name.unwrap_or_default().trim().to_string(), clean_from));
            }
            pairs.extend(extract_email_pairs(&to_addrs));
            pairs.extend(extract_email_pairs(&cc_addrs));

            for (name, email) in pairs {
                let entry = by_email
                    .entry(email.clone())
                    .or_insert_with(|| ContactSuggestion {
                        display_name: if name.is_empty() {
                            email.split('@').next().unwrap_or(&email).to_string()
                        } else {
                            name.clone()
                        },
                        email,
                        group_name: String::new(),
                        frequency: 0,
                        last_used_at: date_ts,
                        is_saved_contact: false,
                    });
                entry.frequency = entry.frequency.saturating_add(1);
                if date_ts > entry.last_used_at {
                    entry.last_used_at = date_ts;
                }
                if !name.is_empty()
                    && (entry.display_name.is_empty()
                        || entry.display_name == entry.email.split('@').next().unwrap_or(""))
                {
                    entry.display_name = name;
                }
            }
        }

        let mut list: Vec<ContactSuggestion> = by_email
            .into_values()
            .filter(|c| {
                if q.is_empty() {
                    return true;
                }
                c.email.contains(&q)
                    || c.display_name.to_lowercase().contains(&q)
                    || c.group_name.to_lowercase().contains(&q)
            })
            .collect();

        list.sort_by(|a, b| {
            let a_prefix = if !q.is_empty()
                && (a.email.starts_with(&q) || a.display_name.to_lowercase().starts_with(&q))
            {
                1u8
            } else {
                0u8
            };
            let b_prefix = if !q.is_empty()
                && (b.email.starts_with(&q) || b.display_name.to_lowercase().starts_with(&q))
            {
                1u8
            } else {
                0u8
            };
            b_prefix
                .cmp(&a_prefix)
                .then_with(|| b.is_saved_contact.cmp(&a.is_saved_contact))
                .then_with(|| b.frequency.cmp(&a.frequency))
                .then_with(|| b.last_used_at.cmp(&a.last_used_at))
                .then_with(|| a.email.cmp(&b.email))
        });
        list.truncate(cap);
        Ok(list)
    }

    pub fn add_label_to_message(&self, message_id: &str, label_name: &str) -> Result<(), StorageError> {
        let clean = label_name.trim();
        if clean.is_empty() {
            return Ok(());
        }
        let existing_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM labels WHERE LOWER(name) = LOWER(?1)",
                params![clean],
                |r| r.get(0),
            )
            .optional()?;
        let label_id = match existing_id {
            Some(id) => id,
            None => {
                let id = format!("lbl_{}", uuid::Uuid::new_v4().simple());
                self.conn.execute(
                    "INSERT INTO labels (id, name) VALUES (?1, ?2)",
                    params![id, clean],
                )?;
                id
            }
        };
        self.conn.execute(
            "INSERT OR IGNORE INTO message_labels (message_id, label_id) VALUES (?1, ?2)",
            params![message_id, label_id],
        )?;
        Ok(())
    }

    pub fn remove_label_from_message(
        &self,
        message_id: &str,
        label_name: &str,
    ) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "DELETE FROM message_labels
             WHERE message_id = ?1
               AND label_id IN (SELECT id FROM labels WHERE LOWER(name) = LOWER(?2))",
            params![message_id, label_name.trim()],
        )?;
        Ok(n > 0)
    }

    pub fn list_labels_with_counts(&self) -> Result<Vec<LabelWithCounts>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT l.id, l.name, l.color,
                    COUNT(ml.message_id) AS total_count,
                    COALESCE(SUM(CASE WHEN m.is_read = 0 THEN 1 ELSE 0 END), 0) AS unread_count
             FROM labels l
             LEFT JOIN message_labels ml ON ml.label_id = l.id
             LEFT JOIN messages m ON m.id = ml.message_id
             GROUP BY l.id, l.name, l.color
             ORDER BY LOWER(l.name) ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LabelWithCounts {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                total_count: r.get::<_, i64>(3)?.max(0) as u32,
                unread_count: r.get::<_, i64>(4)?.max(0) as u32,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_label(
        &self,
        id: Option<&str>,
        name: &str,
        color: &str,
    ) -> Result<Label, StorageError> {
        let clean_name = name.trim();
        let clean_color = if color.trim().is_empty() {
            "#3b82f6"
        } else {
            color.trim()
        };
        if let Some(existing_id) = id.filter(|s| !s.trim().is_empty()) {
            self.conn.execute(
                "INSERT INTO labels (id, name, color) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color",
                params![existing_id, clean_name, clean_color],
            )?;
            return Ok(Label {
                id: existing_id.to_string(),
                name: clean_name.to_string(),
                color: clean_color.to_string(),
            });
        }
        if let Some(found_id) = self
            .conn
            .query_row(
                "SELECT id FROM labels WHERE LOWER(name) = LOWER(?1)",
                params![clean_name],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            self.conn.execute(
                "UPDATE labels SET name = ?1, color = ?2 WHERE id = ?3",
                params![clean_name, clean_color, found_id],
            )?;
            return Ok(Label {
                id: found_id,
                name: clean_name.to_string(),
                color: clean_color.to_string(),
            });
        }
        let new_id = format!("lbl_{}", uuid::Uuid::new_v4().simple());
        self.conn.execute(
            "INSERT INTO labels (id, name, color) VALUES (?1, ?2, ?3)",
            params![new_id, clean_name, clean_color],
        )?;
        Ok(Label {
            id: new_id,
            name: clean_name.to_string(),
            color: clean_color.to_string(),
        })
    }

    pub fn delete_label(&self, label_id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM labels WHERE id = ?1", params![label_id])?;
        Ok(n > 0)
    }

    pub fn get_labels_for_messages(
        &self,
        message_ids: &[String],
    ) -> Result<HashMap<String, Vec<Label>>, StorageError> {
        let mut map: HashMap<String, Vec<Label>> = HashMap::new();
        if message_ids.is_empty() {
            return Ok(map);
        }
        let mut stmt = self.conn.prepare(
            "SELECT l.id, l.name, l.color
             FROM labels l
             INNER JOIN message_labels ml ON ml.label_id = l.id
             WHERE ml.message_id = ?1
             ORDER BY LOWER(l.name) ASC",
        )?;
        for mid in message_ids {
            let rows = stmt
                .query_map(params![mid], |r| {
                    Ok(Label {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        color: r.get(2)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            if !rows.is_empty() {
                map.insert(mid.clone(), rows);
            }
        }
        Ok(map)
    }

    pub fn set_messages_label(
        &self,
        message_ids: &[String],
        label_name: &str,
        attach: bool,
    ) -> Result<usize, StorageError> {
        let mut count = 0usize;
        for mid in message_ids {
            if attach {
                self.add_label_to_message(mid, label_name)?;
                count += 1;
            } else if self.remove_label_from_message(mid, label_name)? {
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn list_filters(&self) -> Result<Vec<FilterRule>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, enabled, priority, match_mode, account_id,
                    conditions_json, actions_json, stop_processing, created_at, updated_at
             FROM filters
             ORDER BY priority ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let match_raw: String = r.get(4)?;
            let cond_raw: String = r.get(6)?;
            let act_raw: String = r.get(7)?;
            let conditions: Vec<FilterCondition> = serde_json::from_str(&cond_raw).unwrap_or_default();
            let actions: Vec<FilterAction> = serde_json::from_str(&act_raw).unwrap_or_default();
            Ok(FilterRule {
                id: r.get(0)?,
                name: r.get(1)?,
                enabled: r.get::<_, i32>(2)? != 0,
                priority: r.get(3)?,
                match_mode: if match_raw == "any" {
                    FilterMatchMode::Any
                } else {
                    FilterMatchMode::All
                },
                account_id: r.get(5)?,
                conditions,
                actions,
                stop_processing: r.get::<_, i32>(8)? != 0,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_filter(&self, rule: &FilterRule) -> Result<(), StorageError> {
        let cond_json = serde_json::to_string(&rule.conditions)?;
        let act_json = serde_json::to_string(&rule.actions)?;
        let mode = match rule.match_mode {
            FilterMatchMode::All => "all",
            FilterMatchMode::Any => "any",
        };
        self.conn.execute(
            "INSERT INTO filters (
                id, name, enabled, priority, match_mode, account_id,
                conditions_json, actions_json, stop_processing, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                enabled = excluded.enabled,
                priority = excluded.priority,
                match_mode = excluded.match_mode,
                account_id = excluded.account_id,
                conditions_json = excluded.conditions_json,
                actions_json = excluded.actions_json,
                stop_processing = excluded.stop_processing,
                updated_at = excluded.updated_at",
            params![
                rule.id,
                rule.name.trim(),
                i32::from(rule.enabled),
                rule.priority,
                mode,
                rule.account_id,
                cond_json,
                act_json,
                i32::from(rule.stop_processing),
                rule.created_at,
                rule.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_filter(&self, filter_id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM filters WHERE id = ?1", params![filter_id])?;
        Ok(n > 0)
    }

    pub fn reorder_filters(&self, ordered_ids: &[String]) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        for (idx, fid) in ordered_ids.iter().enumerate() {
            self.conn.execute(
                "UPDATE filters SET priority = ?1, updated_at = ?2 WHERE id = ?3",
                params![((idx + 1) * 10) as i32, now, fid],
            )?;
        }
        Ok(())
    }

    /// Evaluate and optionally apply all enabled filter rules to a single stored message.
    pub fn apply_filters_to_message(
        &self,
        message_id: &str,
        dry_run: bool,
    ) -> Result<FilterEvalPlan, StorageError> {
        let rules = self.list_filters()?;
        self.apply_given_filters_to_message(&rules, message_id, dry_run)
    }

    fn apply_given_filters_to_message(
        &self,
        rules: &[FilterRule],
        message_id: &str,
        dry_run: bool,
    ) -> Result<FilterEvalPlan, StorageError> {
        let Some(detail) = self.get_message_detail(message_id)? else {
            return Ok(FilterEvalPlan::default());
        };
        let plan = evaluate_filters(rules, &detail);
        if dry_run || !plan.has_matches() {
            return Ok(plan);
        }

        if plan.mark_read || plan.mark_unread || plan.star {
            let read_opt = if plan.mark_read {
                Some(true)
            } else if plan.mark_unread {
                Some(false)
            } else {
                None
            };
            let _ = self.set_message_flags(message_id, read_opt, plan.star.then_some(true))?;
        }
        for label_name in &plan.add_labels {
            self.add_label_to_message(message_id, label_name)?;
        }
        if let Some(ref target_fld) = plan.move_to_folder_id {
            let _ = self.move_message_to_folder(message_id, target_fld)?;
        } else if plan.archive {
            let mut fld =
                self.get_or_create_folder(&detail.header.account_id, "Archive", FolderRole::Archive)?;
            if fld.display_name == "Archive" {
                fld.display_name = "归档".to_string();
                let _ = self.upsert_folder(&fld);
            }
            let _ = self.move_message_to_folder(message_id, &fld.id)?;
        } else if plan.move_to_trash {
            let mut fld =
                self.get_or_create_folder(&detail.header.account_id, "Trash", FolderRole::Trash)?;
            if fld.display_name == "Trash" {
                fld.display_name = "已删除".to_string();
                let _ = self.upsert_folder(&fld);
            }
            let _ = self.move_message_to_folder(message_id, &fld.id)?;
        } else if plan.move_to_junk {
            let mut fld =
                self.get_or_create_folder(&detail.header.account_id, "Junk", FolderRole::Junk)?;
            if fld.display_name == "Junk" {
                fld.display_name = "垃圾邮件".to_string();
                let _ = self.upsert_folder(&fld);
            }
            let _ = self.move_message_to_folder(message_id, &fld.id)?;
        }
        Ok(plan)
    }

    /// Run all enabled (or specified) filters across a folder, supporting dry-run hit preview.
    pub fn run_filters_on_folder(
        &self,
        folder_id: &str,
        filter_ids: Option<&[String]>,
        dry_run: bool,
    ) -> Result<FilterRunReport, StorageError> {
        let mut rules = self.list_filters()?;
        if let Some(ids) = filter_ids
            && !ids.is_empty()
        {
            rules.retain(|r| ids.iter().any(|id| id == &r.id));
        }
        let msgs = self.list_folder_messages(folder_id, 5_000, 0)?;
        let mut report = FilterRunReport {
            scanned: msgs.len(),
            matched: 0,
            dry_run,
            previews: Vec::new(),
        };
        for m in msgs {
            let plan = self.apply_given_filters_to_message(&rules, &m.id, dry_run)?;
            if plan.has_matches() {
                report.matched += 1;
                if report.previews.len() < 50 {
                    let mut actions = Vec::new();
                    if plan.mark_read {
                        actions.push("标为已读".to_string());
                    }
                    if plan.mark_unread {
                        actions.push("标为未读".to_string());
                    }
                    if plan.star {
                        actions.push("加星标".to_string());
                    }
                    for lbl in &plan.add_labels {
                        actions.push(format!("贴标签:{lbl}"));
                    }
                    if let Some(ref fid) = plan.move_to_folder_id {
                        actions.push(format!("移动:{fid}"));
                    } else if plan.archive {
                        actions.push("归档".to_string());
                    } else if plan.move_to_trash {
                        actions.push("移至已删除".to_string());
                    } else if plan.move_to_junk {
                        actions.push("移至垃圾邮件".to_string());
                    }
                    report.previews.push(FilterMatchPreview {
                        message_id: m.id,
                        subject: m.subject,
                        from_addr: m.from_addr,
                        matched_rules: plan.matched_rule_names,
                        actions_summary: actions,
                    });
                }
            }
        }
        Ok(report)
    }

    pub fn list_mcp_audit_log(&self, limit: usize) -> Result<Vec<AuditLogEntry>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, ts, transport, tool_name, account_id, args_digest, allowed, outcome, detail
             FROM mcp_audit_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |r| {
            Ok(AuditLogEntry {
                id: r.get(0)?,
                ts: r.get(1)?,
                transport: r.get(2)?,
                tool_name: r.get(3)?,
                account_id: r.get(4)?,
                args_digest: r.get(5)?,
                allowed: r.get::<_, i32>(6)? != 0,
                outcome: r.get(7)?,
                detail: r.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}

fn row_to_account(r: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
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

fn row_to_message_header(r: &rusqlite::Row<'_>) -> rusqlite::Result<MessageHeader> {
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
    })
}

fn like_contains(term: &str) -> String {
    let escaped = term
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn iso_date_start_ts(iso: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok()?;
    Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?).timestamp())
}

fn iso_date_end_ts(iso: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok()?;
    Some(Utc.from_utc_datetime(&d.and_hms_opt(23, 59, 59)?).timestamp())
}

fn kind_to_str(k: AccountKind) -> &'static str {
    match k {
        AccountKind::Imap => "imap",
        AccountKind::LocalArchive => "local_archive",
    }
}

fn str_to_kind(s: &str) -> AccountKind {
    match s {
        "local_archive" => AccountKind::LocalArchive,
        _ => AccountKind::Imap,
    }
}

fn tls_to_str(t: TlsMode) -> &'static str {
    match t {
        TlsMode::ImplicitTls => "implicit_tls",
        TlsMode::StartTls => "start_tls",
    }
}

fn str_to_tls(s: &str) -> TlsMode {
    match s {
        "start_tls" => TlsMode::StartTls,
        _ => TlsMode::ImplicitTls,
    }
}

fn role_to_str(r: FolderRole) -> &'static str {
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

fn str_to_role(s: &str) -> FolderRole {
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

fn extract_email_pairs(raw: &str) -> Vec<(String, String)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_store() -> StorageStore {
        let store = StorageStore::open_in_memory().expect("open in-memory db");
        store
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "alice@qq.com".into(),
                display_name: "Alice".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "alice@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .expect("upsert account");
        store
            .upsert_folder(&Folder {
                id: "fld_inbox".into(),
                account_id: "acc1".into(),
                imap_name: "INBOX".into(),
                display_name: "收件箱".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 10,
                unread_count: 2,
            })
            .expect("upsert folder");

        let msgs = vec![
            MessageDetail {
                header: MessageHeader {
                    id: "m1".into(),
                    account_id: "acc1".into(),
                    folder_id: "fld_inbox".into(),
                    imap_uid: Some(1),
                    rfc_message_id: Some("<m1@qq.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_m1".into(),
                    subject: "2026年Q3增值税专用发票确认".into(),
                    from_name: Some("财务部".into()),
                    from_addr: "finance@partner.cn".into(),
                    to_addrs: "alice@qq.com".into(),
                    cc_addrs: "".into(),
                    date_ts: 1_782_000_000,
                    snippet: "请查收附件中的增值税发票与采购合同".into(),
                    is_read: false,
                    is_starred: true,
                    has_attachment: true,
                    size_bytes: 24_000,
                    eml_rel_path: "Mail/acc1/INBOX/2026-06/1782000000_m1.eml".into(),
                    content_sha256: "sha_m1".into(),
                },
                text_body: "你好，请核对 2026预算 以及增值税发票金额。".into(),
                html_body: None,
                attachments: vec![AttachmentMeta {
                    id: "a1".into(),
                    message_id: "m1".into(),
                    filename: "2026预算清单.xlsx".into(),
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into(),
                    size_bytes: 18_000,
                    content_id: None,
                    part_index: 0,
                }],
            },
            MessageDetail {
                header: MessageHeader {
                    id: "m2".into(),
                    account_id: "acc1".into(),
                    folder_id: "fld_inbox".into(),
                    imap_uid: None, // Offline imported message coexisting in same folder
                    rfc_message_id: Some("<m2@163.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_m2".into(),
                    subject: "ARM64 Rust 客户端架构评审".into(),
                    from_name: Some("王工".into()),
                    from_addr: "wang@163.com".into(),
                    to_addrs: "alice@qq.com".into(),
                    cc_addrs: "".into(),
                    date_ts: 1_782_100_000,
                    snippet: "讨论 RustyFox 的 IMAP IDLE 与 MCP 并发设计".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 5_200,
                    eml_rel_path: "Mail/acc1/INBOX/2026-06/1782100000_m2.eml".into(),
                    content_sha256: "sha_m2".into(),
                },
                text_body: "RustyFox 在 Windows ARM64 原生运行良好，待确认 163 邮箱 ID 握手。".into(),
                html_body: None,
                attachments: vec![],
            },
        ];

        for m in msgs {
            store.insert_message(&m).expect("insert msg");
        }
        store
    }

    #[test]
    fn searches_1_char_2_char_3plus_char_cjk_and_mixed_queries() {
        let store = seed_store();

        assert_eq!(store.search_messages("税", 20).expect("1-char").len(), 1);
        assert_eq!(store.search_messages("发票", 20).expect("2-char").len(), 1);
        assert_eq!(store.search_messages("增值税", 20).expect("3-char").len(), 1);
        assert_eq!(
            store
                .search_messages("has:attachment is:unread 2026预算 发票", 20)
                .expect("mixed")
                .len(),
            1
        );
        assert_eq!(
            store
                .search_messages("from:163.com ARM64 握手", 20)
                .expect("latin+cjk")
                .len(),
            1
        );
        let neg = store.search_messages("-发票", 20).expect("neg");
        assert_eq!(neg.len(), 1);
        assert_eq!(neg[0].id, "m2");
    }

    #[test]
    fn allows_multiple_null_imap_uids_in_same_folder() {
        let store = seed_store();
        let m3 = MessageDetail {
            header: MessageHeader {
                id: "m3".into(),
                account_id: "acc1".into(),
                folder_id: "fld_inbox".into(),
                imap_uid: None,
                rfc_message_id: Some("<m3@local>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_m3".into(),
                subject: "离线导入第二封".into(),
                from_name: None,
                from_addr: "archive@local".into(),
                to_addrs: "alice@qq.com".into(),
                cc_addrs: "".into(),
                date_ts: 1_782_200_000,
                snippet: "测试多封 NULL imap_uid 共存".into(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 100,
                eml_rel_path: "Mail/acc1/INBOX/2026-06/1782200000_m3.eml".into(),
                content_sha256: "sha_m3".into(),
            },
            text_body: "测试多封 NULL imap_uid 共存".into(),
            html_body: None,
            attachments: vec![],
        };
        store.insert_message(&m3).expect("insert second null uid");
        assert_eq!(store.search_messages("离线导入", 10).expect("q").len(), 1);
    }

    #[test]
    fn counts_mcp_sends_in_rolling_window() {
        let store = seed_store();
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: 1000,
                transport: "stdio",
                tool_name: "send_email",
                account_id: Some("acc1"),
                args_digest: "d1",
                allowed: true,
                outcome: "ok",
                detail: "",
            })
            .expect("audit 1");
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: 2000,
                transport: "http",
                tool_name: "reply_email",
                account_id: Some("acc1"),
                args_digest: "d2",
                allowed: true,
                outcome: "ok",
                detail: "",
            })
            .expect("audit 2");
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: 2100,
                transport: "stdio",
                tool_name: "send_email",
                account_id: Some("acc1"),
                args_digest: "d3",
                allowed: false,
                outcome: "denied",
                detail: "",
            })
            .expect("audit 3");
        assert_eq!(store.count_recent_mcp_sends(1500).expect("window"), 1);
        assert_eq!(store.count_recent_mcp_sends(500).expect("window"), 2);
    }

    #[test]
    fn labels_and_filters_crud_dry_run_and_apply() {
        use rustyfox_core::filters::{FilterAction, FilterCondition, FilterField, FilterMatchMode, FilterOp, FilterRule};

        let store = seed_store();
        let lbl = store.upsert_label(None, "财务", "#d97706").expect("upsert label");
        assert_eq!(lbl.color, "#d97706");

        let rule = FilterRule {
            id: "flt_1".into(),
            name: "发票自动归类".into(),
            enabled: true,
            priority: 10,
            match_mode: FilterMatchMode::All,
            account_id: None,
            conditions: vec![FilterCondition {
                field: FilterField::Subject,
                op: FilterOp::Contains,
                value: "发票".into(),
            }],
            actions: vec![
                FilterAction::AddLabel { label_name: "财务".into() },
                FilterAction::Star,
            ],
            stop_processing: true,
            created_at: 100,
            updated_at: 100,
        };
        store.upsert_filter(&rule).expect("upsert filter");
        assert_eq!(store.list_filters().expect("list filters").len(), 1);

        // Dry run previews hit without mutating DB
        let dry = store
            .run_filters_on_folder("fld_inbox", None, true)
            .expect("dry run");
        assert!(dry.dry_run);
        assert_eq!(dry.matched, 1);
        assert_eq!(store.list_labels_with_counts().expect("counts")[0].total_count, 0);

        // Real execution applies label + star
        let real = store
            .run_filters_on_folder("fld_inbox", None, false)
            .expect("real run");
        assert!(!real.dry_run);
        assert_eq!(real.matched, 1);
        let counts = store.list_labels_with_counts().expect("counts after");
        assert_eq!(counts[0].total_count, 1);
        assert_eq!(store.search_messages("label:财务", 10).expect("label search").len(), 1);

        // Delete label cleans up message_labels via cascade
        assert!(store.delete_label(&lbl.id).expect("del label"));
        assert!(store.list_labels_with_counts().expect("empty labels").is_empty());
    }

    #[test]
    fn reserves_send_slot_atomically_and_updates_outcome() {
        let store = seed_store();
        let rec = McpAuditRecord {
            ts: 2000,
            transport: "stdio",
            tool_name: "send_email",
            account_id: Some("acc1"),
            args_digest: "d1",
            allowed: true,
            outcome: "pending",
            detail: "sending",
        };
        let r1 = store
            .reserve_mcp_send_slot(1000, 1, &rec)
            .expect("reserve 1");
        let audit_id = match r1 {
            SendSlotReservation::Reserved { audit_id } => audit_id,
            other => panic!("expected Reserved, got {other:?}"),
        };

        let r2 = store
            .reserve_mcp_send_slot(1000, 1, &rec)
            .expect("reserve 2");
        assert_eq!(r2, SendSlotReservation::RateLimited { recent_sends: 1 });

        store
            .update_mcp_audit_outcome(audit_id, false, "smtp_error", "timeout")
            .expect("mark smtp_error");
        let r3 = store
            .reserve_mcp_send_slot(1000, 1, &rec)
            .expect("reserve 3 after error");
        assert!(matches!(r3, SendSlotReservation::Reserved { .. }));
    }

    #[test]
    fn moves_and_deletes_eml_ssot_consistently_with_rebuild_index() {
        use crate::mbox::rebuild_index;
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};

        let dir = std::env::temp_dir().join(format!("rustyfox_ssot_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        store
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "a@qq.com".into(),
                display_name: "A".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "a@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .unwrap();
        let inbox = store.get_or_create_folder("acc1", "INBOX", FolderRole::Inbox).unwrap();
        let mut archive = store.get_or_create_folder("acc1", "Archive", FolderRole::Archive).unwrap();
        archive.display_name = "Archive".into();
        store.upsert_folder(&archive).unwrap();

        let raw1 = b"From: x@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <ssot1@qq.com>\r\nSubject: KeepMoved\r\nDate: Fri, 20 Dec 2026 08:00:00 +0000\r\n\r\nBody1\r\n";
        let (rel1, sha1) = eml_store.write_eml("acc1", "INBOX", 1_797_753_600, "m1", raw1).unwrap();
        let d1 = parse_eml_bytes(
            raw1,
            ParseEmlParams {
                id: "m1".into(),
                account_id: "acc1",
                folder_id: &inbox.id,
                imap_uid: Some(10),
                eml_rel_path: rel1.clone(),
                content_sha256: sha1,
                is_read: true,
                is_starred: false,
            },
        );
        store.insert_message(&d1).unwrap();

        let raw2 = b"From: y@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <ssot2@qq.com>\r\nSubject: DeleteForever\r\nDate: Fri, 20 Dec 2026 09:00:00 +0000\r\n\r\nBody2\r\n";
        let (rel2, sha2) = eml_store.write_eml("acc1", "INBOX", 1_797_757_200, "m2", raw2).unwrap();
        let d2 = parse_eml_bytes(
            raw2,
            ParseEmlParams {
                id: "m2".into(),
                account_id: "acc1",
                folder_id: &inbox.id,
                imap_uid: Some(11),
                eml_rel_path: rel2.clone(),
                content_sha256: sha2,
                is_read: true,
                is_starred: false,
            },
        );
        store.insert_message(&d2).unwrap();

        // Move m1 -> Archive: old .eml gone, new .eml exists in Archive tree, imap_uid cleared
        assert!(store.move_message_to_folder("m1", &archive.id).unwrap());
        let moved_d1 = store.get_message_detail("m1").unwrap().unwrap();
        assert_eq!(moved_d1.header.folder_id, archive.id);
        assert!(moved_d1.header.imap_uid.is_none());
        assert_ne!(moved_d1.header.eml_rel_path, rel1);
        assert!(!eml_store.resolve_rel_path(&rel1).unwrap().exists());
        assert!(eml_store.resolve_rel_path(&moved_d1.header.eml_rel_path).unwrap().is_file());

        // Permanently delete m2: .eml removed from disk
        assert!(store.delete_message_permanently("m2").unwrap());
        assert!(!eml_store.resolve_rel_path(&rel2).unwrap().exists());

        // Rebuild index from disk SSOT: only m1 survives and lands in Archive
        drop(store);
        std::fs::remove_file(&db_path).unwrap();
        let fresh = StorageStore::open_file(&db_path).unwrap();
        fresh
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "a@qq.com".into(),
                display_name: "A".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "a@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .unwrap();
        let rebuilt = rebuild_index(&fresh, &eml_store, 100).unwrap();
        assert_eq!(rebuilt.imported, 1);
        let hits = fresh.search_messages("KeepMoved", 10).unwrap();
        assert_eq!(hits.len(), 1);
        let rebuilt_folder = fresh.get_folder(&hits[0].folder_id).unwrap().unwrap();
        assert_eq!(rebuilt_folder.role, FolderRole::Archive);
        assert!(fresh.search_messages("DeleteForever", 10).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aggregates_reply_threads_and_paginates_search() {
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};

        let store = seed_store();
        let root_raw = b"From: alice@qq.com\r\nTo: bob@163.com\r\nMessage-ID: <root@qq.com>\r\nSubject: Q4 Budget\r\nDate: Fri, 20 Dec 2026 08:00:00 +0000\r\n\r\nInitial\r\n";
        let reply_raw = b"From: bob@163.com\r\nTo: alice@qq.com\r\nMessage-ID: <rep1@163.com>\r\nIn-Reply-To: <root@qq.com>\r\nReferences: <root@qq.com>\r\nSubject: Re: Q4 Budget\r\nDate: Fri, 20 Dec 2026 09:00:00 +0000\r\n\r\nReply 1\r\n";
        let subj_raw = b"From: carol@qq.com\r\nTo: alice@qq.com\r\nMessage-ID: <rep2@qq.com>\r\nSubject: =?UTF-8?B?5Zue5aSN77yaUTQgQnVkZ2V0?=\r\nDate: Fri, 20 Dec 2026 10:00:00 +0000\r\n\r\nReply 2\r\n";

        for (id, raw, ts) in [("tr_1", root_raw.as_slice(), 100), ("tr_2", reply_raw.as_slice(), 200), ("tr_3", subj_raw.as_slice(), 300)] {
            let mut d = parse_eml_bytes(
                raw,
                ParseEmlParams {
                    id: id.into(),
                    account_id: "acc1",
                    folder_id: "fld_inbox",
                    imap_uid: None,
                    eml_rel_path: format!("Mail/acc1/INBOX/2026-12/{ts}_{id}.eml"),
                    content_sha256: id.into(),
                    is_read: true,
                    is_starred: false,
                },
            );
            d.header.date_ts = ts;
            store.insert_message(&d).unwrap();
        }

        let m1 = store.get_message_detail("tr_1").unwrap().unwrap();
        let m2 = store.get_message_detail("tr_2").unwrap().unwrap();
        let m3 = store.get_message_detail("tr_3").unwrap().unwrap();
        assert_eq!(m1.header.thread_id, m2.header.thread_id);
        assert_eq!(m1.header.thread_id, m3.header.thread_id);
        assert_eq!(store.get_thread_messages(&m1.header.thread_id).unwrap().len(), 3);

        let (p1, total) = store.search_messages_page("Budget", Some("acc1"), Some("fld_inbox"), 2, 0).unwrap();
        assert_eq!(total, 3);
        assert_eq!(p1.len(), 2);
        let (p2, total2) = store.search_messages_page("Budget", Some("acc1"), Some("fld_inbox"), 2, 2).unwrap();
        assert_eq!(total2, 3);
        assert_eq!(p2.len(), 1);
    }

    #[test]
    fn account_and_folder_lifecycle_preserves_ssot_through_rebuild_index() {
        use crate::rebuild_index;
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};
        use uuid::Uuid;

        let dir = std::env::temp_dir().join(format!("rustyfox_m1b_life_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct1 = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "Alice".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        let acct2 = Account::new_local_archive("acc2", "Archive2");
        store.upsert_account(&acct1).unwrap();
        store.upsert_account(&acct2).unwrap();

        let mut custom_fld = store.get_or_create_folder("acc1", "Projects", FolderRole::Custom).unwrap();
        custom_fld.display_name = "项目旧名".into();
        store.upsert_folder(&custom_fld).unwrap();

        let mut trash_fld = store.get_or_create_folder("acc1", "Trash", FolderRole::Trash).unwrap();
        trash_fld.display_name = "已删除".into();
        store.upsert_folder(&trash_fld).unwrap();

        let mut del_fld = store.get_or_create_folder("acc1", "Temp", FolderRole::Custom).unwrap();
        del_fld.display_name = "临时目录".into();
        store.upsert_folder(&del_fld).unwrap();

        let raw_keep = b"From: x@qq.com\r\nTo: a@qq.com\r\nSubject: RenameKeep\r\n\r\nBody keep\r\n";
        let (rel1, sha1) = eml_store.write_eml("acc1", "项目旧名", 1_700_000_000, "m_keep", raw_keep).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_keep,
                ParseEmlParams {
                    id: "m_keep".into(),
                    account_id: "acc1",
                    folder_id: &custom_fld.id,
                    imap_uid: Some(11),
                    eml_rel_path: rel1.clone(),
                    content_sha256: sha1,
                    is_read: false,
                    is_starred: false,
                },
            ))
            .unwrap();

        let raw_trash = b"From: x@qq.com\r\nTo: a@qq.com\r\nSubject: TrashGone\r\n\r\nBody trash\r\n";
        let (rel2, sha2) = eml_store.write_eml("acc1", "已删除", 1_700_000_001, "m_trash", raw_trash).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_trash,
                ParseEmlParams {
                    id: "m_trash".into(),
                    account_id: "acc1",
                    folder_id: &trash_fld.id,
                    imap_uid: Some(12),
                    eml_rel_path: rel2.clone(),
                    content_sha256: sha2,
                    is_read: false,
                    is_starred: false,
                },
            ))
            .unwrap();

        let raw_del = b"From: x@qq.com\r\nTo: a@qq.com\r\nSubject: FolderGone\r\n\r\nBody temp\r\n";
        let (rel3, sha3) = eml_store.write_eml("acc1", "临时目录", 1_700_000_002, "m_del", raw_del).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_del,
                ParseEmlParams {
                    id: "m_del".into(),
                    account_id: "acc1",
                    folder_id: &del_fld.id,
                    imap_uid: Some(13),
                    eml_rel_path: rel3.clone(),
                    content_sha256: sha3,
                    is_read: false,
                    is_starred: false,
                },
            ))
            .unwrap();

        // 1. mark_folder_all_read
        let (marked, unread_uids) = store.mark_folder_all_read(&custom_fld.id).unwrap();
        assert_eq!(marked, 1);
        assert_eq!(unread_uids, vec![11]);
        assert!(store.get_message_detail("m_keep").unwrap().unwrap().header.is_read);

        // 2. rename_folder moves .eml on disk & updates eml_rel_path
        let renamed = store.rename_folder(&custom_fld.id, "ProjectsNew", "项目新名").unwrap();
        assert_eq!(renamed.display_name, "项目新名");
        let after_rename = store.get_message_detail("m_keep").unwrap().unwrap();
        assert!(after_rename.header.eml_rel_path.contains("项目新名"));
        assert!(!eml_store.resolve_rel_path(&rel1).unwrap().exists());
        assert!(eml_store.resolve_rel_path(&after_rename.header.eml_rel_path).unwrap().is_file());

        // 3. empty_trash_folder rejects custom folder, succeeds on Trash & removes .eml
        assert!(store.empty_trash_folder(&custom_fld.id).is_err());
        let (emptied, trash_uids) = store.empty_trash_folder(&trash_fld.id).unwrap();
        assert_eq!(emptied, 1);
        assert_eq!(trash_uids, vec![12]);
        assert!(!eml_store.resolve_rel_path(&rel2).unwrap().exists());

        // 4. delete_folder deletes SQLite + FTS + .eml
        let del_count = store.delete_folder(&del_fld.id).unwrap();
        assert_eq!(del_count, 1);
        assert!(!eml_store.resolve_rel_path(&rel3).unwrap().exists());
        assert!(store.search_messages("FolderGone", 10).unwrap().is_empty());

        // 5. rebuild_index sees ONLY m_keep under 项目新名, no resurrection
        let fresh_db = dir.join("rebuilt.db");
        let fresh = StorageStore::open_file(&fresh_db).unwrap();
        let stats = rebuild_index(&fresh, &eml_store, 100).unwrap();
        assert_eq!(stats.imported, 1);
        assert_eq!(fresh.search_messages("RenameKeep", 10).unwrap().len(), 1);
        assert!(fresh.search_messages("TrashGone", 10).unwrap().is_empty());
        assert!(fresh.search_messages("FolderGone", 10).unwrap().is_empty());
        let rebuilt_folders = fresh.list_folders("acc1").unwrap();
        assert_eq!(rebuilt_folders.len(), 1);
        assert_eq!(rebuilt_folders[0].display_name, "项目新名");
        drop(fresh);

        // 6. delete_account: delete_local_emls=false keeps Mail/acc1; true deletes Mail/acc2
        let raw_a2 = b"From: b@qq.com\r\nTo: c@qq.com\r\nSubject: Acc2Msg\r\n\r\nBody2\r\n";
        let (rel_a2, sha_a2) = eml_store.write_eml("acc2", "INBOX", 1_700_000_003, "m_a2", raw_a2).unwrap();
        let a2_fld = store.get_or_create_folder("acc2", "INBOX", FolderRole::Inbox).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_a2,
                ParseEmlParams {
                    id: "m_a2".into(),
                    account_id: "acc2",
                    folder_id: &a2_fld.id,
                    imap_uid: None,
                    eml_rel_path: rel_a2.clone(),
                    content_sha256: sha_a2,
                    is_read: true,
                    is_starred: false,
                },
            ))
            .unwrap();

        assert!(store.delete_account("acc1", false).unwrap());
        assert!(store.get_account("acc1").unwrap().is_none());
        assert!(eml_store.resolve_rel_path(&after_rename.header.eml_rel_path).unwrap().is_file());

        assert!(store.delete_account("acc2", true).unwrap());
        assert!(store.get_account("acc2").unwrap().is_none());
        assert!(!eml_store.mail_root().join("acc2").exists());
        assert!(store.search_messages("Acc2Msg", 10).unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signatures_contacts_suggestions_and_draft_attachments_work_end_to_end() {
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};
        use rustyfox_core::vcard::parse_vcard;
        use uuid::Uuid;

        let dir = std::env::temp_dir().join(format!("rustyfox_m2_db_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_m2".into(),
            kind: AccountKind::Imap,
            email: "me@qq.com".into(),
            display_name: "Me".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // 1. Named signatures + exclusive defaults per account
        let s1 = store
            .upsert_signature(&Signature {
                id: String::new(),
                name: "正式商务".into(),
                account_id: Some("acc_m2".into()),
                html_body: "<p><b>Me</b> | RustyFox</p>".into(),
                text_body: "Me | RustyFox".into(),
                is_default_new: true,
                is_default_reply: false,
                updated_at: 0,
            })
            .unwrap();
        let s2 = store
            .upsert_signature(&Signature {
                id: String::new(),
                name: "回复简洁".into(),
                account_id: Some("acc_m2".into()),
                html_body: "<p>Best, Me</p>".into(),
                text_body: "Best, Me".into(),
                is_default_new: false,
                is_default_reply: true,
                updated_at: 0,
            })
            .unwrap();
        store
            .set_default_signature(Some("acc_m2"), "new", Some(&s2.id))
            .unwrap();
        let sigs = store.list_signatures().unwrap();
        assert_eq!(sigs.len(), 2);
        assert!(!sigs.iter().find(|s| s.id == s1.id).unwrap().is_default_new);
        assert!(sigs.iter().find(|s| s.id == s2.id).unwrap().is_default_new);
        assert!(store.delete_signature(&s1.id).unwrap());

        // 2. Contacts vCard import + usage tracking + history merge suggestions
        let vcf = b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:\xE5\xBC\xA0\xE4\xB8\x89\r\nEMAIL:zhang@partner.cn\r\nCATEGORIES:\xE8\xB4\xA2\xE5\x8A\xA1\r\nEND:VCARD\r\n";
        let (imp, upd) = store.import_contacts_batch(&parse_vcard(vcf)).unwrap();
        assert_eq!((imp, upd), (1, 0));
        store
            .record_contact_usage(&["张三 <zhang@partner.cn>".into(), "bob@163.com".into()])
            .unwrap();

        let inbox = store
            .get_or_create_folder("acc_m2", "INBOX", FolderRole::Inbox)
            .unwrap();
        let raw_msg = b"From: Carol <carol@example.com>\r\nTo: me@qq.com\r\nSubject: Hi\r\n\r\nHello\r\n";
        let (rel, sha) = eml_store
            .write_eml("acc_m2", "INBOX", 1_700_000_000, "m_hist", raw_msg)
            .unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_msg,
                ParseEmlParams {
                    id: "m_hist".into(),
                    account_id: "acc_m2",
                    folder_id: &inbox.id,
                    imap_uid: Some(1),
                    eml_rel_path: rel,
                    content_sha256: sha,
                    is_read: true,
                    is_starred: false,
                },
            ))
            .unwrap();

        let hist_sug = store.suggest_contacts("carol", 10).unwrap();
        assert_eq!(hist_sug.len(), 1);
        assert_eq!(hist_sug[0].email, "carol@example.com");
        assert!(!hist_sug[0].is_saved_contact);

        let saved_sug = store.suggest_contacts("zhang", 10).unwrap();
        assert_eq!(saved_sug.len(), 1);
        assert!(saved_sug[0].is_saved_contact);
        assert!(saved_sug[0].frequency >= 2);

        // 3. Draft attachments staging + replace cleanup + delete_draft dir cleanup
        let draft = Draft {
            id: "dr_att_1".into(),
            account_id: "acc_m2".into(),
            to_addrs: "bob@163.com".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "With Attachment".into(),
            html_body: "<p>Hi</p>".into(),
            text_body: "Hi".into(),
            in_reply_to: None,
            updated_at: 1_700_000_000,
        };
        store.save_draft(&draft).unwrap();
        let rel_a = eml_store
            .write_draft_attachment("dr_att_1", "da1", "spec.pdf", b"%PDF-1.4")
            .unwrap();
        let rel_b = eml_store
            .write_draft_attachment("dr_att_1", "da2", "clip.png", b"PNGDATA")
            .unwrap();
        store
            .replace_draft_attachments(
                "dr_att_1",
                &[
                    DraftAttachmentMeta {
                        id: "da1".into(),
                        draft_id: "dr_att_1".into(),
                        filename: "spec.pdf".into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 8,
                        staging_rel_path: rel_a.clone(),
                        content_id: None,
                        is_inline: false,
                    },
                    DraftAttachmentMeta {
                        id: "da2".into(),
                        draft_id: "dr_att_1".into(),
                        filename: "clip.png".into(),
                        content_type: "image/png".into(),
                        size_bytes: 7,
                        staging_rel_path: rel_b.clone(),
                        content_id: Some("cid1@rf".into()),
                        is_inline: true,
                    },
                ],
            )
            .unwrap();
        assert_eq!(store.list_draft_attachments("dr_att_1").unwrap().len(), 2);

        // Removing da1 deletes its staging file while keeping da2
        store
            .replace_draft_attachments(
                "dr_att_1",
                &[DraftAttachmentMeta {
                    id: "da2".into(),
                    draft_id: "dr_att_1".into(),
                    filename: "clip.png".into(),
                    content_type: "image/png".into(),
                    size_bytes: 7,
                    staging_rel_path: rel_b.clone(),
                    content_id: Some("cid1@rf".into()),
                    is_inline: true,
                }],
            )
            .unwrap();
        assert!(!eml_store.resolve_rel_path(&rel_a).unwrap().exists());
        assert!(eml_store.resolve_rel_path(&rel_b).unwrap().is_file());

        // Deleting draft cleans up entire DraftStaging/<draft_id> directory
        assert!(store.delete_draft("dr_att_1").unwrap());
        assert!(!eml_store.draft_staging_root().join("dr_att_1").exists());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conversation_mode_sorting_attachments_center_and_new_filters_work() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_m3", "M3");
        store.upsert_account(&acct).unwrap();
        let inbox = store
            .get_or_create_folder("acc_m3", "INBOX", FolderRole::Inbox)
            .unwrap();

        let mk_msg = |id: &str,
                      rfc: &str,
                      reply_to: Option<&str>,
                      subject: &str,
                      from_name: &str,
                      from_addr: &str,
                      date_ts: i64,
                      is_read: bool,
                      is_starred: bool,
                      size_bytes: u64,
                      atts: Vec<AttachmentMeta>| MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: "acc_m3".into(),
                folder_id: inbox.id.clone(),
                imap_uid: None,
                rfc_message_id: Some(rfc.into()),
                in_reply_to: reply_to.map(Into::into),
                references: reply_to.map(|r| vec![r.into()]).unwrap_or_default(),
                thread_id: format!("thr_{id}"),
                subject: subject.into(),
                from_name: Some(from_name.into()),
                from_addr: from_addr.into(),
                to_addrs: "me@rustyfox.local".into(),
                cc_addrs: String::new(),
                date_ts,
                snippet: subject.into(),
                is_read,
                is_starred,
                has_attachment: !atts.is_empty(),
                size_bytes,
                eml_rel_path: format!("Mail/acc_m3/INBOX/2026-12/{id}.eml"),
                content_sha256: format!("sha_{id}"),
            },
            text_body: format!("body of {subject}"),
            html_body: None,
            attachments: atts,
        };

        store
            .insert_message(&mk_msg(
                "m_a1",
                "<a1@ex.com>",
                None,
                "季度报表核对",
                "Alice",
                "alice@ex.com",
                1_797_700_000,
                true,
                false,
                50 * 1024,
                vec![AttachmentMeta {
                    id: "att_pdf".into(),
                    message_id: "m_a1".into(),
                    filename: "Q4_Report.pdf".into(),
                    content_type: "application/pdf".into(),
                    size_bytes: 200_000,
                    content_id: None,
                    part_index: 0,
                }],
            ))
            .unwrap();
        store
            .insert_message(&mk_msg(
                "m_a2",
                "<a2@ex.com>",
                Some("<a1@ex.com>"),
                "Re: 季度报表核对",
                "Bob",
                "bob@ex.com",
                1_797_700_500,
                false,
                true,
                150 * 1024,
                vec![AttachmentMeta {
                    id: "att_xlsx".into(),
                    message_id: "m_a2".into(),
                    filename: "budget.xlsx".into(),
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into(),
                    size_bytes: 80_000,
                    content_id: None,
                    part_index: 0,
                }],
            ))
            .unwrap();
        store
            .insert_message(&mk_msg(
                "m_b1",
                "<b1@ex.com>",
                None,
                "活动照片分享",
                "Charlie",
                "charlie@ex.com",
                1_797_700_200,
                true,
                false,
                300 * 1024,
                vec![AttachmentMeta {
                    id: "att_png".into(),
                    message_id: "m_b1".into(),
                    filename: "team.png".into(),
                    content_type: "image/png".into(),
                    size_bytes: 500_000,
                    content_id: None,
                    part_index: 0,
                }],
            ))
            .unwrap();

        // 1. Conversation mode aggregation
        let (threads, total_threads) = store
            .search_threads_page("", Some("acc_m3"), Some(&inbox.id), MessageSortBy::DateDesc, 20, 0)
            .unwrap();
        assert_eq!(total_threads, 2);
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0].latest_message.id, "m_a2");
        assert_eq!(threads[0].thread_count, 2);
        assert_eq!(threads[0].unread_count, 1);
        assert!(threads[0].any_starred);
        assert!(threads[0].has_attachment);
        assert_eq!(threads[0].participants, vec!["Alice", "Bob"]);
        assert_eq!(threads[0].message_ids, vec!["m_a1", "m_a2"]);

        // 2. Sorting by size descending
        let (sorted_size, _) = store
            .search_messages_page_sorted("", Some("acc_m3"), None, MessageSortBy::SizeDesc, 10, 0)
            .unwrap();
        assert_eq!(sorted_size[0].id, "m_b1");
        assert_eq!(sorted_size[1].id, "m_a2");

        // 3. Attachments Center queries
        let all_atts = store
            .list_attachments_center("", Some("all"), Some("acc_m3"), Some("size_desc"), 20, 0)
            .unwrap();
        assert_eq!(all_atts.total, 3);
        assert_eq!(all_atts.items[0].filename, "team.png");

        let only_pdf = store
            .list_attachments_center("", Some("pdf"), Some("acc_m3"), None, 20, 0)
            .unwrap();
        assert_eq!(only_pdf.total, 1);
        assert_eq!(only_pdf.items[0].filename, "Q4_Report.pdf");

        let only_sheet = store
            .list_attachments_center("budget", Some("sheet"), None, None, 20, 0)
            .unwrap();
        assert_eq!(only_sheet.total, 1);
        assert_eq!(only_sheet.items[0].message_id, "m_a2");

        // 4. Filter SizeKb + MarkUnread + MoveToJunk
        use rustyfox_core::filters::{FilterField, FilterOp};
        let rule = FilterRule {
            id: "flt_junk_big".into(),
            name: "大体积标记未读并入垃圾箱".into(),
            enabled: true,
            priority: 1,
            match_mode: FilterMatchMode::All,
            account_id: Some("acc_m3".into()),
            conditions: vec![FilterCondition {
                field: FilterField::SizeKb,
                op: FilterOp::GreaterThan,
                value: "200".into(),
            }],
            actions: vec![FilterAction::MarkUnread, FilterAction::MoveToJunk],
            stop_processing: false,
            created_at: 1,
            updated_at: 1,
        };
        store.upsert_filter(&rule).unwrap();
        let report = store.run_filters_on_folder(&inbox.id, None, false).unwrap();
        assert_eq!(report.matched, 1);
        let updated_b1 = store.get_message_detail("m_b1").unwrap().unwrap();
        assert!(!updated_b1.header.is_read);
        let junk_fld = store.get_folder(&updated_b1.header.folder_id).unwrap().unwrap();
        assert_eq!(junk_fld.role, FolderRole::Junk);
    }

    #[test]
    fn configures_sqlite_performance_and_integrity_pragmas() {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_pragmas_{}",
            uuid::Uuid::new_v4()
        ));
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();

        let fk: i64 = store.conn.query_row("PRAGMA foreign_keys;", [], |r| r.get(0)).unwrap();
        let sync: i64 = store.conn.query_row("PRAGMA synchronous;", [], |r| r.get(0)).unwrap();
        let temp: i64 = store.conn.query_row("PRAGMA temp_store;", [], |r| r.get(0)).unwrap();
        let cache: i64 = store.conn.query_row("PRAGMA cache_size;", [], |r| r.get(0)).unwrap();
        let journal: String = store.conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0)).unwrap();
        let mmap: i64 = store.conn.query_row("PRAGMA mmap_size;", [], |r| r.get(0)).unwrap();

        assert_eq!(fk, 1);
        assert_eq!(sync, 1); // NORMAL
        assert_eq!(temp, 2); // MEMORY
        assert_eq!(cache, -64000);
        assert_eq!(journal.to_lowercase(), "wal");
        assert!(mmap >= 0);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

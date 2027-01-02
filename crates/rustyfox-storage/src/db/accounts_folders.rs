use std::collections::{HashMap, HashSet};

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::{
    filters::FilterAction,
    model::{
        Account, AccountKind, AccountSyncPolicy, Folder, FolderRole, FolderRoleOverride,
        ResetRoleOverride, SyncTimeWindow,
    },
};

use super::{
    StorageError, StorageStore, kind_to_str, role_to_str, row_to_account, str_to_role, tls_to_str,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderSyncSnapshot {
    pub status_messages: Option<u32>,
    pub status_uidnext: Option<u32>,
    pub status_unseen: Option<u32>,
    pub highest_modseq: Option<u64>,
    pub sync_complete: bool,
    pub last_full_reconcile_at: i64,
    pub sync_policy_fingerprint: String,
}

pub struct RebuildMessageRow {
    pub id: String,
    pub account_id: String,
    pub eml_rel_path: String,
    pub content_sha256: String,
    pub imap_uid: Option<u32>,
    pub is_read: bool,
    pub is_starred: bool,
    pub sync_state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedServerFolder {
    pub imap_name: String,
    pub display_name: String,
    pub role: FolderRole,
    pub from_special_use: bool,
    pub is_all_mail: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FolderIdRedirect {
    pub old_folder_id: String,
    pub new_folder_id: String,
    pub account_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GhostFolderMergeItem {
    pub old_folder_id: String,
    pub old_imap_name: String,
    pub new_folder_id: Option<String>,
    pub new_imap_name: Option<String>,
    pub messages_migrated: usize,
    pub messages_deduplicated: usize,
    pub removed_empty_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GhostFolderReconcileReport {
    pub merged: Vec<GhostFolderMergeItem>,
    pub redirects: Vec<FolderIdRedirect>,
    pub quarantined_emls: Vec<String>,
    pub relocated_emls: usize,
    pub pruned_ghost_segs: Vec<String>,
}

/// Historical hardcoded non-INBOX folder names previously pre-created by RustyFox.
pub(crate) fn is_hardcoded_legacy_folder_name(role: FolderRole, imap_name: &str) -> bool {
    matches!(
        (role, imap_name),
        (FolderRole::Sent, "Sent")
            | (FolderRole::Drafts, "Drafts")
            | (FolderRole::Archive, "Archive")
            | (FolderRole::Trash, "Trash")
            | (FolderRole::Junk, "Junk")
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRoleFolder {
    pub folder: Folder,
    /// True when this call created the local folder row because the role was missing.
    pub created_locally: bool,
    /// True when the account is IMAP and the resolved folder is not yet confirmed on the
    /// server (`uid_validity.is_none() && last_uid == 0` and not `INBOX`), so remote IMAP
    /// writeback must `CREATE` (idempotent on ALREADYEXISTS) before `MOVE`/`APPEND`.
    pub needs_remote_create: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FolderStats {
    pub folder_id: String,
    pub account_id: String,
    pub display_name: String,
    pub imap_name: String,
    pub message_count: u64,
    pub unread_count: u64,
    pub total_size_bytes: u64,
    pub disk_size_bytes: u64,
    pub storage_path: String,
}

impl StorageStore {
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

    pub fn get_account_sync_policy(
        &self,
        account_id: &str,
    ) -> Result<AccountSyncPolicy, StorageError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT policy_json FROM account_sync_policies WHERE account_id = ?1",
        )?;
        let raw: Option<String> = stmt
            .query_row(params![account_id], |r| r.get(0))
            .optional()?;
        match raw {
            Some(json) => {
                let mut parsed: AccountSyncPolicy = serde_json::from_str(&json)
                    .unwrap_or_else(|_| AccountSyncPolicy::default_for_account(account_id));
                parsed.account_id = account_id.to_string();
                Ok(parsed)
            }
            None => Ok(AccountSyncPolicy::default_for_account(account_id)),
        }
    }

    pub fn upsert_account_sync_policy(
        &self,
        policy: &AccountSyncPolicy,
    ) -> Result<AccountSyncPolicy, StorageError> {
        let mut clean = policy.clone();
        if clean.account_id.trim().is_empty() {
            return Err(StorageError::InvalidInput("account_id cannot be empty".into()));
        }
        if clean.time_window == SyncTimeWindow::SinceDate {
            let date_ok = clean
                .since_date
                .as_deref()
                .map(str::trim)
                .is_some_and(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok());
            if !date_ok {
                return Err(StorageError::InvalidInput(
                    "since_date must be formatted as YYYY-MM-DD".into(),
                ));
            }
            clean.since_date = clean.since_date.map(|s| s.trim().to_string());
        } else {
            clean.since_date = clean
                .since_date
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        clean.max_auto_download_mb = clean.max_auto_download_mb.min(500);
        clean.download_inline_images_kb = clean.download_inline_images_kb.min(10 * 1024);
        clean.max_messages_per_folder = clean.max_messages_per_folder.min(10_000);
        clean.sync_interval_mins = clean.sync_interval_mins.min(1_440);
        clean.excluded_folders = clean
            .excluded_folders
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let json = serde_json::to_string(&clean)?;
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO account_sync_policies (account_id, policy_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET
                policy_json = excluded.policy_json,
                updated_at = excluded.updated_at",
            params![clean.account_id, json, now],
        )?;
        Ok(clean)
    }

    pub fn delete_account(
        &self,
        account_id: &str,
        delete_local_emls: bool,
    ) -> Result<bool, StorageError> {
        let draft_ids: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM drafts WHERE account_id = ?1")?;
            let rows = stmt.query_map(params![account_id], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let outbox_paths: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT eml_rel_path FROM outbox_messages WHERE account_id = ?1")?;
            let rows = stmt.query_map(params![account_id], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        self.begin_tx()?;
        let op = (|| -> Result<bool, StorageError> {
            self.conn.execute(
                "DELETE FROM messages_fts WHERE rowid IN (SELECT rowid FROM messages WHERE account_id = ?1)",
                params![account_id],
            )?;
            self.conn
                .execute("DELETE FROM filters WHERE account_id = ?1", params![account_id])?;
            self.conn
                .execute("DELETE FROM outbox_messages WHERE account_id = ?1", params![account_id])?;
            self.conn
                .execute("DELETE FROM followup_reminders WHERE account_id = ?1", params![account_id])?;
            self.conn
                .execute("DELETE FROM maintenance_tasks WHERE account_id = ?1", params![account_id])?;
            let n = self
                .conn
                .execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
            Ok(n > 0)
        })();
        match op {
            Ok(deleted) => {
                self.commit_tx()?;
                if deleted && let Some(eml_store) = self.eml_store() {
                    for did in draft_ids {
                        let _ = eml_store.delete_draft_staging_dir(&did);
                    }
                    for rel in outbox_paths {
                        let _ = eml_store.delete_outbox_eml(&rel);
                    }
                    if delete_local_emls {
                        let retained_ids: Vec<String> = self
                            .list_accounts()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|a| a.id)
                            .collect();
                        eml_store.delete_account_dir_with_retained(account_id, &retained_ids)?;
                    }
                }
                Ok(deleted)
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    pub fn get_account_imap_delimiter(&self, account_id: &str) -> Result<String, StorageError> {
        let delim: Option<String> = self
            .conn
            .query_row(
                "SELECT imap_delimiter FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(delim
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/".to_string()))
    }

    pub fn set_account_imap_delimiter(
        &self,
        account_id: &str,
        delimiter: &str,
    ) -> Result<(), StorageError> {
        let trimmed = delimiter.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 2 {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE accounts SET imap_delimiter = ?1 WHERE id = ?2",
            params![trimmed, account_id],
        )?;
        Ok(())
    }

    pub fn get_account_imap_namespace_prefix(
        &self,
        account_id: &str,
    ) -> Result<String, StorageError> {
        let prefix: Option<String> = self
            .conn
            .query_row(
                "SELECT imap_namespace_prefix FROM accounts WHERE id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(prefix.map(|s| s.trim().to_string()).unwrap_or_default())
    }

    pub fn set_account_imap_namespace_prefix(
        &self,
        account_id: &str,
        prefix: &str,
    ) -> Result<(), StorageError> {
        let trimmed = prefix.trim();
        if trimmed.len() > 64 {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE accounts SET imap_namespace_prefix = ?1 WHERE id = ?2",
            params![trimmed, account_id],
        )?;
        Ok(())
    }

    /// Populate initial folders when first adding an IMAP account.
    ///
    /// When `server_folders` is `Some` (and non-empty), creates folders strictly from the
    /// server's LIST result (names, roles, delimiter, and namespace prefix) without
    /// pre-creating hardcoded Sent/Drafts/Archive/Trash shells.
    /// When `server_folders` is `None` (offline or network error), creates only `INBOX` so the
    /// next full sync fills in the server's real folder tree.
    pub fn populate_initial_imap_folders(
        &self,
        account_id: &str,
        server_folders: Option<&[(String, String, FolderRole)]>,
        delimiter: Option<&str>,
        namespace_prefix: Option<&str>,
    ) -> Result<Vec<Folder>, StorageError> {
        if let Some(delim) = delimiter
            && !delim.trim().is_empty()
        {
            let _ = self.set_account_imap_delimiter(account_id, delim);
        }
        if let Some(prefix) = namespace_prefix {
            let _ = self.set_account_imap_namespace_prefix(account_id, prefix);
        }

        let mut created = Vec::new();
        let mut has_inbox = false;
        if let Some(list) = server_folders
            && !list.is_empty()
        {
            for (imap_name, display_name, role) in list {
                let fld = self.get_or_create_folder_with_display(
                    account_id,
                    imap_name,
                    display_name,
                    *role,
                )?;
                if fld.role == FolderRole::Inbox || fld.imap_name.eq_ignore_ascii_case("INBOX") {
                    has_inbox = true;
                }
                created.push(fld);
            }
        }
        if !has_inbox {
            let inbox = self.get_or_create_folder_with_display(
                account_id,
                "INBOX",
                "INBOX",
                FolderRole::Inbox,
            )?;
            created.insert(0, inbox);
        }
        Ok(created)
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
        let old_display_name = folder.display_name.clone();
        let acct_delim = {
            let d = self
                .get_account_imap_delimiter(&folder.account_id)
                .unwrap_or_else(|_| "/".to_string());
            if d.is_empty() { "/".to_string() } else { d }
        };

        // Collect the target folder plus custom descendant folders whose IMAP path is nested
        // strictly under `old_imap_name` using the account's own IMAP hierarchy delimiter.
        let all_account_folders = self.list_folders(&folder.account_id)?;
        let mut rename_targets: Vec<(String, String, String, String, String)> = Vec::new();
        // Tuple: (folder_id, old_imap, new_imap, old_display, new_display)
        rename_targets.push((
            folder.id.clone(),
            old_imap_name.clone(),
            new_imap_name.to_string(),
            old_display_name.clone(),
            new_display_name.to_string(),
        ));

        let imap_prefix = format!("{old_imap_name}{acct_delim}");
        let display_delims: Vec<&str> = if acct_delim == "/" {
            vec!["/"]
        } else {
            vec![acct_delim.as_str(), "/"]
        };
        for child in all_account_folders {
            if child.id == folder.id || child.role != FolderRole::Custom {
                continue;
            }
            let Some(imap_rest) = child.imap_name.strip_prefix(&imap_prefix) else {
                continue;
            };
            let child_new_imap = format!("{new_imap_name}{acct_delim}{imap_rest}");
            let child_new_display = display_delims
                .iter()
                .find_map(|d| {
                    let prefix = format!("{old_display_name}{d}");
                    child
                        .display_name
                        .strip_prefix(&prefix)
                        .map(|rest| format!("{new_display_name}{d}{rest}"))
                })
                .unwrap_or_else(|| format!("{new_display_name}/{imap_rest}"));
            rename_targets.push((
                child.id,
                child.imap_name,
                child_new_imap,
                child.display_name,
                child_new_display,
            ));
        }

        let mut moved_pairs: Vec<(String, String, String)> = Vec::new();
        let mut old_segs_to_prune: Vec<String> = Vec::new();
        if let Some(eml_store) = self.eml_store() {
            for (fid, old_imap, new_imap, old_disp, new_disp) in &rename_targets {
                let old_seg = if !old_disp.trim().is_empty() {
                    old_disp.as_str()
                } else {
                    old_imap.as_str()
                };
                let new_seg = if !new_disp.trim().is_empty() {
                    new_disp.as_str()
                } else {
                    new_imap.as_str()
                };
                old_segs_to_prune.push(old_seg.to_string());

                let msg_rows: Vec<(String, i64, String)> = {
                    let mut stmt = self.conn.prepare(
                        "SELECT id, date_ts, eml_rel_path FROM messages WHERE folder_id = ?1",
                    )?;
                    let rows = stmt.query_map(params![fid], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };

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
                    match eml_store.move_eml(&old_rel, &folder.account_id, new_seg, date_ts, &mid) {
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
        }

        self.begin_tx()?;
        let db_res = (|| -> Result<(), StorageError> {
            for (fid, old_imap, new_imap, _, new_disp) in &rename_targets {
                self.conn.execute(
                    "UPDATE folders
                     SET imap_name = ?1, display_name = ?2,
                         status_messages = NULL, status_uidnext = NULL, status_unseen = NULL,
                         highest_modseq = NULL, sync_complete = 0, last_full_reconcile_at = 0,
                         sync_policy_fingerprint = ''
                     WHERE id = ?3",
                    params![new_imap, new_disp, fid],
                )?;
                self.conn.execute(
                    "UPDATE imap_pending_ops SET src_folder_imap = ?1 WHERE account_id = ?2 AND src_folder_imap = ?3",
                    params![new_imap, folder.account_id, old_imap],
                )?;
                self.conn.execute(
                    "UPDATE imap_pending_ops SET target_folder_imap = ?1 WHERE account_id = ?2 AND target_folder_imap = ?3",
                    params![new_imap, folder.account_id, old_imap],
                )?;
            }
            for (mid, _, new_rel) in &moved_pairs {
                self.conn.execute(
                    "UPDATE messages SET eml_rel_path = ?1 WHERE id = ?2",
                    params![new_rel, mid],
                )?;
            }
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
            for old_seg in old_segs_to_prune.iter().rev() {
                eml_store.prune_empty_folder_dirs(&folder.account_id, old_seg);
            }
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

        self.begin_tx()?;
        let op = (|| -> Result<Vec<String>, StorageError> {
            let eml_paths: Vec<String> = {
                let mut stmt = self
                    .conn
                    .prepare("SELECT eml_rel_path FROM messages WHERE folder_id = ?1")?;
                let rows = stmt.query_map(params![folder_id], |r| r.get(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            self.conn.execute(
                "DELETE FROM messages_fts WHERE rowid IN (SELECT rowid FROM messages WHERE folder_id = ?1)",
                params![folder_id],
            )?;
            self.conn.execute(
                "DELETE FROM imap_pending_ops WHERE account_id = ?1 AND (src_folder_imap = ?2 OR target_folder_imap = ?2)",
                params![folder.account_id, folder.imap_name],
            )?;
            self.conn
                .execute("DELETE FROM folders WHERE id = ?1", params![folder_id])?;
            Ok(eml_paths)
        })();
        let eml_paths = match op {
            Ok(paths) => {
                self.commit_tx()?;
                paths
            }
            Err(e) => {
                let _ = self.rollback_tx();
                return Err(e);
            }
        };
        let removed_count = eml_paths.len();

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

    /// Delete all messages in a Trash folder inside the current DB transaction without touching disk.
    /// Returns `(deleted_count, imap_uids, eml_rel_paths, account_id, folder_seg)`.
    #[allow(clippy::type_complexity)]
    pub fn empty_trash_folder_db_only(
        &self,
        folder_id: &str,
    ) -> Result<(usize, Vec<u32>, Vec<String>, String, String), StorageError> {
        let folder = self.get_folder(folder_id)?.ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("folder not found: {folder_id}"),
            ))
        })?;
        if self.effective_folder_role(&folder)? != FolderRole::Trash {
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
        self.conn.execute(
            "DELETE FROM messages_fts WHERE rowid IN (SELECT rowid FROM messages WHERE folder_id = ?1)",
            params![folder_id],
        )?;
        self.conn
            .execute("DELETE FROM messages WHERE folder_id = ?1", params![folder_id])?;
        self.clear_folder_sync_snapshot(folder_id)?;
        let deleted_count = rows.len();
        let uids: Vec<u32> = rows.iter().filter_map(|(uid, _)| *uid).collect();
        let rels: Vec<String> = rows
            .into_iter()
            .map(|(_, rel)| rel)
            .filter(|r| !r.is_empty())
            .collect();
        Ok((deleted_count, uids, rels, folder.account_id, trash_seg))
    }

    pub fn unlink_folder_emls(&self, account_id: &str, folder_seg: &str, rels: &[String]) {
        if let Some(eml_store) = self.eml_store() {
            for rel in rels {
                if !rel.is_empty() {
                    let _ = eml_store.delete_eml(rel);
                }
            }
            eml_store.prune_empty_folder_dirs(account_id, folder_seg);
        }
    }

    pub fn empty_trash_folder(&self, folder_id: &str) -> Result<(usize, Vec<u32>), StorageError> {
        self.begin_tx()?;
        let res = self.empty_trash_folder_db_only(folder_id);
        let (deleted_count, uids, rels, account_id, trash_seg) = match res {
            Ok(v) => {
                self.commit_tx()?;
                v
            }
            Err(e) => {
                let _ = self.rollback_tx();
                return Err(e);
            }
        };
        self.unlink_folder_emls(&account_id, &trash_seg, &rels);
        self.refresh_folder_unread_counts()?;
        Ok((deleted_count, uids))
    }

    pub fn update_folder_sync_watermarks(
        &self,
        folder_id: &str,
        uid_validity: Option<u32>,
        last_uid: u32,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE folders SET uid_validity = ?1, last_uid = ?2 WHERE id = ?3",
            params![uid_validity, last_uid, folder_id],
        )?;
        Ok(())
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

    pub(super) fn effective_folder_role_sql(alias: &str) -> String {
        format!(
            "COALESCE(
                (SELECT o.role FROM folder_role_overrides o
                 WHERE o.account_id = {alias}.account_id AND o.folder_id = {alias}.id
                 LIMIT 1),
                CASE WHEN EXISTS (
                    SELECT 1 FROM folder_role_overrides o2
                    WHERE o2.account_id = {alias}.account_id AND o2.role = {alias}.role
                ) THEN 'custom' ELSE {alias}.role END
            )"
        )
    }

    fn list_folders_raw(&self, account_id: &str) -> Result<Vec<Folder>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders
             WHERE account_id = ?1
             ORDER BY
               CASE role
                 WHEN 'inbox' THEN 0
                 WHEN 'sent' THEN 1
                 WHEN 'drafts' THEN 2
                 WHEN 'archive' THEN 3
                 WHEN 'junk' THEN 4
                 WHEN 'trash' THEN 5
                 ELSE 6
               END ASC,
               LOWER(display_name) ASC,
               id ASC",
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

    /// List folders for `account_id` with effective roles applied (manual special-folder overrides
    /// take precedence; displaced auto-detected folders become `FolderRole::Custom`) and sorted by
    /// effective role.
    pub fn list_folders(&self, account_id: &str) -> Result<Vec<Folder>, StorageError> {
        let eff_sql = Self::effective_folder_role_sql("f");
        let sql = format!(
            "SELECT f.id, f.account_id, f.imap_name, f.display_name, {eff_sql} AS eff_role,
                    f.uid_validity, f.last_uid, f.unread_count
             FROM folders f
             WHERE f.account_id = ?1
             ORDER BY
               CASE {eff_sql}
                 WHEN 'inbox' THEN 0
                 WHEN 'sent' THEN 1
                 WHEN 'drafts' THEN 2
                 WHEN 'archive' THEN 3
                 WHEN 'junk' THEN 4
                 WHEN 'trash' THEN 5
                 ELSE 6
               END ASC,
               LOWER(f.display_name) ASC,
               f.id ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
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

    /// Fetch a single folder by ID with its effective role applied.
    pub fn get_folder(&self, folder_id: &str) -> Result<Option<Folder>, StorageError> {
        let eff_sql = Self::effective_folder_role_sql("f");
        let sql = format!(
            "SELECT f.id, f.account_id, f.imap_name, f.display_name, {eff_sql} AS eff_role,
                    f.uid_validity, f.last_uid, f.unread_count
             FROM folders f
             WHERE f.id = ?1"
        );
        let mut stmt = self.conn.prepare(&sql)?;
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

    pub fn set_folder_special_use(
        &self,
        folder_id: &str,
        is_special_use: bool,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE folders SET is_special_use = ?1 WHERE id = ?2",
            params![i32::from(is_special_use), folder_id],
        )?;
        Ok(())
    }

    pub fn list_folder_role_overrides(
        &self,
        account_id: &str,
    ) -> Result<Vec<FolderRoleOverride>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT o.role, o.folder_id
             FROM folder_role_overrides o
             JOIN folders f ON f.id = o.folder_id AND f.account_id = o.account_id
             WHERE o.account_id = ?1
             ORDER BY o.role ASC",
        )?;
        let rows = stmt.query_map(params![account_id], |r| {
            Ok(FolderRoleOverride {
                role: str_to_role(&r.get::<_, String>(0)?),
                folder_id: r.get(1)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Persist user-selected special-folder role overrides (`Sent`, `Drafts`, `Trash`, `Junk`,
    /// `Archive`) for `account_id`. Does NOT move any existing messages or alter `folders.role`.
    /// Rejects duplicate roles, duplicate folder assignments across roles, non-account folders,
    /// `INBOX`, and non-configurable roles (`Inbox`, `Custom`).
    pub fn set_folder_role_overrides(
        &self,
        account_id: &str,
        overrides: &[FolderRoleOverride],
    ) -> Result<Vec<FolderRoleOverride>, StorageError> {
        let mut seen_roles: HashSet<FolderRole> = HashSet::new();
        let mut seen_folders: HashSet<String> = HashSet::new();

        for ov in overrides {
            if !matches!(
                ov.role,
                FolderRole::Sent
                    | FolderRole::Drafts
                    | FolderRole::Trash
                    | FolderRole::Junk
                    | FolderRole::Archive
            ) {
                return Err(StorageError::InvalidInput(format!(
                    "role '{}' cannot be manually assigned",
                    role_to_str(ov.role)
                )));
            }
            if !seen_roles.insert(ov.role) {
                return Err(StorageError::InvalidInput(format!(
                    "duplicate role override '{}'",
                    role_to_str(ov.role)
                )));
            }
            let fid = ov.folder_id.trim();
            if fid.is_empty() {
                return Err(StorageError::InvalidInput(
                    "override folder_id cannot be empty".into(),
                ));
            }
            if !seen_folders.insert(fid.to_string()) {
                return Err(StorageError::InvalidInput(
                    "cannot assign the same folder to multiple special roles".into(),
                ));
            }
            let folder = self.get_folder(fid)?.ok_or_else(|| {
                StorageError::InvalidInput(format!("folder not found: {fid}"))
            })?;
            if folder.account_id != account_id {
                return Err(StorageError::InvalidInput(format!(
                    "folder '{fid}' does not belong to account '{account_id}'"
                )));
            }
            if folder.role == FolderRole::Inbox || folder.imap_name.eq_ignore_ascii_case("INBOX") {
                return Err(StorageError::InvalidInput(
                    "INBOX cannot be assigned to another special role".into(),
                ));
            }
        }

        let now = Utc::now().timestamp();
        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let tx_res = (|| -> Result<(), StorageError> {
            self.conn.execute(
                "DELETE FROM folder_role_overrides WHERE account_id = ?1",
                params![account_id],
            )?;
            for ov in overrides {
                self.conn.execute(
                    "INSERT INTO folder_role_overrides (account_id, role, folder_id, updated_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![account_id, role_to_str(ov.role), ov.folder_id.trim(), now],
                )?;
            }
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
                self.list_folder_role_overrides(account_id)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    /// Clear any manual special-folder override whose target folder no longer appears in a full
    /// server `LIST`, reverting that role back to automatic detection.
    pub fn clear_missing_folder_role_overrides(
        &self,
        account_id: &str,
        listed_imap_names: &[String],
    ) -> Result<Vec<ResetRoleOverride>, StorageError> {
        if listed_imap_names.is_empty() {
            return Ok(Vec::new());
        }
        let listed_set: HashSet<&str> = listed_imap_names.iter().map(String::as_str).collect();
        let rows: Vec<(String, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT o.role, o.folder_id, f.imap_name, f.display_name
                 FROM folder_role_overrides o
                 JOIN folders f ON f.id = o.folder_id
                 WHERE o.account_id = ?1
                 ORDER BY o.role ASC",
            )?;
            let mapped = stmt.query_map(params![account_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };

        let mut reset = Vec::new();
        for (role_str, folder_id, imap_name, display_name) in rows {
            if !listed_set.contains(imap_name.as_str()) {
                self.conn.execute(
                    "DELETE FROM folder_role_overrides WHERE account_id = ?1 AND role = ?2",
                    params![account_id, role_str],
                )?;
                reset.push(ResetRoleOverride {
                    account_id: account_id.to_string(),
                    role: str_to_role(&role_str),
                    old_folder_id: folder_id,
                    old_display_name: if display_name.trim().is_empty() {
                        imap_name
                    } else {
                        display_name
                    },
                });
            }
        }
        Ok(reset)
    }

    /// Return the effective role of `folder`: manual special-folder overrides take precedence,
    /// and any auto-detected folder whose role was manually reassigned to another folder is
    /// downgraded to `FolderRole::Custom`.
    pub fn effective_folder_role(&self, folder: &Folder) -> Result<FolderRole, StorageError> {
        let eff_sql = Self::effective_folder_role_sql("f");
        let sql = format!("SELECT {eff_sql} FROM folders f WHERE f.id = ?1");
        let role_str: Option<String> = self
            .conn
            .query_row(&sql, params![folder.id], |r| r.get(0))
            .optional()?;
        if let Some(r) = role_str {
            return Ok(str_to_role(&r));
        }
        Ok(folder.role)
    }

    pub fn find_folder_by_role(
        &self,
        account_id: &str,
        role: FolderRole,
    ) -> Result<Option<Folder>, StorageError> {
        if matches!(
            role,
            FolderRole::Sent
                | FolderRole::Drafts
                | FolderRole::Trash
                | FolderRole::Junk
                | FolderRole::Archive
        ) {
            let overridden: Option<Folder> = self
                .conn
                .prepare(
                    "SELECT f.id, f.account_id, f.imap_name, f.display_name, o.role, f.uid_validity, f.last_uid, f.unread_count
                     FROM folder_role_overrides o
                     JOIN folders f ON f.id = o.folder_id
                     WHERE o.account_id = ?1 AND o.role = ?2 AND f.account_id = ?1
                     LIMIT 1",
                )?
                .query_row(params![account_id, role_to_str(role)], |r| {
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
            if overridden.is_some() {
                return Ok(overridden);
            }
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders
             WHERE account_id = ?1 AND role = ?2
             ORDER BY is_special_use DESC, (uid_validity IS NOT NULL) DESC, last_uid DESC, LOWER(imap_name) ASC, imap_name ASC, id ASC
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

    /// Infer an account's personal IMAP namespace prefix (e.g. `"INBOX."`) from persisted
    /// metadata or existing non-INBOX folders.
    pub fn effective_imap_namespace_prefix(&self, account_id: &str) -> Result<String, StorageError> {
        let stored = self.get_account_imap_namespace_prefix(account_id)?;
        if !stored.is_empty() {
            return Ok(stored);
        }
        let delim = self.get_account_imap_delimiter(account_id)?;
        let folders = self.list_folders(account_id)?;
        let expected_lower = format!("inbox{delim}");
        let synced_non_inbox: Vec<&Folder> = folders
            .iter()
            .filter(|f| !f.imap_name.eq_ignore_ascii_case("INBOX") && f.uid_validity.is_some())
            .collect();
        let candidates: Vec<&Folder> = if !synced_non_inbox.is_empty() {
            synced_non_inbox
        } else {
            folders
                .iter()
                .filter(|f| !f.imap_name.eq_ignore_ascii_case("INBOX"))
                .collect()
        };
        if candidates.is_empty() {
            return Ok(String::new());
        }
        let mut detected: Option<String> = None;
        for f in candidates {
            if !f.imap_name.to_ascii_lowercase().starts_with(&expected_lower) {
                return Ok(String::new());
            }
            if detected.is_none() {
                detected = Some(f.imap_name[..expected_lower.len()].to_string());
            }
        }
        Ok(detected.unwrap_or_default())
    }

    /// Compute the canonical `(imap_name, display_name)` for creating a missing standard role
    /// folder on `account_id`, honoring the server's IMAP namespace prefix and delimiter.
    pub fn plan_role_folder_name(
        &self,
        account_id: &str,
        role: FolderRole,
    ) -> Result<(String, String), StorageError> {
        let leaf = match role {
            FolderRole::Inbox => return Ok(("INBOX".to_string(), "INBOX".to_string())),
            FolderRole::Sent => "Sent",
            FolderRole::Drafts => "Drafts",
            FolderRole::Archive => "Archive",
            FolderRole::Trash => "Trash",
            FolderRole::Junk => "Junk",
            FolderRole::Custom => {
                return Err(StorageError::InvalidInput(
                    "plan_role_folder_name requires a standard role".into(),
                ));
            }
        };
        let is_imap = self
            .get_account(account_id)?
            .is_some_and(|a| a.kind == AccountKind::Imap);
        if !is_imap {
            return Ok((leaf.to_string(), leaf.to_string()));
        }
        let prefix = self.effective_imap_namespace_prefix(account_id)?;
        if prefix.is_empty() {
            Ok((leaf.to_string(), leaf.to_string()))
        } else {
            let full = format!("{prefix}{leaf}");
            Ok((full.clone(), full))
        }
    }

    /// Single shared resolver for role-based folders across Desktop, MCP, Filters, and Outbox.
    /// Returns an existing folder of `role` if present, or creates a local folder using the
    /// server's namespace prefix and delimiter, indicating whether remote IMAP `CREATE` is needed.
    pub fn resolve_or_create_role_folder(
        &self,
        account_id: &str,
        role: FolderRole,
    ) -> Result<ResolvedRoleFolder, StorageError> {
        let is_imap = self
            .get_account(account_id)?
            .is_some_and(|a| a.kind == AccountKind::Imap);
        if let Some(existing) = self.find_folder_by_role(account_id, role)? {
            let needs_remote_create = is_imap
                && role != FolderRole::Inbox
                && existing.uid_validity.is_none()
                && existing.last_uid == 0;
            return Ok(ResolvedRoleFolder {
                folder: existing,
                created_locally: false,
                needs_remote_create,
            });
        }
        let (imap_name, display_name) = self.plan_role_folder_name(account_id, role)?;
        let folder =
            self.get_or_create_folder_with_display(account_id, &imap_name, &display_name, role)?;
        let needs_remote_create = is_imap
            && role != FolderRole::Inbox
            && folder.uid_validity.is_none()
            && folder.last_uid == 0;
        Ok(ResolvedRoleFolder {
            folder,
            created_locally: true,
            needs_remote_create,
        })
    }

    /// Returns true if `imap_name` on an IMAP account has not yet been confirmed on the server
    /// (`uid_validity IS NULL AND last_uid = 0`, or missing row), so remote writeback should
    /// run idempotent `CREATE` before `MOVE`/`APPEND`.
    pub fn folder_needs_remote_create(&self, account_id: &str, imap_name: &str) -> bool {
        if imap_name.trim().is_empty() || imap_name.eq_ignore_ascii_case("INBOX") {
            return false;
        }
        let Ok(Some(acct)) = self.get_account(account_id) else {
            return false;
        };
        if acct.kind != AccountKind::Imap {
            return false;
        }
        let row: Option<(Option<u32>, u32)> = self
            .conn
            .query_row(
                "SELECT uid_validity, last_uid FROM folders WHERE account_id = ?1 AND imap_name = ?2",
                params![account_id, imap_name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        match row {
            Some((None, 0)) | None => true,
            Some(_) => false,
        }
    }

    pub fn list_folder_message_ids(&self, folder_id: &str) -> Result<Vec<String>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM messages WHERE folder_id = ?1")?;
        let rows = stmt.query_map(params![folder_id], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn list_folder_synced_message_ids(
        &self,
        folder_id: &str,
    ) -> Result<Vec<String>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM messages WHERE folder_id = ?1 AND imap_uid IS NOT NULL")?;
        let rows = stmt.query_map(params![folder_id], |r| r.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn is_message_imap_uid_null(&self, id: &str) -> Result<bool, StorageError> {
        let res: Option<Option<u32>> = self
            .conn
            .query_row(
                "SELECT imap_uid FROM messages WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(matches!(res, Some(None)))
    }

    pub fn is_message_imap_uid_null_in_folder(
        &self,
        id: &str,
        folder_id: &str,
    ) -> Result<bool, StorageError> {
        let res: Option<Option<u32>> = self
            .conn
            .query_row(
                "SELECT imap_uid FROM messages WHERE id = ?1 AND folder_id = ?2",
                params![id, folder_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(matches!(res, Some(None)))
    }

    #[allow(clippy::type_complexity)]
    pub fn snapshot_rebuild_metadata(
        &self,
    ) -> Result<(Vec<Folder>, Vec<(String, String, String)>), StorageError> {
        let mut f_stmt = self.conn.prepare(
            "SELECT id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count
             FROM folders",
        )?;
        let folders = f_stmt
            .query_map([], |r| {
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
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut l_stmt = self.conn.prepare(
            "SELECT m.eml_rel_path, m.content_sha256, l.name
             FROM message_labels ml
             JOIN messages m ON m.id = ml.message_id
             JOIN labels l ON l.id = ml.label_id",
        )?;
        let labels = l_stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((folders, labels))
    }

    #[allow(clippy::type_complexity)]
    pub fn snapshot_rebuild_state(
        &self,
    ) -> Result<
        (
            Vec<Folder>,
            Vec<RebuildMessageRow>,
            Vec<(String, String, String)>,
        ),
        StorageError,
    > {
        let (folders, labels) = self.snapshot_rebuild_metadata()?;
        let mut m_stmt = self.conn.prepare(
            "SELECT id, account_id, eml_rel_path, content_sha256, imap_uid, is_read, is_starred, sync_state
             FROM messages",
        )?;
        let msgs = m_stmt
            .query_map([], |r| {
                Ok(RebuildMessageRow {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    eml_rel_path: r.get(2)?,
                    content_sha256: r.get(3)?,
                    imap_uid: r.get(4)?,
                    is_read: r.get::<_, i64>(5)? != 0,
                    is_starred: r.get::<_, i64>(6)? != 0,
                    sync_state: r.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((folders, msgs, labels))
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
            "UPDATE folders
             SET uid_validity = ?1, last_uid = 0,
                 status_messages = NULL, status_uidnext = NULL, status_unseen = NULL,
                 highest_modseq = NULL, sync_complete = 0, last_full_reconcile_at = 0,
                 sync_policy_fingerprint = ''
             WHERE id = ?2",
            params![new_uid_validity, folder_id],
        )?;
        Ok(cleared)
    }

    /// Rebind an incoming server UID onto an existing local duplicate in `folder_id`.
    ///
    /// Matches either unbound rows (`imap_uid IS NULL`, e.g. after UIDVALIDITY reset or local move)
    /// OR held-back divergence rows (R1 + R4 Case 1: server recovered mail with a brand-new UID
    /// while the held-back local copy still carries its stale old UID). Preserves local labels and
    /// full `.eml` and removes the rebound message from `folder_divergence_messages` (auto-clearing
    /// the divergence when zero missing messages remain).
    pub fn rebind_imap_uid_if_duplicate(
        &self,
        folder_id: &str,
        rfc_message_id: Option<&str>,
        content_sha256: Option<&str>,
        new_uid: u32,
        is_read: bool,
        is_starred: bool,
    ) -> Result<bool, StorageError> {
        let existing_id: Option<String> = if let Some(mid) = rfc_message_id.map(str::trim).filter(|s| !s.is_empty()) {
            self.conn
                .query_row(
                    "SELECT id FROM messages
                     WHERE folder_id = ?1 AND rfc_message_id = ?2
                       AND (
                           imap_uid IS NULL
                           OR id IN (SELECT message_id FROM folder_divergence_messages WHERE folder_id = ?1)
                       )
                     ORDER BY CASE WHEN trim(eml_rel_path) != '' THEN 0 ELSE 1 END,
                              CASE WHEN imap_uid IS NULL THEN 0 ELSE 1 END
                     LIMIT 1",
                    params![folder_id, mid],
                    |r| r.get(0),
                )
                .optional()?
        } else {
            None
        };
        let existing_id = match existing_id {
            Some(id) => Some(id),
            None => {
                if let Some(sha) = content_sha256.map(str::trim).filter(|s| !s.is_empty()) {
                    self.conn
                        .query_row(
                            "SELECT id FROM messages
                             WHERE folder_id = ?1 AND content_sha256 = ?2
                               AND (
                                   imap_uid IS NULL
                                   OR id IN (SELECT message_id FROM folder_divergence_messages WHERE folder_id = ?1)
                               )
                             ORDER BY CASE WHEN trim(eml_rel_path) != '' THEN 0 ELSE 1 END,
                                      CASE WHEN imap_uid IS NULL THEN 0 ELSE 1 END
                             LIMIT 1",
                            params![folder_id, sha],
                            |r| r.get(0),
                        )
                        .optional()?
                } else {
                    None
                }
            }
        };
        let Some(id) = existing_id else {
            return Ok(false);
        };
        // Avoid UNIQUE(folder_id, imap_uid) violation if another row already holds `new_uid`.
        let uid_taken: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE folder_id = ?1 AND imap_uid = ?2 AND id != ?3 LIMIT 1",
                params![folder_id, new_uid, id],
                |r| r.get(0),
            )
            .optional()?;
        if uid_taken.is_some() {
            return Ok(false);
        }
        self.conn.execute(
            "UPDATE messages
             SET imap_uid = ?1, is_read = ?2, is_starred = MAX(is_starred, ?3)
             WHERE id = ?4 AND folder_id = ?5",
            params![new_uid, i32::from(is_read), i32::from(is_starred), id, folder_id],
        )?;
        let _ = self.remove_divergence_messages(folder_id, &[id])?;
        Ok(true)
    }

    pub fn get_or_create_folder(
        &self,
        account_id: &str,
        folder_path: &str,
        role: FolderRole,
    ) -> Result<Folder, StorageError> {
        self.get_or_create_folder_with_display(account_id, folder_path, folder_path, role)
    }

    pub fn get_or_create_folder_with_display(
        &self,
        account_id: &str,
        folder_path: &str,
        display_name: &str,
        role: FolderRole,
    ) -> Result<Folder, StorageError> {
        let desired_display = if display_name.trim().is_empty() {
            folder_path
        } else {
            display_name
        };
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
        if let Some(mut f) = existing {
            let mut changed = false;
            if f.display_name == f.imap_name && desired_display != f.imap_name {
                f.display_name = desired_display.to_string();
                changed = true;
            }
            if f.role != role {
                f.role = role;
                changed = true;
            }
            if changed {
                self.upsert_folder(&f)?;
            }
            return Ok(f);
        }
        let folder = Folder {
            id: format!("fld_{}", uuid::Uuid::new_v4().simple()),
            account_id: account_id.to_string(),
            imap_name: folder_path.to_string(),
            display_name: desired_display.to_string(),
            role,
            uid_validity: None,
            last_uid: 0,
            unread_count: 0,
        };
        self.upsert_folder(&folder)?;
        Ok(folder)
    }

    pub fn is_folder_sync_initialized(&self, folder_id: &str) -> Result<bool, StorageError> {
        let val: Option<i64> = self
            .conn
            .query_row(
                "SELECT sync_initialized FROM folders WHERE id = ?1",
                params![folder_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.unwrap_or(0) != 0)
    }

    pub fn mark_folder_sync_initialized(&self, folder_id: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE folders SET sync_initialized = 1 WHERE id = ?1",
            params![folder_id],
        )?;
        Ok(())
    }

    pub fn get_folder_sync_snapshot(&self, folder_id: &str) -> Result<FolderSyncSnapshot, StorageError> {
        let row = self
            .conn
            .prepare_cached(
                "SELECT status_messages, status_uidnext, status_unseen, highest_modseq,
                        sync_complete, last_full_reconcile_at, sync_policy_fingerprint
                 FROM folders WHERE id = ?1",
            )?
            .query_row(params![folder_id], |r| {
                let status_messages: Option<i64> = r.get(0)?;
                let status_uidnext: Option<i64> = r.get(1)?;
                let status_unseen: Option<i64> = r.get(2)?;
                let highest_modseq: Option<i64> = r.get(3)?;
                let sync_complete: i64 = r.get(4)?;
                let last_full_reconcile_at: i64 = r.get(5)?;
                let sync_policy_fingerprint: String = r.get(6)?;
                Ok(FolderSyncSnapshot {
                    status_messages: status_messages.and_then(|v| u32::try_from(v).ok()),
                    status_uidnext: status_uidnext.and_then(|v| u32::try_from(v).ok()),
                    status_unseen: status_unseen.and_then(|v| u32::try_from(v).ok()),
                    highest_modseq: highest_modseq.and_then(|v| u64::try_from(v).ok()),
                    sync_complete: sync_complete != 0,
                    last_full_reconcile_at,
                    sync_policy_fingerprint,
                })
            })
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    pub fn save_folder_sync_snapshot(
        &self,
        folder_id: &str,
        snap: &FolderSyncSnapshot,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE folders
             SET status_messages = ?1,
                 status_uidnext = ?2,
                 status_unseen = ?3,
                 highest_modseq = ?4,
                 sync_complete = ?5,
                 last_full_reconcile_at = ?6,
                 sync_policy_fingerprint = ?7
             WHERE id = ?8",
            params![
                snap.status_messages.map(i64::from),
                snap.status_uidnext.map(i64::from),
                snap.status_unseen.map(i64::from),
                snap.highest_modseq.and_then(|v| i64::try_from(v).ok()),
                i32::from(snap.sync_complete),
                snap.last_full_reconcile_at,
                snap.sync_policy_fingerprint,
                folder_id,
            ],
        )?;
        Ok(())
    }

    pub fn clear_folder_sync_snapshot(&self, folder_id: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE folders
             SET status_messages = NULL,
                 status_uidnext = NULL,
                 status_unseen = NULL,
                 highest_modseq = NULL,
                 sync_complete = 0,
                 last_full_reconcile_at = 0,
                 sync_policy_fingerprint = ''
             WHERE id = ?1",
            params![folder_id],
        )?;
        Ok(())
    }

    pub fn clear_account_folder_sync_snapshots(&self, account_id: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE folders
             SET status_messages = NULL,
                 status_uidnext = NULL,
                 status_unseen = NULL,
                 highest_modseq = NULL,
                 sync_complete = 0,
                 last_full_reconcile_at = 0,
                 sync_policy_fingerprint = ''
             WHERE account_id = ?1",
            params![account_id],
        )?;
        Ok(())
    }

    pub fn refresh_folder_unread_count(&self, folder_id: &str) -> Result<(), StorageError> {
        let mut stmt = self.conn.prepare_cached(
            "UPDATE folders
             SET unread_count = (
                 SELECT COUNT(*) FROM messages m
                 WHERE m.folder_id = ?1 AND m.is_read = 0
             )
             WHERE id = ?1",
        )?;
        stmt.execute(params![folder_id])?;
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

    fn resolve_folder_storage_dir(
        eml_store: &crate::EmlStore,
        folder: &Folder,
        rel_paths: &[String],
    ) -> Result<std::path::PathBuf, StorageError> {
        let mail_root = eml_store.mail_root();
        let display = folder.display_name.trim();
        if !display.is_empty()
            && let Ok(dir) = eml_store.folder_dir(&folder.account_id, display)
            && dir.is_dir()
        {
            return Ok(dir);
        }
        let imap = folder.imap_name.trim();
        if !imap.is_empty()
            && let Ok(dir) = eml_store.folder_dir(&folder.account_id, imap)
            && dir.is_dir()
        {
            return Ok(dir);
        }
        for rel in rel_paths {
            if let Ok(full) = eml_store.resolve_mail_path(rel)
                && let Some(folder_dir) = full.parent().and_then(|p| p.parent())
                && folder_dir != mail_root
                && folder_dir.starts_with(&mail_root)
                && folder_dir.is_dir()
            {
                return Ok(folder_dir.to_path_buf());
            }
        }
        let fallback_seg = if !display.is_empty() { display } else { imap };
        eml_store.folder_dir(&folder.account_id, fallback_seg)
    }

    pub fn resolve_folder_dir(
        &self,
        folder_id: &str,
        eml_store: &crate::EmlStore,
    ) -> Result<std::path::PathBuf, StorageError> {
        let folder = self.get_folder(folder_id)?.ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("folder not found: {folder_id}"),
            ))
        })?;
        let mut stmt = self.conn.prepare(
            "SELECT eml_rel_path FROM messages WHERE folder_id = ?1 AND eml_rel_path != '' LIMIT 16",
        )?;
        let rels = stmt
            .query_map(params![folder_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Self::resolve_folder_storage_dir(eml_store, &folder, &rels)
    }

    pub fn get_folder_stats(&self, folder_id: &str) -> Result<FolderStats, StorageError> {
        let folder = self.get_folder(folder_id)?.ok_or_else(|| {
            StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("folder not found: {folder_id}"),
            ))
        })?;
        let (message_count, unread_count, total_size_bytes): (i64, i64, i64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN is_read = 0 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(size_bytes), 0)
             FROM messages
             WHERE folder_id = ?1",
            params![folder_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;

        let (storage_path, disk_size_bytes) = if let Some(eml_store) = self.eml_store() {
            let mut stmt = self.conn.prepare(
                "SELECT eml_rel_path FROM messages WHERE folder_id = ?1 AND eml_rel_path != ''",
            )?;
            let rels = stmt
                .query_map(params![folder_id], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let dir = Self::resolve_folder_storage_dir(&eml_store, &folder, &rels)?;
            let mut on_disk = 0u64;
            for rel in rels {
                if let Ok(full) = eml_store.resolve_mail_path(&rel)
                    && let Ok(meta) = std::fs::symlink_metadata(&full)
                    && meta.file_type().is_file()
                {
                    on_disk = on_disk.saturating_add(meta.len());
                }
            }
            (dir.to_string_lossy().to_string(), on_disk)
        } else {
            (String::new(), 0)
        };

        Ok(FolderStats {
            folder_id: folder.id,
            account_id: folder.account_id,
            display_name: folder.display_name,
            imap_name: folder.imap_name,
            message_count: message_count.max(0) as u64,
            unread_count: unread_count.max(0) as u64,
            total_size_bytes: total_size_bytes.max(0) as u64,
            disk_size_bytes,
            storage_path,
        })
    }

    pub fn list_folder_id_redirects(&self) -> Result<Vec<FolderIdRedirect>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT old_folder_id, new_folder_id, account_id
             FROM folder_id_redirects
             ORDER BY created_at ASC, old_folder_id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(FolderIdRedirect {
                old_folder_id: r.get(0)?,
                new_folder_id: r.get(1)?,
                account_id: r.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn count_pending_eml_relocations(&self, account_id: Option<&str>) -> Result<usize, StorageError> {
        let n: i64 = if let Some(aid) = account_id {
            self.conn.query_row(
                "SELECT COUNT(*) FROM pending_eml_relocations WHERE account_id = ?1",
                params![aid],
                |r| r.get(0),
            )?
        } else {
            self.conn
                .query_row("SELECT COUNT(*) FROM pending_eml_relocations", [], |r| r.get(0))?
        };
        Ok(n.max(0) as usize)
    }

    /// Relocate `.eml` files queued in `pending_eml_relocations` one by one after a ghost-folder
    /// merge transaction has committed. Persists `planned_rel_path` before touching disk and
    /// verifies `content_sha256` on restart so mid-move crashes (file moved before DB commit,
    /// copy-then-delete leaving both files, or half-written target) recover safely without data loss.
    pub fn drain_pending_eml_relocations(
        &self,
        account_id: Option<&str>,
    ) -> Result<usize, StorageError> {
        let Some(eml_store) = self.eml_store() else {
            return Ok(0);
        };
        let queue: Vec<(String, String, String, String)> = if let Some(aid) = account_id {
            let mut stmt = self.conn.prepare(
                "SELECT message_id, account_id, target_folder_id, planned_rel_path
                 FROM pending_eml_relocations
                 WHERE account_id = ?1
                 ORDER BY created_at ASC, message_id ASC",
            )?;
            let rows = stmt.query_map(params![aid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT message_id, account_id, target_folder_id, planned_rel_path
                 FROM pending_eml_relocations
                 ORDER BY created_at ASC, message_id ASC",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut moved_count = 0usize;
        for (message_id, acct_id, target_folder_id, stored_planned_rel) in queue {
            let msg_row: Option<(String, i64, String, String)> = self
                .conn
                .query_row(
                    "SELECT folder_id, date_ts, eml_rel_path, content_sha256 FROM messages WHERE id = ?1",
                    params![message_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let Some((cur_folder_id, date_ts, old_rel, content_sha256)) = msg_row else {
                let _ = self.conn.execute(
                    "DELETE FROM pending_eml_relocations WHERE message_id = ?1",
                    params![message_id],
                );
                continue;
            };
            if cur_folder_id != target_folder_id || old_rel.trim().is_empty() {
                let _ = self.conn.execute(
                    "DELETE FROM pending_eml_relocations WHERE message_id = ?1",
                    params![message_id],
                );
                continue;
            }
            let Some(target_folder) = self.get_folder(&target_folder_id)? else {
                let _ = self.conn.execute(
                    "DELETE FROM pending_eml_relocations WHERE message_id = ?1",
                    params![message_id],
                );
                continue;
            };
            let target_seg = if !target_folder.display_name.trim().is_empty() {
                target_folder.display_name.as_str()
            } else {
                target_folder.imap_name.as_str()
            };
            let old_exists = eml_store
                .resolve_mail_path(&old_rel)
                .is_ok_and(|p| p.is_file());

            // Reuse persisted planned_rel_path across restarts so collision suffixes (`_1`) remain
            // stable even if the target file already exists on disk from before a crash.
            let planned_rel = if !stored_planned_rel.trim().is_empty() {
                stored_planned_rel
            } else if old_exists {
                let planned = eml_store.plan_move_eml_rel_path(
                    &old_rel,
                    &acct_id,
                    target_seg,
                    date_ts,
                    &message_id,
                )?;
                self.conn.execute(
                    "UPDATE pending_eml_relocations SET planned_rel_path = ?1 WHERE message_id = ?2",
                    params![planned, message_id],
                )?;
                planned
            } else {
                // Fallback when old file vanished before planned_rel_path was recorded: inspect the
                // canonical target path directly without bumping collision suffixes.
                crate::eml_store::build_eml_rel_path(&acct_id, target_seg, date_ts, &message_id)
            };

            if planned_rel == old_rel {
                let _ = self.conn.execute(
                    "DELETE FROM pending_eml_relocations WHERE message_id = ?1",
                    params![message_id],
                );
                continue;
            }

            let new_exists = eml_store
                .resolve_mail_path(&planned_rel)
                .is_ok_and(|p| p.is_file());
            let expected_sha = if !content_sha256.trim().is_empty() {
                Some(content_sha256.trim().to_ascii_lowercase())
            } else if old_exists {
                eml_store
                    .read_eml(&old_rel)
                    .ok()
                    .map(|b| crate::eml_store::hex_sha256(&b))
            } else {
                None
            };
            let new_matches_expected = if new_exists {
                match (&expected_sha, eml_store.read_eml(&planned_rel)) {
                    (Some(exp), Ok(bytes)) => {
                        crate::eml_store::hex_sha256(&bytes).eq_ignore_ascii_case(exp)
                    }
                    _ => false,
                }
            } else {
                false
            };

            // Helper closure to atomically point `messages.eml_rel_path` at `planned_rel` and clear queue.
            let commit_db_rel = || -> Result<(), StorageError> {
                self.begin_tx()?;
                let r = (|| -> Result<(), StorageError> {
                    self.conn.execute(
                        "UPDATE messages SET eml_rel_path = ?1 WHERE id = ?2 AND eml_rel_path = ?3",
                        params![planned_rel, message_id, old_rel],
                    )?;
                    self.conn.execute(
                        "DELETE FROM pending_eml_relocations WHERE message_id = ?1",
                        params![message_id],
                    )?;
                    Ok(())
                })();
                match r {
                    Ok(()) => self.commit_tx(),
                    Err(e) => {
                        let _ = self.rollback_tx();
                        Err(e)
                    }
                }
            };

            match (old_exists, new_exists) {
                (false, false) => {
                    eprintln!(
                        "[storage] pending .eml relocation for {message_id}: neither source '{old_rel}' nor target '{planned_rel}' exists on disk; keeping queue row for visibility"
                    );
                    continue;
                }
                (false, true) => {
                    if !new_matches_expected {
                        eprintln!(
                            "[storage] pending .eml relocation for {message_id}: source '{old_rel}' is missing and target '{planned_rel}' failed sha256 verification; refusing to adopt incomplete/mismatched file and keeping queue row"
                        );
                        continue;
                    }
                    if let Err(err) = commit_db_rel() {
                        eprintln!(
                            "[storage] DB recovery update for already-moved .eml {message_id} ('{planned_rel}') failed: {err}; keeping queue row"
                        );
                        continue;
                    }
                    moved_count += 1;
                    continue;
                }
                (true, true) => {
                    if new_matches_expected {
                        // Copy succeeded completely before crash removed source: commit DB first, then delete old.
                        if let Err(err) = commit_db_rel() {
                            eprintln!(
                                "[storage] DB recovery update for dual-copy .eml {message_id} ('{planned_rel}') failed: {err}; keeping both files and queue row"
                            );
                            continue;
                        }
                        if let Err(err) = eml_store.delete_eml(&old_rel) {
                            eprintln!(
                                "[storage] removed DB reference to old .eml '{old_rel}' for {message_id} after adopting '{planned_rel}', but deleting old file failed: {err}"
                            );
                        }
                        moved_count += 1;
                        continue;
                    }
                    // Target file is incomplete/corrupt while source still exists.
                    let old_intact = match (&expected_sha, eml_store.read_eml(&old_rel)) {
                        (Some(exp), Ok(bytes)) => {
                            crate::eml_store::hex_sha256(&bytes).eq_ignore_ascii_case(exp)
                        }
                        (None, Ok(_)) => true,
                        _ => false,
                    };
                    if !old_intact {
                        eprintln!(
                            "[storage] pending .eml relocation for {message_id}: both '{old_rel}' and '{planned_rel}' failed integrity check; leaving files untouched and keeping queue row"
                        );
                        continue;
                    }
                    eprintln!(
                        "[storage] pending .eml relocation for {message_id}: incomplete/corrupt target '{planned_rel}' found alongside intact source '{old_rel}'; removing corrupt target and retrying move"
                    );
                    if let Err(err) = eml_store.delete_eml(&planned_rel) {
                        eprintln!(
                            "[storage] failed to remove incomplete target '{planned_rel}' for {message_id}: {err}; keeping queue row"
                        );
                        continue;
                    }
                    // Fall through to perform clean move from `old_rel` -> `planned_rel`.
                }
                (true, false) => {}
            }

            if let Err(err) = eml_store.move_eml_to_rel(&old_rel, &planned_rel) {
                eprintln!(
                    "[storage] deferred .eml relocation failed for {message_id} ('{old_rel}' -> '{planned_rel}'): {err}; keeping queued for retry"
                );
                continue;
            }
            match commit_db_rel() {
                Ok(()) => {
                    moved_count += 1;
                }
                Err(err) => {
                    eml_store.rollback_move_eml(&planned_rel, &old_rel);
                    eprintln!(
                        "[storage] DB update after .eml relocation failed for {message_id}: {err}; rolled back file move"
                    );
                }
            }
        }
        Ok(moved_count)
    }

    fn folder_has_any_reference(
        &self,
        account_id: &str,
        folder: &Folder,
    ) -> Result<bool, StorageError> {
        let msg_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
            params![folder.id],
            |r| r.get(0),
        )?;
        if msg_count > 0 {
            return Ok(true);
        }
        let op_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM imap_pending_ops
             WHERE account_id = ?1 AND (src_folder_imap = ?2 OR target_folder_imap = ?2)",
            params![account_id, folder.imap_name],
            |r| r.get(0),
        )?;
        if op_count > 0 {
            return Ok(true);
        }
        let outbox_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM outbox_messages
             WHERE account_id = ?1 AND sent_folder_imap = ?2
               AND status NOT IN ('sent_copy_saved', 'cancelled')",
            params![account_id, folder.imap_name],
            |r| r.get(0),
        )?;
        if outbox_count > 0 {
            return Ok(true);
        }
        let saved_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM saved_searches WHERE folder_id = ?1",
            params![folder.id],
            |r| r.get(0),
        )?;
        if saved_count > 0 {
            return Ok(true);
        }
        let override_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM folder_role_overrides WHERE account_id = ?1 AND folder_id = ?2",
            params![account_id, folder.id],
            |r| r.get(0),
        )?;
        if override_count > 0 {
            return Ok(true);
        }
        {
            let mut stmt = self.conn.prepare("SELECT actions_json FROM filters")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for raw in rows {
                let raw = raw?;
                let actions: Vec<FilterAction> = serde_json::from_str(&raw).unwrap_or_default();
                if actions.iter().any(|a| {
                    matches!(a, FilterAction::MoveToFolder { folder_id } if folder_id == &folder.id)
                }) {
                    return Ok(true);
                }
            }
        }
        let raw_pol: Option<String> = self
            .conn
            .query_row(
                "SELECT policy_json FROM account_sync_policies WHERE account_id = ?1",
                params![account_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(json) = raw_pol
            && let Ok(pol) = serde_json::from_str::<AccountSyncPolicy>(&json)
            && pol.excluded_folders.iter().any(|ex| {
                let t = ex.trim();
                !t.is_empty()
                    && (t.eq_ignore_ascii_case(&folder.imap_name)
                        || t.eq_ignore_ascii_case(&folder.display_name))
            })
        {
            return Ok(true);
        }
        Ok(false)
    }

    /// R9: After a complete non-empty full IMAP `LIST`, remove local folder rows that were
    /// previously synced (`sync_initialized = 1 OR uid_validity IS NOT NULL OR last_uid > 0`),
    /// are no longer present in the server `LIST`, contain zero messages, have no pending IMAP
    /// ops, no pending sync divergence, and no references from filters, saved searches, manual
    /// role overrides, unfinished outbox entries, or sync exclusions.
    pub fn prune_empty_vanished_synced_folders(
        &self,
        account_id: &str,
        listed_imap_names: &[String],
    ) -> Result<Vec<String>, StorageError> {
        if listed_imap_names.is_empty() {
            return Ok(Vec::new());
        }
        let Some(acct) = self.get_account(account_id)? else {
            return Ok(Vec::new());
        };
        if acct.kind != AccountKind::Imap {
            return Ok(Vec::new());
        }
        let listed_set: HashSet<&str> = listed_imap_names.iter().map(String::as_str).collect();
        let all_folders = self.list_folders(account_id)?;
        let mut to_remove: Vec<String> = Vec::new();
        for f in &all_folders {
            if listed_set.contains(f.imap_name.as_str()) {
                continue;
            }
            if f.role == FolderRole::Inbox || f.imap_name.eq_ignore_ascii_case("INBOX") {
                continue;
            }
            let sync_init = self.is_folder_sync_initialized(&f.id)?;
            let was_synced = sync_init || f.uid_validity.is_some() || f.last_uid > 0;
            if !was_synced {
                continue;
            }
            if self.folder_has_sync_divergence_row(&f.id)? {
                continue;
            }
            if self.folder_has_any_reference(account_id, f)? {
                continue;
            }
            to_remove.push(f.id.clone());
        }
        if to_remove.is_empty() {
            return Ok(Vec::new());
        }
        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let mut removed = Vec::new();
        let res = (|| -> Result<(), StorageError> {
            for fid in &to_remove {
                let n = self.conn.execute(
                    "DELETE FROM folders
                     WHERE id = ?1
                       AND NOT EXISTS (SELECT 1 FROM messages WHERE folder_id = ?1)
                       AND NOT EXISTS (SELECT 1 FROM folder_sync_divergences WHERE folder_id = ?1)",
                    params![fid],
                )?;
                if n > 0 {
                    removed.push(fid.clone());
                }
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(removed)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    fn deduplicate_pending_ops_conservatively(&self, account_id: &str) -> Result<(), StorageError> {
        let ops = self.list_pending_imap_ops(account_id)?;
        if ops.len() < 2 {
            return Ok(());
        }
        type AppendDedupKey = (String, Option<String>, String, Option<String>);
        type MoveDedupKey = (String, String, Option<String>, u32, Option<String>);
        type FlagDedupKey = (String, u32, Option<String>);

        let mut seen_exact_append: HashSet<AppendDedupKey> = HashSet::new();
        let mut seen_uid_moves: HashMap<MoveDedupKey, (i64, u32)> = HashMap::new();
        let mut seen_uid_flags: HashMap<FlagDedupKey, (i64, String)> = HashMap::new();
        let mut to_delete: Vec<i64> = Vec::new();
        let mut to_update_flags: HashMap<i64, String> = HashMap::new();

        for op in ops {
            match op.op_kind.as_str() {
                "append_sent" => {
                    let key = (
                        op.src_folder_imap.clone(),
                        op.target_folder_imap.clone(),
                        op.payload_json.clone(),
                        op.message_id.clone(),
                    );
                    if !seen_exact_append.insert(key) {
                        to_delete.push(op.id);
                    }
                }
                "set_flags" if op.uid > 0 => {
                    let key = (op.src_folder_imap.clone(), op.uid, op.message_id.clone());
                    if let Some((prev_id, prev_payload)) = seen_uid_flags.get(&key) {
                        let mut merged: serde_json::Value = serde_json::from_str(prev_payload)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        let incoming: serde_json::Value = serde_json::from_str(&op.payload_json)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        if let (Some(dst), Some(src)) = (merged.as_object_mut(), incoming.as_object()) {
                            for k in ["is_read", "is_starred"] {
                                if let Some(v) = src.get(k)
                                    && !v.is_null()
                                {
                                    dst.insert(k.to_string(), v.clone());
                                }
                            }
                        }
                        let merged_str = serde_json::to_string(&merged)?;
                        to_delete.push(*prev_id);
                        to_update_flags.insert(op.id, merged_str.clone());
                        seen_uid_flags.insert(key, (op.id, merged_str));
                    } else {
                        seen_uid_flags.insert(key, (op.id, op.payload_json.clone()));
                    }
                }
                "move" | "delete_permanent" if op.uid > 0 => {
                    let key = (
                        op.op_kind.clone(),
                        op.src_folder_imap.clone(),
                        op.target_folder_imap.clone(),
                        op.uid,
                        op.message_id.clone(),
                    );
                    if let Some(&(prev_id, prev_attempts)) = seen_uid_moves.get(&key) {
                        // Prefer keeping the row with fewer attempts (e.g. a freshly reset op),
                        // breaking ties by keeping the newer row.
                        if op.attempts <= prev_attempts {
                            to_delete.push(prev_id);
                            seen_uid_moves.insert(key, (op.id, op.attempts));
                        } else {
                            to_delete.push(op.id);
                        }
                    } else {
                        seen_uid_moves.insert(key, (op.id, op.attempts));
                    }
                }
                _ => {}
            }
        }

        for (id, payload) in to_update_flags {
            if !to_delete.contains(&id) {
                self.conn.execute(
                    "UPDATE imap_pending_ops SET payload_json = ?1 WHERE id = ?2",
                    params![payload, id],
                )?;
            }
        }
        for id in to_delete {
            self.delete_pending_imap_op(id)?;
        }
        Ok(())
    }

    /// Database-transaction-only phase of A3 ghost-folder reconciliation.
    /// Migrates all SQLite references atomically in one transaction and queues `.eml` relocations
    /// in `pending_eml_relocations` without touching disk; callers must quarantine `quarantined_emls`
    /// and call `drain_pending_eml_relocations` after this returns `Ok`.
    pub fn reconcile_legacy_ghost_folders_db_only(
        &self,
        account_id: &str,
        listed_folders: &[ListedServerFolder],
    ) -> Result<GhostFolderReconcileReport, StorageError> {
        let mut report = GhostFolderReconcileReport::default();
        if listed_folders.is_empty() {
            return Ok(report);
        }
        let Some(account) = self.get_account(account_id)? else {
            return Ok(report);
        };
        if account.kind != AccountKind::Imap {
            return Ok(report);
        }

        let listed_map: HashMap<&str, &ListedServerFolder> = listed_folders
            .iter()
            .map(|f| (f.imap_name.as_str(), f))
            .collect();

        let all_folders = self.list_folders_raw(account_id)?;
        let ghost_candidates: Vec<Folder> = all_folders
            .iter()
            .filter(|f| {
                !listed_map.contains_key(f.imap_name.as_str())
                    && f.uid_validity.is_none()
                    && f.last_uid == 0
                    && f.role != FolderRole::Custom
                    && f.role != FolderRole::Inbox
                    && is_hardcoded_legacy_folder_name(f.role, &f.imap_name)
            })
            .cloned()
            .collect();

        if ghost_candidates.is_empty() {
            return Ok(report);
        }

        // Choose deterministic primary server target per role from folders present in LIST.
        // Server-existing folders are never merged; Gmail's `\All` (`is_all_mail`) is never
        // selected as an A3 merge target for an `Archive` shell.
        let pick_target = |role: FolderRole, ghost_id: &str| -> Option<Folder> {
            let mut candidates: Vec<(&Folder, &ListedServerFolder)> = all_folders
                .iter()
                .filter_map(|f| {
                    if f.id == ghost_id {
                        return None;
                    }
                    let meta = *listed_map.get(f.imap_name.as_str())?;
                    if meta.role != role {
                        return None;
                    }
                    if role == FolderRole::Archive && meta.is_all_mail {
                        return None;
                    }
                    Some((f, meta))
                })
                .collect();
            candidates.sort_by(|(fa, ma), (fb, mb)| {
                mb.from_special_use
                    .cmp(&ma.from_special_use)
                    .then_with(|| fb.uid_validity.is_some().cmp(&fa.uid_validity.is_some()))
                    .then_with(|| fb.last_uid.cmp(&fa.last_uid))
                    .then_with(|| fa.imap_name.to_lowercase().cmp(&fb.imap_name.to_lowercase()))
                    .then_with(|| fa.imap_name.cmp(&fb.imap_name))
                    .then_with(|| fa.id.cmp(&fb.id))
            });
            candidates.first().map(|(f, _)| (*f).clone())
        };

        let now = Utc::now().timestamp();
        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let tx_res = (|| -> Result<(), StorageError> {
            let mut touched_target_ids: HashSet<String> = HashSet::new();
            let mut pending_ops_touched = false;

            for ghost in &ghost_candidates {
                let ghost_seg = if !ghost.display_name.trim().is_empty() {
                    ghost.display_name.clone()
                } else {
                    ghost.imap_name.clone()
                };

                let Some(target) = pick_target(ghost.role, &ghost.id) else {
                    if !self.folder_has_any_reference(account_id, ghost)? {
                        let rem: i64 = self.conn.query_row(
                            "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
                            params![ghost.id],
                            |r| r.get(0),
                        )?;
                        if rem != 0 {
                            return Err(StorageError::InvalidInput(format!(
                                "refusing to delete non-empty ghost folder {}",
                                ghost.id
                            )));
                        }
                        self.conn
                            .execute("DELETE FROM folders WHERE id = ?1", params![ghost.id])?;
                        report.pruned_ghost_segs.push(ghost_seg);
                        report.merged.push(GhostFolderMergeItem {
                            old_folder_id: ghost.id.clone(),
                            old_imap_name: ghost.imap_name.clone(),
                            new_folder_id: None,
                            new_imap_name: None,
                            messages_migrated: 0,
                            messages_deduplicated: 0,
                            removed_empty_only: true,
                        });
                    }
                    continue;
                };

                // 1. Migrate & conservatively deduplicate messages (keeping valid eml_rel_path).
                let ghost_msgs: Vec<(String, Option<String>, String, bool, String)> = {
                    let mut stmt = self.conn.prepare(
                        "SELECT id, rfc_message_id, content_sha256, is_starred, eml_rel_path
                         FROM messages
                         WHERE folder_id = ?1
                         ORDER BY id ASC",
                    )?;
                    let rows = stmt.query_map(params![ghost.id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)? != 0,
                            r.get::<_, String>(4)?,
                        ))
                    })?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };

                let mut messages_migrated = 0usize;
                let mut messages_deduplicated = 0usize;

                for (msg_id, rfc_id, content_sha, is_starred, eml_rel) in ghost_msgs {
                    let has_pending: bool = self
                        .conn
                        .query_row(
                            "SELECT 1 FROM imap_pending_ops
                             WHERE account_id = ?1 AND message_id = ?2
                             LIMIT 1",
                            params![account_id, msg_id],
                            |_| Ok(true),
                        )
                        .optional()?
                        .unwrap_or(false);

                    let dup_target_id: Option<String> = if has_pending {
                        None
                    } else if let Some(clean_rfc) =
                        rfc_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
                    {
                        // Message-ID present: deduplicate ONLY by identical Message-ID against a UID-backed target.
                        let mut stmt = self.conn.prepare(
                            "SELECT id FROM messages
                             WHERE folder_id = ?1 AND rfc_message_id = ?2 AND imap_uid IS NOT NULL
                             LIMIT 2",
                        )?;
                        let hits: Vec<String> = stmt
                            .query_map(params![target.id, clean_rfc], |r| r.get(0))?
                            .collect::<Result<Vec<_>, _>>()?;
                        if hits.len() == 1 {
                            hits.into_iter().next()
                        } else {
                            None
                        }
                    } else if !content_sha.trim().is_empty() {
                        // No Message-ID: deduplicate ONLY by content hash against a UID-backed target without Message-ID.
                        let mut stmt = self.conn.prepare(
                            "SELECT id FROM messages
                             WHERE folder_id = ?1
                               AND (rfc_message_id IS NULL OR TRIM(rfc_message_id) = '')
                               AND content_sha256 = ?2
                               AND imap_uid IS NOT NULL
                             LIMIT 2",
                        )?;
                        let hits: Vec<String> = stmt
                            .query_map(params![target.id, content_sha], |r| r.get(0))?
                            .collect::<Result<Vec<_>, _>>()?;
                        if hits.len() == 1 {
                            hits.into_iter().next()
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    if let Some(surviving_id) = dup_target_id {
                        self.conn.execute(
                            "INSERT OR IGNORE INTO message_labels (message_id, label_id)
                             SELECT ?1, label_id FROM message_labels WHERE message_id = ?2",
                            params![surviving_id, msg_id],
                        )?;
                        if is_starred {
                            self.conn.execute(
                                "UPDATE messages SET is_starred = 1 WHERE id = ?1",
                                params![surviving_id],
                            )?;
                        }
                        self.conn.execute(
                            "UPDATE outbox_messages SET sent_message_id = ?1 WHERE sent_message_id = ?2",
                            params![surviving_id, msg_id],
                        )?;
                        let _ = self.delete_message_db_only(&msg_id)?;
                        if !eml_rel.trim().is_empty() {
                            report.quarantined_emls.push(eml_rel);
                        }
                        messages_deduplicated += 1;
                    } else {
                        // Keep message and migrate folder_id while keeping current valid eml_rel_path on disk.
                        // Clear imap_uid only if non-null (ghost folders have uid_validity=NULL & last_uid=0).
                        self.conn.execute(
                            "UPDATE messages SET folder_id = ?1, imap_uid = NULL WHERE id = ?2",
                            params![target.id, msg_id],
                        )?;
                        if !eml_rel.trim().is_empty() {
                            self.conn.execute(
                                "INSERT OR REPLACE INTO pending_eml_relocations
                                    (message_id, account_id, target_folder_id, planned_rel_path, created_at)
                                 VALUES (?1, ?2, ?3, '', ?4)",
                                params![msg_id, account_id, target.id, now],
                            )?;
                        }
                        messages_migrated += 1;
                    }
                }

                // 2. Rewrite imap_pending_ops (src and target); reset dead-lettered move ops targeting ghost.
                let n_src = self.conn.execute(
                    "UPDATE imap_pending_ops
                     SET src_folder_imap = ?1
                     WHERE account_id = ?2 AND src_folder_imap = ?3",
                    params![target.imap_name, account_id, ghost.imap_name],
                )?;
                let n_dead_dst = self.conn.execute(
                    "UPDATE imap_pending_ops
                     SET target_folder_imap = ?1, attempts = 0, last_error = ''
                     WHERE account_id = ?2 AND target_folder_imap = ?3
                       AND op_kind IN ('move', 'append_sent') AND attempts >= 5",
                    params![target.imap_name, account_id, ghost.imap_name],
                )?;
                let n_live_dst = self.conn.execute(
                    "UPDATE imap_pending_ops
                     SET target_folder_imap = ?1
                     WHERE account_id = ?2 AND target_folder_imap = ?3",
                    params![target.imap_name, account_id, ghost.imap_name],
                )?;
                if n_src + n_dead_dst + n_live_dst > 0 {
                    pending_ops_touched = true;
                }

                // Cancel any no-op self-move ops created by retargeting (src == target).
                let self_moves: Vec<(i64, Option<String>, u32)> = {
                    let mut stmt = self.conn.prepare(
                        "SELECT id, message_id, uid FROM imap_pending_ops
                         WHERE account_id = ?1 AND op_kind = 'move'
                           AND src_folder_imap = ?2 AND target_folder_imap = ?2",
                    )?;
                    let rows = stmt.query_map(params![account_id, target.imap_name], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                for (op_id, msg_opt, uid) in self_moves {
                    if let Some(mid) = msg_opt {
                        self.cancel_pending_move_and_restore_uid(op_id, &mid, &target.id, uid)?;
                    } else {
                        self.delete_pending_imap_op(op_id)?;
                    }
                }

                // 3. Rewrite unfinished outbox_messages.sent_folder_imap.
                self.conn.execute(
                    "UPDATE outbox_messages
                     SET sent_folder_imap = ?1, updated_at = ?2
                     WHERE account_id = ?3 AND sent_folder_imap = ?4
                       AND status NOT IN ('sent_copy_saved', 'cancelled')",
                    params![target.imap_name, now, account_id, ghost.imap_name],
                )?;

                // 4. Rewrite filter rules MoveToFolder { folder_id }.
                let filter_rows: Vec<(String, String)> = {
                    let mut stmt = self.conn.prepare("SELECT id, actions_json FROM filters")?;
                    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                for (flt_id, act_raw) in filter_rows {
                    let mut actions: Vec<FilterAction> =
                        serde_json::from_str(&act_raw).unwrap_or_default();
                    let mut changed = false;
                    for act in &mut actions {
                        if let FilterAction::MoveToFolder { folder_id } = act
                            && folder_id == &ghost.id
                        {
                            *folder_id = target.id.clone();
                            changed = true;
                        }
                    }
                    if changed {
                        let next_json = serde_json::to_string(&actions)?;
                        self.conn.execute(
                            "UPDATE filters SET actions_json = ?1, updated_at = ?2 WHERE id = ?3",
                            params![next_json, now, flt_id],
                        )?;
                    }
                }

                // 5. Rewrite saved_searches folder_id and folder_label.
                let target_label = if !target.display_name.trim().is_empty() {
                    target.display_name.as_str()
                } else {
                    target.imap_name.as_str()
                };
                self.conn.execute(
                    "UPDATE saved_searches
                     SET folder_id = ?1, folder_label = ?2, updated_at = ?3
                     WHERE folder_id = ?4",
                    params![target.id, target_label, now, ghost.id],
                )?;

                // 6. Rewrite account_sync_policies.excluded_folders if configured.
                let raw_pol: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT policy_json FROM account_sync_policies WHERE account_id = ?1",
                        params![account_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(json) = raw_pol
                    && let Ok(mut pol) = serde_json::from_str::<AccountSyncPolicy>(&json)
                {
                    let mut changed = false;
                    let mut next_excluded: Vec<String> = Vec::with_capacity(pol.excluded_folders.len());
                    let mut seen_lower: HashSet<String> = HashSet::new();
                    for ex in &pol.excluded_folders {
                        let trimmed = ex.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let mapped = if trimmed.eq_ignore_ascii_case(&ghost.imap_name)
                            || trimmed.eq_ignore_ascii_case(&ghost.display_name)
                        {
                            changed = true;
                            target.imap_name.as_str()
                        } else {
                            trimmed
                        };
                        if seen_lower.insert(mapped.to_ascii_lowercase()) {
                            next_excluded.push(mapped.to_string());
                        }
                    }
                    if changed {
                        pol.excluded_folders = next_excluded;
                        let next_json = serde_json::to_string(&pol)?;
                        self.conn.execute(
                            "UPDATE account_sync_policies SET policy_json = ?1, updated_at = ?2 WHERE account_id = ?3",
                            params![next_json, now, account_id],
                        )?;
                    }
                }

                // 6b. Repoint folder_role_overrides referencing ghost to target (unless target
                // already has an override, in which case remove the ghost override to satisfy UNIQUE).
                let target_has_override: bool = self
                    .conn
                    .query_row(
                        "SELECT 1 FROM folder_role_overrides WHERE account_id = ?1 AND folder_id = ?2 LIMIT 1",
                        params![account_id, target.id],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                if target_has_override {
                    self.conn.execute(
                        "DELETE FROM folder_role_overrides WHERE account_id = ?1 AND folder_id = ?2",
                        params![account_id, ghost.id],
                    )?;
                } else {
                    self.conn.execute(
                        "UPDATE folder_role_overrides SET folder_id = ?1, updated_at = ?2
                         WHERE account_id = ?3 AND folder_id = ?4",
                        params![target.id, now, account_id, ghost.id],
                    )?;
                }

                // 7. Persist old->new folder ID redirect (flattening prior chains).
                self.conn.execute(
                    "UPDATE folder_id_redirects SET new_folder_id = ?1 WHERE new_folder_id = ?2",
                    params![target.id, ghost.id],
                )?;
                self.conn.execute(
                    "INSERT OR REPLACE INTO folder_id_redirects
                        (old_folder_id, new_folder_id, account_id, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![ghost.id, target.id, account_id, now],
                )?;

                // 8. Guard against ON DELETE CASCADE: verify 0 messages remain before deleting ghost!
                let remaining: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
                    params![ghost.id],
                    |r| r.get(0),
                )?;
                if remaining != 0 {
                    return Err(StorageError::InvalidInput(format!(
                        "aborting ghost folder delete {}: {remaining} message(s) still attached",
                        ghost.id
                    )));
                }
                self.conn
                    .execute("DELETE FROM folders WHERE id = ?1", params![ghost.id])?;

                touched_target_ids.insert(target.id.clone());
                report.pruned_ghost_segs.push(ghost_seg);
                report.redirects.push(FolderIdRedirect {
                    old_folder_id: ghost.id.clone(),
                    new_folder_id: target.id.clone(),
                    account_id: account_id.to_string(),
                });
                report.merged.push(GhostFolderMergeItem {
                    old_folder_id: ghost.id.clone(),
                    old_imap_name: ghost.imap_name.clone(),
                    new_folder_id: Some(target.id.clone()),
                    new_imap_name: Some(target.imap_name.clone()),
                    messages_migrated,
                    messages_deduplicated,
                    removed_empty_only: false,
                });
            }

            if pending_ops_touched {
                self.deduplicate_pending_ops_conservatively(account_id)?;
            }
            for tid in touched_target_ids {
                self.refresh_folder_unread_count(&tid)?;
            }
            Ok(())
        })();

        if own_tx {
            match tx_res {
                Ok(()) => self.commit_tx()?,
                Err(e) => {
                    let _ = self.rollback_tx();
                    return Err(e);
                }
            }
        } else {
            tx_res?;
        }

        Ok(report)
    }

    /// Full A3 ghost-folder reconciliation: runs the atomic SQLite migration transaction,
    /// then post-commit quarantines duplicate `.eml`s, relocates migrated `.eml`s one-by-one
    /// with crash recovery, and prunes empty ghost directories.
    pub fn reconcile_legacy_ghost_folders(
        &self,
        account_id: &str,
        listed_folders: &[ListedServerFolder],
    ) -> Result<GhostFolderReconcileReport, StorageError> {
        let mut report = self.reconcile_legacy_ghost_folders_db_only(account_id, listed_folders)?;
        if let Some(eml_store) = self.eml_store() {
            for rel in &report.quarantined_emls {
                let _ = eml_store.quarantine_eml(rel);
            }
        }
        report.relocated_emls = self.drain_pending_eml_relocations(Some(account_id))?;
        if let Some(eml_store) = self.eml_store() {
            for seg in &report.pruned_ghost_segs {
                eml_store.prune_empty_folder_dirs(account_id, seg);
            }
        }
        Ok(report)
    }
}

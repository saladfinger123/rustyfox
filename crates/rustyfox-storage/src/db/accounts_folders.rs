use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::model::{Account, AccountKind, AccountSyncPolicy, Folder, FolderRole, SyncTimeWindow};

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
                     WHERE folder_id = ?1 AND rfc_message_id = ?2 AND imap_uid IS NULL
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
                             WHERE folder_id = ?1 AND content_sha256 = ?2 AND imap_uid IS NULL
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
}

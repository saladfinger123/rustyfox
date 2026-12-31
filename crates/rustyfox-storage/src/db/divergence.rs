use std::collections::HashSet;

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::model::{
    Account, DivergenceKind, DivergenceMergePreview, DivergenceResolutionAction,
    DivergenceResolutionReport, FolderRole, FolderSyncDivergence, MessageSyncState,
    QUARANTINE_RETENTION_DAYS,
};

use super::{PendingEmlMove, StorageError, StorageStore};

/// Thresholds for B1 mass-disappearance protection.
pub const DIVERGENCE_SERVER_EMPTY_MIN_LOCAL: usize = 30;
pub const DIVERGENCE_MASS_MISSING_MIN_COUNT: usize = 50;
pub const DIVERGENCE_MASS_MISSING_MIN_PERCENT: usize = 80;

pub const PRESERVED_LOCAL_ARCHIVE_ACCOUNT_ID: &str = "local_preserved_archive";

pub fn divergence_kind_to_str(kind: DivergenceKind) -> &'static str {
    match kind {
        DivergenceKind::ServerEmpty => "server_empty",
        DivergenceKind::MassDisappeared => "mass_disappeared",
        DivergenceKind::FolderVanished => "folder_vanished",
    }
}

pub fn str_to_divergence_kind(raw: &str) -> DivergenceKind {
    match raw {
        "server_empty" => DivergenceKind::ServerEmpty,
        "folder_vanished" => DivergenceKind::FolderVanished,
        _ => DivergenceKind::MassDisappeared,
    }
}

/// Evaluate whether a set of genuinely disappeared synced messages triggers B1 mass-disappearance
/// protection for a non-Junk, non-Trash folder.
pub fn evaluate_mass_disappearance_trigger(
    effective_local_synced: usize,
    truly_missing_count: usize,
    server_exists: usize,
) -> Option<DivergenceKind> {
    if truly_missing_count == 0 {
        return None;
    }
    if server_exists == 0 && effective_local_synced >= DIVERGENCE_SERVER_EMPTY_MIN_LOCAL {
        return Some(DivergenceKind::ServerEmpty);
    }
    if truly_missing_count >= DIVERGENCE_MASS_MISSING_MIN_COUNT
        && effective_local_synced > 0
        && truly_missing_count.saturating_mul(100)
            >= effective_local_synced.saturating_mul(DIVERGENCE_MASS_MISSING_MIN_PERCENT)
    {
        return Some(DivergenceKind::MassDisappeared);
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct ExpungedClassification {
    /// Messages that already exist in another folder of the same account (moved on another device).
    pub moved_elsewhere_ids: Vec<String>,
    /// Messages older than the narrowed time window cutoff (handled by retention, not disappearance).
    pub outside_window_ids: Vec<String>,
    /// Messages that genuinely vanished from the server without appearing in another folder.
    pub truly_missing_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DivergenceUploadCandidate {
    pub message_id: String,
    pub rfc_message_id: Option<String>,
    pub date_ts: i64,
    pub is_read: bool,
    pub is_starred: bool,
    pub eml_rel_path: String,
    pub size_bytes: u64,
    pub sync_state: MessageSyncState,
}

impl StorageStore {
    /// Check if `message_id`'s content (non-empty `rfc_message_id` or non-empty `content_sha256`)
    /// already exists in any OTHER folder of the same `account_id`.
    fn message_exists_in_other_folder(
        &self,
        account_id: &str,
        folder_id: &str,
        rfc_message_id: Option<&str>,
        content_sha256: &str,
    ) -> Result<bool, StorageError> {
        if let Some(mid) = rfc_message_id.map(str::trim).filter(|s| !s.is_empty()) {
            let found: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM messages
                     WHERE account_id = ?1 AND folder_id != ?2
                       AND rfc_message_id IS NOT NULL
                       AND LOWER(TRIM(rfc_message_id)) = LOWER(?3)
                     LIMIT 1",
                    params![account_id, folder_id, mid],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_some() {
                return Ok(true);
            }
        }
        let sha = content_sha256.trim();
        if !sha.is_empty() {
            let found: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM messages
                     WHERE account_id = ?1 AND folder_id != ?2
                       AND content_sha256 != '' AND content_sha256 = ?3
                     LIMIT 1",
                    params![account_id, folder_id, sha],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Partition candidate expunged message IDs currently in `folder_id` into:
    /// - `moved_elsewhere_ids`: already present in another folder of `account_id`
    /// - `truly_missing_ids`: genuinely missing from server (R6: outside-window messages queried
    ///   in the local-UID union are reconciled identically to in-window messages)
    pub fn classify_expunged_messages_for_divergence(
        &self,
        account_id: &str,
        folder_id: &str,
        candidate_ids: &[String],
        _cutoff_ts: Option<i64>,
    ) -> Result<ExpungedClassification, StorageError> {
        let mut out = ExpungedClassification::default();
        if candidate_ids.is_empty() {
            return Ok(out);
        }
        let mut stmt = self.conn.prepare(
            "SELECT rfc_message_id, content_sha256 FROM messages WHERE id = ?1 AND folder_id = ?2",
        )?;
        for id in candidate_ids {
            let row: Option<(Option<String>, String)> = stmt
                .query_row(params![id, folder_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let Some((rfc_mid, sha)) = row else {
                continue;
            };
            if self.message_exists_in_other_folder(
                account_id,
                folder_id,
                rfc_mid.as_deref(),
                &sha,
            )? {
                out.moved_elsewhere_ids.push(id.clone());
                continue;
            }
            out.truly_missing_ids.push(id.clone());
        }
        Ok(out)
    }

    /// Persist or update a pending folder sync divergence and its exact held-back message set.
    /// Preserves the original `detected_at` when updating an already-active divergence.
    pub fn upsert_folder_sync_divergence(
        &self,
        account_id: &str,
        folder_id: &str,
        kind: DivergenceKind,
        local_synced_count: usize,
        server_count: usize,
        missing_message_ids: &[String],
    ) -> Result<FolderSyncDivergence, StorageError> {
        let now = Utc::now().timestamp();
        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let res = (|| -> Result<(), StorageError> {
            let existing_detected: Option<i64> = self
                .conn
                .query_row(
                    "SELECT detected_at FROM folder_sync_divergences WHERE folder_id = ?1",
                    params![folder_id],
                    |r| r.get(0),
                )
                .optional()?;
            let detected_at = existing_detected.unwrap_or(now);
            self.conn.execute(
                "INSERT INTO folder_sync_divergences (
                    folder_id, account_id, kind, local_synced_count, missing_count, server_count, detected_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(folder_id) DO UPDATE SET
                    kind = excluded.kind,
                    local_synced_count = excluded.local_synced_count,
                    missing_count = excluded.missing_count,
                    server_count = excluded.server_count,
                    updated_at = excluded.updated_at",
                params![
                    folder_id,
                    account_id,
                    divergence_kind_to_str(kind),
                    local_synced_count as i64,
                    missing_message_ids.len() as i64,
                    server_count as i64,
                    detected_at,
                    now,
                ],
            )?;
            self.conn.execute(
                "DELETE FROM folder_divergence_messages WHERE folder_id = ?1",
                params![folder_id],
            )?;
            let mut ins = self.conn.prepare(
                "INSERT OR IGNORE INTO folder_divergence_messages (folder_id, message_id)
                 SELECT ?1, id FROM messages WHERE id = ?2 AND folder_id = ?1",
            )?;
            for mid in missing_message_ids {
                ins.execute(params![folder_id, mid])?;
            }
            // Refresh missing_count strictly from surviving message rows still in `folder_id`.
            self.conn.execute(
                "UPDATE folder_sync_divergences
                 SET missing_count = (
                     SELECT COUNT(*)
                     FROM folder_divergence_messages dm
                     JOIN messages m ON m.id = dm.message_id
                     WHERE dm.folder_id = ?1 AND m.folder_id = ?1
                 )
                 WHERE folder_id = ?1",
                params![folder_id],
            )?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
                self.get_folder_sync_divergence(folder_id)?.ok_or_else(|| {
                    StorageError::InvalidInput(format!(
                        "folder_sync_divergence missing after upsert: {folder_id}"
                    ))
                })
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    pub fn list_folder_sync_divergences(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<FolderSyncDivergence>, StorageError> {
        let sql_all = "SELECT d.folder_id, d.account_id, f.display_name, f.imap_name, d.kind,
                              d.local_synced_count,
                              (SELECT COUNT(*)
                               FROM folder_divergence_messages dm
                               JOIN messages m ON m.id = dm.message_id
                               WHERE dm.folder_id = d.folder_id AND m.folder_id = d.folder_id) AS live_missing,
                              (SELECT COALESCE(SUM(CASE WHEN m.sync_state = 'headers_only' OR trim(m.eml_rel_path) = '' THEN 1 ELSE 0 END), 0)
                               FROM folder_divergence_messages dm
                               JOIN messages m ON m.id = dm.message_id
                               WHERE dm.folder_id = d.folder_id AND m.folder_id = d.folder_id) AS live_headers_only,
                              d.server_count, d.detected_at, d.updated_at
                       FROM folder_sync_divergences d
                       JOIN folders f ON f.id = d.folder_id
                       ORDER BY d.detected_at ASC, f.display_name ASC";
        let sql_one = "SELECT d.folder_id, d.account_id, f.display_name, f.imap_name, d.kind,
                              d.local_synced_count,
                              (SELECT COUNT(*)
                               FROM folder_divergence_messages dm
                               JOIN messages m ON m.id = dm.message_id
                               WHERE dm.folder_id = d.folder_id AND m.folder_id = d.folder_id) AS live_missing,
                              (SELECT COALESCE(SUM(CASE WHEN m.sync_state = 'headers_only' OR trim(m.eml_rel_path) = '' THEN 1 ELSE 0 END), 0)
                               FROM folder_divergence_messages dm
                               JOIN messages m ON m.id = dm.message_id
                               WHERE dm.folder_id = d.folder_id AND m.folder_id = d.folder_id) AS live_headers_only,
                              d.server_count, d.detected_at, d.updated_at
                       FROM folder_sync_divergences d
                       JOIN folders f ON f.id = d.folder_id
                       WHERE d.account_id = ?1
                       ORDER BY d.detected_at ASC, f.display_name ASC";
        let row_map = |r: &rusqlite::Row<'_>| -> rusqlite::Result<FolderSyncDivergence> {
            Ok(FolderSyncDivergence {
                folder_id: r.get(0)?,
                account_id: r.get(1)?,
                folder_display_name: r.get(2)?,
                folder_imap_name: r.get(3)?,
                kind: str_to_divergence_kind(&r.get::<_, String>(4)?),
                local_synced_count: r.get::<_, i64>(5)?.max(0) as u32,
                missing_count: r.get::<_, i64>(6)?.max(0) as u32,
                headers_only_count: r.get::<_, i64>(7)?.max(0) as u32,
                server_count: r.get::<_, i64>(8)?.max(0) as u32,
                detected_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        };
        let rows: Vec<FolderSyncDivergence> = if let Some(aid) = account_id {
            let mut stmt = self.conn.prepare(sql_one)?;
            let mapped = stmt.query_map(params![aid], row_map)?;
            mapped.collect::<Result<Vec<_>, _>>()?
        } else {
            let mut stmt = self.conn.prepare(sql_all)?;
            let mapped = stmt.query_map([], row_map)?;
            mapped.collect::<Result<Vec<_>, _>>()?
        };
        Ok(rows.into_iter().filter(|d| d.missing_count > 0).collect())
    }

    pub fn get_folder_sync_divergence(
        &self,
        folder_id: &str,
    ) -> Result<Option<FolderSyncDivergence>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT d.folder_id, d.account_id, f.display_name, f.imap_name, d.kind,
                    d.local_synced_count,
                    (SELECT COUNT(*)
                     FROM folder_divergence_messages dm
                     JOIN messages m ON m.id = dm.message_id
                     WHERE dm.folder_id = d.folder_id AND m.folder_id = d.folder_id) AS live_missing,
                    (SELECT COALESCE(SUM(CASE WHEN m.sync_state = 'headers_only' OR trim(m.eml_rel_path) = '' THEN 1 ELSE 0 END), 0)
                     FROM folder_divergence_messages dm
                     JOIN messages m ON m.id = dm.message_id
                     WHERE dm.folder_id = d.folder_id AND m.folder_id = d.folder_id) AS live_headers_only,
                    d.server_count, d.detected_at, d.updated_at
             FROM folder_sync_divergences d
             JOIN folders f ON f.id = d.folder_id
             WHERE d.folder_id = ?1",
        )?;
        let opt = stmt
            .query_row(params![folder_id], |r| {
                Ok(FolderSyncDivergence {
                    folder_id: r.get(0)?,
                    account_id: r.get(1)?,
                    folder_display_name: r.get(2)?,
                    folder_imap_name: r.get(3)?,
                    kind: str_to_divergence_kind(&r.get::<_, String>(4)?),
                    local_synced_count: r.get::<_, i64>(5)?.max(0) as u32,
                    missing_count: r.get::<_, i64>(6)?.max(0) as u32,
                    headers_only_count: r.get::<_, i64>(7)?.max(0) as u32,
                    server_count: r.get::<_, i64>(8)?.max(0) as u32,
                    detected_at: r.get(9)?,
                    updated_at: r.get(10)?,
                })
            })
            .optional()?;
        Ok(opt.filter(|d| d.missing_count > 0))
    }

    pub fn list_divergence_message_ids(
        &self,
        folder_id: &str,
    ) -> Result<HashSet<String>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT dm.message_id
             FROM folder_divergence_messages dm
             JOIN messages m ON m.id = dm.message_id
             WHERE dm.folder_id = ?1 AND m.folder_id = ?1",
        )?;
        let rows = stmt.query_map(params![folder_id], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<HashSet<_>, _>>().map_err(Into::into)
    }

    pub(crate) fn folder_has_sync_divergence_row(&self, folder_id: &str) -> Result<bool, StorageError> {
        let hit: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM folder_sync_divergences WHERE folder_id = ?1 LIMIT 1",
                params![folder_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(hit.is_some())
    }

    pub fn refresh_folder_sync_divergence_count(
        &self,
        folder_id: &str,
    ) -> Result<(), StorageError> {
        self.prune_empty_folder_sync_divergence(folder_id)
    }

    pub(crate) fn prune_empty_folder_sync_divergence(
        &self,
        folder_id: &str,
    ) -> Result<(), StorageError> {
        if !self.folder_has_sync_divergence_row(folder_id)? {
            return Ok(());
        }
        let rem: i64 = self.conn.query_row(
            "SELECT COUNT(*)
             FROM folder_divergence_messages dm
             JOIN messages m ON m.id = dm.message_id
             WHERE dm.folder_id = ?1 AND m.folder_id = ?1",
            params![folder_id],
            |r| r.get(0),
        )?;
        if rem <= 0 {
            self.conn.execute(
                "DELETE FROM folder_sync_divergences WHERE folder_id = ?1",
                params![folder_id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE folder_sync_divergences SET missing_count = ?1, updated_at = ?2 WHERE folder_id = ?3",
                params![rem, Utc::now().timestamp(), folder_id],
            )?;
        }
        Ok(())
    }

    pub fn clear_folder_sync_divergence(&self, folder_id: &str) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "DELETE FROM folder_sync_divergences WHERE folder_id = ?1",
            params![folder_id],
        )?;
        Ok(n > 0)
    }

    /// Remove specific message IDs from a folder's divergence set. Automatically deletes the
    /// parent `folder_sync_divergences` row when zero missing messages remain.
    /// Returns the remaining count.
    pub fn remove_divergence_messages(
        &self,
        folder_id: &str,
        message_ids: &[String],
    ) -> Result<usize, StorageError> {
        if message_ids.is_empty() {
            let rem: i64 = self.conn.query_row(
                "SELECT COUNT(*)
                 FROM folder_divergence_messages dm
                 JOIN messages m ON m.id = dm.message_id
                 WHERE dm.folder_id = ?1 AND m.folder_id = ?1",
                params![folder_id],
                |r| r.get(0),
            )?;
            return Ok(rem.max(0) as usize);
        }
        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let res = (|| -> Result<usize, StorageError> {
            let mut del = self.conn.prepare(
                "DELETE FROM folder_divergence_messages WHERE folder_id = ?1 AND message_id = ?2",
            )?;
            for mid in message_ids {
                del.execute(params![folder_id, mid])?;
            }
            let rem: i64 = self.conn.query_row(
                "SELECT COUNT(*)
                 FROM folder_divergence_messages dm
                 JOIN messages m ON m.id = dm.message_id
                 WHERE dm.folder_id = ?1 AND m.folder_id = ?1",
                params![folder_id],
                |r| r.get(0),
            )?;
            if rem <= 0 {
                self.conn.execute(
                    "DELETE FROM folder_sync_divergences WHERE folder_id = ?1",
                    params![folder_id],
                )?;
                Ok(0)
            } else {
                self.conn.execute(
                    "UPDATE folder_sync_divergences SET missing_count = ?1, updated_at = ?2 WHERE folder_id = ?3",
                    params![rem, Utc::now().timestamp(), folder_id],
                )?;
                Ok(rem as usize)
            }
        })();
        match res {
            Ok(rem) => {
                if own_tx {
                    self.commit_tx()?;
                }
                Ok(rem)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    /// Check whether a folder has any un-flushed pending IMAP op that creates/moves/appends into it
    /// (e.g., an offline A2 create-on-use folder), so `folder_vanished` does not false-trigger.
    pub fn folder_has_pending_incoming_imap_op(
        &self,
        account_id: &str,
        imap_name: &str,
    ) -> Result<bool, StorageError> {
        let hit: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM imap_pending_ops
                 WHERE account_id = ?1 AND target_folder_imap = ?2
                   AND op_kind IN ('move', 'append_sent')
                 LIMIT 1",
                params![account_id, imap_name],
                |r| r.get(0),
            )
            .optional()?;
        Ok(hit.is_some())
    }

    /// End-of-full-sync pass: for every pending divergence on `account_id`, remove any held-back
    /// message that now exists in ANOTHER folder of `account_id` (moved on another device and just
    /// synced into its destination folder during this same full sync). Deletes the stale duplicate
    /// row from the source folder and quarantines its `.eml`. Auto-clears the divergence if the
    /// remaining held-back count reaches 0 or drops below the B1 trigger threshold after cross-folder
    /// moves are accounted for.
    pub fn reconcile_account_divergences_against_other_folders(
        &self,
        account_id: &str,
    ) -> Result<Vec<String>, StorageError> {
        let divergences = self.list_folder_sync_divergences(Some(account_id))?;
        let mut quarantined_emls: Vec<String> = Vec::new();
        for div in divergences {
            let held_ids: Vec<String> = self
                .list_divergence_message_ids(&div.folder_id)?
                .into_iter()
                .collect();
            if held_ids.is_empty() {
                let _ = self.clear_folder_sync_divergence(&div.folder_id);
                continue;
            }
            let classified = self.classify_expunged_messages_for_divergence(
                account_id,
                &div.folder_id,
                &held_ids,
                None,
            )?;
            if classified.moved_elsewhere_ids.is_empty() {
                continue;
            }
            let remaining_missing = classified.truly_missing_ids.len();
            let adjusted_local_synced = (div.local_synced_count as usize)
                .saturating_sub(classified.moved_elsewhere_ids.len());
            let still_triggers = match div.kind {
                DivergenceKind::FolderVanished => remaining_missing > 0,
                DivergenceKind::ServerEmpty | DivergenceKind::MassDisappeared => {
                    evaluate_mass_disappearance_trigger(
                        adjusted_local_synced,
                        remaining_missing,
                        div.server_count as usize,
                    )
                    .is_some()
                }
            };

            self.begin_tx()?;
            let tx_res = (|| -> Result<Vec<String>, StorageError> {
                let mut emls = Vec::new();
                for id in &classified.moved_elsewhere_ids {
                    if let Some((_, rel)) =
                        self.delete_message_db_only_in_folder_batch(id, &div.folder_id)?
                        && !rel.is_empty()
                    {
                        emls.push(rel);
                    }
                }
                if !still_triggers {
                    // Remaining truly missing count fell below trigger threshold (normal small diff);
                    // reconcile them too and clear divergence.
                    for id in &classified.truly_missing_ids {
                        if let Some((_, rel)) =
                            self.delete_message_db_only_in_folder_batch(id, &div.folder_id)?
                            && !rel.is_empty()
                        {
                            emls.push(rel);
                        }
                    }
                    self.clear_folder_sync_divergence(&div.folder_id)?;
                } else {
                    self.conn.execute(
                        "UPDATE folder_sync_divergences
                         SET local_synced_count = ?1,
                             missing_count = (
                                 SELECT COUNT(*)
                                 FROM folder_divergence_messages dm
                                 JOIN messages m ON m.id = dm.message_id
                                 WHERE dm.folder_id = ?2 AND m.folder_id = ?2
                             ),
                             updated_at = ?3
                         WHERE folder_id = ?2",
                        params![adjusted_local_synced as i64, div.folder_id, Utc::now().timestamp()],
                    )?;
                }
                Ok(emls)
            })();
            match tx_res {
                Ok(emls) => {
                    self.commit_tx()?;
                    if let Some(eml_store) = self.eml_store() {
                        for rel in &emls {
                            let _ = eml_store.quarantine_eml(rel);
                        }
                    }
                    quarantined_emls.extend(emls);
                }
                Err(e) => {
                    let _ = self.rollback_tx();
                    return Err(e);
                }
            }
        }
        Ok(quarantined_emls)
    }

    /// Compute the B2/B3 pre-upload confirmation summary for `MergeUpload`.
    pub fn preview_divergence_merge(
        &self,
        folder_id: &str,
    ) -> Result<DivergenceMergePreview, StorageError> {
        let candidates = self.list_divergence_upload_candidates(folder_id)?;
        let mut uploadable_count = 0u32;
        let mut uploadable_bytes = 0u64;
        let mut headers_only_count = 0u32;
        for c in &candidates {
            let has_eml = !c.eml_rel_path.trim().is_empty()
                && self
                    .eml_store()
                    .is_none_or(|es| es.resolve_mail_path(&c.eml_rel_path).is_ok_and(|p| p.is_file()));
            if c.sync_state == MessageSyncState::HeadersOnly || !has_eml {
                headers_only_count += 1;
            } else {
                uploadable_count += 1;
                uploadable_bytes = uploadable_bytes.saturating_add(c.size_bytes);
            }
        }
        Ok(DivergenceMergePreview {
            folder_id: folder_id.to_string(),
            total_missing_count: candidates.len() as u32,
            uploadable_count,
            uploadable_bytes,
            headers_only_count,
        })
    }

    pub fn list_divergence_upload_candidates(
        &self,
        folder_id: &str,
    ) -> Result<Vec<DivergenceUploadCandidate>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.rfc_message_id, m.date_ts, m.is_read, m.is_starred,
                    m.eml_rel_path, m.size_bytes, m.sync_state
             FROM folder_divergence_messages dm
             JOIN messages m ON m.id = dm.message_id
             WHERE dm.folder_id = ?1 AND m.folder_id = ?1
             ORDER BY m.date_ts ASC, m.id ASC",
        )?;
        let rows = stmt.query_map(params![folder_id], |r| {
            let sync_str: String = r.get(7)?;
            let sync_state = match sync_str.as_str() {
                "headers_only" => MessageSyncState::HeadersOnly,
                "body_only" => MessageSyncState::BodyOnly,
                _ => MessageSyncState::Full,
            };
            Ok(DivergenceUploadCandidate {
                message_id: r.get(0)?,
                rfc_message_id: r.get(1)?,
                date_ts: r.get(2)?,
                is_read: r.get::<_, i64>(3)? != 0,
                is_starred: r.get::<_, i64>(4)? != 0,
                eml_rel_path: r.get(5)?,
                size_bytes: r.get::<_, i64>(6)?.max(0) as u64,
                sync_state,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Option 1 (`accept_server`): move local-only missing messages into `<data_dir>/Quarantine/`
    /// (retained for `QUARANTINE_RETENTION_DAYS` = 30 days) and clear the divergence. Never touches
    /// the IMAP server.
    pub fn resolve_divergence_accept_server(
        &self,
        folder_id: &str,
    ) -> Result<DivergenceResolutionReport, StorageError> {
        let div = self.get_folder_sync_divergence(folder_id)?.ok_or_else(|| {
            StorageError::InvalidInput(format!("no pending sync divergence for folder: {folder_id}"))
        })?;
        let missing_ids: Vec<String> = self
            .list_divergence_message_ids(folder_id)?
            .into_iter()
            .collect();
        let mut emls_to_quarantine: Vec<String> = Vec::new();
        let mut processed = 0u32;

        self.begin_tx()?;
        let tx_res = (|| -> Result<(), StorageError> {
            for id in &missing_ids {
                if let Some((_, rel)) = self.delete_message_db_only_in_folder_batch(id, folder_id)? {
                    processed += 1;
                    if !rel.is_empty() {
                        emls_to_quarantine.push(rel);
                    }
                }
            }
            self.clear_folder_sync_divergence(folder_id)?;
            if div.kind == DivergenceKind::FolderVanished {
                let remaining_msgs: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
                    params![folder_id],
                    |r| r.get(0),
                )?;
                if remaining_msgs == 0 {
                    let _ = self
                        .conn
                        .execute("DELETE FROM folders WHERE id = ?1", params![folder_id]);
                }
            }
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                self.commit_tx()?;
                if let Some(eml_store) = self.eml_store() {
                    for rel in &emls_to_quarantine {
                        let _ = eml_store.quarantine_eml(rel);
                    }
                }
                self.refresh_folder_unread_counts()?;
                Ok(DivergenceResolutionReport {
                    folder_id: folder_id.to_string(),
                    action: DivergenceResolutionAction::AcceptServer,
                    resolved: true,
                    processed_count: processed,
                    skipped_headers_only_count: 0,
                    deduplicated_count: 0,
                    remaining_count: 0,
                    quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                    archive_account_id: None,
                    archive_folder_id: None,
                    stopped_reason: None,
                })
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    /// Option 2 (`keep_local_archive`): move local-only missing messages into a read-only
    /// `LocalArchive` account (`local_preserved_archive`) under `<account.email>/<folder>` so they
    /// remain viewable, searchable, and exportable without ever syncing or uploading to IMAP.
    pub fn resolve_divergence_keep_local_archive(
        &self,
        folder_id: &str,
        archive_account_display_name: &str,
    ) -> Result<DivergenceResolutionReport, StorageError> {
        let div = self.get_folder_sync_divergence(folder_id)?.ok_or_else(|| {
            StorageError::InvalidInput(format!("no pending sync divergence for folder: {folder_id}"))
        })?;
        let src_acct = self.get_account(&div.account_id)?.ok_or_else(|| {
            StorageError::InvalidInput(format!("account not found: {}", div.account_id))
        })?;
        let missing_ids: Vec<String> = self
            .list_divergence_message_ids(folder_id)?
            .into_iter()
            .collect();

        let archive_name = if archive_account_display_name.trim().is_empty() {
            "本地保留存档"
        } else {
            archive_account_display_name.trim()
        };
        let archive_folder_path = format!(
            "{}/{}",
            src_acct.email.trim(),
            if div.folder_display_name.trim().is_empty() {
                div.folder_imap_name.trim()
            } else {
                div.folder_display_name.trim()
            }
        );

        let mut deferred_moves: Vec<PendingEmlMove> = Vec::new();
        let mut processed = 0u32;

        self.begin_tx()?;
        let tx_res = (|| -> Result<(String, String), StorageError> {
            let archive_acct = match self.get_account(PRESERVED_LOCAL_ARCHIVE_ACCOUNT_ID)? {
                Some(a) => a,
                None => {
                    let a = Account::new_local_archive(
                        PRESERVED_LOCAL_ARCHIVE_ACCOUNT_ID,
                        archive_name,
                    );
                    self.upsert_account(&a)?;
                    a
                }
            };
            let archive_fld = self.get_or_create_folder_with_display(
                &archive_acct.id,
                &archive_folder_path,
                &archive_folder_path,
                FolderRole::Custom,
            )?;
            for mid in &missing_ids {
                let row: Option<(i64, String)> = self
                    .conn
                    .query_row(
                        "SELECT date_ts, eml_rel_path FROM messages WHERE id = ?1 AND folder_id = ?2",
                        params![mid, folder_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let Some((date_ts, old_rel)) = row else {
                    continue;
                };
                let new_rel = if !old_rel.trim().is_empty()
                    && let Some(eml_store) = self.eml_store()
                    && eml_store
                        .resolve_mail_path(&old_rel)
                        .is_ok_and(|p| p.is_file())
                {
                    let planned = eml_store.plan_move_eml_rel_path(
                        &old_rel,
                        &archive_acct.id,
                        &archive_fld.display_name,
                        date_ts,
                        mid,
                    )?;
                    if planned != old_rel {
                        deferred_moves.push(PendingEmlMove {
                            message_id: mid.clone(),
                            old_rel: old_rel.clone(),
                            new_rel: planned.clone(),
                        });
                    }
                    planned
                } else {
                    old_rel
                };
                self.conn.execute(
                    "UPDATE messages
                     SET account_id = ?1, folder_id = ?2, imap_uid = NULL, eml_rel_path = ?3
                     WHERE id = ?4 AND folder_id = ?5",
                    params![archive_acct.id, archive_fld.id, new_rel, mid, folder_id],
                )?;
                processed += 1;
            }
            self.clear_folder_sync_divergence(folder_id)?;
            if div.kind == DivergenceKind::FolderVanished {
                let remaining_msgs: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
                    params![folder_id],
                    |r| r.get(0),
                )?;
                if remaining_msgs == 0 {
                    let _ = self
                        .conn
                        .execute("DELETE FROM folders WHERE id = ?1", params![folder_id]);
                }
            }
            Ok((archive_acct.id, archive_fld.id))
        })();
        match tx_res {
            Ok((archive_acct_id, archive_fld_id)) => {
                self.commit_tx()?;
                self.apply_pending_eml_moves(&deferred_moves);
                self.refresh_folder_unread_counts()?;
                Ok(DivergenceResolutionReport {
                    folder_id: folder_id.to_string(),
                    action: DivergenceResolutionAction::KeepLocalArchive,
                    resolved: true,
                    processed_count: processed,
                    skipped_headers_only_count: 0,
                    deduplicated_count: 0,
                    remaining_count: 0,
                    quarantine_retention_days: QUARANTINE_RETENTION_DAYS,
                    archive_account_id: Some(archive_acct_id),
                    archive_folder_id: Some(archive_fld_id),
                    stopped_reason: None,
                })
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    /// Update a message's `imap_uid` after B3 merge upload or dedup match.
    ///
    /// R4 Case 2: If `new_uid` is already occupied in the same folder by another row with matching
    /// `rfc_message_id` (or matching `content_sha256` when `rfc_message_id` is absent) — e.g., an
    /// APPEND succeeded whose response was lost and a subsequent sync downloaded a duplicate —
    /// merges both rows into one while preserving the fuller `.eml` file, local labels, star, and
    /// `manually_fetched` flag, and quarantines any redundant `.eml` after commit.
    pub fn mark_divergence_message_uploaded(
        &self,
        folder_id: &str,
        message_id: &str,
        new_uid: Option<u32>,
    ) -> Result<usize, StorageError> {
        struct RowMeta {
            id: String,
            rfc_mid: Option<String>,
            sha256: String,
            eml_rel: String,
            sync_state: String,
            is_starred: bool,
            manually_fetched: bool,
        }
        fn fullness_score(r: &RowMeta) -> u8 {
            let has_eml = !r.eml_rel.trim().is_empty();
            match (r.sync_state.as_str(), has_eml) {
                ("full", true) => 3,
                (_, true) => 2,
                ("body_only", false) => 1,
                _ => 0,
            }
        }
        fn is_same_message(a: &RowMeta, b: &RowMeta) -> bool {
            let mid_a = a.rfc_mid.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let mid_b = b.rfc_mid.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if let (Some(ma), Some(mb)) = (mid_a, mid_b) {
                return ma == mb;
            }
            let sha_a = a.sha256.trim();
            let sha_b = b.sha256.trim();
            !sha_a.is_empty() && sha_a == sha_b
        }

        let mut dup_eml_to_quarantine: Option<String> = None;
        self.begin_tx()?;
        let res = (|| -> Result<usize, StorageError> {
            let occupied_id: Option<String> = if let Some(u) = new_uid {
                self.conn
                    .query_row(
                        "SELECT id FROM messages WHERE folder_id = ?1 AND imap_uid = ?2 AND id != ?3 LIMIT 1",
                        params![folder_id, u, message_id],
                        |r| r.get(0),
                    )
                    .optional()?
            } else {
                None
            };

            let fetch_meta = |id: &str| -> Result<Option<RowMeta>, StorageError> {
                self.conn
                    .query_row(
                        "SELECT id, rfc_message_id, content_sha256, eml_rel_path, sync_state, is_starred, manually_fetched
                         FROM messages
                         WHERE id = ?1 AND folder_id = ?2",
                        params![id, folder_id],
                        |r| {
                            Ok(RowMeta {
                                id: r.get(0)?,
                                rfc_mid: r.get(1)?,
                                sha256: r.get(2)?,
                                eml_rel: r.get(3)?,
                                sync_state: r.get(4)?,
                                is_starred: r.get::<_, i64>(5)? != 0,
                                manually_fetched: r.get::<_, i64>(6)? != 0,
                            })
                        },
                    )
                    .optional()
                    .map_err(Into::into)
            };

            if let (Some(u), Some(other_id)) = (new_uid, occupied_id.as_deref())
                && let (Some(held), Some(other)) = (fetch_meta(message_id)?, fetch_meta(other_id)?)
                && is_same_message(&held, &other)
            {
                let (keep, drop_row) = if fullness_score(&held) >= fullness_score(&other) {
                    (held, other)
                } else {
                    (other, held)
                };
                self.conn.execute(
                    "INSERT OR IGNORE INTO message_labels (message_id, label_id)
                     SELECT ?1, label_id FROM message_labels WHERE message_id = ?2",
                    params![keep.id, drop_row.id],
                )?;
                let merged_star = i32::from(keep.is_starred || drop_row.is_starred);
                let merged_manual = i32::from(keep.manually_fetched || drop_row.manually_fetched);
                self.conn.execute(
                    "UPDATE outbox_messages SET sent_message_id = ?1 WHERE sent_message_id = ?2",
                    params![keep.id, drop_row.id],
                )?;
                let dropped_eml = self
                    .delete_message_db_only_in_folder(&drop_row.id, folder_id)?
                    .map(|(_, rel)| rel)
                    .unwrap_or_default();
                if !dropped_eml.trim().is_empty() && dropped_eml != keep.eml_rel {
                    dup_eml_to_quarantine = Some(dropped_eml);
                }
                self.conn.execute(
                    "UPDATE messages
                     SET imap_uid = ?1, is_starred = ?2, manually_fetched = ?3
                     WHERE id = ?4 AND folder_id = ?5",
                    params![u, merged_star, merged_manual, keep.id, folder_id],
                )?;
                let rem = self.remove_divergence_messages(
                    folder_id,
                    &[keep.id.clone(), drop_row.id.clone()],
                )?;
                return Ok(rem);
            }

            let final_uid = if occupied_id.is_none() { new_uid } else { None };
            self.conn.execute(
                "UPDATE messages SET imap_uid = ?1 WHERE id = ?2 AND folder_id = ?3",
                params![final_uid, message_id, folder_id],
            )?;
            let rem = self.remove_divergence_messages(folder_id, &[message_id.to_string()])?;
            Ok(rem)
        })();
        match res {
            Ok(rem) => {
                self.commit_tx()?;
                if let Some(rel) = dup_eml_to_quarantine
                    && let Some(eml_store) = self.eml_store()
                {
                    let _ = eml_store.quarantine_eml(&rel);
                }
                Ok(rem)
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }

    /// Detach un-uploadable `headers_only` messages from stale server UIDs after all uploadable
    /// messages in a B3 merge have finished, keeping them intact locally and clearing the divergence.
    pub fn finalize_divergence_merge_skipped_headers(
        &self,
        folder_id: &str,
        skipped_ids: &[String],
    ) -> Result<(), StorageError> {
        self.begin_tx()?;
        let res = (|| -> Result<(), StorageError> {
            for mid in skipped_ids {
                self.conn.execute(
                    "UPDATE messages SET imap_uid = NULL WHERE id = ?1 AND folder_id = ?2",
                    params![mid, folder_id],
                )?;
            }
            self.clear_folder_sync_divergence(folder_id)?;
            Ok(())
        })();
        match res {
            Ok(()) => self.commit_tx(),
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
    }
}

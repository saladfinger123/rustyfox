use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::model::{Draft, DraftAttachmentMeta, RolledBackMoveOp};

use super::{StorageError, StorageStore};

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
    pub message_id: Option<String>,
}

const PENDING_OP_MAX_ATTEMPTS: i64 = 5;

impl StorageStore {
    pub fn save_draft(&self, draft: &Draft) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO drafts (
                id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body,
                in_reply_to, updated_at, followup_delay_secs, followup_remind_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                to_addrs = excluded.to_addrs,
                cc_addrs = excluded.cc_addrs,
                bcc_addrs = excluded.bcc_addrs,
                subject = excluded.subject,
                html_body = excluded.html_body,
                text_body = excluded.text_body,
                in_reply_to = excluded.in_reply_to,
                updated_at = excluded.updated_at,
                followup_delay_secs = excluded.followup_delay_secs,
                followup_remind_at = excluded.followup_remind_at",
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
                draft.updated_at,
                draft.followup_delay_secs,
                draft.followup_remind_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_draft(&self, draft_id: &str) -> Result<Option<Draft>, StorageError> {
        self.conn
            .prepare(
                "SELECT id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body,
                        in_reply_to, updated_at, followup_delay_secs, followup_remind_at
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
                    followup_delay_secs: r.get(10)?,
                    followup_remind_at: r.get(11)?,
                })
            })
            .optional()
            .map_err(Into::into)
    }

    pub fn list_drafts(&self, account_id: Option<&str>) -> Result<Vec<Draft>, StorageError> {
        let mut out = Vec::new();
        if let Some(aid) = account_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body,
                        in_reply_to, updated_at, followup_delay_secs, followup_remind_at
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
                    followup_delay_secs: r.get(10)?,
                    followup_remind_at: r.get(11)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, account_id, to_addrs, cc_addrs, bcc_addrs, subject, html_body, text_body,
                        in_reply_to, updated_at, followup_delay_secs, followup_remind_at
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
                    followup_delay_secs: r.get(10)?,
                    followup_remind_at: r.get(11)?,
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
    ) -> Result<i64, StorageError> {
        self.enqueue_imap_op_for_message(
            account_id,
            op_kind,
            src_folder_imap,
            target_folder_imap,
            uid,
            payload_json,
            last_error,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_imap_op_for_message(
        &self,
        account_id: &str,
        op_kind: &str,
        src_folder_imap: &str,
        target_folder_imap: Option<&str>,
        uid: u32,
        payload_json: &str,
        last_error: &str,
        message_id: Option<&str>,
    ) -> Result<i64, StorageError> {
        let initial_attempts: i64 = if last_error.trim().is_empty() { 0 } else { 1 };
        let msg_id_clean = message_id.map(str::trim).filter(|s| !s.is_empty());

        match op_kind {
            "set_flags" => {
                let existing: Option<(i64, String)> = self
                    .conn
                    .query_row(
                        "SELECT id, payload_json FROM imap_pending_ops
                         WHERE account_id = ?1 AND op_kind = 'set_flags'
                           AND src_folder_imap = ?2 AND uid = ?3 AND attempts < ?4
                         ORDER BY id DESC LIMIT 1",
                        params![account_id, src_folder_imap, uid, PENDING_OP_MAX_ATTEMPTS],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                if let Some((existing_id, old_payload)) = existing {
                    let mut merged: serde_json::Value =
                        serde_json::from_str(&old_payload).unwrap_or_else(|_| serde_json::json!({}));
                    let incoming: serde_json::Value =
                        serde_json::from_str(payload_json).unwrap_or_else(|_| serde_json::json!({}));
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
                    self.conn.execute(
                        "UPDATE imap_pending_ops
                         SET payload_json = ?1,
                             last_error = CASE WHEN ?2 = '' THEN last_error ELSE ?2 END,
                             message_id = COALESCE(message_id, ?3)
                         WHERE id = ?4",
                        params![merged_str, last_error, msg_id_clean, existing_id],
                    )?;
                    return Ok(existing_id);
                }
            }
            "move" => {
                let existing_id: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT id FROM imap_pending_ops
                         WHERE account_id = ?1 AND op_kind = 'move'
                           AND src_folder_imap = ?2 AND uid = ?3 AND attempts < ?4
                         ORDER BY id DESC LIMIT 1",
                        params![account_id, src_folder_imap, uid, PENDING_OP_MAX_ATTEMPTS],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = existing_id {
                    self.conn.execute(
                        "UPDATE imap_pending_ops
                         SET target_folder_imap = ?1,
                             payload_json = ?2,
                             last_error = CASE WHEN ?3 = '' THEN last_error ELSE ?3 END,
                             message_id = COALESCE(message_id, ?4)
                         WHERE id = ?5",
                        params![target_folder_imap, payload_json, last_error, msg_id_clean, id],
                    )?;
                    return Ok(id);
                }
            }
            "delete_permanent" => {
                self.conn.execute(
                    "DELETE FROM imap_pending_ops
                     WHERE account_id = ?1 AND op_kind IN ('set_flags', 'move')
                       AND src_folder_imap = ?2 AND uid = ?3 AND attempts < ?4",
                    params![account_id, src_folder_imap, uid, PENDING_OP_MAX_ATTEMPTS],
                )?;
                let existing_id: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT id FROM imap_pending_ops
                         WHERE account_id = ?1 AND op_kind = 'delete_permanent'
                           AND src_folder_imap = ?2 AND uid = ?3 AND attempts < ?4
                         ORDER BY id DESC LIMIT 1",
                        params![account_id, src_folder_imap, uid, PENDING_OP_MAX_ATTEMPTS],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = existing_id {
                    self.conn.execute(
                        "UPDATE imap_pending_ops
                         SET message_id = COALESCE(message_id, ?1)
                         WHERE id = ?2",
                        params![msg_id_clean, id],
                    )?;
                    return Ok(id);
                }
            }
            _ => {}
        }

        self.conn.execute(
            "INSERT INTO imap_pending_ops (
                account_id, op_kind, src_folder_imap, target_folder_imap, uid, payload_json, attempts, last_error, created_at, message_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                account_id,
                op_kind,
                src_folder_imap,
                target_folder_imap,
                uid,
                payload_json,
                initial_attempts,
                last_error,
                Utc::now().timestamp(),
                msg_id_clean,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Return the latest live pending `move` origin `(op_id, src_folder_imap, uid)` for a locally moved message.
    pub fn get_pending_move_origin(
        &self,
        message_id: &str,
    ) -> Result<Option<(i64, String, u32)>, StorageError> {
        self.conn
            .query_row(
                "SELECT id, src_folder_imap, uid FROM imap_pending_ops
                 WHERE message_id = ?1 AND op_kind = 'move' AND attempts < ?2
                 ORDER BY id DESC LIMIT 1",
                params![message_id, PENDING_OP_MAX_ATTEMPTS],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Cancel a pending move when a message is moved back to its origin folder and restore its UID if free.
    pub fn cancel_pending_move_and_restore_uid(
        &self,
        op_id: i64,
        message_id: &str,
        target_folder_id: &str,
        uid: u32,
    ) -> Result<bool, StorageError> {
        self.delete_pending_imap_op(op_id)?;
        let occupied: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE folder_id = ?1 AND imap_uid = ?2 LIMIT 1",
                params![target_folder_id, uid],
                |r| r.get(0),
            )
            .optional()?;
        if occupied.is_none() {
            let n = self.conn.execute(
                "UPDATE messages SET imap_uid = ?1 WHERE id = ?2 AND imap_uid IS NULL",
                params![uid, message_id],
            )?;
            return Ok(n > 0);
        }
        Ok(false)
    }

    /// Backfill a moved message's newly assigned IMAP UID in `target_folder_id` (if free and still NULL)
    /// so immediate Undo or subsequent flag/move/delete actions sync to IMAP right away.
    pub fn set_message_imap_uid(
        &self,
        message_id: &str,
        target_folder_id: &str,
        new_uid: u32,
    ) -> Result<bool, StorageError> {
        let occupied: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE folder_id = ?1 AND imap_uid = ?2 LIMIT 1",
                params![target_folder_id, new_uid],
                |r| r.get(0),
            )
            .optional()?;
        if occupied.is_some() {
            return Ok(false);
        }
        let n = self.conn.execute(
            "UPDATE messages SET imap_uid = ?1
             WHERE id = ?2 AND folder_id = ?3 AND imap_uid IS NULL",
            params![new_uid, message_id, target_folder_id],
        )?;
        Ok(n > 0)
    }

    pub fn list_pending_imap_ops(&self, account_id: &str) -> Result<Vec<PendingImapOp>, StorageError> {
        self.list_all_pending_imap_ops(Some(account_id))
    }

    pub fn list_all_pending_imap_ops(
        &self,
        account_id: Option<&str>,
    ) -> Result<Vec<PendingImapOp>, StorageError> {
        let map_row = |r: &rusqlite::Row<'_>| {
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
                message_id: r.get(10)?,
            })
        };
        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn.prepare(
                "SELECT id, account_id, op_kind, src_folder_imap, target_folder_imap, uid, payload_json, attempts, last_error, created_at, message_id
                 FROM imap_pending_ops
                 WHERE account_id = ?1
                 ORDER BY id ASC",
            )?;
            let rows = stmt.query_map(params![aid], map_row)?;
            return rows.collect::<Result<Vec<_>, _>>().map_err(Into::into);
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, op_kind, src_folder_imap, target_folder_imap, uid, payload_json, attempts, last_error, created_at, message_id
             FROM imap_pending_ops
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], map_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn get_pending_imap_op(&self, id: i64) -> Result<Option<PendingImapOp>, StorageError> {
        self.conn
            .query_row(
                "SELECT id, account_id, op_kind, src_folder_imap, target_folder_imap, uid, payload_json, attempts, last_error, created_at, message_id
                 FROM imap_pending_ops
                 WHERE id = ?1",
                params![id],
                |r| {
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
                        message_id: r.get(10)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn delete_pending_imap_op(&self, id: i64) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM imap_pending_ops WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_pending_imap_ops(&self, ids: &[i64]) -> Result<usize, StorageError> {
        let mut deleted = 0usize;
        for &id in ids {
            deleted += self
                .conn
                .execute("DELETE FROM imap_pending_ops WHERE id = ?1", params![id])?;
        }
        Ok(deleted)
    }

    /// Record a transient network/transport error without consuming permanent retry attempts.
    pub fn record_pending_imap_op_transient_error(
        &self,
        id: i64,
        err: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE imap_pending_ops SET last_error = ?1 WHERE id = ?2",
            params![err, id],
        )?;
        Ok(())
    }

    /// Record an explicit server rejection / permanent failure, incrementing the attempt counter.
    pub fn mark_pending_imap_op_failed(&self, id: i64, err: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE imap_pending_ops SET attempts = attempts + 1, last_error = ?1 WHERE id = ?2",
            params![err, id],
        )?;
        Ok(())
    }

    /// Reset attempts and last_error so a dead-lettered or failed op can be retried.
    pub fn reset_pending_imap_op_attempts(&self, id: i64) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "UPDATE imap_pending_ops SET attempts = 0, last_error = '' WHERE id = ?1",
            params![id],
        )?;
        Ok(n > 0)
    }

    /// Roll back a pending `"move"` op inside the current DB transaction: delete the op,
    /// move the message back to its origin folder, and restore its original IMAP UID when free.
    /// Caller must run `apply_pending_eml_moves` after `COMMIT`.
    pub(super) fn rollback_pending_move_op_db_only(
        &self,
        op: &PendingImapOp,
        reason: &str,
    ) -> Result<(Option<RolledBackMoveOp>, Option<super::PendingEmlMove>), StorageError> {
        self.delete_pending_imap_op(op.id)?;
        if op.op_kind != "move" {
            return Ok((None, None));
        }
        let Some(ref msg_id) = op.message_id else {
            return Ok((None, None));
        };
        let src_folder_id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM folders WHERE account_id = ?1 AND imap_name = ?2",
                params![op.account_id, op.src_folder_imap],
                |r| r.get(0),
            )
            .optional()?;
        let Some(src_fid) = src_folder_id else {
            return Ok((None, None));
        };
        let cur_msg: Option<(String, Option<u32>)> = self
            .conn
            .query_row(
                "SELECT folder_id, imap_uid FROM messages WHERE id = ?1",
                params![msg_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((cur_fid, cur_uid)) = cur_msg else {
            return Ok((None, None));
        };

        let mut pending_move = None;
        if cur_fid != src_fid {
            let (_moved, mv_plan) = self.move_message_db_only(msg_id, &src_fid, true)?;
            pending_move = mv_plan;
        }
        if (cur_fid != src_fid || cur_uid.is_none()) && op.uid > 0 {
            let occupied: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM messages WHERE folder_id = ?1 AND imap_uid = ?2 LIMIT 1",
                    params![src_fid, op.uid],
                    |r| r.get(0),
                )
                .optional()?;
            if occupied.is_none() {
                self.conn.execute(
                    "UPDATE messages SET imap_uid = ?1 WHERE id = ?2 AND folder_id = ?3 AND imap_uid IS NULL",
                    params![op.uid, msg_id, src_fid],
                )?;
            }
        }
        Ok((
            Some(RolledBackMoveOp {
                op_id: op.id,
                account_id: op.account_id.clone(),
                message_id: msg_id.clone(),
                src_folder_imap: op.src_folder_imap.clone(),
                target_folder_imap: op.target_folder_imap.clone().unwrap_or_default(),
                uid: op.uid,
                reason: reason.to_string(),
            }),
            pending_move,
        ))
    }

    /// Immediately roll back a pending `"move"` op (used on explicit permanent server rejection)
    /// without waiting for retry exhaustion.
    pub fn rollback_pending_move_op_now(
        &self,
        id: i64,
        reason: &str,
    ) -> Result<Option<RolledBackMoveOp>, StorageError> {
        self.mark_pending_imap_op_failed_or_rollback(id, reason, 1)
    }

    /// Record an explicit server rejection for a pending IMAP op. When a `"move"` op exhausts
    /// `max_attempts`, atomically restores the message to its origin folder with its original UID
    /// and removes the failed op so local and remote state never stay diverged.
    pub fn mark_pending_imap_op_failed_or_rollback(
        &self,
        id: i64,
        err: &str,
        max_attempts: u32,
    ) -> Result<Option<RolledBackMoveOp>, StorageError> {
        let own_tx = self.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let res = (|| -> Result<(Option<RolledBackMoveOp>, Option<super::PendingEmlMove>), StorageError> {
            let Some(op) = self.get_pending_imap_op(id)? else {
                return Ok((None, None));
            };
            let next_attempts = op.attempts.saturating_add(1);
            if op.op_kind == "move" && next_attempts >= max_attempts {
                self.rollback_pending_move_op_db_only(&op, err)
            } else {
                self.mark_pending_imap_op_failed(id, err)?;
                Ok((None, None))
            }
        })();
        match res {
            Ok((rolled_back, mv_plan)) => {
                if own_tx {
                    self.commit_tx()?;
                    if let Some(mv) = mv_plan {
                        self.apply_pending_eml_moves(&[mv]);
                    }
                }
                Ok(rolled_back)
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                Err(e)
            }
        }
    }

    /// Discard pending IMAP ops requested by the user. Any discarded `"move"` op is cleanly
    /// rolled back to its origin folder with its original IMAP UID restored.
    pub fn discard_pending_imap_ops_with_rollback(
        &self,
        ids: &[i64],
    ) -> Result<(usize, Vec<RolledBackMoveOp>), StorageError> {
        if ids.is_empty() {
            return Ok((0, Vec::new()));
        }
        let mut deferred_moves: Vec<super::PendingEmlMove> = Vec::new();
        let mut rolled_back: Vec<RolledBackMoveOp> = Vec::new();
        let mut discarded = 0usize;

        self.begin_tx()?;
        let res = (|| -> Result<(), StorageError> {
            for &id in ids {
                let Some(op) = self.get_pending_imap_op(id)? else {
                    continue;
                };
                if op.op_kind == "move" {
                    let (rb, mv_plan) =
                        self.rollback_pending_move_op_db_only(&op, "discarded by user")?;
                    if let Some(r) = rb {
                        rolled_back.push(r);
                    }
                    if let Some(mv) = mv_plan {
                        deferred_moves.push(mv);
                    }
                    discarded += 1;
                } else {
                    self.delete_pending_imap_op(id)?;
                    discarded += 1;
                }
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.commit_tx()?;
                self.apply_pending_eml_moves(&deferred_moves);
                Ok((discarded, rolled_back))
            }
            Err(e) => {
                let _ = self.rollback_tx();
                Err(e)
            }
        }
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
}

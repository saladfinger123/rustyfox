use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::model::{Draft, DraftAttachmentMeta};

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
}

impl StorageStore {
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
        Ok(self.conn.last_insert_rowid())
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
}

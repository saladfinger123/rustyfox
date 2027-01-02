use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::model::{Draft, DraftAttachmentMeta};

use super::{StorageError, StorageStore};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum OutboxScheduleKind {
    #[default]
    Undo,
    UserScheduled,
}

impl OutboxScheduleKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Undo => "undo",
            Self::UserScheduled => "user_scheduled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "user_scheduled" => Self::UserScheduled,
            _ => Self::Undo,
        }
    }
}

/// Grace window (10 minutes) for missed user-scheduled sends after app downtime or PC sleep:
/// - `now - not_before <= 600` -> send normally.
/// - `now - not_before > 600`  -> pause into `interrupted_scheduled` (`missed_schedule`) for confirmation.
pub const MISSED_SCHEDULE_GRACE_SECS: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum OutboxStatus {
    Scheduled,
    InterruptedScheduled,
    RestoringDraft,
    Sending,
    Sent,
    SentCopySaved,
    Failed,
    Unknown,
    Cancelled,
}

impl OutboxStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::InterruptedScheduled => "interrupted_scheduled",
            Self::RestoringDraft => "restoring_draft",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::SentCopySaved => "sent_copy_saved",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "scheduled" => Self::Scheduled,
            "interrupted_scheduled" => Self::InterruptedScheduled,
            "restoring_draft" => Self::RestoringDraft,
            "sending" => Self::Sending,
            "sent" => Self::Sent,
            "sent_copy_saved" => Self::SentCopySaved,
            "failed" => Self::Failed,
            "unknown" => Self::Unknown,
            "cancelled" => Self::Cancelled,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct OutboxMessage {
    pub id: String,
    pub account_id: String,
    pub rfc_message_id: String,
    pub subject: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub bcc_addrs: String,
    pub eml_rel_path: String,
    pub content_sha256: String,
    pub status: OutboxStatus,
    pub schedule_kind: OutboxScheduleKind,
    pub interrupted_reason: String,
    pub not_before: i64,
    pub draft_id: Option<String>,
    pub sent_message_id: Option<String>,
    pub sent_folder_imap: Option<String>,
    pub append_claimed_by: Option<String>,
    pub append_claimed_at: Option<i64>,
    pub followup_delay_secs: Option<i64>,
    pub followup_remind_at: Option<i64>,
    pub attempts: u32,
    pub last_error: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewOutboxMessage {
    pub id: String,
    pub account_id: String,
    pub rfc_message_id: String,
    pub subject: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub bcc_addrs: String,
    pub eml_rel_path: String,
    pub content_sha256: String,
    pub not_before: i64,
    pub draft_id: Option<String>,
    pub sent_folder_imap: Option<String>,
    pub schedule_kind: OutboxScheduleKind,
    pub followup_delay_secs: Option<i64>,
    pub followup_remind_at: Option<i64>,
}

fn map_outbox_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<OutboxMessage> {
    let status_raw: String = r.get(9)?;
    let kind_raw: String = r.get(20)?;
    Ok(OutboxMessage {
        id: r.get(0)?,
        account_id: r.get(1)?,
        rfc_message_id: r.get(2)?,
        subject: r.get(3)?,
        to_addrs: r.get(4)?,
        cc_addrs: r.get(5)?,
        bcc_addrs: r.get(6)?,
        eml_rel_path: r.get(7)?,
        content_sha256: r.get(8)?,
        status: OutboxStatus::from_db(&status_raw),
        not_before: r.get(10)?,
        draft_id: r.get(11)?,
        sent_message_id: r.get(12)?,
        sent_folder_imap: r.get(13)?,
        append_claimed_by: r.get(14)?,
        append_claimed_at: r.get(15)?,
        attempts: r.get::<_, i64>(16)?.max(0) as u32,
        last_error: r.get(17)?,
        created_at: r.get(18)?,
        updated_at: r.get(19)?,
        schedule_kind: OutboxScheduleKind::from_db(&kind_raw),
        interrupted_reason: r.get(21)?,
        followup_delay_secs: r.get(22)?,
        followup_remind_at: r.get(23)?,
    })
}

const OUTBOX_COLS: &str = "id, account_id, rfc_message_id, subject, to_addrs, cc_addrs, bcc_addrs,
    eml_rel_path, content_sha256, status, not_before, draft_id, sent_message_id,
    sent_folder_imap, append_claimed_by, append_claimed_at, attempts, last_error,
    created_at, updated_at, schedule_kind, interrupted_reason, followup_delay_secs,
    followup_remind_at";

impl StorageStore {
    pub fn enqueue_outbox_message(
        &self,
        input: &NewOutboxMessage,
    ) -> Result<OutboxMessage, StorageError> {
        let now = Utc::now().timestamp();
        let consume_draft_id = (input.schedule_kind == OutboxScheduleKind::UserScheduled)
            .then(|| input.draft_id.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .flatten()
            .map(str::to_string);
        let stored_draft_id = if consume_draft_id.is_some() {
            None
        } else {
            input.draft_id.clone()
        };

        let old_draft_att_paths: Vec<String> = if let Some(ref did) = consume_draft_id {
            self.list_draft_attachments(did)
                .unwrap_or_default()
                .into_iter()
                .map(|a| a.staging_rel_path)
                .collect()
        } else {
            Vec::new()
        };

        let own_tx = self.conn.is_autocommit();
        if own_tx {
            self.begin_tx()?;
        }
        let op = (|| -> Result<(), StorageError> {
            self.conn.execute(
                "INSERT INTO outbox_messages (
                    id, account_id, rfc_message_id, subject, to_addrs, cc_addrs, bcc_addrs,
                    eml_rel_path, content_sha256, status, not_before, draft_id, sent_message_id,
                    sent_folder_imap, append_claimed_by, append_claimed_at, attempts, last_error,
                    created_at, updated_at, schedule_kind, interrupted_reason, followup_delay_secs,
                    followup_remind_at
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                    ?8, ?9, 'scheduled', ?10, ?11, NULL,
                    ?12, NULL, NULL, 0, '',
                    ?13, ?13, ?14, '', ?15, ?16
                 )",
                params![
                    input.id,
                    input.account_id,
                    input.rfc_message_id,
                    input.subject,
                    input.to_addrs,
                    input.cc_addrs,
                    input.bcc_addrs,
                    input.eml_rel_path,
                    input.content_sha256,
                    input.not_before,
                    stored_draft_id,
                    input.sent_folder_imap,
                    now,
                    input.schedule_kind.as_str(),
                    input.followup_delay_secs,
                    input.followup_remind_at,
                ],
            )?;
            if let Some(ref did) = consume_draft_id {
                self.conn.execute(
                    "DELETE FROM draft_attachments WHERE draft_id = ?1",
                    params![did],
                )?;
                self.conn
                    .execute("DELETE FROM drafts WHERE id = ?1", params![did])?;
            }
            Ok(())
        })();

        match op {
            Ok(()) => {
                if own_tx {
                    self.commit_tx()?;
                }
            }
            Err(e) => {
                if own_tx {
                    let _ = self.rollback_tx();
                }
                return Err(e);
            }
        }

        if let Some(ref did) = consume_draft_id
            && let Some(eml_store) = self.eml_store()
        {
            for rel in old_draft_att_paths {
                let _ = eml_store.delete_draft_attachment(&rel);
            }
            let _ = eml_store.delete_draft_staging_dir(did);
        }

        self.get_outbox_message(&input.id)?
            .ok_or_else(|| StorageError::InvalidInput("inserted outbox row missing".into()))
    }

    pub fn get_outbox_message(&self, id: &str) -> Result<Option<OutboxMessage>, StorageError> {
        let sql = format!("SELECT {OUTBOX_COLS} FROM outbox_messages WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], map_outbox_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn list_outbox_messages(
        &self,
        account_id: Option<&str>,
        statuses: Option<&[OutboxStatus]>,
    ) -> Result<Vec<OutboxMessage>, StorageError> {
        let mut clauses: Vec<String> = Vec::new();
        let mut args: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(rusqlite::types::Value::Text(aid.to_string()));
            clauses.push(format!("account_id = ?{}", args.len()));
        }
        if let Some(sts) = statuses
            && !sts.is_empty()
        {
            let placeholders: Vec<String> = sts
                .iter()
                .map(|st| {
                    args.push(rusqlite::types::Value::Text(st.as_str().to_string()));
                    format!("?{}", args.len())
                })
                .collect();
            clauses.push(format!("status IN ({})", placeholders.join(", ")));
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        let sql = format!("SELECT {OUTBOX_COLS} FROM outbox_messages{where_sql} ORDER BY created_at ASC, id ASC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args), map_outbox_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn list_due_scheduled_outbox(&self, now_ts: i64) -> Result<Vec<OutboxMessage>, StorageError> {
        let sql = format!(
            "SELECT {OUTBOX_COLS} FROM outbox_messages
             WHERE status = 'scheduled' AND not_before <= ?1
             ORDER BY not_before ASC, created_at ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![now_ts], map_outbox_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn list_scheduled_outbox_by_kind(
        &self,
        schedule_kind: OutboxScheduleKind,
    ) -> Result<Vec<OutboxMessage>, StorageError> {
        let sql = format!(
            "SELECT {OUTBOX_COLS} FROM outbox_messages
             WHERE status = 'scheduled' AND schedule_kind = ?1
             ORDER BY not_before ASC, created_at ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![schedule_kind.as_str()], map_outbox_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// List user-scheduled messages that are due within the 10-minute grace window
    /// (`not_before <= now_ts` and `now_ts - not_before <= MISSED_SCHEDULE_GRACE_SECS`).
    pub fn list_due_user_scheduled_outbox(
        &self,
        now_ts: i64,
    ) -> Result<Vec<OutboxMessage>, StorageError> {
        let sql = format!(
            "SELECT {OUTBOX_COLS} FROM outbox_messages
             WHERE status = 'scheduled'
               AND schedule_kind = 'user_scheduled'
               AND not_before <= ?1
               AND (?1 - not_before) <= ?2
             ORDER BY not_before ASC, created_at ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![now_ts, MISSED_SCHEDULE_GRACE_SECS], map_outbox_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Atomically cancel a `scheduled` outbox message before SMTP submission starts.
    /// Returns `true` only if the row was still in `scheduled` state.
    pub fn cancel_scheduled_outbox(&self, id: &str) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'cancelled', updated_at = ?1
             WHERE id = ?2 AND status = 'scheduled'",
            params![now, id],
        )?;
        Ok(n > 0)
    }

    /// Cancel all currently `scheduled` **undo-window** outbox rows (e.g. user chooses
    /// "Discard pending sends & quit"). Deliberately preserves `user_scheduled` rows.
    /// Returns the staged `eml_rel_path`s for cleanup.
    pub fn cancel_all_scheduled_outbox(&self) -> Result<Vec<String>, StorageError> {
        let now = Utc::now().timestamp();
        let mut stmt = self.conn.prepare(
            "SELECT id, eml_rel_path FROM outbox_messages
             WHERE status = 'scheduled' AND schedule_kind = 'undo'",
        )?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut cancelled_paths = Vec::new();
        for (id, eml_rel_path) in rows {
            let n = self.conn.execute(
                "UPDATE outbox_messages
                 SET status = 'cancelled', updated_at = ?1
                 WHERE id = ?2 AND status = 'scheduled' AND schedule_kind = 'undo'",
                params![now, id],
            )?;
            if n > 0 {
                cancelled_paths.push(eml_rel_path);
            }
        }
        Ok(cancelled_paths)
    }

    /// Atomically transition `scheduled -> sending` so at most one worker ever submits a message.
    pub fn claim_outbox_for_sending(&self, id: &str) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'sending', attempts = attempts + 1, updated_at = ?1
             WHERE id = ?2 AND status = 'scheduled'",
            params![now, id],
        )?;
        Ok(n > 0)
    }

    /// Atomically claim a due `user_scheduled` row for sending at `now_ts`.
    /// Enforces `not_before <= now_ts` AND `now_ts - not_before <= MISSED_SCHEDULE_GRACE_SECS`
    /// in the same SQL statement so a concurrent reschedule to a later time or a missed-schedule
    /// transition can never race into a premature or duplicate send.
    pub fn claim_due_user_scheduled_for_sending(
        &self,
        id: &str,
        now_ts: i64,
    ) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'sending', attempts = attempts + 1, updated_at = ?1
             WHERE id = ?2
               AND status = 'scheduled'
               AND schedule_kind = 'user_scheduled'
               AND not_before <= ?1
               AND (?1 - not_before) <= ?3",
            params![now_ts, id, MISSED_SCHEDULE_GRACE_SECS],
        )?;
        Ok(n > 0)
    }

    /// Atomically reschedule a pending `user_scheduled` row to a new future UTC timestamp.
    /// Returns `Ok(None)` if the row was already claimed (`sending`), cancelled, or not user-scheduled.
    pub fn reschedule_user_scheduled_outbox_at(
        &self,
        id: &str,
        new_not_before: i64,
        now_ts: i64,
    ) -> Result<Option<OutboxMessage>, StorageError> {
        if new_not_before <= now_ts {
            return Err(StorageError::InvalidInput(
                "Scheduled send time must be in the future".into(),
            ));
        }
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET not_before = ?1, updated_at = ?2
             WHERE id = ?3 AND status = 'scheduled' AND schedule_kind = 'user_scheduled'",
            params![new_not_before, now_ts, id],
        )?;
        if n == 0 {
            return Ok(None);
        }
        self.get_outbox_message(id)
    }

    /// Re-queue a `failed`, `unknown`, or startup-paused `interrupted_scheduled` outbox message
    /// only when explicitly triggered by the user. Atomic update ensures at most one confirmation
    /// can transition the row back to `scheduled`.
    pub fn requeue_outbox_for_manual_retry(&self, id: &str) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'scheduled',
                 not_before = ?1,
                 interrupted_reason = '',
                 last_error = '',
                 updated_at = ?1
             WHERE id = ?2 AND status IN ('failed', 'unknown', 'interrupted_scheduled')",
            params![now, id],
        )?;
        Ok(n > 0)
    }

    /// Atomically claim a scheduled/paused/failed/unknown outbox row into transient `restoring_draft`
    /// state so it cannot race a concurrent "Send now" / scheduler tick AND remains
    /// crash-recoverable on startup if the process terminates before draft commit.
    pub fn claim_outbox_for_move_to_draft(
        &self,
        id: &str,
    ) -> Result<Option<OutboxStatus>, StorageError> {
        let Some(row) = self.get_outbox_message(id)? else {
            return Ok(None);
        };
        if !matches!(
            row.status,
            OutboxStatus::Scheduled
                | OutboxStatus::InterruptedScheduled
                | OutboxStatus::Failed
                | OutboxStatus::Unknown
        ) {
            return Ok(None);
        }
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'restoring_draft', updated_at = ?1
             WHERE id = ?2 AND status = ?3",
            params![now, id, row.status.as_str()],
        )?;
        if n > 0 { Ok(Some(row.status)) } else { Ok(None) }
    }

    /// Restore a claimed `restoring_draft` outbox row back to its prior status on failure.
    pub fn restore_claimed_outbox_status(
        &self,
        id: &str,
        prev_status: OutboxStatus,
    ) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = ?1, updated_at = ?2
             WHERE id = ?3 AND status = 'restoring_draft'",
            params![prev_status.as_str(), now, id],
        )?;
        Ok(n > 0)
    }

    /// Atomically persist the restored draft, replace its full `draft_attachments` set, and
    /// delete the claimed `restoring_draft` outbox row in a single SQLite transaction.
    ///
    /// Returns obsolete previous draft attachment `staging_rel_path`s to clean up only after
    /// commit succeeds. Any failure rolls back the entire transaction without disturbing either
    /// the outbox row or any pre-existing draft and its attachments.
    pub fn commit_outbox_move_to_draft(
        &self,
        outbox_id: &str,
        draft: &Draft,
        attachments: &[DraftAttachmentMeta],
    ) -> Result<Vec<String>, StorageError> {
        let old_atts = self.list_draft_attachments(&draft.id)?;
        let keep_paths: std::collections::HashSet<&str> = attachments
            .iter()
            .map(|a| a.staging_rel_path.as_str())
            .collect();

        self.begin_tx()?;
        let op = (|| -> Result<(), StorageError> {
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
            self.conn.execute(
                "DELETE FROM draft_attachments WHERE draft_id = ?1",
                params![draft.id],
            )?;
            for att in attachments {
                self.conn.execute(
                    "INSERT INTO draft_attachments (
                        id, draft_id, filename, content_type, size_bytes, staging_rel_path, content_id, is_inline
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        att.id,
                        draft.id,
                        att.filename,
                        att.content_type,
                        att.size_bytes as i64,
                        att.staging_rel_path,
                        att.content_id,
                        i32::from(att.is_inline),
                    ],
                )?;
            }
            let deleted = self.conn.execute(
                "DELETE FROM outbox_messages WHERE id = ?1 AND status = 'restoring_draft'",
                params![outbox_id],
            )?;
            if deleted == 0 {
                return Err(StorageError::InvalidInput(
                    "outbox row no longer in restoring_draft state".into(),
                ));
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

        let obsolete_paths = old_atts
            .into_iter()
            .filter(|item| !keep_paths.contains(item.staging_rel_path.as_str()))
            .map(|item| item.staging_rel_path)
            .collect();
        Ok(obsolete_paths)
    }

    /// Mark an outbox message as accepted by SMTP (`sending -> sent`).
    pub fn mark_outbox_sent(
        &self,
        id: &str,
        sent_folder_imap: Option<&str>,
    ) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'sent',
                 sent_folder_imap = COALESCE(?1, sent_folder_imap),
                 last_error = '',
                 updated_at = ?2
             WHERE id = ?3 AND status = 'sending'",
            params![sent_folder_imap, now, id],
        )?;
        Ok(n > 0)
    }

    /// Mark a claimed (`sending`) outbox message as explicitly rejected (`sending -> failed`).
    /// Never matches `scheduled` rows; use [`Self::mark_scheduled_outbox_failed`] for pre-claim errors.
    pub fn mark_outbox_failed(&self, id: &str, err: &str) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'failed', last_error = ?1, updated_at = ?2
             WHERE id = ?3 AND status = 'sending'",
            params![err, now, id],
        )?;
        Ok(n > 0)
    }

    /// Mark an unclaimed (`scheduled`) outbox message as failed before submission (`scheduled -> failed`).
    /// Never modifies a row that another worker already claimed into `sending`.
    pub fn mark_scheduled_outbox_failed(&self, id: &str, err: &str) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'failed', last_error = ?1, updated_at = ?2
             WHERE id = ?3 AND status = 'scheduled'",
            params![err, now, id],
        )?;
        Ok(n > 0)
    }

    /// Mark an outbox message as indeterminate (`sending -> unknown`). Never auto-retried.
    pub fn mark_outbox_unknown(&self, id: &str, err: &str) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'unknown', last_error = ?1, updated_at = ?2
             WHERE id = ?3 AND status = 'sending'",
            params![err, now, id],
        )?;
        Ok(n > 0)
    }

    /// Record local Sent persistence info while the message stays in `sent` (awaiting IMAP APPEND).
    pub fn set_outbox_sent_local_info(
        &self,
        id: &str,
        sent_message_id: Option<&str>,
        sent_folder_imap: Option<&str>,
        warning: Option<&str>,
    ) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "UPDATE outbox_messages
             SET sent_message_id = COALESCE(?1, sent_message_id),
                 sent_folder_imap = COALESCE(?2, sent_folder_imap),
                 last_error = COALESCE(?3, last_error),
                 updated_at = ?4
             WHERE id = ?5",
            params![sent_message_id, sent_folder_imap, warning, now, id],
        )?;
        Ok(())
    }

    /// Claim exclusive lease to upload the Sent copy for a `sent` outbox row.
    /// Prevents duplicate concurrent APPENDs between immediate send and background sync.
    pub fn claim_outbox_for_append(
        &self,
        id: &str,
        worker_id: &str,
        now_ts: i64,
        lease_secs: i64,
    ) -> Result<bool, StorageError> {
        let stale_before = now_ts.saturating_sub(lease_secs);
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET append_claimed_by = ?1, append_claimed_at = ?2, updated_at = ?2
             WHERE id = ?3
               AND status = 'sent'
               AND (append_claimed_by IS NULL OR append_claimed_at IS NULL OR append_claimed_at < ?4)",
            params![worker_id, now_ts, id, stale_before],
        )?;
        Ok(n > 0)
    }

    pub fn release_outbox_append_claim(
        &self,
        id: &str,
        worker_id: &str,
        err: &str,
    ) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "UPDATE outbox_messages
             SET append_claimed_by = NULL,
                 append_claimed_at = NULL,
                 last_error = ?1,
                 updated_at = ?2
             WHERE id = ?3 AND append_claimed_by = ?4",
            params![err, now, id, worker_id],
        )?;
        Ok(())
    }

    /// Finalize `sent -> sent_copy_saved` once local copy (and remote APPEND if required) is complete.
    pub fn mark_outbox_sent_copy_saved(
        &self,
        id: &str,
        sent_message_id: Option<&str>,
    ) -> Result<bool, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'sent_copy_saved',
                 sent_message_id = COALESCE(?1, sent_message_id),
                 append_claimed_by = NULL,
                 append_claimed_at = NULL,
                 last_error = '',
                 updated_at = ?2
             WHERE id = ?3 AND status = 'sent'",
            params![sent_message_id, now, id],
        )?;
        Ok(n > 0)
    }

    /// Crash-recovery on startup: any row left in `sending` across a process kill had an
    /// indeterminate SMTP outcome and must move to `unknown` (never auto-resend).
    pub fn recover_interrupted_sending_outbox(&self) -> Result<usize, StorageError> {
        let now = Utc::now().timestamp();
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'unknown',
                 last_error = CASE
                     WHEN last_error = '' THEN 'Process terminated while sending; delivery status unknown'
                     ELSE last_error
                 END,
                 updated_at = ?1
             WHERE status = 'sending'",
            params![now],
        )?;
        Ok(n)
    }

    /// Crash-recovery on startup at explicit timestamp `now_ts`:
    /// - All `undo` rows in `scheduled` or `restoring_draft` -> `interrupted_scheduled` (`app_restarted`).
    /// - Any `user_scheduled` row in `restoring_draft` -> `interrupted_scheduled` (`app_restarted`).
    /// - Any `user_scheduled` row in `scheduled` missed by MORE than 10 minutes (`now_ts - not_before > 600`)
    ///   -> `interrupted_scheduled` (`missed_schedule`).
    /// - `user_scheduled` rows not yet due OR within the 10-minute grace window stay `scheduled`
    ///   so the scheduler continues waiting or sends them normally.
    pub fn recover_interrupted_scheduled_outbox_at(
        &self,
        now_ts: i64,
    ) -> Result<usize, StorageError> {
        let n_undo = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'interrupted_scheduled',
                 interrupted_reason = 'app_restarted',
                 updated_at = ?1
             WHERE (schedule_kind = 'undo' AND status IN ('scheduled', 'restoring_draft'))
                OR (schedule_kind = 'user_scheduled' AND status = 'restoring_draft')",
            params![now_ts],
        )?;
        let n_missed = self.pause_missed_user_scheduled_outbox_at(now_ts)?;
        Ok(n_undo + n_missed)
    }

    /// Transition any `user_scheduled` rows whose planned time has passed by MORE than
    /// [`MISSED_SCHEDULE_GRACE_SECS`] (10 minutes) into `interrupted_scheduled` with
    /// `interrupted_reason = 'missed_schedule'`. Called on startup and every scheduler tick
    /// (covering PC sleep/wake and forward clock jumps).
    pub fn pause_missed_user_scheduled_outbox_at(
        &self,
        now_ts: i64,
    ) -> Result<usize, StorageError> {
        let n = self.conn.execute(
            "UPDATE outbox_messages
             SET status = 'interrupted_scheduled',
                 interrupted_reason = 'missed_schedule',
                 updated_at = ?1
             WHERE schedule_kind = 'user_scheduled'
               AND status = 'scheduled'
               AND (?1 - not_before) > ?2",
            params![now_ts, MISSED_SCHEDULE_GRACE_SECS],
        )?;
        Ok(n)
    }

    /// Startup recovery convenience wrapper using current UTC wall clock.
    pub fn recover_interrupted_scheduled_outbox(&self) -> Result<usize, StorageError> {
        self.recover_interrupted_scheduled_outbox_at(Utc::now().timestamp())
    }

    pub fn delete_outbox_message(&self, id: &str) -> Result<bool, StorageError> {
        let n = self
            .conn
            .execute("DELETE FROM outbox_messages WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    /// Delete an outbox row only when it is safe to discard (never while `sending` or awaiting
    /// Sent-copy completion in `sent`).
    pub fn delete_discardable_outbox_message(&self, id: &str) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "DELETE FROM outbox_messages
             WHERE id = ?1 AND status IN ('failed', 'unknown', 'cancelled', 'scheduled', 'interrupted_scheduled')",
            params![id],
        )?;
        Ok(n > 0)
    }

    pub fn find_message_id_by_rfc_id(
        &self,
        account_id: &str,
        folder_id: &str,
        rfc_message_id: &str,
    ) -> Result<Option<String>, StorageError> {
        let clean = rfc_message_id.trim();
        if clean.is_empty() {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT id FROM messages
                 WHERE account_id = ?1 AND folder_id = ?2 AND rfc_message_id = ?3
                 LIMIT 1",
                params![account_id, folder_id, clean],
                |r| r.get(0),
            )
            .optional()
            .map_err(Into::into)
    }
}

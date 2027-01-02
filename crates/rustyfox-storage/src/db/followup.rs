use std::collections::{HashMap, HashSet};

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use rustyfox_core::eml::{
    canonical_message_id_key, extract_bare_email_lower, is_auto_reply_or_bounce_headers,
    is_bounce_sender_addr, is_postmaster_bounce,
};
use uuid::Uuid;

use super::{StorageError, StorageStore};

/// Maximum bytes read from a legacy `.eml` file when lazily probing headers for auto-reply
/// or bounce markers (never loads bodies or attachments).
const MAX_HEADER_PROBE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum FollowupStatus {
    Pending,
    Due,
    Replied,
    Done,
    Cancelled,
}

impl FollowupStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Due => "due",
            Self::Replied => "replied",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "pending" => Self::Pending,
            "due" => Self::Due,
            "replied" => Self::Replied,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            _ => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FollowupReminder {
    pub id: String,
    pub account_id: String,
    pub rfc_message_id: String,
    pub rfc_message_id_norm: String,
    pub message_id: Option<String>,
    pub subject: String,
    pub to_addrs: String,
    pub sent_at: i64,
    pub remind_at: i64,
    pub status: FollowupStatus,
    pub notified_at: Option<i64>,
    pub replied_msg_id: Option<String>,
    pub replied_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct UpsertFollowupInput {
    pub account_id: String,
    pub rfc_message_id: String,
    pub message_id: Option<String>,
    pub subject: String,
    pub to_addrs: String,
    pub sent_at: i64,
    pub remind_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct FollowupTargetLocation {
    pub account_id: String,
    pub folder_id: String,
    pub message_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowupReconcileReport {
    pub replied_ids: Vec<String>,
    pub newly_due: Vec<FollowupReminder>,
}

struct ReplyCandidateRow {
    followup_id: String,
    target_norm: String,
    exclude_message_id: Option<String>,
    msg_id: String,
    msg_rfc_norm: String,
    from_addr: String,
    subject: String,
    date_ts: i64,
    is_auto_state: i32,
    eml_rel_path: String,
}

const FOLLOWUP_COLS: &str = "id, account_id, rfc_message_id, rfc_message_id_norm, message_id,
    subject, to_addrs, sent_at, remind_at, status, notified_at, replied_msg_id, replied_at,
    created_at, updated_at";

fn map_followup_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FollowupReminder> {
    let status_raw: String = r.get(9)?;
    Ok(FollowupReminder {
        id: r.get(0)?,
        account_id: r.get(1)?,
        rfc_message_id: r.get(2)?,
        rfc_message_id_norm: r.get(3)?,
        message_id: r.get(4)?,
        subject: r.get(5)?,
        to_addrs: r.get(6)?,
        sent_at: r.get(7)?,
        remind_at: r.get(8)?,
        status: FollowupStatus::from_db(&status_raw),
        notified_at: r.get(10)?,
        replied_msg_id: r.get(11)?,
        replied_at: r.get(12)?,
        created_at: r.get(13)?,
        updated_at: r.get(14)?,
    })
}

fn format_display_rfc_id(raw: &str) -> Option<(String, String)> {
    let norm = canonical_message_id_key(raw)?;
    let trimmed = raw.trim().trim_matches(['<', '>']).trim();
    Some((format!("<{trimmed}>"), norm))
}

struct ReplyCandidateRef<'a> {
    target_norm: &'a str,
    exclude_message_id: Option<&'a str>,
    msg_id: &'a str,
    msg_rfc_norm: &'a str,
    from_addr: &'a str,
    subject: &'a str,
    is_auto_state: i32,
    eml_rel_path: &'a str,
}

impl StorageStore {
    fn own_account_emails_lower(&self) -> Result<HashSet<String>, StorageError> {
        let mut stmt = self.conn.prepare_cached("SELECT email FROM accounts")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut set = HashSet::new();
        for email in rows {
            let clean = extract_bare_email_lower(&email?);
            if !clean.is_empty() {
                set.insert(clean);
            }
        }
        Ok(set)
    }

    fn candidate_is_qualifying_reply(
        &self,
        own_emails: &HashSet<String>,
        cand: &ReplyCandidateRef<'_>,
    ) -> bool {
        if cand.exclude_message_id.is_some_and(|ex| ex == cand.msg_id) {
            return false;
        }
        if !cand.msg_rfc_norm.is_empty() && cand.msg_rfc_norm == cand.target_norm {
            return false;
        }
        let sender_email = extract_bare_email_lower(cand.from_addr);
        if sender_email.is_empty() || own_emails.contains(&sender_email) {
            return false;
        }
        if cand.is_auto_state > 0
            || is_bounce_sender_addr(cand.from_addr)
            || is_postmaster_bounce(cand.from_addr, cand.subject)
        {
            return false;
        }
        // Lazy capped header-only probe for pre-v21 / unchecked rows that actually matched
        // a reminder's Message-ID. Result is persisted back so disk is probed at most once.
        if cand.is_auto_state < 0 && !cand.eml_rel_path.trim().is_empty() {
            if let Ok(Some(header_bytes)) =
                self.read_eml_header_bytes(cand.eml_rel_path, MAX_HEADER_PROBE_BYTES)
            {
                let is_auto = is_auto_reply_or_bounce_headers(&header_bytes);
                let _ = self.set_message_auto_reply(cand.msg_id, is_auto);
                if is_auto {
                    return false;
                }
            } else {
                let _ = self.set_message_auto_reply(cand.msg_id, false);
            }
        }
        true
    }

    /// Find the earliest qualifying human reply in `account_id` (across ALL folders) whose
    /// `In-Reply-To` or `References` references `target_rfc_id`, using the indexed
    /// `message_reply_refs` table (O(log N) B-tree lookup).
    ///
    /// Rules:
    /// - Same account, any folder.
    /// - Not the sent message itself (`rfc_message_id_norm != target_norm`).
    /// - Sender is not any of the user's own accounts.
    /// - Not an auto-reply (`Auto-Submitted` != `no`, `X-Autoreply`, `X-Autorespond`) or bounce/DSN.
    pub fn find_qualifying_reply_for_rfc_id(
        &self,
        account_id: &str,
        target_rfc_id: &str,
        exclude_message_id: Option<&str>,
    ) -> Result<Option<(String, i64)>, StorageError> {
        let Some(target_norm) = canonical_message_id_key(target_rfc_id) else {
            return Ok(None);
        };

        let candidates = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT m.id, m.rfc_message_id_norm, m.from_addr, m.subject,
                        m.date_ts, m.is_auto_reply, m.eml_rel_path
                 FROM message_reply_refs r
                 JOIN messages m ON m.id = r.message_id
                 WHERE r.account_id = ?1 AND r.ref_id_norm = ?2
                 ORDER BY m.date_ts ASC, m.id ASC",
            )?;
            stmt.query_map(params![account_id, target_norm], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i32>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };

        if candidates.is_empty() {
            return Ok(None);
        }
        let own_emails = self.own_account_emails_lower()?;

        for (msg_id, msg_rfc_norm, from_addr, subject, date_ts, is_auto_state, eml_rel_path) in
            candidates
        {
            if self.candidate_is_qualifying_reply(
                &own_emails,
                &ReplyCandidateRef {
                    target_norm: &target_norm,
                    exclude_message_id,
                    msg_id: &msg_id,
                    msg_rfc_norm: &msg_rfc_norm,
                    from_addr: &from_addr,
                    subject: &subject,
                    is_auto_state,
                    eml_rel_path: &eml_rel_path,
                },
            ) {
                return Ok(Some((msg_id, date_ts)));
            }
        }

        Ok(None)
    }

    /// Create or update a follow-up reminder at `now_ts`.
    /// If a qualifying reply already exists in the mailbox, stores/returns `status = Replied`
    /// so no spurious reminder ever fires.
    pub fn upsert_followup_reminder_at(
        &self,
        input: &UpsertFollowupInput,
        now_ts: i64,
    ) -> Result<FollowupReminder, StorageError> {
        let Some((display_rfc_id, norm_rfc_id)) = format_display_rfc_id(&input.rfc_message_id)
        else {
            return Err(StorageError::InvalidInput(
                "Message-ID is required for a follow-up reminder".into(),
            ));
        };

        let existing_reply = self.find_qualifying_reply_for_rfc_id(
            &input.account_id,
            &display_rfc_id,
            input.message_id.as_deref(),
        )?;

        let (status, replied_msg_id, replied_at) = match existing_reply {
            Some((rid, rts)) => (FollowupStatus::Replied, Some(rid), Some(rts)),
            None => {
                if input.remind_at <= now_ts {
                    (FollowupStatus::Due, None, None)
                } else {
                    (FollowupStatus::Pending, None, None)
                }
            }
        };

        let existing = self.get_followup_by_rfc_id(&input.account_id, &display_rfc_id)?;
        let id = existing
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| format!("flw_{}", Uuid::new_v4().simple()));

        self.conn.execute(
            "INSERT INTO followup_reminders (
                id, account_id, rfc_message_id, rfc_message_id_norm, message_id,
                subject, to_addrs, sent_at, remind_at, status, notified_at,
                replied_msg_id, replied_at, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5,
                ?6, ?7, ?8, ?9, ?10, NULL,
                ?11, ?12, ?13, ?13
             )
             ON CONFLICT(account_id, rfc_message_id_norm) DO UPDATE SET
                rfc_message_id = excluded.rfc_message_id,
                message_id = COALESCE(excluded.message_id, followup_reminders.message_id),
                subject = CASE WHEN excluded.subject != '' THEN excluded.subject ELSE followup_reminders.subject END,
                to_addrs = CASE WHEN excluded.to_addrs != '' THEN excluded.to_addrs ELSE followup_reminders.to_addrs END,
                sent_at = CASE WHEN excluded.sent_at > 0 THEN excluded.sent_at ELSE followup_reminders.sent_at END,
                remind_at = excluded.remind_at,
                status = excluded.status,
                notified_at = NULL,
                replied_msg_id = excluded.replied_msg_id,
                replied_at = excluded.replied_at,
                updated_at = excluded.updated_at",
            params![
                id,
                input.account_id,
                display_rfc_id,
                norm_rfc_id,
                input.message_id,
                input.subject,
                input.to_addrs,
                input.sent_at,
                input.remind_at,
                status.as_str(),
                replied_msg_id,
                replied_at,
                now_ts,
            ],
        )?;

        self.get_followup_by_rfc_id(&input.account_id, &display_rfc_id)?
            .ok_or_else(|| StorageError::InvalidInput("upserted follow-up reminder missing".into()))
    }

    pub fn upsert_followup_reminder(
        &self,
        input: &UpsertFollowupInput,
    ) -> Result<FollowupReminder, StorageError> {
        self.upsert_followup_reminder_at(input, Utc::now().timestamp())
    }

    pub fn get_followup_reminder(&self, id: &str) -> Result<Option<FollowupReminder>, StorageError> {
        let sql = format!("SELECT {FOLLOWUP_COLS} FROM followup_reminders WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], map_followup_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn get_followup_by_rfc_id(
        &self,
        account_id: &str,
        rfc_message_id: &str,
    ) -> Result<Option<FollowupReminder>, StorageError> {
        let Some(norm) = canonical_message_id_key(rfc_message_id) else {
            return Ok(None);
        };
        let sql = format!(
            "SELECT {FOLLOWUP_COLS} FROM followup_reminders
             WHERE account_id = ?1 AND rfc_message_id_norm = ?2"
        );
        self.conn
            .query_row(&sql, params![account_id, norm], map_followup_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn list_followup_reminders(
        &self,
        account_id: Option<&str>,
        statuses: Option<&[FollowupStatus]>,
    ) -> Result<Vec<FollowupReminder>, StorageError> {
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
        let sql = format!(
            "SELECT {FOLLOWUP_COLS} FROM followup_reminders{where_sql}
             ORDER BY CASE WHEN status = 'due' THEN 0 ELSE 1 END, remind_at ASC, created_at ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args), map_followup_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Reconcile all active (`pending`/`due`) follow-up reminders against incoming replies and
    /// clock time `now_ts` using a single batched indexed join over `message_reply_refs`.
    /// Returns IDs auto-cancelled by replies and due items that have not yet been notified
    /// (`notified_at IS NULL`).
    pub fn evaluate_followup_reminders_at(
        &self,
        account_id: Option<&str>,
        now_ts: i64,
    ) -> Result<FollowupReconcileReport, StorageError> {
        let active = self.list_followup_reminders(
            account_id,
            Some(&[FollowupStatus::Pending, FollowupStatus::Due]),
        )?;
        if active.is_empty() {
            return Ok(FollowupReconcileReport {
                replied_ids: Vec::new(),
                newly_due: Vec::new(),
            });
        }

        // Single batched indexed JOIN across all active reminders (0 full-table scans).
        let candidates: Vec<ReplyCandidateRow> = {
            if let Some(aid) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT f.id, f.rfc_message_id_norm, f.message_id,
                            m.id, m.rfc_message_id_norm, m.from_addr, m.subject,
                            m.date_ts, m.is_auto_reply, m.eml_rel_path
                     FROM followup_reminders f
                     JOIN message_reply_refs r
                       ON r.account_id = f.account_id
                      AND r.ref_id_norm = f.rfc_message_id_norm
                     JOIN messages m
                       ON m.id = r.message_id
                     WHERE f.status IN ('pending', 'due')
                       AND f.account_id = ?1
                     ORDER BY f.id ASC, m.date_ts ASC, m.id ASC",
                )?;
                stmt.query_map(params![aid], |r| {
                    Ok(ReplyCandidateRow {
                        followup_id: r.get(0)?,
                        target_norm: r.get(1)?,
                        exclude_message_id: r.get(2)?,
                        msg_id: r.get(3)?,
                        msg_rfc_norm: r.get(4)?,
                        from_addr: r.get(5)?,
                        subject: r.get(6)?,
                        date_ts: r.get(7)?,
                        is_auto_state: r.get(8)?,
                        eml_rel_path: r.get(9)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            } else {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT f.id, f.rfc_message_id_norm, f.message_id,
                            m.id, m.rfc_message_id_norm, m.from_addr, m.subject,
                            m.date_ts, m.is_auto_reply, m.eml_rel_path
                     FROM followup_reminders f
                     JOIN message_reply_refs r
                       ON r.account_id = f.account_id
                      AND r.ref_id_norm = f.rfc_message_id_norm
                     JOIN messages m
                       ON m.id = r.message_id
                     WHERE f.status IN ('pending', 'due')
                     ORDER BY f.id ASC, m.date_ts ASC, m.id ASC",
                )?;
                stmt.query_map([], |r| {
                    Ok(ReplyCandidateRow {
                        followup_id: r.get(0)?,
                        target_norm: r.get(1)?,
                        exclude_message_id: r.get(2)?,
                        msg_id: r.get(3)?,
                        msg_rfc_norm: r.get(4)?,
                        from_addr: r.get(5)?,
                        subject: r.get(6)?,
                        date_ts: r.get(7)?,
                        is_auto_state: r.get(8)?,
                        eml_rel_path: r.get(9)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            }
        };

        let mut matched_reply_by_followup: HashMap<String, (String, i64)> = HashMap::new();
        if !candidates.is_empty() {
            let own_emails = self.own_account_emails_lower()?;
            for cand in candidates {
                if matched_reply_by_followup.contains_key(&cand.followup_id) {
                    continue;
                }
                if self.candidate_is_qualifying_reply(
                    &own_emails,
                    &ReplyCandidateRef {
                        target_norm: &cand.target_norm,
                        exclude_message_id: cand.exclude_message_id.as_deref(),
                        msg_id: &cand.msg_id,
                        msg_rfc_norm: &cand.msg_rfc_norm,
                        from_addr: &cand.from_addr,
                        subject: &cand.subject,
                        is_auto_state: cand.is_auto_state,
                        eml_rel_path: &cand.eml_rel_path,
                    },
                ) {
                    matched_reply_by_followup
                        .insert(cand.followup_id, (cand.msg_id, cand.date_ts));
                }
            }
        }

        let mut replied_ids = Vec::new();
        let mut newly_due = Vec::new();

        for mut item in active {
            if let Some((reply_msg_id, reply_ts)) = matched_reply_by_followup.remove(&item.id) {
                let n = self.conn.execute(
                    "UPDATE followup_reminders
                     SET status = 'replied',
                         replied_msg_id = ?1,
                         replied_at = ?2,
                         updated_at = ?3
                     WHERE id = ?4 AND status IN ('pending', 'due')",
                    params![reply_msg_id, reply_ts, now_ts, item.id],
                )?;
                if n > 0 {
                    replied_ids.push(item.id);
                }
                continue;
            }

            if item.status == FollowupStatus::Pending && item.remind_at <= now_ts {
                let n = self.conn.execute(
                    "UPDATE followup_reminders
                     SET status = 'due', updated_at = ?1
                     WHERE id = ?2 AND status = 'pending'",
                    params![now_ts, item.id],
                )?;
                if n > 0 {
                    item.status = FollowupStatus::Due;
                    item.updated_at = now_ts;
                }
            }

            if item.status == FollowupStatus::Due && item.notified_at.is_none() {
                newly_due.push(item);
            }
        }

        Ok(FollowupReconcileReport {
            replied_ids,
            newly_due,
        })
    }

    /// Atomically claim notification emission for a due follow-up reminder so each due reminder
    /// fires an OS/in-app notification at most once.
    pub fn mark_followup_notified(&self, id: &str, now_ts: i64) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "UPDATE followup_reminders
             SET notified_at = ?1, updated_at = ?1
             WHERE id = ?2 AND status = 'due' AND notified_at IS NULL",
            params![now_ts, id],
        )?;
        Ok(n > 0)
    }

    /// Snooze or reschedule an active (`pending`/`due`) follow-up reminder to a future UTC time.
    /// Resets `notified_at` so the user will be notified once when the new deadline arrives.
    pub fn snooze_followup_reminder_at(
        &self,
        id: &str,
        new_remind_at: i64,
        now_ts: i64,
    ) -> Result<Option<FollowupReminder>, StorageError> {
        if new_remind_at <= now_ts {
            return Err(StorageError::InvalidInput(
                "Follow-up reminder time must be in the future".into(),
            ));
        }
        let n = self.conn.execute(
            "UPDATE followup_reminders
             SET remind_at = ?1,
                 status = 'pending',
                 notified_at = NULL,
                 updated_at = ?2
             WHERE id = ?3 AND status IN ('pending', 'due')",
            params![new_remind_at, now_ts, id],
        )?;
        if n == 0 {
            return Ok(None);
        }
        self.get_followup_reminder(id)
    }

    pub fn mark_followup_done(&self, id: &str, now_ts: i64) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "UPDATE followup_reminders
             SET status = 'done', updated_at = ?1
             WHERE id = ?2 AND status IN ('pending', 'due')",
            params![now_ts, id],
        )?;
        Ok(n > 0)
    }

    pub fn cancel_followup_reminder(&self, id: &str, now_ts: i64) -> Result<bool, StorageError> {
        let n = self.conn.execute(
            "UPDATE followup_reminders
             SET status = 'cancelled', updated_at = ?1
             WHERE id = ?2 AND status IN ('pending', 'due')",
            params![now_ts, id],
        )?;
        Ok(n > 0)
    }

    /// Resolve the current local `(account_id, folder_id, message_id)` for a follow-up reminder.
    /// Uses stored `message_id` if present, otherwise uses an indexed lookup over
    /// `messages(account_id, rfc_message_id_norm)` (O(log N), zero full-account scan).
    pub fn resolve_followup_message_location(
        &self,
        reminder: &FollowupReminder,
    ) -> Result<Option<FollowupTargetLocation>, StorageError> {
        if let Some(ref mid) = reminder.message_id
            && let Some(loc) = self
                .conn
                .prepare_cached("SELECT account_id, folder_id, id FROM messages WHERE id = ?1")?
                .query_row(params![mid], |r| {
                    Ok(FollowupTargetLocation {
                        account_id: r.get(0)?,
                        folder_id: r.get(1)?,
                        message_id: r.get(2)?,
                    })
                })
                .optional()?
        {
            return Ok(Some(loc));
        }

        let mut loc = self
            .conn
            .prepare_cached(
                "SELECT m.account_id, m.folder_id, m.id
                 FROM messages m
                 LEFT JOIN folders f ON f.id = m.folder_id
                 WHERE m.account_id = ?1
                   AND m.rfc_message_id_norm = ?2
                   AND m.rfc_message_id_norm != ''
                 ORDER BY CASE WHEN f.role = 'sent' THEN 0 ELSE 1 END, m.date_ts DESC
                 LIMIT 1",
            )?
            .query_row(
                params![reminder.account_id, reminder.rfc_message_id_norm],
                |r| {
                    Ok(FollowupTargetLocation {
                        account_id: r.get(0)?,
                        folder_id: r.get(1)?,
                        message_id: r.get(2)?,
                    })
                },
            )
            .optional()?;

        // Indexed fallback via `idx_messages_acct_msgid` for pre-v21 messages older than
        // 365 days whose `rfc_message_id_norm` was intentionally skipped during fast migration
        // (zero full-table scan). Lazily backfills `rfc_message_id_norm` on match.
        if loc.is_none() {
            let trimmed_raw = reminder.rfc_message_id.trim();
            let bare_raw = trimmed_raw.trim_matches(['<', '>']).trim();
            let bracketed_raw = if bare_raw.is_empty() {
                String::new()
            } else {
                format!("<{bare_raw}>")
            };
            let bracketed_norm = format!("<{}>", reminder.rfc_message_id_norm);
            loc = self
                .conn
                .prepare_cached(
                    "SELECT m.account_id, m.folder_id, m.id
                     FROM messages m
                     LEFT JOIN folders f ON f.id = m.folder_id
                     WHERE m.account_id = ?1
                       AND m.rfc_message_id IS NOT NULL
                       AND m.rfc_message_id IN (?2, ?3, ?4, ?5)
                     ORDER BY CASE WHEN f.role = 'sent' THEN 0 ELSE 1 END, m.date_ts DESC
                     LIMIT 1",
                )?
                .query_row(
                    params![
                        reminder.account_id,
                        bracketed_raw,
                        bare_raw,
                        bracketed_norm,
                        reminder.rfc_message_id_norm,
                    ],
                    |r| {
                        Ok(FollowupTargetLocation {
                            account_id: r.get(0)?,
                            folder_id: r.get(1)?,
                            message_id: r.get(2)?,
                        })
                    },
                )
                .optional()?;
            if let Some(ref found) = loc {
                let _ = self.conn.execute(
                    "UPDATE messages SET rfc_message_id_norm = ?1
                     WHERE id = ?2 AND rfc_message_id_norm = ''",
                    params![reminder.rfc_message_id_norm, found.message_id],
                );
            }
        }

        if let Some(ref found) = loc {
            let _ = self.conn.execute(
                "UPDATE followup_reminders SET message_id = ?1 WHERE id = ?2",
                params![found.message_id, reminder.id],
            );
        }
        Ok(loc)
    }
}

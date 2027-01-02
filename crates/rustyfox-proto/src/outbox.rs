use chrono::Utc;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    model::{Account, AccountKind, FolderRole},
};
use rustyfox_storage::{
    EmlStore, NewOutboxMessage, OutboxMessage, OutboxScheduleKind, OutboxStatus, StorageStore,
    UpsertFollowupInput,
};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use uuid::Uuid;

use crate::{
    imap::{
        AppendOutcome, ImapError, imap_append_message_dedup, imap_append_message_dedup_on_session,
    },
    smtp::{
        OutgoingEmail, SmtpDeliveryOutcome, build_mime_message, send_raw_eml_classified,
    },
};

const APPEND_CLAIM_LEASE_SECS: i64 = 180;

#[derive(Debug, Error)]
pub enum OutboxError {
    #[error("outbox message not found: {0}")]
    NotFound(String),
    #[error("outbox message '{0}' is not in scheduled state")]
    NotScheduled(String),
    #[error("mime/storage preparation failed: {0}")]
    Prepare(String),
    #[error("smtp delivery rejected: {0}")]
    Failed(String),
    #[error("smtp delivery outcome unknown (connection dropped after submission); do not auto-resend: {0}")]
    Unknown(String),
}

#[derive(Debug, Clone)]
pub struct OutboxDeliveryReport {
    pub outbox_id: String,
    pub rfc_message_id: String,
    pub status: OutboxStatus,
    pub sent_message_id: Option<String>,
    pub sent_eml_rel_path: Option<String>,
    pub sent_folder_imap: String,
    pub mode: &'static str,
    pub needs_background_append: bool,
    pub warning: Option<String>,
}

fn encode_addr_list(addrs: &[String]) -> String {
    serde_json::to_string(addrs).unwrap_or_else(|_| addrs.join(", "))
}

pub(crate) fn decode_addr_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[')
        && let Ok(list) = serde_json::from_str::<Vec<String>>(trimmed)
    {
        return list
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    trimmed
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn generate_rfc_message_id(account: &Account, msg_id: &str) -> String {
    let domain = account
        .email
        .split('@')
        .nth(1)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or("rustyfox.local");
    format!("<{msg_id}@{domain}>")
}

#[derive(Debug, Clone, Default)]
pub struct OutboxEnqueueOptions {
    pub schedule_kind: OutboxScheduleKind,
    /// Explicit UTC epoch seconds for `user_scheduled`; when `None`, uses `now + delay_secs`.
    pub not_before_ts: Option<i64>,
    pub followup_delay_secs: Option<i64>,
    pub followup_remind_at: Option<i64>,
}

/// Build the RFC 5322 `.eml`, persist it atomically under `<data_dir>/Outbox/`, and enqueue a
/// `scheduled` row in SQLite with `not_before = now + delay_secs` (undo-send mode).
pub fn enqueue_outgoing_to_outbox(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    outgoing: OutgoingEmail,
    draft_id: Option<String>,
    delay_secs: i64,
    is_zh: bool,
) -> Result<OutboxMessage, OutboxError> {
    enqueue_outgoing_to_outbox_with_options(
        store,
        eml_store,
        account,
        outgoing,
        draft_id,
        delay_secs,
        is_zh,
        &OutboxEnqueueOptions::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn enqueue_outgoing_to_outbox_with_options(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    mut outgoing: OutgoingEmail,
    draft_id: Option<String>,
    delay_secs: i64,
    is_zh: bool,
    opts: &OutboxEnqueueOptions,
) -> Result<OutboxMessage, OutboxError> {
    let now_ts = Utc::now().timestamp();
    let outbox_id = format!("out_{}", Uuid::new_v4().simple());
    let msg_seed = format!("msg_{}", Uuid::new_v4().simple());
    let rfc_id = outgoing
        .message_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| generate_rfc_message_id(account, &msg_seed));
    outgoing.message_id = Some(rfc_id.clone());

    let mime_msg = build_mime_message(&outgoing).map_err(|e| OutboxError::Prepare(e.to_string()))?;
    let raw_eml = mime_msg.formatted();
    let (outbox_rel, sha256) = eml_store
        .write_outbox_eml(&account.id, &outbox_id, &raw_eml)
        .map_err(|e| OutboxError::Prepare(e.to_string()))?;

    let sent_folder_imap = resolve_sent_folder(store, account, is_zh)
        .map(|f| f.imap_name)
        .unwrap_or_else(|_| "Sent".to_string());

    let not_before = opts
        .not_before_ts
        .unwrap_or_else(|| now_ts.saturating_add(delay_secs.max(0)));
    let new_row = NewOutboxMessage {
        id: outbox_id,
        account_id: account.id.clone(),
        rfc_message_id: rfc_id,
        subject: outgoing.subject,
        to_addrs: encode_addr_list(&outgoing.to),
        cc_addrs: encode_addr_list(&outgoing.cc),
        bcc_addrs: encode_addr_list(&outgoing.bcc),
        eml_rel_path: outbox_rel.clone(),
        content_sha256: sha256,
        not_before,
        draft_id,
        sent_folder_imap: Some(sent_folder_imap),
        schedule_kind: opts.schedule_kind,
        followup_delay_secs: opts.followup_delay_secs.filter(|&d| d > 0),
        followup_remind_at: opts.followup_remind_at.filter(|&ts| ts > 0),
    };
    match store.enqueue_outbox_message(&new_row) {
        Ok(row) => Ok(row),
        Err(e) => {
            let _ = eml_store.delete_outbox_eml(&outbox_rel);
            Err(OutboxError::Prepare(e.to_string()))
        }
    }
}

fn resolve_sent_folder(
    store: &StorageStore,
    account: &Account,
    _is_zh: bool,
) -> Result<rustyfox_core::model::Folder, rustyfox_storage::StorageError> {
    store
        .resolve_or_create_role_folder(&account.id, FolderRole::Sent)
        .map(|r| r.folder)
}

/// Idempotently copy a `sent` outbox `.eml` into the local `Mail/<acct>/<Sent>/` tree and SQLite `messages`.
/// Safe to re-run after crashes: checks `outbox.sent_message_id` and `rfc_message_id` before writing.
pub fn persist_sent_copy_local(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    outbox: &OutboxMessage,
    raw_eml: &[u8],
    is_zh: bool,
) -> Result<(String, String, String), String> {
    let sent_folder = resolve_sent_folder(store, account, is_zh).map_err(|e| e.to_string())?;
    let existing_id = if let Some(ref mid) = outbox.sent_message_id {
        if store
            .get_message_detail(mid)
            .ok()
            .flatten()
            .is_some()
        {
            Some(mid.clone())
        } else {
            None
        }
    } else {
        None
    }
    .or_else(|| {
        store
            .find_message_id_by_rfc_id(&account.id, &sent_folder.id, &outbox.rfc_message_id)
            .ok()
            .flatten()
    });

    if let Some(mid) = existing_id {
        let rel = store
            .get_message_detail(&mid)
            .ok()
            .flatten()
            .map(|d| d.header.eml_rel_path)
            .unwrap_or_default();
        let _ = store.set_outbox_sent_local_info(
            &outbox.id,
            Some(&mid),
            Some(&sent_folder.imap_name),
            None,
        );
        if let Some(ref did) = outbox.draft_id {
            let _ = store.delete_draft(did);
        }
        return Ok((mid, rel, sent_folder.imap_name));
    }

    let now_ts = Utc::now().timestamp();
    let msg_id = outbox
        .sent_message_id
        .clone()
        .unwrap_or_else(|| format!("msg_{}", Uuid::new_v4().simple()));
    let sent_folder_seg = if !sent_folder.display_name.trim().is_empty() {
        sent_folder.display_name.as_str()
    } else {
        sent_folder.imap_name.as_str()
    };
    let (rel_path, sha256) = eml_store
        .write_eml(&account.id, sent_folder_seg, now_ts, &msg_id, raw_eml)
        .map_err(|e| e.to_string())?;

    let mut detail = parse_eml_bytes(
        raw_eml,
        ParseEmlParams {
            id: msg_id.clone(),
            account_id: &account.id,
            folder_id: &sent_folder.id,
            imap_uid: None,
            eml_rel_path: rel_path.clone(),
            content_sha256: sha256,
            is_read: true,
            is_starred: false,
        },
    );
    if detail.header.date_ts == 0 {
        detail.header.date_ts = now_ts;
    }
    let is_auto = rustyfox_core::eml::is_auto_reply_or_bounce_headers(raw_eml);
    store
        .insert_message_with_auto_reply(&detail, is_auto)
        .map_err(|e| e.to_string())?;
    let _ = store.set_outbox_sent_local_info(
        &outbox.id,
        Some(&msg_id),
        Some(&sent_folder.imap_name),
        None,
    );

    let mut all_rcpts = decode_addr_list(&outbox.to_addrs);
    all_rcpts.extend(decode_addr_list(&outbox.cc_addrs));
    all_rcpts.extend(decode_addr_list(&outbox.bcc_addrs));
    let _ = store.record_contact_usage(&all_rcpts);
    if let Some(ref did) = outbox.draft_id {
        let _ = store.delete_draft(did);
    }

    Ok((msg_id, rel_path, sent_folder.imap_name))
}

fn should_imap_append_sent(account: &Account, password: &str, demo_mode: bool) -> bool {
    !demo_mode
        && account.kind == AccountKind::Imap
        && account.auto_append_sent
        && !crate::smtp::has_loopback_smtp_override()
        && !password.trim().is_empty()
}

/// Phase-1 output returned by [`prepare_outbox_send`] (pure `Send` data, no `StorageStore`).
#[derive(Debug, Clone)]
pub struct PreparedOutboxSend {
    pub outbox: OutboxMessage,
    pub raw_eml: Vec<u8>,
    pub all_recipients: Vec<String>,
}

/// Phase 1 (sync DB + disk): atomically claim `scheduled -> sending` and read staged `.eml`.
pub fn prepare_outbox_send(
    store: &StorageStore,
    eml_store: &EmlStore,
    outbox_id: &str,
) -> Result<PreparedOutboxSend, OutboxError> {
    prepare_outbox_send_inner(store, eml_store, outbox_id, None)
}

/// Phase 1 for the periodic scheduler: atomically claim a due `user_scheduled` row only if
/// `not_before <= now_ts` and within the 10-minute grace window.
pub fn prepare_due_user_scheduled_outbox_send(
    store: &StorageStore,
    eml_store: &EmlStore,
    outbox_id: &str,
    now_ts: i64,
) -> Result<PreparedOutboxSend, OutboxError> {
    prepare_outbox_send_inner(store, eml_store, outbox_id, Some(now_ts))
}

fn prepare_outbox_send_inner(
    store: &StorageStore,
    eml_store: &EmlStore,
    outbox_id: &str,
    due_user_scheduled_now: Option<i64>,
) -> Result<PreparedOutboxSend, OutboxError> {
    let outbox = store
        .get_outbox_message(outbox_id)
        .map_err(|e| OutboxError::Prepare(e.to_string()))?
        .ok_or_else(|| OutboxError::NotFound(outbox_id.to_string()))?;

    // On DB error (e.g. SQLITE_BUSY), NEVER mark the row `failed`: another worker may have
    // concurrently claimed it into `sending`.
    let claimed = match due_user_scheduled_now {
        Some(now_ts) => store
            .claim_due_user_scheduled_for_sending(outbox_id, now_ts)
            .map_err(|e| OutboxError::Prepare(e.to_string()))?,
        None => store
            .claim_outbox_for_sending(outbox_id)
            .map_err(|e| OutboxError::Prepare(e.to_string()))?,
    };
    if !claimed {
        return Err(OutboxError::NotScheduled(outbox_id.to_string()));
    }

    let raw_eml = match eml_store.read_outbox_eml(&outbox.eml_rel_path) {
        Ok(b) => b,
        Err(e) => {
            let msg = format!("Failed to read staged outbox .eml: {e}");
            let _ = store.mark_outbox_failed(outbox_id, &msg);
            return Err(OutboxError::Failed(msg));
        }
    };

    let mut all_recipients = decode_addr_list(&outbox.to_addrs);
    all_recipients.extend(decode_addr_list(&outbox.cc_addrs));
    all_recipients.extend(decode_addr_list(&outbox.bcc_addrs));

    Ok(PreparedOutboxSend {
        outbox,
        raw_eml,
        all_recipients,
    })
}

/// Phase 2 (pure async network, `Send`-safe): transmit staged `.eml` over SMTP.
pub async fn submit_prepared_outbox_smtp(
    account: &Account,
    password: &str,
    prepared: &PreparedOutboxSend,
    demo_mode: bool,
) -> (&'static str, SmtpDeliveryOutcome) {
    if demo_mode {
        ("demo-local", SmtpDeliveryOutcome::Accepted)
    } else if account.kind == AccountKind::LocalArchive {
        (
            "local-rejected",
            SmtpDeliveryOutcome::Rejected(
                "Cannot send email from a LocalArchive (offline) account".to_string(),
            ),
        )
    } else {
        let outcome = send_raw_eml_classified(
            account,
            password,
            &account.email,
            &prepared.all_recipients,
            &prepared.raw_eml,
        )
        .await;
        ("smtp-live", outcome)
    }
}

/// Phase 3 (sync DB + disk): persist SMTP outcome and (when accepted) save local Sent copy.
/// Once SMTP accepted, NEVER returns `Err` regardless of local `.eml`/SQLite errors.
#[allow(clippy::too_many_arguments)]
pub fn finalize_outbox_smtp_outcome(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    prepared: &PreparedOutboxSend,
    mode: &'static str,
    outcome: SmtpDeliveryOutcome,
    has_password: bool,
    demo_mode: bool,
    is_zh: bool,
) -> Result<OutboxDeliveryReport, OutboxError> {
    finalize_outbox_smtp_outcome_at(
        store,
        eml_store,
        account,
        prepared,
        mode,
        outcome,
        has_password,
        demo_mode,
        is_zh,
        Utc::now().timestamp(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_outbox_smtp_outcome_at(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    prepared: &PreparedOutboxSend,
    mode: &'static str,
    outcome: SmtpDeliveryOutcome,
    has_password: bool,
    demo_mode: bool,
    is_zh: bool,
    actual_sent_at: i64,
) -> Result<OutboxDeliveryReport, OutboxError> {
    let outbox_id = &prepared.outbox.id;
    match outcome {
        SmtpDeliveryOutcome::Rejected(err) => {
            let _ = store.mark_outbox_failed(outbox_id, &err);
            return Err(OutboxError::Failed(err));
        }
        SmtpDeliveryOutcome::Indeterminate(err) => {
            let _ = store.mark_outbox_unknown(outbox_id, &err);
            return Err(OutboxError::Unknown(err));
        }
        SmtpDeliveryOutcome::Accepted => {}
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut mark_sent_err: Option<String> = None;
    for attempt in 0..3 {
        match store.mark_outbox_sent(outbox_id, prepared.outbox.sent_folder_imap.as_deref()) {
            Ok(true) => {
                mark_sent_err = None;
                break;
            }
            Ok(false) => {
                mark_sent_err = Some("outbox row was no longer in 'sending' state".to_string());
                break;
            }
            Err(e) => {
                mark_sent_err = Some(e.to_string());
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
    if let Some(err) = mark_sent_err {
        eprintln!("[outbox] SMTP accepted {outbox_id}, mark_outbox_sent failed after retries: {err}");
        warnings.push(if is_zh {
            format!("邮件已发送，但更新发件箱状态失败（请勿重复发送）：{err}")
        } else {
            format!("Email sent, but updating outbox status failed (do not resend): {err}")
        });
    }

    // If the account was deleted while SMTP submission was in flight, never recreate its
    // local folder tree or enqueue background IMAP APPEND; simply clean up the staged file.
    if !matches!(store.get_account(&account.id), Ok(Some(_))) {
        let _ = eml_store.delete_outbox_eml(&prepared.outbox.eml_rel_path);
        return Ok(OutboxDeliveryReport {
            outbox_id: prepared.outbox.id.clone(),
            rfc_message_id: prepared.outbox.rfc_message_id.clone(),
            status: OutboxStatus::Sent,
            sent_message_id: None,
            sent_eml_rel_path: None,
            sent_folder_imap: prepared
                .outbox
                .sent_folder_imap
                .clone()
                .unwrap_or_else(|| "Sent".to_string()),
            mode,
            needs_background_append: false,
            warning: None,
        });
    }

    let (sent_msg_id, sent_eml_rel, sent_folder_imap) = match persist_sent_copy_local(
        store,
        eml_store,
        account,
        &prepared.outbox,
        &prepared.raw_eml,
        is_zh,
    ) {
        Ok((mid, rel, imap_name)) => (Some(mid), Some(rel), imap_name),
        Err(local_err) => {
            eprintln!("[outbox] SMTP accepted {outbox_id}, local Sent save deferred: {local_err}");
            let _ = store.set_outbox_sent_local_info(outbox_id, None, None, Some(&local_err));
            warnings.push(if is_zh {
                format!("邮件已发送，但本地已发送副本保存失败（将在下次同步时补全）：{local_err}")
            } else {
                format!("Email sent, but saving local Sent copy failed (will complete automatically): {local_err}")
            });
            (
                prepared.outbox.sent_message_id.clone(),
                None,
                prepared
                    .outbox
                    .sent_folder_imap
                    .clone()
                    .unwrap_or_else(|| "Sent".to_string()),
            )
        }
    };

    // Create optional follow-up reminder ONLY after SMTP acceptance (never on failure/cancel/unknown).
    // Relative delays start counting from the actual send timestamp (crucial for scheduled sends).
    let computed_remind_at = prepared
        .outbox
        .followup_delay_secs
        .filter(|&d| d > 0)
        .map(|delay| actual_sent_at.saturating_add(delay))
        .or_else(|| {
            prepared
                .outbox
                .followup_remind_at
                .filter(|&ts| ts > 0)
                .map(|abs_ts| abs_ts.max(actual_sent_at.saturating_add(60)))
        });
    if let Some(remind_at) = computed_remind_at {
        let to_summary = decode_addr_list(&prepared.outbox.to_addrs).join(", ");
        if let Err(err) = store.upsert_followup_reminder_at(
            &UpsertFollowupInput {
                account_id: account.id.clone(),
                rfc_message_id: prepared.outbox.rfc_message_id.clone(),
                message_id: sent_msg_id.clone(),
                subject: prepared.outbox.subject.clone(),
                to_addrs: to_summary,
                sent_at: actual_sent_at,
                remind_at,
            },
            actual_sent_at,
        ) {
            eprintln!(
                "[outbox] SMTP accepted {outbox_id}, creating follow-up reminder failed: {err}"
            );
            warnings.push(if is_zh {
                format!("邮件已发送，但设置无回复提醒失败（可在已发送邮件中重新设置）：{err}")
            } else {
                format!("Email sent, but setting the follow-up reminder failed (you can set it on the sent message): {err}")
            });
        }
    }

    let needs_append = should_imap_append_sent(
        account,
        if has_password { "present" } else { "" },
        demo_mode,
    );
    if !needs_append {
        if sent_msg_id.is_some() {
            let _ = store.mark_outbox_sent_copy_saved(outbox_id, sent_msg_id.as_deref());
            let _ = eml_store.delete_outbox_eml(&prepared.outbox.eml_rel_path);
        }
        return Ok(OutboxDeliveryReport {
            outbox_id: prepared.outbox.id.clone(),
            rfc_message_id: prepared.outbox.rfc_message_id.clone(),
            status: if sent_msg_id.is_some() {
                OutboxStatus::SentCopySaved
            } else {
                OutboxStatus::Sent
            },
            sent_message_id: sent_msg_id,
            sent_eml_rel_path: sent_eml_rel,
            sent_folder_imap,
            mode,
            needs_background_append: false,
            warning: (!warnings.is_empty()).then(|| warnings.join("；")),
        });
    }

    Ok(OutboxDeliveryReport {
        outbox_id: prepared.outbox.id.clone(),
        rfc_message_id: prepared.outbox.rfc_message_id.clone(),
        status: OutboxStatus::Sent,
        sent_message_id: sent_msg_id,
        sent_eml_rel_path: sent_eml_rel,
        sent_folder_imap,
        mode,
        needs_background_append: true,
        warning: (!warnings.is_empty()).then(|| warnings.join("；")),
    })
}

/// Phase-4A output returned by [`prepare_outbox_append`] (pure `Send` data).
#[derive(Debug, Clone)]
pub struct PreparedOutboxAppend {
    pub outbox_id: String,
    pub worker_id: String,
    pub rfc_message_id: String,
    pub target_folder: String,
    pub outbox_eml_rel_path: String,
    pub local_message_id: Option<String>,
    pub raw_eml: Vec<u8>,
}

/// Phase 4A (sync DB + disk): claim append lease and load raw `.eml`.
/// Returns `Ok(None)` if already saved, claimed by another worker, or `auto_append_sent == false`.
pub fn prepare_outbox_append(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    outbox_id: &str,
    is_zh: bool,
) -> Result<Option<PreparedOutboxAppend>, ImapError> {
    let Some(outbox) = store
        .get_outbox_message(outbox_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
    else {
        return Ok(None);
    };
    if !matches!(store.get_account(&account.id), Ok(Some(_))) {
        let _ = eml_store.delete_outbox_eml(&outbox.eml_rel_path);
        return Ok(None);
    }
    if outbox.status != OutboxStatus::Sent {
        return Ok(None);
    }

    let worker_id = format!("w_{}", Uuid::new_v4().simple());
    let now_ts = Utc::now().timestamp();
    let claimed = store
        .claim_outbox_for_append(outbox_id, &worker_id, now_ts, APPEND_CLAIM_LEASE_SECS)
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    if !claimed {
        return Ok(None);
    }

    let raw_eml = match eml_store.read_outbox_eml(&outbox.eml_rel_path) {
        Ok(b) => b,
        Err(_) => {
            if let Some(ref mid) = outbox.sent_message_id
                && let Ok(Some(detail)) = store.get_message_detail(mid)
                && let Ok(b) = eml_store.read_eml(&detail.header.eml_rel_path)
            {
                b
            } else {
                let _ = store.release_outbox_append_claim(outbox_id, &worker_id, "missing outbox eml");
                return Err(ImapError::Protocol("missing staged outbox .eml".into()));
            }
        }
    };

    let local_message_id = match persist_sent_copy_local(store, eml_store, account, &outbox, &raw_eml, is_zh) {
        Ok((mid, _, _)) => Some(mid),
        Err(_) => outbox.sent_message_id.clone(),
    };

    if !account.auto_append_sent {
        let _ = store.mark_outbox_sent_copy_saved(outbox_id, local_message_id.as_deref());
        let _ = eml_store.delete_outbox_eml(&outbox.eml_rel_path);
        return Ok(None);
    }

    let target_folder = outbox
        .sent_folder_imap
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Sent")
        .to_string();

    Ok(Some(PreparedOutboxAppend {
        outbox_id: outbox.id,
        worker_id,
        rfc_message_id: outbox.rfc_message_id,
        target_folder,
        outbox_eml_rel_path: outbox.eml_rel_path,
        local_message_id,
        raw_eml,
    }))
}

/// Phase 4C (sync DB + disk): commit `sent_copy_saved` or release lease on error.
pub fn finalize_outbox_append(
    store: &StorageStore,
    eml_store: &EmlStore,
    prepared: &PreparedOutboxAppend,
    append_res: Result<AppendOutcome, ImapError>,
) -> Result<OutboxStatus, ImapError> {
    match append_res {
        Ok(AppendOutcome::Appended | AppendOutcome::AlreadyPresent) => {
            let _ = store.mark_outbox_sent_copy_saved(
                &prepared.outbox_id,
                prepared.local_message_id.as_deref(),
            );
            let _ = eml_store.delete_outbox_eml(&prepared.outbox_eml_rel_path);
            Ok(OutboxStatus::SentCopySaved)
        }
        Err(e) => {
            let _ = store.release_outbox_append_claim(
                &prepared.outbox_id,
                &prepared.worker_id,
                &e.to_string(),
            );
            Err(e)
        }
    }
}

/// Unified SMTP delivery pipeline for CLI and single-threaded callers (delegates to the exact
/// same split-phase state machine used by Desktop and MCP).
#[allow(clippy::too_many_arguments)]
pub async fn deliver_outbox_entry(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    outbox_id: &str,
    demo_mode: bool,
    is_zh: bool,
    append_now: bool,
) -> Result<OutboxDeliveryReport, OutboxError> {
    let prepared = prepare_outbox_send(store, eml_store, outbox_id)?;
    let (mode, outcome) = submit_prepared_outbox_smtp(account, password, &prepared, demo_mode).await;
    let mut report = finalize_outbox_smtp_outcome(
        store,
        eml_store,
        account,
        &prepared,
        mode,
        outcome,
        !password.trim().is_empty(),
        demo_mode,
        is_zh,
    )?;

    if report.needs_background_append && append_now {
        match append_outbox_sent_copy_now(store, eml_store, account, password, outbox_id, is_zh).await {
            Ok(final_status) => {
                report.status = final_status;
                report.needs_background_append = false;
            }
            Err(append_err) => {
                eprintln!("[outbox] Sent APPEND deferred for {outbox_id}: {append_err}");
                let extra = if is_zh {
                    format!("邮件已发送，但同步到服务器“已发送”失败（将在下次同步重试）：{append_err}")
                } else {
                    format!("Email sent, but uploading to server Sent folder failed (will retry on sync): {append_err}")
                };
                report.warning = Some(match report.warning {
                    Some(prev) => format!("{prev}；{extra}"),
                    None => extra,
                });
                report.needs_background_append = false;
            }
        }
    }

    Ok(report)
}

/// Claim a `sent` outbox item, check server Sent folder by `Message-ID`, APPEND if missing,
/// and transition `sent -> sent_copy_saved`.
pub async fn append_outbox_sent_copy_now(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    outbox_id: &str,
    is_zh: bool,
) -> Result<OutboxStatus, ImapError> {
    let Some(prep) = prepare_outbox_append(store, eml_store, account, outbox_id, is_zh)? else {
        return Ok(store
            .get_outbox_message(outbox_id)
            .ok()
            .flatten()
            .map(|o| o.status)
            .unwrap_or(OutboxStatus::SentCopySaved));
    };
    let append_res = imap_append_message_dedup(
        account,
        password,
        &prep.target_folder,
        &prep.rfc_message_id,
        &prep.raw_eml,
        true,
    )
    .await;
    finalize_outbox_append(store, eml_store, &prep, append_res)
}

/// Complete any pending `sent` outbox copies on an already-open IMAP sync session.
pub async fn flush_pending_outbox_sent_copies_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    session: &mut async_imap::Session<T>,
    account: &Account,
) -> Result<usize, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut never = crate::sync::SyncCancelReceiver::never();
    flush_pending_outbox_sent_copies_on_session_cancellable(
        store, eml_store, session, account, &mut never,
    )
    .await
}

pub async fn flush_pending_outbox_sent_copies_on_session_cancellable<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    session: &mut async_imap::Session<T>,
    account: &Account,
    cancel: &mut crate::sync::SyncCancelReceiver,
) -> Result<usize, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let pending = store
        .list_outbox_messages(Some(&account.id), Some(&[OutboxStatus::Sent]))
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    if pending.is_empty() {
        return Ok(0);
    }

    let mut completed = 0usize;
    for outbox in pending {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let worker_id = format!("sync_{}", Uuid::new_v4().simple());
        let now_ts = Utc::now().timestamp();
        let claimed = store
            .claim_outbox_for_append(&outbox.id, &worker_id, now_ts, APPEND_CLAIM_LEASE_SECS)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        if !claimed {
            continue;
        }

        let raw_eml = match eml_store.read_outbox_eml(&outbox.eml_rel_path) {
            Ok(b) => b,
            Err(_) => {
                if let Some(ref mid) = outbox.sent_message_id
                    && let Ok(Some(detail)) = store.get_message_detail(mid)
                    && let Ok(b) = eml_store.read_eml(&detail.header.eml_rel_path)
                {
                    b
                } else {
                    let _ = store.release_outbox_append_claim(
                        &outbox.id,
                        &worker_id,
                        "missing staged outbox eml",
                    );
                    continue;
                }
            }
        };

        if cancel.is_cancelled() {
            let _ = store.release_outbox_append_claim(&outbox.id, &worker_id, "cancelled");
            return Err(ImapError::Cancelled);
        }

        let local_mid = match persist_sent_copy_local(store, eml_store, account, &outbox, &raw_eml, false) {
            Ok((mid, _, _)) => Some(mid),
            Err(_) => outbox.sent_message_id.clone(),
        };

        if !account.auto_append_sent {
            if local_mid.is_some() {
                let _ = store.mark_outbox_sent_copy_saved(&outbox.id, local_mid.as_deref());
                let _ = eml_store.delete_outbox_eml(&outbox.eml_rel_path);
                completed += 1;
            } else {
                let _ = store.release_outbox_append_claim(
                    &outbox.id,
                    &worker_id,
                    "local Sent copy persistence failed; retrying on next sync",
                );
            }
            continue;
        }

        let target_folder = outbox
            .sent_folder_imap
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Sent");
        match cancel
            .run(imap_append_message_dedup_on_session(
                session,
                target_folder,
                &outbox.rfc_message_id,
                &raw_eml,
                true,
            ))
            .await
        {
            Ok(AppendOutcome::Appended | AppendOutcome::AlreadyPresent) => {
                let _ = store.mark_outbox_sent_copy_saved(&outbox.id, local_mid.as_deref());
                let _ = eml_store.delete_outbox_eml(&outbox.eml_rel_path);
                completed += 1;
            }
            Err(ImapError::Cancelled) => {
                let _ = store.release_outbox_append_claim(&outbox.id, &worker_id, "cancelled");
                return Err(ImapError::Cancelled);
            }
            Err(e) => {
                let _ = store.release_outbox_append_claim(&outbox.id, &worker_id, &e.to_string());
                if e.is_transient_network() {
                    return Err(e);
                }
            }
        }
    }
    Ok(completed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::model::TlsMode;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
    };

    fn test_account(auto_append_sent: bool) -> Account {
        Account {
            id: "acc_outbox".into(),
            kind: AccountKind::Imap,
            email: "alice@example.com".into(),
            display_name: "Alice".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: 143,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 2525,
            smtp_tls: TlsMode::ImplicitTls,
            username: "alice@example.com".into(),
            send_imap_id: false,
            auto_append_sent,
        }
    }

    #[tokio::test]
    async fn outbox_state_machine_crash_recovery_and_cancel() {
        let dir = std::env::temp_dir().join(format!("rf_outbox_sm_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = test_account(false);
        store.upsert_account(&acct).unwrap();

        // 1. Schedule with undo delay (not_before in future), then cancel cleanly.
        let outgoing = OutgoingEmail {
            from: "Alice <alice@example.com>".into(),
            to: vec!["bob@example.com".into()],
            subject: "Scheduled undo test".into(),
            text_body: "Cancel me".into(),
            ..OutgoingEmail::default()
        };
        let row = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing.clone(), None, 10, true)
            .expect("enqueued");
        assert_eq!(row.status, OutboxStatus::Scheduled);
        assert!(row.not_before > Utc::now().timestamp());
        assert!(eml_store.read_outbox_eml(&row.eml_rel_path).is_ok());

        // Not due yet at now_ts
        assert!(store.list_due_scheduled_outbox(Utc::now().timestamp()).unwrap().is_empty());
        // Cancel before send succeeds
        assert!(store.cancel_scheduled_outbox(&row.id).unwrap());
        assert_eq!(store.get_outbox_message(&row.id).unwrap().unwrap().status, OutboxStatus::Cancelled);
        // Cancelled item cannot be claimed for sending
        assert!(!store.claim_outbox_for_sending(&row.id).unwrap());

        // 2. Crash mid-sending -> startup recovery marks `unknown`, never auto-resends!
        let row2 = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing.clone(), None, 0, true)
            .expect("enqueued 2");
        assert!(store.claim_outbox_for_sending(&row2.id).unwrap());
        assert_eq!(store.get_outbox_message(&row2.id).unwrap().unwrap().status, OutboxStatus::Sending);

        let recovered = store.recover_interrupted_sending_outbox().unwrap();
        assert_eq!(recovered, 1);
        let after_rec = store.get_outbox_message(&row2.id).unwrap().unwrap();
        assert_eq!(after_rec.status, OutboxStatus::Unknown);
        assert!(!store.claim_outbox_for_sending(&row2.id).unwrap());
        assert!(store.list_due_scheduled_outbox(Utc::now().timestamp() + 60).unwrap().is_empty());

        // 3. Rebuild index must NOT import staged Outbox .eml files as mailbox messages.
        let stats = rustyfox_storage::rebuild_index(&store, &eml_store, 100).unwrap();
        assert_eq!(stats.imported, 0);

        // 4. Demo/local delivery moves scheduled -> sent -> sent_copy_saved and removes outbox .eml.
        let row3 = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing, None, 0, true)
            .expect("enqueued 3");
        let report = deliver_outbox_entry(&store, &eml_store, &acct, "", &row3.id, true, true, true)
            .await
            .expect("demo delivery succeeds");
        assert_eq!(report.status, OutboxStatus::SentCopySaved);
        assert!(report.sent_message_id.is_some());
        assert!(eml_store.read_outbox_eml(&row3.eml_rel_path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn imap_append_dedup_prevents_duplicate_sent_copies_across_crash_retries() {
        let dir = std::env::temp_dir().join(format!("rf_outbox_dedup_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = test_account(true);
        store.upsert_account(&acct).unwrap();

        let outgoing = OutgoingEmail {
            from: "Alice <alice@example.com>".into(),
            to: vec!["bob@example.com".into()],
            subject: "Dedup Sent Copy".into(),
            text_body: "Only one copy in Sent".into(),
            ..OutgoingEmail::default()
        };
        let row = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing, None, 0, false).unwrap();
        // Simulate SMTP already accepted (`sending -> sent`), crashed before IMAP APPEND completed.
        assert!(store.claim_outbox_for_sending(&row.id).unwrap());
        assert!(store.mark_outbox_sent(&row.id, Some("Sent")).unwrap());

        let append_count = Arc::new(AtomicUsize::new(0));
        let append_count_srv = Arc::clone(&append_count);
        let stored_msg_ids = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let stored_msg_ids_srv = Arc::clone(&stored_msg_ids);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let ac = Arc::clone(&append_count_srv);
                let mids = Arc::clone(&stored_msg_ids_srv);
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Ready\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        let trimmed = line.trim();
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "LOGIN" => {
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr
                                    .write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes())
                                    .await;
                            }
                            "EXAMINE" | "SELECT" => {
                                let _ = wr
                                    .write_all(format!("* 1 EXISTS\r\n{tag} OK [READ-ONLY] EXAMINE\r\n").as_bytes())
                                    .await;
                            }
                            "UID" if rest.to_ascii_uppercase().starts_with("SEARCH") => {
                                let found = mids
                                    .lock()
                                    .unwrap()
                                    .iter()
                                    .any(|m| rest.contains(m.as_str()));
                                if found {
                                    let _ = wr
                                        .write_all(format!("* SEARCH 42\r\n{tag} OK SEARCH\r\n").as_bytes())
                                        .await;
                                } else {
                                    let _ = wr
                                        .write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes())
                                        .await;
                                }
                            }
                            "APPEND" => {
                                if let Some(brace_start) = trimmed.rfind('{')
                                    && let Some(brace_end) = trimmed.rfind('}')
                                    && let Ok(lit_len) = trimmed[brace_start + 1..brace_end].parse::<usize>()
                                {
                                    let _ = wr.write_all(b"+ Ready for literal\r\n").await;
                                    let mut lit = vec![0u8; lit_len];
                                    let _ = reader.read_exact(&mut lit).await;
                                    let mut crlf = String::new();
                                    let _ = reader.read_line(&mut crlf).await;
                                    let text = String::from_utf8_lossy(&lit);
                                    for l in text.lines() {
                                        if let Some(val) = l.strip_prefix("Message-ID:").or_else(|| l.strip_prefix("Message-Id:")) {
                                            mids.lock().unwrap().push(val.trim().to_string());
                                        }
                                    }
                                    ac.fetch_add(1, Ordering::SeqCst);
                                }
                                let _ = wr.write_all(format!("{tag} OK APPEND\r\n").as_bytes()).await;
                            }
                            "LOGOUT" => {
                                let _ = wr.write_all(format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes()).await;
                                break;
                            }
                            _ => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                        }
                    }
                });
            }
        });

        // Flush #1: message not yet on server -> APPENDs once and marks sent_copy_saved.
        {
            let mut client = async_imap::Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = client.read_response().await.unwrap();
            let (mut sess, _) =
                crate::imap::login_and_prepare_session(client, "u", "p", false)
                    .await
                    .unwrap();
            let n = flush_pending_outbox_sent_copies_on_session(&store, &eml_store, &mut sess, &acct)
                .await
                .unwrap();
            assert_eq!(n, 1);
            let _ = sess.logout().await;
        }
        assert_eq!(append_count.load(Ordering::SeqCst), 1);
        assert_eq!(
            store.get_outbox_message(&row.id).unwrap().unwrap().status,
            OutboxStatus::SentCopySaved
        );

        // Simulate crash AFTER APPEND succeeded on server, BEFORE `sent_copy_saved` was committed:
        // create a second outbox row with the SAME rfc_message_id in `sent` state and flush again.
        let dup_out = OutgoingEmail {
            from: "Alice <alice@example.com>".into(),
            to: vec!["bob@example.com".into()],
            subject: "Dedup Sent Copy".into(),
            text_body: "Only one copy in Sent".into(),
            message_id: Some(row.rfc_message_id.clone()),
            ..OutgoingEmail::default()
        };
        let row_retry = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, dup_out, None, 0, false).unwrap();
        assert!(store.claim_outbox_for_sending(&row_retry.id).unwrap());
        assert!(store.mark_outbox_sent(&row_retry.id, Some("Sent")).unwrap());
        {
            let mut client = async_imap::Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = client.read_response().await.unwrap();
            let (mut sess, _) =
                crate::imap::login_and_prepare_session(client, "u", "p", false)
                    .await
                    .unwrap();
            let n = flush_pending_outbox_sent_copies_on_session(&store, &eml_store, &mut sess, &acct)
                .await
                .unwrap();
            assert_eq!(n, 1);
            let _ = sess.logout().await;
        }
        // Server SEARCH detected existing Message-ID -> still ONLY 1 APPEND!
        assert_eq!(append_count.load(Ordering::SeqCst), 1);
        assert_eq!(
            store.get_outbox_message(&row_retry.id).unwrap().unwrap().status,
            OutboxStatus::SentCopySaved
        );

        // Gmail (`auto_append_sent = false`): marks sent_copy_saved with ZERO APPENDs!
        let gmail_acct = test_account(false);
        let gmail_out = OutgoingEmail {
            from: "Alice <alice@example.com>".into(),
            to: vec!["bob@example.com".into()],
            subject: "Gmail auto_append_sent=false".into(),
            text_body: "Gmail saves sent automatically".into(),
            ..OutgoingEmail::default()
        };
        let gmail_row = enqueue_outgoing_to_outbox(&store, &eml_store, &gmail_acct, gmail_out, None, 0, false).unwrap();
        assert!(store.claim_outbox_for_sending(&gmail_row.id).unwrap());
        assert!(store.mark_outbox_sent(&gmail_row.id, Some("Sent")).unwrap());
        {
            let mut client = async_imap::Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = client.read_response().await.unwrap();
            let (mut sess, _) =
                crate::imap::login_and_prepare_session(client, "u", "p", false)
                    .await
                    .unwrap();
            let n = flush_pending_outbox_sent_copies_on_session(&store, &eml_store, &mut sess, &gmail_acct)
                .await
                .unwrap();
            assert_eq!(n, 1);
            let _ = sess.logout().await;
        }
        assert_eq!(append_count.load(Ordering::SeqCst), 1);
        assert_eq!(
            store.get_outbox_message(&gmail_row.id).unwrap().unwrap().status,
            OutboxStatus::SentCopySaved
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn smtp_accepted_never_reports_send_failure_when_local_sent_save_fails() {
        let dir = std::env::temp_dir().join(format!("rf_outbox_local_err_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = test_account(false);
        store.upsert_account(&acct).unwrap();

        let outgoing = OutgoingEmail {
            from: "Alice <alice@example.com>".into(),
            to: vec!["bob@example.com".into()],
            subject: "Accepted despite local disk error".into(),
            text_body: "Do not report failed!".into(),
            ..OutgoingEmail::default()
        };
        let row = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing, None, 0, false).unwrap();
        let prep = prepare_outbox_send(&store, &eml_store, &row.id).unwrap();

        // Sabotage `Mail/<acct>` by placing a regular file where the folder directory would be created.
        let blocking_file = dir.join("Mail").join(&acct.id);
        std::fs::write(&blocking_file, b"blocker").unwrap();

        // Finalize with SmtpDeliveryOutcome::Accepted -> MUST return Ok (never Err!) with warning,
        // and leave outbox in `sent` state so later recovery completes saving the copy.
        let report = finalize_outbox_smtp_outcome(
            &store,
            &eml_store,
            &acct,
            &prep,
            "smtp-live",
            SmtpDeliveryOutcome::Accepted,
            false,
            false,
            false,
        )
        .expect("SMTP accepted must NEVER return send failure on local persistence error");
        assert_eq!(report.status, OutboxStatus::Sent);
        assert!(report.warning.is_some());
        assert_eq!(
            store.get_outbox_message(&row.id).unwrap().unwrap().status,
            OutboxStatus::Sent
        );

        // Remove blocker -> re-running local persistence finishes cleanly without re-sending!
        std::fs::remove_file(&blocking_file).unwrap();
        let saved = persist_sent_copy_local(&store, &eml_store, &acct, &prep.outbox, &prep.raw_eml, false)
            .expect("local copy succeeds once disk issue clears");
        assert!(!saved.0.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn smtp_drop_after_data_marks_outbox_unknown_and_never_auto_retries() {
        let dir = std::env::temp_dir().join(format!("rf_outbox_indet_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = test_account(false);
        store.upsert_account(&acct).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"220 mock.local ESMTP\r\n").await;
            let mut line = String::new();
            let mut in_data = false;
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                if in_data {
                    if line == ".\r\n" || line == ".\n" {
                        // Drop TCP right after receiving end-of-DATA without sending 250 OK!
                        drop(wr);
                        break;
                    }
                    continue;
                }
                let upper = line.trim().to_ascii_uppercase();
                if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                    let _ = wr.write_all(b"250-mock.local\r\n250 OK\r\n").await;
                } else if upper.starts_with("MAIL FROM") || upper.starts_with("RCPT TO") {
                    let _ = wr.write_all(b"250 OK\r\n").await;
                } else if upper == "DATA" {
                    in_data = true;
                    let _ = wr.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n").await;
                } else {
                    let _ = wr.write_all(b"250 OK\r\n").await;
                }
            }
        });

        let outgoing = OutgoingEmail {
            from: "Alice <alice@example.com>".into(),
            to: vec!["bob@example.com".into()],
            subject: "Drop right after DATA".into(),
            text_body: "Might already be delivered".into(),
            ..OutgoingEmail::default()
        };
        let row = enqueue_outgoing_to_outbox(&store, &eml_store, &acct, outgoing, None, 0, false).unwrap();
        let prep = prepare_outbox_send(&store, &eml_store, &row.id).unwrap();

        let outcome = crate::smtp::send_raw_eml_to_plaintext_sink_classified(
            "127.0.0.1",
            addr.port(),
            &acct.email,
            &prep.all_recipients,
            &prep.raw_eml,
        )
        .await;
        assert!(
            matches!(outcome, SmtpDeliveryOutcome::Indeterminate(_)),
            "expected Indeterminate on TCP drop after DATA, got: {outcome:?}"
        );

        let err = finalize_outbox_smtp_outcome(
            &store,
            &eml_store,
            &acct,
            &prep,
            "smtp-live",
            outcome,
            false,
            false,
            false,
        )
        .expect_err("Indeterminate must return OutboxError::Unknown");
        assert!(matches!(err, OutboxError::Unknown(_)));
        let stored = store.get_outbox_message(&row.id).unwrap().unwrap();
        assert_eq!(stored.status, OutboxStatus::Unknown);
        // Must NEVER be auto-picked by due scheduler!
        assert!(store.list_due_scheduled_outbox(Utc::now().timestamp() + 3600).unwrap().is_empty());

        srv.abort();

        // Also verify explicit 550 rejection IS classified as Rejected -> Failed (retryable manually).
        let listener550 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr550 = listener550.local_addr().unwrap();
        let srv550 = tokio::spawn(async move {
            let Ok((socket, _)) = listener550.accept().await else {
                return;
            };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"220 mock.local ESMTP\r\n").await;
            let mut line = String::new();
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                let upper = line.trim().to_ascii_uppercase();
                if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                    let _ = wr.write_all(b"250-mock.local\r\n250 OK\r\n").await;
                } else if upper.starts_with("MAIL FROM") {
                    let _ = wr.write_all(b"250 OK\r\n").await;
                } else if upper.starts_with("RCPT TO") {
                    let _ = wr.write_all(b"550 5.1.1 User unknown\r\n").await;
                } else if upper.starts_with("QUIT") {
                    let _ = wr.write_all(b"221 Bye\r\n").await;
                    break;
                } else {
                    let _ = wr.write_all(b"250 OK\r\n").await;
                }
            }
        });
        let row_rej = enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "Alice <alice@example.com>".into(),
                to: vec!["nobody@example.com".into()],
                subject: "Explicit 550".into(),
                text_body: "Rejected".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            false,
        )
        .unwrap();
        let prep_rej = prepare_outbox_send(&store, &eml_store, &row_rej.id).unwrap();
        let outcome_rej = crate::smtp::send_raw_eml_to_plaintext_sink_classified(
            "127.0.0.1",
            addr550.port(),
            &acct.email,
            &prep_rej.all_recipients,
            &prep_rej.raw_eml,
        )
        .await;
        assert!(
            matches!(outcome_rej, SmtpDeliveryOutcome::Rejected(_)),
            "expected Rejected on 550, got: {outcome_rej:?}"
        );
        let err_rej = finalize_outbox_smtp_outcome(
            &store,
            &eml_store,
            &acct,
            &prep_rej,
            "smtp-live",
            outcome_rej,
            false,
            false,
            false,
        )
        .expect_err("550 must return OutboxError::Failed");
        assert!(matches!(err_rej, OutboxError::Failed(_)));
        assert_eq!(
            store.get_outbox_message(&row_rej.id).unwrap().unwrap().status,
            OutboxStatus::Failed
        );
        srv550.abort();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn p0_outbox_preclaim_isolation_cancel_all_and_local_archive_rejection() {
        let dir = std::env::temp_dir().join(format!("rf_p0_outbox_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let mut local_acct = test_account(false);
        local_acct.id = "acc_local".into();
        local_acct.kind = AccountKind::LocalArchive;
        store.upsert_account(&local_acct).unwrap();

        let row1 = enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &local_acct,
            OutgoingEmail {
                from: "Archive <archive@local>".into(),
                to: vec!["bob@example.com".into()],
                subject: "LocalArchive reject".into(),
                text_body: "Nope".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            false,
        )
        .unwrap();
        let row2 = enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &local_acct,
            OutgoingEmail {
                from: "Archive <archive@local>".into(),
                to: vec!["bob@example.com".into()],
                subject: "Scheduled for cancel".into(),
                text_body: "Cancel me".into(),
                ..OutgoingEmail::default()
            },
            None,
            60,
            false,
        )
        .unwrap();

        // Claim row1 into `sending`, verify `mark_scheduled_outbox_failed` CANNOT clobber `sending`
        let prep1 = prepare_outbox_send(&store, &eml_store, &row1.id).unwrap();
        assert!(!store.mark_scheduled_outbox_failed(&row1.id, "busy").unwrap());
        assert_eq!(
            store.get_outbox_message(&row1.id).unwrap().unwrap().status,
            OutboxStatus::Sending
        );

        // `cancel_all_scheduled_outbox` cancels row2 (scheduled) without touching row1 (sending)
        let cancelled = store.cancel_all_scheduled_outbox().unwrap();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(
            store.get_outbox_message(&row2.id).unwrap().unwrap().status,
            OutboxStatus::Cancelled
        );
        assert_eq!(
            store.get_outbox_message(&row1.id).unwrap().unwrap().status,
            OutboxStatus::Sending
        );

        // `submit_prepared_outbox_smtp` rejects LocalArchive when demo_mode == false
        let (_mode, outcome) = submit_prepared_outbox_smtp(&local_acct, "", &prep1, false).await;
        assert!(matches!(outcome, SmtpDeliveryOutcome::Rejected(_)));
        let err = finalize_outbox_smtp_outcome(
            &store,
            &eml_store,
            &local_acct,
            &prep1,
            "local-rejected",
            outcome,
            false,
            false,
            false,
        )
        .expect_err("LocalArchive non-demo send must fail");
        assert!(matches!(err, OutboxError::Failed(_)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outbox_finalize_does_not_resurrect_deleted_account_dir_after_smtp_accept() {
        let dir = std::env::temp_dir().join(format!("rf_outbox_del_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct = test_account(true);
        store.upsert_account(&acct).unwrap();

        let row = enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "Alice <alice@example.com>".into(),
                to: vec!["bob@example.com".into()],
                subject: "Mid-delete send".into(),
                text_body: "Body".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            false,
        )
        .unwrap();
        let prep = prepare_outbox_send(&store, &eml_store, &row.id).unwrap();

        // Account gets deleted while SMTP was in flight
        assert!(store.delete_account(&acct.id, true).unwrap());
        assert!(!dir.join("Mail").join(&acct.id).exists());

        let report = finalize_outbox_smtp_outcome(
            &store,
            &eml_store,
            &acct,
            &prep,
            "smtp-live",
            SmtpDeliveryOutcome::Accepted,
            true,
            false,
            false,
        )
        .expect("SMTP accepted must still return Ok");
        assert!(!report.needs_background_append);
        assert!(report.sent_message_id.is_none());
        assert!(!dir.join("Mail").join(&acct.id).exists(), "deleted account Mail dir must not be recreated");
        assert!(store.list_folders(&acct.id).unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scheduled_followup_starts_from_actual_send_time_and_skips_failed_or_cancelled() {
        let dir = std::env::temp_dir().join(format!("rf_outbox_flw_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = test_account(false);
        store.upsert_account(&acct).unwrap();

        let planned_ts = 1_900_000_000i64;
        let actual_sent_ts = 1_900_000_120i64;
        let three_days = 3 * 86400i64;

        // 1) Accepted scheduled send -> reminder starts from actual_sent_ts
        let row_ok = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "Alice <alice@example.com>".into(),
                to: vec!["李华 <lihua@example.com>".into()],
                subject: "定时发信后自动跟进测试".into(),
                text_body: "请查收".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            true,
            &OutboxEnqueueOptions {
                schedule_kind: OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(planned_ts),
                followup_delay_secs: Some(three_days),
                followup_remind_at: None,
            },
        )
        .unwrap();
        let prep_ok =
            prepare_due_user_scheduled_outbox_send(&store, &eml_store, &row_ok.id, actual_sent_ts)
                .unwrap();
        finalize_outbox_smtp_outcome_at(
            &store,
            &eml_store,
            &acct,
            &prep_ok,
            "demo-local",
            SmtpDeliveryOutcome::Accepted,
            false,
            true,
            true,
            actual_sent_ts,
        )
        .unwrap();
        let flw = store
            .get_followup_by_rfc_id(&acct.id, &row_ok.rfc_message_id)
            .unwrap()
            .expect("accepted scheduled email must create follow-up reminder");
        assert_eq!(flw.sent_at, actual_sent_ts);
        assert_eq!(flw.remind_at, actual_sent_ts + three_days);

        // 2) Failed (Rejected) & Indeterminate (Unknown) & Cancelled sends MUST NOT create reminders
        for (idx, outcome_opt) in [
            (1, Some(SmtpDeliveryOutcome::Rejected("550 nope".into()))),
            (2, Some(SmtpDeliveryOutcome::Indeterminate("eof".into()))),
            (3, None),
        ] {
            let row = enqueue_outgoing_to_outbox_with_options(
                &store,
                &eml_store,
                &acct,
                OutgoingEmail {
                    from: "Alice <alice@example.com>".into(),
                    to: vec!["bob@example.com".into()],
                    subject: format!("No Followup Case {idx}"),
                    text_body: "body".into(),
                    ..OutgoingEmail::default()
                },
                None,
                0,
                false,
                &OutboxEnqueueOptions {
                    schedule_kind: OutboxScheduleKind::UserScheduled,
                    not_before_ts: Some(planned_ts),
                    followup_delay_secs: Some(three_days),
                    followup_remind_at: None,
                },
            )
            .unwrap();
            match outcome_opt {
                Some(outcome) => {
                    let prep = prepare_due_user_scheduled_outbox_send(
                        &store,
                        &eml_store,
                        &row.id,
                        actual_sent_ts,
                    )
                    .unwrap();
                    assert!(
                        finalize_outbox_smtp_outcome_at(
                            &store,
                            &eml_store,
                            &acct,
                            &prep,
                            "smtp-live",
                            outcome,
                            true,
                            false,
                            false,
                            actual_sent_ts,
                        )
                        .is_err()
                    );
                }
                None => {
                    assert!(store.cancel_scheduled_outbox(&row.id).unwrap());
                }
            }
            assert!(
                store
                    .get_followup_by_rfc_id(&acct.id, &row.rfc_message_id)
                    .unwrap()
                    .is_none(),
                "failed/unknown/cancelled send must never produce a follow-up reminder"
            );
        }

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finalize_outbox_surfaces_warning_when_followup_creation_fails_after_smtp_accept() {
        let dir = std::env::temp_dir().join(format!(
            "rf_proto_flw_warn_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = test_account(false);
        store.upsert_account(&acct).unwrap();

        let planned_ts = 1_900_000_000i64;
        let row = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "Alice <alice@example.com>".into(),
                to: vec!["bob@example.com".into()],
                subject: "Warning Check".into(),
                text_body: "body".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            true,
            &OutboxEnqueueOptions {
                schedule_kind: OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(planned_ts),
                followup_delay_secs: Some(3 * 86_400),
                followup_remind_at: None,
            },
        )
        .unwrap();

        let mut prep = prepare_due_user_scheduled_outbox_send(
            &store,
            &eml_store,
            &row.id,
            planned_ts + 5,
        )
        .unwrap();
        // Force upsert_followup_reminder_at to fail with empty Message-ID while SMTP succeeded.
        prep.outbox.rfc_message_id.clear();

        let report = finalize_outbox_smtp_outcome_at(
            &store,
            &eml_store,
            &acct,
            &prep,
            "smtp-live",
            SmtpDeliveryOutcome::Accepted,
            true,
            true,
            true,
            planned_ts + 5,
        )
        .expect("SMTP-accepted send must succeed even if follow-up creation fails");

        let warning = report
            .warning
            .expect("follow-up creation failure must surface via warning channel");
        assert!(
            warning.contains("无回复提醒"),
            "warning should clearly explain follow-up creation failed: {warning}"
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

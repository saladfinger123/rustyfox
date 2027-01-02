use std::collections::HashMap;

use base64::Engine;
use chrono::Utc;
use rustyfox_core::{
    eml::{ParseEmlParams, extract_attachment_bytes, parse_eml_bytes},
    mime::sanitize_windows_filename,
    model::{Account, AccountKind, Draft, DraftAttachmentMeta, FolderRole},
};
use rustyfox_proto::{
    idle::is_auth_error_msg,
    imap::{ImapError, flush_pending_imap_ops_cancellable_report, imap_append_message_dedup},
    outbox::{
        OutboxEnqueueOptions, OutboxError, enqueue_outgoing_to_outbox_with_options,
        finalize_outbox_append, finalize_outbox_smtp_outcome_at,
        prepare_due_user_scheduled_outbox_send, prepare_outbox_append, prepare_outbox_send,
        submit_prepared_outbox_smtp,
    },
    smtp::{OutgoingAttachment, OutgoingEmail},
    sync::{
        SyncMode, SyncProgressEvent, SyncSummary, sync_account_imap_with_cancel,
        sync_account_imap_with_progress_and_cancel, sync_folder_older_messages_cancellable,
        sync_folders_imap_with_progress_and_cancel,
    },
};
use rustyfox_storage::{
    EmlStore, FollowupReminder, FollowupStatus, FollowupTargetLocation, ImportOptions,
    ImportStats, OutboxMessage, OutboxScheduleKind, OutboxStatus, PendingImapOp,
    UpsertFollowupInput, WindowsCredentialStore, export_mbox_folder,
    import_eml_dir_with_progress, import_mbox_path_with_progress, rebuild_index,
};
use tauri::{Emitter, Manager, State};
use uuid::Uuid;

use crate::state::{
    AppState, DraftAttachmentView, DraftInput, FollowupDueEvent, FollowupReminderView,
    OutboxSendEvent, ScheduledSendOutput, SendEmailInput, SendEmailOutput,
};

pub(crate) async fn save_draft_inner(state: &AppState, input: DraftInput) -> Result<Draft, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let is_zh = state.is_zh();
    let mut prefetched_src_atts: HashMap<(String, usize), Vec<u8>> = HashMap::new();
    if let Some(ref att_inputs) = input.attachments {
        for att in att_inputs {
            if att.draft_attachment_id.is_none()
                && att.base64.is_none()
                && let (Some(src_mid), Some(part_idx)) =
                    (att.source_message_id.as_deref(), att.source_part_index)
            {
                let key = (src_mid.to_string(), part_idx);
                if let std::collections::hash_map::Entry::Vacant(e) = prefetched_src_atts.entry(key) {
                    let (_, _, bytes) =
                        crate::commands::attachments::resolve_attachment_bytes(state, src_mid, part_idx)
                            .await?;
                    e.insert(bytes);
                }
            }
        }
    }
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let draft = Draft {
            id: input
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("drf_{}", Uuid::new_v4().simple())),
            account_id: input.account_id,
            to_addrs: input.to_addrs,
            cc_addrs: input.cc_addrs.unwrap_or_default(),
            bcc_addrs: input.bcc_addrs.unwrap_or_default(),
            subject: input.subject,
            html_body: input.html_body.unwrap_or_default(),
            text_body: input.text_body,
            in_reply_to: input.in_reply_to,
            updated_at: Utc::now().timestamp(),
            followup_delay_secs: input.followup_delay_secs.filter(|&d| d > 0),
            followup_remind_at: input.followup_remind_at.filter(|&ts| ts > 0),
        };
        store.save_draft(&draft).map_err(|e| e.to_string())?;

        if let Some(att_inputs) = input.attachments {
            let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
            let existing_atts: HashMap<String, DraftAttachmentMeta> = store
                .list_draft_attachments(&draft.id)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|a| (a.id.clone(), a))
                .collect();
            let mut next_metas: Vec<DraftAttachmentMeta> = Vec::new();

            for att in att_inputs {
                if let Some(ref existing_id) = att.draft_attachment_id
                    && let Some(prev) = existing_atts.get(existing_id)
                {
                    next_metas.push(prev.clone());
                    continue;
                }
                let safe_name = sanitize_windows_filename(&att.filename);
                let ct = att
                    .content_type
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "application/octet-stream".to_string());
                let bytes = if let Some(ref b64) = att.base64 {
                    base64::engine::general_purpose::STANDARD
                        .decode(b64.trim())
                        .map_err(|e| {
                            if is_zh {
                                format!("草稿附件 {} 解码失败: {e}", att.filename)
                            } else {
                                format!("Failed to decode draft attachment {}: {e}", att.filename)
                            }
                        })?
                } else if let (Some(src_mid), Some(part_idx)) =
                    (att.source_message_id.as_deref(), att.source_part_index)
                {
                    if let Some(bytes) = prefetched_src_atts.get(&(src_mid.to_string(), part_idx)) {
                        bytes.clone()
                    } else {
                        let src_detail = store
                            .get_message_detail(src_mid)
                            .map_err(|e| e.to_string())?
                            .ok_or_else(|| {
                                if is_zh {
                                    format!("找不到源邮件 {src_mid}")
                                } else {
                                    format!("Source message not found: {src_mid}")
                                }
                            })?;
                        let raw_src = eml_store
                            .read_eml(&src_detail.header.eml_rel_path)
                            .map_err(|e| e.to_string())?;
                        let (_, bytes) = extract_attachment_bytes(&raw_src, part_idx).ok_or_else(|| {
                            if is_zh {
                                format!("源邮件缺少附件索引 {part_idx}")
                            } else {
                                format!("Source message missing attachment part #{part_idx}")
                            }
                        })?;
                        bytes
                    }
                } else {
                    continue;
                };
                let att_id = att
                    .id
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("da_{}", Uuid::new_v4().simple()));
                let rel = eml_store
                    .write_draft_attachment(&draft.id, &att_id, &safe_name, &bytes)
                    .map_err(|e| {
                        format!(
                            "{}: {e}",
                            if is_zh { "暂存草稿附件失败" } else { "Failed to stage draft attachment" }
                        )
                    })?;
                next_metas.push(DraftAttachmentMeta {
                    id: att_id,
                    draft_id: draft.id.clone(),
                    filename: safe_name,
                    content_type: ct,
                    size_bytes: bytes.len() as u64,
                    staging_rel_path: rel,
                    content_id: att.content_id.filter(|s| !s.trim().is_empty()),
                    is_inline: att.is_inline.unwrap_or(false),
                });
            }
            store
                .replace_draft_attachments(&draft.id, &next_metas)
                .map_err(|e| e.to_string())?;
        }

        Ok(draft)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn save_draft(state: State<'_, AppState>, input: DraftInput) -> Result<Draft, String> {
    save_draft_inner(&state, input).await
}

#[tauri::command]
pub(crate) async fn list_draft_attachments(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<Vec<DraftAttachmentView>, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let metas = store
            .list_draft_attachments(&draft_id)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(metas.len());
        for m in metas {
            let data_uri = if m.is_inline
                && m.size_bytes <= 5 * 1024 * 1024
                && m.content_type.to_ascii_lowercase().starts_with("image/")
            {
                eml_store.read_draft_attachment(&m.staging_rel_path).ok().map(|bytes| {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                    format!("data:{};base64,{b64}", m.content_type)
                })
            } else {
                None
            };
            out.push(DraftAttachmentView {
                id: m.id,
                draft_id: m.draft_id,
                filename: m.filename,
                content_type: m.content_type,
                size_bytes: m.size_bytes,
                content_id: m.content_id,
                is_inline: m.is_inline,
                data_uri,
            });
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_drafts(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<Draft>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_drafts(account_id.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn get_draft(state: State<'_, AppState>, draft_id: String) -> Result<Option<Draft>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.get_draft(&draft_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_draft(state: State<'_, AppState>, draft_id: String) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_draft(&draft_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn prepare_and_enqueue_desktop_outbox(
    state: &AppState,
    input: SendEmailInput,
    delay_secs: i64,
    schedule_kind: OutboxScheduleKind,
    not_before_ts: Option<i64>,
) -> Result<(Account, OutboxMessage), String> {
    state.wait_for_startup_recovery().await;
    if input.to.is_empty() {
        return Err(state.tr("请填写至少一个收件人", "Please enter at least one recipient").into());
    }

    let is_zh = state.is_zh();
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let account_id = input.account_id.clone();

    let mut prefetched_src_atts: HashMap<(String, usize), Vec<u8>> = HashMap::new();
    if let Some(ref att_inputs) = input.attachments {
        for att in att_inputs {
            if att.base64.is_none()
                && att.draft_attachment_id.is_none()
                && let (Some(src_mid), Some(part_idx)) =
                    (att.source_message_id.as_deref(), att.source_part_index)
            {
                let key = (src_mid.to_string(), part_idx);
                if let std::collections::hash_map::Entry::Vacant(e) = prefetched_src_atts.entry(key) {
                    let (_, _, bytes) =
                        crate::commands::attachments::resolve_attachment_bytes(state, src_mid, part_idx)
                            .await?;
                    e.insert(bytes);
                }
            }
        }
    }

    tokio::task::spawn_blocking(move || -> Result<(Account, OutboxMessage), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let account = store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                format!(
                    "{}: {account_id}",
                    if is_zh { "找不到账户" } else { "Account not found" }
                )
            })?;
        if !demo_mode && account.kind == AccountKind::LocalArchive {
            return Err(
                if is_zh {
                    "本地归档账户不能用于发送邮件，请选择 IMAP/SMTP 账户"
                } else {
                    "LocalArchive accounts cannot send email; select an IMAP/SMTP account"
                }
                .into(),
            );
        }

        let mut resolved_atts = Vec::new();
        for att in input.attachments.unwrap_or_default() {
            let safe_name = sanitize_windows_filename(&att.filename);
            let ct = att
                .content_type
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let bytes = if let Some(ref b64) = att.base64 {
                base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .map_err(|e| {
                        if is_zh {
                            format!("附件 {} 解码失败: {e}", att.filename)
                        } else {
                            format!("Failed to decode attachment {}: {e}", att.filename)
                        }
                    })?
            } else if let Some(ref draft_att_id) = att.draft_attachment_id {
                let meta = store
                    .get_draft_attachment(draft_att_id)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| {
                        if is_zh {
                            format!("找不到暂存草稿附件 {draft_att_id}")
                        } else {
                            format!("Staged draft attachment not found: {draft_att_id}")
                        }
                    })?;
                eml_store
                    .read_draft_attachment(&meta.staging_rel_path)
                    .map_err(|e| {
                        if is_zh {
                            format!("读取草稿附件 {} 失败: {e}", att.filename)
                        } else {
                            format!("Failed to read draft attachment {}: {e}", att.filename)
                        }
                    })?
            } else if let (Some(src_mid), Some(part_idx)) =
                (att.source_message_id.as_deref(), att.source_part_index)
            {
                if let Some(bytes) = prefetched_src_atts.get(&(src_mid.to_string(), part_idx)) {
                    bytes.clone()
                } else {
                    let src_detail = store
                        .get_message_detail(src_mid)
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| {
                            if is_zh {
                                format!("找不到转发源邮件 {src_mid}")
                            } else {
                                format!("Forward source message not found: {src_mid}")
                            }
                        })?;
                    let raw_src = eml_store
                        .read_eml(&src_detail.header.eml_rel_path)
                        .map_err(|e| e.to_string())?;
                    let (_, bytes) = extract_attachment_bytes(&raw_src, part_idx).ok_or_else(|| {
                        if is_zh {
                            format!("源邮件缺少附件索引 {part_idx}")
                        } else {
                            format!("Source message missing attachment part #{part_idx}")
                        }
                    })?;
                    bytes
                }
            } else {
                return Err(if is_zh {
                    format!("附件 {} 缺少内容", att.filename)
                } else {
                    format!("Attachment {} has no content", att.filename)
                });
            };
            resolved_atts.push(OutgoingAttachment {
                filename: safe_name,
                content_type: ct,
                bytes,
                content_id: att.content_id.filter(|s| !s.trim().is_empty()),
                is_inline: att.is_inline.unwrap_or(false),
            });
        }

        let from_header =
            rustyfox_proto::smtp::format_from_header(&account.display_name, &account.email);
        let outgoing = OutgoingEmail {
            from: from_header,
            to: input.to,
            cc: input.cc.unwrap_or_default(),
            bcc: input.bcc.unwrap_or_default(),
            subject: input.subject,
            text_body: input.text_body,
            html_body: input.html_body,
            in_reply_to: input.in_reply_to,
            references: input.references.unwrap_or_default(),
            attachments: resolved_atts,
            message_id: None,
        };
        let enqueue_opts = OutboxEnqueueOptions {
            schedule_kind,
            not_before_ts,
            followup_delay_secs: input.followup_delay_secs,
            followup_remind_at: input.followup_remind_at,
        };
        let outbox = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &account,
            outgoing,
            input.draft_id,
            delay_secs,
            is_zh,
            &enqueue_opts,
        )
        .map_err(|e| e.to_string())?;
        Ok((account, outbox))
    })
    .await
    .map_err(|e| e.to_string())?
}

enum DesktopOutboxError {
    NotScheduled,
    Unknown(String),
    Failed(String),
}

impl DesktopOutboxError {
    fn into_ipc_string(self, is_zh: bool) -> String {
        match self {
            Self::NotScheduled => {
                if is_zh {
                    "发件箱记录不在待发送状态".to_string()
                } else {
                    "Outbox item is not in scheduled state".to_string()
                }
            }
            Self::Unknown(detail) => {
                if is_zh {
                    format!("[OUTBOX_UNKNOWN] 投递结果不明（提交后连接中断，不会自动重发，请先核对已发送）：{detail}")
                } else {
                    format!("[OUTBOX_UNKNOWN] Delivery outcome unknown (connection dropped after submission; will not auto-resend): {detail}")
                }
            }
            Self::Failed(msg) => msg,
        }
    }
}

async fn deliver_outbox_id_desktop(
    app: Option<&tauri::AppHandle>,
    state: &AppState,
    outbox_id: &str,
) -> Result<SendEmailOutput, DesktopOutboxError> {
    deliver_outbox_id_desktop_inner(app, state, outbox_id, None).await
}

async fn deliver_outbox_id_desktop_inner(
    app: Option<&tauri::AppHandle>,
    state: &AppState,
    outbox_id: &str,
    due_user_scheduled_now: Option<i64>,
) -> Result<SendEmailOutput, DesktopOutboxError> {
    state.wait_for_startup_recovery().await;
    let is_zh = state.is_zh();
    let demo_mode = state.demo_mode;
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let oid = outbox_id.to_string();

    // Phase 1: verify store + account exist BEFORE claiming `scheduled -> sending` so a
    // missing account or storage init error transitions `scheduled -> failed` cleanly
    // instead of leaving an orphaned `scheduled` or `sending` row.
    let (account, prepared) = tokio::task::spawn_blocking(move || -> Result<(Account, _), OutboxError> {
        let store = pool.get().map_err(|e| {
            let msg = if is_zh {
                format!("本地数据库暂时忙碌，邮件仍在发件箱队列中等待发送（请勿重复发送）：{e}")
            } else {
                format!("Local database temporarily busy; message remains queued in Outbox (do not resend): {e}")
            };
            OutboxError::Prepare(msg)
        })?;
        let eml_store = match EmlStore::new(&data_dir) {
            Ok(es) => es,
            Err(e) => {
                let msg = e.to_string();
                let _ = store.mark_scheduled_outbox_failed(&oid, &msg);
                return Err(OutboxError::Prepare(msg));
            }
        };
        let row = store
            .get_outbox_message(&oid)
            .map_err(|e| OutboxError::Prepare(e.to_string()))?
            .ok_or_else(|| OutboxError::NotFound(oid.clone()))?;
        if row.status != OutboxStatus::Scheduled {
            return Err(OutboxError::NotScheduled(oid.clone()));
        }
        let acct = match store
            .get_account(&row.account_id)
            .map_err(|e| OutboxError::Prepare(e.to_string()))?
        {
            Some(a) => a,
            None => {
                let msg = format!("account not found: {}", row.account_id);
                let _ = store.mark_scheduled_outbox_failed(&oid, &msg);
                return Err(OutboxError::Prepare(msg));
            }
        };
        let prep = match due_user_scheduled_now {
            Some(now_ts) => prepare_due_user_scheduled_outbox_send(&store, &eml_store, &oid, now_ts)?,
            None => prepare_outbox_send(&store, &eml_store, &oid)?,
        };
        Ok((acct, prep))
    })
    .await
    .map_err(|e| DesktopOutboxError::Failed(e.to_string()))?
    .map_err(|e| match e {
        OutboxError::NotScheduled(_) => DesktopOutboxError::NotScheduled,
        OutboxError::Unknown(d) => DesktopOutboxError::Unknown(d),
        other => DesktopOutboxError::Failed(other.to_string()),
    })?;

    let password = if demo_mode || account.kind == AccountKind::LocalArchive {
        String::new()
    } else {
        match WindowsCredentialStore.get(&format!("account:{}", account.id)) {
            Ok(pw) if !pw.trim().is_empty() => pw,
            Ok(_) | Err(_) => {
                let err_msg = state
                    .tr(
                        "未找到账户授权码（Windows 凭据管理器）",
                        "Account password not found in Windows Credential Manager",
                    )
                    .to_string();
                let pool_f = state.db_pool.clone();
                let oid_f = prepared.outbox.id.clone();
                let msg_f = err_msg.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool_f.get() {
                        let _ = store.mark_outbox_failed(&oid_f, &msg_f);
                    }
                })
                .await;
                return Err(DesktopOutboxError::Failed(err_msg));
            }
        }
    };

    // Phase 2: pure async SMTP submission (zero SQLite held across `.await`).
    let (mode, outcome) = submit_prepared_outbox_smtp(&account, &password, &prepared, demo_mode).await;
    let smtp_accepted = matches!(outcome, rustyfox_proto::smtp::SmtpDeliveryOutcome::Accepted);
    let fallback_rfc_mid = prepared.outbox.rfc_message_id.clone();

    // Phase 3: persist SMTP outcome + local Sent copy.
    // Once SMTP accepted, NEVER return Err regardless of local pool/disk errors.
    let pool_c = state.db_pool.clone();
    let data_dir_c = state.data_dir.clone();
    let acct_c = account.clone();
    let has_pw = !password.trim().is_empty();
    let phase3_res = tokio::task::spawn_blocking(move || -> Result<_, OutboxError> {
        let mut last_pool_err = None;
        let mut store_opt = None;
        for attempt in 0..3 {
            match pool_c.get() {
                Ok(s) => {
                    store_opt = Some(s);
                    break;
                }
                Err(e) => {
                    last_pool_err = Some(e.to_string());
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            }
        }
        let store = store_opt.ok_or_else(|| {
            OutboxError::Prepare(last_pool_err.unwrap_or_else(|| "db pool unavailable".to_string()))
        })?;
        let eml_store = EmlStore::new(&data_dir_c).map_err(|e| OutboxError::Prepare(e.to_string()))?;
        let sent_at_ts = due_user_scheduled_now.unwrap_or_else(|| Utc::now().timestamp());
        finalize_outbox_smtp_outcome_at(
            &store,
            &eml_store,
            &acct_c,
            &prepared,
            mode,
            outcome,
            has_pw,
            demo_mode,
            is_zh,
            sent_at_ts,
        )
    })
    .await;

    let report = match phase3_res {
        Ok(Ok(r)) => r,
        Ok(Err(e)) if !smtp_accepted => {
            return Err(match e {
                OutboxError::Unknown(detail) => DesktopOutboxError::Unknown(detail),
                OutboxError::NotScheduled(_) => DesktopOutboxError::NotScheduled,
                other => DesktopOutboxError::Failed(other.to_string()),
            });
        }
        Ok(Err(local_err)) => {
            eprintln!("[outbox] SMTP accepted {outbox_id}, local finalize deferred: {local_err}");
            let warn = if is_zh {
                format!("邮件已发送，但本地保存已发送副本失败（请勿重复发送）：{local_err}")
            } else {
                format!("Email sent, but saving local Sent copy failed (do not resend): {local_err}")
            };
            return Ok(SendEmailOutput {
                message_id: fallback_rfc_mid,
                eml_rel_path: String::new(),
                mode,
                warning: Some(warn),
            });
        }
        Err(join_err) if !smtp_accepted => {
            return Err(DesktopOutboxError::Failed(join_err.to_string()));
        }
        Err(join_err) => {
            eprintln!("[outbox] SMTP accepted {outbox_id}, local finalize task failed: {join_err}");
            let warn = if is_zh {
                format!("邮件已发送，但本地保存任务异常（请勿重复发送）：{join_err}")
            } else {
                format!("Email sent, but local persistence task failed (do not resend): {join_err}")
            };
            return Ok(SendEmailOutput {
                message_id: fallback_rfc_mid,
                eml_rel_path: String::new(),
                mode,
                warning: Some(warn),
            });
        }
    };

    // Phase 4: background claim + Message-ID deduplicated IMAP APPEND under account_sync_lock.
    if report.needs_background_append {
        let global_lock = state.global_storage_lock.clone();
        let sync_lock = state.account_sync_lock(&account.id);
        let mut cancel_rx = state.subscribe_sync_cancel(&account.id);
        let bg_pool = state.db_pool.clone();
        let bg_dir = state.data_dir.clone();
        let bg_account = account.clone();
        let bg_pw = password;
        let bg_oid = report.outbox_id.clone();
        let app_bg = app.cloned();
        tokio::spawn(async move {
            if cancel_rx.is_cancelled() {
                return;
            }
            let _global_guard = global_lock.read().await;
            let _sync_guard = sync_lock.lock_owned().await;
            if cancel_rx.is_cancelled() {
                return;
            }
            let pool1 = bg_pool.clone();
            let dir1 = bg_dir.clone();
            let acct1 = bg_account.clone();
            let oid1 = bg_oid.clone();
            let prep_append = tokio::task::spawn_blocking(move || {
                let store = pool1.get().ok()?;
                let eml_store = EmlStore::new(&dir1).ok()?;
                prepare_outbox_append(&store, &eml_store, &acct1, &oid1, is_zh).ok().flatten()
            })
            .await
            .ok()
            .flatten();
            if let Some(pa) = prep_append {
                let append_res = cancel_rx
                    .run(imap_append_message_dedup(
                        &bg_account,
                        &bg_pw,
                        &pa.target_folder,
                        &pa.rfc_message_id,
                        &pa.raw_eml,
                        true,
                    ))
                    .await;
                if matches!(append_res, Err(ImapError::Cancelled)) {
                    return;
                }
                let ok = append_res.is_ok();
                let _ = tokio::task::spawn_blocking(move || {
                    if let (Ok(store), Ok(eml_store)) = (bg_pool.get(), EmlStore::new(&bg_dir)) {
                        let _ = finalize_outbox_append(&store, &eml_store, &pa, append_res);
                    }
                })
                .await;
                if ok && let Some(ref app_handle) = app_bg {
                    let _ = app_handle.emit("mailbox-updated", ());
                }
            }
        });
    }

    if let Some(app_handle) = app {
        let _ = app_handle.emit("mailbox-updated", ());
        let _ = app_handle.emit("followup-updated", ());
    }
    Ok(SendEmailOutput {
        message_id: report.sent_message_id.unwrap_or(report.outbox_id),
        eml_rel_path: report.sent_eml_rel_path.unwrap_or_default(),
        mode: report.mode,
        warning: report.warning,
    })
}

/// Pure startup outbox recovery at explicit wall-clock timestamp `now_ts`:
/// - `sending -> unknown` (never auto-resend indeterminate SMTP transactions).
/// - `undo` `scheduled`/`restoring_draft` -> `interrupted_scheduled` (`app_restarted`).
/// - `user_scheduled` `scheduled` missed by > 10 minutes -> `interrupted_scheduled` (`missed_schedule`).
/// - `user_scheduled` within 10 minutes or future -> stays `scheduled`.
pub(crate) fn recover_outbox_on_startup_at(
    store: &rustyfox_storage::StorageStore,
    now_ts: i64,
) -> (usize, usize) {
    let sending_recovered = store.recover_interrupted_sending_outbox().unwrap_or(0);
    let scheduled_paused = store
        .recover_interrupted_scheduled_outbox_at(now_ts)
        .unwrap_or(0);
    (sending_recovered, scheduled_paused)
}

/// Run a single periodic check tick at `now_ts` for:
/// 1) Missed user-scheduled sends (>10m overdue -> `interrupted_scheduled`),
/// 2) Due user-scheduled sends (<=10m overdue -> atomic claim & deliver),
/// 3) Follow-up reminder reply reconciliation & single-shot due notifications.
pub(crate) async fn run_scheduler_and_followup_tick(
    app: Option<&tauri::AppHandle>,
    state: &AppState,
    now_ts: i64,
) {
    state.wait_for_startup_recovery().await;
    let pool = state.db_pool.clone();
    let (missed_count, due_ids) = tokio::task::spawn_blocking(move || {
        let Ok(store) = pool.get() else {
            return (0usize, Vec::new());
        };
        let missed = store
            .pause_missed_user_scheduled_outbox_at(now_ts)
            .unwrap_or(0);
        let due = store
            .list_due_user_scheduled_outbox(now_ts)
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>();
        (missed, due)
    })
    .await
    .unwrap_or((0, Vec::new()));

    if missed_count > 0 && let Some(app_handle) = app {
        let _ = app_handle.emit("outbox-recovered", missed_count);
        let _ = app_handle.emit("mailbox-updated", ());
    }

    let is_zh = state.is_zh();
    for oid in due_ids {
        match deliver_outbox_id_desktop_inner(app, state, &oid, Some(now_ts)).await {
            Ok(out) => {
                if let Some(app_handle) = app {
                    let _ = app_handle.emit(
                        "outbox-send-result",
                        OutboxSendEvent {
                            outbox_id: oid,
                            schedule_kind: "user_scheduled".to_string(),
                            status: "sent".to_string(),
                            message_id: Some(out.message_id),
                            eml_rel_path: Some(out.eml_rel_path),
                            mode: out.mode.to_string(),
                            warning: out.warning,
                            error: None,
                        },
                    );
                }
            }
            Err(DesktopOutboxError::NotScheduled) => {
                // Already claimed, rescheduled, moved to draft, or paused by another path.
            }
            Err(err) => {
                let db_status = match &err {
                    DesktopOutboxError::Unknown(_) => "unknown".to_string(),
                    _ => "failed".to_string(),
                };
                if let Some(app_handle) = app {
                    let _ = app_handle.emit(
                        "outbox-send-result",
                        OutboxSendEvent {
                            outbox_id: oid,
                            schedule_kind: "user_scheduled".to_string(),
                            status: db_status,
                            message_id: None,
                            eml_rel_path: None,
                            mode: if state.demo_mode {
                                "demo-local".to_string()
                            } else {
                                "smtp-live".to_string()
                            },
                            warning: None,
                            error: Some(err.into_ipc_string(is_zh)),
                        },
                    );
                }
            }
        }
    }

    // Evaluate follow-up reminders (auto-cancel on human reply, mark due, notify once).
    let pool_f = state.db_pool.clone();
    let eval_res = tokio::task::spawn_blocking(move || {
        let Ok(store) = pool_f.get() else {
            return None;
        };
        let report = store.evaluate_followup_reminders_at(None, now_ts).ok()?;
        let accounts = store.list_accounts().unwrap_or_default();
        let kind_by_id: HashMap<String, AccountKind> =
            accounts.into_iter().map(|a| (a.id, a.kind)).collect();
        let mut claimed_due = Vec::new();
        for item in report.newly_due {
            if store.mark_followup_notified(&item.id, now_ts).unwrap_or(false) {
                let kind = kind_by_id
                    .get(&item.account_id)
                    .copied()
                    .unwrap_or(AccountKind::Imap);
                claimed_due.push((item, kind));
            }
        }
        Some((report.replied_ids.len(), claimed_due))
    })
    .await
    .ok()
    .flatten();

    if let Some((replied_count, claimed_due)) = eval_res {
        if (replied_count > 0 || !claimed_due.is_empty()) && let Some(app_handle) = app {
            let _ = app_handle.emit("followup-updated", ());
        }
        if !claimed_due.is_empty() && let Some(app_handle) = app {
            use tauri_plugin_notification::NotificationExt;
            let desktop_notify_on = state
                .desktop_notifications
                .load(std::sync::atomic::Ordering::Relaxed);
            for (item, kind) in claimed_due {
                let (sync_stale, _) = state.account_sync_staleness_for_followup(
                    kind,
                    &item.account_id,
                    item.remind_at,
                    now_ts,
                );
                let _ = app_handle.emit(
                    "followup-due",
                    FollowupDueEvent {
                        id: item.id.clone(),
                        account_id: item.account_id.clone(),
                        subject: item.subject.clone(),
                        to_addrs: item.to_addrs.clone(),
                        remind_at: item.remind_at,
                        sync_stale,
                    },
                );
                if desktop_notify_on {
                    let subj = if item.subject.trim().is_empty() {
                        if is_zh { "(无主题)" } else { "(No Subject)" }
                    } else {
                        item.subject.trim()
                    };
                    let title = if is_zh {
                        "无回复提醒到期"
                    } else {
                        "Follow-up Reminder Due"
                    };
                    let caveat = if sync_stale {
                        if is_zh {
                            "（可能有未同步的回复）"
                        } else {
                            " (May have unsynced replies)"
                        }
                    } else {
                        ""
                    };
                    let body = if is_zh {
                        format!("尚未收到回复：{subj}{caveat}")
                    } else {
                        format!("No reply received yet: {subj}{caveat}")
                    };
                    let _ = app_handle
                        .notification()
                        .builder()
                        .title(title)
                        .body(&body)
                        .show();
                }
            }
        }
    }
}

/// Single sequential startup task:
/// 1) Runs crash/missed-schedule startup recovery BEFORE releasing `startup_recovery_tx`,
///    preventing any concurrent send or window-focus check from transitioning a row to
///    `sending` while recovery is still scanning for stale `sending` rows.
/// 2) Immediately runs an initial scheduler + follow-up evaluation tick.
/// 3) Loops on a 15-second poll interval plus `scheduler_notify` wakeups (never relies on
///    a single long sleep, so OS sleep/wake and clock/timezone shifts work cleanly).
pub(crate) fn spawn_outbox_recovery_and_scheduler_loop(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        {
            let st = app.state::<AppState>();
            let pool = st.db_pool.clone();
            let now_ts = Utc::now().timestamp();
            let (sending_recovered, scheduled_paused) = tokio::task::spawn_blocking(move || {
                let Ok(store) = pool.get() else {
                    return (0, 0);
                };
                recover_outbox_on_startup_at(&store, now_ts)
            })
            .await
            .unwrap_or((0, 0));

            if sending_recovered > 0 {
                eprintln!(
                    "[outbox] recovered {sending_recovered} interrupted sending row(s) to unknown"
                );
            }
            if scheduled_paused > 0 {
                eprintln!(
                    "[outbox] paused {scheduled_paused} leftover/missed scheduled row(s) for explicit user confirmation"
                );
            }
            if sending_recovered > 0 || scheduled_paused > 0 {
                let _ = app.emit("outbox-recovered", scheduled_paused + sending_recovered);
                let _ = app.emit("mailbox-updated", ());
            }
            // Always release the one-shot startup gate before starting the scheduler tick
            // so pending send/focus requests proceed immediately and never hang.
            st.mark_startup_recovery_complete();
        }

        {
            let st = app.state::<AppState>();
            run_scheduler_and_followup_tick(Some(&app), &st, Utc::now().timestamp()).await;
        }

        let mut interval = tokio::time::interval(std::time::Duration::from_secs(15));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        interval.tick().await;
        loop {
            let notify = {
                let st = app.state::<AppState>();
                st.scheduler_notify.clone()
            };
            tokio::select! {
                _ = interval.tick() => {}
                _ = notify.notified() => {}
            }
            let st = app.state::<AppState>();
            run_scheduler_and_followup_tick(Some(&app), &st, Utc::now().timestamp()).await;
        }
    });
}

#[tauri::command]
pub(crate) async fn send_email_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: SendEmailInput,
) -> Result<SendEmailOutput, String> {
    let (_acct, outbox) = prepare_and_enqueue_desktop_outbox(
        &state,
        input,
        0,
        OutboxScheduleKind::Undo,
        None,
    )
    .await?;
    let is_zh = state.is_zh();
    deliver_outbox_id_desktop(Some(&app), &state, &outbox.id)
        .await
        .map_err(|e| e.into_ipc_string(is_zh))
}

#[tauri::command]
pub(crate) async fn schedule_send_email_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: SendEmailInput,
    delay_secs: u32,
) -> Result<ScheduledSendOutput, String> {
    let delay = i64::from(delay_secs.min(3600));
    let (acct, outbox) = prepare_and_enqueue_desktop_outbox(
        &state,
        input,
        delay,
        OutboxScheduleKind::Undo,
        None,
    )
    .await?;
    let mode = if state.demo_mode || acct.kind == AccountKind::LocalArchive {
        "demo-local"
    } else {
        "smtp-live"
    };
    let outbox_id = outbox.id.clone();
    let not_before = outbox.not_before;

    let app_bg = app.clone();
    let oid_bg = outbox_id.clone();
    tauri::async_runtime::spawn(async move {
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(delay as u64)).await;
        }
        let st = app_bg.state::<AppState>();
        match deliver_outbox_id_desktop(Some(&app_bg), &st, &oid_bg).await {
            Ok(out) => {
                let _ = app_bg.emit(
                    "outbox-send-result",
                    OutboxSendEvent {
                        outbox_id: oid_bg,
                        schedule_kind: "undo".to_string(),
                        status: "sent".to_string(),
                        message_id: Some(out.message_id),
                        eml_rel_path: Some(out.eml_rel_path),
                        mode: out.mode.to_string(),
                        warning: out.warning,
                        error: None,
                    },
                );
            }
            Err(DesktopOutboxError::NotScheduled) => {}
            Err(err) => {
                let is_zh = st.is_zh();
                let db_status = match &err {
                    DesktopOutboxError::Unknown(_) => "unknown".to_string(),
                    _ => "failed".to_string(),
                };
                let _ = app_bg.emit(
                    "outbox-send-result",
                    OutboxSendEvent {
                        outbox_id: oid_bg,
                        schedule_kind: "undo".to_string(),
                        status: db_status,
                        message_id: None,
                        eml_rel_path: None,
                        mode: mode.to_string(),
                        warning: None,
                        error: Some(err.into_ipc_string(is_zh)),
                    },
                );
            }
        }
    });

    Ok(ScheduledSendOutput {
        outbox_id,
        not_before,
        mode,
    })
}

#[tauri::command]
pub(crate) async fn schedule_user_send_email_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: SendEmailInput,
    send_at_ts: i64,
) -> Result<ScheduledSendOutput, String> {
    let now_ts = Utc::now().timestamp();
    if send_at_ts <= now_ts {
        return Err(state
            .tr(
                "定时发送时间必须晚于当前时间",
                "Scheduled send time must be in the future",
            )
            .into());
    }
    if let Some(rem) = input.followup_remind_at
        && rem <= send_at_ts
    {
        return Err(state
            .tr(
                "无回复提醒时间必须晚于计划发送时间",
                "Follow-up reminder time must be after the scheduled send time",
            )
            .into());
    }
    let (acct, outbox) = prepare_and_enqueue_desktop_outbox(
        &state,
        input,
        0,
        OutboxScheduleKind::UserScheduled,
        Some(send_at_ts),
    )
    .await?;
    let mode = if state.demo_mode || acct.kind == AccountKind::LocalArchive {
        "demo-local"
    } else {
        "smtp-live"
    };
    state.scheduler_notify.notify_one();
    let _ = app.emit("mailbox-updated", ());
    Ok(ScheduledSendOutput {
        outbox_id: outbox.id,
        not_before: outbox.not_before,
        mode,
    })
}

#[tauri::command]
pub(crate) async fn reschedule_outbox_message_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    outbox_id: String,
    new_send_at_ts: i64,
) -> Result<OutboxMessage, String> {
    let now_ts = Utc::now().timestamp();
    if new_send_at_ts <= now_ts {
        return Err(state
            .tr(
                "定时发送时间必须晚于当前时间",
                "Scheduled send time must be in the future",
            )
            .into());
    }
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let updated = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .reschedule_user_scheduled_outbox_at(&outbox_id, new_send_at_ts, now_ts)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let Some(row) = updated else {
        return Err(if is_zh {
            "该定时邮件正在发送或已处理，无法修改计划时间"
        } else {
            "This scheduled message is already sending or resolved and cannot be rescheduled"
        }
        .into());
    };
    state.scheduler_notify.notify_one();
    let _ = app.emit("mailbox-updated", ());
    Ok(row)
}

#[tauri::command]
pub(crate) async fn send_scheduled_outbox_now_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    outbox_id: String,
) -> Result<SendEmailOutput, String> {
    let is_zh = state.is_zh();
    deliver_outbox_id_desktop(Some(&app), &state, &outbox_id)
        .await
        .map_err(|e| e.into_ipc_string(is_zh))
}

#[tauri::command]
pub(crate) async fn list_followup_reminders_ui(
    state: State<'_, AppState>,
    account_id: Option<String>,
    include_inactive: Option<bool>,
) -> Result<Vec<FollowupReminderView>, String> {
    let pool = state.db_pool.clone();
    let now_ts = Utc::now().timestamp();
    let inc = include_inactive.unwrap_or(false);
    let (items, kind_by_id) = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let statuses = if inc {
            None
        } else {
            Some([FollowupStatus::Pending, FollowupStatus::Due])
        };
        let list = store
            .list_followup_reminders(account_id.as_deref(), statuses.as_ref().map(|s| s.as_slice()))
            .map_err(|e| e.to_string())?;
        let accounts = store.list_accounts().unwrap_or_default();
        let kinds: HashMap<String, AccountKind> =
            accounts.into_iter().map(|a| (a.id, a.kind)).collect();
        Ok::<_, String>((list, kinds))
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(items
        .into_iter()
        .map(|item| {
            let kind = kind_by_id
                .get(&item.account_id)
                .copied()
                .unwrap_or(AccountKind::Imap);
            let (sync_stale, sync_state) = state.account_sync_staleness_for_followup(
                kind,
                &item.account_id,
                item.remind_at,
                now_ts,
            );
            FollowupReminderView {
                id: item.id,
                account_id: item.account_id,
                rfc_message_id: item.rfc_message_id,
                message_id: item.message_id,
                subject: item.subject,
                to_addrs: item.to_addrs,
                sent_at: item.sent_at,
                remind_at: item.remind_at,
                status: item.status,
                notified_at: item.notified_at,
                replied_msg_id: item.replied_msg_id,
                replied_at: item.replied_at,
                sync_stale,
                sync_state,
            }
        })
        .collect())
}

#[tauri::command]
pub(crate) async fn get_message_followup_ui(
    state: State<'_, AppState>,
    account_id: String,
    rfc_message_id: String,
) -> Result<Option<FollowupReminder>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .get_followup_by_rfc_id(&account_id, &rfc_message_id)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub(crate) async fn set_message_followup_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    message_id: Option<String>,
    rfc_message_id: String,
    subject: String,
    to_addrs: String,
    sent_at: i64,
    remind_at: i64,
) -> Result<FollowupReminder, String> {
    let now_ts = Utc::now().timestamp();
    if remind_at <= now_ts {
        return Err(state
            .tr(
                "提醒时间必须晚于当前时间",
                "Reminder time must be in the future",
            )
            .into());
    }
    let pool = state.db_pool.clone();
    let res = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .upsert_followup_reminder_at(
                &UpsertFollowupInput {
                    account_id,
                    rfc_message_id,
                    message_id,
                    subject,
                    to_addrs,
                    sent_at,
                    remind_at,
                },
                now_ts,
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.scheduler_notify.notify_one();
    let _ = app.emit("followup-updated", ());
    Ok(res)
}

#[tauri::command]
pub(crate) async fn snooze_followup_reminder_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    new_remind_at: i64,
) -> Result<FollowupReminder, String> {
    let now_ts = Utc::now().timestamp();
    if new_remind_at <= now_ts {
        return Err(state
            .tr(
                "提醒时间必须晚于当前时间",
                "Reminder time must be in the future",
            )
            .into());
    }
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let updated = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .snooze_followup_reminder_at(&id, new_remind_at, now_ts)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some(item) = updated else {
        return Err(if is_zh {
            "找不到该待跟进提醒或该提醒已结束"
        } else {
            "Follow-up reminder not found or already closed"
        }
        .into());
    };
    state.scheduler_notify.notify_one();
    let _ = app.emit("followup-updated", ());
    Ok(item)
}

#[tauri::command]
pub(crate) async fn mark_followup_done_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let now_ts = Utc::now().timestamp();
    let pool = state.db_pool.clone();
    let ok = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.mark_followup_done(&id, now_ts).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if ok {
        let _ = app.emit("followup-updated", ());
    }
    Ok(ok)
}

#[tauri::command]
pub(crate) async fn cancel_followup_reminder_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let now_ts = Utc::now().timestamp();
    let pool = state.db_pool.clone();
    let ok = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .cancel_followup_reminder(&id, now_ts)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if ok {
        let _ = app.emit("followup-updated", ());
    }
    Ok(ok)
}

#[tauri::command]
pub(crate) async fn resolve_followup_location_ui(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<FollowupTargetLocation>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let Some(item) = store.get_followup_reminder(&id).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        store
            .resolve_followup_message_location(&item)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn check_scheduled_and_followups_now_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    run_scheduler_and_followup_tick(Some(&app), &state, Utc::now().timestamp()).await;
    Ok(())
}

#[tauri::command]
pub(crate) async fn cancel_scheduled_send_ui(
    state: State<'_, AppState>,
    outbox_id: String,
) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let row = store.get_outbox_message(&outbox_id).map_err(|e| e.to_string())?;
        let cancelled = store
            .cancel_scheduled_outbox(&outbox_id)
            .map_err(|e| e.to_string())?;
        if cancelled
            && let Some(r) = row
            && let Ok(eml_store) = EmlStore::new(&data_dir)
        {
            let _ = eml_store.delete_outbox_eml(&r.eml_rel_path);
        }
        Ok(cancelled)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn cancel_all_scheduled_outbox_ui(
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let cancelled_paths = store
            .cancel_all_scheduled_outbox()
            .map_err(|e| e.to_string())?;
        if !cancelled_paths.is_empty()
            && let Ok(eml_store) = EmlStore::new(&data_dir)
        {
            for rel in &cancelled_paths {
                let _ = eml_store.delete_outbox_eml(rel);
            }
        }
        Ok(cancelled_paths.len())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn flush_scheduled_outbox_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    outbox_id: Option<String>,
) -> Result<usize, String> {
    let scheduled_targets: Vec<(String, String)> = if let Some(target_id) = outbox_id {
        let pool = state.db_pool.clone();
        let tid = target_id.clone();
        let kind = tokio::task::spawn_blocking(move || {
            pool.get()
                .ok()
                .and_then(|s| s.get_outbox_message(&tid).ok().flatten())
                .map(|r| r.schedule_kind.as_str().to_string())
                .unwrap_or_else(|| "undo".to_string())
        })
        .await
        .unwrap_or_else(|_| "undo".to_string());
        vec![(target_id, kind)]
    } else {
        // Bulk flush on app exit MUST ONLY flush short undo-send windows, never user-scheduled sends.
        let pool = state.db_pool.clone();
        tokio::task::spawn_blocking(move || {
            let store = pool.get().map_err(|e| e.to_string())?;
            let rows = store
                .list_scheduled_outbox_by_kind(OutboxScheduleKind::Undo)
                .map_err(|e| e.to_string())?;
            Ok::<Vec<(String, String)>, String>(
                rows.into_iter()
                    .map(|r| (r.id, r.schedule_kind.as_str().to_string()))
                    .collect(),
            )
        })
        .await
        .map_err(|e| e.to_string())??
    };

    let mut flushed = 0usize;
    let is_zh = state.is_zh();
    for (oid, kind) in scheduled_targets {
        match deliver_outbox_id_desktop(Some(&app), &state, &oid).await {
            Ok(out) => {
                flushed += 1;
                let _ = app.emit(
                    "outbox-send-result",
                    OutboxSendEvent {
                        outbox_id: oid,
                        schedule_kind: kind,
                        status: "sent".to_string(),
                        message_id: Some(out.message_id),
                        eml_rel_path: Some(out.eml_rel_path),
                        mode: out.mode.to_string(),
                        warning: out.warning,
                        error: None,
                    },
                );
            }
            Err(DesktopOutboxError::NotScheduled) => {
                // Already claimed by timer or cancelled by user — never emit a bogus error event.
            }
            Err(err) => {
                let db_status = match &err {
                    DesktopOutboxError::Unknown(_) => "unknown".to_string(),
                    _ => "failed".to_string(),
                };
                let _ = app.emit(
                    "outbox-send-result",
                    OutboxSendEvent {
                        outbox_id: oid,
                        schedule_kind: kind,
                        status: db_status,
                        message_id: None,
                        eml_rel_path: None,
                        mode: if state.demo_mode {
                            "demo-local".to_string()
                        } else {
                            "smtp-live".to_string()
                        },
                        warning: None,
                        error: Some(err.into_ipc_string(is_zh)),
                    },
                );
            }
        }
    }
    Ok(flushed)
}

#[tauri::command]
pub(crate) async fn check_outgoing_recipients(
    state: State<'_, AppState>,
    account_id: String,
    to_addrs: Vec<String>,
    cc_addrs: Vec<String>,
    bcc_addrs: Vec<String>,
    in_reply_to: Option<String>,
) -> Result<Vec<rustyfox_core::sender_warnings::OutgoingWarning>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let known_contacts: Vec<String> = store
            .list_contacts(None, None)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|c| c.email)
            .collect();
        let own_accounts: Vec<String> = store
            .list_accounts()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|a| a.email)
            .collect();
        let original_visible = match in_reply_to.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(mid) => store
                .find_visible_participants_by_rfc_message_id(&account_id, mid)
                .map_err(|e| e.to_string())?,
            None => Vec::new(),
        };
        Ok(rustyfox_core::sender_warnings::evaluate_outgoing_warnings(
            &to_addrs,
            &cc_addrs,
            &bcc_addrs,
            &known_contacts,
            &own_accounts,
            &original_visible,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_outbox_messages(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<OutboxMessage>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_outbox_messages(account_id.as_deref(), None)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn decode_outbox_addr_field(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(list) = serde_json::from_str::<Vec<String>>(trimmed) {
        return list
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
    }
    trimmed.to_string()
}

pub(crate) async fn retry_outbox_message_inner(
    app: Option<&tauri::AppHandle>,
    state: &AppState,
    outbox_id: &str,
) -> Result<SendEmailOutput, String> {
    let pool = state.db_pool.clone();
    let oid = outbox_id.to_string();
    let requeued = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .requeue_outbox_for_manual_retry(&oid)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if !requeued {
        return Err(state
            .tr("该发件箱记录当前不可重试", "Outbox item is not in a retryable state")
            .into());
    }
    let is_zh = state.is_zh();
    deliver_outbox_id_desktop(app, state, outbox_id)
        .await
        .map_err(|e| e.into_ipc_string(is_zh))
}

#[tauri::command]
pub(crate) async fn retry_outbox_message(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    outbox_id: String,
) -> Result<SendEmailOutput, String> {
    retry_outbox_message_inner(Some(&app), &state, &outbox_id).await
}

pub(crate) async fn move_outbox_to_draft_inner(
    app: Option<&tauri::AppHandle>,
    state: &AppState,
    outbox_id: String,
) -> Result<Draft, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let is_zh = state.is_zh();
    let draft = tokio::task::spawn_blocking(move || -> Result<Draft, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let Some(row) = store.get_outbox_message(&outbox_id).map_err(|e| e.to_string())? else {
            return Err(if is_zh {
                "找不到该发件箱记录"
            } else {
                "Outbox message not found"
            }
            .into());
        };
        let Some(prev_status) = store
            .claim_outbox_for_move_to_draft(&outbox_id)
            .map_err(|e| e.to_string())?
        else {
            return Err(if is_zh {
                "该发件箱记录正在发送或已处理，无法改回草稿"
            } else {
                "Outbox item is already being sent or resolved and cannot be moved to drafts"
            }
            .into());
        };

        let eml_store = match EmlStore::new(&data_dir) {
            Ok(es) => es,
            Err(e) => {
                let _ = store.restore_claimed_outbox_status(&outbox_id, prev_status);
                return Err(e.to_string());
            }
        };
        let mut newly_written_staging_paths: Vec<String> = Vec::new();

        let result = (|| -> Result<(Draft, Vec<String>), String> {
            let rel_path = row.eml_rel_path.trim();
            if rel_path.is_empty() {
                return Err(if is_zh {
                    "待发邮件原文路径缺失，已保留原记录以避免内容丢失"
                } else {
                    "Staged outgoing .eml path is missing; kept outbox entry to prevent data loss"
                }
                .into());
            }
            let raw_eml = eml_store.read_outbox_eml(rel_path).map_err(|e| {
                if is_zh {
                    format!("无法读取待发邮件原文，已保留原记录以便稍后重试：{e}")
                } else {
                    format!("Unable to read staged outgoing .eml; kept outbox entry for retry: {e}")
                }
            })?;
            if raw_eml.is_empty() {
                return Err(if is_zh {
                    "待发邮件原文为空，已保留原记录以避免生成空白草稿"
                } else {
                    "Staged outgoing .eml is empty; kept outbox entry to avoid saving a blank draft"
                }
                .into());
            }

            let parsed = parse_eml_bytes(
                &raw_eml,
                ParseEmlParams {
                    id: format!("draft_restore_{}", Uuid::new_v4().simple()),
                    account_id: &row.account_id,
                    folder_id: "drafts",
                    imap_uid: None,
                    eml_rel_path: String::new(),
                    content_sha256: row.content_sha256.clone(),
                    is_read: true,
                    is_starred: false,
                },
            );

            let existing_draft = row
                .draft_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .and_then(|did| store.get_draft(did).ok().flatten());

            let draft_id = existing_draft
                .as_ref()
                .map(|d| d.id.clone())
                .unwrap_or_else(|| format!("dft_{}", Uuid::new_v4().simple()));

            // Stage ALL attachments (regular + inline body/signature/quote images) from the
            // staged .eml BEFORE touching SQLite. Fresh `datt_*` IDs ensure existing draft
            // attachment files are never overwritten before the transaction commits.
            let mut staged_metas = Vec::with_capacity(parsed.attachments.len());
            for att in &parsed.attachments {
                let Some((extracted_name, bytes)) =
                    extract_attachment_bytes(&raw_eml, att.part_index)
                else {
                    return Err(if is_zh {
                        format!(
                            "无法从待发邮件中提取附件「{}」，已保留原记录以避免丢失附件",
                            att.filename
                        )
                    } else {
                        format!(
                            "Failed to extract attachment '{}' from staged .eml; kept outbox entry",
                            att.filename
                        )
                    });
                };
                let att_id = format!("datt_{}", Uuid::new_v4().simple());
                let preferred_name = if !att.filename.trim().is_empty() {
                    att.filename.as_str()
                } else {
                    extracted_name.as_str()
                };
                let safe_name = sanitize_windows_filename(preferred_name);
                let rel = eml_store
                    .write_draft_attachment(&draft_id, &att_id, &safe_name, &bytes)
                    .map_err(|e| {
                        if is_zh {
                            format!("暂存恢复附件「{safe_name}」失败，已保留原记录：{e}")
                        } else {
                            format!("Failed to stage restored attachment '{safe_name}': {e}")
                        }
                    })?;
                newly_written_staging_paths.push(rel.clone());
                staged_metas.push(DraftAttachmentMeta {
                    id: att_id,
                    draft_id: draft_id.clone(),
                    filename: safe_name,
                    content_type: att.content_type.clone(),
                    size_bytes: bytes.len() as u64,
                    staging_rel_path: rel,
                    content_id: att.content_id.clone(),
                    is_inline: att.is_inline,
                });
            }

            let to_addrs = decode_outbox_addr_field(&row.to_addrs);
            let cc_addrs = decode_outbox_addr_field(&row.cc_addrs);
            let bcc_addrs = decode_outbox_addr_field(&row.bcc_addrs);
            let restored = Draft {
                id: draft_id.clone(),
                account_id: row.account_id.clone(),
                to_addrs,
                cc_addrs,
                bcc_addrs,
                subject: if !row.subject.is_empty() {
                    row.subject.clone()
                } else {
                    parsed.header.subject.clone()
                },
                html_body: parsed.html_body.unwrap_or_default(),
                text_body: parsed.text_body,
                in_reply_to: parsed.header.in_reply_to,
                updated_at: Utc::now().timestamp(),
                followup_delay_secs: row.followup_delay_secs,
                followup_remind_at: row.followup_remind_at,
            };

            let obsolete_old_paths = store
                .commit_outbox_move_to_draft(&outbox_id, &restored, &staged_metas)
                .map_err(|e| e.to_string())?;
            Ok((restored, obsolete_old_paths))
        })();

        match result {
            Ok((restored, obsolete_old_paths)) => {
                // Only clean up replaced old draft attachment files and the staged outbox .eml
                // AFTER the SQLite transaction has durably committed the draft and attachments.
                for old_rel in obsolete_old_paths {
                    let _ = eml_store.delete_draft_attachment(&old_rel);
                }
                if !row.eml_rel_path.trim().is_empty() {
                    let _ = eml_store.delete_outbox_eml(&row.eml_rel_path);
                }
                Ok(restored)
            }
            Err(err) => {
                for rel in newly_written_staging_paths {
                    let _ = eml_store.delete_draft_attachment(&rel);
                }
                let _ = store.restore_claimed_outbox_status(&outbox_id, prev_status);
                Err(err)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Some(app_handle) = app {
        let _ = app_handle.emit("mailbox-updated", ());
    }
    Ok(draft)
}

#[tauri::command]
pub(crate) async fn move_outbox_to_draft(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    outbox_id: String,
) -> Result<Draft, String> {
    move_outbox_to_draft_inner(Some(&app), &state, outbox_id).await
}

#[tauri::command]
pub(crate) async fn discard_outbox_message(
    state: State<'_, AppState>,
    outbox_id: String,
) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let row = store.get_outbox_message(&outbox_id).map_err(|e| e.to_string())?;
        let deleted = store
            .delete_discardable_outbox_message(&outbox_id)
            .map_err(|e| e.to_string())?;
        if deleted
            && let Some(r) = row
            && let Ok(eml_store) = EmlStore::new(&data_dir)
        {
            let _ = eml_store.delete_outbox_eml(&r.eml_rel_path);
        }
        Ok(deleted)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn sync_account_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> Result<SyncSummary, String> {
    let account = {
        let store = state.open_store()?;
        store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                format!(
                    "{}: {account_id}",
                    state.tr("找不到账户", "Account not found")
                )
            })?
    };
    if account.kind == AccountKind::LocalArchive || state.demo_mode {
        return Ok(SyncSummary {
            account_id,
            folders_synced: 1,
            ..SyncSummary::default()
        });
    }
    let cancel_rx = state.subscribe_sync_cancel(&account.id);
    if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
        return Err(state.tr("同步已取消", "Sync cancelled").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
    if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
        return Err(state.tr("同步已取消", "Sync cancelled").to_string());
    }
    let max_per_folder = {
        let store = state.open_store()?;
        if store
            .get_account(&account.id)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err(format!(
                "{}: {}",
                state.tr("找不到账户", "Account not found"),
                account.id
            ));
        }
        store
            .get_account_sync_policy(&account.id)
            .map(|p| p.max_messages_per_folder as usize)
            .unwrap_or(200)
    };
    state.begin_account_sync(&app, &account.id);
    let password = match WindowsCredentialStore.get(&format!("account:{}", account.id)) {
        Ok(pw) => pw,
        Err(e) => {
            let msg = format!(
                "{}: {e}",
                state.tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
            );
            state.finish_account_sync(&app, &account.id, None, Some(("auth_error", msg.clone())));
            return Err(msg);
        }
    };
    let data_dir = state.data_dir.clone();
    let dir_after = data_dir.clone();
    let pool = state.db_pool.clone();
    let acct_for_sync = account.clone();
    let pw_for_sync = password.clone();
    let app_prog = app.clone();
    let cancel_sync = cancel_rx.clone();
    let sync_res = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let store = pool.get().map_err(|e| ImapError::Protocol(e.to_string()))?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| ImapError::Protocol(e.to_string()))?;
        let on_progress = |ev: SyncProgressEvent| {
            let _ = app_prog.emit("sync-progress", ev);
        };
        rt.block_on(sync_account_imap_with_progress_and_cancel(
            &store,
            &eml_store,
            &acct_for_sync,
            &pw_for_sync,
            max_per_folder,
            SyncMode::ManualFull,
            Some(&on_progress),
            cancel_sync,
        ))
    })
    .await
    .map_err(|e| ImapError::Protocol(e.to_string()))
    .and_then(|inner| inner);
    let mut summary = match sync_res {
        Ok(s) => s,
        Err(ImapError::Cancelled) => {
            state.finish_account_sync(&app, &account.id, None, None);
            let _ = app.emit(
                "sync-progress",
                SyncProgressEvent {
                    account_id: account.id.clone(),
                    stage: "cancelled".to_string(),
                    ..SyncProgressEvent::default()
                },
            );
            return Err(state.tr("同步已取消", "Sync cancelled").to_string());
        }
        Err(raw_err) => {
            let err = raw_err.to_string();
            let next_st = if is_auth_error_msg(&err) {
                "auth_error"
            } else {
                "error"
            };
            state.finish_account_sync(&app, &account.id, None, Some((next_st, err.clone())));
            let _ = app.emit(
                "sync-progress",
                SyncProgressEvent {
                    account_id: account.id.clone(),
                    stage: "error".to_string(),
                    detail: Some(err.clone()),
                    ..SyncProgressEvent::default()
                },
            );
            return Err(err);
        }
    };
    state.record_full_reconcile(&account.id);

    for _ in 0..crate::tray_idle::MAX_DIRTY_RERUNS {
        if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
            break;
        }
        if !state.take_sync_dirty(&account.id) {
            break;
        }
        let dir_dirty = state.data_dir.clone();
        let pool_dirty = state.db_pool.clone();
        let acct_dirty = account.clone();
        let pw_dirty = password.clone();
        let cancel_dirty = cancel_rx.clone();
        if let Ok(Ok(extra)) = tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Handle::current();
            let store = pool_dirty.get().map_err(|e| e.to_string())?;
            let eml_store = EmlStore::new(&dir_dirty).map_err(|e| e.to_string())?;
            rt.block_on(sync_account_imap_with_cancel(
                &store,
                &eml_store,
                &acct_dirty,
                &pw_dirty,
                max_per_folder,
                SyncMode::IncrementalInbox,
                cancel_dirty,
            ))
            .map_err(|e| e.to_string())
        })
        .await
        {
            summary.messages_fetched = summary.messages_fetched.saturating_add(extra.messages_fetched);
            summary.filters_matched = summary.filters_matched.saturating_add(extra.filters_matched);
            summary
                .newly_fetched_inbox_ids
                .extend(extra.newly_fetched_inbox_ids);
        }
    }
    state.finish_account_sync(&app, &account.id, Some(Utc::now().timestamp()), None);
    let _ = app.emit(
        "sync-progress",
        SyncProgressEvent {
            account_id: account.id.clone(),
            stage: "done".to_string(),
            folder_index: summary.folders_synced,
            folder_total: summary.folders_synced,
            fetched: summary.messages_fetched,
            total: summary.messages_fetched,
            ..SyncProgressEvent::default()
        },
    );

    let unread = crate::tray_idle::compute_total_unread(&state.db_pool);
    crate::tray_idle::update_tray_tooltip(&app, unread);
    if summary.merged_ghost_folders > 0 {
        let _ = app.emit(
            "folders-merged",
            serde_json::json!({
                "account_id": account.id,
                "count": summary.merged_ghost_folders,
            }),
        );
    }
    for created_imap in &summary.auto_created_folders {
        crate::commands::messages::emit_folder_auto_created(Some(&app), &account.id, created_imap);
    }
    if !summary.rolled_back_moves.is_empty() {
        crate::commands::messages::emit_imap_moves_rolled_back(Some(&app), &summary.rolled_back_moves);
    }
    if !summary.reset_role_overrides.is_empty() {
        crate::commands::messages::emit_folder_role_override_reset(
            Some(&app),
            &summary.reset_role_overrides,
        );
    }
    let _ = app.emit(
        "folder-divergence-changed",
        serde_json::json!({
            "account_id": account.id,
            "diverged_folder_ids": summary.diverged_folder_ids,
        }),
    );
    if !summary.newly_fetched_inbox_ids.is_empty() {
        crate::tray_idle::notify_new_inbox_messages(&app, &dir_after, &summary.newly_fetched_inbox_ids);
    }
    if summary.messages_fetched > 0 || !summary.newly_fetched_inbox_ids.is_empty() {
        state.mcp_event_bus.publish(rustyfox_mcp_core::MailboxChangeEvent {
            account_id: summary.account_id.clone(),
            newly_fetched_inbox_ids: summary.newly_fetched_inbox_ids.clone(),
            messages_fetched: summary.messages_fetched,
        });
    }
    state.scheduler_notify.notify_one();
    Ok(summary)
}

#[tauri::command]
pub(crate) async fn sync_folder_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    folder_id: String,
    include_subfolders: bool,
) -> Result<SyncSummary, String> {
    let (account, target_ids, max_per_folder) = {
        let store = state.open_store()?;
        let account = store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{}: {account_id}", state.tr("找不到账户", "Account not found")))?;
        let root = store
            .get_folder(&folder_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("folder not found: {folder_id}"))?;
        if root.account_id != account.id {
            return Err("folder does not belong to specified account".to_string());
        }
        let mut ids = vec![root.id.clone()];
        if include_subfolders && root.role == FolderRole::Custom {
            let prefix = format!("{}/", root.display_name);
            for f in store.list_folders(&account.id).map_err(|e| e.to_string())? {
                if f.id != root.id && f.role == FolderRole::Custom && f.display_name.starts_with(&prefix) {
                    ids.push(f.id);
                }
            }
        }
        let max_pf = store
            .get_account_sync_policy(&account.id)
            .map(|p| p.max_messages_per_folder as usize)
            .unwrap_or(200);
        (account, ids, max_pf)
    };
    if account.kind == AccountKind::LocalArchive || state.demo_mode {
        return Ok(SyncSummary {
            account_id,
            folders_synced: target_ids.len(),
            ..SyncSummary::default()
        });
    }

    let cancel_rx = state.subscribe_sync_cancel(&account.id);
    if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
        return Err(state.tr("同步已取消", "Sync cancelled").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
    if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
        return Err(state.tr("同步已取消", "Sync cancelled").to_string());
    }
    {
        let store = state.open_store()?;
        if store
            .get_account(&account.id)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err(format!(
                "{}: {}",
                state.tr("找不到账户", "Account not found"),
                account.id
            ));
        }
    }
    state.begin_account_sync(&app, &account.id);

    let password = match WindowsCredentialStore.get(&format!("account:{}", account.id)) {
        Ok(pw) => pw,
        Err(e) => {
            let msg = format!(
                "{}: {e}",
                state.tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
            );
            state.finish_account_sync(&app, &account.id, None, Some(("auth_error", msg.clone())));
            return Err(msg);
        }
    };
    let data_dir = state.data_dir.clone();
    let dir_after = data_dir.clone();
    let pool = state.db_pool.clone();
    let acct_c = account.clone();
    let app_prog = app.clone();
    let sync_res = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let store = pool.get().map_err(|e| ImapError::Protocol(e.to_string()))?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| ImapError::Protocol(e.to_string()))?;
        let on_progress = |ev: SyncProgressEvent| {
            let _ = app_prog.emit("sync-progress", ev);
        };
        rt.block_on(sync_folders_imap_with_progress_and_cancel(
            &store,
            &eml_store,
            &acct_c,
            &password,
            max_per_folder,
            &target_ids,
            Some(&on_progress),
            cancel_rx,
        ))
    })
    .await
    .map_err(|e| ImapError::Protocol(e.to_string()))
    .and_then(|inner| inner);

    let summary = match sync_res {
        Ok(s) => {
            state.finish_account_sync(&app, &account.id, Some(Utc::now().timestamp()), None);
            let _ = app.emit(
                "sync-progress",
                SyncProgressEvent {
                    account_id: account.id.clone(),
                    stage: "done".to_string(),
                    folder_index: s.folders_synced,
                    folder_total: s.folders_synced,
                    fetched: s.messages_fetched,
                    total: s.messages_fetched,
                    ..SyncProgressEvent::default()
                },
            );
            s
        }
        Err(ImapError::Cancelled) => {
            state.finish_account_sync(&app, &account.id, None, None);
            let _ = app.emit(
                "sync-progress",
                SyncProgressEvent {
                    account_id: account.id.clone(),
                    stage: "cancelled".to_string(),
                    ..SyncProgressEvent::default()
                },
            );
            return Err(state.tr("同步已取消", "Sync cancelled").to_string());
        }
        Err(raw_err) => {
            let err = raw_err.to_string();
            let next_st = if is_auth_error_msg(&err) {
                "auth_error"
            } else {
                "error"
            };
            state.finish_account_sync(&app, &account.id, None, Some((next_st, err.clone())));
            let _ = app.emit(
                "sync-progress",
                SyncProgressEvent {
                    account_id: account.id.clone(),
                    stage: "error".to_string(),
                    detail: Some(err.clone()),
                    ..SyncProgressEvent::default()
                },
            );
            return Err(err);
        }
    };

    let unread = crate::tray_idle::compute_total_unread(&state.db_pool);
    crate::tray_idle::update_tray_tooltip(&app, unread);
    for created_imap in &summary.auto_created_folders {
        crate::commands::messages::emit_folder_auto_created(Some(&app), &account.id, created_imap);
    }
    if !summary.rolled_back_moves.is_empty() {
        crate::commands::messages::emit_imap_moves_rolled_back(Some(&app), &summary.rolled_back_moves);
    }
    if !summary.newly_fetched_inbox_ids.is_empty() {
        crate::tray_idle::notify_new_inbox_messages(&app, &dir_after, &summary.newly_fetched_inbox_ids);
    }
    if summary.messages_fetched > 0 || !summary.newly_fetched_inbox_ids.is_empty() {
        state.mcp_event_bus.publish(rustyfox_mcp_core::MailboxChangeEvent {
            account_id: summary.account_id.clone(),
            newly_fetched_inbox_ids: summary.newly_fetched_inbox_ids.clone(),
            messages_fetched: summary.messages_fetched,
        });
    }
    state.scheduler_notify.notify_one();
    Ok(summary)
}

#[tauri::command]
pub(crate) async fn sync_folder_older_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    folder_id: String,
    limit: Option<u32>,
) -> Result<SyncSummary, String> {
    let account = {
        let store = state.open_store()?;
        store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{}: {account_id}", state.tr("找不到账户", "Account not found")))?
    };
    if account.kind == AccountKind::LocalArchive || state.demo_mode {
        return Ok(SyncSummary {
            account_id,
            folders_synced: 1,
            ..SyncSummary::default()
        });
    }
    let cancel_rx = state.subscribe_sync_cancel(&account.id);
    if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
        return Err(state.tr("同步已取消", "Sync cancelled").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
    if cancel_rx.is_cancelled() || state.is_account_deleting(&account.id) {
        return Err(state.tr("同步已取消", "Sync cancelled").to_string());
    }
    {
        let store = state.open_store()?;
        if store
            .get_account(&account.id)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Err(format!(
                "{}: {}",
                state.tr("找不到账户", "Account not found"),
                account.id
            ));
        }
    }
    let password = WindowsCredentialStore
        .get(&format!("account:{}", account.id))
        .map_err(|e| {
            format!(
                "{}: {e}",
                state.tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
            )
        })?;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let acct_c = account.clone();
    let fid_c = folder_id.clone();
    let batch_limit = limit.unwrap_or(50).clamp(1, 500) as usize;
    let summary = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        rt.block_on(sync_folder_older_messages_cancellable(
            &store,
            &eml_store,
            &acct_c,
            &password,
            &fid_c,
            batch_limit,
            cancel_rx,
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let unread = crate::tray_idle::compute_total_unread(&state.db_pool);
    crate::tray_idle::update_tray_tooltip(&app, unread);
    for created_imap in &summary.auto_created_folders {
        crate::commands::messages::emit_folder_auto_created(Some(&app), &account.id, created_imap);
    }
    if !summary.rolled_back_moves.is_empty() {
        crate::commands::messages::emit_imap_moves_rolled_back(Some(&app), &summary.rolled_back_moves);
    }
    Ok(summary)
}

#[tauri::command]
pub(crate) async fn import_mbox_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source_path: String,
    archive_name: String,
    merge_account_id: Option<String>,
) -> Result<ImportStats, String> {
    let src = state.take_approved_read_path(&source_path)?;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let fallback_archive = state.tr("本地归档", "Local Archive").to_string();
    let _global_guard = state.global_storage_lock.read().await;
    let _acct_guard = match merge_account_id.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(aid) => Some(state.account_sync_lock(aid).lock_owned().await),
        None => None,
    };
    let opts = ImportOptions {
        merge_account_id: merge_account_id.filter(|s| !s.trim().is_empty()),
        archive_name: if archive_name.trim().is_empty() {
            fallback_archive
        } else {
            archive_name.trim().to_string()
        },
        batch_size: 500,
        ..ImportOptions::default()
    };
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        import_mbox_path_with_progress(&store, &eml_store, &src, &opts, |progress| {
            let _ = app.emit("import-progress", progress);
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn import_eml_ui(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source_dir: String,
    archive_name: String,
    merge_account_id: Option<String>,
) -> Result<ImportStats, String> {
    let src = state.take_approved_read_path(&source_dir)?;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let fallback_archive = state.tr("本地归档", "Local Archive").to_string();
    let _global_guard = state.global_storage_lock.read().await;
    let _acct_guard = match merge_account_id.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(aid) => Some(state.account_sync_lock(aid).lock_owned().await),
        None => None,
    };
    let opts = ImportOptions {
        merge_account_id: merge_account_id.filter(|s| !s.trim().is_empty()),
        archive_name: if archive_name.trim().is_empty() {
            fallback_archive
        } else {
            archive_name.trim().to_string()
        },
        batch_size: 500,
        ..ImportOptions::default()
    };
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        import_eml_dir_with_progress(&store, &eml_store, &src, &opts, |progress| {
            let _ = app.emit("import-progress", progress);
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn export_mbox_ui(
    state: State<'_, AppState>,
    folder_id: String,
    dest_path: String,
) -> Result<usize, String> {
    let dst = state.take_approved_write_path(&dest_path)?;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        export_mbox_folder(&store, &eml_store, &folder_id, &dst).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn rebuild_index_ui(state: State<'_, AppState>) -> Result<ImportStats, String> {
    let _global_guard = state.global_storage_lock.write().await;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        rebuild_index(&store, &eml_store, 500).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_pending_imap_ops(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<PendingImapOp>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_all_pending_imap_ops(account_id.as_deref())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn retry_pending_imap_ops(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    op_ids: Option<Vec<i64>>,
    account_id: Option<String>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let affected_accounts: Vec<Account> = tokio::task::spawn_blocking(move || -> Result<Vec<Account>, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let ops: Vec<PendingImapOp> = if let Some(ids) = op_ids {
            let mut found = Vec::new();
            for id in ids {
                if let Some(op) = store.get_pending_imap_op(id).map_err(|e| e.to_string())? {
                    let _ = store.reset_pending_imap_op_attempts(op.id);
                    found.push(op);
                }
            }
            found
        } else {
            let all = store
                .list_all_pending_imap_ops(account_id.as_deref())
                .map_err(|e| e.to_string())?;
            for op in &all {
                let _ = store.reset_pending_imap_op_attempts(op.id);
            }
            all
        };

        let mut seen = std::collections::HashSet::new();
        let mut accounts = Vec::new();
        for op in ops {
            if seen.insert(op.account_id.clone())
                && let Some(acct) = store
                    .get_account(&op.account_id)
                    .map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
            {
                accounts.push(acct);
            }
        }
        Ok(accounts)
    })
    .await
    .map_err(|e| e.to_string())??;

    if demo_mode || affected_accounts.is_empty() {
        return Ok(0);
    }

    let mut total_flushed = 0usize;
    let mut any_rolled_back = false;
    let mut last_err: Option<String> = None;
    for acct in affected_accounts {
        let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
        if cancel_rx.is_cancelled() || state.is_account_deleting(&acct.id) {
            continue;
        }
        let _global_guard = state.global_storage_lock.read().await;
        let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
        if cancel_rx.is_cancelled() || state.is_account_deleting(&acct.id) {
            continue;
        }
        if !matches!(state.open_store().and_then(|s| s.get_account(&acct.id).map_err(|e| e.to_string())), Ok(Some(_))) {
            continue;
        }
        let pw = match WindowsCredentialStore.get(&format!("account:{}", acct.id)) {
            Ok(p) if !p.trim().is_empty() => p,
            _ => {
                last_err = Some(
                    state
                        .tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
                        .to_string(),
                );
                continue;
            }
        };
        let pool_bg = state.db_pool.clone();
        let acct_bg = acct.clone();
        let res = tokio::task::spawn_blocking(move || {
            let store = pool_bg.get().map_err(|e| ImapError::Protocol(e.to_string()))?;
            let rt = tokio::runtime::Handle::current();
            rt.block_on(flush_pending_imap_ops_cancellable_report(
                &store,
                &acct_bg,
                &pw,
                &mut cancel_rx,
            ))
        })
        .await
        .map_err(|e| ImapError::Protocol(e.to_string()))
        .and_then(|inner| inner);
        match res {
            Ok(rep) => {
                total_flushed += rep.flushed;
                for created_imap in &rep.created_folders {
                    crate::commands::messages::emit_folder_auto_created(
                        Some(&app),
                        &acct.id,
                        created_imap,
                    );
                }
                if !rep.rolled_back_moves.is_empty() {
                    any_rolled_back = true;
                    crate::commands::messages::emit_imap_moves_rolled_back(
                        Some(&app),
                        &rep.rolled_back_moves,
                    );
                }
            }
            Err(ImapError::Cancelled) => {}
            Err(e) => last_err = Some(e.to_string()),
        }
    }

    if total_flushed > 0 || any_rolled_back {
        let _ = app.emit("mailbox-updated", ());
    } else if let Some(err) = last_err {
        return Err(err);
    }
    Ok(total_flushed)
}

#[tauri::command]
pub(crate) async fn discard_pending_imap_ops(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    op_ids: Vec<i64>,
) -> Result<usize, String> {
    if op_ids.is_empty() {
        return Ok(0);
    }
    let pool = state.db_pool.clone();
    let (discarded, rolled_back) = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .discard_pending_imap_ops_with_rollback(&op_ids)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if discarded > 0 || !rolled_back.is_empty() {
        let _ = app.emit("mailbox-updated", ());
    }
    Ok(discarded)
}

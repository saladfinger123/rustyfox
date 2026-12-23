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
    imap::imap_append_message,
    smtp::{OutgoingAttachment, OutgoingEmail, build_mime_message, send_email},
    sync::{
        SyncMode, SyncProgressEvent, SyncSummary, sync_account_imap_with_mode,
        sync_account_imap_with_progress, sync_folder_older_messages,
        sync_folders_imap_with_progress,
    },
};
use rustyfox_storage::{
    EmlStore, ImportOptions, ImportStats, SecretStore, WindowsCredentialStore, export_mbox_folder,
    import_eml_dir_with_progress, import_mbox_path_with_progress, rebuild_index,
};
use tauri::{Emitter, State};
use uuid::Uuid;

use crate::state::{AppState, DraftAttachmentView, DraftInput, SendEmailInput, SendEmailOutput};

#[tauri::command]
pub(crate) async fn save_draft(state: State<'_, AppState>, input: DraftInput) -> Result<Draft, String> {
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
                        crate::commands::attachments::resolve_attachment_bytes(&state, src_mid, part_idx)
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

#[tauri::command]
pub(crate) async fn send_email_ui(
    state: State<'_, AppState>,
    input: SendEmailInput,
) -> Result<SendEmailOutput, String> {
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
                        crate::commands::attachments::resolve_attachment_bytes(&state, src_mid, part_idx)
                            .await?;
                    e.insert(bytes);
                }
            }
        }
    }

    let (account, attachments) = tokio::task::spawn_blocking(move || -> Result<(Account, Vec<OutgoingAttachment>), String> {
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

        Ok((account, resolved_atts))
    })
    .await
    .map_err(|e| e.to_string())??;

    let now_ts = Utc::now().timestamp();
    let msg_id = format!("msg_{}", Uuid::new_v4().simple());
    let domain = account
        .email
        .split('@')
        .nth(1)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or("rustyfox.local");
    let rfc_id = format!("<{msg_id}@{domain}>");
    let from_header = rustyfox_proto::smtp::format_from_header(&account.display_name, &account.email);
    let outgoing = OutgoingEmail {
        from: from_header,
        to: input.to.clone(),
        cc: input.cc.clone().unwrap_or_default(),
        bcc: input.bcc.clone().unwrap_or_default(),
        subject: input.subject.clone(),
        text_body: input.text_body.clone(),
        html_body: input.html_body.clone(),
        in_reply_to: input.in_reply_to.clone(),
        references: input.references.clone().unwrap_or_default(),
        attachments,
        message_id: Some(rfc_id),
    };

    let (raw_eml, mode, password_opt): (Vec<u8>, &'static str, Option<String>) =
        if demo_mode || account.kind == AccountKind::LocalArchive {
            let bytes = build_mime_message(&outgoing)
                .map_err(|e| e.to_string())?
                .formatted();
            (bytes, "demo-local", None)
        } else {
            let password = WindowsCredentialStore
                .get(&format!("account:{}", account.id))
                .map_err(|e| {
                    format!(
                        "{}: {e}",
                        state.tr(
                            "未找到账户授权码（Windows 凭据管理器）",
                            "Account password not found in Windows Credential Manager",
                        )
                    )
                })?;
            let bytes = send_email(&account, &password, &outgoing)
                .await
                .map_err(|e| e.to_string())?;
            (bytes, "smtp-live", Some(password))
        };

    let data_dir_c = state.data_dir.clone();
    let acct_id_c = account.id.clone();
    let draft_id = input.draft_id.clone();
    let msg_id_c = msg_id.clone();
    let raw_for_append = raw_eml.clone();
    let to_for_contacts = input.to.clone();
    let cc_for_contacts = input.cc.clone().unwrap_or_default();
    let bcc_for_contacts = input.bcc.clone().unwrap_or_default();

    let should_append_sent = !demo_mode
        && account.kind == AccountKind::Imap
        && account.auto_append_sent
        && std::env::var("SMTP_HOST").is_err()
        && password_opt.is_some();

    let pool_c = state.db_pool.clone();
    let (rel_path, sent_imap_name, append_op_id) =
        tokio::task::spawn_blocking(move || -> Result<(String, String, Option<i64>), String> {
        let store = pool_c.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir_c).map_err(|e| e.to_string())?;

        let mut sent_folder = match store
            .find_folder_by_role(&acct_id_c, FolderRole::Sent)
            .map_err(|e| e.to_string())?
        {
            Some(f) => f,
            None => store
                .get_or_create_folder(&acct_id_c, "Sent", FolderRole::Sent)
                .map_err(|e| e.to_string())?,
        };
        if sent_folder.display_name == "Sent" && is_zh {
            sent_folder.display_name = "已发送".to_string();
            let _ = store.upsert_folder(&sent_folder);
        }

        let sent_folder_seg = if !sent_folder.display_name.trim().is_empty() {
            sent_folder.display_name.as_str()
        } else {
            sent_folder.imap_name.as_str()
        };
        let (rel_path, sha256) = eml_store
            .write_eml(&acct_id_c, sent_folder_seg, now_ts, &msg_id_c, &raw_eml)
            .map_err(|e| e.to_string())?;

        let mut detail = parse_eml_bytes(
            &raw_eml,
            ParseEmlParams {
                id: msg_id_c.clone(),
                account_id: &acct_id_c,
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
        store.insert_message(&detail).map_err(|e| e.to_string())?;
        let append_op_id = if should_append_sent {
            let payload = serde_json::json!({ "eml_rel_path": rel_path }).to_string();
            store
                .enqueue_imap_op_for_message(
                    &acct_id_c,
                    "append_sent",
                    &sent_folder.imap_name,
                    Some(&sent_folder.imap_name),
                    0,
                    &payload,
                    "",
                    Some(&msg_id_c),
                )
                .ok()
        } else {
            None
        };
        let mut all_rcpts = Vec::new();
        all_rcpts.extend(to_for_contacts);
        all_rcpts.extend(cc_for_contacts);
        all_rcpts.extend(bcc_for_contacts);
        let _ = store.record_contact_usage(&all_rcpts);
        if let Some(ref did) = draft_id {
            let _ = store.delete_draft(did);
        }
        Ok((rel_path, sent_folder.imap_name, append_op_id))
    })
    .await
    .map_err(|e| e.to_string())??;

    if should_append_sent && let Some(pw) = password_opt {
        let global_lock = state.global_storage_lock.clone();
        let sync_lock = state.account_sync_lock(&account.id);
        let bg_pool = state.db_pool.clone();
        let bg_account = account.clone();
        let bg_sent_imap = sent_imap_name.clone();
        tokio::spawn(async move {
            let _global_guard = global_lock.read().await;
            let _sync_guard = sync_lock.lock_owned().await;
            let res = imap_append_message(
                &bg_account,
                &pw,
                &bg_sent_imap,
                &raw_for_append,
                true,
            )
            .await;
            if let Some(op_id) = append_op_id {
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = bg_pool.get() {
                        match res {
                            Ok(()) => {
                                let _ = store.delete_pending_imap_op(op_id);
                            }
                            Err(e) => {
                                eprintln!(
                                    "[imap] background APPEND to '{}' failed (queued for retry): {e}",
                                    bg_sent_imap
                                );
                                let _ = store.mark_pending_imap_op_failed(op_id, &e.to_string());
                            }
                        }
                    }
                })
                .await;
            }
        });
    }

    Ok(SendEmailOutput {
        message_id: msg_id,
        eml_rel_path: rel_path,
        mode,
        warning: None,
    })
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
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
        });
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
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
    let max_per_folder = {
        let store = match state.open_store() {
            Ok(s) => s,
            Err(e) => {
                state.finish_account_sync(&app, &account.id, None, Some(("error", e.clone())));
                return Err(e);
            }
        };
        store
            .get_account_sync_policy(&account.id)
            .map(|p| p.max_messages_per_folder as usize)
            .unwrap_or(200)
    };
    let data_dir = state.data_dir.clone();
    let dir_after = data_dir.clone();
    let pool = state.db_pool.clone();
    let acct_for_sync = account.clone();
    let pw_for_sync = password.clone();
    let app_prog = app.clone();
    let sync_res = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let on_progress = |ev: SyncProgressEvent| {
            let _ = app_prog.emit("sync-progress", ev);
        };
        rt.block_on(sync_account_imap_with_progress(
            &store,
            &eml_store,
            &acct_for_sync,
            &pw_for_sync,
            max_per_folder,
            SyncMode::Full,
            Some(&on_progress),
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|inner| inner);
    let mut summary = match sync_res {
        Ok(s) => s,
        Err(err) => {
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
        if !state.take_sync_dirty(&account.id) {
            break;
        }
        let dir_dirty = state.data_dir.clone();
        let pool_dirty = state.db_pool.clone();
        let acct_dirty = account.clone();
        let pw_dirty = password.clone();
        if let Ok(Ok(extra)) = tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Handle::current();
            let store = pool_dirty.get().map_err(|e| e.to_string())?;
            let eml_store = EmlStore::new(&dir_dirty).map_err(|e| e.to_string())?;
            rt.block_on(sync_account_imap_with_mode(
                &store,
                &eml_store,
                &acct_dirty,
                &pw_dirty,
                max_per_folder,
                SyncMode::IncrementalInbox,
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
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
        });
    }

    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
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
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let on_progress = |ev: SyncProgressEvent| {
            let _ = app_prog.emit("sync-progress", ev);
        };
        rt.block_on(sync_folders_imap_with_progress(
            &store,
            &eml_store,
            &acct_c,
            &password,
            max_per_folder,
            &target_ids,
            Some(&on_progress),
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())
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
        Err(err) => {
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
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
        });
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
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
        rt.block_on(sync_folder_older_messages(
            &store,
            &eml_store,
            &acct_c,
            &password,
            &fid_c,
            batch_limit,
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let unread = crate::tray_idle::compute_total_unread(&state.db_pool);
    crate::tray_idle::update_tray_tooltip(&app, unread);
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

use std::collections::HashMap;

use base64::Engine;
use chrono::Utc;
use rustyfox_core::{
    eml::{ParseEmlParams, extract_attachment_bytes, parse_eml_bytes},
    mime::sanitize_windows_filename,
    model::{Account, AccountKind, Draft, DraftAttachmentMeta, FolderRole},
};
use rustyfox_proto::{
    imap::imap_append_message,
    smtp::{OutgoingAttachment, OutgoingEmail, build_mime_message, send_email},
    sync::{SyncSummary, sync_account_imap},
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
                        .map_err(|e| format!("草稿附件 {} 解码失败: {e}", att.filename))?
                } else if let (Some(src_mid), Some(part_idx)) =
                    (att.source_message_id.as_deref(), att.source_part_index)
                {
                    let src_detail = store
                        .get_message_detail(src_mid)
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| format!("找不到源邮件 {src_mid}"))?;
                    let raw_src = eml_store
                        .read_eml(&src_detail.header.eml_rel_path)
                        .map_err(|e| e.to_string())?;
                    let (_, bytes) = extract_attachment_bytes(&raw_src, part_idx)
                        .ok_or_else(|| format!("源邮件缺少附件索引 {part_idx}"))?;
                    bytes
                } else {
                    continue;
                };
                let att_id = att
                    .id
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("da_{}", Uuid::new_v4().simple()));
                let rel = eml_store
                    .write_draft_attachment(&draft.id, &att_id, &safe_name, &bytes)
                    .map_err(|e| format!("暂存草稿附件失败: {e}"))?;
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
pub(crate) fn list_draft_attachments(
    state: State<'_, AppState>,
    draft_id: String,
) -> Result<Vec<DraftAttachmentView>, String> {
    let store = state.open_store()?;
    let eml_store = state.eml_store()?;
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
}

#[tauri::command]
pub(crate) fn list_drafts(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<Draft>, String> {
    let store = state.open_store()?;
    store
        .list_drafts(account_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn get_draft(state: State<'_, AppState>, draft_id: String) -> Result<Option<Draft>, String> {
    let store = state.open_store()?;
    store.get_draft(&draft_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn delete_draft(state: State<'_, AppState>, draft_id: String) -> Result<bool, String> {
    let store = state.open_store()?;
    store.delete_draft(&draft_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn send_email_ui(
    state: State<'_, AppState>,
    input: SendEmailInput,
) -> Result<SendEmailOutput, String> {
    if input.to.is_empty() {
        return Err("请填写至少一个收件人".into());
    }

    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    let account_id = input.account_id.clone();

    let (account, attachments) = tokio::task::spawn_blocking(move || -> Result<(Account, Vec<OutgoingAttachment>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let account = store
            .get_account(&account_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("找不到账户 {account_id}"))?;
        if !demo_mode && account.kind == AccountKind::LocalArchive {
            return Err("本地归档账户不能用于发送邮件，请选择 IMAP/SMTP 账户".into());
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
                    .map_err(|e| format!("附件 {} 解码失败: {e}", att.filename))?
            } else if let Some(ref draft_att_id) = att.draft_attachment_id {
                let meta = store
                    .get_draft_attachment(draft_att_id)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("找不到暂存草稿附件 {draft_att_id}"))?;
                eml_store
                    .read_draft_attachment(&meta.staging_rel_path)
                    .map_err(|e| format!("读取草稿附件 {} 失败: {e}", att.filename))?
            } else if let (Some(src_mid), Some(part_idx)) =
                (att.source_message_id.as_deref(), att.source_part_index)
            {
                let src_detail = store
                    .get_message_detail(src_mid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("找不到转发源邮件 {src_mid}"))?;
                let raw_src = eml_store
                    .read_eml(&src_detail.header.eml_rel_path)
                    .map_err(|e| e.to_string())?;
                let (_, bytes) = extract_attachment_bytes(&raw_src, part_idx)
                    .ok_or_else(|| format!("源邮件缺少附件索引 {part_idx}"))?;
                bytes
            } else {
                return Err(format!("附件 {} 缺少内容", att.filename));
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
    let from_header = if account.display_name.trim().is_empty()
        || account.display_name == account.email
    {
        account.email.clone()
    } else {
        format!("{} <{}>", account.display_name, account.email)
    };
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
                .map_err(|e| format!("未找到账户授权码（Windows 凭据管理器）: {e}"))?;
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

    let pool_c = state.db_pool.clone();
    let (rel_path, sent_imap_name) = tokio::task::spawn_blocking(move || -> Result<(String, String), String> {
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
        if sent_folder.display_name == "Sent" {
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
                id: msg_id_c,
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
        let mut all_rcpts = Vec::new();
        all_rcpts.extend(to_for_contacts);
        all_rcpts.extend(cc_for_contacts);
        all_rcpts.extend(bcc_for_contacts);
        let _ = store.record_contact_usage(&all_rcpts);
        if let Some(ref did) = draft_id {
            let _ = store.delete_draft(did);
        }
        Ok((rel_path, sent_folder.imap_name))
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut warning = None;
    if !demo_mode
        && account.kind == AccountKind::Imap
        && account.auto_append_sent
        && std::env::var("SMTP_HOST").is_err()
        && let Some(pw) = password_opt
        && let Err(e) =
            imap_append_message(&account, &pw, &sent_imap_name, &raw_for_append, true).await
    {
        warning = Some(format!("邮件已发送，但同步写入远端「已发送」失败：{e}"));
    }

    Ok(SendEmailOutput {
        message_id: msg_id,
        eml_rel_path: rel_path,
        mode,
        warning,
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
            .ok_or_else(|| format!("找不到账户 {account_id}"))?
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
    let _sync_guard = state.account_sync_lock(&account.id).lock_owned().await;
    let password = WindowsCredentialStore
        .get(&format!("account:{}", account.id))
        .map_err(|e| format!("未找到 IMAP 授权码: {e}"))?;
    let data_dir = state.data_dir.clone();
    let dir_after = data_dir.clone();
    let pool = state.db_pool.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        rt.block_on(sync_account_imap(&store, &eml_store, &account, &password, 100))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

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
    let opts = ImportOptions {
        merge_account_id: merge_account_id.filter(|s| !s.trim().is_empty()),
        archive_name: if archive_name.trim().is_empty() {
            "本地归档".to_string()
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
    let opts = ImportOptions {
        merge_account_id: merge_account_id.filter(|s| !s.trim().is_empty()),
        archive_name: if archive_name.trim().is_empty() {
            "本地归档".to_string()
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

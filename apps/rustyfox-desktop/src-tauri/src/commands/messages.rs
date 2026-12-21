use std::collections::HashMap;

use base64::Engine;
use rustyfox_core::{
    eml::{extract_attachment_bytes, extract_reply_to},
    html::{build_reply_quote, resolve_cid_images, sanitize_email_html},
    model::{
        Account, AccountKind, AttachmentCenterPage, FolderRole, MessageDetail, MessageHeader,
        MessageSortBy,
    },
};
use rustyfox_proto::{
    imap::{imap_delete_permanently, imap_move_messages, imap_set_flags},
    remote_img::fetch_remote_images_data_uris,
};
use rustyfox_storage::{EmlStore, SecretStore, WindowsCredentialStore};
use tauri::State;

use crate::state::{AppState, MessageListPage, RenderedMessage, RestoreFolderItem, ThreadItem};

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn search_messages(
    state: State<'_, AppState>,
    query: String,
    account_id: Option<String>,
    folder_id: Option<String>,
    special_view: Option<String>,
    sort_by: Option<String>,
    group_by_thread: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<MessageListPage, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let page_size = limit.unwrap_or(100).clamp(1, 500);
        let page_offset = offset.unwrap_or(0);
        let trimmed = query.trim();
        let sort = MessageSortBy::from_opt(sort_by.as_deref());
        let grouped = group_by_thread.unwrap_or(false);

        let is_global_view = matches!(special_view.as_deref(), Some("all" | "unread" | "starred"))
            || special_view.as_deref().is_some_and(|v| v.starts_with("label:"));

        let effective_account = if is_global_view || !trimmed.is_empty() {
            None
        } else {
            account_id.as_deref().filter(|s| !s.is_empty())
        };
        let effective_folder = if is_global_view {
            None
        } else {
            folder_id.as_deref().filter(|s| !s.is_empty())
        };

        let effective_query: String = if !trimmed.is_empty() {
            trimmed.to_string()
        } else if let Some(ref view) = special_view {
            if let Some(label_name) = view.strip_prefix("label:") {
                if label_name.contains(' ') {
                    format!("label:\"{label_name}\"")
                } else {
                    format!("label:{label_name}")
                }
            } else {
                match view.as_str() {
                    "starred" => "is:starred".to_string(),
                    "unread" => "is:unread".to_string(),
                    _ => String::new(),
                }
            }
        } else {
            String::new()
        };

        if grouped {
            let (threads, total) = store
                .search_threads_page(
                    &effective_query,
                    effective_account,
                    effective_folder,
                    sort,
                    page_size,
                    page_offset,
                )
                .map_err(|e| e.to_string())?;
            let items: Vec<MessageHeader> = threads.iter().map(|t| t.latest_message.clone()).collect();
            let has_more = page_offset.saturating_add(threads.len()) < total;
            return Ok(MessageListPage {
                items,
                threads,
                total,
                offset: page_offset,
                has_more,
            });
        }

        let (items, total) = store
            .search_messages_page_sorted(
                &effective_query,
                effective_account,
                effective_folder,
                sort,
                page_size,
                page_offset,
            )
            .map_err(|e| e.to_string())?;

        let has_more = page_offset.saturating_add(items.len()) < total;
        Ok(MessageListPage {
            items,
            threads: Vec::new(),
            total,
            offset: page_offset,
            has_more,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn list_thread_headers(
    state: State<'_, AppState>,
    thread_id: String,
) -> Result<Vec<MessageHeader>, String> {
    let store = state.open_store()?;
    store
        .list_thread_headers(&thread_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn list_attachments_center(
    state: State<'_, AppState>,
    query: Option<String>,
    kind: Option<String>,
    account_id: Option<String>,
    sort_by: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<AttachmentCenterPage, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let page_size = limit.unwrap_or(100).clamp(1, 500);
        let page_offset = offset.unwrap_or(0);
        store
            .list_attachments_center(
                query.as_deref().unwrap_or(""),
                kind.as_deref(),
                account_id.as_deref(),
                sort_by.as_deref(),
                page_size,
                page_offset,
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn render_html_with_cids(
    eml_store: Option<&EmlStore>,
    detail: &MessageDetail,
    raw_eml_opt: Option<&[u8]>,
) -> Option<String> {
    let sanitized = detail.html_body.as_deref().map(sanitize_email_html)?;
    let has_cids = detail
        .attachments
        .iter()
        .any(|a| a.content_id.is_some());
    if !has_cids {
        return Some(sanitized);
    }

    let owned_raw;
    let raw_bytes = match raw_eml_opt {
        Some(r) => r,
        None => {
            let store = eml_store?;
            owned_raw = store.read_eml(&detail.header.eml_rel_path).ok()?;
            &owned_raw
        }
    };

    const MAX_CID_PART_BYTES: usize = 5 * 1024 * 1024;
    const MAX_CID_TOTAL_BYTES: usize = 15 * 1024 * 1024;
    let mut total_bytes = 0usize;
    let mut cid_map = HashMap::new();
    for att in &detail.attachments {
        let Some(ref cid) = att.content_id else {
            continue;
        };
        if att.size_bytes as usize > MAX_CID_PART_BYTES {
            continue;
        }
        if let Some((_, bytes)) = extract_attachment_bytes(raw_bytes, att.part_index) {
            if bytes.len() > MAX_CID_PART_BYTES
                || total_bytes.saturating_add(bytes.len()) > MAX_CID_TOTAL_BYTES
            {
                continue;
            }
            total_bytes += bytes.len();
            let ct = if att.content_type.starts_with("image/") {
                att.content_type.as_str()
            } else {
                "application/octet-stream"
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            cid_map.insert(cid.clone(), format!("data:{ct};base64,{b64}"));
        }
    }
    Some(resolve_cid_images(&sanitized, &cid_map))
}

#[tauri::command]
pub(crate) async fn get_message_detail(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<RenderedMessage>, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).ok();
        let Some(detail) = store
            .get_message_detail(&message_id)
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };

        let raw_main = eml_store
            .as_ref()
            .and_then(|es| es.read_eml(&detail.header.eml_rel_path).ok());
        let reply_to = raw_main.as_deref().and_then(extract_reply_to);

        let labels_map = store
            .get_labels_for_messages(std::slice::from_ref(&detail.header.id))
            .map_err(|e| e.to_string())?;
        let labels = labels_map.get(&detail.header.id).cloned().unwrap_or_default();

        let sanitized_html = render_html_with_cids(eml_store.as_ref(), &detail, raw_main.as_deref());
        let raw_thread = store
            .get_thread_messages(&detail.header.thread_id)
            .map_err(|e| e.to_string())?;
        let thread = raw_thread
            .into_iter()
            .map(|item| {
                let html = if item.header.id == detail.header.id {
                    sanitized_html.clone()
                } else {
                    render_html_with_cids(eml_store.as_ref(), &item, None)
                };
                ThreadItem {
                    header: item.header,
                    text_body: item.text_body,
                    sanitized_html: html,
                    attachments: item.attachments,
                }
            })
            .collect();

        Ok(Some(RenderedMessage {
            header: detail.header,
            text_body: detail.text_body,
            sanitized_html,
            attachments: detail.attachments,
            labels,
            thread,
            reply_to,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn get_message_raw_source(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<tauri::ipc::Response, String> {
    const MAX_RAW_SOURCE_BYTES: usize = 2 * 1024 * 1024;
    let data_dir = state.data_dir.clone();
    let pool = state.db_pool.clone();
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&message_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("message not found: {message_id}"))?;
        let raw = eml_store
            .read_eml(&detail.header.eml_rel_path)
            .map_err(|e| e.to_string())?;
        if raw.len() > MAX_RAW_SOURCE_BYTES {
            let mut end = MAX_RAW_SOURCE_BYTES;
            while end > 0 && (raw[end] & 0b1100_0000) == 0b1000_0000 {
                end -= 1;
            }
            let mut out = String::from_utf8_lossy(&raw[..end]).into_owned();
            out.push_str("\n\n--- [已截断：原始邮件超过 2 MB，仅显示前 2 MB 内容] ---");
            Ok(out.into_bytes())
        } else {
            Ok(String::from_utf8_lossy(&raw).into_owned().into_bytes())
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub(crate) async fn set_message_flags(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    is_read: Option<bool>,
    is_starred: Option<bool>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    // Phase A: capture IMAP UIDs & folder names, then update SQLite synchronously.
    type ImapFlagGroup = (Account, String, Vec<u32>);
    let (updated, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapFlagGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut updated = 0usize;
        let mut grouped: HashMap<(String, String), (Account, String, Vec<u32>)> = HashMap::new();

        for id in &message_ids {
            if !demo_mode
                && let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())?
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(folder) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
            {
                let key = (acct.id.clone(), folder.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, folder.imap_name, Vec::new()))
                    .2
                    .push(uid);
            }
            if store
                .set_message_flags(id, is_read, is_starred)
                .map_err(|e| e.to_string())?
            {
                updated += 1;
            }
        }
        Ok((updated, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Phase B: write back to IMAP without holding SQLite, queuing failed ops for next sync.
    if !demo_mode {
        for (acct, folder_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_set_flags(&acct, &pw, &folder_imap, &uids, is_read, is_starred).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let payload = serde_json::json!({ "is_read": is_read, "is_starred": is_starred }).to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "set_flags",
                                &folder_imap,
                                None,
                                uid,
                                &payload,
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(updated)
}

#[tauri::command]
pub(crate) async fn move_messages_to_role(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_role: String,
) -> Result<usize, String> {
    let (imap_name, display_name, role) = match target_role.as_str() {
        "archive" => ("Archive", "归档", FolderRole::Archive),
        "trash" => ("Trash", "已删除", FolderRole::Trash),
        "junk" => ("Junk", "垃圾邮件", FolderRole::Junk),
        "inbox" => ("INBOX", "收件箱", FolderRole::Inbox),
        other => return Err(format!("不支持的目标角色: {other}")),
    };
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    type ImapMoveGroup = (Account, String, String, Vec<u32>);
    let (moved, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut moved = 0usize;
        let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

        for id in &message_ids {
            let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())? else {
                continue;
            };
            let mut target = match store
                .find_folder_by_role(&detail.header.account_id, role)
                .map_err(|e| e.to_string())?
            {
                Some(f) => f,
                None => store
                    .get_or_create_folder(&detail.header.account_id, imap_name, role)
                    .map_err(|e| e.to_string())?,
            };
            if target.display_name == imap_name && display_name != imap_name {
                target.display_name = display_name.to_string();
                let _ = store.upsert_folder(&target);
            }
            if !demo_mode
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(src_fld) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
                && src_fld.imap_name != target.imap_name
            {
                let key = (acct.id.clone(), src_fld.imap_name.clone(), target.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, src_fld.imap_name, target.imap_name.clone(), Vec::new()))
                    .3
                    .push(uid);
            }
            if store
                .move_message_to_folder(id, &target.id)
                .map_err(|e| e.to_string())?
            {
                moved += 1;
            }
        }
        Ok((moved, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_move_messages(&acct, &pw, &src_imap, &dst_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "move",
                                &src_imap,
                                Some(&dst_imap),
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(moved)
}

#[tauri::command]
pub(crate) async fn restore_messages_to_folders(
    state: State<'_, AppState>,
    items: Vec<RestoreFolderItem>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    type ImapMoveGroup = (Account, String, String, Vec<u32>);

    let (restored, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut restored = 0usize;
        let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

        for item in items {
            let Some(detail) = store
                .get_message_detail(&item.message_id)
                .map_err(|e| e.to_string())?
            else {
                continue;
            };
            let Some(target) = store.get_folder(&item.folder_id).map_err(|e| e.to_string())? else {
                continue;
            };
            if target.account_id != detail.header.account_id {
                continue;
            }
            if !demo_mode
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(src_fld) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
                && src_fld.imap_name != target.imap_name
            {
                let key = (acct.id.clone(), src_fld.imap_name.clone(), target.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, src_fld.imap_name, target.imap_name.clone(), Vec::new()))
                    .3
                    .push(uid);
            }
            if store
                .move_message_to_folder(&item.message_id, &item.folder_id)
                .map_err(|e| e.to_string())?
            {
                restored += 1;
            }
        }
        Ok((restored, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_move_messages(&acct, &pw, &src_imap, &dst_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "move",
                                &src_imap,
                                Some(&dst_imap),
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(restored)
}

#[tauri::command]
pub(crate) async fn delete_messages_permanently(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    type ImapDelGroup = (Account, String, Vec<u32>);
    let (deleted, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapDelGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        let mut grouped: HashMap<(String, String), ImapDelGroup> = HashMap::new();

        for id in &message_ids {
            if !demo_mode
                && let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())?
                && let Some(uid) = detail.header.imap_uid
                && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                && acct.kind == AccountKind::Imap
                && let Some(fld) = store.get_folder(&detail.header.folder_id).map_err(|e| e.to_string())?
            {
                let key = (acct.id.clone(), fld.imap_name.clone());
                grouped
                    .entry(key)
                    .or_insert_with(|| (acct, fld.imap_name, Vec::new()))
                    .2
                    .push(uid);
            }
            if store
                .delete_message_permanently(id)
                .map_err(|e| e.to_string())?
            {
                deleted += 1;
            }
        }
        Ok((deleted, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, folder_imap, uids) in groups {
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            if pw.is_empty() {
                continue;
            }
            if let Err(err) = imap_delete_permanently(&acct, &pw, &folder_imap, &uids).await {
                let pool = state.db_pool.clone();
                let err_str = err.to_string();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(store) = pool.get() {
                        for uid in uids {
                            let _ = store.enqueue_imap_op(
                                &acct.id,
                                "delete_permanent",
                                &folder_imap,
                                None,
                                uid,
                                "{}",
                                &err_str,
                            );
                        }
                    }
                })
                .await;
            }
        }
    }

    Ok(deleted)
}

#[tauri::command]
pub(crate) async fn fetch_remote_images(urls: Vec<String>) -> Result<HashMap<String, String>, String> {
    Ok(fetch_remote_images_data_uris(urls, 4).await)
}

#[tauri::command]
pub(crate) fn list_trusted_remote_senders(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let store = state.open_store()?;
    store
        .list_trusted_remote_senders()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn trust_remote_sender(
    state: State<'_, AppState>,
    sender_addr: String,
) -> Result<Vec<String>, String> {
    let store = state.open_store()?;
    store
        .trust_remote_sender(&sender_addr)
        .map_err(|e| e.to_string())?;
    store
        .list_trusted_remote_senders()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn untrust_remote_sender(
    state: State<'_, AppState>,
    sender_addr: String,
) -> Result<Vec<String>, String> {
    let store = state.open_store()?;
    store
        .untrust_remote_sender(&sender_addr)
        .map_err(|e| e.to_string())?;
    store
        .list_trusted_remote_senders()
        .map_err(|e| e.to_string())
}


#[tauri::command]
pub(crate) async fn export_message_eml(
    state: State<'_, AppState>,
    message_id: String,
    dest_path: String,
) -> Result<String, String> {
    let approved_dest = state.take_approved_write_path(&dest_path)?;
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&message_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "找不到该邮件".to_string())?;
        let raw = rustyfox_storage::EmlStore::new(&data_dir)
            .map_err(|e| e.to_string())?
            .read_eml(&detail.header.eml_rel_path)
            .map_err(|e| format!("读取 .eml 文件失败: {e}"))?;
        let saved = crate::commands::attachments::write_bytes_with_motw(&approved_dest, &raw)?;
        Ok(saved.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn escape_plain_text_as_html(text: &str) -> String {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    format!("<p>{}</p>", escaped.replace("\r\n", "\n").replace('\n', "<br/>"))
}

#[tauri::command]
pub(crate) fn build_reply_quote_ui(
    chinese_locale: bool,
    from: String,
    date_display: String,
    to: String,
    subject: String,
    original_html: Option<String>,
    original_text: String,
) -> String {
    let safe_body = match original_html {
        Some(ref html) if !html.trim().is_empty() => sanitize_email_html(html),
        _ => escape_plain_text_as_html(&original_text),
    };
    build_reply_quote(
        chinese_locale,
        &from,
        &date_display,
        &to,
        &subject,
        &safe_body,
    )
}

use std::collections::HashMap;

use base64::Engine;
use rustyfox_core::{
    calendar::{
        MAX_ICS_BYTES, extract_calendar_from_eml, is_calendar_attachment_meta,
        normalize_calendar_open_filename, parse_ics_bytes,
    },
    eml::{
        ParseEmlParams, extract_attachments_by_indices, extract_one_click_unsubscribe_url,
        extract_reply_to, parse_eml_bytes,
    },
    html::{build_reply_quote, percent_decode_cid, resolve_cid_images, sanitize_email_html},
    model::{
        Account, AccountKind, AttachmentCenterPage, AttachmentMeta, FolderRole, MessageDetail,
        MessageHeader, MessageSortBy, MessageSyncState, ResetRoleOverride, SenderAuthStatus,
    },
    otp::detect_auth_info,
    search::{
        ParsedSearchQueryResult, SavedSearch, SearchFilterDraft, SearchLocalCoverage,
        format_search_query as core_format_search_query,
        parse_search_query as core_parse_search_query,
    },
};
use rustyfox_proto::{
    imap::{
        MAX_PENDING_IMAP_OP_ATTEMPTS, MoveAndResolveOutcome, imap_delete_permanently,
        imap_move_messages_and_resolve_uids_with_ensure, imap_set_flags,
    },
    remote_img::fetch_remote_images_data_uris,
    sync::hydrate_message_from_imap_cancellable,
    unsubscribe::{extract_https_domain, send_one_click_unsubscribe},
};
use rustyfox_storage::{
    EmlStore, RolledBackMoveOp, WindowsCredentialStore, eml_store::safe_id_dir_segment,
};
use tauri::{Emitter, State};

use crate::state::{
    AppState, BulkQueryActionResult, CalendarInviteCardState, MessageListPage, RenderedMessage,
    RestoreFolderItem, ThreadItem, UnsubscribeInfo, UnsubscribeResult,
};

fn local_today_bounds_ts() -> Option<(i64, i64)> {
    use chrono::TimeZone;
    let now_local = chrono::Local::now();
    let today = now_local.date_naive();
    let start_naive = today.and_hms_opt(0, 0, 0)?;
    let next_naive = today.succ_opt()?.and_hms_opt(0, 0, 0)?;
    let offset_secs = i64::from(now_local.offset().local_minus_utc());
    let start_ts = match chrono::Local.from_local_datetime(&start_naive) {
        chrono::LocalResult::Single(dt) => dt.timestamp(),
        chrono::LocalResult::Ambiguous(a, _) => a.timestamp(),
        chrono::LocalResult::None => {
            chrono::Utc.from_utc_datetime(&start_naive).timestamp() - offset_secs
        }
    };
    let end_ts = match chrono::Local.from_local_datetime(&next_naive) {
        chrono::LocalResult::Single(dt) => dt.timestamp(),
        chrono::LocalResult::Ambiguous(a, _) => a.timestamp(),
        chrono::LocalResult::None => {
            chrono::Utc.from_utc_datetime(&next_naive).timestamp() - offset_secs
        }
    } - 1;
    Some((start_ts, end_ts))
}

pub(crate) struct ResolvedSearchScope {
    pub(crate) effective_query: String,
    pub(crate) effective_account: Option<String>,
    pub(crate) effective_folder: Option<String>,
    pub(crate) effective_folder_role: Option<String>,
    pub(crate) min_date_ts: Option<i64>,
    pub(crate) max_date_ts: Option<i64>,
}

pub(crate) fn resolve_search_scope(
    query: &str,
    account_id: Option<&str>,
    folder_id: Option<&str>,
    special_view: Option<&str>,
) -> ResolvedSearchScope {
    let trimmed = query.trim();
    let is_global_view = matches!(
        special_view,
        Some("unified_inbox" | "all" | "unread" | "starred" | "has_attachment" | "today")
    ) || special_view.is_some_and(|v| v.starts_with("label:"));

    let effective_account = if is_global_view {
        None
    } else {
        account_id.filter(|s| !s.is_empty()).map(str::to_string)
    };
    let effective_folder = if is_global_view {
        None
    } else {
        folder_id.filter(|s| !s.is_empty()).map(str::to_string)
    };
    let effective_folder_role = if special_view == Some("unified_inbox") {
        Some("inbox".to_string())
    } else {
        None
    };

    let (min_date_ts, max_date_ts) = if special_view == Some("today") {
        match local_today_bounds_ts() {
            Some((lo, hi)) => (Some(lo), Some(hi)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    let view_prefix: String = if let Some(view) = special_view {
        if let Some(label_name) = view.strip_prefix("label:") {
            if label_name.contains(' ') {
                format!("label:\"{label_name}\"")
            } else {
                format!("label:{label_name}")
            }
        } else {
            match view {
                "starred" => "is:starred".to_string(),
                "unread" => "is:unread".to_string(),
                "has_attachment" => "has:attachment".to_string(),
                _ => String::new(),
            }
        }
    } else {
        String::new()
    };

    let effective_query: String = match (view_prefix.is_empty(), trimmed.is_empty()) {
        (true, true) => String::new(),
        (true, false) => trimmed.to_string(),
        (false, true) => view_prefix,
        (false, false) => format!("{view_prefix} {trimmed}"),
    };

    ResolvedSearchScope {
        effective_query,
        effective_account,
        effective_folder,
        effective_folder_role,
        min_date_ts,
        max_date_ts,
    }
}

#[tauri::command]
pub(crate) fn parse_search_query(query: String) -> ParsedSearchQueryResult {
    let parsed = core_parse_search_query(&query);
    ParsedSearchQueryResult {
        draft: parsed.to_filter_draft(),
        warnings: parsed.warnings,
        has_blocking_error: parsed.has_blocking_error,
    }
}

#[tauri::command]
pub(crate) fn format_search_query(draft: SearchFilterDraft) -> String {
    core_format_search_query(&draft)
}

#[tauri::command]
pub(crate) async fn get_search_local_coverage(
    state: State<'_, AppState>,
    account_id: Option<String>,
    folder_id: Option<String>,
    special_view: Option<String>,
) -> Result<SearchLocalCoverage, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let scope = resolve_search_scope(
            "",
            account_id.as_deref(),
            folder_id.as_deref(),
            special_view.as_deref(),
        );
        store
            .get_search_local_coverage(
                scope.effective_account.as_deref(),
                scope.effective_folder.as_deref(),
                scope.effective_folder_role.as_deref(),
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_saved_searches(
    state: State<'_, AppState>,
) -> Result<Vec<SavedSearch>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.list_saved_searches().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn save_search_preset(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    query: String,
    account_id: Option<String>,
    folder_id: Option<String>,
) -> Result<SavedSearch, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .upsert_saved_search(
                id.as_deref(),
                &name,
                &query,
                account_id.as_deref(),
                folder_id.as_deref(),
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn rename_saved_search(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<Option<SavedSearch>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .rename_saved_search(&id, &name)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn delete_saved_search(
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store.delete_saved_search(&id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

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
        let sort = MessageSortBy::from_opt(sort_by.as_deref());
        let grouped = group_by_thread.unwrap_or(false);
        let scope = resolve_search_scope(
            &query,
            account_id.as_deref(),
            folder_id.as_deref(),
            special_view.as_deref(),
        );
        let has_user_query = !query.trim().is_empty();
        let warnings = if has_user_query {
            core_parse_search_query(&query).warnings
        } else {
            Vec::new()
        };
        let local_coverage = if has_user_query {
            Some(
                store
                    .get_search_local_coverage(
                        scope.effective_account.as_deref(),
                        scope.effective_folder.as_deref(),
                        scope.effective_folder_role.as_deref(),
                    )
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };

        if grouped {
            let (threads, total) = store
                .search_threads_page_scoped(
                    &scope.effective_query,
                    scope.effective_account.as_deref(),
                    scope.effective_folder.as_deref(),
                    scope.effective_folder_role.as_deref(),
                    sort,
                    scope.min_date_ts,
                    scope.max_date_ts,
                    page_size,
                    page_offset,
                )
                .map_err(|e| e.to_string())?;
            let thread_match_contexts = if has_user_query {
                store
                    .compute_match_contexts_for_threads(
                        &query,
                        scope.effective_account.as_deref(),
                        scope.effective_folder.as_deref(),
                        scope.effective_folder_role.as_deref(),
                        scope.min_date_ts,
                        scope.max_date_ts,
                        &threads,
                    )
                    .map_err(|e| e.to_string())?
            } else {
                HashMap::new()
            };
            let items: Vec<MessageHeader> = threads.iter().map(|t| t.latest_message.clone()).collect();
            let has_more = page_offset.saturating_add(threads.len()) < total;
            return Ok(MessageListPage {
                items,
                threads,
                total,
                offset: page_offset,
                has_more,
                warnings,
                match_contexts: HashMap::new(),
                thread_match_contexts,
                local_coverage,
            });
        }

        let (items, total) = store
            .search_messages_page_scoped(
                &scope.effective_query,
                scope.effective_account.as_deref(),
                scope.effective_folder.as_deref(),
                scope.effective_folder_role.as_deref(),
                sort,
                scope.min_date_ts,
                scope.max_date_ts,
                page_size,
                page_offset,
            )
            .map_err(|e| e.to_string())?;
        let match_contexts = if has_user_query {
            store
                .compute_match_contexts_for_messages(&query, &items)
                .map_err(|e| e.to_string())?
        } else {
            HashMap::new()
        };

        let has_more = page_offset.saturating_add(items.len()) < total;
        Ok(MessageListPage {
            items,
            threads: Vec::new(),
            total,
            offset: page_offset,
            has_more,
            warnings,
            match_contexts,
            thread_match_contexts: HashMap::new(),
            local_coverage,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn list_thread_headers(
    state: State<'_, AppState>,
    thread_id: String,
    account_id: Option<String>,
) -> Result<Vec<MessageHeader>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        if let Some(aid) = account_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            store
                .list_thread_headers_in_account(aid, &thread_id)
                .map_err(|e| e.to_string())
        } else {
            store
                .list_thread_headers(&thread_id)
                .map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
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

fn infer_safe_inline_image_mime(att_ct: &str, filename: &str, bytes: &[u8]) -> &'static str {
    let ct_lower = att_ct.to_ascii_lowercase();
    if ct_lower == "image/png" {
        return "image/png";
    }
    if ct_lower == "image/jpeg" || ct_lower == "image/jpg" {
        return "image/jpeg";
    }
    if ct_lower == "image/gif" {
        return "image/gif";
    }
    if ct_lower == "image/webp" {
        return "image/webp";
    }
    if ct_lower == "image/bmp" {
        return "image/bmp";
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    let lower_name = filename.to_ascii_lowercase();
    if lower_name.ends_with(".png") {
        "image/png"
    } else if lower_name.ends_with(".jpg") || lower_name.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower_name.ends_with(".gif") {
        "image/gif"
    } else if lower_name.ends_with(".webp") {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

fn clean_cid_token(raw: &str) -> String {
    raw.trim().trim_matches(['<', '>']).trim().to_ascii_lowercase()
}

pub(crate) fn render_html_and_visible_attachments(
    eml_store: Option<&EmlStore>,
    detail: &MessageDetail,
    raw_eml_opt: Option<&[u8]>,
) -> (Option<String>, Vec<AttachmentMeta>) {
    let raw_html_opt = detail.html_body.as_deref();
    let Some(raw_html) = raw_html_opt else {
        let visible = detail
            .attachments
            .iter()
            .filter(|att| !att.is_hidden_inline(None, detail.header.sync_state))
            .cloned()
            .collect();
        return (None, visible);
    };
    let sanitized = sanitize_email_html(raw_html);
    if sanitized.trim().is_empty() {
        let visible = detail
            .attachments
            .iter()
            .filter(|att| !att.is_hidden_inline(None, detail.header.sync_state))
            .cloned()
            .collect();
        return (None, visible);
    }
    let has_cids = detail.attachments.iter().any(|a| a.content_id.is_some());
    if !has_cids {
        let visible = detail
            .attachments
            .iter()
            .filter(|att| !att.is_hidden_inline(Some(raw_html), detail.header.sync_state))
            .cloned()
            .collect();
        return (Some(sanitized), visible);
    }

    let owned_raw = match raw_eml_opt {
        Some(_) => None,
        None if !detail.header.eml_rel_path.is_empty() => {
            eml_store.and_then(|store| store.read_eml(&detail.header.eml_rel_path).ok())
        }
        None => None,
    };
    let raw_bytes_opt = raw_eml_opt.or(owned_raw.as_deref());

    let sanitized_lower = sanitized.to_ascii_lowercase();
    let mut inlined_part_indices = std::collections::HashSet::new();

    let resolved = if let Some(raw_bytes) = raw_bytes_opt {
        const MAX_CID_PART_BYTES: usize = 5 * 1024 * 1024;
        const MAX_CID_TOTAL_BYTES: usize = 15 * 1024 * 1024;
        let candidate_indices: Vec<usize> = detail
            .attachments
            .iter()
            .filter(|att| {
                att.content_id.as_deref().is_some_and(|c| !clean_cid_token(c).is_empty())
                    && (att.size_bytes as usize) <= MAX_CID_PART_BYTES
            })
            .map(|att| att.part_index)
            .collect();
        let extracted = extract_attachments_by_indices(raw_bytes, &candidate_indices);

        let mut total_bytes = 0usize;
        let mut cid_map = HashMap::new();
        for att in &detail.attachments {
            let Some(ref cid) = att.content_id else {
                continue;
            };
            if clean_cid_token(cid).is_empty() {
                continue;
            }
            if att.size_bytes as usize > MAX_CID_PART_BYTES {
                continue;
            }
            if let Some(bytes) = extracted.get(&att.part_index) {
                if bytes.len() > MAX_CID_PART_BYTES
                    || total_bytes.saturating_add(bytes.len()) > MAX_CID_TOTAL_BYTES
                {
                    continue;
                }
                total_bytes += bytes.len();
                let ct = infer_safe_inline_image_mime(&att.content_type, &att.filename, bytes);
                let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                cid_map.insert(cid.clone(), format!("data:{ct};base64,{b64}"));
            }
        }
        let out = resolve_cid_images(&sanitized, &cid_map);
        let out_lower = out.to_ascii_lowercase();
        for att in &detail.attachments {
            let Some(ref raw_cid) = att.content_id else {
                continue;
            };
            if !cid_map.contains_key(raw_cid) {
                continue;
            }
            let clean = clean_cid_token(raw_cid);
            if clean.is_empty() {
                continue;
            }
            let decoded = percent_decode_cid(&clean);
            let replaced = [clean.as_str(), decoded.as_str()].iter().any(|token| {
                let needle = format!("cid:{token}");
                sanitized_lower.contains(&needle) && !out_lower.contains(&needle)
            });
            if replaced {
                inlined_part_indices.insert(att.part_index);
            }
        }
        out
    } else {
        sanitized
    };

    let visible_attachments = detail
        .attachments
        .iter()
        .filter(|att| {
            !inlined_part_indices.contains(&att.part_index)
                && !att.is_hidden_inline(Some(raw_html), detail.header.sync_state)
        })
        .cloned()
        .collect();

    (Some(resolved), visible_attachments)
}

fn load_known_contacts_and_accounts(
    store: &rustyfox_storage::StorageStore,
) -> (Vec<String>, Vec<String>) {
    let known_contacts: Vec<String> = store
        .list_contacts(None, None)
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.email)
        .collect();
    let own_accounts: Vec<String> = store
        .list_accounts()
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.email)
        .collect();
    (known_contacts, own_accounts)
}

pub(crate) fn calendar_action_blocks(
    store: &rustyfox_storage::StorageStore,
    header: &MessageHeader,
) -> (bool, bool) {
    let blocked_auth_failed = header.sender_auth == SenderAuthStatus::Fail;
    let blocked_junk_folder = store
        .get_folder(&header.folder_id)
        .ok()
        .flatten()
        .and_then(|f| store.effective_folder_role(&f).ok())
        == Some(FolderRole::Junk);
    (blocked_auth_failed, blocked_junk_folder)
}

pub(crate) fn build_ready_calendar_state(
    store: &rustyfox_storage::StorageStore,
    header: &MessageHeader,
    mut event: rustyfox_core::calendar::CalendarEvent,
) -> CalendarInviteCardState {
    let _ = store.upsert_message_calendar_event(
        &header.id,
        &header.account_id,
        &header.from_addr,
        &event,
    );
    event.superseded_by = store
        .find_superseding_calendar_event(
            &header.account_id,
            &header.id,
            &header.from_addr,
            &event,
        )
        .ok()
        .flatten();
    let (blocked_auth_failed, blocked_junk_folder) = calendar_action_blocks(store, header);
    CalendarInviteCardState::Ready {
        event: Box::new(event),
        blocked_auth_failed,
        blocked_junk_folder,
    }
}

fn resolve_calendar_invite_card_sync(
    store: &rustyfox_storage::StorageStore,
    eml_store: Option<&EmlStore>,
    detail: &MessageDetail,
    raw_eml: Option<&[u8]>,
) -> Option<CalendarInviteCardState> {
    if detail.header.sync_state == MessageSyncState::HeadersOnly {
        return None;
    }

    if let Some(raw) = raw_eml {
        let ev = extract_calendar_from_eml(raw)?;
        return Some(build_ready_calendar_state(store, &detail.header, ev));
    }

    if detail.header.sync_state == MessageSyncState::BodyOnly
        && let Some(cal_att) = detail
            .attachments
            .iter()
            .find(|a| is_calendar_attachment_meta(a))
    {
        let open_name = normalize_calendar_open_filename(Some(&cal_att.filename));
        // If we already fetched and cached this calendar section on disk, parse locally with zero network.
        if let Some(es) = eml_store {
            let cached_path = es
                .data_root()
                .join("AttachmentCache")
                .join(safe_id_dir_segment(&detail.header.id))
                .join(format!("cal_p{}", cal_att.part_index))
                .join(&open_name);
            if let Ok(meta) = std::fs::metadata(&cached_path)
                && meta.is_file()
            {
                if meta.len() as usize > MAX_ICS_BYTES {
                    return None;
                }
                if let Ok(bytes) = std::fs::read(&cached_path) {
                    let ev = parse_ics_bytes(
                        &bytes,
                        None,
                        None,
                        Some(&open_name),
                        Some(cal_att.part_index),
                    )?;
                    return Some(build_ready_calendar_state(store, &detail.header, ev));
                }
            }
        }
        return Some(CalendarInviteCardState::PendingFetch {
            part_index: cal_att.part_index,
            filename: open_name,
        });
    }

    None
}

pub(crate) fn build_thread_item_sync(
    store: &rustyfox_storage::StorageStore,
    eml_store: Option<&EmlStore>,
    message_id: &str,
) -> Result<Option<ThreadItem>, String> {
    let Some(detail) = store
        .get_message_detail(message_id)
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let raw_item = (!detail.header.eml_rel_path.is_empty())
        .then(|| {
            eml_store.and_then(|es| es.read_eml(&detail.header.eml_rel_path).ok())
        })
        .flatten();
    let reply_to = raw_item.as_deref().and_then(extract_reply_to);
    let (known_contacts, own_accounts) = load_known_contacts_and_accounts(store);
    let warnings = rustyfox_core::sender_warnings::evaluate_incoming_warnings(
        detail.header.from_name.as_deref(),
        &detail.header.from_addr,
        reply_to.as_deref(),
        detail.header.sender_auth,
        &known_contacts,
        &own_accounts,
    );
    let calendar_invite =
        resolve_calendar_invite_card_sync(store, eml_store, &detail, raw_item.as_deref());
    let (sanitized_html, visible_attachments) =
        render_html_and_visible_attachments(eml_store, &detail, raw_item.as_deref());
    Ok(Some(ThreadItem {
        header: detail.header,
        text_body: detail.text_body,
        sanitized_html,
        attachments: visible_attachments,
        body_loaded: true,
        reply_to,
        warnings,
        calendar_invite,
    }))
}

pub(crate) fn build_rendered_message_sync(
    store: &rustyfox_storage::StorageStore,
    eml_store: Option<&EmlStore>,
    message_id: &str,
) -> Result<Option<RenderedMessage>, String> {
    let Some(detail) = store.get_message_detail(message_id).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let raw_main = (!detail.header.eml_rel_path.is_empty())
        .then(|| {
            eml_store
                .as_ref()
                .and_then(|es| es.read_eml(&detail.header.eml_rel_path).ok())
        })
        .flatten();
    let reply_to = raw_main.as_deref().and_then(extract_reply_to);
    let one_click_unsubscribe_url = raw_main
        .as_deref()
        .and_then(extract_one_click_unsubscribe_url)
        .filter(|u| extract_https_domain(u).is_some());
    let detected = detect_auth_info(
        &detail.header.subject,
        &detail.text_body,
        detail.html_body.as_deref(),
    );
    let auth_info = (detected.otp_code.is_some() || detected.magic_link.is_some()).then_some(detected);

    let labels_map = store
        .get_labels_for_messages(std::slice::from_ref(&detail.header.id))
        .map_err(|e| e.to_string())?;
    let labels = labels_map.get(&detail.header.id).cloned().unwrap_or_default();

    let (known_contacts, own_accounts) = load_known_contacts_and_accounts(store);
    let warnings = rustyfox_core::sender_warnings::evaluate_incoming_warnings(
        detail.header.from_name.as_deref(),
        &detail.header.from_addr,
        reply_to.as_deref(),
        detail.header.sender_auth,
        &known_contacts,
        &own_accounts,
    );

    let calendar_invite =
        resolve_calendar_invite_card_sync(store, eml_store, &detail, raw_main.as_deref());
    let (sanitized_html, visible_attachments) =
        render_html_and_visible_attachments(eml_store, &detail, raw_main.as_deref());
    let headers = store
        .list_thread_headers_in_account(&detail.header.account_id, &detail.header.thread_id)
        .map_err(|e| e.to_string())?;
    let thread = if headers.is_empty() {
        vec![ThreadItem {
            header: detail.header.clone(),
            text_body: detail.text_body.clone(),
            sanitized_html: sanitized_html.clone(),
            attachments: visible_attachments.clone(),
            body_loaded: true,
            reply_to: reply_to.clone(),
            warnings: warnings.clone(),
            calendar_invite: calendar_invite.clone(),
        }]
    } else {
        headers
            .into_iter()
            .map(|header| {
                if header.id == detail.header.id {
                    ThreadItem {
                        header,
                        text_body: detail.text_body.clone(),
                        sanitized_html: sanitized_html.clone(),
                        attachments: visible_attachments.clone(),
                        body_loaded: true,
                        reply_to: reply_to.clone(),
                        warnings: warnings.clone(),
                        calendar_invite: calendar_invite.clone(),
                    }
                } else {
                    let item_warnings = rustyfox_core::sender_warnings::evaluate_incoming_warnings(
                        header.from_name.as_deref(),
                        &header.from_addr,
                        None,
                        header.sender_auth,
                        &known_contacts,
                        &own_accounts,
                    );
                    ThreadItem {
                        header,
                        text_body: String::new(),
                        sanitized_html: None,
                        attachments: Vec::new(),
                        body_loaded: false,
                        reply_to: None,
                        warnings: item_warnings,
                        calendar_invite: None,
                    }
                }
            })
            .collect()
    };

    Ok(Some(RenderedMessage {
        header: detail.header,
        text_body: detail.text_body,
        sanitized_html,
        attachments: visible_attachments,
        labels,
        thread,
        reply_to,
        one_click_unsubscribe_url,
        auth_info,
        warnings,
        calendar_invite,
    }))
}

#[tauri::command]
pub(crate) async fn get_message_unsubscribe_info(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<UnsubscribeInfo>, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let Some(detail) = store.get_message_detail(&message_id).map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        if detail.header.eml_rel_path.is_empty() {
            return Ok(None);
        }
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let Ok(raw) = eml_store.read_eml(&detail.header.eml_rel_path) else {
            return Ok(None);
        };
        let Some(url) = extract_one_click_unsubscribe_url(&raw) else {
            return Ok(None);
        };
        let Some(domain) = extract_https_domain(&url) else {
            return Ok(None);
        };
        Ok(Some(UnsubscribeInfo { url, domain }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn unsubscribe_one_click(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<UnsubscribeResult, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let is_zh = state.is_zh();
    let (url, domain) = tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&message_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                if is_zh { "找不到邮件".to_string() } else { "Message not found".to_string() }
            })?;
        if detail.header.eml_rel_path.is_empty() {
            return Err(if is_zh {
                "本地缺少原始 .eml 文件，请先下载完整邮件".to_string()
            } else {
                "Raw .eml file is not cached locally; download full message first".to_string()
            });
        }
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let raw = eml_store
            .read_eml(&detail.header.eml_rel_path)
            .map_err(|e| e.to_string())?;
        let url = extract_one_click_unsubscribe_url(&raw).ok_or_else(|| {
            if is_zh {
                "该邮件不包含有效的 RFC 8058 一键退订头".to_string()
            } else {
                "Message does not contain valid RFC 8058 one-click unsubscribe headers".to_string()
            }
        })?;
        let domain = extract_https_domain(&url).ok_or_else(|| {
            if is_zh {
                "退订地址必须是合法的 HTTPS 链接".to_string()
            } else {
                "Unsubscribe URL must be a valid HTTPS address".to_string()
            }
        })?;
        Ok::<_, String>((url, domain))
    })
    .await
    .map_err(|e| e.to_string())??;

    let status = send_one_click_unsubscribe(&url).await?;
    Ok(UnsubscribeResult { status, domain })
}

pub(crate) async fn ensure_full_eml_for_message(
    state: &AppState,
    message_id: &str,
) -> Result<(MessageDetail, Vec<u8>), String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let mid = message_id.to_string();
    let is_zh = state.is_zh();
    let (detail, acct_opt) = tokio::task::spawn_blocking(move || -> Result<(MessageDetail, Option<Account>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&mid)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| if is_zh { "找不到该邮件" } else { "Message not found" }.to_string())?;
        let acct = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?;
        Ok((detail, acct))
    })
    .await
    .map_err(|e| e.to_string())??;

    if detail.header.sync_state == MessageSyncState::Full && !detail.header.eml_rel_path.is_empty() {
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        if let Ok(raw) = eml_store.read_eml(&detail.header.eml_rel_path) {
            return Ok((detail, raw));
        }
    }

    if state.demo_mode {
        return Err(state
            .tr(
                "演示邮件尚未包含完整本地 .eml 原件",
                "Demo message does not include a full local .eml file yet",
            )
            .to_string());
    }

    let acct = acct_opt.ok_or_else(|| state.tr("找不到邮件所属账户", "Account not found").to_string())?;
    let has_origin = if detail.header.imap_uid.is_some() {
        true
    } else {
        let pool_o = state.db_pool.clone();
        let mid_o = message_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool_o
                .get()
                .ok()
                .and_then(|s| s.get_pending_move_origin(&mid_o).ok().flatten())
                .is_some()
        })
        .await
        .unwrap_or(false)
    };
    if acct.kind != AccountKind::Imap || !has_origin {
        return Err(state
            .tr(
                "该离线邮件未关联本地 .eml 文件",
                "This offline message has no local .eml file",
            )
            .to_string());
    }

    let cancel_rx = state.subscribe_sync_cancel(&acct.id);
    if cancel_rx.is_cancelled() {
        return Err(state.tr("操作已取消", "Operation cancelled").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
    if cancel_rx.is_cancelled() {
        return Err(state.tr("操作已取消", "Operation cancelled").to_string());
    }
    let password = WindowsCredentialStore
        .get(&format!("account:{}", acct.id))
        .map_err(|e| {
            format!(
                "{}: {e}",
                state.tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
            )
        })?;
    let pool2 = state.db_pool.clone();
    let data_dir2 = state.data_dir.clone();
    let mid2 = message_id.to_string();
    let updated = tokio::task::spawn_blocking(move || -> Result<MessageDetail, String> {
        let rt = tokio::runtime::Handle::current();
        let store = pool2.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir2).map_err(|e| e.to_string())?;
        rt.block_on(hydrate_message_from_imap_cancellable(
            &store, &eml_store, &acct, &password, &mid2, true, cancel_rx,
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let eml_store = EmlStore::new(&state.data_dir).map_err(|e| e.to_string())?;
    let raw = eml_store
        .read_eml(&updated.header.eml_rel_path)
        .map_err(|e| format!("{}: {e}", state.tr("读取 .eml 文件失败", "Failed to read .eml file")))?;
    Ok((updated, raw))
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
        build_rendered_message_sync(&store, eml_store.as_ref(), &message_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn hydrate_message_content(
    state: State<'_, AppState>,
    message_id: String,
    download_full: bool,
) -> Result<RenderedMessage, String> {
    let is_zh = state.is_zh();
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    let mid_c = message_id.clone();
    let (detail, acct_opt) = tokio::task::spawn_blocking(move || -> Result<(MessageDetail, Option<Account>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let detail = store
            .get_message_detail(&mid_c)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| if is_zh { "找不到该邮件" } else { "Message not found" }.to_string())?;
        let acct = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?;
        Ok((detail, acct))
    })
    .await
    .map_err(|e| e.to_string())??;

    if state.demo_mode {
        let pool_demo = state.db_pool.clone();
        let data_demo = state.data_dir.clone();
        let mid_demo = message_id.clone();
        return tokio::task::spawn_blocking(move || -> Result<RenderedMessage, String> {
            let store = pool_demo.get().map_err(|e| e.to_string())?;
            let eml_store = EmlStore::new(&data_demo).map_err(|e| e.to_string())?;
            if detail.header.sync_state == MessageSyncState::HeadersOnly {
                let text = format!(
                    "{}\n\n[演示模式] 已从云端按需补全该邮件正文内容。",
                    detail.header.subject
                );
                let html = format!(
                    "<p><strong>{}</strong></p><p>[演示模式] 已按需拉取正文，附件仍可单独点击加载。</p>",
                    detail.header.subject
                );
                store
                    .upgrade_message_to_body_only(&mid_demo, &text, Some(&html), &text, None)
                    .map_err(|e| e.to_string())?;
            }
            if download_full {
                let latest = store
                    .get_message_detail(&mid_demo)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "Message not found".to_string())?;
                let body_str = if latest.text_body.is_empty() {
                    format!("Demo hydrated body for {}", latest.header.subject)
                } else {
                    latest.text_body.clone()
                };
                let raw = if latest.attachments.is_empty() {
                    format!(
                        "From: {} <{}>\r\nTo: {}\r\nSubject: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n",
                        latest.header.from_name.as_deref().unwrap_or(""),
                        latest.header.from_addr,
                        latest.header.to_addrs,
                        latest.header.subject,
                        body_str
                    )
                    .into_bytes()
                } else {
                    let boundary = "----=_RustyFox_Demo_Hydrate_001";
                    let mut mime = format!(
                        "From: {} <{}>\r\nTo: {}\r\nSubject: {}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n\
                         --{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n",
                        latest.header.from_name.as_deref().unwrap_or(""),
                        latest.header.from_addr,
                        latest.header.to_addrs,
                        latest.header.subject,
                        body_str
                    );
                    for att in &latest.attachments {
                        mime.push_str(&format!(
                            "--{boundary}\r\nContent-Type: {}; name=\"{}\"\r\nContent-Disposition: attachment; filename=\"{}\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQKJSBSdXN0eUZveCBEZW1vIEF0dGFjaG1lbnQKJSUVPRgo=\r\n",
                            att.content_type, att.filename, att.filename
                        ));
                    }
                    mime.push_str(&format!("--{boundary}--\r\n"));
                    mime.into_bytes()
                };
                let (rel, sha) = eml_store
                    .write_eml(&latest.header.account_id, "INBOX", latest.header.date_ts, &mid_demo, &raw)
                    .map_err(|e| e.to_string())?;
                let mut parsed = parse_eml_bytes(
                    &raw,
                    ParseEmlParams {
                        id: mid_demo.clone(),
                        account_id: &latest.header.account_id,
                        folder_id: &latest.header.folder_id,
                        imap_uid: latest.header.imap_uid,
                        eml_rel_path: rel,
                        content_sha256: sha,
                        is_read: latest.header.is_read,
                        is_starred: latest.header.is_starred,
                    },
                );
                parsed.header.sync_state = MessageSyncState::Full;
                store
                    .upgrade_message_to_full(&mid_demo, &parsed)
                    .map_err(|e| e.to_string())?;
            }
            build_rendered_message_sync(&store, Some(&eml_store), &mid_demo)?
                .ok_or_else(|| "Message not found".to_string())
        })
        .await
        .map_err(|e| e.to_string())?;
    }

    let needs_fetch = if download_full {
        detail.header.sync_state != MessageSyncState::Full || detail.header.eml_rel_path.is_empty()
    } else {
        detail.header.sync_state == MessageSyncState::HeadersOnly
    };
    if !needs_fetch {
        let pool_cur = state.db_pool.clone();
        let data_cur = state.data_dir.clone();
        let mid_cur = message_id.clone();
        return tokio::task::spawn_blocking(move || {
            let store = pool_cur.get().map_err(|e| e.to_string())?;
            let eml_store = EmlStore::new(&data_cur).ok();
            build_rendered_message_sync(&store, eml_store.as_ref(), &mid_cur)?
                .ok_or_else(|| "Message not found".to_string())
        })
        .await
        .map_err(|e| e.to_string())?;
    }

    let acct = acct_opt.ok_or_else(|| state.tr("找不到邮件所属账户", "Account not found").to_string())?;
    let cancel_rx = state.subscribe_sync_cancel(&acct.id);
    if cancel_rx.is_cancelled() {
        return Err(state.tr("操作已取消", "Operation cancelled").to_string());
    }
    let _global_guard = state.global_storage_lock.read().await;
    let _sync_guard = state.account_sync_lock(&acct.id).lock_owned().await;
    if cancel_rx.is_cancelled() {
        return Err(state.tr("操作已取消", "Operation cancelled").to_string());
    }
    let password = WindowsCredentialStore
        .get(&format!("account:{}", acct.id))
        .map_err(|e| {
            format!(
                "{}: {e}",
                state.tr("未找到 IMAP 授权码", "IMAP password not found in Credential Manager")
            )
        })?;

    let pool2 = state.db_pool.clone();
    let mid2 = message_id.clone();
    tokio::task::spawn_blocking(move || -> Result<RenderedMessage, String> {
        let rt = tokio::runtime::Handle::current();
        let store = pool2.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        rt.block_on(hydrate_message_from_imap_cancellable(
            &store, &eml_store, &acct, &password, &mid2, download_full, cancel_rx,
        ))
        .map_err(|e| e.to_string())?;
        build_rendered_message_sync(&store, Some(&eml_store), &mid2)?
            .ok_or_else(|| "Message not found after hydration".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn get_thread_item_body(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<ThreadItem>, String> {
    let pool = state.db_pool.clone();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        let eml_store = EmlStore::new(&data_dir).ok();
        build_thread_item_sync(&store, eml_store.as_ref(), &message_id)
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
    let is_zh = state.is_zh();
    let (_detail, raw) = ensure_full_eml_for_message(&state, &message_id).await?;
    let bytes = if raw.len() > MAX_RAW_SOURCE_BYTES {
        let mut end = MAX_RAW_SOURCE_BYTES;
        while end > 0 && (raw[end] & 0b1100_0000) == 0b1000_0000 {
            end -= 1;
        }
        let mut out = String::from_utf8_lossy(&raw[..end]).into_owned();
        out.push_str(if is_zh {
            "\n\n--- [已截断：原始邮件超过 2 MB，仅显示前 2 MB 内容] ---"
        } else {
            "\n\n--- [Truncated: raw message exceeds 2 MB; showing first 2 MB] ---"
        });
        out.into_bytes()
    } else {
        String::from_utf8_lossy(&raw).into_owned().into_bytes()
    };
    Ok(tauri::ipc::Response::new(bytes))
}

/// Filter `op_ids` to only rows still present in `imap_pending_ops` after acquiring
/// `account_sync_lock`, preventing duplicate IMAP writes if a concurrent sync already flushed them.
pub(crate) async fn filter_still_pending_ops(
    state: &AppState,
    op_ids: &[i64],
) -> (Vec<i64>, Vec<u32>) {
    let pool = state.db_pool.clone();
    let ids = op_ids.to_vec();
    tokio::task::spawn_blocking(move || {
        let Ok(store) = pool.get() else {
            return (ids, Vec::new());
        };
        let mut active_ids = Vec::new();
        let mut active_uids = Vec::new();
        for id in ids {
            if let Ok(Some(op)) = store.get_pending_imap_op(id) {
                active_ids.push(id);
                if !active_uids.contains(&op.uid) {
                    active_uids.push(op.uid);
                }
            }
        }
        (active_ids, active_uids)
    })
    .await
    .unwrap_or_else(|_| (op_ids.to_vec(), Vec::new()))
}

pub(crate) async fn backfill_moved_uids(
    state: &AppState,
    target_folder_id: &str,
    resolved: std::collections::HashMap<String, u32>,
) {
    if resolved.is_empty() {
        return;
    }
    let pool = state.db_pool.clone();
    let fid = target_folder_id.to_string();
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(store) = pool.get() {
            for (mid, new_uid) in resolved {
                let _ = store.set_message_imap_uid(&mid, &fid, new_uid);
            }
        }
    })
    .await;
}

pub(crate) fn emit_folder_auto_created(
    app: Option<&tauri::AppHandle>,
    account_id: &str,
    imap_name: &str,
) {
    let Some(app) = app else { return };
    let display_name = rustyfox_core::mime::decode_mutf7_folder(imap_name);
    let _ = app.emit(
        "folder-auto-created",
        serde_json::json!({
            "account_id": account_id,
            "imap_name": imap_name,
            "display_name": display_name,
        }),
    );
}

pub(crate) fn emit_imap_moves_rolled_back(
    app: Option<&tauri::AppHandle>,
    rolled_back: &[RolledBackMoveOp],
) {
    let Some(app) = app else { return };
    if rolled_back.is_empty() {
        return;
    }
    let first = &rolled_back[0];
    let src_display = rustyfox_core::mime::decode_mutf7_folder(&first.src_folder_imap);
    let _ = app.emit(
        "imap-move-rolled-back",
        serde_json::json!({
            "account_id": first.account_id,
            "count": rolled_back.len(),
            "src_folder_imap": first.src_folder_imap,
            "src_folder_display": src_display,
            "target_folder_imap": first.target_folder_imap,
            "reason": first.reason,
        }),
    );
    let _ = app.emit("mailbox-updated", ());
}

pub(crate) fn emit_folder_role_override_reset(
    app: Option<&tauri::AppHandle>,
    resets: &[ResetRoleOverride],
) {
    let Some(app) = app else { return };
    if resets.is_empty() {
        return;
    }
    let _ = app.emit(
        "folder-role-override-reset",
        serde_json::json!({
            "account_id": resets[0].account_id,
            "items": resets,
        }),
    );
    let _ = app.emit("mailbox-updated", ());
}

pub(crate) enum MoveWritebackResult {
    Ok,
    Transient(String),
    RetryableProtocol(String),
    PermanentRejection {
        reason: String,
        existing_source_uids: Option<std::collections::HashSet<u32>>,
    },
}

pub(crate) async fn finalize_imap_move_writeback(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    op_ids: &[i64],
    outcome: MoveWritebackResult,
) {
    let pool = state.db_pool.clone();
    let ids = op_ids.to_vec();
    let rolled_back: Vec<RolledBackMoveOp> = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        if let Ok(store) = pool.get() {
            match outcome {
                MoveWritebackResult::Ok => {
                    for id in ids {
                        let _ = store.delete_pending_imap_op(id);
                    }
                }
                MoveWritebackResult::Transient(err_str) => {
                    for id in ids {
                        let _ = store.record_pending_imap_op_transient_error(id, &err_str);
                    }
                }
                MoveWritebackResult::RetryableProtocol(err_str) => {
                    for id in ids {
                        let _ = store.mark_pending_imap_op_failed(id, &err_str);
                    }
                }
                MoveWritebackResult::PermanentRejection {
                    reason,
                    existing_source_uids,
                } => {
                    for id in ids {
                        let Ok(Some(op)) = store.get_pending_imap_op(id) else {
                            continue;
                        };
                        if existing_source_uids
                            .as_ref()
                            .is_some_and(|set| set.contains(&op.uid))
                        {
                            if let Ok(Some(rb)) = store.rollback_pending_move_op_now(id, &reason) {
                                out.push(rb);
                            }
                        } else {
                            eprintln!(
                                "[imap] move op {} permanently rejected ({}) but source uid {} no longer confirmed in '{}'; dropping pending op without local rollback",
                                id, reason, op.uid, op.src_folder_imap
                            );
                            let _ = store.delete_pending_imap_op(id);
                        }
                    }
                }
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    if !rolled_back.is_empty() {
        emit_imap_moves_rolled_back(app, &rolled_back);
    }
}

pub(crate) async fn finalize_imap_writeback(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    op_ids: &[i64],
    outcome: Result<(), (bool, String)>,
) {
    let pool = state.db_pool.clone();
    let ids = op_ids.to_vec();
    let rolled_back: Vec<RolledBackMoveOp> = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        if let Ok(store) = pool.get() {
            match outcome {
                Ok(()) => {
                    for id in ids {
                        let _ = store.delete_pending_imap_op(id);
                    }
                }
                Err((true, err_str)) => {
                    for id in ids {
                        let _ = store.record_pending_imap_op_transient_error(id, &err_str);
                    }
                }
                Err((false, err_str)) => {
                    for id in ids {
                        if let Ok(Some(rb)) = store.mark_pending_imap_op_failed_or_rollback(
                            id,
                            &err_str,
                            MAX_PENDING_IMAP_OP_ATTEMPTS,
                        ) {
                            out.push(rb);
                        }
                    }
                }
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    if !rolled_back.is_empty() {
        emit_imap_moves_rolled_back(app, &rolled_back);
    }
}

pub(crate) async fn set_message_flags_inner(
    state: &AppState,
    message_ids: Vec<String>,
    is_read: Option<bool>,
    is_starred: Option<bool>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    // Phase A: capture IMAP UIDs, pre-enqueue pending ops before releasing SQLite, and update local state.
    type ImapFlagGroup = (Account, String, Vec<u32>, Vec<i64>);
    let payload = serde_json::json!({ "is_read": is_read, "is_starred": is_starred }).to_string();
    let payload_for_phase_a = payload.clone();
    let (updated, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapFlagGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut updated = 0usize;
        let mut grouped: HashMap<(String, String), ImapFlagGroup> = HashMap::new();

        store.begin_tx().map_err(|e| e.to_string())?;
        let tx_res = (|| -> Result<(), String> {
            for id in &message_ids {
                let detail_opt = store.get_message_detail(id).map_err(|e| e.to_string())?;
                let changed = store
                    .set_message_flags(id, is_read, is_starred)
                    .map_err(|e| e.to_string())?;
                if changed {
                    updated += 1;
                }
                if !demo_mode
                    && changed
                    && let Some(detail) = detail_opt
                    && let Some(acct) = store
                        .get_account(&detail.header.account_id)
                        .map_err(|e| e.to_string())?
                    && acct.kind == AccountKind::Imap
                {
                    let origin = if let Some(uid) = detail.header.imap_uid {
                        store
                            .get_folder(&detail.header.folder_id)
                            .map_err(|e| e.to_string())?
                            .map(|f| (f.imap_name, uid))
                    } else {
                        store
                            .get_pending_move_origin(id)
                            .map_err(|e| e.to_string())?
                            .map(|(_, src_imap, uid)| (src_imap, uid))
                    };
                    if let Some((src_imap, uid)) = origin {
                        let op_id = store
                            .enqueue_imap_op_for_message(
                                &acct.id,
                                "set_flags",
                                &src_imap,
                                None,
                                uid,
                                &payload_for_phase_a,
                                "",
                                Some(id),
                            )
                            .map_err(|e| e.to_string())?;
                        let key = (acct.id.clone(), src_imap.clone());
                        let entry = grouped
                            .entry(key)
                            .or_insert_with(|| (acct, src_imap, Vec::new(), Vec::new()));
                        if !entry.2.contains(&uid) {
                            entry.2.push(uid);
                        }
                        if !entry.3.contains(&op_id) {
                            entry.3.push(op_id);
                        }
                    }
                }
            }
            Ok(())
        })();
        match tx_res {
            Ok(()) => store.commit_tx().map_err(|e| e.to_string())?,
            Err(e) => {
                let _ = store.rollback_tx();
                return Err(e);
            }
        }
        Ok((updated, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Phase B: serialize against concurrent account sync via account_sync_lock and finalize op rows.
    if !demo_mode {
        for (acct, folder_imap, _uids, op_ids) in groups {
            let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
            let _global_guard = state.global_storage_lock.read().await;
            let sync_lock = state.account_sync_lock(&acct.id);
            let _sync_guard = sync_lock.lock().await;
            if cancel_rx.is_cancelled() {
                continue;
            }
            let (active_op_ids, active_uids) = filter_still_pending_ops(state, &op_ids).await;
            if active_op_ids.is_empty() || active_uids.is_empty() {
                continue;
            }
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            let outcome = if pw.is_empty() {
                Some(Err((true, "Missing account credential for IMAP writeback".to_string())))
            } else {
                match cancel_rx
                    .run(imap_set_flags(&acct, &pw, &folder_imap, &active_uids, is_read, is_starred))
                    .await
                {
                    Ok(()) => Some(Ok(())),
                    Err(e) if e.is_cancelled() => None,
                    Err(e) => Some(Err((e.is_transient_network(), e.to_string()))),
                }
            };
            if let Some(outcome) = outcome {
                finalize_imap_writeback(state, None, &active_op_ids, outcome).await;
            }
        }
    }

    Ok(updated)
}

#[tauri::command]
pub(crate) async fn set_message_flags(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    is_read: Option<bool>,
    is_starred: Option<bool>,
) -> Result<usize, String> {
    set_message_flags_inner(&state, message_ids, is_read, is_starred).await
}

pub(crate) async fn move_messages_to_role_inner(
    state: &AppState,
    app: Option<&tauri::AppHandle>,
    message_ids: Vec<String>,
    target_role: String,
) -> Result<Vec<RestoreFolderItem>, String> {
    let is_zh = state.is_zh();
    let role = match target_role.as_str() {
        "archive" => FolderRole::Archive,
        "trash" => FolderRole::Trash,
        "junk" => FolderRole::Junk,
        "inbox" => FolderRole::Inbox,
        other => {
            return Err(format!(
                "{}: {other}",
                if is_zh { "不支持的目标角色" } else { "Unsupported target folder role" }
            ));
        }
    };
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;

    type ImapMoveGroup = (Account, String, String, String, bool, Vec<u32>, Vec<i64>, Vec<(String, String)>);
    let (moved_items, groups) = tokio::task::spawn_blocking(move || -> Result<(Vec<RestoreFolderItem>, Vec<ImapMoveGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut moved_items: Vec<RestoreFolderItem> = Vec::new();
        let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

        let mut deferred_moves: Vec<rustyfox_storage::PendingEmlMove> = Vec::new();
        store.begin_tx().map_err(|e| e.to_string())?;
        let tx_res = (|| -> Result<(), String> {
            for id in &message_ids {
                let Some(detail) = store.get_message_detail(id).map_err(|e| e.to_string())? else {
                    continue;
                };
                let resolved = store
                    .resolve_or_create_role_folder(&detail.header.account_id, role)
                    .map_err(|e| e.to_string())?;
                let target = resolved.folder;
                let ensure_target = resolved.needs_remote_create;
                let (was_moved, mv_plan) = store
                    .move_message_db_only(id, &target.id, true)
                    .map_err(|e| e.to_string())?;
                if was_moved {
                    moved_items.push(RestoreFolderItem {
                        message_id: id.clone(),
                        folder_id: detail.header.folder_id.clone(),
                    });
                    if let Some(mv) = mv_plan {
                        deferred_moves.push(mv);
                    }
                }
                if !demo_mode
                    && was_moved
                    && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                    && acct.kind == AccountKind::Imap
                {
                    let origin = if let Some(uid) = detail.header.imap_uid {
                        store
                            .get_folder(&detail.header.folder_id)
                            .map_err(|e| e.to_string())?
                            .map(|f| (None, f.imap_name, uid))
                    } else {
                        store
                            .get_pending_move_origin(id)
                            .map_err(|e| e.to_string())?
                            .map(|(op_id, src_imap, uid)| (Some(op_id), src_imap, uid))
                    };
                    if let Some((origin_op_id, src_imap, uid)) = origin {
                        if src_imap == target.imap_name {
                            if let Some(op_id) = origin_op_id {
                                store
                                    .cancel_pending_move_and_restore_uid(op_id, id, &target.id, uid)
                                    .map_err(|e| e.to_string())?;
                            }
                        } else {
                            let payload = if ensure_target {
                                r#"{"ensure_target_folder":true}"#
                            } else {
                                "{}"
                            };
                            let op_id = store
                                .enqueue_imap_op_for_message(
                                    &acct.id,
                                    "move",
                                    &src_imap,
                                    Some(&target.imap_name),
                                    uid,
                                    payload,
                                    "",
                                    Some(id),
                                )
                                .map_err(|e| e.to_string())?;
                            let key = (acct.id.clone(), src_imap.clone(), target.imap_name.clone());
                            let entry = grouped
                                .entry(key)
                                .or_insert_with(|| (acct, src_imap, target.imap_name.clone(), target.id.clone(), ensure_target, Vec::new(), Vec::new(), Vec::new()));
                            entry.4 = entry.4 || ensure_target;
                            if !entry.5.contains(&uid) {
                                entry.5.push(uid);
                            }
                            if !entry.6.contains(&op_id) {
                                entry.6.push(op_id);
                            }
                            if let Some(ref rfc_id) = detail.header.rfc_message_id
                                && !rfc_id.trim().is_empty()
                            {
                                entry.7.push((id.clone(), rfc_id.clone()));
                            }
                        }
                    }
                }
            }
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                store.commit_tx().map_err(|e| e.to_string())?;
                store.apply_pending_eml_moves(&deferred_moves);
            }
            Err(e) => {
                let _ = store.rollback_tx();
                return Err(e);
            }
        }
        Ok((moved_items, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, target_fid, ensure_target, _uids, op_ids, msg_rfc_ids) in groups {
            let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
            let _global_guard = state.global_storage_lock.read().await;
            let sync_lock = state.account_sync_lock(&acct.id);
            let _sync_guard = sync_lock.lock().await;
            if cancel_rx.is_cancelled() {
                continue;
            }
            let (active_op_ids, active_uids) = filter_still_pending_ops(state, &op_ids).await;
            if active_op_ids.is_empty() || active_uids.is_empty() {
                continue;
            }
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            let outcome = if pw.is_empty() {
                Some(MoveWritebackResult::Transient(
                    "Missing account credential for IMAP move".to_string(),
                ))
            } else {
                match cancel_rx
                    .run(imap_move_messages_and_resolve_uids_with_ensure(
                        &acct,
                        &pw,
                        &src_imap,
                        &dst_imap,
                        &active_uids,
                        &msg_rfc_ids,
                        ensure_target,
                    ))
                    .await
                {
                    Ok(MoveAndResolveOutcome::Moved {
                        resolved_uids,
                        target_created,
                    }) => {
                        if target_created {
                            emit_folder_auto_created(app, &acct.id, &dst_imap);
                        }
                        backfill_moved_uids(state, &target_fid, resolved_uids).await;
                        Some(MoveWritebackResult::Ok)
                    }
                    Ok(MoveAndResolveOutcome::PermanentRejection {
                        reason,
                        existing_source_uids,
                    }) => Some(MoveWritebackResult::PermanentRejection {
                        reason,
                        existing_source_uids,
                    }),
                    Err(e) if e.is_cancelled() => None,
                    Err(e) => {
                        if e.is_transient_network() {
                            Some(MoveWritebackResult::Transient(e.to_string()))
                        } else {
                            Some(MoveWritebackResult::RetryableProtocol(e.to_string()))
                        }
                    }
                }
            };
            if let Some(outcome) = outcome {
                finalize_imap_move_writeback(state, app, &active_op_ids, outcome).await;
            }
        }
    }

    Ok(moved_items)
}

#[tauri::command]
pub(crate) async fn move_messages_to_role(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    message_ids: Vec<String>,
    target_role: String,
) -> Result<Vec<RestoreFolderItem>, String> {
    move_messages_to_role_inner(&state, Some(&app), message_ids, target_role).await
}

#[tauri::command]
pub(crate) async fn restore_messages_to_folders(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    items: Vec<RestoreFolderItem>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let demo_mode = state.demo_mode;
    type ImapMoveGroup = (Account, String, String, String, bool, Vec<u32>, Vec<i64>, Vec<(String, String)>);

    let (restored, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapMoveGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut restored = 0usize;
        let mut grouped: HashMap<(String, String, String), ImapMoveGroup> = HashMap::new();

        let mut deferred_moves: Vec<rustyfox_storage::PendingEmlMove> = Vec::new();
        store.begin_tx().map_err(|e| e.to_string())?;
        let tx_res = (|| -> Result<(), String> {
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
                let ensure_target = target.uid_validity.is_none()
                    && target.last_uid == 0
                    && !target.imap_name.eq_ignore_ascii_case("INBOX");
                let (was_moved, mv_plan) = store
                    .move_message_db_only(&item.message_id, &item.folder_id, true)
                    .map_err(|e| e.to_string())?;
                if was_moved {
                    restored += 1;
                    if let Some(mv) = mv_plan {
                        deferred_moves.push(mv);
                    }
                }
                if !demo_mode
                    && was_moved
                    && let Some(acct) = store.get_account(&detail.header.account_id).map_err(|e| e.to_string())?
                    && acct.kind == AccountKind::Imap
                {
                    let origin = if let Some(uid) = detail.header.imap_uid {
                        store
                            .get_folder(&detail.header.folder_id)
                            .map_err(|e| e.to_string())?
                            .map(|f| (None, f.imap_name, uid))
                    } else {
                        store
                            .get_pending_move_origin(&item.message_id)
                            .map_err(|e| e.to_string())?
                            .map(|(op_id, src_imap, uid)| (Some(op_id), src_imap, uid))
                    };
                    if let Some((origin_op_id, src_imap, uid)) = origin {
                        if src_imap == target.imap_name {
                            if let Some(op_id) = origin_op_id {
                                store
                                    .cancel_pending_move_and_restore_uid(op_id, &item.message_id, &target.id, uid)
                                    .map_err(|e| e.to_string())?;
                            }
                        } else {
                            let payload = if ensure_target {
                                r#"{"ensure_target_folder":true}"#
                            } else {
                                "{}"
                            };
                            let op_id = store
                                .enqueue_imap_op_for_message(
                                    &acct.id,
                                    "move",
                                    &src_imap,
                                    Some(&target.imap_name),
                                    uid,
                                    payload,
                                    "",
                                    Some(&item.message_id),
                                )
                                .map_err(|e| e.to_string())?;
                            let key = (acct.id.clone(), src_imap.clone(), target.imap_name.clone());
                            let entry = grouped
                                .entry(key)
                                .or_insert_with(|| (acct, src_imap, target.imap_name.clone(), target.id.clone(), ensure_target, Vec::new(), Vec::new(), Vec::new()));
                            entry.4 = entry.4 || ensure_target;
                            if !entry.5.contains(&uid) {
                                entry.5.push(uid);
                            }
                            if !entry.6.contains(&op_id) {
                                entry.6.push(op_id);
                            }
                            if let Some(ref rfc_id) = detail.header.rfc_message_id
                                && !rfc_id.trim().is_empty()
                            {
                                entry.7.push((item.message_id.clone(), rfc_id.clone()));
                            }
                        }
                    }
                }
            }
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                store.commit_tx().map_err(|e| e.to_string())?;
                store.apply_pending_eml_moves(&deferred_moves);
            }
            Err(e) => {
                let _ = store.rollback_tx();
                return Err(e);
            }
        }
        Ok((restored, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, src_imap, dst_imap, target_fid, ensure_target, _uids, op_ids, msg_rfc_ids) in groups {
            let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
            let _global_guard = state.global_storage_lock.read().await;
            let sync_lock = state.account_sync_lock(&acct.id);
            let _sync_guard = sync_lock.lock().await;
            if cancel_rx.is_cancelled() {
                continue;
            }
            let (active_op_ids, active_uids) = filter_still_pending_ops(&state, &op_ids).await;
            if active_op_ids.is_empty() || active_uids.is_empty() {
                continue;
            }
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            let outcome = if pw.is_empty() {
                Some(MoveWritebackResult::Transient(
                    "Missing account credential for IMAP restore".to_string(),
                ))
            } else {
                match cancel_rx
                    .run(imap_move_messages_and_resolve_uids_with_ensure(
                        &acct,
                        &pw,
                        &src_imap,
                        &dst_imap,
                        &active_uids,
                        &msg_rfc_ids,
                        ensure_target,
                    ))
                    .await
                {
                    Ok(MoveAndResolveOutcome::Moved {
                        resolved_uids,
                        target_created,
                    }) => {
                        if target_created {
                            emit_folder_auto_created(Some(&app), &acct.id, &dst_imap);
                        }
                        backfill_moved_uids(&state, &target_fid, resolved_uids).await;
                        Some(MoveWritebackResult::Ok)
                    }
                    Ok(MoveAndResolveOutcome::PermanentRejection {
                        reason,
                        existing_source_uids,
                    }) => Some(MoveWritebackResult::PermanentRejection {
                        reason,
                        existing_source_uids,
                    }),
                    Err(e) if e.is_cancelled() => None,
                    Err(e) => {
                        if e.is_transient_network() {
                            Some(MoveWritebackResult::Transient(e.to_string()))
                        } else {
                            Some(MoveWritebackResult::RetryableProtocol(e.to_string()))
                        }
                    }
                }
            };
            if let Some(outcome) = outcome {
                finalize_imap_move_writeback(&state, Some(&app), &active_op_ids, outcome).await;
            }
        }
    }

    Ok(restored)
}

async fn delete_messages_permanently_inner(
    state: &AppState,
    message_ids: Vec<String>,
) -> Result<usize, String> {
    let pool = state.db_pool.clone();
    let data_dir_del = state.data_dir.clone();
    let demo_mode = state.demo_mode;
    type ImapDelGroup = (Account, String, Vec<u32>, Vec<i64>);
    let (deleted, groups) = tokio::task::spawn_blocking(move || -> Result<(usize, Vec<ImapDelGroup>), String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        let mut grouped: HashMap<(String, String), ImapDelGroup> = HashMap::new();

        let mut deleted_emls: Vec<String> = Vec::new();
        let mut affected_folders: std::collections::HashSet<String> = std::collections::HashSet::new();
        store.begin_tx().map_err(|e| e.to_string())?;
        let tx_res = (|| -> Result<(), String> {
            for id in &message_ids {
                let detail_opt = store.get_message_detail(id).map_err(|e| e.to_string())?;
                let origin = if !demo_mode
                    && let Some(ref detail) = detail_opt
                    && let Some(acct) = store
                        .get_account(&detail.header.account_id)
                        .map_err(|e| e.to_string())?
                    && acct.kind == AccountKind::Imap
                {
                    if let Some(uid) = detail.header.imap_uid {
                        store
                            .get_folder(&detail.header.folder_id)
                            .map_err(|e| e.to_string())?
                            .map(|f| (acct, f.imap_name, uid))
                    } else {
                        store
                            .get_pending_move_origin(id)
                            .map_err(|e| e.to_string())?
                            .map(|(_, src_imap, uid)| (acct, src_imap, uid))
                    }
                } else {
                    None
                };
                if let Some((folder_id, eml_rel)) = store
                    .delete_message_db_only(id)
                    .map_err(|e| e.to_string())?
                {
                    deleted += 1;
                    affected_folders.insert(folder_id);
                    if !eml_rel.is_empty() {
                        deleted_emls.push(eml_rel);
                    }
                    if let Some((acct, src_imap, uid)) = origin {
                        let op_id = store
                            .enqueue_imap_op_for_message(
                                &acct.id,
                                "delete_permanent",
                                &src_imap,
                                None,
                                uid,
                                "{}",
                                "",
                                Some(id),
                            )
                            .map_err(|e| e.to_string())?;
                        let key = (acct.id.clone(), src_imap.clone());
                        let entry = grouped
                            .entry(key)
                            .or_insert_with(|| (acct, src_imap, Vec::new(), Vec::new()));
                        if !entry.2.contains(&uid) {
                            entry.2.push(uid);
                        }
                        if !entry.3.contains(&op_id) {
                            entry.3.push(op_id);
                        }
                    }
                }
            }
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                store.commit_tx().map_err(|e| e.to_string())?;
                if let Ok(eml_store) = EmlStore::new(&data_dir_del) {
                    for rel in deleted_emls {
                        let _ = eml_store.delete_eml(&rel);
                    }
                }
                for fid in affected_folders {
                    let _ = store.refresh_folder_unread_count(&fid);
                }
            }
            Err(e) => {
                let _ = store.rollback_tx();
                return Err(e);
            }
        }
        Ok((deleted, grouped.into_values().collect()))
    })
    .await
    .map_err(|e| e.to_string())??;

    if !demo_mode {
        for (acct, folder_imap, _uids, op_ids) in groups {
            let mut cancel_rx = state.subscribe_sync_cancel(&acct.id);
            let _global_guard = state.global_storage_lock.read().await;
            let sync_lock = state.account_sync_lock(&acct.id);
            let _sync_guard = sync_lock.lock().await;
            if cancel_rx.is_cancelled() {
                continue;
            }
            let (active_op_ids, active_uids) = filter_still_pending_ops(state, &op_ids).await;
            if active_op_ids.is_empty() || active_uids.is_empty() {
                continue;
            }
            let pw = WindowsCredentialStore
                .get(&format!("account:{}", acct.id))
                .unwrap_or_default();
            let outcome = if pw.is_empty() {
                Some(Err((true, "Missing account credential for IMAP delete".to_string())))
            } else {
                match cancel_rx
                    .run(imap_delete_permanently(&acct, &pw, &folder_imap, &active_uids))
                    .await
                {
                    Ok(()) => Some(Ok(())),
                    Err(e) if e.is_cancelled() => None,
                    Err(e) => Some(Err((e.is_transient_network(), e.to_string()))),
                }
            };
            if let Some(outcome) = outcome {
                finalize_imap_writeback(state, None, &active_op_ids, outcome).await;
            }
        }
    }

    Ok(deleted)
}

#[tauri::command]
pub(crate) async fn delete_messages_permanently(
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<usize, String> {
    delete_messages_permanently_inner(&state, message_ids).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_action_by_query(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    query: String,
    account_id: Option<String>,
    folder_id: Option<String>,
    special_view: Option<String>,
    action: String,
    label_name: Option<String>,
    target_folder_id: Option<String>,
) -> Result<BulkQueryActionResult, String> {
    let pool = state.db_pool.clone();
    let scope = resolve_search_scope(
        &query,
        account_id.as_deref(),
        folder_id.as_deref(),
        special_view.as_deref(),
    );
    let ids = tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_matching_message_ids_scoped(
                &scope.effective_query,
                scope.effective_account.as_deref(),
                scope.effective_folder.as_deref(),
                scope.effective_folder_role.as_deref(),
                scope.min_date_ts,
                scope.max_date_ts,
            )
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    if ids.is_empty() {
        return Ok(BulkQueryActionResult {
            affected: 0,
            moved_items: Vec::new(),
        });
    }

    match action.as_str() {
        "mark_read" => {
            let affected = set_message_flags_inner(&state, ids, Some(true), None).await?;
            Ok(BulkQueryActionResult {
                affected,
                moved_items: Vec::new(),
            })
        }
        "mark_unread" => {
            let affected = set_message_flags_inner(&state, ids, Some(false), None).await?;
            Ok(BulkQueryActionResult {
                affected,
                moved_items: Vec::new(),
            })
        }
        "star" => {
            let affected = set_message_flags_inner(&state, ids, None, Some(true)).await?;
            Ok(BulkQueryActionResult {
                affected,
                moved_items: Vec::new(),
            })
        }
        "unstar" => {
            let affected = set_message_flags_inner(&state, ids, None, Some(false)).await?;
            Ok(BulkQueryActionResult {
                affected,
                moved_items: Vec::new(),
            })
        }
        "archive" | "junk" | "trash" | "inbox" => {
            let mut moved_items = move_messages_to_role_inner(&state, Some(&app), ids, action).await?;
            let affected = moved_items.len();
            if moved_items.len() > 2000 {
                moved_items.clear();
            }
            Ok(BulkQueryActionResult {
                affected,
                moved_items,
            })
        }
        "move_to_folder" => {
            let fid = target_folder_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| state.tr("目标文件夹不能为空", "Target folder is required").to_string())?;
            let mut moved_items =
                super::accounts_folders::move_messages_to_folder_inner(&state, Some(&app), ids, fid).await?;
            let affected = moved_items.len();
            if moved_items.len() > 2000 {
                moved_items.clear();
            }
            Ok(BulkQueryActionResult {
                affected,
                moved_items,
            })
        }
        "add_label" | "remove_label" => {
            let lbl = label_name
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| state.tr("标签名不能为空", "Label name is required").to_string())?;
            let attach = action == "add_label";
            let pool = state.db_pool.clone();
            let affected = tokio::task::spawn_blocking(move || {
                let store = pool.get().map_err(|e| e.to_string())?;
                store
                    .set_messages_label(&ids, &lbl, attach)
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??;
            Ok(BulkQueryActionResult {
                affected,
                moved_items: Vec::new(),
            })
        }
        "delete_permanent" => {
            let affected = delete_messages_permanently_inner(&state, ids).await?;
            Ok(BulkQueryActionResult {
                affected,
                moved_items: Vec::new(),
            })
        }
        other => Err(format!(
            "{}: {other}",
            state.tr("不支持的批量操作", "Unsupported bulk query action")
        )),
    }
}

#[tauri::command]
pub(crate) async fn fetch_remote_images(urls: Vec<String>) -> Result<HashMap<String, String>, String> {
    Ok(fetch_remote_images_data_uris(urls, 4).await)
}

#[tauri::command]
pub(crate) async fn list_trusted_remote_senders(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .list_trusted_remote_senders()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn trust_remote_sender(
    state: State<'_, AppState>,
    sender_addr: String,
) -> Result<Vec<String>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .trust_remote_sender(&sender_addr)
            .map_err(|e| e.to_string())?;
        store
            .list_trusted_remote_senders()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn untrust_remote_sender(
    state: State<'_, AppState>,
    sender_addr: String,
) -> Result<Vec<String>, String> {
    let pool = state.db_pool.clone();
    tokio::task::spawn_blocking(move || {
        let store = pool.get().map_err(|e| e.to_string())?;
        store
            .untrust_remote_sender(&sender_addr)
            .map_err(|e| e.to_string())?;
        store
            .list_trusted_remote_senders()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}


#[tauri::command]
pub(crate) async fn export_message_eml(
    state: State<'_, AppState>,
    message_id: String,
    dest_path: String,
) -> Result<String, String> {
    let approved_dest = state.take_approved_write_path(&dest_path)?;
    let (_detail, raw) = ensure_full_eml_for_message(&state, &message_id).await?;
    let saved = tokio::task::spawn_blocking(move || {
        crate::commands::attachments::write_bytes_with_motw(&approved_dest, &raw)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(saved.to_string_lossy().to_string())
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
pub(crate) async fn build_reply_quote_ui(
    chinese_locale: bool,
    from: String,
    date_display: String,
    to: String,
    subject: String,
    original_html: Option<String>,
    original_text: String,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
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
    })
    .await
    .map_err(|e| e.to_string())
}

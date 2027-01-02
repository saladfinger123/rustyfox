use super::*;

pub(super) fn attachments_from_parsed_bs(
    msg_id: &str,
    parsed: &crate::bodystructure::ParsedBodyStructure,
) -> Vec<AttachmentMeta> {
    parsed
        .attachments
        .iter()
        .enumerate()
        .map(|(idx, spec)| AttachmentMeta {
            id: format!("{msg_id}_att_{idx}"),
            message_id: msg_id.to_string(),
            filename: spec.filename.clone(),
            content_type: spec.content_type.clone(),
            size_bytes: spec.octets,
            content_id: spec.content_id.clone(),
            part_index: idx,
            imap_section: Some(spec.section.clone()),
            is_cached: false,
            is_inline: spec.is_inline,
        })
        .collect()
}

pub(super) fn infer_safe_inline_mime(content_type: &str, bytes: &[u8]) -> Option<&'static str> {
    let lower = content_type.to_ascii_lowercase();
    if lower.contains("svg") {
        return None;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    match lower.as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        "image/bmp" => Some("image/bmp"),
        _ => None,
    }
}

pub(super) fn decode_body_spec_text(raw: &[u8], spec: &MimePartSpec) -> String {
    let decoded_bytes = decode_transfer_encoding(raw, &spec.encoding);
    decode_bytes_with_charset(&decoded_bytes, &spec.charset)
}

pub(super) async fn fetch_body_sections_on_session<T>(
    session: &mut Session<T>,
    uid: u32,
    parsed_bs: &crate::bodystructure::ParsedBodyStructure,
    inline_limit_kb: u32,
    cancel: &mut SyncCancelReceiver,
) -> Result<Option<(String, Option<String>, String)>, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let mut section_tokens: Vec<String> = Vec::new();
    let mut wanted_inline: Vec<&MimePartSpec> = Vec::new();

    if let Some(ref tp) = parsed_bs.text_plain {
        section_tokens.push(format!("BODY.PEEK[{}]", tp.section));
    }
    if let Some(ref th) = parsed_bs.text_html {
        section_tokens.push(format!("BODY.PEEK[{}]", th.section));
    }

    let inline_cap = u64::from(inline_limit_kb) * 1024;
    let mut inline_total_est = 0u64;
    for cid_part in &parsed_bs.inline_cids {
        if wanted_inline.len() >= 24 || inline_cap == 0 {
            break;
        }
        if cid_part.content_type.to_ascii_lowercase().contains("svg") {
            continue;
        }
        if cid_part.octets <= inline_cap
            && inline_total_est.saturating_add(cid_part.octets) <= 8 * 1024 * 1024
        {
            inline_total_est += cid_part.octets;
            section_tokens.push(format!("BODY.PEEK[{}]", cid_part.section));
            wanted_inline.push(cid_part);
        }
    }

    if section_tokens.is_empty() {
        return Ok(None);
    }

    let query = format!("(UID {})", section_tokens.join(" "));
    let uid_str = uid.to_string();
    let fetches: Vec<_> = {
        let stream = cancel
            .run(with_imap_timeout("IMAP UID BODY SECTIONS", async {
                session
                    .uid_fetch(&uid_str, &query)
                    .await
                    .map_err(|e| map_imap_err("UID BODY sections fetch failed", e))
            }))
            .await?;
        collect_stream_with_idle_timeout_cancellable(
            "IMAP UID BODY SECTIONS",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
            cancel,
        )
        .await?
    };

    let mut plain_text: Option<String> = None;
    let mut raw_html: Option<String> = None;
    let mut cid_map: HashMap<String, String> = HashMap::new();

    for item in fetches {
        if item.uid != Some(uid) {
            continue;
        }
        if plain_text.is_none()
            && let Some(ref tp) = parsed_bs.text_plain
            && let Some(path) = section_str_to_path(&tp.section)
            && let Some(raw) = item.section(&path)
        {
            plain_text = Some(decode_body_spec_text(raw, tp));
        }
        if raw_html.is_none()
            && let Some(ref th) = parsed_bs.text_html
            && let Some(path) = section_str_to_path(&th.section)
            && let Some(raw) = item.section(&path)
        {
            raw_html = Some(decode_body_spec_text(raw, th));
        }
        for spec in &wanted_inline {
            let Some(ref cid) = spec.content_id else { continue };
            if cid_map.contains_key(cid) {
                continue;
            }
            if let Some(path) = section_str_to_path(&spec.section)
                && let Some(raw) = item.section(&path)
            {
                let decoded = decode_transfer_encoding(raw, &spec.encoding);
                if let Some(mime) = infer_safe_inline_mime(&spec.content_type, &decoded) {
                    cid_map.insert(
                        cid.clone(),
                        format!("data:{mime};base64,{}", STANDARD.encode(&decoded)),
                    );
                }
            }
        }
    }

    if plain_text.is_none() && raw_html.is_none() {
        return Ok(None);
    }

    let html_body = raw_html.map(|h| {
        if cid_map.is_empty() {
            h
        } else {
            resolve_cid_images(&h, &cid_map)
        }
    });
    let text_body = plain_text.unwrap_or_else(|| {
        html_body
            .as_deref()
            .map(strip_html_tags_for_text)
            .unwrap_or_default()
    });
    let compact: String = text_body.split_whitespace().collect::<Vec<_>>().join(" ");
    let snippet: String = compact.chars().take(140).collect();
    Ok(Some((text_body, html_body, snippet)))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn fetch_and_store_uids_with_policy_inner<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    folder: &Folder,
    display_name: &str,
    target_uids: &[u32],
    policy: &AccountSyncPolicy,
    disable_bodystructure: bool,
    suppress_notifications: bool,
    mark_manually_fetched: bool,
    folder_index: usize,
    folder_total: usize,
    on_progress: Option<SyncProgressCallback<'_>>,
    summary: &mut SyncSummary,
    cancel: &mut SyncCancelReceiver,
) -> Result<(bool, bool), ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    if target_uids.is_empty() {
        return Ok((false, false));
    }

    struct PendingFilterWriteback {
        msg_id: String,
        uid: u32,
        is_read: Option<bool>,
        is_starred: Option<bool>,
        target_imap: Option<String>,
        ensure_target_folder: bool,
    }

    struct PartialResolvedItem {
        uid: u32,
        detail: MessageDetail,
        is_auto_reply: bool,
    }

    let mut filter_writebacks_enqueued = false;
    let mut had_partial_items = false;
    let fast_full_only =
        policy.download_scope == SyncDownloadScope::Full && policy.max_auto_download_mb == 0;
    let total_uids = target_uids.len();

    for (chunk_idx, chunk) in target_uids.chunks(SYNC_BATCH_SIZE).enumerate() {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        emit_progress(
            on_progress,
            SyncProgressEvent {
                account_id: account.id.clone(),
                stage: "fetching".to_string(),
                folder_name: Some(display_name.to_string()),
                folder_index,
                folder_total,
                fetched: (chunk_idx * SYNC_BATCH_SIZE + chunk.len()).min(total_uids),
                total: total_uids,
                ..SyncProgressEvent::default()
            },
        );
        let uid_set = format_uid_set(chunk);

        let mut full_fetch_uids: Vec<u32> = Vec::new();
        let mut partial_items: Vec<PartialResolvedItem> = Vec::new();

        if fast_full_only {
            full_fetch_uids.extend_from_slice(chunk);
        } else {
            let fetch_items = if disable_bodystructure {
                "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER])"
            } else {
                "(UID FLAGS RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])"
            };
            let meta_fetches: Vec<_> = {
                let stream = cancel
                    .run(with_imap_timeout("IMAP UID HEADER BODYSTRUCTURE", async {
                        session
                            .uid_fetch(&uid_set, fetch_items)
                            .await
                            .map_err(|e| map_imap_err("UID HEADER/BODYSTRUCTURE fetch failed", e))
                    }))
                    .await?;
                collect_stream_with_idle_timeout_cancellable(
                    "IMAP UID HEADER BODYSTRUCTURE",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                    cancel,
                )
                .await?
            };

            let max_bytes_cap = u64::from(policy.max_auto_download_mb) * 1024 * 1024;
            for item in meta_fetches {
                let Some(uid) = item.uid else { continue };
                let raw_hdr = item.header().unwrap_or_default();
                let (is_read, is_starred) = flags_to_bools(item.flags());
                let size_bytes = u64::from(item.size.unwrap_or(0));
                let has_bs = !disable_bodystructure && item.bodystructure().is_some();
                let parsed_bs = if has_bs {
                    item.bodystructure()
                        .map(parse_bodystructure)
                        .unwrap_or_default()
                } else {
                    crate::bodystructure::ParsedBodyStructure::default()
                };

                let can_fetch_full_eml = if disable_bodystructure {
                    policy.download_scope == SyncDownloadScope::Full
                        && (max_bytes_cap == 0 || size_bytes <= max_bytes_cap)
                } else {
                    match policy.download_scope {
                        SyncDownloadScope::HeadersOnly => false,
                        // Conservative: if server omitted BODYSTRUCTURE, stay headers_only instead of downloading full .eml.
                        // If BODYSTRUCTURE exceeded our safe nesting limit, degrade to full .eml when within size cap.
                        SyncDownloadScope::BodyOnly => {
                            has_bs
                                && ((parsed_bs.depth_limit_exceeded
                                    && (max_bytes_cap == 0 || size_bytes <= max_bytes_cap))
                                    || (!parsed_bs.depth_limit_exceeded
                                        && parsed_bs.attachments.is_empty()))
                        }
                        SyncDownloadScope::Full => max_bytes_cap == 0 || size_bytes <= max_bytes_cap,
                    }
                };

                if can_fetch_full_eml {
                    full_fetch_uids.push(uid);
                    continue;
                }

                let msg_id = format!("msg_{}", Uuid::new_v4().simple());
                let attachments = attachments_from_parsed_bs(&msg_id, &parsed_bs);
                let mut detail = parse_header_only_bytes_with_imap_host(
                    raw_hdr,
                    ParseEmlParams {
                        id: msg_id,
                        account_id: &account.id,
                        folder_id: &folder.id,
                        imap_uid: Some(uid),
                        eml_rel_path: String::new(),
                        content_sha256: String::new(),
                        is_read,
                        is_starred,
                    },
                    if size_bytes > 0 {
                        size_bytes
                    } else {
                        raw_hdr.len() as u64
                    },
                    attachments,
                    Some(account.imap_host.as_str()),
                );

                if has_bs
                    && !parsed_bs.depth_limit_exceeded
                    && policy.download_scope != SyncDownloadScope::HeadersOnly
                    && let Some((text_body, html_body, snippet)) = fetch_body_sections_on_session(
                        session,
                        uid,
                        &parsed_bs,
                        policy.download_inline_images_kb,
                        cancel,
                    )
                    .await?
                {
                    detail.text_body = text_body;
                    detail.html_body = html_body;
                    detail.header.snippet = snippet;
                    detail.header.sync_state = MessageSyncState::BodyOnly;
                }

                let is_auto_reply = rustyfox_core::eml::is_auto_reply_or_bounce_headers(raw_hdr);
                had_partial_items = true;
                partial_items.push(PartialResolvedItem {
                    uid,
                    detail,
                    is_auto_reply,
                });
            }
        }

        let full_fetches: Vec<_> = if full_fetch_uids.is_empty() {
            Vec::new()
        } else {
            let full_set = format_uid_set(&full_fetch_uids);
            let stream = cancel
                .run(with_imap_timeout("IMAP UID BODY.PEEK[]", async {
                    session
                        .uid_fetch(&full_set, "(UID FLAGS BODY.PEEK[])")
                        .await
                        .map_err(|e| map_imap_err("UID BODY.PEEK[] failed", e))
                }))
                .await?;
            collect_stream_with_idle_timeout_cancellable(
                "IMAP UID BODY.PEEK[]",
                stream,
                IMAP_BODY_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
                cancel,
            )
            .await?
        };

        // Check cancellation right before opening the atomic DB transaction / writing `.eml` files
        // so a cancelled sync never commits a new batch after delete was requested.
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }

        let mut pending_filter_ops: Vec<PendingFilterWriteback> = Vec::new();
        let mut deferred_eml_moves: Vec<rustyfox_storage::PendingEmlMove> = Vec::new();
        let mut written_emls: Vec<String> = Vec::new();
        store
            .begin_tx()
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let batch_res = (|| -> Result<(), ImapError> {
            for item in full_fetches {
                let Some(uid) = item.uid else { continue };
                let Some(raw_eml) = item.body() else { continue };
                let (is_read, is_starred) = flags_to_bools(item.flags());
                let msg_id = format!("msg_{}", Uuid::new_v4().simple());
                let mut detail = parse_eml_bytes_with_imap_host(
                    raw_eml,
                    ParseEmlParams {
                        id: msg_id.clone(),
                        account_id: &account.id,
                        folder_id: &folder.id,
                        imap_uid: Some(uid),
                        eml_rel_path: String::new(),
                        content_sha256: String::new(),
                        is_read,
                        is_starred,
                    },
                    Some(account.imap_host.as_str()),
                );

                let raw_sha256 = hex_sha256(raw_eml);
                if store
                    .rebind_imap_uid_if_duplicate(
                        &folder.id,
                        detail.header.rfc_message_id.as_deref(),
                        Some(&raw_sha256),
                        uid,
                        is_read,
                        is_starred,
                    )
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                {
                    continue;
                }

                let (eml_rel_path, content_sha256) = eml_store
                    .write_eml(&account.id, display_name, detail.header.date_ts, &msg_id, raw_eml)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                written_emls.push(eml_rel_path.clone());
                detail.header.eml_rel_path = eml_rel_path;
                detail.header.content_sha256 = content_sha256;
                detail.header.sync_state = MessageSyncState::Full;

                let is_auto = rustyfox_core::eml::is_auto_reply_or_bounce_headers(raw_eml);
                store
                    .insert_message_with_auto_reply(&detail, is_auto)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                let _ = store.index_calendar_event_from_raw_eml(
                    &detail.header.id,
                    &detail.header.account_id,
                    &detail.header.from_addr,
                    raw_eml,
                );
                if mark_manually_fetched {
                    store
                        .mark_message_manually_fetched(&detail.header.id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                }

                let mut notify_candidate = !suppress_notifications
                    && folder.role == FolderRole::Inbox
                    && folder.last_uid > 0
                    && !is_read;
                if folder.role == FolderRole::Inbox
                    && let Ok((plan, target_fld, pending_move)) =
                        store.apply_filters_to_message_deferred(&detail.header.id, false)
                    && plan.has_matches()
                {
                    summary.filters_matched += 1;
                    if let Some(mv) = pending_move {
                        deferred_eml_moves.push(mv);
                    }
                    if plan.mark_read
                        || plan.move_to_trash
                        || plan.move_to_junk
                        || plan.archive
                        || target_fld.is_some()
                    {
                        notify_candidate = false;
                    }
                    let read_opt = if plan.mark_read {
                        Some(true)
                    } else if plan.mark_unread {
                        Some(false)
                    } else {
                        None
                    };
                    let star_opt = plan.star.then_some(true);
                    let (move_target, ensure_target_folder) = match target_fld.filter(|f| f.imap_name != folder.imap_name) {
                        Some(f) => {
                            let ensure = f.uid_validity.is_none()
                                && f.last_uid == 0
                                && !f.imap_name.eq_ignore_ascii_case("INBOX");
                            (Some(f.imap_name), ensure)
                        }
                        None => (None, false),
                    };
                    if read_opt.is_some() || star_opt.is_some() || move_target.is_some() {
                        pending_filter_ops.push(PendingFilterWriteback {
                            msg_id: detail.header.id.clone(),
                            uid,
                            is_read: read_opt,
                            is_starred: star_opt,
                            target_imap: move_target,
                            ensure_target_folder,
                        });
                    }
                }
                if notify_candidate {
                    summary.newly_fetched_inbox_ids.push(detail.header.id.clone());
                }
                summary.messages_fetched += 1;
            }

            for PartialResolvedItem {
                uid,
                detail,
                is_auto_reply,
            } in partial_items
            {
                if store
                    .rebind_imap_uid_if_duplicate(
                        &folder.id,
                        detail.header.rfc_message_id.as_deref(),
                        None,
                        uid,
                        detail.header.is_read,
                        detail.header.is_starred,
                    )
                    .map_err(|e| ImapError::Protocol(e.to_string()))?
                {
                    continue;
                }
                store
                    .insert_message_with_auto_reply(&detail, is_auto_reply)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                if mark_manually_fetched {
                    store
                        .mark_message_manually_fetched(&detail.header.id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                }
                let mut notify_candidate = !suppress_notifications
                    && folder.role == FolderRole::Inbox
                    && folder.last_uid > 0
                    && !detail.header.is_read;
                if folder.role == FolderRole::Inbox
                    && let Ok((plan, target_fld, pending_move)) =
                        store.apply_filters_to_message_deferred(&detail.header.id, false)
                    && plan.has_matches()
                {
                    summary.filters_matched += 1;
                    if let Some(mv) = pending_move {
                        deferred_eml_moves.push(mv);
                    }
                    if plan.mark_read
                        || plan.move_to_trash
                        || plan.move_to_junk
                        || plan.archive
                        || target_fld.is_some()
                    {
                        notify_candidate = false;
                    }
                    let read_opt = if plan.mark_read {
                        Some(true)
                    } else if plan.mark_unread {
                        Some(false)
                    } else {
                        None
                    };
                    let star_opt = plan.star.then_some(true);
                    let (move_target, ensure_target_folder) = match target_fld.filter(|f| f.imap_name != folder.imap_name) {
                        Some(f) => {
                            let ensure = f.uid_validity.is_none()
                                && f.last_uid == 0
                                && !f.imap_name.eq_ignore_ascii_case("INBOX");
                            (Some(f.imap_name), ensure)
                        }
                        None => (None, false),
                    };
                    if read_opt.is_some() || star_opt.is_some() || move_target.is_some() {
                        pending_filter_ops.push(PendingFilterWriteback {
                            msg_id: detail.header.id.clone(),
                            uid,
                            is_read: read_opt,
                            is_starred: star_opt,
                            target_imap: move_target,
                            ensure_target_folder,
                        });
                    }
                }
                if notify_candidate {
                    summary.newly_fetched_inbox_ids.push(detail.header.id.clone());
                }
                summary.messages_fetched += 1;
            }

            for op in pending_filter_ops {
                if op.is_read.is_some() || op.is_starred.is_some() {
                    let payload = serde_json::json!({
                        "is_read": op.is_read,
                        "is_starred": op.is_starred,
                    })
                    .to_string();
                    store
                        .enqueue_imap_op_for_message(
                            &account.id,
                            "set_flags",
                            &folder.imap_name,
                            None,
                            op.uid,
                            &payload,
                            "",
                            Some(&op.msg_id),
                        )
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    filter_writebacks_enqueued = true;
                }
                if let Some(target_imap) = op.target_imap {
                    let payload = if op.ensure_target_folder {
                        r#"{"ensure_target_folder":true}"#
                    } else {
                        "{}"
                    };
                    store
                        .enqueue_imap_op_for_message(
                            &account.id,
                            "move",
                            &folder.imap_name,
                            Some(&target_imap),
                            op.uid,
                            payload,
                            "",
                            Some(&op.msg_id),
                        )
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    filter_writebacks_enqueued = true;
                }
            }

            Ok(())
        })();

        match batch_res.and_then(|()| {
            store
                .commit_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))
        }) {
            Ok(()) => {
                store.apply_pending_eml_moves(&deferred_eml_moves);
            }
            Err(e) => {
                let _ = store.rollback_tx();
                for rel in written_emls {
                    let _ = eml_store.delete_eml(&rel);
                }
                return Err(e);
            }
        }
    }

    Ok((filter_writebacks_enqueued, had_partial_items))
}

/// Temporarily fetch older messages in a folder beyond the configured time window without changing policy.
pub async fn sync_folder_older_messages(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    folder_id: &str,
    limit: usize,
) -> Result<SyncSummary, ImapError> {
    sync_folder_older_messages_cancellable(
        store,
        eml_store,
        account,
        password,
        folder_id,
        limit,
        SyncCancelReceiver::never(),
    )
    .await
}

pub async fn sync_folder_older_messages_cancellable(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    folder_id: &str,
    limit: usize,
    mut cancel: SyncCancelReceiver,
) -> Result<SyncSummary, ImapError> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        if account.kind != AccountKind::Imap {
            return Ok(SyncSummary::default());
        }
        let folder = store
            .get_folder(folder_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
            .ok_or_else(|| ImapError::Protocol(format!("folder not found: {folder_id}")))?;
        if folder.account_id != account.id {
            return Err(ImapError::Protocol(format!(
                "folder '{folder_id}' does not belong to account '{}'",
                account.id
            )));
        }
        let policy = store
            .get_account_sync_policy(&account.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let (oldest_date, min_uid_opt) = store
            .get_oldest_folder_date_and_uid(folder_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let local_rows = store
            .list_folder_uid_states(folder_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let local_uids: HashSet<u32> = local_rows.into_iter().map(|(_, u, _, _)| u).collect();

        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, caps) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let res = sync_folder_older_on_session_cancellable(
            store,
            eml_store,
            account,
            &mut session,
            &caps,
            &folder,
            &policy,
            oldest_date,
            min_uid_opt,
            &local_uids,
            limit,
            &mut cancel,
        )
        .await;
        if !cancel.is_cancelled() && !matches!(res, Err(ImapError::Cancelled)) {
            logout_with_timeout(&mut session).await;
            store
                .refresh_folder_unread_count(folder_id)
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
        }
        res
    })
    .await
}

#[allow(clippy::too_many_arguments, dead_code)]
pub(super) async fn sync_folder_older_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    folder: &Folder,
    policy: &AccountSyncPolicy,
    oldest_date: Option<i64>,
    min_uid_opt: Option<u32>,
    local_uids: &HashSet<u32>,
    limit: usize,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut never = SyncCancelReceiver::never();
    sync_folder_older_on_session_cancellable(
        store,
        eml_store,
        account,
        session,
        caps,
        folder,
        policy,
        oldest_date,
        min_uid_opt,
        local_uids,
        limit,
        &mut never,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn sync_folder_older_on_session_cancellable<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    folder: &Folder,
    policy: &AccountSyncPolicy,
    oldest_date: Option<i64>,
    min_uid_opt: Option<u32>,
    local_uids: &HashSet<u32>,
    limit: usize,
    cancel: &mut SyncCancelReceiver,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let mailbox = cancel
        .run(with_imap_timeout("IMAP SELECT OLDER", async {
            session
                .select(&folder.imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("SELECT '{}' failed", folder.imap_name), e))
        }))
        .await?;

    if let Some(remote_uv) = mailbox.uid_validity
        && folder.uid_validity.is_some_and(|local_uv| local_uv != remote_uv)
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{}' ({:?} -> {remote_uv}); run a full sync before loading older messages",
            folder.imap_name, folder.uid_validity
        )));
    }

    let mut older_uids: Vec<u32> = Vec::new();
    if mailbox.exists > 0 {
        if let Some(oldest_ts) = oldest_date {
            let before_str = format_imap_date_utc(oldest_ts.saturating_add(86_400));
            match cancel
                .run(with_imap_timeout("IMAP UID SEARCH BEFORE", async {
                    session
                        .uid_search(&format!("BEFORE {before_str}"))
                        .await
                        .map_err(|e| map_imap_err("UID SEARCH BEFORE failed", e))
                }))
                .await
            {
                Ok(found) => {
                    older_uids.extend(found.into_iter().filter(|u| !local_uids.contains(u)));
                }
                Err(ImapError::Cancelled) => return Err(ImapError::Cancelled),
                Err(_) => {}
            }
        }
        if older_uids.is_empty() {
            let fallback_range = match min_uid_opt {
                Some(min_u) if min_u > 1 => Some(format!("1:{}", min_u - 1)),
                Some(_) => None,
                None => Some("1:*".to_string()),
            };
            if let Some(range) = fallback_range {
                let metas: Vec<_> = {
                    let stream = cancel
                        .run(with_imap_timeout("IMAP UID OLDER FALLBACK", async {
                            session
                                .uid_fetch(&range, "(UID)")
                                .await
                                .map_err(|e| map_imap_err("UID OLDER fetch failed", e))
                        }))
                        .await?;
                    collect_stream_with_idle_timeout_cancellable(
                        "IMAP UID OLDER FALLBACK",
                        stream,
                        IMAP_STREAM_IDLE_TIMEOUT,
                        IMAP_STREAM_MAX_TOTAL,
                        cancel,
                    )
                    .await?
                };
                older_uids.extend(
                    metas
                        .into_iter()
                        .filter_map(|m| m.uid)
                        .filter(|u| !local_uids.contains(u)),
                );
            }
        }
    }

    older_uids.sort_unstable_by(|a, b| b.cmp(a));
    if limit > 0 && older_uids.len() > limit {
        older_uids.truncate(limit);
    }

    let mut summary = SyncSummary {
        account_id: account.id.clone(),
        folders_synced: 1,
        ..SyncSummary::default()
    };
    let display_name = if !folder.display_name.trim().is_empty() {
        folder.display_name.clone()
    } else {
        folder.imap_name.clone()
    };
    let (writebacks_enqueued, _) = fetch_and_store_uids_with_policy_inner(
        store,
        eml_store,
        account,
        session,
        folder,
        &display_name,
        &older_uids,
        policy,
        false,
        true,
        true,
        1,
        1,
        None,
        &mut summary,
        cancel,
    )
    .await?;

    if writebacks_enqueued {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        if let Err(ImapError::Cancelled) =
            flush_pending_imap_ops_on_session_cancellable(store, session, caps, &account.id, cancel)
                .await
        {
            return Err(ImapError::Cancelled);
        }
    }
    Ok(summary)
}


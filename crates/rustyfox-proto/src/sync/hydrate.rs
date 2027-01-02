use super::*;
use super::store::{attachments_from_parsed_bs, fetch_body_sections_on_session};

/// On-demand hydration of a `headers_only` or `body_only` IMAP message into `body_only` or full `.eml` SSOT.
pub async fn hydrate_message_from_imap(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    message_id: &str,
    download_full: bool,
) -> Result<MessageDetail, ImapError> {
    hydrate_message_from_imap_cancellable(
        store,
        eml_store,
        account,
        password,
        message_id,
        download_full,
        SyncCancelReceiver::never(),
    )
    .await
}

pub async fn hydrate_message_from_imap_cancellable(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    message_id: &str,
    download_full: bool,
    mut cancel: SyncCancelReceiver,
) -> Result<MessageDetail, ImapError> {
    Box::pin(async move {
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let mut existing = store
            .get_message_detail(message_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
            .ok_or_else(|| ImapError::Protocol(format!("message not found: {message_id}")))?;
        if existing.header.sync_state == MessageSyncState::Full && !existing.header.eml_rel_path.is_empty() {
            return Ok(existing);
        }
        let mut folder = store
            .get_folder(&existing.header.folder_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
            .ok_or_else(|| ImapError::Protocol("folder not found for message".into()))?;
        if existing.header.imap_uid.is_none() {
            let Some((_, origin_imap, origin_uid)) = store
                .get_pending_move_origin(&existing.header.id)
                .map_err(|e| ImapError::Protocol(e.to_string()))?
            else {
                return Err(ImapError::Protocol(
                    "cannot hydrate offline message without IMAP UID".into(),
                ));
            };
            existing.header.imap_uid = Some(origin_uid);
            folder.imap_name = origin_imap;
        }
        let policy = store
            .get_account_sync_policy(&account.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;

        let client = cancel.run(connect_imap_tls(account)).await?;
        let (mut session, _caps) = cancel
            .run(login_and_prepare_session(
                client,
                &account.username,
                password,
                account.send_imap_id,
            ))
            .await?;
        let mut reconnector = TlsAccountReconnector { account, password };
        let res = hydrate_message_with_reconnect_cancellable(
            store,
            eml_store,
            account,
            &mut session,
            &existing,
            &folder,
            &policy,
            download_full,
            Some(&mut reconnector),
            &mut cancel,
        )
        .await;
        if !cancel.is_cancelled() && !matches!(res, Err(ImapError::Cancelled)) {
            logout_with_timeout(&mut session).await;
        }
        res
    })
    .await
}

#[allow(clippy::too_many_arguments, dead_code)]
pub(super) async fn hydrate_message_with_reconnect<T, R>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    policy: &AccountSyncPolicy,
    download_full: bool,
    reconnector: Option<&mut R>,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    let mut never = SyncCancelReceiver::never();
    hydrate_message_with_reconnect_cancellable(
        store,
        eml_store,
        account,
        session,
        existing,
        folder,
        policy,
        download_full,
        reconnector,
        &mut never,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn hydrate_message_with_reconnect_cancellable<T, R>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    policy: &AccountSyncPolicy,
    download_full: bool,
    mut reconnector: Option<&mut R>,
    cancel: &mut SyncCancelReceiver,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
    R: ImapReconnector<T>,
{
    match hydrate_message_on_session_cancellable(
        store,
        eml_store,
        account,
        session,
        existing,
        folder,
        policy,
        download_full,
        cancel,
    )
    .await
    {
        Ok(detail) => Ok(detail),
        Err(ImapError::Cancelled) => Err(ImapError::Cancelled),
        Err(err)
            if !download_full
                && (is_bodystructure_missing_or_empty(&err)
                    || (is_bodystructure_parse_error(&err) && reconnector.is_some())) =>
        {
            let cap = if policy.max_auto_download_mb > 0 {
                u64::from(policy.max_auto_download_mb) * 1024 * 1024
            } else {
                BS_FALLBACK_AUTO_HYDRATE_CAP_BYTES
            };
            if existing.header.size_bytes > cap {
                return Err(ImapError::Protocol(format!(
                    "BODYSTRUCTURE unsupported by server and message size ({} bytes) exceeds auto-hydration cap ({} bytes); please download full message",
                    existing.header.size_bytes, cap
                )));
            }
            if is_bodystructure_parse_error(&err) {
                eprintln!(
                    "[imap] hydrate BODYSTRUCTURE failed for message {}, reconnecting with full fetch fallback: {err}",
                    existing.header.id
                );
                let (new_sess, _caps) = cancel
                    .run(reconnector.as_mut().expect("checked is_some").reconnect())
                    .await?;
                *session = new_sess;
            } else {
                eprintln!(
                    "[imap] hydrate BODYSTRUCTURE missing/empty for message {}, falling back to full fetch on current session: {err}",
                    existing.header.id
                );
            }
            hydrate_message_on_session_cancellable(
                store,
                eml_store,
                account,
                session,
                existing,
                folder,
                policy,
                true,
                cancel,
            )
            .await
        }
        Err(err) => Err(err),
    }
}

#[allow(clippy::too_many_arguments)]
async fn hydrate_full_eml_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    uid: u32,
    cancel: &mut SyncCancelReceiver,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let uid_str = uid.to_string();
    let message_id = existing.header.id.as_str();
    let fetches: Vec<_> = {
        let stream = cancel
            .run(with_imap_timeout("IMAP UID HYDRATE FULL", async {
                session
                    .uid_fetch(&uid_str, "(UID FLAGS BODY.PEEK[])")
                    .await
                    .map_err(|e| map_imap_err("UID BODY.PEEK[] hydrate failed", e))
            }))
            .await?;
        collect_stream_with_idle_timeout_cancellable(
            "IMAP UID HYDRATE FULL",
            stream,
            IMAP_BODY_IDLE_TIMEOUT,
            IMAP_STREAM_MAX_TOTAL,
            cancel,
        )
        .await?
    };
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let item = fetches
        .into_iter()
        .find(|f| f.uid == Some(uid) && f.body().is_some())
        .ok_or_else(|| ImapError::Protocol(format!("UID {uid} missing on IMAP server")))?;
    let raw_eml = item
        .body()
        .ok_or_else(|| ImapError::Protocol("empty BODY[] during hydration".into()))?;
    let folder_seg = if !folder.display_name.trim().is_empty() {
        folder.display_name.as_str()
    } else {
        folder.imap_name.as_str()
    };
    let mut parsed = parse_eml_bytes_with_imap_host(
        raw_eml,
        ParseEmlParams {
            id: existing.header.id.clone(),
            account_id: &account.id,
            folder_id: &folder.id,
            imap_uid: Some(uid),
            eml_rel_path: String::new(),
            content_sha256: String::new(),
            is_read: existing.header.is_read,
            is_starred: existing.header.is_starred,
        },
        Some(account.imap_host.as_str()),
    );
    let (eml_rel_path, content_sha256) = eml_store
        .write_eml(
            &account.id,
            folder_seg,
            parsed.header.date_ts,
            message_id,
            raw_eml,
        )
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    parsed.header.eml_rel_path = eml_rel_path;
    parsed.header.content_sha256 = content_sha256;
    parsed.header.sync_state = MessageSyncState::Full;
    if let Err(e) = store.upgrade_message_to_full(message_id, &parsed) {
        let _ = eml_store.delete_eml(&parsed.header.eml_rel_path);
        return Err(ImapError::Protocol(e.to_string()));
    }
    let _ = store.index_calendar_event_from_raw_eml(
        message_id,
        &parsed.header.account_id,
        &parsed.header.from_addr,
        raw_eml,
    );
    store
        .get_message_detail(message_id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .ok_or_else(|| ImapError::Protocol("message disappeared after hydration".into()))
}

#[allow(clippy::too_many_arguments, dead_code)]
pub(crate) async fn hydrate_message_on_session<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    policy: &AccountSyncPolicy,
    download_full: bool,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    let mut never = SyncCancelReceiver::never();
    hydrate_message_on_session_cancellable(
        store,
        eml_store,
        account,
        session,
        existing,
        folder,
        policy,
        download_full,
        &mut never,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn hydrate_message_on_session_cancellable<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    existing: &MessageDetail,
    folder: &Folder,
    policy: &AccountSyncPolicy,
    download_full: bool,
    cancel: &mut SyncCancelReceiver,
) -> Result<MessageDetail, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    if cancel.is_cancelled() {
        return Err(ImapError::Cancelled);
    }
    let Some(uid) = existing.header.imap_uid else {
        return Err(ImapError::Protocol(
            "cannot hydrate offline message without IMAP UID".into(),
        ));
    };
    let mailbox = cancel
        .run(with_imap_timeout("IMAP SELECT HYDRATE", async {
            session
                .select(&folder.imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("SELECT '{}' failed", folder.imap_name), e))
        }))
        .await?;
    if let (Some(expected_uv), Some(actual_uv)) = (folder.uid_validity, mailbox.uid_validity)
        && expected_uv != actual_uv
    {
        return Err(ImapError::Protocol(format!(
            "UIDVALIDITY changed for '{}' (local={}, server={}); sync folder before hydrating",
            folder.imap_name, expected_uv, actual_uv
        )));
    }

    let uid_str = uid.to_string();
    let message_id = existing.header.id.as_str();
    if download_full {
        hydrate_full_eml_on_session(
            store, eml_store, account, session, existing, folder, uid, cancel,
        )
        .await
    } else {
        let fetches: Vec<_> = {
            let stream = cancel
                .run(with_imap_timeout("IMAP UID BODYSTRUCTURE HYDRATE", async {
                    session
                        .uid_fetch(&uid_str, "(UID BODYSTRUCTURE)")
                        .await
                        .map_err(|e| map_imap_err("UID BODYSTRUCTURE hydrate failed", e))
                }))
                .await?;
            collect_stream_with_idle_timeout_cancellable(
                "IMAP UID BODYSTRUCTURE HYDRATE",
                stream,
                IMAP_STREAM_IDLE_TIMEOUT,
                IMAP_STREAM_MAX_TOTAL,
                cancel,
            )
            .await?
        };
        let bs_item = fetches
            .into_iter()
            .find(|f| f.uid == Some(uid) && f.bodystructure().is_some())
            .ok_or_else(|| ImapError::Protocol("missing BODYSTRUCTURE on server".into()))?;
        let parsed_bs = parse_bodystructure(bs_item.bodystructure().expect("checked"));
        if parsed_bs.depth_limit_exceeded {
            // Gracefully degrade to full BODY.PEEK[] download so deeply nested messages
            // remain viewable without descending past MAX_BODYSTRUCTURE_DEPTH.
            return hydrate_full_eml_on_session(
                store, eml_store, account, session, existing, folder, uid, cancel,
            )
            .await;
        }
        let Some((text_body, html_body, snippet)) = fetch_body_sections_on_session(
            session,
            uid,
            &parsed_bs,
            policy.download_inline_images_kb,
            cancel,
        )
        .await?
        else {
            return Err(ImapError::Protocol(
                "IMAP server returned no body sections; keeping message as headers_only".into(),
            ));
        };
        if cancel.is_cancelled() {
            return Err(ImapError::Cancelled);
        }
        let refreshed_atts = attachments_from_parsed_bs(message_id, &parsed_bs);
        store
            .upgrade_message_to_body_only(
                message_id,
                &text_body,
                html_body.as_deref(),
                &snippet,
                Some(&refreshed_atts),
            )
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        store
            .get_message_detail(message_id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?
            .ok_or_else(|| ImapError::Protocol("message disappeared after body hydration".into()))
    }
}

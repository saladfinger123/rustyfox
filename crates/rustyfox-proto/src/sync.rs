use std::collections::{HashMap, HashSet};

use async_imap::Session;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    mime::{decode_mutf7_folder, infer_folder_role},
    model::{Account, AccountKind, Folder, FolderRole},
};
use rustyfox_storage::{EmlStore, StorageStore, eml_store::hex_sha256};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use uuid::Uuid;

use crate::imap::{
    IMAP_BODY_IDLE_TIMEOUT, IMAP_STREAM_IDLE_TIMEOUT, IMAP_STREAM_MAX_TOTAL, ImapError,
    collect_stream_with_idle_timeout, connect_imap_tls, flush_pending_imap_ops_on_session,
    format_uid_set, login_and_prepare_session, logout_with_timeout, map_imap_err,
    name_attributes_to_rfc_strings, with_imap_timeout,
};

const SYNC_BATCH_SIZE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    Full,
    IncrementalInbox,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct SyncSummary {
    pub account_id: String,
    pub folders_synced: usize,
    pub messages_fetched: usize,
    pub filters_matched: usize,
    #[serde(default)]
    pub newly_fetched_inbox_ids: Vec<String>,
}

fn flags_to_bools<'a>(flags: impl Iterator<Item = async_imap::types::Flag<'a>>) -> (bool, bool) {
    let mut is_read = false;
    let mut is_starred = false;
    for flag in flags {
        match flag {
            async_imap::types::Flag::Seen => is_read = true,
            async_imap::types::Flag::Flagged => is_starred = true,
            _ => {}
        }
    }
    (is_read, is_starred)
}

/// Perform full two-phase IMAP UID sync across all folders for an online IMAP account:
/// 1) `UID FETCH 1:* (UID FLAGS)` reconciles flag updates & expunged messages, and discovers missing UIDs.
/// 2) Fetches missing UIDs newest-first in batches of 16 with `(UID FLAGS BODY.PEEK[])` and atomic SQLite transactions.
pub async fn sync_account_imap(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
) -> Result<SyncSummary, ImapError> {
    sync_account_imap_with_mode(
        store,
        eml_store,
        account,
        password,
        max_per_folder,
        SyncMode::Full,
    )
    .await
}

pub async fn sync_account_imap_with_mode(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
    mode: SyncMode,
) -> Result<SyncSummary, ImapError> {
    if account.kind != AccountKind::Imap {
        return Ok(SyncSummary {
            account_id: account.id.clone(),
            folders_synced: 0,
            messages_fetched: 0,
            filters_matched: 0,
            newly_fetched_inbox_ids: Vec::new(),
        });
    }

    let client = connect_imap_tls(account).await?;
    let (mut session, caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let summary = sync_session_imap_with_mode(
        store,
        eml_store,
        account,
        &mut session,
        &caps,
        max_per_folder,
        mode,
    )
    .await?;
    logout_with_timeout(&mut session).await;
    Ok(summary)
}

pub async fn sync_session_imap<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    max_per_folder: usize,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    sync_session_imap_with_mode(
        store,
        eml_store,
        account,
        session,
        caps,
        max_per_folder,
        SyncMode::Full,
    )
    .await
}

pub async fn sync_session_imap_with_mode<T>(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    session: &mut Session<T>,
    caps: &[String],
    max_per_folder: usize,
    mode: SyncMode,
) -> Result<SyncSummary, ImapError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug,
{
    // Flush any offline local writebacks before fetching remote state so local edits win cleanly.
    if let Err(err) = flush_pending_imap_ops_on_session(store, session, caps, &account.id).await {
        if matches!(err, ImapError::Io(_) | ImapError::Tls(_)) {
            return Err(err);
        }
        eprintln!(
            "[imap] flush_pending_imap_ops warning for account {}: {}",
            account.id, err
        );
    }

    let pending_uids_by_folder: HashMap<String, HashSet<u32>> = store
        .list_pending_imap_ops(&account.id)
        .map_err(|e| ImapError::Protocol(e.to_string()))?
        .into_iter()
        .fold(HashMap::new(), |mut acc, op| {
            acc.entry(op.src_folder_imap).or_default().insert(op.uid);
            acc
        });

    let folders_to_sync: Vec<Folder> = match mode {
        SyncMode::IncrementalInbox => {
            let inbox = match store
                .find_folder_by_role(&account.id, FolderRole::Inbox)
                .map_err(|e| ImapError::Protocol(e.to_string()))?
            {
                Some(f) => f,
                None => store
                    .get_or_create_folder(&account.id, "INBOX", FolderRole::Inbox)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?,
            };
            vec![inbox]
        }
        SyncMode::Full => {
            let raw_folders: Vec<_> = {
                let stream = with_imap_timeout("IMAP LIST", async {
                    session
                        .list(Some(""), Some("*"))
                        .await
                        .map_err(|e| map_imap_err("LIST failed", e))
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP LIST",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                )
                .await?
            };

            let mut resolved = Vec::with_capacity(raw_folders.len());
            for mbox in raw_folders {
                let imap_name = mbox.name().to_string();
                let display_name = decode_mutf7_folder(&imap_name);
                let attr_strs = name_attributes_to_rfc_strings(mbox.attributes());
                if attr_strs
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case("\\noselect"))
                {
                    continue;
                }
                let attr_refs: Vec<&str> = attr_strs.iter().map(String::as_str).collect();
                let role = infer_folder_role(&display_name, &attr_refs);

                let mut folder = store
                    .get_or_create_folder(&account.id, &imap_name, role)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                folder.display_name = display_name;
                folder.role = role;
                resolved.push(folder);
            }
            resolved
        }
    };

    let mut summary = SyncSummary {
        account_id: account.id.clone(),
        folders_synced: 0,
        messages_fetched: 0,
        filters_matched: 0,
        newly_fetched_inbox_ids: Vec::new(),
    };

    for mut folder in folders_to_sync {
        let imap_name = folder.imap_name.clone();
        let display_name = folder.display_name.clone();

        let mailbox = match with_imap_timeout("IMAP SELECT", async {
            session
                .select(&imap_name)
                .await
                .map_err(|e| map_imap_err(&format!("SELECT '{imap_name}' failed"), e))
        })
        .await
        {
            Ok(m) => m,
            Err(mapped) => {
                if matches!(mapped, ImapError::Io(_) | ImapError::Tls(_)) {
                    return Err(mapped);
                }
                continue;
            }
        };

        let mut pre_reset_ids: Option<Vec<String>> = None;
        if let Some(remote_uv) = mailbox.uid_validity {
            if folder.uid_validity.is_some_and(|local_uv| local_uv != remote_uv) {
                pre_reset_ids = Some(
                    store
                        .list_folder_message_ids(&folder.id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?,
                );
                store
                    .clear_folder_imap_uids(&folder.id, Some(remote_uv))
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                folder.uid_validity = Some(remote_uv);
                folder.last_uid = 0;
            } else if folder.uid_validity.is_none() {
                folder.uid_validity = Some(remote_uv);
            }
        }

        // Incremental INBOX fetch uses `<last_uid+1>:*` when we have an established UID watermark;
        // first sync (`last_uid == 0`) or UIDVALIDITY reset runs full `1:*` phase-1 reconciliation.
        let use_incremental_range = mode == SyncMode::IncrementalInbox && folder.last_uid > 0;

        let local_rows = store
            .list_folder_uid_states(&folder.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let local_by_uid: HashMap<u32, (String, bool, bool)> = local_rows
            .into_iter()
            .map(|(id, uid, read, starred)| (uid, (id, read, starred)))
            .collect();

        let mut missing_uids: Vec<u32> = Vec::new();
        let mut remote_max_uid = folder.last_uid;

        if use_incremental_range {
            if mailbox.exists > 0 {
                let uid_range = format!("{}:*", folder.last_uid.saturating_add(1));
                let meta_fetches: Vec<_> = {
                    let stream = with_imap_timeout("IMAP UID FLAGS INCREMENTAL", async {
                        session
                            .uid_fetch(&uid_range, "(UID FLAGS)")
                            .await
                            .map_err(|e| {
                                map_imap_err(
                                    &format!("UID FLAGS incremental fetch failed for '{imap_name}'"),
                                    e,
                                )
                            })
                    })
                    .await?;
                    collect_stream_with_idle_timeout(
                        "IMAP UID FLAGS INCREMENTAL",
                        stream,
                        IMAP_STREAM_IDLE_TIMEOUT,
                        IMAP_STREAM_MAX_TOTAL,
                    )
                    .await?
                };

                let pending_uids = pending_uids_by_folder.get(&imap_name);
                for item in meta_fetches {
                    let Some(uid) = item.uid else {
                        continue;
                    };
                    // RFC 3501 returns the highest existing UID when `<last_uid+1>:*` has no newer UIDs.
                    if uid <= folder.last_uid {
                        continue;
                    }
                    remote_max_uid = remote_max_uid.max(uid);
                    let is_pending = pending_uids.is_some_and(|s| s.contains(&uid));
                    if !is_pending && !local_by_uid.contains_key(&uid) {
                        missing_uids.push(uid);
                    }
                }
            }
        } else if mailbox.exists > 0 {
            let meta_fetches: Vec<_> = {
                let stream = with_imap_timeout("IMAP UID FLAGS", async {
                    session
                        .uid_fetch("1:*", "(UID FLAGS)")
                        .await
                        .map_err(|e| map_imap_err(&format!("UID FLAGS fetch failed for '{imap_name}'"), e))
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP UID FLAGS",
                    stream,
                    IMAP_STREAM_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                )
                .await?
            };

            let pending_uids = pending_uids_by_folder.get(&imap_name);
            let mut remote_uids = HashSet::with_capacity(meta_fetches.len());
            let mut flag_updates: Vec<(String, bool, bool)> = Vec::new();

            for item in meta_fetches {
                let Some(uid) = item.uid else {
                    continue;
                };
                remote_uids.insert(uid);
                remote_max_uid = remote_max_uid.max(uid);
                let is_pending = pending_uids.is_some_and(|s| s.contains(&uid));
                let (remote_read, remote_starred) = flags_to_bools(item.flags());
                if let Some((msg_id, local_read, local_starred)) = local_by_uid.get(&uid) {
                    if !is_pending
                        && (*local_read != remote_read || *local_starred != remote_starred)
                    {
                        flag_updates.push((msg_id.clone(), remote_read, remote_starred));
                    }
                } else if !is_pending {
                    missing_uids.push(uid);
                }
            }

            if remote_uids.is_empty() {
                return Err(ImapError::Protocol(format!(
                    "UID FLAGS fetch returned no UIDs for non-empty folder '{imap_name}' (exists={})",
                    mailbox.exists
                )));
            }

            let expunged_ids: Vec<String> = local_by_uid
                .iter()
                .filter(|(uid, _)| !remote_uids.contains(uid))
                .map(|(_, (id, _, _))| id.clone())
                .collect();

            if !flag_updates.is_empty() || !expunged_ids.is_empty() {
                let mut emls_to_unlink: Vec<String> = Vec::new();
                store
                    .begin_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                let phase1_res = (|| -> Result<(), ImapError> {
                    for (id, r, s) in flag_updates {
                        store
                            .set_message_flags_quiet(&id, Some(r), Some(s))
                            .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    }
                    for id in expunged_ids {
                        if let Some((_, rel)) = store
                            .delete_message_db_only(&id)
                            .map_err(|e| ImapError::Protocol(e.to_string()))?
                            && !rel.is_empty()
                        {
                            emls_to_unlink.push(rel);
                        }
                    }
                    Ok(())
                })();
                match phase1_res {
                    Ok(()) => {
                        store
                            .commit_tx()
                            .map_err(|e| ImapError::Protocol(e.to_string()))?;
                        for rel in emls_to_unlink {
                            let _ = eml_store.delete_eml(&rel);
                        }
                    }
                    Err(e) => {
                        let _ = store.rollback_tx();
                        return Err(e);
                    }
                }
            }
        } else if !local_by_uid.is_empty() {
            let mut emls_to_unlink: Vec<String> = Vec::new();
            store
                .begin_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            let clear_res = (|| -> Result<(), ImapError> {
                for (_, (id, _, _)) in local_by_uid {
                    if let Some((_, rel)) = store
                        .delete_message_db_only(&id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?
                        && !rel.is_empty()
                    {
                        emls_to_unlink.push(rel);
                    }
                }
                Ok(())
            })();
            match clear_res {
                Ok(()) => {
                    store
                        .commit_tx()
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    for rel in emls_to_unlink {
                        let _ = eml_store.delete_eml(&rel);
                    }
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            }
        }

        // Phase 2: Fetch missing UIDs newest-first in batches of 16 with BODY.PEEK[].
        missing_uids.sort_unstable_by(|a, b| b.cmp(a));
        let truncated_incremental = use_incremental_range && max_per_folder > 0 && missing_uids.len() > max_per_folder;
        if max_per_folder > 0 && missing_uids.len() > max_per_folder {
            missing_uids.truncate(max_per_folder);
        }

        struct PendingFilterWriteback {
            uid: u32,
            is_read: Option<bool>,
            is_starred: Option<bool>,
            target_imap: Option<String>,
        }

        let mut filter_writebacks_enqueued = false;
        for chunk in missing_uids.chunks(SYNC_BATCH_SIZE) {
            let uid_set = format_uid_set(chunk);
            let fetches: Vec<_> = {
                let stream = with_imap_timeout("IMAP UID BODY.PEEK[]", async {
                    session
                        .uid_fetch(&uid_set, "(UID FLAGS BODY.PEEK[])")
                        .await
                        .map_err(|e| map_imap_err("UID BODY.PEEK[] failed", e))
                })
                .await?;
                collect_stream_with_idle_timeout(
                    "IMAP UID BODY.PEEK[]",
                    stream,
                    IMAP_BODY_IDLE_TIMEOUT,
                    IMAP_STREAM_MAX_TOTAL,
                )
                .await?
            };

            let mut pending_filter_ops: Vec<PendingFilterWriteback> = Vec::new();
            let mut written_emls: Vec<String> = Vec::new();
            store
                .begin_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            let batch_res = (|| -> Result<(), ImapError> {
                for item in fetches {
                    let Some(uid) = item.uid else {
                        continue;
                    };
                    let Some(raw_eml) = item.body() else {
                        continue;
                    };
                    let (is_read, is_starred) = flags_to_bools(item.flags());
                    let msg_id = format!("msg_{}", Uuid::new_v4().simple());
                    let mut detail = parse_eml_bytes(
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
                    );

                    let raw_sha256 = hex_sha256(raw_eml);
                    // Rebind existing message after UIDVALIDITY reset instead of creating duplicates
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
                        .write_eml(&account.id, &display_name, detail.header.date_ts, &msg_id, raw_eml)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    written_emls.push(eml_rel_path.clone());
                    detail.header.eml_rel_path = eml_rel_path;
                    detail.header.content_sha256 = content_sha256;

                    store
                        .insert_message(&detail)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    let mut notify_candidate = folder.role == FolderRole::Inbox
                        && folder.last_uid > 0
                        && !is_read;
                    if folder.role == FolderRole::Inbox
                        && let Ok((plan, target_fld)) =
                            store.apply_filters_to_message_with_target(&detail.header.id, false)
                        && plan.has_matches()
                    {
                        summary.filters_matched += 1;
                        if target_fld.is_some()
                            && let Ok(Some(moved)) = store.get_message_detail(&detail.header.id)
                            && !moved.header.eml_rel_path.is_empty()
                        {
                            written_emls.push(moved.header.eml_rel_path);
                        }
                        if plan.mark_read || plan.move_to_trash || plan.move_to_junk {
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
                        let move_target = target_fld
                            .filter(|f| f.imap_name != imap_name)
                            .map(|f| f.imap_name);
                        if read_opt.is_some() || star_opt.is_some() || move_target.is_some() {
                            pending_filter_ops.push(PendingFilterWriteback {
                                uid,
                                is_read: read_opt,
                                is_starred: star_opt,
                                target_imap: move_target,
                            });
                        }
                    }
                    if notify_candidate {
                        summary.newly_fetched_inbox_ids.push(detail.header.id.clone());
                    }
                    summary.messages_fetched += 1;
                }
                Ok(())
            })();
            match batch_res.and_then(|()| {
                store
                    .commit_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))
            }) {
                Ok(()) => {}
                Err(e) => {
                    let _ = store.rollback_tx();
                    for rel in written_emls {
                        let _ = eml_store.delete_eml(&rel);
                    }
                    return Err(e);
                }
            }
            // Enqueue remote IMAP writebacks for matched Inbox filters so next sync never re-fetches/reverts them.
            for op in pending_filter_ops {
                if op.is_read.is_some() || op.is_starred.is_some() {
                    let payload = serde_json::json!({
                        "is_read": op.is_read,
                        "is_starred": op.is_starred,
                    })
                    .to_string();
                    let _ = store.enqueue_imap_op(
                        &account.id,
                        "set_flags",
                        &imap_name,
                        None,
                        op.uid,
                        &payload,
                        "",
                    );
                    filter_writebacks_enqueued = true;
                }
                if let Some(target_imap) = op.target_imap {
                    let _ = store.enqueue_imap_op(
                        &account.id,
                        "move",
                        &imap_name,
                        Some(&target_imap),
                        op.uid,
                        "{}",
                        "",
                    );
                    filter_writebacks_enqueued = true;
                }
            }
        }

        if !truncated_incremental
            && let Some(candidate_ids) = pre_reset_ids
        {
            let mut ghost_emls: Vec<String> = Vec::new();
            store
                .begin_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            let prune_res = (|| -> Result<(), ImapError> {
                for id in candidate_ids {
                    if store
                        .is_message_imap_uid_null(&id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?
                        && let Some((_, rel)) = store
                            .delete_message_db_only(&id)
                            .map_err(|e| ImapError::Protocol(e.to_string()))?
                        && !rel.is_empty()
                    {
                        ghost_emls.push(rel);
                    }
                }
                Ok(())
            })();
            match prune_res.and_then(|()| {
                store
                    .commit_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))
            }) {
                Ok(()) => {
                    for rel in ghost_emls {
                        let _ = eml_store.delete_eml(&rel);
                    }
                }
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            }
        }

        if !truncated_incremental {
            folder.last_uid = remote_max_uid;
        }
        store
            .upsert_folder(&folder)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        if filter_writebacks_enqueued {
            let _ = flush_pending_imap_ops_on_session(store, session, caps, &account.id).await;
        }
        summary.folders_synced += 1;
    }

    store
        .refresh_folder_unread_counts()
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_imap::Client;
    use rustyfox_core::model::TlsMode;
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::{TcpListener, TcpStream},
    };

    #[derive(Clone)]
    struct MockMsg {
        uid: u32,
        seen: bool,
        flagged: bool,
        raw: Vec<u8>,
    }

    #[derive(Default)]
    struct MockInboxState {
        uid_validity: u32,
        msgs: Vec<MockMsg>,
        fail_uid_fetch_no: bool,
        drop_on_uid_fetch: bool,
        fail_select_folders: HashSet<String>,
        fail_uid_store_uids: HashSet<u32>,
        recorded_store_cmds: Vec<String>,
        recorded_cmds: Vec<String>,
        echo_highest_on_empty_range: bool,
    }

    async fn spawn_stateful_sync_server(state: Arc<Mutex<MockInboxState>>) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let state = state.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE ID] Mock Sync\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else { break };
                        if n == 0 { break; }
                        let trimmed = line.trim();
                        state.lock().unwrap().recorded_cmds.push(trimmed.to_string());
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");

                        match cmd.as_str() {
                            "LOGIN" => {
                                let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                            }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 IDLE ID\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                            }
                            "ID" => {
                                let _ = wr.write_all(format!("* ID NIL\r\n{tag} OK ID\r\n").as_bytes()).await;
                            }
                            "LIST" => {
                                let _ = wr.write_all(format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await;
                            }
                            "SELECT" => {
                                let folder_arg = rest.trim().trim_matches('"');
                                let (fail_sel, uv, exists) = {
                                    let st = state.lock().unwrap();
                                    (
                                        st.fail_select_folders.contains(folder_arg),
                                        st.uid_validity,
                                        st.msgs.len(),
                                    )
                                };
                                if fail_sel {
                                    let _ = wr.write_all(format!("{tag} NO Mailbox does not exist\r\n").as_bytes()).await;
                                    continue;
                                }
                                let resp = format!(
                                    "* {exists} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY {uv}] ok\r\n{tag} OK [READ-WRITE] SELECT\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "UID" => {
                                // rest looks like: FETCH <set> (<items>) | STORE <set> ...
                                let mut rparts = rest.splitn(3, ' ');
                                let sub = rparts.next().unwrap_or("").to_ascii_uppercase();
                                let uid_set = rparts.next().unwrap_or("");
                                let items = rparts.next().unwrap_or("");
                                if sub == "FETCH" {
                                    let (fail_no, drop_conn, echo_highest, snapshot) = {
                                        let st = state.lock().unwrap();
                                        (
                                            st.fail_uid_fetch_no,
                                            st.drop_on_uid_fetch,
                                            st.echo_highest_on_empty_range,
                                            st.msgs.clone(),
                                        )
                                    };
                                    if drop_conn && !items.to_ascii_uppercase().contains("BODY") {
                                        break;
                                    }
                                    if fail_no && !items.to_ascii_uppercase().contains("BODY") {
                                        let _ = wr
                                            .write_all(format!("{tag} NO UID FETCH temporary failure\r\n").as_bytes())
                                            .await;
                                        continue;
                                    }
                                    let want_body = items.to_ascii_uppercase().contains("BODY");
                                    let mut allowed_uids = parse_uid_set_for_mock(uid_set, &snapshot);
                                    if echo_highest && allowed_uids.is_empty() && let Some(last) = snapshot.last() {
                                        // Simulate RFC 3501 server behavior returning the highest UID for `N:*` when N > max_uid.
                                        allowed_uids.insert(last.uid);
                                    }
                                    for (seq_idx, m) in snapshot.iter().enumerate() {
                                        if !allowed_uids.contains(&m.uid) {
                                            continue;
                                        }
                                        let mut flags = Vec::new();
                                        if m.seen { flags.push("\\Seen"); }
                                        if m.flagged { flags.push("\\Flagged"); }
                                        let flag_str = flags.join(" ");
                                        if want_body {
                                            let header = format!(
                                                "* {} FETCH (UID {} FLAGS ({}) BODY[] {{{}}}\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                flag_str,
                                                m.raw.len()
                                            );
                                            let _ = wr.write_all(header.as_bytes()).await;
                                            let _ = wr.write_all(&m.raw).await;
                                            let _ = wr.write_all(b")\r\n").await;
                                        } else {
                                            let resp = format!(
                                                "* {} FETCH (UID {} FLAGS ({}))\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                flag_str
                                            );
                                            let _ = wr.write_all(resp.as_bytes()).await;
                                        }
                                    }
                                    let _ = wr.write_all(format!("{tag} OK UID FETCH completed\r\n").as_bytes()).await;
                                } else if sub == "STORE" {
                                    let should_fail = {
                                        let mut st = state.lock().unwrap();
                                        st.recorded_store_cmds.push(trimmed.to_string());
                                        let target_uids = parse_uid_set_for_mock(uid_set, &st.msgs);
                                        target_uids.iter().any(|u| st.fail_uid_store_uids.contains(u))
                                    };
                                    if should_fail {
                                        let _ = wr
                                            .write_all(format!("{tag} NO UID STORE rejected\r\n").as_bytes())
                                            .await;
                                    } else {
                                        let _ = wr
                                            .write_all(format!("{tag} OK UID STORE completed\r\n").as_bytes())
                                            .await;
                                    }
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK UID\r\n").as_bytes()).await;
                                }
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
        addr
    }

    fn parse_uid_set_for_mock(spec: &str, msgs: &[MockMsg]) -> HashSet<u32> {
        let mut set = HashSet::new();
        for part in spec.split(',') {
            if let Some((a, b)) = part.split_once(':') {
                let lo: u32 = a.parse().unwrap_or(1);
                let hi: u32 = if b == "*" { u32::MAX } else { b.parse().unwrap_or(lo) };
                for m in msgs {
                    if m.uid >= lo && m.uid <= hi {
                        set.insert(m.uid);
                    }
                }
            } else if let Ok(v) = part.parse::<u32>() {
                set.insert(v);
            }
        }
        set
    }

    #[tokio::test]
    async fn two_phase_sync_fetches_newest_first_reconciles_flags_expunges_and_handles_uidvalidity() {
        let make_msg = |uid: u32, seen: bool, subj: &str| MockMsg {
            uid,
            seen,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <m{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{}:00:00 +0000\r\n\r\nBody {uid}\r\n",
                uid % 10
            )
            .into_bytes(),
        };

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 100,
            msgs: vec![
                make_msg(1, false, "OlderOne"),
                make_msg(2, false, "MiddleTwo"),
                make_msg(3, true, "NewestThree"),
            ],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync2_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Sync 1 with max_per_folder = 2: fetches newest 2 (UID 3 and UID 2), leaves UID 1 for later!
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum1 = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 2).await.unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum1.messages_fetched, 2);
        assert_eq!(store.search_messages("NewestThree", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("MiddleTwo", 10).unwrap().len(), 1);
        assert!(store.search_messages("OlderOne", 10).unwrap().is_empty());

        // Sync 2: fetches remaining OlderOne (UID 1) even though last_uid was 3!
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let sum2 = sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 2).await.unwrap();
        let _ = s2.logout().await;
        assert_eq!(sum2.messages_fetched, 1);
        assert_eq!(store.search_messages("OlderOne", 10).unwrap().len(), 1);

        // Mutate remote: mark UID 1 seen+flagged, expunge UID 2
        {
            let mut st = state.lock().unwrap();
            st.msgs[0].seen = true;
            st.msgs[0].flagged = true;
            st.msgs.retain(|m| m.uid != 2);
        }
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "a@qq.com", "pw", false).await.unwrap();
        let sum3 = sync_session_imap(&store, &eml_store, &acct, &mut s3, &caps3, 50).await.unwrap();
        let _ = s3.logout().await;
        assert_eq!(sum3.messages_fetched, 0);
        let older = &store.search_messages("OlderOne", 10).unwrap()[0];
        assert!(older.is_read);
        assert!(older.is_starred);
        assert!(store.search_messages("MiddleTwo", 10).unwrap().is_empty());

        // Change UIDVALIDITY to 200 and renumber UIDs -> rebinds without UNIQUE conflict or duplicate rows!
        {
            let mut st = state.lock().unwrap();
            st.uid_validity = 200;
            st.msgs[0].uid = 10;
            st.msgs[1].uid = 11;
        }
        let mut c4 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c4.read_response().await.unwrap();
        let (mut s4, caps4) = login_and_prepare_session(c4, "a@qq.com", "pw", false).await.unwrap();
        let _ = sync_session_imap(&store, &eml_store, &acct, &mut s4, &caps4, 50).await.unwrap();
        let _ = s4.logout().await;

        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(inbox.uid_validity, Some(200));
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uid_fetch_error_or_disconnect_preserves_local_messages_and_eml_files() {
        let make_msg = |uid: u32, subj: &str| MockMsg {
            uid,
            seen: false,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <keep{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{uid}:00:00 +0000\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 10,
            msgs: vec![make_msg(1, "KeepAlpha"), make_msg(2, "KeepBeta")],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_err_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum.messages_fetched, 2);

        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        let before_msgs = store.list_folder_messages(&inbox.id, 10, 0).unwrap();
        assert_eq!(before_msgs.len(), 2);
        for m in &before_msgs {
            assert!(eml_store.resolve_rel_path(&m.eml_rel_path).unwrap().is_file());
        }

        // Case A: UID FETCH 1:* returns NO -> must return Err and keep all rows + .eml files
        state.lock().unwrap().fail_uid_fetch_no = true;
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let err_no = sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 50).await;
        assert!(err_no.is_err());
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 2);
        for m in &before_msgs {
            assert!(eml_store.resolve_rel_path(&m.eml_rel_path).unwrap().is_file());
        }

        // Case B: abrupt TCP disconnect during UID FETCH 1:* -> must return Err and keep all rows + .eml files
        {
            let mut st = state.lock().unwrap();
            st.fail_uid_fetch_no = false;
            st.drop_on_uid_fetch = true;
        }
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "a@qq.com", "pw", false).await.unwrap();
        let err_drop = sync_session_imap(&store, &eml_store, &acct, &mut s3, &caps3, 50).await;
        assert!(err_drop.is_err());
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 2);
        for m in &before_msgs {
            assert!(eml_store.resolve_rel_path(&m.eml_rel_path).unwrap().is_file());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pending_queue_avoids_hol_blocking_enforces_retry_cap_and_protects_local_flags() {
        let make_msg = |uid: u32, seen: bool, subj: &str| MockMsg {
            uid,
            seen,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <pend{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{uid}:00:00 +0000\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 55,
            msgs: vec![
                make_msg(1, false, "PendingOne"),
                make_msg(2, false, "PendingTwo"),
                make_msg(3, false, "DeletedLocally"),
            ],
            fail_select_folders: HashSet::from(["BadFolder".to_string()]),
            fail_uid_store_uids: HashSet::from([2u32]),
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_pend_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Initial sync fetches UID 1 and UID 2 only (max_per_folder = 2 -> UID 3 & 2 fetched; sync again for UID 1)
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let _ = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;

        // Locally delete UID 3, mark UID 2 read locally, and enqueue:
        // 1) An already-exhausted op (attempts=5 via repeated failures) -> must be pruned
        // 2) A failing op on BadFolder -> must NOT block op #3
        // 3) A valid op on UID 1 -> must flush!
        // 4) A failing op on UID 2 (UID STORE rejected) -> stays pending (<5 attempts) and protects UID 2 local is_read=true
        // 5) A failing delete op on UID 3 -> stays pending and prevents Phase 1 from resurrecting UID 3
        let msg2 = &store.search_messages("PendingTwo", 5).unwrap()[0];
        store.set_message_flags(&msg2.id, Some(true), None).unwrap();
        let msg3 = &store.search_messages("DeletedLocally", 5).unwrap()[0];
        store.delete_message_permanently(&msg3.id).unwrap();

        store.enqueue_imap_op("acc1", "set_flags", "DeadFolder", None, 99, "{}", "old").unwrap();
        let dead_id = store.list_pending_imap_ops("acc1").unwrap()[0].id;
        for _ in 0..4 {
            store.mark_pending_imap_op_failed(dead_id, "still failing").unwrap();
        }
        store
            .enqueue_imap_op("acc1", "set_flags", "BadFolder", None, 88, r#"{"is_read":true}"#, "")
            .unwrap();
        store
            .enqueue_imap_op("acc1", "set_flags", "INBOX", None, 1, r#"{"is_starred":true}"#, "")
            .unwrap();
        store
            .enqueue_imap_op("acc1", "set_flags", "INBOX", None, 2, r#"{"is_read":true}"#, "")
            .unwrap();
        store
            .enqueue_imap_op("acc1", "delete_permanent", "INBOX", None, 3, "{}", "")
            .unwrap();
        // Force delete_permanent op to fail during flush by selecting BadFolder? Wait: delete_permanent uses INBOX.
        // Instead let's make UID 3 fail on UID STORE Deleted by adding 3 to fail_uid_store_uids!
        state.lock().unwrap().fail_uid_store_uids.insert(3);

        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let sum2 = sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 50).await.unwrap();
        let _ = s2.logout().await;

        // Dead op (attempts=5) is retained as dead-letter without retrying IMAP so its UID remains protected;
        // UID 1 op flushed despite BadFolder failing ahead of it; BadFolder, UID 2, UID 3 remain with incremented attempts.
        let remaining = store.list_pending_imap_ops("acc1").unwrap();
        let dead_op = remaining.iter().find(|op| op.id == dead_id).expect("dead-letter op retained");
        assert_eq!(dead_op.attempts, 5);
        assert!(remaining.iter().all(|op| op.uid != 1));
        assert_eq!(remaining.len(), 4);

        let recorded = state.lock().unwrap().recorded_store_cmds.join("\n");
        assert!(recorded.contains("UID STORE 1 +FLAGS.SILENT (\\Flagged)"));
        assert!(!state.lock().unwrap().recorded_cmds.iter().any(|c| c.contains("DeadFolder")));

        // UID 2 local is_read=true must NOT be overwritten by remote seen=false while pending
        let msg2_after = &store.search_messages("PendingTwo", 5).unwrap()[0];
        assert!(msg2_after.is_read);

        // UID 3 must NOT be resurrected while its delete_permanent op is still pending
        assert_eq!(sum2.messages_fetched, 0);
        assert!(store.search_messages("DeletedLocally", 5).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn incremental_inbox_sync_fetches_only_new_uids_and_ignores_last_uid_echo() {
        let make_msg = |uid: u32, subj: &str| MockMsg {
            uid,
            seen: false,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <inc{uid}@qq.com>\r\nSubject: {subj}\r\nDate: Fri, 20 Dec 2026 0{uid}:00:00 +0000\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 77,
            msgs: vec![make_msg(1, "InitOne"), make_msg(2, "InitTwo")],
            echo_highest_on_empty_range: true,
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_inc_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Initial full sync establishes INBOX uid_validity=77 and last_uid=2.
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum1 = sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s1, &caps1, 50, SyncMode::Full)
            .await
            .unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum1.messages_fetched, 2);

        // Incremental sync with NO new messages: server echoes UID 2 for `3:*` per RFC 3501;
        // must skip LIST, must issue `UID FETCH 3:*`, and must fetch 0 messages.
        state.lock().unwrap().recorded_cmds.clear();
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let sum2 = sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s2, &caps2, 50, SyncMode::IncrementalInbox)
            .await
            .unwrap();
        let _ = s2.logout().await;
        assert_eq!(sum2.messages_fetched, 0);
        {
            let cmds = state.lock().unwrap().recorded_cmds.join("\n");
            assert!(!cmds.contains(" LIST "));
            assert!(cmds.contains("UID FETCH 3:*"));
            assert!(!cmds.contains("UID FETCH 1:*"));
        }

        // Add UID 3 -> incremental sync fetches only UID 3 and advances last_uid to 3.
        state.lock().unwrap().msgs.push(make_msg(3, "NewThree"));
        state.lock().unwrap().recorded_cmds.clear();
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "a@qq.com", "pw", false).await.unwrap();
        let sum3 = sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s3, &caps3, 50, SyncMode::IncrementalInbox)
            .await
            .unwrap();
        let _ = s3.logout().await;
        assert_eq!(sum3.messages_fetched, 1);
        assert_eq!(store.search_messages("NewThree", 5).unwrap().len(), 1);
        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(inbox.last_uid, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn batch_rollback_deletes_newly_written_eml_files() {
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 88,
            msgs: vec![
                MockMsg {
                    uid: 1,
                    seen: false,
                    flagged: false,
                    raw: b"From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <rb1@qq.com>\r\nSubject: RollbackOne\r\nDate: Fri, 20 Dec 2026 01:00:00 +0000\r\n\r\nBody 1\r\n".to_vec(),
                },
                MockMsg {
                    uid: 2,
                    seen: false,
                    flagged: false,
                    raw: b"From: s@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <rb2@qq.com>\r\nSubject: RollbackTwo\r\nDate: Fri, 20 Nov 2026 02:00:00 +0000\r\n\r\nBody 2\r\n".to_vec(),
                },
            ],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_rb_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Newest-first batch writes UID 2 (2026-11) or UID 1 (2026-12) first: UID 2 has older Date (2026-11)
        // and higher UID so newest-first processes UID 2 first (2026-11 succeeds), then UID 1 (2026-12) hits
        // a pre-placed blocker file where the 2026-12 bucket directory should be created!
        let inbox_dir = eml_store.mail_root().join("acc1").join("INBOX");
        std::fs::create_dir_all(&inbox_dir).unwrap();
        std::fs::write(inbox_dir.join("2026-12"), b"dir-blocker").unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@qq.com", "pw", false).await.unwrap();
        let err = sync_session_imap(&store, &eml_store, &acct, &mut s, &caps, 50)
            .await
            .unwrap_err();
        assert!(!err.to_string().is_empty());

        // Verify transaction rolled back AND the UID 2 .eml already written in 2026-11 was deleted.
        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 0);
        fn count_eml_files(root: &std::path::Path) -> usize {
            let Ok(entries) = std::fs::read_dir(root) else {
                return 0;
            };
            entries
                .flatten()
                .map(|e| {
                    let p = e.path();
                    if p.is_dir() {
                        count_eml_files(&p)
                    } else if p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("eml")) {
                        1
                    } else {
                        0
                    }
                })
                .sum()
        }
        assert_eq!(count_eml_files(&eml_store.mail_root()), 0, "orphan .eml files must be deleted on rollback");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uidvalidity_reset_rebinds_without_message_id_and_prunes_expunged_ghosts() {
        let raw_no_mid_1 = b"From: s@qq.com\r\nTo: a@qq.com\r\nSubject: NoMidKeep\r\nDate: Fri, 20 Dec 2026 01:00:00 +0000\r\n\r\nKeep\r\n".to_vec();
        let raw_no_mid_2 = b"From: s@qq.com\r\nTo: a@qq.com\r\nSubject: NoMidGone\r\nDate: Fri, 20 Dec 2026 02:00:00 +0000\r\n\r\nGone\r\n".to_vec();
        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 300,
            msgs: vec![
                MockMsg { uid: 1, seen: false, flagged: false, raw: raw_no_mid_1.clone() },
                MockMsg { uid: 2, seen: false, flagged: false, raw: raw_no_mid_2 },
            ],
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_uv_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;

        // Server resets UIDVALIDITY to 301, renumbers Kept message to UID 10, and expunges Gone message.
        {
            let mut st = state.lock().unwrap();
            st.uid_validity = 301;
            st.msgs = vec![MockMsg { uid: 10, seen: true, flagged: false, raw: raw_no_mid_1 }];
        }
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s2, &caps2, 50).await.unwrap();
        let _ = s2.logout().await;

        let inbox = store.find_folder_by_role("acc1", FolderRole::Inbox).unwrap().unwrap();
        let rows = store.list_folder_messages(&inbox.id, 20, 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].subject, "NoMidKeep");
        assert_eq!(rows[0].imap_uid, Some(10));
        assert!(rows[0].is_read);
        assert!(store.search_messages("NoMidGone", 5).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

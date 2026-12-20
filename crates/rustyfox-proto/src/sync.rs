use async_imap::Client;
use futures_util::TryStreamExt;
use rustls::pki_types::ServerName;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    mime::{decode_mutf7_folder, infer_folder_role},
    model::{Account, AccountKind, FolderRole},
};
use rustyfox_storage::{EmlStore, StorageStore};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use uuid::Uuid;

use crate::{imap::ImapError, tls::build_client_config};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncSummary {
    pub account_id: String,
    pub folders_synced: usize,
    pub messages_fetched: usize,
    pub filters_matched: usize,
}

/// Perform incremental IMAP UID delta sync for an online IMAP account, writing each
/// fetched message as a standard RFC 5322 `.eml` file under `Mail/` and indexing into SQLite/FTS5.
pub async fn sync_account_imap(
    store: &StorageStore,
    eml_store: &EmlStore,
    account: &Account,
    password: &str,
    max_per_folder: usize,
) -> Result<SyncSummary, ImapError> {
    if account.kind != AccountKind::Imap {
        return Ok(SyncSummary {
            account_id: account.id.clone(),
            folders_synced: 0,
            messages_fetched: 0,
            filters_matched: 0,
        });
    }

    let tls_cfg = build_client_config()?;
    let tcp = TcpStream::connect((account.imap_host.as_str(), account.imap_port)).await?;
    let server_name = ServerName::try_from(account.imap_host.clone())
        .map_err(|_| ImapError::InvalidServerName(account.imap_host.clone()))?;
    let tls_stream = TlsConnector::from(tls_cfg).connect(server_name, tcp).await?;

    let mut client = Client::new(tls_stream);
    let _ = client
        .read_response()
        .await
        .map_err(|e| ImapError::Protocol(format!("greeting failed: {e}")))?;

    let mut session = client
        .login(&account.username, password)
        .await
        .map_err(|(e, _)| ImapError::Protocol(format!("login failed: {e}")))?;

    if account.send_imap_id {
        let _ = session
            .id([
                ("name", Some("RustyFox")),
                ("version", Some("0.1.0")),
                ("vendor", Some("RustyFox")),
            ])
            .await
            .map_err(|e| ImapError::Protocol(format!("RFC 2971 ID failed: {e}")))?;
    }

    let raw_folders: Vec<_> = {
        let stream = session
            .list(Some(""), Some("*"))
            .await
            .map_err(|e| ImapError::Protocol(format!("LIST failed: {e}")))?;
        stream
            .try_collect()
            .await
            .map_err(|e| ImapError::Protocol(format!("LIST collect failed: {e}")))?
    };

    let mut summary = SyncSummary {
        account_id: account.id.clone(),
        folders_synced: 0,
        messages_fetched: 0,
        filters_matched: 0,
    };

    for mbox in raw_folders {
        let imap_name = mbox.name().to_string();
        let display_name = decode_mutf7_folder(&imap_name);
        let attr_strs: Vec<String> = mbox.attributes().iter().map(|a| format!("{a:?}")).collect();
        if attr_strs
            .iter()
            .any(|a| a.to_ascii_lowercase().contains("noselect"))
        {
            continue;
        }
        let attr_refs: Vec<&str> = attr_strs.iter().map(String::as_str).collect();
        let role = infer_folder_role(&display_name, &attr_refs);

        let mut folder = store
            .get_or_create_folder(&account.id, &imap_name, role)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        folder.display_name = display_name.clone();

        let mailbox = match session.select(&imap_name).await {
            Ok(m) => m,
            Err(_) => continue,
        };
        if folder.uid_validity != mailbox.uid_validity {
            folder.uid_validity = mailbox.uid_validity;
            folder.last_uid = 0;
        }

        let start_uid = folder.last_uid.saturating_add(1);
        let uid_range = format!("{start_uid}:*");
        let fetches: Vec<_> = {
            let stream = match session.uid_fetch(&uid_range, "(UID FLAGS RFC822)").await {
                Ok(s) => s,
                Err(_) => continue,
            };
            stream
                .try_collect()
                .await
                .map_err(|e| ImapError::Protocol(format!("UID FETCH failed: {e}")))?
        };

        let mut max_uid = folder.last_uid;
        let to_process = if fetches.len() > max_per_folder {
            &fetches[fetches.len() - max_per_folder..]
        } else {
            &fetches[..]
        };

        if !to_process.is_empty() {
            store
                .begin_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            for item in to_process {
                let Some(uid) = item.uid else {
                    continue;
                };
                if uid <= folder.last_uid {
                    continue;
                }
                let Some(raw_eml) = item.body() else {
                    continue;
                };
                let mut is_read = false;
                let mut is_starred = false;
                for flag in item.flags() {
                    match flag {
                        async_imap::types::Flag::Seen => is_read = true,
                        async_imap::types::Flag::Flagged => is_starred = true,
                        _ => {}
                    }
                }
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
                let (eml_rel_path, content_sha256) = eml_store
                    .write_eml(&account.id, &display_name, detail.header.date_ts, &msg_id, raw_eml)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                detail.header.eml_rel_path = eml_rel_path;
                detail.header.content_sha256 = content_sha256;

                store
                    .insert_message(&detail)
                    .map_err(|e| ImapError::Protocol(e.to_string()))?;
                if folder.role == FolderRole::Inbox
                    && let Ok(plan) = store.apply_filters_to_message(&detail.header.id, false)
                    && plan.has_matches()
                {
                    summary.filters_matched += 1;
                }
                max_uid = max_uid.max(uid);
                summary.messages_fetched += 1;
            }
            folder.last_uid = max_uid;
            store
                .upsert_folder(&folder)
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            store
                .commit_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
        }
        summary.folders_synced += 1;
    }

    store
        .refresh_folder_unread_counts()
        .map_err(|e| ImapError::Protocol(e.to_string()))?;
    let _ = session.logout().await;
    Ok(summary)
}

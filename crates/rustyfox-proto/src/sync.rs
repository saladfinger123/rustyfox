use std::collections::{HashMap, HashSet};

use async_imap::Session;
use futures_util::TryStreamExt;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    mime::{decode_mutf7_folder, infer_folder_role},
    model::{Account, AccountKind, FolderRole},
};
use rustyfox_storage::{EmlStore, StorageStore};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use uuid::Uuid;

use crate::imap::{
    ImapError, connect_imap_tls, flush_pending_imap_ops_on_session, format_uid_set,
    login_and_prepare_session,
};

const SYNC_BATCH_SIZE: usize = 32;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncSummary {
    pub account_id: String,
    pub folders_synced: usize,
    pub messages_fetched: usize,
    pub filters_matched: usize,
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

/// Perform two-phase incremental IMAP UID sync for an online IMAP account:
/// 1) `UID FETCH 1:* (UID FLAGS)` reconciles flag updates & expunged messages, and discovers missing UIDs.
/// 2) Fetches missing UIDs newest-first in batches of 32 with `(UID FLAGS BODY.PEEK[])` and atomic SQLite transactions.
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

    let client = connect_imap_tls(account).await?;
    let (mut session, caps) =
        login_and_prepare_session(client, &account.username, password, account.send_imap_id).await?;
    let summary =
        sync_session_imap(store, eml_store, account, &mut session, &caps, max_per_folder).await?;
    let _ = session.logout().await;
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
    // Flush any offline local writebacks before fetching remote state so local edits win cleanly.
    let _ = flush_pending_imap_ops_on_session(store, session, caps, &account.id).await;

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
        folder.role = role;

        let mailbox = match session.select(&imap_name).await {
            Ok(m) => m,
            Err(_) => continue,
        };

        if folder.uid_validity.is_some() && folder.uid_validity != mailbox.uid_validity {
            store
                .clear_folder_imap_uids(&folder.id, mailbox.uid_validity)
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            folder.uid_validity = mailbox.uid_validity;
            folder.last_uid = 0;
        } else if folder.uid_validity.is_none() {
            folder.uid_validity = mailbox.uid_validity;
        }

        // Phase 1: Reconcile flags & expunged messages, and compute missing UIDs.
        let local_rows = store
            .list_folder_uid_states(&folder.id)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
        let local_by_uid: HashMap<u32, (String, bool, bool)> = local_rows
            .into_iter()
            .map(|(id, uid, read, starred)| (uid, (id, read, starred)))
            .collect();

        let mut missing_uids: Vec<u32> = Vec::new();
        let mut remote_max_uid = folder.last_uid;

        if mailbox.exists > 0 {
            let meta_fetches: Vec<_> = match session.uid_fetch("1:*", "(UID FLAGS)").await {
                Ok(s) => s
                    .try_collect()
                    .await
                    .map_err(|e| ImapError::Protocol(format!("UID FLAGS fetch failed: {e}")))?,
                Err(_) => Vec::new(),
            };

            let mut remote_uids = HashSet::with_capacity(meta_fetches.len());
            let mut flag_updates: Vec<(String, bool, bool)> = Vec::new();

            for item in meta_fetches {
                let Some(uid) = item.uid else {
                    continue;
                };
                remote_uids.insert(uid);
                remote_max_uid = remote_max_uid.max(uid);
                let (remote_read, remote_starred) = flags_to_bools(item.flags());
                if let Some((msg_id, local_read, local_starred)) = local_by_uid.get(&uid) {
                    if *local_read != remote_read || *local_starred != remote_starred {
                        flag_updates.push((msg_id.clone(), remote_read, remote_starred));
                    }
                } else {
                    missing_uids.push(uid);
                }
            }

            let expunged_ids: Vec<String> = local_by_uid
                .iter()
                .filter(|(uid, _)| !remote_uids.contains(uid))
                .map(|(_, (id, _, _))| id.clone())
                .collect();

            if !flag_updates.is_empty() || !expunged_ids.is_empty() {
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
                        store
                            .delete_message_permanently(&id)
                            .map_err(|e| ImapError::Protocol(e.to_string()))?;
                    }
                    Ok(())
                })();
                match phase1_res {
                    Ok(()) => store
                        .commit_tx()
                        .map_err(|e| ImapError::Protocol(e.to_string()))?,
                    Err(e) => {
                        let _ = store.rollback_tx();
                        return Err(e);
                    }
                }
            }
        } else if !local_by_uid.is_empty() {
            store
                .begin_tx()
                .map_err(|e| ImapError::Protocol(e.to_string()))?;
            let clear_res = (|| -> Result<(), ImapError> {
                for (_, (id, _, _)) in local_by_uid {
                    store
                        .delete_message_permanently(&id)
                        .map_err(|e| ImapError::Protocol(e.to_string()))?;
                }
                Ok(())
            })();
            match clear_res {
                Ok(()) => store
                    .commit_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))?,
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            }
        }

        // Phase 2: Fetch missing UIDs newest-first in batches of 32 with BODY.PEEK[].
        missing_uids.sort_unstable_by(|a, b| b.cmp(a));
        if max_per_folder > 0 && missing_uids.len() > max_per_folder {
            missing_uids.truncate(max_per_folder);
        }

        for chunk in missing_uids.chunks(SYNC_BATCH_SIZE) {
            let uid_set = format_uid_set(chunk);
            let fetches: Vec<_> = {
                let stream = session
                    .uid_fetch(&uid_set, "(UID FLAGS BODY.PEEK[])")
                    .await
                    .map_err(|e| ImapError::Protocol(format!("UID BODY.PEEK[] failed: {e}")))?;
                stream
                    .try_collect()
                    .await
                    .map_err(|e| ImapError::Protocol(format!("UID BODY.PEEK[] collect failed: {e}")))?
            };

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

                    // Rebind existing message after UIDVALIDITY reset instead of creating duplicates
                    if store
                        .rebind_imap_uid_if_duplicate(
                            &folder.id,
                            detail.header.rfc_message_id.as_deref(),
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
                    summary.messages_fetched += 1;
                }
                Ok(())
            })();
            match batch_res {
                Ok(()) => store
                    .commit_tx()
                    .map_err(|e| ImapError::Protocol(e.to_string()))?,
                Err(e) => {
                    let _ = store.rollback_tx();
                    return Err(e);
                }
            }
        }

        folder.last_uid = remote_max_uid;
        store
            .upsert_folder(&folder)
            .map_err(|e| ImapError::Protocol(e.to_string()))?;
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

    struct MockInboxState {
        uid_validity: u32,
        msgs: Vec<MockMsg>,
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
                                let (uv, exists) = {
                                    let st = state.lock().unwrap();
                                    (st.uid_validity, st.msgs.len())
                                };
                                let resp = format!(
                                    "* {exists} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY {uv}] ok\r\n{tag} OK [READ-WRITE] SELECT\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "UID" => {
                                // rest looks like: FETCH <set> (<items>)
                                let mut rparts = rest.splitn(3, ' ');
                                let sub = rparts.next().unwrap_or("").to_ascii_uppercase();
                                let uid_set = rparts.next().unwrap_or("");
                                let items = rparts.next().unwrap_or("");
                                if sub == "FETCH" {
                                    let snapshot = state.lock().unwrap().msgs.clone();
                                    let want_body = items.to_ascii_uppercase().contains("BODY");
                                    let allowed_uids = parse_uid_set_for_mock(uid_set, &snapshot);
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
}

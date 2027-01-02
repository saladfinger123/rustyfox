use super::attachment::fetch_imap_attachment_section_with_reconnect;
use super::hydrate::hydrate_message_with_reconnect;
use super::store::*;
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
        since_uids: Option<HashSet<u32>>,
        bodystructure_by_uid: HashMap<u32, String>,
        sections_by_uid: HashMap<(u32, String), Vec<u8>>,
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
                                if sub == "SEARCH" {
                                    let since_uids = state.lock().unwrap().since_uids.clone();
                                    let all_msgs = state.lock().unwrap().msgs.clone();
                                    let matched: Vec<String> = match since_uids {
                                        Some(ref s) => all_msgs
                                            .iter()
                                            .filter(|m| s.contains(&m.uid))
                                            .map(|m| m.uid.to_string())
                                            .collect(),
                                        None => all_msgs.iter().map(|m| m.uid.to_string()).collect(),
                                    };
                                    let search_line = if matched.is_empty() {
                                        "* SEARCH\r\n".to_string()
                                    } else {
                                        format!("* SEARCH {}\r\n", matched.join(" "))
                                    };
                                    let _ = wr.write_all(search_line.as_bytes()).await;
                                    let _ = wr.write_all(format!("{tag} OK UID SEARCH completed\r\n").as_bytes()).await;
                                } else if sub == "FETCH" {
                                    let (fail_no, drop_conn, echo_highest, snapshot, bs_map, sec_map) = {
                                        let st = state.lock().unwrap();
                                        (
                                            st.fail_uid_fetch_no,
                                            st.drop_on_uid_fetch,
                                            st.echo_highest_on_empty_range,
                                            st.msgs.clone(),
                                            st.bodystructure_by_uid.clone(),
                                            st.sections_by_uid.clone(),
                                        )
                                    };
                                    let items_upper = items.to_ascii_uppercase();
                                    if drop_conn && !items_upper.contains("BODY") {
                                        break;
                                    }
                                    if fail_no && !items_upper.contains("BODY") {
                                        let _ = wr
                                            .write_all(format!("{tag} NO UID FETCH temporary failure\r\n").as_bytes())
                                            .await;
                                        continue;
                                    }
                                    let want_full_body = items_upper.contains("BODY.PEEK[]") || items_upper.contains("BODY[]");
                                    let want_header = items_upper.contains("BODY.PEEK[HEADER]") || items_upper.contains("BODY[HEADER]");
                                    let want_bs = items_upper.contains("BODYSTRUCTURE");
                                    let want_size = items_upper.contains("RFC822.SIZE");
                                    let mut requested_sections: Vec<String> = Vec::new();
                                    let mut scan = items;
                                    while let Some(idx) = scan.to_ascii_uppercase().find("BODY.PEEK[") {
                                        let after = &scan[idx + "BODY.PEEK[".len()..];
                                        if let Some(end) = after.find(']') {
                                            let sec = &after[..end];
                                            if !sec.is_empty() && !sec.eq_ignore_ascii_case("HEADER") {
                                                requested_sections.push(sec.to_string());
                                            }
                                            scan = &after[end + 1..];
                                        } else {
                                            break;
                                        }
                                    }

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
                                        if want_full_body {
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
                                            let mut line_head = format!(
                                                "* {} FETCH (UID {} FLAGS ({})",
                                                seq_idx + 1,
                                                m.uid,
                                                flag_str
                                            );
                                            if want_size {
                                                line_head.push_str(&format!(" RFC822.SIZE {}", m.raw.len()));
                                            }
                                            if want_bs && let Some(bs_str) = bs_map.get(&m.uid) {
                                                line_head.push_str(&format!(" BODYSTRUCTURE {bs_str}"));
                                            }
                                            let _ = wr.write_all(line_head.as_bytes()).await;
                                            if want_header {
                                                let hdr_end = m
                                                    .raw
                                                    .windows(4)
                                                    .position(|w| w == b"\r\n\r\n")
                                                    .map(|p| p + 4)
                                                    .unwrap_or(m.raw.len());
                                                let hdr_bytes = &m.raw[..hdr_end];
                                                let _ = wr
                                                    .write_all(format!(" BODY[HEADER] {{{}}}\r\n", hdr_bytes.len()).as_bytes())
                                                    .await;
                                                let _ = wr.write_all(hdr_bytes).await;
                                            }
                                            for sec in &requested_sections {
                                                if let Some(sec_bytes) = sec_map.get(&(m.uid, sec.clone())) {
                                                    let _ = wr
                                                        .write_all(
                                                            format!(" BODY[{}] {{{}}}\r\n", sec, sec_bytes.len())
                                                                .as_bytes(),
                                                        )
                                                        .await;
                                                    let _ = wr.write_all(sec_bytes).await;
                                                }
                                            }
                                            let _ = wr.write_all(b")\r\n").await;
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

    #[tokio::test]
    async fn custom_sync_policy_time_window_new_only_headers_body_and_hydration() {
        let mut raw_full_with_att = String::from(
            "From: sender@partner.cn\r\nTo: a@qq.com\r\nMessage-ID: <rich1@partner.cn>\r\nSubject: =?UTF-8?B?6ZmE5Lu2562W55Wl5rWL6K+V?=\r\nDate: Mon, 21 Dec 2026 09:00:00 +0800\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"MIXED_B\"\r\n\r\n--MIXED_B\r\nContent-Type: multipart/related; boundary=\"REL_B\"\r\n\r\n--REL_B\r\nContent-Type: text/plain; charset=\"utf-8\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n正文第一段\r\n--REL_B\r\nContent-Type: text/html; charset=\"utf-8\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n<p>正文HTML <img src=\"cid:pic1@partner.cn\"/></p>\r\n--REL_B\r\nContent-Type: image/png; name=\"dot.png\"\r\nContent-Disposition: inline; filename=\"dot.png\"\r\nContent-ID: <pic1@partner.cn>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=\r\n--REL_B--\r\n--MIXED_B\r\nContent-Type: application/pdf; name=\"contract.pdf\"\r\nContent-Disposition: attachment; filename=\"contract.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQKJUZBS0UtUERG\r\n--MIXED_B--\r\n",
        )
        .into_bytes();
        // Ensure realistic >0 byte size
        let png_b64 = b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=".to_vec();
        let pdf_b64 = b"JVBERi0xLjQKJUZBS0UtUERG".to_vec();
        let html_sec = b"<p>\xE6\xAD\xA3\xE6\x96\x87HTML <img src=\"cid:pic1@partner.cn\"/></p>".to_vec();
        let text_sec = b"\xE6\xAD\xA3\xE6\x96\x87\xE7\xAC\xAC\xE4\xB8\x80\xE6\xAE\xB5".to_vec();

        let bs_uid2 = "((\"TEXT\" \"PLAIN\" (\"CHARSET\" \"utf-8\") NIL NIL \"8BIT\" 16 1)(\"TEXT\" \"HTML\" (\"CHARSET\" \"utf-8\") NIL NIL \"8BIT\" 64 1)(\"IMAGE\" \"PNG\" (\"NAME\" \"dot.png\") \"<pic1@partner.cn>\" NIL \"BASE64\" 120)(\"APPLICATION\" \"PDF\" (\"NAME\" \"contract.pdf\") NIL NIL \"BASE64\" 24000) \"MIXED\")".to_string();

        let old_raw = b"From: old@partner.cn\r\nTo: a@qq.com\r\nMessage-ID: <old0@partner.cn>\r\nSubject: Very Old Mail\r\nDate: Fri, 01 Jan 2026 08:00:00 +0000\r\n\r\nOld body\r\n".to_vec();

        let mut bs_map = HashMap::new();
        bs_map.insert(2u32, bs_uid2);
        let mut sec_map = HashMap::new();
        sec_map.insert((2u32, "1".to_string()), text_sec);
        sec_map.insert((2u32, "2".to_string()), html_sec);
        sec_map.insert((2u32, "3".to_string()), png_b64);
        sec_map.insert((2u32, "4".to_string()), pdf_b64);

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 500,
            msgs: vec![
                MockMsg { uid: 1, seen: false, flagged: false, raw: old_raw },
                MockMsg { uid: 2, seen: false, flagged: false, raw: std::mem::take(&mut raw_full_with_att) },
            ],
            since_uids: Some(HashSet::from([2u32])),
            bodystructure_by_uid: bs_map,
            sections_by_uid: sec_map,
            ..Default::default()
        }));
        let addr = spawn_stateful_sync_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_sync_pol_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_pol".into(),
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

        // 1) Days30 + HeadersOnly: UID 1 (outside SINCE) is skipped; UID 2 fetched as HeadersOnly without BODY[] or .eml file.
        let mut pol = AccountSyncPolicy::default_for_account("acc_pol");
        pol.time_window = SyncTimeWindow::Days30;
        pol.download_scope = SyncDownloadScope::HeadersOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();
        let sum1 = sync_session_imap(&store, &eml_store, &acct, &mut s1, &caps1, 50).await.unwrap();
        let _ = s1.logout().await;
        assert_eq!(sum1.messages_fetched, 1);
        assert!(store.search_messages("Very Old Mail", 5).unwrap().is_empty());

        let inbox = store.find_folder_by_role("acc_pol", FolderRole::Inbox).unwrap().unwrap();
        let hdrs = store.list_folder_messages(&inbox.id, 10, 0).unwrap();
        assert_eq!(hdrs.len(), 1);
        assert_eq!(hdrs[0].imap_uid, Some(2));
        assert_eq!(hdrs[0].sync_state, MessageSyncState::HeadersOnly);
        assert!(hdrs[0].eml_rel_path.is_empty());
        let det_hdr = store.get_message_detail(&hdrs[0].id).unwrap().unwrap();
        assert_eq!(det_hdr.attachments.len(), 2);
        let pdf_att = det_hdr.attachments.iter().find(|a| a.filename == "contract.pdf").unwrap();
        assert_eq!(pdf_att.imap_section.as_deref(), Some("4"));
        assert!(!pdf_att.is_cached);

        // 2) Hydrate HeadersOnly -> BodyOnly: pulls text, html + inlined cid PNG, leaves PDF uncached!
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, _caps2) = login_and_prepare_session(c2, "a@qq.com", "pw", false).await.unwrap();
        let det_body = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s2,
            &det_hdr,
            &inbox,
            &pol,
            false,
        )
        .await
        .unwrap();
        assert_eq!(det_body.header.sync_state, MessageSyncState::BodyOnly);
        assert!(det_body.text_body.contains("正文第一段"));
        assert!(det_body.html_body.as_deref().unwrap().contains("data:image/png;base64,"));
        let pdf_after_body = det_body.attachments.iter().find(|a| a.filename == "contract.pdf").unwrap();
        assert!(!pdf_after_body.is_cached);

        // 3) On-demand single attachment section fetch decodes exact PDF bytes without downloading full .eml!
        let pdf_bytes = fetch_imap_attachment_section_on_session(&mut s2, "INBOX", inbox.uid_validity, 2, "4")
            .await
            .unwrap();
        assert_eq!(pdf_bytes, b"%PDF-1.4\n%FAKE-PDF");

        // 4) Hydrate BodyOnly -> Full writes genuine .eml SSOT to disk and sets is_cached = true!
        let det_full = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s2,
            &det_body,
            &inbox,
            &pol,
            true,
        )
        .await
        .unwrap();
        let _ = s2.logout().await;
        assert_eq!(det_full.header.sync_state, MessageSyncState::Full);
        assert!(!det_full.header.eml_rel_path.is_empty());
        assert!(eml_store.resolve_rel_path(&det_full.header.eml_rel_path).unwrap().is_file());
        assert!(det_full.attachments.iter().all(|a| a.is_cached));

        // 5) NewOnly on a fresh folder records remote watermark (last_uid=2) and fetches 0 historical emails!
        let acct_new = Account {
            id: "acc_new_only".into(),
            email: "new@qq.com".into(),
            ..acct.clone()
        };
        store.upsert_account(&acct_new).unwrap();
        let mut pol_new = AccountSyncPolicy::default_for_account("acc_new_only");
        pol_new.time_window = SyncTimeWindow::NewOnly;
        store.upsert_account_sync_policy(&pol_new).unwrap();
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, caps3) = login_and_prepare_session(c3, "new@qq.com", "pw", false).await.unwrap();
        let sum_new = sync_session_imap(&store, &eml_store, &acct_new, &mut s3, &caps3, 50).await.unwrap();
        let _ = s3.logout().await;
        assert_eq!(sum_new.messages_fetched, 0);
        let inbox_new = store.find_folder_by_role("acc_new_only", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(inbox_new.last_uid, 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    struct MockTcpReconnector {
        addr: std::net::SocketAddr,
        reconnect_count: Arc<Mutex<usize>>,
    }

    impl ImapReconnector<TcpStream> for MockTcpReconnector {
        async fn reconnect(&mut self) -> Result<(Session<TcpStream>, Vec<String>), ImapError> {
            *self.reconnect_count.lock().unwrap() += 1;
            let client = Client::new(TcpStream::connect(self.addr).await.map_err(ImapError::Io)?);
            let mut c = client;
            let _ = c.read_response().await.map_err(ImapError::Io)?;
            login_and_prepare_session(c, "a@qq.com", "pw", false).await
        }
    }

    #[derive(Clone, Default)]
    struct MultiFolderMockState {
        folders: Vec<(String, String, u32, Vec<MockMsg>)>, // (imap_name, attrs, uv, msgs)
        bad_bs_uids: HashMap<(String, u32), String>,
        mime_hdrs: HashMap<(String, u32, String), Vec<u8>>,
        sections: HashMap<(String, u32, String), Vec<u8>>,
        fail_fetch_folders: HashSet<String>,
        fail_store_folders: HashSet<String>,
        return_empty_fetch_folders: HashSet<String>,
        selected_order: Vec<String>,
        status_order: Vec<String>,
        changed_since_queries: Vec<(String, u64)>,
        omit_uidnext: bool,
        status_bad: bool,
        status_omit_unseen: bool,
        advertise_condstore: bool,
        folder_modseq: HashMap<String, u64>,
        msg_modseq: HashMap<(String, u32), u64>,
        return_empty_search_folders: HashSet<String>,
    }

    async fn spawn_multi_folder_server(
        state: Arc<Mutex<MultiFolderMockState>>,
    ) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let state = state.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = socket.into_split();
                    let mut reader = BufReader::new(rd);
                    let cap_line = if state.lock().unwrap().advertise_condstore {
                        "IMAP4rev1 IDLE CONDSTORE"
                    } else {
                        "IMAP4rev1 IDLE"
                    };
                    let _ = wr
                        .write_all(format!("* OK [CAPABILITY {cap_line}] Mock Multi\r\n").as_bytes())
                        .await;
                    let mut selected: Option<String> = None;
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
                                let _ = wr.write_all(format!("* CAPABILITY {cap_line}\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                            }
                            "STATUS" => {
                                let (folder_arg, status_bad, omit_unseen, adv_cs, found) = {
                                    let mut st = state.lock().unwrap();
                                    let folder_part = if let Some(qrest) = rest.strip_prefix('"') {
                                        qrest.split('"').next().unwrap_or("").to_string()
                                    } else {
                                        rest.split_whitespace().next().unwrap_or("").to_string()
                                    };
                                    st.status_order.push(folder_part.clone());
                                    let found = st
                                        .folders
                                        .iter()
                                        .find(|(n, _, _, _)| n == &folder_part)
                                        .map(|(_, _, uv, msgs)| {
                                            let max_uid = msgs.iter().map(|m| m.uid).max().unwrap_or(0);
                                            let unseen = msgs
                                                .iter()
                                                .filter(|m| !m.seen)
                                                .count();
                                            let modseq = st.folder_modseq.get(&folder_part).copied();
                                            (*uv, msgs.len(), max_uid + 1, unseen, modseq)
                                        });
                                    (folder_part, st.status_bad, st.status_omit_unseen, st.advertise_condstore, found)
                                };
                                if status_bad {
                                    let _ = wr.write_all(format!("{tag} BAD STATUS not supported\r\n").as_bytes()).await;
                                } else if let Some((uv, exists, uidnext, unseen, modseq)) = found {
                                    let mut items = vec![
                                        format!("MESSAGES {exists}"),
                                        format!("UIDNEXT {uidnext}"),
                                        format!("UIDVALIDITY {uv}"),
                                    ];
                                    if !omit_unseen {
                                        items.push(format!("UNSEEN {unseen}"));
                                    }
                                    if adv_cs && let Some(ms) = modseq {
                                        items.push(format!("HIGHESTMODSEQ {ms}"));
                                    }
                                    let resp = format!(
                                        "* STATUS \"{folder_arg}\" ({})\r\n{tag} OK STATUS\r\n",
                                        items.join(" ")
                                    );
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} NO missing\r\n").as_bytes()).await;
                                }
                            }
                            "LIST" => {
                                let folders = state.lock().unwrap().folders.clone();
                                for (name, attrs, _, _) in folders {
                                    let _ = wr.write_all(format!("* LIST ({attrs}) \"/\" \"{name}\"\r\n").as_bytes()).await;
                                }
                                let _ = wr.write_all(format!("{tag} OK LIST\r\n").as_bytes()).await;
                            }
                            "SELECT" => {
                                let raw_arg = rest.trim();
                                let folder_arg = if let Some(qrest) = raw_arg.strip_prefix('"') {
                                    qrest.split('"').next().unwrap_or("").to_string()
                                } else {
                                    raw_arg.split_whitespace().next().unwrap_or("").to_string()
                                };
                                let found = {
                                    let mut st = state.lock().unwrap();
                                    st.selected_order.push(folder_arg.clone());
                                    let omit_un = st.omit_uidnext;
                                    let modseq = st.folder_modseq.get(&folder_arg).copied();
                                    st.folders
                                        .iter()
                                        .find(|(n, _, _, _)| n == &folder_arg)
                                        .map(|(_, _, uv, msgs)| (*uv, msgs.len(), omit_un, msgs.iter().map(|m| m.uid).max().unwrap_or(0), modseq))
                                };
                                if let Some((uv, exists, omit_un, max_uid, modseq)) = found {
                                    selected = Some(folder_arg);
                                    let uidnext_line = if omit_un {
                                        String::new()
                                    } else {
                                        format!("* OK [UIDNEXT {}] ok\r\n", max_uid + 1)
                                    };
                                    let modseq_line = match modseq {
                                        Some(ms) => format!("* OK [HIGHESTMODSEQ {ms}] ok\r\n"),
                                        None => String::new(),
                                    };
                                    let resp = format!(
                                        "* {exists} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY {uv}] ok\r\n{uidnext_line}{modseq_line}{tag} OK [READ-WRITE] SELECT\r\n"
                                    );
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} NO missing\r\n").as_bytes()).await;
                                }
                            }
                            "UID" => {
                                let cur_folder = selected.clone().unwrap_or_default();
                                let mut rparts = rest.splitn(3, ' ');
                                let sub = rparts.next().unwrap_or("").to_ascii_uppercase();
                                let uid_set = rparts.next().unwrap_or("");
                                let items = rparts.next().unwrap_or("");
                                let items_upper = items.to_ascii_uppercase();
                                let (msgs, bad_bs, mime_hdrs, sections, fail_fetch, fail_store, empty_fetch, empty_search, msg_modseq) = {
                                    let st = state.lock().unwrap();
                                    let msgs = st
                                        .folders
                                        .iter()
                                        .find(|(n, _, _, _)| n == &cur_folder)
                                        .map(|(_, _, _, m)| m.clone())
                                        .unwrap_or_default();
                                    (
                                        msgs,
                                        st.bad_bs_uids.clone(),
                                        st.mime_hdrs.clone(),
                                        st.sections.clone(),
                                        st.fail_fetch_folders.contains(&cur_folder),
                                        st.fail_store_folders.contains(&cur_folder),
                                        st.return_empty_fetch_folders.contains(&cur_folder),
                                        st.return_empty_search_folders.contains(&cur_folder),
                                        st.msg_modseq.clone(),
                                    )
                                };
                                if sub == "SEARCH" {
                                    if empty_search {
                                        let _ = wr.write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                    } else {
                                        let ids: Vec<String> = msgs.iter().map(|m| m.uid.to_string()).collect();
                                        let _ = wr.write_all(format!("* SEARCH {}\r\n{tag} OK SEARCH\r\n", ids.join(" ")).as_bytes()).await;
                                    }
                                } else if sub == "FETCH" {
                                    if fail_fetch {
                                        let _ = wr.write_all(format!("{tag} NO fetch failed\r\n").as_bytes()).await;
                                        continue;
                                    }
                                    if empty_fetch && !items_upper.contains("BODY") {
                                        let _ = wr.write_all(format!("{tag} OK empty glitch\r\n").as_bytes()).await;
                                        continue;
                                    }
                                    let changed_since: Option<u64> = items_upper
                                        .find("CHANGEDSINCE ")
                                        .and_then(|pos| {
                                            let after = &items_upper[pos + "CHANGEDSINCE ".len()..];
                                            let digits: String = after
                                                .chars()
                                                .take_while(|c| c.is_ascii_digit())
                                                .collect();
                                            digits.parse::<u64>().ok()
                                        });
                                    if let Some(cs) = changed_since {
                                        state
                                            .lock()
                                            .unwrap()
                                            .changed_since_queries
                                            .push((cur_folder.clone(), cs));
                                    }
                                    let allowed = parse_uid_set_for_mock(uid_set, &msgs);
                                    let want_bs = items_upper.contains("BODYSTRUCTURE");
                                    let want_full = items_upper.contains("BODY.PEEK[]") || items_upper.contains("BODY[]");
                                    let want_hdr = items_upper.contains("BODY.PEEK[HEADER]") || items_upper.contains("BODY[HEADER]");
                                    let want_size = items_upper.contains("RFC822.SIZE");
                                    let mut requested_secs: Vec<String> = Vec::new();
                                    let mut scan = items;
                                    while let Some(idx) = scan.to_ascii_uppercase().find("BODY.PEEK[") {
                                        let after = &scan[idx + "BODY.PEEK[".len()..];
                                        if let Some(end) = after.find(']') {
                                            let sec = &after[..end];
                                            if !sec.is_empty() && !sec.eq_ignore_ascii_case("HEADER") {
                                                requested_secs.push(sec.to_string());
                                            }
                                            scan = &after[end + 1..];
                                        } else {
                                            break;
                                        }
                                    }
                                    for (seq_idx, m) in msgs.iter().enumerate() {
                                        if let Some(cs) = changed_since {
                                            let m_ms = msg_modseq.get(&(cur_folder.clone(), m.uid)).copied().unwrap_or(0);
                                            if m_ms <= cs {
                                                continue;
                                            }
                                        }
                                        if !allowed.contains(&m.uid) { continue; }
                                        let flag_str = match (m.seen, m.flagged) {
                                            (true, true) => "\\Seen \\Flagged",
                                            (true, false) => "\\Seen",
                                            (false, true) => "\\Flagged",
                                            (false, false) => "",
                                        };
                                        if want_bs && let Some(bs) = bad_bs.get(&(cur_folder.clone(), m.uid)) {
                                            let line = format!(
                                                "* {} FETCH (UID {} FLAGS ({flag_str}) RFC822.SIZE {} BODYSTRUCTURE {bs})\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                m.raw.len()
                                            );
                                            let _ = wr.write_all(line.as_bytes()).await;
                                            break;
                                        }
                                        if want_full {
                                            let hdr = format!(
                                                "* {} FETCH (UID {} FLAGS ({flag_str}) BODY[] {{{}}}\r\n",
                                                seq_idx + 1,
                                                m.uid,
                                                m.raw.len()
                                            );
                                            let _ = wr.write_all(hdr.as_bytes()).await;
                                            let _ = wr.write_all(&m.raw).await;
                                            let _ = wr.write_all(b")\r\n").await;
                                        } else {
                                            let mut head = format!("* {} FETCH (UID {} FLAGS ({flag_str})", seq_idx + 1, m.uid);
                                            if want_size {
                                                head.push_str(&format!(" RFC822.SIZE {}", m.raw.len()));
                                            }
                                            let _ = wr.write_all(head.as_bytes()).await;
                                            if want_hdr {
                                                let end = m.raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4).unwrap_or(m.raw.len());
                                                let h = &m.raw[..end];
                                                let _ = wr.write_all(format!(" BODY[HEADER] {{{}}}\r\n", h.len()).as_bytes()).await;
                                                let _ = wr.write_all(h).await;
                                            }
                                            for sec in &requested_secs {
                                                if let Some(base) = sec.strip_suffix(".MIME")
                                                    && let Some(mh) = mime_hdrs.get(&(cur_folder.clone(), m.uid, base.to_string()))
                                                {
                                                    let _ = wr.write_all(format!(" BODY[{sec}] {{{}}}\r\n", mh.len()).as_bytes()).await;
                                                    let _ = wr.write_all(mh).await;
                                                } else if let Some(sb) = sections.get(&(cur_folder.clone(), m.uid, sec.clone())) {
                                                    let _ = wr.write_all(format!(" BODY[{sec}] {{{}}}\r\n", sb.len()).as_bytes()).await;
                                                    let _ = wr.write_all(sb).await;
                                                }
                                            }
                                            let _ = wr.write_all(b")\r\n").await;
                                        }
                                    }
                                    let _ = wr.write_all(format!("{tag} OK UID FETCH\r\n").as_bytes()).await;
                                } else if sub == "STORE" && fail_store {
                                    let _ = wr.write_all(format!("{tag} NO store rejected\r\n").as_bytes()).await;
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

    #[tokio::test]
    async fn alimail_nil_bodystructure_falls_back_across_all_three_sites_and_isolates_folders() {
        let now_rfc = Utc::now().to_rfc2822();
        let bad_raw = format!(
            "From: sender@corp.test\r\nTo: a@qq.com\r\nMessage-ID: <nilbs@corp.test>\r\nSubject: Alimail NIL BS\r\nDate: {now_rfc}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello Body\r\n--b1\r\nContent-Type: application/octet-stream\r\nContent-Transfer-Encoding: quoted-printable\r\nContent-Disposition: attachment; filename=\"note.txt\"\r\n\r\nHi=20QP\r\n--b1--\r\n"
        );
        let inbox_raw = format!(
            "From: boss@corp.test\r\nTo: a@qq.com\r\nMessage-ID: <inbox1@corp.test>\r\nSubject: Inbox First\r\nDate: {now_rfc}\r\n\r\nInbox unread\r\n"
        );
        let alimail_nil_bs = r#"(("text" "plain" ("charset" "utf-8") NIL NIL "7bit" 10 1 NIL NIL NIL)("application" "octet-stream" NIL NIL NIL NIL 7 NIL ("attachment" NIL) NIL) "mixed" ("boundary" "b1") NIL NIL)"#.to_string();

        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("01 Projects/Northstar".into(), "\\HasNoChildren".into(), 10, vec![MockMsg { uid: 5352, seen: false, flagged: false, raw: bad_raw.into_bytes() }]),
                ("02 Archive/Design &- Specs".into(), "\\HasNoChildren".into(), 11, vec![MockMsg { uid: 9, seen: false, flagged: false, raw: inbox_raw.clone().into_bytes() }]),
                ("INBOX".into(), "\\HasNoChildren".into(), 12, vec![MockMsg { uid: 1, seen: false, flagged: false, raw: inbox_raw.into_bytes() }]),
            ],
            bad_bs_uids: HashMap::from([(("01 Projects/Northstar".into(), 5352), alimail_nil_bs)]),
            mime_hdrs: HashMap::from([(("01 Projects/Northstar".into(), 5352, "2".into()), b"Content-Type: application/octet-stream\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n".to_vec())]),
            sections: HashMap::from([(("01 Projects/Northstar".into(), 5352, "2".into()), b"Hi=20QP".to_vec())]),
            fail_fetch_folders: HashSet::from(["02 Archive/Design &- Specs".into()]),
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_nil_bs_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_ali".into(),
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
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account("acc_ali");
        pol.time_window = SyncTimeWindow::Days7;
        pol.download_scope = SyncDownloadScope::HeadersOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let recon_count = Arc::new(Mutex::new(0usize));
        let mut recon = MockTcpReconnector { addr, reconnect_count: recon_count.clone() };
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, mut caps1) = login_and_prepare_session(c1, "a@qq.com", "pw", false).await.unwrap();

        // Site 1: batch sync falls back to header-only on NIL BODYSTRUCTURE and still syncs INBOX first + refreshes unread.
        let mut never = SyncCancelReceiver::never();
        let sum = sync_session_imap_with_target(
            &store, &eml_store, &acct, &mut s1, &mut caps1, 50, SyncMode::Full, &pol, None, Some(&mut recon), None, &mut never,
        )
        .await
        .unwrap();
        assert_eq!(sum.folders_synced, 2); // INBOX + Northstar (Design & Specs failed)
        assert_eq!(sum.messages_fetched, 2);
        assert_eq!(state.lock().unwrap().selected_order[0], "INBOX");
        let folders = store.list_folders("acc_ali").unwrap();
        let archive_folder = folders.iter().find(|f| f.imap_name == "02 Archive/Design &- Specs").unwrap();
        assert_eq!(archive_folder.display_name, "02 Archive/Design & Specs");
        let inbox = folders.iter().find(|f| f.imap_name == "INBOX").unwrap();
        assert_eq!(inbox.unread_count, 1);
        let proj = folders.iter().find(|f| f.imap_name == "01 Projects/Northstar").unwrap();
        assert_eq!(proj.unread_count, 1);
        assert!(*recon_count.lock().unwrap() >= 1);

        let proj_msgs = store.list_folder_messages(&proj.id, 10, 0).unwrap();
        assert_eq!(proj_msgs[0].sync_state, MessageSyncState::HeadersOnly);
        let det_hdr = store.get_message_detail(&proj_msgs[0].id).unwrap().unwrap();

        // Site 3: attachment section fallback parses .MIME Content-Transfer-Encoding (quoted-printable, not base64).
        let att_bytes = fetch_imap_attachment_section_with_reconnect(
            &mut s1, "01 Projects/Northstar", proj.uid_validity, 5352, "2", Some(&mut recon),
        )
        .await
        .unwrap();
        assert_eq!(att_bytes, b"Hi QP");

        // Site 2: hydrate_message(download_full=false) falls back to full BODY.PEEK[] within cap.
        let det_full = hydrate_message_with_reconnect(
            &store, &eml_store, &acct, &mut s1, &det_hdr, proj, &pol, false, Some(&mut recon),
        )
        .await
        .unwrap();
        let _ = s1.logout().await;
        assert_eq!(det_full.header.sync_state, MessageSyncState::Full);
        assert!(det_full.text_body.contains("Hello Body"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uidvalidity_reset_and_empty_fetch_under_time_window_preserve_local_messages() {
        let now_rfc = Utc::now().to_rfc2822();
        let make_msg = |uid: u32| MockMsg {
            uid,
            seen: false,
            flagged: false,
            raw: format!(
                "From: s@qq.com\r\nTo: a@qq.com\r\nSubject: NoMsgId {uid}\r\nDate: {now_rfc}\r\n\r\nBody {uid}\r\n"
            )
            .into_bytes(),
        };
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![("INBOX".into(), "\\HasNoChildren".into(), 100, vec![make_msg(1), make_msg(2), make_msg(3)])],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rustyfox_p0_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_p0".into(),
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
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        // Initial full sync fetches 3 messages.
        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@qq.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s, &caps, 50).await.unwrap();
        let inbox = store.find_folder_by_role("acc_p0", FolderRole::Inbox).unwrap().unwrap();
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 3);

        // P0-2: Under days7 window, empty UID FETCH on non-empty folder must error and preserve all 3 rows + .eml files.
        let mut pol_d7 = AccountSyncPolicy::default_for_account("acc_p0");
        pol_d7.time_window = SyncTimeWindow::Days7;
        store.upsert_account_sync_policy(&pol_d7).unwrap();
        state.lock().unwrap().return_empty_fetch_folders.insert("INBOX".into());
        let res_empty = sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 50, SyncMode::Full, &pol_d7).await;
        assert!(res_empty.is_err());
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 3);

        // P0-1: UIDVALIDITY reset under days7 + max_per_folder=1 must NOT delete pre-reset local messages.
        {
            let mut st = state.lock().unwrap();
            st.return_empty_fetch_folders.clear();
            st.folders[0].2 = 200; // bump UIDVALIDITY
            st.folders[0].3 = vec![make_msg(10)]; // only 1 message returned
        }
        sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 1, SyncMode::Full, &pol_d7).await.unwrap();
        assert!(store.count_folder_messages(&inbox.id).unwrap() >= 3);

        // P0-1 + B2A-03: NewOnly on empty folder missing UIDNEXT sets sync_initialized=1 so UID 1 arriving later IS fetched.
        let acct_new = Account { id: "acc_no_uidnext".into(), email: "n@qq.com".into(), ..acct.clone() };
        store.upsert_account(&acct_new).unwrap();
        let mut pol_new = AccountSyncPolicy::default_for_account("acc_no_uidnext");
        pol_new.time_window = SyncTimeWindow::NewOnly;
        store.upsert_account_sync_policy(&pol_new).unwrap();
        {
            let mut st = state.lock().unwrap();
            st.omit_uidnext = true;
            st.folders[0].3.clear();
        }
        sync_session_imap_with_policy(&store, &eml_store, &acct_new, &mut s, &caps, 50, SyncMode::Full, &pol_new).await.unwrap();
        let inbox_new = store.find_folder_by_role("acc_no_uidnext", FolderRole::Inbox).unwrap().unwrap();
        assert!(store.is_folder_sync_initialized(&inbox_new.id).unwrap());
        assert_eq!(inbox_new.last_uid, 0);

        state.lock().unwrap().folders[0].3 = vec![make_msg(1)];
        let sum_after = sync_session_imap_with_policy(&store, &eml_store, &acct_new, &mut s, &caps, 50, SyncMode::Full, &pol_new).await.unwrap();
        let _ = s.logout().await;
        assert_eq!(sum_after.messages_fetched, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn retention_policy_skips_failed_folders() {
        let old_rfc = "Mon, 01 Jan 2024 00:00:00 +0000";
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), 1, vec![MockMsg {
                    uid: 1, seen: true, flagged: false,
                    raw: format!("From: s@x.com\r\nTo: a@x.com\r\nMessage-ID: <old_in@x.com>\r\nSubject: OldIn\r\nDate: {old_rfc}\r\n\r\nold\r\n").into_bytes(),
                }]),
                ("Broken".into(), "\\HasNoChildren".into(), 2, vec![MockMsg {
                    uid: 1, seen: true, flagged: false,
                    raw: format!("From: s@x.com\r\nTo: a@x.com\r\nMessage-ID: <old_br@x.com>\r\nSubject: OldBr\r\nDate: {old_rfc}\r\n\r\nold\r\n").into_bytes(),
                }]),
            ],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_ret_skip_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_ret".into(),
            kind: AccountKind::Imap,
            email: "a@x.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@x.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@x.com", "pw", false).await.unwrap();
        sync_session_imap(&store, &eml_store, &acct, &mut s, &caps, 50).await.unwrap();

        state.lock().unwrap().fail_fetch_folders.insert("Broken".into());
        let mut pol = AccountSyncPolicy::default_for_account("acc_ret");
        pol.time_window = SyncTimeWindow::Days7;
        pol.retention_policy = RetentionPolicy::PruneLocal;
        sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 50, SyncMode::Full, &pol).await.unwrap();
        let _ = s.logout().await;

        let inbox = store.find_folder_by_role("acc_ret", FolderRole::Inbox).unwrap().unwrap();
        let broken = store.list_folders("acc_ret").unwrap().into_iter().find(|f| f.imap_name == "Broken").unwrap();
        assert_eq!(store.count_folder_messages(&inbox.id).unwrap(), 0);
        assert_eq!(store.count_folder_messages(&broken.id).unwrap(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn batch_2a_partial_filters_uid_matching_unknown_encoding_and_older_sync_guards() {
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), 10, vec![
                    MockMsg {
                        uid: 1, seen: false, flagged: false,
                        raw: b"From: bot@alerts.example\r\nTo: a@x.com\r\nMessage-ID: <p1@x.com>\r\nSubject: Alert1\r\nDate: Fri, 20 Dec 2026 01:00:00 +0000\r\n\r\nhello\r\n".to_vec(),
                    },
                    MockMsg {
                        uid: 2, seen: false, flagged: false,
                        raw: b"From: s@x.com\r\nTo: a@x.com\r\nMessage-ID: <p2@x.com>\r\nSubject: AttMsg\r\nDate: Fri, 20 Dec 2026 02:00:00 +0000\r\n\r\nbody\r\n".to_vec(),
                    },
                ]),
            ],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_2a_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_2a".into(),
            kind: AccountKind::Imap,
            email: "a@x.com".into(),
            display_name: "A".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@x.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let other_acct = Account { id: "acc_other".into(), email: "o@x.com".into(), ..acct.clone() };
        store.upsert_account(&other_acct).unwrap();
        let other_fld = store.get_or_create_folder("acc_other", "INBOX", FolderRole::Inbox).unwrap();

        // Filter archiving mail from bot@alerts.example should apply to partial_items and clear notify_candidate.
        store.upsert_filter(&rustyfox_core::filters::FilterRule {
            id: "flt_arch".into(),
            name: "Archive alerts".into(),
            enabled: true,
            priority: 1,
            match_mode: rustyfox_core::filters::FilterMatchMode::All,
            account_id: Some("acc_2a".into()),
            conditions: vec![rustyfox_core::filters::FilterCondition {
                field: rustyfox_core::filters::FilterField::From,
                op: rustyfox_core::filters::FilterOp::Contains,
                value: "bot@alerts.example".into(),
            }],
            actions: vec![rustyfox_core::filters::FilterAction::Archive],
            stop_processing: false,
            created_at: 1,
            updated_at: 1,
        }).unwrap();

        let mut pol = AccountSyncPolicy::default_for_account("acc_2a");
        pol.download_scope = SyncDownloadScope::BodyOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, caps) = login_and_prepare_session(c, "a@x.com", "pw", false).await.unwrap();
        // Because mock omits BODYSTRUCTURE, BodyOnly must stay conservative (headers_only) and STILL run filters!
        let sum = sync_session_imap_with_policy(&store, &eml_store, &acct, &mut s, &caps, 50, SyncMode::Full, &pol).await.unwrap();
        assert_eq!(sum.filters_matched, 1);
        assert!(sum.newly_fetched_inbox_ids.is_empty());
        let archive = store.find_folder_by_role("acc_2a", FolderRole::Archive).unwrap().unwrap();
        assert_eq!(store.count_folder_messages(&archive.id).unwrap(), 1);
        let archived_id = store.list_folder_message_ids(&archive.id).unwrap().pop().unwrap();
        let archived = store.get_message_detail(&archived_id).unwrap().unwrap();
        assert_eq!(archived.header.sync_state, MessageSyncState::HeadersOnly);

        // sync_folder_older_messages rejects cross-account folder_id.
        let cross_err = sync_folder_older_messages(&store, &eml_store, &acct, "pw", &other_fld.id, 10).await;
        assert!(cross_err.is_err());

        // sync_folder_older_on_session rejects UIDVALIDITY mismatch before fetching stale UIDs.
        let mut inbox_2a = store.find_folder_by_role("acc_2a", FolderRole::Inbox).unwrap().unwrap();
        inbox_2a.uid_validity = Some(999);
        let uv_err = sync_folder_older_on_session(
            &store, &eml_store, &acct, &mut s, &caps, &inbox_2a, &pol, None, None, &HashSet::new(), 10,
        ).await;
        assert!(uv_err.is_err());

        // fetch_imap_attachment_section_on_session does NOT decode unknown encoding as base64.
        state.lock().unwrap().sections.insert(("INBOX".into(), 2, "2".into()), b"PlainRaw!".to_vec());
        let got_bytes = fetch_imap_attachment_section_on_session(&mut s, "INBOX", None, 2, "2").await.unwrap();
        assert_eq!(got_bytes, b"PlainRaw!");

        let _ = s.logout().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn sync_selected_folders_bypasses_exclusion_and_ignores_cross_account_ids() {
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".into(),
                "\\HasNoChildren".into(),
                1,
                vec![MockMsg {
                    uid: 1,
                    seen: false,
                    flagged: false,
                    raw: b"From: a@example.com\r\nSubject: Root\r\nMessage-ID: <root@example.com>\r\n\r\nHi\r\n".to_vec(),
                }],
            )],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_sel_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_sel".into(),
            kind: AccountKind::Imap,
            email: "s@x.com".into(),
            display_name: "S".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "s@x.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let other = Account { id: "acc_sel_other".into(), email: "o@x.com".into(), ..acct.clone() };
        store.upsert_account(&other).unwrap();
        let inbox = store.get_or_create_folder("acc_sel", "INBOX", FolderRole::Inbox).unwrap();
        let other_inbox = store.get_or_create_folder("acc_sel_other", "INBOX", FolderRole::Inbox).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account("acc_sel");
        pol.excluded_folders = vec!["INBOX".into()];
        store.upsert_account_sync_policy(&pol).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, mut caps) = login_and_prepare_session(c, "s@x.com", "pw", false).await.unwrap();
        let target_ids = vec![inbox.id.clone(), other_inbox.id.clone()];
        let events = Arc::new(Mutex::new(Vec::<SyncProgressEvent>::new()));
        let events_cb = events.clone();
        let progress_fn = move |ev: SyncProgressEvent| {
            events_cb.lock().unwrap().push(ev);
        };
        let mut never = SyncCancelReceiver::never();
        let sum = sync_session_imap_with_target::<TcpStream, NoReconnect>(
            &store,
            &eml_store,
            &acct,
            &mut s,
            &mut caps,
            50,
            SyncMode::Full,
            &pol,
            Some(&target_ids),
            None,
            Some(&progress_fn),
            &mut never,
        )
        .await
        .unwrap();
        assert_eq!(sum.folders_synced, 1);
        assert_eq!(sum.messages_fetched, 1);
        assert_eq!(store.count_folder_messages(&other_inbox.id).unwrap(), 0);
        {
            let recorded = events.lock().unwrap();
            assert!(recorded.iter().any(|e| e.stage == "syncing_folder" && e.folder_index == 1 && e.folder_total == 1));
            assert!(recorded.iter().any(|e| e.stage == "fetching" && e.fetched == 1 && e.total == 1));
        }
        let _ = s.logout().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn hydrate_falls_back_to_full_when_server_omits_bodystructure() {
        let now_rfc = Utc::now().to_rfc2822();
        let raw = format!(
            "From: a@example.com\r\nTo: b@example.com\r\nMessage-ID: <nobs@example.com>\r\nSubject: No BS\r\nDate: {now_rfc}\r\n\r\nFull fallback body\r\n"
        );
        // Mock server returns NO BODYSTRUCTURE by default unless registered in `bad_bs_uids`.
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".into(),
                "\\HasNoChildren".into(),
                10,
                vec![MockMsg {
                    uid: 7,
                    seen: false,
                    flagged: false,
                    raw: raw.into_bytes(),
                }],
            )],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_miss_bs_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_nobs".into(),
            kind: AccountKind::Imap,
            email: "b@example.com".into(),
            display_name: "B".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "b@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let inbox = store.get_or_create_folder("acc_nobs", "INBOX", FolderRole::Inbox).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account("acc_nobs");
        pol.download_scope = SyncDownloadScope::HeadersOnly;
        store.upsert_account_sync_policy(&pol).unwrap();

        let hdr_detail = rustyfox_core::eml::parse_header_only_bytes(
            b"From: a@example.com\r\nSubject: No BS\r\n",
            ParseEmlParams {
                id: "m_nobs".into(),
                account_id: "acc_nobs",
                folder_id: &inbox.id,
                imap_uid: Some(7),
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: false,
                is_starred: false,
            },
            512,
            vec![],
        );
        store.insert_message(&hdr_detail).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, _caps) = login_and_prepare_session(c, "b@example.com", "pw", false).await.unwrap();

        // Even with reconnector = None, missing BODYSTRUCTURE falls back on the same session to full BODY.PEEK[].
        let hydrated = hydrate_message_with_reconnect::<TcpStream, NoReconnect>(
            &store,
            &eml_store,
            &acct,
            &mut s,
            &hdr_detail,
            &inbox,
            &pol,
            false,
            None,
        )
        .await
        .unwrap();
        let _ = s.logout().await;
        assert_eq!(hydrated.header.sync_state, MessageSyncState::Full);
        assert!(hydrated.text_body.contains("Full fallback body"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn p0_hydrate_rejects_uidvalidity_mismatch_without_overwriting_eml() {
        let now_rfc = chrono::Utc::now().to_rfc2822();
        let raw = format!(
            "From: a@example.com\r\nTo: b@example.com\r\nMessage-ID: <uv@example.com>\r\nSubject: Wrong UID\r\nDate: {now_rfc}\r\n\r\nDifferent message\r\n"
        );
        // Server reports UIDVALIDITY = 999 while local folder recorded UIDVALIDITY = 10.
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".into(),
                "\\HasNoChildren".into(),
                999,
                vec![MockMsg {
                    uid: 7,
                    seen: false,
                    flagged: false,
                    raw: raw.into_bytes(),
                }],
            )],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_uv_mismatch_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_uv".into(),
            kind: AccountKind::Imap,
            email: "b@example.com".into(),
            display_name: "B".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "b@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let mut inbox = store.get_or_create_folder("acc_uv", "INBOX", FolderRole::Inbox).unwrap();
        inbox.uid_validity = Some(10);
        let pol = AccountSyncPolicy::default_for_account("acc_uv");
        let hdr_detail = rustyfox_core::eml::parse_header_only_bytes(
            b"From: old@example.com\r\nSubject: Old Message\r\n",
            ParseEmlParams {
                id: "msg_uv_7".into(),
                account_id: "acc_uv",
                folder_id: &inbox.id,
                imap_uid: Some(7),
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: false,
                is_starred: false,
            },
            256,
            vec![],
        );
        store.insert_message(&hdr_detail).unwrap();

        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, _caps) = login_and_prepare_session(c, "b@example.com", "pw", false).await.unwrap();
        let err = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s,
            &hdr_detail,
            &inbox,
            &pol,
            true,
        )
        .await
        .expect_err("UIDVALIDITY mismatch must abort hydration");
        assert!(err.to_string().contains("UIDVALIDITY changed"));
        let unchanged = store.get_message_detail("msg_uv_7").unwrap().unwrap();
        assert_eq!(unchanged.header.sync_state, MessageSyncState::HeadersOnly);
        assert!(unchanged.header.eml_rel_path.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b1_status_skips_20_unchanged_folders_handles_mutations_truncation_missing_and_bad() {
        let mut folders = vec![(
            "INBOX".to_string(),
            String::new(),
            100u32,
            vec![MockMsg {
                uid: 1,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: Inbox 1\r\nMessage-ID: <in1@t.com>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\nHi\r\n".to_vec(),
            }],
        )];
        for i in 1..=20 {
            folders.push((
                format!("Folder_{i:02}"),
                String::new(),
                200 + i,
                vec![MockMsg {
                    uid: 10,
                    seen: true,
                    flagged: false,
                    raw: format!(
                        "From: a@t.com\r\nSubject: F{i}\r\nMessage-ID: <f{i}_10@t.com>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\nBody {i}\r\n"
                    )
                    .into_bytes(),
                }],
            ));
        }

        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders,
            ..MultiFolderMockState::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;
        let dir = std::env::temp_dir().join(format!("rustyfox_b1_status_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_b1".into(),
            kind: AccountKind::Imap,
            email: "u@t.com".into(),
            display_name: "U".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "u@t.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        let connect_session = |addr: std::net::SocketAddr| async move {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            login_and_prepare_session(c, "u@t.com", "pw", false).await.unwrap()
        };

        // Sync 1: initializes snapshots for all 21 folders
        let (mut s1, caps1) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s1, &caps1, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 2 (automatic Full, nothing changed): ONLY INBOX is SELECTed; all 20 non-INBOX folders skipped via STATUS!
        state.lock().unwrap().selected_order.clear();
        state.lock().unwrap().status_order.clear();
        let (mut s2, caps2) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s2, &caps2, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order, vec!["INBOX".to_string()]);
        assert_eq!(state.lock().unwrap().status_order.len(), 20);

        // Sync 3: delete+add cancels MESSAGES count in Folder_05 (UID 10 -> UID 11) -> UIDNEXT changed -> MUST SELECT Folder_05!
        {
            let mut st = state.lock().unwrap();
            st.selected_order.clear();
            let f5 = st.folders.iter_mut().find(|(n, _, _, _)| n == "Folder_05").unwrap();
            f5.3 = vec![MockMsg {
                uid: 11,
                seen: true,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: F5 replaced\r\nMessage-ID: <f5_11@t.com>\r\nDate: Mon, 02 Dec 2026 10:00:00 +0000\r\n\r\nNew\r\n".to_vec(),
            }];
        }
        let (mut s3, caps3) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s3, &caps3, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(
            state.lock().unwrap().selected_order,
            vec!["INBOX".to_string(), "Folder_05".to_string()]
        );

        // Sync 4: ManualFull NEVER skips via STATUS
        state.lock().unwrap().selected_order.clear();
        let (mut s4, caps4) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s4, &caps4, 200, SyncMode::ManualFull)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 5: STATUS missing UNSEEN -> falls back to SELECT for all folders
        {
            let mut st = state.lock().unwrap();
            st.selected_order.clear();
            st.status_omit_unseen = true;
        }
        let (mut s5, caps5) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s5, &caps5, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 6: STATUS BAD -> disables STATUS for session and falls back cleanly without error
        {
            let mut st = state.lock().unwrap();
            st.selected_order.clear();
            st.status_omit_unseen = false;
            st.status_bad = true;
        }
        let (mut s6, caps6) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s6, &caps6, 200, SyncMode::Full)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().selected_order.len(), 21);

        // Sync 7: Truncated folder (`max_per_folder = 1` with 3 messages) MUST NOT mark sync_complete,
        // so the next sync continues backfilling remaining messages.
        {
            let mut st = state.lock().unwrap();
            st.status_bad = false;
            st.selected_order.clear();
            let f1 = st.folders.iter_mut().find(|(n, _, _, _)| n == "Folder_01").unwrap();
            f1.3.push(MockMsg {
                uid: 12,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: F1_12\r\nMessage-ID: <f1_12@t.com>\r\nDate: Tue, 02 Dec 2026 10:00:00 +0000\r\n\r\n12\r\n".to_vec(),
            });
            f1.3.push(MockMsg {
                uid: 13,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: F1_13\r\nMessage-ID: <f1_13@t.com>\r\nDate: Wed, 03 Dec 2026 10:00:00 +0000\r\n\r\n13\r\n".to_vec(),
            });
        }
        let (mut s7a, caps7a) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s7a, &caps7a, 1, SyncMode::Full)
            .await
            .unwrap();
        let f1_id = store
            .list_folders(&acct.id)
            .unwrap()
            .into_iter()
            .find(|f| f.imap_name == "Folder_01")
            .unwrap()
            .id;
        assert!(!store.get_folder_sync_snapshot(&f1_id).unwrap().sync_complete);
        assert_eq!(store.count_folder_messages(&f1_id).unwrap(), 2);

        // Next sync with same STATUS still selects Folder_01 and downloads the remaining message!
        state.lock().unwrap().selected_order.clear();
        let (mut s7b, caps7b) = connect_session(addr).await;
        sync_session_imap_with_mode(&store, &eml_store, &acct, &mut s7b, &caps7b, 1, SyncMode::Full)
            .await
            .unwrap();
        assert!(state.lock().unwrap().selected_order.contains(&"Folder_01".to_string()));
        assert_eq!(store.count_folder_messages(&f1_id).unwrap(), 3);
        assert!(store.get_folder_sync_snapshot(&f1_id).unwrap().sync_complete);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b2_condstore_syncs_flags_new_msgs_and_deletions_matching_full_sync_and_handles_regression() {
        let mut folder_modseq = HashMap::new();
        folder_modseq.insert("INBOX".to_string(), 100u64);
        let mut msg_modseq = HashMap::new();
        msg_modseq.insert(("INBOX".to_string(), 1), 100u64);
        msg_modseq.insert(("INBOX".to_string(), 2), 100u64);
        msg_modseq.insert(("INBOX".to_string(), 3), 100u64);

        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![(
                "INBOX".to_string(),
                String::new(),
                77,
                vec![
                    MockMsg {
                        uid: 1,
                        seen: false,
                        flagged: false,
                        raw: b"From: a@t.com\r\nSubject: M1\r\nMessage-ID: <cs1@t.com>\r\nDate: Mon, 01 Dec 2026 09:00:00 +0000\r\n\r\n1\r\n".to_vec(),
                    },
                    MockMsg {
                        uid: 2,
                        seen: true,
                        flagged: false,
                        raw: b"From: a@t.com\r\nSubject: M2\r\nMessage-ID: <cs2@t.com>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\n2\r\n".to_vec(),
                    },
                    MockMsg {
                        uid: 3,
                        seen: false,
                        flagged: false,
                        raw: b"From: a@t.com\r\nSubject: M3\r\nMessage-ID: <cs3@t.com>\r\nDate: Mon, 01 Dec 2026 11:00:00 +0000\r\n\r\n3\r\n".to_vec(),
                    },
                ],
            )],
            advertise_condstore: true,
            folder_modseq,
            msg_modseq,
            ..MultiFolderMockState::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let make_env = |tag: &str| {
            let dir = std::env::temp_dir().join(format!("rustyfox_b2_{tag}_{}", Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
            let eml_store = EmlStore::new(&dir).unwrap();
            let acct = Account {
                id: "acc_b2".into(),
                kind: AccountKind::Imap,
                email: "u@t.com".into(),
                display_name: "U".into(),
                imap_host: "127.0.0.1".into(),
                imap_port: addr.port(),
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "127.0.0.1".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "u@t.com".into(),
                send_imap_id: false,
                auto_append_sent: false,
            };
            store.upsert_account(&acct).unwrap();
            (dir, store, eml_store, acct)
        };

        let (dir_cs, store_cs, eml_cs, acct_cs) = make_env("cs");
        let (dir_full, store_full, eml_full, acct_full) = make_env("full");

        let connect = || async {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            login_and_prepare_session(c, "u@t.com", "pw", false).await.unwrap()
        };

        // Initial full sync on both stores
        let (mut s1, caps1) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s1, &caps1, 200, SyncMode::Full).await.unwrap();
        let (mut s2, caps2) = connect().await;
        sync_session_imap_with_mode(&store_full, &eml_full, &acct_full, &mut s2, &caps2, 200, SyncMode::ManualFull).await.unwrap();

        // Apply mutations on server:
        // - UID 1 becomes \Seen \Flagged (modseq 105)
        // - UID 2 is expunged
        // - UID 4 arrives unread (modseq 106)
        {
            let mut st = state.lock().unwrap();
            st.changed_since_queries.clear();
            let inbox = st.folders.iter_mut().find(|(n, _, _, _)| n == "INBOX").unwrap();
            inbox.3.retain(|m| m.uid != 2);
            let m1 = inbox.3.iter_mut().find(|m| m.uid == 1).unwrap();
            m1.seen = true;
            m1.flagged = true;
            inbox.3.push(MockMsg {
                uid: 4,
                seen: false,
                flagged: false,
                raw: b"From: a@t.com\r\nSubject: M4\r\nMessage-ID: <cs4@t.com>\r\nDate: Mon, 01 Dec 2026 12:00:00 +0000\r\n\r\n4\r\n".to_vec(),
            });
            st.folder_modseq.insert("INBOX".into(), 106);
            st.msg_modseq.insert(("INBOX".into(), 1), 105);
            st.msg_modseq.insert(("INBOX".into(), 4), 106);
        }

        // Sync store_cs via CONDSTORE incremental path; sync store_full via ManualFull path
        let (mut s3, caps3) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s3, &caps3, 200, SyncMode::Full).await.unwrap();
        assert_eq!(
            state.lock().unwrap().changed_since_queries,
            vec![("INBOX".to_string(), 100u64)]
        );

        let (mut s4, caps4) = connect().await;
        sync_session_imap_with_mode(&store_full, &eml_full, &acct_full, &mut s4, &caps4, 200, SyncMode::ManualFull).await.unwrap();

        let state_snapshot = |store: &StorageStore| -> Vec<(Option<u32>, bool, bool)> {
            let mut v: Vec<_> = store
                .search_messages("", 100)
                .unwrap()
                .into_iter()
                .map(|m| (m.imap_uid, m.is_read, m.is_starred))
                .collect();
            v.sort_by_key(|t| t.0);
            v
        };
        let expected = vec![(Some(1), true, true), (Some(3), false, false), (Some(4), false, false)];
        assert_eq!(state_snapshot(&store_cs), expected);
        assert_eq!(state_snapshot(&store_cs), state_snapshot(&store_full));

        // Modseq regression (server drops from 106 -> 50) must fall back to full path without issuing CHANGEDSINCE
        {
            let mut st = state.lock().unwrap();
            st.changed_since_queries.clear();
            st.folder_modseq.insert("INBOX".into(), 50);
            let inbox = st.folders.iter_mut().find(|(n, _, _, _)| n == "INBOX").unwrap();
            inbox.3.iter_mut().find(|m| m.uid == 3).unwrap().seen = true;
        }
        let (mut s5, caps5) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s5, &caps5, 200, SyncMode::Full).await.unwrap();
        assert!(state.lock().unwrap().changed_since_queries.is_empty());
        assert_eq!(
            state_snapshot(&store_cs),
            vec![(Some(1), true, true), (Some(3), true, false), (Some(4), false, false)]
        );

        // Non-empty folder returning empty UID SEARCH ALL under CONDSTORE must NOT wipe local messages
        {
            let mut st = state.lock().unwrap();
            st.return_empty_search_folders.insert("INBOX".into());
            st.folder_modseq.insert("INBOX".into(), 60);
        }
        let (mut s6, caps6) = connect().await;
        let _ = sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s6, &caps6, 200, SyncMode::Full).await;
        assert_eq!(
            state_snapshot(&store_cs),
            vec![(Some(1), true, true), (Some(3), true, false), (Some(4), false, false)]
        );

        // Pending writeback on UID 3 prevents modseq advance and preserves local unread state
        let inbox_id = store_cs
            .list_folders(&acct_cs.id)
            .unwrap()
            .into_iter()
            .find(|f| f.imap_name == "INBOX")
            .unwrap()
            .id;
        let before_modseq = store_cs.get_folder_sync_snapshot(&inbox_id).unwrap().highest_modseq;
        let pending_op_id = store_cs
            .enqueue_imap_op(&acct_cs.id, "set_flags", "INBOX", None, 3, r#"{"is_read":false}"#, "")
            .unwrap();
        {
            let mut st = state.lock().unwrap();
            st.return_empty_search_folders.remove("INBOX");
            st.fail_store_folders.insert("INBOX".into());
            st.folder_modseq.insert("INBOX".into(), 70);
            st.msg_modseq.insert(("INBOX".into(), 3), 70);
            st.folders[0].3.iter_mut().find(|m| m.uid == 3).unwrap().flagged = true;
        }
        let (mut s7, caps7) = connect().await;
        sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut s7, &caps7, 200, SyncMode::Full).await.unwrap();
        assert_eq!(
            store_cs.get_folder_sync_snapshot(&inbox_id).unwrap().highest_modseq,
            before_modseq,
            "modseq must not advance when a UID flag update was skipped due to pending writeback"
        );
        let m3_after = store_cs
            .search_messages("M3", 10)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert!(!m3_after.is_starred, "skipped UID 3 must not overwrite local flags");

        // Clear pending op and run 5 randomized server-mutation rounds comparing CONDSTORE vs Full sync
        state.lock().unwrap().fail_store_folders.remove("INBOX");
        store_cs.delete_pending_imap_op(pending_op_id).unwrap();
        let mut rng: u64 = 0x5EED_C0AD_5702_E123;
        let mut next_uid: u32 = 5;
        let mut cur_modseq: u64 = 70;
        for round in 0..5u64 {
            {
                let mut st_guard = state.lock().unwrap();
                let st = &mut *st_guard;
                let msgs = &mut st.folders[0].3;
                let msg_modseq = &mut st.msg_modseq;
                for _step in 0..3 {
                    rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    match (rng >> 32) % 3 {
                        0 => {
                            // Add new message
                            cur_modseq += 1;
                            let u = next_uid;
                            next_uid += 1;
                            msgs.push(MockMsg {
                                uid: u,
                                seen: (rng & 1) == 1,
                                flagged: (rng & 2) == 2,
                                raw: format!(
                                    "From: r@t.com\r\nSubject: R{round}_{u}\r\nMessage-ID: <r{round}_{u}@t.com>\r\nDate: Tue, 02 Dec 2026 12:00:00 +0000\r\n\r\nbody {u}\r\n"
                                )
                                .into_bytes(),
                            });
                            msg_modseq.insert(("INBOX".into(), u), cur_modseq);
                        }
                        1 if !msgs.is_empty() => {
                            // Toggle flags on an existing message
                            cur_modseq += 1;
                            let idx = ((rng >> 16) as usize) % msgs.len();
                            msgs[idx].seen = !msgs[idx].seen;
                            if (rng & 4) != 0 {
                                msgs[idx].flagged = !msgs[idx].flagged;
                            }
                            let u = msgs[idx].uid;
                            msg_modseq.insert(("INBOX".into(), u), cur_modseq);
                        }
                        2 if msgs.len() > 1 => {
                            // Expunge one message
                            cur_modseq += 1;
                            let idx = ((rng >> 16) as usize) % msgs.len();
                            let removed = msgs.remove(idx);
                            msg_modseq.remove(&("INBOX".into(), removed.uid));
                        }
                        _ => {}
                    }
                }
                st.folder_modseq.insert("INBOX".into(), cur_modseq);
            }
            let (mut sc, capsc) = connect().await;
            sync_session_imap_with_mode(&store_cs, &eml_cs, &acct_cs, &mut sc, &capsc, 200, SyncMode::Full).await.unwrap();
            let (mut sf, capsf) = connect().await;
            sync_session_imap_with_mode(&store_full, &eml_full, &acct_full, &mut sf, &capsf, 200, SyncMode::ManualFull).await.unwrap();
            assert_eq!(
                state_snapshot(&store_cs),
                state_snapshot(&store_full),
                "CONDSTORE state diverged from Full sync at round {round}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir_cs);
        let _ = std::fs::remove_dir_all(&dir_full);
    }

    /// Defect A verification: cancelling a sync stalled on a slow IMAP server releases
    /// `account_sync_lock` promptly (<< 3s; pre-fix waited the full 4.01s server stall),
    /// leaves SQLite & EmlStore clean, and does not affect another account syncing concurrently.
    #[tokio::test]
    async fn delete_cancels_slow_sync_promptly_and_isolates_other_accounts() {
        let listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_a = listener_a.local_addr().unwrap();
        let (fetch_entered_tx, fetch_entered_rx) = tokio::sync::oneshot::channel::<()>();
        let fetch_entered_tx = Arc::new(Mutex::new(Some(fetch_entered_tx)));
        let fetch_entered_srv = fetch_entered_tx.clone();

        // Mock IMAP server A stalls for 4 seconds on UID FETCH
        let srv_a = tokio::spawn(async move {
            let Ok((socket, _)) = listener_a.accept().await else { return };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Slow Mock A\r\n").await;
            let mut line = String::new();
            loop {
                line.clear();
                let Ok(n) = reader.read_line(&mut line).await else { break };
                if n == 0 { break; }
                let trimmed = line.trim();
                let mut parts = trimmed.splitn(3, ' ');
                let tag = parts.next().unwrap_or("");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                match cmd.as_str() {
                    "LOGIN" => {
                        let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                    }
                    "CAPABILITY" => {
                        let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                    }
                    "LIST" => {
                        let _ = wr.write_all(format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await;
                    }
                    "SELECT" => {
                        let _ = wr.write_all(format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK [READ-WRITE] SELECT\r\n").as_bytes()).await;
                    }
                    "UID" => {
                        if let Some(tx) = fetch_entered_srv.lock().unwrap().take() {
                            let _ = tx.send(());
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                        let _ = wr.write_all(format!("{tag} OK UID FETCH\r\n").as_bytes()).await;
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

        // Mock IMAP server B serves 2 messages with a 150ms delay (must complete untouched)
        let listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_b = listener_b.local_addr().unwrap();
        let srv_b = tokio::spawn(async move {
            let Ok((socket, _)) = listener_b.accept().await else { return };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Mock B\r\n").await;
            let raw_b = b"From: bob@example.com\r\nTo: b@example.com\r\nSubject: Keep B\r\nMessage-ID: <b1@example.com>\r\nDate: Tue, 02 Dec 2026 12:00:00 +0000\r\n\r\nBody B\r\n";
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
                        let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                    }
                    "LIST" => {
                        let _ = wr.write_all(format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await;
                    }
                    "SELECT" => {
                        let _ = wr.write_all(format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 2] ok\r\n{tag} OK [READ-WRITE] SELECT\r\n").as_bytes()).await;
                    }
                    "UID" => {
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        if rest.to_ascii_uppercase().contains("BODY.PEEK[]") {
                            let hdr = format!("* 1 FETCH (UID 10 FLAGS () BODY[] {{{}}}\r\n", raw_b.len());
                            let _ = wr.write_all(hdr.as_bytes()).await;
                            let _ = wr.write_all(raw_b).await;
                            let _ = wr.write_all(b")\r\n").await;
                        } else {
                            let _ = wr.write_all(b"* 1 FETCH (UID 10 FLAGS ())\r\n").await;
                        }
                        let _ = wr.write_all(format!("{tag} OK UID FETCH\r\n").as_bytes()).await;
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

        let dir = std::env::temp_dir().join(format!("rf_cancel_iso_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("rustyfox.db");
        let mk_acct = |id: &str, email: &str, port: u16| Account {
            id: id.into(),
            kind: AccountKind::Imap,
            email: email.into(),
            display_name: id.into(),
            imap_host: "127.0.0.1".into(),
            imap_port: port,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: email.into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        let acct_a = mk_acct("acc_a", "a@example.com", addr_a.port());
        let acct_b = mk_acct("acc_b", "b@example.com", addr_b.port());
        {
            let store = StorageStore::open_file(&store_path).unwrap();
            store.upsert_account(&acct_a).unwrap();
            store.upsert_account(&acct_b).unwrap();
            store.upsert_maintenance_task("rethread_v022", "acc_a", "done", 1, 1).unwrap();
        }

        let registry = SyncCancelRegistry::new();
        let lock_a = Arc::new(tokio::sync::Mutex::new(()));
        let lock_b = Arc::new(tokio::sync::Mutex::new(()));

        // Start sync on A (will stall 4s)
        let lock_a_bg = lock_a.clone();
        let dir_a = dir.clone();
        let store_path_a = store_path.clone();
        let acct_a_bg = acct_a.clone();
        let cancel_a = registry.subscribe(&acct_a.id);
        let sync_a = tokio::spawn(async move {
            let _guard = lock_a_bg.lock_owned().await;
            tokio::task::spawn_blocking(move || {
                let rt = tokio::runtime::Handle::current();
                let store = StorageStore::open_file(&store_path_a).unwrap();
                let eml_store = EmlStore::new(&dir_a).unwrap();
                let policy = AccountSyncPolicy::default_for_account(&acct_a_bg.id);
                rt.block_on(async {
                    let tcp = TcpStream::connect(addr_a).await.unwrap();
                    let mut client = Client::new(tcp);
                    let _ = client.read_response().await.unwrap();
                    let (mut session, caps) =
                        login_and_prepare_session(client, "a@example.com", "pw", false)
                            .await
                            .unwrap();
                    sync_session_imap_with_cancel(
                        &store,
                        &eml_store,
                        &acct_a_bg,
                        &mut session,
                        &caps,
                        200,
                        SyncMode::Full,
                        &policy,
                        cancel_a,
                    )
                    .await
                })
            })
            .await
            .unwrap()
        });

        // Start sync on B concurrently
        let lock_b_bg = lock_b.clone();
        let dir_b = dir.clone();
        let store_path_b = store_path.clone();
        let acct_b_bg = acct_b.clone();
        let cancel_b = registry.subscribe(&acct_b.id);
        let sync_b = tokio::spawn(async move {
            let _guard = lock_b_bg.lock_owned().await;
            tokio::task::spawn_blocking(move || {
                let rt = tokio::runtime::Handle::current();
                let store = StorageStore::open_file(&store_path_b).unwrap();
                let eml_store = EmlStore::new(&dir_b).unwrap();
                let mut policy = AccountSyncPolicy::default_for_account(&acct_b_bg.id);
                policy.max_auto_download_mb = 0;
                rt.block_on(async {
                    let tcp = TcpStream::connect(addr_b).await.unwrap();
                    let mut client = Client::new(tcp);
                    let _ = client.read_response().await.unwrap();
                    let (mut session, caps) =
                        login_and_prepare_session(client, "b@example.com", "pw", false)
                            .await
                            .unwrap();
                    sync_session_imap_with_cancel(
                        &store,
                        &eml_store,
                        &acct_b_bg,
                        &mut session,
                        &caps,
                        200,
                        SyncMode::Full,
                        &policy,
                        cancel_b,
                    )
                    .await
                })
            })
            .await
            .unwrap()
        });

        // Wait until sync A is actively blocked on the slow server while holding lock_a
        fetch_entered_rx.await.unwrap();

        let started = std::time::Instant::now();
        let del_guard = registry.begin_delete(&acct_a.id).unwrap();
        let _lock_guard = lock_a.lock_owned().await;
        let lock_elapsed = started.elapsed();

        let store_del = StorageStore::open_file(&store_path).unwrap();
        assert!(store_del.delete_account(&acct_a.id, true).unwrap());
        del_guard.commit_deleted();
        let total_elapsed = started.elapsed();
        eprintln!(
            "[AFTER FIX] delete acquired lock in {:?}, total delete {:?}",
            lock_elapsed, total_elapsed
        );
        assert!(
            total_elapsed < std::time::Duration::from_secs(1),
            "expected delete with cancel to finish in <1s, took {:?}",
            total_elapsed
        );

        let res_a = sync_a.await.unwrap();
        assert!(
            matches!(res_a, Err(ImapError::Cancelled)),
            "cancelled sync A must return ImapError::Cancelled, got {res_a:?}"
        );

        // Account B must complete completely unaffected
        let sum_b = sync_b.await.unwrap().expect("sync B must succeed");
        assert_eq!(sum_b.messages_fetched, 1);

        // Verify DB consistency: A is completely gone, B has its message intact
        assert!(store_del.is_autocommit());
        assert!(store_del.get_account(&acct_a.id).unwrap().is_none());
        assert!(store_del.list_folders(&acct_a.id).unwrap().is_empty());
        assert!(store_del.get_maintenance_task_status("rethread_v022", &acct_a.id).unwrap().is_none());
        assert!(store_del.get_account(&acct_b.id).unwrap().is_some());
        assert!(!dir.join("Mail").join("acc_a").exists());

        drop(store_del);
        srv_a.abort();
        srv_b.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancel_mid_batch_stream_leaves_atomic_db_and_zero_orphan_tmp_files() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (batch2_tx, batch2_rx) = tokio::sync::oneshot::channel::<()>();
        let batch2_tx = Arc::new(Mutex::new(Some(batch2_tx)));
        let batch2_srv = batch2_tx.clone();

        // Serve 20 messages (SYNC_BATCH_SIZE=16 => batch 1 has 16 msgs, batch 2 stalls forever)
        let srv = tokio::spawn(async move {
            let Ok((socket, _)) = listener.accept().await else { return };
            let (rd, mut wr) = socket.into_split();
            let mut reader = BufReader::new(rd);
            let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] Batch Mock\r\n").await;
            let mut body_fetch_round = 0usize;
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
                        let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK CAPABILITY\r\n").as_bytes()).await;
                    }
                    "LIST" => {
                        let _ = wr.write_all(format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await;
                    }
                    "SELECT" => {
                        let _ = wr.write_all(format!("* 20 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n{tag} OK [READ-WRITE] SELECT\r\n").as_bytes()).await;
                    }
                    "UID" => {
                        if rest.to_ascii_uppercase().contains("BODY.PEEK[]") {
                            body_fetch_round += 1;
                            if body_fetch_round == 1 {
                                for u in (5u32..=20).rev() {
                                    let raw = format!(
                                        "From: s@example.com\r\nSubject: Msg {u}\r\nMessage-ID: <m{u}@ex>\r\nDate: Tue, 02 Dec 2026 12:00:00 +0000\r\n\r\nBody {u}\r\n"
                                    );
                                    let hdr = format!("* {u} FETCH (UID {u} FLAGS () BODY[] {{{}}}\r\n", raw.len());
                                    let _ = wr.write_all(hdr.as_bytes()).await;
                                    let _ = wr.write_all(raw.as_bytes()).await;
                                    let _ = wr.write_all(b")\r\n").await;
                                }
                                let _ = wr.write_all(format!("{tag} OK UID FETCH\r\n").as_bytes()).await;
                            } else {
                                // Emit 1 item then stall mid-stream on batch 2
                                let raw = "From: s@example.com\r\nSubject: Msg 4\r\nMessage-ID: <m4@ex>\r\nDate: Tue, 02 Dec 2026 12:00:00 +0000\r\n\r\nBody 4\r\n";
                                let hdr = format!("* 4 FETCH (UID 4 FLAGS () BODY[] {{{}}}\r\n", raw.len());
                                let _ = wr.write_all(hdr.as_bytes()).await;
                                let _ = wr.write_all(raw.as_bytes()).await;
                                let _ = wr.write_all(b")\r\n").await;
                                if let Some(tx) = batch2_srv.lock().unwrap().take() {
                                    let _ = tx.send(());
                                }
                                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                            }
                        } else {
                            for u in 1u32..=20 {
                                let _ = wr.write_all(format!("* {u} FETCH (UID {u} FLAGS ())\r\n").as_bytes()).await;
                            }
                            let _ = wr.write_all(format!("{tag} OK UID FETCH\r\n").as_bytes()).await;
                        }
                    }
                    _ => {
                        let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                    }
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_cancel_mid_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("rustyfox.db");
        let acct = Account {
            id: "acc_mid".into(),
            kind: AccountKind::Imap,
            email: "mid@example.com".into(),
            display_name: "Mid".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "mid@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        {
            let store = StorageStore::open_file(&store_path).unwrap();
            store.upsert_account(&acct).unwrap();
        }

        let (cancel_handle, cancel_rx) = SyncCancelHandle::new();
        let store_path_bg = store_path.clone();
        let dir_bg = dir.clone();
        let acct_bg = acct.clone();
        let sync_task = tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Handle::current();
            let store = StorageStore::open_file(&store_path_bg).unwrap();
            let eml_store = EmlStore::new(&dir_bg).unwrap();
            let mut policy = AccountSyncPolicy::default_for_account(&acct_bg.id);
            policy.max_auto_download_mb = 0;
            rt.block_on(async {
                let tcp = TcpStream::connect(addr).await.unwrap();
                let mut client = Client::new(tcp);
                let _ = client.read_response().await.unwrap();
                let (mut session, caps) =
                    login_and_prepare_session(client, "mid@example.com", "pw", false)
                        .await
                        .unwrap();
                sync_session_imap_with_cancel(
                    &store,
                    &eml_store,
                    &acct_bg,
                    &mut session,
                    &caps,
                    200,
                    SyncMode::Full,
                    &policy,
                    cancel_rx,
                )
                .await
            })
        });

        batch2_rx.await.unwrap();
        let started = std::time::Instant::now();
        cancel_handle.cancel();
        let res = sync_task.await.unwrap();
        assert!(matches!(res, Err(ImapError::Cancelled)));
        assert!(started.elapsed() < std::time::Duration::from_secs(1));

        // Batch 1 (16 msgs) committed atomically; batch 2 (partial item UID 4) was NOT committed
        let store = StorageStore::open_file(&store_path).unwrap();
        assert!(store.is_autocommit());
        let inbox = store.find_folder_by_role("acc_mid", FolderRole::Inbox).unwrap().unwrap();
        let ids = store.list_folder_message_ids(&inbox.id).unwrap();
        assert_eq!(ids.len(), 16, "exactly batch 1 should be committed cleanly");
        // Verify zero stale `.eml.tmp` files exist
        let eml_store = EmlStore::new(&dir).unwrap();
        assert_eq!(eml_store.cleanup_stale_tmp_files(), 0);
        // Deleting account removes all 16 messages + local dir cleanly
        assert!(store.delete_account("acc_mid", true).unwrap());
        assert!(store.get_account("acc_mid").unwrap().is_none());
        assert!(!dir.join("Mail").join("acc_mid").exists());

        drop(store);
        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Measure realistic large-account purge latency (800 messages across 18 folders, matching
    /// the v0.3.1 user report) when cancelling a stalled sync and deleting the account.
    #[tokio::test]
    async fn delete_800_messages_18_folders_during_stalled_sync_under_3s() {
        let dir = std::env::temp_dir().join(format!("rf_bench_800_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&store_path).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let seed_account = |id: &str, with_emls: bool| {
            let acct = Account::new_local_archive(id, id);
            store.upsert_account(&acct).unwrap();
            store.upsert_maintenance_task("rethread_v022", id, "done", 800, 800).unwrap();
            store.upsert_maintenance_task("sender_auth_v022", id, "done", 800, 800).unwrap();
            let mut folders = Vec::new();
            for f in 0..18 {
                let name = if f == 0 { "INBOX".to_string() } else { format!("Folder_{f:02}") };
                let role = if f == 0 { FolderRole::Inbox } else { FolderRole::Custom };
                folders.push(store.get_or_create_folder(id, &name, role).unwrap());
            }
            store.begin_tx().unwrap();
            for i in 0..800usize {
                let fld = &folders[i % 18];
                let mid = format!("{id}_m_{i:04}");
                let raw = format!(
                    "From: sender{i}@example.com\r\nTo: me@example.com\r\nSubject: Invoice 报销单 #{i}\r\nMessage-ID: <{mid}@ex>\r\nDate: Tue, 02 Dec 2026 12:00:00 +0000\r\n\r\nBody text for message {i} 测试正文\r\n"
                );
                let (rel, sha) = if with_emls {
                    eml_store
                        .write_eml(id, &fld.display_name, 1_796_212_800, &mid, raw.as_bytes())
                        .unwrap()
                } else {
                    (String::new(), String::new())
                };
                let detail = parse_eml_bytes_with_imap_host(
                    raw.as_bytes(),
                    ParseEmlParams {
                        id: mid,
                        account_id: id,
                        folder_id: &fld.id,
                        imap_uid: Some((i + 1) as u32),
                        eml_rel_path: rel,
                        content_sha256: sha,
                        is_read: true,
                        is_starred: false,
                    },
                    None,
                );
                store.insert_message(&detail).unwrap();
            }
            store.commit_tx().unwrap();
        };

        // Case 1: default mode (delete_local_emls = false, DB purge only)
        seed_account("acc_800_keep", false);
        let t1 = std::time::Instant::now();
        assert!(store.delete_account("acc_800_keep", false).unwrap());
        let db_only_elapsed = t1.elapsed();

        // Case 2: delete_local_emls = true (DB purge + 800 .eml files across 18 folders)
        seed_account("acc_800_wipe", true);
        let t2 = std::time::Instant::now();
        assert!(store.delete_account("acc_800_wipe", true).unwrap());
        let db_and_disk_elapsed = t2.elapsed();

        eprintln!(
            "[BENCH 800 msgs / 18 folders] db_only={:?}, db_plus_800_emls={:?}",
            db_only_elapsed, db_and_disk_elapsed
        );
        assert!(db_only_elapsed < std::time::Duration::from_secs(3));
        assert!(db_and_disk_elapsed < std::time::Duration::from_secs(3));
        assert!(store.get_maintenance_task_status("rethread_v022", "acc_800_keep").unwrap().is_none());
        assert!(store.get_maintenance_task_status("rethread_v022", "acc_800_wipe").unwrap().is_none());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a1_offline_163_add_then_full_sync_aligns_single_folder_set() {
        let now_rfc = Utc::now().to_rfc2822();
        let inbox_raw = format!(
            "From: peer@163.com\r\nTo: me@163.com\r\nMessage-ID: <a1-1@163.com>\r\nSubject: Hello 163\r\nDate: {now_rfc}\r\n\r\nBody\r\n"
        );
        let sent_raw = format!(
            "From: me@163.com\r\nTo: peer@163.com\r\nMessage-ID: <a1-2@163.com>\r\nSubject: Sent 163\r\nDate: {now_rfc}\r\n\r\nSent\r\n"
        );
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), 101, vec![MockMsg { uid: 1, seen: false, flagged: false, raw: inbox_raw.into_bytes() }]),
                ("&XfJT0ZAB-".into(), "\\HasNoChildren \\Sent".into(), 102, vec![MockMsg { uid: 1, seen: true, flagged: false, raw: sent_raw.into_bytes() }]),
                ("&g0l6P3ux-".into(), "\\HasNoChildren \\Drafts".into(), 103, vec![]),
                ("&XfJSIJZk-".into(), "\\HasNoChildren \\Trash".into(), 104, vec![]),
                ("VirtualContainer".into(), "\\Noselect".into(), 105, vec![]),
                ("VanishedGhost".into(), "\\NonExistent".into(), 106, vec![]),
            ],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rf_a1_offline_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_163_off".into(),
            kind: AccountKind::Imap,
            email: "me@163.com".into(),
            display_name: "163".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@163.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Simulate offline account add -> ONLY INBOX created.
        store.populate_initial_imap_folders(&acct.id, None, None, None).unwrap();
        let before = store.list_folders(&acct.id).unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].imap_name, "INBOX");

        // Next full sync aligns with server LIST: strictly 1 set of 163 folders, filtering \Noselect & \NonExistent.
        let mut client = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = client.read_response().await.unwrap();
        let (mut session, mut caps) = login_and_prepare_session(client, "me@163.com", "pw", false).await.unwrap();
        let policy = AccountSyncPolicy::default_for_account(&acct.id);
        let mut never = SyncCancelReceiver::never();
        let summary = sync_session_imap_with_target(
            &store,
            &eml_store,
            &acct,
            &mut session,
            &mut caps,
            200,
            SyncMode::ManualFull,
            &policy,
            None,
            None::<&mut NoReconnect>,
            None,
            &mut never,
        )
        .await
        .unwrap();
        let _ = session.logout().await;
        assert_eq!(summary.messages_fetched, 2);

        let after = store.list_folders(&acct.id).unwrap();
        assert_eq!(after.len(), 4, "expected strictly 4 selectable folders, got {after:?}");
        assert_eq!(after.iter().filter(|f| f.role == FolderRole::Sent).count(), 1);
        assert_eq!(after.iter().filter(|f| f.role == FolderRole::Drafts).count(), 1);
        assert_eq!(after.iter().filter(|f| f.role == FolderRole::Trash).count(), 1);
        assert!(after.iter().any(|f| f.imap_name == "&XfJT0ZAB-" && f.display_name == "已发送"));
        assert!(!after.iter().any(|f| f.imap_name == "VirtualContainer" || f.imap_name == "VanishedGhost"));

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a2_offline_queue_creates_inbox_prefixed_archive_before_move_and_handles_alreadyexists() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::TcpListener;

        let cmds = Arc::new(Mutex::new(Vec::<String>::new()));
        let cmds_srv = cmds.clone();
        let create_calls = Arc::new(Mutex::new(0usize));
        let create_calls_srv = create_calls.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let (rd, mut wr) = socket.into_split();
                let mut reader = BufReader::new(rd);
                let _ = wr
                    .write_all(b"* OK [CAPABILITY IMAP4rev1 MOVE UIDPLUS] Mock Ready\r\n")
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    let trimmed = line.trim().to_string();
                    cmds_srv.lock().unwrap().push(trimmed.clone());
                    let mut parts = trimmed.splitn(3, ' ');
                    let tag = parts.next().unwrap_or("");
                    let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                    match cmd.as_str() {
                        "LOGIN" => {
                            let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await;
                        }
                        "CAPABILITY" => {
                            let _ = wr
                                .write_all(format!("* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n{tag} OK\r\n").as_bytes())
                                .await;
                        }
                        "SELECT" => {
                            let _ = wr
                                .write_all(format!("* 2 EXISTS\r\n* OK [UIDVALIDITY 77] ok\r\n{tag} OK SELECT\r\n").as_bytes())
                                .await;
                        }
                        "CREATE" => {
                            let call_num = {
                                let mut c = create_calls_srv.lock().unwrap();
                                *c += 1;
                                *c
                            };
                            if call_num == 1 {
                                let _ = wr.write_all(format!("{tag} OK CREATE completed\r\n").as_bytes()).await;
                            } else {
                                let _ = wr
                                    .write_all(format!("{tag} NO [ALREADYEXISTS] Mailbox already exists\r\n").as_bytes())
                                    .await;
                            }
                        }
                        "UID" => {
                            let _ = wr.write_all(format!("{tag} OK UID MOVE completed\r\n").as_bytes()).await;
                        }
                        "LOGOUT" => {
                            let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await;
                            break;
                        }
                        _ => {
                            let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                        }
                    }
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_a2_create_move_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let acct = Account {
            id: "acc_a2".into(),
            kind: AccountKind::Imap,
            email: "u@cyrus.test".into(),
            display_name: "Cyrus".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "u@cyrus.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        store.set_account_imap_delimiter(&acct.id, ".").unwrap();
        store.set_account_imap_namespace_prefix(&acct.id, "INBOX.").unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_a2_inbox".into(),
                account_id: acct.id.clone(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(77),
                last_uid: 10,
                unread_count: 0,
            })
            .unwrap();

        // Offline archive resolves to INBOX.Archive and queues create-then-move.
        let resolved = store
            .resolve_or_create_role_folder(&acct.id, FolderRole::Archive)
            .unwrap();
        assert_eq!(resolved.folder.imap_name, "INBOX.Archive");
        assert!(resolved.needs_remote_create);

        store
            .enqueue_imap_op_for_message(
                &acct.id,
                "move",
                "INBOX",
                Some(&resolved.folder.imap_name),
                10,
                r#"{"ensure_target_folder":true}"#,
                "",
                Some("m_10"),
            )
            .unwrap();

        // Session 1: CREATE succeeds BEFORE UID MOVE, reporting created_folders=["INBOX.Archive"].
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, caps1) = login_and_prepare_session(c1, "u@cyrus.test", "pw", false).await.unwrap();
        let mut never = SyncCancelReceiver::never();
        let rep1 = crate::imap::flush_pending_imap_ops_on_session_cancellable(
            &store,
            &mut s1,
            &caps1,
            &acct.id,
            &mut never,
        )
        .await
        .unwrap();
        let _ = s1.logout().await;
        assert_eq!(rep1.flushed, 1);
        assert_eq!(rep1.created_folders, vec!["INBOX.Archive".to_string()]);
        assert!(rep1.rolled_back_moves.is_empty());

        let log = cmds.lock().unwrap().clone();
        let create_pos = log
            .iter()
            .position(|l| l.contains("CREATE") && l.contains("INBOX.Archive"))
            .expect("CREATE INBOX.Archive must be sent");
        let move_pos = log
            .iter()
            .position(|l| l.contains("UID MOVE") && l.contains("INBOX.Archive"))
            .expect("UID MOVE INBOX.Archive must be sent");
        assert!(create_pos < move_pos, "CREATE must precede UID MOVE: {log:?}");

        // Session 2: second op when CREATE returns ALREADYEXISTS must still succeed and NOT report newly created.
        store
            .enqueue_imap_op_for_message(
                &acct.id,
                "move",
                "INBOX",
                Some(&resolved.folder.imap_name),
                11,
                r#"{"ensure_target_folder":true}"#,
                "",
                Some("m_11"),
            )
            .unwrap();
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, caps2) = login_and_prepare_session(c2, "u@cyrus.test", "pw", false).await.unwrap();
        let rep2 = crate::imap::flush_pending_imap_ops_on_session_cancellable(
            &store,
            &mut s2,
            &caps2,
            &acct.id,
            &mut never,
        )
        .await
        .unwrap();
        let _ = s2.logout().await;
        assert_eq!(rep2.flushed, 1);
        assert!(rep2.created_folders.is_empty(), "ALREADYEXISTS should not report newly created");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a2_rejected_move_rolls_back_after_max_attempts_and_next_sync_creates_no_duplicate() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        use tokio::net::TcpListener;

        let now_rfc = Utc::now().to_rfc2822();
        let raw_eml = format!(
            "From: peer@test\r\nTo: me@test\r\nMessage-ID: <rej-1@test>\r\nSubject: Reject Move\r\nDate: {now_rfc}\r\n\r\nBody\r\n"
        );
        let raw_bytes = raw_eml.into_bytes();
        let raw_srv = raw_bytes.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..8 {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let (rd, mut wr) = socket.into_split();
                let mut reader = BufReader::new(rd);
                let _ = wr
                    .write_all(b"* OK [CAPABILITY IMAP4rev1 MOVE UIDPLUS] Mock Ready\r\n")
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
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
                            let _ = wr
                                .write_all(format!("* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n{tag} OK\r\n").as_bytes())
                                .await;
                        }
                        "LIST" => {
                            let _ = wr
                                .write_all(format!("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes())
                                .await;
                        }
                        "SELECT" => {
                            let _ = wr
                                .write_all(format!("* 1 EXISTS\r\n* OK [UIDVALIDITY 55] ok\r\n* OK [UIDNEXT 2] ok\r\n{tag} OK SELECT\r\n").as_bytes())
                                .await;
                        }
                        "CREATE" => {
                            let _ = wr
                                .write_all(format!("{tag} NO Server forbids creating Archive\r\n").as_bytes())
                                .await;
                        }
                        "UID" => {
                            let upper = rest.to_ascii_uppercase();
                            if upper.starts_with("FETCH") && upper.contains("FLAGS") {
                                let _ = wr
                                    .write_all(format!("* 1 FETCH (UID 1 FLAGS ())\r\n{tag} OK FETCH\r\n").as_bytes())
                                    .await;
                            } else if upper.starts_with("FETCH") {
                                let hdr = format!("* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n", raw_srv.len());
                                let _ = wr.write_all(hdr.as_bytes()).await;
                                let _ = wr.write_all(&raw_srv).await;
                                let _ = wr.write_all(format!(")\r\n{tag} OK FETCH\r\n").as_bytes()).await;
                            } else {
                                let _ = wr.write_all(format!("{tag} NO Rejected\r\n").as_bytes()).await;
                            }
                        }
                        "LOGOUT" => {
                            let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await;
                            break;
                        }
                        _ => {
                            let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                        }
                    }
                }
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_a2_reject_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_rej".into(),
            kind: AccountKind::Imap,
            email: "me@test".into(),
            display_name: "Me".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_rej_inbox".into(),
                account_id: acct.id.clone(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(55),
                last_uid: 1,
                unread_count: 1,
            })
            .unwrap();
        let (rel, sha) = eml_store.write_eml(&acct.id, "INBOX", Utc::now().timestamp(), "msg_rej1", &raw_bytes).unwrap();
        let detail = rustyfox_core::eml::parse_eml_bytes(
            &raw_bytes,
            rustyfox_core::eml::ParseEmlParams {
                id: "msg_rej1".into(),
                account_id: &acct.id,
                folder_id: "fld_rej_inbox",
                imap_uid: Some(1),
                eml_rel_path: rel,
                content_sha256: sha,
                is_read: false,
                is_starred: false,
            },
        );
        store.insert_message(&detail).unwrap();

        // Locally archive the message and enqueue move op targeting non-existent Archive.
        let arch = store.resolve_or_create_role_folder(&acct.id, FolderRole::Archive).unwrap();
        let (moved, mv_plan) = store.move_message_db_only("msg_rej1", &arch.folder.id, true).unwrap();
        assert!(moved);
        if let Some(mv) = mv_plan {
            store.apply_pending_eml_moves(&[mv]);
        }
        let op_id = store
            .enqueue_imap_op_for_message(
                &acct.id,
                "move",
                "INBOX",
                Some(&arch.folder.imap_name),
                1,
                r#"{"ensure_target_folder":true}"#,
                "",
                Some("msg_rej1"),
            )
            .unwrap();

        // Simulate transient network error first: must NOT increment attempts or roll back.
        store.record_pending_imap_op_transient_error(op_id, "connection reset").unwrap();
        assert_eq!(store.get_pending_imap_op(op_id).unwrap().unwrap().attempts, 0);
        assert_eq!(store.get_message_detail("msg_rej1").unwrap().unwrap().header.folder_id, arch.folder.id);

        // Run 5 server rejections -> 1..4 stay pending; 5th rolls back to INBOX + restores UID 1!
        let mut never = SyncCancelReceiver::never();
        for attempt in 1..=5 {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, caps) = login_and_prepare_session(c, "me@test", "pw", false).await.unwrap();
            let rep = crate::imap::flush_pending_imap_ops_on_session_cancellable(
                &store,
                &mut s,
                &caps,
                &acct.id,
                &mut never,
            )
            .await
            .unwrap();
            let _ = s.logout().await;
            if attempt < 5 {
                assert!(rep.rolled_back_moves.is_empty());
                assert_eq!(store.get_pending_imap_op(op_id).unwrap().unwrap().attempts, attempt);
            } else {
                assert_eq!(rep.rolled_back_moves.len(), 1);
                assert_eq!(rep.rolled_back_moves[0].message_id, "msg_rej1");
                assert!(store.get_pending_imap_op(op_id).unwrap().is_none());
            }
        }

        let restored = store.get_message_detail("msg_rej1").unwrap().unwrap();
        assert_eq!(restored.header.folder_id, "fld_rej_inbox");
        assert_eq!(restored.header.imap_uid, Some(1));
        assert!(eml_store.resolve_mail_path(&restored.header.eml_rel_path).unwrap().is_file());

        // Next full sync must NOT create a duplicate message in INBOX.
        let mut c_sync = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c_sync.read_response().await.unwrap();
        let (mut s_sync, mut caps_sync) = login_and_prepare_session(c_sync, "me@test", "pw", false).await.unwrap();
        let pol = AccountSyncPolicy::default_for_account(&acct.id);
        let sum = sync_session_imap_with_target(
            &store,
            &eml_store,
            &acct,
            &mut s_sync,
            &mut caps_sync,
            200,
            SyncMode::ManualFull,
            &pol,
            None,
            None::<&mut NoReconnect>,
            None,
            &mut never,
        )
        .await
        .unwrap();
        let _ = s_sync.logout().await;
        assert_eq!(sum.messages_fetched, 0, "UID 1 was restored so sync must not duplicate it");
        assert_eq!(store.list_folder_message_ids("fld_rej_inbox").unwrap().len(), 1);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a3_gmail_full_sync_merges_sent_skips_all_mail_merge_and_partial_sync_does_not_trigger() {
        let now_rfc = Utc::now().to_rfc2822();
        let inbox_raw = format!(
            "From: peer@gmail.com\r\nTo: me@gmail.com\r\nMessage-ID: <gm-1@gmail.com>\r\nSubject: Gmail Inbox\r\nDate: {now_rfc}\r\n\r\nHello\r\n"
        );
        let state = Arc::new(Mutex::new(MultiFolderMockState {
            folders: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), 201, vec![MockMsg { uid: 1, seen: false, flagged: false, raw: inbox_raw.into_bytes() }]),
                ("[Gmail]".into(), "\\HasChildren \\Noselect".into(), 202, vec![]),
                ("[Gmail]/All Mail".into(), "\\HasNoChildren \\All".into(), 203, vec![]),
                ("[Gmail]/Sent Mail".into(), "\\HasNoChildren \\Sent".into(), 204, vec![]),
                ("[Gmail]/Drafts".into(), "\\HasNoChildren \\Drafts".into(), 205, vec![]),
                ("[Gmail]/Trash".into(), "\\HasNoChildren \\Trash".into(), 206, vec![]),
                ("[Gmail]/Spam".into(), "\\HasNoChildren \\Junk".into(), 207, vec![]),
            ],
            ..Default::default()
        }));
        let addr = spawn_multi_folder_server(state.clone()).await;

        let dir = std::env::temp_dir().join(format!("rf_a3_gmail_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_gm".into(),
            kind: AccountKind::Imap,
            email: "me@gmail.com".into(),
            display_name: "Gmail".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@gmail.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();

        // Pre-populate legacy pre-A1 shells (INBOX, Sent, Drafts, Archive, Trash)
        let inbox = store.get_or_create_folder(&acct.id, "INBOX", FolderRole::Inbox).unwrap();
        let ghost_sent = store.get_or_create_folder(&acct.id, "Sent", FolderRole::Sent).unwrap();
        let ghost_drafts = store.get_or_create_folder(&acct.id, "Drafts", FolderRole::Drafts).unwrap();
        let ghost_archive = store.get_or_create_folder(&acct.id, "Archive", FolderRole::Archive).unwrap();
        let ghost_trash = store.get_or_create_folder(&acct.id, "Trash", FolderRole::Trash).unwrap();

        // Put 1 local message in ghost Archive to confirm Gmail's [Gmail]/All Mail is NOT used as merge target!
        let local_arch_raw = b"From: me@gmail.com\r\nTo: peer@gmail.com\r\nSubject: Local Archived\r\nMessage-ID: <local-arch@gm>\r\n\r\nKeep separate\r\n";
        let (rel, sha) = eml_store.write_eml(&acct.id, "Archive", Utc::now().timestamp(), "msg_local_arch", local_arch_raw).unwrap();
        let det = rustyfox_core::eml::parse_eml_bytes(
            local_arch_raw,
            rustyfox_core::eml::ParseEmlParams {
                id: "msg_local_arch".into(),
                account_id: &acct.id,
                folder_id: &ghost_archive.id,
                imap_uid: None,
                eml_rel_path: rel,
                content_sha256: sha,
                is_read: true,
                is_starred: false,
            },
        );
        store.insert_message(&det).unwrap();

        let pol = AccountSyncPolicy::default_for_account(&acct.id);
        let mut never = SyncCancelReceiver::never();

        // 1. Specified-folder partial sync MUST NOT trigger A3 ghost merge.
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, mut caps1) = login_and_prepare_session(c1, "me@gmail.com", "pw", false).await.unwrap();
        let partial_sum = sync_session_imap_with_target(
            &store,
            &eml_store,
            &acct,
            &mut s1,
            &mut caps1,
            200,
            SyncMode::ManualFull,
            &pol,
            Some(std::slice::from_ref(&inbox.id)),
            None::<&mut NoReconnect>,
            None,
            &mut never,
        )
        .await
        .unwrap();
        let _ = s1.logout().await;
        assert_eq!(partial_sum.merged_ghost_folders, 0);
        assert!(store.get_folder(&ghost_sent.id).unwrap().is_some(), "partial sync must not touch ghosts");

        // 2. Full sync triggers A3: Sent/Drafts/Trash merge into [Gmail]/*, while non-empty Archive shell
        // is NOT merged into [Gmail]/All Mail!
        let mut c2 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c2.read_response().await.unwrap();
        let (mut s2, mut caps2) = login_and_prepare_session(c2, "me@gmail.com", "pw", false).await.unwrap();
        let full_sum = sync_session_imap_with_target(
            &store,
            &eml_store,
            &acct,
            &mut s2,
            &mut caps2,
            200,
            SyncMode::ManualFull,
            &pol,
            None,
            None::<&mut NoReconnect>,
            None,
            &mut never,
        )
        .await
        .unwrap();
        let _ = s2.logout().await;
        assert_eq!(full_sum.merged_ghost_folders, 3); // Sent, Drafts, Trash merged
        assert!(store.get_folder(&ghost_sent.id).unwrap().is_none());
        assert!(store.get_folder(&ghost_drafts.id).unwrap().is_none());
        assert!(store.get_folder(&ghost_trash.id).unwrap().is_none());
        // Non-empty Archive shell kept (NOT merged into [Gmail]/All Mail)!
        assert!(store.get_folder(&ghost_archive.id).unwrap().is_some());
        assert_eq!(
            store.get_message_detail("msg_local_arch").unwrap().unwrap().header.folder_id,
            ghost_archive.id
        );
        let all_mail = store
            .list_folders(&acct.id)
            .unwrap()
            .into_iter()
            .find(|f| f.imap_name == "[Gmail]/All Mail")
            .unwrap();
        assert_eq!(all_mail.role, FolderRole::Archive);
        assert!(store.list_folder_message_ids(&all_mail.id).unwrap().is_empty());

        // 3. Repeat full sync is a complete no-op (0 merges).
        let mut c3 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c3.read_response().await.unwrap();
        let (mut s3, mut caps3) = login_and_prepare_session(c3, "me@gmail.com", "pw", false).await.unwrap();
        let repeat_sum = sync_session_imap_with_target(
            &store,
            &eml_store,
            &acct,
            &mut s3,
            &mut caps3,
            200,
            SyncMode::ManualFull,
            &pol,
            None,
            None::<&mut NoReconnect>,
            None,
            &mut never,
        )
        .await
        .unwrap();
        let _ = s3.logout().await;
        assert_eq!(repeat_sum.merged_ghost_folders, 0);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a4_manual_role_override_survives_full_sync_and_resets_when_folder_vanishes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let include_custom_sent = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flag_srv = include_custom_sent.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                let flag = flag_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = sock.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 SPECIAL-USE] ready\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                        let mut parts = line.trim().splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        match cmd.as_str() {
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 SPECIAL-USE\r\n{tag} OK\r\n").as_bytes()).await;
                            }
                            "LIST" => {
                                let mut resp = String::from(
                                    "* LIST () \"/\" \"INBOX\"\r\n* LIST (\\Sent) \"/\" \"Sent\"\r\n",
                                );
                                if flag.load(std::sync::atomic::Ordering::SeqCst) {
                                    resp.push_str("* LIST () \"/\" \"Work/MySent\"\r\n");
                                }
                                resp.push_str(&format!("{tag} OK LIST\r\n"));
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "SELECT" | "EXAMINE" => {
                                let _ = wr.write_all(format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n* OK [UIDNEXT 1] ok\r\n{tag} OK SELECT\r\n").as_bytes()).await;
                            }
                            "STATUS" => {
                                let _ = wr.write_all(format!("* STATUS \"Sent\" (MESSAGES 0 UIDNEXT 1 UIDVALIDITY 1 UNSEEN 0)\r\n{tag} OK STATUS\r\n").as_bytes()).await;
                            }
                            "UID" => {
                                let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_a4_ov_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_a4_ov".into(),
            kind: AccountKind::Imap,
            email: "ov@example.com".into(),
            display_name: "OV".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "ov@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let pol = AccountSyncPolicy::default_for_account(&acct.id);
        let mut never = SyncCancelReceiver::never();

        // Sync 1: discover INBOX, Sent (\Sent), Work/MySent.
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "ov@example.com", "pw", false).await.unwrap();
            sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 50, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
        }
        let folders = store.list_folders(&acct.id).unwrap();
        let auto_sent = folders.iter().find(|f| f.imap_name == "Sent").unwrap().clone();
        let custom_sent = folders.iter().find(|f| f.imap_name == "Work/MySent").unwrap().clone();

        // User manually assigns Work/MySent as Sent.
        store
            .set_folder_role_overrides(
                &acct.id,
                &[rustyfox_core::model::FolderRoleOverride {
                    role: FolderRole::Sent,
                    folder_id: custom_sent.id.clone(),
                }],
            )
            .unwrap();

        // Sync 2: full sync while Work/MySent still exists -> override MUST survive!
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "ov@example.com", "pw", false).await.unwrap();
            let sum = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 50, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert!(sum.reset_role_overrides.is_empty());
        }
        assert_eq!(store.find_folder_by_role(&acct.id, FolderRole::Sent).unwrap().unwrap().id, custom_sent.id);

        // Sync 3: Work/MySent vanishes on server -> override resets to auto-detect and reports reset!
        include_custom_sent.store(false, std::sync::atomic::Ordering::SeqCst);
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "ov@example.com", "pw", false).await.unwrap();
            let sum = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 50, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert_eq!(sum.reset_role_overrides.len(), 1);
            assert_eq!(sum.reset_role_overrides[0].role, FolderRole::Sent);
            assert_eq!(sum.reset_role_overrides[0].old_folder_id, custom_sent.id);
        }
        assert_eq!(store.find_folder_by_role(&acct.id, FolderRole::Sent).unwrap().unwrap().id, auto_sent.id);

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b0_sync_junk_and_trash_exclusion_follows_effective_role() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let selected_folders = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sel_srv = selected_folders.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                let sel = sel_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = sock.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 SPECIAL-USE] ready\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                        let mut parts = line.trim().splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 SPECIAL-USE\r\n{tag} OK\r\n").as_bytes()).await;
                            }
                            "LIST" => {
                                let resp = format!(
                                    "* LIST () \"/\" \"INBOX\"\r\n\
                                     * LIST (\\Junk) \"/\" \"Junk\"\r\n\
                                     * LIST () \"/\" \"Work/MySpam\"\r\n\
                                     {tag} OK LIST\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "SELECT" | "EXAMINE" => {
                                let fname = rest.trim().trim_matches('"').to_string();
                                sel.lock().unwrap().push(fname);
                                let _ = wr.write_all(format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n* OK [UIDNEXT 1] ok\r\n{tag} OK SELECT\r\n").as_bytes()).await;
                            }
                            "STATUS" => {
                                let _ = wr.write_all(format!("{tag} NO STATUS unsupported\r\n").as_bytes()).await;
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_b0_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_b0_sync".into(),
            kind: AccountKind::Imap,
            email: "b0s@example.com".into(),
            display_name: "B0S".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "b0s@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let _in = store.get_or_create_folder_with_display(&acct.id, "INBOX", "INBOX", FolderRole::Inbox).unwrap();
        let _auto_junk = store.get_or_create_folder_with_display(&acct.id, "Junk", "Junk", FolderRole::Junk).unwrap();
        let custom_junk = store.get_or_create_folder_with_display(&acct.id, "Work/MySpam", "Work/MySpam", FolderRole::Custom).unwrap();
        store
            .set_folder_role_overrides(
                &acct.id,
                &[rustyfox_core::model::FolderRoleOverride {
                    role: FolderRole::Junk,
                    folder_id: custom_junk.id.clone(),
                }],
            )
            .unwrap();

        let mut pol = AccountSyncPolicy::default_for_account(&acct.id);
        pol.sync_junk_and_trash = false;
        let mut never = SyncCancelReceiver::never();
        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, mut caps) = login_and_prepare_session(c, "b0s@example.com", "pw", false).await.unwrap();
        sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 50, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
            .await
            .unwrap();
        let _ = s.logout().await;

        let synced = selected_folders.lock().unwrap().clone();
        assert!(synced.iter().any(|f| f == "INBOX"), "INBOX must sync: {synced:?}");
        assert!(synced.iter().any(|f| f == "Junk"), "displaced Junk must sync as normal folder: {synced:?}");
        assert!(!synced.iter().any(|f| f == "Work/MySpam"), "effective Junk override must be excluded when sync_junk_and_trash=false: {synced:?}");

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_b1_local_messages(
        store: &StorageStore,
        eml_store: &EmlStore,
        acct_id: &str,
        folder_id: &str,
        folder_seg: &str,
        prefix: &str,
        count: u32,
        base_ts: i64,
    ) {
        for uid in 1..=count {
            let mid = format!("{prefix}_{uid}");
            let rfc_id = format!("<{mid}@b1.test>");
            let raw = format!(
                "From: sender@b1.test\r\nTo: me@b1.test\r\nSubject: {mid}\r\nMessage-ID: {rfc_id}\r\nDate: Wed, 15 Nov 2023 12:00:00 +0000\r\n\r\nBody for {mid}\r\n"
            );
            let ts = base_ts + i64::from(uid);
            let (rel, sha) = eml_store
                .write_eml(acct_id, folder_seg, ts, &mid, raw.as_bytes())
                .unwrap();
            store
                .insert_message(&rustyfox_core::model::MessageDetail {
                    header: rustyfox_core::model::MessageHeader {
                        id: mid.clone(),
                        account_id: acct_id.into(),
                        folder_id: folder_id.into(),
                        imap_uid: Some(uid),
                        rfc_message_id: Some(rfc_id),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("thr_{mid}"),
                        subject: mid.clone(),
                        from_name: Some("Sender".into()),
                        from_addr: "sender@b1.test".into(),
                        to_addrs: "me@b1.test".into(),
                        cc_addrs: String::new(),
                        date_ts: ts,
                        snippet: format!("Body for {mid}"),
                        is_read: uid % 2 == 0,
                        is_starred: uid % 5 == 0,
                        has_attachment: false,
                        size_bytes: raw.len() as u64,
                        eml_rel_path: rel,
                        content_sha256: sha,
                        sync_state: MessageSyncState::Full,
                        sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                    },
                    text_body: format!("Body for {mid}"),
                    html_body: None,
                    attachments: vec![],
                })
                .unwrap();
        }
    }

    #[tokio::test]
    async fn b1_triggers_server_empty_mass_disappear_folder_vanished_new_mail_and_auto_recovery() {
        use std::sync::Mutex;
        #[derive(Clone)]
        struct ServerState {
            inbox_uids: Vec<u32>,
            work_uids: Vec<u32>,
            include_vanished: bool,
            other_uids: Vec<u32>,
            new_inbox_uid: Option<u32>,
        }
        let srv_state = Arc::new(Mutex::new(ServerState {
            inbox_uids: vec![],
            work_uids: (51..=60).collect(),
            include_vanished: false,
            other_uids: vec![1, 2],
            new_inbox_uid: None,
        }));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let st_srv = srv_state.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                let st_conn = st_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = sock.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] ready\r\n").await;
                    let mut cur_folder = String::new();
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                        let mut parts = line.trim().splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await;
                            }
                            "LIST" => {
                                let inc = st_conn.lock().unwrap().include_vanished;
                                let mut resp = String::from(
                                    "* LIST () \"/\" \"INBOX\"\r\n\
                                     * LIST () \"/\" \"Work\"\r\n\
                                     * LIST () \"/\" \"Other\"\r\n",
                                );
                                if inc {
                                    resp.push_str("* LIST () \"/\" \"Projects\"\r\n");
                                }
                                resp.push_str(&format!("{tag} OK LIST\r\n"));
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "SELECT" | "EXAMINE" => {
                                cur_folder = rest.trim().trim_matches('"').to_string();
                                let st = st_conn.lock().unwrap().clone();
                                let uids: Vec<u32> = match cur_folder.as_str() {
                                    "INBOX" => {
                                        let mut u = st.inbox_uids.clone();
                                        if let Some(nu) = st.new_inbox_uid { u.push(nu); }
                                        u
                                    }
                                    "Work" => st.work_uids.clone(),
                                    "Other" => st.other_uids.clone(),
                                    "Projects" => vec![1, 2, 3],
                                    _ => vec![],
                                };
                                let next = uids.iter().copied().max().unwrap_or(0) + 1;
                                let resp = format!(
                                    "* {} EXISTS\r\n* OK [UIDVALIDITY 100] ok\r\n* OK [UIDNEXT {next}] ok\r\n{tag} OK SELECT\r\n",
                                    uids.len()
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "STATUS" => {
                                let _ = wr.write_all(format!("{tag} NO STATUS\r\n").as_bytes()).await;
                            }
                            "UID" => {
                                let upper = rest.to_ascii_uppercase();
                                let st = st_conn.lock().unwrap().clone();
                                let uids: Vec<u32> = match cur_folder.as_str() {
                                    "INBOX" => {
                                        let mut u = st.inbox_uids.clone();
                                        if let Some(nu) = st.new_inbox_uid { u.push(nu); }
                                        u
                                    }
                                    "Work" => st.work_uids.clone(),
                                    "Other" => st.other_uids.clone(),
                                    "Projects" => vec![1, 2, 3],
                                    _ => vec![],
                                };
                                if upper.starts_with("FETCH") && upper.contains("FLAGS") && !upper.contains("BODY") {
                                    let mut resp = String::new();
                                    for (idx, u) in uids.iter().enumerate() {
                                        resp.push_str(&format!("* {} FETCH (UID {u} FLAGS (\\Seen))\r\n", idx + 1));
                                    }
                                    resp.push_str(&format!("{tag} OK FETCH\r\n"));
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else if upper.starts_with("FETCH") {
                                    let raw = b"From: fresh@b1.test\r\nTo: me@b1.test\r\nSubject: Brand New Mail\r\nMessage-ID: <new999@b1.test>\r\n\r\nFresh arrival!\r\n";
                                    let hdr = format!("* 1 FETCH (UID 999 FLAGS () BODY[] {{{}}}\r\n", raw.len());
                                    let _ = wr.write_all(hdr.as_bytes()).await;
                                    let _ = wr.write_all(raw).await;
                                    let _ = wr.write_all(format!(")\r\n{tag} OK FETCH\r\n").as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_b1_trig_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_b1".into(),
            kind: AccountKind::Imap,
            email: "me@b1.test".into(),
            display_name: "B1".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@b1.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        let (f_inbox, f_work, f_proj, f_other) = {
            let store = StorageStore::open_file(&db_path).unwrap();
            store.upsert_account(&acct).unwrap();
            let mk = |id: &str, name: &str, role: FolderRole, last_uid: u32| {
                let f = Folder {
                    id: id.into(),
                    account_id: acct.id.clone(),
                    imap_name: name.into(),
                    display_name: name.into(),
                    role,
                    uid_validity: Some(100),
                    last_uid,
                    unread_count: 0,
                };
                store.upsert_folder(&f).unwrap();
                store.mark_folder_sync_initialized(&f.id).unwrap();
                f
            };
            let fi = mk("f_in", "INBOX", FolderRole::Inbox, 30);
            let fw = mk("f_work", "Work", FolderRole::Custom, 60);
            let fp = mk("f_proj", "Projects", FolderRole::Custom, 3);
            let fo = mk("f_other", "Other", FolderRole::Custom, 3);
            seed_b1_local_messages(&store, &eml_store, &acct.id, &fi.id, "INBOX", "in", 30, 1_700_000_000);
            seed_b1_local_messages(&store, &eml_store, &acct.id, &fw.id, "Work", "wk", 60, 1_700_001_000);
            seed_b1_local_messages(&store, &eml_store, &acct.id, &fp.id, "Projects", "pj", 3, 1_700_002_000);
            seed_b1_local_messages(&store, &eml_store, &acct.id, &fo.id, "Other", "ot", 3, 1_700_003_000);
            (fi, fw, fp, fo)
        };

        let pol = AccountSyncPolicy::default_for_account(&acct.id);
        let mut never = SyncCancelReceiver::never();

        {
            let store = StorageStore::open_file(&db_path).unwrap();
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@b1.test", "pw", false).await.unwrap();
            let sum = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert_eq!(sum.diverged_folder_ids.len(), 3);
        }

        {
            let store = StorageStore::open_file(&db_path).unwrap();
            assert_eq!(store.list_folder_message_ids(&f_inbox.id).unwrap().len(), 30);
            assert_eq!(store.list_folder_message_ids(&f_work.id).unwrap().len(), 60);
            assert_eq!(store.list_folder_message_ids(&f_proj.id).unwrap().len(), 3);
            assert_eq!(store.list_folder_message_ids(&f_other.id).unwrap().len(), 2, "normal 1-msg deletion must reconcile");

            let d_in = store.get_folder_sync_divergence(&f_inbox.id).unwrap().unwrap();
            assert_eq!(d_in.kind, rustyfox_core::model::DivergenceKind::ServerEmpty);
            assert_eq!(d_in.missing_count, 30);
            let d_wk = store.get_folder_sync_divergence(&f_work.id).unwrap().unwrap();
            assert_eq!(d_wk.kind, rustyfox_core::model::DivergenceKind::MassDisappeared);
            assert_eq!(d_wk.missing_count, 50);
            let d_pj = store.get_folder_sync_divergence(&f_proj.id).unwrap().unwrap();
            assert_eq!(d_pj.kind, rustyfox_core::model::DivergenceKind::FolderVanished);
            assert_eq!(d_pj.missing_count, 3);
        }

        srv_state.lock().unwrap().new_inbox_uid = Some(999);
        {
            let store = StorageStore::open_file(&db_path).unwrap();
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@b1.test", "pw", false).await.unwrap();
            sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;

            assert_eq!(store.list_folder_message_ids(&f_inbox.id).unwrap().len(), 31);
            let d_in = store.get_folder_sync_divergence(&f_inbox.id).unwrap().unwrap();
            assert_eq!(d_in.missing_count, 30);
        }

        {
            let mut st = srv_state.lock().unwrap();
            st.inbox_uids = (1..=30).collect();
            st.work_uids = (1..=60).collect();
            st.include_vanished = true;
        }
        {
            let store = StorageStore::open_file(&db_path).unwrap();
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@b1.test", "pw", false).await.unwrap();
            let sum = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert!(sum.diverged_folder_ids.is_empty());
            assert!(store.list_folder_sync_divergences(Some(&acct.id)).unwrap().is_empty());
            assert_eq!(store.list_folder_message_ids(&f_inbox.id).unwrap().len(), 31);
            assert_eq!(store.list_folder_message_ids(&f_work.id).unwrap().len(), 60);
            assert_eq!(store.list_folder_message_ids(&f_proj.id).unwrap().len(), 3);
        }

        assert_eq!(evaluate_mass_disappearance_trigger(29, 29, 0), None);
        assert_eq!(evaluate_mass_disappearance_trigger(30, 30, 0), Some(rustyfox_core::model::DivergenceKind::ServerEmpty));
        assert_eq!(evaluate_mass_disappearance_trigger(50, 49, 1), None);
        assert_eq!(evaluate_mass_disappearance_trigger(100, 50, 50), None);
        assert_eq!(evaluate_mass_disappearance_trigger(60, 50, 10), Some(rustyfox_core::model::DivergenceKind::MassDisappeared));

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b1_exclusions_junk_trash_moved_elsewhere_time_window_uidvalidity_local_op_and_errors() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fail_fetch_folder = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fail_srv = fail_fetch_folder.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                let fail = fail_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = sock.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1 SPECIAL-USE] ready\r\n").await;
                    let mut cur_folder = String::new();
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                        let mut parts = line.trim().splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1 SPECIAL-USE\r\n{tag} OK\r\n").as_bytes()).await;
                            }
                            "LIST" => {
                                let resp = format!(
                                    "* LIST () \"/\" \"INBOX\"\r\n\
                                     * LIST () \"/\" \"Archive\"\r\n\
                                     * LIST (\\Trash) \"/\" \"Trash\"\r\n\
                                     * LIST () \"/\" \"CustomSpam\"\r\n\
                                     * LIST () \"/\" \"OldWindow\"\r\n\
                                     * LIST () \"/\" \"UvReset\"\r\n\
                                     * LIST () \"/\" \"ErrFolder\"\r\n\
                                     {tag} OK LIST\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "SELECT" | "EXAMINE" => {
                                cur_folder = rest.trim().trim_matches('"').to_string();
                                let (exists, uv) = match cur_folder.as_str() {
                                    "INBOX" => (0, 100),
                                    "Archive" => (35, 100),
                                    "Trash" => (0, 100),
                                    "CustomSpam" => (0, 100),
                                    "OldWindow" => (35, 100),
                                    "UvReset" => (35, 200),
                                    "ErrFolder" => (35, 100),
                                    _ => (0, 100),
                                };
                                let resp = format!(
                                    "* {exists} EXISTS\r\n* OK [UIDVALIDITY {uv}] ok\r\n* OK [UIDNEXT {}] ok\r\n{tag} OK SELECT\r\n",
                                    exists + 1
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "STATUS" => {
                                let _ = wr.write_all(format!("{tag} NO STATUS\r\n").as_bytes()).await;
                            }
                            "UID" => {
                                let upper = rest.to_ascii_uppercase();
                                if cur_folder == "ErrFolder" && fail.load(std::sync::atomic::Ordering::SeqCst) {
                                    let _ = wr.write_all(format!("{tag} NO Backend error during FETCH\r\n").as_bytes()).await;
                                    continue;
                                }
                                if upper.starts_with("SEARCH") {
                                    if cur_folder == "OldWindow" {
                                        let _ = wr.write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                    } else {
                                        let nums = (1..=35).map(|n| n.to_string()).collect::<Vec<_>>().join(" ");
                                        let _ = wr.write_all(format!("* SEARCH {nums}\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                    }
                                } else if upper.starts_with("FETCH") && upper.contains("FLAGS") && !upper.contains("BODY") {
                                    let mut resp = String::new();
                                    for u in 1..=35 {
                                        resp.push_str(&format!("* {u} FETCH (UID {u} FLAGS (\\Seen))\r\n"));
                                    }
                                    resp.push_str(&format!("{tag} OK FETCH\r\n"));
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else if upper.starts_with("FETCH") {
                                    let uid_tok = rest.split_whitespace().nth(1).unwrap_or("1");
                                    let mut uids = Vec::new();
                                    for part in uid_tok.split(',') {
                                        if let Some((a, b)) = part.split_once(':') {
                                            if let (Ok(s), Ok(e)) = (a.parse::<u32>(), b.parse::<u32>()) {
                                                for u in s..=e { uids.push(u); }
                                            }
                                        } else if let Ok(u) = part.parse::<u32>() {
                                            uids.push(u);
                                        }
                                    }
                                    let pref = if cur_folder == "Archive" { "mv" } else { "uv" };
                                    for (idx, u) in uids.into_iter().enumerate() {
                                        let raw = format!(
                                            "From: sender@b1.test\r\nTo: me@b1.test\r\nSubject: {pref}_{u}\r\nMessage-ID: <{pref}_{u}@b1.test>\r\nDate: Wed, 15 Nov 2023 12:00:00 +0000\r\n\r\nBody for {pref}_{u}\r\n"
                                        );
                                        let hdr = format!("* {} FETCH (UID {u} FLAGS (\\Seen) BODY[] {{{}}}\r\n", idx + 1, raw.len());
                                        let _ = wr.write_all(hdr.as_bytes()).await;
                                        let _ = wr.write_all(raw.as_bytes()).await;
                                        let _ = wr.write_all(b")\r\n").await;
                                    }
                                    let _ = wr.write_all(format!("{tag} OK FETCH\r\n").as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_b1_excl_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_b1_ex".into(),
            kind: AccountKind::Imap,
            email: "me@b1.test".into(),
            display_name: "B1Ex".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@b1.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let mk = |id: &str, name: &str, role: FolderRole| {
            let f = Folder {
                id: id.into(),
                account_id: acct.id.clone(),
                imap_name: name.into(),
                display_name: name.into(),
                role,
                uid_validity: Some(100),
                last_uid: 35,
                unread_count: 0,
            };
            store.upsert_folder(&f).unwrap();
            store.mark_folder_sync_initialized(&f.id).unwrap();
            f
        };
        let f_in = mk("fe_in", "INBOX", FolderRole::Inbox);
        let f_arch = mk("fe_arch", "Archive", FolderRole::Archive);
        let f_trash = mk("fe_trash", "Trash", FolderRole::Trash);
        let f_cspam = mk("fe_cspam", "CustomSpam", FolderRole::Custom);
        let f_oldwin = mk("fe_oldwin", "OldWindow", FolderRole::Custom);
        let f_uv = mk("fe_uv", "UvReset", FolderRole::Custom);
        let f_err = mk("fe_err", "ErrFolder", FolderRole::Custom);

        store
            .set_folder_role_overrides(
                &acct.id,
                &[rustyfox_core::model::FolderRoleOverride {
                    role: FolderRole::Junk,
                    folder_id: f_cspam.id.clone(),
                }],
            )
            .unwrap();

        let recent_ts = Utc::now().timestamp() - 3600;
        let ancient_ts = Utc::now().timestamp() - 200 * 86_400;
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_in.id, "INBOX", "mv", 35, recent_ts);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_trash.id, "Trash", "tr", 35, recent_ts);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_cspam.id, "CustomSpam", "sp", 35, recent_ts);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_oldwin.id, "OldWindow", "ow", 35, ancient_ts);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_uv.id, "UvReset", "uv", 35, recent_ts);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_err.id, "ErrFolder", "er", 35, recent_ts);

        fail_fetch_folder.store(true, std::sync::atomic::Ordering::SeqCst);

        let mut pol = AccountSyncPolicy::default_for_account(&acct.id);
        pol.time_window = SyncTimeWindow::Days30;
        pol.sync_junk_and_trash = true;
        let mut never = SyncCancelReceiver::never();
        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, mut caps) = login_and_prepare_session(c, "me@b1.test", "pw", false).await.unwrap();
        let sum = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
            .await
            .unwrap();
        let _ = s.logout().await;

        assert!(sum.diverged_folder_ids.is_empty(), "got unexpected divergences: {:?}", sum.diverged_folder_ids);
        assert!(store.list_folder_sync_divergences(Some(&acct.id)).unwrap().is_empty());

        assert_eq!(store.list_folder_message_ids(&f_in.id).unwrap().len(), 0);
        assert_eq!(store.list_folder_message_ids(&f_arch.id).unwrap().len(), 35);
        assert_eq!(store.list_folder_message_ids(&f_trash.id).unwrap().len(), 0);
        assert_eq!(store.list_folder_message_ids(&f_cspam.id).unwrap().len(), 0);
        assert_eq!(store.list_folder_message_ids(&f_oldwin.id).unwrap().len(), 35);
        assert_eq!(store.list_folder_message_ids(&f_uv.id).unwrap().len(), 35);
        assert_eq!(store.list_folder_message_ids(&f_err.id).unwrap().len(), 35);

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn b2_b3_three_resolutions_zero_server_deletes_and_resumable_dedup_merge_upload() {
        use std::sync::Mutex;
        #[derive(Default)]
        struct MockUploadServer {
            created_folders: Vec<String>,
            appended_headers: Vec<String>,
            appended_mids: Vec<String>,
            forbidden_delete_cmds: Vec<String>,
            folder_exists: bool,
            fail_overquota_after: Option<usize>,
        }
        let srv_state = Arc::new(Mutex::new(MockUploadServer {
            folder_exists: false, // vanished folder -> must CREATE before APPEND!
            fail_overquota_after: Some(2), // reject 3rd APPEND with OVERQUOTA!
            ..Default::default()
        }));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let st_srv = srv_state.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else { break };
                let st = st_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = sock.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK [CAPABILITY IMAP4rev1] ready\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 { break; }
                        let trimmed = line.trim();
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        let upper_all = trimmed.to_ascii_uppercase();
                        if cmd == "EXPUNGE"
                            || cmd == "DELETE"
                            || cmd == "MOVE"
                            || (cmd == "STORE" && upper_all.contains("\\DELETED"))
                            || (cmd == "UID"
                                && (upper_all.contains("MOVE")
                                    || upper_all.contains("EXPUNGE")
                                    || (upper_all.contains("STORE") && upper_all.contains("\\DELETED"))))
                        {
                            st.lock().unwrap().forbidden_delete_cmds.push(trimmed.to_string());
                        }
                        match cmd.as_str() {
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await;
                            }
                            "EXAMINE" | "SELECT" => {
                                let exists = st.lock().unwrap().folder_exists;
                                if exists {
                                    let n = st.lock().unwrap().appended_mids.len();
                                    let _ = wr.write_all(format!("* {n} EXISTS\r\n* OK [UIDVALIDITY 77] ok\r\n{tag} OK EXAMINE\r\n").as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} NO Mailbox does not exist\r\n").as_bytes()).await;
                                }
                            }
                            "CREATE" => {
                                let fname = rest.trim().trim_matches('"').to_string();
                                {
                                    let mut guard = st.lock().unwrap();
                                    guard.folder_exists = true;
                                    guard.created_folders.push(fname);
                                }
                                let _ = wr.write_all(format!("{tag} OK CREATE\r\n").as_bytes()).await;
                            }
                            "UID" => {
                                let upper = rest.to_ascii_uppercase();
                                if upper.starts_with("SEARCH") {
                                    // Match HEADER Message-ID "<...>"
                                    let needle = rest
                                        .split('"')
                                        .nth(1)
                                        .unwrap_or("")
                                        .to_string();
                                    let uid_opt = {
                                        let guard = st.lock().unwrap();
                                        guard
                                            .appended_mids
                                            .iter()
                                            .position(|m| m.eq_ignore_ascii_case(&needle))
                                            .map(|i| i + 1)
                                    };
                                    if let Some(uid) = uid_opt {
                                        let _ = wr.write_all(format!("* SEARCH {uid}\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                    } else {
                                        let _ = wr.write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                    }
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                                }
                            }
                            "APPEND" => {
                                // Parse `{len}` at end of command line.
                                let len: usize = rest
                                    .rsplit('{')
                                    .next()
                                    .and_then(|s| s.trim_end_matches('}').parse().ok())
                                    .unwrap_or(0);
                                let _ = wr.write_all(b"+ Ready for literal data\r\n").await;
                                let mut body_buf = vec![0u8; len];
                                if tokio::io::AsyncReadExt::read_exact(&mut reader, &mut body_buf).await.is_err() {
                                    break;
                                }
                                // Consume trailing CRLF after literal.
                                let mut crlf = String::new();
                                let _ = reader.read_line(&mut crlf).await;

                                let reject = {
                                    let guard = st.lock().unwrap();
                                    guard
                                        .fail_overquota_after
                                        .is_some_and(|lim| guard.appended_mids.len() >= lim)
                                };
                                if reject {
                                    let _ = wr.write_all(format!("{tag} NO [OVERQUOTA] Mailbox full\r\n").as_bytes()).await;
                                } else {
                                    let body_str = String::from_utf8_lossy(&body_buf);
                                    let mid = body_str
                                        .lines()
                                        .find_map(|l| {
                                            let lower = l.to_ascii_lowercase();
                                            lower.strip_prefix("message-id:").map(|_| {
                                                l.split_once(':').map(|x| x.1.trim().to_string()).unwrap_or_default()
                                            })
                                        })
                                        .unwrap_or_default();
                                    {
                                        let mut guard = st.lock().unwrap();
                                        guard.appended_headers.push(trimmed.to_string());
                                        guard.appended_mids.push(mid);
                                    }
                                    let _ = wr.write_all(format!("{tag} OK APPEND completed\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_b2b3_e2e_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_b3".into(),
            kind: AccountKind::Imap,
            email: "u@b3.test".into(),
            display_name: "B3".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "u@b3.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Folder 1: AcceptServer (moves local-only missing messages into 30-day Quarantine; 0 server commands).
        let f_acc = store.get_or_create_folder_with_display(&acct.id, "F_Accept", "F_Accept", FolderRole::Custom).unwrap();
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_acc.id, "F_Accept", "acc", 3, 1_700_000_000);
        let acc_ids = store.list_folder_message_ids(&f_acc.id).unwrap();
        store
            .upsert_folder_sync_divergence(&acct.id, &f_acc.id, rustyfox_core::model::DivergenceKind::ServerEmpty, 3, 0, &acc_ids)
            .unwrap();
        let rep_acc = store.resolve_divergence_accept_server(&f_acc.id).unwrap();
        assert!(rep_acc.resolved);
        assert_eq!(rep_acc.processed_count, 3);
        assert_eq!(rep_acc.quarantine_retention_days, 30);
        assert!(store.list_folder_message_ids(&f_acc.id).unwrap().is_empty());
        assert!(eml_store.quarantine_root().exists());
        assert!(store.get_folder_sync_divergence(&f_acc.id).unwrap().is_none());

        // Folder 2: KeepLocalArchive (moves missing messages to read-only LocalArchive; searchable & 0 server commands).
        let f_keep = store.get_or_create_folder_with_display(&acct.id, "F_Keep", "F_Keep", FolderRole::Custom).unwrap();
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_keep.id, "F_Keep", "keep", 3, 1_700_000_100);
        let keep_ids = store.list_folder_message_ids(&f_keep.id).unwrap();
        store
            .upsert_folder_sync_divergence(&acct.id, &f_keep.id, rustyfox_core::model::DivergenceKind::MassDisappeared, 3, 0, &keep_ids)
            .unwrap();
        let rep_keep = store.resolve_divergence_keep_local_archive(&f_keep.id, "本地保留存档").unwrap();
        assert!(rep_keep.resolved);
        assert_eq!(rep_keep.processed_count, 3);
        let arch_acct_id = rep_keep.archive_account_id.clone().unwrap();
        let arch_fld_id = rep_keep.archive_folder_id.clone().unwrap();
        assert_eq!(store.get_account(&arch_acct_id).unwrap().unwrap().kind, AccountKind::LocalArchive);
        assert_eq!(store.list_folder_message_ids(&arch_fld_id).unwrap().len(), 3);
        assert!(store.list_folder_message_ids(&f_keep.id).unwrap().is_empty());
        let (hits, total) = store.search_messages_page("keep_2", Some(&arch_acct_id), None, 10, 0).unwrap();
        assert_eq!(total, 1);
        assert_eq!(hits[0].id, "keep_2");

        // Folder 3: MergeUpload (vanished folder + 4 full messages + 1 headers_only message).
        // Run 1: creates vanished folder, uploads 2 (with INTERNALDATE & \Seen/\Flagged), stops on OVERQUOTA at 3rd!
        // Run 2 (after quota cleared & even simulating a crash where msg 2 stayed in divergence queue):
        //        deduplicates msg 2 by Message-ID, uploads remaining 2, skips headers_only, 0 duplicates!
        let f_merge = store.get_or_create_folder_with_display(&acct.id, "VanishedWork", "VanishedWork", FolderRole::Custom).unwrap();
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_merge.id, "VanishedWork", "mrg", 4, 1_700_000_200);
        // Add 1 headers_only message (no .eml on disk).
        store
            .insert_message(&rustyfox_core::model::MessageDetail {
                header: rustyfox_core::model::MessageHeader {
                    id: "mrg_hdr_only".into(),
                    account_id: acct.id.clone(),
                    folder_id: f_merge.id.clone(),
                    imap_uid: Some(5),
                    rfc_message_id: Some("<mrg_hdr_only@b1.test>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_hdr".into(),
                    subject: "Headers Only".into(),
                    from_name: None,
                    from_addr: "s@b1.test".into(),
                    to_addrs: "u@b3.test".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_700_000_205,
                    snippet: String::new(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 0,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::HeadersOnly,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: String::new(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        let merge_ids = store.list_folder_message_ids(&f_merge.id).unwrap();
        store
            .upsert_folder_sync_divergence(&acct.id, &f_merge.id, rustyfox_core::model::DivergenceKind::FolderVanished, 5, 0, &merge_ids)
            .unwrap();

        // Check merge preview counts (4 uploadable + 1 headers_only).
        let preview = store.preview_divergence_merge(&f_merge.id).unwrap();
        assert_eq!(preview.total_missing_count, 5);
        assert_eq!(preview.uploadable_count, 4);
        assert_eq!(preview.headers_only_count, 1);
        assert!(preview.uploadable_bytes > 0);

        // Run 1: hits OVERQUOTA after 2 uploads!
        let mut never = SyncCancelReceiver::never();
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, _) = login_and_prepare_session(c, "u@b3.test", "pw", false).await.unwrap();
            let rep1 = crate::imap::merge_upload_divergence_on_session(&store, &eml_store, &mut s, &f_merge.id, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert!(!rep1.resolved, "must stop on OVERQUOTA");
            assert_eq!(rep1.processed_count, 2);
            assert_eq!(rep1.remaining_count, 3); // 2 full + 1 headers_only still queued
            assert!(rep1.stopped_reason.as_deref().unwrap_or("").contains("OVERQUOTA"));
        }

        // Verify vanished folder was CREATEd first and APPEND preserved flags & INTERNALDATE!
        {
            let guard = srv_state.lock().unwrap();
            assert_eq!(guard.created_folders, vec!["VanishedWork"]);
            assert_eq!(guard.appended_mids.len(), 2);
            assert!(guard.appended_headers[1].contains("\\Seen"), "mrg_2 is read: {}", guard.appended_headers[1]);
            assert!(guard.appended_headers[0].contains("+0000\""), "must include RFC 3501 INTERNALDATE: {}", guard.appended_headers[0]);
        }

        // Simulate crash before removing `mrg_2` from queue by re-adding it, then clear OVERQUOTA and resume!
        let mut resume_ids: Vec<String> = store.list_divergence_message_ids(&f_merge.id).unwrap().into_iter().collect();
        resume_ids.push("mrg_2".into());
        store
            .upsert_folder_sync_divergence(&acct.id, &f_merge.id, rustyfox_core::model::DivergenceKind::FolderVanished, 5, 2, &resume_ids)
            .unwrap();
        srv_state.lock().unwrap().fail_overquota_after = None;

        // Run 2 (resume): deduplicates mrg_2, uploads mrg_3 & mrg_4, skips mrg_hdr_only, resolves divergence!
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, _) = login_and_prepare_session(c, "u@b3.test", "pw", false).await.unwrap();
            let rep2 = crate::imap::merge_upload_divergence_on_session(&store, &eml_store, &mut s, &f_merge.id, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert!(rep2.resolved);
            assert_eq!(rep2.processed_count, 2);
            assert_eq!(rep2.deduplicated_count, 1);
            assert_eq!(rep2.skipped_headers_only_count, 1);
            assert_eq!(rep2.remaining_count, 0);
        }

        // Server must have exactly 4 unique uploaded messages (ZERO duplicates!) and ZERO delete commands!
        {
            let guard = srv_state.lock().unwrap();
            assert_eq!(guard.appended_mids.len(), 4, "must have zero duplicate APPENDs: {:?}", guard.appended_mids);
            assert!(
                guard.forbidden_delete_cmds.is_empty(),
                "mock server must receive ZERO delete commands: {:?}",
                guard.forbidden_delete_cmds
            );
        }
        assert!(store.get_folder_sync_divergence(&f_merge.id).unwrap().is_none());
        // headers_only message stays safely on local disk with imap_uid=NULL!
        let hdr_after = store.get_message_detail("mrg_hdr_only").unwrap().unwrap();
        assert_eq!(hdr_after.header.imap_uid, None);

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn r1_uidvalidity_change_protects_empty_and_mass_loss_auto_recovers_and_never_false_triggers_on_full_rebind() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let phase = Arc::new(AtomicU32::new(0));
        let p_srv = phase.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let p = p_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = stream.into_split();
                    let mut lines = BufReader::new(rd).lines();
                    let _ = wr.write_all(b"* OK Ready\r\n").await;
                    let mut cur_folder = String::new();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let mut parts = line.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("A0");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "CAPABILITY" => {
                                let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await;
                            }
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "LIST" => {
                                let resp = format!(
                                    "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
                                     * LIST () \"/\" \"UvEmpty\"\r\n\
                                     * LIST () \"/\" \"UvMass\"\r\n\
                                     * LIST () \"/\" \"UvFullRebind\"\r\n\
                                     {tag} OK LIST\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "SELECT" | "EXAMINE" => {
                                cur_folder = rest.trim().trim_matches('"').to_string();
                                let ph = p.load(Ordering::SeqCst);
                                let (exists, uv) = match (cur_folder.as_str(), ph) {
                                    ("UvEmpty", 0) => (0, 200),
                                    ("UvEmpty", 1) => (35, 200),
                                    ("UvMass", _) => (3, 200),
                                    ("UvFullRebind", _) => (35, 200),
                                    _ => (0, 100),
                                };
                                let resp = format!(
                                    "* {exists} EXISTS\r\n* OK [UIDVALIDITY {uv}] ok\r\n* OK [UIDNEXT {}] ok\r\n{tag} OK SELECT\r\n",
                                    exists + 1000
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "STATUS" => {
                                let _ = wr.write_all(format!("{tag} NO STATUS\r\n").as_bytes()).await;
                            }
                            "UID" => {
                                let upper = rest.to_ascii_uppercase();
                                let ph = p.load(Ordering::SeqCst);
                                if upper.starts_with("FETCH") && upper.contains("FLAGS") && !upper.contains("BODY") {
                                    let uids: Vec<u32> = match (cur_folder.as_str(), ph) {
                                        ("UvEmpty", 1) => (101..=135).collect(),
                                        ("UvMass", _) => vec![201, 202, 203],
                                        ("UvFullRebind", _) => (301..=335).collect(),
                                        _ => vec![],
                                    };
                                    let mut resp = String::new();
                                    for (i, u) in uids.iter().enumerate() {
                                        resp.push_str(&format!("* {} FETCH (UID {u} FLAGS (\\Seen))\r\n", i + 1));
                                    }
                                    resp.push_str(&format!("{tag} OK FETCH\r\n"));
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else if upper.starts_with("FETCH") {
                                    let uid_tok = rest.split_whitespace().nth(1).unwrap_or("");
                                    let mut uids = Vec::new();
                                    for part in uid_tok.split(',') {
                                        if let Some((a, b)) = part.split_once(':') {
                                            if let (Ok(s), Ok(e)) = (a.parse::<u32>(), b.parse::<u32>()) {
                                                for u in s..=e { uids.push(u); }
                                            }
                                        } else if let Ok(u) = part.parse::<u32>() {
                                            uids.push(u);
                                        }
                                    }
                                    for (idx, u) in uids.into_iter().enumerate() {
                                        let (pref, orig_idx) = match cur_folder.as_str() {
                                            "UvEmpty" => ("uve", u.saturating_sub(100)),
                                            "UvMass" => ("uvm", u.saturating_sub(200)),
                                            _ => ("uvf", u.saturating_sub(300)),
                                        };
                                        let raw = format!(
                                            "From: sender@r1.test\r\nTo: me@r1.test\r\nSubject: {pref}_{orig_idx}\r\nMessage-ID: <{pref}_{orig_idx}@b1.test>\r\nDate: Wed, 15 Nov 2023 12:00:00 +0000\r\n\r\nBody {pref}_{orig_idx}\r\n"
                                        );
                                        let hdr = format!("* {} FETCH (UID {u} FLAGS (\\Seen) BODY[] {{{}}}\r\n", idx + 1, raw.len());
                                        let _ = wr.write_all(hdr.as_bytes()).await;
                                        let _ = wr.write_all(raw.as_bytes()).await;
                                        let _ = wr.write_all(b")\r\n").await;
                                    }
                                    let _ = wr.write_all(format!("{tag} OK FETCH\r\n").as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_r1_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_r1".into(),
            kind: AccountKind::Imap,
            email: "me@r1.test".into(),
            display_name: "R1".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 25,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@r1.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let f_in = store.get_or_create_folder(&acct.id, "INBOX", FolderRole::Inbox).unwrap();
        let f_emp = store.get_or_create_folder(&acct.id, "UvEmpty", FolderRole::Custom).unwrap();
        let f_mass = store.get_or_create_folder(&acct.id, "UvMass", FolderRole::Custom).unwrap();
        let f_full = store.get_or_create_folder(&acct.id, "UvFullRebind", FolderRole::Custom).unwrap();
        for f in [&f_in, &f_emp, &f_mass, &f_full] {
            store.update_folder_sync_watermarks(&f.id, Some(100), 60).unwrap();
            store.mark_folder_sync_initialized(&f.id).unwrap();
        }

        let now = Utc::now().timestamp() - 3600;
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_emp.id, "UvEmpty", "uve", 35, now);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_mass.id, "UvMass", "uvm", 55, now);
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_full.id, "UvFullRebind", "uvf", 35, now);
        // Also seed a prior headers_only local row with imap_uid=NULL in UvFullRebind (like from finalize_divergence_merge_skipped_headers)
        store.insert_message(&rustyfox_core::model::MessageDetail {
            header: rustyfox_core::model::MessageHeader {
                id: "detached_hdr_row".into(),
                account_id: acct.id.clone(),
                folder_id: f_full.id.clone(),
                imap_uid: None,
                rfc_message_id: Some("<detached_hdr@r1.test>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_detached".into(),
                subject: "Detached Header Only".into(),
                from_name: None,
                from_addr: "s@r1.test".into(),
                to_addrs: "me@r1.test".into(),
                cc_addrs: String::new(),
                date_ts: now,
                snippet: String::new(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 0,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::HeadersOnly,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: String::new(),
            html_body: None,
            attachments: vec![],
        }).unwrap();

        let pol = AccountSyncPolicy::default_for_account(&acct.id);
        let mut never = SyncCancelReceiver::never();

        // Phase 0: UIDVALIDITY changes 100 -> 200 across all 3 folders
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@r1.test", "pw", false).await.unwrap();
            let _ = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
        }

        // 1. UvEmpty (35 -> 0 with UIDVALIDITY reset): MUST trigger ServerEmpty, 0 deleted!
        let d_emp = store.get_folder_sync_divergence(&f_emp.id).unwrap().expect("R1: UvEmpty must trigger divergence");
        assert_eq!(d_emp.kind, DivergenceKind::ServerEmpty);
        assert_eq!(d_emp.missing_count, 35);
        assert_eq!(store.list_folder_message_ids(&f_emp.id).unwrap().len(), 35);

        // 2. UvMass (55 -> 3 rebound with UIDVALIDITY reset): MUST trigger MassDisappeared (52 missing), 0 deleted!
        let d_mass = store.get_folder_sync_divergence(&f_mass.id).unwrap().expect("R1: UvMass must trigger divergence");
        assert_eq!(d_mass.kind, DivergenceKind::MassDisappeared);
        assert_eq!(d_mass.missing_count, 52);
        assert_eq!(store.list_folder_message_ids(&f_mass.id).unwrap().len(), 55);

        // 3. UvFullRebind (35 -> 35 rebound): MUST NOT trigger divergence; detached_hdr_row preserved!
        assert!(store.get_folder_sync_divergence(&f_full.id).unwrap().is_none(), "R1: full rebind must not false-trigger");
        assert!(store.get_message_detail("detached_hdr_row").unwrap().is_some(), "R1: prior NULL-uid headers_only row must survive UIDVALIDITY reset");
        assert_eq!(store.list_folder_message_ids(&f_full.id).unwrap().len(), 36);

        // Phase 1: UvEmpty server recovers all 35 messages with new UIDs 101..=135 -> must rebind with 0 duplicates & auto-clear divergence!
        phase.store(1, Ordering::SeqCst);
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@r1.test", "pw", false).await.unwrap();
            let _ = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
        }
        assert!(store.get_folder_sync_divergence(&f_emp.id).unwrap().is_none(), "R1: server recovery after UIDVALIDITY reset must auto-clear divergence");
        assert_eq!(store.list_folder_message_ids(&f_emp.id).unwrap().len(), 35, "R1: server recovery must leave 0 duplicates");

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn r5_merge_upload_stops_instead_of_appending_when_dedup_search_fails() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let fail_search = Arc::new(AtomicBool::new(true));
        let append_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fs_srv = fail_search.clone();
        let ac_srv = append_count.clone();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let fs = fs_srv.clone();
                let ac = ac_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = stream.into_split();
                    let mut reader = BufReader::new(rd);
                    let _ = wr.write_all(b"* OK Ready\r\n").await;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else { break };
                        if n == 0 { break; }
                        let trimmed = line.trim_end_matches(['\r', '\n']);
                        let mut parts = trimmed.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("A0");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "CAPABILITY" => { let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await; }
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "EXAMINE" | "SELECT" => {
                                let _ = wr.write_all(format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK EXAMINE\r\n").as_bytes()).await;
                            }
                            "UID" if rest.to_ascii_uppercase().starts_with("SEARCH") => {
                                if fs.load(Ordering::SeqCst) {
                                    let _ = wr.write_all(format!("{tag} NO SEARCH temporarily disabled\r\n").as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                }
                            }
                            "APPEND" => {
                                let lit_len: usize = rest
                                    .rsplit_once('{')
                                    .and_then(|(_, s)| s.trim_end_matches('}').parse().ok())
                                    .unwrap_or(0);
                                let _ = wr.write_all(b"+ Ready\r\n").await;
                                let mut buf = vec![0u8; lit_len];
                                let _ = tokio::io::AsyncReadExt::read_exact(&mut reader, &mut buf).await;
                                let mut tail = String::new();
                                let _ = reader.read_line(&mut tail).await;
                                ac.fetch_add(1, Ordering::SeqCst);
                                let _ = wr.write_all(format!("{tag} OK APPEND\r\n").as_bytes()).await;
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_r5_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_r5".into(),
            kind: AccountKind::Imap,
            email: "me@r5.test".into(),
            display_name: "R5".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 25,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@r5.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let f_in = store.get_or_create_folder(&acct.id, "INBOX", FolderRole::Inbox).unwrap();
        let now = Utc::now().timestamp() - 3600;
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_in.id, "INBOX", "r5m", 2, now);
        let ids = store.list_folder_message_ids(&f_in.id).unwrap();
        store
            .upsert_folder_sync_divergence(&acct.id, &f_in.id, DivergenceKind::ServerEmpty, 2, 0, &ids)
            .unwrap();

        let mut never = SyncCancelReceiver::never();
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, _caps) = login_and_prepare_session(c, "me@r5.test", "pw", false).await.unwrap();
            let rep = crate::imap::merge_upload_divergence_on_session(&store, &eml_store, &mut s, &f_in.id, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert!(!rep.resolved, "R5: failed dedup UID SEARCH must stop upload instead of appending");
            assert!(rep.stopped_reason.is_some());
            assert_eq!(rep.processed_count, 0);
            assert_eq!(rep.remaining_count, 2);
            assert_eq!(append_count.load(Ordering::SeqCst), 0, "R5: must send 0 APPENDs when dedup SEARCH fails");
        }

        // Once UID SEARCH succeeds, resume uploads both cleanly
        fail_search.store(false, Ordering::SeqCst);
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, _caps) = login_and_prepare_session(c, "me@r5.test", "pw", false).await.unwrap();
            let rep2 = crate::imap::merge_upload_divergence_on_session(&store, &eml_store, &mut s, &f_in.id, &mut never)
                .await
                .unwrap();
            let _ = s.logout().await;
            assert!(rep2.resolved);
            assert_eq!(rep2.processed_count, 2);
            assert_eq!(append_count.load(Ordering::SeqCst), 2);
        }

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn r6_outside_window_deletions_reconcile_normally_while_narrowing_window_alone_never_triggers() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let mode = Arc::new(AtomicU32::new(0));
        let m_srv = mode.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                let m = m_srv.clone();
                tokio::spawn(async move {
                    let (rd, mut wr) = stream.into_split();
                    let mut lines = BufReader::new(rd).lines();
                    let _ = wr.write_all(b"* OK Ready\r\n").await;
                    while let Ok(Some(line)) = lines.next_line().await {
                        let mut parts = line.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("A0");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        let rest = parts.next().unwrap_or("");
                        match cmd.as_str() {
                            "CAPABILITY" => { let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await; }
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "LIST" => { let _ = wr.write_all(format!("* LIST () \"/\" \"INBOX\"\r\n{tag} OK LIST\r\n").as_bytes()).await; }
                            "SELECT" | "EXAMINE" => {
                                let exists = match m.load(Ordering::SeqCst) {
                                    0 => 35,
                                    1 => 34,
                                    _ => 0,
                                };
                                let _ = wr.write_all(format!("* {exists} EXISTS\r\n* OK [UIDVALIDITY 100] ok\r\n* OK [UIDNEXT 100] ok\r\n{tag} OK SELECT\r\n").as_bytes()).await;
                            }
                            "STATUS" => { let _ = wr.write_all(format!("{tag} NO STATUS\r\n").as_bytes()).await; }
                            "UID" => {
                                let upper = rest.to_ascii_uppercase();
                                if upper.starts_with("SEARCH") {
                                    let _ = wr.write_all(format!("* SEARCH\r\n{tag} OK SEARCH\r\n").as_bytes()).await;
                                } else if upper.starts_with("FETCH") {
                                    let start_uid = match m.load(Ordering::SeqCst) {
                                        0 => 1u32,
                                        1 => 2u32,
                                        _ => 36u32,
                                    };
                                    let mut resp = String::new();
                                    for (i, u) in (start_uid..=35).enumerate() {
                                        resp.push_str(&format!("* {} FETCH (UID {u} FLAGS (\\Seen))\r\n", i + 1));
                                    }
                                    resp.push_str(&format!("{tag} OK FETCH\r\n"));
                                    let _ = wr.write_all(resp.as_bytes()).await;
                                } else {
                                    let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await;
                                }
                            }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_r6_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_r6".into(),
            kind: AccountKind::Imap,
            email: "me@r6.test".into(),
            display_name: "R6".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 25,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@r6.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let f_in = store.get_or_create_folder(&acct.id, "INBOX", FolderRole::Inbox).unwrap();
        store.update_folder_sync_watermarks(&f_in.id, Some(100), 35).unwrap();
        store.mark_folder_sync_initialized(&f_in.id).unwrap();
        let ancient_ts = Utc::now().timestamp() - 200 * 86_400;
        seed_b1_local_messages(&store, &eml_store, &acct.id, &f_in.id, "INBOX", "r6m", 35, ancient_ts);

        let mut pol = AccountSyncPolicy::default_for_account(&acct.id);
        pol.time_window = SyncTimeWindow::Days30;
        let mut never = SyncCancelReceiver::never();

        // Mode 0: narrowing window alone -> 0 deleted, 0 divergence
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@r6.test", "pw", false).await.unwrap();
            let _ = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never).await.unwrap();
            let _ = s.logout().await;
        }
        assert_eq!(store.list_folder_message_ids(&f_in.id).unwrap().len(), 35);
        assert!(store.get_folder_sync_divergence(&f_in.id).unwrap().is_none());

        // Mode 1: 1 ancient message genuinely deleted on server -> silently deleted locally (35 -> 34)
        mode.store(1, Ordering::SeqCst);
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@r6.test", "pw", false).await.unwrap();
            let _ = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never).await.unwrap();
            let _ = s.logout().await;
        }
        assert_eq!(store.list_folder_message_ids(&f_in.id).unwrap().len(), 34, "R6: genuinely deleted outside-window message must be removed locally");
        assert!(store.get_folder_sync_divergence(&f_in.id).unwrap().is_none());

        // Mode 2: all remaining 34 ancient messages vanish (exists=0) -> MUST trigger ServerEmpty protection!
        mode.store(2, Ordering::SeqCst);
        {
            let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
            let _ = c.read_response().await.unwrap();
            let (mut s, mut caps) = login_and_prepare_session(c, "me@r6.test", "pw", false).await.unwrap();
            let _ = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never).await.unwrap();
            let _ = s.logout().await;
        }
        let d = store.get_folder_sync_divergence(&f_in.id).unwrap().expect("R6: mass disappearance of outside-window mail must trigger protection");
        assert_eq!(d.kind, DivergenceKind::ServerEmpty);
        assert_eq!(d.missing_count, 34);
        assert_eq!(store.list_folder_message_ids(&f_in.id).unwrap().len(), 34);

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn r9_full_list_prunes_unreferenced_empty_synced_vanished_folders_and_keeps_referenced_or_unsynced() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    let (rd, mut wr) = stream.into_split();
                    let mut lines = BufReader::new(rd).lines();
                    let _ = wr.write_all(b"* OK Ready\r\n").await;
                    while let Ok(Some(line)) = lines.next_line().await {
                        let mut parts = line.splitn(3, ' ');
                        let tag = parts.next().unwrap_or("A0");
                        let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                        match cmd.as_str() {
                            "CAPABILITY" => { let _ = wr.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes()).await; }
                            "LOGIN" => { let _ = wr.write_all(format!("{tag} OK LOGIN\r\n").as_bytes()).await; }
                            "LIST" => {
                                let resp = format!(
                                    "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
                                     * LIST () \"/\" \"RenamedNew\"\r\n\
                                     {tag} OK LIST\r\n"
                                );
                                let _ = wr.write_all(resp.as_bytes()).await;
                            }
                            "SELECT" | "EXAMINE" => {
                                let _ = wr.write_all(format!("* 0 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n* OK [UIDNEXT 1] ok\r\n{tag} OK SELECT\r\n").as_bytes()).await;
                            }
                            "STATUS" => { let _ = wr.write_all(format!("{tag} NO STATUS\r\n").as_bytes()).await; }
                            "LOGOUT" => { let _ = wr.write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes()).await; break; }
                            _ => { let _ = wr.write_all(format!("{tag} OK\r\n").as_bytes()).await; }
                        }
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("rf_r9_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "acc_r9".into(),
            kind: AccountKind::Imap,
            email: "me@r9.test".into(),
            display_name: "R9".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 25,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@r9.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let _f_in = store.get_or_create_folder(&acct.id, "INBOX", FolderRole::Inbox).unwrap();
        let f_gone = store.get_or_create_folder(&acct.id, "OldDeleted", FolderRole::Custom).unwrap();
        store.update_folder_sync_watermarks(&f_gone.id, Some(42), 10).unwrap();
        store.mark_folder_sync_initialized(&f_gone.id).unwrap();

        let f_saved = store.get_or_create_folder(&acct.id, "OldSavedRef", FolderRole::Custom).unwrap();
        store.update_folder_sync_watermarks(&f_saved.id, Some(43), 10).unwrap();
        store.mark_folder_sync_initialized(&f_saved.id).unwrap();
        store
            .upsert_saved_search(None, "My Search", "invoice", Some(&acct.id), Some(&f_saved.id))
            .unwrap();

        let f_unsynced = store.get_or_create_folder(&acct.id, "OfflineNew", FolderRole::Custom).unwrap();

        let pol = AccountSyncPolicy::default_for_account(&acct.id);
        let mut never = SyncCancelReceiver::never();
        let mut c = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c.read_response().await.unwrap();
        let (mut s, mut caps) = login_and_prepare_session(c, "me@r9.test", "pw", false).await.unwrap();
        let _ = sync_session_imap_with_target(&store, &eml_store, &acct, &mut s, &mut caps, 200, SyncMode::ManualFull, &pol, None, None::<&mut NoReconnect>, None, &mut never).await.unwrap();
        let _ = s.logout().await;

        assert!(store.get_folder(&f_gone.id).unwrap().is_none(), "R9: unreferenced empty synced vanished folder must be removed");
        assert!(store.get_folder(&f_saved.id).unwrap().is_some(), "R9: referenced empty vanished folder must be preserved");
        assert!(store.get_folder(&f_unsynced.id).unwrap().is_some(), "R9: unsynced local folder must not be removed by R9");

        srv.abort();
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn hydrate_falls_back_to_full_eml_when_bodystructure_exceeds_depth_limit() {
        let mut deep_bs = String::new();
        for _ in 0..36 {
            deep_bs.push('(');
        }
        deep_bs.push_str(r#"("TEXT" "PLAIN" ("CHARSET" "utf-8") NIL NIL "7BIT" 24 1)"#);
        for _ in 0..36 {
            deep_bs.push_str(r#" "MIXED" NIL NIL NIL)"#);
        }

        let raw_eml = b"From: sender@example.test\r\n\
To: me@example.test\r\n\
Subject: Deeply Nested Message\r\n\
Date: Mon, 01 Jan 2024 10:00:00 +0000\r\n\
Message-ID: <deep-bs-1@example.test>\r\n\
Content-Type: text/plain; charset=utf-8\r\n\r\n\
Full fallback body text.\r\n"
            .to_vec();

        let state = Arc::new(Mutex::new(MockInboxState {
            uid_validity: 500,
            msgs: vec![MockMsg {
                uid: 7,
                seen: false,
                flagged: false,
                raw: raw_eml,
            }],
            bodystructure_by_uid: HashMap::from([(7, deep_bs)]),
            ..MockInboxState::default()
        }));
        let addr = spawn_stateful_sync_server(state).await;

        let dir = std::env::temp_dir().join(format!("rf_deep_bs_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_deep_bs".into(),
            kind: AccountKind::Imap,
            email: "me@example.test".into(),
            display_name: "Me".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: addr.port(),
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 25,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@example.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let mut pol = AccountSyncPolicy::default_for_account(&acct.id);
        pol.download_scope = SyncDownloadScope::HeadersOnly;

        // 1. Sync headers_only first so the message is stored in HeadersOnly state.
        let mut c1 = Client::new(TcpStream::connect(addr).await.unwrap());
        let _ = c1.read_response().await.unwrap();
        let (mut s1, mut caps1) = login_and_prepare_session(c1, "me@example.test", "pw", false)
            .await
            .unwrap();
        let mut never = SyncCancelReceiver::never();
        let _ = sync_session_imap_with_target(
            &store,
            &eml_store,
            &acct,
            &mut s1,
            &mut caps1,
            200,
            SyncMode::ManualFull,
            &pol,
            None,
            None::<&mut NoReconnect>,
            None,
            &mut never,
        )
        .await
        .unwrap();

        let inbox = store
            .find_folder_by_role(&acct.id, FolderRole::Inbox)
            .unwrap()
            .unwrap();
        let hdrs = store.list_folder_messages(&inbox.id, 10, 0).unwrap();
        assert_eq!(hdrs.len(), 1);
        let det_hdr = store.get_message_detail(&hdrs[0].id).unwrap().unwrap();
        assert_eq!(det_hdr.header.sync_state, MessageSyncState::HeadersOnly);

        // 2. Hydrate with download_full=false: exceeding BODYSTRUCTURE depth limit must
        //    gracefully fall back to full BODY.PEEK[] download so the message is still readable.
        let hydrated = hydrate_message_on_session(
            &store,
            &eml_store,
            &acct,
            &mut s1,
            &det_hdr,
            &inbox,
            &pol,
            false,
        )
        .await
        .expect("deep BODYSTRUCTURE must degrade gracefully to full download");
        let _ = s1.logout().await;

        assert_eq!(hydrated.header.sync_state, MessageSyncState::Full);
        assert!(hydrated.text_body.contains("Full fallback body text."));
        assert!(
            eml_store
                .resolve_rel_path(&hydrated.header.eml_rel_path)
                .unwrap()
                .is_file()
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

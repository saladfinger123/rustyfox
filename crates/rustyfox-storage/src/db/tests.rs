use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    filters::{FilterAction, FilterCondition, FilterField, FilterMatchMode, FilterOp, FilterRule},
    model::{
        Account, AccountKind, AccountSyncPolicy, AttachmentMeta, Contact, Draft, DraftAttachmentMeta,
        Folder, FolderRole, MessageDetail, MessageHeader, MessageSortBy, MessageSyncState,
        RetentionPolicy, Signature, SyncDownloadScope, SyncTimeWindow, TlsMode,
    },
};
use uuid::Uuid;

use super::*;
use crate::EmlStore;

    fn seed_store() -> StorageStore {
        let store = StorageStore::open_in_memory().expect("open in-memory db");
        store
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "alice@qq.com".into(),
                display_name: "Alice".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "alice@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .expect("upsert account");
        store
            .upsert_folder(&Folder {
                id: "fld_inbox".into(),
                account_id: "acc1".into(),
                imap_name: "INBOX".into(),
                display_name: "收件箱".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 10,
                unread_count: 2,
            })
            .expect("upsert folder");

        let msgs = vec![
            MessageDetail {
                header: MessageHeader {
                    id: "m1".into(),
                    account_id: "acc1".into(),
                    folder_id: "fld_inbox".into(),
                    imap_uid: Some(1),
                    rfc_message_id: Some("<m1@qq.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_m1".into(),
                    subject: "2026年Q3增值税专用发票确认".into(),
                    from_name: Some("财务部".into()),
                    from_addr: "finance@partner.cn".into(),
                    to_addrs: "alice@qq.com".into(),
                    cc_addrs: "".into(),
                    date_ts: 1_782_000_000,
                    snippet: "请查收附件中的增值税发票与采购合同".into(),
                    is_read: false,
                    is_starred: true,
                    has_attachment: true,
                    size_bytes: 24_000,
                    eml_rel_path: "Mail/acc1/INBOX/2026-06/1782000000_m1.eml".into(),
                    content_sha256: "sha_m1".into(),
                    sync_state: rustyfox_core::model::MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "你好，请核对 2026预算 以及增值税发票金额。".into(),
                html_body: None,
                attachments: vec![AttachmentMeta {
                    id: "a1".into(),
                    message_id: "m1".into(),
                    filename: "2026预算清单.xlsx".into(),
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into(),
                    size_bytes: 18_000,
                    content_id: None,
                    part_index: 0,
                    imap_section: None,
                    is_cached: true,
                    is_inline: false,
                }],
            },
            MessageDetail {
                header: MessageHeader {
                    id: "m2".into(),
                    account_id: "acc1".into(),
                    folder_id: "fld_inbox".into(),
                    imap_uid: None, // Offline imported message coexisting in same folder
                    rfc_message_id: Some("<m2@163.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_m2".into(),
                    subject: "ARM64 Rust 客户端架构评审".into(),
                    from_name: Some("王工".into()),
                    from_addr: "wang@163.com".into(),
                    to_addrs: "alice@qq.com".into(),
                    cc_addrs: "".into(),
                    date_ts: 1_782_100_000,
                    snippet: "讨论 RustyFox 的 IMAP IDLE 与 MCP 并发设计".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 5_200,
                    eml_rel_path: "Mail/acc1/INBOX/2026-06/1782100000_m2.eml".into(),
                    content_sha256: "sha_m2".into(),
                    sync_state: rustyfox_core::model::MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "RustyFox 在 Windows ARM64 原生运行良好，待确认 163 邮箱 ID 握手。".into(),
                html_body: None,
                attachments: vec![],
            },
        ];

        for m in msgs {
            store.insert_message(&m).expect("insert msg");
        }
        store
    }

    #[test]
    fn searches_1_char_2_char_3plus_char_cjk_and_mixed_queries() {
        let store = seed_store();

        assert_eq!(store.search_messages("税", 20).expect("1-char").len(), 1);
        assert_eq!(store.search_messages("发票", 20).expect("2-char").len(), 1);
        assert_eq!(store.search_messages("增值税", 20).expect("3-char").len(), 1);
        assert_eq!(
            store
                .search_messages("has:attachment is:unread 2026预算 发票", 20)
                .expect("mixed")
                .len(),
            1
        );
        assert_eq!(
            store
                .search_messages("from:163.com ARM64 握手", 20)
                .expect("latin+cjk")
                .len(),
            1
        );
        let neg = store.search_messages("-发票", 20).expect("neg");
        assert_eq!(neg.len(), 1);
        assert_eq!(neg[0].id, "m2");
    }

    #[test]
    fn allows_multiple_null_imap_uids_in_same_folder() {
        let store = seed_store();
        let m3 = MessageDetail {
            header: MessageHeader {
                id: "m3".into(),
                account_id: "acc1".into(),
                folder_id: "fld_inbox".into(),
                imap_uid: None,
                rfc_message_id: Some("<m3@local>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_m3".into(),
                subject: "离线导入第二封".into(),
                from_name: None,
                from_addr: "archive@local".into(),
                to_addrs: "alice@qq.com".into(),
                cc_addrs: "".into(),
                date_ts: 1_782_200_000,
                snippet: "测试多封 NULL imap_uid 共存".into(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 100,
                eml_rel_path: "Mail/acc1/INBOX/2026-06/1782200000_m3.eml".into(),
                content_sha256: "sha_m3".into(),
                sync_state: rustyfox_core::model::MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "测试多封 NULL imap_uid 共存".into(),
            html_body: None,
            attachments: vec![],
        };
        store.insert_message(&m3).expect("insert second null uid");
        assert_eq!(store.search_messages("离线导入", 10).expect("q").len(), 1);
    }

    #[test]
    fn counts_mcp_sends_in_rolling_window() {
        let store = seed_store();
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: 1000,
                transport: "stdio",
                tool_name: "send_email",
                account_id: Some("acc1"),
                args_digest: "d1",
                allowed: true,
                outcome: "ok",
                detail: "",
            })
            .expect("audit 1");
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: 2000,
                transport: "http",
                tool_name: "reply_email",
                account_id: Some("acc1"),
                args_digest: "d2",
                allowed: true,
                outcome: "ok",
                detail: "",
            })
            .expect("audit 2");
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: 2100,
                transport: "stdio",
                tool_name: "send_email",
                account_id: Some("acc1"),
                args_digest: "d3",
                allowed: false,
                outcome: "denied",
                detail: "",
            })
            .expect("audit 3");
        assert_eq!(store.count_recent_mcp_sends(1500).expect("window"), 1);
        assert_eq!(store.count_recent_mcp_sends(500).expect("window"), 2);
    }

    #[test]
    fn labels_and_filters_crud_dry_run_and_apply() {
        use rustyfox_core::filters::{FilterAction, FilterCondition, FilterField, FilterMatchMode, FilterOp, FilterRule};

        let store = seed_store();
        let lbl = store.upsert_label(None, "财务", "#d97706").expect("upsert label");
        assert_eq!(lbl.color, "#d97706");

        let rule = FilterRule {
            id: "flt_1".into(),
            name: "发票自动归类".into(),
            enabled: true,
            priority: 10,
            match_mode: FilterMatchMode::All,
            account_id: None,
            conditions: vec![FilterCondition {
                field: FilterField::Subject,
                op: FilterOp::Contains,
                value: "发票".into(),
            }],
            actions: vec![
                FilterAction::AddLabel { label_name: "财务".into() },
                FilterAction::Star,
            ],
            stop_processing: true,
            created_at: 100,
            updated_at: 100,
        };
        store.upsert_filter(&rule).expect("upsert filter");
        assert_eq!(store.list_filters().expect("list filters").len(), 1);

        // Dry run previews hit without mutating DB
        let dry = store
            .run_filters_on_folder("fld_inbox", None, true)
            .expect("dry run");
        assert!(dry.dry_run);
        assert_eq!(dry.matched, 1);
        assert_eq!(store.list_labels_with_counts().expect("counts")[0].total_count, 0);

        // Real execution applies label + star
        let real = store
            .run_filters_on_folder("fld_inbox", None, false)
            .expect("real run");
        assert!(!real.dry_run);
        assert_eq!(real.matched, 1);
        let counts = store.list_labels_with_counts().expect("counts after");
        assert_eq!(counts[0].total_count, 1);
        assert_eq!(store.search_messages("label:财务", 10).expect("label search").len(), 1);

        // Delete label cleans up message_labels via cascade
        assert!(store.delete_label(&lbl.id).expect("del label"));
        assert!(store.list_labels_with_counts().expect("empty labels").is_empty());
    }

    #[test]
    fn reserves_send_slot_atomically_and_updates_outcome() {
        let store = seed_store();
        let rec = McpAuditRecord {
            ts: 2000,
            transport: "stdio",
            tool_name: "send_email",
            account_id: Some("acc1"),
            args_digest: "d1",
            allowed: true,
            outcome: "pending",
            detail: "sending",
        };
        let r1 = store
            .reserve_mcp_send_slot(1000, 1, &rec)
            .expect("reserve 1");
        let audit_id = match r1 {
            SendSlotReservation::Reserved { audit_id } => audit_id,
            other => panic!("expected Reserved, got {other:?}"),
        };

        let r2 = store
            .reserve_mcp_send_slot(1000, 1, &rec)
            .expect("reserve 2");
        assert_eq!(r2, SendSlotReservation::RateLimited { recent_sends: 1 });

        store
            .update_mcp_audit_outcome(audit_id, false, "smtp_error", "timeout")
            .expect("mark smtp_error");
        let r3 = store
            .reserve_mcp_send_slot(1000, 1, &rec)
            .expect("reserve 3 after error");
        assert!(matches!(r3, SendSlotReservation::Reserved { .. }));
    }

    #[test]
    fn moves_and_deletes_eml_ssot_consistently_with_rebuild_index() {
        use crate::mbox::rebuild_index;
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};

        let dir = std::env::temp_dir().join(format!("rustyfox_ssot_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        store
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "a@qq.com".into(),
                display_name: "A".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "a@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .unwrap();
        let inbox = store.get_or_create_folder("acc1", "INBOX", FolderRole::Inbox).unwrap();
        let mut archive = store.get_or_create_folder("acc1", "Archive", FolderRole::Archive).unwrap();
        archive.display_name = "Archive".into();
        store.upsert_folder(&archive).unwrap();

        let raw1 = b"From: x@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <ssot1@qq.com>\r\nSubject: KeepMoved\r\nDate: Fri, 20 Dec 2026 08:00:00 +0000\r\n\r\nBody1\r\n";
        let (rel1, sha1) = eml_store.write_eml("acc1", "INBOX", 1_797_753_600, "m1", raw1).unwrap();
        let d1 = parse_eml_bytes(
            raw1,
            ParseEmlParams {
                id: "m1".into(),
                account_id: "acc1",
                folder_id: &inbox.id,
                imap_uid: Some(10),
                eml_rel_path: rel1.clone(),
                content_sha256: sha1,
                is_read: true,
                is_starred: false,
            },
        );
        store.insert_message(&d1).unwrap();

        let raw2 = b"From: y@qq.com\r\nTo: a@qq.com\r\nMessage-ID: <ssot2@qq.com>\r\nSubject: DeleteForever\r\nDate: Fri, 20 Dec 2026 09:00:00 +0000\r\n\r\nBody2\r\n";
        let (rel2, sha2) = eml_store.write_eml("acc1", "INBOX", 1_797_757_200, "m2", raw2).unwrap();
        let d2 = parse_eml_bytes(
            raw2,
            ParseEmlParams {
                id: "m2".into(),
                account_id: "acc1",
                folder_id: &inbox.id,
                imap_uid: Some(11),
                eml_rel_path: rel2.clone(),
                content_sha256: sha2,
                is_read: true,
                is_starred: false,
            },
        );
        store.insert_message(&d2).unwrap();

        // Move m1 -> Archive: old .eml gone, new .eml exists in Archive tree, imap_uid cleared
        assert!(store.move_message_to_folder("m1", &archive.id).unwrap());
        let moved_d1 = store.get_message_detail("m1").unwrap().unwrap();
        assert_eq!(moved_d1.header.folder_id, archive.id);
        assert!(moved_d1.header.imap_uid.is_none());
        assert_ne!(moved_d1.header.eml_rel_path, rel1);
        assert!(!eml_store.resolve_rel_path(&rel1).unwrap().exists());
        assert!(eml_store.resolve_rel_path(&moved_d1.header.eml_rel_path).unwrap().is_file());

        // Permanently delete m2: .eml removed from disk
        assert!(store.delete_message_permanently("m2").unwrap());
        assert!(!eml_store.resolve_rel_path(&rel2).unwrap().exists());

        // Rebuild index from disk SSOT: only m1 survives and lands in Archive
        drop(store);
        std::fs::remove_file(&db_path).unwrap();
        let fresh = StorageStore::open_file(&db_path).unwrap();
        fresh
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "a@qq.com".into(),
                display_name: "A".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "a@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .unwrap();
        let rebuilt = rebuild_index(&fresh, &eml_store, 100).unwrap();
        assert_eq!(rebuilt.imported, 1);
        let hits = fresh.search_messages("KeepMoved", 10).unwrap();
        assert_eq!(hits.len(), 1);
        let rebuilt_folder = fresh.get_folder(&hits[0].folder_id).unwrap().unwrap();
        assert_eq!(rebuilt_folder.role, FolderRole::Archive);
        assert!(fresh.search_messages("DeleteForever", 10).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aggregates_reply_threads_and_paginates_search() {
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};

        let store = seed_store();
        let root_raw = b"From: alice@qq.com\r\nTo: bob@163.com\r\nMessage-ID: <root@qq.com>\r\nSubject: Q4 Budget\r\nDate: Fri, 20 Dec 2026 08:00:00 +0000\r\n\r\nInitial\r\n";
        let reply_raw = b"From: bob@163.com\r\nTo: alice@qq.com\r\nMessage-ID: <rep1@163.com>\r\nIn-Reply-To: <root@qq.com>\r\nReferences: <root@qq.com>\r\nSubject: Re: Q4 Budget\r\nDate: Fri, 20 Dec 2026 09:00:00 +0000\r\n\r\nReply 1\r\n";
        let subj_raw = b"From: carol@qq.com\r\nTo: alice@qq.com\r\nMessage-ID: <rep2@qq.com>\r\nSubject: =?UTF-8?B?5Zue5aSN77yaUTQgQnVkZ2V0?=\r\nDate: Fri, 20 Dec 2026 10:00:00 +0000\r\n\r\nReply 2\r\n";

        for (id, raw, ts) in [("tr_1", root_raw.as_slice(), 100), ("tr_2", reply_raw.as_slice(), 200), ("tr_3", subj_raw.as_slice(), 300)] {
            let mut d = parse_eml_bytes(
                raw,
                ParseEmlParams {
                    id: id.into(),
                    account_id: "acc1",
                    folder_id: "fld_inbox",
                    imap_uid: None,
                    eml_rel_path: format!("Mail/acc1/INBOX/2026-12/{ts}_{id}.eml"),
                    content_sha256: id.into(),
                    is_read: true,
                    is_starred: false,
                },
            );
            d.header.date_ts = ts;
            store.insert_message(&d).unwrap();
        }

        let m1 = store.get_message_detail("tr_1").unwrap().unwrap();
        let m2 = store.get_message_detail("tr_2").unwrap().unwrap();
        let m3 = store.get_message_detail("tr_3").unwrap().unwrap();
        assert_eq!(m1.header.thread_id, m2.header.thread_id);
        assert_eq!(m1.header.thread_id, m3.header.thread_id);
        assert_eq!(store.get_thread_messages(&m1.header.thread_id).unwrap().len(), 3);

        let (p1, total) = store.search_messages_page("Budget", Some("acc1"), Some("fld_inbox"), 2, 0).unwrap();
        assert_eq!(total, 3);
        assert_eq!(p1.len(), 2);
        let (p2, total2) = store.search_messages_page("Budget", Some("acc1"), Some("fld_inbox"), 2, 2).unwrap();
        assert_eq!(total2, 3);
        assert_eq!(p2.len(), 1);
    }

    #[test]
    fn account_and_folder_lifecycle_preserves_ssot_through_rebuild_index() {
        use crate::rebuild_index;
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};
        use uuid::Uuid;

        let dir = std::env::temp_dir().join(format!("rustyfox_m1b_life_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct1 = Account {
            id: "acc1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "Alice".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        let acct2 = Account::new_local_archive("acc2", "Archive2");
        store.upsert_account(&acct1).unwrap();
        store.upsert_account(&acct2).unwrap();

        let mut custom_fld = store.get_or_create_folder("acc1", "Projects", FolderRole::Custom).unwrap();
        custom_fld.display_name = "项目旧名".into();
        store.upsert_folder(&custom_fld).unwrap();

        let mut trash_fld = store.get_or_create_folder("acc1", "Trash", FolderRole::Trash).unwrap();
        trash_fld.display_name = "已删除".into();
        store.upsert_folder(&trash_fld).unwrap();

        let mut del_fld = store.get_or_create_folder("acc1", "Temp", FolderRole::Custom).unwrap();
        del_fld.display_name = "临时目录".into();
        store.upsert_folder(&del_fld).unwrap();

        let raw_keep = b"From: x@qq.com\r\nTo: a@qq.com\r\nSubject: RenameKeep\r\n\r\nBody keep\r\n";
        let (rel1, sha1) = eml_store.write_eml("acc1", "项目旧名", 1_700_000_000, "m_keep", raw_keep).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_keep,
                ParseEmlParams {
                    id: "m_keep".into(),
                    account_id: "acc1",
                    folder_id: &custom_fld.id,
                    imap_uid: Some(11),
                    eml_rel_path: rel1.clone(),
                    content_sha256: sha1,
                    is_read: false,
                    is_starred: false,
                },
            ))
            .unwrap();

        let raw_trash = b"From: x@qq.com\r\nTo: a@qq.com\r\nSubject: TrashGone\r\n\r\nBody trash\r\n";
        let (rel2, sha2) = eml_store.write_eml("acc1", "已删除", 1_700_000_001, "m_trash", raw_trash).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_trash,
                ParseEmlParams {
                    id: "m_trash".into(),
                    account_id: "acc1",
                    folder_id: &trash_fld.id,
                    imap_uid: Some(12),
                    eml_rel_path: rel2.clone(),
                    content_sha256: sha2,
                    is_read: false,
                    is_starred: false,
                },
            ))
            .unwrap();

        let raw_del = b"From: x@qq.com\r\nTo: a@qq.com\r\nSubject: FolderGone\r\n\r\nBody temp\r\n";
        let (rel3, sha3) = eml_store.write_eml("acc1", "临时目录", 1_700_000_002, "m_del", raw_del).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_del,
                ParseEmlParams {
                    id: "m_del".into(),
                    account_id: "acc1",
                    folder_id: &del_fld.id,
                    imap_uid: Some(13),
                    eml_rel_path: rel3.clone(),
                    content_sha256: sha3,
                    is_read: false,
                    is_starred: false,
                },
            ))
            .unwrap();

        // 1. mark_folder_all_read
        let (marked, unread_uids) = store.mark_folder_all_read(&custom_fld.id).unwrap();
        assert_eq!(marked, 1);
        assert_eq!(unread_uids, vec![11]);
        assert!(store.get_message_detail("m_keep").unwrap().unwrap().header.is_read);

        // 2. rename_folder moves .eml on disk & updates eml_rel_path
        let renamed = store.rename_folder(&custom_fld.id, "ProjectsNew", "项目新名").unwrap();
        assert_eq!(renamed.display_name, "项目新名");
        let after_rename = store.get_message_detail("m_keep").unwrap().unwrap();
        assert!(after_rename.header.eml_rel_path.contains("项目新名"));
        assert!(!eml_store.resolve_rel_path(&rel1).unwrap().exists());
        assert!(eml_store.resolve_rel_path(&after_rename.header.eml_rel_path).unwrap().is_file());

        // 3. empty_trash_folder rejects custom folder, succeeds on Trash & removes .eml
        assert!(store.empty_trash_folder(&custom_fld.id).is_err());
        let (emptied, trash_uids) = store.empty_trash_folder(&trash_fld.id).unwrap();
        assert_eq!(emptied, 1);
        assert_eq!(trash_uids, vec![12]);
        assert!(!eml_store.resolve_rel_path(&rel2).unwrap().exists());

        // 4. delete_folder deletes SQLite + FTS + .eml
        let del_count = store.delete_folder(&del_fld.id).unwrap();
        assert_eq!(del_count, 1);
        assert!(!eml_store.resolve_rel_path(&rel3).unwrap().exists());
        assert!(store.search_messages("FolderGone", 10).unwrap().is_empty());

        // 5. rebuild_index sees ONLY m_keep under 项目新名, no resurrection
        let fresh_db = dir.join("rebuilt.db");
        let fresh = StorageStore::open_file(&fresh_db).unwrap();
        let stats = rebuild_index(&fresh, &eml_store, 100).unwrap();
        assert_eq!(stats.imported, 1);
        assert_eq!(fresh.search_messages("RenameKeep", 10).unwrap().len(), 1);
        assert!(fresh.search_messages("TrashGone", 10).unwrap().is_empty());
        assert!(fresh.search_messages("FolderGone", 10).unwrap().is_empty());
        let rebuilt_folders = fresh.list_folders("acc1").unwrap();
        assert_eq!(rebuilt_folders.len(), 1);
        assert_eq!(rebuilt_folders[0].display_name, "项目新名");
        drop(fresh);

        // 6. delete_account: delete_local_emls=false keeps Mail/acc1; true deletes Mail/acc2
        let raw_a2 = b"From: b@qq.com\r\nTo: c@qq.com\r\nSubject: Acc2Msg\r\n\r\nBody2\r\n";
        let (rel_a2, sha_a2) = eml_store.write_eml("acc2", "INBOX", 1_700_000_003, "m_a2", raw_a2).unwrap();
        let a2_fld = store.get_or_create_folder("acc2", "INBOX", FolderRole::Inbox).unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_a2,
                ParseEmlParams {
                    id: "m_a2".into(),
                    account_id: "acc2",
                    folder_id: &a2_fld.id,
                    imap_uid: None,
                    eml_rel_path: rel_a2.clone(),
                    content_sha256: sha_a2,
                    is_read: true,
                    is_starred: false,
                },
            ))
            .unwrap();

        assert!(store.delete_account("acc1", false).unwrap());
        assert!(store.get_account("acc1").unwrap().is_none());
        assert!(eml_store.resolve_rel_path(&after_rename.header.eml_rel_path).unwrap().is_file());

        assert!(store.delete_account("acc2", true).unwrap());
        assert!(store.get_account("acc2").unwrap().is_none());
        assert!(!eml_store.mail_root().join("acc2").exists());
        assert!(store.search_messages("Acc2Msg", 10).unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn signatures_contacts_suggestions_and_draft_attachments_work_end_to_end() {
        use rustyfox_core::eml::{ParseEmlParams, parse_eml_bytes};
        use rustyfox_core::vcard::parse_vcard;
        use uuid::Uuid;

        let dir = std::env::temp_dir().join(format!("rustyfox_m2_db_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_m2".into(),
            kind: AccountKind::Imap,
            email: "me@qq.com".into(),
            display_name: "Me".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "me@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // 1. Named signatures + exclusive defaults per account
        let s1 = store
            .upsert_signature(&Signature {
                id: String::new(),
                name: "正式商务".into(),
                account_id: Some("acc_m2".into()),
                html_body: "<p><b>Me</b> | RustyFox</p>".into(),
                text_body: "Me | RustyFox".into(),
                is_default_new: true,
                is_default_reply: false,
                include_separator: false,
                updated_at: 0,
            })
            .unwrap();
        let s2 = store
            .upsert_signature(&Signature {
                id: String::new(),
                name: "回复简洁".into(),
                account_id: Some("acc_m2".into()),
                html_body: "<p>Best, Me</p>".into(),
                text_body: "Best, Me".into(),
                is_default_new: false,
                is_default_reply: true,
                include_separator: true,
                updated_at: 0,
            })
            .unwrap();
        store
            .set_default_signature(Some("acc_m2"), "new", Some(&s2.id))
            .unwrap();
        let sigs = store.list_signatures().unwrap();
        assert_eq!(sigs.len(), 2);
        assert!(!sigs.iter().find(|s| s.id == s1.id).unwrap().is_default_new);
        assert!(sigs.iter().find(|s| s.id == s2.id).unwrap().is_default_new);
        assert!(store.delete_signature(&s1.id).unwrap());

        // 2. Contacts vCard import + usage tracking + history merge suggestions
        let vcf = b"BEGIN:VCARD\r\nVERSION:3.0\r\nFN:\xE5\xBC\xA0\xE4\xB8\x89\r\nEMAIL:zhang@partner.cn\r\nCATEGORIES:\xE8\xB4\xA2\xE5\x8A\xA1\r\nEND:VCARD\r\n";
        let (imp, upd) = store.import_contacts_batch(&parse_vcard(vcf)).unwrap();
        assert_eq!((imp, upd), (1, 0));
        store
            .record_contact_usage(&["张三 <zhang@partner.cn>".into(), "bob@163.com".into()])
            .unwrap();

        let inbox = store
            .get_or_create_folder("acc_m2", "INBOX", FolderRole::Inbox)
            .unwrap();
        let raw_msg = b"From: Carol <carol@example.com>\r\nTo: me@qq.com\r\nSubject: Hi\r\n\r\nHello\r\n";
        let (rel, sha) = eml_store
            .write_eml("acc_m2", "INBOX", 1_700_000_000, "m_hist", raw_msg)
            .unwrap();
        store
            .insert_message(&parse_eml_bytes(
                raw_msg,
                ParseEmlParams {
                    id: "m_hist".into(),
                    account_id: "acc_m2",
                    folder_id: &inbox.id,
                    imap_uid: Some(1),
                    eml_rel_path: rel,
                    content_sha256: sha,
                    is_read: true,
                    is_starred: false,
                },
            ))
            .unwrap();

        let hist_sug = store.suggest_contacts("carol", 10).unwrap();
        assert_eq!(hist_sug.len(), 1);
        assert_eq!(hist_sug[0].email, "carol@example.com");
        assert!(!hist_sug[0].is_saved_contact);

        let saved_sug = store.suggest_contacts("zhang", 10).unwrap();
        assert_eq!(saved_sug.len(), 1);
        assert!(saved_sug[0].is_saved_contact);
        assert!(saved_sug[0].frequency >= 2);

        // 3. Draft attachments staging + replace cleanup + delete_draft dir cleanup
        let draft = Draft {
            id: "dr_att_1".into(),
            account_id: "acc_m2".into(),
            to_addrs: "bob@163.com".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "With Attachment".into(),
            html_body: "<p>Hi</p>".into(),
            text_body: "Hi".into(),
            in_reply_to: None,
            updated_at: 1_700_000_000,
            followup_delay_secs: None,
            followup_remind_at: None,
        };
        store.save_draft(&draft).unwrap();
        let rel_a = eml_store
            .write_draft_attachment("dr_att_1", "da1", "spec.pdf", b"%PDF-1.4")
            .unwrap();
        let rel_b = eml_store
            .write_draft_attachment("dr_att_1", "da2", "clip.png", b"PNGDATA")
            .unwrap();
        store
            .replace_draft_attachments(
                "dr_att_1",
                &[
                    DraftAttachmentMeta {
                        id: "da1".into(),
                        draft_id: "dr_att_1".into(),
                        filename: "spec.pdf".into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 8,
                        staging_rel_path: rel_a.clone(),
                        content_id: None,
                        is_inline: false,
                    },
                    DraftAttachmentMeta {
                        id: "da2".into(),
                        draft_id: "dr_att_1".into(),
                        filename: "clip.png".into(),
                        content_type: "image/png".into(),
                        size_bytes: 7,
                        staging_rel_path: rel_b.clone(),
                        content_id: Some("cid1@rf".into()),
                        is_inline: true,
                    },
                ],
            )
            .unwrap();
        assert_eq!(store.list_draft_attachments("dr_att_1").unwrap().len(), 2);

        // Removing da1 deletes its staging file while keeping da2
        store
            .replace_draft_attachments(
                "dr_att_1",
                &[DraftAttachmentMeta {
                    id: "da2".into(),
                    draft_id: "dr_att_1".into(),
                    filename: "clip.png".into(),
                    content_type: "image/png".into(),
                    size_bytes: 7,
                    staging_rel_path: rel_b.clone(),
                    content_id: Some("cid1@rf".into()),
                    is_inline: true,
                }],
            )
            .unwrap();
        assert!(!eml_store.resolve_rel_path(&rel_a).unwrap().exists());
        assert!(eml_store.resolve_rel_path(&rel_b).unwrap().is_file());

        // Deleting draft cleans up entire DraftStaging/<draft_id> directory
        assert!(store.delete_draft("dr_att_1").unwrap());
        assert!(!eml_store.draft_staging_root().join("dr_att_1").exists());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn conversation_mode_sorting_attachments_center_and_new_filters_work() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_m3", "M3");
        store.upsert_account(&acct).unwrap();
        let inbox = store
            .get_or_create_folder("acc_m3", "INBOX", FolderRole::Inbox)
            .unwrap();

        let mk_msg = |id: &str,
                      rfc: &str,
                      reply_to: Option<&str>,
                      subject: &str,
                      from_name: &str,
                      from_addr: &str,
                      date_ts: i64,
                      is_read: bool,
                      is_starred: bool,
                      size_bytes: u64,
                      atts: Vec<AttachmentMeta>| MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: "acc_m3".into(),
                folder_id: inbox.id.clone(),
                imap_uid: None,
                rfc_message_id: Some(rfc.into()),
                in_reply_to: reply_to.map(Into::into),
                references: reply_to.map(|r| vec![r.into()]).unwrap_or_default(),
                thread_id: format!("thr_{id}"),
                subject: subject.into(),
                from_name: Some(from_name.into()),
                from_addr: from_addr.into(),
                to_addrs: "me@rustyfox.local".into(),
                cc_addrs: String::new(),
                date_ts,
                snippet: subject.into(),
                is_read,
                is_starred,
                has_attachment: !atts.is_empty(),
                size_bytes,
                eml_rel_path: format!("Mail/acc_m3/INBOX/2026-12/{id}.eml"),
                content_sha256: format!("sha_{id}"),
                sync_state: rustyfox_core::model::MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: format!("body of {subject}"),
            html_body: None,
            attachments: atts,
        };

        store
            .insert_message(&mk_msg(
                "m_a1",
                "<a1@ex.com>",
                None,
                "季度报表核对",
                "Alice",
                "alice@ex.com",
                1_797_700_000,
                true,
                false,
                50 * 1024,
                vec![AttachmentMeta {
                    id: "att_pdf".into(),
                    message_id: "m_a1".into(),
                    filename: "Q4_Report.pdf".into(),
                    content_type: "application/pdf".into(),
                    size_bytes: 200_000,
                    content_id: None,
                    part_index: 0,
                    imap_section: None,
                    is_cached: true,
                    is_inline: false,
                }],
            ))
            .unwrap();
        store
            .insert_message(&mk_msg(
                "m_a2",
                "<a2@ex.com>",
                Some("<a1@ex.com>"),
                "Re: 季度报表核对",
                "Bob",
                "bob@ex.com",
                1_797_700_500,
                false,
                true,
                150 * 1024,
                vec![AttachmentMeta {
                    id: "att_xlsx".into(),
                    message_id: "m_a2".into(),
                    filename: "budget.xlsx".into(),
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into(),
                    size_bytes: 80_000,
                    content_id: None,
                    part_index: 0,
                    imap_section: None,
                    is_cached: true,
                    is_inline: false,
                }],
            ))
            .unwrap();
        store
            .insert_message(&mk_msg(
                "m_b1",
                "<b1@ex.com>",
                None,
                "活动照片分享",
                "Charlie",
                "charlie@ex.com",
                1_797_700_200,
                true,
                false,
                300 * 1024,
                vec![
                    AttachmentMeta {
                        id: "att_png".into(),
                        message_id: "m_b1".into(),
                        filename: "team.png".into(),
                        content_type: "image/png".into(),
                        size_bytes: 500_000,
                        content_id: None,
                        part_index: 0,
                        imap_section: None,
                        is_cached: true,
                        is_inline: false,
                    },
                    AttachmentMeta {
                        id: "att_inline_body".into(),
                        message_id: "m_b1".into(),
                        filename: "image.png".into(),
                        content_type: "image/png".into(),
                        size_bytes: 40_960,
                        content_id: Some("img_body@ex.com".into()),
                        part_index: 1,
                        imap_section: None,
                        is_cached: true,
                        is_inline: true,
                    },
                    AttachmentMeta {
                        id: "att_inline_sig_octet".into(),
                        message_id: "m_b1".into(),
                        filename: "sig.jpg".into(),
                        content_type: "application/octet-stream".into(),
                        size_bytes: 20_000,
                        content_id: Some("sig_banner@ex.com".into()),
                        part_index: 2,
                        imap_section: None,
                        is_cached: true,
                        is_inline: true,
                    },
                    AttachmentMeta {
                        id: "att_doc_with_cid".into(),
                        message_id: "m_b1".into(),
                        filename: "note.pdf".into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 12_000,
                        content_id: Some("doc_part@ex.com".into()),
                        part_index: 3,
                        imap_section: None,
                        is_cached: true,
                        is_inline: false,
                    },
                ],
            ))
            .unwrap();

        // 1. Conversation mode aggregation
        let (threads, total_threads) = store
            .search_threads_page("", Some("acc_m3"), Some(&inbox.id), MessageSortBy::DateDesc, 20, 0)
            .unwrap();
        assert_eq!(total_threads, 2);
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0].latest_message.id, "m_a2");
        assert_eq!(threads[0].thread_count, 2);
        assert_eq!(threads[0].unread_count, 1);
        assert!(threads[0].any_starred);
        assert!(threads[0].has_attachment);
        assert_eq!(threads[0].participants, vec!["Alice", "Bob"]);
        assert_eq!(threads[0].message_ids, vec!["m_a1", "m_a2"]);

        // 2. Sorting by size descending
        let (sorted_size, _) = store
            .search_messages_page_sorted("", Some("acc_m3"), None, MessageSortBy::SizeDesc, 10, 0)
            .unwrap();
        assert_eq!(sorted_size[0].id, "m_b1");
        assert_eq!(sorted_size[1].id, "m_a2");

        // 3. Attachments Center queries (inline CID body/signature images excluded regardless of size)
        let all_atts = store
            .list_attachments_center("", Some("all"), Some("acc_m3"), Some("size_desc"), 20, 0)
            .unwrap();
        assert_eq!(all_atts.total, 4);
        assert_eq!(all_atts.items[0].filename, "team.png");
        let names: Vec<&str> = all_atts.items.iter().map(|i| i.filename.as_str()).collect();
        assert!(names.contains(&"note.pdf"));
        assert!(!names.contains(&"image.png"));
        assert!(!names.contains(&"sig.jpg"));

        let only_img = store
            .list_attachments_center("", Some("image"), Some("acc_m3"), None, 20, 0)
            .unwrap();
        assert_eq!(only_img.total, 1);
        assert_eq!(only_img.items[0].filename, "team.png");

        let only_pdf = store
            .list_attachments_center("", Some("pdf"), Some("acc_m3"), None, 20, 0)
            .unwrap();
        assert_eq!(only_pdf.total, 2);
        assert!(only_pdf.items.iter().any(|i| i.filename == "Q4_Report.pdf"));

        let only_sheet = store
            .list_attachments_center("budget", Some("sheet"), None, None, 20, 0)
            .unwrap();
        assert_eq!(only_sheet.total, 1);
        assert_eq!(only_sheet.items[0].message_id, "m_a2");

        // 4. Filter SizeKb + MarkUnread + MoveToJunk
        use rustyfox_core::filters::{FilterField, FilterOp};
        let rule = FilterRule {
            id: "flt_junk_big".into(),
            name: "大体积标记未读并入垃圾箱".into(),
            enabled: true,
            priority: 1,
            match_mode: FilterMatchMode::All,
            account_id: Some("acc_m3".into()),
            conditions: vec![FilterCondition {
                field: FilterField::SizeKb,
                op: FilterOp::GreaterThan,
                value: "200".into(),
            }],
            actions: vec![FilterAction::MarkUnread, FilterAction::MoveToJunk],
            stop_processing: false,
            created_at: 1,
            updated_at: 1,
        };
        store.upsert_filter(&rule).unwrap();
        let report = store.run_filters_on_folder(&inbox.id, None, false).unwrap();
        assert_eq!(report.matched, 1);
        let updated_b1 = store.get_message_detail("m_b1").unwrap().unwrap();
        assert!(!updated_b1.header.is_read);
        let junk_fld = store.get_folder(&updated_b1.header.folder_id).unwrap().unwrap();
        assert_eq!(junk_fld.role, FolderRole::Junk);
    }

    #[test]
    fn configures_sqlite_performance_and_integrity_pragmas() {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_pragmas_{}",
            uuid::Uuid::new_v4()
        ));
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();

        let fk: i64 = store.conn.query_row("PRAGMA foreign_keys;", [], |r| r.get(0)).unwrap();
        let sync: i64 = store.conn.query_row("PRAGMA synchronous;", [], |r| r.get(0)).unwrap();
        let temp: i64 = store.conn.query_row("PRAGMA temp_store;", [], |r| r.get(0)).unwrap();
        let cache: i64 = store.conn.query_row("PRAGMA cache_size;", [], |r| r.get(0)).unwrap();
        let journal: String = store.conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0)).unwrap();
        let mmap: i64 = store.conn.query_row("PRAGMA mmap_size;", [], |r| r.get(0)).unwrap();

        assert_eq!(fk, 1);
        assert_eq!(sync, 1); // NORMAL
        assert_eq!(temp, 2); // MEMORY
        assert_eq!(cache, -64000);
        assert_eq!(journal.to_lowercase(), "wal");
        assert!(mmap >= 0);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn migrates_v4_database_to_v5_backfilling_norm_subject_and_fts_rowid() {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_v4_v5_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");

        {
            let raw = rusqlite::Connection::open(&db_path).unwrap();
            raw.execute_batch(MIGRATION_0001).unwrap();
            raw.execute_batch(MIGRATION_0002).unwrap();
            raw.execute_batch(MIGRATION_0003).unwrap();
            raw.execute_batch(MIGRATION_0004).unwrap();
            raw.execute_batch("PRAGMA user_version = 4;").unwrap();

            raw.execute(
                "INSERT INTO accounts (id, kind, email, display_name, created_at)
                 VALUES ('acc_v4', 'local_archive', 'archive@local', 'Legacy Archive', 100)",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                 VALUES ('fld_v4', 'acc_v4', 'INBOX', '收件箱', 'inbox')",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO messages (
                    id, account_id, folder_id, thread_id, subject, from_name, from_addr,
                    to_addrs, date_ts, search_norm
                 ) VALUES (
                    'legacy_1', 'acc_v4', 'fld_v4', 'thr_legacy_1',
                    '回复：Re[2]: 季度合同审计', '法务部', 'legal@partner.cn',
                    'alice@qq.com', 1000, '回复：re[2]: 季度合同审计 法务部 增值税税率'
                 )",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO message_bodies (message_id, text_body, html_body)
                 VALUES ('legacy_1', '请确认增值税发票与季度合同审计。', NULL)",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, part_index)
                 VALUES ('att_v4', 'legacy_1', 'budget_audit.pdf', 'application/pdf', 1024, 0)",
                [],
            )
            .unwrap();
            // Intentionally insert unaligned FTS rowid = 999 to verify v5 re-alignment.
            raw.execute(
                "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names)
                 VALUES (999, 'legacy_1', 'old stale', 'legal@partner.cn', 'alice@qq.com', 'old text', '')",
                [],
            )
            .unwrap();
        }

        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store.conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

        let (norm_subj, msg_rowid): (String, i64) = store
            .conn
            .query_row(
                "SELECT norm_subject, rowid FROM messages WHERE id = 'legacy_1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(norm_subj, "季度合同审计");

        let fts_rowid: i64 = store
            .conn
            .query_row(
                "SELECT rowid FROM messages_fts WHERE message_id = 'legacy_1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fts_rowid, msg_rowid);

        // Both 1-char CJK LIKE fallback and >=3-char FTS5 trigram match migrated row including attachment
        assert_eq!(store.search_messages("税", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("增值税", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("budget_audit.pdf", 10).unwrap().len(), 1);

        // Subject fallback threading hits indexed norm_subject
        let followup = MessageDetail {
            header: MessageHeader {
                id: "legacy_2".into(),
                account_id: "acc_v4".into(),
                folder_id: "fld_v4".into(),
                imap_uid: None,
                rfc_message_id: Some("<leg2@partner.cn>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_should_be_replaced".into(),
                subject: "Fwd: 季度合同审计".into(),
                from_name: None,
                from_addr: "ops@partner.cn".into(),
                to_addrs: "alice@qq.com".into(),
                cc_addrs: "".into(),
                date_ts: 2000,
                snippet: "跟进".into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 500,
                eml_rel_path: "".into(),
                content_sha256: "sha_leg2".into(),
                sync_state: rustyfox_core::model::MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "新的审计批复文件已到达。".into(),
            html_body: None,
            attachments: vec![],
        };
        store.insert_message(&followup).unwrap();
        assert_eq!(
            store.get_message_detail("legacy_2").unwrap().unwrap().header.thread_id,
            "thr_legacy_1"
        );

        // Replacing same message ID updates FTS cleanly without duplicate rows
        let mut updated = followup.clone();
        updated.text_body = "修订后的审计最终结论。".into();
        store.insert_message(&updated).unwrap();
        assert!(store.search_messages("审计批复", 10).unwrap().is_empty());
        assert_eq!(store.search_messages("最终结论", 10).unwrap().len(), 1);

        // Permanent deletion removes aligned FTS row immediately
        assert!(store.delete_message_permanently("legacy_2").unwrap());
        assert!(store.search_messages("最终结论", 10).unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn query_plans_use_v5_threading_and_fts_rowid_indexes() {
        let store = seed_store();
        let explain = |sql: &str, args: &[&str]| -> String {
            let mut stmt = store.conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let lines: Vec<String> = stmt
                .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            lines.join(" | ")
        };

        let plan_irt = explain(
            "SELECT thread_id FROM messages WHERE account_id = ?1 AND in_reply_to = ?2 ORDER BY date_ts ASC LIMIT 1",
            &["acc1", "<x@qq.com>"],
        );
        assert!(
            plan_irt.contains("idx_messages_acct_in_reply_to"),
            "expected idx_messages_acct_in_reply_to in plan: {plan_irt}"
        );
        assert!(!plan_irt.contains("SCAN messages"), "unexpected scan: {plan_irt}");

        let plan_subj = explain(
            "SELECT thread_id FROM messages WHERE account_id = ?1 AND norm_subject = ?2 AND date_ts >= ?3 AND date_ts <= ?4 ORDER BY date_ts DESC LIMIT 1",
            &["acc1", "预算", "1700000000", "1800000000"],
        );
        assert!(
            plan_subj.contains("idx_messages_acct_norm_subject"),
            "expected idx_messages_acct_norm_subject in plan: {plan_subj}"
        );
        assert!(!plan_subj.contains("SCAN messages"), "unexpected scan: {plan_subj}");
        assert!(!plan_subj.contains("TEMP B-TREE"), "unexpected temp b-tree: {plan_subj}");

        let plan_fts = explain(
            "SELECT m.id FROM messages m INNER JOIN messages_fts f ON f.rowid = m.rowid WHERE messages_fts MATCH ?1",
            &["增值税"],
        );
        assert!(
            plan_fts.contains("INTEGER PRIMARY KEY (rowid=?)") || plan_fts.contains("USING INTEGER PRIMARY KEY"),
            "expected direct rowid lookup in plan: {plan_fts}"
        );
        assert!(!plan_fts.contains("SCAN messages"), "unexpected scan: {plan_fts}");

        let plan_att = explain(
            "SELECT id FROM attachments WHERE message_id = ?1 ORDER BY part_index ASC",
            &["m1"],
        );
        assert!(
            plan_att.contains("idx_attachments_message_id"),
            "expected idx_attachments_message_id in plan: {plan_att}"
        );

        let plan_unread = explain(
            "SELECT COUNT(*) FROM messages WHERE folder_id = ?1 AND is_read = 0",
            &["fld_inbox"],
        );
        assert!(
            plan_unread.contains("idx_messages_folder_unread"),
            "expected idx_messages_folder_unread in plan: {plan_unread}"
        );

        let plan_date = explain(
            "SELECT from_addr FROM messages ORDER BY date_ts DESC LIMIT 100",
            &[],
        );
        assert!(
            plan_date.contains("idx_messages_date_desc"),
            "expected idx_messages_date_desc in plan: {plan_date}"
        );

        let plan_rebind = explain(
            "SELECT id FROM messages WHERE folder_id = ?1 AND rfc_message_id = ?2 AND imap_uid IS NULL LIMIT 1",
            &["fld_inbox", "<m1@qq.com>"],
        );
        assert!(
            plan_rebind.contains("idx_messages_folder_msgid"),
            "expected idx_messages_folder_msgid in plan: {plan_rebind}"
        );
    }

    #[test]
    fn insert_message_preserves_labels_and_scoping_queries_filter_accounts() {
        let store = seed_store();
        let existing = store.get_message_detail("m1").unwrap().unwrap();
        store.add_label_to_message("m1", "财务").unwrap();
        assert_eq!(store.get_labels_for_messages(&["m1".to_string()]).unwrap()["m1"].len(), 1);

        // Re-inserting an existing message must NOT wipe message_labels via CASCADE
        let mut updated = existing.clone();
        updated.header.is_read = true;
        store.insert_message(&updated).unwrap();
        let after = store.get_labels_for_messages(&["m1".to_string()]).unwrap();
        assert_eq!(after.get("m1").map(Vec::len), Some(1));

        // Scoped label and search queries must exclude disallowed accounts
        let scoped_empty = store
            .list_labels_with_counts_for_accounts(&["other_acc".to_string()])
            .unwrap();
        assert!(scoped_empty.is_empty());
        let scoped_allowed = store
            .list_labels_with_counts_for_accounts(&["acc1".to_string()])
            .unwrap();
        assert_eq!(scoped_allowed.len(), 1);
        assert_eq!(scoped_allowed[0].name, "财务");

        let hits_other = store
            .search_messages_for_accounts("", &["other_acc".to_string()], 10)
            .unwrap();
        assert!(hits_other.is_empty());
        let hits_acc1 = store
            .search_messages_for_accounts("", &["acc1".to_string()], 10)
            .unwrap();
        assert!(!hits_acc1.is_empty());
    }

    #[test]
    fn resolve_thread_id_enforces_30d_subject_window_and_thread_member_cap() {
        use super::messages_search::{MAX_THREAD_MESSAGES, SUBJECT_THREAD_WINDOW_SECS};

        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_cap", "Cap Test");
        store.upsert_account(&acct).unwrap();
        let fld = store
            .get_or_create_folder("acc_cap", "INBOX", FolderRole::Inbox)
            .unwrap();

        let mk = |id: &str, subj: &str, date_ts: i64, irt: Option<&str>| MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: "acc_cap".into(),
                folder_id: fld.id.clone(),
                imap_uid: None,
                rfc_message_id: Some(format!("<{id}@cap.local>")),
                in_reply_to: irt.map(Into::into),
                references: irt.map(|r| vec![r.into()]).unwrap_or_default(),
                thread_id: format!("thr_{id}"),
                subject: subj.into(),
                from_name: None,
                from_addr: "ci@cap.local".into(),
                to_addrs: "me@cap.local".into(),
                cc_addrs: String::new(),
                date_ts,
                snippet: String::new(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 512,
                eml_rel_path: format!("Mail/acc_cap/INBOX/2026-12/{id}.eml"),
                content_sha256: format!("sha_{id}"),
                sync_state: rustyfox_core::model::MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "body".into(),
            html_body: None,
            attachments: vec![],
        };

        // 1. Same normalized subject within 30 days merges; outside 30 days or date_ts==0 splits.
        let t0 = 1_790_000_000i64;
        store.insert_message(&mk("s1", "Daily CI Report", t0, None)).unwrap();
        store
            .insert_message(&mk("s2", "Re: Daily CI Report", t0 + 10 * 86_400, None))
            .unwrap();
        store
            .insert_message(&mk(
                "s3",
                "Daily CI Report",
                t0 + SUBJECT_THREAD_WINDOW_SECS + 11 * 86_400,
                None,
            ))
            .unwrap();
        store.insert_message(&mk("s4", "Daily CI Report", 0, None)).unwrap();

        let d1 = store.get_message_detail("s1").unwrap().unwrap();
        let d2 = store.get_message_detail("s2").unwrap().unwrap();
        let d3 = store.get_message_detail("s3").unwrap().unwrap();
        let d4 = store.get_message_detail("s4").unwrap().unwrap();
        assert_eq!(d2.header.thread_id, d1.header.thread_id);
        assert_ne!(d3.header.thread_id, d1.header.thread_id);
        assert_ne!(d4.header.thread_id, d1.header.thread_id);

        // 2. Thread stops accepting members once it hits MAX_THREAD_MESSAGES (100).
        store.begin_tx().unwrap();
        store
            .insert_message(&mk("cap_0", "Chain Root", t0, None))
            .unwrap();
        for i in 1..MAX_THREAD_MESSAGES {
            store
                .insert_message(&mk(
                    &format!("cap_{i}"),
                    "Re: Chain Root",
                    t0 + i as i64,
                    Some("<cap_0@cap.local>"),
                ))
                .unwrap();
        }
        store
            .insert_message(&mk(
                "cap_overflow",
                "Re: Chain Root",
                t0 + MAX_THREAD_MESSAGES as i64,
                Some("<cap_0@cap.local>"),
            ))
            .unwrap();
        store.commit_tx().unwrap();

        let root = store.get_message_detail("cap_0").unwrap().unwrap();
        let overflow = store.get_message_detail("cap_overflow").unwrap().unwrap();
        assert_eq!(
            store.list_thread_headers(&root.header.thread_id).unwrap().len(),
            MAX_THREAD_MESSAGES
        );
        assert_ne!(overflow.header.thread_id, root.header.thread_id);
    }

    #[test]
    fn cross_account_filter_move_is_blocked_and_manual_run_enqueues_imap_op() {
        let dir = std::env::temp_dir().join(format!("rf_flt_guard_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let acct1 = Account {
            id: "acc_imap_1".into(),
            kind: AccountKind::Imap,
            email: "a@qq.com".into(),
            display_name: "A".into(),
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "a@qq.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        let acct2 = Account::new_local_archive("acc_local_2", "Archive2");
        store.upsert_account(&acct1).unwrap();
        store.upsert_account(&acct2).unwrap();

        let f1 = store.get_or_create_folder("acc_imap_1", "INBOX", FolderRole::Inbox).unwrap();
        let f2 = store.get_or_create_folder("acc_local_2", "Target2", FolderRole::Custom).unwrap();
        let f1_arch = store.get_or_create_folder("acc_imap_1", "Archive", FolderRole::Archive).unwrap();

        let raw = b"From: x@example.com\r\nSubject: Invoice 2026\r\n\r\nHi";
        let (rel, sha) = eml_store.write_eml("acc_imap_1", "INBOX", 1_790_000_000, "m_flt1", raw).unwrap();
        let msg = parse_eml_bytes(
            raw,
            ParseEmlParams {
                id: "m_flt1".into(),
                account_id: "acc_imap_1",
                folder_id: &f1.id,
                imap_uid: Some(42),
                eml_rel_path: rel,
                content_sha256: sha,
                is_read: false,
                is_starred: false,
            },
        );
        store.insert_message(&msg).unwrap();

        // Account-scoped filter pointing to another account's folder is rejected.
        let bad_rule = FilterRule {
            id: "flt_bad".into(),
            account_id: Some("acc_imap_1".into()),
            name: "Bad".into(),
            enabled: true,
            priority: 1,
            match_mode: FilterMatchMode::All,
            conditions: vec![FilterCondition {
                field: FilterField::Subject,
                op: FilterOp::Contains,
                value: "Invoice".into(),
            }],
            actions: vec![FilterAction::MoveToFolder { folder_id: f2.id.clone() }],
            stop_processing: true,
            created_at: 0,
            updated_at: 0,
        };
        assert!(store.upsert_filter(&bad_rule).is_err());

        // Global rule pointing to another account's folder must not move m_flt1 across accounts.
        let global_cross = FilterRule {
            id: "flt_global_cross".into(),
            account_id: None,
            ..bad_rule
        };
        store.upsert_filter(&global_cross).unwrap();
        let _ = store.run_filters_on_folder(&f1.id, None, false).unwrap();
        assert_eq!(store.get_message_detail("m_flt1").unwrap().unwrap().header.folder_id, f1.id);
        let _ = store.delete_filter("flt_global_cross");

        // Same-account manual filter run enqueues IMAP writeback ops.
        let good_rule = FilterRule {
            id: "flt_good".into(),
            account_id: Some("acc_imap_1".into()),
            name: "Good".into(),
            enabled: true,
            priority: 1,
            match_mode: FilterMatchMode::All,
            conditions: vec![FilterCondition {
                field: FilterField::Subject,
                op: FilterOp::Contains,
                value: "Invoice".into(),
            }],
            actions: vec![FilterAction::MarkRead, FilterAction::MoveToFolder { folder_id: f1_arch.id.clone() }],
            stop_processing: true,
            created_at: 0,
            updated_at: 0,
        };
        store.upsert_filter(&good_rule).unwrap();
        let rep = store.run_filters_on_folder(&f1.id, None, false).unwrap();
        assert_eq!(rep.matched, 1);
        assert_eq!(store.get_message_detail("m_flt1").unwrap().unwrap().header.folder_id, f1_arch.id);
        let ops = store.list_pending_imap_ops("acc_imap_1").unwrap();
        assert_eq!(ops.len(), 2);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn p2_contact_email_update_signature_scope_and_thread_page_isolation() {
        let dir = std::env::temp_dir().join(format!("rf_p2_db_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();

        let a1 = Account::new_local_archive("acc_p2_1", "Acc1");
        let a2 = Account::new_local_archive("acc_p2_2", "Acc2");
        store.upsert_account(&a1).unwrap();
        store.upsert_account(&a2).unwrap();
        let f1 = store.get_or_create_folder("acc_p2_1", "INBOX", FolderRole::Inbox).unwrap();
        let f2 = store.get_or_create_folder("acc_p2_2", "INBOX", FolderRole::Inbox).unwrap();

        // 1. upsert_contact updates an existing contact's email by ID without PK conflict
        let saved = store
            .upsert_contact(&Contact {
                id: "c_1".into(),
                display_name: "Alice".into(),
                email: "alice@old.example".into(),
                group_name: String::new(),
                notes: String::new(),
                frequency: 0,
                last_used_at: 0,
                created_at: 100,
            })
            .unwrap();
        let updated = store
            .upsert_contact(&Contact {
                email: "alice@new.example".into(),
                ..saved
            })
            .unwrap();
        assert_eq!(updated.id, "c_1");
        assert_eq!(updated.email, "alice@new.example");

        // 2. set_default_signature ignores signature belonging to a different account
        let sig_a1 = store
            .upsert_signature(&Signature {
                id: "sig_a1".into(),
                name: "Sig A1".into(),
                account_id: Some("acc_p2_1".into()),
                html_body: "<p>A1</p>".into(),
                text_body: "A1".into(),
                is_default_new: false,
                is_default_reply: false,
                include_separator: true,
                updated_at: 10,
            })
            .unwrap();
        store
            .set_default_signature(Some("acc_p2_2"), "new", Some(&sig_a1.id))
            .unwrap();
        let sigs = store.list_signatures().unwrap();
        assert!(!sigs.iter().find(|s| s.id == sig_a1.id).unwrap().is_default_new);

        // 3. search_threads_page separates identical thread_ids across accounts in both count & rows
        for (mid, aid, fid) in [("m_p2_1", "acc_p2_1", &f1.id), ("m_p2_2", "acc_p2_2", &f2.id)] {
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: mid.into(),
                        account_id: aid.into(),
                        folder_id: fid.clone(),
                        imap_uid: None,
                        rfc_message_id: Some("<shared-root@example.com>".into()),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: "thr_shared_1".into(),
                        subject: "Shared Topic".into(),
                        from_name: None,
                        from_addr: "sender@example.com".into(),
                        to_addrs: "me@example.com".into(),
                        cc_addrs: String::new(),
                        date_ts: 1_790_000_000,
                        snippet: "hello".into(),
                        is_read: false,
                        is_starred: false,
                        has_attachment: false,
                        size_bytes: 256,
                        eml_rel_path: format!("Mail/{aid}/INBOX/2026-12/{mid}.eml"),
                        content_sha256: format!("sha_{mid}"),
                        sync_state: rustyfox_core::model::MessageSyncState::Full,
                        sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                    },
                    text_body: "shared body".into(),
                    html_body: None,
                    attachments: vec![],
                })
                .unwrap();
        }
        let (rows, total) = store
            .search_threads_page("", None, None, MessageSortBy::DateDesc, 50, 0)
            .unwrap();
        assert_eq!(total, 2);
        assert_eq!(rows.len(), 2);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_policy_roundtrip_hydration_upgrades_and_starred_retention_protection() {
        let store = seed_store();
        let def = store.get_account_sync_policy("acc1").unwrap();
        assert_eq!(def.time_window, SyncTimeWindow::All);
        assert_eq!(def.download_scope, SyncDownloadScope::Full);
        assert!(def.auto_sync_enabled);

        let mut custom = AccountSyncPolicy::default_for_account("acc1");
        custom.auto_sync_enabled = false;
        custom.time_window = SyncTimeWindow::SinceDate;
        custom.since_date = Some("2026-11-01".into());
        custom.download_scope = SyncDownloadScope::BodyOnly;
        custom.max_auto_download_mb = 15;
        custom.excluded_folders = vec!["Archive/2020".into()];
        let saved = store.upsert_account_sync_policy(&custom).unwrap();
        assert_eq!(saved.since_date.as_deref(), Some("2026-11-01"));
        assert!(!store.get_account_sync_policy("acc1").unwrap().auto_sync_enabled);

        // Reject malformed since_date
        let mut bad = custom.clone();
        bad.since_date = Some("not-a-date".into());
        assert!(store.upsert_account_sync_policy(&bad).is_err());

        // Insert a headers_only message, add label, upgrade to body_only -> full preserving label & search
        let hdr_msg = MessageDetail {
            header: MessageHeader {
                id: "m_hyd".into(),
                account_id: "acc1".into(),
                folder_id: "fld_inbox".into(),
                imap_uid: Some(99),
                rfc_message_id: Some("<m_hyd@partner.cn>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_hyd".into(),
                subject: "项目交付评审通知".into(),
                from_name: Some("项目办".into()),
                from_addr: "pmo@partner.cn".into(),
                to_addrs: "alice@qq.com".into(),
                cc_addrs: String::new(),
                date_ts: 1_700_000_000,
                snippet: String::new(),
                is_read: false,
                is_starred: false,
                has_attachment: true,
                size_bytes: 50_000,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::HeadersOnly,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: String::new(),
            html_body: None,
            attachments: vec![AttachmentMeta {
                id: "att_hyd".into(),
                message_id: "m_hyd".into(),
                filename: "specs.pdf".into(),
                content_type: "application/pdf".into(),
                size_bytes: 40_000,
                content_id: None,
                part_index: 0,
                imap_section: Some("2".into()),
                is_cached: false,
                is_inline: false,
            }],
        };
        store.insert_message(&hdr_msg).unwrap();
        let _lbl = store.upsert_label(None, "重要项目", "#2563eb").unwrap();
        store.add_label_to_message("m_hyd", "重要项目").unwrap();

        store
            .upgrade_message_to_body_only(
                "m_hyd",
                "正文关键词：氢能管道图纸请审阅。",
                Some("<p>正文关键词：氢能管道图纸请审阅。</p>"),
                "正文关键词：氢能管道图纸请审阅。",
                None,
            )
            .unwrap();
        let after_body = store.get_message_detail("m_hyd").unwrap().unwrap();
        assert_eq!(after_body.header.sync_state, MessageSyncState::BodyOnly);
        assert!(!after_body.attachments[0].is_cached);
        assert_eq!(store.search_messages("氢能管道", 10).unwrap().len(), 1);
        assert_eq!(
            store
                .get_labels_for_messages(&["m_hyd".into()])
                .unwrap()
                .get("m_hyd")
                .map(|v| v.len()),
            Some(1)
        );

        let mut full_detail = after_body.clone();
        full_detail.header.eml_rel_path = "Mail/acc1/INBOX/2023-11/m_hyd.eml".into();
        full_detail.header.content_sha256 = "sha_full_hyd".into();
        full_detail.header.sync_state = MessageSyncState::Full;
        full_detail.attachments[0].is_cached = true;
        store.upgrade_message_to_full("m_hyd", &full_detail).unwrap();
        let after_full = store.get_message_detail("m_hyd").unwrap().unwrap();
        assert_eq!(after_full.header.sync_state, MessageSyncState::Full);
        assert!(after_full.attachments[0].is_cached);
        assert_eq!(
            store
                .get_labels_for_messages(&["m_hyd".into()])
                .unwrap()
                .get("m_hyd")
                .map(|v| v.len()),
            Some(1)
        );

        // Starred (m1) and labeled (m_hyd) expired messages must be protected by retention pruning,
        // while an unstarred unlabeled expired IMAP message gets pruned cleanly.
        let unstarred_old = MessageDetail {
            header: MessageHeader {
                id: "m_exp".into(),
                account_id: "acc1".into(),
                folder_id: "fld_inbox".into(),
                imap_uid: Some(100),
                rfc_message_id: None,
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_exp".into(),
                subject: "Expired bulletin".into(),
                from_name: None,
                from_addr: "news@example.com".into(),
                to_addrs: "alice@qq.com".into(),
                cc_addrs: String::new(),
                date_ts: 1_700_000_000,
                snippet: "old text".into(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 512,
                eml_rel_path: "Mail/acc1/INBOX/2023-11/m_exp.eml".into(),
                content_sha256: "sha_exp".into(),
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "old text".into(),
            html_body: None,
            attachments: vec![],
        };
        store.insert_message(&unstarred_old).unwrap();

        let pruned = store
            .prune_expired_local_messages("acc1", 1_790_000_000, RetentionPolicy::PruneToHeaders)
            .unwrap();
        assert_eq!(pruned, vec!["Mail/acc1/INBOX/2023-11/m_exp.eml".to_string()]);
        assert_eq!(
            store.get_message_detail("m_exp").unwrap().unwrap().header.sync_state,
            MessageSyncState::HeadersOnly
        );
        // Starred m1 and labeled m_hyd remain Full
        assert_eq!(
            store.get_message_detail("m1").unwrap().unwrap().header.sync_state,
            MessageSyncState::Full
        );
        assert_eq!(
            store.get_message_detail("m_hyd").unwrap().unwrap().header.sync_state,
            MessageSyncState::Full
        );
    }

    #[test]
    fn migration_0008_backfills_sync_initialized_including_messages_without_uidvalidity() {
        let dir = std::env::temp_dir().join(format!("rustyfox_mig8_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        {
            let raw = rusqlite::Connection::open(&db_path).unwrap();
            raw.execute_batch(MIGRATION_0001).unwrap();
            raw.execute_batch(MIGRATION_0002).unwrap();
            raw.execute_batch(MIGRATION_0003).unwrap();
            raw.execute_batch(MIGRATION_0004).unwrap();
            raw.execute_batch(MIGRATION_0005).unwrap();
            raw.execute_batch(MIGRATION_0006).unwrap();
            raw.execute_batch(MIGRATION_0007).unwrap();
            raw.execute_batch("PRAGMA user_version = 7;").unwrap();
            raw.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                 VALUES ('a1', 'imap', 'a@x.com', 'A', 'imap.x.com', 993, 'implicit_tls', 'smtp.x.com', 465, 'implicit_tls', 'a@x.com', 0, 0, 1)",
                [],
            ).unwrap();
            raw.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
                 VALUES ('f_uv', 'a1', 'INBOX', 'INBOX', 'inbox', 5, 0, 0)",
                [],
            ).unwrap();
            raw.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
                 VALUES ('f_msg', 'a1', 'Saved', 'Saved', 'custom', NULL, 0, 0)",
                [],
            ).unwrap();
            raw.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
                 VALUES ('f_empty', 'a1', 'Empty', 'Empty', 'custom', NULL, 0, 0)",
                [],
            ).unwrap();
            raw.execute(
                "INSERT INTO messages (id, account_id, folder_id, thread_id, subject, from_addr, to_addrs, date_ts, search_norm)
                 VALUES ('m1', 'a1', 'f_msg', 't1', 'Subj', 's@x.com', 'a@x.com', 100, 'subj')",
                [],
            ).unwrap();
        }
        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store.conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);
        assert!(store.is_folder_sync_initialized("f_uv").unwrap());
        assert!(store.is_folder_sync_initialized("f_msg").unwrap());
        assert!(!store.is_folder_sync_initialized("f_empty").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_2a_pending_op_coalescing_post_commit_move_and_retention_exclusions() {
        let dir = std::env::temp_dir().join(format!("rustyfox_2a_stor_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account {
            id: "a1".into(),
            kind: AccountKind::Imap,
            email: "u@example.com".into(),
            display_name: "U".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "u@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let inbox = store.get_or_create_folder("a1", "INBOX", FolderRole::Inbox).unwrap();
        let archive = store.get_or_create_folder("a1", "Archive", FolderRole::Archive).unwrap();
        let _trash = store.get_or_create_folder("a1", "Trash", FolderRole::Trash).unwrap();
        let sent = store.get_or_create_folder("a1", "Sent", FolderRole::Sent).unwrap();
        let drafts = store.get_or_create_folder("a1", "Drafts", FolderRole::Drafts).unwrap();

        let (rel1, sha1) = eml_store.write_eml("a1", "INBOX", 100, "m1", b"Subject: One\r\n\r\nhi").unwrap();
        let make_msg = |id: &str, fid: &str, uid: u32, date_ts: i64, rel: &str, sha: &str| {
            rustyfox_core::model::MessageDetail {
                header: MessageHeader {
                    id: id.into(),
                    account_id: "a1".into(),
                    folder_id: fid.into(),
                    imap_uid: Some(uid),
                    rfc_message_id: Some(format!("<{id}@example.com>")),
                    in_reply_to: None,
                    references: Vec::new(),
                    thread_id: format!("t_{id}"),
                    subject: format!("Subj {id}"),
                    from_name: None,
                    from_addr: "s@example.com".into(),
                    to_addrs: "u@example.com".into(),
                    cc_addrs: String::new(),
                    date_ts,
                    snippet: "hi".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 20,
                    eml_rel_path: rel.into(),
                    content_sha256: sha.into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "hi".into(),
                html_body: None,
                attachments: Vec::new(),
            }
        };
        store.insert_message(&make_msg("m1", &inbox.id, 10, 100, &rel1, &sha1)).unwrap();

        // Coalescing set_flags merges non-null fields; move chains update destination; undo restores UID.
        let sf1 = store.enqueue_imap_op_for_message("a1", "set_flags", "INBOX", None, 10, r#"{"is_read":true,"is_starred":null}"#, "", Some("m1")).unwrap();
        let sf2 = store.enqueue_imap_op_for_message("a1", "set_flags", "INBOX", None, 10, r#"{"is_read":null,"is_starred":true}"#, "", Some("m1")).unwrap();
        assert_eq!(sf1, sf2);
        let ops = store.list_pending_imap_ops("a1").unwrap();
        assert_eq!(ops.len(), 1);
        let p: serde_json::Value = serde_json::from_str(&ops[0].payload_json).unwrap();
        assert_eq!(p["is_read"], true);
        assert_eq!(p["is_starred"], true);

        let mv1 = store.enqueue_imap_op_for_message("a1", "move", "INBOX", Some("Archive"), 10, "{}", "", Some("m1")).unwrap();
        let mv2 = store.enqueue_imap_op_for_message("a1", "move", "INBOX", Some("Trash"), 10, "{}", "", Some("m1")).unwrap();
        assert_eq!(mv1, mv2);
        assert_eq!(store.get_pending_move_origin("m1").unwrap(), Some((mv1, "INBOX".to_string(), 10)));
        assert_eq!(
            store.list_pending_imap_ops("a1").unwrap().iter().find(|o| o.id == mv1).unwrap().target_folder_imap.as_deref(),
            Some("Trash")
        );

        // Post-commit move leaves disk untouched until apply_pending_eml_moves; rollback touches nothing.
        store.begin_tx().unwrap();
        let (moved, mv_plan) = store.move_message_db_only("m1", &archive.id, false).unwrap();
        assert!(moved);
        let mv_plan = mv_plan.unwrap();
        assert!(eml_store.resolve_mail_path(&rel1).unwrap().is_file());
        assert!(!eml_store.resolve_mail_path(&mv_plan.new_rel).unwrap().exists());
        store.rollback_tx().unwrap();
        assert_eq!(store.get_message_detail("m1").unwrap().unwrap().header.folder_id, inbox.id);
        assert!(eml_store.resolve_mail_path(&rel1).unwrap().is_file());

        store.begin_tx().unwrap();
        let (_, mv_plan) = store.move_message_db_only("m1", &archive.id, false).unwrap();
        let mv_plan = mv_plan.unwrap();
        store.commit_tx().unwrap();
        assert!(eml_store.resolve_mail_path(&rel1).unwrap().is_file());
        store.apply_pending_eml_moves(std::slice::from_ref(&mv_plan));
        assert!(!eml_store.resolve_mail_path(&rel1).unwrap().exists());
        assert!(eml_store.resolve_mail_path(&mv_plan.new_rel).unwrap().is_file());

        // Cancel pending move back to origin restores UID.
        assert!(store.cancel_pending_move_and_restore_uid(mv1, "m1", &inbox.id, 10).unwrap());
        assert_eq!(store.get_message_detail("m1").unwrap().unwrap().header.imap_uid, Some(10));

        // delete_permanent replaces prior set_flags/move ops for the same (src, uid).
        store.enqueue_imap_op_for_message("a1", "move", "INBOX", Some("Trash"), 10, "{}", "", Some("m1")).unwrap();
        store.enqueue_imap_op_for_message("a1", "delete_permanent", "INBOX", None, 10, "{}", "", Some("m1")).unwrap();
        let ops_after_del = store.list_pending_imap_ops("a1").unwrap();
        assert_eq!(ops_after_del.len(), 1);
        assert_eq!(ops_after_del[0].op_kind, "delete_permanent");

        // Retention pruning skips Sent, Drafts, manually_fetched, and pending-op UIDs.
        store.insert_message(&make_msg("m_old_ok", &inbox.id, 11, 100, "", "")).unwrap();
        store.insert_message(&make_msg("m_manual", &inbox.id, 12, 100, "", "")).unwrap();
        store.mark_message_manually_fetched("m_manual").unwrap();
        store.insert_message(&make_msg("m_pending", &inbox.id, 13, 100, "", "")).unwrap();
        store.enqueue_imap_op_for_message("a1", "set_flags", "INBOX", None, 13, r#"{"is_read":true}"#, "", Some("m_pending")).unwrap();
        store.insert_message(&make_msg("m_sent", &sent.id, 14, 100, "", "")).unwrap();
        store.insert_message(&make_msg("m_draft", &drafts.id, 15, 100, "", "")).unwrap();
        let _ = store.prune_expired_local_messages_in_folders("a1", None, 500, RetentionPolicy::PruneLocal).unwrap();
        assert!(store.get_message_detail("m_old_ok").unwrap().is_none());
        assert!(store.get_message_detail("m_manual").unwrap().is_some());
        assert!(store.get_message_detail("m_pending").unwrap().is_some());
        assert!(store.get_message_detail("m_sent").unwrap().is_some());
        assert!(store.get_message_detail("m_draft").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_folders_in_canonical_role_order() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_ord", "Order Test");
        store.upsert_account(&acct).unwrap();
        store.get_or_create_folder("acc_ord", "已删除", FolderRole::Trash).unwrap();
        store.get_or_create_folder("acc_ord", "Zeta", FolderRole::Custom).unwrap();
        store.get_or_create_folder("acc_ord", "已发送", FolderRole::Sent).unwrap();
        store.get_or_create_folder("acc_ord", "归档", FolderRole::Archive).unwrap();
        store.get_or_create_folder("acc_ord", "alpha", FolderRole::Custom).unwrap();
        store.get_or_create_folder("acc_ord", "收件箱", FolderRole::Inbox).unwrap();
        store.get_or_create_folder("acc_ord", "草稿箱", FolderRole::Drafts).unwrap();
        store.get_or_create_folder("acc_ord", "垃圾邮件", FolderRole::Junk).unwrap();

        let names: Vec<String> = store
            .list_folders("acc_ord")
            .unwrap()
            .into_iter()
            .map(|f| f.display_name)
            .collect();
        assert_eq!(
            names,
            vec!["收件箱", "已发送", "草稿箱", "归档", "垃圾邮件", "已删除", "alpha", "Zeta"]
        );
    }

    #[test]
    fn folder_stats_counts_exact_folder_messages_and_disk_bytes_without_subfolders() {
        let dir = std::env::temp_dir().join(format!("rustyfox_fstats_{}", Uuid::new_v4()));
        let eml_store = EmlStore::new(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let acct = Account::new_local_archive("acc_stat", "Stats");
        store.upsert_account(&acct).unwrap();
        let parent = store.get_or_create_folder("acc_stat", "Projects", FolderRole::Custom).unwrap();
        let child = store.get_or_create_folder("acc_stat", "Projects/Q3", FolderRole::Custom).unwrap();

        let body1 = b"From: a@b.com\r\nSubject: P1\r\n\r\nHello parent";
        let (rel1, sha1) = eml_store.write_eml("acc_stat", "Projects", 1_700_000_000, "p1", body1).unwrap();
        store.insert_message(&MessageDetail {
            header: MessageHeader {
                id: "p1".into(),
                account_id: "acc_stat".into(),
                folder_id: parent.id.clone(),
                imap_uid: None,
                rfc_message_id: Some("<p1@b.com>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "t1".into(),
                subject: "P1".into(),
                from_name: None,
                from_addr: "a@b.com".into(),
                to_addrs: "".into(),
                cc_addrs: "".into(),
                date_ts: 1_700_000_000,
                snippet: "".into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 512,
                eml_rel_path: rel1,
                content_sha256: sha1,
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "Hello parent".into(),
            html_body: None,
            attachments: vec![],
        }).unwrap();

        let body2 = b"From: a@b.com\r\nSubject: C1\r\n\r\nChild subfolder payload longer than parent";
        let (rel2, sha2) = eml_store.write_eml("acc_stat", "Projects/Q3", 1_700_000_100, "c1", body2).unwrap();
        store.insert_message(&MessageDetail {
            header: MessageHeader {
                id: "c1".into(),
                account_id: "acc_stat".into(),
                folder_id: child.id.clone(),
                imap_uid: None,
                rfc_message_id: Some("<c1@b.com>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "t2".into(),
                subject: "C1".into(),
                from_name: None,
                from_addr: "a@b.com".into(),
                to_addrs: "".into(),
                cc_addrs: "".into(),
                date_ts: 1_700_000_100,
                snippet: "".into(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 2048,
                eml_rel_path: rel2,
                content_sha256: sha2,
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "Child subfolder".into(),
            html_body: None,
            attachments: vec![],
        }).unwrap();

        let stats = store.get_folder_stats(&parent.id).unwrap();
        assert_eq!(stats.message_count, 1);
        assert_eq!(stats.unread_count, 1);
        assert_eq!(stats.total_size_bytes, 512);
        assert_eq!(stats.disk_size_bytes, body1.len() as u64);
        assert!(stats.storage_path.contains("Projects"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_stats_and_dir_fall_back_to_imap_name_for_localized_folders() {
        let dir = std::env::temp_dir().join(format!("rustyfox_floc_{}", Uuid::new_v4()));
        let eml_store = EmlStore::new(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let acct = Account::new_local_archive("acc_loc", "Loc");
        store.upsert_account(&acct).unwrap();
        let inbox = store
            .get_or_create_folder_with_display("acc_loc", "INBOX", "收件箱", FolderRole::Inbox)
            .unwrap();
        let raw = b"From: a@b.com\r\nSubject: Hi\r\n\r\nBody";
        let (rel, sha) = eml_store.write_eml("acc_loc", "INBOX", 1_700_000_000, "m_loc", raw).unwrap();
        store.insert_message(&MessageDetail {
            header: MessageHeader {
                id: "m_loc".into(),
                account_id: "acc_loc".into(),
                folder_id: inbox.id.clone(),
                imap_uid: None,
                rfc_message_id: Some("<loc@b.com>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "t_loc".into(),
                subject: "Hi".into(),
                from_name: None,
                from_addr: "a@b.com".into(),
                to_addrs: "".into(),
                cc_addrs: "".into(),
                date_ts: 1_700_000_000,
                snippet: "".into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 128,
                eml_rel_path: rel,
                content_sha256: sha,
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "Body".into(),
            html_body: None,
            attachments: vec![],
        }).unwrap();

        let stats = store.get_folder_stats(&inbox.id).unwrap();
        assert!(stats.storage_path.ends_with("INBOX"), "got {}", stats.storage_path);
        assert!(std::path::Path::new(&stats.storage_path).is_dir());
        assert_eq!(
            store.resolve_folder_dir(&inbox.id, &eml_store).unwrap(),
            std::path::PathBuf::from(&stats.storage_path)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_filtered_respects_exact_timestamp_bounds_for_messages_and_threads() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_ts", "TS");
        store.upsert_account(&acct).unwrap();
        let inbox = store.get_or_create_folder("acc_ts", "INBOX", FolderRole::Inbox).unwrap();
        for (id, ts) in [("m_early", 999), ("m_in_1", 1000), ("m_in_2", 1500), ("m_late", 2001)] {
            store.insert_message(&MessageDetail {
                header: MessageHeader {
                    id: id.into(),
                    account_id: "acc_ts".into(),
                    folder_id: inbox.id.clone(),
                    imap_uid: None,
                    rfc_message_id: Some(format!("<{id}@b.com>")),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: format!("thr_{id}"),
                    subject: id.into(),
                    from_name: None,
                    from_addr: "a@b.com".into(),
                    to_addrs: "".into(),
                    cc_addrs: "".into(),
                    date_ts: ts,
                    snippet: "".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 10,
                    eml_rel_path: format!("Mail/acc_ts/INBOX/1970-01/{ts}_{id}.eml"),
                    content_sha256: id.into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "body".into(),
                html_body: None,
                attachments: vec![],
            }).unwrap();
        }
        let (rows, total) = store
            .search_messages_page_filtered("", None, None, MessageSortBy::DateAsc, Some(1000), Some(2000), 10, 0)
            .unwrap();
        assert_eq!(total, 2);
        assert_eq!(rows.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["m_in_1", "m_in_2"]);

        let (threads, t_total) = store
            .search_threads_page_filtered("", None, None, MessageSortBy::DateAsc, Some(1000), Some(2000), 10, 0)
            .unwrap();
        assert_eq!(t_total, 2);
        assert_eq!(threads.len(), 2);
    }

    #[test]
    fn migration_0010_backfills_inline_images_and_has_attachment() {
        let db_path = std::env::temp_dir().join(format!(
            "rustyfox_mig10_{}.db",
            uuid::Uuid::new_v4().simple()
        ));
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(MIGRATION_0001).unwrap();
            conn.execute_batch(MIGRATION_0002).unwrap();
            conn.execute_batch(MIGRATION_0003).unwrap();
            conn.execute_batch(MIGRATION_0004).unwrap();
            conn.execute_batch(MIGRATION_0005).unwrap();
            conn.execute_batch(MIGRATION_0006).unwrap();
            conn.execute_batch(MIGRATION_0007).unwrap();
            conn.execute_batch(MIGRATION_0008).unwrap();
            conn.execute_batch(MIGRATION_0009).unwrap();
            conn.execute_batch("PRAGMA user_version = 9;").unwrap();

            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, created_at) VALUES ('a1', 'imap', 'u@corp.com', 'U', 0)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role) VALUES ('f1', 'a1', 'INBOX', 'INBOX', 'inbox')",
                [],
            )
            .unwrap();
            // Message 1: only inline signature image (previously marked has_attachment = 1)
            conn.execute(
                "INSERT INTO messages (id, account_id, folder_id, thread_id, subject, from_addr, to_addrs, date_ts, has_attachment, sync_state)
                 VALUES ('m_sig_only', 'a1', 'f1', 't1', 'Re: Hello', 'x@corp.com', 'u@corp.com', 100, 1, 'headers_only')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached)
                 VALUES ('att_sig', 'm_sig_only', 'image001.png', 'image/png', 1024, 'image001.png@01DC', 0, '1.2', 0)",
                [],
            )
            .unwrap();
            // Message 2: inline signature image + real PDF attachment
            conn.execute(
                "INSERT INTO messages (id, account_id, folder_id, thread_id, subject, from_addr, to_addrs, date_ts, has_attachment, sync_state)
                 VALUES ('m_mixed', 'a1', 'f1', 't2', 'PO', 'x@corp.com', 'u@corp.com', 200, 1, 'headers_only')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached)
                 VALUES ('att_sig2', 'm_mixed', 'image.png', 'application/octet-stream', 379, 'img@01DC', 0, '1.2', 0)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, content_id, part_index, imap_section, is_cached)
                 VALUES ('att_pdf', 'm_mixed', 'drawing.pdf', 'application/pdf', 9000, NULL, 1, '2', 0)",
                [],
            )
            .unwrap();
        }

        let store = StorageStore::open_file(&db_path).unwrap();
        let m1 = store.get_message_detail("m_sig_only").unwrap().unwrap();
        assert!(!m1.header.has_attachment);
        assert_eq!(m1.attachments.len(), 1);
        assert!(m1.attachments[0].is_inline);

        let m2 = store.get_message_detail("m_mixed").unwrap().unwrap();
        assert!(m2.header.has_attachment);
        assert!(m2.attachments[0].is_inline);
        assert!(!m2.attachments[1].is_inline);

        let center = store
            .list_attachments_center("", Some("all"), Some("a1"), None, 20, 0)
            .unwrap();
        assert_eq!(center.total, 1);
        assert_eq!(center.items[0].filename, "drawing.pdf");
        drop(store);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
        let _ = std::fs::remove_file(db_path.with_extension("db-shm"));
    }

    #[test]
    fn a5_thread_isolation_parent_folder_rename_cascade_and_local_date_bounds() {
        let dir = std::env::temp_dir().join(format!("rustyfox_a5_db_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let store = StorageStore::open_file(&db_path).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        // 1. Account-scoped thread isolation: two accounts receive the same thread_id.
        let mut a1 = Account::new_local_archive("acc_a", "Account A");
        a1.kind = AccountKind::Imap;
        let mut a2 = Account::new_local_archive("acc_b", "Account B");
        a2.kind = AccountKind::Imap;
        store.upsert_account(&a1).unwrap();
        store.upsert_account(&a2).unwrap();
        let f_a = store.get_or_create_folder("acc_a", "INBOX", FolderRole::Inbox).unwrap();
        let f_b = store.get_or_create_folder("acc_b", "INBOX", FolderRole::Inbox).unwrap();

        let shared_tid = "thr_shared_123";
        for (mid, aid, fid) in [("m_a1", "acc_a", &f_a.id), ("m_b1", "acc_b", &f_b.id)] {
            let mut d = MessageDetail {
                header: MessageHeader {
                    id: mid.into(),
                    account_id: aid.into(),
                    folder_id: fid.clone(),
                    imap_uid: None,
                    rfc_message_id: Some("<same@example.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: shared_tid.into(),
                    subject: "Shared Thread".into(),
                    from_name: None,
                    from_addr: "sender@example.com".into(),
                    to_addrs: "team@example.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_797_740_000,
                    snippet: "hi".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 100,
                    eml_rel_path: String::new(),
                    content_sha256: "abc".into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "hi".into(),
                html_body: None,
                attachments: vec![],
            };
            d.header.eml_rel_path = eml_store
                .write_eml(aid, "INBOX", d.header.date_ts, mid, b"From: s@x.com\r\nSubject: S\r\n\r\nhi")
                .unwrap()
                .0;
            store.insert_message(&d).unwrap();
        }
        let thr_a = store.list_thread_headers_in_account("acc_a", shared_tid).unwrap();
        assert_eq!(thr_a.len(), 1);
        assert_eq!(thr_a[0].account_id, "acc_a");
        let thr_b = store.get_thread_messages_in_account("acc_b", shared_tid).unwrap();
        assert_eq!(thr_b.len(), 1);
        assert_eq!(thr_b[0].header.account_id, "acc_b");

        // 2. Parent folder rename cascades to children (testing '.' server delimiter too!).
        store.set_account_imap_delimiter("acc_a", ".").unwrap();
        assert_eq!(store.get_account_imap_delimiter("acc_a").unwrap(), ".");
        let parent = store
            .get_or_create_folder_with_display("acc_a", "Work", "Work", FolderRole::Custom)
            .unwrap();
        let child = store
            .get_or_create_folder_with_display("acc_a", "Work.2026", "Work/2026", FolderRole::Custom)
            .unwrap();
        let (child_rel, _) = eml_store
            .write_eml("acc_a", "Work/2026", 1_797_740_000, "m_child", b"Subject: C\r\n\r\nbody")
            .unwrap();
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m_child".into(),
                    account_id: "acc_a".into(),
                    folder_id: child.id.clone(),
                    imap_uid: Some(9),
                    rfc_message_id: Some("<c@x.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_c".into(),
                    subject: "Child msg".into(),
                    from_name: None,
                    from_addr: "a@x.com".into(),
                    to_addrs: "b@x.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_797_740_000,
                    snippet: "body".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 50,
                    eml_rel_path: child_rel,
                    content_sha256: "xyz".into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "body".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        store
            .enqueue_imap_op("acc_a", "set_flags", "Work.2026", None, 9, r#"{"is_read":true}"#, "net err")
            .unwrap();

        store.rename_folder(&parent.id, "Projects", "Projects").unwrap();
        let updated_child = store.get_folder(&child.id).unwrap().unwrap();
        assert_eq!(updated_child.imap_name, "Projects.2026");
        assert_eq!(updated_child.display_name, "Projects/2026");
        let updated_msg = store.get_message_detail("m_child").unwrap().unwrap();
        assert!(updated_msg.header.eml_rel_path.contains("Projects/2026"));
        assert!(eml_store.resolve_mail_path(&updated_msg.header.eml_rel_path).unwrap().is_file());
        let ops = store.list_pending_imap_ops("acc_a").unwrap();
        assert_eq!(ops[0].src_folder_imap, "Projects.2026");

        // 2b. On a '/' account, renaming `Project` must cascade to `Project/Sub` WITHOUT touching sibling `Project.2025`.
        store.set_account_imap_delimiter("acc_a", "/").unwrap();
        let slash_parent = store
            .get_or_create_folder_with_display("acc_a", "Project", "Project", FolderRole::Custom)
            .unwrap();
        let slash_child = store
            .get_or_create_folder_with_display("acc_a", "Project/Sub", "Project/Sub", FolderRole::Custom)
            .unwrap();
        let unrelated_dot = store
            .get_or_create_folder_with_display("acc_a", "Project.2025", "Project.2025", FolderRole::Custom)
            .unwrap();
        store.rename_folder(&slash_parent.id, "ClientWork", "ClientWork").unwrap();
        assert_eq!(store.get_folder(&slash_child.id).unwrap().unwrap().imap_name, "ClientWork/Sub");
        assert_eq!(
            store.get_folder(&unrelated_dot.id).unwrap().unwrap().imap_name,
            "Project.2025",
            "unrelated dot-named sibling folder must not be renamed on a '/' delimiter account"
        );

        // 3. Local-timezone date bounds (UTC+8 shifts day boundaries by exactly -8h vs UTC).
        let plus8 = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
        let start_plus8 = super::iso_date_start_ts_in_tz("2026-12-26", &plus8).unwrap();
        let end_plus8 = super::iso_date_end_ts_in_tz("2026-12-26", &plus8).unwrap();
        let start_utc = super::iso_date_start_ts_in_tz("2026-12-26", &Utc).unwrap();
        let end_utc = super::iso_date_end_ts_in_tz("2026-12-26", &Utc).unwrap();
        assert_eq!(start_plus8, start_utc - 8 * 3600);
        assert_eq!(end_plus8, end_utc - 8 * 3600);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unified_inbox_folder_role_aggregates_only_inbox_across_accounts() {
        let store = StorageStore::open_in_memory().expect("open in-memory db");
        let mk_acct = |id: &str, email: &str| Account {
            id: id.into(),
            kind: AccountKind::Imap,
            email: email.into(),
            display_name: email.into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: email.into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&mk_acct("u_acc_1", "one@example.com")).unwrap();
        store.upsert_account(&mk_acct("u_acc_2", "two@example.com")).unwrap();

        let f1_inbox = store.get_or_create_folder("u_acc_1", "INBOX", FolderRole::Inbox).unwrap();
        let f1_sent = store.get_or_create_folder("u_acc_1", "Sent", FolderRole::Sent).unwrap();
        let f1_custom_named_inbox = store
            .get_or_create_folder_with_display("u_acc_1", "Archive/INBOX", "INBOX", FolderRole::Custom)
            .unwrap();
        let f2_inbox = store.get_or_create_folder("u_acc_2", "INBOX", FolderRole::Inbox).unwrap();
        let f2_trash = store.get_or_create_folder("u_acc_2", "Trash", FolderRole::Trash).unwrap();

        let mk = |id: &str, aid: &str, fid: &str, subj: &str, ts: i64| MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: aid.into(),
                folder_id: fid.into(),
                imap_uid: None,
                rfc_message_id: Some(format!("<{id}@example.com>")),
                in_reply_to: None,
                references: vec![],
                thread_id: format!("thr_{id}"),
                subject: subj.into(),
                from_name: None,
                from_addr: "sender@example.com".into(),
                to_addrs: "me@example.com".into(),
                cc_addrs: String::new(),
                date_ts: ts,
                snippet: subj.into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 120,
                eml_rel_path: format!("Mail/{aid}/{id}.eml"),
                content_sha256: id.into(),
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: subj.into(),
            html_body: None,
            attachments: vec![],
        };

        store.insert_message(&mk("m1", "u_acc_1", &f1_inbox.id, "Invoice A", 1000)).unwrap();
        store.insert_message(&mk("m2", "u_acc_1", &f1_sent.id, "Invoice Sent", 1001)).unwrap();
        store
            .insert_message(&mk("m3", "u_acc_1", &f1_custom_named_inbox.id, "Invoice Custom", 1002))
            .unwrap();
        store.insert_message(&mk("m4", "u_acc_2", &f2_inbox.id, "Invoice B", 1003)).unwrap();
        store.insert_message(&mk("m5", "u_acc_2", &f2_trash.id, "Invoice Trash", 1004)).unwrap();

        let (rows, total) = store
            .search_messages_page_scoped("", None, None, Some("inbox"), MessageSortBy::DateDesc, None, None, 50, 0)
            .unwrap();
        assert_eq!(total, 2);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["m4", "m1"]);

        let (threads, thr_total) = store
            .search_threads_page_scoped("Invoice", None, None, Some("inbox"), MessageSortBy::DateDesc, None, None, 50, 0)
            .unwrap();
        assert_eq!(thr_total, 2);
        assert_eq!(threads.len(), 2);

        let all_ids = store
            .list_matching_message_ids_scoped("", None, None, Some("inbox"), None, None)
            .unwrap();
        assert_eq!(all_ids, vec!["m4".to_string(), "m1".to_string()]);
    }

    #[test]
    fn outbox_mark_failed_transitions_scheduled_rows_and_delete_account_cleans_outbox() {
        let dir = std::env::temp_dir().join(format!("rustyfox_outbox_m2_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let eml_store = crate::EmlStore::new(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();

        let acct = Account {
            id: "acc_m2".into(),
            kind: AccountKind::Imap,
            email: "m2@example.com".into(),
            display_name: "M2".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "m2@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let (rel1, sha1) = eml_store.write_outbox_eml("acc_m2", "ob_sched", b"Subject: A\r\n\r\nhi").unwrap();
        let (rel2, sha2) = eml_store.write_outbox_eml("acc_m2", "ob_del", b"Subject: B\r\n\r\nhi").unwrap();
        let now = Utc::now().timestamp();

        store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "ob_sched".into(),
                account_id: "acc_m2".into(),
                rfc_message_id: "<ob1@example.com>".into(),
                subject: "A".into(),
                to_addrs: "[\"to@example.com\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: rel1.clone(),
                content_sha256: sha1,
                not_before: now + 60,
                draft_id: None,
                sent_folder_imap: None,
                schedule_kind: crate::OutboxScheduleKind::Undo,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();
        store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "ob_del".into(),
                account_id: "acc_m2".into(),
                rfc_message_id: "<ob2@example.com>".into(),
                subject: "B".into(),
                to_addrs: "[\"to@example.com\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: rel2.clone(),
                content_sha256: sha2,
                not_before: now + 60,
                draft_id: None,
                sent_folder_imap: None,
                schedule_kind: crate::OutboxScheduleKind::Undo,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();

        // Pre-claim error (e.g. missing account or EmlStore failure) uses mark_scheduled_outbox_failed;
        // mark_outbox_failed only targets already-claimed `sending` rows so concurrent sends are never clobbered.
        assert!(!store.mark_outbox_failed("ob_sched", "should not match scheduled").unwrap());
        assert!(store.mark_scheduled_outbox_failed("ob_sched", "account not found").unwrap());
        let row = store.get_outbox_message("ob_sched").unwrap().unwrap();
        assert_eq!(row.status, OutboxStatus::Failed);
        assert_eq!(row.last_error, "account not found");

        // Deleting an account cleans up its outbox rows and staged .eml files.
        assert!(store.delete_account("acc_m2", true).unwrap());
        assert!(store.list_outbox_messages(Some("acc_m2"), None).unwrap().is_empty());
        assert!(eml_store.read_outbox_eml(&rel1).is_err());
        assert!(eml_store.read_outbox_eml(&rel2).is_err());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn threading_rules_separate_unrelated_same_subject_and_absorb_orphan_replies() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_thr", "Thread Rules");
        store.upsert_account(&acct).unwrap();
        let fld = store
            .get_or_create_folder("acc_thr", "INBOX", FolderRole::Inbox)
            .unwrap();

        let mk = |id: &str, subj: &str, date_ts: i64, irt: Option<&str>, refs: Vec<&str>| MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: "acc_thr".into(),
                folder_id: fld.id.clone(),
                imap_uid: None,
                rfc_message_id: Some(format!("<{id}@thr.local>")),
                in_reply_to: irt.map(Into::into),
                references: refs.into_iter().map(Into::into).collect(),
                thread_id: format!("thr_{id}"),
                subject: subj.into(),
                from_name: None,
                from_addr: "team@thr.local".into(),
                to_addrs: "me@thr.local".into(),
                cc_addrs: String::new(),
                date_ts,
                snippet: String::new(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 256,
                eml_rel_path: format!("Mail/acc_thr/INBOX/2026-12/{id}.eml"),
                content_sha256: format!("sha_{id}"),
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: "body".into(),
            html_body: None,
            attachments: vec![],
        };

        let t0 = 1_790_000_000i64;
        // Two independent non-reply originals with identical subject (and [External] tag) MUST stay separate.
        store.insert_message(&mk("d1", "日报", t0, None, vec![])).unwrap();
        store.insert_message(&mk("d2", "[External] 日报", t0 + 86_400, None, vec![])).unwrap();
        let td1 = store.get_message_detail("d1").unwrap().unwrap().header.thread_id;
        let td2 = store.get_message_detail("d2").unwrap().unwrap().header.thread_id;
        assert_ne!(td1, td2, "two non-reply originals must never merge by subject");

        // Reply with Chinese fullwidth colon joins the most recent non-later same-subject thread (d2).
        store.insert_message(&mk("d2_rep", "回复：日报", t0 + 86_400 + 3600, None, vec![])).unwrap();
        let td2_rep = store.get_message_detail("d2_rep").unwrap().unwrap().header.thread_id;
        assert_eq!(td2_rep, td2);
        assert_ne!(td2_rep, td1);

        // Late-arriving original absorbs an orphan reply that arrived first.
        store.insert_message(&mk("o_rep", "Re: 合同审阅", t0 + 5000, None, vec![])).unwrap();
        store.insert_message(&mk("o_orig", "合同审阅", t0 + 1000, None, vec![])).unwrap();
        let to_rep = store.get_message_detail("o_rep").unwrap().unwrap().header.thread_id;
        let to_orig = store.get_message_detail("o_orig").unwrap().unwrap().header.thread_id;
        assert_eq!(to_orig, to_rep, "late-arriving original should absorb orphan reply");

        // Missing-parent siblings sharing References[0] group together cleanly under rethread_account.
        store
            .insert_message(&mk("sib1", "Re: Missing Root", t0 + 10_000, Some("<gone@thr.local>"), vec!["<gone@thr.local>"]))
            .unwrap();
        store
            .insert_message(&mk("sib2", "Re: Missing Root", t0 + 10_500, Some("<gone@thr.local>"), vec!["<gone@thr.local>"]))
            .unwrap();
        store.rethread_account("acc_thr").unwrap();
        let ts1 = store.get_message_detail("sib1").unwrap().unwrap().header.thread_id;
        let ts2 = store.get_message_detail("sib2").unwrap().unwrap().header.thread_id;
        assert_eq!(ts1, ts2);
    }

    #[test]
    fn migration_v12_to_v13_adds_columns_without_rethread_then_rethread_splits_legacy_merge() {
        let dir = std::env::temp_dir().join(format!("rf_mig12_13_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(super::MIGRATION_0001).unwrap();
            conn.execute_batch(super::MIGRATION_0002).unwrap();
            conn.execute_batch(super::MIGRATION_0003).unwrap();
            conn.execute_batch(super::MIGRATION_0004).unwrap();
            conn.execute_batch(super::MIGRATION_0005).unwrap();
            conn.execute_batch(super::MIGRATION_0006).unwrap();
            conn.execute_batch(super::MIGRATION_0007).unwrap();
            conn.execute_batch(super::MIGRATION_0008).unwrap();
            conn.execute_batch(super::MIGRATION_0009).unwrap();
            conn.execute_batch(super::MIGRATION_0010).unwrap();
            conn.execute_batch(super::MIGRATION_0011).unwrap();
            conn.execute_batch(super::MIGRATION_0012).unwrap();
            conn.execute_batch("PRAGMA user_version = 12;").unwrap();
            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                 VALUES ('a1', 'local_archive', 'a1@local.archive', 'A1', '', 0, 'implicit_tls', '', 0, 'implicit_tls', '', 0, 0, 1700000000)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
                 VALUES ('f1', 'a1', 'INBOX', 'INBOX', 'inbox', NULL, 0, 0)",
                [],
            ).unwrap();
            // Two unrelated originals mistakenly merged in v12 under the same thread_id `thr_legacy`.
            for (id, ts, subj) in [
                ("m1", 1_790_000_000i64, "Daily Standup"),
                ("m2", 1_790_086_400i64, "Daily Standup"),
                ("m3", 1_790_090_000i64, "Re: Daily Standup"),
            ] {
                conn.execute(
                    "INSERT INTO messages (id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to, references_json, thread_id, subject, from_name, from_addr, to_addrs, cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment, size_bytes, eml_rel_path, content_sha256, sync_state, search_norm, norm_subject)
                     VALUES (?1, 'a1', 'f1', NULL, ?2, NULL, '[]', 'thr_legacy', ?3, NULL, 'x@y.com', 'a@b.com', '', ?4, '', 1, 0, 0, 100, '', '', 'full', 'daily standup', 'daily standup')",
                    params![id, format!("<{id}@y.com>"), subj, ts],
                ).unwrap();
            }
        }

        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store.conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);
        // Upgrade transaction itself must NOT rewrite thread_id.
        assert_eq!(store.get_message_detail("m1").unwrap().unwrap().header.thread_id, "thr_legacy");
        assert_eq!(store.get_message_detail("m2").unwrap().unwrap().header.thread_id, "thr_legacy");
        assert_eq!(
            store.get_message_detail("m1").unwrap().unwrap().header.sender_auth,
            rustyfox_core::model::SenderAuthStatus::Unverifiable
        );

        // Background rethread splits m1 vs (m2, m3) cleanly.
        let changed = store.rethread_account("a1").unwrap();
        assert!(changed >= 2);
        let t1 = store.get_message_detail("m1").unwrap().unwrap().header.thread_id;
        let t2 = store.get_message_detail("m2").unwrap().unwrap().header.thread_id;
        let t3 = store.get_message_detail("m3").unwrap().unwrap().header.thread_id;
        assert_ne!(t1, t2);
        assert_eq!(t2, t3);

        // Second run is idempotent (0 changes).
        assert_eq!(store.rethread_account("a1").unwrap(), 0);

        // Verify labels & unread counts remain preserved and v0.2.1-style SQL (omitting v13 columns)
        // still succeeds against a schema v13 database thanks to NOT NULL DEFAULT values.
        store.add_label_to_message("m1", "VIP").unwrap();
        let before_count = store.count_folder_messages("f1").unwrap();
        let before_unread: i64 = store
            .conn
            .query_row("SELECT unread_count FROM folders WHERE id = 'f1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(before_count, 3);
        let lbls = store.get_labels_for_messages(&["m1".to_string()]).unwrap();
        let lbl_names: Vec<&str> = lbls
            .get("m1")
            .map(|v| v.iter().map(|l| l.name.as_str()).collect())
            .unwrap_or_default();
        assert_eq!(lbl_names, vec!["VIP"]);

        // Simulate v0.2.1 (schema v12) opening a v13 DB: `version < 12` is false, explicit-column SELECT & INSERT work.
        let v12_read_count: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM (SELECT id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to, references_json, thread_id, subject, from_name, from_addr, to_addrs, cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment, size_bytes, eml_rel_path, content_sha256, sync_state FROM messages)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v12_read_count, 3);
        store
            .conn
            .execute(
                "INSERT INTO messages (id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to, references_json, thread_id, subject, from_name, from_addr, to_addrs, cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment, size_bytes, eml_rel_path, content_sha256, sync_state, search_norm, norm_subject)
                 VALUES ('m_v12_compat', 'a1', 'f1', NULL, '<compat@y.com>', NULL, '[]', 'thr_compat', 'Compat', NULL, 'x@y.com', 'a@b.com', '', 1790100000, '', 0, 0, 0, 64, '', '', 'full', 'compat', 'compat')",
                [],
            )
            .unwrap();
        let compat_row = store.get_message_detail("m_v12_compat").unwrap().unwrap();
        assert_eq!(
            compat_row.header.sender_auth,
            rustyfox_core::model::SenderAuthStatus::Unverifiable
        );
        let after_unread: i64 = store
            .conn
            .query_row("SELECT unread_count FROM folders WHERE id = 'f1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(after_unread, before_unread);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rethread_matches_fresh_rebuild_from_eml_tree() {
        let dir = std::env::temp_dir().join(format!("rf_rethread_rebuild_{}", uuid::Uuid::new_v4().simple()));
        let db_path = dir.join("rustyfox.db");
        let eml_store = crate::EmlStore::new(&dir).unwrap();
        let store = StorageStore::open_file(&db_path).unwrap();
        let acct = Account::new_local_archive("acc_rb", "Rebuild Acc");
        store.upsert_account(&acct).unwrap();
        let fld = store.get_or_create_folder("acc_rb", "INBOX", FolderRole::Inbox).unwrap();

        let raw_samples = [
            ("e1", "Subject: Weekly Sync\r\nMessage-ID: <e1@rb.test>\r\nDate: Mon, 01 Dec 2026 09:00:00 +0000\r\nFrom: a@rb.test\r\nTo: b@rb.test\r\n\r\nOne\r\n"),
            ("e2", "Subject: Re: Weekly Sync\r\nMessage-ID: <e2@rb.test>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\nFrom: b@rb.test\r\nTo: a@rb.test\r\n\r\nTwo\r\n"),
            ("e3", "Subject: Weekly Sync\r\nMessage-ID: <e3@rb.test>\r\nDate: Mon, 08 Dec 2026 09:00:00 +0000\r\nFrom: a@rb.test\r\nTo: b@rb.test\r\n\r\nThree\r\n"),
            ("e4", "Subject: 回复：Weekly Sync\r\nMessage-ID: <e4@rb.test>\r\nDate: Mon, 08 Dec 2026 11:00:00 +0000\r\nFrom: b@rb.test\r\nTo: a@rb.test\r\n\r\nFour\r\n"),
        ];
        // Insert in scrambled order into store 1, then run rethread_account.
        for &(id, raw) in &[raw_samples[3], raw_samples[0], raw_samples[2], raw_samples[1]] {
            let (rel, sha) = eml_store.write_eml("acc_rb", "INBOX", 1_796_000_000, id, raw.as_bytes()).unwrap();
            let detail = rustyfox_core::eml::parse_eml_bytes(
                raw.as_bytes(),
                rustyfox_core::eml::ParseEmlParams {
                    id: id.into(),
                    account_id: "acc_rb",
                    folder_id: &fld.id,
                    imap_uid: None,
                    eml_rel_path: rel,
                    content_sha256: sha,
                    is_read: true,
                    is_starred: false,
                },
            );
            store.insert_message(&detail).unwrap();
        }
        store.rethread_account("acc_rb").unwrap();

        let groups_of = |s: &StorageStore| -> Vec<Vec<String>> {
            let mut by_tid: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
            for m in s.search_messages("", 100).unwrap() {
                if m.sync_state == MessageSyncState::Full {
                    by_tid
                        .entry(m.thread_id)
                        .or_default()
                        .push(m.rfc_message_id.unwrap_or(m.id));
                }
            }
            let mut groups: Vec<Vec<String>> = by_tid
                .into_values()
                .map(|mut v| {
                    v.sort();
                    v
                })
                .collect();
            groups.sort();
            groups
        };
        let groups_after_rethread = groups_of(&store);
        assert_eq!(
            groups_after_rethread,
            vec![
                vec!["<e1@rb.test>".to_string(), "<e2@rb.test>".to_string()],
                vec!["<e3@rb.test>".to_string(), "<e4@rb.test>".to_string()],
            ]
        );

        // Rebuild from scratch on a brand-new SQLite DB from the same Mail/ tree.
        drop(store);
        std::fs::remove_file(&db_path).unwrap();
        let fresh = StorageStore::open_file(&db_path).unwrap();
        crate::mbox::rebuild_index(&fresh, &eml_store, 100).unwrap();
        assert_eq!(groups_of(&fresh), groups_after_rethread);

        drop(fresh);
        let _ = std::fs::remove_dir_all(&dir);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]
        #[test]
        fn prop_rethread_account_is_order_invariant(
            specs in proptest::collection::vec(
                (0u8..2, proptest::bool::ANY, 0i64..20, proptest::option::of(0usize..10)),
                2..10
            ),
            perm_seed in proptest::prelude::any::<u64>(),
        ) {
            let base_ts = 1_790_000_000i64;
            let build_msgs = || -> Vec<MessageDetail> {
                specs.iter().enumerate().map(|(i, &(topic, is_rep, day_off, parent_opt))| {
                    let base_subj = if topic == 0 { "日报" } else { "预算审阅" };
                    let subject = if is_rep { format!("Re: {base_subj}") } else { base_subj.to_string() };
                    let irt = parent_opt
                        .filter(|&p| p < i)
                        .map(|p| format!("<m{p}@prop.test>"));
                    MessageDetail {
                        header: MessageHeader {
                            id: format!("m{i}"),
                            account_id: "acc_p".into(),
                            folder_id: "fld_p".into(),
                            imap_uid: None,
                            rfc_message_id: Some(format!("<m{i}@prop.test>")),
                            in_reply_to: irt.clone(),
                            references: irt.into_iter().collect(),
                            thread_id: format!("thr_m{i}"),
                            subject,
                            from_name: None,
                            from_addr: "u@prop.test".into(),
                            to_addrs: "v@prop.test".into(),
                            cc_addrs: String::new(),
                            date_ts: base_ts + day_off * 3600 + i as i64,
                            snippet: String::new(),
                            is_read: true,
                            is_starred: false,
                            has_attachment: false,
                            size_bytes: 128,
                            eml_rel_path: format!("Mail/acc_p/INBOX/2026-12/m{i}.eml"),
                            content_sha256: format!("sha_{i}"),
                            sync_state: MessageSyncState::Full,
                            sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                        },
                        text_body: "x".into(),
                        html_body: None,
                        attachments: vec![],
                    }
                }).collect()
            };

            let run_order = |order: &[usize]| -> Vec<Vec<String>> {
                let store = StorageStore::open_in_memory().unwrap();
                store.upsert_account(&Account::new_local_archive("acc_p", "P")).unwrap();
                let fld = store.get_or_create_folder("acc_p", "INBOX", FolderRole::Inbox).unwrap();
                let mut msgs = build_msgs();
                for m in &mut msgs {
                    m.header.folder_id = fld.id.clone();
                }
                for &idx in order {
                    store.insert_message(&msgs[idx]).unwrap();
                }
                store.rethread_account("acc_p").unwrap();
                let mut by_tid: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
                for m in store.search_messages("", 100).unwrap() {
                    by_tid.entry(m.thread_id).or_default().push(m.id);
                }
                let mut groups: Vec<Vec<String>> = by_tid.into_values().map(|mut v| { v.sort(); v }).collect();
                groups.sort();
                groups
            };

            let forward: Vec<usize> = (0..specs.len()).collect();
            let mut scrambled = forward.clone();
            let mut state = perm_seed.wrapping_add(1);
            for i in (1..scrambled.len()).rev() {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let j = (state as usize) % (i + 1);
                scrambled.swap(i, j);
            }
            proptest::prop_assert_eq!(run_order(&forward), run_order(&scrambled));
        }
    }

    #[test]
    fn folder_sync_snapshot_persists_and_clears_on_lifecycle_events() {
        let dir = std::env::temp_dir().join(format!("rf_snap_life_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = Account::new_local_archive("acc_snap", "Snap");
        store.upsert_account(&acct).unwrap();
        let fld = store
            .get_or_create_folder("acc_snap", "Projects", FolderRole::Custom)
            .unwrap();
        let trash = store
            .get_or_create_folder("acc_snap", "Trash", FolderRole::Trash)
            .unwrap();

        let snap = FolderSyncSnapshot {
            status_messages: Some(12),
            status_uidnext: Some(45),
            status_unseen: Some(3),
            highest_modseq: Some(9001),
            sync_complete: true,
            last_full_reconcile_at: 1_797_000_000,
            sync_policy_fingerprint: "fp_v1".into(),
        };
        store.save_folder_sync_snapshot(&fld.id, &snap).unwrap();
        assert_eq!(store.get_folder_sync_snapshot(&fld.id).unwrap(), snap);

        // rename_folder clears snapshot
        store.rename_folder(&fld.id, "Projects2", "Projects2").unwrap();
        assert_eq!(
            store.get_folder_sync_snapshot(&fld.id).unwrap(),
            FolderSyncSnapshot::default()
        );

        // clear_folder_imap_uids clears snapshot
        store.save_folder_sync_snapshot(&fld.id, &snap).unwrap();
        store.clear_folder_imap_uids(&fld.id, Some(99)).unwrap();
        assert_eq!(
            store.get_folder_sync_snapshot(&fld.id).unwrap(),
            FolderSyncSnapshot::default()
        );

        // empty_trash_folder_db_only clears snapshot
        store.save_folder_sync_snapshot(&trash.id, &snap).unwrap();
        store.empty_trash_folder_db_only(&trash.id).unwrap();
        assert_eq!(
            store.get_folder_sync_snapshot(&trash.id).unwrap(),
            FolderSyncSnapshot::default()
        );

        // rebuild_index clears snapshots
        store.save_folder_sync_snapshot(&fld.id, &snap).unwrap();
        crate::mbox::rebuild_index(&store, &eml_store, 100).unwrap();
        assert_eq!(
            store.get_folder_sync_snapshot(&fld.id).unwrap(),
            FolderSyncSnapshot::default()
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_account_cleans_maintenance_tasks_and_keeps_other_accounts_and_audit_log() {
        let dir = std::env::temp_dir().join(format!("rf_del_maint_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();

        let a_del = Account::new_local_archive("acc_del", "To Delete");
        let a_keep = Account::new_local_archive("acc_keep", "To Keep");
        store.upsert_account(&a_del).unwrap();
        store.upsert_account(&a_keep).unwrap();

        store.upsert_maintenance_task("rethread_v022", "acc_del", "done", 10, 10).unwrap();
        store.upsert_maintenance_task("sender_auth_v022", "acc_del", "done", 10, 10).unwrap();
        store.upsert_maintenance_task("rethread_v022", "acc_keep", "done", 5, 5).unwrap();
        store.upsert_maintenance_task("sender_auth_v022", "acc_keep", "done", 5, 5).unwrap();

        // Global filter + per-account filters
        let mk_filter = |id: &str, acct: Option<&str>| FilterRule {
            id: id.into(),
            name: id.into(),
            enabled: true,
            priority: 0,
            match_mode: FilterMatchMode::All,
            account_id: acct.map(Into::into),
            conditions: vec![],
            actions: vec![],
            stop_processing: false,
            created_at: 1,
            updated_at: 1,
        };
        store.upsert_filter(&mk_filter("f_del", Some("acc_del"))).unwrap();
        store.upsert_filter(&mk_filter("f_keep", Some("acc_keep"))).unwrap();
        store.upsert_filter(&mk_filter("f_global", None)).unwrap();

        // Audit log entry for acc_del must be preserved for security/rate-limiting integrity
        store
            .record_mcp_audit(&crate::McpAuditRecord {
                ts: 100,
                transport: "http",
                tool_name: "send_email",
                account_id: Some("acc_del"),
                args_digest: "deadbeef",
                allowed: true,
                outcome: "ok",
                detail: "",
            })
            .unwrap();

        assert!(store.delete_account("acc_del", true).unwrap());

        assert!(
            store.get_maintenance_task_status("rethread_v022", "acc_del").unwrap().is_none(),
            "rethread_v022 row for deleted account must be removed"
        );
        assert!(
            store.get_maintenance_task_status("sender_auth_v022", "acc_del").unwrap().is_none(),
            "sender_auth_v022 row for deleted account must be removed"
        );
        assert_eq!(
            store.get_maintenance_task_status("rethread_v022", "acc_keep").unwrap().as_deref(),
            Some("done")
        );
        assert_eq!(
            store.get_maintenance_task_status("sender_auth_v022", "acc_keep").unwrap().as_deref(),
            Some("done")
        );

        let filter_ids: Vec<String> = store.list_filters().unwrap().into_iter().map(|f| f.id).collect();
        assert!(!filter_ids.contains(&"f_del".to_string()));
        assert!(filter_ids.contains(&"f_keep".to_string()));
        assert!(filter_ids.contains(&"f_global".to_string()));

        // mcp_audit_log intentionally retains entries for deleted accounts
        let audits = store.list_mcp_audit_log(20).unwrap();
        assert!(audits.iter().any(|a| a.account_id.as_deref() == Some("acc_del")));

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migration_0015_cleans_existing_orphan_rows_and_enforces_maintenance_fk() {
        let dir = std::env::temp_dir().join(format!("rf_mig15_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");

        // Build a v0.3.1 (user_version=14) database with existing orphan records
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for sql in [
                super::MIGRATION_0001,
                super::MIGRATION_0002,
                super::MIGRATION_0003,
                super::MIGRATION_0004,
                super::MIGRATION_0005,
                super::MIGRATION_0006,
                super::MIGRATION_0007,
                super::MIGRATION_0008,
                super::MIGRATION_0009,
                super::MIGRATION_0010,
                super::MIGRATION_0011,
                super::MIGRATION_0012,
                super::MIGRATION_0013,
                super::MIGRATION_0014,
            ] {
                conn.execute_batch(sql).unwrap();
            }
            conn.execute_batch("PRAGMA user_version = 14;").unwrap();

            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, created_at) VALUES ('acc_live', 'local_archive', 'live@local', 'Live', 1)",
                [],
            )
            .unwrap();
            // Existing orphans left by v0.3.1 bug
            conn.execute(
                "INSERT INTO maintenance_tasks (task_name, account_id, status, progress, total, updated_at) VALUES ('rethread_v022', 'acc_ghost', 'done', 800, 800, 100)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO maintenance_tasks (task_name, account_id, status, progress, total, updated_at) VALUES ('sender_auth_v022', 'acc_ghost', 'done', 800, 800, 100)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO maintenance_tasks (task_name, account_id, status, progress, total, updated_at) VALUES ('rethread_v022', 'acc_live', 'done', 5, 5, 100)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO outbox_messages (id, account_id, rfc_message_id, eml_rel_path, content_sha256, status, not_before, created_at, updated_at) VALUES ('ob_ghost', 'acc_ghost', '<g@x>', 'Outbox/g.eml', 'sha', 'failed', 0, 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO outbox_messages (id, account_id, rfc_message_id, eml_rel_path, content_sha256, status, not_before, created_at, updated_at) VALUES ('ob_live', 'acc_live', '<l@x>', 'Outbox/l.eml', 'sha', 'failed', 0, 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO filters (id, name, account_id, created_at, updated_at) VALUES ('flt_ghost', 'Ghost', 'acc_ghost', 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO filters (id, name, account_id, created_at, updated_at) VALUES ('flt_global', 'Global', NULL, 1, 1)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mcp_audit_log (ts, transport, tool_name, account_id, args_digest, allowed, outcome) VALUES (100, 'http', 'send_email', 'acc_ghost', 'abc', 1, 'ok')",
                [],
            )
            .unwrap();
        }

        // Opening via StorageStore upgrades schema to v15 and cleans orphans
        let store = StorageStore::open_file(&db_path).unwrap();
        assert!(store.get_maintenance_task_status("rethread_v022", "acc_ghost").unwrap().is_none());
        assert!(store.get_maintenance_task_status("sender_auth_v022", "acc_ghost").unwrap().is_none());
        assert_eq!(
            store.get_maintenance_task_status("rethread_v022", "acc_live").unwrap().as_deref(),
            Some("done")
        );
        assert!(store.list_outbox_messages(Some("acc_ghost"), None).unwrap().is_empty());
        assert_eq!(store.list_outbox_messages(Some("acc_live"), None).unwrap().len(), 1);
        let filter_ids: Vec<String> = store.list_filters().unwrap().into_iter().map(|f| f.id).collect();
        assert!(!filter_ids.contains(&"flt_ghost".to_string()));
        assert!(filter_ids.contains(&"flt_global".to_string()));
        assert!(store.list_mcp_audit_log(10).unwrap().iter().any(|a| a.account_id.as_deref() == Some("acc_ghost")));

        // FK constraint must reject writing maintenance_tasks for a deleted/non-existent account
        assert!(
            store.upsert_maintenance_task("rethread_v022", "acc_ghost", "running", 0, 0).is_err(),
            "maintenance_tasks must enforce FK to accounts(id)"
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stage1_search_repro_cc_compat_codes_and_filters() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account::new_local_archive("acc_repro", "Repro Account");
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_repro".into(),
                account_id: "acc_repro".into(),
                imap_name: "INBOX".into(),
                display_name: "收件箱".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        let now = Utc::now().timestamp();
        let ts_dec07 = iso_date_start_ts("2026-12-07").unwrap() + 3600;
        let ts_dec10 = iso_date_start_ts("2026-12-10").unwrap() + 3600;

        let make_msg = |id: &str,
                        subject: &str,
                        from_name: &str,
                        from_addr: &str,
                        cc_addrs: &str,
                        date_ts: i64,
                        size_bytes: u64,
                        text_body: &str,
                        attachments: Vec<AttachmentMeta>| {
            MessageDetail {
                header: MessageHeader {
                    id: id.into(),
                    account_id: "acc_repro".into(),
                    folder_id: "fld_repro".into(),
                    imap_uid: None,
                    rfc_message_id: Some(format!("<{id}@repro.test>")),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: format!("thr_{id}"),
                    subject: subject.into(),
                    from_name: Some(from_name.into()),
                    from_addr: from_addr.into(),
                    to_addrs: "bob@repro.test".into(),
                    cc_addrs: cc_addrs.into(),
                    date_ts,
                    snippet: text_body.chars().take(60).collect(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: attachments.iter().any(|a| !a.is_inline),
                    size_bytes,
                    eml_rel_path: String::new(),
                    content_sha256: format!("sha_{id}"),
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: text_body.into(),
                html_body: None,
                attachments,
            }
        };

        // Mail 1: Carol in CC only, PKG-3 in subject/body, dated 2026-12-07, size 2 MiB, PDF attachment
        store
            .insert_message(&make_msg(
                "m1",
                "PKG-3 Review Kickoff",
                "Alan",
                "alan@repro.test",
                "Carol Wang <carol@repro.test>",
                ts_dec07,
                2 * 1024 * 1024,
                "Please review PKG-3 scope and confirm deliverables.",
                vec![AttachmentMeta {
                    id: "att1".into(),
                    message_id: "m1".into(),
                    filename: "Datasheet_PKG-3.pdf".into(),
                    content_type: "application/pdf".into(),
                    size_bytes: 512 * 1024,
                    content_id: None,
                    part_index: 0,
                    imap_section: None,
                    is_cached: true,
                    is_inline: false,
                }],
            ))
            .unwrap();

        // Mail 2: QX-042 in body, dated 2026-12-10, size 200 KiB, Excel attachment
        store
            .insert_message(&make_msg(
                "m2",
                "Valve Spec Update",
                "David",
                "david@repro.test",
                "",
                ts_dec10,
                200 * 1024,
                "Updated inspection checklist for QX-042 assembly unit.",
                vec![AttachmentMeta {
                    id: "att2".into(),
                    message_id: "m2".into(),
                    filename: "QX-042_List.xlsx".into(),
                    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into(),
                    size_bytes: 64 * 1024,
                    content_id: None,
                    part_index: 0,
                    imap_section: None,
                    is_cached: true,
                    is_inline: false,
                }],
            ))
            .unwrap();

        // Mail 3: Recent message (2 days ago) with PKG-30 (boundary negative test!)
        store
            .insert_message(&make_msg(
                "m3",
                "PKG-30 Recent Dispatch",
                "Eve",
                "eve@repro.test",
                "",
                now - 2 * 86_400,
                50 * 1024,
                "Package PKG-30 shipped recently.",
                vec![],
            ))
            .unwrap();

        // Mail 4: Old message (20 days ago) with QX 042 (space separated)
        store
            .insert_message(&make_msg(
                "m4",
                "Archive QX 042 Notes",
                "Frank",
                "frank@repro.test",
                "",
                now - 20 * 86_400,
                3 * 1024 * 1024,
                "Historical record for QX 042 assembly.",
                vec![],
            ))
            .unwrap();

        // A: Carol in CC only must hit directly without cc:
        assert_eq!(store.search_messages("Carol", 10).unwrap().len(), 1, "A: Carol in CC");
        assert!(
            store.search_messages("ca", 10).unwrap().iter().any(|m| m.id == "m1"),
            "A: 2-char CC still hits m1"
        );
        assert_eq!(store.search_messages("cc:carol", 10).unwrap().len(), 1, "A: cc:carol still works");
        // B: Chinese colon, full-width, flexible dates, relative date
        assert_eq!(store.search_messages("from：Alan", 10).unwrap().len(), 1, "B: from：Alan");
        let fw_ids: Vec<String> = store.search_messages("ＰＫＧ-3", 10).unwrap().into_iter().map(|m| m.id).collect();
        let hw_ids: Vec<String> = store.search_messages("PKG-3", 10).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(fw_ids, hw_ids, "B: full-width ＰＫＧ-3 equals half-width PKG-3");
        assert!(fw_ids.contains(&"m1".to_string()), "B: ＰＫＧ-3 hits m1");
        assert_eq!(store.search_messages("before:2026/12/08", 10).unwrap().len(), 1, "B: before:2026/12/08");
        assert_eq!(store.search_messages("after:2026-12-9", 10).unwrap().len(), 3, "B: after:2026-12-9");
        assert_eq!(store.search_messages("after:7d", 10).unwrap().len(), 1, "B: after:7d");
        assert_eq!(store.search_messages("before:7d", 10).unwrap().len(), 3, "B: before:7d");
        assert_eq!(store.search_messages("after:2026-13-40", 10).unwrap().len(), 0, "B/C: invalid date fails closed");
        // D: Code variants & boundary
        let pkg3_hits: Vec<String> = store.search_messages("PKG3", 10).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(pkg3_hits, vec!["m1".to_string()], "D: PKG3 hits PKG-3 and NOT PKG-30");
        let qx042_hits: Vec<String> = store.search_messages("QX042", 10).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(qx042_hits.len(), 2, "D: QX042 hits QX-042 and QX 042");
        // G: filename:, filetype:, larger:, smaller:
        assert_eq!(store.search_messages("filename:Datasheet", 10).unwrap().len(), 1, "G: filename:Datasheet");
        assert_eq!(store.search_messages("filetype:excel", 10).unwrap().len(), 1, "G: filetype:excel");
        assert_eq!(store.search_messages("larger:1M", 10).unwrap().len(), 2, "G: larger:1M");
        assert_eq!(store.search_messages("smaller:100K", 10).unwrap().len(), 1, "G: smaller:100K");
    }

    #[test]
    fn stage1_migration_v15_to_v16_cc_codes_fullwidth_and_rollback() {
        let dir = std::env::temp_dir().join(format!("rustyfox_mig_v16_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");

        // Build a genuine v15 database on disk with legacy 7-column messages_fts (no cc_addrs, no code_tokens)
        {
            let raw = Connection::open(&db_path).unwrap();
            raw.execute_batch(super::MIGRATION_0001).unwrap();
            raw.execute_batch(super::MIGRATION_0002).unwrap();
            raw.execute_batch(super::MIGRATION_0003).unwrap();
            raw.execute_batch(super::MIGRATION_0004).unwrap();
            raw.execute_batch(super::MIGRATION_0005).unwrap();
            raw.execute_batch(super::MIGRATION_0006).unwrap();
            raw.execute_batch(super::MIGRATION_0007).unwrap();
            raw.execute_batch(super::MIGRATION_0008).unwrap();
            raw.execute_batch(super::MIGRATION_0009).unwrap();
            raw.execute_batch(super::MIGRATION_0010).unwrap();
            raw.execute_batch(super::MIGRATION_0011).unwrap();
            raw.execute_batch(super::MIGRATION_0012).unwrap();
            raw.execute_batch(super::MIGRATION_0013).unwrap();
            raw.execute_batch(super::MIGRATION_0014).unwrap();
            raw.execute_batch(super::MIGRATION_0015).unwrap();
            raw.execute_batch("PRAGMA user_version = 15;").unwrap();

            raw.execute(
                "INSERT INTO accounts (id, kind, email, display_name, created_at)
                 VALUES ('acc_v15', 'imap', 'user@v15.test', 'User', 100)",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                 VALUES ('fld_v15', 'acc_v15', 'INBOX', '收件箱', 'inbox')",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO messages (
                    id, account_id, folder_id, thread_id, subject, from_name, from_addr,
                    to_addrs, cc_addrs, date_ts, snippet, has_attachment, size_bytes, search_norm
                 ) VALUES (
                    'legacy_v15_1', 'acc_v15', 'fld_v15', 'thr_1',
                    '关于 ＰＫＧ-3 与 QX 042 的评审', 'Alan', 'alan@v15.test',
                    'bob@v15.test', 'Carol Lin <carol@v15.test>', 1700000000, '评审摘要', 1, 2048,
                    '关于 ｐｋｇ-3 与 qx 042 的评审 alan alan@v15.test bob@v15.test carol lin <carol@v15.test> 请看正文'
                 )",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO message_bodies (message_id, text_body, html_body)
                 VALUES ('legacy_v15_1', '请看正文，含 QX 042 参数与 ＰＫＧ-3 附件。', NULL)",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, part_index, is_inline)
                 VALUES ('att_v15_1', 'legacy_v15_1', 'Spec_QX-042.pdf', 'application/pdf', 1024, 0, 0)",
                [],
            )
            .unwrap();
            raw.execute(
                "INSERT INTO attachments (id, message_id, filename, content_type, size_bytes, part_index, is_inline)
                 VALUES ('att_v15_inline', 'legacy_v15_1', 'inline_logo.png', 'image/png', 256, 1, 1)",
                [],
            )
            .unwrap();
            let rowid: i64 = raw
                .query_row("SELECT rowid FROM messages WHERE id = 'legacy_v15_1'", [], |r| r.get(0))
                .unwrap();
            raw.execute(
                "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, text_body, attachment_names)
                 VALUES (?1, 'legacy_v15_1', '关于 ＰＫＧ-3 与 QX 042 的评审', 'Alan alan@v15.test', 'bob@v15.test', '请看正文', 'Spec_QX-042.pdf')",
                params![rowid],
            )
            .unwrap();
        }

        // Open via StorageStore -> atomically upgrades v15 -> v16 without re-sync
        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store.conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

        let msg_cnt: i64 = store.conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap();
        let fts_cnt: i64 = store.conn.query_row("SELECT COUNT(*) FROM messages_fts", [], |r| r.get(0)).unwrap();
        assert_eq!(msg_cnt, 1);
        assert_eq!(fts_cnt, 1);

        // Immediately searchable without re-sync: CC, code variants, full-width!
        assert_eq!(store.search_messages("Carol", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("carol@v15.test", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("PKG3", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("PKG-3", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("QX042", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("QX-042", 10).unwrap().len(), 1);
        // Inline logo must not be indexed in attachment_names
        assert!(store.search_messages("inline_logo", 10).unwrap().is_empty());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);

        // Verify rollback safety: if migration 0016 fails mid-transaction, user_version stays 15 and data stays intact.
        let dir_rb = std::env::temp_dir().join(format!("rustyfox_mig_rb_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir_rb).unwrap();
        let rb_path = dir_rb.join("rustyfox.db");
        {
            let raw = Connection::open(&rb_path).unwrap();
            raw.execute_batch(super::MIGRATION_0001).unwrap();
            raw.execute_batch(super::MIGRATION_0002).unwrap();
            raw.execute_batch(super::MIGRATION_0003).unwrap();
            raw.execute_batch(super::MIGRATION_0004).unwrap();
            raw.execute_batch(super::MIGRATION_0005).unwrap();
            raw.execute_batch(super::MIGRATION_0006).unwrap();
            raw.execute_batch(super::MIGRATION_0007).unwrap();
            raw.execute_batch(super::MIGRATION_0008).unwrap();
            raw.execute_batch(super::MIGRATION_0009).unwrap();
            raw.execute_batch(super::MIGRATION_0010).unwrap();
            raw.execute_batch(super::MIGRATION_0011).unwrap();
            raw.execute_batch(super::MIGRATION_0012).unwrap();
            raw.execute_batch(super::MIGRATION_0013).unwrap();
            raw.execute_batch(super::MIGRATION_0014).unwrap();
            raw.execute_batch(super::MIGRATION_0015).unwrap();
            raw.execute_batch("PRAGMA user_version = 15;").unwrap();
            raw.execute(
                "INSERT INTO accounts (id, kind, email, display_name, created_at) VALUES ('a1', 'imap', 'a@b.c', 'A', 1)",
                [],
            )
            .unwrap();
            // Sabotage by dropping `attachments` table so v16 SELECT fails inside the migration transaction.
            raw.execute_batch("DROP TABLE attachments;").unwrap();
        }
        assert!(StorageStore::open_file(&rb_path).is_err(), "sabotaged migration must fail");
        {
            let verify = Connection::open(&rb_path).unwrap();
            let ver: i64 = verify.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
            assert_eq!(ver, 15, "failed v16 migration must roll back user_version to 15");
            let acct_cnt: i64 = verify.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0)).unwrap();
            assert_eq!(acct_cnt, 1, "existing data must remain intact after rollback");
        }
        let _ = std::fs::remove_dir_all(&dir_rb);
    }

    #[test]
    fn stage1_code_variants_matrix_and_boundaries() {
        let store = StorageStore::open_in_memory().unwrap();
        store.upsert_account(&Account::new_local_archive("acc_code", "Code")).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_code".into(),
                account_id: "acc_code".into(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        let add = |id: &str, subject: &str, body: &str, att_name: Option<&str>| {
            let atts = att_name
                .map(|fnm| {
                    vec![AttachmentMeta {
                        id: format!("att_{id}"),
                        message_id: id.into(),
                        filename: fnm.into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 100,
                        content_id: None,
                        part_index: 0,
                        imap_section: None,
                        is_cached: true,
                        is_inline: false,
                    }]
                })
                .unwrap_or_default();
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: id.into(),
                        account_id: "acc_code".into(),
                        folder_id: "fld_code".into(),
                        imap_uid: None,
                        rfc_message_id: Some(format!("<{id}@code.test>")),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("thr_{id}"),
                        subject: subject.into(),
                        from_name: Some("Eng".into()),
                        from_addr: "eng@code.test".into(),
                        to_addrs: "me@code.test".into(),
                        cc_addrs: String::new(),
                        date_ts: 1700000000,
                        snippet: body.into(),
                        is_read: false,
                        is_starred: false,
                        has_attachment: !atts.is_empty(),
                        size_bytes: 512,
                        eml_rel_path: String::new(),
                        content_sha256: format!("sha_{id}"),
                        sync_state: MessageSyncState::Full,
                        sender_auth: SenderAuthStatus::Unverifiable,
                    },
                    text_body: body.into(),
                    html_body: None,
                    attachments: atts,
                })
                .unwrap();
        };

        add("qx_compact", "Check QX042", "Body QX042 ready", None);
        add("qx_dash", "Check QX-042", "Body QX-042 ready", None);
        add("qx_space", "Check QX 042", "Body QX 042 ready", None);
        add("qx_0420", "Check QX-0420", "Body QX-0420 other", None);

        add("pkg_compact", "Item PKG3", "Body PKG3", Some("PKG3_spec.pdf"));
        add("pkg_dash", "Item PKG-3", "Body PKG-3", Some("PKG-3_spec.pdf"));
        add("pkg_space", "Item PKG 3", "Body PKG 3", None);
        add("pkg_30_dash", "Item PKG-30", "Body PKG-30", Some("PKG-30_spec.pdf"));
        add("pkg_30_compact", "Item PKG30", "Body PKG30", None);
        add("pkg_3a", "Item PKG-3A", "Body PKG-3A", None);
        add("short_p3", "Pump P-3", "Check P-3 seal", None);
        add("short_p30", "Pump P-30", "Check P-30 seal", None);

        let ids_for = |q: &str| -> Vec<String> {
            let mut v: Vec<String> = store.search_messages(q, 50).unwrap().into_iter().map(|m| m.id).collect();
            v.sort();
            v
        };

        // QX042 / QX-042 / "QX 042" / QX 042 all hit the 3 QX042 variants; QX042 & "QX 042" exclude QX-0420
        let qx_expected = vec!["qx_compact".to_string(), "qx_dash".into(), "qx_space".into()];
        assert_eq!(ids_for("QX042"), qx_expected);
        assert_eq!(ids_for("\"QX 042\""), qx_expected);
        // QX-042 keeps existing literal substring matching on QX-0420 while adding QX042 & QX 042
        let qx_dash_hits = ids_for("QX-042");
        for id in &qx_expected {
            assert!(qx_dash_hits.contains(id), "QX-042 must hit {id}");
        }
        assert!(ids_for("QX 042").iter().filter(|id| qx_expected.contains(id)).count() == 3);

        // PKG3 hits PKG3, PKG-3, PKG 3, AND keeps existing substring hit on PKG30,
        // while STRICTLY NOT hitting PKG-30 or PKG-3A!
        let pkg3_hits = ids_for("PKG3");
        assert!(pkg3_hits.contains(&"pkg_compact".to_string()));
        assert!(pkg3_hits.contains(&"pkg_dash".to_string()));
        assert!(pkg3_hits.contains(&"pkg_space".to_string()));
        assert!(pkg3_hits.contains(&"pkg_30_compact".to_string()), "existing substring PKG3->PKG30 preserved");
        assert!(!pkg3_hits.contains(&"pkg_30_dash".to_string()), "PKG3 must NOT hit PKG-30");
        assert!(!pkg3_hits.contains(&"pkg_3a".to_string()), "PKG3 must NOT hit PKG-3A");

        // "PKG 3" matches all 3 PKG3 forms and neither PKG-30 nor PKG30
        assert_eq!(
            ids_for("\"PKG 3\""),
            vec!["pkg_compact".to_string(), "pkg_dash".into(), "pkg_space".into()]
        );

        // 2-char code P3 matches P-3 and NOT P-30
        assert_eq!(ids_for("P3"), vec!["short_p3".to_string()]);

        // subject:PKG3 & filename:PKG3 match PKG-3 without matching PKG-30
        let subj_hits = ids_for("subject:PKG3");
        assert!(subj_hits.contains(&"pkg_dash".to_string()));
        assert!(subj_hits.contains(&"pkg_space".to_string()));
        assert!(!subj_hits.contains(&"pkg_30_dash".to_string()));

        let fn_hits = ids_for("filename:PKG3");
        assert_eq!(fn_hits, vec!["pkg_compact".to_string(), "pkg_dash".into()]);

        // Exclusion -PKG3 excludes PKG-3 too, without excluding PKG-30
        let ex_hits = ids_for("Item -PKG3");
        assert!(!ex_hits.contains(&"pkg_dash".to_string()));
        assert!(ex_hits.contains(&"pkg_30_dash".to_string()));
    }

    #[test]
    fn stage1_attachment_filters_and_size_boundaries() {
        let store = StorageStore::open_in_memory().unwrap();
        store.upsert_account(&Account::new_local_archive("acc_g", "G")).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_g".into(),
                account_id: "acc_g".into(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        let att = |mid: &str, idx: usize, name: &str, ct: &str, is_inline: bool, cid: Option<&str>| {
            AttachmentMeta {
                id: format!("{mid}_a{idx}"),
                message_id: mid.into(),
                filename: name.into(),
                content_type: ct.into(),
                size_bytes: 1024,
                content_id: cid.map(str::to_string),
                part_index: idx,
                imap_section: None,
                is_cached: true,
                is_inline,
            }
        };

        let insert = |id: &str, size_bytes: u64, sync_state: MessageSyncState, atts: Vec<AttachmentMeta>| {
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: id.into(),
                        account_id: "acc_g".into(),
                        folder_id: "fld_g".into(),
                        imap_uid: None,
                        rfc_message_id: Some(format!("<{id}@g.test>")),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("thr_{id}"),
                        subject: format!("Msg {id}"),
                        from_name: None,
                        from_addr: "a@g.test".into(),
                        to_addrs: "b@g.test".into(),
                        cc_addrs: String::new(),
                        date_ts: 1700000000,
                        snippet: "body".into(),
                        is_read: false,
                        is_starred: false,
                        has_attachment: atts.iter().any(|a| !a.is_inline),
                        size_bytes,
                        eml_rel_path: String::new(),
                        content_sha256: format!("sha_{id}"),
                        sync_state,
                        sender_auth: SenderAuthStatus::Unverifiable,
                    },
                    text_body: "body".into(),
                    html_body: None,
                    attachments: atts,
                })
                .unwrap();
        };

        // m_same: has 报价单.pdf AND 计划.xlsx (exact 1 MiB)
        insert(
            "m_same",
            1024 * 1024,
            MessageSyncState::Full,
            vec![
                att("m_same", 0, "项目 报价单.pdf", "application/pdf", false, None),
                att("m_same", 1, "计划.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", false, None),
            ],
        );
        // m_split: has 报价单.xlsx AND other.pdf (different attachments! size = 1 MiB + 1)
        insert(
            "m_split",
            1024 * 1024 + 1,
            MessageSyncState::Full,
            vec![
                att("m_split", 0, "报价单.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", false, None),
                att("m_split", 1, "other.pdf", "application/pdf", false, None),
            ],
        );
        // m_inline_only: ONLY inline signature PNG + Word doc + CAD dwg + PPT + ZIP (size = 1 MiB - 1, headers_only)
        insert(
            "m_misc",
            1024 * 1024 - 1,
            MessageSyncState::HeadersOnly,
            vec![
                att("m_misc", 0, "sig_banner.png", "image/png", true, Some("<sig@cid>")),
                att("m_misc", 1, "cid_logo.png", "image/png", false, Some("<logo@cid>")),
                att("m_misc", 2, "spec.docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document", false, None),
                att("m_misc", 3, "deck.pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation", false, None),
                att("m_misc", 4, "bundle.zip", "application/zip", false, None),
                att("m_misc", 5, "piping.dwg", "application/octet-stream", false, None),
            ],
        );
        // m_real_img: real non-inline image attachment (size = 500 KiB)
        insert(
            "m_real_img",
            500 * 1024,
            MessageSyncState::Full,
            vec![att("m_real_img", 0, "site_photo.jpg", "image/jpeg", false, None)],
        );

        let ids_for = |q: &str| -> Vec<String> {
            let mut v: Vec<String> = store.search_messages(q, 50).unwrap().into_iter().map(|m| m.id).collect();
            v.sort();
            v
        };

        // Chinese & quoted filename:
        assert_eq!(ids_for("filename:\"项目 报价单\""), vec!["m_same".to_string()]);
        assert_eq!(ids_for("filename:报价单"), vec!["m_same".to_string(), "m_split".into()]);

        // Same-attachment rule for filename: + single filetype:
        assert_eq!(
            ids_for("filename:报价单 filetype:pdf"),
            vec!["m_same".to_string()],
            "filename: + single filetype: must match the SAME non-inline attachment"
        );
        // Multiple distinct filetype: filters match emails carrying BOTH types
        assert_eq!(
            ids_for("filetype:pdf filetype:excel"),
            vec!["m_same".to_string(), "m_split".into()]
        );

        // Inline images excluded from both filename: and filetype:image
        assert!(ids_for("filename:sig_banner").is_empty());
        assert!(ids_for("filename:cid_logo").is_empty());
        assert_eq!(ids_for("filetype:image"), vec!["m_real_img".to_string()]);
        assert_eq!(ids_for("filetype:图片"), vec!["m_real_img".to_string()]);

        // All categories & specific extensions
        assert_eq!(ids_for("filetype:word"), vec!["m_misc".to_string()]);
        assert_eq!(ids_for("filetype:ppt"), vec!["m_misc".to_string()]);
        assert_eq!(ids_for("filetype:archive"), vec!["m_misc".to_string()]);
        assert_eq!(ids_for("filetype:dwg"), vec!["m_misc".to_string()]);
        assert_eq!(ids_for("filetype:.pptx"), vec!["m_misc".to_string()]);

        // Size boundaries: strict > for larger:, strict < for smaller:, works on headers_only too
        assert_eq!(ids_for("larger:1M"), vec!["m_split".to_string()]);
        assert_eq!(ids_for("smaller:1M"), vec!["m_misc".to_string(), "m_real_img".into()]);
        assert_eq!(ids_for("larger:600K smaller:1M"), vec!["m_misc".to_string()]);
    }

    #[test]
    fn stage1_match_contexts_single_and_thread_modes() {
        let store = StorageStore::open_in_memory().unwrap();
        store.upsert_account(&Account::new_local_archive("acc_e", "E")).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_e".into(),
                account_id: "acc_e".into(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        // Thread with 2 messages: older m_old matches QX-042 in HTML-only body; newer m_new just says "Approved!"
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m_old".into(),
                    account_id: "acc_e".into(),
                    folder_id: "fld_e".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<old@e.test>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_e1".into(),
                    subject: "Equipment Sign-off".into(),
                    from_name: Some("Alice".into()),
                    from_addr: "alice@e.test".into(),
                    to_addrs: "bob@e.test".into(),
                    cc_addrs: "Carol <carol@e.test>".into(),
                    date_ts: 1700000100,
                    snippet: "Equipment signoff summary".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 1000,
                    eml_rel_path: String::new(),
                    content_sha256: "sha_old".into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: String::new(),
                html_body: Some(
                    "<html><body><script>evil()</script><p>Leading context text before the critical valve <b>QX-042</b> inspection sign-off note.</p></body></html>".into(),
                ),
                attachments: vec![],
            })
            .unwrap();

        // Manually inject QX-042 into FTS/text_body? Note: in real ingest, parse_eml extracts text_body from HTML;
        // let's test HTML-in-text_body + HTML-only via update so both match!
        store
            .upgrade_message_to_body_only(
                "m_old",
                "<div><script>evil()</script>Leading context text before the critical valve <b>QX-042</b> inspection sign-off note.</div>",
                Some("<p>QX-042</p>"),
                "Equipment signoff summary",
                None,
            )
            .unwrap();

        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m_new".into(),
                    account_id: "acc_e".into(),
                    folder_id: "fld_e".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<new@e.test>".into()),
                    in_reply_to: Some("<old@e.test>".into()),
                    references: vec!["<old@e.test>".into()],
                    thread_id: "thr_e1".into(),
                    subject: "Re: Equipment Sign-off".into(),
                    from_name: Some("Bob".into()),
                    from_addr: "bob@e.test".into(),
                    to_addrs: "alice@e.test".into(),
                    cc_addrs: String::new(),
                    date_ts: 1700000200,
                    snippet: "Approved, thanks!".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 500,
                    eml_rel_path: String::new(),
                    content_sha256: "sha_new".into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: "Approved, thanks!".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();

        // Single-message mode: body hit excerpt is plain text (no HTML tags)
        let (rows, total) = store.search_messages_page("QX042", None, None, 20, 0).unwrap();
        assert_eq!(total, 1);
        let ctxs = store.compute_match_contexts_for_messages("QX042", &rows).unwrap();
        let c = ctxs.get("m_old").expect("m_old match context");
        assert_eq!(c.matched_field, rustyfox_core::search::SearchMatchField::Body);
        assert!(c.excerpt.contains("QX-042"));
        assert!(!c.excerpt.contains('<'));
        assert!(!c.excerpt.contains("evil()"));

        // Thread mode: latest_message is m_new ("Approved"), but match context locates m_old!
        let (threads, t_total) = store
            .search_threads_page("QX042", None, None, MessageSortBy::DateDesc, 20, 0)
            .unwrap();
        assert_eq!(t_total, 1);
        assert_eq!(threads[0].latest_message.id, "m_new");
        let t_ctxs = store
            .compute_match_contexts_for_threads("QX042", None, None, None, None, None, &threads)
            .unwrap();
        let tc = t_ctxs.get(&threads[0].thread_id).expect("thread match context");
        assert_eq!(tc.matched_message_id, "m_old");
        assert_eq!(tc.matched_field, rustyfox_core::search::SearchMatchField::Body);
        assert!(tc.excerpt.contains("QX-042"));

        // CC-only hit reports Cc and falls back to snippet
        let (cc_rows, _) = store.search_messages_page("Carol", None, None, 20, 0).unwrap();
        let cc_ctxs = store.compute_match_contexts_for_messages("Carol", &cc_rows).unwrap();
        let cc = cc_ctxs.get("m_old").expect("cc context");
        assert_eq!(cc.matched_field, rustyfox_core::search::SearchMatchField::Cc);
        assert_eq!(cc.excerpt, "Equipment signoff summary");

        // Empty query produces empty match_contexts
        assert!(store.compute_match_contexts_for_messages("", &rows).unwrap().is_empty());
    }

    #[test]
    fn stage1_local_coverage_signals() {
        use rustyfox_core::model::{AccountKind, AccountSyncPolicy, SyncDownloadScope, SyncTimeWindow, TlsMode};
        use rustyfox_core::search::LocalCoverageReason;

        let store = StorageStore::open_in_memory().unwrap();

        // 1. LocalArchive only -> always complete
        store.upsert_account(&Account::new_local_archive("acc_loc", "Local")).unwrap();
        let cov_loc = store.get_search_local_coverage(Some("acc_loc"), None, None).unwrap();
        assert!(!cov_loc.may_be_incomplete);
        assert!(!cov_loc.has_imap_accounts);

        // 2. Online IMAP account with zero folders -> NeverSynced
        store
            .upsert_account(&Account {
                id: "acc_imap".into(),
                kind: AccountKind::Imap,
                email: "me@imap.test".into(),
                display_name: "Me".into(),
                imap_host: "imap.test".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.test".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "me@imap.test".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .unwrap();
        let cov_new = store.get_search_local_coverage(Some("acc_imap"), None, None).unwrap();
        assert!(cov_new.may_be_incomplete);
        assert!(cov_new.has_imap_accounts);
        assert!(cov_new.reasons.contains(&LocalCoverageReason::NeverSynced));

        // 3. Add fully synced Inbox -> complete!
        store
            .upsert_folder(&Folder {
                id: "fld_imap_in".into(),
                account_id: "acc_imap".into(),
                imap_name: "INBOX".into(),
                display_name: "收件箱".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 10,
                unread_count: 0,
            })
            .unwrap();
        store.mark_folder_sync_initialized("fld_imap_in").unwrap();
        store
            .save_folder_sync_snapshot(
                "fld_imap_in",
                &FolderSyncSnapshot {
                    status_messages: Some(10),
                    status_uidnext: Some(11),
                    status_unseen: Some(0),
                    highest_modseq: Some(1),
                    sync_complete: true,
                    last_full_reconcile_at: 1700000000,
                    sync_policy_fingerprint: "fp".into(),
                },
            )
            .unwrap();
        let cov_full = store.get_search_local_coverage(Some("acc_imap"), None, None).unwrap();
        assert!(!cov_full.may_be_incomplete, "full synced IMAP should be complete: {:?}", cov_full);

        // 4. Policy time_window = Days30 + sync_junk_and_trash = false + retention = PruneToHeaders
        let mut pol = AccountSyncPolicy::default_for_account("acc_imap");
        pol.time_window = SyncTimeWindow::Days30;
        pol.sync_junk_and_trash = false;
        pol.retention_policy = RetentionPolicy::PruneToHeaders;
        store.upsert_account_sync_policy(&pol).unwrap();

        let cov_pol = store.get_search_local_coverage(Some("acc_imap"), None, None).unwrap();
        assert!(cov_pol.may_be_incomplete);
        assert_eq!(cov_pol.limited_time_window, Some(SyncTimeWindow::Days30));
        assert!(cov_pol.reasons.contains(&LocalCoverageReason::TimeWindowLimited));
        assert!(cov_pol.reasons.contains(&LocalCoverageReason::ExcludedFolders));
        assert!(cov_pol.reasons.contains(&LocalCoverageReason::RetentionPruning));

        // Scoped to Inbox folder directly: ExcludedFolders should NOT trigger for Inbox itself
        let cov_inbox = store
            .get_search_local_coverage(Some("acc_imap"), Some("fld_imap_in"), None)
            .unwrap();
        assert!(!cov_inbox.reasons.contains(&LocalCoverageReason::ExcludedFolders));

        // 5. Add a headers_only message -> HeadersOnlyMessages + headers_only_count = 1
        pol.download_scope = SyncDownloadScope::Full;
        pol.time_window = SyncTimeWindow::All;
        pol.sync_junk_and_trash = true;
        pol.retention_policy = RetentionPolicy::KeepLocal;
        store.upsert_account_sync_policy(&pol).unwrap();
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m_hdr".into(),
                    account_id: "acc_imap".into(),
                    folder_id: "fld_imap_in".into(),
                    imap_uid: Some(1),
                    rfc_message_id: None,
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_hdr".into(),
                    subject: "Header only".into(),
                    from_name: None,
                    from_addr: "x@y.z".into(),
                    to_addrs: "me@imap.test".into(),
                    cc_addrs: String::new(),
                    date_ts: 1700000000,
                    snippet: String::new(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 50000,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::HeadersOnly,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: String::new(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        let cov_hdr = store.get_search_local_coverage(Some("acc_imap"), None, None).unwrap();
        assert!(cov_hdr.may_be_incomplete);
        assert_eq!(cov_hdr.headers_only_count, 1);
        assert!(cov_hdr.reasons.contains(&LocalCoverageReason::HeadersOnlyMessages));
    }

    #[test]
    fn stage1_allowed_accounts_strictly_enforced_with_new_search_features() {
        let store = StorageStore::open_in_memory().unwrap();
        for (aid, fid, cc, subj, fname) in [
            ("acc_a", "fld_a", "Carol <carol@a.test>", "PKG-3 Alpha", "Datasheet_A.pdf"),
            ("acc_b", "fld_b", "Carol <carol@b.test>", "PKG-3 Beta", "Datasheet_B.pdf"),
        ] {
            store.upsert_account(&Account::new_local_archive(aid, aid)).unwrap();
            store
                .upsert_folder(&Folder {
                    id: fid.into(),
                    account_id: aid.into(),
                    imap_name: "INBOX".into(),
                    display_name: "INBOX".into(),
                    role: FolderRole::Inbox,
                    uid_validity: Some(1),
                    last_uid: 0,
                    unread_count: 0,
                })
                .unwrap();
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: format!("m_{aid}"),
                        account_id: aid.into(),
                        folder_id: fid.into(),
                        imap_uid: None,
                        rfc_message_id: Some(format!("<{aid}@x.test>")),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("thr_{aid}"),
                        subject: subj.into(),
                        from_name: Some("Alan".into()),
                        from_addr: "alan@x.test".into(),
                        to_addrs: "bob@x.test".into(),
                        cc_addrs: cc.into(),
                        date_ts: Utc::now().timestamp() - 3600,
                        snippet: "s".into(),
                        is_read: false,
                        is_starred: false,
                        has_attachment: true,
                        size_bytes: 2 * 1024 * 1024,
                        eml_rel_path: String::new(),
                        content_sha256: format!("sha_{aid}"),
                        sync_state: MessageSyncState::Full,
                        sender_auth: SenderAuthStatus::Unverifiable,
                    },
                    text_body: "body".into(),
                    html_body: None,
                    attachments: vec![AttachmentMeta {
                        id: format!("att_{aid}"),
                        message_id: format!("m_{aid}"),
                        filename: fname.into(),
                        content_type: "application/pdf".into(),
                        size_bytes: 1024,
                        content_id: None,
                        part_index: 0,
                        imap_section: None,
                        is_cached: true,
                        is_inline: false,
                    }],
                })
                .unwrap();
        }

        let only_a = vec!["acc_a".to_string()];
        for q in ["Carol", "PKG3", "filename:Datasheet", "filetype:pdf", "larger:1M", "after:7d"] {
            let hits = store.search_messages_for_accounts(q, &only_a, 10).unwrap();
            assert_eq!(hits.len(), 1, "query `{q}` must return only allowed account");
            assert_eq!(hits[0].account_id, "acc_a");
        }
    }

    #[test]
    fn stage2_saved_searches_crud_and_deleted_scope_detection() {
        use rustyfox_core::search::SavedSearchScopeStatus;

        let store = StorageStore::open_in_memory().unwrap();
        store.upsert_account(&Account::new_local_archive("acc_s1", "工作邮箱")).unwrap();
        store.upsert_account(&Account::new_local_archive("acc_s2", "个人邮箱")).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_s1_in".into(),
                account_id: "acc_s1".into(),
                imap_name: "INBOX".into(),
                display_name: "收件箱".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_s1_proj".into(),
                account_id: "acc_s1".into(),
                imap_name: "Projects".into(),
                display_name: "项目".into(),
                role: FolderRole::Custom,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        // 1. Save folder-scoped, account-scoped, and global presets
        let p_fld = store
            .upsert_saved_search(None, "项目PDF", "filetype:pdf after:7d", Some("acc_s1"), Some("fld_s1_proj"))
            .unwrap();
        assert_eq!(p_fld.scope_status, SavedSearchScopeStatus::Valid);
        assert_eq!(p_fld.account_label, "工作邮箱");
        assert_eq!(p_fld.folder_label, "项目");

        let p_acct = store
            .upsert_saved_search(None, "个人未读", "is:unread", Some("acc_s2"), None)
            .unwrap();
        assert_eq!(p_acct.scope_status, SavedSearchScopeStatus::Valid);

        let p_all = store
            .upsert_saved_search(None, "大附件", "larger:5M", None, None)
            .unwrap();
        assert_eq!(p_all.scope_status, SavedSearchScopeStatus::Valid);
        assert!(p_all.account_id.is_none());
        assert!(p_all.folder_id.is_none());

        // 2. Rename preset
        let renamed = store.rename_saved_search(&p_fld.id, "项目PDF-7天").unwrap().unwrap();
        assert_eq!(renamed.name, "项目PDF-7天");

        // 3. Delete folder -> saved search MUST NOT silently become global (folder_id preserved, scope_status = MissingFolder)
        store.delete_folder("fld_s1_proj").unwrap();
        let after_fld_del = store.list_saved_searches().unwrap();
        let found_fld = after_fld_del.iter().find(|s| s.id == p_fld.id).unwrap();
        assert_eq!(found_fld.scope_status, SavedSearchScopeStatus::MissingFolder);
        assert_eq!(found_fld.folder_id.as_deref(), Some("fld_s1_proj"));
        assert_eq!(found_fld.folder_label, "项目");

        // 4. Delete account -> saved search MUST NOT silently become global (account_id preserved, scope_status = MissingAccount)
        store.delete_account("acc_s2", false).unwrap();
        let after_acct_del = store.list_saved_searches().unwrap();
        let found_acct = after_acct_del.iter().find(|s| s.id == p_acct.id).unwrap();
        assert_eq!(found_acct.scope_status, SavedSearchScopeStatus::MissingAccount);
        assert_eq!(found_acct.account_id.as_deref(), Some("acc_s2"));
        assert_eq!(found_acct.account_label, "个人邮箱");

        // 5. Delete preset
        assert!(store.delete_saved_search(&p_all.id).unwrap());
        assert_eq!(store.list_saved_searches().unwrap().len(), 2);
    }

    #[test]
    fn a2_role_folder_naming_honors_inbox_prefix_and_discard_move_restores_uid_and_eml() {
        let dir = std::env::temp_dir().join(format!("rf_a2_storage_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = crate::EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_dot".into(),
            kind: AccountKind::Imap,
            email: "u@cyrus.test".into(),
            display_name: "Cyrus".into(),
            imap_host: "imap.cyrus.test".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.cyrus.test".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "u@cyrus.test".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        store.set_account_imap_delimiter(&acct.id, ".").unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_dot_inbox".into(),
                account_id: acct.id.clone(),
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(10),
                last_uid: 5,
                unread_count: 1,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_dot_sent".into(),
                account_id: acct.id.clone(),
                imap_name: "INBOX.Sent".into(),
                display_name: "INBOX.Sent".into(),
                role: FolderRole::Sent,
                uid_validity: Some(11),
                last_uid: 1,
                unread_count: 0,
            })
            .unwrap();

        // Missing Archive on INBOX.-prefixed server resolves to INBOX.Archive with needs_remote_create=true.
        let resolved = store
            .resolve_or_create_role_folder(&acct.id, FolderRole::Archive)
            .unwrap();
        assert!(resolved.created_locally);
        assert!(resolved.needs_remote_create);
        assert_eq!(resolved.folder.imap_name, "INBOX.Archive");

        // Write a message in INBOX with UID 42, move it locally to INBOX.Archive, enqueue move op.
        let raw = b"From: a@test\r\nTo: u@cyrus.test\r\nSubject: Rollback Me\r\nMessage-ID: <rb1@test>\r\n\r\nHello\r\n";
        let (rel, sha) = eml_store
            .write_eml(&acct.id, "INBOX", 1_700_000_000, "msg_rb1", raw)
            .unwrap();
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "msg_rb1".into(),
                    account_id: acct.id.clone(),
                    folder_id: "fld_dot_inbox".into(),
                    imap_uid: Some(42),
                    rfc_message_id: Some("<rb1@test>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_rb1".into(),
                    subject: "Rollback Me".into(),
                    from_name: None,
                    from_addr: "a@test".into(),
                    to_addrs: "u@cyrus.test".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_700_000_000,
                    snippet: "Hello".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: raw.len() as u64,
                    eml_rel_path: rel,
                    content_sha256: sha,
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: "Hello".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();

        let (moved, mv_plan) = store
            .move_message_db_only("msg_rb1", &resolved.folder.id, true)
            .unwrap();
        assert!(moved);
        if let Some(mv) = mv_plan {
            store.apply_pending_eml_moves(&[mv]);
        }
        let op_id = store
            .enqueue_imap_op_for_message(
                &acct.id,
                "move",
                "INBOX",
                Some("INBOX.Archive"),
                42,
                r#"{"ensure_target_folder":true}"#,
                "",
                Some("msg_rb1"),
            )
            .unwrap();

        // Discard pending move -> message MUST return to INBOX with UID 42 and valid .eml on disk.
        let (discarded, rolled) = store.discard_pending_imap_ops_with_rollback(&[op_id]).unwrap();
        assert_eq!(discarded, 1);
        assert_eq!(rolled.len(), 1);
        assert!(store.list_pending_imap_ops(&acct.id).unwrap().is_empty());

        let det = store.get_message_detail("msg_rb1").unwrap().unwrap();
        assert_eq!(det.header.folder_id, "fld_dot_inbox");
        assert_eq!(det.header.imap_uid, Some(42));
        assert!(eml_store.resolve_mail_path(&det.header.eml_rel_path).unwrap().is_file());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a3_legacy_ghost_merge_migrates_all_references_dedups_safely_and_is_idempotent() {
        use rustyfox_core::filters::{
            FilterAction, FilterCondition, FilterField, FilterMatchMode, FilterOp, FilterRule,
        };
        use rustyfox_core::model::AccountSyncPolicy;

        let dir = std::env::temp_dir().join(format!("rf_a3_full_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = crate::EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_163_legacy".into(),
            kind: AccountKind::Imap,
            email: "legacy@163.com".into(),
            display_name: "Legacy 163".into(),
            imap_host: "imap.163.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.163.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "legacy@163.com".into(),
            send_imap_id: true,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Create INBOX, server 163 Sent ("&XfJT0ZAB-"), and legacy hardcoded ghost "Sent".
        let inbox = Folder {
            id: "fld_inbox".into(),
            account_id: acct.id.clone(),
            imap_name: "INBOX".into(),
            display_name: "INBOX".into(),
            role: FolderRole::Inbox,
            uid_validity: Some(1),
            last_uid: 10,
            unread_count: 0,
        };
        let srv_sent = Folder {
            id: "fld_srv_sent".into(),
            account_id: acct.id.clone(),
            imap_name: "&XfJT0ZAB-".into(),
            display_name: "已发送".into(),
            role: FolderRole::Sent,
            uid_validity: Some(2),
            last_uid: 50,
            unread_count: 0,
        };
        let ghost_sent = Folder {
            id: "fld_ghost_sent".into(),
            account_id: acct.id.clone(),
            imap_name: "Sent".into(),
            display_name: "已发送".into(),
            role: FolderRole::Sent,
            uid_validity: None,
            last_uid: 0,
            unread_count: 0,
        };
        store.upsert_folder(&inbox).unwrap();
        store.upsert_folder(&srv_sent).unwrap();
        store.upsert_folder(&ghost_sent).unwrap();
        // Simulate migration 0008 marking ghost_sent sync_initialized=1 because it had local mail.
        store.mark_folder_sync_initialized(&ghost_sent.id).unwrap();

        let make_msg = |id: &str,
                        subject: &str,
                        folder_id: &str,
                        folder_seg: &str,
                        uid: Option<u32>,
                        rfc_id: Option<&str>,
                        body: &str,
                        starred: bool| {
            let raw = format!(
                "From: legacy@163.com\r\nTo: peer@example.com\r\nSubject: {subject}\r\n{}\r\n{body}\r\n",
                rfc_id.map(|m| format!("Message-ID: {m}\r\n")).unwrap_or_default()
            );
            let (rel, sha) = eml_store
                .write_eml(&acct.id, folder_seg, 1_700_000_000, id, raw.as_bytes())
                .unwrap();
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: id.into(),
                        account_id: acct.id.clone(),
                        folder_id: folder_id.into(),
                        imap_uid: uid,
                        rfc_message_id: rfc_id.map(str::to_string),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("thr_{id}"),
                        subject: subject.into(),
                        from_name: None,
                        from_addr: "legacy@163.com".into(),
                        to_addrs: "peer@example.com".into(),
                        cc_addrs: String::new(),
                        date_ts: 1_700_000_000,
                        snippet: body.into(),
                        is_read: true,
                        is_starred: starred,
                        has_attachment: false,
                        size_bytes: raw.len() as u64,
                        eml_rel_path: rel.clone(),
                        content_sha256: sha,
                        sync_state: MessageSyncState::Full,
                        sender_auth: SenderAuthStatus::Unverifiable,
                    },
                    text_body: body.into(),
                    html_body: None,
                    attachments: vec![],
                })
                .unwrap();
            rel
        };

        // Server messages with UIDs in srv_sent:
        make_msg("m_srv_mid", "Subj A", &srv_sent.id, "已发送", Some(10), Some("<dup-mid@163.com>"), "Body A", false);
        make_msg("m_srv_hash", "No MID", &srv_sent.id, "已发送", Some(11), None, "Same Hash Body", false);
        make_msg("m_srv_pend", "Subj P", &srv_sent.id, "已发送", Some(12), Some("<has-pending@163.com>"), "Body P", false);
        make_msg("m_srv_amb1", "Ambig", &srv_sent.id, "已发送", Some(13), Some("<ambig@163.com>"), "Ambig", false);
        make_msg("m_srv_amb2", "Ambig", &srv_sent.id, "已发送", Some(14), Some("<ambig@163.com>"), "Ambig", false);

        // Ghost messages:
        let dup_mid_rel = make_msg("m_ghost_dup_mid", "Subj A", &ghost_sent.id, "Sent", None, Some("<dup-mid@163.com>"), "Body A", true);
        store.add_label_to_message("m_ghost_dup_mid", "VIP").unwrap();
        let dup_hash_rel = make_msg("m_ghost_dup_hash", "No MID", &ghost_sent.id, "Sent", None, None, "Same Hash Body", false);
        make_msg("m_ghost_pending", "Subj P", &ghost_sent.id, "Sent", None, Some("<has-pending@163.com>"), "Body P", false);
        make_msg("m_ghost_unique", "Only Local", &ghost_sent.id, "Sent", None, Some("<unique@163.com>"), "Only Local", false);
        make_msg("m_ghost_ambig", "Ambig", &ghost_sent.id, "Sent", None, Some("<ambig@163.com>"), "Ambig", false);

        // Pending ops:
        // 1) Dead-lettered move op (attempts=5) targeting ghost "Sent" for m_ghost_pending
        let dead_op = store
            .enqueue_imap_op_for_message(&acct.id, "move", "INBOX", Some("Sent"), 101, "{}", "NO missing", Some("m_ghost_pending"))
            .unwrap();
        for _ in 0..4 {
            store.mark_pending_imap_op_failed(dead_op, "NO missing").unwrap();
        }
        assert_eq!(store.get_pending_imap_op(dead_op).unwrap().unwrap().attempts, 5);
        // 2) Distinct move op for another message (uid=102)
        store
            .enqueue_imap_op_for_message(&acct.id, "move", "INBOX", Some("Sent"), 102, "{}", "", Some("m_other_move"))
            .unwrap();
        // 3) Two distinct append_sent ops (both uid=0, different payload/message_id) — MUST NOT drop either!
        store
            .enqueue_imap_op_for_message(&acct.id, "append_sent", "Sent", Some("Sent"), 0, r#"{"eml_rel_path":"a.eml"}"#, "", Some("m_app_1"))
            .unwrap();
        store
            .enqueue_imap_op_for_message(&acct.id, "append_sent", "Sent", Some("Sent"), 0, r#"{"eml_rel_path":"b.eml"}"#, "", Some("m_app_2"))
            .unwrap();

        // Filter rule referencing ghost_sent.id
        store
            .upsert_filter(&FilterRule {
                id: "flt_ghost".into(),
                name: "Move to Sent".into(),
                enabled: true,
                priority: 10,
                match_mode: FilterMatchMode::All,
                account_id: Some(acct.id.clone()),
                conditions: vec![FilterCondition {
                    field: FilterField::Subject,
                    op: FilterOp::Contains,
                    value: "test".into(),
                }],
                actions: vec![FilterAction::MoveToFolder {
                    folder_id: ghost_sent.id.clone(),
                }],
                stop_processing: false,
                created_at: 1_700_000_000,
                updated_at: 1_700_000_000,
            })
            .unwrap();

        // Saved search referencing ghost_sent.id
        let saved = store
            .upsert_saved_search(
                None,
                "My Sent Search",
                "invoice",
                Some(&acct.id),
                Some(&ghost_sent.id),
            )
            .unwrap();

        // Outbox: one unfinished ('sent'), one finished ('sent_copy_saved')
        let unfinished_out = store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "out_pending".into(),
                account_id: acct.id.clone(),
                rfc_message_id: "<out1@163.com>".into(),
                subject: "Pending Sent".into(),
                to_addrs: "[\"p@test\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: "Outbox/1.eml".into(),
                content_sha256: "sha1".into(),
                not_before: 0,
                draft_id: None,
                sent_folder_imap: Some("Sent".into()),
                schedule_kind: crate::OutboxScheduleKind::Undo,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();
        let finished_out = store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "out_done".into(),
                account_id: acct.id.clone(),
                rfc_message_id: "<out2@163.com>".into(),
                subject: "Done Sent".into(),
                to_addrs: "[\"p@test\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: "Outbox/2.eml".into(),
                content_sha256: "sha2".into(),
                not_before: 0,
                draft_id: None,
                sent_folder_imap: Some("Sent".into()),
                schedule_kind: crate::OutboxScheduleKind::Undo,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();
        assert!(store.claim_outbox_for_sending(&finished_out.id).unwrap());
        assert!(store.mark_outbox_sent(&finished_out.id, Some("Sent")).unwrap());
        assert!(store.mark_outbox_sent_copy_saved(&finished_out.id, None).unwrap());
        assert_eq!(
            store.get_outbox_message(&finished_out.id).unwrap().unwrap().status,
            crate::OutboxStatus::SentCopySaved
        );

        // Sync policy excluding ghost "Sent"
        let mut pol = AccountSyncPolicy::default_for_account(&acct.id);
        pol.excluded_folders = vec!["Sent".into(), "OtherFolder".into()];
        store.upsert_account_sync_policy(&pol).unwrap();

        // Execute A3 reconciliation
        let listed = vec![
            crate::ListedServerFolder {
                imap_name: "INBOX".into(),
                display_name: "INBOX".into(),
                role: FolderRole::Inbox,
                from_special_use: false,
                is_all_mail: false,
            },
            crate::ListedServerFolder {
                imap_name: "&XfJT0ZAB-".into(),
                display_name: "已发送".into(),
                role: FolderRole::Sent,
                from_special_use: true,
                is_all_mail: false,
            },
        ];
        let rep = store.reconcile_legacy_ghost_folders(&acct.id, &listed).unwrap();
        assert_eq!(rep.merged.len(), 1);
        assert_eq!(rep.merged[0].old_folder_id, ghost_sent.id);
        assert_eq!(rep.merged[0].new_folder_id.as_deref(), Some(srv_sent.id.as_str()));
        assert_eq!(rep.merged[0].messages_deduplicated, 2); // dup_mid + dup_hash
        assert_eq!(rep.merged[0].messages_migrated, 3); // pending + unique + ambig
        assert!(store.get_folder(&ghost_sent.id).unwrap().is_none());

        // Deduplicated dup_mid merged VIP label + star into m_srv_mid, and quarantined duplicate .eml.
        let srv_mid = store.get_message_detail("m_srv_mid").unwrap().unwrap();
        assert!(srv_mid.header.is_starred);
        let lbls = store.get_labels_for_messages(&["m_srv_mid".into()]).unwrap();
        assert!(lbls.get("m_srv_mid").unwrap().iter().any(|l| l.name == "VIP"));
        assert!(!eml_store.resolve_mail_path(&dup_mid_rel).unwrap().exists());
        assert!(!eml_store.resolve_mail_path(&dup_hash_rel).unwrap().exists());
        assert!(eml_store.quarantine_root().exists());

        // Non-deduplicated messages migrated and .eml files relocated & readable.
        for mid in ["m_ghost_pending", "m_ghost_unique", "m_ghost_ambig"] {
            let d = store.get_message_detail(mid).unwrap().unwrap();
            assert_eq!(d.header.folder_id, srv_sent.id);
            assert!(eml_store.resolve_mail_path(&d.header.eml_rel_path).unwrap().is_file());
        }
        assert_eq!(store.count_pending_eml_relocations(Some(&acct.id)).unwrap(), 0);

        // Dead-lettered move op retargeted and reset to attempts=0, last_error="".
        let ops = store.list_pending_imap_ops(&acct.id).unwrap();
        assert_eq!(ops.len(), 4, "must preserve both move ops and both append_sent ops");
        let reset_op = ops.iter().find(|o| o.id == dead_op).unwrap();
        assert_eq!(reset_op.target_folder_imap.as_deref(), Some("&XfJT0ZAB-"));
        assert_eq!(reset_op.attempts, 0);
        assert!(reset_op.last_error.is_empty());
        assert_eq!(ops.iter().filter(|o| o.op_kind == "append_sent").count(), 2);

        // Filter rule updated
        let flts = store.list_filters().unwrap();
        assert!(matches!(
            &flts[0].actions[0],
            FilterAction::MoveToFolder { folder_id } if folder_id == &srv_sent.id
        ));

        // Saved search updated
        let saved_after = store.list_saved_searches().unwrap();
        let s_row = saved_after.iter().find(|s| s.id == saved.id).unwrap();
        assert_eq!(s_row.folder_id.as_deref(), Some(srv_sent.id.as_str()));
        assert_eq!(s_row.folder_label, "已发送");

        // Outbox: unfinished updated, finished untouched
        assert_eq!(
            store.get_outbox_message(&unfinished_out.id).unwrap().unwrap().sent_folder_imap.as_deref(),
            Some("&XfJT0ZAB-")
        );
        assert_eq!(
            store.get_outbox_message(&finished_out.id).unwrap().unwrap().sent_folder_imap.as_deref(),
            Some("Sent")
        );

        // Excluded folders updated
        let pol_after = store.get_account_sync_policy(&acct.id).unwrap();
        assert_eq!(pol_after.excluded_folders, vec!["&XfJT0ZAB-", "OtherFolder"]);

        // Persistent redirect recorded
        let redirects = store.list_folder_id_redirects().unwrap();
        assert_eq!(redirects.len(), 1);
        assert_eq!(redirects[0].old_folder_id, ghost_sent.id);
        assert_eq!(redirects[0].new_folder_id, srv_sent.id);

        // Repeat run is strictly idempotent with zero side effects.
        let rep2 = store.reconcile_legacy_ghost_folders(&acct.id, &listed).unwrap();
        assert!(rep2.merged.is_empty());
        assert_eq!(store.list_folder_id_redirects().unwrap().len(), 1);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a3_custom_folder_unmerged_multi_role_priority_rollback_and_crash_recovery() {
        let dir = std::env::temp_dir().join(format!("rf_a3_edge_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = crate::EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_edge".into(),
            kind: AccountKind::Imap,
            email: "edge@example.com".into(),
            display_name: "Edge".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "edge@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // 1. Custom user folder named "Sent" (role=Custom) MUST NOT be merged or deleted!
        store
            .upsert_folder(&Folder {
                id: "fld_custom_sent".into(),
                account_id: acct.id.clone(),
                imap_name: "MySentLocal".into(),
                display_name: "Sent".into(),
                role: FolderRole::Custom,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        // 2. Two server Sent folders: one synced non-SPECIAL-USE, one SPECIAL-USE -> SPECIAL-USE wins, neither server folder merged!
        store
            .upsert_folder(&Folder {
                id: "fld_srv_sent_plain".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent Messages".into(),
                display_name: "Sent Messages".into(),
                role: FolderRole::Sent,
                uid_validity: Some(10),
                last_uid: 99,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_srv_sent_su".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent Mail".into(),
                display_name: "Sent Mail".into(),
                role: FolderRole::Sent,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        // 3. Legacy ghost Sent with 1 local message (for crash recovery test)
        store
            .upsert_folder(&Folder {
                id: "fld_ghost_sent".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent".into(),
                display_name: "Sent".into(),
                role: FolderRole::Sent,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        // 4. Empty unreferenced Archive ghost (no server Archive) -> removed!
        store
            .upsert_folder(&Folder {
                id: "fld_ghost_arch_empty".into(),
                account_id: acct.id.clone(),
                imap_name: "Archive".into(),
                display_name: "Archive".into(),
                role: FolderRole::Archive,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        // 5. Junk ghost referenced by a saved search (no server Junk) -> MUST be kept!
        store
            .upsert_folder(&Folder {
                id: "fld_ghost_junk_ref".into(),
                account_id: acct.id.clone(),
                imap_name: "Junk".into(),
                display_name: "Junk".into(),
                role: FolderRole::Junk,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_saved_search(None, "Junk search", "promo", Some(&acct.id), Some("fld_ghost_junk_ref"))
            .unwrap();

        let raw = b"From: edge@example.com\r\nTo: p@example.com\r\nSubject: Crash Test\r\nMessage-ID: <crash@edge>\r\n\r\nHello\r\n";
        let (orig_rel, sha) = eml_store.write_eml(&acct.id, "Sent", 1_700_000_000, "msg_crash", raw).unwrap();
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "msg_crash".into(),
                    account_id: acct.id.clone(),
                    folder_id: "fld_ghost_sent".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<crash@edge>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_crash".into(),
                    subject: "Crash Test".into(),
                    from_name: None,
                    from_addr: "edge@example.com".into(),
                    to_addrs: "p@example.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_700_000_000,
                    snippet: "Hello".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: raw.len() as u64,
                    eml_rel_path: orig_rel.clone(),
                    content_sha256: sha,
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: "Hello".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();

        let listed = vec![
            crate::ListedServerFolder {
                imap_name: "Sent Messages".into(),
                display_name: "Sent Messages".into(),
                role: FolderRole::Sent,
                from_special_use: false,
                is_all_mail: false,
            },
            crate::ListedServerFolder {
                imap_name: "Sent Mail".into(),
                display_name: "Sent Mail".into(),
                role: FolderRole::Sent,
                from_special_use: true,
                is_all_mail: false,
            },
        ];

        // A) Inject a mid-transaction failure via trigger -> entire merge MUST roll back cleanly!
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER fail_ghost_delete BEFORE DELETE ON folders
                 WHEN OLD.id = 'fld_ghost_sent'
                 BEGIN SELECT RAISE(ABORT, 'simulated tx failure'); END;",
            )
            .unwrap();
        let err = store.reconcile_legacy_ghost_folders_db_only(&acct.id, &listed);
        assert!(err.is_err(), "injected trigger error must fail transaction");
        assert!(store.get_folder("fld_ghost_sent").unwrap().is_some());
        assert!(store.get_folder("fld_ghost_arch_empty").unwrap().is_some());
        assert_eq!(store.get_message_detail("msg_crash").unwrap().unwrap().header.folder_id, "fld_ghost_sent");
        assert!(store.list_folder_id_redirects().unwrap().is_empty());
        store.conn.execute_batch("DROP TRIGGER fail_ghost_delete;").unwrap();

        // B) Simulate crash right after DB commit, BEFORE .eml relocation!
        let rep = store.reconcile_legacy_ghost_folders_db_only(&acct.id, &listed).unwrap();
        assert_eq!(rep.merged.len(), 2); // ghost_sent merged into Sent Mail (SPECIAL-USE) + ghost_arch_empty removed
        assert!(store.get_folder("fld_custom_sent").unwrap().is_some(), "custom folder untouched");
        assert!(store.get_folder("fld_srv_sent_plain").unwrap().is_some(), "server folders never merged");
        assert!(store.get_folder("fld_srv_sent_su").unwrap().is_some());
        assert!(store.get_folder("fld_ghost_arch_empty").unwrap().is_none(), "empty unreferenced ghost removed");
        assert!(store.get_folder("fld_ghost_junk_ref").unwrap().is_some(), "referenced ghost without server match kept");

        // Immediately after commit (before relocation): folder_id is updated to SPECIAL-USE target,
        // eml_rel_path STILL points to existing valid file on disk, and queue has 1 pending relocation!
        let mid_crash = store.get_message_detail("msg_crash").unwrap().unwrap();
        assert_eq!(mid_crash.header.folder_id, "fld_srv_sent_su");
        assert_eq!(mid_crash.header.eml_rel_path, orig_rel);
        assert!(eml_store.resolve_mail_path(&mid_crash.header.eml_rel_path).unwrap().is_file());
        assert_eq!(store.count_pending_eml_relocations(None).unwrap(), 1);

        // C) Simulate restart recovery: drain_pending_eml_relocations moves file and updates DB path.
        let moved = store.drain_pending_eml_relocations(None).unwrap();
        assert_eq!(moved, 1);
        assert_eq!(store.count_pending_eml_relocations(None).unwrap(), 0);
        let after_recover = store.get_message_detail("msg_crash").unwrap().unwrap();
        assert_ne!(after_recover.header.eml_rel_path, orig_rel);
        assert!(after_recover.header.eml_rel_path.contains("Sent Mail"));
        assert!(eml_store.resolve_mail_path(&after_recover.header.eml_rel_path).unwrap().is_file());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a3_drain_recovers_when_file_moved_before_db_update() {
        let dir = std::env::temp_dir().join(format!("rf_a3_moved_crash_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = crate::EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_crash1".into(),
            kind: AccountKind::Imap,
            email: "c1@example.com".into(),
            display_name: "C1".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "c1@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_ghost".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent".into(),
                display_name: "Sent".into(),
                role: FolderRole::Sent,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_srv".into(),
                account_id: acct.id.clone(),
                imap_name: "&XfJT0ZAB-".into(),
                display_name: "已发送".into(),
                role: FolderRole::Sent,
                uid_validity: Some(1),
                last_uid: 10,
                unread_count: 0,
            })
            .unwrap();

        let raw = b"From: c1@example.com\r\nTo: p@example.com\r\nSubject: Moved Crash\r\nMessage-ID: <mc1@example.com>\r\n\r\nPayload\r\n";
        let (orig_rel, sha) = eml_store.write_eml(&acct.id, "Sent", 1_700_000_000, "msg_mc1", raw).unwrap();
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "msg_mc1".into(),
                    account_id: acct.id.clone(),
                    folder_id: "fld_ghost".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<mc1@example.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_mc1".into(),
                    subject: "Moved Crash".into(),
                    from_name: None,
                    from_addr: "c1@example.com".into(),
                    to_addrs: "p@example.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_700_000_000,
                    snippet: "Payload".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: raw.len() as u64,
                    eml_rel_path: orig_rel.clone(),
                    content_sha256: sha,
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: "Payload".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();

        let listed = vec![crate::ListedServerFolder {
            imap_name: "&XfJT0ZAB-".into(),
            display_name: "已发送".into(),
            role: FolderRole::Sent,
            from_special_use: true,
            is_all_mail: false,
        }];
        store.reconcile_legacy_ghost_folders_db_only(&acct.id, &listed).unwrap();
        assert_eq!(store.count_pending_eml_relocations(Some(&acct.id)).unwrap(), 1);

        // Simulate crash AFTER move_eml_to_rel succeeded on disk, BEFORE DB updated messages.eml_rel_path.
        let target_rel = eml_store
            .plan_move_eml_rel_path(&orig_rel, &acct.id, "已发送", 1_700_000_000, "msg_mc1")
            .unwrap();
        eml_store.move_eml_to_rel(&orig_rel, &target_rel).unwrap();
        assert!(!eml_store.resolve_mail_path(&orig_rel).unwrap().exists());
        assert!(eml_store.resolve_mail_path(&target_rel).unwrap().is_file());

        // On restart, drain_pending_eml_relocations MUST adopt target_rel after verifying sha256.
        let moved = store.drain_pending_eml_relocations(Some(&acct.id)).unwrap();
        assert_eq!(moved, 1);
        assert_eq!(store.count_pending_eml_relocations(Some(&acct.id)).unwrap(), 0);
        let recovered = store.get_message_detail("msg_mc1").unwrap().unwrap();
        assert_eq!(recovered.header.eml_rel_path, target_rel);
        assert_eq!(eml_store.read_eml(&recovered.header.eml_rel_path).unwrap(), raw);

        // Also verify collision-suffixed `_1` target persisted in `planned_rel_path`:
        let raw_coll = b"From: c1@example.com\r\nTo: p@example.com\r\nSubject: Collision Crash\r\nMessage-ID: <mc2@example.com>\r\n\r\nCollision Payload\r\n";
        let (orig_coll, sha_coll) = eml_store.write_eml(&acct.id, "Sent", 1_700_000_001, "msg_mc2", raw_coll).unwrap();
        // Occupy canonical path at target with a DIFFERENT file so `plan_move_eml_rel_path` chooses `_1`.
        let canon_rel = crate::eml_store::build_eml_rel_path(&acct.id, "已发送", 1_700_000_001, "msg_mc2");
        let canon_full = eml_store.resolve_mail_path(&canon_rel).unwrap();
        std::fs::create_dir_all(canon_full.parent().unwrap()).unwrap();
        std::fs::write(&canon_full, b"From: other@example.com\r\nSubject: Other\r\n\r\nUnrelated\r\n").unwrap();
        let suffixed_rel = eml_store
            .plan_move_eml_rel_path(&orig_coll, &acct.id, "已发送", 1_700_000_001, "msg_mc2")
            .unwrap();
        assert!(suffixed_rel.ends_with("msg_mc2_1.eml"), "got {suffixed_rel}");

        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "msg_mc2".into(),
                    account_id: acct.id.clone(),
                    folder_id: "fld_srv".into(),
                    imap_uid: None,
                    rfc_message_id: Some("<mc2@example.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_mc2".into(),
                    subject: "Collision Crash".into(),
                    from_name: None,
                    from_addr: "c1@example.com".into(),
                    to_addrs: "p@example.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_700_000_001,
                    snippet: "Collision".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: raw_coll.len() as u64,
                    eml_rel_path: orig_coll.clone(),
                    content_sha256: sha_coll,
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: "Collision Payload".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        // Simulate pre-move persisted `planned_rel_path` (`_1`), then file moved before DB updated.
        store
            .conn
            .execute(
                "INSERT INTO pending_eml_relocations (message_id, account_id, target_folder_id, planned_rel_path, created_at)
                 VALUES ('msg_mc2', ?1, 'fld_srv', ?2, 1700000001)",
                params![acct.id, suffixed_rel],
            )
            .unwrap();
        eml_store.move_eml_to_rel(&orig_coll, &suffixed_rel).unwrap();
        assert_eq!(store.drain_pending_eml_relocations(Some(&acct.id)).unwrap(), 1);
        assert_eq!(store.count_pending_eml_relocations(Some(&acct.id)).unwrap(), 0);
        let rec2 = store.get_message_detail("msg_mc2").unwrap().unwrap();
        assert_eq!(rec2.header.eml_rel_path, suffixed_rel);
        assert_eq!(eml_store.read_eml(&rec2.header.eml_rel_path).unwrap(), raw_coll);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a3_drain_handles_both_files_exist_incomplete_target_and_missing_both() {
        let dir = std::env::temp_dir().join(format!("rf_a3_partial_crash_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = crate::EmlStore::new(&dir).unwrap();

        let acct = Account {
            id: "acc_crash2".into(),
            kind: AccountKind::Imap,
            email: "c2@example.com".into(),
            display_name: "C2".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "c2@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_srv".into(),
                account_id: acct.id.clone(),
                imap_name: "&XfJT0ZAB-".into(),
                display_name: "已发送".into(),
                role: FolderRole::Sent,
                uid_validity: Some(1),
                last_uid: 10,
                unread_count: 0,
            })
            .unwrap();

        let insert_queued = |msg_id: &str, ts: i64, raw: &[u8]| -> (String, String) {
            let (orig_rel, sha) = eml_store.write_eml(&acct.id, "Sent", ts, msg_id, raw).unwrap();
            let planned_rel = eml_store
                .plan_move_eml_rel_path(&orig_rel, &acct.id, "已发送", ts, msg_id)
                .unwrap();
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: msg_id.into(),
                        account_id: acct.id.clone(),
                        folder_id: "fld_srv".into(),
                        imap_uid: None,
                        rfc_message_id: Some(format!("<{msg_id}@example.com>")),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("thr_{msg_id}"),
                        subject: msg_id.into(),
                        from_name: None,
                        from_addr: "c2@example.com".into(),
                        to_addrs: "p@example.com".into(),
                        cc_addrs: String::new(),
                        date_ts: ts,
                        snippet: "Body".into(),
                        is_read: true,
                        is_starred: false,
                        has_attachment: false,
                        size_bytes: raw.len() as u64,
                        eml_rel_path: orig_rel.clone(),
                        content_sha256: sha,
                        sync_state: MessageSyncState::Full,
                        sender_auth: SenderAuthStatus::Unverifiable,
                    },
                    text_body: "Body".into(),
                    html_body: None,
                    attachments: vec![],
                })
                .unwrap();
            store
                .conn
                .execute(
                    "INSERT INTO pending_eml_relocations (message_id, account_id, target_folder_id, planned_rel_path, created_at)
                     VALUES (?1, ?2, 'fld_srv', ?3, ?4)",
                    params![msg_id, acct.id, planned_rel, ts],
                )
                .unwrap();
            (orig_rel, planned_rel)
        };

        // Case 1: Both old & new exist, and new is a complete copy (crash after copy, before delete old).
        let raw_dual = b"From: c2@example.com\r\nSubject: Dual Complete\r\n\r\nFull body for dual copy test\r\n";
        let (old_dual, new_dual) = insert_queued("msg_dual", 1_700_000_010, raw_dual);
        let new_dual_full = eml_store.resolve_mail_path(&new_dual).unwrap();
        std::fs::create_dir_all(new_dual_full.parent().unwrap()).unwrap();
        std::fs::write(&new_dual_full, raw_dual).unwrap();

        // Case 2: Both old & new exist, but new is half-written/truncated!
        let raw_half = b"From: c2@example.com\r\nSubject: Half Written\r\n\r\nComplete original message payload that must never be lost\r\n";
        let (old_half, new_half) = insert_queued("msg_half", 1_700_000_020, raw_half);
        let new_half_full = eml_store.resolve_mail_path(&new_half).unwrap();
        std::fs::create_dir_all(new_half_full.parent().unwrap()).unwrap();
        std::fs::write(&new_half_full, &raw_half[..20]).unwrap();

        // Case 3: Only new exists, but new is truncated/corrupt (old missing) -> MUST NOT adopt!
        let raw_corrupt_only = b"From: c2@example.com\r\nSubject: Corrupt Only\r\n\r\nOriginal payload\r\n";
        let (old_corrupt, new_corrupt) = insert_queued("msg_corrupt_only", 1_700_000_030, raw_corrupt_only);
        eml_store.delete_eml(&old_corrupt).unwrap();
        let new_corrupt_full = eml_store.resolve_mail_path(&new_corrupt).unwrap();
        std::fs::create_dir_all(new_corrupt_full.parent().unwrap()).unwrap();
        std::fs::write(&new_corrupt_full, b"truncated").unwrap();

        // Case 4: Neither old nor new exists -> MUST keep queue row (never silently drop).
        let raw_missing = b"From: c2@example.com\r\nSubject: Missing Both\r\n\r\nGone\r\n";
        let (old_missing, _new_missing) = insert_queued("msg_missing_both", 1_700_000_040, raw_missing);
        eml_store.delete_eml(&old_missing).unwrap();

        let moved = store.drain_pending_eml_relocations(Some(&acct.id)).unwrap();
        assert_eq!(moved, 2, "only dual-complete and recovered half-written should complete");
        assert_eq!(
            store.count_pending_eml_relocations(Some(&acct.id)).unwrap(),
            2,
            "corrupt-only and missing-both must stay queued instead of silently clearing"
        );

        // Verify Case 1: dual complete adopted new and deleted old.
        let d1 = store.get_message_detail("msg_dual").unwrap().unwrap();
        assert_eq!(d1.header.eml_rel_path, new_dual);
        assert_eq!(eml_store.read_eml(&new_dual).unwrap(), raw_dual);
        assert!(!eml_store.resolve_mail_path(&old_dual).unwrap().exists());

        // Verify Case 2: half-written target replaced cleanly from intact old without data loss.
        let d2 = store.get_message_detail("msg_half").unwrap().unwrap();
        assert_eq!(d2.header.eml_rel_path, new_half);
        assert_eq!(eml_store.read_eml(&new_half).unwrap(), raw_half);
        assert!(!eml_store.resolve_mail_path(&old_half).unwrap().exists());

        // Verify Case 3: corrupt-only was NOT adopted.
        let d3 = store.get_message_detail("msg_corrupt_only").unwrap().unwrap();
        assert_eq!(d3.header.eml_rel_path, old_corrupt);

        // Verify Case 4: missing-both was NOT updated and stayed in queue.
        let d4 = store.get_message_detail("msg_missing_both").unwrap().unwrap();
        assert_eq!(d4.header.eml_rel_path, old_missing);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a4_manual_role_overrides_precedence_validation_no_move_and_vanish_reset() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account {
            id: "acc_ov".into(),
            kind: AccountKind::Imap,
            email: "ov@example.com".into(),
            display_name: "OV".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "ov@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let inbox = store.get_or_create_folder_with_display(&acct.id, "INBOX", "INBOX", FolderRole::Inbox).unwrap();
        let auto_sent = store.get_or_create_folder_with_display(&acct.id, "Sent", "Sent", FolderRole::Sent).unwrap();
        let custom_sent = store.get_or_create_folder_with_display(&acct.id, "Work/OutSent", "Work/OutSent", FolderRole::Custom).unwrap();
        let custom_trash = store.get_or_create_folder_with_display(&acct.id, "Work/Bin", "Work/Bin", FolderRole::Custom).unwrap();
        store.set_folder_special_use(&auto_sent.id, true).unwrap();

        // Insert a message in auto_sent to prove changing overrides NEVER moves existing messages.
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "msg_existing_sent".into(),
                    account_id: acct.id.clone(),
                    folder_id: auto_sent.id.clone(),
                    imap_uid: Some(5),
                    rfc_message_id: Some("<ex@example.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_ex".into(),
                    subject: "Existing Sent".into(),
                    from_name: None,
                    from_addr: "ov@example.com".into(),
                    to_addrs: "p@example.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_700_000_000,
                    snippet: "hi".into(),
                    is_read: true,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 128,
                    eml_rel_path: "Mail/acc_ov/Sent/2023-11/1700000000_msg_existing_sent.eml".into(),
                    content_sha256: "abc".into(),
                    sync_state: MessageSyncState::Full,
                    sender_auth: SenderAuthStatus::Unverifiable,
                },
                text_body: "hi".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();

        // Reject assigning the same folder to two roles.
        let dup_err = store.set_folder_role_overrides(
            &acct.id,
            &[
                rustyfox_core::model::FolderRoleOverride { role: FolderRole::Sent, folder_id: custom_sent.id.clone() },
                rustyfox_core::model::FolderRoleOverride { role: FolderRole::Archive, folder_id: custom_sent.id.clone() },
            ],
        );
        assert!(dup_err.is_err(), "duplicate folder across roles must be rejected");

        // Reject INBOX or non-configurable roles.
        assert!(store.set_folder_role_overrides(
            &acct.id,
            &[rustyfox_core::model::FolderRoleOverride { role: FolderRole::Sent, folder_id: inbox.id.clone() }],
        ).is_err());
        assert!(store.set_folder_role_overrides(
            &acct.id,
            &[rustyfox_core::model::FolderRoleOverride { role: FolderRole::Inbox, folder_id: custom_sent.id.clone() }],
        ).is_err());

        // Apply valid overrides: custom_sent -> Sent, custom_trash -> Trash.
        let saved = store
            .set_folder_role_overrides(
                &acct.id,
                &[
                    rustyfox_core::model::FolderRoleOverride { role: FolderRole::Sent, folder_id: custom_sent.id.clone() },
                    rustyfox_core::model::FolderRoleOverride { role: FolderRole::Trash, folder_id: custom_trash.id.clone() },
                ],
            )
            .unwrap();
        assert_eq!(saved.len(), 2);

        // Existing message in auto_sent MUST NOT be moved!
        assert_eq!(
            store.get_message_detail("msg_existing_sent").unwrap().unwrap().header.folder_id,
            auto_sent.id
        );

        // Manual override takes precedence over auto-detected SPECIAL-USE folder!
        assert_eq!(store.find_folder_by_role(&acct.id, FolderRole::Sent).unwrap().unwrap().id, custom_sent.id);
        assert_eq!(store.resolve_or_create_role_folder(&acct.id, FolderRole::Sent).unwrap().folder.id, custom_sent.id);
        assert_eq!(store.effective_folder_role(&custom_trash).unwrap(), FolderRole::Trash);
        assert!(store.empty_trash_folder_db_only(&custom_trash.id).is_ok());

        // When folder still appears in server LIST, override is preserved.
        let resets_none = store
            .clear_missing_folder_role_overrides(
                &acct.id,
                &["INBOX".into(), "Sent".into(), "Work/OutSent".into(), "Work/Bin".into()],
            )
            .unwrap();
        assert!(resets_none.is_empty());
        assert_eq!(store.find_folder_by_role(&acct.id, FolderRole::Sent).unwrap().unwrap().id, custom_sent.id);

        // When Work/OutSent disappears from server LIST, override reverts to auto-detect and reports reset.
        let resets = store
            .clear_missing_folder_role_overrides(
                &acct.id,
                &["INBOX".into(), "Sent".into(), "Work/Bin".into()],
            )
            .unwrap();
        assert_eq!(resets.len(), 1);
        assert_eq!(resets[0].role, FolderRole::Sent);
        assert_eq!(resets[0].old_folder_id, custom_sent.id);
        assert_eq!(store.find_folder_by_role(&acct.id, FolderRole::Sent).unwrap().unwrap().id, auto_sent.id);
    }

    #[test]
    fn a4_find_folder_by_role_prefers_special_use_deterministically_and_never_merges_two_real_server_folders() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account {
            id: "acc_det".into(),
            kind: AccountKind::Imap,
            email: "det@example.com".into(),
            display_name: "Det".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "det@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        // Two genuine server Sent folders (both present in LIST):
        // 1) "Sent Items" (synced, NOT SPECIAL-USE)
        // 2) "Sent" (not yet synced, IS SPECIAL-USE \Sent — even though its name is a legacy name!)
        store
            .upsert_folder(&Folder {
                id: "fld_real_sent_items".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent Items".into(),
                display_name: "Sent Items".into(),
                role: FolderRole::Sent,
                uid_validity: Some(42),
                last_uid: 500,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_real_sent_su".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent".into(),
                display_name: "Sent".into(),
                role: FolderRole::Sent,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        store.set_folder_special_use("fld_real_sent_su", true).unwrap();

        // SPECIAL-USE strictly beats non-SPECIAL-USE in find_folder_by_role.
        assert_eq!(
            store.find_folder_by_role(&acct.id, FolderRole::Sent).unwrap().unwrap().id,
            "fld_real_sent_su"
        );

        // A4.5 Redline proof: two real server folders of the same role MUST NEVER be merged!
        let listed = vec![
            crate::ListedServerFolder {
                imap_name: "Sent Items".into(),
                display_name: "Sent Items".into(),
                role: FolderRole::Sent,
                from_special_use: false,
                is_all_mail: false,
            },
            crate::ListedServerFolder {
                imap_name: "Sent".into(),
                display_name: "Sent".into(),
                role: FolderRole::Sent,
                from_special_use: true,
                is_all_mail: false,
            },
        ];
        let rep = store.reconcile_legacy_ghost_folders_db_only(&acct.id, &listed).unwrap();
        assert!(rep.merged.is_empty(), "two real server folders must never be merged");
        assert!(store.get_folder("fld_real_sent_items").unwrap().is_some());
        assert!(store.get_folder("fld_real_sent_su").unwrap().is_some());
        assert!(store.list_folder_id_redirects().unwrap().is_empty());
    }

    #[test]
    fn b0_effective_role_propagates_to_list_folders_get_folder_empty_trash_search_and_local_coverage() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account {
            id: "acc_b0".into(),
            kind: AccountKind::Imap,
            email: "b0@example.com".into(),
            display_name: "B0".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "b0@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let _inbox = store.get_or_create_folder_with_display(&acct.id, "INBOX", "INBOX", FolderRole::Inbox).unwrap();
        let auto_sent = store.get_or_create_folder_with_display(&acct.id, "Sent Mail", "已发送", FolderRole::Sent).unwrap();
        let auto_trash = store.get_or_create_folder_with_display(&acct.id, "Trash", "已删除", FolderRole::Trash).unwrap();
        let auto_junk = store.get_or_create_folder_with_display(&acct.id, "Junk", "垃圾邮件", FolderRole::Junk).unwrap();
        let custom_sent = store.get_or_create_folder_with_display(&acct.id, "Work/MySent", "Work/MySent", FolderRole::Custom).unwrap();
        let custom_trash = store.get_or_create_folder_with_display(&acct.id, "Work/MyBin", "Work/MyBin", FolderRole::Custom).unwrap();
        let custom_junk = store.get_or_create_folder_with_display(&acct.id, "Work/MySpam", "Work/MySpam", FolderRole::Custom).unwrap();

        store
            .set_folder_role_overrides(
                &acct.id,
                &[
                    rustyfox_core::model::FolderRoleOverride { role: FolderRole::Sent, folder_id: custom_sent.id.clone() },
                    rustyfox_core::model::FolderRoleOverride { role: FolderRole::Trash, folder_id: custom_trash.id.clone() },
                    rustyfox_core::model::FolderRoleOverride { role: FolderRole::Junk, folder_id: custom_junk.id.clone() },
                ],
            )
            .unwrap();

        let listed = store.list_folders(&acct.id).unwrap();
        let by_id: std::collections::HashMap<&str, &Folder> = listed.iter().map(|f| (f.id.as_str(), f)).collect();
        assert_eq!(by_id[custom_sent.id.as_str()].role, FolderRole::Sent);
        assert_eq!(by_id[custom_trash.id.as_str()].role, FolderRole::Trash);
        assert_eq!(by_id[custom_junk.id.as_str()].role, FolderRole::Junk);
        assert_eq!(by_id[auto_sent.id.as_str()].role, FolderRole::Custom);
        assert_eq!(by_id[auto_trash.id.as_str()].role, FolderRole::Custom);
        assert_eq!(by_id[auto_junk.id.as_str()].role, FolderRole::Custom);

        let pos = |id: &str| listed.iter().position(|f| f.id == id).unwrap();
        assert!(pos(&custom_sent.id) < pos(&auto_sent.id));
        assert!(pos(&custom_junk.id) < pos(&auto_junk.id));
        assert!(pos(&custom_trash.id) < pos(&auto_trash.id));

        assert_eq!(store.get_folder(&custom_trash.id).unwrap().unwrap().role, FolderRole::Trash);
        assert_eq!(store.get_folder(&auto_trash.id).unwrap().unwrap().role, FolderRole::Custom);

        assert!(store.empty_trash_folder_db_only(&custom_trash.id).is_ok());
        assert!(store.empty_trash_folder_db_only(&auto_trash.id).is_err());

        for (mid, fid, subj) in [
            ("m_custom_sent", custom_sent.id.as_str(), "AlphaSent"),
            ("m_displaced_sent", auto_sent.id.as_str(), "BetaOldSent"),
        ] {
            store
                .insert_message(&MessageDetail {
                    header: MessageHeader {
                        id: mid.into(),
                        account_id: acct.id.clone(),
                        folder_id: fid.into(),
                        imap_uid: Some(1),
                        rfc_message_id: Some(format!("<{mid}@example.com>")),
                        in_reply_to: None,
                        references: vec![],
                        thread_id: format!("t_{mid}"),
                        subject: subj.into(),
                        from_name: None,
                        from_addr: "b0@example.com".into(),
                        to_addrs: "p@example.com".into(),
                        cc_addrs: String::new(),
                        date_ts: 1_700_000_000,
                        snippet: subj.into(),
                        is_read: true,
                        is_starred: false,
                        has_attachment: false,
                        size_bytes: 64,
                        eml_rel_path: String::new(),
                        content_sha256: mid.into(),
                        sync_state: MessageSyncState::Full,
                        sender_auth: SenderAuthStatus::Unverifiable,
                    },
                    text_body: subj.into(),
                    html_body: None,
                    attachments: vec![],
                })
                .unwrap();
        }
        let (sent_hits, sent_total) = store
            .search_messages_page("folder:sent", Some(&acct.id), None, 20, 0)
            .unwrap();
        assert_eq!(sent_total, 1);
        assert_eq!(sent_hits[0].id, "m_custom_sent");

        let mut pol = AccountSyncPolicy::default_for_account(&acct.id);
        pol.sync_junk_and_trash = false;
        store.upsert_account_sync_policy(&pol).unwrap();
        let cov_eff_junk = store
            .get_search_local_coverage(Some(&acct.id), Some(&custom_junk.id), None)
            .unwrap();
        assert!(
            cov_eff_junk.reasons.contains(&rustyfox_core::search::LocalCoverageReason::ExcludedFolders),
            "effective Junk folder must report ExcludedFolders when sync_junk_and_trash=false"
        );
        let cov_displaced_junk = store
            .get_search_local_coverage(Some(&acct.id), Some(&auto_junk.id), None)
            .unwrap();
        assert!(
            !cov_displaced_junk.reasons.contains(&rustyfox_core::search::LocalCoverageReason::ExcludedFolders),
            "displaced auto Junk folder must NOT be excluded as Junk when sync_junk_and_trash=false"
        );
    }

    #[test]
    fn b1_migration_v18_to_v19_preserves_existing_data_and_creates_divergence_tables() {
        let dir = std::env::temp_dir().join(format!("rf_mig18_19_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        // Seed a realistic schema-v18 database with live data (account, folders, role override, message)
        // by rolling back only the v19 tables + PRAGMA user_version = 18, then reopening via StorageStore::open_file.
        {
            let seed_store = StorageStore::open_file(&db_path).unwrap();
            seed_store
                .conn
                .execute_batch(
                    "DROP TABLE IF EXISTS folder_divergence_messages;
                     DROP TABLE IF EXISTS folder_sync_divergences;
                     PRAGMA user_version = 18;",
                )
                .unwrap();

            seed_store
                .conn
                .execute(
                    "INSERT INTO accounts (id, kind, email, display_name, imap_namespace_prefix, created_at)
                     VALUES ('a18', 'imap', 'u18@example.com', 'U18', 'INBOX.', 1700000000)",
                    [],
                )
                .unwrap();
            seed_store
                .conn
                .execute(
                    "INSERT INTO folders (id, account_id, imap_name, display_name, role, is_special_use, uid_validity, last_uid)
                     VALUES ('f18_in', 'a18', 'INBOX', 'INBOX', 'inbox', 0, 10, 5)",
                    [],
                )
                .unwrap();
            seed_store
                .conn
                .execute(
                    "INSERT INTO folders (id, account_id, imap_name, display_name, role, is_special_use, uid_validity, last_uid)
                     VALUES ('f18_sent', 'a18', 'INBOX.MySent', 'INBOX.MySent', 'custom', 0, 11, 2)",
                    [],
                )
                .unwrap();
            seed_store
                .conn
                .execute(
                    "INSERT INTO folder_role_overrides (account_id, role, folder_id, updated_at)
                     VALUES ('a18', 'sent', 'f18_sent', 1700000000)",
                    [],
                )
                .unwrap();
            seed_store
                .conn
                .execute(
                    "INSERT INTO messages (id, account_id, folder_id, imap_uid, rfc_message_id, thread_id, subject, from_addr, to_addrs, date_ts, eml_rel_path, content_sha256, sync_state)
                     VALUES ('m18_1', 'a18', 'f18_in', 5, '<m18@example.com>', 't18', 'Existing V18 Mail', 's@example.com', 'u18@example.com', 1700000000, '', 'sha18', 'full')",
                    [],
                )
                .unwrap();
        }

        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

        assert_eq!(store.get_account("a18").unwrap().unwrap().email, "u18@example.com");
        assert_eq!(store.get_account_imap_namespace_prefix("a18").unwrap(), "INBOX.");
        assert_eq!(store.find_folder_by_role("a18", FolderRole::Sent).unwrap().unwrap().id, "f18_sent");
        assert_eq!(store.get_message_detail("m18_1").unwrap().unwrap().header.subject, "Existing V18 Mail");

        let div = store
            .upsert_folder_sync_divergence(
                "a18",
                "f18_in",
                rustyfox_core::model::DivergenceKind::ServerEmpty,
                35,
                0,
                &["m18_1".into()],
            )
            .unwrap();
        assert_eq!(div.missing_count, 1);
        drop(store);

        let reopened = StorageStore::open_file(&db_path).unwrap();
        let divs = reopened.list_folder_sync_divergences(Some("a18")).unwrap();
        assert_eq!(divs.len(), 1);
        assert_eq!(divs[0].folder_id, "f18_in");
        assert_eq!(divs[0].kind, rustyfox_core::model::DivergenceKind::ServerEmpty);
        drop(reopened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn make_r_test_account(id: &str, email: &str) -> Account {
        Account {
            id: id.into(),
            kind: AccountKind::Imap,
            email: email.into(),
            display_name: id.into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: email.into(),
            send_imap_id: false,
            auto_append_sent: true,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_r_test_detail(
        id: &str,
        account_id: &str,
        folder_id: &str,
        imap_uid: Option<u32>,
        eml_rel_path: &str,
        content_sha256: &str,
        rfc_mid: &str,
        subject: &str,
    ) -> MessageDetail {
        MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: account_id.into(),
                folder_id: folder_id.into(),
                imap_uid,
                rfc_message_id: Some(rfc_mid.into()),
                in_reply_to: None,
                references: vec![],
                thread_id: format!("thr_{id}"),
                subject: subject.into(),
                from_name: None,
                from_addr: "a@x.test".into(),
                to_addrs: "u@example.com".into(),
                cc_addrs: String::new(),
                date_ts: 1_700_000_000,
                snippet: subject.into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 128,
                eml_rel_path: eml_rel_path.into(),
                content_sha256: content_sha256.into(),
                sync_state: MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
            },
            text_body: format!("body {id}"),
            html_body: None,
            attachments: vec![],
        }
    }

    #[test]
    fn r2_moving_held_back_message_removes_it_and_stale_rows_cannot_touch_other_folder() {
        let dir = std::env::temp_dir().join(format!("rf_r2_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        store.upsert_account(&make_r_test_account("a_r2", "r2@example.com")).unwrap();
        let f_in = store.get_or_create_folder("a_r2", "INBOX", FolderRole::Inbox).unwrap();
        let f_work = store.get_or_create_folder("a_r2", "Work", FolderRole::Custom).unwrap();

        for (id, uid) in [("m_stay", 1u32), ("m_move", 2u32), ("m_stale", 3u32)] {
            let raw = format!("From: a@x.test\r\nTo: r2@example.com\r\nSubject: {id}\r\nMessage-ID: <{id}@x.test>\r\n\r\nbody {id}\r\n");
            let (rel, sha) = eml_store.write_eml("a_r2", "INBOX", 1_700_000_000, id, raw.as_bytes()).unwrap();
            store.insert_message(&make_r_test_detail(id, "a_r2", &f_in.id, Some(uid), &rel, &sha, &format!("<{id}@x.test>"), id)).unwrap();
        }

        store
            .upsert_folder_sync_divergence(
                "a_r2",
                &f_in.id,
                rustyfox_core::model::DivergenceKind::ServerEmpty,
                3,
                0,
                &["m_stay".into(), "m_move".into(), "m_stale".into()],
            )
            .unwrap();

        // 1. Normal user move removes m_move from INBOX divergence and decrements missing_count
        assert!(store.move_message_to_folder("m_move", &f_work.id).unwrap());
        let div_after_move = store.get_folder_sync_divergence(&f_in.id).unwrap().unwrap();
        assert_eq!(div_after_move.missing_count, 2, "moving m_move must remove it from divergence count");
        assert!(!store.list_divergence_message_ids(&f_in.id).unwrap().contains("m_move"));

        // 2. Even if a stale folder_divergence_messages row points to a message now in Work,
        // list/get/preview/accept_server must strictly scope to messages.folder_id = INBOX.
        store
            .conn
            .execute("UPDATE messages SET folder_id = ?1 WHERE id = 'm_stale'", params![f_work.id])
            .unwrap();
        let div_scoped = store.get_folder_sync_divergence(&f_in.id).unwrap().unwrap();
        assert_eq!(div_scoped.missing_count, 1, "stale row in another folder must not be counted");
        let prev = store.preview_divergence_merge(&f_in.id).unwrap();
        assert_eq!(prev.total_missing_count, 1);

        let rep = store.resolve_divergence_accept_server(&f_in.id).unwrap();
        assert_eq!(rep.processed_count, 1);
        assert!(store.get_message_detail("m_stay").unwrap().is_none());
        assert!(store.get_message_detail("m_move").unwrap().is_some(), "moved message must survive accept_server");
        assert!(store.get_message_detail("m_stale").unwrap().is_some(), "stale-tracked message in Work must survive accept_server");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r4_rebind_held_back_with_old_uid_and_merge_duplicate_on_uploaded_uid_collision() {
        let dir = std::env::temp_dir().join(format!("rf_r4_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        store.upsert_account(&make_r_test_account("a_r4", "r4@example.com")).unwrap();
        let f_in = store.get_or_create_folder("a_r4", "INBOX", FolderRole::Inbox).unwrap();

        // Case 1: held-back row still has old non-NULL imap_uid = 10; server returns same Message-ID as UID 500
        let raw1 = b"From: a@x.test\r\nTo: r4@example.com\r\nSubject: Case1\r\nMessage-ID: <r4_case1@x.test>\r\n\r\nfull body 1\r\n";
        let (rel1, sha1) = eml_store.write_eml("a_r4", "INBOX", 1_700_000_000, "m_r4_1", raw1).unwrap();
        store.insert_message(&make_r_test_detail("m_r4_1", "a_r4", &f_in.id, Some(10), &rel1, &sha1, "<r4_case1@x.test>", "Case1")).unwrap();
        store.set_messages_label(&["m_r4_1".into()], "VIP", true).unwrap();
        store
            .upsert_folder_sync_divergence(
                "a_r4",
                &f_in.id,
                rustyfox_core::model::DivergenceKind::ServerEmpty,
                1,
                0,
                &["m_r4_1".into()],
            )
            .unwrap();

        let rebound = store
            .rebind_imap_uid_if_duplicate(&f_in.id, Some("<r4_case1@x.test>"), Some(&sha1), 500, true, false)
            .unwrap();
        assert!(rebound, "R4 case 1: held-back row with old non-NULL UID must rebind to new UID 500");
        assert_eq!(store.get_message_detail("m_r4_1").unwrap().unwrap().header.imap_uid, Some(500));
        assert!(store.get_folder_sync_divergence(&f_in.id).unwrap().is_none(), "rebound message must auto-clear divergence");
        let lbls1 = store.get_labels_for_messages(&["m_r4_1".into()]).unwrap();
        assert_eq!(lbls1.get("m_r4_1").map(|v| v.len()).unwrap_or(0), 1);

        // Case 2: lost-response APPEND followed by sync downloaded m_synced (UID 600, headers_only),
        // while m_held (full .eml + VIP label) is still in folder_divergence_messages.
        let raw2 = b"From: a@x.test\r\nTo: r4@example.com\r\nSubject: Case2\r\nMessage-ID: <r4_case2@x.test>\r\n\r\nfull body 2\r\n";
        let (rel2, sha2) = eml_store.write_eml("a_r4", "INBOX", 1_700_000_010, "m_held", raw2).unwrap();
        store.insert_message(&make_r_test_detail("m_held", "a_r4", &f_in.id, Some(20), &rel2, &sha2, "<r4_case2@x.test>", "Case2")).unwrap();
        store.set_messages_label(&["m_held".into()], "VIP", true).unwrap();
        let mut synced_dup = make_r_test_detail("m_synced", "a_r4", &f_in.id, Some(600), "", "", "<r4_case2@x.test>", "Case2");
        synced_dup.header.sync_state = MessageSyncState::HeadersOnly;
        store.insert_message(&synced_dup).unwrap();
        store
            .upsert_folder_sync_divergence(
                "a_r4",
                &f_in.id,
                rustyfox_core::model::DivergenceKind::ServerEmpty,
                1,
                0,
                &["m_held".into()],
            )
            .unwrap();

        let rem = store.mark_divergence_message_uploaded(&f_in.id, "m_held", Some(600)).unwrap();
        assert_eq!(rem, 0);
        let ids_in_inbox = store.list_folder_message_ids(&f_in.id).unwrap();
        // Only m_r4_1 + ONE merged Case2 row should exist (2 total, not 3!)
        assert_eq!(ids_in_inbox.len(), 2, "R4 case 2: duplicate row must be merged into a single row, got {ids_in_inbox:?}");
        let kept = store.get_message_detail("m_held").unwrap().expect("full .eml row should survive merge");
        assert_eq!(kept.header.imap_uid, Some(600));
        assert_eq!(kept.header.sync_state, MessageSyncState::Full);
        assert_eq!(kept.header.eml_rel_path, rel2);
        let lbls2 = store.get_labels_for_messages(&["m_held".into()]).unwrap();
        assert_eq!(lbls2.get("m_held").map(|v| v.len()).unwrap_or(0), 1);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r7_retention_pruning_skips_held_back_divergence_messages_in_both_modes() {
        let dir = std::env::temp_dir().join(format!("rf_r7_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        store.upsert_account(&make_r_test_account("a_r7", "r7@example.com")).unwrap();
        let f_in = store.get_or_create_folder("a_r7", "INBOX", FolderRole::Inbox).unwrap();

        for (id, uid) in [("m_held_1", 1u32), ("m_held_2", 2u32), ("m_normal_old", 3u32)] {
            let raw = format!("From: a@x.test\r\nTo: r7@example.com\r\nSubject: {id}\r\nMessage-ID: <{id}@x.test>\r\n\r\nbody {id}\r\n");
            let (rel, sha) = eml_store.write_eml("a_r7", "INBOX", 1_600_000_000, id, raw.as_bytes()).unwrap();
            let mut det = make_r_test_detail(id, "a_r7", &f_in.id, Some(uid), &rel, &sha, &format!("<{id}@x.test>"), id);
            det.header.date_ts = 1_600_000_000;
            store.insert_message(&det).unwrap();
        }
        store
            .upsert_folder_sync_divergence(
                "a_r7",
                &f_in.id,
                rustyfox_core::model::DivergenceKind::ServerEmpty,
                2,
                0,
                &["m_held_1".into(), "m_held_2".into()],
            )
            .unwrap();

        // 1. PruneToHeaders must skip held-back messages while downgrading m_normal_old
        let pruned_hdr = store
            .prune_expired_local_messages_in_folders("a_r7", Some(std::slice::from_ref(&f_in.id)), 1_700_000_000, RetentionPolicy::PruneToHeaders)
            .unwrap();
        assert_eq!(pruned_hdr.len(), 1);
        assert_eq!(store.get_message_detail("m_held_1").unwrap().unwrap().header.sync_state, MessageSyncState::Full);
        assert_eq!(store.get_message_detail("m_held_2").unwrap().unwrap().header.sync_state, MessageSyncState::Full);
        assert_eq!(store.get_message_detail("m_normal_old").unwrap().unwrap().header.sync_state, MessageSyncState::HeadersOnly);

        // 2. PruneLocal must skip held-back messages while deleting m_normal_old
        let _ = store
            .prune_expired_local_messages_in_folders("a_r7", Some(std::slice::from_ref(&f_in.id)), 1_700_000_000, RetentionPolicy::PruneLocal)
            .unwrap();
        assert!(store.get_message_detail("m_held_1").unwrap().is_some(), "R7: held-back m_held_1 must not be pruned");
        assert!(store.get_message_detail("m_held_2").unwrap().is_some(), "R7: held-back m_held_2 must not be pruned");
        assert!(store.get_message_detail("m_normal_old").unwrap().is_none(), "non-held-back expired mail should still prune");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v17_to_v19_upgrade_preserves_duplicate_folders_messages_labels_filters_pending_ops_and_drafts() {
        let dir = std::env::temp_dir().join(format!("rf_v17_v19_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let eml_store = EmlStore::new(&dir).unwrap();

        let (rel_in, sha_in) = eml_store
            .write_eml(
                "a17",
                "INBOX",
                1_700_000_001,
                "m17_in",
                b"From: sender@example.test\r\nTo: u17@example.test\r\nSubject: V17 Inbox\r\nMessage-ID: <m17_in@example.test>\r\n\r\nhello inbox\r\n",
            )
            .unwrap();
        let (rel_sent_ghost, sha_sent_ghost) = eml_store
            .write_eml(
                "a17",
                "Sent",
                1_700_000_002,
                "m17_ghost_sent",
                b"From: u17@example.test\r\nTo: bob@example.test\r\nSubject: V17 Local Sent\r\nMessage-ID: <m17_gs@example.test>\r\n\r\nlocal sent copy\r\n",
            )
            .unwrap();
        let (rel_sent_real, sha_sent_real) = eml_store
            .write_eml(
                "a17",
                "已发送",
                1_700_000_003,
                "m17_real_sent",
                b"From: u17@example.test\r\nTo: carol@example.test\r\nSubject: V17 Server Sent\r\nMessage-ID: <m17_rs@example.test>\r\n\r\nserver sent copy\r\n",
            )
            .unwrap();

        // Build a genuine v0.4.1 schema v17 database (migrations 0001..=0017 only, no 0018/0019)
        {
            let conn = Connection::open(&db_path).unwrap();
            let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
            conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(rustyfox_core::search::normalize_fullwidth_alnum(&s))
            }).unwrap();
            conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(&s)))
            }).unwrap();
            conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
                let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
                let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
                Ok(rustyfox_core::search::format_code_tokens_column(&[&s0, &s1, &s2]))
            }).unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            for sql in [
                MIGRATION_0001,
                MIGRATION_0002,
                MIGRATION_0003,
                MIGRATION_0004,
                MIGRATION_0005,
                MIGRATION_0006,
                MIGRATION_0007,
                MIGRATION_0008,
                MIGRATION_0009,
                MIGRATION_0010,
                MIGRATION_0011,
                MIGRATION_0012,
                MIGRATION_0013,
                MIGRATION_0014,
                MIGRATION_0015,
                MIGRATION_0016,
                MIGRATION_0017,
            ] {
                conn.execute_batch(sql).unwrap();
            }
            conn.execute_batch("PRAGMA user_version = 17;").unwrap();

            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, imap_delimiter, created_at)
                 VALUES ('a17', 'imap', 'u17@example.test', 'U17', 'imap.example.test', 993, 'implicit_tls', 'smtp.example.test', 465, 'implicit_tls', 'u17@example.test', 0, 1, '/', 1700000000)",
                [],
            ).unwrap();
            // Duplicate English shell + real localized server folders (typical v0.4.1 163/QQ layout)
            for (fid, imap_name, display, role, uv, last_uid) in [
                ("f17_in", "INBOX", "INBOX", "inbox", Some(10i64), 5i64),
                ("f17_sent_ghost", "Sent", "Sent", "sent", None, 0i64),
                ("f17_sent_real", "已发送", "已发送", "sent", Some(11i64), 20i64),
                ("f17_drafts_ghost", "Drafts", "Drafts", "drafts", None, 0i64),
                ("f17_drafts_real", "草稿箱", "草稿箱", "drafts", Some(12i64), 2i64),
                ("f17_trash_ghost", "Trash", "Trash", "trash", None, 0i64),
                ("f17_trash_real", "已删除", "已删除", "trash", Some(13i64), 3i64),
            ] {
                conn.execute(
                    "INSERT INTO folders (id, account_id, imap_name, display_name, role, uid_validity, last_uid, unread_count)
                     VALUES (?1, 'a17', ?2, ?3, ?4, ?5, ?6, 0)",
                    params![fid, imap_name, display, role, uv, last_uid],
                ).unwrap();
            }

            // Messages across INBOX, Sent shell, and 已发送 real folder
            for (mid, fid, uid, rfc_mid, subj, rel, sha) in [
                ("m17_in", "f17_in", Some(1i64), "<m17_in@example.test>", "V17 Inbox", &rel_in, &sha_in),
                ("m17_ghost_sent", "f17_sent_ghost", None, "<m17_gs@example.test>", "V17 Local Sent", &rel_sent_ghost, &sha_sent_ghost),
                ("m17_real_sent", "f17_sent_real", Some(20i64), "<m17_rs@example.test>", "V17 Server Sent", &rel_sent_real, &sha_sent_real),
            ] {
                conn.execute(
                    "INSERT INTO messages (id, account_id, folder_id, imap_uid, rfc_message_id, thread_id, subject, from_addr, to_addrs, date_ts, eml_rel_path, content_sha256, sync_state)
                     VALUES (?1, 'a17', ?2, ?3, ?4, ?1, ?5, 'u17@example.test', 'bob@example.test', 1700000000, ?6, ?7, 'full')",
                    params![mid, fid, uid, rfc_mid, subj, rel, sha],
                ).unwrap();
                conn.execute(
                    "INSERT INTO message_bodies (message_id, text_body, html_body) VALUES (?1, 'body', NULL)",
                    params![mid],
                ).unwrap();
            }

            // Labels, filter targeting Sent shell, saved search targeting Sent shell, pending IMAP op, and draft
            conn.execute("INSERT INTO labels (id, name, color) VALUES ('lbl17', '重要', '#d97706')", []).unwrap();
            conn.execute("INSERT INTO message_labels (message_id, label_id) VALUES ('m17_in', 'lbl17')", []).unwrap();
            conn.execute("INSERT INTO message_labels (message_id, label_id) VALUES ('m17_ghost_sent', 'lbl17')", []).unwrap();
            conn.execute(
                "INSERT INTO filters (id, account_id, name, enabled, priority, match_mode, conditions_json, actions_json, stop_processing, created_at, updated_at)
                 VALUES ('flt17', 'a17', 'Move to Sent', 1, 0, 'all', '[{\"field\":\"subject\",\"op\":\"contains\",\"value\":\"report\"}]', '[{\"type\":\"move_to_folder\",\"folder_id\":\"f17_sent_ghost\"}]', 1, 1700000000, 1700000000)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO saved_searches (id, name, query, account_id, folder_id, folder_label, created_at, updated_at)
                 VALUES ('ss17', 'Sent Reports', 'report', 'a17', 'f17_sent_ghost', 'Sent', 1700000000, 1700000000)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO imap_pending_ops (account_id, op_kind, src_folder_imap, uid, target_folder_imap, attempts, last_error, created_at, message_id)
                 VALUES ('a17', 'move', 'INBOX', 1, 'Sent', 5, 'TRYCREATE', 1700000000, 'm17_in')",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO drafts (id, account_id, to_addrs, cc_addrs, subject, text_body, updated_at)
                 VALUES ('drf17', 'a17', 'team@example.test', '', 'V17 Draft', 'draft body', 1700000000)",
                [],
            ).unwrap();
        }

        // Open with v0.4.2 StorageStore -> automatically migrates v17 -> v18 -> v19
        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store.conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

        // Zero data loss across upgrade
        assert!(store.get_message_detail("m17_in").unwrap().is_some());
        assert!(store.get_message_detail("m17_ghost_sent").unwrap().is_some());
        assert!(store.get_message_detail("m17_real_sent").unwrap().is_some());
        let lbls = store.get_labels_for_messages(&["m17_in".into(), "m17_ghost_sent".into()]).unwrap();
        assert_eq!(lbls.get("m17_in").map(|v| v.len()).unwrap_or(0), 1);
        assert_eq!(lbls.get("m17_ghost_sent").map(|v| v.len()).unwrap_or(0), 1);
        assert_eq!(store.list_drafts(Some("a17")).unwrap().len(), 1);
        assert_eq!(store.list_filters().unwrap().len(), 1);
        assert_eq!(store.list_saved_searches().unwrap().len(), 1);
        assert_eq!(store.list_pending_imap_ops("a17").unwrap().len(), 1);

        // First full LIST after upgrade auto-merges duplicate Sent/Drafts/Trash without losing a single item
        let listed = vec![
            ListedServerFolder { imap_name: "INBOX".into(), display_name: "INBOX".into(), role: FolderRole::Inbox, from_special_use: false, is_all_mail: false },
            ListedServerFolder { imap_name: "已发送".into(), display_name: "已发送".into(), role: FolderRole::Sent, from_special_use: true, is_all_mail: false },
            ListedServerFolder { imap_name: "草稿箱".into(), display_name: "草稿箱".into(), role: FolderRole::Drafts, from_special_use: true, is_all_mail: false },
            ListedServerFolder { imap_name: "已删除".into(), display_name: "已删除".into(), role: FolderRole::Trash, from_special_use: true, is_all_mail: false },
        ];
        let merge_rep = store.reconcile_legacy_ghost_folders("a17", &listed).unwrap();
        assert_eq!(merge_rep.merged.len(), 3);
        assert_eq!(store.list_folders("a17").unwrap().len(), 4);
        assert_eq!(store.get_message_detail("m17_ghost_sent").unwrap().unwrap().header.folder_id, "f17_sent_real");
        assert_eq!(store.get_labels_for_messages(&["m17_ghost_sent".into()]).unwrap().get("m17_ghost_sent").map(|v| v.len()).unwrap_or(0), 1);
        assert_eq!(store.list_drafts(Some("a17")).unwrap().len(), 1);
        let flts = store.list_filters().unwrap();
        assert_eq!(flts.len(), 1);
        assert!(matches!(flts[0].actions[0], FilterAction::MoveToFolder { ref folder_id } if folder_id == "f17_sent_real"));
        let sss = store.list_saved_searches().unwrap();
        assert_eq!(sss[0].folder_id.as_deref(), Some("f17_sent_real"));
        let ops = store.list_pending_imap_ops("a17").unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].target_folder_imap.as_deref(), Some("已发送"));
        assert_eq!(ops[0].attempts, 0);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migration_0020_preserves_separator_on_existing_signatures_and_allows_false_on_new() {
        let dir = std::env::temp_dir().join(format!(
            "rf_mig20_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");

        {
            let store = StorageStore::open_file(&db_path).unwrap();
            store
                .conn
                .execute_batch(
                    "DROP TABLE signatures;
                     CREATE TABLE signatures (
                         id TEXT PRIMARY KEY,
                         name TEXT NOT NULL,
                         account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
                         html_body TEXT NOT NULL DEFAULT '',
                         text_body TEXT NOT NULL DEFAULT '',
                         is_default_new INTEGER NOT NULL DEFAULT 0,
                         is_default_reply INTEGER NOT NULL DEFAULT 0,
                         updated_at INTEGER NOT NULL
                     );
                     INSERT INTO signatures (id, name, account_id, html_body, text_body, is_default_new, is_default_reply, updated_at)
                     VALUES ('sig_pre20', 'Legacy Rich', NULL, '<p>Legacy</p>', 'Legacy', 1, 1, 1700000000);
                     PRAGMA user_version = 19;",
                )
                .unwrap();
        }

        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

        let existing = store.get_signature("sig_pre20").unwrap().expect("existing sig");
        assert!(
            existing.include_separator,
            "existing signatures migrated from v19 must keep include_separator = true"
        );

        let new_html = store
            .upsert_signature(&Signature {
                id: "sig_post20".into(),
                name: "Business HTML".into(),
                account_id: None,
                html_body: "<table><tr><td>Hello</td></tr></table>".into(),
                text_body: "Hello".into(),
                is_default_new: false,
                is_default_reply: false,
                include_separator: false,
                updated_at: 0,
            })
            .unwrap();
        assert!(!new_html.include_separator);
        let reloaded = store.get_signature("sig_post20").unwrap().expect("new sig");
        assert!(!reloaded.include_separator);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_outbox_recovery_pauses_scheduled_rows_without_auto_sending() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account {
            id: "acc_outbox_rec".into(),
            kind: AccountKind::Imap,
            email: "alice@example.com".into(),
            display_name: "Alice".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "alice@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        for (id, subj) in [("out_s1", "Pending One"), ("out_s2", "Pending Two")] {
            store
                .enqueue_outbox_message(&crate::NewOutboxMessage {
                    id: id.into(),
                    account_id: acct.id.clone(),
                    rfc_message_id: format!("<{id}@example.com>"),
                    subject: subj.into(),
                    to_addrs: "[\"bob@example.com\"]".into(),
                    cc_addrs: "[]".into(),
                    bcc_addrs: "[]".into(),
                    eml_rel_path: format!("Outbox/{id}.eml"),
                    content_sha256: format!("sha_{id}"),
                    not_before: 1_700_000_000,
                    draft_id: None,
                    sent_folder_imap: Some("Sent".into()),
                    schedule_kind: crate::OutboxScheduleKind::Undo,
                    followup_delay_secs: None,
                    followup_remind_at: None,
                })
                .unwrap();
        }
        store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "out_sending".into(),
                account_id: acct.id.clone(),
                rfc_message_id: "<sending@example.com>".into(),
                subject: "In Flight".into(),
                to_addrs: "[\"bob@example.com\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: "Outbox/sending.eml".into(),
                content_sha256: "sha_sending".into(),
                not_before: 1_700_000_000,
                draft_id: None,
                sent_folder_imap: Some("Sent".into()),
                schedule_kind: crate::OutboxScheduleKind::Undo,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();
        assert!(store.claim_outbox_for_sending("out_sending").unwrap());

        assert_eq!(store.recover_interrupted_sending_outbox().unwrap(), 1);
        assert_eq!(store.recover_interrupted_scheduled_outbox().unwrap(), 2);
        assert_eq!(
            store
                .get_outbox_message("out_sending")
                .unwrap()
                .unwrap()
                .status,
            crate::OutboxStatus::Unknown
        );
        assert_eq!(
            store.get_outbox_message("out_s1").unwrap().unwrap().status,
            crate::OutboxStatus::InterruptedScheduled
        );
        assert_eq!(
            store.get_outbox_message("out_s2").unwrap().unwrap().status,
            crate::OutboxStatus::InterruptedScheduled
        );
        assert!(
            store.list_due_scheduled_outbox(i64::MAX).unwrap().is_empty(),
            "startup recovery must leave zero auto-sendable scheduled outbox rows"
        );
        // Paused rows cannot be claimed automatically without explicit user action.
        assert!(!store.claim_outbox_for_sending("out_s1").unwrap());
        // Manual confirmation requeues exactly once.
        assert!(store.requeue_outbox_for_manual_retry("out_s1").unwrap());
        assert!(!store.requeue_outbox_for_manual_retry("out_s1").unwrap());
        // Move-to-draft claim is atomic and mutually exclusive with requeue.
        assert_eq!(
            store.claim_outbox_for_move_to_draft("out_s2").unwrap(),
            Some(crate::OutboxStatus::InterruptedScheduled)
        );
        assert!(!store.requeue_outbox_for_manual_retry("out_s2").unwrap());
    }

    #[test]
    fn migration_0021_upgrades_from_v19_and_v20_preserving_existing_outbox_and_messages() {
        for start_ver in [19i64, 20i64] {
            let dir = std::env::temp_dir().join(format!(
                "rf_mig21_v{start_ver}_{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let db_path = dir.join("rustyfox.db");

            {
                let conn = rusqlite::Connection::open(&db_path).unwrap();
                let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
                    | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
                conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
                    let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                    Ok(rustyfox_core::search::normalize_fullwidth_alnum(&s))
                })
                .unwrap();
                conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
                    let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                    Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(&s)))
                })
                .unwrap();
                conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
                    let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                    let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
                    let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
                    Ok(rustyfox_core::search::format_code_tokens_column(&[
                        s0.as_str(),
                        s1.as_str(),
                        s2.as_str(),
                    ]))
                })
                .unwrap();
                conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
                let migrations: [&str; 20] = [
                    super::MIGRATION_0001,
                    super::MIGRATION_0002,
                    super::MIGRATION_0003,
                    super::MIGRATION_0004,
                    super::MIGRATION_0005,
                    super::MIGRATION_0006,
                    super::MIGRATION_0007,
                    super::MIGRATION_0008,
                    super::MIGRATION_0009,
                    super::MIGRATION_0010,
                    super::MIGRATION_0011,
                    super::MIGRATION_0012,
                    super::MIGRATION_0013,
                    super::MIGRATION_0014,
                    super::MIGRATION_0015,
                    super::MIGRATION_0016,
                    super::MIGRATION_0017,
                    super::MIGRATION_0018,
                    super::MIGRATION_0019,
                    super::MIGRATION_0020,
                ];
                for (idx, sql) in migrations.iter().take(start_ver as usize).enumerate() {
                    conn.execute_batch(sql).unwrap();
                    conn.execute_batch(&format!("PRAGMA user_version = {};", idx + 1))
                        .unwrap();
                }
                conn.execute(
                    "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                     VALUES ('acc_up', 'imap', 'owner@example.com', 'Owner', 'imap.example.com', 993, 'implicit_tls', 'smtp.example.com', 465, 'implicit_tls', 'owner@example.com', 0, 1, 1700000000)",
                    [],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                     VALUES ('fld_sent', 'acc_up', 'Sent', 'Sent', 'sent')",
                    [],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO outbox_messages (id, account_id, rfc_message_id, subject, to_addrs, cc_addrs, bcc_addrs, eml_rel_path, content_sha256, status, not_before, created_at, updated_at)
                     VALUES ('ob_legacy', 'acc_up', '<legacy@example.com>', '旧待发邮件', '[\"to@example.com\"]', '[]', '[]', 'Outbox/acc_up/ob_legacy.eml', 'sha', 'scheduled', 1700000000, 1700000000, 1700000000)",
                    [],
                )
                .unwrap();
            }

            let store = StorageStore::open_file(&db_path).unwrap();
            let ver: i64 = store
                .conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

            let legacy = store.get_outbox_message("ob_legacy").unwrap().unwrap();
            assert_eq!(legacy.schedule_kind, crate::OutboxScheduleKind::Undo);
            assert_eq!(legacy.interrupted_reason, "");
            assert_eq!(legacy.followup_delay_secs, None);
            assert_eq!(legacy.followup_remind_at, None);

            let flw = store
                .upsert_followup_reminder_at(
                    &crate::UpsertFollowupInput {
                        account_id: "acc_up".into(),
                        rfc_message_id: "<upgraded-msg@example.com>".into(),
                        message_id: None,
                        subject: "升级后提醒测试".into(),
                        to_addrs: "client@example.org".into(),
                        sent_at: 1_750_000_000,
                        remind_at: 1_750_086_400,
                    },
                    1_750_000_000,
                )
                .unwrap();
            assert_eq!(flw.status, crate::FollowupStatus::Pending);

            drop(store);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn migration_0021_backfills_recent_365d_and_handles_old_messages_safely() {
        let dir = std::env::temp_dir().join(format!(
            "rf_mig21_365d_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let now_ts = chrono::Utc::now().timestamp();
        let recent_sent_ts = now_ts - 30 * 86_400;
        let recent_reply_ts = now_ts - 29 * 86_400;
        let old_sent_ts = now_ts - 450 * 86_400;
        let old_other_ts = now_ts - 440 * 86_400;

        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
            conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(rustyfox_core::search::normalize_fullwidth_alnum(&s))
            })
            .unwrap();
            conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(&s)))
            })
            .unwrap();
            conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
                let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
                let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
                Ok(rustyfox_core::search::format_code_tokens_column(&[
                    s0.as_str(),
                    s1.as_str(),
                    s2.as_str(),
                ]))
            })
            .unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            let migrations: [&str; 20] = [
                super::MIGRATION_0001,
                super::MIGRATION_0002,
                super::MIGRATION_0003,
                super::MIGRATION_0004,
                super::MIGRATION_0005,
                super::MIGRATION_0006,
                super::MIGRATION_0007,
                super::MIGRATION_0008,
                super::MIGRATION_0009,
                super::MIGRATION_0010,
                super::MIGRATION_0011,
                super::MIGRATION_0012,
                super::MIGRATION_0013,
                super::MIGRATION_0014,
                super::MIGRATION_0015,
                super::MIGRATION_0016,
                super::MIGRATION_0017,
                super::MIGRATION_0018,
                super::MIGRATION_0019,
                super::MIGRATION_0020,
            ];
            for (idx, sql) in migrations.iter().enumerate() {
                conn.execute_batch(sql).unwrap();
                conn.execute_batch(&format!("PRAGMA user_version = {};", idx + 1))
                    .unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                 VALUES ('acc_age', 'imap', 'owner@example.com', 'Owner', 'imap.example.com', 993, 'implicit_tls', 'smtp.example.com', 465, 'implicit_tls', 'owner@example.com', 0, 1, ?1)",
                params![old_sent_ts - 86_400],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                 VALUES ('f_age_sent', 'acc_age', 'Sent', 'Sent', 'sent'),
                        ('f_age_inbox', 'acc_age', 'INBOX', 'Inbox', 'inbox')",
                [],
            )
            .unwrap();
            let ins_sql = "INSERT INTO messages (
                    id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to,
                    references_json, thread_id, subject, from_name, from_addr, to_addrs,
                    cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment,
                    size_bytes, eml_rel_path, content_sha256, sync_state, search_norm,
                    norm_subject, subject_is_reply, sender_auth
                 ) VALUES (
                    ?1, 'acc_age', ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8, 'User', ?9, ?10,
                    '', ?11, 'snip', 1, 0, 0,
                    512, '', ?12, 'full', 'snip',
                    'subj', 0, 'pass'
                 )";
            // Recent (<365d) sent email + human reply (bare vs angle-bracketed ID)
            conn.execute(
                ins_sql,
                params![
                    "m_recent_sent",
                    "f_age_sent",
                    1,
                    "<Recent-Sent@Example.COM>",
                    Option::<String>::None,
                    "[]",
                    "thr_rec",
                    "近期项目确认",
                    "owner@example.com",
                    "partner@example.org",
                    recent_sent_ts,
                    "sha_r1"
                ],
            )
            .unwrap();
            conn.execute(
                ins_sql,
                params![
                    "m_recent_reply",
                    "f_age_inbox",
                    2,
                    "<recent-reply@example.org>",
                    Some("recent-sent@example.com"),
                    "[]",
                    "thr_rec",
                    "Re: 近期项目确认",
                    "partner@example.org",
                    "owner@example.com",
                    recent_reply_ts,
                    "sha_r2"
                ],
            )
            .unwrap();
            // Old (>365d) sent email + old archive message with a reply reference
            conn.execute(
                ins_sql,
                params![
                    "m_old_sent",
                    "f_age_sent",
                    3,
                    "<Old-Archive-Sent@Example.COM>",
                    Option::<String>::None,
                    "[]",
                    "thr_old",
                    "一年前的归档报价",
                    "owner@example.com",
                    "vendor@example.net",
                    old_sent_ts,
                    "sha_o1"
                ],
            )
            .unwrap();
            conn.execute(
                ins_sql,
                params![
                    "m_old_other",
                    "f_age_inbox",
                    4,
                    "<old-other@example.net>",
                    Some("<some-old-parent@example.com>"),
                    "[]",
                    "thr_old2",
                    "Re: 历史邮件",
                    "vendor@example.net",
                    "owner@example.com",
                    old_other_ts,
                    "sha_o2"
                ],
            )
            .unwrap();
        }

        // Upgrade v20 -> v21
        let store = StorageStore::open_file(&db_path).unwrap();

        // 1. Recent messages were backfilled; >365d messages were skipped during fast migration
        let recent_norm: String = store
            .conn
            .query_row(
                "SELECT rfc_message_id_norm FROM messages WHERE id = 'm_recent_sent'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(recent_norm, "recent-sent@example.com");
        let old_norm: String = store
            .conn
            .query_row(
                "SELECT rfc_message_id_norm FROM messages WHERE id = 'm_old_sent'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_norm, "", ">365d pre-v21 row should skip eager migration backfill");
        let old_ref_count: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM message_reply_refs WHERE message_id = 'm_old_other'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_ref_count, 0);

        // 2. Recent sent email immediately detects its existing human reply after upgrade
        let rec_flw = store
            .upsert_followup_reminder_at(
                &crate::UpsertFollowupInput {
                    account_id: "acc_age".into(),
                    rfc_message_id: "<Recent-Sent@Example.COM>".into(),
                    message_id: Some("m_recent_sent".into()),
                    subject: "近期项目确认".into(),
                    to_addrs: "partner@example.org".into(),
                    sent_at: recent_sent_ts,
                    remind_at: now_ts + 86_400,
                },
                now_ts,
            )
            .unwrap();
        assert_eq!(rec_flw.status, crate::FollowupStatus::Replied);
        assert_eq!(rec_flw.replied_msg_id.as_deref(), Some("m_recent_reply"));

        // 3. Setting a follow-up reminder on a >365d old sent email succeeds without error,
        //    resolves its location via indexed idx_messages_acct_msgid fallback (even when
        //    message_id is None), and detects a new reply arriving after upgrade.
        let old_flw = store
            .upsert_followup_reminder_at(
                &crate::UpsertFollowupInput {
                    account_id: "acc_age".into(),
                    rfc_message_id: "<Old-Archive-Sent@Example.COM>".into(),
                    message_id: None,
                    subject: "一年前的归档报价".into(),
                    to_addrs: "vendor@example.net".into(),
                    sent_at: old_sent_ts,
                    remind_at: now_ts + 3 * 86_400,
                },
                now_ts,
            )
            .unwrap();
        assert_eq!(old_flw.status, crate::FollowupStatus::Pending);

        let loc = store
            .resolve_followup_message_location(&old_flw)
            .unwrap()
            .expect("indexed idx_messages_acct_msgid fallback must locate >365d sent email");
        assert_eq!(loc.folder_id, "f_age_sent");
        assert_eq!(loc.message_id, "m_old_sent");

        // Backfilled lazily on match
        let old_norm_after: String = store
            .conn
            .query_row(
                "SELECT rfc_message_id_norm FROM messages WHERE id = 'm_old_sent'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_norm_after, "old-archive-sent@example.com");

        // New reply arriving post-upgrade cancels the reminder on the old sent email
        let new_reply = MessageDetail {
            header: MessageHeader {
                id: "m_late_reply".into(),
                account_id: "acc_age".into(),
                folder_id: "f_age_inbox".into(),
                imap_uid: Some(5),
                rfc_message_id: Some("<late-reply@example.net>".into()),
                in_reply_to: Some("<Old-Archive-Sent@Example.COM>".into()),
                references: vec![],
                thread_id: "thr_old".into(),
                subject: "Re: 一年前的归档报价".into(),
                from_name: Some("Vendor".into()),
                from_addr: "vendor@example.net".into(),
                to_addrs: "owner@example.com".into(),
                cc_addrs: String::new(),
                date_ts: now_ts + 60,
                snippet: "已确认".into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 320,
                eml_rel_path: String::new(),
                content_sha256: "sha_late".into(),
                sync_state: rustyfox_core::model::MessageSyncState::Full,
                sender_auth: rustyfox_core::model::SenderAuthStatus::Pass,
            },
            text_body: "已确认".into(),
            html_body: None,
            attachments: Vec::new(),
        };
        store.insert_message_with_auto_reply(&new_reply, false).unwrap();
        let eval = store
            .evaluate_followup_reminders_at(Some("acc_age"), now_ts + 120)
            .unwrap();
        assert_eq!(eval.replied_ids, vec![old_flw.id]);

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn make_sched_test_account(id: &str) -> Account {
        Account {
            id: id.into(),
            kind: AccountKind::Imap,
            email: format!("{id}@example.com"),
            display_name: "Test User".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: format!("{id}@example.com"),
            send_imap_id: false,
            auto_append_sent: true,
        }
    }

    #[test]
    fn scheduled_send_exit_recovery_ten_minute_boundary_and_clock_jumps() {
        let dir = std::env::temp_dir().join(format!(
            "rf_sched_bounds_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let acct = make_sched_test_account("acc_sched");
        store.upsert_account(&acct).unwrap();

        let draft = Draft {
            id: "dft_cn_1".into(),
            account_id: acct.id.clone(),
            to_addrs: "王敏 <wang@example.com>".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "季度预算定时发送".into(),
            html_body: "<p>正文</p>".into(),
            text_body: "正文".into(),
            in_reply_to: None,
            updated_at: 1_800_000_000,
            followup_delay_secs: None,
            followup_remind_at: None,
        };
        store.save_draft(&draft).unwrap();

        let base_now = 1_800_000_000i64;
        store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "ob_undo".into(),
                account_id: acct.id.clone(),
                rfc_message_id: "<undo@example.com>".into(),
                subject: "Undo Window Mail".into(),
                to_addrs: "[\"peer@example.com\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: "Outbox/acc_sched/ob_undo.eml".into(),
                content_sha256: "sha_u".into(),
                not_before: base_now + 5,
                draft_id: None,
                sent_folder_imap: Some("Sent".into()),
                schedule_kind: crate::OutboxScheduleKind::Undo,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();
        store
            .enqueue_outbox_message(&crate::NewOutboxMessage {
                id: "ob_future".into(),
                account_id: acct.id.clone(),
                rfc_message_id: "<future@example.com>".into(),
                subject: "季度预算定时发送".into(),
                to_addrs: "[\"王敏 <wang@example.com>\"]".into(),
                cc_addrs: "[]".into(),
                bcc_addrs: "[]".into(),
                eml_rel_path: "Outbox/acc_sched/ob_future.eml".into(),
                content_sha256: "sha_f".into(),
                not_before: base_now + 3600,
                draft_id: Some("dft_cn_1".into()),
                sent_folder_imap: Some("Sent".into()),
                schedule_kind: crate::OutboxScheduleKind::UserScheduled,
                followup_delay_secs: Some(3 * 86400),
                followup_remind_at: None,
            })
            .unwrap();
        assert!(
            store.get_draft("dft_cn_1").unwrap().is_none(),
            "scheduling a user_scheduled email must delete the source draft to avoid duplicate sends"
        );

        let undo_only = store
            .list_scheduled_outbox_by_kind(crate::OutboxScheduleKind::Undo)
            .unwrap();
        assert_eq!(undo_only.len(), 1);
        assert_eq!(undo_only[0].id, "ob_undo");
        let cancelled_paths = store.cancel_all_scheduled_outbox().unwrap();
        assert_eq!(cancelled_paths.len(), 1);
        assert_eq!(
            store.get_outbox_message("ob_undo").unwrap().unwrap().status,
            crate::OutboxStatus::Cancelled
        );
        assert_eq!(
            store.get_outbox_message("ob_future").unwrap().unwrap().status,
            crate::OutboxStatus::Scheduled,
            "cancel_all_scheduled_outbox must never cancel user_scheduled rows"
        );

        for (id, kind, not_before) in [
            ("ob_at_600", crate::OutboxScheduleKind::UserScheduled, base_now - 600),
            ("ob_at_601", crate::OutboxScheduleKind::UserScheduled, base_now - 601),
            ("ob_undo_leftover", crate::OutboxScheduleKind::Undo, base_now + 3),
        ] {
            store
                .enqueue_outbox_message(&crate::NewOutboxMessage {
                    id: id.into(),
                    account_id: acct.id.clone(),
                    rfc_message_id: format!("<{id}@example.com>"),
                    subject: id.into(),
                    to_addrs: "[\"to@example.com\"]".into(),
                    cc_addrs: "[]".into(),
                    bcc_addrs: "[]".into(),
                    eml_rel_path: format!("Outbox/acc_sched/{id}.eml"),
                    content_sha256: format!("sha_{id}"),
                    not_before,
                    draft_id: None,
                    sent_folder_imap: Some("Sent".into()),
                    schedule_kind: kind,
                    followup_delay_secs: None,
                    followup_remind_at: None,
                })
                .unwrap();
        }

        let paused = store.recover_interrupted_scheduled_outbox_at(base_now).unwrap();
        assert_eq!(paused, 2, "only ob_undo_leftover and ob_at_601 (>10m) should pause");

        let r_undo = store.get_outbox_message("ob_undo_leftover").unwrap().unwrap();
        assert_eq!(r_undo.status, crate::OutboxStatus::InterruptedScheduled);
        assert_eq!(r_undo.interrupted_reason, "app_restarted");

        let r_601 = store.get_outbox_message("ob_at_601").unwrap().unwrap();
        assert_eq!(r_601.status, crate::OutboxStatus::InterruptedScheduled);
        assert_eq!(r_601.interrupted_reason, "missed_schedule");

        let r_600 = store.get_outbox_message("ob_at_600").unwrap().unwrap();
        assert_eq!(r_600.status, crate::OutboxStatus::Scheduled);
        let due_at_base = store.list_due_user_scheduled_outbox(base_now).unwrap();
        assert_eq!(due_at_base.len(), 1);
        assert_eq!(due_at_base[0].id, "ob_at_600");

        assert!(!store.claim_due_user_scheduled_for_sending("ob_future", base_now - 7200).unwrap());
        assert_eq!(
            store.get_outbox_message("ob_future").unwrap().unwrap().status,
            crate::OutboxStatus::Scheduled
        );

        let missed = store
            .pause_missed_user_scheduled_outbox_at(base_now + 3600 + 601)
            .unwrap();
        assert!(missed >= 1);
        let r_future = store.get_outbox_message("ob_future").unwrap().unwrap();
        assert_eq!(r_future.status, crate::OutboxStatus::InterruptedScheduled);
        assert_eq!(r_future.interrupted_reason, "missed_schedule");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scheduled_send_concurrent_double_claim_and_reschedule_race() {
        let dir = std::env::temp_dir().join(format!(
            "rf_sched_race_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pool = crate::StoragePool::for_data_dir(&dir);
        let due_ts = 1_850_000_000i64;
        {
            let store = pool.get().unwrap();
            let acct = make_sched_test_account("acc_race");
            store.upsert_account(&acct).unwrap();
            store
                .enqueue_outbox_message(&crate::NewOutboxMessage {
                    id: "ob_claim_race".into(),
                    account_id: acct.id.clone(),
                    rfc_message_id: "<race1@example.com>".into(),
                    subject: "并发领取测试".into(),
                    to_addrs: "[\"to@example.com\"]".into(),
                    cc_addrs: "[]".into(),
                    bcc_addrs: "[]".into(),
                    eml_rel_path: "Outbox/acc_race/ob_claim_race.eml".into(),
                    content_sha256: "sha_r1".into(),
                    not_before: due_ts,
                    draft_id: None,
                    sent_folder_imap: Some("Sent".into()),
                    schedule_kind: crate::OutboxScheduleKind::UserScheduled,
                    followup_delay_secs: None,
                    followup_remind_at: None,
                })
                .unwrap();
        }

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let p = pool.clone();
            let b = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let s = p.get().unwrap();
                b.wait();
                s.claim_due_user_scheduled_for_sending("ob_claim_race", due_ts)
                    .unwrap()
            }));
        }
        let wins = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|&ok| ok)
            .count();
        assert_eq!(wins, 1, "exactly one worker may claim a due scheduled message");
        {
            let s = pool.get().unwrap();
            let row = s.get_outbox_message("ob_claim_race").unwrap().unwrap();
            assert_eq!(row.status, crate::OutboxStatus::Sending);
            assert_eq!(row.attempts, 1);
            assert!(
                s.reschedule_user_scheduled_outbox_at("ob_claim_race", due_ts + 3600, due_ts)
                    .unwrap()
                    .is_none()
            );
        }

        for iter in 0..10 {
            let oid = format!("ob_resched_race_{iter}");
            {
                let s = pool.get().unwrap();
                s.enqueue_outbox_message(&crate::NewOutboxMessage {
                    id: oid.clone(),
                    account_id: "acc_race".into(),
                    rfc_message_id: format!("<rr{iter}@example.com>"),
                    subject: "改时间并发测试".into(),
                    to_addrs: "[\"to@example.com\"]".into(),
                    cc_addrs: "[]".into(),
                    bcc_addrs: "[]".into(),
                    eml_rel_path: format!("Outbox/acc_race/{oid}.eml"),
                    content_sha256: format!("sha_rr_{iter}"),
                    not_before: due_ts,
                    draft_id: None,
                    sent_folder_imap: Some("Sent".into()),
                    schedule_kind: crate::OutboxScheduleKind::UserScheduled,
                    followup_delay_secs: None,
                    followup_remind_at: None,
                })
                .unwrap();
            }
            let b = std::sync::Arc::new(std::sync::Barrier::new(2));
            let p1 = pool.clone();
            let b1 = std::sync::Arc::clone(&b);
            let o1 = oid.clone();
            let t_claim = std::thread::spawn(move || {
                let s = p1.get().unwrap();
                b1.wait();
                s.claim_due_user_scheduled_for_sending(&o1, due_ts).unwrap()
            });
            let p2 = pool.clone();
            let b2 = std::sync::Arc::clone(&b);
            let o2 = oid.clone();
            let t_resched = std::thread::spawn(move || {
                let s = p2.get().unwrap();
                b2.wait();
                s.reschedule_user_scheduled_outbox_at(&o2, due_ts + 7200, due_ts)
                    .unwrap()
                    .is_some()
            });
            let claimed = t_claim.join().unwrap();
            let rescheduled = t_resched.join().unwrap();
            assert_ne!(
                claimed, rescheduled,
                "reschedule and due claim must be strictly mutually exclusive (iter={iter})"
            );
        }

        drop(pool);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn followup_reply_detection_edge_cases_and_rebuild_index_preservation() {
        let dir = std::env::temp_dir().join(format!(
            "rf_followup_e2e_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        let mut acct1 = make_sched_test_account("acc_f1");
        acct1.email = "alice@example.com".into();
        store.upsert_account(&acct1).unwrap();
        let mut acct2 = make_sched_test_account("acc_f2");
        acct2.email = "alice.alt@example.org".into();
        store.upsert_account(&acct2).unwrap();

        for (fid, imap, disp, role) in [
            ("f_sent", "Sent", "Sent", FolderRole::Sent),
            ("f_inbox", "INBOX", "Inbox", FolderRole::Inbox),
            ("f_proj", "Projects/2027", "Projects/2027", FolderRole::Custom),
        ] {
            store
                .upsert_folder(&Folder {
                    id: fid.into(),
                    account_id: acct1.id.clone(),
                    imap_name: imap.into(),
                    display_name: disp.into(),
                    role,
                    uid_validity: Some(1),
                    last_uid: 10,
                    unread_count: 0,
                })
                .unwrap();
        }

        let sent_ts = 1_800_000_000i64;
        let sent_raw = b"From: Alice <alice@example.com>\r\n\
To: \xe5\xbc\xa0\xe6\x98\x8e <zhang@example.net>\r\n\
Subject: =?UTF-8?B?MjAyN+W5tOWQiOWQjOadoeasvuW9kuiupA==?=\r\n\
Message-ID: <Sent-Contract-01@Example.COM>\r\n\
Date: Sat, 02 Jan 2027 08:00:00 +0000\r\n\r\nPlease confirm.";
        let (sent_rel, sent_sha) = eml_store
            .write_eml(&acct1.id, "Sent", sent_ts, "m_sent_local", sent_raw)
            .unwrap();
        let mut sent_detail = rustyfox_core::eml::parse_eml_bytes(
            sent_raw,
            rustyfox_core::eml::ParseEmlParams {
                id: "m_sent_local".into(),
                account_id: &acct1.id,
                folder_id: "f_sent",
                imap_uid: None,
                eml_rel_path: sent_rel,
                content_sha256: sent_sha,
                is_read: true,
                is_starred: false,
            },
        );
        sent_detail.header.date_ts = sent_ts;
        store.insert_message(&sent_detail).unwrap();

        let remind_ts = sent_ts + 3 * 86400;
        let rem = store
            .upsert_followup_reminder_at(
                &crate::UpsertFollowupInput {
                    account_id: acct1.id.clone(),
                    rfc_message_id: "Sent-Contract-01@Example.COM".into(),
                    message_id: Some("m_sent_local".into()),
                    subject: "2027年合同条款确认".into(),
                    to_addrs: "张明 <zhang@example.net>".into(),
                    sent_at: sent_ts,
                    remind_at: remind_ts,
                },
                sent_ts,
            )
            .unwrap();
        assert_eq!(rem.status, crate::FollowupStatus::Pending);

        let insert_reply = |id: &str, folder_id: &str, raw: &[u8], in_reply_to: Option<&str>, refs: Vec<String>| {
            let (rel, sha) = eml_store.write_eml(&acct1.id, folder_id, sent_ts + 100, id, raw).unwrap();
            let mut d = rustyfox_core::eml::parse_eml_bytes(
                raw,
                rustyfox_core::eml::ParseEmlParams {
                    id: id.into(),
                    account_id: &acct1.id,
                    folder_id,
                    imap_uid: None,
                    eml_rel_path: rel,
                    content_sha256: sha,
                    is_read: false,
                    is_starred: false,
                },
            );
            d.header.date_ts = sent_ts + 100;
            if let Some(irt) = in_reply_to {
                d.header.in_reply_to = Some(irt.to_string());
            }
            if !refs.is_empty() {
                d.header.references = refs;
            }
            store.insert_message(&d).unwrap();
        };

        insert_reply(
            "m_self1",
            "f_sent",
            b"From: alice@example.com\r\nMessage-ID: <self1@example.com>\r\nIn-Reply-To: <Sent-Contract-01@Example.COM>\r\nSubject: Re: Follow\r\n\r\nSelf follow",
            Some("<Sent-Contract-01@Example.COM>"),
            vec![],
        );
        insert_reply(
            "m_self2",
            "f_inbox",
            b"From: Alice Alt <alice.alt@example.org>\r\nMessage-ID: <self2@example.org>\r\nIn-Reply-To: <Sent-Contract-01@Example.COM>\r\nSubject: Re: Follow\r\n\r\nOther self",
            Some("<Sent-Contract-01@Example.COM>"),
            vec![],
        );
        insert_reply(
            "m_ooo",
            "f_inbox",
            b"From: zhang@example.net\r\nAuto-Submitted: auto-replied\r\nMessage-ID: <ooo@example.net>\r\nIn-Reply-To: <Sent-Contract-01@Example.COM>\r\nSubject: Automatic reply\r\n\r\nOut of office",
            Some("<Sent-Contract-01@Example.COM>"),
            vec![],
        );
        insert_reply(
            "m_bounce",
            "f_inbox",
            b"Return-Path: <>\r\nFrom: MAILER-DAEMON@example.net\r\nMessage-ID: <dsn@example.net>\r\nIn-Reply-To: <Sent-Contract-01@Example.COM>\r\nSubject: Undeliverable\r\n\r\n550",
            Some("<Sent-Contract-01@Example.COM>"),
            vec![],
        );

        let eval1 = store
            .evaluate_followup_reminders_at(Some(&acct1.id), sent_ts + 3600)
            .unwrap();
        assert!(eval1.replied_ids.is_empty(), "self/OOO/bounce must NOT cancel reminder");
        assert!(eval1.newly_due.is_empty());

        let eval_due = store
            .evaluate_followup_reminders_at(Some(&acct1.id), remind_ts)
            .unwrap();
        assert_eq!(eval_due.newly_due.len(), 1);
        assert!(store.mark_followup_notified(&rem.id, remind_ts).unwrap());
        assert!(!store.mark_followup_notified(&rem.id, remind_ts + 15).unwrap());

        assert!(
            store
                .rebind_imap_uid_if_duplicate(
                    "f_sent",
                    Some("<Sent-Contract-01@Example.COM>"),
                    None,
                    99,
                    true,
                    false
                )
                .unwrap()
        );
        crate::rebuild_index(&store, &eml_store, 100).unwrap();
        let after_rebuild = store.get_followup_reminder(&rem.id).unwrap().unwrap();
        assert_eq!(after_rebuild.status, crate::FollowupStatus::Due);
        let loc = store
            .resolve_followup_message_location(&after_rebuild)
            .unwrap()
            .expect("rebuild_index must preserve location resolution by rfc_message_id");
        assert_eq!(loc.account_id, acct1.id);

        insert_reply(
            "m_real_reply",
            "f_proj",
            b"From: \xe5\xbc\xa0\xe6\x98\x8e <zhang@example.net>\r\nAuto-Submitted: no\r\nMessage-ID: <reply-real@example.net>\r\nReferences: <other@example.net> <Sent-Contract-01@Example.COM>\r\nSubject: Re: 2027\r\n\r\nConfirmed!",
            None,
            vec!["other@example.net".into(), "sent-contract-01@example.com".into()],
        );
        let eval_replied = store
            .evaluate_followup_reminders_at(Some(&acct1.id), remind_ts + 60)
            .unwrap();
        assert_eq!(eval_replied.replied_ids, vec![rem.id.clone()]);
        let final_rem = store.get_followup_reminder(&rem.id).unwrap().unwrap();
        assert_eq!(final_rem.status, crate::FollowupStatus::Replied);
        assert_eq!(final_rem.replied_msg_id.as_deref(), Some("m_real_reply"));

        let already = store
            .upsert_followup_reminder_at(
                &crate::UpsertFollowupInput {
                    account_id: acct1.id.clone(),
                    rfc_message_id: "<Sent-Contract-01@Example.COM>".into(),
                    message_id: None,
                    subject: "2027年合同条款确认".into(),
                    to_addrs: "zhang@example.net".into(),
                    sent_at: sent_ts,
                    remind_at: remind_ts + 86400,
                },
                remind_ts + 120,
            )
            .unwrap();
        assert_eq!(already.status, crate::FollowupStatus::Replied);
        assert!(
            store
                .list_followup_reminders(
                    Some(&acct1.id),
                    Some(&[crate::FollowupStatus::Pending, crate::FollowupStatus::Due])
                )
                .unwrap()
                .is_empty()
        );

        assert!(store.delete_account(&acct1.id, true).unwrap());
        assert!(
            store
                .list_followup_reminders(Some(&acct1.id), None)
                .unwrap()
                .is_empty()
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn draft_followup_persistence_and_header_only_eml_probe() {
        let dir = std::env::temp_dir().join(format!(
            "rf_draft_flw_hdr_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();
        let acct = make_sched_test_account("acc_df");
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "f_df_inbox".into(),
                account_id: acct.id.clone(),
                imap_name: "INBOX".into(),
                display_name: "Inbox".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        // 1. Draft persists and restores followup_delay_secs and followup_remind_at
        let draft_rel = Draft {
            id: "dft_flw_rel".into(),
            account_id: acct.id.clone(),
            to_addrs: "bob@example.com".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "草稿跟进保留测试".into(),
            html_body: "<p>body</p>".into(),
            text_body: "body".into(),
            in_reply_to: None,
            updated_at: 1_900_000_000,
            followup_delay_secs: Some(7 * 86_400),
            followup_remind_at: None,
        };
        store.save_draft(&draft_rel).unwrap();
        let loaded = store.get_draft("dft_flw_rel").unwrap().unwrap();
        assert_eq!(loaded.followup_delay_secs, Some(7 * 86_400));
        assert_eq!(loaded.followup_remind_at, None);

        let draft_abs = Draft {
            id: "dft_flw_abs".into(),
            followup_delay_secs: None,
            followup_remind_at: Some(1_900_500_000),
            ..draft_rel.clone()
        };
        store.save_draft(&draft_abs).unwrap();
        let listed = store.list_drafts(Some(&acct.id)).unwrap();
        let found_abs = listed.iter().find(|d| d.id == "dft_flw_abs").unwrap();
        assert_eq!(found_abs.followup_delay_secs, None);
        assert_eq!(found_abs.followup_remind_at, Some(1_900_500_000));

        // 2. Header-only .eml read stops at header boundary even on >1.2 MB attachment email
        let mut big_eml = Vec::from(
            concat!(
                "From: Partner <partner@example.net>\r\n",
                "To: alice@example.com\r\n",
                "Message-ID: <big-ooo-1@example.net>\r\n",
                "In-Reply-To: <sent-big-1@example.com>\r\n",
                "Auto-Submitted: auto-replied\r\n",
                "Subject: Out of office with big payload\r\n",
                "Date: Fri, 02 Jan 2027 10:00:00 +0000\r\n\r\n"
            )
            .as_bytes(),
        );
        big_eml.extend(std::iter::repeat_n(b'A', 1_200_000));
        let (rel_path, sha) = eml_store
            .write_eml(&acct.id, "INBOX", 1_900_000_100, "m_big_ooo", &big_eml)
            .unwrap();
        let header_only = eml_store.read_eml_header(&rel_path, 64 * 1024).unwrap();
        assert!(
            header_only.len() < 4096,
            "read_eml_header must stop at header separator, got {} bytes",
            header_only.len()
        );
        assert!(rustyfox_core::eml::is_auto_reply_or_bounce_headers(&header_only));

        // 3. Plain insert_message leaves is_auto_reply=-1 (0 disk reads); matching follow-up
        // lazily probes header-only once and caches is_auto_reply=1.
        let big_detail = parse_eml_bytes(
            &big_eml,
            ParseEmlParams {
                id: "m_big_ooo".into(),
                account_id: &acct.id,
                folder_id: "f_df_inbox",
                imap_uid: None,
                eml_rel_path: rel_path,
                content_sha256: sha,
                is_read: false,
                is_starred: false,
            },
        );
        store.insert_message(&big_detail).unwrap();
        let before_flag: i32 = store
            .conn
            .query_row(
                "SELECT is_auto_reply FROM messages WHERE id = 'm_big_ooo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(before_flag, -1, "insert_message must defer header disk probe");

        let rem = store
            .upsert_followup_reminder_at(
                &crate::UpsertFollowupInput {
                    account_id: acct.id.clone(),
                    rfc_message_id: "<sent-big-1@example.com>".into(),
                    message_id: None,
                    subject: "Big OOO test".into(),
                    to_addrs: "partner@example.net".into(),
                    sent_at: 1_900_000_000,
                    remind_at: 1_900_100_000,
                },
                1_900_000_200,
            )
            .unwrap();
        assert_eq!(
            rem.status,
            crate::FollowupStatus::Pending,
            "lazy header-only probe must reject auto-reply"
        );
        let after_flag: i32 = store
            .conn
            .query_row(
                "SELECT is_auto_reply FROM messages WHERE id = 'm_big_ooo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(after_flag, 1, "lazy probe result must be cached to avoid future disk reads");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "50k scale release benchmark; run with cargo test --release -- --ignored --nocapture"]
    fn bench_50k_followup_eval_and_location_release() {
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!(
            "rf_bench_50k_flw_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let acct = make_sched_test_account("acc_50k");
        store.upsert_account(&acct).unwrap();
        for (fid, imap, role) in [
            ("f_50k_inbox", "INBOX", FolderRole::Inbox),
            ("f_50k_sent", "Sent", FolderRole::Sent),
        ] {
            store
                .upsert_folder(&Folder {
                    id: fid.into(),
                    account_id: acct.id.clone(),
                    imap_name: imap.into(),
                    display_name: imap.into(),
                    role,
                    uid_validity: Some(1),
                    last_uid: 0,
                    unread_count: 0,
                })
                .unwrap();
        }

        let t_seed = Instant::now();
        let total = 50_000usize;
        let base_ts = 1_800_000_000i64;
        for chunk_start in (0..total).step_by(2000) {
            let chunk_end = (chunk_start + 2000).min(total);
            store.begin_tx().unwrap();
            for i in chunk_start..chunk_end {
                let is_sent = i < 20;
                let folder_id = if is_sent { "f_50k_sent" } else { "f_50k_inbox" };
                let mid = format!("m50k_{i:05}");
                let rfc_id = format!("<msg-{i:05}@bench.example>");
                // 30% of mailbox has In-Reply-To + References to simulate busy threads
                let (irt, refs) = if !is_sent && i % 3 == 0 {
                    let parent = format!("<parent-{:05}@bench.example>", i / 3);
                    let root = format!("<root-{:05}@bench.example>", i / 9);
                    (Some(parent.clone()), vec![root, parent])
                } else {
                    (None, Vec::new())
                };
                let detail = MessageDetail {
                    header: MessageHeader {
                        id: mid.clone(),
                        account_id: acct.id.clone(),
                        folder_id: folder_id.into(),
                        imap_uid: Some((i + 1) as u32),
                        rfc_message_id: Some(rfc_id),
                        in_reply_to: irt,
                        references: refs,
                        thread_id: format!("thr_{:05}", i / 3),
                        subject: format!("Bench Message #{i:05}"),
                        from_name: Some("Peer".into()),
                        from_addr: if is_sent {
                            acct.email.clone()
                        } else {
                            format!("peer{}@partner.example", i % 50)
                        },
                        to_addrs: acct.email.clone(),
                        cc_addrs: String::new(),
                        date_ts: base_ts + i as i64,
                        snippet: "bench snippet".into(),
                        is_read: true,
                        is_starred: false,
                        has_attachment: false,
                        size_bytes: 1024,
                        eml_rel_path: String::new(),
                        content_sha256: format!("sha_{i:05}"),
                        sync_state: rustyfox_core::model::MessageSyncState::Full,
                        sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                    },
                    text_body: "bench body".into(),
                    html_body: None,
                    attachments: Vec::new(),
                };
                store.insert_message_with_auto_reply(&detail, false).unwrap();
            }
            store.commit_tx().unwrap();
        }

        let mut reminders = Vec::with_capacity(20);
        for i in 0..20usize {
            let r = store
                .upsert_followup_reminder_at(
                    &crate::UpsertFollowupInput {
                        account_id: acct.id.clone(),
                        rfc_message_id: format!("<msg-{i:05}@bench.example>"),
                        message_id: None,
                        subject: format!("Bench Message #{i:05}"),
                        to_addrs: "partner@example.org".into(),
                        sent_at: base_ts + i as i64,
                        remind_at: base_ts + 500_000,
                    },
                    base_ts + 100_000,
                )
                .unwrap();
            reminders.push(r);
        }
        let seed_ms = t_seed.elapsed().as_secs_f64() * 1000.0;

        // First full evaluation on 50k messages + 20 reminders
        let t_first = Instant::now();
        let rep1 = store
            .evaluate_followup_reminders_at(None, base_ts + 200_000)
            .unwrap();
        let first_ms = t_first.elapsed().as_secs_f64() * 1000.0;
        assert!(rep1.replied_ids.is_empty());

        // 20 idle evaluations (no new messages)
        let mut idle_samples = Vec::with_capacity(20);
        for k in 0..20i64 {
            let t = Instant::now();
            let rep = store
                .evaluate_followup_reminders_at(None, base_ts + 200_015 + k * 15)
                .unwrap();
            idle_samples.push(t.elapsed().as_secs_f64() * 1000.0);
            assert!(rep.replied_ids.is_empty());
        }
        let idle_avg_ms = idle_samples.iter().sum::<f64>() / idle_samples.len() as f64;
        let idle_max_ms = idle_samples.iter().copied().fold(0.0f64, f64::max);

        // Verify EXPLAIN QUERY PLAN uses the partial index idx_messages_account_rfc_norm
        let plan_detail: String = store
            .conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT m.account_id, m.folder_id, m.id
                 FROM messages m
                 LEFT JOIN folders f ON f.id = m.folder_id
                 WHERE m.account_id = ?1
                   AND m.rfc_message_id_norm = ?2
                   AND m.rfc_message_id_norm != ''
                 ORDER BY CASE WHEN f.role = 'sent' THEN 0 ELSE 1 END, m.date_ts DESC
                 LIMIT 1",
            )
            .unwrap()
            .query_map(params![acct.id, "msg-00000@bench.example"], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .filter_map(Result::ok)
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            plan_detail.contains("idx_messages_account_rfc_norm"),
            "resolve_followup_message_location must use idx_messages_account_rfc_norm, got: {plan_detail}"
        );

        // Indexed resolve_followup_message_location with message_id = None across all 20 reminders
        // (wrapped in a single tx to measure query time cleanly without 20 individual fsyncs)
        let t_loc = Instant::now();
        store.begin_tx().unwrap();
        for r in &reminders {
            let mut no_mid = r.clone();
            no_mid.message_id = None;
            let loc = store
                .resolve_followup_message_location(&no_mid)
                .unwrap()
                .expect("must resolve via rfc_message_id_norm index");
            assert_eq!(loc.folder_id, "f_50k_sent");
        }
        store.commit_tx().unwrap();
        let loc_total_ms = t_loc.elapsed().as_secs_f64() * 1000.0;
        let loc_avg_ms = loc_total_ms / reminders.len() as f64;

        println!(
            "BENCH_50K_FOLLOWUP: seed_50k={seed_ms:.1}ms first_eval_20={first_ms:.3}ms idle_avg_20={idle_avg_ms:.3}ms idle_max_20={idle_max_ms:.3}ms resolve_loc_20_total={loc_total_ms:.3}ms resolve_loc_avg={loc_avg_ms:.3}ms"
        );
        assert!(first_ms < 300.0, "first eval too slow: {first_ms:.3}ms");
        assert!(idle_max_ms < 20.0, "idle eval too slow: {idle_max_ms:.3}ms");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "100k v20->v21 migration release benchmark; run with cargo test --release -- --ignored --nocapture"]
    fn bench_100k_v20_to_v21_migration_release() {
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!(
            "rf_bench_100k_mig21_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let template_db = dir.join("v20_template.db");
        let breakdown_db = dir.join("v20_breakdown.db");
        let open_db = dir.join("v20_open.db");

        let now_ts = chrono::Utc::now().timestamp();
        let total = 100_000usize;
        let recent_count = 20_000usize; // 20% within last 365 days, 80% 1..5 years old

        let t_seed = Instant::now();
        {
            let conn = rusqlite::Connection::open(&template_db).unwrap();
            let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
            conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(rustyfox_core::search::normalize_fullwidth_alnum(&s))
            })
            .unwrap();
            conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(&s)))
            })
            .unwrap();
            conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
                let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
                let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
                Ok(rustyfox_core::search::format_code_tokens_column(&[
                    s0.as_str(),
                    s1.as_str(),
                    s2.as_str(),
                ]))
            })
            .unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = OFF; PRAGMA foreign_keys = ON;")
                .unwrap();
            let migrations: [&str; 20] = [
                super::MIGRATION_0001,
                super::MIGRATION_0002,
                super::MIGRATION_0003,
                super::MIGRATION_0004,
                super::MIGRATION_0005,
                super::MIGRATION_0006,
                super::MIGRATION_0007,
                super::MIGRATION_0008,
                super::MIGRATION_0009,
                super::MIGRATION_0010,
                super::MIGRATION_0011,
                super::MIGRATION_0012,
                super::MIGRATION_0013,
                super::MIGRATION_0014,
                super::MIGRATION_0015,
                super::MIGRATION_0016,
                super::MIGRATION_0017,
                super::MIGRATION_0018,
                super::MIGRATION_0019,
                super::MIGRATION_0020,
            ];
            for (idx, sql) in migrations.iter().enumerate() {
                conn.execute_batch(sql).unwrap();
                conn.execute_batch(&format!("PRAGMA user_version = {};", idx + 1))
                    .unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                 VALUES ('acc_100k', 'imap', 'owner@example.com', 'Owner', 'imap.example.com', 993, 'implicit_tls', 'smtp.example.com', 465, 'implicit_tls', 'owner@example.com', 0, 1, ?1)",
                params![now_ts - 5 * 365 * 86_400],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                 VALUES ('f_inbox', 'acc_100k', 'INBOX', 'Inbox', 'inbox'),
                        ('f_sent', 'acc_100k', 'Sent', 'Sent', 'sent')",
                [],
            )
            .unwrap();

            let pad_search = "project schedule budget review quarterly summary invoice approval ".repeat(12);
            let pad_body = "Detailed body text for realistic SQLite page density across a 100k message mailbox. ".repeat(24);
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
            {
                let mut ins_m = conn
                    .prepare(
                        "INSERT INTO messages (
                            id, account_id, folder_id, imap_uid, rfc_message_id, in_reply_to,
                            references_json, thread_id, subject, from_name, from_addr, to_addrs,
                            cc_addrs, date_ts, snippet, is_read, is_starred, has_attachment,
                            size_bytes, eml_rel_path, content_sha256, sync_state, search_norm,
                            norm_subject, subject_is_reply, sender_auth
                         ) VALUES (
                            ?1, 'acc_100k', ?2, ?3, ?4, ?5,
                            ?6, ?7, ?8, 'Peer', 'peer@example.org', 'owner@example.com',
                            '', ?9, 'snippet', 1, 0, 0,
                            4096, '', ?10, 'full', ?11,
                            'subject', 0, 'pass'
                         )",
                    )
                    .unwrap();
                let mut ins_b = conn
                    .prepare(
                        "INSERT INTO message_bodies (message_id, text_body, html_body) VALUES (?1, ?2, NULL)",
                    )
                    .unwrap();

                for i in 0..total {
                    let is_recent = i >= (total - recent_count);
                    let date_ts = if is_recent {
                        let offset = ((i - (total - recent_count)) as i64) * (360 * 86_400)
                            / (recent_count as i64);
                        now_ts - 360 * 86_400 + offset
                    } else {
                        let offset = (i as i64) * (4 * 365 * 86_400) / ((total - recent_count) as i64);
                        now_ts - 5 * 365 * 86_400 + offset
                    };
                    let folder_id = if i % 10 == 0 { "f_sent" } else { "f_inbox" };
                    let id = format!("m100k_{i:06}");
                    let rfc_id = format!("<msg-{i:06}@bench.example>");
                    let (irt, refs_json) = if i % 3 == 0 {
                        let p1 = format!("<parent-{:06}@bench.example>", i / 3);
                        let p0 = format!("<root-{:06}@bench.example>", i / 9);
                        (Some(p1.clone()), format!("[\"{p0}\",\"{p1}\"]"))
                    } else {
                        (None, "[]".to_string())
                    };
                    let thr = format!("thr_{:06}", i / 3);
                    let subj = format!("Message #{i:06}");
                    let sha = format!("sha_{i:06}");
                    ins_m
                        .execute(params![
                            id,
                            folder_id,
                            (i + 1) as i64,
                            rfc_id,
                            irt,
                            refs_json,
                            thr,
                            subj,
                            date_ts,
                            sha,
                            pad_search
                        ])
                        .unwrap();
                    ins_b.execute(params![id, pad_body]).unwrap();
                }
            }
            conn.execute_batch("COMMIT; PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")
                .unwrap();
        }
        let db_mb = std::fs::metadata(&template_db).unwrap().len() as f64 / (1024.0 * 1024.0);
        let seed_s = t_seed.elapsed().as_secs_f64();

        // 1) Breakdown measurement of the raw SQLite steps on copy 1
        std::fs::copy(&template_db, &breakdown_db).unwrap();
        {
            let conn = rusqlite::Connection::open(&breakdown_db).unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")
                .unwrap();
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();

            let t_ddl = Instant::now();
            conn.execute_batch(super::MIGRATION_0021).unwrap();
            let ddl_ms = t_ddl.elapsed().as_secs_f64() * 1000.0;

            let t_upd = Instant::now();
            conn.execute_batch(
                "UPDATE messages
                 SET rfc_message_id_norm = LOWER(TRIM(TRIM(TRIM(rfc_message_id), '<>'), ' ' || char(9) || char(10) || char(13)))
                 WHERE rfc_message_id IS NOT NULL
                   AND TRIM(rfc_message_id) != ''
                   AND rfc_message_id_norm = '';",
            )
            .unwrap();
            let upd_all_ms = t_upd.elapsed().as_secs_f64() * 1000.0;

            let t_refs = Instant::now();
            let mut sel = conn
                .prepare(
                    "SELECT id, account_id, in_reply_to, references_json, date_ts
                     FROM messages
                     WHERE (in_reply_to IS NOT NULL AND TRIM(in_reply_to) != '')
                        OR (references_json IS NOT NULL AND references_json != '' AND references_json != '[]')",
                )
                .unwrap();
            let rows = sel
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            drop(sel);
            let mut ins_ref = conn
                .prepare(
                    "INSERT OR IGNORE INTO message_reply_refs (account_id, ref_id_norm, message_id, date_ts)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .unwrap();
            for (msg_id, acct_id, in_reply_to, refs_json, date_ts) in rows {
                let mut seen = Vec::new();
                if let Some(ref irt) = in_reply_to {
                    for key in rustyfox_core::eml::extract_canonical_message_ids_from_header(irt) {
                        if !seen.contains(&key) {
                            seen.push(key);
                        }
                    }
                }
                if !refs_json.is_empty() && refs_json != "[]" {
                    for token in serde_json::from_str::<Vec<String>>(&refs_json).unwrap_or_default() {
                        for key in rustyfox_core::eml::extract_canonical_message_ids_from_header(&token) {
                            if !seen.contains(&key) {
                                seen.push(key);
                            }
                        }
                    }
                }
                for key in seen {
                    ins_ref.execute(params![acct_id, key, msg_id, date_ts]).unwrap();
                }
            }
            let refs_all_ms = t_refs.elapsed().as_secs_f64() * 1000.0;
            conn.execute_batch("COMMIT;").unwrap();

            println!(
                "BENCH_100K_MIG21_RAW_BREAKDOWN: db_mb={db_mb:.1} seed_s={seed_s:.2} ddl_ms={ddl_ms:.1} update_all_rfc_norm_ms={upd_all_ms:.1} backfill_all_reply_refs_ms={refs_all_ms:.1}"
            );
        }

        // 2) Actual StorageStore::open_file end-to-end upgrade time on copy 2
        std::fs::copy(&template_db, &open_db).unwrap();
        let t_open = Instant::now();
        let store = StorageStore::open_file(&open_db).unwrap();
        let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;
        let ref_rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM message_reply_refs", [], |r| r.get(0))
            .unwrap();
        let norm_rows: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE rfc_message_id_norm != ''",
                [],
                |r| r.get(0),
            )
            .unwrap();
        println!(
            "BENCH_100K_MIG21_OPEN_FILE: db_mb={db_mb:.1} open_upgrade_ms={open_ms:.1} norm_rows={norm_rows} reply_ref_rows={ref_rows}"
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v22_migration_backfills_only_last_30_days_and_recomputes_on_body_upgrade() {
        let dir = std::env::temp_dir().join(format!(
            "rustyfox_v22_mig_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("rustyfox.db");
        let now_ts = chrono::Utc::now().timestamp();
        let recent_ts = now_ts - 2 * 86_400;
        let old_ts = now_ts - 45 * 86_400;

        // Seed a v21 database before v22 exists
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
            conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(rustyfox_core::search::normalize_fullwidth_alnum(&s))
            })
            .unwrap();
            conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(&s)))
            })
            .unwrap();
            conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
                let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
                let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
                Ok(rustyfox_core::search::format_code_tokens_column(&[
                    s0.as_str(),
                    s1.as_str(),
                    s2.as_str(),
                ]))
            })
            .unwrap();
            let migrations: [&str; 21] = [
                super::MIGRATION_0001,
                super::MIGRATION_0002,
                super::MIGRATION_0003,
                super::MIGRATION_0004,
                super::MIGRATION_0005,
                super::MIGRATION_0006,
                super::MIGRATION_0007,
                super::MIGRATION_0008,
                super::MIGRATION_0009,
                super::MIGRATION_0010,
                super::MIGRATION_0011,
                super::MIGRATION_0012,
                super::MIGRATION_0013,
                super::MIGRATION_0014,
                super::MIGRATION_0015,
                super::MIGRATION_0016,
                super::MIGRATION_0017,
                super::MIGRATION_0018,
                super::MIGRATION_0019,
                super::MIGRATION_0020,
                super::MIGRATION_0021,
            ];
            for (idx, sql) in migrations.iter().enumerate() {
                conn.execute_batch(sql).unwrap();
                conn.execute_batch(&format!("PRAGMA user_version = {};", idx + 1))
                    .unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                 VALUES ('acc_v22', 'imap', 'u@example.test', 'U', 'imap.example.test', 993, 'implicit_tls', 'smtp.example.test', 465, 'implicit_tls', 'u@example.test', 0, 1, ?1)",
                params![old_ts],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                 VALUES ('fld_v22', 'acc_v22', 'INBOX', 'INBOX', 'inbox')",
                [],
            )
            .unwrap();
            let seed_msg = |id: &str, subj: &str, body: &str, ts: i64| {
                conn.execute(
                    "INSERT INTO messages (
                        id, account_id, folder_id, thread_id, subject, from_addr, to_addrs,
                        date_ts, snippet, sync_state, search_norm
                     ) VALUES (?1, 'acc_v22', 'fld_v22', ?1, ?2, 'no-reply@example.test', 'u@example.test', ?3, ?4, 'full', ?5)",
                    params![id, subj, ts, body, format!("{} {}", subj, body).to_lowercase()],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO message_bodies (message_id, text_body, html_body) VALUES (?1, ?2, NULL)",
                    params![id, body],
                )
                .unwrap();
            };
            seed_msg("m_recent_otp", "登录验证码", "您的验证码是 849201，5分钟内有效。", recent_ts);
            seed_msg("m_recent_ok", "订单通知", "您的订单号 849201 已发货。", recent_ts);
            seed_msg("m_old_otp", "登录验证码", "旧验证码 112233 已过期。", old_ts);
        }

        // Opening upgrades v21 -> latest and backfills ONLY recent 30 days for v22
        let store = StorageStore::open_file(&db_path).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, super::LATEST_SCHEMA_VERSION);

        let flag = |id: &str| -> i32 {
            store
                .conn
                .query_row("SELECT is_auth_message FROM messages WHERE id = ?1", params![id], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(flag("m_recent_otp"), 1);
        assert_eq!(flag("m_recent_ok"), 0);
        assert_eq!(flag("m_old_otp"), -1, "older >30d rows must not be scanned during v22 migration");

        // Header-only message starts non-auth, then flips to 1 when body arrives via upgrade_message_to_body_only
        let hdr_only = MessageDetail {
            header: MessageHeader {
                id: "m_hdr_later".into(),
                account_id: "acc_v22".into(),
                folder_id: "fld_v22".into(),
                imap_uid: Some(900),
                rfc_message_id: Some("<hdr900@example.test>".into()),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_hdr900".into(),
                subject: "账户安全通知".into(),
                from_name: Some("Security".into()),
                from_addr: "sec@example.test".into(),
                to_addrs: "u@example.test".into(),
                cc_addrs: String::new(),
                date_ts: recent_ts,
                snippet: String::new(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 512,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::HeadersOnly,
                sender_auth: SenderAuthStatus::Pass,
            },
            text_body: String::new(),
            html_body: None,
            attachments: vec![],
        };
        store.insert_message(&hdr_only).unwrap();
        assert_eq!(flag("m_hdr_later"), 0);

        store
            .upgrade_message_to_body_only(
                "m_hdr_later",
                "您的安全验证码是：604918，请勿泄露。",
                None,
                "您的安全验证码是：604918",
                None,
            )
            .unwrap();
        assert_eq!(flag("m_hdr_later"), 1, "upgrade_message_to_body_only must recompute is_auth_message");

        // upgrade_message_to_full also recomputes is_auth_message
        let mut full_upgrade = hdr_only.clone();
        full_upgrade.header.id = "m_hdr_full".into();
        full_upgrade.header.imap_uid = Some(901);
        store.insert_message(&full_upgrade).unwrap();
        assert_eq!(flag("m_hdr_full"), 0);
        full_upgrade.header.sync_state = MessageSyncState::Full;
        full_upgrade.text_body =
            "Click to reset your password: https://id.example.test/reset-password?token=xyz987654"
                .into();
        store.upgrade_message_to_full("m_hdr_full", &full_upgrade).unwrap();
        assert_eq!(flag("m_hdr_full"), 1, "upgrade_message_to_full must recompute is_auth_message");

        // Unchecked (-1) recent message fails closed in SQL before backfill, then classifies after backfill
        store
            .conn
            .execute("UPDATE messages SET is_auth_message = -1 WHERE id = 'm_recent_ok'", [])
            .unwrap();
        let cutoff = now_ts - rustyfox_core::otp::AUTH_MESSAGE_HIDE_WINDOW_SECS;
        let (rows_before_bf, total_before_bf) = store
            .search_messages_page_for_accounts_with_privacy("", Some("acc_v22"), None, &[], Some(cutoff), 50, 0)
            .unwrap();
        assert_eq!(total_before_bf, 1, "only m_old_otp is visible while m_recent_ok is unchecked -1");
        assert_eq!(rows_before_bf[0].id, "m_old_otp");

        let backfilled = store.backfill_recent_unchecked_auth_messages(cutoff).unwrap();
        assert_eq!(backfilled, 1);
        assert_eq!(flag("m_recent_ok"), 0);
        let (rows_after_bf, total_after_bf) = store
            .search_messages_page_for_accounts_with_privacy("", Some("acc_v22"), None, &[], Some(cutoff), 50, 0)
            .unwrap();
        assert_eq!(total_after_bf, 2);
        let ids: Vec<&str> = rows_after_bf.iter().map(|m| m.id.as_str()).collect();
        assert!(ids.contains(&"m_recent_ok"));
        assert!(ids.contains(&"m_old_otp"));

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "100k-row v21->v22 migration & search latency benchmark; run with --ignored --nocapture"]
    fn bench_100k_v21_to_v22_migration_and_search_overhead() {
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!(
            "rustyfox_bench_100k_v22_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("bench_v21.db");
        let now_ts = chrono::Utc::now().timestamp();
        let total = 100_000usize;
        let recent_30d_count = 2_000usize;

        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let det_utf8 = rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
            conn.create_scalar_function("rf_norm_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(rustyfox_core::search::normalize_fullwidth_alnum(&s))
            })
            .unwrap();
            conn.create_scalar_function("rf_has_fw", 1, det_utf8, |ctx| {
                let s = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                Ok(i32::from(rustyfox_core::search::contains_fullwidth_alnum(&s)))
            })
            .unwrap();
            conn.create_scalar_function("rf_code_tokens", 3, det_utf8, |ctx| {
                let s0 = ctx.get::<Option<String>>(0)?.unwrap_or_default();
                let s1 = ctx.get::<Option<String>>(1)?.unwrap_or_default();
                let s2 = ctx.get::<Option<String>>(2)?.unwrap_or_default();
                Ok(rustyfox_core::search::format_code_tokens_column(&[
                    s0.as_str(),
                    s1.as_str(),
                    s2.as_str(),
                ]))
            })
            .unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = OFF; PRAGMA foreign_keys = ON;")
                .unwrap();
            let migrations: [&str; 21] = [
                super::MIGRATION_0001,
                super::MIGRATION_0002,
                super::MIGRATION_0003,
                super::MIGRATION_0004,
                super::MIGRATION_0005,
                super::MIGRATION_0006,
                super::MIGRATION_0007,
                super::MIGRATION_0008,
                super::MIGRATION_0009,
                super::MIGRATION_0010,
                super::MIGRATION_0011,
                super::MIGRATION_0012,
                super::MIGRATION_0013,
                super::MIGRATION_0014,
                super::MIGRATION_0015,
                super::MIGRATION_0016,
                super::MIGRATION_0017,
                super::MIGRATION_0018,
                super::MIGRATION_0019,
                super::MIGRATION_0020,
                super::MIGRATION_0021,
            ];
            for (idx, sql) in migrations.iter().enumerate() {
                conn.execute_batch(sql).unwrap();
                conn.execute_batch(&format!("PRAGMA user_version = {};", idx + 1))
                    .unwrap();
            }
            conn.execute(
                "INSERT INTO accounts (id, kind, email, display_name, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, username, send_imap_id, auto_append_sent, created_at)
                 VALUES ('acc_100k', 'imap', 'owner@example.test', 'Owner', 'imap.example.test', 993, 'implicit_tls', 'smtp.example.test', 465, 'implicit_tls', 'owner@example.test', 0, 1, ?1)",
                params![now_ts - 5 * 365 * 86_400],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO folders (id, account_id, imap_name, display_name, role)
                 VALUES ('f_inbox', 'acc_100k', 'INBOX', 'Inbox', 'inbox')",
                [],
            )
            .unwrap();
            let normal_body = "Quarterly schedule review and engineering document summary. ".repeat(8);
            let normal_html = format!(
                "<html><body><style>.h{{color:#333}}</style><div class=\"wrap\"><p>{}</p><p><a href=\"https://docs.example.org/lessons/2026-planning-guide?utm_source=digest\">View report</a></p></div></body></html>",
                "Quarterly engineering update & document summary 2026年 1200人. ".repeat(12)
            );
            let otp_body = "您的邮件客户端不支持 HTML，请升级后查看。";
            let otp_html = "<html><body><p>您的登录验证码是：<b>482910</b>，5分钟内有效。</p></body></html>";
            let normal_search = "quarterly schedule review engineering document summary 报告 发票";
            let otp_search = "登录验证码 您的登录验证码是 482910";
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
            {
                let mut ins_m = conn
                    .prepare(
                        "INSERT INTO messages (
                            id, account_id, folder_id, imap_uid, thread_id, subject, from_addr, to_addrs,
                            date_ts, snippet, is_read, sync_state, search_norm, norm_subject, sender_auth
                         ) VALUES (?1, 'acc_100k', 'f_inbox', ?2, ?3, ?4, 'peer@example.test', 'owner@example.test', ?5, ?6, 1, 'full', ?7, 'subject', 'pass')",
                    )
                    .unwrap();
                let mut ins_b = conn
                    .prepare("INSERT INTO message_bodies (message_id, text_body, html_body) VALUES (?1, ?2, ?3)")
                    .unwrap();
                let mut ins_fts = conn
                    .prepare(
                        "INSERT INTO messages_fts (rowid, message_id, subject, from_addr, to_addrs, cc_addrs, text_body, attachment_names, code_tokens)
                         VALUES (?1, ?2, ?3, 'peer@example.test', 'owner@example.test', '', ?4, '', '')",
                    )
                    .unwrap();
                for i in 0..total {
                    let is_recent = i >= (total - recent_30d_count);
                    let date_ts = if is_recent {
                        let offset = ((i - (total - recent_30d_count)) as i64) * (29 * 86_400)
                            / (recent_30d_count as i64);
                        now_ts - 29 * 86_400 + offset
                    } else {
                        let offset = (i as i64) * (4 * 365 * 86_400) / ((total - recent_30d_count) as i64);
                        now_ts - 5 * 365 * 86_400 + offset
                    };
                    let is_otp = is_recent && i % 40 == 0;
                    let id = format!("m_{i:06}");
                    let thr = format!("t_{:06}", i / 3);
                    let (subj, body, html_opt, sn) = if is_otp {
                        ("登录验证码", otp_body, Some(otp_html), otp_search)
                    } else if is_recent {
                        ("Quarterly Review 报告", normal_body.as_str(), Some(normal_html.as_str()), normal_search)
                    } else {
                        ("Quarterly Review 报告", normal_body.as_str(), None, normal_search)
                    };
                    ins_m.execute(params![id, (i + 1) as i64, thr, subj, date_ts, body, sn]).unwrap();
                    let rowid = conn.last_insert_rowid();
                    ins_b.execute(params![id, body, html_opt]).unwrap();
                    ins_fts.execute(params![rowid, id, subj, body]).unwrap();
                }
            }
            conn.execute_batch("COMMIT; PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")
                .unwrap();
        }

        let t_mig = Instant::now();
        let store = StorageStore::open_file(&db_path).unwrap();
        let mig_ms = t_mig.elapsed().as_secs_f64() * 1000.0;

        let auth_1: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM messages WHERE is_auth_message = 1", [], |r| r.get(0))
            .unwrap();
        let auth_0: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM messages WHERE is_auth_message = 0", [], |r| r.get(0))
            .unwrap();
        let auth_neg1: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM messages WHERE is_auth_message = -1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(auth_1, 50);
        assert_eq!(auth_0, 1950);
        assert_eq!(auth_neg1, 98_000);
        assert!(
            mig_ms < 1_000.0,
            "v21->v22 migration on 100k DB must stay under 1000ms, got {mig_ms:.1}ms"
        );

        let cutoff = now_ts - rustyfox_core::otp::AUTH_MESSAGE_HIDE_WINDOW_SECS;
        let _ = store
            .search_messages_page_for_accounts_with_privacy("quarterly", None, None, &[], None, 50, 0)
            .unwrap();
        let measure = |q: &str, ex: Option<i64>| -> (f64, usize) {
            let mut best = f64::MAX;
            let mut tot = 0usize;
            for _ in 0..5 {
                let t = Instant::now();
                let (_rows, total_hits) = store
                    .search_messages_page_for_accounts_with_privacy(q, None, None, &[], ex, 50, 0)
                    .unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if ms < best {
                    best = ms;
                }
                tot = total_hits;
            }
            (best, tot)
        };
        let (empty_before_ms, empty_before_tot) = measure("", None);
        let (empty_after_ms, empty_after_tot) = measure("", Some(cutoff));
        let (fts_before_ms, fts_before_tot) = measure("quarterly", None);
        let (fts_after_ms, fts_after_tot) = measure("quarterly", Some(cutoff));
        let (cjk_before_ms, cjk_before_tot) = measure("报告", None);
        let (cjk_after_ms, cjk_after_tot) = measure("报告", Some(cutoff));

        assert_eq!(empty_before_tot, 100_000);
        assert_eq!(empty_after_tot, 99_950);
        assert_eq!(fts_before_tot, fts_after_tot);
        assert_eq!(cjk_before_tot, cjk_after_tot);

        println!(
            "BENCH_100K_V22: mig_ms={mig_ms:.1} auth1={auth_1} auth0={auth_0} old_neg1={auth_neg1} \
             empty_ms={empty_before_ms:.2}->{empty_after_ms:.2} \
             fts_ms={fts_before_ms:.2}->{fts_after_ms:.2} \
             cjk2_ms={cjk_before_ms:.2}->{cjk_after_ms:.2}"
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_unchecked_auth_rows_stay_hidden_when_backfill_fails() {
        let store = StorageStore::open_in_memory().unwrap();
        let acct = Account {
            id: "acc_fail_closed".into(),
            email: "u@example.org".into(),
            display_name: "U".into(),
            kind: AccountKind::LocalArchive,
            imap_host: String::new(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: String::new(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: String::new(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        let inbox = Folder {
            id: "fld_fail_closed".into(),
            account_id: acct.id.clone(),
            imap_name: "INBOX".into(),
            display_name: "INBOX".into(),
            role: FolderRole::Inbox,
            uid_validity: None,
            last_uid: 0,
            unread_count: 2,
        };
        store.upsert_folder(&inbox).unwrap();

        let now_ts = chrono::Utc::now().timestamp();
        let cutoff = now_ts - rustyfox_core::otp::AUTH_MESSAGE_HIDE_WINDOW_SECS;

        let mk = |id: &str, subj: &str, body: &str, ts: i64| MessageDetail {
            header: MessageHeader {
                id: id.into(),
                account_id: acct.id.clone(),
                folder_id: inbox.id.clone(),
                imap_uid: None,
                rfc_message_id: Some(format!("<{id}@example.org>")),
                in_reply_to: None,
                references: vec![],
                thread_id: "thr_fc".into(),
                subject: subj.into(),
                from_name: Some("Sender".into()),
                from_addr: "sender@example.org".into(),
                to_addrs: "u@example.org".into(),
                cc_addrs: String::new(),
                date_ts: ts,
                snippet: body.into(),
                is_read: false,
                is_starred: false,
                has_attachment: false,
                size_bytes: 256,
                eml_rel_path: format!("Mail/acc_fail_closed/INBOX/{id}.eml"),
                content_sha256: format!("sha_{id}"),
                sync_state: MessageSyncState::Full,
                sender_auth: SenderAuthStatus::Pass,
            },
            text_body: body.into(),
            html_body: None,
            attachments: vec![],
        };

        store
            .insert_message(&mk("m_checked_ok", "Normal update", "Project milestone ready", now_ts - 60))
            .unwrap();
        store
            .insert_message(&mk("m_unchecked_recent", "Login code", "Your verification code is 482910", now_ts - 30))
            .unwrap();
        store
            .insert_message(&mk("m_unchecked_old", "Old code", "Your verification code is 111222", cutoff - 86_400))
            .unwrap();

        // Force both m_unchecked_recent and m_unchecked_old back to `-1` (unchecked).
        store
            .conn
            .execute(
                "UPDATE messages SET is_auth_message = -1 WHERE id IN ('m_unchecked_recent', 'm_unchecked_old')",
                [],
            )
            .unwrap();

        // Install a trigger that aborts any UPDATE on messages so backfill fails with Err.
        store
            .conn
            .execute(
                "CREATE TRIGGER block_auth_backfill BEFORE UPDATE ON messages
                 BEGIN
                   SELECT RAISE(ABORT, 'simulated backfill failure');
                 END;",
                [],
            )
            .unwrap();

        assert!(
            store.backfill_recent_unchecked_auth_messages(cutoff).is_err(),
            "backfill must fail under simulated write error"
        );

        // Fail-closed proof: recent `-1` row stays excluded from search, folder listing, and thread queries,
        // while checked `0` row and expired (>30d) `-1` row remain visible.
        let (search_rows, total) = store
            .search_messages_page_for_accounts_with_privacy("", Some(&acct.id), None, &[], Some(cutoff), 50, 0)
            .unwrap();
        assert_eq!(total, 2);
        let search_ids: Vec<&str> = search_rows.iter().map(|m| m.id.as_str()).collect();
        assert!(search_ids.contains(&"m_checked_ok"));
        assert!(search_ids.contains(&"m_unchecked_old"));
        assert!(!search_ids.contains(&"m_unchecked_recent"));

        let (otp_rows, otp_total) = store
            .search_messages_page_for_accounts_with_privacy("482910", Some(&acct.id), None, &[], Some(cutoff), 50, 0)
            .unwrap();
        assert_eq!(otp_total, 0);
        assert!(otp_rows.is_empty());

        let folder_rows = store
            .list_folder_messages_filtered(&inbox.id, 50, 0, Some(cutoff))
            .unwrap();
        assert!(!folder_rows.iter().any(|m| m.id == "m_unchecked_recent"));
        assert_eq!(folder_rows.len(), 2);

        let thread_rows = store
            .get_thread_messages_filtered(Some(&acct.id), "thr_fc", Some(cutoff))
            .unwrap();
        assert!(!thread_rows.iter().any(|m| m.header.id == "m_unchecked_recent"));
        assert_eq!(thread_rows.len(), 2);
    }

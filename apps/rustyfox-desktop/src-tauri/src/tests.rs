use std::path::{Path, PathBuf};

use rustyfox_core::model::MessageHeader;
use rustyfox_mcp_core::McpPolicy;
use uuid::Uuid;

use crate::{
    commands::{
        accounts_folders::validate_folder_leaf_name,
        attachments::{
            build_attachment_preview, build_attachment_preview_with_mode,
            is_blocked_executable_attachment, validate_binary_attachment_preview,
            write_attachment_safely, write_bytes_with_motw,
        },
        messages::render_html_and_visible_attachments,
        org_mcp::{resolve_mcp_stdio_command_from_exe, validate_external_http_url},
    },
    mailto::{extract_mailto_from_args, parse_mailto_uri},
    specta_builder,
    state::{
        DEMO_MARKER_FILE, is_forbidden_write_target, prepare_demo_dir, resolve_bearer_token_with,
        resolve_data_dir,
    },
    tray_idle::{format_new_mail_notification, format_tray_tooltip},
};

    #[test]
    fn demo_mode_ignores_custom_data_dir_and_requires_marker_before_wipe() {
        let resolved = resolve_data_dir(true, Some("D:\\RealMailbox"), Some("C:\\Users\\x\\AppData\\Local"));
        assert!(resolved.starts_with(std::env::temp_dir()));
        assert_ne!(resolved, PathBuf::from("D:\\RealMailbox"));

        let prod = resolve_data_dir(false, Some("D:\\RealMailbox"), Some("C:\\Users\\x\\AppData\\Local"));
        assert_eq!(prod, PathBuf::from("D:\\RealMailbox"));

        let real_dir = std::env::temp_dir().join(format!("rustyfox_real_guard_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&real_dir).unwrap();
        let sentinel = real_dir.join("precious.db");
        std::fs::write(&sentinel, b"do-not-delete").unwrap();

        let err = prepare_demo_dir(&real_dir).expect_err("must refuse deleting dir without marker");
        assert!(err.contains(DEMO_MARKER_FILE));
        assert!(sentinel.is_file());
        let _ = std::fs::remove_dir_all(&real_dir);

        let demo_dir = std::env::temp_dir().join(format!("rustyfox_demo_guard_{}", Uuid::new_v4().simple()));
        prepare_demo_dir(&demo_dir).expect("initial create");
        assert!(demo_dir.join(DEMO_MARKER_FILE).is_file());
        std::fs::write(demo_dir.join("stale.txt"), b"old").unwrap();
        prepare_demo_dir(&demo_dir).expect("marked dir resets cleanly");
        assert!(!demo_dir.join("stale.txt").exists());
        assert!(demo_dir.join(DEMO_MARKER_FILE).is_file());
        let _ = std::fs::remove_dir_all(&demo_dir);
    }

    #[test]
    fn attachment_write_sanitizes_deduplicates_and_writes_motw() {
        let dir = std::env::temp_dir().join(format!("rustyfox_dl_test_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();

        let p1 = write_attachment_safely(&dir, "report.pdf", b"first").unwrap();
        let p2 = write_attachment_safely(&dir, "report.pdf", b"second").unwrap();
        assert_eq!(p1.file_name().unwrap().to_str().unwrap(), "report.pdf");
        assert_eq!(p2.file_name().unwrap().to_str().unwrap(), "report (1).pdf");
        assert_eq!(std::fs::read(&p1).unwrap(), b"first");
        assert_eq!(std::fs::read(&p2).unwrap(), b"second");

        let ads = write_attachment_safely(&dir, "foo.pdf:evil.exe", b"x").unwrap();
        assert!(!ads.file_name().unwrap().to_str().unwrap().contains(':'));

        let reserved = write_attachment_safely(&dir, "CON.txt", b"x").unwrap();
        assert_eq!(reserved.file_name().unwrap().to_str().unwrap(), "_CON.txt");

        let long_name = format!("{}.exe", "A".repeat(240));
        let long_saved = write_attachment_safely(&dir, &long_name, b"MZ").unwrap();
        assert!(long_saved.file_name().unwrap().to_str().unwrap().ends_with(".exe"));
        #[cfg(target_os = "windows")]
        {
            let mut z_long = long_saved.as_os_str().to_os_string();
            z_long.push(":Zone.Identifier");
            let motw_long = std::fs::read_to_string(PathBuf::from(z_long)).unwrap();
            assert!(motw_long.contains("ZoneId=3"));
        }

        let exact = write_bytes_with_motw(&dir.join("custom.txt"), b"hello").unwrap();
        assert_eq!(std::fs::read(&exact).unwrap(), b"hello");

        let img_preview = build_attachment_preview("pic.png".into(), "image/png".into(), b"\x89PNG");
        assert_eq!(img_preview.kind, "image");
        assert!(img_preview.data_uri.unwrap().starts_with("data:image/png;base64,"));

        let svg_preview = build_attachment_preview(
            "vector.svg".into(),
            "image/svg+xml".into(),
            b"<svg><script>alert(1)</script></svg>",
        );
        assert_eq!(svg_preview.kind, "text");
        assert!(svg_preview.data_uri.is_none());

        let huge = vec![0u8; 5 * 1024 * 1024 + 1];
        let huge_preview = build_attachment_preview("big.pdf".into(), "application/pdf".into(), &huge);
        assert_eq!(huge_preview.kind, "unsupported");

        assert_eq!(format_tray_tooltip(0, true), "RustyFox · 全部已读");
        assert_eq!(format_tray_tooltip(7, true), "RustyFox · 7 封未读");
        assert_eq!(format_tray_tooltip(0, false), "RustyFox · All read");
        assert_eq!(format_tray_tooltip(7, false), "RustyFox · 7 unread");
        assert!(format_new_mail_notification(&[], true).is_none());
        assert!(format_new_mail_notification(&[], false).is_none());

        let sample_hdr = |id: &str, name: Option<&str>, subj: &str, snippet: &str| MessageHeader {
            id: id.into(),
            account_id: "a1".into(),
            folder_id: "f1".into(),
            imap_uid: Some(1),
            rfc_message_id: None,
            in_reply_to: None,
            references: vec![],
            thread_id: id.into(),
            subject: subj.into(),
            from_name: name.map(Into::into),
            from_addr: "alice@example.com".into(),
            to_addrs: "me@example.com".into(),
            cc_addrs: String::new(),
            date_ts: 1_797_700_000,
            snippet: snippet.into(),
            is_read: false,
            is_starred: false,
            has_attachment: false,
            size_bytes: 128,
            eml_rel_path: "Mail/a1/INBOX/2026-12/m.eml".into(),
            content_sha256: "sha".into(),
            sync_state: rustyfox_core::model::MessageSyncState::Full,
            sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
        };
        let (t1, b1) = format_new_mail_notification(&[sample_hdr("m1", Some("周明"), "发票核对", "请查看附件")], true).unwrap();
        assert_eq!(t1, "周明");
        assert!(b1.contains("发票核对") && b1.contains("请查看附件"));

        let (t2, b2) = format_new_mail_notification(&[
            sample_hdr("m1", Some("周明"), "发票核对", ""),
            sample_hdr("m2", None, "会议纪要", ""),
            sample_hdr("m3", Some("李雷"), "项目进度", ""),
        ], true)
        .unwrap();
        assert_eq!(t2, "RustyFox · 收到 3 封新邮件");
        assert!(b2.contains("周明: 发票核对") && b2.contains("alice@example.com: 会议纪要"));

        let (t2_en, b2_en) = format_new_mail_notification(&[
            sample_hdr("m1", Some("Alice"), "", ""),
            sample_hdr("m2", None, "Budget", ""),
        ], false)
        .unwrap();
        assert_eq!(t2_en, "RustyFox · 2 new messages");
        assert!(b2_en.contains("Alice: (No Subject)") && b2_en.contains("alice@example.com: Budget"));

        #[cfg(target_os = "windows")]
        {
            let mut z = p1.as_os_str().to_os_string();
            z.push(":Zone.Identifier");
            let motw = std::fs::read_to_string(PathBuf::from(z)).unwrap();
            assert!(motw.contains("ZoneId=3"));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_external_urls_and_mcp_policy() {
        assert!(validate_external_http_url("https://example.com/a?x=1").is_ok());
        assert!(validate_external_http_url("HTTP://localhost:8080").is_ok());
        for bad in [
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "mailto:alice@qq.com",
            "ms-msdt:/id",
            "https://",
        ] {
            assert!(validate_external_http_url(bad).is_err(), "expected reject for {bad}");
        }

        let mut p = McpPolicy::default();
        assert!(p.validate().is_ok());
        p.server.http_bind = "0.0.0.0:47291".into();
        assert!(p.validate().is_err());

        p.server.http_bind = "127.0.0.1:47291".into();
        p.limits.max_sends_per_hour = 0;
        assert!(p.validate().is_err());

        p.limits.max_sends_per_hour = 20;
        p.limits.allowed_recipient_domains = vec!["bad@domain.com".into()];
        assert!(p.validate().is_err());
    }

    #[test]
    fn validates_mcp_bearer_token_length_and_reports_credman_write_failure() {
        let valid_cred = "k".repeat(40);
        // Short RUSTYFOX_MCP_TOKEN is rejected with warning and falls back to valid credential store token
        let (tok1, warn1) = resolve_bearer_token_with(
            Some("short-token"),
            || Ok(valid_cred.clone()),
            |_| panic!("should not overwrite existing valid cred"),
        );
        assert_eq!(tok1, valid_cred);
        assert!(warn1.as_deref().unwrap_or("").contains("RUSTYFOX_MCP_TOKEN"));

        // Valid >=32-byte RUSTYFOX_MCP_TOKEN succeeds with zero warnings
        let valid_env = "e".repeat(32);
        let (tok2, warn2) = resolve_bearer_token_with(
            Some(&valid_env),
            || Err("missing".into()),
            |_| panic!("should not write when valid env token provided"),
        );
        assert_eq!(tok2, valid_env);
        assert!(warn2.is_none());

        // Missing cred + write failure generates 64-char token and surfaces warning
        let (tok3, warn3) = resolve_bearer_token_with(
            None,
            || Err("not found".into()),
            |_| Err("Access denied".into()),
        );
        assert_eq!(tok3.len(), 64);
        assert!(warn3.as_deref().unwrap_or("").contains("Windows 凭据管理器"));
    }

    #[test]
    fn validates_folder_leaf_names_safely() {
        assert_eq!(validate_folder_leaf_name(" 项目归档 ").unwrap(), "项目归档");
        assert_eq!(validate_folder_leaf_name("Q4-Bills").unwrap(), "Q4-Bills");
        for bad in ["", "   ", ".", "..", "a..b", "a/b", "a\\b", "a*b", "a%b", "bad\nname"] {
            assert!(validate_folder_leaf_name(bad).is_err(), "expected reject for {bad:?}");
        }
    }

    #[test]
    fn parses_mailto_uris_safely_with_rfc6068_and_crlf_scrubbing() {
        let parsed = parse_mailto_uri(
            "MAILTO:alice+work@example.com?cc=bob%40example.com&bcc=sec@example.com&subject=2026%E5%8F%91%E7%A5%A8%0D%0ABcc:evil&body=Line1%0ALine2",
        )
        .expect("valid mailto");
        assert_eq!(parsed.to, "alice+work@example.com");
        assert_eq!(parsed.cc, "bob@example.com");
        assert_eq!(parsed.bcc, "sec@example.com");
        assert_eq!(parsed.subject, "2026发票Bcc:evil");
        assert_eq!(parsed.body, "Line1\nLine2");

        // Non-mailto and multi-byte UTF-8 args must safely return None without panicking
        assert!(parse_mailto_uri("https://example.com").is_none());
        assert!(parse_mailto_uri("中文路径参数").is_none());
        assert!(parse_mailto_uri("𐀀0ࠀ").is_none());

        let args = vec![
            "rustyfox.exe".to_string(),
            "--flag".to_string(),
            "mailto:finance@partner.cn?subject=Hello%20World".to_string(),
        ];
        let found = extract_mailto_from_args(&args).expect("should extract from argv");
        assert_eq!(found.to, "finance@partner.cn");
        assert_eq!(found.subject, "Hello World");
    }

    #[test]
    fn binary_attachment_preview_skips_base64_and_enforces_svg_and_size_guards() {
        let png_bytes = b"\x89PNG\r\n\x1a\nfake";
        let bin_img = build_attachment_preview_with_mode(
            "photo.png".into(),
            "image/png".into(),
            png_bytes,
            true,
        );
        assert_eq!(bin_img.kind, "image");
        assert!(bin_img.data_uri.is_none(), "binary mode must skip base64 encoding");

        let bin_pdf = build_attachment_preview_with_mode(
            "invoice.pdf".into(),
            "application/pdf".into(),
            b"%PDF-1.4",
            true,
        );
        assert_eq!(bin_pdf.kind, "pdf");
        assert!(bin_pdf.data_uri.is_none(), "binary PDF must defer bytes to read_attachment_binary");

        // SVG stays forced to plain-text source preview even when binary_transfer=true
        let svg_preview = build_attachment_preview_with_mode(
            "diagram.svg".into(),
            "image/svg+xml".into(),
            b"<svg><script>alert(1)</script></svg>",
            true,
        );
        assert_eq!(svg_preview.kind, "text");
        assert!(svg_preview.data_uri.is_none());

        assert!(validate_binary_attachment_preview("diagram.svg", "image/svg+xml", 64).is_err());
        assert!(validate_binary_attachment_preview("x.png", "image/svg+xml", 64).is_err());
        assert!(validate_binary_attachment_preview("big.pdf", "application/pdf", 5 * 1024 * 1024 + 1).is_err());
        assert!(validate_binary_attachment_preview("ok.pdf", "application/pdf", 5 * 1024 * 1024).is_ok());
    }

    #[test]
    fn exports_typescript_bindings_for_all_ipc_commands() {
        let bindings_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
        specta_builder()
            .export(specta_typescript::Typescript::default(), &bindings_path)
            .expect("tauri-specta should export valid TypeScript bindings");
        let generated = std::fs::read_to_string(&bindings_path).expect("bindings.ts readable");
        assert!(generated.contains("getShellStatus"));
        assert!(generated.contains("discoverMailConfig"));
        assert!(generated.contains("readAttachmentBinary"));
        assert!(generated.contains("getMessageRawSource"));
        assert!(generated.contains("takePendingMailto"));
        assert!(generated.contains("pickDialogPath"));
        assert!(generated.contains("setAppLanguage"));
        assert!(generated.contains("listPendingImapOps"));
        assert!(generated.contains("retryPendingImapOps"));
        assert!(generated.contains("discardPendingImapOps"));
        assert!(generated.contains("bulkActionByQuery"));
        assert!(generated.contains("scheduleSendEmailUi"));
        assert!(generated.contains("cancelScheduledSendUi"));
        assert!(generated.contains("flushScheduledOutboxUi"));
        assert!(generated.contains("listOutboxMessages"));
        assert!(generated.contains("retryOutboxMessage"));
        assert!(generated.contains("discardOutboxMessage"));
        assert!(generated.contains("parseSearchQuery"));
        assert!(generated.contains("formatSearchQuery"));
        assert!(generated.contains("getSearchLocalCoverage"));
        assert!(generated.contains("listSavedSearches"));
        assert!(generated.contains("saveSearchPreset"));
        assert!(generated.contains("renameSavedSearch"));
        assert!(generated.contains("deleteSavedSearch"));
        assert!(!generated.contains("mockCommands"));
    }

    #[test]
    fn desktop_parse_and_format_search_query_round_trip_and_warnings() {
        let parsed = crate::commands::messages::parse_search_query(
            "from：Alan subject:\"5\\\" pipe\" filename:\"报价 单.pdf\" filetype:pdf larger:1M after:7d -draft".into(),
        );
        assert!(parsed.warnings.is_empty());
        assert!(!parsed.has_blocking_error);
        assert_eq!(parsed.draft.from, vec!["alan"]);
        assert_eq!(parsed.draft.subject, vec!["5\" pipe"]);
        assert_eq!(parsed.draft.filenames, vec!["报价 单.pdf"]);
        assert_eq!(parsed.draft.filetypes, vec!["pdf"]);
        assert_eq!(parsed.draft.larger.as_deref(), Some("1M"));
        assert_eq!(parsed.draft.after.as_deref(), Some("7d"));
        assert_eq!(parsed.draft.exclude_terms, vec!["draft"]);

        let formatted = crate::commands::messages::format_search_query(parsed.draft.clone());
        let reparsed = crate::commands::messages::parse_search_query(formatted);
        assert!(reparsed.warnings.is_empty());
        assert_eq!(reparsed.draft, parsed.draft);

        let bad = crate::commands::messages::parse_search_query("after:2026-13-40 bcc:carol@example.com".into());
        assert!(bad.has_blocking_error);
        assert_eq!(bad.warnings.len(), 2);
    }

    #[test]
    fn external_write_guard_blocks_data_dir_and_policy_directory() {
        let root = std::env::temp_dir().join(format!("rustyfox_write_guard_{}", Uuid::new_v4().simple()));
        let data_dir = root.join("data");
        let policy_dir = root.join("policy");
        let export_dir = root.join("exports");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&policy_dir).unwrap();
        std::fs::create_dir_all(&export_dir).unwrap();
        let policy_path = policy_dir.join("mcp_policy.toml");

        assert!(is_forbidden_write_target(&policy_path, &data_dir, &policy_path));
        assert!(is_forbidden_write_target(&policy_dir.join("other.toml"), &data_dir, &policy_path));
        assert!(is_forbidden_write_target(&data_dir.join("rustyfox.db"), &data_dir, &policy_path));
        assert!(is_forbidden_write_target(&data_dir.join("Mail/a/INBOX/x.eml"), &data_dir, &policy_path));
        assert!(!is_forbidden_write_target(&export_dir.join("invoice.pdf"), &data_dir, &policy_path));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolves_sibling_mcp_binary_when_present_and_falls_back_otherwise() {
        let root = std::env::temp_dir().join(format!("rustyfox_mcp_exe_{}", Uuid::new_v4().simple()));
        let with_sibling = root.join("installed");
        let without_sibling = root.join("dev");
        std::fs::create_dir_all(&with_sibling).unwrap();
        std::fs::create_dir_all(&without_sibling).unwrap();

        let desktop_exe = with_sibling.join("rustyfox.exe");
        let sibling_mcp = with_sibling.join("rustyfox-mcp.exe");
        std::fs::write(&desktop_exe, b"desktop").unwrap();
        std::fs::write(&sibling_mcp, b"mcp").unwrap();

        assert_eq!(
            resolve_mcp_stdio_command_from_exe(Some(&desktop_exe)),
            sibling_mcp.to_string_lossy().to_string()
        );
        assert_eq!(
            resolve_mcp_stdio_command_from_exe(Some(&without_sibling.join("rustyfox.exe"))),
            "rustyfox-mcp.exe"
        );
        assert_eq!(resolve_mcp_stdio_command_from_exe(None), "rustyfox-mcp.exe");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn app_state_tracks_sync_dirty_and_full_reconcile_interval() {
        use std::collections::{HashMap, HashSet};
        use std::sync::{Mutex, atomic::AtomicBool};
        use std::time::{Duration, Instant};

        let root = std::env::temp_dir().join(format!("rustyfox_state_sync_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let pool = rustyfox_storage::StoragePool::for_data_dir(&root);
        let state = crate::state::AppState {
            data_dir: root.clone(),
            data_dir_conflict: None,
            policy_path: root.join("mcp_policy.toml"),
            db_pool: pool,
            demo_mode: false,
            mica_applied: false,
            mica_status: String::new(),
            decorum_status: String::new(),
            mcp_bearer_token: "t".repeat(32),
            mcp_token_warning: None,
            mcp_endpoint: Mutex::new(String::new()),
            mcp_running: Mutex::new(false),
            mcp_event_bus: rustyfox_mcp_core::McpEventBus::default(),
            mcp_approval_broker: rustyfox_mcp_core::McpApprovalBroker::new(),
            idle_handles: Mutex::new(HashMap::new()),
            desktop_notifications: AtomicBool::new(false),
            locale_is_zh: AtomicBool::new(true),
            taskbar_badge_mode: Mutex::new(crate::taskbar_badge::TaskbarBadgeMode::Count),
            last_unread_total: std::sync::atomic::AtomicU32::new(0),
            badge_cache: Mutex::new(crate::taskbar_badge::TaskbarBadgeCache::default()),
            badge_frontend_synced: AtomicBool::new(false),
            last_notified_message: Mutex::new(None),
            pending_mailto: Mutex::new(None),
            pending_update: Mutex::new(None),
            update_in_flight: AtomicBool::new(false),
            approved_read_paths: Mutex::new(HashSet::new()),
            approved_write_paths: Mutex::new(HashSet::new()),
            sync_locks: std::sync::Arc::new(Mutex::new(HashMap::new())),
            sync_cancels: rustyfox_proto::sync::SyncCancelRegistry::new(),
            global_storage_lock: std::sync::Arc::new(tokio::sync::RwLock::new(())),
            last_full_reconcile: Mutex::new(HashMap::new()),
            sync_dirty: Mutex::new(HashMap::new()),
            bg_sync_active: Mutex::new(HashSet::new()),
            account_statuses: Mutex::new(HashMap::new()),
            recent_otps: Mutex::new(std::collections::VecDeque::new()),
            probe_cache: Mutex::new(HashMap::new()),
            client_import_profiles: Mutex::new(HashMap::new()),
            client_import_cancel: Mutex::new(None),
            client_import_runtime: std::sync::Arc::new(Mutex::new(
                crate::state::ClientImportStateSnapshot::idle(),
            )),
            scheduler_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
            startup_recovery_tx: std::sync::Arc::new(tokio::sync::watch::channel(true).0),
        };

        // In-memory recent OTP cache: dedup, newest-first, capped at 3.
        for i in 1..=4 {
            assert!(state.record_recent_otp(crate::state::RecentOtpEntry {
                code: format!("10000{i}"),
                source_name: format!("Svc{i}"),
                received_ts: i,
                message_id: format!("m{i}"),
            }));
        }
        let otps = state.recent_otp_snapshots();
        assert_eq!(otps.len(), 3);
        assert_eq!(otps[0].code, "100004");
        assert_eq!(otps[2].code, "100002");
        assert_eq!(
            crate::tray_idle::format_tray_otp_label(&otps[0], true),
            "复制验证码 100004 · Svc4"
        );
        assert_eq!(
            crate::tray_idle::format_tray_otp_label(&otps[0], false),
            "Copy code 100004 · Svc4"
        );
        // Re-inserting identical head entry reports unchanged.
        assert!(!state.record_recent_otp(otps[0].clone()));

        assert!(!state.take_sync_dirty("acc1"));
        state.mark_sync_dirty("acc1");
        assert_eq!(
            state.take_sync_dirty_mode("acc1"),
            Some(rustyfox_proto::sync::SyncMode::IncrementalInbox)
        );
        assert!(!state.take_sync_dirty("acc1"));
        // Upgrading a pending incremental dirty flag to Full preserves Full.
        state.mark_sync_dirty_mode("acc1", rustyfox_proto::sync::SyncMode::IncrementalInbox);
        state.mark_sync_dirty_mode("acc1", rustyfox_proto::sync::SyncMode::Full);
        state.mark_sync_dirty_mode("acc1", rustyfox_proto::sync::SyncMode::IncrementalInbox);
        assert_eq!(
            state.take_sync_dirty_mode("acc1"),
            Some(rustyfox_proto::sync::SyncMode::Full)
        );

        assert!(state.should_run_full_reconcile("acc1", Duration::from_secs(1800)));
        state.record_full_reconcile("acc1");
        assert!(!state.should_run_full_reconcile("acc1", Duration::from_secs(1800)));

        // Simulate expired full reconcile timestamp.
        state
            .last_full_reconcile
            .lock()
            .unwrap()
            .insert("acc1".into(), Instant::now() - Duration::from_secs(1900));
        assert!(state.should_run_full_reconcile("acc1", Duration::from_secs(1800)));

        // Verify IDLE and sync state transitions do not clobber each other.
        assert_eq!(state.apply_begin_sync("acc1").state, "syncing");
        // IDLE connects while sync is in flight -> emitted snapshot stays "syncing"
        assert_eq!(state.apply_idle_state("acc1", "connected", None).state, "syncing");
        // When sync finishes, state transitions to the live IDLE state ("connected"), not stale "idle".
        let after_ok = state.apply_finish_sync("acc1", Some(1234), None);
        assert_eq!(after_ok.state, "connected");
        assert_eq!(after_ok.last_sync_ts, Some(1234));
        // Overlapping syncs keep "syncing" until both complete, and IDLE errors win after completion.
        state.apply_begin_sync("acc1");
        state.apply_begin_sync("acc1");
        assert_eq!(state.apply_idle_state("acc1", "error", Some("net drop".into())).state, "syncing");
        assert_eq!(state.apply_finish_sync("acc1", Some(1235), None).state, "syncing");
        let after_both = state.apply_finish_sync("acc1", Some(1236), None);
        assert_eq!(after_both.state, "error");
        assert_eq!(after_both.last_error.as_deref(), Some("net drop"));
        // Failed sync overrides connected base_state until a sync succeeds; remove clears entry.
        assert_eq!(state.apply_idle_state("acc1", "connected", None).state, "connected");
        state.apply_begin_sync("acc1");
        let after_fail = state.apply_finish_sync("acc1", None, Some(("auth_error", "535".into())));
        assert_eq!(after_fail.state, "auth_error");
        assert_eq!(after_fail.last_sync_ts, Some(1236));
        state.apply_begin_sync("acc1");
        assert_eq!(state.apply_finish_sync("acc1", Some(1237), None).state, "connected");
        state.remove_account_status("acc1");
        assert!(state.list_account_status_snapshots().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn open_attachment_blocks_executables_and_caches_with_motw() {
        for dangerous in [
            "setup.exe",
            "SCRIPT.PS1",
            "run.bat",
            "invoice.pdf.lnk",
            "payload.vbs",
            "macro.js",
            "installer.msi",
            "phish.html",
            "login.HTM",
            "vector.svg",
            "disk.iso",
            "help.chm",
            "report.docm",
            "sheet.xlsm",
            "deck.pptm",
            "archive.mhtml",
        ] {
            assert!(
                is_blocked_executable_attachment(dangerous),
                "{dangerous} must be blocked from direct system launch"
            );
        }
        for safe in ["report.pdf", "budget.xlsx", "diagram.png", "notes.txt", "archive.zip"] {
            assert!(
                !is_blocked_executable_attachment(safe),
                "{safe} should be allowed for system launch"
            );
        }

        let cache_dir = std::env::temp_dir().join(format!("rustyfox_att_cache_{}", Uuid::new_v4().simple()));
        let cached = write_bytes_with_motw(&cache_dir.join("AttachmentCache").join("msg_1").join("p0").join("Q3报表.xlsx"), b"PK\x03\x04demo").unwrap();
        let cached2 = write_bytes_with_motw(&cache_dir.join("AttachmentCache").join("msg_1").join("p1").join("Q3报表.xlsx"), b"PK\x03\x04second").unwrap();
        assert!(cached.is_file());
        assert!(cached2.is_file());
        assert_ne!(cached, cached2);
        #[cfg(target_os = "windows")]
        {
            let mut ads = cached.as_os_str().to_os_string();
            ads.push(":Zone.Identifier");
            let motw = std::fs::read_to_string(PathBuf::from(ads)).unwrap();
            assert!(motw.contains("ZoneId=3"));
        }
        assert_eq!(crate::commands::attachments::cleanup_attachment_cache(&cache_dir, 0), 1);
        let _ = std::fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn hides_resolved_inline_cid_images_from_visible_attachments() {
        use rustyfox_core::model::{AttachmentMeta, MessageDetail, MessageSyncState};

        let raw_eml = concat!(
            "From: a@corp.cn\r\n",
            "To: b@corp.cn\r\n",
            "Subject: Inline Image Test\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/related; boundary=\"B1\"\r\n\r\n",
            "--B1\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>Body <img src=\"cid:img1@corp.cn\" /></p>\r\n",
            "--B1\r\n",
            "Content-Type: image/png; name=\"image.png\"\r\n",
            "Content-ID: <img1@corp.cn>\r\n",
            "Content-Disposition: inline; filename=\"image.png\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--B1\r\n",
            "Content-Type: image/png; name=\"unused.png\"\r\n",
            "Content-ID: <unused@corp.cn>\r\n",
            "Content-Disposition: attachment; filename=\"unused.png\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--B1\r\n",
            "Content-Type: application/pdf; name=\"contract.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"contract.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "JVBERi0xLjQK\r\n",
            "--B1--\r\n"
        )
        .as_bytes();

        let make_header = |sync_state: MessageSyncState| MessageHeader {
            id: "m_cid".into(),
            account_id: "acc1".into(),
            folder_id: "inbox".into(),
            imap_uid: Some(1),
            rfc_message_id: None,
            in_reply_to: None,
            references: vec![],
            thread_id: "t_cid".into(),
            subject: "Inline Image Test".into(),
            from_name: None,
            from_addr: "a@corp.cn".into(),
            to_addrs: "b@corp.cn".into(),
            cc_addrs: String::new(),
            date_ts: 0,
            snippet: String::new(),
            is_read: true,
            is_starred: false,
            has_attachment: true,
            size_bytes: raw_eml.len() as u64,
            eml_rel_path: String::new(),
            content_sha256: String::new(),
            sync_state,
            sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
        };

        let atts = vec![
            AttachmentMeta {
                id: "att_0".into(),
                message_id: "m_cid".into(),
                filename: "image.png".into(),
                content_type: "image/png".into(),
                size_bytes: 8,
                content_id: Some("img1@corp.cn".into()),
                part_index: 0,
                imap_section: None,
                is_cached: true,
                is_inline: false,
            },
            AttachmentMeta {
                id: "att_1".into(),
                message_id: "m_cid".into(),
                filename: "unused.png".into(),
                content_type: "image/png".into(),
                size_bytes: 8,
                content_id: Some("unused@corp.cn".into()),
                part_index: 1,
                imap_section: None,
                is_cached: true,
                is_inline: false,
            },
            AttachmentMeta {
                id: "att_2".into(),
                message_id: "m_cid".into(),
                filename: "contract.pdf".into(),
                content_type: "application/pdf".into(),
                size_bytes: 9,
                content_id: None,
                part_index: 2,
                imap_section: None,
                is_cached: true,
                is_inline: false,
            },
        ];

        // Full message: inline cid image is replaced with data URI and stripped; unreferenced explicit-attachment cid & PDF stay.
        let full_detail = MessageDetail {
            header: make_header(MessageSyncState::Full),
            text_body: String::new(),
            html_body: Some("<p>Body <img src=\"cid:img1@corp.cn\" /></p>".into()),
            attachments: atts.clone(),
        };
        let (rendered_html, visible) =
            render_html_and_visible_attachments(None, &full_detail, Some(raw_eml));
        let html = rendered_html.unwrap();
        assert!(html.contains("data:image/png;base64,"));
        assert!(!html.contains("cid:img1@corp.cn"));
        let names: Vec<&str> = visible.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(names, vec!["unused.png", "contract.pdf"]);

        // Full message with Outlook VML-only cid reference (stripped by sanitizer): still hidden from attachments.
        let vml_detail = MessageDetail {
            header: make_header(MessageSyncState::Full),
            text_body: String::new(),
            html_body: Some(
                "<p>Sig</p><!--[if gte vml 1]><v:imagedata src=\"cid:img1@corp.cn\"/></v:shape><![endif]-->"
                    .into(),
            ),
            attachments: vec![atts[0].clone(), atts[2].clone()],
        };
        let (_vml_html, vml_visible) =
            render_html_and_visible_attachments(None, &vml_detail, Some(raw_eml));
        let vml_names: Vec<&str> = vml_visible.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(vml_names, vec!["contract.pdf"]);

        // BodyOnly message: hidden even when html_body has no data:image/ (e.g. inline_kb=0 or >5 inline images).
        let body_only_detail = MessageDetail {
            header: make_header(MessageSyncState::BodyOnly),
            text_body: String::new(),
            html_body: Some("<p>Plain HTML without resolved data URI</p>".into()),
            attachments: vec![atts[0].clone(), atts[2].clone()],
        };
        let (_bo_html, bo_visible) =
            render_html_and_visible_attachments(None, &body_only_detail, None);
        let bo_names: Vec<&str> = bo_visible.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(bo_names, vec!["contract.pdf"]);

        // HeadersOnly message (html_body == None): inline CID & is_inline signature images must stay hidden.
        let mut related_no_cid = atts[0].clone();
        related_no_cid.id = "att_related_sig".into();
        related_no_cid.filename = "image001.png".into();
        related_no_cid.content_id = None;
        related_no_cid.is_inline = true;
        related_no_cid.is_cached = false;
        let headers_only_detail = MessageDetail {
            header: make_header(MessageSyncState::HeadersOnly),
            text_body: String::new(),
            html_body: None,
            attachments: vec![atts[0].clone(), related_no_cid, atts[2].clone()],
        };
        let (ho_html, ho_visible) =
            render_html_and_visible_attachments(None, &headers_only_detail, None);
        assert!(ho_html.is_none());
        let ho_names: Vec<&str> = ho_visible.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(ho_names, vec!["contract.pdf"]);
    }

    #[tokio::test]
    async fn periodic_reconcile_timer_fires_without_idle_and_respects_jitter_and_shutdown() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use std::time::Duration;

        let interval = Duration::from_secs(30 * 60);
        let j1 = crate::tray_idle::compute_reconcile_jitter("acc_a", interval, 42);
        let j2 = crate::tray_idle::compute_reconcile_jitter("acc_b", interval, 42);
        assert!(j1 <= Duration::from_secs(180));
        assert!(j2 <= Duration::from_secs(180));
        assert_ne!(j1, j2, "distinct accounts should receive staggered jitter offsets");

        let init1 = crate::tray_idle::compute_initial_reconcile_delay("acc_a", interval, 42);
        let init2 = crate::tray_idle::compute_initial_reconcile_delay("acc_b", interval, 42);
        assert!(init1 >= Duration::from_secs(15) && init1 <= Duration::from_secs(60));
        assert!(init2 >= Duration::from_secs(15) && init2 <= Duration::from_secs(60));
        assert_eq!(
            crate::tray_idle::compute_initial_reconcile_delay("acc_a", Duration::from_secs(5), 42),
            Duration::from_secs(5)
        );

        let ticks = Arc::new(AtomicUsize::new(0));
        let ticks_cb = Arc::clone(&ticks);
        let (tx, rx) = tokio::sync::watch::channel(false);
        let handle = tokio::spawn(crate::tray_idle::run_periodic_reconcile_loop(
            Duration::from_millis(10),
            || Some(Duration::from_millis(15)),
            |_| Duration::from_millis(5),
            rx,
            move |_| {
                ticks_cb.fetch_add(1, Ordering::SeqCst);
            },
        ));

        tokio::time::timeout(Duration::from_secs(2), async {
            while ticks.load(Ordering::SeqCst) < 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("periodic reconcile loop fires repeatedly without any IDLE push");

        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_millis(500), handle)
            .await
            .expect("shutdown interrupts reconcile timer promptly")
            .expect("task clean");
    }

    #[test]
    fn p1_resolve_search_scope_preserves_special_views_with_non_empty_query() {
        let s_unread = crate::commands::messages::resolve_search_scope(
            "invoice",
            Some("acc1"),
            Some("fld1"),
            Some("unread"),
        );
        assert_eq!(s_unread.effective_query, "is:unread invoice");
        assert!(s_unread.effective_account.is_none());

        let s_label = crate::commands::messages::resolve_search_scope(
            "contract",
            Some("acc1"),
            None,
            Some("label:VIP Client"),
        );
        assert_eq!(s_label.effective_query, "label:\"VIP Client\" contract");

        let s_today = crate::commands::messages::resolve_search_scope(
            "report",
            None,
            None,
            Some("today"),
        );
        assert_eq!(s_today.effective_query, "report");
        assert!(s_today.min_date_ts.is_some());
        assert!(s_today.max_date_ts.is_some());

        let s_unified = crate::commands::messages::resolve_search_scope(
            "alert",
            Some("acc1"),
            Some("fld1"),
            Some("unified_inbox"),
        );
        assert_eq!(s_unified.effective_query, "alert");
        assert_eq!(s_unified.effective_folder_role.as_deref(), Some("inbox"));
    }

    #[test]
    fn p1_save_draft_updates_account_id_and_discard_refuses_sending_or_sent() {
        let dir = std::env::temp_dir().join(format!("rf_p1_db_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = rustyfox_storage::StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let a1 = rustyfox_core::model::Account::new_local_archive("a1", "A1");
        let a2 = rustyfox_core::model::Account::new_local_archive("a2", "A2");
        store.upsert_account(&a1).unwrap();
        store.upsert_account(&a2).unwrap();

        let mut d = rustyfox_core::model::Draft {
            id: "d1".into(),
            account_id: "a1".into(),
            to_addrs: "bob@example.com".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "Subj".into(),
            html_body: "<p>hi</p>".into(),
            text_body: "hi".into(),
            in_reply_to: None,
            updated_at: 100,
            followup_delay_secs: None,
            followup_remind_at: None,
        };
        store.save_draft(&d).unwrap();
        d.account_id = "a2".into();
        d.updated_at = 200;
        store.save_draft(&d).unwrap();
        assert_eq!(store.get_draft("d1").unwrap().unwrap().account_id, "a2");

        // Discardable guard: `sending` and `sent` rows must NOT be deleted
        let row_sending = rustyfox_storage::NewOutboxMessage {
            id: "ob_sending".into(),
            account_id: "a1".into(),
            draft_id: None,
            rfc_message_id: "<ob1@ex>".into(),
            to_addrs: "[\"b@ex.com\"]".into(),
            cc_addrs: "[]".into(),
            bcc_addrs: "[]".into(),
            subject: "S".into(),
            eml_rel_path: "Outbox/ob1.eml".into(),
            content_sha256: "sha".into(),
            not_before: 0,
            sent_folder_imap: None,
            schedule_kind: rustyfox_storage::OutboxScheduleKind::Undo,
            followup_delay_secs: None,
            followup_remind_at: None,
        };
        store.enqueue_outbox_message(&row_sending).unwrap();
        assert!(store.claim_outbox_for_sending("ob_sending").unwrap());
        assert!(!store.delete_discardable_outbox_message("ob_sending").unwrap());
        assert!(store.mark_outbox_sent("ob_sending", Some("Sent")).unwrap());
        assert!(!store.delete_discardable_outbox_message("ob_sending").unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p2_data_dir_compat_attachment_blocklist_and_unicode_lower() {
        // 1. Fresh install uses `%LOCALAPPDATA%\dev.rustyfox.mail`; existing legacy DB stays in `RustyFox`
        let tmp = std::env::temp_dir().join(format!("rf_p2_dir_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&tmp).unwrap();
        let fresh = crate::state::resolve_data_dir(false, None, tmp.to_str());
        assert_eq!(fresh, tmp.join("dev.rustyfox.mail"));

        let legacy_dir = tmp.join("RustyFox");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        // Empty 0-byte shell must NOT hijack fresh/new data dir; only real legacy data keeps legacy dir.
        std::fs::write(legacy_dir.join("rustyfox.db"), b"").unwrap();
        let recovered = crate::state::resolve_data_dir(false, None, tmp.to_str());
        assert_eq!(recovered, tmp.join("dev.rustyfox.mail"));

        std::fs::remove_file(legacy_dir.join("rustyfox.db")).unwrap();
        let legacy_store = rustyfox_storage::StorageStore::open_file(&legacy_dir.join("rustyfox.db")).unwrap();
        legacy_store
            .upsert_account(&rustyfox_core::model::Account::new_local_archive("a_legacy", "Legacy"))
            .unwrap();
        drop(legacy_store);
        let legacy = crate::state::resolve_data_dir(false, None, tmp.to_str());
        assert_eq!(legacy, legacy_dir);

        // 2. Attachment blocklist: extensionless "img/one" must NOT be blocked; risky extensions MUST be blocked
        assert!(!crate::commands::attachments::is_blocked_executable_attachment("img/one"));
        assert!(!crate::commands::attachments::is_blocked_executable_attachment("README"));
        for risky in ["evil.rtf", "addon.xll", "script.sct", "run.ws", "find.search-ms", "app.appinstaller", "conn.rdp"] {
            assert!(
                crate::commands::attachments::is_blocked_executable_attachment(risky),
                "{risky} must be blocked"
            );
        }

        // 3. Unicode case-insensitive LOWER() in SQLite matches Über / Müller
        let store = rustyfox_storage::StorageStore::open_in_memory().unwrap();
        let acct = rustyfox_core::model::Account::new_local_archive("a_uni", "Uni");
        store.upsert_account(&acct).unwrap();
        let inbox = store.get_or_create_folder("a_uni", "INBOX", rustyfox_core::model::FolderRole::Inbox).unwrap();
        let raw = b"From: Mueller <mueller@example.com>\r\nSubject: =?UTF-8?B?w5xiZXIgTcO8bGxlciBSZXBvcnQ=?=\r\n\r\nBody\r\n";
        let detail = rustyfox_core::eml::parse_eml_bytes(
            raw,
            rustyfox_core::eml::ParseEmlParams {
                id: "m_uni".into(),
                account_id: "a_uni",
                folder_id: &inbox.id,
                imap_uid: None,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: false,
                is_starred: false,
            },
        );
        store.insert_message(&detail).unwrap();
        let found = store.search_messages("subject:über", 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "m_uni");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn thread_open_skips_old_eml_reads_and_expand_loads_reply_to_and_warnings() {
        let dir = std::env::temp_dir().join(format!("rf_thr_lazy_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = rustyfox_storage::StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = rustyfox_storage::EmlStore::new(&dir).unwrap();

        let acct = rustyfox_core::model::Account::new_local_archive("a_thr", "Thread");
        store.upsert_account(&acct).unwrap();
        let inbox = store
            .get_or_create_folder("a_thr", "INBOX", rustyfox_core::model::FolderRole::Inbox)
            .unwrap();

        let insert_msg = |id: &str, raw: &[u8], auth: rustyfox_core::model::SenderAuthStatus| {
            let (rel, sha) = eml_store.write_eml("a_thr", "INBOX", 1_790_000_000, id, raw).unwrap();
            let mut detail = rustyfox_core::eml::parse_eml_bytes(
                raw,
                rustyfox_core::eml::ParseEmlParams {
                    id: id.into(),
                    account_id: "a_thr",
                    folder_id: &inbox.id,
                    imap_uid: None,
                    eml_rel_path: rel,
                    content_sha256: sha,
                    is_read: true,
                    is_starred: false,
                },
            );
            detail.header.thread_id = "thr_shared_1".into();
            detail.header.sender_auth = auth;
            store.insert_message(&detail).unwrap();
        };

        insert_msg(
            "m_old_1",
            b"From: Alice <alice@example.com>\r\nReply-To: attacker@evil.com\r\nSubject: Q4 Plan\r\nMessage-ID: <m1@ex>\r\nDate: Mon, 01 Dec 2026 10:00:00 +0000\r\n\r\nFirst\r\n",
            rustyfox_core::model::SenderAuthStatus::Fail,
        );
        insert_msg(
            "m_old_2",
            b"From: Bob <bob@example.com>\r\nSubject: Re: Q4 Plan\r\nMessage-ID: <m2@ex>\r\nIn-Reply-To: <m1@ex>\r\nDate: Mon, 01 Dec 2026 11:00:00 +0000\r\n\r\nSecond\r\n",
            rustyfox_core::model::SenderAuthStatus::Pass,
        );
        insert_msg(
            "m_cur_3",
            b"From: Carol <carol@example.com>\r\nSubject: Re: Q4 Plan\r\nMessage-ID: <m3@ex>\r\nIn-Reply-To: <m2@ex>\r\nDate: Mon, 01 Dec 2026 12:00:00 +0000\r\n\r\nLatest\r\n",
            rustyfox_core::model::SenderAuthStatus::Pass,
        );

        let rendered = crate::commands::messages::build_rendered_message_sync(
            &store,
            Some(&eml_store),
            "m_cur_3",
        )
        .unwrap()
        .unwrap();
        assert_eq!(rendered.thread.len(), 3);
        let old1 = rendered.thread.iter().find(|it| it.header.id == "m_old_1").unwrap();
        assert!(!old1.body_loaded);
        assert!(old1.reply_to.is_none());
        assert!(old1.warnings.iter().any(|w| w.kind == rustyfox_core::sender_warnings::MessageWarningKind::AuthFailed));
        assert!(!old1.warnings.iter().any(|w| w.kind == rustyfox_core::sender_warnings::MessageWarningKind::ReplyToMismatch));

        let expanded = crate::commands::messages::build_thread_item_sync(
            &store,
            Some(&eml_store),
            "m_old_1",
        )
        .unwrap()
        .unwrap();
        assert!(expanded.body_loaded);
        assert_eq!(expanded.reply_to.as_deref(), Some("attacker@evil.com"));
        assert!(expanded.warnings.iter().any(|w| w.kind == rustyfox_core::sender_warnings::MessageWarningKind::ReplyToMismatch));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_maintenance_skips_deleted_account_without_writing_rows() {
        let dir = std::env::temp_dir().join(format!("rf_maint_skip_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = rustyfox_storage::StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();

        let acct = rustyfox_core::model::Account::new_local_archive("acc_gone", "Gone");
        store.upsert_account(&acct).unwrap();
        assert!(store.delete_account("acc_gone", true).unwrap());

        let changed = crate::run_startup_maintenance_for_account(
            &store,
            "acc_gone",
            None,
            true,
            true,
        );
        assert_eq!(changed, 0);
        assert!(store.get_maintenance_task_status("rethread_v022", "acc_gone").unwrap().is_none());
        assert!(store.get_maintenance_task_status("sender_auth_v022", "acc_gone").unwrap().is_none());

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn make_test_app_state(root: &Path) -> crate::state::AppState {
        use std::collections::{HashMap, HashSet};
        use std::sync::{Mutex, atomic::AtomicBool};
        crate::state::AppState {
            data_dir: root.to_path_buf(),
            data_dir_conflict: None,
            policy_path: root.join("mcp_policy.toml"),
            db_pool: rustyfox_storage::StoragePool::for_data_dir(root),
            demo_mode: false,
            mica_applied: false,
            mica_status: String::new(),
            decorum_status: String::new(),
            mcp_bearer_token: "t".repeat(32),
            mcp_token_warning: None,
            mcp_endpoint: Mutex::new(String::new()),
            mcp_running: Mutex::new(false),
            mcp_event_bus: rustyfox_mcp_core::McpEventBus::default(),
            mcp_approval_broker: rustyfox_mcp_core::McpApprovalBroker::new(),
            idle_handles: Mutex::new(HashMap::new()),
            desktop_notifications: AtomicBool::new(false),
            locale_is_zh: AtomicBool::new(true),
            taskbar_badge_mode: Mutex::new(crate::taskbar_badge::TaskbarBadgeMode::Count),
            last_unread_total: std::sync::atomic::AtomicU32::new(0),
            badge_cache: Mutex::new(crate::taskbar_badge::TaskbarBadgeCache::default()),
            badge_frontend_synced: AtomicBool::new(false),
            last_notified_message: Mutex::new(None),
            pending_mailto: Mutex::new(None),
            pending_update: Mutex::new(None),
            update_in_flight: AtomicBool::new(false),
            approved_read_paths: Mutex::new(HashSet::new()),
            approved_write_paths: Mutex::new(HashSet::new()),
            sync_locks: std::sync::Arc::new(Mutex::new(HashMap::new())),
            sync_cancels: rustyfox_proto::sync::SyncCancelRegistry::new(),
            global_storage_lock: std::sync::Arc::new(tokio::sync::RwLock::new(())),
            last_full_reconcile: Mutex::new(HashMap::new()),
            sync_dirty: Mutex::new(HashMap::new()),
            bg_sync_active: Mutex::new(HashSet::new()),
            account_statuses: Mutex::new(HashMap::new()),
            recent_otps: Mutex::new(std::collections::VecDeque::new()),
            probe_cache: Mutex::new(HashMap::new()),
            client_import_profiles: Mutex::new(HashMap::new()),
            client_import_cancel: Mutex::new(None),
            client_import_runtime: std::sync::Arc::new(Mutex::new(
                crate::state::ClientImportStateSnapshot::idle(),
            )),
            scheduler_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
            startup_recovery_tx: std::sync::Arc::new(tokio::sync::watch::channel(true).0),
        }
    }

    #[tokio::test]
    async fn delete_account_flow_cancels_active_sync_emits_stages_and_prevents_resurrection() {
        use rustyfox_core::model::{Account, AccountKind, TlsMode};
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("rf_del_flow_ok_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(make_test_app_state(&dir));

        let mk_imap = |id: &str, email: &str| Account {
            id: id.into(),
            kind: AccountKind::Imap,
            email: email.into(),
            display_name: id.into(),
            imap_host: "127.0.0.1".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: email.into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        let acct_a = mk_imap("acc_a", "a@example.com");
        let acct_b = mk_imap("acc_b", "b@example.com");
        {
            let store = state.db_pool.get().unwrap();
            store.upsert_account(&acct_a).unwrap();
            store.upsert_account(&acct_b).unwrap();
            store.upsert_maintenance_task("rethread_v022", "acc_a", "done", 10, 10).unwrap();
            store.upsert_maintenance_task("sender_auth_v022", "acc_a", "done", 10, 10).unwrap();
        }
        let (idle_tx, idle_rx) = tokio::sync::watch::channel(false);
        state.idle_handles.lock().unwrap().insert("acc_a".into(), idle_tx);
        state.apply_idle_state("acc_a", "connected", None);
        state.mark_sync_dirty("acc_a");

        // Subscribe on B to prove deleting A never cancels B
        let cancel_b = state.subscribe_sync_cancel("acc_b");

        // Simulate an active sync holding `account_sync_lock("acc_a")` and waiting on IMAP I/O
        let (locked_tx, locked_rx) = tokio::sync::oneshot::channel::<()>();
        let state_sync = Arc::clone(&state);
        let sync_task = tokio::spawn(async move {
            let mut cancel_rx = state_sync.subscribe_sync_cancel("acc_a");
            let _global = state_sync.global_storage_lock.read().await;
            let _guard = state_sync.account_sync_lock("acc_a").lock_owned().await;
            let _ = locked_tx.send(());
            let _ = cancel_rx
                .run(async {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    Ok::<(), rustyfox_proto::imap::ImapError>(())
                })
                .await;
        });

        locked_rx.await.unwrap();

        // Also queue a second task behind `account_sync_lock("acc_a")` to verify it sees the
        // account gone and does not resurrect data or directories
        let state_queued = Arc::clone(&state);
        let queued_task = tokio::spawn(async move {
            let cancel_rx = state_queued.subscribe_sync_cancel("acc_a");
            let _guard = state_queued.account_sync_lock("acc_a").lock_owned().await;
            assert!(cancel_rx.is_cancelled());
            let store = state_queued.db_pool.get().unwrap();
            assert!(store.get_account("acc_a").unwrap().is_none());
            crate::run_startup_maintenance_for_account(&store, "acc_a", Some("127.0.0.1"), true, true)
        });

        let stages: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let stages_cb = Arc::clone(&stages);
        let pool_del = state.db_pool.clone();
        let started = Instant::now();
        let deleted = crate::commands::accounts_folders::execute_delete_account_flow(
            &state,
            "acc_a".into(),
            move |stage, _| stages_cb.lock().unwrap().push(stage.to_string()),
            move |aid| {
                let store = pool_del.get().map_err(|e| e.to_string())?;
                store.delete_account(&aid, true).map_err(|e| e.to_string())
            },
            |_| panic!("IDLE recovery must not run on successful delete"),
        )
        .await
        .expect("delete should succeed promptly");

        assert!(deleted);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(
            stages.lock().unwrap().as_slice(),
            &["stopping_sync", "deleting_data", "done"]
        );
        assert!(*idle_rx.borrow(), "IDLE shutdown watch must be signaled");
        assert!(!cancel_b.is_cancelled(), "other account B must stay unaffected");

        sync_task.await.unwrap();
        assert_eq!(queued_task.await.unwrap(), 0);

        // Verify clean DB and no resurrected directory/status
        let store = state.db_pool.get().unwrap();
        assert!(store.get_account("acc_a").unwrap().is_none());
        assert!(store.get_maintenance_task_status("rethread_v022", "acc_a").unwrap().is_none());
        assert!(store.get_maintenance_task_status("sender_auth_v022", "acc_a").unwrap().is_none());
        assert!(store.get_account("acc_b").unwrap().is_some());
        assert!(!dir.join("Mail").join("acc_a").exists());
        assert!(
            !state
                .list_account_status_snapshots()
                .iter()
                .any(|s| s.account_id == "acc_a")
        );

        drop(store);
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn delete_account_flow_recovers_idle_and_sync_on_failure_and_allows_retry() {
        use rustyfox_core::model::{Account, AccountKind, TlsMode};
        use std::sync::{Arc, Mutex};

        let dir = std::env::temp_dir().join(format!("rf_del_flow_err_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = make_test_app_state(&dir);

        let acct = Account {
            id: "acc_fail".into(),
            kind: AccountKind::Imap,
            email: "fail@example.com".into(),
            display_name: "Fail".into(),
            imap_host: "127.0.0.1".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "fail@example.com".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        {
            let store = state.db_pool.get().unwrap();
            store.upsert_account(&acct).unwrap();
        }
        let (idle_tx, _idle_rx) = tokio::sync::watch::channel(false);
        state.idle_handles.lock().unwrap().insert("acc_fail".into(), idle_tx);

        let stages: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let stages_cb = Arc::clone(&stages);
        let recovered: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recovered_cb = Arc::clone(&recovered);

        let err = crate::commands::accounts_folders::execute_delete_account_flow(
            &state,
            "acc_fail".into(),
            move |stage, _| stages_cb.lock().unwrap().push(stage.to_string()),
            |_aid| Err("simulated storage failure".into()),
            move |a| recovered_cb.lock().unwrap().push(a.id),
        )
        .await
        .expect_err("simulated delete failure must return Err");

        assert!(err.contains("simulated storage failure"));
        assert_eq!(
            stages.lock().unwrap().as_slice(),
            &["stopping_sync", "deleting_data", "error"]
        );
        assert_eq!(recovered.lock().unwrap().as_slice(), &["acc_fail"]);
        assert!(!state.is_account_deleting("acc_fail"));

        // Account must remain usable: fresh sync subscription is NOT cancelled
        let fresh_cancel = state.subscribe_sync_cancel("acc_fail");
        assert!(!fresh_cancel.is_cancelled());

        // Retrying deletion now succeeds cleanly
        let pool_retry = state.db_pool.clone();
        let retried = crate::commands::accounts_folders::execute_delete_account_flow(
            &state,
            "acc_fail".into(),
            |_, _| {},
            move |aid| {
                let store = pool_retry.get().map_err(|e| e.to_string())?;
                store.delete_account(&aid, true).map_err(|e| e.to_string())
            },
            |_| panic!("IDLE recovery must not run on successful retry"),
        )
        .await
        .expect("retry delete must succeed");
        assert!(retried);

        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ipc_command_future_sizes_stay_bounded() {
        use std::future::Future;

        fn val<T>() -> T {
            unreachable!()
        }

        fn fut_size<F: Future>(_: impl FnOnce() -> F) -> usize {
            std::mem::size_of::<F>()
        }

        let mut rows: Vec<(&str, usize)> = vec![
            ("accounts_folders::discover_mail_config", fut_size(|| crate::commands::accounts_folders::discover_mail_config(val(), val()))),
            ("accounts_folders::list_accounts", fut_size(|| crate::commands::accounts_folders::list_accounts(val()))),
            ("accounts_folders::test_imap_connection", fut_size(|| crate::commands::accounts_folders::test_imap_connection(val(), val()))),
            ("accounts_folders::add_imap_account", fut_size(|| crate::commands::accounts_folders::add_imap_account(val(), val(), val()))),
            ("accounts_folders::update_imap_account", fut_size(|| crate::commands::accounts_folders::update_imap_account(val(), val(), val()))),
            ("accounts_folders::get_account_sync_policy", fut_size(|| crate::commands::accounts_folders::get_account_sync_policy(val(), val()))),
            ("accounts_folders::save_account_sync_policy", fut_size(|| crate::commands::accounts_folders::save_account_sync_policy(val(), val(), val()))),
            ("accounts_folders::delete_account", fut_size(|| crate::commands::accounts_folders::delete_account(val(), val(), val(), val()))),
            ("accounts_folders::list_folders", fut_size(|| crate::commands::accounts_folders::list_folders(val(), val()))),
            ("accounts_folders::list_folder_id_redirects", fut_size(|| crate::commands::accounts_folders::list_folder_id_redirects(val()))),
            ("accounts_folders::get_folder_role_overrides", fut_size(|| crate::commands::accounts_folders::get_folder_role_overrides(val(), val()))),
            ("accounts_folders::set_folder_role_overrides", fut_size(|| crate::commands::accounts_folders::set_folder_role_overrides(val(), val(), val()))),
            ("accounts_folders::list_folder_sync_divergences", fut_size(|| crate::commands::accounts_folders::list_folder_sync_divergences(val(), val()))),
            ("accounts_folders::preview_divergence_merge", fut_size(|| crate::commands::accounts_folders::preview_divergence_merge(val(), val()))),
            ("accounts_folders::resolve_folder_sync_divergence", fut_size(|| crate::commands::accounts_folders::resolve_folder_sync_divergence(val(), val(), val(), val()))),
            ("accounts_folders::create_folder", fut_size(|| crate::commands::accounts_folders::create_folder(val(), val(), val(), val()))),
            ("accounts_folders::rename_folder", fut_size(|| crate::commands::accounts_folders::rename_folder(val(), val(), val()))),
            ("accounts_folders::delete_folder", fut_size(|| crate::commands::accounts_folders::delete_folder(val(), val()))),
            ("accounts_folders::mark_folder_all_read", fut_size(|| crate::commands::accounts_folders::mark_folder_all_read(val(), val()))),
            ("accounts_folders::empty_trash_folder", fut_size(|| crate::commands::accounts_folders::empty_trash_folder(val(), val()))),
            ("accounts_folders::move_messages_to_folder", fut_size(|| crate::commands::accounts_folders::move_messages_to_folder(val(), val(), val(), val()))),
            ("accounts_folders::get_folder_stats", fut_size(|| crate::commands::accounts_folders::get_folder_stats(val(), val()))),
            ("accounts_folders::open_folder_dir", fut_size(|| crate::commands::accounts_folders::open_folder_dir(val(), val(), val()))),
            ("attachments::pick_dialog_path", fut_size(|| crate::commands::attachments::pick_dialog_path(val(), val(), val(), val(), val()))),
            ("attachments::extract_attachment_to_downloads", fut_size(|| crate::commands::attachments::extract_attachment_to_downloads(val(), val(), val(), val()))),
            ("attachments::extract_attachment_to_path", fut_size(|| crate::commands::attachments::extract_attachment_to_path(val(), val(), val(), val()))),
            ("attachments::extract_all_attachments_to_dir", fut_size(|| crate::commands::attachments::extract_all_attachments_to_dir(val(), val(), val()))),
            ("attachments::open_attachment_with_system_app", fut_size(|| crate::commands::attachments::open_attachment_with_system_app(val(), val(), val(), val(), val()))),
            ("attachments::read_attachment_preview", fut_size(|| crate::commands::attachments::read_attachment_preview(val(), val(), val(), val()))),
            ("attachments::read_attachment_binary", fut_size(|| crate::commands::attachments::read_attachment_binary(val(), val(), val()))),
            ("attachments::list_tnef_attachments", fut_size(|| crate::commands::attachments::list_tnef_attachments(val(), val(), val()))),
            ("attachments::extract_tnef_attachment_to_downloads", fut_size(|| crate::commands::attachments::extract_tnef_attachment_to_downloads(val(), val(), val(), val()))),
            ("attachments::extract_tnef_attachment_to_path", fut_size(|| crate::commands::attachments::extract_tnef_attachment_to_path(val(), val(), val(), val(), val()))),
            ("attachments::open_tnef_attachment_with_system_app", fut_size(|| crate::commands::attachments::open_tnef_attachment_with_system_app(val(), val(), val(), val(), val()))),
            ("attachments::read_tnef_attachment_preview", fut_size(|| crate::commands::attachments::read_tnef_attachment_preview(val(), val(), val(), val(), val()))),
            ("attachments::read_tnef_attachment_binary", fut_size(|| crate::commands::attachments::read_tnef_attachment_binary(val(), val(), val(), val()))),
            ("compose_sync::save_draft", fut_size(|| crate::commands::compose_sync::save_draft(val(), val()))),
            ("compose_sync::list_draft_attachments", fut_size(|| crate::commands::compose_sync::list_draft_attachments(val(), val()))),
            ("compose_sync::list_drafts", fut_size(|| crate::commands::compose_sync::list_drafts(val(), val()))),
            ("compose_sync::get_draft", fut_size(|| crate::commands::compose_sync::get_draft(val(), val()))),
            ("compose_sync::delete_draft", fut_size(|| crate::commands::compose_sync::delete_draft(val(), val()))),
            ("compose_sync::send_email_ui", fut_size(|| crate::commands::compose_sync::send_email_ui(val(), val(), val()))),
            ("compose_sync::schedule_send_email_ui", fut_size(|| crate::commands::compose_sync::schedule_send_email_ui(val(), val(), val(), val()))),
            ("compose_sync::cancel_scheduled_send_ui", fut_size(|| crate::commands::compose_sync::cancel_scheduled_send_ui(val(), val()))),
            ("compose_sync::cancel_all_scheduled_outbox_ui", fut_size(|| crate::commands::compose_sync::cancel_all_scheduled_outbox_ui(val()))),
            ("compose_sync::flush_scheduled_outbox_ui", fut_size(|| crate::commands::compose_sync::flush_scheduled_outbox_ui(val(), val(), val()))),
            ("compose_sync::check_outgoing_recipients", fut_size(|| crate::commands::compose_sync::check_outgoing_recipients(val(), val(), val(), val(), val(), val()))),
            ("compose_sync::list_outbox_messages", fut_size(|| crate::commands::compose_sync::list_outbox_messages(val(), val()))),
            ("compose_sync::retry_outbox_message", fut_size(|| crate::commands::compose_sync::retry_outbox_message(val(), val(), val()))),
            ("compose_sync::move_outbox_to_draft", fut_size(|| crate::commands::compose_sync::move_outbox_to_draft(val(), val(), val()))),
            ("compose_sync::discard_outbox_message", fut_size(|| crate::commands::compose_sync::discard_outbox_message(val(), val()))),
            ("compose_sync::sync_account_ui", fut_size(|| crate::commands::compose_sync::sync_account_ui(val(), val(), val()))),
            ("compose_sync::sync_folder_ui", fut_size(|| crate::commands::compose_sync::sync_folder_ui(val(), val(), val(), val(), val()))),
            ("compose_sync::sync_folder_older_ui", fut_size(|| crate::commands::compose_sync::sync_folder_older_ui(val(), val(), val(), val(), val()))),
            ("compose_sync::import_mbox_ui", fut_size(|| crate::commands::compose_sync::import_mbox_ui(val(), val(), val(), val(), val()))),
            ("compose_sync::import_eml_ui", fut_size(|| crate::commands::compose_sync::import_eml_ui(val(), val(), val(), val(), val()))),
            ("compose_sync::export_mbox_ui", fut_size(|| crate::commands::compose_sync::export_mbox_ui(val(), val(), val()))),
            ("compose_sync::rebuild_index_ui", fut_size(|| crate::commands::compose_sync::rebuild_index_ui(val()))),
            ("compose_sync::list_pending_imap_ops", fut_size(|| crate::commands::compose_sync::list_pending_imap_ops(val(), val()))),
            ("compose_sync::retry_pending_imap_ops", fut_size(|| crate::commands::compose_sync::retry_pending_imap_ops(val(), val(), val(), val()))),
            ("compose_sync::discard_pending_imap_ops", fut_size(|| crate::commands::compose_sync::discard_pending_imap_ops(val(), val(), val()))),
            ("messages::get_search_local_coverage", fut_size(|| crate::commands::messages::get_search_local_coverage(val(), val(), val(), val()))),
            ("messages::list_saved_searches", fut_size(|| crate::commands::messages::list_saved_searches(val()))),
            ("messages::save_search_preset", fut_size(|| crate::commands::messages::save_search_preset(val(), val(), val(), val(), val(), val()))),
            ("messages::rename_saved_search", fut_size(|| crate::commands::messages::rename_saved_search(val(), val(), val()))),
            ("messages::delete_saved_search", fut_size(|| crate::commands::messages::delete_saved_search(val(), val()))),
            ("messages::search_messages", fut_size(|| crate::commands::messages::search_messages(val(), val(), val(), val(), val(), val(), val(), val(), val()))),
            ("messages::list_thread_headers", fut_size(|| crate::commands::messages::list_thread_headers(val(), val(), val()))),
            ("messages::list_attachments_center", fut_size(|| crate::commands::messages::list_attachments_center(val(), val(), val(), val(), val(), val(), val()))),
            ("messages::get_message_unsubscribe_info", fut_size(|| crate::commands::messages::get_message_unsubscribe_info(val(), val()))),
            ("messages::unsubscribe_one_click", fut_size(|| crate::commands::messages::unsubscribe_one_click(val(), val()))),
            ("messages::get_message_detail", fut_size(|| crate::commands::messages::get_message_detail(val(), val()))),
            ("messages::hydrate_message_content", fut_size(|| crate::commands::messages::hydrate_message_content(val(), val(), val()))),
            ("messages::get_thread_item_body", fut_size(|| crate::commands::messages::get_thread_item_body(val(), val()))),
            ("messages::get_message_raw_source", fut_size(|| crate::commands::messages::get_message_raw_source(val(), val()))),
            ("messages::set_message_flags", fut_size(|| crate::commands::messages::set_message_flags(val(), val(), val(), val()))),
            ("messages::move_messages_to_role", fut_size(|| crate::commands::messages::move_messages_to_role(val(), val(), val(), val()))),
            ("messages::restore_messages_to_folders", fut_size(|| crate::commands::messages::restore_messages_to_folders(val(), val(), val()))),
            ("messages::delete_messages_permanently", fut_size(|| crate::commands::messages::delete_messages_permanently(val(), val()))),
            ("messages::bulk_action_by_query", fut_size(|| crate::commands::messages::bulk_action_by_query(val(), val(), val(), val(), val(), val(), val(), val(), val()))),
            ("messages::fetch_remote_images", fut_size(|| crate::commands::messages::fetch_remote_images(val()))),
            ("messages::list_trusted_remote_senders", fut_size(|| crate::commands::messages::list_trusted_remote_senders(val()))),
            ("messages::trust_remote_sender", fut_size(|| crate::commands::messages::trust_remote_sender(val(), val()))),
            ("messages::untrust_remote_sender", fut_size(|| crate::commands::messages::untrust_remote_sender(val(), val()))),
            ("messages::export_message_eml", fut_size(|| crate::commands::messages::export_message_eml(val(), val(), val()))),
            ("messages::build_reply_quote_ui", fut_size(|| crate::commands::messages::build_reply_quote_ui(val(), val(), val(), val(), val(), val(), val()))),
            ("org_mcp::list_labels", fut_size(|| crate::commands::org_mcp::list_labels(val()))),
            ("org_mcp::upsert_label", fut_size(|| crate::commands::org_mcp::upsert_label(val(), val(), val(), val()))),
            ("org_mcp::delete_label", fut_size(|| crate::commands::org_mcp::delete_label(val(), val()))),
            ("org_mcp::get_labels_for_messages", fut_size(|| crate::commands::org_mcp::get_labels_for_messages(val(), val()))),
            ("org_mcp::set_messages_label", fut_size(|| crate::commands::org_mcp::set_messages_label(val(), val(), val(), val()))),
            ("org_mcp::list_filters", fut_size(|| crate::commands::org_mcp::list_filters(val()))),
            ("org_mcp::upsert_filter", fut_size(|| crate::commands::org_mcp::upsert_filter(val(), val()))),
            ("org_mcp::delete_filter", fut_size(|| crate::commands::org_mcp::delete_filter(val(), val()))),
            ("org_mcp::reorder_filters", fut_size(|| crate::commands::org_mcp::reorder_filters(val(), val()))),
            ("org_mcp::run_filters_on_folder", fut_size(|| crate::commands::org_mcp::run_filters_on_folder(val(), val(), val(), val()))),
            ("org_mcp::list_account_signatures", fut_size(|| crate::commands::org_mcp::list_account_signatures(val()))),
            ("org_mcp::set_account_signature", fut_size(|| crate::commands::org_mcp::set_account_signature(val(), val(), val()))),
            ("org_mcp::list_signatures", fut_size(|| crate::commands::org_mcp::list_signatures(val()))),
            ("org_mcp::upsert_signature", fut_size(|| crate::commands::org_mcp::upsert_signature(val(), val()))),
            ("org_mcp::delete_signature", fut_size(|| crate::commands::org_mcp::delete_signature(val(), val()))),
            ("org_mcp::set_default_signature", fut_size(|| crate::commands::org_mcp::set_default_signature(val(), val(), val(), val()))),
            ("org_mcp::sanitize_signature_html_ui", fut_size(|| crate::commands::org_mcp::sanitize_signature_html_ui(val()))),
            ("org_mcp::validate_signature_image_ui", fut_size(|| crate::commands::org_mcp::validate_signature_image_ui(val(), val()))),
            ("org_mcp::import_signature_html_file", fut_size(|| crate::commands::org_mcp::import_signature_html_file(val(), val()))),
            ("org_mcp::list_contacts", fut_size(|| crate::commands::org_mcp::list_contacts(val(), val(), val()))),
            ("org_mcp::upsert_contact", fut_size(|| crate::commands::org_mcp::upsert_contact(val(), val()))),
            ("org_mcp::delete_contact", fut_size(|| crate::commands::org_mcp::delete_contact(val(), val()))),
            ("org_mcp::suggest_contacts", fut_size(|| crate::commands::org_mcp::suggest_contacts(val(), val(), val()))),
            ("org_mcp::import_contacts_vcf", fut_size(|| crate::commands::org_mcp::import_contacts_vcf(val(), val()))),
            ("org_mcp::export_contacts_vcf", fut_size(|| crate::commands::org_mcp::export_contacts_vcf(val(), val()))),
            ("org_mcp::get_mcp_settings", fut_size(|| crate::commands::org_mcp::get_mcp_settings(val()))),
            ("org_mcp::list_skill_targets", fut_size(|| crate::commands::org_mcp::list_skill_targets(val()))),
            ("org_mcp::install_skill_targets", fut_size(|| crate::commands::org_mcp::install_skill_targets(val(), val(), val()))),
            ("org_mcp::uninstall_skill_target", fut_size(|| crate::commands::org_mcp::uninstall_skill_target(val(), val()))),
            ("org_mcp::export_skill_to_dir", fut_size(|| crate::commands::org_mcp::export_skill_to_dir(val(), val(), val()))),
            ("org_mcp::save_mcp_policy_ui", fut_size(|| crate::commands::org_mcp::save_mcp_policy_ui(val(), val()))),
            ("org_mcp::list_mcp_approvals", fut_size(|| crate::commands::org_mcp::list_mcp_approvals(val()))),
            ("org_mcp::resolve_mcp_approval", fut_size(|| crate::commands::org_mcp::resolve_mcp_approval(val(), val(), val(), val()))),
            ("org_mcp::list_mcp_audit_log", fut_size(|| crate::commands::org_mcp::list_mcp_audit_log(val(), val()))),
            ("logging::get_diagnostics_summary", fut_size(|| crate::logging::get_diagnostics_summary(val()))),
            ("updater::check_for_update", fut_size(|| crate::commands::updater::check_for_update(val(), val()))),
            ("updater::install_pending_update", fut_size(|| crate::commands::updater::install_pending_update(val(), val()))),
        ];
        const MAX_IPC_FUTURE_BYTES: usize = 16 * 1024;
        rows.sort_by_key(|a| std::cmp::Reverse(a.1));
        for (name, sz) in &rows {
            assert!(
                *sz < MAX_IPC_FUTURE_BYTES,
                "IPC command future `{name}` is {sz} B (limit {MAX_IPC_FUTURE_BYTES} B)"
            );
        }
    }

    #[test]
    fn demo_commands_execute_on_1mb_thread_without_stack_overflow() {
        let handle = std::thread::Builder::new()
            .name("rf-1mb-stack-check".into())
            .stack_size(1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("build runtime");
                rt.block_on(async {
                    let dir = std::env::temp_dir()
                        .join(format!("rf_stack_demo_{}", Uuid::new_v4().simple()));
                    prepare_demo_dir(&dir).unwrap();
                    crate::demo::seed_demo_data(&dir).unwrap();
                    let mut state = make_test_app_state(&dir);
                    state.demo_mode = true;

                    // 1. set_message_flags
                    let updated = crate::commands::messages::set_message_flags_inner(
                        &state,
                        vec!["demo_m1".into()],
                        Some(true),
                        Some(true),
                    )
                    .await
                    .expect("set_message_flags_inner");
                    assert!(updated >= 1);

                    // 2. move_messages_to_role (archive then restore to inbox)
                    let moved = crate::commands::messages::move_messages_to_role_inner(
                        &state,
                        None,
                        vec!["demo_m4".into()],
                        "archive".into(),
                    )
                    .await
                    .expect("move_messages_to_role_inner");
                    assert_eq!(moved.len(), 1);

                    // 3. save_draft
                    let draft = crate::commands::compose_sync::save_draft_inner(
                        &state,
                        crate::state::DraftInput {
                            id: None,
                            account_id: "demo_acc_1".into(),
                            to_addrs: "peer@example.com".into(),
                            cc_addrs: None,
                            bcc_addrs: None,
                            subject: "Stack safety draft".into(),
                            html_body: Some("<p>ok</p>".into()),
                            text_body: "ok".into(),
                            in_reply_to: None,
                            attachments: None,
                            followup_delay_secs: None,
                            followup_remind_at: None,
                        },
                    )
                    .await
                    .expect("save_draft_inner");
                    assert!(!draft.id.is_empty());

                    // 4. attachment resolution & preview
                    let (fname, ct, bytes) =
                        crate::commands::attachments::resolve_attachment_bytes(&state, "demo_m1", 0)
                            .await
                            .expect("resolve_attachment_bytes");
                    let preview = crate::commands::attachments::build_attachment_preview_with_locale(
                        fname, ct, &bytes, false, true,
                    );
                    assert!(!preview.filename.is_empty());

                    drop(state);
                    let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .expect("spawn 1MB test thread");
        handle.join().expect("1MB stack thread must complete without overflow");
    }

    #[test]
    fn a1_probe_cache_reuses_exact_fresh_match_and_rejects_stale_or_changed_credentials() {
        use rustyfox_core::model::{Account, AccountKind, FolderRole, TlsMode};
        use rustyfox_proto::imap::{DiscoveredFolder, ImapProbeReport};
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("rf_probe_cache_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = make_test_app_state(&dir);

        let acct = Account {
            id: "acc_163".into(),
            kind: AccountKind::Imap,
            email: "user@163.com".into(),
            display_name: "163".into(),
            imap_host: "imap.163.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.163.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "user@163.com".into(),
            send_imap_id: true,
            auto_append_sent: true,
        };
        let report = ImapProbeReport {
            capabilities: vec!["IMAP4rev1".into(), "ID".into()],
            id_handshake_sent: true,
            folders: vec![
                DiscoveredFolder {
                    imap_name: "INBOX".into(),
                    display_name: "INBOX".into(),
                    role: FolderRole::Inbox,
                    from_special_use: false,
                    is_all_mail: false,
                },
                DiscoveredFolder {
                    imap_name: "&XfJT0ZAB-".into(),
                    display_name: "已发送".into(),
                    role: FolderRole::Sent,
                    from_special_use: true,
                    is_all_mail: false,
                },
                DiscoveredFolder {
                    imap_name: "&g0l6P3ux-".into(),
                    display_name: "草稿箱".into(),
                    role: FolderRole::Drafts,
                    from_special_use: true,
                    is_all_mail: false,
                },
                DiscoveredFolder {
                    imap_name: "&XfJSIJZk-".into(),
                    display_name: "已删除".into(),
                    role: FolderRole::Trash,
                    from_special_use: true,
                    is_all_mail: false,
                },
            ],
            idle_supported: true,
            delimiter: Some("/".into()),
            namespace_prefix: None,
        };

        let key = crate::state::ProbeCacheKey::from_account(&acct, "pw123");
        state.cache_imap_probe(key.clone(), report.clone());

        // Mismatched password must miss.
        let wrong_pw = crate::state::ProbeCacheKey::from_account(&acct, "pw999");
        assert!(state.take_fresh_imap_probe(&wrong_pw).is_none());

        // Exact fresh match hits once and consumes entry.
        let hit = state.take_fresh_imap_probe(&key).expect("fresh probe hit");
        assert_eq!(hit.folders.len(), 4);
        assert!(state.take_fresh_imap_probe(&key).is_none(), "single-use cache");

        // Stale (>60s) entry must not be reused.
        let stale_ts = Instant::now()
            .checked_sub(crate::state::IMAP_PROBE_CACHE_TTL + Duration::from_secs(5))
            .unwrap();
        state.cache_imap_probe_at(key.clone(), report.clone(), stale_ts);
        assert!(state.take_fresh_imap_probe(&key).is_none(), "expired probe must be rejected");

        // Verify 163 first-add populates only server folders (no English Sent/Drafts/Archive/Trash shells).
        let store = state.open_store().unwrap();
        store.upsert_account(&acct).unwrap();
        let folder_tuples: Vec<(String, String, FolderRole)> = hit
            .folders
            .iter()
            .map(|f| (f.imap_name.clone(), f.display_name.clone(), f.role))
            .collect();
        store
            .populate_initial_imap_folders(
                &acct.id,
                Some(&folder_tuples),
                hit.delimiter.as_deref(),
                hit.namespace_prefix.as_deref(),
            )
            .unwrap();
        let listed = store.list_folders(&acct.id).unwrap();
        assert_eq!(listed.len(), 4);
        assert_eq!(listed.iter().filter(|f| f.role == FolderRole::Sent).count(), 1);
        assert_eq!(listed.iter().filter(|f| f.role == FolderRole::Drafts).count(), 1);
        assert_eq!(listed.iter().filter(|f| f.role == FolderRole::Trash).count(), 1);
        assert_eq!(listed.iter().filter(|f| f.role == FolderRole::Archive).count(), 0);

        // Verify offline add (report = None) creates ONLY INBOX.
        let mut offline_acct = acct.clone();
        offline_acct.id = "acc_offline".into();
        offline_acct.email = "offline@163.com".into();
        store.upsert_account(&offline_acct).unwrap();
        store
            .populate_initial_imap_folders(&offline_acct.id, None, None, None)
            .unwrap();
        let offline_folders = store.list_folders(&offline_acct.id).unwrap();
        assert_eq!(offline_folders.len(), 1);
        assert_eq!(offline_folders[0].imap_name, "INBOX");
        assert_eq!(offline_folders[0].role, FolderRole::Inbox);

        drop(store);
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn client_import_rejects_forged_ids_and_unapproved_manual_paths() {
        use rustyfox_storage::{ClientImportSelection, DiscoveryEnvironment};

        let dir = std::env::temp_dir().join(format!(
            "rf_client_import_sec_{}",
            Uuid::new_v4().simple()
        ));
        let data_dir = dir.join("data");
        let prof_dir = dir.join("tb_prof");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(prof_dir.join("Mail").join("Local Folders")).unwrap();
        std::fs::write(
            prof_dir.join("Mail").join("Local Folders").join("Inbox"),
            "From a@example.com Mon Jan 01 10:00:00 2026\r\n\
             From: a@example.com\r\n\
             To: b@example.com\r\n\
             Subject: Sec Test\r\n\
             Date: Mon, 01 Jan 2026 10:00:00 +0000\r\n\
             Message-ID: <sec-1@example.com>\r\n\
             \r\n\
             hello\r\n",
        )
        .unwrap();

        let state = make_test_app_state(&data_dir);
        let env = DiscoveryEnvironment::with_roots(dir.join("unused"))
            .with_available_disk_bytes(50 * 1024 * 1024 * 1024);

        // 1. Forged profile ID must be rejected on both disk check and start import
        let disk_err = crate::commands::client_import::check_client_import_disk_space_with_env(
            &state,
            "imp_prof_forged_id".to_string(),
            vec![],
            env.clone(),
        )
        .await
        .expect_err("forged profile id must fail");
        assert!(!disk_err.is_empty());

        let start_err = crate::commands::client_import::start_client_import_with_env(
            &state,
            ClientImportSelection {
                profile_id: "imp_prof_forged_id".to_string(),
                import_mail_account_ids: vec![],
                import_contacts: false,
                extract_imap_account_ids: vec![],
            },
            env.clone(),
            |_| {},
        )
        .await
        .expect_err("forged profile id must fail");
        assert!(!start_err.is_empty());

        // 2. Unapproved manual path must be rejected (must go through system picker approval)
        let unapproved = crate::commands::client_import::inspect_manual_client_profile_with_env(
            &state,
            prof_dir.to_string_lossy().to_string(),
            env.clone(),
        )
        .await
        .expect_err("unapproved manual path must be rejected");
        assert!(!unapproved.is_empty());

        // 3. Approve manual path -> inspect -> reject forged account id -> accept valid opaque IDs
        let approved_norm = state.approve_read_path(&prof_dir).unwrap();
        let summaries = crate::commands::client_import::inspect_manual_client_profile_with_env(
            &state,
            approved_norm.to_string_lossy().to_string(),
            env.clone(),
        )
        .await
        .expect("approved manual profile should inspect");
        assert_eq!(summaries.len(), 1);
        let prof_id = summaries[0].id.clone();
        let acct_id = summaries[0].accounts[0].id.clone();

        let forged_acct_err = crate::commands::client_import::start_client_import_with_env(
            &state,
            ClientImportSelection {
                profile_id: prof_id.clone(),
                import_mail_account_ids: vec!["imp_acc_forged".to_string()],
                import_contacts: false,
                extract_imap_account_ids: vec![],
            },
            env.clone(),
            |_| {},
        )
        .await
        .expect_err("forged account id must be rejected");
        assert!(!forged_acct_err.is_empty());

        let result = crate::commands::client_import::start_client_import_with_env(
            &state,
            ClientImportSelection {
                profile_id: prof_id.clone(),
                import_mail_account_ids: vec![acct_id],
                import_contacts: false,
                extract_imap_account_ids: vec![],
            },
            env,
            |_| {},
        )
        .await
        .expect("valid opaque ids should succeed");
        assert_eq!(result.imported_messages, 1);

        // 4. Backend preserves finished state for tab re-entry until explicitly cleared
        let snap = state.get_client_import_state();
        assert_eq!(snap.phase, "finished");
        assert_eq!(snap.profile_id.as_deref(), Some(prof_id.as_str()));
        assert_eq!(snap.result.as_ref().map(|r| r.imported_messages), Some(1));
        assert!(state.clear_client_import_result());
        assert_eq!(state.get_client_import_state().phase, "idle");

        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn item2_authorize_external_account_storage_enforces_pick_path_and_opaque_ids() {
        use rustyfox_storage::DiscoveryEnvironment;

        let dir = std::env::temp_dir().join(format!("rf_ext_auth_{}", Uuid::new_v4().simple()));
        let data_dir = dir.join("data");
        let prof_dir = dir.join("prof");
        let ext_dir = dir.join("external_mail");
        std::fs::create_dir_all(&prof_dir).unwrap();
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(
            ext_dir.join("Inbox"),
            "From a@example.com Fri Dec 20 08:00:00 2026\n\
             From: a@example.com\r\n\
             To: b@example.com\r\n\
             Subject: External IPC Test\r\n\
             Message-ID: <ext-ipc-1@example.com>\r\n\
             \r\n\
             hello\r\n",
        )
        .unwrap();
        std::fs::write(
            prof_dir.join("prefs.js"),
            format!(
                "user_pref(\"mail.accountmanager.accounts\", \"account1\");\n\
                 user_pref(\"mail.account.account1.server\", \"server1\");\n\
                 user_pref(\"mail.server.server1.type\", \"none\");\n\
                 user_pref(\"mail.server.server1.name\", \"Moved Local\");\n\
                 user_pref(\"mail.server.server1.directory\", \"{}\");\n",
                ext_dir.to_string_lossy().replace('\\', "\\\\")
            ),
        )
        .unwrap();

        let state = make_test_app_state(&data_dir);
        let env = DiscoveryEnvironment::with_roots(dir.join("unused"))
            .with_available_disk_bytes(50 * 1024 * 1024 * 1024);
        let approved_prof = state.approve_read_path(&prof_dir).unwrap();
        let summaries = crate::commands::client_import::inspect_manual_client_profile_with_env(
            &state,
            approved_prof.to_string_lossy().to_string(),
            env,
        )
        .await
        .unwrap();
        let prof_id = summaries[0].id.clone();
        let acct_id = summaries[0].accounts[0].id.clone();
        assert!(summaries[0].accounts[0].external_storage_required);
        assert!(!summaries[0].accounts[0].external_storage_authorized);

        // Unapproved external path must be rejected
        let unapproved = crate::commands::client_import::authorize_external_account_storage_inner(
            &state,
            prof_id.clone(),
            acct_id.clone(),
            ext_dir.to_string_lossy().to_string(),
        )
        .await;
        assert!(unapproved.is_err());

        // Approved external path with forged account ID must be rejected
        let approved_ext_for_forged = state.approve_read_path(&ext_dir).unwrap();
        let forged = crate::commands::client_import::authorize_external_account_storage_inner(
            &state,
            prof_id.clone(),
            "imp_acc_forged".to_string(),
            approved_ext_for_forged.to_string_lossy().to_string(),
        )
        .await;
        assert!(forged.is_err());

        // Approved external path with valid opaque IDs updates that account
        let approved_ext = state.approve_read_path(&ext_dir).unwrap();
        let updated = crate::commands::client_import::authorize_external_account_storage_inner(
            &state,
            prof_id,
            acct_id.clone(),
            approved_ext.to_string_lossy().to_string(),
        )
        .await
        .expect("approved external dir should authorize");
        let updated_acct = updated.accounts.iter().find(|a| a.id == acct_id).unwrap();
        assert!(updated_acct.external_storage_authorized);
        assert!(updated_acct.has_local_mail);
        assert_eq!(updated_acct.folder_count, 1);

        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn done_event_fires_only_after_finished_or_idle_state_is_committed() {
        use rustyfox_storage::{ClientImportSelection, DiscoveryEnvironment};
        use std::sync::{Arc, Mutex};

        let dir = std::env::temp_dir().join(format!("rf_done_race_{}", Uuid::new_v4().simple()));
        let data_dir = dir.join("data");
        let prof_dir = dir.join("prof");
        let lf = prof_dir.join("Mail").join("Local Folders");
        std::fs::create_dir_all(&lf).unwrap();
        std::fs::write(
            lf.join("Inbox"),
            "From a@example.com Fri Dec 20 08:00:00 2026\n\
             From: a@example.com\r\n\
             To: b@example.com\r\n\
             Subject: Race Guard Test\r\n\
             Message-ID: <race-1@example.com>\r\n\
             \r\n\
             hello\r\n",
        )
        .unwrap();

        let state = Arc::new(make_test_app_state(&data_dir));
        let env_ok = DiscoveryEnvironment::with_roots(dir.join("unused"))
            .with_available_disk_bytes(50 * 1024 * 1024 * 1024);

        let approved = state.approve_read_path(&prof_dir).unwrap();
        let summaries = crate::commands::client_import::inspect_manual_client_profile_with_env(
            &state,
            approved.to_string_lossy().to_string(),
            env_ok.clone(),
        )
        .await
        .unwrap();
        let prof_id = summaries[0].id.clone();
        let acct_id = summaries[0].accounts[0].id.clone();

        // 1. Success path: inside `on_progress` when `p.done == true`, state MUST ALREADY be
        //    `finished` with the final result readable!
        type DoneSnapshot = (String, Option<usize>);
        let observed_on_done: Arc<Mutex<Vec<DoneSnapshot>>> = Arc::new(Mutex::new(Vec::new()));
        let state_cb = Arc::clone(&state);
        let obs_cb = Arc::clone(&observed_on_done);
        let res = crate::commands::client_import::start_client_import_with_env(
            &state,
            ClientImportSelection {
                profile_id: prof_id.clone(),
                import_mail_account_ids: vec![acct_id.clone()],
                import_contacts: false,
                extract_imap_account_ids: vec![],
            },
            env_ok,
            move |p| {
                if p.done {
                    let snap = state_cb.get_client_import_state();
                    obs_cb.lock().unwrap().push((
                        snap.phase,
                        snap.result.map(|r| r.imported_messages),
                    ));
                }
            },
        )
        .await
        .expect("import succeeds");
        assert_eq!(res.imported_messages, 1);
        assert_eq!(
            observed_on_done.lock().unwrap().as_slice(),
            &[("finished".to_string(), Some(1))]
        );

        // 2. Error path (insufficient disk space): state MUST ALREADY be `idle` when terminal
        //    `done == true` event is emitted!
        assert!(state.clear_client_import_result());
        let env_short = DiscoveryEnvironment::with_roots(dir.join("unused"))
            .with_available_disk_bytes(1024);
        let observed_on_err: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let state_err_cb = Arc::clone(&state);
        let obs_err_cb = Arc::clone(&observed_on_err);
        let err = crate::commands::client_import::start_client_import_with_env(
            &state,
            ClientImportSelection {
                profile_id: prof_id,
                import_mail_account_ids: vec![acct_id],
                import_contacts: false,
                extract_imap_account_ids: vec![],
            },
            env_short,
            move |p| {
                if p.done {
                    let snap = state_err_cb.get_client_import_state();
                    obs_err_cb
                        .lock()
                        .unwrap()
                        .push((p.phase.clone(), snap.phase));
                }
            },
        )
        .await
        .expect_err("short disk space fails");
        assert!(!err.is_empty());
        assert_eq!(
            observed_on_err.lock().unwrap().as_slice(),
            &[("error".to_string(), "idle".to_string())]
        );

        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_signature_html_file_jails_relative_images_and_blocks_escape() {
        let dir = std::env::temp_dir().join(format!(
            "rf_sig_html_import_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let sig_dir = dir.join("sig_bundle");
        let assets_dir = sig_dir.join("sig_files");
        std::fs::create_dir_all(&assets_dir).unwrap();

        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&120u32.to_be_bytes());
        png.extend_from_slice(&40u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);

        std::fs::write(assets_dir.join("logo.png"), &png).unwrap();
        std::fs::write(dir.join("outside.png"), &png).unwrap();

        let html_file = sig_dir.join("northstar.htm");
        let html = r##"<!doctype html><html><head><title>Sig</title><style>.x{color:red}</style></head><body>
<table cellpadding="0" cellspacing="0" border="0">
  <tr>
    <td><img src="sig_files/logo.png" width="120" height="40" alt="Northstar"></td>
    <td style="padding-left:10px; color:#112233;"><b>Lin Chen</b><br>
      <img src="../outside.png" width="40" height="40" alt="Outside">
      <img src="https://cdn.example.com/pixel.png" width="16" height="16" alt="Remote">
      <img src="file:///C:/Windows/win.ini" width="16" height="16" alt="FileUri">
      <script>alert(1)</script>
    </td>
  </tr>
</table>
</body></html>"##;
        std::fs::write(&html_file, html).unwrap();

        let res = crate::commands::org_mcp::import_signature_html_file_inner(&html_file, false)
            .expect("import signature html");
        assert!(res.html_body.contains("data:image/png;base64,"));
        assert!(res.html_body.contains(r#"width="120""#));
        assert!(res.html_body.contains(r#"height="40""#));
        assert!(!res.html_body.contains("<script"));
        assert!(!res.html_body.contains("outside.png"));
        assert!(!res.html_body.contains("cdn.example.com"));
        assert!(!res.html_body.contains("win.ini"));
        assert_eq!(res.missing_image_count, 3);
        assert!(res.warnings.iter().any(|w| w == "blocked_unsafe_image_path"));
        assert!(res.text_body.contains("Lin Chen"));

        // Oversized HTML file (> 1 MiB) must be rejected
        let huge_file = sig_dir.join("huge.html");
        std::fs::write(&huge_file, vec![b'a'; 1024 * 1024 + 64]).unwrap();
        assert!(crate::commands::org_mcp::import_signature_html_file_inner(&huge_file, false).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_signature_html_file_handles_chinese_paths_word_styles_and_blocks_ntfs_junction() {
        let dir = std::env::temp_dir().join(format!(
            "rf_sig_cn_junc_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let sig_dir = dir.join("中文签名目录");
        let assets_dir = sig_dir.join("签名.files");
        let outside_dir = dir.join("outside_secret");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&96u32.to_be_bytes());
        png.extend_from_slice(&32u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);

        std::fs::write(assets_dir.join("图片1.png"), &png).unwrap();
        std::fs::write(outside_dir.join("secret.png"), &png).unwrap();

        #[cfg(windows)]
        let junction_path = {
            let jp = sig_dir.join("link_out");
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&jp)
                .arg(&outside_dir)
                .status()
                .expect("create NTFS junction");
            assert!(status.success(), "mklink /J should succeed without admin");
            // Confirm Rust std `FileType::is_symlink()` catches Windows NTFS junctions
            // (name-surrogate reparse points) without rejecting benign cloud reparse points.
            let jmeta = std::fs::symlink_metadata(&jp).expect("junction metadata");
            assert!(
                jmeta.file_type().is_symlink(),
                "Windows NTFS junction must be reported as is_symlink() == true"
            );
            jp
        };

        let html_file = sig_dir.join("签名.html");
        let html = r##"<!doctype html><html><head><style><!--
p.MsoNormal { margin: 0cm; font-size: 10pt; color: #1f4e79; }
--></style></head><body>
<p class="MsoNormal"><b>张三</b></p>
<img src="签名.files/图片1.png" width="96" height="32" alt="公司徽标">
<img src="link_out/secret.png" width="32" height="32" alt="JunctionEscape">
<a href="tel:+86 10-5550-0142">致电</a>
</body></html>"##;
        std::fs::write(&html_file, html).unwrap();

        let res = crate::commands::org_mcp::import_signature_html_file_inner(&html_file, true)
            .expect("import Chinese signature html");
        assert!(res.html_body.contains("<b>张三</b>"), "got: {}", res.html_body);
        assert!(res.html_body.contains("margin:0cm") && res.html_body.contains("font-size:10pt"), "got: {}", res.html_body);
        assert!(res.html_body.contains("data:image/png;base64,"), "got: {}", res.html_body);
        assert!(res.html_body.contains(r#"href="tel:+86 10-5550-0142""#), "got: {}", res.html_body);
        assert_eq!(res.missing_image_count, 1, "junction image must become placeholder: {}", res.html_body);
        #[cfg(windows)]
        {
            assert!(
                res.warnings.iter().any(|w| w == "blocked_unsafe_image_path"),
                "junction traversal must emit blocked_unsafe_image_path, got: {:?}",
                res.warnings
            );
            let _ = std::fs::remove_dir(&junction_path);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rich_signature_full_lifecycle_store_resave_draft_reopen_mime_parse() {
        use rustyfox_core::{
            eml::{ParseEmlParams, extract_attachment_bytes, parse_eml_bytes},
            model::{Account, Draft, DraftAttachmentMeta, Signature, TlsMode},
            signature::{sanitize_signature_html_detailed, validate_raster_image_bytes},
        };
        use rustyfox_proto::smtp::{OutgoingAttachment, OutgoingEmail, build_mime_message};
        use rustyfox_storage::{EmlStore, StorageStore};

        let dir = std::env::temp_dir().join(format!(
            "rf_sig_e2e_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&dir).unwrap();

        store
            .upsert_account(&Account {
                id: "acc_e2e".into(),
                kind: rustyfox_core::model::AccountKind::Imap,
                email: "lin@northstar.example.com".into(),
                display_name: "Lin Chen".into(),
                imap_host: "imap.example.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.example.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "lin@northstar.example.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .unwrap();

        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&120u32.to_be_bytes());
        png.extend_from_slice(&40u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
        let logo_uri = validate_raster_image_bytes(&png).unwrap().data_uri;

        // 1. Store business nested-table HTML signature in SQLite
        let raw_sig = format!(
            r##"<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: Arial, sans-serif; color: #222222;"><tr><td width="136" valign="top" align="left" style="padding: 4px 14px 4px 0; border-right: 2px solid #b43a0a;"><img src="{logo_uri}" width="120" height="40" alt="Northstar" style="display: block; border: 0;"></td><td valign="top" style="padding-left: 14px;"><table cellpadding="0" cellspacing="0" border="0"><tr><td style="font-size: 15px; font-weight: bold; color: #172554;">Lin Chen</td></tr><tr><td style="font-size: 12px; color: #475569;">Tel: +1 555-0142</td><td style="font-size: 12px;"><a href="https://northstar.example.com" style="color: #0b63a8;">northstar.example.com</a></td></tr></table></td></tr></table>"##
        );
        let san1 = sanitize_signature_html_detailed(&raw_sig);
        let saved1 = store
            .upsert_signature(&Signature {
                id: String::new(),
                name: "Northstar Business".into(),
                account_id: Some("acc_e2e".into()),
                html_body: san1.html_body.clone(),
                text_body: san1.text_body.clone(),
                is_default_new: true,
                is_default_reply: true,
                include_separator: false,
                updated_at: 0,
            })
            .unwrap();

        // 2. Reopen from DB and re-save (editor open -> save without edit) => byte-identical HTML
        let loaded1 = store.get_signature(&saved1.id).unwrap().unwrap();
        let san2 = sanitize_signature_html_detailed(&loaded1.html_body);
        assert_eq!(san2.html_body, loaded1.html_body);
        let saved2 = store
            .upsert_signature(&Signature {
                html_body: san2.html_body,
                text_body: san2.text_body,
                ..loaded1
            })
            .unwrap();
        assert_eq!(saved2.html_body, saved1.html_body);
        assert!(!saved2.include_separator);

        // 3. Insert into compose draft, swap data: -> cid:, stage draft attachment
        let cid = "sig_logo_e2e@rustyfox.local";
        let draft_html = format!(
            "<p>Please review the proposal.</p><div>{}</div>",
            saved2.html_body.replace(&logo_uri, &format!("cid:{cid}"))
        );
        let draft_text = format!("Please review the proposal.\n\n{}", saved2.text_body);
        let draft_id = "drf_sig_e2e".to_string();
        store
            .save_draft(&Draft {
                id: draft_id.clone(),
                account_id: "acc_e2e".into(),
                to_addrs: "alex@beacon.example.com".into(),
                cc_addrs: String::new(),
                bcc_addrs: String::new(),
                subject: "Proposal Review".into(),
                html_body: draft_html,
                text_body: draft_text,
                in_reply_to: None,
                updated_at: 1700000000,
                followup_delay_secs: None,
                followup_remind_at: None,
            })
            .unwrap();
        let rel = eml_store
            .write_draft_attachment(&draft_id, "da_logo", "logo.png", &png)
            .unwrap();
        store
            .replace_draft_attachments(
                &draft_id,
                &[DraftAttachmentMeta {
                    id: "da_logo".into(),
                    draft_id: draft_id.clone(),
                    filename: "logo.png".into(),
                    content_type: "image/png".into(),
                    size_bytes: png.len() as u64,
                    staging_rel_path: rel,
                    content_id: Some(cid.into()),
                    is_inline: true,
                }],
            )
            .unwrap();

        // 4. Reopen draft & read staged inline logo
        let reopened_draft = store.get_draft(&draft_id).unwrap().unwrap();
        let reopened_atts = store.list_draft_attachments(&draft_id).unwrap();
        assert_eq!(reopened_atts.len(), 1);
        let staged_bytes = eml_store
            .read_draft_attachment(&reopened_atts[0].staging_rel_path)
            .unwrap();
        assert_eq!(staged_bytes, png);

        // 5. Generate MIME (with intentional duplicate CID attachment to verify dedup)
        let mime_msg = build_mime_message(&OutgoingEmail {
            from: "Lin Chen <lin@northstar.example.com>".into(),
            to: vec!["Alex Rivera <alex@beacon.example.com>".into()],
            subject: reopened_draft.subject.clone(),
            text_body: reopened_draft.text_body.clone(),
            html_body: Some(reopened_draft.html_body.clone()),
            attachments: vec![
                OutgoingAttachment {
                    filename: reopened_atts[0].filename.clone(),
                    content_type: reopened_atts[0].content_type.clone(),
                    bytes: staged_bytes.clone(),
                    content_id: reopened_atts[0].content_id.clone(),
                    is_inline: true,
                },
                OutgoingAttachment {
                    filename: "logo_dup.png".into(),
                    content_type: "image/png".into(),
                    bytes: staged_bytes,
                    content_id: Some(format!("<{cid}>")),
                    is_inline: true,
                },
            ],
            ..OutgoingEmail::default()
        })
        .unwrap();
        let raw_mime = mime_msg.formatted();

        // 6. Parse MIME and assert full fidelity + single matching inline CID
        let parsed = parse_eml_bytes(
            &raw_mime,
            ParseEmlParams {
                id: "m_parsed_e2e".into(),
                account_id: "acc_e2e",
                folder_id: "sent",
                imap_uid: None,
                eml_rel_path: "Mail/acc_e2e/Sent/2026-12/m_parsed_e2e.eml".into(),
                content_sha256: "sha".into(),
                is_read: true,
                is_starred: false,
            },
        );
        assert!(!parsed.header.has_attachment);
        assert_eq!(parsed.attachments.len(), 1);
        assert!(parsed.attachments[0].is_inline);
        assert_eq!(
            parsed.attachments[0]
                .content_id
                .as_deref()
                .map(|c| c.trim_matches(['<', '>'])),
            Some(cid)
        );
        let (_, mime_png) = extract_attachment_bytes(&raw_mime, parsed.attachments[0].part_index).unwrap();
        assert_eq!(mime_png, png);

        let parsed_html = parsed.html_body.as_deref().unwrap();
        assert!(parsed_html.contains(r#"cellpadding="0""#));
        assert!(parsed_html.contains(r#"cellspacing="0""#));
        assert!(parsed_html.contains(r##"bgcolor="#ffffff""##));
        assert!(parsed_html.contains(r#"width="120""#));
        assert!(parsed_html.contains(r#"height="40""#));
        assert!(parsed_html.contains("padding-left:14px") || parsed_html.contains("padding-left: 14px"));
        assert!(parsed_html.contains("https://northstar.example.com"));
        assert!(parsed_html.contains(&format!("cid:{cid}")));
        assert!(!parsed_html.contains("FMSigSeperator"));
        assert!(!parsed_html.contains("data-rf-"));
        assert!(parsed.text_body.contains("Tel: +1 555-0142 | northstar.example.com"));

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rich_signature_business_and_word_mime_roundtrip_fidelity() {
        use base64::Engine as _;
        use rustyfox_core::{
            eml::{ParseEmlParams, extract_attachment_bytes, parse_eml_bytes},
            html::resolve_cid_images,
            signature::{sanitize_signature_html_detailed, validate_raster_image_bytes},
        };
        use rustyfox_proto::smtp::{OutgoingAttachment, OutgoingEmail, build_mime_message};
        use std::collections::HashMap;

        const LOGO_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAHgAAAAoCAYAAAA16j4lAAAA40lEQVR42u3b3QnCMBSA0T67gBO4hHM4giO4heu4X0REKCK1f9F703Phey89LQk07UopndrNTQAswIoPvD+cSo1ux93ogCQEnoIMJCnwWGQgiYHHIANJDvwNGUgDwEPIQAIDP2Yp8tCF/vIBzN7qwP1Zggw4IPCnmYsMuEHgPjLgRoFfyIAbBn6/MAXZRQMGDDgD8BoDOCjwmjMXeMpnx2z9FbjGAA4E7A3eAHCENRiwXbQAAwYMGDDgCsDny7XoGWDAMU50AE4CPOdMljW44VOVgAELsAALMGDA/vAXYAFWDeA79G8kAxU3nIgAAAAASUVORK5CYII=";
        let logo_png = base64::engine::general_purpose::STANDARD
            .decode(LOGO_B64)
            .expect("decode fixture png");
        let logo_uri = validate_raster_image_bytes(&logo_png).unwrap().data_uri;

        let run_pipeline = |raw_sig: &str, cid: &str| -> (String, String, usize, bool) {
            let san = sanitize_signature_html_detailed(raw_sig);
            let email_html = san.html_body.replace(&logo_uri, &format!("cid:{cid}"));
            let mime = build_mime_message(&OutgoingEmail {
                from: "Lin Chen <lin@northstar.example.com>".into(),
                to: vec!["Alex Rivera <alex@beacon.example.com>".into()],
                subject: "Signature Fidelity Check".into(),
                text_body: san.text_body.clone(),
                html_body: Some(email_html),
                attachments: vec![
                    OutgoingAttachment {
                        filename: "logo.png".into(),
                        content_type: "image/png".into(),
                        bytes: logo_png.clone(),
                        content_id: Some(cid.into()),
                        is_inline: true,
                    },
                    OutgoingAttachment {
                        filename: "logo_dup.png".into(),
                        content_type: "image/png".into(),
                        bytes: logo_png.clone(),
                        content_id: Some(format!("<{cid}>")),
                        is_inline: true,
                    },
                ],
                ..OutgoingEmail::default()
            })
            .expect("build mime");
            let raw_mime = mime.formatted();
            let parsed = parse_eml_bytes(
                &raw_mime,
                ParseEmlParams {
                    id: "m_fidelity".into(),
                    account_id: "acc_f",
                    folder_id: "sent",
                    imap_uid: None,
                    eml_rel_path: "Mail/acc_f/Sent/2026-12/m_fidelity.eml".into(),
                    content_sha256: "sha".into(),
                    is_read: true,
                    is_starred: false,
                },
            );
            assert!(!parsed.header.has_attachment, "inline logo must not be regular attachment");
            assert_eq!(parsed.attachments.len(), 1, "duplicate CID must be deduplicated");
            assert!(parsed.attachments[0].is_inline);
            let (_, extracted) =
                extract_attachment_bytes(&raw_mime, parsed.attachments[0].part_index).unwrap();
            assert_eq!(extracted, logo_png);
            let mut cid_map = HashMap::new();
            let norm_cid = parsed.attachments[0]
                .content_id
                .as_deref()
                .unwrap()
                .trim_matches(['<', '>'])
                .to_string();
            cid_map.insert(
                norm_cid,
                format!(
                    "data:{};base64,{}",
                    parsed.attachments[0].content_type,
                    base64::engine::general_purpose::STANDARD.encode(&extracted)
                ),
            );
            let parsed_html = parsed.html_body.unwrap_or_default();
            let rendered_html = resolve_cid_images(&parsed_html, &cid_map);
            (rendered_html, parsed.text_body, parsed.attachments.len(), parsed.header.has_attachment)
        };

        // 1. Fictional Northstar Business Nested-Table Signature
        let biz_orig = format!(
            r##"<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: Arial, sans-serif; color: #222222;"><tr><td width="136" valign="top" align="left" style="padding: 4px 14px 4px 0; border-right: 2px solid #b43a0a;"><img src="{logo_uri}" width="120" height="40" alt="Northstar Process Ltd." style="display: block; border: 0;"></td><td valign="top" style="padding-left: 14px;"><table cellpadding="0" cellspacing="0" border="0" width="100%"><tr><td style="font-size: 15px; font-weight: bold; color: #172554; padding-bottom: 2px;">Lin Chen · 林晨</td></tr><tr><td style="font-size: 12px; color: #475569; padding-bottom: 4px;">Principal Systems Engineer · Northstar Process Ltd.</td></tr><tr><td style="font-size: 12px; color: #334155;">Tel: <a href="tel:+1 555-0142" style="color: #0b63a8; text-decoration: none;">+1 555-0142</a></td><td style="font-size: 12px;"><a href="https://northstar.example.com" style="color: #0b63a8;">northstar.example.com</a></td></tr></table></td></tr></table>"##
        );
        let (biz_rendered, biz_text, biz_inline_count, biz_has_att) =
            run_pipeline(&biz_orig, "sig_biz_logo@rustyfox.local");
        assert!(biz_rendered.contains("Lin Chen · 林晨"));
        assert!(biz_rendered.contains(r#"width="120""#));
        assert!(biz_rendered.contains(r#"height="40""#));
        assert!(biz_rendered.contains(r#"cellpadding="0""#));
        assert!(biz_rendered.contains(r#"href="tel:+1 555-0142""#));
        assert!(biz_rendered.contains("https://northstar.example.com"));
        assert!(biz_rendered.contains("data:image/png;base64,"));
        assert!(biz_text.contains("Tel: +1 555-0142 | northstar.example.com"));

        // 2. Fictional Word / Outlook <head><style> Signature
        let word_orig = format!(
            r##"<!doctype html><html><head><meta charset="utf-8"><style><!--
p.MsoNormal {{ margin: 0cm; font-size: 10.5pt; font-family: Calibri, Arial, sans-serif; color: #334155; line-height: 1.45; }}
p.SigName {{ font-size: 13pt; font-weight: bold; color: #1f4e79; }}
p.SigMeta {{ font-size: 9.5pt; color: #64748b; }}
--></style></head><body><!--[if gte mso 9]><xml><o:OfficeDocumentSettings/></xml><![endif]--><table cellpadding="0" cellspacing="0" border="0" width="520" style="border-collapse: collapse;"><tr><td width="136" valign="top" style="padding: 2px 14px 2px 0; border-right: 2px solid #1f4e79;"><img src="{logo_uri}" width="120" height="40" alt="Northstar Process Ltd." style="display: block; border: 0;"></td><td valign="top" style="padding-left: 14px;"><p class="MsoNormal SigName">Lin Chen · 林晨<o:p></o:p></p><p class="MsoNormal" style="color: #0f172a;">Principal Systems Engineer · Northstar Process Ltd.<o:p></o:p></p><p class="MsoNormal SigMeta">Tel: <a href="tel:+1 555-0142;ext=108" style="color: #1f4e79;">+1 555-0142 ext. 108</a> &nbsp;|&nbsp; Web: <a href="https://northstar.example.com" style="color: #0b63a8;">northstar.example.com</a><o:p></o:p></p></td></tr></table></body></html>"##
        );
        let (word_rendered, word_text, word_inline_count, word_has_att) =
            run_pipeline(&word_orig, "sig_word_logo@rustyfox.local");
        assert!(word_rendered.contains("Lin Chen · 林晨"), "got: {word_rendered}");
        assert!(word_rendered.contains("margin:0cm"), "MsoNormal margin must be preserved: {word_rendered}");
        assert!(word_rendered.contains("font-size:13pt"), "SigName 13pt must be preserved: {word_rendered}");
        assert!(word_rendered.contains("font-size:10.5pt"), "MsoNormal 10.5pt must be preserved: {word_rendered}");
        assert!(word_rendered.contains("#0f172a"), "inline color override must win: {word_rendered}");
        assert!(word_rendered.contains(r#"href="tel:+1 555-0142;ext=108""#), "tel link preserved: {word_rendered}");
        assert!(word_rendered.contains("https://northstar.example.com"));
        assert!(word_rendered.contains("data:image/png;base64,"));
        assert!(!word_rendered.contains("MsoNormal"));
        assert!(!word_rendered.contains("<o:p"));
        assert!(word_text.contains("Lin Chen · 林晨"));

        // Optional comparison HTML dump for headless Edge visual verification (never runs in CI)
        if let Ok(dump_dir) = std::env::var("RUSTYFOX_DUMP_SIG_COMPARE_DIR") {
            let dir_path = std::path::Path::new(&dump_dir);
            let _ = std::fs::create_dir_all(dir_path);
            let wrap_compare = |title: &str, left_label: &str, left_html: &str, right_label: &str, right_html: &str, meta: &str| -> String {
                format!(
                    r##"<!doctype html><html><head><meta charset="utf-8"><title>{title}</title><style>
* {{ box-sizing: border-box; }}
body {{ margin: 0; padding: 24px 28px; background: #f5f5f5; color: #171719; font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", Arial, sans-serif; }}
h1 {{ margin: 0 0 6px; font-size: 16px; font-weight: 600; }}
.sub {{ margin: 0 0 18px; font-size: 12px; color: #52525b; }}
.grid {{ display: grid; grid-template-columns: 1fr 1fr; gap: 18px; align-items: start; }}
.pane {{ background: #ffffff; border: 1px solid #d4d4d8; border-radius: 6px; overflow: hidden; }}
.pane-hdr {{ padding: 9px 14px; background: #fafafa; border-bottom: 1px solid #e4e4e7; font-size: 12px; font-weight: 600; color: #27272a; }}
.pane-body {{ padding: 18px 16px; background: #ffffff; }}
iframe {{ width: 100%; height: 150px; border: 0; display: block; }}
.meta {{ margin-top: 14px; padding: 10px 14px; background: #ffffff; border: 1px solid #d4d4d8; border-radius: 6px; font-size: 12px; color: #3f3f46; font-family: Consolas, monospace; }}
</style></head><body>
<h1>{title}</h1>
<p class="sub">Real Rust Pipeline Verification: sanitize_signature_html_detailed -&gt; build_mime_message -&gt; parse_eml_bytes -&gt; resolve_cid_images</p>
<div class="grid">
  <div class="pane">
    <div class="pane-hdr">{left_label}</div>
    <div class="pane-body"><iframe srcdoc="{}"></iframe></div>
  </div>
  <div class="pane">
    <div class="pane-hdr">{right_label}</div>
    <div class="pane-body"><iframe srcdoc="{}"></iframe></div>
  </div>
</div>
<div class="meta">{meta}</div>
</body></html>"##,
                    left_html.replace('&', "&amp;").replace('"', "&quot;"),
                    right_html.replace('&', "&amp;").replace('"', "&quot;"),
                )
            };

            let left_biz_doc = format!(
                "<!doctype html><html><head><meta charset='utf-8'><style>html,body{{margin:0;padding:8px;background:#fff;}}</style></head><body>{biz_orig}</body></html>"
            );
            let right_biz_doc = format!(
                "<!doctype html><html><head><meta charset='utf-8'><style>html,body{{margin:0;padding:8px;background:#fff;}}</style></head><body>{biz_rendered}</body></html>"
            );
            let biz_meta = format!(
                "MIME check: inline_cid_parts={biz_inline_count} (deduped from 2) | regular_has_attachment={biz_has_att} | tel_link=preserved | table_attrs=preserved"
            );
            let _ = std::fs::write(
                dir_path.join("compare-09-business.html"),
                wrap_compare(
                    "Business Signature: Original HTML vs Real Sent MIME Rendered Output",
                    "Original Signature HTML (Input)",
                    &left_biz_doc,
                    "Sent MIME -> Parsed -> CID Resolved -> Rendered Output",
                    &right_biz_doc,
                    &biz_meta,
                ),
            );

            let right_word_doc = format!(
                "<!doctype html><html><head><meta charset='utf-8'><style>html,body{{margin:0;padding:8px;background:#fff;}}</style></head><body>{word_rendered}</body></html>"
            );
            let word_meta = format!(
                "Word &lt;head&gt;&lt;style&gt; inlined &amp; MIME check: inline_cid_parts={word_inline_count} (deduped from 2) | regular_has_attachment={word_has_att} | MsoNormal margin:0cm &amp; 10.5pt=preserved | SigName 13pt bold=preserved | tel:+1 555-0142;ext=108=preserved"
            );
            let _ = std::fs::write(
                dir_path.join("compare-10-word.html"),
                wrap_compare(
                    "Word / Outlook Signature: Original HTML vs Real Sent MIME Rendered Output",
                    "Original Word/Outlook HTML (&lt;head&gt;&lt;style&gt; MsoNormal + &lt;o:p&gt;)",
                    &word_orig,
                    "Sanitized (Inlined Styles) -&gt; Sent MIME -&gt; Parsed -&gt; Rendered Output",
                    &right_word_doc,
                    &word_meta,
                ),
            );
        }
    }

    #[tokio::test]
    async fn export_skill_to_dir_requires_approved_write_path_and_blocks_data_dir() {
        let root = std::env::temp_dir().join(format!("rustyfox_s01_skill_{}", Uuid::new_v4().simple()));
        let data_dir = root.join("data");
        let export_dir = root.join("export_approved");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&export_dir).unwrap();
        let state = make_test_app_state(&data_dir);

        // 1. Unapproved destination directory must be rejected.
        let unapproved_res = crate::commands::org_mcp::export_skill_to_dir_inner(
            &state,
            export_dir.to_string_lossy().to_string(),
            false,
        )
        .await;
        assert!(
            unapproved_res.is_err(),
            "unapproved destination directory must be rejected, got: {unapproved_res:?}"
        );
        assert!(!export_dir.join("rustyfox").join("SKILL.md").exists());

        // 2. RustyFox internal data_dir must never be approvable or writable.
        assert!(state.approve_write_path(&data_dir).is_err());
        assert!(
            crate::commands::org_mcp::export_skill_to_dir_inner(
                &state,
                data_dir.to_string_lossy().to_string(),
                true,
            )
            .await
            .is_err()
        );

        // 3. Approved external directory succeeds once, then consumes its one-shot approval.
        let approved = state.approve_write_path(&export_dir).unwrap();
        let ok_res = crate::commands::org_mcp::export_skill_to_dir_inner(
            &state,
            approved.to_string_lossy().to_string(),
            false,
        )
        .await;
        assert!(ok_res.is_ok(), "approved directory should export: {ok_res:?}");
        let written_file = export_dir.join("rustyfox").join("SKILL.md");
        assert!(written_file.exists());
        assert!(
            crate::commands::org_mcp::export_skill_to_dir_inner(
                &state,
                approved.to_string_lossy().to_string(),
                false,
            )
            .await
            .is_err(),
            "second export without re-picking directory must fail"
        );

        // 4. Conflict retry flow: modified SKILL.md preserves approval for force=true overwrite.
        std::fs::write(&written_file, "user-customized content").unwrap();
        let approved_again = state.approve_write_path(&export_dir).unwrap();
        let conflict = crate::commands::org_mcp::export_skill_to_dir_inner(
            &state,
            approved_again.to_string_lossy().to_string(),
            false,
        )
        .await;
        assert!(
            conflict
                .as_ref()
                .is_err_and(|m| m.contains("Existing modified SKILL.md")),
            "expected modified conflict error, got: {conflict:?}"
        );
        let forced = crate::commands::org_mcp::export_skill_to_dir_inner(
            &state,
            approved_again.to_string_lossy().to_string(),
            true,
        )
        .await;
        assert!(forced.is_ok(), "conflict retry with force=true should succeed: {forced:?}");
        assert!(
            crate::commands::org_mcp::export_skill_to_dir_inner(
                &state,
                approved_again.to_string_lossy().to_string(),
                true,
            )
            .await
            .is_err(),
            "approval must be consumed after forced overwrite succeeds"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn backend_blocks_unconfirmed_cross_domain_hosts_before_sending_credentials() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let root = std::env::temp_dir().join(format!(
            "rustyfox_rf04_gate_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = make_test_app_state(&root);

        // Bind an ephemeral local TCP listener to prove zero packets are sent before confirmation.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let accepted_bg = Arc::clone(&accepted);
        let accept_task = tokio::spawn(async move {
            while listener.accept().await.is_ok() {
                accepted_bg.fetch_add(1, Ordering::SeqCst);
            }
        });

        // 1. Unconfirmed cross-domain test_imap_connection must reject BEFORE connecting.
        let test_err = crate::commands::accounts_folders::test_imap_connection_inner(
            &state,
            crate::state::TestImapConnectionInput {
                account_id: None,
                email: "alice@corp.example".into(),
                username: None,
                password: Some("do-not-leak".into()),
                imap_host: Some("127.0.0.1".into()),
                imap_port: Some(port),
                imap_tls: Some("implicit_tls".into()),
                send_imap_id: Some(false),
                smtp_host: Some("127.0.0.1".into()),
                smtp_port: Some(port),
                smtp_tls: Some("implicit_tls".into()),
                try_smtp_fallback: Some(false),
                confirm_cross_domain_hosts: false,
            },
        )
        .await
        .expect_err("unconfirmed cross-domain test must fail");
        assert!(
            test_err.contains("CROSS_DOMAIN_HOST_CONFIRM_REQUIRED"),
            "unexpected error: {test_err}"
        );

        // 2. Unconfirmed cross-domain add_imap_account must reject BEFORE connecting or saving.
        let add_err = crate::commands::accounts_folders::add_imap_account_inner(
            None,
            &state,
            crate::state::AddImapAccountInput {
                email: "alice@corp.example".into(),
                display_name: "Alice".into(),
                password: "do-not-leak".into(),
                username: None,
                imap_host: Some("127.0.0.1".into()),
                imap_port: Some(port),
                imap_tls: Some("implicit_tls".into()),
                smtp_host: Some("127.0.0.1".into()),
                smtp_port: Some(port),
                smtp_tls: Some("implicit_tls".into()),
                send_imap_id: Some(false),
                auto_append_sent: Some(true),
                sync_policy: None,
                confirm_cross_domain_hosts: false,
            },
        )
        .await
        .expect_err("unconfirmed cross-domain add must fail");
        assert!(
            add_err.contains("CROSS_DOMAIN_HOST_CONFIRM_REQUIRED"),
            "unexpected error: {add_err}"
        );
        assert_eq!(
            accepted.load(Ordering::SeqCst),
            0,
            "zero TCP connections may occur before cross-domain host confirmation"
        );
        assert!(
            state.db_pool.get().unwrap().list_accounts().unwrap().is_empty(),
            "rejected account must not be persisted"
        );
        accept_task.abort();

        // 3. Same-domain and built-in preset hosts pass without extra confirmation; confirmed
        // cross-domain hosts pass when confirm_cross_domain_hosts=true (demo_mode avoids OS cred store).
        state.demo_mode = true;
        assert!(
            crate::commands::accounts_folders::test_imap_connection_inner(
                &state,
                crate::state::TestImapConnectionInput {
                    account_id: None,
                    email: "alice@corp.example".into(),
                    username: None,
                    password: Some("pw".into()),
                    imap_host: Some("imap.corp.example".into()),
                    imap_port: Some(993),
                    imap_tls: Some("implicit_tls".into()),
                    send_imap_id: Some(false),
                    smtp_host: Some("smtp.corp.example".into()),
                    smtp_port: Some(465),
                    smtp_tls: Some("implicit_tls".into()),
                    try_smtp_fallback: Some(false),
                    confirm_cross_domain_hosts: false,
                },
            )
            .await
            .is_ok()
        );
        assert!(
            crate::commands::accounts_folders::test_imap_connection_inner(
                &state,
                crate::state::TestImapConnectionInput {
                    account_id: None,
                    email: "alice@corp.example".into(),
                    username: None,
                    password: Some("pw".into()),
                    imap_host: Some("imap.other-relay.example".into()),
                    imap_port: Some(993),
                    imap_tls: Some("implicit_tls".into()),
                    send_imap_id: Some(false),
                    smtp_host: Some("smtp.other-relay.example".into()),
                    smtp_port: Some(465),
                    smtp_tls: Some("implicit_tls".into()),
                    try_smtp_fallback: Some(false),
                    confirm_cross_domain_hosts: true,
                },
            )
            .await
            .is_ok()
        );

        // 4. Read-only SSOT IPC command agrees with backend gate (including 263.net and multi-part TLDs).
        assert!(crate::commands::accounts_folders::check_cross_domain_host_confirmation(
            "alice@corp.example".into(),
            "imap.263.net".into(),
            Some("smtp.263.net".into()),
        ));
        assert!(crate::commands::accounts_folders::check_cross_domain_host_confirmation(
            "alice@org-a.com.tr".into(),
            "mail.org-b.com.tr".into(),
            None,
        ));
        assert!(crate::commands::accounts_folders::check_cross_domain_host_confirmation(
            "alice@ministry-a.gov.sa".into(),
            "mail.ministry-b.gov.sa".into(),
            None,
        ));
        assert!(!crate::commands::accounts_folders::check_cross_domain_host_confirmation(
            "alice@ministry-a.gov.sa".into(),
            "imap.ministry-a.gov.sa".into(),
            Some("smtp.ministry-a.gov.sa".into()),
        ));

        // 5. Editing an existing account's hosts to a cross-domain unknown host also requires confirmation.
        let existing = rustyfox_core::model::Account {
            id: "acc_edit_gate".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "alice@corp.example".into(),
            display_name: "Alice".into(),
            imap_host: "imap.corp.example".into(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: "smtp.corp.example".into(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: "alice@corp.example".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        state.db_pool.get().unwrap().upsert_account(&existing).unwrap();

        let edit_err = crate::commands::accounts_folders::update_imap_account_inner(
            None,
            &state,
            crate::state::UpdateImapAccountInput {
                id: "acc_edit_gate".into(),
                display_name: "Alice".into(),
                username: None,
                password: None,
                imap_host: Some("imap.263.net".into()),
                imap_port: Some(993),
                imap_tls: Some("implicit_tls".into()),
                smtp_host: Some("smtp.263.net".into()),
                smtp_port: Some(465),
                smtp_tls: Some("implicit_tls".into()),
                send_imap_id: Some(false),
                auto_append_sent: Some(true),
                sync_policy: None,
                confirm_cross_domain_hosts: false,
            },
        )
        .await
        .expect_err("unconfirmed cross-domain host edit must be rejected");
        assert!(edit_err.contains("CROSS_DOMAIN_HOST_CONFIRM_REQUIRED"));

        let edited = crate::commands::accounts_folders::update_imap_account_inner(
            None,
            &state,
            crate::state::UpdateImapAccountInput {
                id: "acc_edit_gate".into(),
                display_name: "Alice Updated".into(),
                username: None,
                password: None,
                imap_host: Some("imap.263.net".into()),
                imap_port: Some(993),
                imap_tls: Some("implicit_tls".into()),
                smtp_host: Some("smtp.263.net".into()),
                smtp_port: Some(465),
                smtp_tls: Some("implicit_tls".into()),
                send_imap_id: Some(false),
                auto_append_sent: Some(true),
                sync_policy: None,
                confirm_cross_domain_hosts: true,
            },
        )
        .await
        .expect("confirmed cross-domain host edit must succeed");
        assert_eq!(edited.imap_host, "imap.263.net");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn startup_recovery_pauses_multiple_scheduled_sends_and_confirms_single_send_or_draft() {
        let root = std::env::temp_dir().join(format!(
            "rustyfox_outbox_restart_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = make_test_app_state(&root);
        state.demo_mode = true;

        let store = state.db_pool.get().unwrap();
        let eml_store = rustyfox_storage::EmlStore::new(&root).unwrap();
        let acct = rustyfox_core::model::Account {
            id: "acc_restart".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "alice@corp.example".into(),
            display_name: "Alice".into(),
            imap_host: "imap.corp.example".into(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: "smtp.corp.example".into(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: "alice@corp.example".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();
        let sent_folder = rustyfox_core::model::Folder {
            id: "fld_restart_sent".into(),
            account_id: acct.id.clone(),
            imap_name: "Sent".into(),
            display_name: "已发送".into(),
            role: rustyfox_core::model::FolderRole::Sent,
            uid_validity: None,
            last_uid: 0,
            unread_count: 0,
        };
        store.upsert_folder(&sent_folder).unwrap();

        let out1 = rustyfox_proto::outbox::enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &acct,
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["bob@corp.example".into()],
                cc: vec![],
                bcc: vec![],
                subject: "Quarterly Report".into(),
                text_body: "See summary below.".into(),
                html_body: Some("<p>See summary below.</p>".into()),
                in_reply_to: None,
                references: vec![],
                message_id: None,
                attachments: vec![],
            },
            None,
            0,
            true,
        )
        .unwrap();
        let out2 = rustyfox_proto::outbox::enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &acct,
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["carol@corp.example".into()],
                cc: vec!["dave@corp.example".into()],
                bcc: vec![],
                subject: "Contract Attachment".into(),
                text_body: "Attached draft.".into(),
                html_body: Some("<p>Attached draft.</p>".into()),
                in_reply_to: Some("<orig@corp.example>".into()),
                references: vec![],
                message_id: None,
                attachments: vec![rustyfox_proto::smtp::OutgoingAttachment {
                    filename: "terms.txt".into(),
                    content_type: "text/plain".into(),
                    bytes: b"contract terms v1".to_vec(),
                    content_id: None,
                    is_inline: false,
                }],
            },
            None,
            0,
            true,
        )
        .unwrap();
        let out_sending = rustyfox_proto::outbox::enqueue_outgoing_to_outbox(
            &store,
            &eml_store,
            &acct,
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["erin@corp.example".into()],
                cc: vec![],
                bcc: vec![],
                subject: "In Flight Crash".into(),
                text_body: "Mid-flight".into(),
                html_body: None,
                in_reply_to: None,
                references: vec![],
                message_id: None,
                attachments: vec![],
            },
            None,
            0,
            true,
        )
        .unwrap();
        assert!(store.claim_outbox_for_sending(&out_sending.id).unwrap());

        let (sending_rec, scheduled_paused) =
            crate::commands::compose_sync::recover_outbox_on_startup_at(
                &store,
                chrono::Utc::now().timestamp(),
            );
        assert_eq!(sending_rec, 1);
        assert_eq!(scheduled_paused, 2);
        assert_eq!(
            store.get_outbox_message(&out_sending.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::Unknown
        );
        assert_eq!(
            store.get_outbox_message(&out1.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::InterruptedScheduled
        );
        assert_eq!(
            store.get_outbox_message(&out2.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::InterruptedScheduled
        );
        assert_eq!(
            store.list_folder_messages(&sent_folder.id, 20, 0).unwrap().len(),
            0,
            "restart recovery must never auto-send leftover scheduled messages"
        );

        let sent_res = crate::commands::compose_sync::retry_outbox_message_inner(
            None,
            &state,
            &out1.id,
        )
        .await
        .expect("explicit user send-now should succeed once");
        assert!(!sent_res.message_id.is_empty());
        assert_eq!(
            store.list_folder_messages(&sent_folder.id, 20, 0).unwrap().len(),
            1
        );
        assert!(
            crate::commands::compose_sync::retry_outbox_message_inner(None, &state, &out1.id)
                .await
                .is_err(),
            "second confirmation for already-sent outbox item must be rejected"
        );
        assert_eq!(
            store.list_folder_messages(&sent_folder.id, 20, 0).unwrap().len(),
            1
        );
        assert_eq!(
            store.get_outbox_message(&out2.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::InterruptedScheduled
        );

        let restored_draft = crate::commands::compose_sync::move_outbox_to_draft_inner(
            None,
            &state,
            out2.id.clone(),
        )
        .await
        .expect("move_outbox_to_draft should restore draft");
        assert_eq!(restored_draft.subject, "Contract Attachment");
        assert_eq!(restored_draft.to_addrs, "carol@corp.example");
        assert_eq!(restored_draft.cc_addrs, "dave@corp.example");
        assert!(restored_draft.text_body.contains("Attached draft."));
        assert_eq!(restored_draft.in_reply_to.as_deref(), Some("<orig@corp.example>"));
        let draft_atts = store.list_draft_attachments(&restored_draft.id).unwrap();
        assert_eq!(draft_atts.len(), 1);
        assert_eq!(draft_atts[0].filename, "terms.txt");
        assert!(store.get_outbox_message(&out2.id).unwrap().is_none());
        assert!(
            crate::commands::compose_sync::retry_outbox_message_inner(None, &state, &out2.id)
                .await
                .is_err()
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn move_outbox_to_draft_is_lossless_atomic_and_crash_recoverable() {
        let root = std::env::temp_dir().join(format!(
            "rustyfox_outbox_draft_lossless_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = make_test_app_state(&root);
        state.demo_mode = true;

        let store = state.db_pool.get().unwrap();
        let eml_store = rustyfox_storage::EmlStore::new(&root).unwrap();
        let acct = rustyfox_core::model::Account {
            id: "acc_lossless".into(),
            kind: rustyfox_core::model::AccountKind::Imap,
            email: "alice@corp.example".into(),
            display_name: "Alice".into(),
            imap_host: "imap.corp.example".into(),
            imap_port: 993,
            imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            smtp_host: "smtp.corp.example".into(),
            smtp_port: 465,
            smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
            username: "alice@corp.example".into(),
            send_imap_id: false,
            auto_append_sent: true,
        };
        store.upsert_account(&acct).unwrap();

        let make_outbox = |email: rustyfox_proto::smtp::OutgoingEmail, draft_id: Option<String>| {
            let row = rustyfox_proto::outbox::enqueue_outgoing_to_outbox(
                &store,
                &eml_store,
                &acct,
                email,
                draft_id,
                0,
                true,
            )
            .unwrap();
            assert_eq!(store.recover_interrupted_scheduled_outbox().unwrap(), 1);
            row
        };

        // Case 1: Missing/unreadable .eml MUST fail, restore status, keep outbox row, and create 0 drafts.
        let out_missing = make_outbox(
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["bob@corp.example".into()],
                cc: vec![],
                bcc: vec![],
                subject: "Missing EML Case".into(),
                text_body: "Important text".into(),
                html_body: None,
                in_reply_to: None,
                references: vec![],
                message_id: None,
                attachments: vec![],
            },
            None,
        );
        assert!(eml_store.delete_outbox_eml(&out_missing.eml_rel_path).unwrap());
        let missing_res = crate::commands::compose_sync::move_outbox_to_draft_inner(
            None,
            &state,
            out_missing.id.clone(),
        )
        .await;
        assert!(missing_res.is_err(), "missing .eml must fail instead of saving empty draft");
        assert_eq!(
            store.get_outbox_message(&out_missing.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::InterruptedScheduled
        );
        assert!(store.list_drafts(None).unwrap().is_empty());
        assert!(store.delete_outbox_message(&out_missing.id).unwrap());

        // Case 2: Existing draft with stale body & stale attachment vs outbox .eml with new Chinese
        // body + Chinese attachment + inline signature logo + quoted inline image.
        let old_draft = rustyfox_core::model::Draft {
            id: "dft_existing_1".into(),
            account_id: acct.id.clone(),
            to_addrs: "bob@corp.example".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "旧草稿标题".into(),
            html_body: "<p>旧正文</p>".into(),
            text_body: "旧正文".into(),
            in_reply_to: None,
            updated_at: 1_700_000_000,
            followup_delay_secs: None,
            followup_remind_at: None,
        };
        store.save_draft(&old_draft).unwrap();
        let old_att_rel = eml_store
            .write_draft_attachment(&old_draft.id, "datt_old", "stale_old.txt", b"old bytes")
            .unwrap();
        store
            .replace_draft_attachments(
                &old_draft.id,
                &[rustyfox_core::model::DraftAttachmentMeta {
                    id: "datt_old".into(),
                    draft_id: old_draft.id.clone(),
                    filename: "stale_old.txt".into(),
                    content_type: "text/plain".into(),
                    size_bytes: 9,
                    staging_rel_path: old_att_rel.clone(),
                    content_id: None,
                    is_inline: false,
                }],
            )
            .unwrap();

        let tiny_png: Vec<u8> = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08,
            0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D,
            0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let html_with_sig_and_quote = concat!(
            "<p>您好，附件为最新季度报价单，请查收。</p>",
            "<div data-rf-signature=\"1\"><table><tr><td><img src=\"cid:sig_logo@rf\" alt=\"Logo\"></td><td>林晨 · 工程部</td></tr></table></div>",
            "<div class=\"rf-quote-wrap\"><blockquote class=\"rf-quote\"><p>原始引用附图：<img src=\"cid:quote_chart@rf\" alt=\"Chart\"></p></blockquote></div>"
        );
        let out_rich = make_outbox(
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["partner@corp.example".into()],
                cc: vec![],
                bcc: vec![],
                subject: "季度报价单与合同附件".into(),
                text_body: "您好，附件为最新季度报价单，请查收。".into(),
                html_body: Some(html_with_sig_and_quote.into()),
                in_reply_to: Some("<thread-root@corp.example>".into()),
                references: vec![],
                message_id: None,
                attachments: vec![
                    rustyfox_proto::smtp::OutgoingAttachment {
                        filename: "sig_logo.png".into(),
                        content_type: "image/png".into(),
                        bytes: tiny_png.clone(),
                        content_id: Some("sig_logo@rf".into()),
                        is_inline: true,
                    },
                    rustyfox_proto::smtp::OutgoingAttachment {
                        filename: "quote_chart.png".into(),
                        content_type: "image/png".into(),
                        bytes: tiny_png.clone(),
                        content_id: Some("quote_chart@rf".into()),
                        is_inline: true,
                    },
                    rustyfox_proto::smtp::OutgoingAttachment {
                        filename: "季度报价单_2026.txt".into(),
                        content_type: "text/plain".into(),
                        bytes: "中文合同明细内容".as_bytes().to_vec(),
                        content_id: None,
                        is_inline: false,
                    },
                ],
            },
            Some(old_draft.id.clone()),
        );

        // Case 2a: Attachment staging failure must leave outbox, .eml, old draft, and old attachment intact.
        let staging_dir = root.join("DraftStaging").join("dft_block_fail");
        std::fs::create_dir_all(staging_dir.parent().unwrap()).unwrap();
        std::fs::write(&staging_dir, b"block dir creation").unwrap();
        let blocked_draft = rustyfox_core::model::Draft {
            id: "dft_block_fail".into(),
            account_id: acct.id.clone(),
            to_addrs: "bob@corp.example".into(),
            cc_addrs: String::new(),
            bcc_addrs: String::new(),
            subject: "受保护旧草稿".into(),
            html_body: "<p>受保护旧正文</p>".into(),
            text_body: "受保护旧正文".into(),
            in_reply_to: None,
            updated_at: 1_700_000_000,
            followup_delay_secs: None,
            followup_remind_at: None,
        };
        store.save_draft(&blocked_draft).unwrap();
        let out_write_fail = make_outbox(
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["bob@corp.example".into()],
                cc: vec![],
                bcc: vec![],
                subject: "Write Fail Case".into(),
                text_body: "Body with attachment".into(),
                html_body: None,
                in_reply_to: None,
                references: vec![],
                message_id: None,
                attachments: vec![rustyfox_proto::smtp::OutgoingAttachment {
                    filename: "报告.txt".into(),
                    content_type: "text/plain".into(),
                    bytes: b"hello".to_vec(),
                    content_id: None,
                    is_inline: false,
                }],
            },
            Some(blocked_draft.id.clone()),
        );
        let write_fail_res = crate::commands::compose_sync::move_outbox_to_draft_inner(
            None,
            &state,
            out_write_fail.id.clone(),
        )
        .await;
        assert!(write_fail_res.is_err(), "attachment write failure must fail and roll back");
        assert_eq!(
            store.get_outbox_message(&out_write_fail.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::InterruptedScheduled
        );
        assert!(eml_store.read_outbox_eml(&out_write_fail.eml_rel_path).is_ok());
        assert_eq!(
            store.get_draft(&blocked_draft.id).unwrap().unwrap().subject,
            "受保护旧草稿",
            "failed restore must not overwrite existing draft"
        );
        assert!(store.delete_outbox_message(&out_write_fail.id).unwrap());

        // Case 2b: Successful restore into existing draft replaces BOTH body AND full attachment set
        // (removing stale_old.txt, keeping inline signature + quote CIDs and Chinese filename).
        let restored = crate::commands::compose_sync::move_outbox_to_draft_inner(
            None,
            &state,
            out_rich.id.clone(),
        )
        .await
        .expect("restore rich outbox into existing draft");
        assert_eq!(restored.id, old_draft.id);
        assert_eq!(restored.subject, "季度报价单与合同附件");
        assert!(restored.text_body.contains("最新季度报价单"));
        assert!(restored.html_body.contains("cid:sig_logo@rf"));
        assert!(restored.html_body.contains("cid:quote_chart@rf"));
        let atts = store.list_draft_attachments(&restored.id).unwrap();
        assert_eq!(atts.len(), 3, "must replace old draft attachments with exact .eml attachment set");
        assert!(!atts.iter().any(|a| a.filename == "stale_old.txt"));
        assert!(atts.iter().any(|a| a.filename == "季度报价单_2026.txt" && !a.is_inline));
        let sig_att = atts
            .iter()
            .find(|a| a.content_id.as_deref() == Some("sig_logo@rf"))
            .expect("signature inline CID preserved");
        assert!(sig_att.is_inline);
        let quote_att = atts
            .iter()
            .find(|a| a.content_id.as_deref() == Some("quote_chart@rf"))
            .expect("quote inline CID preserved");
        assert!(quote_att.is_inline);
        assert!(eml_store.read_draft_attachment(&old_att_rel).is_err());
        assert!(store.get_outbox_message(&out_rich.id).unwrap().is_none());
        assert!(eml_store.read_outbox_eml(&out_rich.eml_rel_path).is_err());

        // Case 3: Crash right after claim_outbox_for_move_to_draft -> startup recovery makes row visible again.
        let out_crash = make_outbox(
            rustyfox_proto::smtp::OutgoingEmail {
                from: format!("Alice <{}>", acct.email),
                to: vec!["crash@corp.example".into()],
                cc: vec![],
                bcc: vec![],
                subject: "崩溃恢复测试".into(),
                text_body: "崩溃前正文".into(),
                html_body: None,
                in_reply_to: None,
                references: vec![],
                message_id: None,
                attachments: vec![],
            },
            None,
        );
        assert_eq!(
            store.claim_outbox_for_move_to_draft(&out_crash.id).unwrap(),
            Some(rustyfox_storage::OutboxStatus::InterruptedScheduled)
        );
        // Simulate process restart right after claim: startup recovery MUST surface it back to InterruptedScheduled.
        let (_sending, paused) = crate::commands::compose_sync::recover_outbox_on_startup_at(
            &store,
            chrono::Utc::now().timestamp(),
        );
        assert_eq!(paused, 1, "claimed move-to-draft row left by crash must recover on startup");
        assert_eq!(
            store.get_outbox_message(&out_crash.id).unwrap().unwrap().status,
            rustyfox_storage::OutboxStatus::InterruptedScheduled
        );
        let after_crash = crate::commands::compose_sync::move_outbox_to_draft_inner(
            None,
            &state,
            out_crash.id.clone(),
        )
        .await
        .expect("retry after crash recovery should succeed");
        assert_eq!(after_crash.subject, "崩溃恢复测试");
        assert!(after_crash.text_body.contains("崩溃前正文"));

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn user_scheduled_move_to_draft_preserves_chinese_attachment_and_inline_signature_and_never_autosends() {
        use rustyfox_core::model::{Account, AccountKind, Draft, Folder, FolderRole, TlsMode};
        use rustyfox_proto::outbox::{OutboxEnqueueOptions, enqueue_outgoing_to_outbox_with_options};
        use rustyfox_proto::smtp::{OutgoingAttachment, OutgoingEmail};
        use rustyfox_storage::{EmlStore, OutboxScheduleKind};

        let root = std::env::temp_dir().join(format!(
            "rf_sched_draft_cn_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = make_test_app_state(&root);
        state.demo_mode = true;

        let store = state.db_pool.get().unwrap();
        let eml_store = EmlStore::new(&root).unwrap();
        let acct = Account {
            id: "acc_cn_sched".into(),
            kind: AccountKind::Imap,
            email: "sender@example.com".into(),
            display_name: "陈明".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "sender@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_cn_sent".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent".into(),
                display_name: "已发送".into(),
                role: FolderRole::Sent,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        store
            .save_draft(&Draft {
                id: "dft_orig_cn".into(),
                account_id: acct.id.clone(),
                to_addrs: "财务部 <finance@example.org>".into(),
                cc_addrs: String::new(),
                bcc_addrs: String::new(),
                subject: "2027年季度预算审批与附件".into(),
                html_body: "<p>请查阅附件</p>".into(),
                text_body: "请查阅附件".into(),
                in_reply_to: None,
                updated_at: 1_800_000_000,
                followup_delay_secs: Some(3 * 86_400),
                followup_remind_at: None,
            })
            .unwrap();

        let due_ts = 1_800_003_600i64;
        let regular_bytes = b"xlsx-chinese-budget-bytes-2027".to_vec();
        let sig_png_bytes = b"\x89PNG\r\n\x1a\nSIG_LOGO_2027".to_vec();
        let scheduled = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "陈明 <sender@example.com>".into(),
                to: vec!["财务部 <finance@example.org>".into()],
                cc: vec![],
                bcc: vec![],
                subject: "2027年季度预算审批与附件".into(),
                text_body: "请查阅季度预算附件".into(),
                html_body: Some(
                    "<p>请查阅季度预算附件</p><div data-rf-signature=\"true\"><img src=\"cid:sig_cn_logo_1\" alt=\"logo\" /></div>".into(),
                ),
                in_reply_to: None,
                references: vec![],
                message_id: None,
                attachments: vec![
                    OutgoingAttachment {
                        filename: "2027年季度预算表.xlsx".into(),
                        content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into(),
                        bytes: regular_bytes.clone(),
                        content_id: None,
                        is_inline: false,
                    },
                    OutgoingAttachment {
                        filename: "company_logo.png".into(),
                        content_type: "image/png".into(),
                        bytes: sig_png_bytes.clone(),
                        content_id: Some("sig_cn_logo_1".into()),
                        is_inline: true,
                    },
                ],
            },
            Some("dft_orig_cn".into()),
            0,
            true,
            &OutboxEnqueueOptions {
                schedule_kind: OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(due_ts),
                followup_delay_secs: Some(3 * 86400),
                followup_remind_at: None,
            },
        )
        .unwrap();

        assert!(store.get_draft("dft_orig_cn").unwrap().is_none());

        let restored = crate::commands::compose_sync::move_outbox_to_draft_inner(
            None,
            &state,
            scheduled.id.clone(),
        )
        .await
        .expect("moving scheduled email to draft must succeed");
        assert_eq!(restored.subject, "2027年季度预算审批与附件");
        assert!(restored.to_addrs.contains("finance@example.org"));
        assert!(restored.html_body.contains("cid:sig_cn_logo_1"));
        assert_eq!(
            restored.followup_delay_secs,
            Some(3 * 86_400),
            "moving scheduled email back to draft must preserve follow-up reminder setting"
        );
        assert_eq!(restored.followup_remind_at, None);

        let atts = store.list_draft_attachments(&restored.id).unwrap();
        assert_eq!(atts.len(), 2, "must preserve both Chinese attachment and inline signature image");
        let regular_att = atts.iter().find(|a| !a.is_inline).expect("regular Chinese attachment");
        assert_eq!(regular_att.filename, "2027年季度预算表.xlsx");
        assert_eq!(
            eml_store
                .read_draft_attachment(&regular_att.staging_rel_path)
                .unwrap(),
            regular_bytes
        );
        let inline_att = atts.iter().find(|a| a.is_inline).expect("inline signature image");
        assert_eq!(inline_att.content_id.as_deref(), Some("sig_cn_logo_1"));
        assert_eq!(
            eml_store
                .read_draft_attachment(&inline_att.staging_rel_path)
                .unwrap(),
            sig_png_bytes
        );

        crate::commands::compose_sync::run_scheduler_and_followup_tick(None, &state, due_ts).await;
        assert!(store.get_outbox_message(&scheduled.id).unwrap().is_none());
        let sent_page = store
            .search_messages_page("", Some(&acct.id), Some("fld_cn_sent"), 20, 0)
            .unwrap();
        assert!(
            sent_page.0.is_empty(),
            "moved-to-draft scheduled email must never auto-send"
        );
        assert!(
            store.list_followup_reminders(Some(&acct.id), None).unwrap().is_empty(),
            "moved-to-draft email must not create follow-up reminder"
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn scheduler_tick_delivers_within_grace_pauses_over_10m_and_notifies_followup_once() {
        use rustyfox_core::model::{Account, AccountKind, Folder, FolderRole, TlsMode};
        use rustyfox_proto::outbox::{OutboxEnqueueOptions, enqueue_outgoing_to_outbox_with_options};
        use rustyfox_proto::smtp::OutgoingEmail;
        use rustyfox_storage::{EmlStore, FollowupStatus, OutboxScheduleKind, OutboxStatus};

        let root = std::env::temp_dir().join(format!(
            "rf_sched_tick_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = make_test_app_state(&root);
        state.demo_mode = true;

        let store = state.db_pool.get().unwrap();
        let eml_store = EmlStore::new(&root).unwrap();
        let acct = Account {
            id: "acc_tick".into(),
            kind: AccountKind::Imap,
            email: "user@example.com".into(),
            display_name: "User".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "user@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_tick_sent".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent".into(),
                display_name: "Sent".into(),
                role: FolderRole::Sent,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        let now_ts = 1_900_010_000i64;
        let within_grace = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "User <user@example.com>".into(),
                to: vec!["bob@example.com".into()],
                subject: "10分钟内照常发送".into(),
                text_body: "ok".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            true,
            &OutboxEnqueueOptions {
                schedule_kind: OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(now_ts - 600),
                followup_delay_secs: Some(3600),
                followup_remind_at: None,
            },
        )
        .unwrap();
        let missed = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "User <user@example.com>".into(),
                to: vec!["bob@example.com".into()],
                subject: "超时超过10分钟转待确认".into(),
                text_body: "missed".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            true,
            &OutboxEnqueueOptions {
                schedule_kind: OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(now_ts - 601),
                followup_delay_secs: Some(3600),
                followup_remind_at: None,
            },
        )
        .unwrap();
        drop(store);

        crate::commands::compose_sync::run_scheduler_and_followup_tick(None, &state, now_ts).await;

        let store = state.db_pool.get().unwrap();
        assert_eq!(
            store.get_outbox_message(&within_grace.id).unwrap().unwrap().status,
            OutboxStatus::SentCopySaved
        );
        let missed_after = store.get_outbox_message(&missed.id).unwrap().unwrap();
        assert_eq!(missed_after.status, OutboxStatus::InterruptedScheduled);
        assert_eq!(missed_after.interrupted_reason, "missed_schedule");

        let flw = store
            .get_followup_by_rfc_id(&acct.id, &within_grace.rfc_message_id)
            .unwrap()
            .expect("sent message should have follow-up");
        assert_eq!(flw.status, FollowupStatus::Pending);
        assert!(
            store
                .get_followup_by_rfc_id(&acct.id, &missed.rfc_message_id)
                .unwrap()
                .is_none()
        );

        let after_due_ts = flw.remind_at + 10;
        drop(store);
        crate::commands::compose_sync::run_scheduler_and_followup_tick(None, &state, after_due_ts)
            .await;
        let store = state.db_pool.get().unwrap();
        let flw_due = store.get_followup_reminder(&flw.id).unwrap().unwrap();
        assert_eq!(flw_due.status, FollowupStatus::Due);
        let first_notified = flw_due.notified_at.expect("notified_at must be stamped");
        drop(store);

        crate::commands::compose_sync::run_scheduler_and_followup_tick(
            None,
            &state,
            after_due_ts + 30,
        )
        .await;
        let store = state.db_pool.get().unwrap();
        let flw_again = store.get_followup_reminder(&flw.id).unwrap().unwrap();
        assert_eq!(flw_again.notified_at, Some(first_notified));

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn startup_recovery_gate_blocks_concurrent_focus_tick_until_recovery_completes() {
        use rustyfox_core::model::{Account, AccountKind, Folder, FolderRole, TlsMode};
        use rustyfox_proto::outbox::{OutboxEnqueueOptions, enqueue_outgoing_to_outbox_with_options};
        use rustyfox_proto::smtp::OutgoingEmail;
        use rustyfox_storage::{EmlStore, OutboxScheduleKind, OutboxStatus};

        let root = std::env::temp_dir().join(format!(
            "rf_startup_gate_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = make_test_app_state(&root);
        state.demo_mode = true;
        // Simulate pre-recovery startup window where recovery has not finished yet.
        state.startup_recovery_tx.send_replace(false);

        let store = state.db_pool.get().unwrap();
        let eml_store = EmlStore::new(&root).unwrap();
        let acct = Account {
            id: "acc_gate".into(),
            kind: AccountKind::Imap,
            email: "user@example.com".into(),
            display_name: "User".into(),
            imap_host: "imap.example.com".into(),
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.example.com".into(),
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            username: "user@example.com".into(),
            send_imap_id: false,
            auto_append_sent: false,
        };
        store.upsert_account(&acct).unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_gate_sent".into(),
                account_id: acct.id.clone(),
                imap_name: "Sent".into(),
                display_name: "Sent".into(),
                role: FolderRole::Sent,
                uid_validity: Some(1),
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        let now_ts = 1_900_020_000i64;
        // A due scheduled row within grace window that MUST NOT be claimed before recovery runs.
        let due_row = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "User <user@example.com>".into(),
                to: vec!["bob@example.com".into()],
                subject: "启动门禁保护测试".into(),
                text_body: "body".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            true,
            &OutboxEnqueueOptions {
                schedule_kind: OutboxScheduleKind::UserScheduled,
                not_before_ts: Some(now_ts - 60),
                followup_delay_secs: None,
                followup_remind_at: None,
            },
        )
        .unwrap();
        // A previously crashed sending row that recovery MUST move to `unknown`.
        let crashed_row = enqueue_outgoing_to_outbox_with_options(
            &store,
            &eml_store,
            &acct,
            OutgoingEmail {
                from: "User <user@example.com>".into(),
                to: vec!["bob@example.com".into()],
                subject: "上次崩溃时发送中".into(),
                text_body: "crashed".into(),
                ..OutgoingEmail::default()
            },
            None,
            0,
            true,
            &OutboxEnqueueOptions::default(),
        )
        .unwrap();
        assert!(store.claim_outbox_for_sending(&crashed_row.id).unwrap());
        drop(store);

        let state = std::sync::Arc::new(state);
        let state_tick = state.clone();
        // Simulate a window-focus tick firing BEFORE startup recovery completes.
        let tick_handle = tokio::spawn(async move {
            crate::commands::compose_sync::run_scheduler_and_followup_tick(None, &state_tick, now_ts)
                .await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert!(
            !tick_handle.is_finished(),
            "focus-triggered scheduler tick must block until startup recovery completes"
        );
        {
            let store = state.db_pool.get().unwrap();
            assert_eq!(
                store.get_outbox_message(&due_row.id).unwrap().unwrap().status,
                OutboxStatus::Scheduled,
                "due row must remain Scheduled while startup recovery is pending"
            );
            // Run startup recovery while tick is gated: only the genuinely crashed row becomes Unknown.
            let (sending_rec, paused) =
                crate::commands::compose_sync::recover_outbox_on_startup_at(&store, now_ts);
            assert_eq!(sending_rec, 1);
            assert_eq!(paused, 0);
            assert_eq!(
                store.get_outbox_message(&crashed_row.id).unwrap().unwrap().status,
                OutboxStatus::Unknown
            );
            assert_eq!(
                store.get_outbox_message(&due_row.id).unwrap().unwrap().status,
                OutboxStatus::Scheduled
            );
        }

        // Release startup recovery latch: blocked tick unblocks and delivers due_row cleanly.
        state.mark_startup_recovery_complete();
        tick_handle.await.unwrap();

        let store = state.db_pool.get().unwrap();
        assert_eq!(
            store.get_outbox_message(&due_row.id).unwrap().unwrap().status,
            OutboxStatus::SentCopySaved,
            "due row must deliver cleanly after recovery latch opens and never be misclassified as Unknown"
        );

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn calendar_invite_card_respects_sync_state_auth_fail_junk_and_superseding() {
        use rustyfox_core::model::{
            Account, AttachmentMeta, Folder, FolderRole, MessageDetail, MessageSyncState,
            SenderAuthStatus,
        };
        use rustyfox_storage::{EmlStore, StorageStore};
        use crate::commands::messages::build_rendered_message_sync;
        use crate::state::CalendarInviteCardState;

        let root = std::env::temp_dir().join(format!("rf_desktop_cal_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = StorageStore::open_file(&root.join("rustyfox.db")).unwrap();
        let eml_store = EmlStore::new(&root).unwrap();

        store
            .upsert_account(&Account::new_local_archive("acc_c", "CalTest"))
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_inbox".into(),
                account_id: "acc_c".into(),
                imap_name: "INBOX".into(),
                display_name: "Inbox".into(),
                role: FolderRole::Inbox,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();
        store
            .upsert_folder(&Folder {
                id: "fld_junk".into(),
                account_id: "acc_c".into(),
                imap_name: "Junk".into(),
                display_name: "Junk".into(),
                role: FolderRole::Junk,
                uid_validity: None,
                last_uid: 0,
                unread_count: 0,
            })
            .unwrap();

        let raw_invite = concat!(
            "From: Alice <alice@example.org>\r\nTo: me@example.org\r\nSubject: Sync\r\n",
            "MIME-Version: 1.0\r\nContent-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n",
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n",
            "UID:desk-1@example.org\r\nSEQUENCE:0\r\nDTSTAMP:20260105T080000Z\r\n",
            "DTSTART:20260110T090000Z\r\nDTEND:20260110T100000Z\r\n",
            "ORGANIZER:mailto:alice@example.org\r\nSUMMARY:Desk Sync\r\n",
            "END:VEVENT\r\nEND:VCALENDAR\r\n"
        )
        .as_bytes();

        // 1. Auth-failed message in Junk -> card renders, BOTH action-block flags true
        let (rel_j, sha_j) = eml_store
            .write_eml("acc_c", "Junk", 1_767_600_000, "m_junk_fail", raw_invite)
            .unwrap();
        let mut d_junk = rustyfox_core::eml::parse_eml_bytes(
            raw_invite,
            rustyfox_core::eml::ParseEmlParams {
                id: "m_junk_fail".into(),
                account_id: "acc_c",
                folder_id: "fld_junk",
                imap_uid: None,
                eml_rel_path: rel_j,
                content_sha256: sha_j,
                is_read: false,
                is_starred: false,
            },
        );
        d_junk.header.sender_auth = SenderAuthStatus::Fail;
        store.insert_message(&d_junk).unwrap();

        let rendered_j = build_rendered_message_sync(&store, Some(&eml_store), "m_junk_fail")
            .unwrap()
            .unwrap();
        match rendered_j.calendar_invite {
            Some(CalendarInviteCardState::Ready {
                event,
                blocked_auth_failed,
                blocked_junk_folder,
            }) => {
                assert_eq!(event.summary, "Desk Sync");
                assert!(blocked_auth_failed);
                assert!(blocked_junk_folder);
            }
            other => panic!("expected Ready card, got {other:?}"),
        }

        // 2. BodyOnly with uncached .ics attachment -> PendingFetch
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m_body_only".into(),
                    account_id: "acc_c".into(),
                    folder_id: "fld_inbox".into(),
                    imap_uid: Some(55),
                    rfc_message_id: None,
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_bo".into(),
                    subject: "BodyOnly Invite".into(),
                    from_name: None,
                    from_addr: "alice@example.org".into(),
                    to_addrs: "me@example.org".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_767_600_100,
                    snippet: String::new(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: true,
                    size_bytes: 1024,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::BodyOnly,
                    sender_auth: SenderAuthStatus::Pass,
                },
                text_body: "See attached invite".into(),
                html_body: None,
                attachments: vec![AttachmentMeta {
                    id: "att_cal".into(),
                    message_id: "m_body_only".into(),
                    filename: "attachment_0.calendar".into(),
                    content_type: "text/calendar".into(),
                    size_bytes: 400,
                    content_id: None,
                    part_index: 0,
                    imap_section: Some("1.3".into()),
                    is_cached: false,
                    is_inline: false,
                }],
            })
            .unwrap();
        let rendered_bo = build_rendered_message_sync(&store, Some(&eml_store), "m_body_only")
            .unwrap()
            .unwrap();
        match rendered_bo.calendar_invite {
            Some(CalendarInviteCardState::PendingFetch { part_index, filename }) => {
                assert_eq!(part_index, 0);
                assert_eq!(filename, "invite.ics");
            }
            other => panic!("expected PendingFetch, got {other:?}"),
        }

        // 3. HeadersOnly with .ics metadata -> None (never shown)
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m_hdr_only".into(),
                    account_id: "acc_c".into(),
                    folder_id: "fld_inbox".into(),
                    imap_uid: Some(56),
                    rfc_message_id: None,
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "thr_ho".into(),
                    subject: "HeadersOnly Invite".into(),
                    from_name: None,
                    from_addr: "alice@example.org".into(),
                    to_addrs: "me@example.org".into(),
                    cc_addrs: String::new(),
                    date_ts: 1_767_600_200,
                    snippet: String::new(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: true,
                    size_bytes: 1024,
                    eml_rel_path: String::new(),
                    content_sha256: String::new(),
                    sync_state: MessageSyncState::HeadersOnly,
                    sender_auth: SenderAuthStatus::Pass,
                },
                text_body: String::new(),
                html_body: None,
                attachments: vec![AttachmentMeta {
                    id: "att_cal_h".into(),
                    message_id: "m_hdr_only".into(),
                    filename: "invite.ics".into(),
                    content_type: "text/calendar".into(),
                    size_bytes: 400,
                    content_id: None,
                    part_index: 0,
                    imap_section: Some("2".into()),
                    is_cached: false,
                    is_inline: false,
                }],
            })
            .unwrap();
        let rendered_ho = build_rendered_message_sync(&store, Some(&eml_store), "m_hdr_only")
            .unwrap()
            .unwrap();
        assert!(rendered_ho.calendar_invite.is_none());

        drop(store);
        let _ = std::fs::remove_dir_all(&root);
    }

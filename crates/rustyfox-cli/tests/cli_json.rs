use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;
use uuid::Uuid;

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rustyfox-cli")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustyfox_cli_test_{name}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_cli(data_dir: &PathBuf, args: &[&str]) -> std::process::Output {
    Command::new(cli_bin())
        .arg("--data-dir")
        .arg(data_dir)
        .args(args)
        .output()
        .expect("spawn rustyfox-cli")
}

#[test]
fn cli_json_envelope_roundtrip_read_import_search_rebuild_and_export() {
    let root = temp_dir("json_ok");
    let data_dir = root.join("data");
    let eml_src = root.join("eml_src");
    let mbox_out = root.join("exported.mbox");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&eml_src).unwrap();

    // Seed two RFC 5322 .eml files (covering both 1-2 char LIKE and 3+ char FTS5 CJK search)
    std::fs::write(
        eml_src.join("invoice.eml"),
        "From: 财务部 <fin@partner.cn>\r\nTo: alice@qq.com\r\nSubject: 2026年增值税发票通知\r\nMessage-ID: <inv1@partner.cn>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=\"utf-8\"\r\n\r\n<p>请核对发票金额</p><script>alert(1)</script>\r\n",
    )
    .unwrap();
    std::fs::write(
        eml_src.join("weekly.eml"),
        "From: Bob <bob@163.com>\r\nTo: alice@qq.com\r\nSubject: Weekly Sync\r\nMessage-ID: <wk1@163.com>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=\"utf-8\"\r\n\r\nQuarterly engineering checkpoint.\r\n",
    )
    .unwrap();

    // 1. add-account --json
    let out = run_cli(
        &data_dir,
        &[
            "--json",
            "add-account",
            "--id",
            "acc1",
            "--email",
            "alice@qq.com",
            "--display-name",
            "Alice",
        ],
    );
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["ok"], true);
    assert_eq!(v["command"], "add-account");
    assert_eq!(v["data"]["id"], "acc1");
    assert_eq!(v["data"]["imap_host"], "imap.qq.com");

    // 2. list-accounts --json & default legacy mode compatibility
    let out_list = run_cli(&data_dir, &["--json", "list-accounts"]);
    assert!(out_list.status.success());
    let v_list: Value = serde_json::from_slice(&out_list.stdout).unwrap();
    assert_eq!(v_list["ok"], true);
    assert_eq!(v_list["command"], "list-accounts");
    assert_eq!(v_list["data"].as_array().unwrap().len(), 1);

    let out_legacy = run_cli(&data_dir, &["list-accounts"]);
    assert!(out_legacy.status.success());
    let v_legacy: Value = serde_json::from_slice(&out_legacy.stdout).unwrap();
    assert!(v_legacy.is_array(), "legacy mode must emit plain JSON array without envelope");

    // 3. import-eml --json
    let out_imp = run_cli(
        &data_dir,
        &[
            "--json",
            "import-eml",
            eml_src.to_str().unwrap(),
            "--archive-name",
            "归档测试",
        ],
    );
    assert!(out_imp.status.success());
    let v_imp: Value = serde_json::from_slice(&out_imp.stdout).unwrap();
    assert_eq!(v_imp["ok"], true);
    assert_eq!(v_imp["command"], "import-eml");
    assert_eq!(v_imp["data"]["imported"], 2);
    let archive_acct_id = v_imp["data"]["account_id"].as_str().unwrap().to_string();

    // 4. list-folders --json
    let out_fld = run_cli(&data_dir, &["--json", "list-folders", "--account-id", &archive_acct_id]);
    assert!(out_fld.status.success());
    let v_fld: Value = serde_json::from_slice(&out_fld.stdout).unwrap();
    assert_eq!(v_fld["ok"], true);
    assert_eq!(v_fld["command"], "list-folders");
    let folder_id = v_fld["data"][0]["id"].as_str().unwrap().to_string();
    assert!(!folder_id.is_empty());

    // 5. CJK dual-path search --json: 2-char LIKE fallback AND 3+ char FTS5 trigram
    for q in ["发票", "增值税"] {
        let out_s = run_cli(&data_dir, &["--json", "search", q]);
        assert!(out_s.status.success());
        let vs: Value = serde_json::from_slice(&out_s.stdout).unwrap();
        assert_eq!(vs["ok"], true);
        assert_eq!(vs["command"], "search");
        assert_eq!(vs["data"].as_array().unwrap().len(), 1, "query {q} should match invoice");
    }

    // 6. get-message --json returns untrusted framing & sanitized HTML when requested
    let out_s = run_cli(&data_dir, &["--json", "search", "发票"]);
    let vs: Value = serde_json::from_slice(&out_s.stdout).unwrap();
    let msg_id = vs["data"][0]["id"].as_str().unwrap().to_string();

    let out_msg = run_cli(
        &data_dir,
        &["--json", "get-message", "--message-id", &msg_id, "--include-html"],
    );
    assert!(out_msg.status.success());
    let v_msg: Value = serde_json::from_slice(&out_msg.stdout).unwrap();
    assert_eq!(v_msg["ok"], true);
    assert_eq!(v_msg["command"], "get-message");
    assert_eq!(v_msg["data"]["untrusted_content"], true);
    assert!(v_msg["data"]["text_body"]
        .as_str()
        .unwrap()
        .contains("<<<BEGIN UNTRUSTED EXTERNAL EMAIL"));
    assert!(!v_msg["data"]["sanitized_html"]
        .as_str()
        .unwrap()
        .contains("<script"));

    // 7. rebuild-index --json & export-mbox --json
    let out_reb = run_cli(&data_dir, &["--json", "rebuild-index"]);
    assert!(out_reb.status.success());
    let v_reb: Value = serde_json::from_slice(&out_reb.stdout).unwrap();
    assert_eq!(v_reb["ok"], true);
    assert_eq!(v_reb["command"], "rebuild-index");
    assert_eq!(v_reb["data"]["imported"], 2);

    let out_fld_after = run_cli(&data_dir, &["--json", "list-folders", "--account-id", &archive_acct_id]);
    assert!(out_fld_after.status.success());
    let v_fld_after: Value = serde_json::from_slice(&out_fld_after.stdout).unwrap();
    let rebuilt_folder_id = v_fld_after["data"][0]["id"].as_str().unwrap().to_string();

    let out_exp = run_cli(
        &data_dir,
        &[
            "--json",
            "export-mbox",
            "--folder-id",
            &rebuilt_folder_id,
            "--out",
            mbox_out.to_str().unwrap(),
        ],
    );
    assert!(out_exp.status.success());
    let v_exp: Value = serde_json::from_slice(&out_exp.stdout).unwrap();
    assert_eq!(v_exp["ok"], true);
    assert_eq!(v_exp["command"], "export-mbox");
    assert_eq!(v_exp["data"]["exported"], 2);
    assert!(mbox_out.is_file());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cli_json_emits_structured_error_envelopes_for_runtime_and_arg_errors() {
    let data_dir = temp_dir("json_err");

    // 1. Runtime error: missing account
    let out = run_cli(
        &data_dir,
        &[
            "--json",
            "list-folders",
            "--account-id",
            "does_not_exist",
        ],
    );
    assert!(!out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["ok"], false);
    assert_eq!(v["command"], "list-folders");
    assert_eq!(v["error"]["code"], "account_not_found");

    // 2. Runtime error: missing message
    let out_msg = run_cli(&data_dir, &["--json", "get-message", "--message-id", "nope"]);
    assert!(!out_msg.status.success());
    let vm: Value = serde_json::from_slice(&out_msg.stdout).unwrap();
    assert_eq!(vm["ok"], false);
    assert_eq!(vm["error"]["code"], "message_not_found");

    // 3. Parse error with --json
    let out_arg = run_cli(&data_dir, &["--json", "unknown-subcommand"]);
    assert_eq!(out_arg.status.code(), Some(2));
    let va: Value = serde_json::from_slice(&out_arg.stdout).unwrap();
    assert_eq!(va["schema_version"], 1);
    assert_eq!(va["ok"], false);
    assert_eq!(va["error"]["code"], "invalid_arguments");

    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn cli_never_modifies_user_scheduled_outbox_and_rebuild_index_preserves_followups() {
    let data_dir = temp_dir("cli_sched_guard");
    let store = rustyfox_storage::StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let eml_store = rustyfox_storage::EmlStore::new(&data_dir).unwrap();

    let acct = rustyfox_core::model::Account {
        id: "acc_cli_guard".into(),
        kind: rustyfox_core::model::AccountKind::Imap,
        email: "owner@example.com".into(),
        display_name: "Owner".into(),
        imap_host: "imap.example.com".into(),
        imap_port: 993,
        imap_tls: rustyfox_core::model::TlsMode::ImplicitTls,
        smtp_host: "smtp.example.com".into(),
        smtp_port: 465,
        smtp_tls: rustyfox_core::model::TlsMode::ImplicitTls,
        username: "owner@example.com".into(),
        send_imap_id: false,
        auto_append_sent: false,
    };
    store.upsert_account(&acct).unwrap();

    let sent_raw = b"From: owner@example.com\r\nTo: peer@example.org\r\nSubject: CLI Rebuild Guard\r\nMessage-ID: <cli-sent-1@example.com>\r\nDate: Sat, 02 Jan 2027 09:00:00 +0000\r\n\r\nBody";
    let (sent_rel, sent_sha) = eml_store
        .write_eml(&acct.id, "Sent", 1_800_000_000, "m_cli_sent_1", sent_raw)
        .unwrap();
    let sent_detail = rustyfox_core::eml::parse_eml_bytes(
        sent_raw,
        rustyfox_core::eml::ParseEmlParams {
            id: "m_cli_sent_1".into(),
            account_id: &acct.id,
            folder_id: "fld_cli_sent",
            imap_uid: None,
            eml_rel_path: sent_rel,
            content_sha256: sent_sha,
            is_read: true,
            is_starred: false,
        },
    );
    store
        .upsert_folder(&rustyfox_core::model::Folder {
            id: "fld_cli_sent".into(),
            account_id: acct.id.clone(),
            imap_name: "Sent".into(),
            display_name: "Sent".into(),
            role: rustyfox_core::model::FolderRole::Sent,
            uid_validity: Some(1),
            last_uid: 0,
            unread_count: 0,
        })
        .unwrap();
    store.insert_message(&sent_detail).unwrap();

    let past_due = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 60;
    let (out_rel, out_sha) = eml_store
        .write_outbox_eml(&acct.id, "ob_cli_sched", sent_raw)
        .unwrap();
    store
        .enqueue_outbox_message(&rustyfox_storage::NewOutboxMessage {
            id: "ob_cli_sched".into(),
            account_id: acct.id.clone(),
            rfc_message_id: "<cli-sched-1@example.com>".into(),
            subject: "CLI 定时邮件隔离测试".into(),
            to_addrs: "[\"peer@example.org\"]".into(),
            cc_addrs: "[]".into(),
            bcc_addrs: "[]".into(),
            eml_rel_path: out_rel,
            content_sha256: out_sha,
            not_before: past_due,
            draft_id: None,
            sent_folder_imap: Some("Sent".into()),
            schedule_kind: rustyfox_storage::OutboxScheduleKind::UserScheduled,
            followup_delay_secs: Some(3 * 86400),
            followup_remind_at: None,
        })
        .unwrap();
    let flw = store
        .upsert_followup_reminder_at(
            &rustyfox_storage::UpsertFollowupInput {
                account_id: acct.id.clone(),
                rfc_message_id: "<cli-sent-1@example.com>".into(),
                message_id: Some("m_cli_sent_1".into()),
                subject: "CLI Rebuild Guard".into(),
                to_addrs: "peer@example.org".into(),
                sent_at: 1_800_000_000,
                remind_at: 1_800_259_200,
            },
            1_800_000_000,
        )
        .unwrap();
    drop(store);

    let out = run_cli(&data_dir, &["--json", "rebuild-index"]);
    assert!(out.status.success(), "rebuild-index failed: {:?}", String::from_utf8_lossy(&out.stderr));

    let store2 = rustyfox_storage::StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
    let sched_after = store2.get_outbox_message("ob_cli_sched").unwrap().unwrap();
    assert_eq!(sched_after.status, rustyfox_storage::OutboxStatus::Scheduled);
    assert_eq!(sched_after.attempts, 0);
    assert_eq!(sched_after.not_before, past_due);

    let flw_after = store2.get_followup_reminder(&flw.id).unwrap().unwrap();
    assert_eq!(flw_after.status, rustyfox_storage::FollowupStatus::Pending);
    assert!(
        store2
            .resolve_followup_message_location(&flw_after)
            .unwrap()
            .is_some(),
        "follow-up reminder must still resolve its message after CLI rebuild-index"
    );

    drop(store2);
    let _ = std::fs::remove_dir_all(&data_dir);
}

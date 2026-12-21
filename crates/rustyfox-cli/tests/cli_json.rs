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

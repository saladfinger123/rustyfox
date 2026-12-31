//! Real-process end-to-end tests for `rustyfox-mcp.exe` (A1 data_dir resolution & no-create guard).
//!
//! All tests use isolated temporary directories, isolated `mcp_policy.toml`, explicit dummy tokens,
//! and never connect to port 47291 or touch real user directories or Windows Credential Manager.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use rustyfox_core::model::{Account, FolderRole};
use rustyfox_mcp_core::{McpPolicy, save_policy};
use rustyfox_storage::{EmlStore, LEGACY_DATA_DIR_NAME, NEW_DATA_DIR_NAME, StorageStore};
use serde_json::{Value, json};
use uuid::Uuid;

const DUMMY_TOKEN: &str = "rf_test_e2e_token_0123456789abcdef0123456789abcdef";

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustyfox_mcp_e2e_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_isolated_policy(dir: &Path, http_bind: &str, http_enabled: bool) -> PathBuf {
    let path = dir.join("mcp_policy.toml");
    let mut pol = McpPolicy::default();
    pol.server.http_bind = http_bind.to_string();
    pol.server.http_enabled = http_enabled;
    save_policy(&path, &pol).unwrap();
    path
}

fn seed_account(dir: &Path, account_id: &str, name: &str) {
    let _eml = EmlStore::new(dir).unwrap();
    let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
    store
        .upsert_account(&Account::new_local_archive(account_id, name))
        .unwrap();
    let _ = store
        .get_or_create_folder(account_id, "INBOX", FolderRole::Inbox)
        .unwrap();
}

fn run_mcp_single_request(
    local_appdata: &Path,
    policy_path: &Path,
    data_dir_override: Option<&Path>,
    req: &Value,
) -> (Value, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rustyfox-mcp"));
    cmd.env("LOCALAPPDATA", local_appdata)
        .env("RUSTYFOX_MCP_POLICY", policy_path)
        .env("RUSTYFOX_MCP_TOKEN", DUMMY_TOKEN)
        .env("RUSTYFOX_MCP_STANDALONE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = data_dir_override {
        cmd.env("RUSTYFOX_DATA_DIR", d);
    } else {
        cmd.env_remove("RUSTYFOX_DATA_DIR");
    }

    let mut child = cmd.spawn().expect("spawn rustyfox-mcp");
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
    }

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();

    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let resp: Value = serde_json::from_str(line.trim())
        .unwrap_or_else(|e| panic!("invalid JSON stdout ({e}): line={line:?}, stderr={stderr:?}"));
    (resp, stderr)
}

#[test]
fn e2e_a1_standalone_process_never_creates_empty_db_or_dirs() {
    let root = temp_root("a1_nocreate");
    let local_appdata = root.join("LocalAppData");
    std::fs::create_dir_all(&local_appdata).unwrap();
    let policy_path = write_isolated_policy(&root, "127.0.0.1:1", false);

    let (resp, _stderr) = run_mcp_single_request(
        &local_appdata,
        &policy_path,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );

    assert_eq!(resp["result"]["isError"], true);
    let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(text.contains("not found"), "expected clear missing-db error, got: {text}");
    assert!(!local_appdata.join(NEW_DATA_DIR_NAME).exists());
    assert!(!local_appdata.join(LEGACY_DATA_DIR_NAME).exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn e2e_a1_standalone_process_recovers_from_empty_legacy_shell_and_preserves_legacy_users() {
    let root = temp_root("a1_recovery");
    let local_appdata = root.join("LocalAppData");
    std::fs::create_dir_all(&local_appdata).unwrap();
    let policy_path = write_isolated_policy(&root, "127.0.0.1:1", false);

    // 1. Real data in dev.rustyfox.mail + accidental empty shell in legacy RustyFox
    let new_dir = local_appdata.join(NEW_DATA_DIR_NAME);
    let legacy_dir = local_appdata.join(LEGACY_DATA_DIR_NAME);
    seed_account(&new_dir, "acc_new_real", "New Real Mailbox");
    let _ = EmlStore::new(&legacy_dir).unwrap();
    let _empty_shell = StorageStore::open_file(&legacy_dir.join("rustyfox.db")).unwrap();
    drop(_empty_shell);

    let (resp, stderr) = run_mcp_single_request(
        &local_appdata,
        &policy_path,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );
    assert_eq!(resp["result"]["isError"], false, "resp={resp}");
    let payload: Value =
        serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(payload["accounts"][0]["id"], "acc_new_real");
    assert!(stderr.contains("empty legacy shell"), "expected diagnostic warning on stderr: {stderr}");
    // Must not delete legacy shell
    assert!(legacy_dir.join("rustyfox.db").is_file());

    // 2. Old user with real data only in legacy RustyFox
    let root2 = temp_root("a1_legacy");
    let local2 = root2.join("LocalAppData");
    std::fs::create_dir_all(&local2).unwrap();
    let policy2 = write_isolated_policy(&root2, "127.0.0.1:1", false);
    seed_account(&local2.join(LEGACY_DATA_DIR_NAME), "acc_legacy_real", "Legacy Real Mailbox");

    let (resp2, _stderr2) = run_mcp_single_request(
        &local2,
        &policy2,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );
    assert_eq!(resp2["result"]["isError"], false, "resp2={resp2}");
    let payload2: Value =
        serde_json::from_str(resp2["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload2["accounts"][0]["id"], "acc_legacy_real");

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&root2);
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_b4_real_process_auto_reconnects_and_falls_back_safely() {
    use rustyfox_mcp_core::{McpContext, WritePermission, spawn_embedded_http_server};
    use std::time::Duration;

    let root = temp_root("b4_reconnect");
    let data_dir = root.join("data");
    seed_account(&data_dir, "acc_b4", "B4 Mailbox");

    // Pick a free ephemeral loopback port (never 47291!) and immediately release it so
    // the desktop server is NOT running when rustyfox-mcp.exe launches.
    let probe_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let bind_addr = probe_listener.local_addr().unwrap().to_string();
    drop(probe_listener);

    let policy_path = root.join("mcp_policy.toml");
    let mut pol = McpPolicy::default();
    pol.server.http_bind = bind_addr.clone();
    pol.server.http_enabled = true;
    pol.server.require_bearer_token = true;
    pol.permissions.allow_send = WritePermission::Ask;
    save_policy(&policy_path, &pol).unwrap();

    // 1. Spawn real rustyfox-mcp.exe BEFORE Desktop HTTP is running
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustyfox-mcp"))
        .env("RUSTYFOX_DATA_DIR", &data_dir)
        .env("RUSTYFOX_MCP_POLICY", &policy_path)
        .env("RUSTYFOX_MCP_TOKEN", DUMMY_TOKEN)
        .env("RUSTYFOX_MCP_RECONNECT_INTERVAL_MS", "25")
        .env_remove("RUSTYFOX_MCP_STANDALONE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rustyfox-mcp");

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    let send_and_read = |stdin: &mut std::process::ChildStdin,
                         reader: &mut BufReader<std::process::ChildStdout>,
                         req: &Value|
     -> Value {
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(line.trim())
            .unwrap_or_else(|e| panic!("invalid JSON line ({e}): {line:?}"))
    };

    // 2. Initialize + read while Desktop is OFF -> executes locally via stdio standalone
    let init_resp = send_and_read(
        &mut stdin,
        &mut reader,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "b4-e2e", "version": "1.0" }
            }
        }),
    );
    assert_eq!(init_resp["result"]["protocolVersion"], "2025-11-25");
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} })
    )
    .unwrap();
    stdin.flush().unwrap();

    let r1 = send_and_read(
        &mut stdin,
        &mut reader,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );
    assert_eq!(r1["result"]["isError"], false);
    assert_eq!(r1["result"]["structuredContent"]["accounts"][0]["id"], "acc_b4");
    {
        let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
        let logs = store.list_mcp_audit_log(10).unwrap();
        assert_eq!(logs[0].transport, "stdio", "initial read must run locally");
    }

    // 3. Start embedded Desktop HTTP server AFTER AI client connected
    let http_ctx = McpContext::new(data_dir.clone(), policy_path.clone(), "http");
    let srv1 = spawn_embedded_http_server(http_ctx.clone(), &bind_addr, DUMMY_TOKEN.into())
        .await
        .expect("start desktop http 1");
    tokio::time::sleep(Duration::from_millis(45)).await;

    // 4. Next tool call auto-upgrades to Desktop HTTP proxy
    let r2 = send_and_read(
        &mut stdin,
        &mut reader,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );
    assert_eq!(r2["result"]["isError"], false);
    assert_eq!(r2["result"]["structuredContent"]["accounts"][0]["id"], "acc_b4");
    {
        let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
        let logs = store.list_mcp_audit_log(10).unwrap();
        assert_eq!(logs[0].transport, "http", "must auto-upgrade to desktop http");
    }

    // 5. Desktop closes mid-session
    srv1.abort();
    tokio::time::sleep(Duration::from_millis(60)).await;

    // 6. Send tool MUST refuse local fallback on Desktop disconnect (-32003)
    let send_fail = send_and_read(
        &mut stdin,
        &mut reader,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "send_email",
                "arguments": {
                    "account_id": "acc_b4",
                    "to": ["bob@example.test"],
                    "subject": "No fallback",
                    "text_body": "Must not fall back"
                }
            }
        }),
    );
    assert_eq!(send_fail["error"]["code"], -32003, "send must refuse local fallback: {send_fail}");

    // 7. Read-only tool seamlessly degrades back to local SQLite
    let r3 = send_and_read(
        &mut stdin,
        &mut reader,
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );
    assert_eq!(r3["result"]["isError"], false);
    {
        let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
        let logs = store.list_mcp_audit_log(10).unwrap();
        assert_eq!(logs[0].transport, "stdio", "read-only call must fall back locally");
    }

    // 8. Desktop reopens -> rustyfox-mcp auto-reconnects back to Desktop HTTP
    let srv2 = spawn_embedded_http_server(http_ctx, &bind_addr, DUMMY_TOKEN.into())
        .await
        .expect("start desktop http 2");
    tokio::time::sleep(Duration::from_millis(45)).await;

    let r4 = send_and_read(
        &mut stdin,
        &mut reader,
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }),
    );
    assert_eq!(r4["result"]["isError"], false);
    {
        let store = StorageStore::open_file(&data_dir.join("rustyfox.db")).unwrap();
        let logs = store.list_mcp_audit_log(10).unwrap();
        assert_eq!(logs[0].transport, "http", "must auto-reconnect after desktop reopens");
    }

    drop(stdin);
    let _ = child.wait();
    srv2.abort();
    let _ = std::fs::remove_dir_all(&root);
}

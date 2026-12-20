#![forbid(unsafe_code)]

use std::{path::PathBuf, time::Duration};

use rustyfox_mcp_core::{
    McpContext, generate_health_nonce, handle_jsonrpc_line, policy::default_policy_path,
    validate_bearer_token, verify_health_hmac,
};
use rustyfox_storage::{SecretStore, WindowsCredentialStore};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};

fn default_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("RUSTYFOX_DATA_DIR")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("RustyFox");
    }
    PathBuf::from(".rustyfox-data")
}

fn resolve_stdio_bearer_token(env_tok: Option<&str>, cred_tok: Option<String>) -> Option<String> {
    if let Some(raw) = env_tok
        && !raw.trim().is_empty()
    {
        match validate_bearer_token(raw) {
            Ok(()) => return Some(raw.to_string()),
            Err(err) => {
                eprintln!("[rustyfox-mcp] ignoring invalid RUSTYFOX_MCP_TOKEN: {err}");
            }
        }
    }
    cred_tok.filter(|t| !t.trim().is_empty())
}

fn load_bearer_token() -> Option<String> {
    let env_tok = std::env::var("RUSTYFOX_MCP_TOKEN").ok();
    let cred_tok = WindowsCredentialStore.get("mcp:bearer_token").ok();
    resolve_stdio_bearer_token(env_tok.as_deref(), cred_tok)
}

/// Probe `127.0.0.1:<port>/health` with an HMAC-SHA256 nonce challenge to verify
/// the endpoint belongs to the legitimate RustyFox desktop instance holding the Bearer token.
async fn probe_desktop_http(addr: &str, token: Option<&str>, require_auth: bool) -> bool {
    let tok = match token.filter(|t| !t.is_empty()) {
        Some(t) => Some(t),
        None if require_auth => return false,
        None => None,
    };
    let Ok(Ok(mut stream)) = timeout(Duration::from_millis(200), TcpStream::connect(addr)).await
    else {
        return false;
    };
    let nonce = generate_health_nonce();
    let req = format!(
        "GET /health HTTP/1.1\r\nHost: {addr}\r\nX-RustyFox-Nonce: {nonce}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).await.is_err() {
        return false;
    }
    let mut buf = Vec::new();
    if timeout(Duration::from_millis(300), stream.read_to_end(&mut buf))
        .await
        .is_err()
    {
        return false;
    }
    let Some(sep) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&buf[..sep]);
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    if status != 200 {
        return false;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&buf[sep + 4..]) else {
        return false;
    };
    if body.get("server").and_then(Value::as_str) != Some("rustyfox-mcp") {
        return false;
    }
    if require_auth {
        let Some(expected_tok) = tok else {
            return false;
        };
        let Some(hmac_hex) = body.get("nonce_hmac").and_then(Value::as_str) else {
            return false;
        };
        return verify_health_hmac(expected_tok, &nonce, hmac_hex);
    }
    true
}

#[derive(Debug)]
enum ProxyOutcome {
    Response(String),
    AcceptedNoBody,
    HttpError { status: u16, body: String },
    ConnectFailed(String),
    IoOrTimeoutAfterSend(String),
}

/// Forward one JSON-RPC line over localhost HTTP/1.1 to the running desktop embedded MCP server.
async fn forward_to_desktop_http(
    addr: &str,
    token: Option<&str>,
    line: &str,
    read_timeout: Duration,
) -> ProxyOutcome {
    let mut stream = match timeout(Duration::from_secs(2), TcpStream::connect(addr)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return ProxyOutcome::ConnectFailed(e.to_string()),
        Err(_) => return ProxyOutcome::ConnectFailed("connect timeout".to_string()),
    };
    let body = line.as_bytes();
    let auth_header = match token {
        Some(t) if !t.is_empty() => format!("Authorization: Bearer {t}\r\n"),
        _ => String::new(),
    };
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n{auth_header}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    if let Err(e) = stream.write_all(req.as_bytes()).await {
        return ProxyOutcome::ConnectFailed(e.to_string());
    }
    if let Err(e) = stream.write_all(body).await {
        return ProxyOutcome::IoOrTimeoutAfterSend(e.to_string());
    }
    if let Err(e) = stream.flush().await {
        return ProxyOutcome::IoOrTimeoutAfterSend(e.to_string());
    }

    let mut resp = Vec::new();
    match timeout(read_timeout, stream.read_to_end(&mut resp)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => return ProxyOutcome::IoOrTimeoutAfterSend(e.to_string()),
        Err(_) => return ProxyOutcome::IoOrTimeoutAfterSend("upstream response timeout".to_string()),
    }
    let Some(sep) = resp.windows(4).position(|w| w == b"\r\n\r\n") else {
        return ProxyOutcome::IoOrTimeoutAfterSend("malformed HTTP response".to_string());
    };
    let head = String::from_utf8_lossy(&resp[..sep]);
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    let body_text = String::from_utf8_lossy(&resp[sep + 4..]).trim().to_string();

    if status == 202 {
        return ProxyOutcome::AcceptedNoBody;
    }
    if status == 200 {
        if body_text.is_empty() {
            return ProxyOutcome::HttpError {
                status,
                body: "empty response body".to_string(),
            };
        }
        return ProxyOutcome::Response(body_text);
    }
    ProxyOutcome::HttpError {
        status,
        body: body_text,
    }
}

fn jsonrpc_error(id: Value, code: i32, message: impl Into<String>) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
    })
    .to_string()
}

fn is_send_tool(req: &Value) -> bool {
    if req.get("method").and_then(Value::as_str) != Some("tools/call") {
        return false;
    }
    matches!(
        req.get("params")
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str),
        Some("send_email" | "reply_email" | "forward_email")
    )
}

async fn process_stdio_line(
    ctx: &McpContext,
    use_proxy: bool,
    desktop_addr: &str,
    bearer_token: Option<&str>,
    require_auth: bool,
    trimmed: &str,
) -> Option<String> {
    if trimmed.is_empty() {
        return None;
    }
    let req: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => return Some(jsonrpc_error(Value::Null, -32700, format!("Parse error: {e}"))),
    };
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or_default();
    let is_notification = id.is_none() && method.starts_with("notifications/");
    let id_val = id.unwrap_or(Value::Null);

    if !use_proxy {
        return handle_jsonrpc_line(ctx, trimmed).await;
    }

    match forward_to_desktop_http(desktop_addr, bearer_token, trimmed, Duration::from_secs(30)).await {
        ProxyOutcome::Response(resp) => Some(resp),
        ProxyOutcome::AcceptedNoBody => None,
        ProxyOutcome::HttpError { status, body } => {
            if is_notification {
                None
            } else {
                Some(jsonrpc_error(
                    id_val,
                    -32002,
                    format!("Desktop MCP proxy HTTP {status}: {body}"),
                ))
            }
        }
        ProxyOutcome::IoOrTimeoutAfterSend(err) => {
            if is_notification {
                None
            } else {
                Some(jsonrpc_error(
                    id_val,
                    -32003,
                    format!("Desktop MCP proxy failed after request dispatch (not retrying): {err}"),
                ))
            }
        }
        ProxyOutcome::ConnectFailed(err) => {
            // Never fall back to local execution for send tools, to avoid duplicate emails.
            if is_send_tool(&req) {
                if is_notification {
                    None
                } else {
                    Some(jsonrpc_error(
                        id_val,
                        -32003,
                        format!("Desktop MCP proxy unreachable for send tool (refusing local fallback): {err}"),
                    ))
                }
            } else if !probe_desktop_http(desktop_addr, bearer_token, require_auth).await {
                handle_jsonrpc_line(ctx, trimmed).await
            } else if is_notification {
                None
            } else {
                Some(jsonrpc_error(
                    id_val,
                    -32003,
                    format!("Desktop MCP proxy connection failed: {err}"),
                ))
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = default_data_dir();
    let policy_path = default_policy_path();
    let standalone_only = std::env::var("RUSTYFOX_MCP_STANDALONE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let ctx = McpContext {
        data_dir,
        policy_path,
        transport_name: "stdio".to_string(),
        test_password_override: std::env::var("RUSTYFOX_TEST_PASSWORD").ok(),
    };

    let policy = ctx.load_policy();
    let desktop_addr = policy.server.http_bind.clone();
    let require_auth = policy.server.require_bearer_token;
    let bearer_token = load_bearer_token();

    // Desktop-first proxy detection on startup; authenticated via HMAC nonce challenge.
    let use_proxy =
        !standalone_only && probe_desktop_http(&desktop_addr, bearer_token.as_deref(), require_auth).await;

    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some(resp) = process_stdio_line(
            &ctx,
            use_proxy,
            &desktop_addr,
            bearer_token.as_deref(),
            require_auth,
            trimmed,
        )
        .await
        {
            stdout.write_all(resp.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_mcp_core::{McpPolicy, policy::save_policy, spawn_embedded_http_server};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn stdio_proxy_detects_and_forwards_to_embedded_desktop_http() {
        let dir = std::env::temp_dir().join(format!("rustyfox_proxy_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = McpContext {
            data_dir: dir.clone(),
            policy_path: dir.join("mcp_policy.toml"),
            transport_name: "http".into(),
            test_password_override: None,
        };
        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", "proxy-tok-123".into())
            .await
            .unwrap();
        let addr = handle.bind_addr.to_string();

        assert!(probe_desktop_http(&addr, Some("proxy-tok-123"), true).await);
        let req = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}"#;
        let outcome =
            forward_to_desktop_http(&addr, Some("proxy-tok-123"), req, Duration::from_secs(5)).await;
        match outcome {
            ProxyOutcome::Response(resp) => {
                assert!(resp.contains("search_messages"));
                assert!(!resp.contains("update_policy"));
            }
            other => panic!("expected ProxyOutcome::Response, got {other:?}"),
        }

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn probe_rejects_spoofed_health_listener_without_valid_hmac() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let task = tokio::spawn(async move {
            if let Ok((mut s, _)) = listener.accept().await {
                let mut tmp = [0u8; 512];
                let _ = s.read(&mut tmp).await;
                let body = r#"{"status":"ok","server":"rustyfox-mcp","mode":"RO"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });

        assert!(!probe_desktop_http(&addr, Some("real-secret"), true).await);
        task.abort();
    }

    #[tokio::test]
    async fn proxy_returns_jsonrpc_error_on_http_error_and_never_falls_back_on_send() {
        let dir = std::env::temp_dir().join(format!("rustyfox_proxy_err_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let policy_path = dir.join("mcp_policy.toml");
        let mut policy = McpPolicy::default();
        policy.permissions.allow_send = true;
        save_policy(&policy_path, &policy).unwrap();

        let ctx = McpContext {
            data_dir: dir.clone(),
            policy_path,
            transport_name: "stdio".into(),
            test_password_override: Some("pw".into()),
        };

        // 1. Live server returns 401 when token is wrong -> returns JSON-RPC error with matching id
        let handle = spawn_embedded_http_server(ctx.clone(), "127.0.0.1:0", "real-tok".into())
            .await
            .unwrap();
        let addr = handle.bind_addr.to_string();
        let resp_401 = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some("wrong-tok"),
            true,
            r#"{"jsonrpc":"2.0","id":42,"method":"tools/list","params":{}}"#,
        )
        .await
        .expect("error response");
        let v: Value = serde_json::from_str(&resp_401).unwrap();
        assert_eq!(v["id"], 42);
        assert_eq!(v["error"]["code"], -32002);
        handle.abort();

        // 2. Dead proxy for send_email must NOT fall back to local send/DB audit
        let send_resp = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some("real-tok"),
            true,
            r#"{"jsonrpc":"2.0","id":"send-9","method":"tools/call","params":{"name":"send_email","arguments":{"account_id":"acc1","to":["bob@163.com"],"subject":"s","text_body":"b"}}}"#,
        )
        .await
        .expect("send error response");
        let sv: Value = serde_json::from_str(&send_resp).unwrap();
        assert_eq!(sv["id"], "send-9");
        assert_eq!(sv["error"]["code"], -32003);
        let (store, _) = ctx.open_stores().unwrap();
        assert!(store.list_mcp_audit_log(10).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_short_env_bearer_token_and_falls_back_to_credential_store() {
        let cred = Some("c".repeat(40));
        assert_eq!(
            resolve_stdio_bearer_token(Some("too-short"), cred.clone()),
            cred
        );
        let valid_env = "e".repeat(32);
        assert_eq!(
            resolve_stdio_bearer_token(Some(&valid_env), Some("c".repeat(40))),
            Some(valid_env)
        );
    }
}

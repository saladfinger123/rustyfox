#![forbid(unsafe_code)]

use std::{path::PathBuf, time::Duration};

use rustyfox_mcp_core::{
    McpContext, handle_jsonrpc_line, policy::default_policy_path,
};
use rustyfox_storage::{SecretStore, WindowsCredentialStore};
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

fn load_bearer_token() -> Option<String> {
    if let Ok(env_tok) = std::env::var("RUSTYFOX_MCP_TOKEN")
        && !env_tok.trim().is_empty()
    {
        return Some(env_tok);
    }
    WindowsCredentialStore.get("mcp:bearer_token").ok()
}

/// Probe `127.0.0.1:<port>/health` with a short timeout to detect a live RustyFox desktop app.
async fn probe_desktop_http(addr: &str) -> bool {
    let Ok(Ok(mut stream)) = timeout(Duration::from_millis(200), TcpStream::connect(addr)).await
    else {
        return false;
    };
    let req = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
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
    let text = String::from_utf8_lossy(&buf);
    text.starts_with("HTTP/1.1 200") && text.contains("rustyfox-mcp")
}

/// Forward one JSON-RPC line over localhost HTTP/1.1 to the running desktop embedded MCP server.
async fn forward_to_desktop_http(addr: &str, token: Option<&str>, line: &str) -> Option<String> {
    let mut stream = timeout(Duration::from_secs(2), TcpStream::connect(addr))
        .await
        .ok()?
        .ok()?;
    let body = line.as_bytes();
    let auth_header = match token {
        Some(t) if !t.is_empty() => format!("Authorization: Bearer {t}\r\n"),
        _ => String::new(),
    };
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n{auth_header}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(req.as_bytes()).await.ok()?;
    stream.write_all(body).await.ok()?;
    stream.flush().await.ok()?;

    let mut resp = Vec::new();
    timeout(Duration::from_secs(30), stream.read_to_end(&mut resp))
        .await
        .ok()?
        .ok()?;
    let sep = resp.windows(4).position(|w| w == b"\r\n\r\n")?;
    let status_line = String::from_utf8_lossy(&resp[..sep]);
    if status_line.starts_with("HTTP/1.1 202") {
        return None;
    }
    let body_bytes = &resp[sep + 4..];
    let text = String::from_utf8_lossy(body_bytes).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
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
    let bearer_token = load_bearer_token();

    // Desktop-first proxy detection on startup; seamlessly falls back to standalone SQLite WAL mode.
    let use_proxy = !standalone_only && probe_desktop_http(&desktop_addr).await;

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

        let response = if use_proxy {
            match forward_to_desktop_http(&desktop_addr, bearer_token.as_deref(), trimmed).await {
                Some(resp) => Some(resp),
                None => {
                    // If desktop exited mid-session, fall back to direct SQLite WAL handling
                    if !probe_desktop_http(&desktop_addr).await {
                        handle_jsonrpc_line(&ctx, trimmed).await
                    } else {
                        None
                    }
                }
            }
        } else {
            handle_jsonrpc_line(&ctx, trimmed).await
        };

        if let Some(resp) = response {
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
    use rustyfox_mcp_core::spawn_embedded_http_server;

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

        assert!(probe_desktop_http(&addr).await);
        let req = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}"#;
        let resp = forward_to_desktop_http(&addr, Some("proxy-tok-123"), req)
            .await
            .expect("proxy response");
        assert!(resp.contains("search_messages"));
        assert!(!resp.contains("update_policy"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

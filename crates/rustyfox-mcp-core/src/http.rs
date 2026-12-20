use std::net::SocketAddr;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, task::JoinHandle};

use crate::router::{McpContext, handle_jsonrpc_value};

#[derive(Clone)]
struct HttpState {
    ctx: McpContext,
    bearer_token: String,
}

pub struct HttpServerHandle {
    pub bind_addr: SocketAddr,
    task: JoinHandle<()>,
}

impl HttpServerHandle {
    pub fn abort(self) {
        self.task.abort();
    }
}

/// Spawn the localhost-only Streamable HTTP MCP server (`POST /mcp`, `GET /health`).
/// Rejects any non-loopback bind address to prevent accidental network exposure.
pub async fn spawn_embedded_http_server(
    ctx: McpContext,
    bind: &str,
    bearer_token: String,
) -> Result<HttpServerHandle, std::io::Error> {
    let addr: SocketAddr = bind.parse().map_err(|e| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("invalid bind {bind}: {e}"))
    })?;
    if !addr.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("MCP HTTP server must bind to loopback only, got {addr}"),
        ));
    }

    let listener = TcpListener::bind(addr).await?;
    let actual_addr = listener.local_addr()?;
    let state = HttpState { ctx, bearer_token };
    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/mcp", post(mcp_handler))
        .with_state(state);

    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(HttpServerHandle {
        bind_addr: actual_addr,
        task,
    })
}

async fn health_handler(State(state): State<HttpState>) -> Json<Value> {
    let policy = state.ctx.load_policy();
    Json(json!({
        "status": "ok",
        "server": "rustyfox-mcp",
        "mode": policy.mode_badge()
    }))
}

async fn mcp_handler(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let policy = state.ctx.load_policy();
    if !policy.server.http_enabled {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "MCP HTTP server disabled by policy" })),
        );
    }
    if policy.server.require_bearer_token {
        let provided = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .unwrap_or("");
        if !constant_time_eq(provided.as_bytes(), state.bearer_token.as_bytes()) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid or missing Bearer token" })),
            );
        }
    }

    match handle_jsonrpc_value(&state.ctx, payload).await {
        Some(resp) => (StatusCode::OK, Json(resp)),
        None => (StatusCode::ACCEPTED, Json(json!({}))),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::model::{Account, AccountKind, Folder, FolderRole, MessageDetail, MessageHeader, TlsMode};
    use rustyfox_storage::StorageStore;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    async fn http_raw(addr: SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).to_string()
    }

    #[tokio::test]
    async fn embedded_http_rejects_non_loopback_and_enforces_bearer_token() {
        let dir = std::env::temp_dir().join(format!("rustyfox_http_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = StorageStore::open_file(&dir.join("rustyfox.db")).unwrap();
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
        store
            .upsert_folder(&Folder {
                id: "f1".into(),
                account_id: "acc1".into(),
                imap_name: "INBOX".into(),
                display_name: "收件箱".into(),
                role: FolderRole::Inbox,
                uid_validity: Some(1),
                last_uid: 1,
                unread_count: 1,
            })
            .unwrap();
        store
            .insert_message(&MessageDetail {
                header: MessageHeader {
                    id: "m1".into(),
                    account_id: "acc1".into(),
                    folder_id: "f1".into(),
                    imap_uid: Some(1),
                    rfc_message_id: Some("<m1@qq.com>".into()),
                    in_reply_to: None,
                    references: vec![],
                    thread_id: "t1".into(),
                    subject: "报销单据审核".into(),
                    from_name: Some("财务".into()),
                    from_addr: "fin@qq.com".into(),
                    to_addrs: "a@qq.com".into(),
                    cc_addrs: String::new(),
                    date_ts: 1700000000,
                    snippet: "请审核".into(),
                    is_read: false,
                    is_starred: false,
                    has_attachment: false,
                    size_bytes: 100,
                    eml_rel_path: "Mail/acc1/INBOX/2023-11/1700000000_m1.eml".into(),
                    content_sha256: "sha1".into(),
                },
                text_body: "请审核报销单据".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        drop(store);

        let policy_path = dir.join("mcp_policy.toml");
        let ctx = McpContext {
            data_dir: dir.clone(),
            policy_path,
            transport_name: "http".into(),
            test_password_override: None,
        };

        // Must reject non-loopback bind
        let err = spawn_embedded_http_server(ctx.clone(), "0.0.0.0:0", "secret".into())
            .await
            .err()
            .expect("0.0.0.0 must be rejected");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", "top-secret-token".into())
            .await
            .unwrap();
        let addr = handle.bind_addr;

        // Health check succeeds without auth
        let health = http_raw(
            addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(health.starts_with("HTTP/1.1 200"));
        assert!(health.contains("rustyfox-mcp"));

        // Wrong token rejected with 401
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search_messages","arguments":{"query":"报销"}}}"#;
        let unauth = http_raw(
            addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer wrong\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert!(unauth.starts_with("HTTP/1.1 401"));

        // Valid token succeeds and returns search result
        let ok = http_raw(
            addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer top-secret-token\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert!(ok.starts_with("HTTP/1.1 200"));
        assert!(ok.contains("报销单据审核"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

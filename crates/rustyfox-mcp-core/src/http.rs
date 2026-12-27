use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, Method, Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::router::{McpContext, RustyFoxMcpServer, handle_jsonrpc_value};

const MAX_LEGACY_POST_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
struct HttpState {
    ctx: McpContext,
    bearer_token: String,
    bind_port: u16,
}

pub const MIN_MCP_BEARER_TOKEN_BYTES: usize = 32;

pub fn validate_bearer_token(token: &str) -> Result<(), String> {
    if token.len() < MIN_MCP_BEARER_TOKEN_BYTES {
        return Err(format!(
            "MCP bearer token must be at least {MIN_MCP_BEARER_TOKEN_BYTES} bytes (got {})",
            token.len()
        ));
    }
    if token.trim() != token || token.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err("MCP bearer token must not contain whitespace or control characters".to_string());
    }
    Ok(())
}

pub fn generate_health_nonce() -> String {
    Uuid::new_v4().simple().to_string()
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut k_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let outer_hash = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_hash);
    out
}

pub fn compute_health_hmac(token: &str, nonce: &str) -> String {
    let mac = hmac_sha256(token.as_bytes(), nonce.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in mac {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn verify_health_hmac(token: &str, nonce: &str, provided_hex: &str) -> bool {
    if token.is_empty() || nonce.is_empty() {
        return false;
    }
    let expected = compute_health_hmac(token, nonce);
    constant_time_token_eq(&provided_hex.trim().to_ascii_lowercase(), &expected)
}

pub struct HttpServerHandle {
    pub bind_addr: SocketAddr,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl HttpServerHandle {
    pub fn abort(self) {
        self.cancel.cancel();
        self.task.abort();
    }
}

/// Spawn the localhost-only Streamable HTTP MCP server (`/mcp` GET/POST/DELETE, `GET /health`).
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
    if ctx.load_policy().server.require_bearer_token
        && let Err(err) = validate_bearer_token(&bearer_token)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("invalid MCP bearer token: {err}"),
        ));
    }

    let listener = TcpListener::bind(addr).await?;
    let actual_addr = listener.local_addr()?;
    let port = actual_addr.port();
    let cancel = CancellationToken::new();

    let state = HttpState {
        ctx: ctx.clone(),
        bearer_token,
        bind_port: port,
    };

    let mut config = StreamableHttpServerConfig::default();
    config.legacy_session_mode = true;
    config.json_response = true;
    config.sse_keep_alive = Some(Duration::from_secs(20));
    config.cancellation_token = cancel.child_token();
    config = config.with_allowed_hosts([
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ]);

    let ctx_factory = ctx;
    let streamable_service = StreamableHttpService::new(
        move || Ok(RustyFoxMcpServer::new(ctx_factory.clone())),
        Arc::new(LocalSessionManager::default()),
        config,
    );

    let mcp_router = Router::new()
        .route_service("/mcp", streamable_service)
        .layer(DefaultBodyLimit::max(MAX_LEGACY_POST_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            enforce_mcp_auth_and_compat,
        ));

    let app = Router::new()
        .route("/health", get(health_handler))
        .merge(mcp_router)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            enforce_loopback_headers,
        ))
        .with_state(state);

    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok(HttpServerHandle {
        bind_addr: actual_addr,
        cancel,
        task,
    })
}

async fn enforce_loopback_headers(
    State(state): State<HttpState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if req.headers().contains_key(header::ORIGIN) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Cross-origin requests are forbidden" })),
        )
            .into_response();
    }
    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| {
            let norm = h.trim().to_ascii_lowercase();
            norm == format!("127.0.0.1:{}", state.bind_port)
                || norm == format!("localhost:{}", state.bind_port)
                || norm == format!("[::1]:{}", state.bind_port)
        })
        .unwrap_or(false);
    if !host_ok {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Forbidden Host header" })),
        )
            .into_response();
    }
    next.run(req).await
}

fn accepts_sse(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| {
            v.split(',')
                .any(|item| item.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("text/event-stream"))
        })
}

async fn enforce_mcp_auth_and_compat(
    State(state): State<HttpState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let ctx_pol = state.ctx.clone();
    let policy = tokio::task::spawn_blocking(move || ctx_pol.load_policy())
        .await
        .unwrap_or_else(|_| crate::policy::McpPolicy::fail_closed());
    if !policy.server.http_enabled {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "MCP HTTP server disabled by policy" })),
        )
            .into_response();
    }
    if policy.server.require_bearer_token {
        let provided = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .unwrap_or("");
        if !constant_time_token_eq(provided, &state.bearer_token) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid or missing Bearer token" })),
            )
                .into_response();
        }
    }

    // Legacy simple stateless HTTP POST compatibility (callers without Mcp-Session-Id or Accept: text/event-stream)
    if req.method() == Method::POST
        && !req.headers().contains_key("mcp-session-id")
        && !accepts_sse(req.headers())
    {
        let (_parts, body) = req.into_parts();
        let bytes = match to_bytes(body, MAX_LEGACY_POST_BYTES).await {
            Ok(b) => b,
            Err(_) => {
                return (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(json!({ "error": "Request payload too large" })),
                )
                    .into_response();
            }
        };
        let payload: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": { "code": -32700, "message": format!("Parse error: {e}") }
                    })),
                )
                    .into_response();
            }
        };
        return match handle_jsonrpc_value(&state.ctx, payload).await {
            Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
            None => (StatusCode::ACCEPTED, Json(json!({}))).into_response(),
        };
    }

    next.run(req).await
}

async fn health_handler(State(state): State<HttpState>, headers: HeaderMap) -> Response {
    let ctx = state.ctx.clone();
    let policy = tokio::task::spawn_blocking(move || ctx.load_policy())
        .await
        .unwrap_or_else(|_| crate::policy::McpPolicy::fail_closed());
    let mut payload = json!({
        "status": if policy.server.http_enabled { "ok" } else { "disabled" },
        "http_enabled": policy.server.http_enabled,
        "server": "rustyfox-mcp",
        "mode": policy.mode_badge()
    });
    if let Some(nonce) = headers
        .get("x-rustyfox-nonce")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.len() <= 128 && n.is_ascii())
    {
        payload["nonce_hmac"] = json!(compute_health_hmac(&state.bearer_token, nonce));
    }
    let status = if policy.server.http_enabled {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(payload)).into_response()
}

fn constant_time_token_eq(provided: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    let a = Sha256::digest(provided.as_bytes());
    let b = Sha256::digest(expected.as_bytes());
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
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpStream;

    async fn http_raw(addr: SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).to_string()
    }

    async fn http_post_mcp(
        addr: SocketAddr,
        token: &str,
        session_id: Option<&str>,
        body: &str,
    ) -> (u16, Option<String>, Value) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        let sid_hdr = session_id
            .map(|id| format!("Mcp-Session-Id: {id}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\n{sid_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..sep]);
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap();
        let mut next_sid = None;
        for line in head.lines() {
            if let Some((k, v)) = line.split_once(':')
                && k.trim().eq_ignore_ascii_case("mcp-session-id")
            {
                next_sid = Some(v.trim().to_string());
            }
        }
        let body_str = String::from_utf8_lossy(&raw[sep + 4..]).trim().to_string();
        if body_str.is_empty() {
            return (status, next_sid, Value::Null);
        }
        // Extract JSON either directly or from SSE `data:` frame (chunked or plain).
        let json_val = if let Ok(v) = serde_json::from_str::<Value>(&body_str) {
            v
        } else {
            body_str
                .lines()
                .filter_map(|l| l.trim().strip_prefix("data:"))
                .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
                .next()
                .unwrap_or(Value::Null)
        };
        (status, next_sid, json_val)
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
                    sync_state: rustyfox_core::model::MessageSyncState::Full,
                    sender_auth: rustyfox_core::model::SenderAuthStatus::Unverifiable,
                },
                text_body: "请审核报销单据".into(),
                html_body: None,
                attachments: vec![],
            })
            .unwrap();
        drop(store);

        let policy_path = dir.join("mcp_policy.toml");
        let ctx = McpContext::new(dir.clone(), policy_path, "http");

        // Must reject non-loopback bind
        let err = spawn_embedded_http_server(ctx.clone(), "0.0.0.0:0", "secret".into())
            .await
            .err()
            .expect("0.0.0.0 must be rejected");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", "top-secret-token-1234567890123456".into())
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
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer top-secret-token-1234567890123456\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert!(ok.starts_with("HTTP/1.1 200"));
        assert!(ok.contains("报销单据审核"));

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn streamable_http_rmcp_session_structured_output_and_live_resource_notifications() {
        let dir = std::env::temp_dir().join(format!("rustyfox_rmcp_http_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let policy_path = dir.join("mcp_policy.toml");
        {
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
        }
        let ctx = McpContext::new(dir.clone(), policy_path.clone(), "http");
        let bus = ctx.event_bus.clone();
        let tok = "streamable-secret-token-0123456789abcdef";
        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", tok.into())
            .await
            .unwrap();
        let addr = handle.bind_addr;

        // 1. initialize (MCP 2025-11-25) returns session id + subscribe capability
        let init_req = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#;
        let (st, sid_opt, init_val) = http_post_mcp(addr, tok, None, init_req).await;
        assert_eq!(st, 200);
        let sid = sid_opt.expect("Mcp-Session-Id");
        assert_eq!(init_val["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(init_val["result"]["capabilities"]["resources"]["subscribe"], true);

        // 2. notifications/initialized
        let (st_notif, _, _) = http_post_mcp(
            addr,
            tok,
            Some(&sid),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#,
        )
        .await;
        assert!(st_notif == 202 || st_notif == 200);

        // 3. tools/call via rmcp returns structuredContent
        let (st_call, _, call_val) = http_post_mcp(
            addr,
            tok,
            Some(&sid),
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_accounts","arguments":{}}}"#,
        )
        .await;
        assert_eq!(st_call, 200);
        assert_eq!(call_val["result"]["isError"], false);
        assert_eq!(call_val["result"]["structuredContent"]["accounts"][0]["id"], "acc1");

        // 4. Open GET /mcp SSE stream BEFORE subscribing
        let mut sse = TcpStream::connect(addr).await.unwrap();
        let get_req = format!(
            "GET /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {tok}\r\nAccept: text/event-stream\r\nMcp-Session-Id: {sid}\r\n\r\n"
        );
        sse.write_all(get_req.as_bytes()).await.unwrap();
        let mut reader = BufReader::new(sse);
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await.unwrap();
            assert!(n > 0);
            if line == "\r\n" || line == "\n" {
                break;
            }
        }

        // 5. Subscribe to mailbox inbox & account inbox
        for (req_id, uri) in [(3, "rustyfox://mailbox/inbox"), (4, "rustyfox://account/acc1/inbox")] {
            let sub_body = json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "resources/subscribe",
                "params": { "uri": uri }
            })
            .to_string();
            let (st_sub, _, sub_res) = http_post_mcp(addr, tok, Some(&sid), &sub_body).await;
            assert_eq!(st_sub, 200);
            assert!(sub_res.get("error").is_none(), "subscribe err: {sub_res}");
        }

        // 6. Publish MailboxChangeEvent for acc1 -> SSE receives notifications/resources/updated
        bus.publish(crate::events::MailboxChangeEvent {
            account_id: "acc1".into(),
            newly_fetched_inbox_ids: vec!["msg_1".into()],
            messages_fetched: 1,
        });

        let mut received_uris = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while received_uris.len() < 2 && tokio::time::Instant::now() < deadline {
            line.clear();
            if tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut line))
                .await
                .is_err()
            {
                break;
            }
            let trimmed = line.trim();
            if let Some(payload) = trimmed.strip_prefix("data:")
                && let Ok(v) = serde_json::from_str::<Value>(payload.trim())
                && v.get("method").and_then(Value::as_str) == Some("notifications/resources/updated")
                && let Some(uri) = v["params"]["uri"].as_str()
            {
                received_uris.push(uri.to_string());
            }
        }
        assert!(received_uris.contains(&"rustyfox://mailbox/inbox".to_string()));
        assert!(received_uris.contains(&"rustyfox://account/acc1/inbox".to_string()));

        // 7. Policy tightening (allow_read = false) suppresses further notifications fail-closed
        let mut pol = crate::policy::McpPolicy::default();
        pol.permissions.allow_read = false;
        crate::policy::save_policy(&policy_path, &pol).unwrap();
        bus.publish(crate::events::MailboxChangeEvent {
            account_id: "acc1".into(),
            newly_fetched_inbox_ids: vec!["msg_2".into()],
            messages_fetched: 1,
        });
        let mut suppressed = false;
        let check_sup = tokio::time::timeout(Duration::from_millis(250), async {
            loop {
                line.clear();
                let n = reader.read_line(&mut line).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                if line.contains("notifications/resources/updated") {
                    return true;
                }
            }
            false
        })
        .await;
        if matches!(check_sup, Ok(true)) {
            suppressed = true;
        }
        assert!(!suppressed, "notification must be suppressed when allow_read=false");

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rfc4231_hmac_sha256_vectors_and_constant_time_verify() {
        let key1 = [0x0bu8; 20];
        let mac1 = hmac_sha256(&key1, b"Hi There");
        let hex1: String = mac1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex1,
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        let mac2 = compute_health_hmac("Jefe", "what do ya want for nothing?");
        assert_eq!(
            mac2,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(verify_health_hmac("Jefe", "what do ya want for nothing?", &mac2));
        assert!(!verify_health_hmac("Jefe", "what do ya want for nothing?", "0000"));
    }

    #[tokio::test]
    async fn blocks_dns_rebinding_host_origin_and_returns_health_hmac() {
        let dir = std::env::temp_dir().join(format!("rustyfox_http_sec_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = McpContext::new(dir.clone(), dir.join("mcp_policy.toml"), "http");
        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", "secret-token-xyz-1234567890123456".into())
            .await
            .unwrap();
        let addr = handle.bind_addr;

        let bad_host = http_raw(
            addr,
            &format!(
                "GET /health HTTP/1.1\r\nHost: evil.attacker.com:{}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        )
        .await;
        assert!(bad_host.starts_with("HTTP/1.1 403"));

        let with_origin = http_raw(
            addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://evil.com\r\nAuthorization: Bearer secret-token-xyz-1234567890123456\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            ),
        )
        .await;
        assert!(with_origin.starts_with("HTTP/1.1 403"));

        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":{}}"#;
        let same_len_bad = http_raw(
            addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer secret-token-abc-1234567890123456\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert!(same_len_bad.starts_with("HTTP/1.1 401"));

        let nonce = "challenge-nonce-9988";
        let health = http_raw(
            addr,
            &format!(
                "GET /health HTTP/1.1\r\nHost: localhost:{}\r\nX-RustyFox-Nonce: {nonce}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        )
        .await;
        assert!(health.starts_with("HTTP/1.1 200"));
        let sep = health.find("\r\n\r\n").unwrap();
        let json_body: Value = serde_json::from_str(&health[sep + 4..]).unwrap();
        let hmac = json_body["nonce_hmac"].as_str().expect("nonce_hmac");
        assert!(verify_health_hmac("secret-token-xyz-1234567890123456", nonce, hmac));

        let exact_128 = "n".repeat(128);
        let h_128 = http_raw(
            addr,
            &format!(
                "GET /health HTTP/1.1\r\nHost: localhost:{}\r\nX-RustyFox-Nonce: {exact_128}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        )
        .await;
        let sep_128 = h_128.find("\r\n\r\n").unwrap();
        let body_128: Value = serde_json::from_str(&h_128[sep_128 + 4..]).unwrap();
        assert!(body_128.get("nonce_hmac").and_then(Value::as_str).is_some());

        let too_long = "n".repeat(129);
        let h_long = http_raw(
            addr,
            &format!(
                "GET /health HTTP/1.1\r\nHost: localhost:{}\r\nX-RustyFox-Nonce: {too_long}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        )
        .await;
        let sep_long = h_long.find("\r\n\r\n").unwrap();
        let body_long: Value = serde_json::from_str(&h_long[sep_long + 4..]).unwrap();
        assert!(body_long.get("nonce_hmac").is_none());

        let h_empty = http_raw(
            addr,
            &format!(
                "GET /health HTTP/1.1\r\nHost: localhost:{}\r\nX-RustyFox-Nonce:    \r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        )
        .await;
        let sep_empty = h_empty.find("\r\n\r\n").unwrap();
        let body_empty: Value = serde_json::from_str(&h_empty[sep_empty + 4..]).unwrap();
        assert!(body_empty.get("nonce_hmac").is_none());

        handle.abort();
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(TcpStream::connect(addr).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hmac_handles_block_size_and_oversized_keys_and_nonce_guards() {
        let key_131 = [0xaa_u8; 131];
        let msg = b"Test Using Larger Than Block-Size Key - Hash Key First";
        let mac_131 = hmac_sha256(&key_131, msg);
        let hex_131: String = mac_131.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex_131,
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );

        let key_64 = [0x55_u8; 64];
        let mac_64 = hmac_sha256(&key_64, b"exact-64-byte-block-boundary");
        let hex_64: String = mac_64.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex_64,
            "29a38132d1d7c4bebdb77c61b6dfc4326e81920df80ecbfa6b2207fc931074c9"
        );

        let empty_tok_mac = compute_health_hmac("", "nonce-1");
        assert!(!verify_health_hmac("", "nonce-1", &empty_tok_mac));
        let empty_nonce_mac = compute_health_hmac("token-1", "");
        assert!(!verify_health_hmac("token-1", "", &empty_nonce_mac));

        let n1 = generate_health_nonce();
        let n2 = generate_health_nonce();
        assert_eq!(n1.len(), 32);
        assert!(n1.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(n1, n2);
    }

    #[test]
    fn validates_bearer_token_length_and_characters() {
        assert!(validate_bearer_token("short-token").is_err());
        assert!(validate_bearer_token(&"a".repeat(31)).is_err());
        assert!(validate_bearer_token(&format!("{} ", "a".repeat(31))).is_err());
        assert!(validate_bearer_token(&format!("{}a\nb", "a".repeat(30))).is_err());
        assert!(validate_bearer_token(&"a".repeat(32)).is_ok());
    }
}

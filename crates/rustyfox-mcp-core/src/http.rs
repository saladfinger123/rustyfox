use std::net::SocketAddr;

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Request, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, task::JoinHandle};
use uuid::Uuid;

use crate::router::{McpContext, handle_jsonrpc_value};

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
    let state = HttpState {
        ctx,
        bearer_token,
        bind_port: actual_addr.port(),
    };
    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/mcp", post(mcp_handler))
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
        task,
    })
}

async fn enforce_loopback_headers(
    State(state): State<HttpState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if req.headers().contains_key(axum::http::header::ORIGIN) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Cross-origin requests are forbidden" })),
        )
            .into_response();
    }
    let host_ok = req
        .headers()
        .get(axum::http::header::HOST)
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

async fn health_handler(State(state): State<HttpState>, headers: HeaderMap) -> Json<Value> {
    let ctx = state.ctx.clone();
    let policy = tokio::task::spawn_blocking(move || ctx.load_policy())
        .await
        .unwrap_or_default();
    let mut payload = json!({
        "status": "ok",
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
    Json(payload)
}

async fn mcp_handler(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let ctx = state.ctx.clone();
    let policy = tokio::task::spawn_blocking(move || ctx.load_policy())
        .await
        .unwrap_or_default();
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
        if !constant_time_token_eq(provided, &state.bearer_token) {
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
        let ctx = McpContext::new(dir.clone(), policy_path, "http");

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

    #[test]
    fn rfc4231_hmac_sha256_vectors_and_constant_time_verify() {
        // Test Case 1: key = 20 bytes of 0x0b, data = "Hi There"
        let key1 = [0x0bu8; 20];
        let mac1 = hmac_sha256(&key1, b"Hi There");
        let hex1: String = mac1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex1,
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        // Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let mac2 = compute_health_hmac("Jefe", "what do ya want for nothing?");
        assert_eq!(
            mac2,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(verify_health_hmac(
            "Jefe",
            "what do ya want for nothing?",
            &mac2
        ));
        assert!(!verify_health_hmac(
            "Jefe",
            "what do ya want for nothing?",
            "0000"
        ));
    }

    #[tokio::test]
    async fn blocks_dns_rebinding_host_origin_and_returns_health_hmac() {
        let dir = std::env::temp_dir().join(format!("rustyfox_http_sec_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = McpContext::new(dir.clone(), dir.join("mcp_policy.toml"), "http");
        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", "secret-token-xyz".into())
            .await
            .unwrap();
        let addr = handle.bind_addr;

        // 1. Non-loopback Host rejected with 403 (DNS Rebinding protection)
        let bad_host = http_raw(
            addr,
            &format!(
                "GET /health HTTP/1.1\r\nHost: evil.attacker.com:{}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        )
        .await;
        assert!(bad_host.starts_with("HTTP/1.1 403"));

        // 2. Any Origin header rejected with 403
        let with_origin = http_raw(
            addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://evil.com\r\nAuthorization: Bearer secret-token-xyz\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            ),
        )
        .await;
        assert!(with_origin.starts_with("HTTP/1.1 403"));

        // 3. Same-length invalid token rejected with 401
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":{}}"#;
        let same_len_bad = http_raw(
            addr,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer secret-token-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
        .await;
        assert!(same_len_bad.starts_with("HTTP/1.1 401"));

        // 4. Health nonce challenge returns verifiable HMAC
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
        assert!(verify_health_hmac("secret-token-xyz", nonce, hmac));

        // 5. Health nonce boundary guards: 128-byte ASCII accepted; 129-byte or empty omitted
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
        // RFC 4231 Test Case 6: 131-byte key (> 64-byte SHA-256 block size)
        let key_131 = [0xaa_u8; 131];
        let msg = b"Test Using Larger Than Block-Size Key - Hash Key First";
        let mac_131 = hmac_sha256(&key_131, msg);
        let hex_131: String = mac_131.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex_131,
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );

        // Exact 64-byte key boundary (must NOT hash key first)
        let key_64 = [0x55_u8; 64];
        let mac_64 = hmac_sha256(&key_64, b"exact-64-byte-block-boundary");
        let hex_64: String = mac_64.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex_64,
            "29a38132d1d7c4bebdb77c61b6dfc4326e81920df80ecbfa6b2207fc931074c9"
        );

        // verify_health_hmac rejects when either token or nonce alone is empty
        let empty_tok_mac = compute_health_hmac("", "nonce-1");
        assert!(!verify_health_hmac("", "nonce-1", &empty_tok_mac));
        let empty_nonce_mac = compute_health_hmac("token-1", "");
        assert!(!verify_health_hmac("token-1", "", &empty_nonce_mac));

        // generate_health_nonce produces unique 32-char lowercase hex strings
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

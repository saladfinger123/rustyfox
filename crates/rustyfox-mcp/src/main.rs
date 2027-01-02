#![forbid(unsafe_code)]

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Duration};

use rmcp::serve_server;
use rustyfox_mcp_core::{
    McpContext, RustyFoxMcpServer, generate_health_nonce, handle_jsonrpc_line,
    handle_jsonrpc_value_compat, policy::default_policy_path, validate_bearer_token,
    verify_health_hmac,
};
use rustyfox_storage::WindowsCredentialStore;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::{Mutex, mpsc},
    time::{Instant, timeout},
};
use tokio_util::sync::CancellationToken;

fn default_data_dir() -> PathBuf {
    let res = rustyfox_storage::resolve_default_data_dir();
    if let Some(ref warn) = res.warning {
        eprintln!("[rustyfox-mcp] {warn}");
    }
    res.path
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
    cred_tok
        .filter(|t| !t.trim().is_empty())
        .filter(|t| match validate_bearer_token(t) {
            Ok(()) => true,
            Err(err) => {
                eprintln!("[rustyfox-mcp] ignoring invalid stored bearer token: {err}");
                false
            }
        })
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
    let mut limited = stream.take(64 * 1024);
    if timeout(Duration::from_millis(300), limited.read_to_end(&mut buf))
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
    if body.get("http_enabled").and_then(Value::as_bool) == Some(false) {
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
    Response {
        body: String,
        session_id: Option<String>,
    },
    AcceptedNoBody {
        session_id: Option<String>,
    },
    HttpError {
        status: u16,
        body: String,
    },
    ConnectFailed(String),
    IoOrTimeoutAfterSend(String),
}

#[derive(Debug, Default)]
struct ProxySession {
    session_id: Option<String>,
    sse_started: bool,
    sse_cancel: CancellationToken,
}

impl ProxySession {
    fn abort(&self) {
        self.sse_cancel.cancel();
    }
}

fn decode_chunked_body(raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    while idx < raw.len() {
        let rel_crlf = raw[idx..].windows(2).position(|w| w == b"\r\n")?;
        let size_line = std::str::from_utf8(&raw[idx..idx + rel_crlf]).ok()?.trim();
        let hex_part = size_line.split(';').next().unwrap_or(size_line).trim();
        let chunk_len = usize::from_str_radix(hex_part, 16).ok()?;
        idx += rel_crlf + 2;
        if chunk_len == 0 {
            return Some(out);
        }
        if idx + chunk_len > raw.len() {
            return None;
        }
        out.extend_from_slice(&raw[idx..idx + chunk_len]);
        idx += chunk_len;
        if raw.get(idx..idx + 2) != Some(b"\r\n") {
            return None;
        }
        idx += 2;
    }
    Some(out)
}

fn extract_json_payload_from_http_body(raw_text: &str, is_sse: bool) -> Option<String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !is_sse && serde_json::from_str::<Value>(trimmed).is_ok() {
        return Some(trimmed.to_string());
    }
    let mut last_json = None;
    for line in trimmed.lines() {
        if let Some(data) = line.trim().strip_prefix("data:") {
            let candidate = data.trim();
            if !candidate.is_empty() && serde_json::from_str::<Value>(candidate).is_ok() {
                last_json = Some(candidate.to_string());
            }
        }
    }
    last_json.or_else(|| (!is_sse).then(|| trimmed.to_string()))
}

/// Forward one JSON-RPC line over localhost HTTP/1.1 to the running desktop embedded MCP server.
async fn forward_to_desktop_http(
    addr: &str,
    token: Option<&str>,
    session_id: Option<&str>,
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
    let session_header = match session_id {
        Some(sid) if !sid.is_empty() => format!("Mcp-Session-Id: {sid}\r\n"),
        _ => String::new(),
    };
    let accept_header = if session_id.is_some()
        || serde_json::from_str::<Value>(line)
            .ok()
            .and_then(|v| v.get("method").and_then(Value::as_str).map(|m| m == "initialize"))
            .unwrap_or(false)
    {
        "application/json, text/event-stream"
    } else {
        "application/json"
    };
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAccept: {accept_header}\r\nContent-Type: application/json\r\n{auth_header}{session_header}Content-Length: {}\r\nConnection: close\r\n\r\n",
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

    const MAX_PROXY_HTTP_RESP_BYTES: u64 = 64 * 1024 * 1024;
    let mut resp = Vec::new();
    let mut limited = stream.take(MAX_PROXY_HTTP_RESP_BYTES + 1);
    match timeout(read_timeout, limited.read_to_end(&mut resp)).await {
        Ok(Ok(_)) => {
            if resp.len() as u64 > MAX_PROXY_HTTP_RESP_BYTES {
                return ProxyOutcome::IoOrTimeoutAfterSend("upstream response exceeded 64 MiB limit".to_string());
            }
        }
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

    let mut resp_sid = None;
    let mut is_chunked = false;
    let mut is_sse = false;
    for hdr in head.lines().skip(1) {
        if let Some((k, v)) = hdr.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if kl == "mcp-session-id" && !val.is_empty() {
                resp_sid = Some(val.to_string());
            } else if kl == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if kl == "content-type" && val.to_ascii_lowercase().contains("text/event-stream") {
                is_sse = true;
            }
        }
    }

    let raw_body = &resp[sep + 4..];
    let decoded = if is_chunked {
        decode_chunked_body(raw_body).unwrap_or_else(|| raw_body.to_vec())
    } else {
        raw_body.to_vec()
    };
    let body_text = String::from_utf8_lossy(&decoded).trim().to_string();

    if status == 202 {
        return ProxyOutcome::AcceptedNoBody {
            session_id: resp_sid,
        };
    }
    if status == 200 {
        let Some(payload) = extract_json_payload_from_http_body(&body_text, is_sse) else {
            return ProxyOutcome::HttpError {
                status,
                body: "empty response body".to_string(),
            };
        };
        return ProxyOutcome::Response {
            body: payload,
            session_id: resp_sid,
        };
    }
    ProxyOutcome::HttpError {
        status,
        body: body_text,
    }
}

async fn close_desktop_http_session(addr: &str, token: Option<&str>, session_id: &str) {
    let Ok(Ok(mut stream)) = timeout(Duration::from_millis(500), TcpStream::connect(addr)).await
    else {
        return;
    };
    let auth_header = match token {
        Some(t) if !t.is_empty() => format!("Authorization: Bearer {t}\r\n"),
        _ => String::new(),
    };
    let req = format!(
        "DELETE /mcp HTTP/1.1\r\nHost: {addr}\r\n{auth_header}Mcp-Session-Id: {session_id}\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(req.as_bytes()).await;
    let _ = stream.flush().await;
}

async fn read_http_body_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    is_chunked: bool,
    chunk_rem: &mut usize,
    chunk_buf: &mut Vec<u8>,
) -> Option<String> {
    if !is_chunked {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await.ok()?;
        if n == 0 {
            return None;
        }
        return Some(line);
    }

    loop {
        if let Some(pos) = chunk_buf.iter().position(|b| *b == b'\n') {
            let raw_line: Vec<u8> = chunk_buf.drain(..=pos).collect();
            return Some(String::from_utf8_lossy(&raw_line).into_owned());
        }
        if *chunk_rem == 0 {
            let mut size_line = String::new();
            let n = reader.read_line(&mut size_line).await.ok()?;
            if n == 0 {
                return None;
            }
            let hex = size_line
                .trim()
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            if hex.is_empty() {
                continue;
            }
            let sz = usize::from_str_radix(hex, 16).ok()?;
            if sz == 0 {
                if !chunk_buf.is_empty() {
                    let rem = std::mem::take(chunk_buf);
                    return Some(String::from_utf8_lossy(&rem).into_owned());
                }
                return None;
            }
            *chunk_rem = sz;
        }
        let to_read = (*chunk_rem).min(4096);
        let mut bytes = vec![0u8; to_read];
        reader.read_exact(&mut bytes).await.ok()?;
        *chunk_rem -= to_read;
        chunk_buf.extend_from_slice(&bytes);
        if *chunk_rem == 0 {
            let mut crlf = [0u8; 2];
            reader.read_exact(&mut crlf).await.ok()?;
        }
    }
}

fn spawn_sse_forwarder(
    addr: String,
    token: Option<String>,
    session_id: String,
    cancel: CancellationToken,
    notification_tx: mpsc::UnboundedSender<String>,
) {
    tokio::spawn(async move {
        let Ok(Ok(mut stream)) = timeout(Duration::from_secs(2), TcpStream::connect(&addr)).await
        else {
            return;
        };
        let auth_header = match token {
            Some(t) if !t.is_empty() => format!("Authorization: Bearer {t}\r\n"),
            _ => String::new(),
        };
        let req = format!(
            "GET /mcp HTTP/1.1\r\nHost: {addr}\r\nAccept: text/event-stream\r\n{auth_header}Mcp-Session-Id: {session_id}\r\nConnection: keep-alive\r\n\r\n"
        );
        if stream.write_all(req.as_bytes()).await.is_err() || stream.flush().await.is_err() {
            return;
        }
        let mut reader = BufReader::new(stream);
        let mut head_line = String::new();
        let mut status = 0u16;
        let mut is_chunked = false;
        let mut first = true;
        loop {
            head_line.clear();
            let n = tokio::select! {
                _ = cancel.cancelled() => return,
                r = reader.read_line(&mut head_line) => match r {
                    Ok(n) => n,
                    Err(_) => return,
                },
            };
            if n == 0 {
                return;
            }
            if first {
                first = false;
                status = head_line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|c| c.parse::<u16>().ok())
                    .unwrap_or(0);
                continue;
            }
            if head_line == "\r\n" || head_line == "\n" {
                break;
            }
            if let Some((k, v)) = head_line.split_once(':')
                && k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
        }
        if status != 200 {
            return;
        }

        let mut chunk_rem = 0usize;
        let mut chunk_buf = Vec::new();
        loop {
            let line = tokio::select! {
                _ = cancel.cancelled() => break,
                l = read_http_body_line(&mut reader, is_chunked, &mut chunk_rem, &mut chunk_buf) => {
                    match l {
                        Some(v) => v,
                        None => break,
                    }
                }
            };
            let trimmed = line.trim();
            if let Some(payload) = trimmed.strip_prefix("data:") {
                let candidate = payload.trim();
                if !candidate.is_empty()
                    && let Ok(v) = serde_json::from_str::<Value>(candidate)
                    && v.get("jsonrpc").is_some()
                    && notification_tx.send(candidate.to_string()).is_err()
                {
                    break;
                }
            }
        }
    });
}

fn jsonrpc_error(id: Value, code: i32, message: impl Into<String>) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
    })
    .to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestSafety {
    ReadOnly,
    WriteTool,
    SendTool,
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

fn classify_tool_safety_explicit(name: &str, args: Option<&Value>) -> Option<RequestSafety> {
    match name {
        "list_accounts"
        | "list_folders"
        | "search_messages"
        | "get_message"
        | "get_thread"
        | "list_labels"
        | "list_filters"
        | "list_drafts"
        | "get_draft"
        | "list_sync_divergences" => Some(RequestSafety::ReadOnly),
        "extract_attachment" => {
            let has_output_path = args
                .and_then(|a| a.get("output_path"))
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if has_output_path {
                Some(RequestSafety::WriteTool)
            } else {
                Some(RequestSafety::ReadOnly)
            }
        }
        "send_email" | "reply_email" | "forward_email" => Some(RequestSafety::SendTool),
        "create_draft"
        | "create_reply_draft"
        | "update_draft"
        | "set_message_flags"
        | "move_message"
        | "archive_message"
        | "manage_labels"
        | "delete_message"
        | "sync_now"
        | "resolve_sync_divergence" => Some(RequestSafety::WriteTool),
        _ => None,
    }
}

fn classify_request_safety(req: &Value) -> RequestSafety {
    let method = req.get("method").and_then(Value::as_str).unwrap_or_default();
    if method != "tools/call" {
        return RequestSafety::ReadOnly;
    }
    let name = req
        .get("params")
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let args = req.get("params").and_then(|p| p.get("arguments"));
    classify_tool_safety_explicit(name, args).unwrap_or(RequestSafety::WriteTool)
}

fn format_uncertain_dispatch_error(
    safety: RequestSafety,
    tool_name: Option<&str>,
    err: &str,
) -> String {
    match safety {
        RequestSafety::SendTool => format!(
            "Desktop MCP proxy timed out or disconnected after dispatching send request; \
             the email may already have been sent or queued in Outbox. \
             Do NOT automatically retry — check Sent/Outbox and audit logs before taking further action: {err}"
        ),
        RequestSafety::WriteTool => {
            let label = tool_name.unwrap_or("write tool");
            format!(
                "Desktop MCP proxy timed out or disconnected after dispatching `{label}`; \
                 the operation may still be running or may already have completed in RustyFox Desktop. \
                 Do NOT blindly retry — inspect current mailbox/divergence state before taking further action: {err}"
            )
        }
        RequestSafety::ReadOnly => format!(
            "Desktop MCP proxy failed after request dispatch (not retrying automatically): {err}"
        ),
    }
}

async fn estimate_merge_upload_hint(ctx: &McpContext, req: &Value) -> Option<(u32, u64)> {
    if req.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let params = req.get("params")?;
    if params.get("name").and_then(Value::as_str) != Some("resolve_sync_divergence") {
        return None;
    }
    let args = params.get("arguments")?;
    if matches!(
        args.get("action").and_then(Value::as_str),
        Some("accept_server" | "keep_local_archive")
    ) {
        return None;
    }
    let folder_id = args
        .get("folder_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let ctx_clone = ctx.clone();
    tokio::task::spawn_blocking(move || {
        let (store, _) = ctx_clone.open_stores_checked().ok()?;
        let preview = store.preview_divergence_merge(&folder_id).ok()?;
        Some((preview.uploadable_count, preview.uploadable_bytes))
    })
    .await
    .ok()
    .flatten()
}

fn reconnect_probe_interval() -> Duration {
    let ms = std::env::var("RUSTYFOX_MCP_RECONNECT_INTERVAL_MS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(2_000)
        .clamp(20, 30_000);
    Duration::from_millis(ms)
}

struct DynamicBridge {
    proxy_active: bool,
    session: ProxySession,
    bearer_token: Option<String>,
    last_initialize_req: Option<String>,
    initialized_sent: bool,
    negotiated_structured: bool,
    subscribed_uris: HashSet<String>,
    last_probe_at: Option<Instant>,
    probe_interval: Duration,
}

impl DynamicBridge {
    fn new(bearer_token: Option<String>, probe_interval: Duration) -> Self {
        Self {
            proxy_active: false,
            session: ProxySession::default(),
            bearer_token,
            last_initialize_req: None,
            initialized_sent: false,
            negotiated_structured: false,
            subscribed_uris: HashSet::new(),
            last_probe_at: None,
            probe_interval,
        }
    }

    fn reset_proxy_session(&mut self) {
        self.session.abort();
        self.session = ProxySession::default();
        self.proxy_active = false;
    }

    /// Probe Desktop HTTP and, if reachable, optionally bootstrap a fresh Streamable HTTP
    /// session by replaying the client's saved `initialize`, `notifications/initialized`,
    /// and `resources/subscribe` calls.
    async fn try_connect_desktop(
        &mut self,
        desktop_addr: &str,
        require_auth: bool,
        replay_handshake: bool,
        notification_tx: Option<&mpsc::UnboundedSender<String>>,
    ) -> bool {
        self.last_probe_at = Some(Instant::now());
        if self.bearer_token.is_none() {
            self.bearer_token = load_bearer_token();
        }
        if !probe_desktop_http(desktop_addr, self.bearer_token.as_deref(), require_auth).await {
            // If Desktop started for the first time and generated a fresh token after we launched,
            // refresh once from env / credential store and retry the health HMAC probe.
            let refreshed = load_bearer_token();
            if refreshed != self.bearer_token {
                self.bearer_token = refreshed;
                if !probe_desktop_http(desktop_addr, self.bearer_token.as_deref(), require_auth).await
                {
                    return false;
                }
            } else {
                return false;
            }
        }

        self.reset_proxy_session();

        if replay_handshake && let Some(ref init_line) = self.last_initialize_req {
            match forward_to_desktop_http(
                desktop_addr,
                self.bearer_token.as_deref(),
                None,
                init_line,
                Duration::from_secs(5),
            )
            .await
            {
                ProxyOutcome::Response { session_id, .. }
                | ProxyOutcome::AcceptedNoBody { session_id } => {
                    self.session.session_id = session_id;
                }
                _ => return false,
            }

            if self.initialized_sent {
                let init_notif =
                    r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#;
                let _ = forward_to_desktop_http(
                    desktop_addr,
                    self.bearer_token.as_deref(),
                    self.session.session_id.as_deref(),
                    init_notif,
                    Duration::from_secs(5),
                )
                .await;
                if let Some(ref sid) = self.session.session_id
                    && let Some(tx) = notification_tx
                {
                    self.session.sse_started = true;
                    spawn_sse_forwarder(
                        desktop_addr.to_string(),
                        self.bearer_token.clone(),
                        sid.clone(),
                        self.session.sse_cancel.child_token(),
                        tx.clone(),
                    );
                }
            }

            let uris: Vec<String> = self.subscribed_uris.iter().cloned().collect();
            for (idx, uri) in uris.into_iter().enumerate() {
                let sub_req = json!({
                    "jsonrpc": "2.0",
                    "id": format!("rf-resub-{idx}"),
                    "method": "resources/subscribe",
                    "params": { "uri": uri }
                })
                .to_string();
                let _ = forward_to_desktop_http(
                    desktop_addr,
                    self.bearer_token.as_deref(),
                    self.session.session_id.as_deref(),
                    &sub_req,
                    Duration::from_secs(5),
                )
                .await;
            }
        }

        self.proxy_active = true;
        true
    }

    async fn handle_line(
        &mut self,
        ctx: &McpContext,
        notification_tx: Option<&mpsc::UnboundedSender<String>>,
        trimmed: &str,
    ) -> Option<String> {
        if trimmed.is_empty() {
            return None;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    -32700,
                    format!("Parse error: {e}"),
                ));
            }
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or_default();
        let is_notification = id.is_none() && method.starts_with("notifications/");
        let id_val = id.unwrap_or(Value::Null);

        if method == "initialize" {
            self.last_initialize_req = Some(trimmed.to_string());
            let requested = req
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str)
                .unwrap_or("2025-11-25");
            self.negotiated_structured = requested >= "2025-06-18";
        } else if method == "notifications/initialized" {
            self.initialized_sent = true;
        } else if method == "resources/subscribe"
            && let Some(uri) = req
                .get("params")
                .and_then(|p| p.get("uri"))
                .and_then(Value::as_str)
        {
            self.subscribed_uris.insert(uri.to_string());
        } else if method == "resources/unsubscribe"
            && let Some(uri) = req
                .get("params")
                .and_then(|p| p.get("uri"))
                .and_then(Value::as_str)
        {
            self.subscribed_uris.remove(uri);
        }

        let safety = classify_request_safety(&req);
        let policy = ctx.load_policy();
        let desktop_addr = policy.server.http_bind.clone();
        let require_auth = policy.server.require_bearer_token;
        let approval_timeout_secs = policy.limits.approval_timeout_secs;

        if !policy.server.http_enabled && self.proxy_active {
            self.reset_proxy_session();
        }

        // If currently in standalone fallback and HTTP is enabled, check whether Desktop has
        // started (immediately on initialize or write/send tools, throttled on routine reads).
        if !self.proxy_active && policy.server.http_enabled {
            let should_probe = method == "initialize"
                || safety != RequestSafety::ReadOnly
                || self
                    .last_probe_at
                    .is_none_or(|t| t.elapsed() >= self.probe_interval);
            if should_probe {
                let replay_handshake = method != "initialize";
                let _ = self
                    .try_connect_desktop(
                        &desktop_addr,
                        require_auth,
                        replay_handshake,
                        notification_tx,
                    )
                    .await;
            }
        }

        if self.proxy_active {
            let merge_hint = estimate_merge_upload_hint(ctx, &req).await;
            let req_timeout =
                proxy_timeout_for_request_with_hint(&req, approval_timeout_secs, merge_hint);
            let outcome = forward_to_desktop_http(
                &desktop_addr,
                self.bearer_token.as_deref(),
                self.session.session_id.as_deref(),
                trimmed,
                req_timeout,
            )
            .await;

            match outcome {
                ProxyOutcome::Response { body, session_id } => {
                    if let Some(sid) = session_id {
                        self.session.session_id = Some(sid);
                    }
                    return Some(body);
                }
                ProxyOutcome::AcceptedNoBody { session_id } => {
                    if let Some(sid) = session_id {
                        self.session.session_id = Some(sid);
                    }
                    if method == "notifications/initialized"
                        && !self.session.sse_started
                        && let Some(ref sid) = self.session.session_id
                        && let Some(tx) = notification_tx
                    {
                        self.session.sse_started = true;
                        spawn_sse_forwarder(
                            desktop_addr.clone(),
                            self.bearer_token.clone(),
                            sid.clone(),
                            self.session.sse_cancel.child_token(),
                            tx.clone(),
                        );
                    }
                    return None;
                }
                ProxyOutcome::HttpError { status, body } => {
                    // If Desktop restarted and rejected our stale Mcp-Session-Id (400/404),
                    // drop the stale session. Replay ONCE strictly for ReadOnly requests;
                    // NEVER retry send or write tools automatically.
                    if matches!(status, 400 | 404) && self.session.session_id.is_some() {
                        self.reset_proxy_session();
                        if safety == RequestSafety::ReadOnly
                            && method != "initialize"
                            && self
                                .try_connect_desktop(
                                    &desktop_addr,
                                    require_auth,
                                    true,
                                    notification_tx,
                                )
                                .await
                            && let ProxyOutcome::Response {
                                body: retry_body,
                                session_id: retry_sid,
                            } = forward_to_desktop_http(
                                &desktop_addr,
                                self.bearer_token.as_deref(),
                                self.session.session_id.as_deref(),
                                trimmed,
                                proxy_timeout_for_request(&req, approval_timeout_secs),
                            )
                            .await
                        {
                            if let Some(sid) = retry_sid {
                                self.session.session_id = Some(sid);
                            }
                            return Some(retry_body);
                        }
                    }
                    return if is_notification {
                        None
                    } else {
                        Some(jsonrpc_error(
                            id_val,
                            -32002,
                            format!("Desktop MCP proxy HTTP {status}: {body}"),
                        ))
                    };
                }
                ProxyOutcome::IoOrTimeoutAfterSend(err) => {
                    // Request bytes were already dispatched to Desktop; execution state is uncertain.
                    // NEVER retry and NEVER fall back locally (especially for send/write tools).
                    self.reset_proxy_session();
                    let tool_name = req
                        .get("params")
                        .and_then(|p| p.get("name"))
                        .and_then(Value::as_str);
                    return if is_notification {
                        None
                    } else {
                        Some(jsonrpc_error(
                            id_val,
                            -32003,
                            format_uncertain_dispatch_error(safety, tool_name, &err),
                        ))
                    };
                }
                ProxyOutcome::ConnectFailed(err) => {
                    // Desktop is unreachable before sending any bytes. Tear down stale proxy session.
                    self.reset_proxy_session();
                    self.last_probe_at = Some(Instant::now());
                    match safety {
                        RequestSafety::SendTool => {
                            return if is_notification {
                                None
                            } else {
                                Some(jsonrpc_error(
                                    id_val,
                                    -32003,
                                    format!(
                                        "Desktop MCP proxy unreachable for send tool (refusing local fallback): {err}"
                                    ),
                                ))
                            };
                        }
                        RequestSafety::WriteTool => {
                            return if is_notification {
                                None
                            } else {
                                Some(jsonrpc_error(
                                    id_val,
                                    -32003,
                                    format!(
                                        "Desktop MCP proxy disconnected before write tool execution (not falling back locally): {err}"
                                    ),
                                ))
                            };
                        }
                        RequestSafety::ReadOnly => {
                            // Read-only requests degrade seamlessly to local standalone SQLite reads.
                            return handle_jsonrpc_value_compat(
                                ctx,
                                req,
                                self.negotiated_structured,
                            )
                            .await
                            .map(|v| v.to_string());
                        }
                    }
                }
            }
        }

        // Standalone local execution (Desktop not running or HTTP disabled by policy).
        handle_jsonrpc_value_compat(ctx, req, self.negotiated_structured)
            .await
            .map(|v| v.to_string())
    }

    async fn shutdown(&mut self, desktop_addr: &str) {
        self.session.abort();
        if let Some(ref sid) = self.session.session_id {
            close_desktop_http_session(desktop_addr, self.bearer_token.as_deref(), sid).await;
        }
    }
}

fn proxy_timeout_for_tool_explicit(
    name: &str,
    args: Option<&Value>,
    approval_timeout_secs: u32,
    merge_hint: Option<(u32, u64)>,
) -> Option<Duration> {
    let approval_wait = u64::from(approval_timeout_secs.clamp(15, 300));
    match name {
        "send_email" | "reply_email" | "forward_email" => {
            Some(Duration::from_secs(approval_wait + 95))
        }
        "delete_message" | "move_message" => Some(Duration::from_secs(approval_wait + 35)),
        "resolve_sync_divergence" => {
            let action = args
                .and_then(|a| a.get("action"))
                .and_then(Value::as_str)
                .unwrap_or("merge_upload");
            match action {
                "accept_server" | "keep_local_archive" => {
                    Some(Duration::from_secs(approval_wait + 180))
                }
                _ => {
                    // Bulk IMAP APPEND upload can span hundreds/thousands of `.eml` messages.
                    // Scale conservatively by item count and total bytes when preview data is
                    // available (10 min floor, 60 min cap), or fall back to a 30 min budget.
                    let upload_budget_secs = match merge_hint {
                        Some((count, bytes)) => {
                            let per_msg = u64::from(count).saturating_mul(5);
                            let by_size = bytes / (64 * 1024);
                            per_msg.saturating_add(by_size).clamp(600, 3_600)
                        }
                        None => 1_800,
                    };
                    Some(Duration::from_secs(approval_wait + upload_budget_secs))
                }
            }
        }
        "sync_now" => Some(Duration::from_secs(120)),
        "list_accounts"
        | "list_folders"
        | "search_messages"
        | "get_message"
        | "get_thread"
        | "extract_attachment"
        | "create_draft"
        | "create_reply_draft"
        | "update_draft"
        | "list_drafts"
        | "get_draft"
        | "set_message_flags"
        | "archive_message"
        | "list_labels"
        | "list_filters"
        | "manage_labels"
        | "list_sync_divergences" => Some(Duration::from_secs(30)),
        _ => None,
    }
}

fn proxy_timeout_for_request_with_hint(
    req: &Value,
    approval_timeout_secs: u32,
    merge_hint: Option<(u32, u64)>,
) -> Duration {
    if req.get("method").and_then(Value::as_str) == Some("tools/call")
        && let Some(name) = req
            .get("params")
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
    {
        let args = req.get("params").and_then(|p| p.get("arguments"));
        if let Some(dur) =
            proxy_timeout_for_tool_explicit(name, args, approval_timeout_secs, merge_hint)
        {
            return dur;
        }
    }
    Duration::from_secs(30)
}

fn proxy_timeout_for_request(req: &Value, approval_timeout_secs: u32) -> Duration {
    proxy_timeout_for_request_with_hint(req, approval_timeout_secs, None)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn process_stdio_line(
    ctx: &McpContext,
    use_proxy: bool,
    desktop_addr: &str,
    bearer_token: Option<&str>,
    require_auth: bool,
    session: &mut ProxySession,
    notification_tx: Option<&mpsc::UnboundedSender<String>>,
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

    let approval_timeout_secs = ctx.load_policy().limits.approval_timeout_secs;
    match forward_to_desktop_http(
        desktop_addr,
        bearer_token,
        session.session_id.as_deref(),
        trimmed,
        proxy_timeout_for_request(&req, approval_timeout_secs),
    )
    .await
    {
        ProxyOutcome::Response { body, session_id } => {
            if let Some(sid) = session_id {
                session.session_id = Some(sid);
            }
            Some(body)
        }
        ProxyOutcome::AcceptedNoBody { session_id } => {
            if let Some(sid) = session_id {
                session.session_id = Some(sid);
            }
            if method == "notifications/initialized"
                && !session.sse_started
                && let Some(ref sid) = session.session_id
                && let Some(tx) = notification_tx
            {
                session.sse_started = true;
                spawn_sse_forwarder(
                    desktop_addr.to_string(),
                    bearer_token.map(ToString::to_string),
                    sid.clone(),
                    session.sse_cancel.child_token(),
                    tx.clone(),
                );
            }
            None
        }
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
            let safety = classify_request_safety(&req);
            let tool_name = req
                .get("params")
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str);
            if is_notification {
                None
            } else {
                Some(jsonrpc_error(
                    id_val,
                    -32003,
                    format_uncertain_dispatch_error(safety, tool_name, &err),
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
                        format!(
                            "Desktop MCP proxy unreachable for send tool (refusing local fallback): {err}"
                        ),
                    ))
                }
            } else if session.session_id.is_none()
                && !probe_desktop_http(desktop_addr, bearer_token, require_auth).await
            {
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

async fn run_standalone_stdio<R, W>(
    ctx: McpContext,
    input: R,
    output: W,
) -> Result<(), Box<dyn std::error::Error>>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut reader = BufReader::new(input);
    let mut first_line = String::new();
    let first_trimmed = loop {
        first_line.clear();
        let n = reader.read_line(&mut first_line).await?;
        if n == 0 {
            return Ok(());
        }
        if !first_line.trim().is_empty() {
            break first_line.clone();
        }
    };

    let is_initialize = serde_json::from_str::<Value>(first_trimmed.trim())
        .ok()
        .and_then(|v| v.get("method").and_then(Value::as_str).map(|m| m == "initialize"))
        .unwrap_or(false);

    if is_initialize {
        let chained = std::io::Cursor::new(first_trimmed.into_bytes()).chain(reader);
        let running = serve_server(RustyFoxMcpServer::new(ctx), (chained, output)).await?;
        running.waiting().await?;
        return Ok(());
    }

    // Option M1 compatibility: legacy bare JSON-RPC lines without `initialize`
    let mut out = output;
    if let Some(resp) = handle_jsonrpc_line(&ctx, first_trimmed.trim()).await {
        out.write_all(resp.as_bytes()).await?;
        out.write_all(b"\n").await?;
        out.flush().await?;
    }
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
        if let Some(resp) = handle_jsonrpc_line(&ctx, trimmed).await {
            out.write_all(resp.as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = default_data_dir();
    let policy_path = default_policy_path();
    let standalone_only = std::env::var("RUSTYFOX_MCP_STANDALONE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let ctx = McpContext::new(data_dir, policy_path, "stdio")
        .with_require_existing_store(true)
        .with_test_password(std::env::var("RUSTYFOX_TEST_PASSWORD").ok());

    if standalone_only {
        return run_standalone_stdio(ctx, tokio::io::stdin(), tokio::io::stdout()).await;
    }

    let stdin = tokio::io::stdin();
    let stdout = Arc::new(Mutex::new(tokio::io::stdout()));
    let (notif_tx, mut notif_rx) = mpsc::unbounded_channel::<String>();

    let writer_stdout = Arc::clone(&stdout);
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = notif_rx.recv().await {
            let mut out = writer_stdout.lock().await;
            if out.write_all(msg.as_bytes()).await.is_err()
                || out.write_all(b"\n").await.is_err()
                || out.flush().await.is_err()
            {
                break;
            }
        }
    });

    let mut bridge = DynamicBridge::new(load_bearer_token(), reconnect_probe_interval());
    // Perform an initial startup probe so desktop-already-running sessions connect immediately.
    let init_policy = ctx.load_policy();
    if init_policy.server.http_enabled {
        let _ = bridge
            .try_connect_desktop(
                &init_policy.server.http_bind,
                init_policy.server.require_bearer_token,
                false,
                Some(&notif_tx),
            )
            .await;
    }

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

        if let Some(resp) = bridge.handle_line(&ctx, Some(&notif_tx), trimmed).await {
            let mut out = stdout.lock().await;
            out.write_all(resp.as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }

    let final_addr = ctx.load_policy().server.http_bind;
    bridge.shutdown(&final_addr).await;
    drop(notif_tx);
    let _ = writer_task.await;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_mcp_core::{
        MailboxChangeEvent, McpPolicy, policy::save_policy, spawn_embedded_http_server,
    };
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn stdio_proxy_detects_and_forwards_to_embedded_desktop_http() {
        let dir = std::env::temp_dir().join(format!("rustyfox_proxy_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = McpContext::new(dir.clone(), dir.join("mcp_policy.toml"), "http");
        let tok = "proxy-tok-1234567890123456789012";
        let handle = spawn_embedded_http_server(ctx, "127.0.0.1:0", tok.into())
            .await
            .unwrap();
        let addr = handle.bind_addr.to_string();

        assert!(probe_desktop_http(&addr, Some(tok), true).await);
        let req = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}"#;
        let outcome = forward_to_desktop_http(
            &addr,
            Some(tok),
            None,
            req,
            Duration::from_secs(5),
        )
        .await;
        match outcome {
            ProxyOutcome::Response { body, .. } => {
                assert!(body.contains("search_messages"));
                assert!(!body.contains("update_policy"));
            }
            other => panic!("expected ProxyOutcome::Response, got {other:?}"),
        }

        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stdio_proxy_forwards_session_subscribe_and_idle_sse_notifications() {
        let dir = std::env::temp_dir().join(format!("rustyfox_proxy_sse_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = McpContext::new(dir.clone(), dir.join("mcp_policy.toml"), "http");
        let _ = ctx.open_stores().unwrap();
        let bus = ctx.event_bus.clone();
        let tok = "proxy-sse-secret-token-0123456789abcdef";
        let handle = spawn_embedded_http_server(ctx.clone(), "127.0.0.1:0", tok.into())
            .await
            .unwrap();
        let addr = handle.bind_addr.to_string();

        let (notif_tx, mut notif_rx) = mpsc::unbounded_channel();
        let mut session = ProxySession::default();

        let init_resp = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some(tok),
            true,
            &mut session,
            Some(&notif_tx),
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"proxy-test","version":"1.0"}}}"#,
        )
        .await
        .expect("init resp");
        let init_json: Value = serde_json::from_str(&init_resp).unwrap();
        assert_eq!(init_json["result"]["protocolVersion"], "2025-11-25");
        assert!(session.session_id.is_some());

        let ack = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some(tok),
            true,
            &mut session,
            Some(&notif_tx),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#,
        )
        .await;
        assert!(ack.is_none());
        assert!(session.sse_started);

        // Give SSE GET listener a moment to open before subscribing/publishing
        tokio::time::sleep(Duration::from_millis(80)).await;

        let sub_resp = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some(tok),
            true,
            &mut session,
            Some(&notif_tx),
            r#"{"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{"uri":"rustyfox://mailbox/inbox"}}"#,
        )
        .await
        .expect("sub resp");
        let sub_json: Value = serde_json::from_str(&sub_resp).unwrap();
        assert!(sub_json.get("error").is_none());

        bus.publish(MailboxChangeEvent {
            account_id: "acc1".into(),
            newly_fetched_inbox_ids: vec!["m_new".into()],
            messages_fetched: 1,
        });

        let notif_line = timeout(Duration::from_secs(3), notif_rx.recv())
            .await
            .expect("notification timeout")
            .expect("notification channel closed");
        let notif_json: Value = serde_json::from_str(&notif_line).unwrap();
        assert_eq!(notif_json["method"], "notifications/resources/updated");
        assert_eq!(notif_json["params"]["uri"], "rustyfox://mailbox/inbox");

        session.abort();
        handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn standalone_stdio_serves_rmcp_initialize_and_legacy_compat() {
        let dir = std::env::temp_dir().join(format!("rustyfox_stdio_rmcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = McpContext::new(dir.clone(), dir.join("mcp_policy.toml"), "stdio");

        // 1. Legacy bare tools/call omits structuredContent
        let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"list_accounts\",\"arguments\":{}}}\n";
        let (out_writer, mut out_reader) = tokio::io::duplex(4096);
        run_standalone_stdio(ctx.clone(), std::io::Cursor::new(input.to_vec()), out_writer)
            .await
            .unwrap();
        let mut out_legacy = Vec::new();
        out_reader.read_to_end(&mut out_legacy).await.unwrap();
        let legacy_val: Value = serde_json::from_slice(&out_legacy).unwrap();
        assert_eq!(legacy_val["result"]["isError"], false);
        assert!(legacy_val["result"].get("structuredContent").is_none());

        // 2. Full rmcp initialize + tools/list + tools/call includes structuredContent & annotations
        let (c_read, mut s_write) = tokio::io::duplex(8192);
        let (mut s_read, c_write) = tokio::io::duplex(8192);
        let ctx_srv = ctx.clone();
        let srv_task = tokio::spawn(async move {
            run_standalone_stdio(ctx_srv, c_read, c_write).await.unwrap();
        });

        let payload = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#, "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#, "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_accounts","arguments":{}}}"#, "\n"
        );
        s_write.write_all(payload.as_bytes()).await.unwrap();
        let mut resp_reader = BufReader::new(&mut s_read);
        let mut line1 = String::new();
        resp_reader.read_line(&mut line1).await.unwrap();
        let v1: Value = serde_json::from_str(&line1).unwrap();
        assert_eq!(v1["result"]["protocolVersion"], "2025-11-25");

        let mut line2 = String::new();
        resp_reader.read_line(&mut line2).await.unwrap();
        let v2: Value = serde_json::from_str(&line2).unwrap();
        assert!(v2["result"]["structuredContent"]["accounts"].is_array());

        drop(s_write);
        let _ = srv_task.await;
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
        policy.permissions.allow_send = rustyfox_mcp_core::WritePermission::Allow;
        save_policy(&policy_path, &policy).unwrap();

        let ctx = McpContext::new(dir.clone(), policy_path, "stdio")
            .with_test_password(Some("pw".into()));

        let real_tok = "real-tok-123456789012345678901234";
        let handle = spawn_embedded_http_server(ctx.clone(), "127.0.0.1:0", real_tok.into())
            .await
            .unwrap();
        let addr = handle.bind_addr.to_string();
        let mut session = ProxySession::default();
        let resp_401 = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some("wrong-tok-12345678901234567890123"),
            true,
            &mut session,
            None,
            r#"{"jsonrpc":"2.0","id":42,"method":"tools/list","params":{}}"#,
        )
        .await
        .expect("error response");
        let v: Value = serde_json::from_str(&resp_401).unwrap();
        assert_eq!(v["id"], 42);
        assert_eq!(v["error"]["code"], -32002);
        handle.abort();

        let send_resp = process_stdio_line(
            &ctx,
            true,
            &addr,
            Some(real_tok),
            true,
            &mut session,
            None,
            r#"{"jsonrpc":"2.0","id":"send-9","method":"tools/call","params":{"name":"send_email","arguments":{"account_id":"acc1","to":["bob@163.com"],"subject":"s","text_body":"b"}}}"#,
        )
        .await
        .expect("send error response");
        let sv: Value = serde_json::from_str(&send_resp).unwrap();
        assert_eq!(sv["id"], "send-9");
        assert_eq!(sv["error"]["code"], -32003);
        let (store, _) = ctx.open_stores().unwrap();
        assert!(store.list_mcp_audit_log(10).unwrap().is_empty());

        assert_eq!(
            proxy_timeout_for_request(&json!({"method":"tools/call","params":{"name":"send_email"}}), 55),
            Duration::from_secs(150)
        );
        assert_eq!(
            proxy_timeout_for_request(&json!({"method":"tools/call","params":{"name":"delete_message"}}), 55),
            Duration::from_secs(90)
        );
        assert_eq!(
            proxy_timeout_for_request(&json!({"method":"tools/call","params":{"name":"move_message"}}), 120),
            Duration::from_secs(155)
        );
        assert_eq!(
            proxy_timeout_for_request(&json!({"method":"tools/call","params":{"name":"sync_now"}}), 55),
            Duration::from_secs(120)
        );
        assert_eq!(
            proxy_timeout_for_request(&json!({"method":"tools/call","params":{"name":"list_messages"}}), 55),
            Duration::from_secs(30)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_bearer_token_and_decodes_chunked_sse() {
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
        let chunked = b"d\r\ndata: {\"a\":1}\r\n1\r\n\n\r\n0\r\n\r\n";
        let decoded = String::from_utf8(decode_chunked_body(chunked).unwrap()).unwrap();
        assert_eq!(
            extract_json_payload_from_http_body(&decoded, true).as_deref(),
            Some("{\"a\":1}")
        );
    }

    #[tokio::test]
    async fn b4_uncertain_write_and_send_after_dispatch_never_retry() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = std::env::temp_dir().join(format!("rustyfox_b4_noretry_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();

        let policy_path = dir.join("mcp_policy.toml");
        let mut pol = McpPolicy::default();
        pol.server.http_bind = addr.clone();
        pol.server.http_enabled = true;
        pol.server.require_bearer_token = false;
        pol.permissions.allow_delete = rustyfox_mcp_core::WritePermission::Allow;
        pol.permissions.allow_send = rustyfox_mcp_core::WritePermission::Allow;
        save_policy(&policy_path, &pol).unwrap();

        let ctx = McpContext::new(dir.clone(), policy_path, "stdio");
        let _ = ctx.open_stores().unwrap();

        // Fake server that reads request bytes then abruptly closes connection (simulating crash mid-request).
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);
        let srv = tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                drop(s);
            }
        });

        let mut bridge = DynamicBridge::new(None, Duration::from_secs(60));
        bridge.proxy_active = true;
        bridge.session.session_id = Some("sid-1".into());

        // 1. Uncertain write (delete_message) must fail with -32003 and make exactly 1 attempt (no retry)
        let del_resp = bridge
            .handle_line(
                &ctx,
                None,
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"delete_message","arguments":{"message_id":"m1"}}}"#,
            )
            .await
            .expect("error");
        let del_v: Value = serde_json::from_str(&del_resp).unwrap();
        assert_eq!(del_v["error"]["code"], -32003);
        assert_eq!(hits.load(Ordering::SeqCst), 1, "uncertain write must never retry");

        // 2. Uncertain send (send_email) must fail with -32003 and make exactly 1 attempt (no retry, no fallback)
        bridge.proxy_active = true;
        bridge.session.session_id = Some("sid-2".into());
        let send_resp = bridge
            .handle_line(
                &ctx,
                None,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"send_email","arguments":{"account_id":"acc1","to":["bob@example.test"],"subject":"hi","text_body":"body"}}}"#,
            )
            .await
            .expect("error");
        let send_v: Value = serde_json::from_str(&send_resp).unwrap();
        assert_eq!(send_v["error"]["code"], -32003);
        assert_eq!(hits.load(Ordering::SeqCst), 2, "uncertain send must never retry");

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_registered_tools_match_proxy_safety_and_timeout_rules() {
        let tools = rustyfox_mcp_core::tool_definitions();
        assert!(!tools.is_empty(), "tool_definitions must not be empty");
        for tool in &tools {
            let name = tool.name.as_ref();
            let safety = classify_tool_safety_explicit(name, None).unwrap_or_else(|| {
                panic!("registered MCP tool `{name}` missing explicit safety classification")
            });
            let timeout =
                proxy_timeout_for_tool_explicit(name, None, 55, None).unwrap_or_else(|| {
                    panic!("registered MCP tool `{name}` missing explicit proxy timeout")
                });
            assert!(timeout >= Duration::from_secs(30));

            if tool
                .annotations
                .as_ref()
                .and_then(|a| a.read_only_hint)
                == Some(true)
            {
                assert_eq!(
                    safety,
                    RequestSafety::ReadOnly,
                    "read-only tool `{name}` must be classified as ReadOnly"
                );
            }
        }

        // Verify resolve_sync_divergence timeouts scale for bulk merge_upload and exceed approval wait.
        let req_merge = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "resolve_sync_divergence",
                "arguments": { "folder_id": "f1", "action": "merge_upload" }
            }
        });
        assert_eq!(
            proxy_timeout_for_request(&req_merge, 55),
            Duration::from_secs(55 + 1_800)
        );
        // Small batch uses 10-min floor; huge batch scales up to 60-min cap.
        assert_eq!(
            proxy_timeout_for_request_with_hint(&req_merge, 55, Some((10, 1024 * 1024))),
            Duration::from_secs(55 + 600)
        );
        assert_eq!(
            proxy_timeout_for_request_with_hint(&req_merge, 55, Some((500, 200 * 1024 * 1024))),
            Duration::from_secs(55 + 3_600)
        );

        let req_accept = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "resolve_sync_divergence",
                "arguments": { "folder_id": "f1", "action": "accept_server" }
            }
        });
        assert_eq!(
            proxy_timeout_for_request(&req_accept, 55),
            Duration::from_secs(55 + 180)
        );

        // Uncertain post-dispatch timeout message must warn not to blindly retry.
        let write_msg = format_uncertain_dispatch_error(
            RequestSafety::WriteTool,
            Some("resolve_sync_divergence"),
            "upstream response timeout",
        );
        assert!(write_msg.contains("may still be running"));
        assert!(write_msg.contains("Do NOT blindly retry"));

        let send_msg = format_uncertain_dispatch_error(
            RequestSafety::SendTool,
            Some("send_email"),
            "upstream response timeout",
        );
        assert!(send_msg.contains("Do NOT automatically retry"));
    }
}

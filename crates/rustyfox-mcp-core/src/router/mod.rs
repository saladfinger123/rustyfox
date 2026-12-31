use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use chrono::Utc;
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        GetSkillRequestParams, GetSkillResult, Implementation, InitializeResult,
        ListResourceTemplatesResult, ListResourcesResult, ListSkillsResult, ListToolsResult,
        PaginatedRequestParams, ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse,
        ReadResourceResult, ResourceUpdatedNotificationParam, ResourcesCapability,
        SKILLS_EXTENSION_ID, ServerCapabilities, ServerConfig, SubscribeRequestParams,
        UnsubscribeRequestParams,
    },
    service::{Peer, RequestContext},
};
use rustyfox_proto::sync::SyncCancelRegistry;
use rustyfox_storage::{
    EmlStore, McpAuditRecord, PooledStorage, StoragePool, StorageStore,
    WindowsCredentialStore, eml_store::hex_sha256,
};
use serde_json::{Value, json};
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

use crate::{
    approval::McpApprovalBroker,
    events::{MailboxChangeEvent, McpEventBus},
    policy::{McpPolicy, load_or_default_policy},
};

mod authz;
mod resources;
pub(crate) mod schema;
mod tools_async;
mod tools_sync;

#[cfg(test)]
mod tests;

const PROTOCOL_VERSION: &str = "2025-11-25";

pub type SyncLockMap = Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>;

#[derive(Debug, Clone)]
pub enum StoreOpenError {
    MissingDataDir(String),
    Other(String),
}

impl std::fmt::Display for StoreOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingDataDir(msg) | Self::Other(msg) => f.write_str(msg),
        }
    }
}

#[derive(Clone)]
pub struct McpContext {
    pub data_dir: PathBuf,
    pub policy_path: PathBuf,
    pub transport_name: String,
    /// When `true` (standalone stdio MCP), refuse to create a brand-new database or `Mail/`
    /// directory if `<data_dir>/rustyfox.db` does not already exist.
    pub require_existing_store: bool,
    /// Optional password override used only in headless tests / app-replay gates.
    pub test_password_override: Option<String>,
    pub db_pool: StoragePool,
    pub event_bus: McpEventBus,
    pub sync_locks: SyncLockMap,
    pub sync_cancels: SyncCancelRegistry,
    pub global_storage_lock: Arc<tokio::sync::RwLock<()>>,
    /// Present only when hosted inside the running desktop application (never in standalone stdio).
    pub approval_broker: Option<McpApprovalBroker>,
}

impl McpContext {
    pub fn new(
        data_dir: PathBuf,
        policy_path: PathBuf,
        transport_name: impl Into<String>,
    ) -> Self {
        let db_pool = StoragePool::for_data_dir(&data_dir);
        Self {
            data_dir,
            policy_path,
            transport_name: transport_name.into(),
            require_existing_store: false,
            test_password_override: None,
            db_pool,
            event_bus: McpEventBus::default(),
            sync_locks: Arc::new(Mutex::new(HashMap::new())),
            sync_cancels: SyncCancelRegistry::new(),
            global_storage_lock: Arc::new(tokio::sync::RwLock::new(())),
            approval_broker: None,
        }
    }

    pub fn with_require_existing_store(mut self, require: bool) -> Self {
        self.require_existing_store = require;
        self
    }

    pub fn with_approval_broker(mut self, broker: McpApprovalBroker) -> Self {
        self.approval_broker = Some(broker);
        self
    }

    pub fn with_pool(mut self, db_pool: StoragePool) -> Self {
        self.db_pool = db_pool;
        self
    }

    pub fn with_event_bus(mut self, event_bus: McpEventBus) -> Self {
        self.event_bus = event_bus;
        self
    }

    pub fn with_sync_locks(mut self, sync_locks: SyncLockMap) -> Self {
        self.sync_locks = sync_locks;
        self
    }

    pub fn with_sync_cancels(mut self, sync_cancels: SyncCancelRegistry) -> Self {
        self.sync_cancels = sync_cancels;
        self
    }

    pub fn with_global_storage_lock(
        mut self,
        global_storage_lock: Arc<tokio::sync::RwLock<()>>,
    ) -> Self {
        self.global_storage_lock = global_storage_lock;
        self
    }

    pub fn account_sync_lock(&self, account_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self.sync_locks.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(account_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    pub fn with_test_password(mut self, password: Option<String>) -> Self {
        self.test_password_override = password;
        self
    }

    pub fn open_stores_checked(&self) -> Result<(PooledStorage, EmlStore), StoreOpenError> {
        if self.require_existing_store {
            let db_path = self.db_pool.db_path();
            if !db_path.is_file() {
                return Err(StoreOpenError::MissingDataDir(format!(
                    "RustyFox mailbox database not found at {}. Standalone MCP will not create an empty database. Launch RustyFox Desktop first, or set RUSTYFOX_DATA_DIR to an existing data directory.",
                    db_path.display()
                )));
            }
            let eml = EmlStore::open_lazy(&self.data_dir);
            let db = self
                .db_pool
                .get()
                .map_err(|e| StoreOpenError::Other(e.to_string()))?;
            return Ok((db, eml));
        }
        let eml = EmlStore::new(&self.data_dir).map_err(|e| StoreOpenError::Other(e.to_string()))?;
        let db = self
            .db_pool
            .get()
            .map_err(|e| StoreOpenError::Other(e.to_string()))?;
        Ok((db, eml))
    }

    pub fn open_stores(&self) -> Result<(PooledStorage, EmlStore), String> {
        self.open_stores_checked().map_err(|e| e.to_string())
    }

    pub fn load_policy(&self) -> McpPolicy {
        load_or_default_policy(&self.policy_path).unwrap_or_else(|_| McpPolicy::fail_closed())
    }

    pub(super) fn secret_for_account(&self, account_id: &str) -> String {
        if let Some(ref pw) = self.test_password_override {
            return pw.clone();
        }
        WindowsCredentialStore
            .get(&format!("account:{account_id}"))
            .unwrap_or_default()
    }
}

struct SubscriptionState {
    uris: RwLock<HashSet<String>>,
    watcher_started: AtomicBool,
    cancel: CancellationToken,
}

impl Drop for SubscriptionState {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Clone)]
pub struct RustyFoxMcpServer {
    ctx: McpContext,
    sub_state: Arc<SubscriptionState>,
}

impl RustyFoxMcpServer {
    pub fn new(ctx: McpContext) -> Self {
        Self {
            ctx,
            sub_state: Arc::new(SubscriptionState {
                uris: RwLock::new(HashSet::new()),
                watcher_started: AtomicBool::new(false),
                cancel: CancellationToken::new(),
            }),
        }
    }

    fn ensure_subscription_watcher(&self, peer: Peer<RoleServer>) {
        if self
            .sub_state
            .watcher_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let mut rx = self.ctx.event_bus.subscribe();
        let ctx = self.ctx.clone();
        let cancel = self.sub_state.cancel.clone();
        let weak_state = Arc::downgrade(&self.sub_state);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    recv = rx.recv() => {
                        let evt = match recv {
                            Ok(e) => e,
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        };
                        let Some(state) = weak_state.upgrade() else {
                            break;
                        };
                        if !dispatch_mailbox_change_to_peer(&ctx, &state.uris, &peer, evt).await {
                            break;
                        }
                    }
                }
            }
        });
    }
}

async fn dispatch_mailbox_change_to_peer(
    ctx: &McpContext,
    uris_lock: &RwLock<HashSet<String>>,
    peer: &Peer<RoleServer>,
    evt: MailboxChangeEvent,
) -> bool {
    let subscribed: Vec<String> = {
        let guard = uris_lock.read().await;
        if guard.is_empty() {
            return true;
        }
        guard.iter().cloned().collect()
    };

    let ctx_pol = ctx.clone();
    let aid = evt.account_id.clone();
    let is_http = ctx.transport_name == "http";
    let (http_enabled, allowed) = tokio::task::spawn_blocking(move || {
        let policy = ctx_pol.load_policy();
        let http_ok = !is_http || policy.server.http_enabled;
        (
            http_ok,
            http_ok && policy.permissions.allow_read && policy.is_account_allowed(&aid),
        )
    })
    .await
    .unwrap_or((false, false));

    if !http_enabled {
        // Stop pushing SSE notifications immediately when HTTP server is disabled by policy.
        return false;
    }
    if !allowed {
        return true;
    }

    let account_inbox_uri = format!("rustyfox://account/{}/inbox", evt.account_id);
    for uri in subscribed {
        let matches = uri == "rustyfox://mailbox/inbox"
            || uri == "rustyfox://accounts"
            || uri == account_inbox_uri;
        if matches
            && peer
                .notify_resource_updated(ResourceUpdatedNotificationParam::new(uri))
                .await
                .is_err()
        {
            return false;
        }
    }
    true
}

fn map_legacy_err((code, message): (i32, String)) -> McpError {
    match code {
        -32602 => McpError::invalid_params(message, None),
        -32601 => McpError::method_not_found::<rmcp::model::CallToolRequestMethod>(),
        -32004 => McpError::resource_not_found(message, None),
        -32001 => McpError::invalid_request(message, None),
        _ => McpError::internal_error(message, None),
    }
}

impl ServerHandler for RustyFoxMcpServer {
    fn get_info(&self) -> ServerConfig {
        let mut res_cap = ResourcesCapability::default();
        res_cap.subscribe = Some(true);
        res_cap.list_changed = Some(false);
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources_with(res_cap)
            .enable_skills()
            .build();
        let mut info = InitializeResult::new(capabilities);
        info.protocol_version = ProtocolVersion::V_2025_11_25;
        info.server_info = Implementation::new("rustyfox-mcp", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(crate::skill::MCP_SERVER_INSTRUCTIONS.to_string());
        info
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        static VERSIONS: &[ProtocolVersion] = &[
            ProtocolVersion::V_2025_03_26,
            ProtocolVersion::V_2025_06_18,
            ProtocolVersion::V_2025_11_25,
        ];
        Cow::Borrowed(VERSIONS)
    }

    async fn list_skills(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListSkillsResult, McpError> {
        Ok(ListSkillsResult::with_all_items(vec![
            crate::skill::bundled_sep2640_skill(),
        ]))
    }

    async fn get_skill(
        &self,
        request: GetSkillRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetSkillResult, McpError> {
        if request.uri == crate::skill::RUSTYFOX_SKILL_URI {
            Ok(GetSkillResult::new(crate::skill::bundled_sep2640_skill()))
        } else {
            Err(McpError::invalid_params(
                format!("unknown skill {}", request.uri),
                None,
            ))
        }
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(schema::tool_definitions()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let args = Value::Object(request.arguments.unwrap_or_default());
        let name = request.name.as_ref();
        // MCP 2025-03-26 predates `structuredContent`; omit it for 2025-03-26 peers so we never
        // duplicate payload or send unsupported fields.
        let include_structured = context
            .peer
            .peer_info()
            .is_none_or(|info| info.protocol_version.as_str() >= ProtocolVersion::V_2025_06_18.as_str());
        let result_val = dispatch_tool_call_inner(
            &self.ctx,
            name,
            &args,
            include_structured,
            Some(context.ct),
        )
        .await
        .map_err(map_legacy_err)?;

        let is_err = result_val
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_err {
            let msg = result_val
                .get("content")
                .and_then(|c| c.get(0))
                .and_then(|item| item.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("Tool execution failed");
            return Ok(CallToolResult::error(vec![ContentBlock::text(msg)]).into());
        }
        let text = result_val
            .get("content")
            .and_then(|c| c.get(0))
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_default();

        if !include_structured {
            return Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into());
        }

        let structured = result_val
            .get("structuredContent")
            .cloned()
            .unwrap_or(Value::Null);
        let mut res = CallToolResult::structured(structured);
        res.content = vec![ContentBlock::text(text)];
        Ok(res.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult::with_all_items(
            schema::resource_definitions(),
        ))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        Ok(ListResourceTemplatesResult::with_all_items(
            schema::resource_template_definitions(),
        ))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let contents = resources::read_resource_contents(&self.ctx, &request.uri)
            .await
            .map_err(map_legacy_err)?;
        Ok(ReadResourceResult::new(contents).into())
    }

    async fn subscribe(
        &self,
        request: SubscribeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        resources::authorize_subscribe_uri(&self.ctx, &request.uri)
            .await
            .map_err(map_legacy_err)?;
        self.sub_state.uris.write().await.insert(request.uri);
        self.ensure_subscription_watcher(context.peer);
        Ok(())
    }

    async fn unsubscribe(
        &self,
        request: UnsubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<(), McpError> {
        self.sub_state.uris.write().await.remove(&request.uri);
        Ok(())
    }
}

pub async fn handle_jsonrpc_line(ctx: &McpContext, line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let req: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => {
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                })
                .to_string(),
            );
        }
    };
    handle_jsonrpc_value(ctx, req)
        .await
        .map(|resp| resp.to_string())
}

pub async fn handle_jsonrpc_value(ctx: &McpContext, req: Value) -> Option<Value> {
    handle_jsonrpc_value_compat(ctx, req, false).await
}

pub async fn handle_jsonrpc_value_compat(
    ctx: &McpContext,
    req: Value,
    include_structured: bool,
) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // JSON-RPC notifications (no id) require no response
    if id.is_none() && method.starts_with("notifications/") {
        return None;
    }
    let id_val = id.unwrap_or(Value::Null);

    let result = match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            let negotiated = match requested {
                "2025-03-26" | "2025-06-18" | "2025-11-25" => requested,
                _ => PROTOCOL_VERSION,
            };
            Ok(json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": true, "listChanged": false },
                    "extensions": {
                        SKILLS_EXTENSION_ID: {}
                    }
                },
                "serverInfo": {
                    "name": "rustyfox-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": crate::skill::MCP_SERVER_INSTRUCTIONS
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": schema::tool_definitions() })),
        "tools/call" => dispatch_tool_call(ctx, params, include_structured).await,
        "resources/list" => Ok(json!({ "resources": schema::resource_definitions() })),
        "resources/templates/list" => {
            Ok(json!({ "resourceTemplates": schema::resource_template_definitions() }))
        }
        "resources/read" => resources::dispatch_resource_read(ctx, params).await,
        "skills/list" => Ok(json!({
            "skills": [crate::skill::bundled_sep2640_skill()]
        })),
        "skills/get" => {
            let uri = params
                .get("uri")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing skill uri".to_string()));
            match uri {
                Ok(u) if u == crate::skill::RUSTYFOX_SKILL_URI => Ok(json!({
                    "skill": crate::skill::bundled_sep2640_skill()
                })),
                Ok(u) => Err((-32602, format!("unknown skill {u}"))),
                Err(e) => Err(e),
            }
        }
        "resources/subscribe" => {
            let uri = params
                .get("uri")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing resource uri".to_string()));
            match uri {
                Ok(u) => resources::authorize_subscribe_uri(ctx, u).await.map(|()| json!({})),
                Err(e) => Err(e),
            }
        }
        "resources/unsubscribe" => Ok(json!({})),
        other => Err((-32601, format!("Method not found: {other}"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id_val, "result": res }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": { "code": code, "message": message }
        }),
    })
}

/// Byte threshold above which `structuredContent`-capable tool replies avoid duplicating the full
/// JSON payload verbatim inside `content[0].text`, emitting a concise summary pointer instead.
pub const COMPACT_TEXT_DUP_THRESHOLD_BYTES: usize = 4_096;

fn tool_ok(payload: Value, include_structured: bool) -> Value {
    if include_structured {
        let compact = serde_json::to_string(&payload).unwrap_or_default();
        let text = if compact.len() <= COMPACT_TEXT_DUP_THRESHOLD_BYTES {
            compact
        } else {
            format!(
                "Structured result ({} bytes) returned in structuredContent. Read fields from structuredContent (untrusted email boundaries are preserved inside structuredContent).",
                compact.len()
            )
        };
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": payload,
            "isError": false
        })
    } else {
        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
        json!({
            "content": [{ "type": "text", "text": text }],
            "isError": false
        })
    }
}

pub(super) fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

pub(super) fn parse_tool_input<T: serde::de::DeserializeOwned>(
    tool_name: &str,
    args: &Value,
    format_hint: &str,
) -> Result<T, (i32, String)> {
    let normalized = match args {
        Value::Null => json!({}),
        Value::Object(_) => args.clone(),
        other => {
            let kind = match other {
                Value::Bool(_) => "boolean",
                Value::Number(_) => "number",
                Value::String(_) => "string",
                Value::Array(_) => "array",
                Value::Null | Value::Object(_) => unreachable!(),
            };
            return Err((
                -32602,
                format!(
                    "Invalid parameters for `{tool_name}`: expected a JSON object, got {kind}. {format_hint}"
                ),
            ));
        }
    };
    serde_json::from_value(normalized).map_err(|e| {
        (
            -32602,
            format!("Invalid parameters for `{tool_name}`: {e}. {format_hint}"),
        )
    })
}

pub(super) fn require_non_empty_param<'a>(
    tool_name: &str,
    field: &str,
    value: &'a str,
    format_hint: &str,
) -> Result<&'a str, (i32, String)> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err((
            -32602,
            format!(
                "Invalid parameters for `{tool_name}`: `{field}` must be a non-empty string. {format_hint}"
            ),
        ));
    }
    Ok(trimmed)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn audit(
    store: &StorageStore,
    ctx: &McpContext,
    tool_name: &str,
    account_id: Option<&str>,
    args: &Value,
    allowed: bool,
    outcome: &str,
    detail: &str,
) -> Result<(), (i32, String)> {
    let args_digest = hex_sha256(args.to_string().as_bytes());
    store
        .record_mcp_audit(&McpAuditRecord {
            ts: Utc::now().timestamp(),
            transport: &ctx.transport_name,
            tool_name,
            account_id,
            args_digest: &args_digest[..16],
            allowed,
            outcome,
            detail,
        })
        .map_err(|e| (-32000, format!("Audit log write failed: {e}")))
}

async fn dispatch_tool_call(
    ctx: &McpContext,
    params: Value,
    include_structured: bool,
) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing tool name".to_string()))?
        .to_string();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    dispatch_tool_call_inner(ctx, &name, &args, include_structured, None).await
}

async fn dispatch_tool_call_inner(
    ctx: &McpContext,
    name: &str,
    args: &Value,
    include_structured: bool,
    cancel: Option<CancellationToken>,
) -> Result<Value, (i32, String)> {
    match name {
        "send_email" | "reply_email" | "forward_email" => {
            return tools_async::handle_send_family(ctx, name, args, include_structured, cancel)
                .await;
        }
        "delete_message" => {
            return tools_async::handle_delete_message(ctx, args, include_structured, cancel).await;
        }
        "move_message" => {
            return tools_async::handle_move_message(ctx, args, include_structured, cancel).await;
        }
        "sync_now" => {
            return tools_async::handle_sync_now(ctx, args, include_structured).await;
        }
        _ => {}
    }

    let ctx_clone = ctx.clone();
    let name_owned = name.to_string();
    let args_owned = args.clone();
    tokio::task::spawn_blocking(move || {
        tools_sync::dispatch_sync_tool(&ctx_clone, &name_owned, &args_owned, include_structured)
    })
    .await
    .map_err(|e| (-32000, e.to_string()))?
}

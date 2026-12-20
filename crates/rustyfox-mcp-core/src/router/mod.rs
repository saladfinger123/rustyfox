use std::path::PathBuf;

use chrono::Utc;
use rustyfox_storage::{
    EmlStore, McpAuditRecord, PooledStorage, SecretStore, StoragePool, StorageStore,
    WindowsCredentialStore, eml_store::hex_sha256,
};
use serde_json::{Value, json};

use crate::policy::{McpPolicy, load_or_default_policy};

mod authz;
mod resources;
mod schema;
mod tools_async;
mod tools_sync;

#[cfg(test)]
mod tests;

const PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Clone)]
pub struct McpContext {
    pub data_dir: PathBuf,
    pub policy_path: PathBuf,
    pub transport_name: String,
    /// Optional password override used only in headless tests / app-replay gates.
    pub test_password_override: Option<String>,
    pub db_pool: StoragePool,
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
            test_password_override: None,
            db_pool,
        }
    }

    pub fn with_pool(mut self, db_pool: StoragePool) -> Self {
        self.db_pool = db_pool;
        self
    }

    pub fn with_test_password(mut self, password: Option<String>) -> Self {
        self.test_password_override = password;
        self
    }

    pub fn open_stores(&self) -> Result<(PooledStorage, EmlStore), String> {
        let eml = EmlStore::new(&self.data_dir).map_err(|e| e.to_string())?;
        let db = self.db_pool.get().map_err(|e| e.to_string())?;
        Ok((db, eml))
    }

    pub fn load_policy(&self) -> McpPolicy {
        load_or_default_policy(&self.policy_path).unwrap_or_default()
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
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false }
            },
            "serverInfo": {
                "name": "rustyfox-mcp",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": schema::tool_definitions() })),
        "tools/call" => dispatch_tool_call(ctx, params).await,
        "resources/list" => Ok(json!({ "resources": schema::resource_definitions() })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": schema::resource_template_definitions() })),
        "resources/read" => resources::dispatch_resource_read(ctx, params).await,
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

fn tool_ok(payload: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default() }],
        "isError": false
    })
}

pub(super) fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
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

async fn dispatch_tool_call(ctx: &McpContext, params: Value) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing tool name".to_string()))?
        .to_string();
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    match name.as_str() {
        "send_email" | "reply_email" | "forward_email" => {
            return tools_async::handle_send_family(ctx, &name, &args).await;
        }
        "sync_now" => {
            return tools_async::handle_sync_now(ctx, &args).await;
        }
        _ => {}
    }

    let ctx_clone = ctx.clone();
    tokio::task::spawn_blocking(move || tools_sync::dispatch_sync_tool(&ctx_clone, &name, &args))
        .await
        .map_err(|e| (-32000, e.to_string()))?
}

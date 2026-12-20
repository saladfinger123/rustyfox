use std::path::PathBuf;

use base64::Engine;
use chrono::Utc;
use rustyfox_core::{
    eml::{ParseEmlParams, parse_eml_bytes},
    model::{Draft, FolderRole},
};
use rustyfox_proto::{
    smtp::{OutgoingEmail, build_mime_message, send_email},
    sync::sync_account_imap,
};
use rustyfox_storage::{
    EmlStore, McpAuditRecord, SecretStore, StorageStore, WindowsCredentialStore,
    eml_store::hex_sha256,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::policy::{McpPolicy, load_or_default_policy};

const PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Clone)]
pub struct McpContext {
    pub data_dir: PathBuf,
    pub policy_path: PathBuf,
    pub transport_name: String,
    /// Optional password override used only in headless tests / app-replay gates.
    pub test_password_override: Option<String>,
}

impl McpContext {
    pub fn open_stores(&self) -> Result<(StorageStore, EmlStore), String> {
        let eml = EmlStore::new(&self.data_dir).map_err(|e| e.to_string())?;
        let db = StorageStore::open_file(&self.data_dir.join("rustyfox.db"))
            .map_err(|e| e.to_string())?;
        Ok((db, eml))
    }

    pub fn load_policy(&self) -> McpPolicy {
        load_or_default_policy(&self.policy_path).unwrap_or_default()
    }

    fn secret_for_account(&self, account_id: &str) -> String {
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
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => dispatch_tool_call(ctx, params).await,
        "resources/list" => Ok(json!({ "resources": resource_definitions() })),
        "resources/read" => dispatch_resource_read(ctx, params),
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

fn tool_definitions() -> Value {
    // Note: Intentionally exposes ZERO tools to modify `mcp_policy.toml`.
    json!([
        {
            "name": "list_accounts",
            "description": "List configured RustyFox IMAP and LocalArchive accounts.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_folders",
            "description": "List folders and unread counts for an account.",
            "inputSchema": {
                "type": "object",
                "properties": { "account_id": { "type": "string" } },
                "required": ["account_id"]
            }
        },
        {
            "name": "search_messages",
            "description": "Search messages with RustyFox query syntax (from:, label:, has:attachment, is:unread, 1-2 char CJK & 3+ char FTS5).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "default": 50 }
                },
                "required": ["query"]
            }
        },
        {
            "name": "get_message",
            "description": "Read a single message's headers, text/HTML body, and attachment metadata.",
            "inputSchema": {
                "type": "object",
                "properties": { "message_id": { "type": "string" } },
                "required": ["message_id"]
            }
        },
        {
            "name": "get_thread",
            "description": "Return all messages in a conversation thread ordered chronologically.",
            "inputSchema": {
                "type": "object",
                "properties": { "thread_id": { "type": "string" } },
                "required": ["thread_id"]
            }
        },
        {
            "name": "extract_attachment",
            "description": "Extract an attachment from its SSOT .eml file (returns base64 or saves to output_path).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "part_index": { "type": "integer", "default": 0 },
                    "output_path": { "type": "string" }
                },
                "required": ["message_id"]
            }
        },
        {
            "name": "create_draft",
            "description": "Create a local email draft.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "account_id": { "type": "string" },
                    "to": { "type": "string" },
                    "cc": { "type": "string" },
                    "subject": { "type": "string" },
                    "text_body": { "type": "string" },
                    "html_body": { "type": "string" },
                    "in_reply_to": { "type": "string" }
                },
                "required": ["account_id", "subject", "text_body"]
            }
        },
        {
            "name": "update_draft",
            "description": "Update an existing local draft.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "draft_id": { "type": "string" },
                    "to": { "type": "string" },
                    "cc": { "type": "string" },
                    "subject": { "type": "string" },
                    "text_body": { "type": "string" },
                    "html_body": { "type": "string" }
                },
                "required": ["draft_id"]
            }
        },
        {
            "name": "set_message_flags",
            "description": "Mark message read/unread or starred/unstarred (requires allow_mark_read_flag).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "is_read": { "type": "boolean" },
                    "is_starred": { "type": "boolean" }
                },
                "required": ["message_id"]
            }
        },
        {
            "name": "move_message",
            "description": "Move a message to another folder (requires allow_move_archive_label).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "target_folder_id": { "type": "string" }
                },
                "required": ["message_id", "target_folder_id"]
            }
        },
        {
            "name": "archive_message",
            "description": "Move a message to the account's Archive folder (requires allow_move_archive_label).",
            "inputSchema": {
                "type": "object",
                "properties": { "message_id": { "type": "string" } },
                "required": ["message_id"]
            }
        },
        {
            "name": "list_labels",
            "description": "List all labels with color and message/unread counts (requires allow_read).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_filters",
            "description": "List configured mail filter rules in priority order (requires allow_read).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "manage_labels",
            "description": "Add or remove a label on one or more messages (requires allow_move_archive_label).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "message_ids": { "type": "array", "items": { "type": "string" } },
                    "action": { "type": "string", "enum": ["add", "remove"] },
                    "label": { "type": "string" }
                },
                "required": ["action", "label"]
            }
        },
        {
            "name": "delete_message",
            "description": "Move message to Trash, or permanently delete only when permanent=true and allow_permanent_delete=true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "permanent": { "type": "boolean", "default": false }
                },
                "required": ["message_id"]
            }
        },
        {
            "name": "send_email",
            "description": "Send an email via SMTP (requires allow_send=true and honors rolling hourly rate limit).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "account_id": { "type": "string" },
                    "to": { "type": "array", "items": { "type": "string" } },
                    "cc": { "type": "array", "items": { "type": "string" } },
                    "subject": { "type": "string" },
                    "text_body": { "type": "string" },
                    "html_body": { "type": "string" }
                },
                "required": ["account_id", "to", "subject", "text_body"]
            }
        },
        {
            "name": "reply_email",
            "description": "Reply to an existing message via SMTP (requires allow_send=true).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "text_body": { "type": "string" },
                    "html_body": { "type": "string" }
                },
                "required": ["message_id", "text_body"]
            }
        },
        {
            "name": "forward_email",
            "description": "Forward an existing message via SMTP (requires allow_send=true).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "to": { "type": "array", "items": { "type": "string" } },
                    "note": { "type": "string" }
                },
                "required": ["message_id", "to"]
            }
        },
        {
            "name": "sync_now",
            "description": "Trigger incremental IMAP sync for an online IMAP account.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "account_id": { "type": "string" },
                    "max_per_folder": { "type": "integer", "default": 200 }
                },
                "required": ["account_id"]
            }
        }
    ])
}

fn resource_definitions() -> Value {
    json!([
        {
            "uri": "rustyfox://accounts",
            "name": "Configured Accounts",
            "mimeType": "application/json"
        },
        {
            "uri": "rustyfox://policy",
            "name": "Effective MCP Policy & Recent Audit Log",
            "mimeType": "application/json"
        }
    ])
}

fn dispatch_resource_read(ctx: &McpContext, params: Value) -> Result<Value, (i32, String)> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing resource uri".to_string()))?;
    let policy = ctx.load_policy();
    if !policy.permissions.allow_read {
        return Err((-32001, "MCP policy denies allow_read".to_string()));
    }
    let (store, _) = ctx.open_stores().map_err(|e| (-32000, e))?;

    if uri == "rustyfox://accounts" {
        let accounts = store.list_accounts().map_err(|e| (-32000, e.to_string()))?;
        let text = serde_json::to_string_pretty(&accounts).unwrap_or_default();
        return Ok(json!({
            "contents": [{ "uri": uri, "mimeType": "application/json", "text": text }]
        }));
    }
    if uri == "rustyfox://policy" {
        let audit = store
            .list_mcp_audit_log(20)
            .map_err(|e| (-32000, e.to_string()))?;
        let text = serde_json::to_string_pretty(&json!({ "policy": policy, "recent_audit": audit }))
            .unwrap_or_default();
        return Ok(json!({
            "contents": [{ "uri": uri, "mimeType": "application/json", "text": text }]
        }));
    }
    if let Some(msg_id) = uri.strip_prefix("rustyfox://message/") {
        let detail = store
            .get_message_detail(msg_id)
            .map_err(|e| (-32000, e.to_string()))?
            .ok_or((-32004, format!("message not found: {msg_id}")))?;
        let md = format!(
            "# {}\n\n- From: {} <{}>\n- To: {}\n- Date: {}\n\n{}\n",
            detail.header.subject,
            detail.header.from_name.as_deref().unwrap_or(""),
            detail.header.from_addr,
            detail.header.to_addrs,
            detail.header.date_ts,
            detail.text_body
        );
        return Ok(json!({
            "contents": [{ "uri": uri, "mimeType": "text/markdown", "text": md }]
        }));
    }
    Err((-32004, format!("Unknown resource URI: {uri}")))
}

fn tool_ok(payload: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_default() }],
        "isError": false
    })
}

fn tool_err(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

#[allow(clippy::too_many_arguments)]
fn audit(
    store: &StorageStore,
    ctx: &McpContext,
    tool_name: &str,
    account_id: Option<&str>,
    args: &Value,
    allowed: bool,
    outcome: &str,
    detail: &str,
) {
    let args_digest = hex_sha256(args.to_string().as_bytes());
    let _ = store.record_mcp_audit(&McpAuditRecord {
        ts: Utc::now().timestamp(),
        transport: &ctx.transport_name,
        tool_name,
        account_id,
        args_digest: &args_digest[..16],
        allowed,
        outcome,
        detail,
    });
}

async fn dispatch_tool_call(ctx: &McpContext, params: Value) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing tool name".to_string()))?;
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let policy = ctx.load_policy();

    match name {
        "send_email" | "reply_email" | "forward_email" => {
            return handle_send_family(ctx, &policy, name, &args).await;
        }
        "sync_now" => {
            return handle_sync_now(ctx, &policy, &args).await;
        }
        _ => {}
    }

    let (store, eml_store) = ctx.open_stores().map_err(|e| (-32000, e))?;

    match name {
        "list_accounts" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let accts: Vec<_> = store
                .list_accounts()
                .map_err(|e| (-32000, e.to_string()))?
                .into_iter()
                .filter(|a| policy.is_account_allowed(&a.id))
                .collect();
            audit(&store, ctx, name, None, &args, true, "ok", "");
            Ok(tool_ok(json!({ "accounts": accts })))
        }
        "list_folders" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let account_id = args.get("account_id").and_then(Value::as_str).unwrap_or("");
            if !policy.is_account_allowed(account_id) {
                audit(&store, ctx, name, Some(account_id), &args, false, "denied", "account not allowed");
                return Ok(tool_err("Policy denied: account is not in allowed_accounts"));
            }
            let folders = store
                .list_folders(account_id)
                .map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, Some(account_id), &args, true, "ok", "");
            Ok(tool_ok(json!({ "folders": folders })))
        }
        "search_messages" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let hits: Vec<_> = store
                .search_messages(query, limit)
                .map_err(|e| (-32000, e.to_string()))?
                .into_iter()
                .filter(|m| policy.is_account_allowed(&m.account_id))
                .collect();
            audit(&store, ctx, name, None, &args, true, "ok", "");
            Ok(tool_ok(json!({ "count": hits.len(), "messages": hits })))
        }
        "get_message" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
            let Some(detail) = store
                .get_message_detail(mid)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                audit(&store, ctx, name, None, &args, true, "not_found", mid);
                return Ok(tool_err(format!("Message not found: {mid}")));
            };
            if !policy.is_account_allowed(&detail.header.account_id) {
                audit(&store, ctx, name, Some(&detail.header.account_id), &args, false, "denied", "account not allowed");
                return Ok(tool_err("Policy denied: account is not allowed"));
            }
            audit(&store, ctx, name, Some(&detail.header.account_id), &args, true, "ok", mid);
            Ok(tool_ok(json!(detail)))
        }
        "get_thread" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let tid = args.get("thread_id").and_then(Value::as_str).unwrap_or("");
            let msgs: Vec<_> = store
                .get_thread_messages(tid)
                .map_err(|e| (-32000, e.to_string()))?
                .into_iter()
                .filter(|m| policy.is_account_allowed(&m.header.account_id))
                .collect();
            audit(&store, ctx, name, None, &args, true, "ok", tid);
            Ok(tool_ok(json!({ "thread_id": tid, "messages": msgs })))
        }
        "extract_attachment" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
            let part_idx = args.get("part_index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let Some(detail) = store
                .get_message_detail(mid)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(tool_err(format!("Message not found: {mid}")));
            };
            let Some((filename, bytes)) = eml_store
                .extract_attachment(&detail.header.eml_rel_path, part_idx)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(tool_err(format!("Attachment part {part_idx} not found")));
            };
            let max_bytes = (policy.limits.max_attachment_read_mb as usize) * 1024 * 1024;
            if bytes.len() > max_bytes {
                audit(&store, ctx, name, Some(&detail.header.account_id), &args, false, "denied", "attachment size cap");
                return Ok(tool_err(format!(
                    "Attachment exceeds max_attachment_read_mb ({} MB)",
                    policy.limits.max_attachment_read_mb
                )));
            }
            if let Some(out_path) = args.get("output_path").and_then(Value::as_str) {
                std::fs::write(out_path, &bytes).map_err(|e| (-32000, e.to_string()))?;
                audit(&store, ctx, name, Some(&detail.header.account_id), &args, true, "ok", out_path);
                return Ok(tool_ok(json!({
                    "filename": filename,
                    "size_bytes": bytes.len(),
                    "saved_to": out_path
                })));
            }
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            audit(&store, ctx, name, Some(&detail.header.account_id), &args, true, "ok", &filename);
            Ok(tool_ok(json!({
                "filename": filename,
                "size_bytes": bytes.len(),
                "base64": b64
            })))
        }
        "create_draft" => {
            if !policy.permissions.allow_draft {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_draft=false");
                return Ok(tool_err("Policy denied: allow_draft is disabled"));
            }
            let account_id = args.get("account_id").and_then(Value::as_str).unwrap_or("");
            if !policy.is_account_allowed(account_id) {
                return Ok(tool_err("Policy denied: account is not allowed"));
            }
            let draft = Draft {
                id: format!("drf_{}", Uuid::new_v4().simple()),
                account_id: account_id.to_string(),
                to_addrs: args.get("to").and_then(Value::as_str).unwrap_or("").to_string(),
                cc_addrs: args.get("cc").and_then(Value::as_str).unwrap_or("").to_string(),
                bcc_addrs: String::new(),
                subject: args.get("subject").and_then(Value::as_str).unwrap_or("").to_string(),
                text_body: args.get("text_body").and_then(Value::as_str).unwrap_or("").to_string(),
                html_body: args.get("html_body").and_then(Value::as_str).unwrap_or("").to_string(),
                in_reply_to: args.get("in_reply_to").and_then(Value::as_str).map(String::from),
                updated_at: Utc::now().timestamp(),
            };
            store.save_draft(&draft).map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, Some(account_id), &args, true, "ok", &draft.id);
            Ok(tool_ok(json!({ "draft": draft })))
        }
        "update_draft" => {
            if !policy.permissions.allow_draft {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_draft=false");
                return Ok(tool_err("Policy denied: allow_draft is disabled"));
            }
            let draft_id = args.get("draft_id").and_then(Value::as_str).unwrap_or("");
            let Some(mut draft) = store
                .get_draft(draft_id)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(tool_err(format!("Draft not found: {draft_id}")));
            };
            if let Some(v) = args.get("to").and_then(Value::as_str) {
                draft.to_addrs = v.to_string();
            }
            if let Some(v) = args.get("cc").and_then(Value::as_str) {
                draft.cc_addrs = v.to_string();
            }
            if let Some(v) = args.get("subject").and_then(Value::as_str) {
                draft.subject = v.to_string();
            }
            if let Some(v) = args.get("text_body").and_then(Value::as_str) {
                draft.text_body = v.to_string();
            }
            if let Some(v) = args.get("html_body").and_then(Value::as_str) {
                draft.html_body = v.to_string();
            }
            draft.updated_at = Utc::now().timestamp();
            store.save_draft(&draft).map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, Some(&draft.account_id), &args, true, "ok", &draft.id);
            Ok(tool_ok(json!({ "draft": draft })))
        }
        "set_message_flags" => {
            if !policy.permissions.allow_mark_read_flag {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_mark_read_flag=false");
                return Ok(tool_err("Policy denied: enable allow_mark_read_flag in RustyFox Settings"));
            }
            let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
            let is_read = args.get("is_read").and_then(Value::as_bool);
            let is_starred = args.get("is_starred").and_then(Value::as_bool);
            let ok = store
                .set_message_flags(mid, is_read, is_starred)
                .map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, None, &args, true, if ok { "ok" } else { "not_found" }, mid);
            Ok(tool_ok(json!({ "updated": ok, "message_id": mid })))
        }
        "move_message" => {
            if !policy.permissions.allow_move_archive_label {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_move_archive_label=false");
                return Ok(tool_err("Policy denied: enable allow_move_archive_label in RustyFox Settings"));
            }
            let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
            let target = args.get("target_folder_id").and_then(Value::as_str).unwrap_or("");
            let ok = store
                .move_message_to_folder(mid, target)
                .map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, None, &args, true, if ok { "ok" } else { "not_found" }, target);
            Ok(tool_ok(json!({ "moved": ok, "message_id": mid, "target_folder_id": target })))
        }
        "archive_message" => {
            if !policy.permissions.allow_move_archive_label {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_move_archive_label=false");
                return Ok(tool_err("Policy denied: enable allow_move_archive_label in RustyFox Settings"));
            }
            let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
            let Some(detail) = store
                .get_message_detail(mid)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(tool_err(format!("Message not found: {mid}")));
            };
            let archive_fld = store
                .get_or_create_folder(&detail.header.account_id, "Archive", FolderRole::Archive)
                .map_err(|e| (-32000, e.to_string()))?;
            store
                .move_message_to_folder(mid, &archive_fld.id)
                .map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, Some(&detail.header.account_id), &args, true, "ok", mid);
            Ok(tool_ok(json!({ "archived": true, "message_id": mid, "folder_id": archive_fld.id })))
        }
        "list_labels" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let labels = store
                .list_labels_with_counts()
                .map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, None, &args, true, "ok", "");
            Ok(tool_ok(json!({ "labels": labels })))
        }
        "list_filters" => {
            if !policy.permissions.allow_read {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_read=false");
                return Ok(tool_err("Policy denied: allow_read is disabled"));
            }
            let filters = store.list_filters().map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, None, &args, true, "ok", "");
            Ok(tool_ok(json!({ "filters": filters })))
        }
        "manage_labels" => {
            if !policy.permissions.allow_move_archive_label {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_move_archive_label=false");
                return Ok(tool_err("Policy denied: enable allow_move_archive_label in RustyFox Settings"));
            }
            let action = args.get("action").and_then(Value::as_str).unwrap_or("add");
            let label = args.get("label").and_then(Value::as_str).unwrap_or("");
            let mut ids: Vec<String> = args
                .get("message_ids")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if let Some(single) = args.get("message_id").and_then(Value::as_str)
                && !single.is_empty()
            {
                ids.push(single.to_string());
            }
            let attach = action != "remove";
            let updated = store
                .set_messages_label(&ids, label, attach)
                .map_err(|e| (-32000, e.to_string()))?;
            audit(&store, ctx, name, None, &args, true, "ok", label);
            Ok(tool_ok(json!({ "updated": updated, "action": action, "label": label })))
        }
        "delete_message" => {
            let permanent = args.get("permanent").and_then(Value::as_bool).unwrap_or(false);
            if !policy.permissions.allow_delete {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_delete=false");
                return Ok(tool_err("Policy denied: enable allow_delete in RustyFox Settings"));
            }
            if permanent && !policy.permissions.allow_permanent_delete {
                audit(&store, ctx, name, None, &args, false, "denied", "allow_permanent_delete=false");
                return Ok(tool_err("Policy denied: permanent delete requires allow_permanent_delete=true"));
            }
            let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
            let Some(detail) = store
                .get_message_detail(mid)
                .map_err(|e| (-32000, e.to_string()))?
            else {
                return Ok(tool_err(format!("Message not found: {mid}")));
            };
            if permanent {
                store
                    .delete_message_permanently(mid)
                    .map_err(|e| (-32000, e.to_string()))?;
                audit(&store, ctx, name, Some(&detail.header.account_id), &args, true, "deleted_permanent", mid);
                Ok(tool_ok(json!({ "deleted": true, "permanent": true, "message_id": mid })))
            } else {
                let trash = store
                    .get_or_create_folder(&detail.header.account_id, "Trash", FolderRole::Trash)
                    .map_err(|e| (-32000, e.to_string()))?;
                store
                    .move_message_to_folder(mid, &trash.id)
                    .map_err(|e| (-32000, e.to_string()))?;
                audit(&store, ctx, name, Some(&detail.header.account_id), &args, true, "moved_to_trash", mid);
                Ok(tool_ok(json!({ "deleted": true, "permanent": false, "trash_folder_id": trash.id })))
            }
        }
        unknown => Err((-32601, format!("Unknown tool: {unknown}"))),
    }
}

async fn handle_sync_now(
    ctx: &McpContext,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, (i32, String)> {
    let account_id = args.get("account_id").and_then(Value::as_str).unwrap_or("");
    let max_per_folder = args
        .get("max_per_folder")
        .and_then(Value::as_u64)
        .unwrap_or(200) as usize;
    let acct = {
        let (store, _) = ctx.open_stores().map_err(|e| (-32000, e))?;
        if !policy.permissions.allow_read {
            audit(&store, ctx, "sync_now", None, args, false, "denied", "allow_read=false");
            return Ok(tool_err("Policy denied: allow_read is disabled"));
        }
        match store.get_account(account_id).map_err(|e| (-32000, e.to_string()))? {
            Some(a) => a,
            None => return Ok(tool_err(format!("Account not found: {account_id}"))),
        }
    };
    let secret = ctx.secret_for_account(&acct.id);
    let data_dir = ctx.data_dir.clone();
    let acct_clone = acct.clone();
    let res = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let eml_store = EmlStore::new(&data_dir).map_err(|e| e.to_string())?;
        let store =
            StorageStore::open_file(&data_dir.join("rustyfox.db")).map_err(|e| e.to_string())?;
        rt.block_on(sync_account_imap(
            &store,
            &eml_store,
            &acct_clone,
            &secret,
            max_per_folder,
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| (-32000, e.to_string()))?;

    let (store, _) = ctx.open_stores().map_err(|e| (-32000, e))?;
    match res {
        Ok(summary) => {
            audit(&store, ctx, "sync_now", Some(account_id), args, true, "ok", "");
            Ok(tool_ok(json!(summary)))
        }
        Err(e) => {
            audit(&store, ctx, "sync_now", Some(account_id), args, true, "error", &e);
            Ok(tool_err(format!("IMAP sync failed: {e}")))
        }
    }
}

async fn handle_send_family(
    ctx: &McpContext,
    policy: &McpPolicy,
    tool_name: &str,
    args: &Value,
) -> Result<Value, (i32, String)> {
    // Phase A (synchronous DB check + prepare MIME — connection dropped before network await)
    let (acct, outgoing, raw_mime) = {
        let (store, _) = ctx.open_stores().map_err(|e| (-32000, e))?;
        if !policy.permissions.allow_send {
            audit(&store, ctx, tool_name, None, args, false, "denied", "allow_send=false");
            return Ok(tool_err(
                "Policy denied: allow_send is false. Use create_draft instead, or enable allow_send in RustyFox Settings.",
            ));
        }

        let since_ts = Utc::now().timestamp() - 3600;
        let recent_sends = store
            .count_recent_mcp_sends(since_ts)
            .map_err(|e| (-32000, e.to_string()))?;
        if recent_sends >= policy.limits.max_sends_per_hour {
            audit(&store, ctx, tool_name, None, args, false, "rate_limited", "max_sends_per_hour");
            return Ok(tool_err(format!(
                "Rate limit exceeded: {recent_sends}/{} sends in the past hour",
                policy.limits.max_sends_per_hour
            )));
        }

        let (account_id, to, cc, subject, text_body, html_body) = match tool_name {
            "send_email" => {
                let aid = args
                    .get("account_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let to: Vec<String> = args
                    .get("to")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_default();
                let cc: Vec<String> = args
                    .get("cc")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_default();
                let subject = args.get("subject").and_then(Value::as_str).unwrap_or("").to_string();
                let text_body = args.get("text_body").and_then(Value::as_str).unwrap_or("").to_string();
                let html_body = args.get("html_body").and_then(Value::as_str).map(String::from);
                (aid, to, cc, subject, text_body, html_body)
            }
            "reply_email" => {
                let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
                let Some(orig) = store
                    .get_message_detail(mid)
                    .map_err(|e| (-32000, e.to_string()))?
                else {
                    return Ok(tool_err(format!("Original message not found: {mid}")));
                };
                let subj = if orig.header.subject.to_lowercase().starts_with("re:")
                    || orig.header.subject.starts_with("回复:")
                    || orig.header.subject.starts_with("回复：")
                {
                    orig.header.subject.clone()
                } else {
                    format!("Re: {}", orig.header.subject)
                };
                (
                    orig.header.account_id,
                    vec![orig.header.from_addr],
                    vec![],
                    subj,
                    args.get("text_body").and_then(Value::as_str).unwrap_or("").to_string(),
                    args.get("html_body").and_then(Value::as_str).map(String::from),
                )
            }
            _ => {
                let mid = args.get("message_id").and_then(Value::as_str).unwrap_or("");
                let Some(orig) = store
                    .get_message_detail(mid)
                    .map_err(|e| (-32000, e.to_string()))?
                else {
                    return Ok(tool_err(format!("Original message not found: {mid}")));
                };
                let to: Vec<String> = args
                    .get("to")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_default();
                let note = args.get("note").and_then(Value::as_str).unwrap_or("");
                let body = format!(
                    "{note}\n\n------------------ Original ------------------\nFrom: {}\nSubject: {}\n\n{}",
                    orig.header.from_addr, orig.header.subject, orig.text_body
                );
                (
                    orig.header.account_id,
                    to,
                    vec![],
                    format!("Fwd: {}", orig.header.subject),
                    body,
                    None,
                )
            }
        };

        if !policy.is_account_allowed(&account_id) {
            audit(&store, ctx, tool_name, Some(&account_id), args, false, "denied", "account not allowed");
            return Ok(tool_err("Policy denied: account is not allowed"));
        }
        let Some(acct) = store
            .get_account(&account_id)
            .map_err(|e| (-32000, e.to_string()))?
        else {
            return Ok(tool_err(format!("Account not found: {account_id}")));
        };

        let from_header = if acct.display_name.is_empty() || acct.display_name == acct.email {
            acct.email.clone()
        } else {
            format!("{} <{}>", acct.display_name, acct.email)
        };
        let outgoing = OutgoingEmail {
            from: from_header,
            to,
            cc,
            subject,
            text_body,
            html_body,
        };
        let raw_mime = match build_mime_message(&outgoing) {
            Ok(m) => m.formatted(),
            Err(e) => {
                audit(&store, ctx, tool_name, Some(&acct.id), args, false, "mime_error", &e.to_string());
                return Ok(tool_err(format!("Invalid email payload: {e}")));
            }
        };
        (acct, outgoing, raw_mime)
    };

    // Phase B (network await with zero SQLite connection held)
    let secret = ctx.secret_for_account(&acct.id);
    let send_res = send_email(&acct, &secret, &outgoing).await;

    // Phase C (re-open store to persist SSOT .eml + Sent index + audit log)
    let (store, eml_store) = ctx.open_stores().map_err(|e| (-32000, e))?;
    if let Err(e) = send_res {
        audit(&store, ctx, tool_name, Some(&acct.id), args, false, "smtp_error", &e.to_string());
        return Ok(tool_err(format!("SMTP send failed: {e}")));
    }

    let sent_folder = store
        .get_or_create_folder(&acct.id, "Sent", FolderRole::Sent)
        .map_err(|e| (-32000, e.to_string()))?;
    let msg_id = format!("msg_{}", Uuid::new_v4().simple());
    let now_ts = Utc::now().timestamp();
    let (eml_rel_path, content_sha256) = eml_store
        .write_eml(&acct.id, "Sent", now_ts, &msg_id, &raw_mime)
        .map_err(|e| (-32000, e.to_string()))?;
    let mut detail = parse_eml_bytes(
        &raw_mime,
        ParseEmlParams {
            id: msg_id.clone(),
            account_id: &acct.id,
            folder_id: &sent_folder.id,
            imap_uid: None,
            eml_rel_path,
            content_sha256,
            is_read: true,
            is_starred: false,
        },
    );
    if detail.header.date_ts == 0 {
        detail.header.date_ts = now_ts;
    }
    store
        .insert_message(&detail)
        .map_err(|e| (-32000, e.to_string()))?;

    audit(&store, ctx, tool_name, Some(&acct.id), args, true, "sent", &detail.header.id);
    Ok(tool_ok(json!({
        "status": "sent",
        "message_id": detail.header.id,
        "eml_rel_path": detail.header.eml_rel_path
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyfox_core::model::{Account, AccountKind, TlsMode};

    #[tokio::test]
    async fn enforces_default_deny_and_hourly_sqlite_rate_limit() {
        let dir = std::env::temp_dir().join(format!("rustyfox_mcp_test_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let policy_path = dir.join("mcp_policy.toml");
        let ctx = McpContext {
            data_dir: dir.clone(),
            policy_path: policy_path.clone(),
            transport_name: "stdio".into(),
            test_password_override: Some("pw".into()),
        };

        let (store, _) = ctx.open_stores().expect("stores");
        store
            .upsert_account(&Account {
                id: "acc1".into(),
                kind: AccountKind::Imap,
                email: "alice@qq.com".into(),
                display_name: "Alice".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.qq.com".into(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                username: "alice@qq.com".into(),
                send_imap_id: false,
                auto_append_sent: true,
            })
            .expect("upsert");

        // 1. Default policy denies send_email and records audit row
        let denied = handle_jsonrpc_value(
            &ctx,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "send_email",
                    "arguments": {
                        "account_id": "acc1",
                        "to": ["bob@163.com"],
                        "subject": "blocked",
                        "text_body": "hello"
                    }
                }
            }),
        )
        .await
        .expect("resp");
        assert_eq!(denied["result"]["isError"], true);
        assert!(denied["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("allow_send is false"));

        // 2. tools/list never exposes any policy-modification tool
        let listed = handle_jsonrpc_value(
            &ctx,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
        )
        .await
        .expect("tools");
        let tool_names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .expect("arr")
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(!tool_names.iter().any(|n| n.contains("policy")));

        // 3. create_draft succeeds under default policy
        let draft = handle_jsonrpc_value(
            &ctx,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "create_draft",
                    "arguments": {
                        "account_id": "acc1",
                        "to": "bob@163.com",
                        "subject": "草稿测试",
                        "text_body": "内容"
                    }
                }
            }),
        )
        .await
        .expect("draft");
        assert_eq!(draft["result"]["isError"], false);

        // 4. Rolling SQLite rate limit triggers even if a brand-new McpContext is instantiated
        let mut policy = McpPolicy::default();
        policy.permissions.allow_send = true;
        policy.limits.max_sends_per_hour = 1;
        crate::policy::save_policy(&policy_path, &policy).expect("save policy");
        store
            .record_mcp_audit(&McpAuditRecord {
                ts: Utc::now().timestamp(),
                transport: "stdio",
                tool_name: "send_email",
                account_id: Some("acc1"),
                args_digest: "prev",
                allowed: true,
                outcome: "sent",
                detail: "prev_msg",
            })
            .expect("seed audit");

        let fresh_ctx = McpContext {
            data_dir: dir.clone(),
            policy_path: policy_path.clone(),
            transport_name: "stdio".into(),
            test_password_override: Some("pw".into()),
        };
        let limited = handle_jsonrpc_value(
            &fresh_ctx,
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "send_email",
                    "arguments": {
                        "account_id": "acc1",
                        "to": ["bob@163.com"],
                        "subject": "rate limited",
                        "text_body": "hello"
                    }
                }
            }),
        )
        .await
        .expect("limited");
        assert_eq!(limited["result"]["isError"], true);
        assert!(limited["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("Rate limit exceeded"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

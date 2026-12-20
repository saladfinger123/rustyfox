use serde_json::{Value, json};

pub(super) fn tool_definitions() -> Value {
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
            "description": "Read a single message's headers, untrusted plain-text body (or optional sanitized HTML), and attachment metadata.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "include_html": { "type": "boolean", "default": false }
                },
                "required": ["message_id"]
            }
        },
        {
            "name": "get_thread",
            "description": "Return all messages in a conversation thread ordered chronologically with untrusted content framing.",
            "inputSchema": {
                "type": "object",
                "properties": { "thread_id": { "type": "string" } },
                "required": ["thread_id"]
            }
        },
        {
            "name": "extract_attachment",
            "description": "Extract an attachment from its SSOT .eml file (returns base64 by default, or saves a single filename strictly inside <data_dir>/McpExports/ when allow_attachment_write=true).",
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
            "description": "Create a local email draft (requires allow_draft).",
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
            "description": "Update an existing local draft (requires allow_draft).",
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
            "description": "Move a message to another folder in the same account (requires allow_move_archive_label).",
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

pub(super) fn resource_definitions() -> Value {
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

pub(super) fn resource_template_definitions() -> Value {
    json!([
        {
            "uriTemplate": "rustyfox://message/{id}",
            "name": "Email Message (Markdown)",
            "description": "Read a single email message formatted as Markdown with untrusted-content framing.",
            "mimeType": "text/markdown"
        }
    ])
}

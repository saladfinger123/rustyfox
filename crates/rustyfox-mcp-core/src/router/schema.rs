use std::{collections::HashMap, sync::Arc};

use rmcp::model::{JsonObject, Resource, ResourceTemplate, Tool, ToolAnnotations};
use rustyfox_core::{
    filters::FilterRule,
    model::{Account, Draft, Folder, LabelWithCounts, MessageHeader},
    search::{SearchMatchContext, SearchWarning},
};
use rustyfox_proto::sync::SyncSummary;
use serde::{Deserialize, Serialize};

use super::authz::UntrustedMessageOutput;

fn default_search_limit() -> u64 {
    50
}

fn default_max_per_folder() -> u64 {
    200
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListFoldersInput {
    pub account_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchMessagesInput {
    pub query: String,
    #[serde(default = "default_search_limit")]
    pub limit: u64,
    #[serde(default)]
    pub include_match_contexts: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetMessageInput {
    pub message_id: String,
    #[serde(default)]
    pub include_html: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetThreadInput {
    pub thread_id: String,
    #[serde(default)]
    pub account_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ExtractAttachmentInput {
    pub message_id: String,
    #[serde(default)]
    pub part_index: u64,
    #[serde(default)]
    pub output_path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateDraftInput {
    pub account_id: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub cc: String,
    pub subject: String,
    pub text_body: String,
    #[serde(default)]
    pub html_body: String,
    #[serde(default)]
    pub in_reply_to: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpdateDraftInput {
    pub draft_id: String,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub cc: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub text_body: Option<String>,
    #[serde(default)]
    pub html_body: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetMessageFlagsInput {
    pub message_id: String,
    #[serde(default)]
    pub is_read: Option<bool>,
    #[serde(default)]
    pub is_starred: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MoveMessageInput {
    pub message_id: String,
    pub target_folder_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ArchiveMessageInput {
    pub message_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ManageLabelAction {
    Add,
    Remove,
}

impl ManageLabelAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Remove => "remove",
        }
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ManageLabelsInput {
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub message_ids: Option<Vec<String>>,
    pub action: ManageLabelAction,
    pub label: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DeleteMessageInput {
    pub message_id: String,
    #[serde(default)]
    pub permanent: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SendEmailInput {
    pub account_id: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    pub subject: String,
    pub text_body: String,
    #[serde(default)]
    pub html_body: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReplyEmailInput {
    pub message_id: String,
    pub text_body: String,
    #[serde(default)]
    pub html_body: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ForwardEmailInput {
    pub message_id: String,
    pub to: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SyncNowInput {
    pub account_id: String,
    #[serde(default = "default_max_per_folder")]
    pub max_per_folder: u64,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ListAccountsOutput {
    pub accounts: Vec<Account>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ListFoldersOutput {
    pub folders: Vec<Folder>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct SearchMessagesOutput {
    pub count: usize,
    pub messages: Vec<MessageHeader>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<SearchWarning>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub match_contexts: HashMap<String, SearchMatchContext>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct GetThreadOutput {
    pub untrusted_content: bool,
    pub security_notice: String,
    pub thread_id: String,
    pub messages: Vec<UntrustedMessageOutput>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ExtractAttachmentOutput {
    pub filename: String,
    pub size_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_to: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct DraftOutput {
    pub draft: Draft,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct SetMessageFlagsOutput {
    pub updated: bool,
    pub message_id: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct MoveMessageOutput {
    pub moved: bool,
    pub message_id: String,
    pub target_folder_id: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ArchiveMessageOutput {
    pub archived: bool,
    pub message_id: String,
    pub folder_id: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ListLabelsOutput {
    pub labels: Vec<LabelWithCounts>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ListFiltersOutput {
    pub filters: Vec<FilterRule>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ManageLabelsOutput {
    pub updated: usize,
    pub action: String,
    pub label: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct DeleteMessageOutput {
    pub deleted: bool,
    pub permanent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trash_folder_id: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct SendEmailResultOutput {
    pub status: String,
    pub message_id: String,
    pub eml_rel_path: String,
}

fn empty_input_schema() -> Arc<JsonObject> {
    let mut obj = JsonObject::new();
    obj.insert("type".into(), serde_json::json!("object"));
    obj.insert("properties".into(), serde_json::json!({}));
    Arc::new(obj)
}

fn ann(read_only: bool, destructive: bool, idempotent: bool, open_world: bool) -> ToolAnnotations {
    let mut a = ToolAnnotations::default();
    a.read_only_hint = Some(read_only);
    a.destructive_hint = Some(destructive);
    a.idempotent_hint = Some(idempotent);
    a.open_world_hint = Some(open_world);
    a
}

fn tool_with<In, Out>(name: &'static str, desc: &'static str, annotations: ToolAnnotations) -> Tool
where
    In: schemars::JsonSchema + 'static,
    Out: schemars::JsonSchema + 'static,
{
    Tool::new(name, desc, empty_input_schema())
        .with_input_schema::<In>()
        .with_output_schema::<Out>()
        .with_annotations(annotations)
}

fn empty_in_tool<Out>(name: &'static str, desc: &'static str, annotations: ToolAnnotations) -> Tool
where
    Out: schemars::JsonSchema + 'static,
{
    Tool::new(name, desc, empty_input_schema())
        .with_output_schema::<Out>()
        .with_annotations(annotations)
}

pub fn tool_definitions() -> Vec<Tool> {
    // Note: Intentionally exposes ZERO tools to modify `mcp_policy.toml` or trigger software updates/restarts.
    let read_only = ann(true, false, true, false);
    let local_mut_idemp = ann(false, false, true, false);
    let local_mut_non_idemp = ann(false, false, false, false);
    let delete_ann = ann(false, true, true, false);
    let external_send = ann(false, true, false, true);
    let remote_sync = ann(false, false, true, true);

    vec![
        empty_in_tool::<ListAccountsOutput>(
            "list_accounts",
            "List configured RustyFox IMAP and LocalArchive accounts.",
            read_only.clone(),
        ),
        tool_with::<ListFoldersInput, ListFoldersOutput>(
            "list_folders",
            "List folders and unread counts for an account.",
            read_only.clone(),
        ),
        tool_with::<SearchMessagesInput, SearchMessagesOutput>(
            "search_messages",
            "Search local messages with RustyFox query syntax (from:, to:, cc:, subject:, folder:, label:, has:attachment, is:unread/read/starred, after:/before: YYYY-MM-DD|YYYY/M/D|7d|2w|3m|1y, filename:, filetype:, larger:/smaller: K|M|G, CC direct search, code-variant matching, 1-2 char CJK & 3+ char FTS5).",
            read_only.clone(),
        ),
        tool_with::<GetMessageInput, UntrustedMessageOutput>(
            "get_message",
            "Read a single message's headers, untrusted display body (aligned with the reading pane; HTML takes precedence when present, with explicit inline hidden CSS stripped—does not claim to catch visual tricks like white-on-white text), optional sanitized HTML, and attachment metadata.",
            read_only.clone(),
        ),
        tool_with::<GetThreadInput, GetThreadOutput>(
            "get_thread",
            "Return all messages in a conversation thread ordered chronologically with untrusted content framing and reading-pane-aligned display text.",
            read_only.clone(),
        ),
        tool_with::<ExtractAttachmentInput, ExtractAttachmentOutput>(
            "extract_attachment",
            "Extract an attachment from its SSOT .eml file (returns base64 by default, or saves a single filename strictly inside <data_dir>/McpExports/ when allow_attachment_write=true).",
            local_mut_non_idemp.clone(),
        ),
        tool_with::<CreateDraftInput, DraftOutput>(
            "create_draft",
            "Create a local email draft (requires allow_draft).",
            local_mut_non_idemp.clone(),
        ),
        tool_with::<UpdateDraftInput, DraftOutput>(
            "update_draft",
            "Update an existing local draft (requires allow_draft).",
            local_mut_idemp.clone(),
        ),
        tool_with::<SetMessageFlagsInput, SetMessageFlagsOutput>(
            "set_message_flags",
            "Mark message read/unread or starred/unstarred (requires allow_mark_read_flag).",
            local_mut_idemp.clone(),
        ),
        tool_with::<MoveMessageInput, MoveMessageOutput>(
            "move_message",
            "Move a message to another folder in the same account (requires allow_move_archive_label).",
            local_mut_idemp.clone(),
        ),
        tool_with::<ArchiveMessageInput, ArchiveMessageOutput>(
            "archive_message",
            "Move a message to the account's Archive folder (requires allow_move_archive_label).",
            local_mut_idemp.clone(),
        ),
        empty_in_tool::<ListLabelsOutput>(
            "list_labels",
            "List all labels with color and message/unread counts (requires allow_read).",
            read_only.clone(),
        ),
        empty_in_tool::<ListFiltersOutput>(
            "list_filters",
            "List configured mail filter rules in priority order (requires allow_read).",
            read_only,
        ),
        tool_with::<ManageLabelsInput, ManageLabelsOutput>(
            "manage_labels",
            "Add or remove a label on one or more messages (requires allow_move_archive_label).",
            local_mut_idemp,
        ),
        tool_with::<DeleteMessageInput, DeleteMessageOutput>(
            "delete_message",
            "Move message to Trash, or permanently delete only when permanent=true and allow_permanent_delete is enabled (ask or true).",
            delete_ann,
        ),
        tool_with::<SendEmailInput, SendEmailResultOutput>(
            "send_email",
            "Send an email via SMTP (requires allow_send=\"ask\" or true, and honors rolling hourly rate limit).",
            external_send.clone(),
        ),
        tool_with::<ReplyEmailInput, SendEmailResultOutput>(
            "reply_email",
            "Reply to an existing message via SMTP (requires allow_send=\"ask\" or true).",
            external_send.clone(),
        ),
        tool_with::<ForwardEmailInput, SendEmailResultOutput>(
            "forward_email",
            "Forward an existing message via SMTP (requires allow_send=\"ask\" or true).",
            external_send,
        ),
        tool_with::<SyncNowInput, SyncSummary>(
            "sync_now",
            "Trigger incremental IMAP sync for an online IMAP account.",
            remote_sync,
        ),
    ]
}

pub fn resource_definitions() -> Vec<Resource> {
    vec![
        Resource::new("rustyfox://accounts", "Configured Accounts")
            .with_description("Configured IMAP and LocalArchive accounts filtered by allowed_accounts.")
            .with_mime_type("application/json"),
        Resource::new("rustyfox://policy", "Effective MCP Policy & Recent Audit Log")
            .with_description("Current effective mcp_policy.toml switches and the 20 most recent audit log records.")
            .with_mime_type("application/json"),
        Resource::new("rustyfox://mailbox/inbox", "Recent Inbox Messages")
            .with_description("Recent inbox message headers across all allowed accounts with untrusted content framing notice.")
            .with_mime_type("application/json"),
    ]
}

pub fn resource_template_definitions() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new("rustyfox://message/{id}", "Email Message (Markdown)")
            .with_description("Read a single email message formatted as Markdown with untrusted-content framing.")
            .with_mime_type("text/markdown"),
        ResourceTemplate::new("rustyfox://account/{account_id}/inbox", "Account Inbox Messages")
            .with_description("Recent inbox message headers for a specific allowed account.")
            .with_mime_type("application/json"),
    ]
}

use std::{borrow::Cow, collections::HashMap, sync::Arc};

use rmcp::model::{JsonObject, Resource, ResourceTemplate, Tool, ToolAnnotations};
use rustyfox_core::{
    filters::FilterRule,
    model::{
        Account, DivergenceMergePreview, DivergenceResolutionAction, DivergenceResolutionReport,
        Draft, Folder, FolderSyncDivergence, LabelWithCounts, MessageHeader,
    },
    search::{SearchLocalCoverage, SearchMatchContext, SearchWarning},
};
use rustyfox_proto::sync::SyncSummary;
use serde::{Deserialize, Deserializer, Serialize, de};

use super::authz::UntrustedMessageOutput;

fn default_search_limit() -> u64 {
    50
}

fn default_thread_limit() -> u64 {
    10
}

fn default_drafts_limit() -> u64 {
    50
}

fn default_max_per_folder() -> u64 {
    200
}

fn default_include_merge_preview() -> bool {
    true
}

/// Split a comma- or semicolon-separated RFC 5322 recipient list without breaking
/// quoted display names such as `"Doe, Alice" <alice@example.test>`.
pub fn split_address_header_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    let mut angle_depth = 0usize;

    for ch in raw.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            cur.push(ch);
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            cur.push(ch);
            continue;
        }
        if !in_quotes {
            if ch == '<' {
                angle_depth += 1;
            } else if ch == '>' {
                angle_depth = angle_depth.saturating_sub(1);
            } else if (ch == ',' || ch == ';') && angle_depth == 0 {
                let item = cur.trim();
                if !item.is_empty() {
                    out.push(item.to_string());
                }
                cur.clear();
                continue;
            }
        }
        cur.push(ch);
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

/// Recipient string input for draft tools: accepts a comma-separated string (preferred, e.g.
/// `"alice@example.test, bob@example.test"`) or a JSON array of email strings.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AddressStringInput(pub String);

impl AddressStringInput {
    pub fn into_string(self) -> String {
        self.0
    }
}

impl<'de> Deserialize<'de> for AddressStringInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Str(String),
            List(Vec<String>),
        }
        match Wire::deserialize(deserializer) {
            Ok(Wire::Str(s)) => Ok(Self(s)),
            Ok(Wire::List(list)) => {
                let joined = list
                    .into_iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                Ok(Self(joined))
            }
            Err(_) => Err(de::Error::custom(
                "expected a comma-separated email string (e.g. \"a@example.test\") or an array of email strings",
            )),
        }
    }
}

impl schemars::JsonSchema for AddressStringInput {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("AddressStringInput")
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "type": "string" },
                { "type": "array", "items": { "type": "string" } }
            ]
        })
    }
}

/// Recipient list input for send/forward/reply tools: accepts a JSON array of email strings
/// (preferred, e.g. `["alice@example.test"]`) or a comma-separated string.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AddressListInput(pub Vec<String>);

impl AddressListInput {
    pub fn into_vec(self) -> Vec<String> {
        self.0
    }
}

impl<'de> Deserialize<'de> for AddressListInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            List(Vec<String>),
            Str(String),
        }
        match Wire::deserialize(deserializer) {
            Ok(Wire::List(list)) => Ok(Self(
                list.into_iter()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            )),
            Ok(Wire::Str(s)) => Ok(Self(split_address_header_list(&s))),
            Err(_) => Err(de::Error::custom(
                "expected an array of email strings (e.g. [\"a@example.test\"]) or a comma-separated email string",
            )),
        }
    }
}

impl schemars::JsonSchema for AddressListInput {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("AddressListInput")
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "type": "array", "items": { "type": "string" } },
                { "type": "string" }
            ]
        })
    }
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyInput {}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListFoldersInput {
    /// Account ID from `list_accounts`, e.g. `"acc_1"`.
    pub account_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchMessagesInput {
    /// Search query with keywords or operators (`from:`, `to:`, `cc:`, `subject:`, `folder:`, `label:`, `has:attachment`, `is:unread|read|starred`, `after:`/`before:` `YYYY-MM-DD|7d|2w|3m|1y`, `filename:`, `filetype:`, `larger:`/`smaller:` `K|M|G`); empty string lists recent mail.
    pub query: String,
    /// Optional account ID filter from `list_accounts`, e.g. `"acc_1"`.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Optional folder ID filter from `list_folders`, e.g. `"fld_inbox"`.
    #[serde(default)]
    pub folder_id: Option<String>,
    /// Max results to return per page (1..=500, default 50).
    #[serde(default = "default_search_limit")]
    pub limit: u64,
    /// Zero-based pagination offset (default 0).
    #[serde(default)]
    pub offset: u64,
    /// When true, includes `match_contexts` showing matched fields and a short body/header excerpt per hit (default false).
    #[serde(default)]
    pub include_match_contexts: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetMessageInput {
    /// Internal message ID from `search_messages` or `get_thread`, e.g. `"msg_123"`.
    pub message_id: String,
    /// When true, also returns `sanitized_html` in addition to display text (default false).
    #[serde(default)]
    pub include_html: bool,
    /// Optional max characters to return from the display body (100..=100000, default 8000).
    #[serde(default)]
    pub max_body_chars: Option<u64>,
    /// Zero-based character offset for continuing a truncated body read (`next_body_offset` from prior call, default 0).
    #[serde(default)]
    pub body_offset: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetThreadInput {
    /// Thread ID from `MessageHeader.thread_id`, e.g. `"thr_abc"`.
    pub thread_id: String,
    /// Optional account ID to scope the thread when IDs collide across accounts, e.g. `"acc_1"`.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Max messages per page (1..=50, default 10).
    #[serde(default = "default_thread_limit")]
    pub limit: u64,
    /// Zero-based message offset for paginating long threads (default 0).
    #[serde(default)]
    pub offset: u64,
    /// Optional max characters per message body (100..=50000, default 4000).
    #[serde(default)]
    pub max_body_chars: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractAttachmentInput {
    /// Internal message ID containing the attachment, e.g. `"msg_123"`.
    pub message_id: String,
    /// Zero-based attachment `part_index` from `get_message.attachments` (default 0).
    #[serde(default)]
    pub part_index: u64,
    /// Optional single filename only (no `/`, `\`, `:`, or `..`, e.g. `"invoice.pdf"`); saves under `<data_dir>/McpExports/` when `allow_attachment_write=true`. Omit to return inline base64 (capped at 256 KiB).
    #[serde(default)]
    pub output_path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateDraftInput {
    /// Account ID to store the draft under, e.g. `"acc_1"`.
    pub account_id: String,
    /// Recipients as comma-separated string (native for drafts, e.g. `"a@example.test, b@example.test"`) or string array.
    #[serde(default)]
    pub to: AddressStringInput,
    /// CC recipients as comma-separated string or string array (optional).
    #[serde(default)]
    pub cc: AddressStringInput,
    /// Draft subject line.
    pub subject: String,
    /// Plain-text body of the draft.
    pub text_body: String,
    /// Optional HTML body of the draft.
    #[serde(default)]
    pub html_body: String,
    /// Optional RFC 5322 `Message-ID` header value from `header.rfc_message_id` (e.g. `"<msg1@example.test>"`), NOT internal `message_id`.
    #[serde(default)]
    pub in_reply_to: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateReplyDraftInput {
    /// Internal message ID to reply to, e.g. `"msg_123"`.
    pub message_id: String,
    /// Plain-text reply body.
    pub text_body: String,
    /// Optional HTML reply body.
    #[serde(default)]
    pub html_body: String,
    /// `false` (default) replies only to `Reply-To`/`From`; `true` includes other original `To`/`Cc` recipients (excluding own address).
    #[serde(default)]
    pub reply_all: bool,
    /// Optional extra CC recipients as email array or comma-separated string.
    #[serde(default)]
    pub cc: AddressListInput,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListDraftsInput {
    /// Optional account ID filter from `list_accounts`, e.g. `"acc_1"`.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Max drafts to return (1..=200, default 50).
    #[serde(default = "default_drafts_limit")]
    pub limit: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetDraftInput {
    /// Draft ID from `list_drafts`, `create_draft`, or `create_reply_draft`, e.g. `"drf_..."`.
    pub draft_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateDraftInput {
    /// Draft ID from `create_draft`, e.g. `"drf_..."`.
    pub draft_id: String,
    /// Updated `To` recipients as comma-separated string or string array.
    #[serde(default)]
    pub to: Option<AddressStringInput>,
    /// Updated `Cc` recipients as comma-separated string or string array.
    #[serde(default)]
    pub cc: Option<AddressStringInput>,
    /// Updated subject line.
    #[serde(default)]
    pub subject: Option<String>,
    /// Updated plain-text body.
    #[serde(default)]
    pub text_body: Option<String>,
    /// Updated HTML body.
    #[serde(default)]
    pub html_body: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetMessageFlagsInput {
    /// Internal message ID to update, e.g. `"msg_123"`.
    pub message_id: String,
    /// Set read state (`true` = read, `false` = unread; omit to keep unchanged).
    #[serde(default)]
    pub is_read: Option<bool>,
    /// Set starred state (`true` = starred, `false` = unstarred; omit to keep unchanged).
    #[serde(default)]
    pub is_starred: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveMessageInput {
    /// Internal message ID to move, e.g. `"msg_123"`.
    pub message_id: String,
    /// Destination folder ID from `list_folders` in the same account, e.g. `"fld_archive"`.
    pub target_folder_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchiveMessageInput {
    /// Internal message ID to move to its account's Archive folder, e.g. `"msg_123"`.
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
#[serde(deny_unknown_fields)]
pub struct ManageLabelsInput {
    /// Single internal message ID (use `message_id` or `message_ids`, e.g. `"msg_123"`).
    #[serde(default)]
    pub message_id: Option<String>,
    /// Multiple internal message IDs, e.g. `["msg_1", "msg_2"]`.
    #[serde(default)]
    pub message_ids: Option<Vec<String>>,
    /// Label operation: `"add"` or `"remove"`.
    pub action: ManageLabelAction,
    /// Label name (existing or new), e.g. `"Finance"`.
    pub label: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteMessageInput {
    /// Internal message ID to delete, e.g. `"msg_123"`.
    pub message_id: String,
    /// `false` (default) moves to Trash (`allow_delete`); `true` permanently deletes (`allow_permanent_delete`).
    #[serde(default)]
    pub permanent: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SendEmailInput {
    /// Online IMAP account ID to send from, e.g. `"acc_1"`.
    pub account_id: String,
    /// Recipients as email array (preferred for send, e.g. `["alice@example.test"]`) or comma-separated string.
    pub to: AddressListInput,
    /// Optional CC recipients as email array or comma-separated string.
    #[serde(default)]
    pub cc: AddressListInput,
    /// Email subject line.
    pub subject: String,
    /// Plain-text email body.
    pub text_body: String,
    /// Optional HTML email body.
    #[serde(default)]
    pub html_body: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplyEmailInput {
    /// Internal message ID to reply to, e.g. `"msg_123"`.
    pub message_id: String,
    /// Plain-text reply body.
    pub text_body: String,
    /// Optional HTML reply body.
    #[serde(default)]
    pub html_body: Option<String>,
    /// `false` (default) replies only to `Reply-To`/`From`; `true` includes other original `To`/`Cc` recipients (excluding own address).
    #[serde(default)]
    pub reply_all: bool,
    /// Optional extra CC recipients as email array or comma-separated string.
    #[serde(default)]
    pub cc: AddressListInput,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForwardEmailInput {
    /// Internal message ID to forward, e.g. `"msg_123"`.
    pub message_id: String,
    /// Forward recipients as email array (e.g. `["bob@example.test"]`) or comma-separated string.
    pub to: AddressListInput,
    /// Optional cover note prepended above the forwarded message.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncNowInput {
    /// Online IMAP account ID to sync, e.g. `"acc_1"`.
    pub account_id: String,
    /// Max messages fetched per folder during this sync (1..=5000, default 200).
    #[serde(default = "default_max_per_folder")]
    pub max_per_folder: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListSyncDivergencesInput {
    /// Optional account ID to filter pending diverged folders (from `list_accounts`).
    #[serde(default)]
    pub account_id: Option<String>,
    /// Include merge-upload count/size/headers_only preview for each diverged folder (default true).
    #[serde(default = "default_include_merge_preview")]
    pub include_merge_preview: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct SyncDivergenceItem {
    pub divergence: FolderSyncDivergence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_preview: Option<DivergenceMergePreview>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ListSyncDivergencesOutput {
    pub count: usize,
    pub divergences: Vec<SyncDivergenceItem>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveSyncDivergenceInput {
    /// Diverged folder ID returned by `list_sync_divergences`.
    pub folder_id: String,
    /// User-chosen resolution: `"accept_server"` (move local-only mail to local Quarantine folder,
    /// kept 30 days for manual `.eml` recovery; header-only messages have no `.eml` to recover),
    /// `"keep_local_archive"` (move to read-only LocalArchive), or `"merge_upload"` (deduplicated IMAP upload).
    /// None of these actions deletes mail on the server.
    pub action: DivergenceResolutionAction,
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
    pub total: usize,
    pub offset: usize,
    pub has_more: bool,
    pub messages: Vec<MessageHeader>,
    pub has_blocking_error: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocking_notice: Option<String>,
    pub local_coverage: SearchLocalCoverage,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<SearchWarning>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub match_contexts: HashMap<String, SearchMatchContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_notice: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct GetThreadOutput {
    pub untrusted_content: bool,
    pub security_notice: String,
    pub thread_id: String,
    pub total: usize,
    pub count: usize,
    pub offset: usize,
    pub has_more: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    pub messages: Vec<UntrustedMessageOutput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_notice: Option<String>,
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
pub struct DraftSummary {
    pub id: String,
    pub account_id: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub subject: String,
    pub in_reply_to: Option<String>,
    pub updated_at: i64,
    pub text_preview: String,
    pub text_chars: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ListDraftsOutput {
    pub count: usize,
    pub total: usize,
    pub drafts: Vec<DraftSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_notice: Option<String>,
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

/// Tools whose payloads can be large (message/thread bodies, search pages, draft listings/bodies,
/// attachment base64). They intentionally omit `outputSchema` and `structuredContent` so full
/// compact JSON is returned once in `content[0].text` without duplicating large payloads or
/// breaking clients that only forward `content` to the model.
pub fn tool_has_output_schema(name: &str) -> bool {
    !matches!(
        name,
        "search_messages"
            | "get_message"
            | "get_thread"
            | "get_draft"
            | "list_drafts"
            | "extract_attachment"
    )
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

fn tool_content_only<In>(name: &'static str, desc: &'static str, annotations: ToolAnnotations) -> Tool
where
    In: schemars::JsonSchema + 'static,
{
    Tool::new(name, desc, empty_input_schema())
        .with_input_schema::<In>()
        .with_annotations(annotations)
}

fn empty_in_tool<Out>(name: &'static str, desc: &'static str, annotations: ToolAnnotations) -> Tool
where
    Out: schemars::JsonSchema + 'static,
{
    Tool::new(name, desc, empty_input_schema())
        .with_input_schema::<EmptyInput>()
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
            "List folders and unread counts for an account. IMAP folders reflect the server's real LIST tree (optional roles like Archive may not exist until first use); always call list_folders before move_message instead of assuming English folder names.",
            read_only.clone(),
        ),
        tool_content_only::<SearchMessagesInput>(
            "search_messages",
            "Search local messages with RustyFox query syntax (from:, to:, cc:, subject:, folder:, label:, has:attachment, is:unread/read/starred, after:/before: YYYY-MM-DD|YYYY/M/D|7d|2w|3m|1y, filename:, filetype:, larger:/smaller: K|M|G, CC direct search, code-variant matching, 1-2 char CJK & 3+ char FTS5). When hide_auth_messages=true (default), recent (30-day) verification code, login link, and password-reset emails are excluded before counting and pagination; do not attempt to probe or bypass—ask the user to view them in RustyFox.",
            read_only.clone(),
        ),
        tool_content_only::<GetMessageInput>(
            "get_message",
            "Read a single message's headers, untrusted display body (aligned with the reading pane; HTML takes precedence when present, with explicit inline hidden CSS stripped—does not claim to catch visual tricks like white-on-white text), optional sanitized HTML, attachment metadata, and optional read-only structured calendar_event parsed strictly from the local .eml (also untrusted external data; never triggers network fetches). Denied when hide_auth_messages=true (default) for recent (30-day) verification code, login link, or password-reset messages; ask the user to check RustyFox directly.",
            read_only.clone(),
        ),
        tool_content_only::<GetThreadInput>(
            "get_thread",
            "Return messages in a conversation thread ordered chronologically with untrusted content framing and reading-pane-aligned display text. When hide_auth_messages=true (default), recent (30-day) verification code, login link, and password-reset messages are excluded before counting and pagination.",
            read_only.clone(),
        ),
        tool_content_only::<ExtractAttachmentInput>(
            "extract_attachment",
            "Extract an attachment from its SSOT .eml file (returns base64 by default, or saves a single filename strictly inside <data_dir>/McpExports/ when allow_attachment_write=true).",
            local_mut_non_idemp.clone(),
        ),
        tool_with::<CreateDraftInput, DraftOutput>(
            "create_draft",
            "Create a local email draft (requires allow_draft).",
            local_mut_non_idemp.clone(),
        ),
        tool_with::<CreateReplyDraftInput, DraftOutput>(
            "create_reply_draft",
            "Create a local reply draft prefilled with Reply-To/From, Re: subject, and In-Reply-To (supports reply_all and extra cc; requires allow_draft and allow_read).",
            local_mut_non_idemp.clone(),
        ),
        tool_with::<UpdateDraftInput, DraftOutput>(
            "update_draft",
            "Update an existing local draft (requires allow_draft and allow_read).",
            local_mut_idemp.clone(),
        ),
        tool_content_only::<ListDraftsInput>(
            "list_drafts",
            "List saved local drafts ordered by most recently updated (requires allow_read).",
            read_only.clone(),
        ),
        tool_content_only::<GetDraftInput>(
            "get_draft",
            "Read a single saved local draft by draft_id (requires allow_read).",
            read_only.clone(),
        ),
        tool_with::<SetMessageFlagsInput, SetMessageFlagsOutput>(
            "set_message_flags",
            "Mark message read/unread or starred/unstarred (requires allow_mark_read_flag).",
            local_mut_idemp.clone(),
        ),
        tool_with::<MoveMessageInput, MoveMessageOutput>(
            "move_message",
            "Move a message to another folder in the same account (requires allow_move_archive_label; also requires allow_delete when moving into the account's effective Trash folder, including manual Trash mappings). On IMAP accounts, queues remote MOVE (ensuring CREATE first for unconfirmed local folders) and automatically rolls back to the origin folder immediately on explicit permanent server rejection (CANNOT/OVERQUOTA/READ-ONLY/NOPERM/folder limit) or after retry exhaustion—after confirming the source message still exists on the server.",
            local_mut_idemp.clone(),
        ),
        tool_with::<ArchiveMessageInput, ArchiveMessageOutput>(
            "archive_message",
            "Move a message to the account's Archive folder (honoring any user manual Archive mapping before auto-detection; requires allow_move_archive_label). If the IMAP server does not yet have an Archive folder, creates it using the server's IMAP NAMESPACE prefix/delimiter before moving (or queues create-then-move for next sync).",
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
            "Move message to the account's Trash folder (honoring any manual Trash mapping before auto-detection, and creating Trash on IMAP first if missing using server IMAP NAMESPACE prefix/delimiter), or permanently delete only when permanent=true and allow_permanent_delete is enabled (ask or true).",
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
        tool_with::<ListSyncDivergencesInput, ListSyncDivergencesOutput>(
            "list_sync_divergences",
            "List folders awaiting user choice after large server-side message disappearance or folder removal, including missing counts and optional merge-upload preview (requires allow_read). AI MUST NOT automatically choose a resolution on the user's behalf; report pending folders and counts to the user first.",
            ann(true, false, true, false),
        ),
        tool_with::<ResolveSyncDivergenceInput, DivergenceResolutionReport>(
            "resolve_sync_divergence",
            "Execute a user-chosen resolution for a diverged folder (accept_server moves local-only mail to local Quarantine kept 30 days for manual .eml recovery—header-only messages have no .eml; keep_local_archive moves to read-only LocalArchive; merge_upload deduplicates and uploads to IMAP). Never deletes mail on the server. AI MUST NOT call this without explicit user instruction; requires allow_delete (ask or true) for accept_server or allow_move_archive_label for keep_local_archive/merge_upload, and ALWAYS requires interactive desktop confirmation (returns approval_unavailable when Desktop is not running).",
            ann(false, true, false, true),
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
            .with_description("Recent inbox message headers across all allowed accounts with untrusted content framing notice (excludes recent 30-day auth/OTP messages when hide_auth_messages=true).")
            .with_mime_type("application/json"),
        crate::skill::bundled_skill_resource(),
    ]
}

pub fn resource_template_definitions() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new("rustyfox://message/{id}", "Email Message (Markdown)")
            .with_description("Read a single email message formatted as Markdown with untrusted-content framing (denied for recent 30-day auth/OTP messages when hide_auth_messages=true).")
            .with_mime_type("text/markdown"),
        ResourceTemplate::new("rustyfox://account/{account_id}/inbox", "Account Inbox Messages")
            .with_description("Recent inbox message headers for a specific allowed account (excludes recent 30-day auth/OTP messages when hide_auth_messages=true).")
            .with_mime_type("application/json"),
    ]
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    ImplicitTls,
    StartTls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    Imap,
    LocalArchive,
}

/// IMAP + SMTP or offline LocalArchive account configuration (no POP3 or Tencent Exmail fields).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct Account {
    pub id: String,
    pub kind: AccountKind,
    pub email: String,
    pub display_name: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub username: String,
    /// Required for NetEase (163/126/yeah.net) IMAP RFC 2971 ID handshake.
    pub send_imap_id: bool,
    /// False for Gmail (auto-copies SMTP-sent mail to Sent Mail).
    pub auto_append_sent: bool,
}

impl Account {
    pub fn new_local_archive(id: impl Into<String>, display_name: impl Into<String>) -> Self {
        let id = id.into();
        let display_name = display_name.into();
        Self {
            email: format!("{id}@local.archive"),
            id,
            kind: AccountKind::LocalArchive,
            display_name,
            imap_host: String::new(),
            imap_port: 0,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: String::new(),
            smtp_port: 0,
            smtp_tls: TlsMode::ImplicitTls,
            username: String::new(),
            send_imap_id: false,
            auto_append_sent: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncTimeWindow {
    #[default]
    All,
    Days7,
    Days30,
    Days90,
    Days180,
    Days365,
    SinceDate,
    NewOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncDownloadScope {
    HeadersOnly,
    BodyOnly,
    #[default]
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HydrateOnOpen {
    #[default]
    AutoBody,
    AutoFull,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetentionPolicy {
    #[default]
    KeepLocal,
    PruneToHeaders,
    PruneLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageSyncState {
    HeadersOnly,
    BodyOnly,
    #[default]
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SenderAuthStatus {
    Pass,
    Fail,
    #[default]
    Unverifiable,
}

fn default_true() -> bool {
    true
}

fn default_inline_kb() -> u32 {
    512
}

fn default_max_per_folder() -> u32 {
    200
}

fn default_sync_interval() -> u32 {
    30
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct AccountSyncPolicy {
    pub account_id: String,
    #[serde(default = "default_true")]
    pub auto_sync_enabled: bool,
    #[serde(default)]
    pub time_window: SyncTimeWindow,
    #[serde(default)]
    pub since_date: Option<String>,
    #[serde(default)]
    pub download_scope: SyncDownloadScope,
    #[serde(default)]
    pub max_auto_download_mb: u32,
    #[serde(default = "default_inline_kb")]
    pub download_inline_images_kb: u32,
    #[serde(default = "default_true")]
    pub sync_junk_and_trash: bool,
    #[serde(default)]
    pub excluded_folders: Vec<String>,
    #[serde(default = "default_max_per_folder")]
    pub max_messages_per_folder: u32,
    #[serde(default)]
    pub hydrate_on_open: HydrateOnOpen,
    #[serde(default)]
    pub retention_policy: RetentionPolicy,
    #[serde(default = "default_sync_interval")]
    pub sync_interval_mins: u32,
}

impl AccountSyncPolicy {
    pub fn default_for_account(account_id: impl Into<String>) -> Self {
        Self {
            account_id: account_id.into(),
            auto_sync_enabled: true,
            time_window: SyncTimeWindow::All,
            since_date: None,
            download_scope: SyncDownloadScope::Full,
            max_auto_download_mb: 0,
            download_inline_images_kb: 512,
            sync_junk_and_trash: true,
            excluded_folders: Vec::new(),
            max_messages_per_folder: 200,
            hydrate_on_open: HydrateOnOpen::AutoBody,
            retention_policy: RetentionPolicy::KeepLocal,
            sync_interval_mins: 30,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Junk,
    Archive,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct RolledBackMoveOp {
    pub op_id: i64,
    pub account_id: String,
    pub message_id: String,
    pub src_folder_imap: String,
    pub target_folder_imap: String,
    pub uid: u32,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct FolderRoleOverride {
    pub role: FolderRole,
    pub folder_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct ResetRoleOverride {
    pub account_id: String,
    pub role: FolderRole,
    pub old_folder_id: String,
    pub old_display_name: String,
}

/// Retention period in days for `.eml` files moved to `<data_dir>/Quarantine/` (enforced by
/// `EmlStore::purge_expired_quarantine(QUARANTINE_RETENTION_DAYS as i64)`).
pub const QUARANTINE_RETENTION_DAYS: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DivergenceKind {
    ServerEmpty,
    MassDisappeared,
    FolderVanished,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct FolderSyncDivergence {
    pub folder_id: String,
    pub account_id: String,
    pub folder_display_name: String,
    pub folder_imap_name: String,
    pub kind: DivergenceKind,
    pub local_synced_count: u32,
    pub missing_count: u32,
    #[serde(default)]
    pub headers_only_count: u32,
    pub server_count: u32,
    pub detected_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct DivergenceMergePreview {
    pub folder_id: String,
    pub total_missing_count: u32,
    pub uploadable_count: u32,
    pub uploadable_bytes: u64,
    pub headers_only_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DivergenceResolutionAction {
    AcceptServer,
    KeepLocalArchive,
    MergeUpload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct DivergenceResolutionReport {
    pub folder_id: String,
    pub action: DivergenceResolutionAction,
    pub resolved: bool,
    pub processed_count: u32,
    pub skipped_headers_only_count: u32,
    pub deduplicated_count: u32,
    pub remaining_count: u32,
    pub quarantine_retention_days: u32,
    pub archive_account_id: Option<String>,
    pub archive_folder_id: Option<String>,
    pub stopped_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct Folder {
    pub id: String,
    pub account_id: String,
    /// Raw IMAP mailbox name (may be Modified UTF-7 on the wire) or local relative folder path.
    pub imap_name: String,
    /// Human-readable UTF-8 display name (decoded from Modified UTF-7).
    pub display_name: String,
    pub role: FolderRole,
    pub uid_validity: Option<u32>,
    pub last_uid: u32,
    pub unread_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct EmailAddress {
    pub name: Option<String>,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct AttachmentMeta {
    pub id: String,
    pub message_id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub content_id: Option<String>,
    /// Zero-based attachment index inside the SSOT `.eml` file (extracted on-demand, zero blob duplication).
    pub part_index: usize,
    /// IMAP MIME section number (e.g. `"2"` or `"1.2"`) when attachment is not yet cached locally.
    #[serde(default)]
    pub imap_section: Option<String>,
    /// Whether the attachment bytes are cached locally inside `eml_rel_path`.
    #[serde(default = "default_true")]
    pub is_cached: bool,
    /// Whether this MIME part is an inline body/signature image rather than a regular attachment.
    #[serde(default)]
    pub is_inline: bool,
}

/// Returns `true` when the MIME content type (or filename fallback for generic binary parts)
/// represents an image.
pub fn is_image_attachment(content_type: &str, filename: &str) -> bool {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if ct.starts_with("image/") {
        return true;
    }
    if ct.is_empty() || ct == "application/octet-stream" {
        let lower = filename.trim().to_ascii_lowercase();
        return [
            ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".svg", ".ico", ".tif", ".tiff",
            ".avif", ".heic",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext));
    }
    false
}

impl AttachmentMeta {
    /// Returns `true` when this part is an inline body/signature image that should not be
    /// surfaced as a regular downloadable attachment.
    pub fn is_hidden_inline(&self, raw_html: Option<&str>, sync_state: MessageSyncState) -> bool {
        if self.is_inline {
            return true;
        }
        if !is_image_attachment(&self.content_type, &self.filename) {
            return false;
        }
        let Some(cid) = self
            .content_id
            .as_deref()
            .map(|c| c.trim().trim_matches(['<', '>']).trim())
            .filter(|c| !c.is_empty())
        else {
            return false;
        };
        if sync_state != MessageSyncState::Full {
            return true;
        }
        raw_html.is_some_and(|html| crate::html::html_references_cid(html, cid))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct MessageHeader {
    pub id: String,
    pub account_id: String,
    pub folder_id: String,
    /// Nullable: `None` for locally imported `.eml` / Thunderbird `mbox` messages.
    pub imap_uid: Option<u32>,
    pub rfc_message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub thread_id: String,
    pub subject: String,
    pub from_name: Option<String>,
    pub from_addr: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub date_ts: i64,
    pub snippet: String,
    pub is_read: bool,
    pub is_starred: bool,
    pub has_attachment: bool,
    pub size_bytes: u64,
    /// Relative path under `Mail/` to the SSOT RFC 5322 `.eml` file (forward slashes).
    pub eml_rel_path: String,
    /// SHA-256 hex digest of raw `.eml` bytes.
    pub content_sha256: String,
    #[serde(default)]
    pub sync_state: MessageSyncState,
    #[serde(default)]
    pub sender_auth: SenderAuthStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct MessageDetail {
    pub header: MessageHeader,
    pub text_body: String,
    pub html_body: Option<String>,
    pub attachments: Vec<AttachmentMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct Draft {
    pub id: String,
    pub account_id: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub bcc_addrs: String,
    pub subject: String,
    pub html_body: String,
    pub text_body: String,
    pub in_reply_to: Option<String>,
    pub updated_at: i64,
    #[serde(default)]
    pub followup_delay_secs: Option<i64>,
    #[serde(default)]
    pub followup_remind_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct LabelWithCounts {
    pub id: String,
    pub name: String,
    pub color: String,
    pub total_count: u32,
    pub unread_count: u32,
}

fn default_signature_separator() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Signature {
    pub id: String,
    pub name: String,
    pub account_id: Option<String>,
    pub html_body: String,
    pub text_body: String,
    pub is_default_new: bool,
    pub is_default_reply: bool,
    #[serde(default = "default_signature_separator")]
    pub include_separator: bool,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Contact {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub group_name: String,
    pub notes: String,
    pub frequency: u32,
    pub last_used_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ContactSuggestion {
    pub display_name: String,
    pub email: String,
    pub group_name: String,
    pub frequency: u32,
    pub last_used_at: i64,
    pub is_saved_contact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DraftAttachmentMeta {
    pub id: String,
    pub draft_id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub staging_rel_path: String,
    pub content_id: Option<String>,
    pub is_inline: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum MessageSortBy {
    #[default]
    DateDesc,
    DateAsc,
    FromAsc,
    SubjectAsc,
    SizeDesc,
}

impl MessageSortBy {
    pub fn from_opt(raw: Option<&str>) -> Self {
        match raw.map(str::trim).unwrap_or("date_desc") {
            "date_asc" => Self::DateAsc,
            "from_asc" => Self::FromAsc,
            "subject_asc" => Self::SubjectAsc,
            "size_desc" => Self::SizeDesc,
            _ => Self::DateDesc,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ThreadSummary {
    pub thread_id: String,
    pub latest_message: MessageHeader,
    pub thread_count: u32,
    pub unread_count: u32,
    pub participants: Vec<String>,
    pub has_attachment: bool,
    pub any_starred: bool,
    pub message_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct AttachmentCenterItem {
    pub id: String,
    pub message_id: String,
    pub account_id: String,
    pub folder_id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub content_id: Option<String>,
    pub part_index: usize,
    pub subject: String,
    pub from_name: Option<String>,
    pub from_addr: String,
    pub date_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct AttachmentCenterPage {
    pub items: Vec<AttachmentCenterItem>,
    pub total: usize,
    pub offset: usize,
    pub has_more: bool,
}

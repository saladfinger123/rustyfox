export type AccountKind = "imap" | "local_archive";
export type TlsMode = "implicit_tls" | "start_tls" | "plain_local";
export type FolderRole = "inbox" | "sent" | "drafts" | "trash" | "junk" | "archive" | "custom";

export interface ShellStatus {
  app_name: string;
  app_version: string;
  arch: string;
  demo_mode: boolean;
  data_dir: string;
  mica_applied: boolean;
  mica_status: string;
  decorum_status: string;
  mcp_endpoint: string;
  mcp_running: boolean;
  mcp_mode: string;
  policy_path: string;
}

export interface ProviderPreset {
  label: string;
  domains: string[];
  imap_host: string;
  imap_port: number;
  imap_tls: TlsMode;
  smtp_host: string;
  smtp_port: number;
  smtp_tls: TlsMode;
  send_imap_id: boolean;
  auto_append_sent: boolean;
  auth_hint: string;
}

export interface Account {
  id: string;
  kind: AccountKind;
  email: string;
  display_name: string;
  imap_host: string;
  imap_port: number;
  imap_tls: TlsMode;
  smtp_host: string;
  smtp_port: number;
  smtp_tls: TlsMode;
  username: string;
  send_imap_id: boolean;
  auto_append_sent: boolean;
}

export interface Folder {
  id: string;
  account_id: string;
  imap_name: string;
  display_name: string;
  role: FolderRole;
  uid_validity: number | null;
  last_uid: number;
  unread_count: number;
}

export interface Label {
  id: string;
  name: string;
  color: string;
}

export interface LabelWithCounts extends Label {
  total_count: number;
  unread_count: number;
}

export type FilterMatchMode = "all" | "any";
export type FilterField =
  | "from"
  | "to"
  | "subject"
  | "body"
  | "has_attachment"
  | "account"
  | "size_kb";
export type FilterOp =
  | "contains"
  | "not_contains"
  | "equals"
  | "starts_with"
  | "ends_with"
  | "is_true"
  | "is_false"
  | "greater_than"
  | "less_than";

export interface FilterCondition {
  field: FilterField;
  op: FilterOp;
  value: string;
}

export type FilterAction =
  | { type: "mark_read" }
  | { type: "mark_unread" }
  | { type: "star" }
  | { type: "add_label"; label_name: string }
  | { type: "move_to_folder"; folder_id: string }
  | { type: "archive" }
  | { type: "move_to_trash" }
  | { type: "move_to_junk" };

export interface FilterRule {
  id: string;
  name: string;
  enabled: boolean;
  priority: number;
  match_mode: FilterMatchMode;
  account_id: string | null;
  conditions: FilterCondition[];
  actions: FilterAction[];
  stop_processing: boolean;
  created_at: number;
  updated_at: number;
}

export interface FilterMatchPreview {
  message_id: string;
  subject: string;
  from_addr: string;
  matched_rules: string[];
  actions_summary: string[];
}

export interface FilterRunReport {
  scanned: number;
  matched: number;
  dry_run: boolean;
  previews: FilterMatchPreview[];
}

export interface MessageHeader {
  id: string;
  account_id: string;
  folder_id: string;
  imap_uid: number | null;
  rfc_message_id: string | null;
  in_reply_to: string | null;
  references: string[];
  thread_id: string;
  subject: string;
  from_name: string | null;
  from_addr: string;
  to_addrs: string;
  cc_addrs: string;
  date_ts: number;
  snippet: string;
  is_read: boolean;
  is_starred: boolean;
  has_attachment: boolean;
  size_bytes: number;
  eml_rel_path: string;
  content_sha256: string;
}

export interface AttachmentMeta {
  id: string;
  message_id: string;
  filename: string;
  content_type: string;
  size_bytes: number;
  content_id: string | null;
  part_index: number;
}

export interface ThreadItem {
  header: MessageHeader;
  text_body: string;
  sanitized_html: string | null;
  attachments: AttachmentMeta[];
}

export interface RenderedMessage {
  header: MessageHeader;
  text_body: string;
  sanitized_html: string | null;
  attachments: AttachmentMeta[];
  labels: Label[];
  thread: ThreadItem[];
  reply_to?: string | null;
}

export type MailSortBy = "date_desc" | "date_asc" | "from_asc" | "subject_asc" | "size_desc";

export interface ThreadSummary {
  thread_id: string;
  latest_message: MessageHeader;
  thread_count: number;
  unread_count: number;
  participants: string[];
  has_attachment: boolean;
  any_starred: boolean;
  message_ids: string[];
}

export interface MessageListPage {
  items: MessageHeader[];
  threads: ThreadSummary[];
  total: number;
  offset: number;
  has_more: boolean;
}

export type AttachmentKindFilter = "all" | "pdf" | "doc" | "sheet" | "image" | "archive" | "other";
export type AttachmentSortBy = "date_desc" | "date_asc" | "size_desc" | "size_asc" | "name_asc";

export interface AttachmentCenterItem {
  id: string;
  message_id: string;
  account_id: string;
  folder_id: string;
  filename: string;
  content_type: string;
  size_bytes: number;
  content_id: string | null;
  part_index: number;
  subject: string;
  from_name: string | null;
  from_addr: string;
  date_ts: number;
}

export interface AttachmentCenterPage {
  items: AttachmentCenterItem[];
  total: number;
  offset: number;
  has_more: boolean;
}

export interface AttachmentPreviewPayload {
  filename: string;
  content_type: string;
  size_bytes: number;
  kind: "image" | "pdf" | "text" | "unsupported";
  data_uri: string | null;
  text_content: string | null;
  message: string | null;
}

export interface Draft {
  id: string;
  account_id: string;
  to_addrs: string;
  cc_addrs: string;
  bcc_addrs: string;
  subject: string;
  html_body: string;
  text_body: string;
  in_reply_to: string | null;
  updated_at: number;
}

export interface ImportStats {
  account_id: string;
  folders_touched: number;
  imported: number;
  skipped_expunged: number;
  skipped_duplicates: number;
  errors: number;
}

export interface ImportProgress {
  phase: string;
  current_folder: string;
  folders_touched: number;
  imported: number;
  skipped_expunged: number;
  skipped_duplicates: number;
  errors: number;
  done: boolean;
}

export interface SyncSummary {
  account_id: string;
  folders_synced: number;
  messages_fetched: number;
  filters_matched: number;
}

export interface McpPolicy {
  server: {
    http_enabled: boolean;
    http_bind: string;
    require_bearer_token: boolean;
  };
  permissions: {
    allow_read: boolean;
    allow_draft: boolean;
    allow_attachment_write: boolean;
    allow_mark_read_flag: boolean;
    allow_move_archive_label: boolean;
    allow_delete: boolean;
    allow_permanent_delete: boolean;
    allow_send: boolean;
  };
  limits: {
    max_sends_per_hour: number;
    max_attachment_read_mb: number;
    max_recipients_per_send: number;
    allowed_accounts: string[];
    allowed_recipient_domains: string[];
  };
}

export interface McpSettingsSnapshot {
  policy: McpPolicy;
  bearer_token: string;
  token_warning?: string | null;
  endpoint: string;
  running: boolean;
  mode_badge: string;
  policy_path: string;
  stdio_config_json: string;
}

export interface AuditLogEntry {
  id: number;
  ts: number;
  transport: string;
  tool_name: string;
  account_id: string | null;
  args_digest: string;
  allowed: boolean;
  outcome: string;
  detail: string;
}

export type ThemePreference = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";
export type AccentMode = "blue" | "copper";
export type DensityMode = "compact" | "comfortable";
export type PaneLayout = "right" | "bottom";
export type ShortcutScheme = "default" | "outlook" | "gmail";
export type SettingsSection =
  | "general"
  | "reading_compose"
  | "signatures"
  | "privacy"
  | "shortcuts"
  | "storage_about";
export type MarkReadOnSelectMode = "immediate" | "delay_1s" | "manual";
export type ComposeAutoSaveSecs = 0 | 15 | 30 | 60;
export type UndoSendSecs = 0 | 5 | 10;

export interface Signature {
  id: string;
  name: string;
  account_id: string | null;
  html_body: string;
  text_body: string;
  is_default_new: boolean;
  is_default_reply: boolean;
  updated_at: number;
}

export interface Contact {
  id: string;
  display_name: string;
  email: string;
  group_name: string;
  notes: string;
  frequency: number;
  last_used_at: number;
  created_at: number;
}

export interface ContactSuggestion {
  display_name: string;
  email: string;
  group_name: string;
  frequency: number;
  last_used_at: number;
  is_saved_contact: boolean;
}

export interface DraftAttachmentView {
  id: string;
  draft_id: string;
  filename: string;
  content_type: string;
  size_bytes: number;
  content_id: string | null;
  is_inline: boolean;
  data_uri: string | null;
}

export interface ImapConnectionTestResult {
  ok: boolean;
  idle_supported: boolean;
  id_handshake_sent: boolean;
  folder_count: number;
  capabilities: string[];
  sample_folders: string[];
}

export interface DragMessagesPayload {
  accountId: string;
  folderId: string;
  ids: string[];
}

export interface UpdateCheckResult {
  current_version: string;
  available: boolean;
  version: string | null;
  date: string | null;
  notes: string | null;
}

export interface UpdateProgressEvent {
  stage: "downloading" | "installing";
  downloaded: number;
  total: number | null;
}

export interface MailtoPayload {
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  body: string;
}

export interface ComposeAttachment {
  id: string;
  filename: string;
  content_type: string;
  size_bytes: number;
  base64?: string;
  source_message_id?: string;
  source_part_index?: number;
  draft_attachment_id?: string;
  content_id?: string;
  is_inline?: boolean;
  data_uri?: string;
}

export interface ComposeData {
  accountId: string;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  htmlBody: string;
  textBody: string;
  inReplyTo?: string | null;
  references: string[];
  attachments: ComposeAttachment[];
  draftId?: string | null;
  signatureId?: string | null;
  composeKind?: "new" | "reply" | "forward";
  dirty: boolean;
}

export type WorkspaceTab =
  | { id: "mail"; kind: "mail"; title: string; closable: false }
  | { id: string; kind: "message"; title: string; closable: true; messageId: string }
  | { id: string; kind: "compose"; title: string; closable: true; compose: ComposeData }
  | { id: "tab_filters_labels"; kind: "filters_labels"; title: string; closable: true }
  | {
      id: "tab_accounts_archive";
      kind: "accounts_archive";
      title: string;
      closable: true;
      section: "accounts" | "archive";
    }
  | { id: "tab_contacts"; kind: "contacts"; title: string; closable: true }
  | { id: "tab_attachments"; kind: "attachments"; title: string; closable: true }
  | { id: "tab_mcp"; kind: "mcp"; title: string; closable: true }
  | {
      id: "tab_settings";
      kind: "settings";
      title: string;
      closable: true;
      section?: SettingsSection;
    };

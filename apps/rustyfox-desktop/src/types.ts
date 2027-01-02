import type {
  Account,
  AccountConnectionStatus_Serialize,
  AccountKind,
  AccountSyncPolicy_Serialize,
  ApprovalKind,
  ApprovalRequestPayload_Serialize,
  AttachmentCenterItem_Serialize,
  AttachmentCenterPage_Serialize,
  AttachmentMeta_Serialize,
  AttachmentPreviewPayload_Serialize,
  AuditLogEntry_Serialize,
  BulkQueryActionResult,
  CalendarAttendeeRole,
  CalendarDateTimeValue_Serialize,
  CalendarEvent_Serialize,
  CalendarInviteCardState_Serialize,
  CalendarJoinLink_Serialize,
  CalendarMethod,
  CalendarPartStat,
  CalendarPerson_Serialize,
  CalendarRecurrenceFreq,
  CalendarRecurrence_Serialize,
  CalendarStatus,
  CalendarSupersedingInfo,
  CalendarSupersedingKind,
  ClientImportProgress,
  ClientImportResult_Serialize,
  ClientImportSelection,
  ClientImportStateSnapshot_Serialize,
  ClientKind,
  Contact,
  ContactSuggestion,
  DataDirConflictInfo,
  DiscoveredAccountSummary_Serialize,
  DiscoveredImapSettings_Serialize,
  DiscoveredMailConfig_Serialize,
  DiscoveredProfileSummary_Serialize,
  DiscoveredSecurityMode,
  DiscoverySource,
  DiskSpaceCheck,
  DivergenceKind,
  DivergenceMergePreview,
  DivergenceResolutionAction,
  DivergenceResolutionReport,
  DraftAttachmentView_Serialize,
  Draft_Serialize,
  FailedFolderImport,
  FailedMessageItem,
  FilterAction,
  FilterCondition_Serialize,
  FilterField,
  FilterMatchMode,
  FilterMatchPreview,
  FilterOp,
  FilterRule_Serialize,
  FilterRunReport,
  FolderRole,
  FolderRoleOverride,
  FolderStats,
  FolderSyncDivergence,
  Folder_Serialize,
  FollowupReminder_Serialize,
  FollowupReminderView_Serialize,
  FollowupStatus,
  FollowupTargetLocation,
  HydrateOnOpen,
  ImapConnectionTestResult_Serialize,
  ImportStats,
  ImportedArchiveResult,
  Label,
  LabelWithCounts,
  LocalCoverageReason,
  MailtoPayload,
  McpClientConfigSnippet,
  McpPolicy_Serialize,
  McpSettingsSnapshot_Serialize,
  MessageHeader_Serialize,
  MessageListPage_Serialize,
  MessageSyncState,
  MessageWarning,
  MessageWarningKind,
  OutboxMessage_Serialize,
  OutboxScheduleKind,
  OutboxStatus,
  OutgoingWarning,
  OutgoingWarningKind,
  ParsedSearchQueryResult_Serialize,
  PendingAccountSetup_Serialize,
  PendingImapOp_Serialize,
  ProviderPreset,
  RenderedMessage_Serialize,
  ResetRoleOverride,
  RetentionPolicy,
  SanitizedSignatureResult,
  SavedSearchScopeStatus,
  SavedSearch_Serialize,
  ScheduledSendOutput,
  SearchFilterDraft_Deserialize,
  SearchFilterDraft_Serialize,
  SearchLocalCoverage_Serialize,
  SearchMatchContext,
  SkillInstallOutcome,
  SkillInstallState,
  SkillTargetStatus_Serialize,
  SearchMatchField,
  SearchWarningKind,
  SearchWarning_Serialize,
  SenderAuthStatus,
  ShellStatus,
  Signature_Serialize,
  SourceAccountKind,
  StorageFormatKind,
  SyncDownloadScope,
  SyncSummary_Serialize,
  SyncTimeWindow,
  ThreadItem_Serialize,
  ThreadSummary_Serialize,
  TlsMode,
  TnefAttachmentInfo,
  TnefListing,
  UpdateCheckResult_Serialize,
  WarningSeverity,
} from "./bindings";

export type {
  Account,
  AccountKind,
  ApprovalKind,
  BulkQueryActionResult,
  CalendarAttendeeRole,
  CalendarMethod,
  CalendarPartStat,
  CalendarRecurrenceFreq,
  CalendarStatus,
  CalendarSupersedingInfo,
  CalendarSupersedingKind,
  ClientImportProgress,
  ClientImportSelection,
  ClientKind,
  Contact,
  ContactSuggestion,
  DataDirConflictInfo,
  DiscoveredSecurityMode,
  DiscoverySource,
  DiskSpaceCheck,
  DivergenceKind,
  DivergenceMergePreview,
  DivergenceResolutionAction,
  DivergenceResolutionReport,
  FailedFolderImport,
  FailedMessageItem,
  FilterAction,
  FilterField,
  FilterMatchMode,
  FilterMatchPreview,
  FilterOp,
  FilterRunReport,
  FolderRole,
  FolderRoleOverride,
  FolderStats,
  FolderSyncDivergence,
  FollowupStatus,
  FollowupTargetLocation,
  HydrateOnOpen,
  ImportStats,
  ImportedArchiveResult,
  Label,
  LabelWithCounts,
  LocalCoverageReason,
  MailtoPayload,
  McpClientConfigSnippet,
  MessageSyncState,
  MessageWarning,
  MessageWarningKind,
  OutboxScheduleKind,
  OutboxStatus,
  OutgoingWarning,
  OutgoingWarningKind,
  ProviderPreset,
  ResetRoleOverride,
  RetentionPolicy,
  SanitizedSignatureResult,
  SavedSearchScopeStatus,
  ScheduledSendOutput,
  SearchMatchContext,
  SearchMatchField,
  SearchWarningKind,
  SenderAuthStatus,
  ShellStatus,
  SkillInstallOutcome,
  SkillInstallState,
  SourceAccountKind,
  StorageFormatKind,
  SyncDownloadScope,
  SyncTimeWindow,
  TlsMode,
  TnefAttachmentInfo,
  TnefListing,
  WarningSeverity,
};

export type AccountConnectionStatus = AccountConnectionStatus_Serialize;
export type ClientImportResult = ClientImportResult_Serialize;
export type ClientImportStateSnapshot = ClientImportStateSnapshot_Serialize;
export type DiscoveredAccountSummary = DiscoveredAccountSummary_Serialize;
export type DiscoveredImapSettings = DiscoveredImapSettings_Serialize;
export type DiscoveredProfileSummary = DiscoveredProfileSummary_Serialize;
export type PendingAccountSetup = PendingAccountSetup_Serialize;
export type DiscoveredMailConfig = DiscoveredMailConfig_Serialize;
export type AccountSyncPolicy = AccountSyncPolicy_Serialize;
export type ImapConnectionTestResult = ImapConnectionTestResult_Serialize;

export type AttachmentCenterItem = AttachmentCenterItem_Serialize;
export type AttachmentCenterPage = AttachmentCenterPage_Serialize;
export type AttachmentMeta = AttachmentMeta_Serialize;
export type AttachmentPreviewPayload = Omit<AttachmentPreviewPayload_Serialize, "kind"> & {
  kind: "image" | "pdf" | "text" | "unsupported";
};
export type AuditLogEntry = AuditLogEntry_Serialize;
export type Draft = Draft_Serialize;
export type DraftAttachmentView = DraftAttachmentView_Serialize;
export type FilterCondition = FilterCondition_Serialize;
export type FilterRule = FilterRule_Serialize;
export type Folder = Folder_Serialize;
export type WritePermission = boolean | "ask";
export type ApprovalRequestPayload = ApprovalRequestPayload_Serialize;
export type McpPolicy = McpPolicy_Serialize;
export type McpSettingsSnapshot = McpSettingsSnapshot_Serialize;
export type SkillTargetStatus = SkillTargetStatus_Serialize;
export type MessageHeader = MessageHeader_Serialize;
export type MessageListPage = MessageListPage_Serialize;
export type ParsedSearchQueryResult = ParsedSearchQueryResult_Serialize;
export type SavedSearch = SavedSearch_Serialize;
export type SearchFilterDraft = SearchFilterDraft_Serialize;
export type SearchFilterDraftInput = SearchFilterDraft_Deserialize;
export type SearchLocalCoverage = SearchLocalCoverage_Serialize;
export type SearchWarning = SearchWarning_Serialize;
export type OutboxMessage = OutboxMessage_Serialize;
export type FollowupReminder = FollowupReminder_Serialize;
export type FollowupReminderView = FollowupReminderView_Serialize;
export type CalendarDateTimeValue = CalendarDateTimeValue_Serialize;
export type CalendarEvent = CalendarEvent_Serialize;
export type CalendarInviteCardState = CalendarInviteCardState_Serialize;
export type CalendarJoinLink = CalendarJoinLink_Serialize;
export type CalendarPerson = CalendarPerson_Serialize;
export type CalendarRecurrence = CalendarRecurrence_Serialize;
export type PendingImapOp = PendingImapOp_Serialize;
export type ThreadItem = ThreadItem_Serialize;
export type RenderedMessage = RenderedMessage_Serialize;

export interface OutboxSendEvent {
  outbox_id: string;
  schedule_kind?: OutboxScheduleKind | string;
  status: OutboxStatus | string;
  message_id: string | null;
  eml_rel_path: string | null;
  mode: string;
  warning: string | null;
  error: string | null;
}

export interface FollowupDueEvent {
  id: string;
  account_id: string;
  subject: string;
  to_addrs: string;
  remind_at: number;
  sync_stale: boolean;
}

export type BulkQueryAction =
  | "mark_read"
  | "mark_unread"
  | "star"
  | "unstar"
  | "archive"
  | "junk"
  | "trash"
  | "inbox"
  | "move_to_folder"
  | "add_label"
  | "remove_label"
  | "delete_permanent";
export type Signature = Signature_Serialize;
export interface SignatureFocusTarget {
  signatureId?: string | null;
  createForAccountId?: string | null;
  nonce: number;
}
export type SyncSummary = SyncSummary_Serialize;
export type ThreadSummary = ThreadSummary_Serialize;
export type UpdateCheckResult = UpdateCheckResult_Serialize;

export type MailSortBy = "date_desc" | "date_asc" | "from_asc" | "subject_asc" | "size_desc";
export type FolderSortMode = "default" | "name_asc" | "name_desc" | "unread_desc" | "manual";

export type SearchScope = "folder" | "account" | "all";

export type PinnedSidebarItem =
  | { kind: "view"; id: "unified_inbox" | "all" | "unread" | "starred" | "has_attachment" | "today" }
  | { kind: "folder"; accountId: string; folderId: string }
  | { kind: "label"; labelId: string; labelName: string };
export type AttachmentKindFilter = "all" | "pdf" | "doc" | "sheet" | "image" | "archive" | "other";
export type AttachmentSortBy = "date_desc" | "date_asc" | "size_desc" | "size_asc" | "name_asc";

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

export type ThemePreference = "system" | "light" | "dark";
export type MotionPreference = "system" | "full" | "reduced" | "off";
export type ResolvedMotion = "full" | "reduced" | "off";
export type LanguagePreference = "system" | "zh-CN" | "en-US";
export type ResolvedLanguage = "zh-CN" | "en-US";
export type ResolvedTheme = "light" | "dark";
export type AccentMode = "blue" | "copper";
export type DensityMode = "compact" | "comfortable";
export type PaneLayout = "right" | "bottom";
export type RemoteImagePolicy = "trusted_only" | "always";
export type TaskbarBadgeMode = "count" | "dot" | "off";
export type ShortcutScheme = "default" | "outlook" | "gmail";
export type SettingsSection =
  | "general"
  | "reading_compose"
  | "signatures"
  | "privacy"
  | "shortcuts"
  | "storage_about";
export type MarkReadDelayMs = 0 | 2000 | 5000 | -1;
export type ComposeAutoSaveSecs = 0 | 15 | 30 | 60;
export type UndoSendSecs = 0 | 5 | 10;

export type CommandPaletteTab = "all" | "mail" | "contacts" | "attachments";

export type CommandPaletteFilterChip =
  | { kind: "unread" }
  | { kind: "starred" }
  | { kind: "has_attachment" }
  | { kind: "account"; accountId: string; label: string }
  | { kind: "label"; name: string }
  | { kind: "range"; range: "today" | "7d" | "30d" };

export interface FolderIdRedirect {
  old_folder_id: string;
  new_folder_id: string;
  account_id: string;
}

export type RecentPaletteItem =
  | {
      kind: "mail";
      id: string;
      title: string;
      subtitle: string;
      accountId: string;
      folderId: string;
    }
  | {
      kind: "attachment";
      messageId: string;
      partIndex: number;
      filename: string;
      contentType: string;
      sizeBytes: number;
      subject: string;
      accountId: string;
      folderId: string;
    };

export interface DragMessagesPayload {
  accountId: string;
  folderId: string;
  folderIds?: string[];
  ids: string[];
}

export interface UpdateProgressEvent {
  stage: "downloading" | "installing";
  downloaded: number;
  total: number | null;
}

export interface SyncProgressEvent {
  account_id: string;
  stage: "connecting" | "listing" | "syncing_folder" | "fetching" | "done" | "error" | "cancelled";
  folder_name: string | null;
  folder_index: number;
  folder_total: number;
  fetched: number;
  total: number;
  host: string | null;
  detail: string | null;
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
  quotedHtml?: string;
  sendingPending?: boolean;
  inReplyTo?: string | null;
  references: string[];
  attachments: ComposeAttachment[];
  draftId?: string | null;
  signatureId?: string | null;
  composeKind?: "new" | "reply" | "forward" | "draft";
  followupDelaySecs?: number | null;
  followupRemindAt?: number | null;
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
  | { id: "tab_contacts"; kind: "contacts"; title: string; closable: true; initialSearch?: string }
  | { id: "tab_attachments"; kind: "attachments"; title: string; closable: true }
  | { id: "tab_mcp"; kind: "mcp"; title: string; closable: true; dirty?: boolean }
  | {
      id: "tab_settings";
      kind: "settings";
      title: string;
      closable: true;
      section?: SettingsSection;
    };

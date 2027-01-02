/// <reference types="vite/client" />
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { commands } from "./bindings";
import type {
  Account,
  AccountConnectionStatus,
  AccountSyncPolicy,
  ApprovalRequestPayload,
  AttachmentCenterPage,
  AttachmentKindFilter,
  AttachmentPreviewPayload,
  AttachmentSortBy,
  AuditLogEntry,
  BulkQueryAction,
  BulkQueryActionResult,
  ClientImportResult,
  ClientImportSelection,
  ClientImportStateSnapshot,
  Contact,
  ContactSuggestion,
  DiscoveredMailConfig,
  DiscoveredProfileSummary,
  DiskSpaceCheck,
  DivergenceMergePreview,
  DivergenceResolutionAction,
  DivergenceResolutionReport,
  Draft,
  DraftAttachmentView,
  FilterAction,
  FilterCondition,
  FilterMatchMode,
  FilterRule,
  FilterRunReport,
  Folder,
  FolderRoleOverride,
  FolderStats,
  FolderSyncDivergence,
  FollowupDueEvent,
  FollowupReminder,
  FollowupReminderView,
  FollowupTargetLocation,
  ImapConnectionTestResult,
  ImportStats,
  Label,
  LabelWithCounts,
  MailSortBy,
  MailtoPayload,
  McpPolicy,
  McpSettingsSnapshot,
  MessageHeader,
  MessageListPage,
  OutboxMessage,
  OutboxSendEvent,
  OutgoingWarning,
  ParsedSearchQueryResult,
  PendingAccountSetup,
  PendingImapOp,
  ProviderPreset,
  RenderedMessage,
  SavedSearch,
  ScheduledSendOutput,
  SearchFilterDraftInput,
  SearchLocalCoverage,
  ShellStatus,
  Signature,
  SanitizedSignatureResult,
  SyncSummary,
  ThreadItem,
  TnefListing,
  UpdateCheckResult,
} from "./types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

type PreviewApi = typeof import("./previewMock").previewApi;
let previewApiPromise: Promise<PreviewApi> | null = null;

async function getPreviewApi(): Promise<PreviewApi> {
  if (!import.meta.env.DEV) {
    throw new Error("RustyFox desktop IPC is unavailable outside the Tauri runtime");
  }
  if (!previewApiPromise) {
    previewApiPromise = import("./previewMock").then((m) => m.previewApi);
  }
  return previewApiPromise;
}

type CommandsMap = typeof commands;
type SymmetricCommandKey = {
  [K in keyof CommandsMap & keyof PreviewApi]: CommandsMap[K] extends (...args: infer A) => Promise<infer R>
    ? PreviewApi[K] extends (...args: A) => Promise<R>
      ? K
      : never
    : never;
}[keyof CommandsMap & keyof PreviewApi];

function bridge<K extends SymmetricCommandKey>(key: K): CommandsMap[K] {
  return ((...args: Parameters<CommandsMap[K]>) => {
    if (isTauriRuntime()) {
      return (commands[key] as (...a: unknown[]) => unknown)(...args);
    }
    return getPreviewApi().then((preview) =>
      (preview[key] as (...a: unknown[]) => unknown)(...args),
    );
  }) as CommandsMap[K];
}

export const api = {
  getShellStatus: bridge("getShellStatus"),

  async setWindowTheme(isDark: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await commands.setWindowTheme(isDark);
    }
  },

  async showSnapOverlay(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("plugin:decorum|show_snap_overlay");
    }
  },

  listPresets: bridge("listPresets"),

  lookupPreset: bridge("lookupPreset"),

  async checkCrossDomainHostConfirmation(
    email: string,
    imapHost: string,
    smtpHost?: string | null,
  ): Promise<boolean> {
    if (isTauriRuntime()) {
      return commands.checkCrossDomainHostConfirmation(email, imapHost, smtpHost ?? null);
    }
    return (await getPreviewApi()).checkCrossDomainHostConfirmation(email, imapHost, smtpHost ?? null);
  },

  discoverMailConfig: bridge("discoverMailConfig"),

  listAccounts: bridge("listAccounts"),

  listAccountStatuses: bridge("listAccountStatuses"),

  async testImapConnection(input: {
    account_id?: string | null;
    email: string;
    username?: string;
    password?: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    send_imap_id?: boolean;
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    try_smtp_fallback?: boolean;
    confirm_cross_domain_hosts?: boolean;
  }): Promise<ImapConnectionTestResult> {
    if (isTauriRuntime()) return commands.testImapConnection(input);
    return (await getPreviewApi()).testImapConnection(input);
  },

  async addImapAccount(input: {
    email: string;
    display_name: string;
    username?: string;
    password: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    send_imap_id?: boolean;
    auto_append_sent?: boolean;
    sync_policy?: AccountSyncPolicy | null;
    confirm_cross_domain_hosts?: boolean;
  }): Promise<Account> {
    if (isTauriRuntime()) return commands.addImapAccount(input);
    return (await getPreviewApi()).addImapAccount(input);
  },

  async updateImapAccount(input: {
    id: string;
    display_name: string;
    username?: string;
    password?: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    send_imap_id?: boolean;
    auto_append_sent?: boolean;
    sync_policy?: AccountSyncPolicy | null;
    confirm_cross_domain_hosts?: boolean;
  }): Promise<Account> {
    if (isTauriRuntime()) return commands.updateImapAccount(input);
    return (await getPreviewApi()).updateImapAccount(input);
  },

  getAccountSyncPolicy: bridge("getAccountSyncPolicy"),

  async saveAccountSyncPolicy(policy: AccountSyncPolicy): Promise<AccountSyncPolicy> {
    if (isTauriRuntime()) return commands.saveAccountSyncPolicy(policy);
    return (await getPreviewApi()).saveAccountSyncPolicy(policy);
  },

  async deleteAccount(accountId: string, deleteLocalEmls = false): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteAccount(accountId, deleteLocalEmls);
    return (await getPreviewApi()).deleteAccount(accountId, deleteLocalEmls);
  },

  listFolders: bridge("listFolders"),

  async listFolderIdRedirects(): Promise<Array<{ old_folder_id: string; new_folder_id: string; account_id: string }>> {
    if (isTauriRuntime()) {
      return commands.listFolderIdRedirects();
    }
    return [];
  },

  async getFolderRoleOverrides(accountId: string): Promise<FolderRoleOverride[]> {
    if (isTauriRuntime()) {
      return commands.getFolderRoleOverrides(accountId);
    }
    return (await getPreviewApi()).getFolderRoleOverrides(accountId);
  },

  async setFolderRoleOverrides(
    accountId: string,
    overrides: FolderRoleOverride[],
  ): Promise<FolderRoleOverride[]> {
    if (isTauriRuntime()) {
      return commands.setFolderRoleOverrides(accountId, overrides);
    }
    return (await getPreviewApi()).setFolderRoleOverrides(accountId, overrides);
  },

  async listFolderSyncDivergences(accountId?: string | null): Promise<FolderSyncDivergence[]> {
    if (isTauriRuntime()) {
      return commands.listFolderSyncDivergences(accountId ?? null);
    }
    return (await getPreviewApi()).listFolderSyncDivergences(accountId ?? null);
  },

  async previewDivergenceMerge(folderId: string): Promise<DivergenceMergePreview> {
    if (isTauriRuntime()) {
      return commands.previewDivergenceMerge(folderId);
    }
    return (await getPreviewApi()).previewDivergenceMerge(folderId);
  },

  async resolveFolderSyncDivergence(
    folderId: string,
    action: DivergenceResolutionAction,
  ): Promise<DivergenceResolutionReport> {
    if (isTauriRuntime()) {
      return commands.resolveFolderSyncDivergence(folderId, action);
    }
    return (await getPreviewApi()).resolveFolderSyncDivergence(folderId, action);
  },

  async createFolder(accountId: string, name: string, parentFolderId?: string | null): Promise<Folder> {
    if (isTauriRuntime()) return commands.createFolder(accountId, name, parentFolderId ?? null);
    return (await getPreviewApi()).createFolder(accountId, name, parentFolderId);
  },

  renameFolder: bridge("renameFolder"),

  deleteFolder: bridge("deleteFolder"),

  markFolderAllRead: bridge("markFolderAllRead"),

  emptyTrashFolder: bridge("emptyTrashFolder"),

  getFolderStats: bridge("getFolderStats"),

  async openFolderDir(folderId: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.openFolderDir(folderId);
      return;
    }
    await (await getPreviewApi()).openFolderDir(folderId);
  },

  async searchMessages(params: {
    query: string;
    accountId?: string | null;
    folderId?: string | null;
    specialView?: string | null;
    sortBy?: MailSortBy;
    groupByThread?: boolean;
    limit?: number;
    offset?: number;
  }): Promise<MessageListPage> {
    const limit = params.limit ?? 100;
    const offset = params.offset ?? 0;
    const sortBy = params.sortBy ?? "date_desc";
    const groupByThread = Boolean(params.groupByThread);
    if (isTauriRuntime()) {
      return commands.searchMessages(
        params.query,
        params.accountId ?? null,
        params.folderId ?? null,
        params.specialView ?? null,
        sortBy,
        groupByThread,
        limit,
        offset,
      );
    }
    return (await getPreviewApi()).searchMessages(params);
  },

  async parseSearchQuery(query: string): Promise<ParsedSearchQueryResult> {
    if (isTauriRuntime()) return commands.parseSearchQuery(query);
    return (await getPreviewApi()).parseSearchQuery(query);
  },

  async formatSearchQuery(draft: SearchFilterDraftInput): Promise<string> {
    if (isTauriRuntime()) return commands.formatSearchQuery(draft);
    return (await getPreviewApi()).formatSearchQuery(draft);
  },

  async getSearchLocalCoverage(params?: {
    accountId?: string | null;
    folderId?: string | null;
    specialView?: string | null;
  }): Promise<SearchLocalCoverage> {
    if (isTauriRuntime()) {
      return commands.getSearchLocalCoverage(
        params?.accountId ?? null,
        params?.folderId ?? null,
        params?.specialView ?? null,
      );
    }
    return (await getPreviewApi()).getSearchLocalCoverage(params);
  },

  async listSavedSearches(): Promise<SavedSearch[]> {
    if (isTauriRuntime()) return commands.listSavedSearches();
    return (await getPreviewApi()).listSavedSearches();
  },

  async saveSearchPreset(params: {
    id?: string | null;
    name: string;
    query: string;
    accountId?: string | null;
    folderId?: string | null;
  }): Promise<SavedSearch> {
    if (isTauriRuntime()) {
      return commands.saveSearchPreset(
        params.id ?? null,
        params.name,
        params.query,
        params.accountId ?? null,
        params.folderId ?? null,
      );
    }
    return (await getPreviewApi()).saveSearchPreset(params);
  },

  async renameSavedSearch(id: string, name: string): Promise<SavedSearch | null> {
    if (isTauriRuntime()) return commands.renameSavedSearch(id, name);
    return (await getPreviewApi()).renameSavedSearch(id, name);
  },

  async deleteSavedSearch(id: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteSavedSearch(id);
    return (await getPreviewApi()).deleteSavedSearch(id);
  },

  async listThreadHeaders(threadId: string, accountId?: string | null): Promise<MessageHeader[]> {
    if (isTauriRuntime()) return commands.listThreadHeaders(threadId, accountId ?? null);
    return (await getPreviewApi()).listThreadHeaders(threadId, accountId ?? null);
  },

  async listAttachmentsCenter(params: {
    query?: string;
    kind?: AttachmentKindFilter;
    accountId?: string | null;
    sortBy?: AttachmentSortBy;
    limit?: number;
    offset?: number;
  }): Promise<AttachmentCenterPage> {
    const limit = params.limit ?? 100;
    const offset = params.offset ?? 0;
    if (isTauriRuntime()) {
      return commands.listAttachmentsCenter(
        params.query ?? "",
        params.kind ?? "all",
        params.accountId ?? null,
        params.sortBy ?? "date_desc",
        limit,
        offset,
      );
    }
    return (await getPreviewApi()).listAttachmentsCenter(params);
  },

  getMessageDetail: bridge("getMessageDetail"),

  hydrateMessageContent: bridge("hydrateMessageContent"),

  getThreadItemBody: bridge("getThreadItemBody"),

  async setMessageFlags(messageIds: string[], isRead?: boolean, isStarred?: boolean): Promise<number> {
    if (isTauriRuntime()) return commands.setMessageFlags(messageIds, isRead ?? null, isStarred ?? null);
    return (await getPreviewApi()).setMessageFlags(messageIds, isRead, isStarred);
  },

  async moveMessagesToRole(
    messageIds: string[],
    targetRole: "archive" | "trash" | "inbox" | "junk",
  ): Promise<{ message_id: string; folder_id: string }[]> {
    if (isTauriRuntime()) return commands.moveMessagesToRole(messageIds, targetRole);
    return (await getPreviewApi()).moveMessagesToRole(messageIds, targetRole);
  },

  moveMessagesToFolder: bridge("moveMessagesToFolder"),

  restoreMessagesToFolders: bridge("restoreMessagesToFolders"),

  deleteMessagesPermanently: bridge("deleteMessagesPermanently"),

  async bulkActionByQuery(params: {
    query: string;
    accountId?: string | null;
    folderId?: string | null;
    specialView?: string | null;
    action: BulkQueryAction;
    labelName?: string | null;
    targetFolderId?: string | null;
  }): Promise<BulkQueryActionResult> {
    if (isTauriRuntime()) {
      return commands.bulkActionByQuery(
        params.query,
        params.accountId ?? null,
        params.folderId ?? null,
        params.specialView ?? null,
        params.action,
        params.labelName ?? null,
        params.targetFolderId ?? null,
      );
    }
    return (await getPreviewApi()).bulkActionByQuery(params);
  },

  listLabels: bridge("listLabels"),

  upsertLabel: bridge("upsertLabel"),

  deleteLabel: bridge("deleteLabel"),

  async getLabelsForMessages(messageIds: string[]): Promise<Record<string, Label[]>> {
    if (isTauriRuntime()) return commands.getLabelsForMessages(messageIds);
    return (await getPreviewApi()).getLabelsForMessages(messageIds);
  },

  setMessagesLabel: bridge("setMessagesLabel"),

  listFilters: bridge("listFilters"),

  async upsertFilter(input: {
    id?: string | null;
    name: string;
    enabled: boolean;
    priority?: number;
    match_mode: FilterMatchMode;
    account_id?: string | null;
    conditions: FilterCondition[];
    actions: FilterAction[];
    stop_processing: boolean;
  }): Promise<FilterRule> {
    if (isTauriRuntime()) return commands.upsertFilter(input);
    return (await getPreviewApi()).upsertFilter(input);
  },

  deleteFilter: bridge("deleteFilter"),

  async reorderFilters(orderedIds: string[]): Promise<void> {
    if (isTauriRuntime()) {
      await commands.reorderFilters(orderedIds);
      return;
    }
    await (await getPreviewApi()).reorderFilters(orderedIds);
  },

  runFiltersOnFolder: bridge("runFiltersOnFolder"),

  async listDrafts(accountId?: string | null): Promise<Draft[]> {
    if (isTauriRuntime()) return commands.listDrafts(accountId ?? null);
    return (await getPreviewApi()).listDrafts(accountId);
  },

  getDraft: bridge("getDraft"),

  deleteDraft: bridge("deleteDraft"),

  listDraftAttachments: bridge("listDraftAttachments"),

  async saveDraft(input: {
    id?: string | null;
    account_id: string;
    to_addrs: string;
    cc_addrs?: string;
    bcc_addrs?: string;
    subject: string;
    html_body?: string;
    text_body: string;
    in_reply_to?: string | null;
    attachments?: {
      id?: string;
      filename: string;
      content_type?: string;
      base64?: string;
      source_message_id?: string;
      source_part_index?: number;
      draft_attachment_id?: string;
      content_id?: string;
      is_inline?: boolean;
    }[];
    followup_delay_secs?: number | null;
    followup_remind_at?: number | null;
  }): Promise<Draft> {
    if (isTauriRuntime()) return commands.saveDraft(input);
    return (await getPreviewApi()).saveDraft(input);
  },

  async sendEmail(input: {
    account_id: string;
    to: string[];
    cc?: string[];
    bcc?: string[];
    subject: string;
    text_body: string;
    html_body?: string;
    in_reply_to?: string | null;
    references?: string[];
    attachments?: {
      filename: string;
      content_type?: string;
      base64?: string;
      source_message_id?: string;
      source_part_index?: number;
      draft_attachment_id?: string;
      content_id?: string;
      is_inline?: boolean;
    }[];
      draft_id?: string | null;
      followup_delay_secs?: number | null;
      followup_remind_at?: number | null;
    },
  ): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
    if (isTauriRuntime()) return commands.sendEmailUi(input);
    return (await getPreviewApi()).sendEmail(input);
  },

  async scheduleSendEmail(
    input: {
      account_id: string;
      to: string[];
      cc?: string[];
      bcc?: string[];
      subject: string;
      text_body: string;
      html_body?: string;
      in_reply_to?: string | null;
      references?: string[];
      attachments?: {
        filename: string;
        content_type?: string;
        base64?: string;
        source_message_id?: string;
        source_part_index?: number;
        draft_attachment_id?: string;
        content_id?: string;
        is_inline?: boolean;
      }[];
      draft_id?: string | null;
      followup_delay_secs?: number | null;
      followup_remind_at?: number | null;
    },
    delaySecs: number,
  ): Promise<ScheduledSendOutput> {
    if (isTauriRuntime()) return commands.scheduleSendEmailUi(input, delaySecs);
    return (await getPreviewApi()).scheduleSendEmail(input, delaySecs);
  },

  async scheduleUserSendEmail(
    input: {
      account_id: string;
      to: string[];
      cc?: string[];
      bcc?: string[];
      subject: string;
      text_body: string;
      html_body?: string;
      in_reply_to?: string | null;
      references?: string[];
      attachments?: {
        filename: string;
        content_type?: string;
        base64?: string;
        source_message_id?: string;
        source_part_index?: number;
        draft_attachment_id?: string;
        content_id?: string;
        is_inline?: boolean;
      }[];
      draft_id?: string | null;
      followup_delay_secs?: number | null;
      followup_remind_at?: number | null;
    },
    sendAtTs: number,
  ): Promise<ScheduledSendOutput> {
    if (isTauriRuntime()) return commands.scheduleUserSendEmailUi(input, sendAtTs);
    return (await getPreviewApi()).scheduleUserSendEmail(input, sendAtTs);
  },

  async rescheduleOutboxMessage(outboxId: string, newSendAtTs: number): Promise<OutboxMessage> {
    if (isTauriRuntime()) return commands.rescheduleOutboxMessageUi(outboxId, newSendAtTs);
    return (await getPreviewApi()).rescheduleOutboxMessage(outboxId, newSendAtTs);
  },

  async sendScheduledOutboxNow(
    outboxId: string,
  ): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
    if (isTauriRuntime()) return commands.sendScheduledOutboxNowUi(outboxId);
    return (await getPreviewApi()).sendScheduledOutboxNow(outboxId);
  },

  async cancelScheduledSend(outboxId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.cancelScheduledSendUi(outboxId);
    return (await getPreviewApi()).cancelScheduledSend(outboxId);
  },

  async cancelAllScheduledOutbox(): Promise<number> {
    if (isTauriRuntime()) return commands.cancelAllScheduledOutboxUi();
    return (await getPreviewApi()).cancelAllScheduledOutbox();
  },

  async flushScheduledOutbox(outboxId?: string | null): Promise<number> {
    if (isTauriRuntime()) return commands.flushScheduledOutboxUi(outboxId ?? null);
    return (await getPreviewApi()).flushScheduledOutbox(outboxId ?? null);
  },

  async checkOutgoingRecipients(
    accountId: string,
    toAddrs: string[],
    ccAddrs: string[],
    bccAddrs: string[],
    inReplyTo?: string | null,
  ): Promise<OutgoingWarning[]> {
    if (isTauriRuntime()) {
      const res = await commands.checkOutgoingRecipients(
        accountId,
        toAddrs,
        ccAddrs,
        bccAddrs,
        inReplyTo ?? null,
      );
      return Array.isArray(res) ? res : [];
    }
    return (await getPreviewApi()).checkOutgoingRecipients(
      accountId,
      toAddrs,
      ccAddrs,
      bccAddrs,
      inReplyTo ?? null,
    );
  },

  async listOutboxMessages(accountId?: string | null): Promise<OutboxMessage[]> {
    if (isTauriRuntime()) return commands.listOutboxMessages(accountId ?? null);
    return (await getPreviewApi()).listOutboxMessages(accountId ?? null);
  },

  async retryOutboxMessage(
    outboxId: string,
  ): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
    if (isTauriRuntime()) return commands.retryOutboxMessage(outboxId);
    return (await getPreviewApi()).retryOutboxMessage(outboxId);
  },

  async moveOutboxToDraft(outboxId: string): Promise<Draft> {
    if (isTauriRuntime()) return commands.moveOutboxToDraft(outboxId);
    return (await getPreviewApi()).moveOutboxToDraft(outboxId);
  },

  discardOutboxMessage: bridge("discardOutboxMessage"),

  async subscribeOutboxSendResult(handler: (evt: OutboxSendEvent) => void): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<OutboxSendEvent>("outbox-send-result", (ev) => handler(ev.payload));
    }
    return (await getPreviewApi()).subscribeOutboxSendResult(handler);
  },

  async subscribeOutboxRecovered(handler: (count: number) => void): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<number>("outbox-recovered", (ev) => handler(ev.payload));
    }
    return () => {};
  },

  async listFollowupReminders(
    accountId?: string | null,
    includeInactive = false,
  ): Promise<FollowupReminderView[]> {
    if (isTauriRuntime()) {
      return commands.listFollowupRemindersUi(accountId ?? null, includeInactive);
    }
    return (await getPreviewApi()).listFollowupReminders(accountId ?? null, includeInactive);
  },

  async getMessageFollowup(
    accountId: string,
    rfcMessageId: string,
  ): Promise<FollowupReminder | null> {
    if (isTauriRuntime()) {
      return commands.getMessageFollowupUi(accountId, rfcMessageId);
    }
    return (await getPreviewApi()).getMessageFollowup(accountId, rfcMessageId);
  },

  async setMessageFollowup(params: {
    accountId: string;
    messageId?: string | null;
    rfcMessageId: string;
    subject: string;
    toAddrs: string;
    sentAt: number;
    remindAt: number;
  }): Promise<FollowupReminder> {
    if (isTauriRuntime()) {
      return commands.setMessageFollowupUi(
        params.accountId,
        params.messageId ?? null,
        params.rfcMessageId,
        params.subject,
        params.toAddrs,
        params.sentAt,
        params.remindAt,
      );
    }
    return (await getPreviewApi()).setMessageFollowup(params);
  },

  async snoozeFollowupReminder(id: string, newRemindAt: number): Promise<FollowupReminder> {
    if (isTauriRuntime()) return commands.snoozeFollowupReminderUi(id, newRemindAt);
    return (await getPreviewApi()).snoozeFollowupReminder(id, newRemindAt);
  },

  async markFollowupDone(id: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.markFollowupDoneUi(id);
    return (await getPreviewApi()).markFollowupDone(id);
  },

  async cancelFollowupReminder(id: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.cancelFollowupReminderUi(id);
    return (await getPreviewApi()).cancelFollowupReminder(id);
  },

  async resolveFollowupLocation(id: string): Promise<FollowupTargetLocation | null> {
    if (isTauriRuntime()) return commands.resolveFollowupLocationUi(id);
    return (await getPreviewApi()).resolveFollowupLocation(id);
  },

  async checkScheduledAndFollowupsNow(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.checkScheduledAndFollowupsNowUi();
      return;
    }
    return (await getPreviewApi()).checkScheduledAndFollowupsNow();
  },

  async subscribeFollowupUpdated(handler: () => void): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<void>("followup-updated", () => handler());
    }
    return (await getPreviewApi()).subscribeFollowupUpdated(handler);
  },

  async subscribeFollowupDue(handler: (evt: FollowupDueEvent) => void): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<FollowupDueEvent>("followup-due", (ev) => handler(ev.payload));
    }
    return (await getPreviewApi()).subscribeFollowupDue(handler);
  },

  async syncAccount(accountId: string): Promise<SyncSummary> {
    if (isTauriRuntime()) return commands.syncAccountUi(accountId);
    return (await getPreviewApi()).syncAccount(accountId);
  },

  async syncFolder(accountId: string, folderId: string, includeSubfolders = false): Promise<SyncSummary> {
    if (isTauriRuntime()) return commands.syncFolderUi(accountId, folderId, includeSubfolders);
    return (await getPreviewApi()).syncFolder(accountId, folderId, includeSubfolders);
  },

  async importMbox(sourcePath: string, archiveName: string, mergeAccountId?: string): Promise<ImportStats> {
    if (isTauriRuntime()) return commands.importMboxUi(sourcePath, archiveName, mergeAccountId || null);
    return (await getPreviewApi()).importMbox(sourcePath, archiveName, mergeAccountId);
  },

  async importEml(sourceDir: string, archiveName: string, mergeAccountId?: string): Promise<ImportStats> {
    if (isTauriRuntime()) return commands.importEmlUi(sourceDir, archiveName, mergeAccountId || null);
    return (await getPreviewApi()).importEml(sourceDir, archiveName, mergeAccountId);
  },

  async exportMbox(folderId: string, destPath: string): Promise<number> {
    if (isTauriRuntime()) return commands.exportMboxUi(folderId, destPath);
    return (await getPreviewApi()).exportMbox(folderId, destPath);
  },

  async rebuildIndex(): Promise<ImportStats> {
    if (isTauriRuntime()) return commands.rebuildIndexUi();
    return (await getPreviewApi()).rebuildIndex();
  },

  async scanEmailClients(): Promise<DiscoveredProfileSummary[]> {
    if (isTauriRuntime()) return commands.scanEmailClients();
    return (await getPreviewApi()).scanEmailClients();
  },

  async inspectManualClientProfile(sourceDir: string): Promise<DiscoveredProfileSummary[]> {
    if (isTauriRuntime()) return commands.inspectManualClientProfile(sourceDir);
    return (await getPreviewApi()).inspectManualClientProfile(sourceDir);
  },

  async authorizeExternalAccountStorage(
    profileId: string,
    accountId: string,
    sourceDir: string,
  ): Promise<DiscoveredProfileSummary> {
    if (isTauriRuntime()) {
      return commands.authorizeExternalAccountStorage(profileId, accountId, sourceDir);
    }
    return (await getPreviewApi()).authorizeExternalAccountStorage(profileId, accountId, sourceDir);
  },

  async getClientImportState(): Promise<ClientImportStateSnapshot> {
    if (isTauriRuntime()) return commands.getClientImportState();
    return (await getPreviewApi()).getClientImportState();
  },

  async clearClientImportResult(): Promise<boolean> {
    if (isTauriRuntime()) return commands.clearClientImportResult();
    return (await getPreviewApi()).clearClientImportResult();
  },

  async getPreviewPendingPrefill(): Promise<PendingAccountSetup | null> {
    if (isTauriRuntime()) return null;
    return (await getPreviewApi()).getPreviewPendingPrefill();
  },

  async checkClientImportDiskSpace(
    profileId: string,
    importMailAccountIds: string[],
  ): Promise<DiskSpaceCheck> {
    if (isTauriRuntime()) {
      return commands.checkClientImportDiskSpace(profileId, importMailAccountIds);
    }
    return (await getPreviewApi()).checkClientImportDiskSpace(profileId, importMailAccountIds);
  },

  async startClientImport(selection: ClientImportSelection): Promise<ClientImportResult> {
    if (isTauriRuntime()) return commands.startClientImport(selection);
    return (await getPreviewApi()).startClientImport(selection);
  },

  async cancelClientImport(): Promise<boolean> {
    if (isTauriRuntime()) return commands.cancelClientImport();
    return (await getPreviewApi()).cancelClientImport();
  },

  async extractAttachment(messageId: string, partIndex: number, filename: string): Promise<string> {
    if (isTauriRuntime()) return commands.extractAttachmentToDownloads(messageId, partIndex, filename);
    return (await getPreviewApi()).extractAttachment(messageId, partIndex, filename);
  },

  extractAttachmentToPath: bridge("extractAttachmentToPath"),

  extractAllAttachmentsToDir: bridge("extractAllAttachmentsToDir"),

  async readAttachmentPreview(messageId: string, partIndex: number): Promise<AttachmentPreviewPayload> {
    if (isTauriRuntime()) {
      const payload = (await commands.readAttachmentPreview(
        messageId,
        partIndex,
        true,
      )) as AttachmentPreviewPayload;
      if ((payload.kind === "image" || payload.kind === "pdf") && !payload.data_uri) {
        const rawBytes = (await commands.readAttachmentBinary(messageId, partIndex)) as ArrayBuffer;
        const mime =
          payload.kind === "pdf"
            ? "application/pdf"
            : payload.content_type || "application/octet-stream";
        const blobUrl = URL.createObjectURL(new Blob([rawBytes], { type: mime }));
        return { ...payload, data_uri: blobUrl };
      }
      return payload;
    }
    return (await getPreviewApi()).readAttachmentPreview(messageId, partIndex);
  },

  listTnefAttachments: bridge("listTnefAttachments"),

  async extractTnefAttachment(
    messageId: string,
    partIndex: number,
    tnefIndex: number,
  ): Promise<string> {
    if (isTauriRuntime()) return commands.extractTnefAttachmentToDownloads(messageId, partIndex, tnefIndex);
    return (await getPreviewApi()).extractTnefAttachment(messageId, partIndex, tnefIndex);
  },

  async extractTnefAttachmentToPath(
    messageId: string,
    partIndex: number,
    tnefIndex: number,
    destPath: string,
  ): Promise<string> {
    if (isTauriRuntime()) {
      return commands.extractTnefAttachmentToPath(messageId, partIndex, tnefIndex, destPath);
    }
    return (await getPreviewApi()).extractTnefAttachmentToPath(messageId, partIndex, tnefIndex, destPath);
  },

  openTnefAttachmentWithSystemApp: bridge("openTnefAttachmentWithSystemApp"),

  async readTnefAttachmentPreview(
    messageId: string,
    partIndex: number,
    tnefIndex: number,
  ): Promise<AttachmentPreviewPayload> {
    if (isTauriRuntime()) {
      const payload = (await commands.readTnefAttachmentPreview(
        messageId,
        partIndex,
        tnefIndex,
        true,
      )) as AttachmentPreviewPayload;
      if ((payload.kind === "image" || payload.kind === "pdf") && !payload.data_uri) {
        const rawBytes = (await commands.readTnefAttachmentBinary(
          messageId,
          partIndex,
          tnefIndex,
        )) as ArrayBuffer;
        const mime =
          payload.kind === "pdf"
            ? "application/pdf"
            : payload.content_type || "application/octet-stream";
        const blobUrl = URL.createObjectURL(new Blob([rawBytes], { type: mime }));
        return { ...payload, data_uri: blobUrl };
      }
      return payload;
    }
    return (await getPreviewApi()).readTnefAttachmentPreview(messageId, partIndex, tnefIndex);
  },

  exportMessageEml: bridge("exportMessageEml"),

  async pickSaveAttachmentPath(defaultName: string): Promise<string | null> {
    if (isTauriRuntime()) return commands.pickDialogPath("save-attachment", null, defaultName);
    return (await getPreviewApi()).pickSaveAttachmentPath(defaultName);
  },

  async pickSaveEmlPath(defaultName: string): Promise<string | null> {
    if (isTauriRuntime()) return commands.pickDialogPath("save-eml", null, defaultName);
    return (await getPreviewApi()).pickSaveEmlPath(defaultName);
  },

  async pickDirectory(title?: string): Promise<string | null> {
    if (isTauriRuntime()) return commands.pickDialogPath("save-dir", title ?? null, null);
    return (await getPreviewApi()).pickDirectory(title);
  },

  async fetchRemoteImages(urls: string[]): Promise<Record<string, string>> {
    if (isTauriRuntime()) return commands.fetchRemoteImages(urls);
    return (await getPreviewApi()).fetchRemoteImages(urls);
  },

  listTrustedRemoteSenders: bridge("listTrustedRemoteSenders"),

  trustRemoteSender: bridge("trustRemoteSender"),

  untrustRemoteSender: bridge("untrustRemoteSender"),

  async listAccountSignatures(): Promise<Record<string, string>> {
    if (isTauriRuntime()) return commands.listAccountSignatures();
    return (await getPreviewApi()).listAccountSignatures();
  },

  async setAccountSignature(accountId: string, signatureText: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.setAccountSignature(accountId, signatureText);
      return;
    }
    await (await getPreviewApi()).setAccountSignature(accountId, signatureText);
  },

  getMcpSettings: bridge("getMcpSettings"),

  async saveMcpPolicy(policy: McpPolicy): Promise<McpPolicy> {
    if (isTauriRuntime()) return commands.saveMcpPolicyUi(policy);
    return (await getPreviewApi()).saveMcpPolicy(policy);
  },

  async listMcpAuditLog(limit = 50): Promise<AuditLogEntry[]> {
    if (isTauriRuntime()) return commands.listMcpAuditLog(limit);
    return (await getPreviewApi()).listMcpAuditLog(limit);
  },

  listMcpApprovals: bridge("listMcpApprovals"),

  listSkillTargets: bridge("listSkillTargets"),

  async installSkillTargets(targetIds: string[], force = false) {
    if (isTauriRuntime()) return commands.installSkillTargets(targetIds, force);
    return (await getPreviewApi()).installSkillTargets(targetIds, force);
  },

  async uninstallSkillTarget(targetId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.uninstallSkillTarget(targetId);
    return (await getPreviewApi()).uninstallSkillTarget(targetId);
  },

  async exportSkillToDir(destDir: string, force = false): Promise<string> {
    if (isTauriRuntime()) return commands.exportSkillToDir(destDir, force);
    return (await getPreviewApi()).exportSkillToDir(destDir, force);
  },

  async resolveMcpApproval(
    requestId: string,
    contentHash: string,
    approved: boolean,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.resolveMcpApproval(requestId, contentHash, approved);
      return;
    }
    await (await getPreviewApi()).resolveMcpApproval(requestId, contentHash, approved);
  },

  async subscribeMcpApprovalRequested(
    handler: (payload: ApprovalRequestPayload) => void,
  ): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<ApprovalRequestPayload>("mcp-approval-requested", (ev) =>
        handler(ev.payload),
      );
    }
    return () => {};
  },

  async subscribeMcpApprovalResolved(
    handler: (requestId: string) => void,
  ): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<string>("mcp-approval-resolved", (ev) => handler(ev.payload));
    }
    return () => {};
  },

  async openExternalUrl(url: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.openExternalUrl(url);
      return;
    }
    await (await getPreviewApi()).openExternalUrl(url);
  },

  async openDataDir(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.openDataDir();
    }
  },

  async openQuarantineDir(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.openQuarantineDir();
    }
  },

  async getMessageRawSource(messageId: string): Promise<string> {
    if (isTauriRuntime()) {
      const rawBytes = (await commands.getMessageRawSource(messageId)) as ArrayBuffer;
      return new TextDecoder("utf-8").decode(rawBytes);
    }
    return (await getPreviewApi()).getMessageRawSource(messageId);
  },

  listSignatures: bridge("listSignatures"),

  async upsertSignature(input: {
    id?: string | null;
    name: string;
    account_id?: string | null;
    html_body: string;
    text_body: string;
    is_default_new?: boolean;
    is_default_reply?: boolean;
    include_separator?: boolean | null;
    sanitize_strict?: boolean | null;
  }): Promise<Signature> {
    if (isTauriRuntime()) return commands.upsertSignature(input);
    return (await getPreviewApi()).upsertSignature(input);
  },

  async sanitizeSignatureHtml(rawHtml: string): Promise<SanitizedSignatureResult> {
    if (isTauriRuntime()) return commands.sanitizeSignatureHtmlUi(rawHtml);
    return (await getPreviewApi()).sanitizeSignatureHtml(rawHtml);
  },

  async validateSignatureImage(dataUri: string): Promise<string> {
    if (isTauriRuntime()) return commands.validateSignatureImageUi(dataUri);
    return (await getPreviewApi()).validateSignatureImage(dataUri);
  },

  async importSignatureHtmlFile(path: string): Promise<SanitizedSignatureResult> {
    if (isTauriRuntime()) return commands.importSignatureHtmlFile(path);
    return (await getPreviewApi()).importSignatureHtmlFile(path);
  },

  deleteSignature: bridge("deleteSignature"),

  async setDefaultSignature(
    accountId: string | null,
    kind: "new" | "reply",
    signatureId: string | null,
  ): Promise<void> {
    if (isTauriRuntime()) {
      await commands.setDefaultSignature(accountId, kind, signatureId);
      return;
    }
    await (await getPreviewApi()).setDefaultSignature(accountId, kind, signatureId);
  },

  async listContacts(query?: string, groupName?: string): Promise<Contact[]> {
    if (isTauriRuntime()) return commands.listContacts(query || null, groupName || null);
    return (await getPreviewApi()).listContacts(query, groupName);
  },

  async upsertContact(input: {
    id?: string | null;
    display_name: string;
    email: string;
    group_name?: string;
    notes?: string;
  }): Promise<Contact> {
    if (isTauriRuntime()) return commands.upsertContact(input);
    return (await getPreviewApi()).upsertContact(input);
  },

  deleteContact: bridge("deleteContact"),

  async suggestContacts(query: string, limit = 8): Promise<ContactSuggestion[]> {
    if (isTauriRuntime()) return commands.suggestContacts(query, limit);
    return (await getPreviewApi()).suggestContacts(query, limit);
  },

  importContactsVcf: bridge("importContactsVcf"),

  exportContactsVcf: bridge("exportContactsVcf"),

  async pickPath(
    kind: "mbox-file" | "folder" | "save-mbox" | "vcf-file" | "save-vcf" | "html-file",
  ): Promise<string | null> {
    if (isTauriRuntime()) return commands.pickDialogPath(kind, null, null);
    return (await getPreviewApi()).pickPath(kind);
  },

  async buildReplyQuote(input: {
    chinese_locale: boolean;
    from: string;
    date_display: string;
    to: string;
    subject: string;
    original_html?: string | null;
    original_text: string;
  }): Promise<string> {
    if (isTauriRuntime()) {
      return commands.buildReplyQuoteUi(
        input.chinese_locale,
        input.from,
        input.date_display,
        input.to,
        input.subject,
        input.original_html ?? null,
        input.original_text,
      );
    }
    return (await getPreviewApi()).buildReplyQuote(input);
  },

  async setAppBehaviorPrefs(closeToTray: boolean, desktopNotifications: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await commands.setAppBehaviorPrefs(closeToTray, desktopNotifications);
    }
  },

  async setAppLanguage(language: string): Promise<void> {
    if (isTauriRuntime()) {
      await commands.setAppLanguage(language);
    }
  },

  async updateTrayUnreadCount(unreadTotal: number): Promise<void> {
    if (isTauriRuntime()) {
      await commands.updateTrayUnreadCount(unreadTotal);
    }
  },

  async setTaskbarBadgeMode(mode: "count" | "dot" | "off"): Promise<void> {
    if (isTauriRuntime()) {
      await commands.setTaskbarBadgeMode(mode);
    }
  },

  async sendTestNotification(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.sendTestNotification();
    }
  },

  async quitApp(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.quitApp();
    }
  },

  async takePendingMailto(): Promise<MailtoPayload | null> {
    if (isTauriRuntime()) return commands.takePendingMailto();
    return null;
  },

  checkForUpdate: bridge("checkForUpdate"),

  async installPendingUpdate(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.installPendingUpdate();
    }
  },

  async syncFolderOlder(accountId: string, folderId: string, limit?: number | null): Promise<SyncSummary> {
    if (isTauriRuntime()) return commands.syncFolderOlderUi(accountId, folderId, limit ?? null);
    return (await getPreviewApi()).syncFolderOlder(accountId, folderId, limit ?? null);
  },

  openAttachmentWithSystemApp: bridge("openAttachmentWithSystemApp"),

  fetchMessageCalendarInvite: bridge("fetchMessageCalendarInvite"),

  openCalendarInviteWithSystemApp: bridge("openCalendarInviteWithSystemApp"),

  getMessageUnsubscribeInfo: bridge("getMessageUnsubscribeInfo"),

  unsubscribeOneClick: bridge("unsubscribeOneClick"),

  async listPendingImapOps(accountId?: string | null): Promise<PendingImapOp[]> {
    if (isTauriRuntime()) return commands.listPendingImapOps(accountId ?? null);
    return (await getPreviewApi()).listPendingImapOps(accountId ?? null);
  },

  async retryPendingImapOps(opIds?: number[] | null, accountId?: string | null): Promise<number> {
    if (isTauriRuntime()) return commands.retryPendingImapOps(opIds ?? null, accountId ?? null);
    return (await getPreviewApi()).retryPendingImapOps(opIds ?? null, accountId ?? null);
  },

  discardPendingImapOps: bridge("discardPendingImapOps"),

  getDiagnosticsSummary: bridge("getDiagnosticsSummary"),
};

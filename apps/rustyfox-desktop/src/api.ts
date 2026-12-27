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
  Contact,
  ContactSuggestion,
  DiscoveredMailConfig,
  Draft,
  DraftAttachmentView,
  FilterAction,
  FilterCondition,
  FilterMatchMode,
  FilterRule,
  FilterRunReport,
  Folder,
  FolderStats,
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
  PendingImapOp,
  ProviderPreset,
  RenderedMessage,
  ScheduledSendOutput,
  ShellStatus,
  Signature,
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

export const api = {
  async getShellStatus(): Promise<ShellStatus> {
    if (isTauriRuntime()) return commands.getShellStatus();
    return (await getPreviewApi()).getShellStatus();
  },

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

  async listPresets(): Promise<ProviderPreset[]> {
    if (isTauriRuntime()) return commands.listPresets();
    return (await getPreviewApi()).listPresets();
  },

  async lookupPreset(email: string): Promise<ProviderPreset | null> {
    if (isTauriRuntime()) return commands.lookupPreset(email);
    return (await getPreviewApi()).lookupPreset(email);
  },

  async discoverMailConfig(email: string): Promise<DiscoveredMailConfig> {
    if (isTauriRuntime()) return commands.discoverMailConfig(email);
    return (await getPreviewApi()).discoverMailConfig(email);
  },

  async listAccounts(): Promise<Account[]> {
    if (isTauriRuntime()) return commands.listAccounts();
    return (await getPreviewApi()).listAccounts();
  },

  async listAccountStatuses(): Promise<AccountConnectionStatus[]> {
    if (isTauriRuntime()) return commands.listAccountStatuses();
    return (await getPreviewApi()).listAccountStatuses();
  },

  async testImapConnection(input: {
    account_id?: string | null;
    email: string;
    password?: string;
    imap_host?: string;
    imap_port?: number;
    imap_tls?: string;
    send_imap_id?: boolean;
    smtp_host?: string;
    smtp_port?: number;
    smtp_tls?: string;
    try_smtp_fallback?: boolean;
  }): Promise<ImapConnectionTestResult> {
    if (isTauriRuntime()) return commands.testImapConnection(input);
    return (await getPreviewApi()).testImapConnection(input);
  },

  async addImapAccount(input: {
    email: string;
    display_name: string;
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
  }): Promise<Account> {
    if (isTauriRuntime()) return commands.addImapAccount(input);
    return (await getPreviewApi()).addImapAccount(input);
  },

  async updateImapAccount(input: {
    id: string;
    display_name: string;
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
  }): Promise<Account> {
    if (isTauriRuntime()) return commands.updateImapAccount(input);
    return (await getPreviewApi()).updateImapAccount(input);
  },

  async getAccountSyncPolicy(accountId: string): Promise<AccountSyncPolicy> {
    if (isTauriRuntime()) return commands.getAccountSyncPolicy(accountId);
    return (await getPreviewApi()).getAccountSyncPolicy(accountId);
  },

  async saveAccountSyncPolicy(policy: AccountSyncPolicy): Promise<AccountSyncPolicy> {
    if (isTauriRuntime()) return commands.saveAccountSyncPolicy(policy);
    return (await getPreviewApi()).saveAccountSyncPolicy(policy);
  },

  async deleteAccount(accountId: string, deleteLocalEmls = false): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteAccount(accountId, deleteLocalEmls);
    return (await getPreviewApi()).deleteAccount(accountId, deleteLocalEmls);
  },

  async listFolders(accountId: string): Promise<Folder[]> {
    if (isTauriRuntime()) return commands.listFolders(accountId);
    return (await getPreviewApi()).listFolders(accountId);
  },

  async createFolder(accountId: string, name: string, parentFolderId?: string | null): Promise<Folder> {
    if (isTauriRuntime()) return commands.createFolder(accountId, name, parentFolderId ?? null);
    return (await getPreviewApi()).createFolder(accountId, name, parentFolderId);
  },

  async renameFolder(folderId: string, newName: string): Promise<Folder> {
    if (isTauriRuntime()) return commands.renameFolder(folderId, newName);
    return (await getPreviewApi()).renameFolder(folderId, newName);
  },

  async deleteFolder(folderId: string): Promise<number> {
    if (isTauriRuntime()) return commands.deleteFolder(folderId);
    return (await getPreviewApi()).deleteFolder(folderId);
  },

  async markFolderAllRead(folderId: string): Promise<number> {
    if (isTauriRuntime()) return commands.markFolderAllRead(folderId);
    return (await getPreviewApi()).markFolderAllRead(folderId);
  },

  async emptyTrashFolder(folderId: string): Promise<number> {
    if (isTauriRuntime()) return commands.emptyTrashFolder(folderId);
    return (await getPreviewApi()).emptyTrashFolder(folderId);
  },

  async getFolderStats(folderId: string): Promise<FolderStats> {
    if (isTauriRuntime()) return commands.getFolderStats(folderId);
    return (await getPreviewApi()).getFolderStats(folderId);
  },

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

  async getMessageDetail(messageId: string): Promise<RenderedMessage | null> {
    if (isTauriRuntime()) return commands.getMessageDetail(messageId);
    return (await getPreviewApi()).getMessageDetail(messageId);
  },

  async hydrateMessageContent(messageId: string, downloadFull: boolean): Promise<RenderedMessage> {
    if (isTauriRuntime()) return commands.hydrateMessageContent(messageId, downloadFull);
    return (await getPreviewApi()).hydrateMessageContent(messageId, downloadFull);
  },

  async getThreadItemBody(messageId: string): Promise<ThreadItem | null> {
    if (isTauriRuntime()) return commands.getThreadItemBody(messageId);
    return (await getPreviewApi()).getThreadItemBody(messageId);
  },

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

  async moveMessagesToFolder(
    messageIds: string[],
    targetFolderId: string,
  ): Promise<{ message_id: string; folder_id: string }[]> {
    if (isTauriRuntime()) return commands.moveMessagesToFolder(messageIds, targetFolderId);
    return (await getPreviewApi()).moveMessagesToFolder(messageIds, targetFolderId);
  },

  async restoreMessagesToFolders(items: { message_id: string; folder_id: string }[]): Promise<number> {
    if (isTauriRuntime()) return commands.restoreMessagesToFolders(items);
    return (await getPreviewApi()).restoreMessagesToFolders(items);
  },

  async deleteMessagesPermanently(messageIds: string[]): Promise<number> {
    if (isTauriRuntime()) return commands.deleteMessagesPermanently(messageIds);
    return (await getPreviewApi()).deleteMessagesPermanently(messageIds);
  },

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

  async listLabels(): Promise<LabelWithCounts[]> {
    if (isTauriRuntime()) return commands.listLabels();
    return (await getPreviewApi()).listLabels();
  },

  async upsertLabel(id: string | null, name: string, color: string): Promise<Label> {
    if (isTauriRuntime()) return commands.upsertLabel(id, name, color);
    return (await getPreviewApi()).upsertLabel(id, name, color);
  },

  async deleteLabel(labelId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteLabel(labelId);
    return (await getPreviewApi()).deleteLabel(labelId);
  },

  async getLabelsForMessages(messageIds: string[]): Promise<Record<string, Label[]>> {
    if (isTauriRuntime()) return commands.getLabelsForMessages(messageIds);
    return (await getPreviewApi()).getLabelsForMessages(messageIds);
  },

  async setMessagesLabel(messageIds: string[], labelName: string, attach: boolean): Promise<number> {
    if (isTauriRuntime()) return commands.setMessagesLabel(messageIds, labelName, attach);
    return (await getPreviewApi()).setMessagesLabel(messageIds, labelName, attach);
  },

  async listFilters(): Promise<FilterRule[]> {
    if (isTauriRuntime()) return commands.listFilters();
    return (await getPreviewApi()).listFilters();
  },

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

  async deleteFilter(filterId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteFilter(filterId);
    return (await getPreviewApi()).deleteFilter(filterId);
  },

  async reorderFilters(orderedIds: string[]): Promise<void> {
    if (isTauriRuntime()) {
      await commands.reorderFilters(orderedIds);
      return;
    }
    await (await getPreviewApi()).reorderFilters(orderedIds);
  },

  async runFiltersOnFolder(
    folderId: string,
    filterIds: string[] | null,
    dryRun: boolean,
  ): Promise<FilterRunReport> {
    if (isTauriRuntime()) return commands.runFiltersOnFolder(folderId, filterIds, dryRun);
    return (await getPreviewApi()).runFiltersOnFolder(folderId, filterIds, dryRun);
  },

  async listDrafts(accountId?: string | null): Promise<Draft[]> {
    if (isTauriRuntime()) return commands.listDrafts(accountId ?? null);
    return (await getPreviewApi()).listDrafts(accountId);
  },

  async getDraft(draftId: string): Promise<Draft | null> {
    if (isTauriRuntime()) return commands.getDraft(draftId);
    return (await getPreviewApi()).getDraft(draftId);
  },

  async deleteDraft(draftId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteDraft(draftId);
    return (await getPreviewApi()).deleteDraft(draftId);
  },

  async listDraftAttachments(draftId: string): Promise<DraftAttachmentView[]> {
    if (isTauriRuntime()) return commands.listDraftAttachments(draftId);
    return (await getPreviewApi()).listDraftAttachments(draftId);
  },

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
  }): Promise<{ message_id: string; eml_rel_path: string; mode: string; warning?: string | null }> {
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
    },
    delaySecs: number,
  ): Promise<ScheduledSendOutput> {
    if (isTauriRuntime()) return commands.scheduleSendEmailUi(input, delaySecs);
    return (await getPreviewApi()).scheduleSendEmail(input, delaySecs);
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

  async discardOutboxMessage(outboxId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.discardOutboxMessage(outboxId);
    return (await getPreviewApi()).discardOutboxMessage(outboxId);
  },

  async subscribeOutboxSendResult(handler: (evt: OutboxSendEvent) => void): Promise<() => void> {
    if (isTauriRuntime()) {
      return listen<OutboxSendEvent>("outbox-send-result", (ev) => handler(ev.payload));
    }
    return (await getPreviewApi()).subscribeOutboxSendResult(handler);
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

  async extractAttachment(messageId: string, partIndex: number, filename: string): Promise<string> {
    if (isTauriRuntime()) return commands.extractAttachmentToDownloads(messageId, partIndex, filename);
    return (await getPreviewApi()).extractAttachment(messageId, partIndex, filename);
  },

  async extractAttachmentToPath(messageId: string, partIndex: number, destPath: string): Promise<string> {
    if (isTauriRuntime()) return commands.extractAttachmentToPath(messageId, partIndex, destPath);
    return (await getPreviewApi()).extractAttachmentToPath(messageId, partIndex, destPath);
  },

  async extractAllAttachmentsToDir(messageId: string, destDir: string): Promise<string[]> {
    if (isTauriRuntime()) return commands.extractAllAttachmentsToDir(messageId, destDir);
    return (await getPreviewApi()).extractAllAttachmentsToDir(messageId, destDir);
  },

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

  async listTnefAttachments(messageId: string, partIndex: number): Promise<TnefListing> {
    if (isTauriRuntime()) return commands.listTnefAttachments(messageId, partIndex);
    return (await getPreviewApi()).listTnefAttachments(messageId, partIndex);
  },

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

  async openTnefAttachmentWithSystemApp(
    messageId: string,
    partIndex: number,
    tnefIndex: number,
  ): Promise<string> {
    if (isTauriRuntime()) return commands.openTnefAttachmentWithSystemApp(messageId, partIndex, tnefIndex);
    return (await getPreviewApi()).openTnefAttachmentWithSystemApp(messageId, partIndex, tnefIndex);
  },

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

  async exportMessageEml(messageId: string, destPath: string): Promise<string> {
    if (isTauriRuntime()) return commands.exportMessageEml(messageId, destPath);
    return (await getPreviewApi()).exportMessageEml(messageId, destPath);
  },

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

  async listTrustedRemoteSenders(): Promise<string[]> {
    if (isTauriRuntime()) return commands.listTrustedRemoteSenders();
    return (await getPreviewApi()).listTrustedRemoteSenders();
  },

  async trustRemoteSender(senderAddr: string): Promise<string[]> {
    if (isTauriRuntime()) return commands.trustRemoteSender(senderAddr);
    return (await getPreviewApi()).trustRemoteSender(senderAddr);
  },

  async untrustRemoteSender(senderAddr: string): Promise<string[]> {
    if (isTauriRuntime()) return commands.untrustRemoteSender(senderAddr);
    return (await getPreviewApi()).untrustRemoteSender(senderAddr);
  },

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

  async getMcpSettings(): Promise<McpSettingsSnapshot> {
    if (isTauriRuntime()) return commands.getMcpSettings();
    return (await getPreviewApi()).getMcpSettings();
  },

  async saveMcpPolicy(policy: McpPolicy): Promise<McpPolicy> {
    if (isTauriRuntime()) return commands.saveMcpPolicyUi(policy);
    return (await getPreviewApi()).saveMcpPolicy(policy);
  },

  async listMcpAuditLog(limit = 50): Promise<AuditLogEntry[]> {
    if (isTauriRuntime()) return commands.listMcpAuditLog(limit);
    return (await getPreviewApi()).listMcpAuditLog(limit);
  },

  async listMcpApprovals(): Promise<ApprovalRequestPayload[]> {
    if (isTauriRuntime()) return commands.listMcpApprovals();
    return (await getPreviewApi()).listMcpApprovals();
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

  async getMessageRawSource(messageId: string): Promise<string> {
    if (isTauriRuntime()) {
      const rawBytes = (await commands.getMessageRawSource(messageId)) as ArrayBuffer;
      return new TextDecoder("utf-8").decode(rawBytes);
    }
    return (await getPreviewApi()).getMessageRawSource(messageId);
  },

  async listSignatures(): Promise<Signature[]> {
    if (isTauriRuntime()) return commands.listSignatures();
    return (await getPreviewApi()).listSignatures();
  },

  async upsertSignature(input: {
    id?: string | null;
    name: string;
    account_id?: string | null;
    html_body: string;
    text_body: string;
    is_default_new?: boolean;
    is_default_reply?: boolean;
  }): Promise<Signature> {
    if (isTauriRuntime()) return commands.upsertSignature(input);
    return (await getPreviewApi()).upsertSignature(input);
  },

  async deleteSignature(signatureId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteSignature(signatureId);
    return (await getPreviewApi()).deleteSignature(signatureId);
  },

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

  async deleteContact(contactId: string): Promise<boolean> {
    if (isTauriRuntime()) return commands.deleteContact(contactId);
    return (await getPreviewApi()).deleteContact(contactId);
  },

  async suggestContacts(query: string, limit = 8): Promise<ContactSuggestion[]> {
    if (isTauriRuntime()) return commands.suggestContacts(query, limit);
    return (await getPreviewApi()).suggestContacts(query, limit);
  },

  async importContactsVcf(sourcePath: string): Promise<{ imported: number; updated: number }> {
    if (isTauriRuntime()) return commands.importContactsVcf(sourcePath);
    return (await getPreviewApi()).importContactsVcf(sourcePath);
  },

  async exportContactsVcf(destPath: string): Promise<number> {
    if (isTauriRuntime()) return commands.exportContactsVcf(destPath);
    return (await getPreviewApi()).exportContactsVcf(destPath);
  },

  async pickPath(kind: "mbox-file" | "folder" | "save-mbox" | "vcf-file" | "save-vcf"): Promise<string | null> {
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

  async checkForUpdate(): Promise<UpdateCheckResult> {
    if (isTauriRuntime()) return commands.checkForUpdate();
    return (await getPreviewApi()).checkForUpdate();
  },

  async installPendingUpdate(): Promise<void> {
    if (isTauriRuntime()) {
      await commands.installPendingUpdate();
    }
  },

  async syncFolderOlder(accountId: string, folderId: string, limit?: number | null): Promise<SyncSummary> {
    if (isTauriRuntime()) return commands.syncFolderOlderUi(accountId, folderId, limit ?? null);
    return (await getPreviewApi()).syncFolderOlder(accountId, folderId, limit ?? null);
  },

  async openAttachmentWithSystemApp(
    messageId: string,
    partIndex: number,
    filename: string,
  ): Promise<string> {
    if (isTauriRuntime()) return commands.openAttachmentWithSystemApp(messageId, partIndex, filename);
    return (await getPreviewApi()).openAttachmentWithSystemApp(messageId, partIndex, filename);
  },

  async getMessageUnsubscribeInfo(messageId: string): Promise<{ url: string; domain: string } | null> {
    if (isTauriRuntime()) return commands.getMessageUnsubscribeInfo(messageId);
    return (await getPreviewApi()).getMessageUnsubscribeInfo(messageId);
  },

  async unsubscribeOneClick(messageId: string): Promise<{ status: number; domain: string }> {
    if (isTauriRuntime()) return commands.unsubscribeOneClick(messageId);
    return (await getPreviewApi()).unsubscribeOneClick(messageId);
  },

  async listPendingImapOps(accountId?: string | null): Promise<PendingImapOp[]> {
    if (isTauriRuntime()) return commands.listPendingImapOps(accountId ?? null);
    return (await getPreviewApi()).listPendingImapOps(accountId ?? null);
  },

  async retryPendingImapOps(opIds?: number[] | null, accountId?: string | null): Promise<number> {
    if (isTauriRuntime()) return commands.retryPendingImapOps(opIds ?? null, accountId ?? null);
    return (await getPreviewApi()).retryPendingImapOps(opIds ?? null, accountId ?? null);
  },

  async discardPendingImapOps(opIds: number[]): Promise<number> {
    if (isTauriRuntime()) return commands.discardPendingImapOps(opIds);
    return (await getPreviewApi()).discardPendingImapOps(opIds);
  },

  async getDiagnosticsSummary(): Promise<string> {
    if (isTauriRuntime()) return commands.getDiagnosticsSummary();
    return (await getPreviewApi()).getDiagnosticsSummary();
  },
};

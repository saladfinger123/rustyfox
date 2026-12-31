import { useEffect, useRef, useState } from "react";
import { AlertTriangle, CloudOff, Loader2, RotateCw, Trash2, Wifi, WifiOff, X } from "lucide-react";
import { localizeFolderName, translate, useI18n } from "../i18n";
import type {
  Account,
  AccountConnectionStatus,
  Folder,
  ImportProgress,
  OutboxMessage,
  PendingImapOp,
  ResolvedLanguage,
  ShellStatus,
  SyncProgressEvent,
  UpdateProgressEvent,
} from "../types";
import { formatSize, getPreviewQueryParam } from "../utils/mail";

export interface LastSyncDoneState {
  accountId: string;
  folders: number;
  fetched: number;
  ts: number;
}

export interface RoutineSyncState {
  kind: "syncing" | "done";
  shortLabel: string;
  detail: string;
  tooltip: string;
}

export function deriveRoutineSyncState(params: {
  accounts: Account[];
  activeAccountId: string | null;
  accountStatuses: Record<string, AccountConnectionStatus>;
  syncingAccounts: Record<string, boolean>;
  syncProgressByAccount: Record<string, SyncProgressEvent>;
  lastSyncDone: LastSyncDoneState | null;
  importProgress: ImportProgress | null;
  updateProgress: UpdateProgressEvent | null;
  loadingMessages: boolean;
  loadingOlder: boolean;
  pendingImapOpsCount?: number;
  failedOutboxCount?: number;
  mcpStatus?: ShellStatus | null;
  lang: ResolvedLanguage;
}): RoutineSyncState | null {
  const {
    accounts,
    activeAccountId,
    accountStatuses,
    syncingAccounts,
    syncProgressByAccount,
    lastSyncDone,
    importProgress,
    updateProgress,
    loadingMessages,
    loadingOlder,
    pendingImapOpsCount = 0,
    failedOutboxCount = 0,
    mcpStatus = null,
    lang,
  } = params;

  const imapAccounts = accounts.filter((a) => a.kind === "imap");
  const accountById = new Map(accounts.map((a) => [a.id, a]));
  const labelOf = (acct: Account | undefined, fallbackId: string) =>
    acct?.email || acct?.display_name || fallbackId;

  const activeSt = activeAccountId ? accountStatuses[activeAccountId] : undefined;
  const hasErrorStatus =
    Boolean(
      activeSt &&
        (activeSt.state === "auth_error" || activeSt.state === "error") &&
        accountById.has(activeSt.account_id),
    ) ||
    imapAccounts.some((a) => {
      const st = accountStatuses[a.id];
      return Boolean(st && (st.state === "auth_error" || st.state === "error"));
    });

  const mcpModeNow = mcpStatus?.mcp_mode ?? "RO";
  const mcpRunningNow = mcpStatus ? mcpStatus.mcp_running : true;
  const mcpNeedsAttention = mcpModeNow === "RW" || (!mcpRunningNow && mcpModeNow !== "OFF");
  const hasDockedAlert =
    hasErrorStatus ||
    pendingImapOpsCount + failedOutboxCount > 0 ||
    Boolean(importProgress && !importProgress.done) ||
    Boolean(importProgress?.done) ||
    Boolean(updateProgress) ||
    mcpNeedsAttention;

  if (hasDockedAlert) {
    return null;
  }

  const liveSyncEvent = Object.values(syncProgressByAccount).find(
    (ev) => ev.stage !== "done" && ev.stage !== "error" && accountById.has(ev.account_id),
  );
  const activeSyncAccountId = Object.keys(syncingAccounts).find(
    (aid) => syncingAccounts[aid] && accountById.has(aid),
  );
  const previewSync = getPreviewQueryParam("previewSync");
  const hint = translate(lang, "statusBar.accountStatusTooltip");

  if (liveSyncEvent) {
    const acctName = labelOf(accountById.get(liveSyncEvent.account_id), liveSyncEvent.account_id);
    let detail: string;
    if (liveSyncEvent.stage === "connecting") {
      const host = liveSyncEvent.host || accountById.get(liveSyncEvent.account_id)?.imap_host || "IMAP";
      detail = translate(lang, "statusBar.connecting", { account: acctName, host });
    } else if (liveSyncEvent.stage === "listing") {
      detail = translate(lang, "statusBar.listing", { account: acctName });
    } else if (liveSyncEvent.stage === "fetching") {
      const folder = liveSyncEvent.folder_name || "INBOX";
      detail = translate(lang, "statusBar.fetching", {
        account: acctName,
        folder,
        fetched: liveSyncEvent.fetched,
        total: liveSyncEvent.total,
      });
    } else {
      const folder = liveSyncEvent.folder_name || "INBOX";
      detail = translate(lang, "statusBar.syncingFolder", {
        account: acctName,
        folder,
        index: Math.max(1, liveSyncEvent.folder_index),
        total: Math.max(1, liveSyncEvent.folder_total),
      });
    }
    return {
      kind: "syncing",
      shortLabel: translate(lang, "statusBar.syncShortSyncing"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  if (activeSyncAccountId) {
    const acctName = labelOf(accountById.get(activeSyncAccountId), activeSyncAccountId);
    const detail = translate(lang, "statusBar.syncingAccount", { account: acctName });
    return {
      kind: "syncing",
      shortLabel: translate(lang, "statusBar.syncShortSyncing"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  if (loadingOlder) {
    const detail = translate(lang, "statusBar.loadingOlder");
    return {
      kind: "syncing",
      shortLabel: translate(lang, "statusBar.syncShortSyncing"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  if (loadingMessages) {
    const detail = translate(lang, "statusBar.loadingMessages");
    return {
      kind: "syncing",
      shortLabel: translate(lang, "statusBar.syncShortSyncing"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  if (previewSync === "1") {
    const acctName = imapAccounts[0]?.email ?? "demo@rustyfox.local";
    const detail = translate(lang, "statusBar.syncingFolder", {
      account: acctName,
      folder: "INBOX",
      index: 1,
      total: 4,
    });
    return {
      kind: "syncing",
      shortLabel: translate(lang, "statusBar.syncShortSyncing"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  if (lastSyncDone && accountById.has(lastSyncDone.accountId)) {
    const acctName = labelOf(accountById.get(lastSyncDone.accountId), lastSyncDone.accountId);
    const detail = translate(lang, "statusBar.syncDone", {
      account: acctName,
      folders: lastSyncDone.folders,
      fetched: lastSyncDone.fetched,
    });
    return {
      kind: "done",
      shortLabel: translate(lang, "statusBar.syncShortDone"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  if (previewSync === "done") {
    const acctName = imapAccounts[0]?.email ?? "demo@rustyfox.local";
    const detail = translate(lang, "statusBar.syncDone", {
      account: acctName,
      folders: 4,
      fetched: 2,
    });
    return {
      kind: "done",
      shortLabel: translate(lang, "statusBar.syncShortDone"),
      detail,
      tooltip: `${detail}\n${hint}`,
    };
  }

  return null;
}

export interface StatusBarProps {
  demoMode: boolean;
  accounts: Account[];
  activeAccountId: string | null;
  activeFolder: Folder | null;
  accountStatuses: Record<string, AccountConnectionStatus>;
  syncingAccounts: Record<string, boolean>;
  syncProgressByAccount: Record<string, SyncProgressEvent>;
  lastSyncDone: LastSyncDoneState | null;
  importProgress: ImportProgress | null;
  updateProgress: UpdateProgressEvent | null;
  loadingMessages: boolean;
  loadingOlder: boolean;
  isMailTab: boolean;
  isDraftsView: boolean;
  showFolderUnread: boolean;
  totalMessages: number;
  checkedCount: number;
  strokeW: number;
  pendingImapOps?: PendingImapOp[];
  failedOutbox?: OutboxMessage[];
  mcpStatus?: ShellStatus | null;
  mcpActive?: boolean;
  autoHideWhenIdle?: boolean;
  onOpenMcpTab?: () => void;
  onRefreshUnsynced?: () => Promise<void>;
  onRetryPendingOps?: (opIds?: number[]) => Promise<void>;
  onDiscardPendingOps?: (opIds: number[]) => Promise<void>;
  onRetryOutboxItem?: (outboxId: string) => Promise<void>;
  onDiscardOutboxItem?: (outboxId: string) => Promise<void>;
  onOpenAccounts: () => void;
}

function formatShortTime(tsSec: number, lang: string): string {
  return new Date(tsSec * 1000).toLocaleTimeString(lang, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

function accountLabel(acct: Account | undefined, fallbackId: string): string {
  return acct?.email?.trim() || acct?.display_name?.trim() || fallbackId;
}

export function StatusBar({
  demoMode,
  accounts,
  activeAccountId,
  activeFolder,
  accountStatuses,
  syncingAccounts,
  syncProgressByAccount,
  lastSyncDone,
  importProgress,
  updateProgress,
  loadingMessages,
  loadingOlder,
  isMailTab,
  isDraftsView,
  showFolderUnread,
  totalMessages,
  checkedCount,
  strokeW,
  pendingImapOps = [],
  failedOutbox = [],
  mcpStatus = null,
  mcpActive = false,
  autoHideWhenIdle = false,
  onOpenMcpTab,
  onRefreshUnsynced,
  onRetryPendingOps,
  onDiscardPendingOps,
  onRetryOutboxItem,
  onDiscardOutboxItem,
  onOpenAccounts,
}: StatusBarProps) {
  const { t, lang } = useI18n();
  const [unsyncedOpen, setUnsyncedOpen] = useState(false);
  const [busyActionId, setBusyActionId] = useState<string | null>(null);
  const unsyncedWrapRef = useRef<HTMLDivElement | null>(null);

  const unsyncedTotal = pendingImapOps.length + failedOutbox.length;
  const hasUnsyncedWarning =
    failedOutbox.length > 0 || pendingImapOps.some((op) => op.attempts >= 5);

  useEffect(() => {
    if (!unsyncedOpen) return;
    const onDown = (e: MouseEvent) => {
      if (unsyncedWrapRef.current && !unsyncedWrapRef.current.contains(e.target as Node)) {
        setUnsyncedOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setUnsyncedOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [unsyncedOpen]);

  const opKindLabel = (kind: string): string => {
    switch (kind) {
      case "set_flags":
        return t("statusBar.unsyncedOpFlags");
      case "move":
        return t("statusBar.unsyncedOpMove");
      case "expunge":
        return t("statusBar.unsyncedOpExpunge");
      case "append":
        return t("statusBar.unsyncedOpAppend");
      default:
        return kind;
    }
  };

  const imapAccounts = accounts.filter((a) => a.kind === "imap");
  const accountById = new Map(accounts.map((a) => [a.id, a]));

  const liveSyncEvent = Object.values(syncProgressByAccount).find(
    (ev) =>
      ev.stage !== "done" &&
      ev.stage !== "error" &&
      accountById.has(ev.account_id),
  );
  const activeSyncAccountId = Object.keys(syncingAccounts).find(
    (aid) => syncingAccounts[aid] && accountById.has(aid),
  );

  const errorStatus = (() => {
    const activeSt = activeAccountId ? accountStatuses[activeAccountId] : undefined;
    if (
      activeSt &&
      (activeSt.state === "auth_error" || activeSt.state === "error") &&
      accountById.has(activeSt.account_id)
    ) {
      return activeSt;
    }
    return imapAccounts
      .map((a) => accountStatuses[a.id])
      .find((st): st is AccountConnectionStatus => Boolean(st && (st.state === "auth_error" || st.state === "error")));
  })();

  const hasConnectedImap = imapAccounts.some((a) => {
    const st = accountStatuses[a.id]?.state;
    return st === "connected" || st === "polling" || st === "syncing";
  });
  const isSyncBusy = Boolean(liveSyncEvent || activeSyncAccountId);
  const isImporting = Boolean(importProgress && !importProgress.done);
  const isUpdating = Boolean(updateProgress);
  const isLoadingList = loadingOlder || loadingMessages;
  const isBusy = isUpdating || isImporting || isSyncBusy || isLoadingList;

  // Compute icon & tone
  const connKind: "busy" | "error" | "online" | "offline" = isSyncBusy
    ? "busy"
    : errorStatus
      ? "error"
      : hasConnectedImap
        ? "online"
        : "offline";

  // Build tooltip listing every IMAP account's live state
  const statusTooltip = (() => {
    if (imapAccounts.length === 0) return t("statusBar.accountStatusTooltip");
    const lines = imapAccounts.map((a) => {
      const st = accountStatuses[a.id];
      const stateText = syncingAccounts[a.id] || st?.state === "syncing"
        ? t("sidebar.accountStatusSyncing")
        : st?.state === "connected"
          ? t("sidebar.accountStatusConnected")
          : st?.state === "polling"
            ? t("sidebar.accountStatusPolling")
            : st?.state === "auth_error"
              ? t("sidebar.accountStatusAuthError")
              : st?.state === "error"
                ? t("sidebar.accountStatusError")
                : t("sidebar.accountStatusOffline");
      const tail = st?.last_error ? ` (${st.last_error})` : "";
      return `${a.email} · ${stateText}${tail}`;
    });
    return `${lines.join("\n")}\n${t("statusBar.accountStatusTooltip")}`;
  })();

  // Determine status bar text & whether it represents an error
  let statusText = t("statusBar.ready");
  let isErrorText = false;

  if (updateProgress) {
    if (updateProgress.stage === "installing") {
      statusText = t("statusBar.updatingInstall");
    } else if (updateProgress.total && updateProgress.total > 0) {
      const pct = Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100));
      statusText = t("statusBar.updatingDownload", {
        downloaded: formatSize(updateProgress.downloaded),
        total: formatSize(updateProgress.total),
        percent: pct,
      });
    } else {
      statusText = t("statusBar.updatingDownloadNoTotal", {
        downloaded: formatSize(updateProgress.downloaded),
      });
    }
  } else if (isImporting && importProgress) {
    const folder = importProgress.current_folder.trim();
    statusText = folder
      ? t("statusBar.importing", { folder, count: importProgress.imported })
      : t("statusBar.importingGeneric", { count: importProgress.imported });
  } else if (liveSyncEvent) {
    const acctName = accountLabel(accountById.get(liveSyncEvent.account_id), liveSyncEvent.account_id);
    if (liveSyncEvent.stage === "connecting") {
      const host = liveSyncEvent.host || accountById.get(liveSyncEvent.account_id)?.imap_host || "IMAP";
      statusText = t("statusBar.connecting", { account: acctName, host });
    } else if (liveSyncEvent.stage === "listing") {
      statusText = t("statusBar.listing", { account: acctName });
    } else if (liveSyncEvent.stage === "fetching") {
      const folder = liveSyncEvent.folder_name || "INBOX";
      statusText = t("statusBar.fetching", {
        account: acctName,
        folder,
        fetched: liveSyncEvent.fetched,
        total: liveSyncEvent.total,
      });
    } else {
      const folder = liveSyncEvent.folder_name || "INBOX";
      statusText = t("statusBar.syncingFolder", {
        account: acctName,
        folder,
        index: Math.max(1, liveSyncEvent.folder_index),
        total: Math.max(1, liveSyncEvent.folder_total),
      });
    }
  } else if (activeSyncAccountId) {
    const acctName = accountLabel(accountById.get(activeSyncAccountId), activeSyncAccountId);
    statusText = t("statusBar.syncingAccount", { account: acctName });
  } else if (loadingOlder) {
    statusText = t("statusBar.loadingOlder");
  } else if (loadingMessages) {
    statusText = t("statusBar.loadingMessages");
  } else if (errorStatus) {
    const acctName = accountLabel(accountById.get(errorStatus.account_id), errorStatus.account_id);
    const errDetail =
      errorStatus.last_error?.trim() ||
      (errorStatus.state === "auth_error"
        ? t("sidebar.accountStatusAuthError")
        : t("sidebar.accountStatusError"));
    statusText = t("statusBar.syncError", { account: acctName, error: errDetail });
    isErrorText = true;
  } else if (lastSyncDone && accountById.has(lastSyncDone.accountId)) {
    const acctName = accountLabel(accountById.get(lastSyncDone.accountId), lastSyncDone.accountId);
    statusText = t("statusBar.syncDone", {
      account: acctName,
      folders: lastSyncDone.folders,
      fetched: lastSyncDone.fetched,
    });
  } else if (importProgress?.done) {
    statusText = t("statusBar.importDone", { count: importProgress.imported });
  } else if (demoMode) {
    statusText = t("statusBar.demoMode");
  } else if (imapAccounts.length > 0) {
    const primary =
      imapAccounts.find((a) => a.id === activeAccountId) ?? imapAccounts[0];
    const st = accountStatuses[primary.id];
    const stateLabel =
      st?.state === "connected"
        ? t("sidebar.accountStatusConnected")
        : st?.state === "polling"
          ? t("sidebar.accountStatusPolling")
          : t("sidebar.accountStatusOffline");
    const syncTime = st?.last_sync_ts
      ? t("statusBar.lastSyncedShort", { time: formatShortTime(st.last_sync_ts, lang) })
      : t("sidebar.accountStatusNeverSynced");
    statusText = `${primary.email} · ${stateLabel} · ${syncTime}`;
  } else if (accounts.length > 0) {
    statusText = t("statusBar.localArchiveOnly");
  }

  // Compute progress percentage (null => indeterminate animated bar)
  const progressPct: number | null = (() => {
    if (updateProgress?.stage === "downloading" && updateProgress.total && updateProgress.total > 0) {
      return Math.max(2, Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100)));
    }
    if (liveSyncEvent?.stage === "fetching" && liveSyncEvent.total > 0) {
      if (liveSyncEvent.folder_total > 1) {
        const folderBase = Math.max(0, liveSyncEvent.folder_index - 1) / liveSyncEvent.folder_total;
        const folderFrac = liveSyncEvent.fetched / liveSyncEvent.total / liveSyncEvent.folder_total;
        return Math.max(4, Math.min(100, Math.round((folderBase + folderFrac) * 100)));
      }
      return Math.max(4, Math.min(100, Math.round((liveSyncEvent.fetched / liveSyncEvent.total) * 100)));
    }
    if (liveSyncEvent?.stage === "syncing_folder" && liveSyncEvent.folder_total > 1) {
      const doneFolders = Math.max(0, liveSyncEvent.folder_index - 1);
      return Math.max(4, Math.min(98, Math.round((doneFolders / liveSyncEvent.folder_total) * 100)));
    }
    return null;
  })();

  const folderDisplayName = activeFolder
    ? localizeFolderName(activeFolder.role, activeFolder.display_name, lang)
    : null;

  const mcpModeNow = mcpStatus?.mcp_mode ?? "RO";
  const mcpRunningNow = mcpStatus ? mcpStatus.mcp_running : true;
  const mcpNeedsAttention = mcpModeNow === "RW" || (!mcpRunningNow && mcpModeNow !== "OFF");
  // Docked status bar occupies layout height ONLY for urgent/persistent states (zero vertical jump on routine sync).
  // Routine sync is displayed inline inside existing chrome (Sidebar bottom row when expanded; TitleBar refresh icon otherwise).
  const hasDockedAlert =
    Boolean(errorStatus) ||
    unsyncedTotal > 0 ||
    isImporting ||
    Boolean(importProgress?.done) ||
    isUpdating ||
    mcpNeedsAttention;

  if (autoHideWhenIdle && !hasDockedAlert) {
    return null;
  }

  return (
    <footer className="rf-statusbar" role="contentinfo" aria-label={t("statusBar.aria")}>
      <div className="rf-statusbar-left">
        <button
          type="button"
          className={`rf-statusbar-conn rf-statusbar-conn-${connKind}`}
          title={statusTooltip}
          aria-label={t("statusBar.accountStatusTooltip")}
          onClick={onOpenAccounts}
        >
          {connKind === "busy" ? (
            <Loader2 size={13} strokeWidth={strokeW} className="spin" />
          ) : connKind === "error" ? (
            <AlertTriangle size={13} strokeWidth={strokeW} />
          ) : connKind === "online" ? (
            <Wifi size={13} strokeWidth={strokeW} />
          ) : (
            <WifiOff size={13} strokeWidth={strokeW} />
          )}
        </button>

        {isErrorText ? (
          <button
            type="button"
            className="rf-statusbar-text rf-statusbar-text-error"
            title={statusText}
            aria-live="polite"
            onClick={onOpenAccounts}
          >
            {statusText}
          </button>
        ) : (
          <span className="rf-statusbar-text" title={statusText} aria-live="polite">
            {statusText}
          </span>
        )}
      </div>

      <div className="rf-statusbar-right">
        {isBusy && (
          <div
            className="rf-statusbar-progress"
            role="progressbar"
            aria-label={statusText}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={progressPct ?? undefined}
          >
            <div
              className={
                progressPct === null
                  ? "rf-statusbar-progress-fill indeterminate"
                  : "rf-statusbar-progress-fill"
              }
              style={progressPct === null ? undefined : { width: `${progressPct}%` }}
            />
          </div>
        )}

        {unsyncedTotal > 0 && (
          <div className="rf-statusbar-unsynced-wrap" ref={unsyncedWrapRef}>
            <button
              type="button"
              className={`rf-statusbar-unsynced-btn${hasUnsyncedWarning ? " warn" : ""}`}
              aria-expanded={unsyncedOpen}
              aria-haspopup="dialog"
              onClick={() => {
                const next = !unsyncedOpen;
                setUnsyncedOpen(next);
                if (next && onRefreshUnsynced) {
                  void onRefreshUnsynced();
                }
              }}
            >
              <CloudOff size={11} strokeWidth={strokeW} />
              <span className="tabular">{t("statusBar.unsyncedCount", { count: unsyncedTotal })}</span>
            </button>

            {unsyncedOpen && (
              <div className="rf-unsynced-popover" role="dialog" aria-label={t("statusBar.unsyncedTitle")}>
                <div className="rf-unsynced-head">
                  <span className="rf-unsynced-title">{t("statusBar.unsyncedTitle")}</span>
                  <div className="rf-unsynced-actions">
                    {pendingImapOps.length > 0 && onRetryPendingOps && (
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        style={{ height: 22, fontSize: 11, padding: "0 8px" }}
                        disabled={busyActionId !== null}
                        onClick={() => {
                          setBusyActionId("all");
                          void onRetryPendingOps().finally(() => setBusyActionId(null));
                        }}
                      >
                        <RotateCw size={11} />
                        <span>{t("statusBar.unsyncedRetryAll")}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="rf-icon-btn"
                      style={{ width: 22, height: 22 }}
                      aria-label={t("common.close")}
                      onClick={() => setUnsyncedOpen(false)}
                    >
                      <X size={12} />
                    </button>
                  </div>
                </div>

                <div className="rf-unsynced-list">
                  {failedOutbox.map((item) => {
                    const isUnknown = item.status === "unknown";
                    const acct = accountById.get(item.account_id);
                    const detail = [
                      acct?.email || item.account_id,
                      isUnknown ? t("statusBar.unsyncedUnknown") : t("statusBar.unsyncedOutboxFailed"),
                      item.last_error,
                    ]
                      .filter(Boolean)
                      .join(" · ");
                    return (
                      <div key={`out_${item.id}`} className="rf-unsynced-row">
                        <div className="rf-unsynced-meta">
                          <span className="rf-unsynced-label" title={item.subject}>
                            {item.subject || t("common.noSubject")}
                          </span>
                          <span className="rf-unsynced-detail" title={detail}>
                            {detail}
                          </span>
                        </div>
                        <div className="rf-unsynced-actions">
                          {!isUnknown && onRetryOutboxItem && (
                            <button
                              type="button"
                              className="rf-btn-secondary"
                              style={{ height: 22, fontSize: 11, padding: "0 7px" }}
                              disabled={busyActionId !== null}
                              onClick={() => {
                                setBusyActionId(`out_retry_${item.id}`);
                                void onRetryOutboxItem(item.id).finally(() => setBusyActionId(null));
                              }}
                            >
                              {t("statusBar.unsyncedRetryOne")}
                            </button>
                          )}
                          {onDiscardOutboxItem && (
                            <button
                              type="button"
                              className="rf-icon-btn"
                              style={{ width: 22, height: 22 }}
                              title={t("statusBar.unsyncedDiscardOne")}
                              aria-label={t("statusBar.unsyncedDiscardOne")}
                              disabled={busyActionId !== null}
                              onClick={() => {
                                setBusyActionId(`out_discard_${item.id}`);
                                void onDiscardOutboxItem(item.id).finally(() => setBusyActionId(null));
                              }}
                            >
                              <Trash2 size={11} />
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}

                  {pendingImapOps.map((op) => {
                    const acct = accountById.get(op.account_id);
                    const folderLabel = op.target_folder_imap
                      ? `${op.src_folder_imap} → ${op.target_folder_imap}`
                      : op.src_folder_imap;
                    const detail = [
                      acct?.email || op.account_id,
                      folderLabel,
                      op.attempts >= 5
                        ? t("statusBar.unsyncedDeadLetter")
                        : t("statusBar.unsyncedAttempts", { count: op.attempts }),
                      op.last_error,
                    ]
                      .filter(Boolean)
                      .join(" · ");
                    return (
                      <div key={`op_${op.id}`} className="rf-unsynced-row">
                        <div className="rf-unsynced-meta">
                          <span className="rf-unsynced-label">{opKindLabel(op.op_kind)}</span>
                          <span className="rf-unsynced-detail" title={detail}>
                            {detail}
                          </span>
                        </div>
                        <div className="rf-unsynced-actions">
                          {onRetryPendingOps && (
                            <button
                              type="button"
                              className="rf-btn-secondary"
                              style={{ height: 22, fontSize: 11, padding: "0 7px" }}
                              disabled={busyActionId !== null}
                              onClick={() => {
                                setBusyActionId(`op_retry_${op.id}`);
                                void onRetryPendingOps([op.id]).finally(() => setBusyActionId(null));
                              }}
                            >
                              {t("statusBar.unsyncedRetryOne")}
                            </button>
                          )}
                          {onDiscardPendingOps && (
                            <button
                              type="button"
                              className="rf-icon-btn"
                              style={{ width: 22, height: 22 }}
                              title={t("statusBar.unsyncedDiscardOne")}
                              aria-label={t("statusBar.unsyncedDiscardOne")}
                              disabled={busyActionId !== null}
                              onClick={() => {
                                setBusyActionId(`op_discard_${op.id}`);
                                void onDiscardPendingOps([op.id]).finally(() => setBusyActionId(null));
                              }}
                            >
                              <Trash2 size={11} />
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        )}

        {isMailTab && (
          <div className="rf-statusbar-counts tabular">
            {checkedCount > 0 && (
              <>
                <span className="rf-statusbar-count-accent">
                  {t("statusBar.selectedCount", { count: checkedCount })}
                </span>
                <span className="rf-statusbar-sep" aria-hidden="true">·</span>
              </>
            )}
            {showFolderUnread && activeFolder && activeFolder.unread_count > 0 && (
              <>
                <span title={folderDisplayName ?? undefined}>
                  {t("statusBar.unreadCount", { count: activeFolder.unread_count })}
                </span>
                <span className="rf-statusbar-sep" aria-hidden="true">·</span>
              </>
            )}
            <span>
              {isDraftsView
                ? t("statusBar.totalDrafts", { count: totalMessages })
                : t("statusBar.totalMessages", { count: totalMessages })}
            </span>
          </div>
        )}

        {onOpenMcpTab && (() => {
          const mcpMode = mcpStatus?.mcp_mode ?? "RO";
          const mcpRunning = mcpStatus ? mcpStatus.mcp_running : true;
          const isRw = mcpMode === "RW";
          const isAbnormal = !mcpRunning && mcpMode !== "OFF";
          const isOff = mcpMode === "OFF";
          const toneClass = isAbnormal
            ? " err"
            : isRw
              ? " warn"
              : isOff
                ? " off"
                : "";
          const endpoint = mcpStatus?.mcp_endpoint ?? "127.0.0.1:47291";
          const label = isAbnormal ? "MCP · ERR" : `MCP · ${mcpMode}`;
          return (
            <button
              type="button"
              className={`rf-statusbar-mcp${toneClass}${mcpActive ? " active" : ""}`}
              onClick={onOpenMcpTab}
              title={`${t("titlebar.mcpTooltip")} (${endpoint})`}
              aria-label={`${label} (${endpoint})`}
            >
              {(isRw || isAbnormal || isOff) && (
                <span
                  className={`rf-mcp-dot${isAbnormal ? " err" : isRw ? " rw" : " off"}`}
                  aria-hidden="true"
                />
              )}
              <span className="mono">{label}</span>
            </button>
          );
        })()}
      </div>
    </footer>
  );
}

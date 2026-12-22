import { AlertTriangle, Loader2, Wifi, WifiOff } from "lucide-react";
import { localizeFolderName, useI18n } from "../i18n";
import type {
  Account,
  AccountConnectionStatus,
  Folder,
  ImportProgress,
  SyncProgressEvent,
  UpdateProgressEvent,
} from "../types";
import { formatSize } from "../utils/mail";

export interface LastSyncDoneState {
  accountId: string;
  folders: number;
  fetched: number;
  ts: number;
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
  onOpenAccounts,
}: StatusBarProps) {
  const { t, lang } = useI18n();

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
      </div>
    </footer>
  );
}

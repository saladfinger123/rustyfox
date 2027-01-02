import { useEffect, useRef, useState, type MutableRefObject } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { translate } from "../i18n";
import type { Account, Folder, ResolvedLanguage, ShellStatus, WorkspaceTab } from "../types";
import { escapeHtmlInline } from "../utils/mail";

export interface UseNativeWindowBridgeParams {
  status: ShellStatus | null;
  accounts: Account[];
  allFolders: Folder[];
  tabsRef: MutableRefObject<WorkspaceTab[]>;
  hasScheduledOutbox?: boolean;
  closeToTray: boolean;
  lang?: ResolvedLanguage;
  onOpenComposeTab: (prefill?: {
    to?: string;
    cc?: string;
    bcc?: string;
    subject?: string;
    htmlBody?: string;
    textBody?: string;
  }) => void;
  onSyncActive: () => Promise<void>;
  onRefreshShellAndAccounts: () => Promise<void>;
  onRefreshMessages: () => Promise<void>;
  onJumpToMessageTarget: (target: {
    account_id: string;
    folder_id: string;
    message_id: string;
  }) => void;
  onRequestWindowCloseConfirm: () => void;
}

export function useNativeWindowBridge({
  status,
  accounts,
  allFolders,
  tabsRef,
  hasScheduledOutbox = false,
  closeToTray,
  lang = "zh-CN",
  onOpenComposeTab,
  onSyncActive,
  onRefreshShellAndAccounts,
  onRefreshMessages,
  onJumpToMessageTarget,
  onRequestWindowCloseConfirm,
}: UseNativeWindowBridgeParams) {
  const [isMaximized, setIsMaximized] = useState(false);
  const allowWindowCloseRef = useRef(false);
  const snapTimerRef = useRef<number | null>(null);
  const coldMailtoDrainedRef = useRef(false);

  const closeToTrayRef = useRef(closeToTray);
  closeToTrayRef.current = closeToTray;

  const hasScheduledOutboxRef = useRef(hasScheduledOutbox);
  hasScheduledOutboxRef.current = hasScheduledOutbox;

  const langRef = useRef<ResolvedLanguage>(lang);
  langRef.current = lang;

  const openComposeTabRef = useRef(onOpenComposeTab);
  openComposeTabRef.current = onOpenComposeTab;

  const syncAllAccountsRef = useRef<() => void>(() => {});
  syncAllAccountsRef.current = () => {
    const imaps = accounts.filter((a) => a.kind === "imap");
    if (imaps.length === 0) {
      void onSyncActive();
      return;
    }
    void Promise.allSettled(imaps.map((a) => api.syncAccount(a.id))).then((results) => {
      const failed = results.filter((r) => r.status === "rejected").length;
      if (failed > 0) {
        toast.error(translate(langRef.current, "bridge.syncAllFailed", { count: failed }));
      }
      void onRefreshShellAndAccounts();
      void onRefreshMessages();
    });
  };

  const jumpToMessageTargetRef = useRef(onJumpToMessageTarget);
  jumpToMessageTargetRef.current = onJumpToMessageTarget;

  const requestWindowCloseConfirmRef = useRef(onRequestWindowCloseConfirm);
  requestWindowCloseConfirmRef.current = onRequestWindowCloseConfirm;

  const openMailtoPayloadRef = useRef<
    (payload: {
      to: string;
      cc: string;
      bcc: string;
      subject: string;
      body: string;
    }) => void
  >(() => {});
  openMailtoPayloadRef.current = (payload) => {
    const htmlBody = payload.body.trim()
      ? `<p>${escapeHtmlInline(payload.body).replace(/\r?\n/g, "<br/>")}</p>`
      : "<p></p>";
    openComposeTabRef.current({
      to: payload.to,
      cc: payload.cc,
      bcc: payload.bcc,
      subject: payload.subject,
      htmlBody,
      textBody: payload.body,
    });
  };

  useEffect(() => {
    document.documentElement.setAttribute(
      "data-mica",
      status?.mica_applied && isTauriRuntime() ? "true" : "false",
    );
  }, [status?.mica_applied]);

  // Keep Windows system tray tooltip synced with total unread count (excluding Trash/Junk/Drafts)
  useEffect(() => {
    const totalUnread = allFolders.reduce((sum, f) => {
      if (f.role === "trash" || f.role === "junk" || f.role === "drafts") return sum;
      return sum + (f.unread_count || 0);
    }, 0);
    void api.updateTrayUnreadCount(totalUnread).catch(() => {});
  }, [allFolders]);

  // Track Tauri window maximize state + intercept close when unsaved compose tabs exist
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const win = getCurrentWindow();
    void win.isMaximized().then((m) => { if (!cancelled) setIsMaximized(m); }).catch(() => {});
    let unlistenResize: (() => void) | undefined;
    let unlistenClose: (() => void) | undefined;
    void win
      .onResized(() => {
        void win.isMaximized().then((m) => { if (!cancelled) setIsMaximized(m); }).catch(() => {});
      })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenResize = fn;
      })
      .catch(() => {});
    void win
      .onCloseRequested((event) => {
        if (allowWindowCloseRef.current) return;
        if (closeToTrayRef.current) {
          event.preventDefault();
          void win.hide();
          return;
        }
        const hasPending =
          hasScheduledOutboxRef.current ||
          tabsRef.current.some(
            (t) => t.kind === "compose" && (t.compose.dirty || Boolean(t.compose.sendingPending)),
          );
        if (hasPending) {
          event.preventDefault();
          requestWindowCloseConfirmRef.current();
        }
      })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenClose = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (snapTimerRef.current) {
        window.clearTimeout(snapTimerRef.current);
        snapTimerRef.current = null;
      }
      if (unlistenResize) unlistenResize();
      if (unlistenClose) unlistenClose();
    };
  }, [tabsRef]);

  // Listen for Windows system tray menu actions, tray wake-to-message, mailto, and new-mail-arrived events
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const unlisteners: (() => void)[] = [];
    void Promise.all([
      listen<string>("tray-action", (evt) => {
        const action = evt.payload;
        if (action === "compose") {
          openComposeTabRef.current();
        } else if (action === "sync_all") {
          syncAllAccountsRef.current();
          toast.info(translate(langRef.current, "bridge.syncingAll"));
        } else if (action === "quit") {
          const hasPending =
            hasScheduledOutboxRef.current ||
            tabsRef.current.some(
              (t) => t.kind === "compose" && (t.compose.dirty || Boolean(t.compose.sendingPending)),
            );
          if (hasPending) {
            const win = getCurrentWindow();
            void win.unminimize().then(() => win.show()).then(() => win.setFocus()).catch(() => {});
            requestWindowCloseConfirmRef.current();
          } else {
            allowWindowCloseRef.current = true;
            void api.quitApp();
          }
        }
      }),
      listen<{ account_id: string; folder_id: string; message_id: string }>("open-message", (evt) => {
        if (evt.payload?.message_id) {
          jumpToMessageTargetRef.current(evt.payload);
        }
      }),
      listen<{ to: string; cc: string; bcc: string; subject: string; body: string }>(
        "open-mailto",
        (evt) => {
          if (evt.payload) {
            openMailtoPayloadRef.current(evt.payload);
          }
        },
      ),
      listen<{
        count: number;
        account_id: string;
        folder_id: string;
        message_id: string;
        title: string;
        body: string;
      }>("new-mail-arrived", (evt) => {
        const p = evt.payload;
        if (!p?.message_id) return;
        toast(p.title, {
          description: p.body,
          action: {
            label: translate(langRef.current, "bridge.viewAction"),
            onClick: () => jumpToMessageTargetRef.current(p),
          },
        });
      }),
    ]).then((fns) => {
      if (cancelled) {
        fns.forEach((fn) => fn());
      } else {
        unlisteners.push(...fns);
      }
    });
    return () => {
      cancelled = true;
      unlisteners.forEach((fn) => fn());
    };
  }, [tabsRef]);

  // Drain any cold-start `mailto:` deep-link once shell & accounts have initialized
  useEffect(() => {
    if (!isTauriRuntime() || !status || coldMailtoDrainedRef.current) return;
    coldMailtoDrainedRef.current = true;
    void api
      .takePendingMailto()
      .then((payload) => {
        if (payload) {
          openMailtoPayloadRef.current(payload);
        }
      })
      .catch(() => {});
  }, [status]);

  const handleMinimize = () => {
    if (isTauriRuntime()) void getCurrentWindow().minimize();
  };
  const handleToggleMax = () => {
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
    if (isTauriRuntime()) void getCurrentWindow().toggleMaximize();
  };
  const handleClose = () => {
    if (isTauriRuntime()) void getCurrentWindow().close();
  };
  const handleMaximizeMouseEnter = () => {
    if (!isTauriRuntime()) return;
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
    snapTimerRef.current = window.setTimeout(() => {
      const win = getCurrentWindow();
      void win
        .isFocused()
        .then((focused) => {
          if (focused) return api.showSnapOverlay();
        })
        .catch(() => {});
    }, 620);
  };
  const handleMaximizeMouseLeave = () => {
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
  };

  return {
    isMaximized,
    allowWindowCloseRef,
    handleMinimize,
    handleToggleMax,
    handleMaximizeMouseEnter,
    handleMaximizeMouseLeave,
    handleClose,
  };
}

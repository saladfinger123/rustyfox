import { Suspense, lazy, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import DOMPurify from "dompurify";
import { Group, Panel, Separator } from "react-resizable-panels";
import { Toaster, toast } from "sonner";
import { api, isTauriRuntime } from "./api";
import {
  countLoadedIds,
  extendRangeByDelta,
  extendRangeSelection,
  findRowIndex,
  moveActiveByDelta,
  moveActiveToEdge,
  selectAllLoaded,
  selectAllMatching,
  selectSingleRow,
  toggleRowSelection,
} from "./hooks/listSelection";
import { recordRecentPaletteItem } from "./components/CommandPalette";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { MailList } from "./components/MailList";
import { MoveToModal } from "./components/MoveToModal";
import { ReadingPane } from "./components/ReadingPane";

const AccountsAndArchiveTab = lazy(() =>
  import("./components/AccountsAndArchiveTab").then((m) => ({ default: m.AccountsAndArchiveTab })),
);
const AttachmentsTab = lazy(() =>
  import("./components/AttachmentsTab").then((m) => ({ default: m.AttachmentsTab })),
);
const ComposeTab = lazy(() =>
  import("./components/ComposeTab").then((m) => ({ default: m.ComposeTab })),
);
const ContactsTab = lazy(() =>
  import("./components/ContactsTab").then((m) => ({ default: m.ContactsTab })),
);
const FiltersAndLabelsTab = lazy(() =>
  import("./components/FiltersAndLabelsTab").then((m) => ({ default: m.FiltersAndLabelsTab })),
);
const McpTab = lazy(() =>
  import("./components/McpTab").then((m) => ({ default: m.McpTab })),
);
const SettingsTab = lazy(() =>
  import("./components/SettingsTab").then((m) => ({ default: m.SettingsTab })),
);
import {
  Sidebar,
  buildFolderTreeRows,
  computeUpdatedAccountFolderOrder,
  moveFolderIdByOffset,
  sortByManualOrder,
} from "./components/Sidebar";
import { StatusBar, deriveRoutineSyncState } from "./components/StatusBar";
import { TitleBar } from "./components/TitleBar";
import {
  WorkspaceContextMenus,
  type AccountContextMenuState,
  type FolderContextMenuState,
  type LabelContextMenuState,
  type MailContextMenuState,
  type TabContextMenuState,
} from "./components/WorkspaceContextMenus";
import {
  WorkspaceModals,
  type FolderNameModalState,
  type LabelRenameModalState,
} from "./components/WorkspaceModals";
import { McpApprovalModal } from "./components/McpApprovalModal";
import { InterruptedOutboxBanner } from "./components/InterruptedOutboxBanner";
import { ScheduledQueuePanel } from "./components/ScheduledQueuePanel";
import { FollowupsQueuePanel } from "./components/FollowupsQueuePanel";
import { formatLocalDateTimeWithWeekday } from "./utils/scheduleTime";
import { useMailbox } from "./hooks/useMailbox";
import { useNativeWindowBridge } from "./hooks/useNativeWindowBridge";
import { useSettings } from "./hooks/useSettings";
import { useShortcuts } from "./hooks/useShortcuts";
import {
  animateDirectionalPanel,
  runMessageTitleTransition,
  runThemeReveal,
  type PointOrigin,
} from "./motion/spatialTransitions";
import {
  I18nProvider,
  localizeFolderName,
  resolveLanguage,
  translate,
  type ResolvedLanguage,
} from "./i18n";
import type {
  Account,
  ComposeAttachment,
  ComposeData,
  Draft,
  DragMessagesPayload,
  Folder,
  LabelWithCounts,
  OutboxMessage,
  FollowupReminderView,
  PendingImapOp,
  RenderedMessage,
  SettingsSection,
  UpdateCheckResult,
  WorkspaceTab,
} from "./types";
import {
  buildReplySubject,
  escapeHtmlInline,
  extractBareEmail,
  formatPlaintextQuote,
  getPreviewQueryParam,
  parseEmailList,
} from "./utils/mail";
import { countStructuredFilters } from "./utils/searchUi";
import {
  applySignatureToHtml,
  buildSignatureBlockText,
  buildSignatureMarkerHtml,
  extractSignatureIdFromHtml,
  hasSignatureBlock,
  hydrateDraftInlineImages,
  resolveEffectiveSignature,
  signatureToBlockAttrs,
  splitQuotedHtmlFromDraft,
} from "./utils/signatures";

function buildInitialTabs(lang: ResolvedLanguage): { tabs: WorkspaceTab[]; activeId: string } {
  const base: WorkspaceTab[] = [
    { id: "mail", kind: "mail", title: translate(lang, "tab.mail"), closable: false },
  ];
  if (!import.meta.env.DEV) {
    return { tabs: base, activeId: "mail" };
  }
  const tabParam = getPreviewQueryParam("tab");
  if (tabParam === "compose") {
    const title = translate(lang, "tab.previewComposeTitle");
    const kindParam = getPreviewQueryParam("composeKind");
    const composeKind: "new" | "reply" | "draft" =
      kindParam === "draft"
        ? "draft"
        : kindParam === "new" || getPreviewQueryParam("dropdown") === "1"
          ? "new"
          : "reply";
    const sigPreview = getPreviewQueryParam("sigPreview") === "1";
    const previewLogoPng =
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAHgAAAAoCAYAAAA16j4lAAAA40lEQVR42u3b3QnCMBSA0T67gBO4hHM4giO4heu4X0REKCK1f9F703Phey89LQk07UopndrNTQAswIoPvD+cSo1ux93ogCQEnoIMJCnwWGQgiYHHIANJDvwNGUgDwEPIQAIDP2Yp8tCF/vIBzN7qwP1Zggw4IPCnmYsMuEHgPjLgRoFfyIAbBn6/MAXZRQMGDDgD8BoDOCjwmjMXeMpnx2z9FbjGAA4E7A3eAHCENRiwXbQAAwYMGDDgCsDny7XoGWDAMU50AE4CPOdMljW44VOVgAELsAALMGDA/vAXYAFWDeA79G8kAxU3nIgAAAAASUVORK5CYII=";
    const previewBusinessSig = `<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: 'Segoe UI', Arial, 'Microsoft YaHei', sans-serif; color: #1f2937;"><tbody><tr><td width="136" valign="top" align="left" style="padding: 4px 14px 4px 0; border-right: 2px solid #b43a0a;"><img src="${previewLogoPng}" width="120" height="40" alt="Northstar Process Ltd." style="display: block; border: 0;"></td><td valign="top" style="padding-left: 14px;"><table cellpadding="0" cellspacing="0" border="0" width="100%"><tbody><tr><td style="font-size: 15px; font-weight: bold; color: #172554; padding-bottom: 2px;">Lin Chen · 林晨</td></tr><tr><td style="font-size: 12px; color: #475569; padding-bottom: 6px;">Principal Systems Engineer · Northstar Process Ltd.</td></tr><tr><td style="font-size: 12px; color: #334155;">Tel: +1 555-0142 &nbsp;|&nbsp; <a href="https://northstar.example.com" rel="noopener noreferrer" style="color: #0b63a8; text-decoration: none;">northstar.example.com</a></td></tr></tbody></table></td></tr></tbody></table>`;
    const baseHtml = sigPreview
      ? "<p>Alex 你好，</p><p>本周的工程排期与接口清单已核对完成，详见下方说明，如有调整请随时联系。</p>"
      : translate(lang, "tab.previewComposeHtml");
    const previewHtml = sigPreview
      ? `${baseHtml}${buildSignatureMarkerHtml({
          sigId: "sig_demo_formal",
          rawHtml: previewBusinessSig,
          includeSeparator: false,
        })}`
      : baseHtml;
    const previewQuoted =
      sigPreview && composeKind === "reply"
        ? `<div class="rf-quote-wrap" data-rf-preview-expanded="1"><div class="rf-quote-divider">------------------ 原始邮件 ------------------</div><blockquote class="rf-quote" style="margin:8px 0 0 0;padding-left:10px;border-left:2px solid #d6d3cd;"><div class="rf-quote-meta" style="font-size:12px;margin-bottom:8px;"><div><b>发件人:</b> Alex Rivera &lt;alex@beacon.example.com&gt;</div><div><b>发送时间:</b> 2026-12-20 09:30</div><div><b>主题:</b> Q2 Engineering Schedule</div></div><p>请确认本周五前发出最终排期与接口清单，谢谢！</p></blockquote></div>`
        : undefined;
    base.push({
      id: "cmp_preview",
      kind: "compose",
      title: sigPreview ? "Q2 Engineering Schedule" : title,
      closable: true,
      compose: {
        accountId: "demo_acc_1",
        to: "alex@beacon.example.com",
        cc: "ops@northstar.example.com",
        bcc: "",
        subject:
          sigPreview
            ? composeKind === "reply"
              ? "Re: Q2 Engineering Schedule"
              : "Q2 Engineering Schedule"
            : title,
        htmlBody: previewHtml,
        textBody: sigPreview
          ? "Alex 你好，\n本周的工程排期与接口清单已核对完成，详见下方说明，如有调整请随时联系。"
          : translate(lang, "tab.previewComposeText"),
        quotedHtml: previewQuoted,
        signatureId: sigPreview ? "sig_demo_formal" : null,
        references: [],
        attachments: [],
        composeKind,
        dirty: true,
      },
    });
    return { tabs: base, activeId: "cmp_preview" };
  }
  if (tabParam === "filters") {
    base.push({
      id: "tab_filters_labels",
      kind: "filters_labels",
      title: translate(lang, "tab.filtersLabels"),
      closable: true,
    });
    return { tabs: base, activeId: "tab_filters_labels" };
  }
  if (tabParam === "mcp") {
    base.push({
      id: "tab_mcp",
      kind: "mcp",
      title: translate(lang, "tab.mcp"),
      closable: true,
    });
    return { tabs: base, activeId: "tab_mcp" };
  }
  if (tabParam === "contacts") {
    base.push({
      id: "tab_contacts",
      kind: "contacts",
      title: translate(lang, "tab.contacts"),
      closable: true,
    });
    return { tabs: base, activeId: "tab_contacts" };
  }
  if (tabParam === "attachments") {
    base.push({
      id: "tab_attachments",
      kind: "attachments",
      title: translate(lang, "tab.attachments"),
      closable: true,
    });
    return { tabs: base, activeId: "tab_attachments" };
  }
  if (tabParam === "accounts" || tabParam === "archive") {
    base.push({
      id: "tab_accounts_archive",
      kind: "accounts_archive",
      title: translate(lang, "tab.accountsArchive"),
      closable: true,
      section: tabParam === "archive" ? "archive" : "accounts",
    });
    return { tabs: base, activeId: "tab_accounts_archive" };
  }
  if (tabParam === "message") {
    base.push({
      id: "msg_tab_demo_m1",
      kind: "message",
      title: translate(lang, "tab.previewMessageTitle"),
      closable: true,
      messageId: "demo_m1",
    });
    return { tabs: base, activeId: "msg_tab_demo_m1" };
  }
  if (tabParam === "settings") {
    const secParam = getPreviewQueryParam("section");
    const validSec: SettingsSection =
      secParam === "general" ||
      secParam === "reading_compose" ||
      secParam === "signatures" ||
      secParam === "privacy" ||
      secParam === "shortcuts" ||
      secParam === "storage_about"
        ? secParam
        : "general";
    base.push({
      id: "tab_settings",
      kind: "settings",
      title: translate(lang, "tab.settings"),
      closable: true,
      section: validSec,
    });
    return { tabs: base, activeId: "tab_settings" };
  }
  return { tabs: base, activeId: "mail" };
}

function localizedSingletonTitle(
  kind: "mail" | "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments" | "settings",
  lang: ResolvedLanguage,
): string {
  switch (kind) {
    case "mail":
      return translate(lang, "tab.mail");
    case "filters_labels":
      return translate(lang, "tab.filtersLabels");
    case "mcp":
      return translate(lang, "tab.mcp");
    case "accounts_archive":
      return translate(lang, "tab.accountsArchive");
    case "contacts":
      return translate(lang, "tab.contacts");
    case "attachments":
      return translate(lang, "tab.attachments");
    case "settings":
      return translate(lang, "tab.settings");
  }
}

export function App() {
  const settings = useSettings();
  const lang = settings.resolvedLanguage;
  const isZh = lang === "zh-CN";
  const railCollapsed = settings.railCollapsed;
  const setRailCollapsed = settings.setRailCollapsed;
  const [findInMessageTrigger, setFindInMessageTrigger] = useState(0);
  const [searchFocusTrigger, setSearchFocusTrigger] = useState(0);
  const composeFlushMapRef = useRef<Map<string, () => Promise<void>>>(new Map());
  const registerComposeFlushSend = useCallback(
    (tabId: string, fn: (() => Promise<void>) | null) => {
      if (fn) {
        composeFlushMapRef.current.set(tabId, fn);
      } else {
        composeFlushMapRef.current.delete(tabId);
      }
    },
    [],
  );
  const flushAllPendingSends = useCallback(async () => {
    const fns = Array.from(composeFlushMapRef.current.values());
    await Promise.all(fns.map((fn) => fn()));
    await api.flushScheduledOutbox().catch(() => 0);
  }, []);
  const discardAllPendingSends = useCallback(async () => {
    await api.cancelAllScheduledOutbox();
  }, []);

  // Thunderbird-style Workspace Tabs
  const initialTabs = useMemo(() => {
    const qp = getPreviewQueryParam("lang")?.toLowerCase();
    const initialPref =
      qp === "en" || qp === "en-us"
        ? ("en-US" as const)
        : qp === "zh" || qp === "zh-cn"
          ? ("zh-CN" as const)
          : ("system" as const);
    return buildInitialTabs(initialPref === "system" ? resolveLanguage("system") : initialPref);
  }, []);
  const [tabs, setTabs] = useState<WorkspaceTab[]>(initialTabs.tabs);
  const [activeTabId, setActiveTabId] = useState<string>(initialTabs.activeId);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const activeTab = useMemo(() => tabs.find((t) => t.id === activeTabId) ?? tabs[0], [tabs, activeTabId]);

  // Keep built-in singleton tab titles synced with active UI language
  useEffect(() => {
    setTabs((prev) =>
      prev.map((t) =>
        t.kind === "message" || t.kind === "compose"
          ? t
          : { ...t, title: localizedSingletonTitle(t.kind, lang) },
      ),
    );
  }, [lang]);

  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const [tabContextMenu, setTabContextMenu] = useState<TabContextMenuState | null>(null);
  const [mailContextMenu, setMailContextMenu] = useState<MailContextMenuState | null>(null);
  const [folderContextMenu, setFolderContextMenu] = useState<FolderContextMenuState | null>(null);
  const [labelContextMenu, setLabelContextMenu] = useState<LabelContextMenuState | null>(null);
  const [accountContextMenu, setAccountContextMenu] = useState<AccountContextMenuState | null>(null);
  const [folderInfoTarget, setFolderInfoTarget] = useState<Folder | null>(null);
  const [labelRenameModal, setLabelRenameModal] = useState<LabelRenameModalState | null>(null);
  const [labelDeleteTarget, setLabelDeleteTarget] = useState<LabelWithCounts | null>(null);
  const [initialFilterActionLabel, setInitialFilterActionLabel] = useState<{
    labelName: string;
    seq: number;
  } | null>(null);
  const [draggingPayload, setDraggingPayload] = useState<DragMessagesPayload | null>(null);
  const [folderNameModal, setFolderNameModal] = useState<FolderNameModalState | null>(null);
  const [folderDeleteTarget, setFolderDeleteTarget] = useState<
    import("./types").Folder | null
  >(null);
  const [emptyTrashTarget, setEmptyTrashTarget] = useState<
    import("./types").Folder | null
  >(null);
  const [pendingImapOps, setPendingImapOps] = useState<PendingImapOp[]>([]);
  const [failedOutbox, setFailedOutbox] = useState<OutboxMessage[]>([]);
  const [interruptedOutbox, setInterruptedOutbox] = useState<OutboxMessage[]>([]);
  const [userScheduledOutbox, setUserScheduledOutbox] = useState<OutboxMessage[]>([]);
  const [followupReminders, setFollowupReminders] = useState<FollowupReminderView[]>([]);
  const [activeSpecialQueue, setActiveSpecialQueue] = useState<"scheduled" | "followups" | null>(() => {
    const q = getPreviewQueryParam("queue");
    if (q === "scheduled" || q === "followups") return q;
    return null;
  });
  const [mcpApprovals, setMcpApprovals] = useState<import("./types").ApprovalRequestPayload[]>([]);

  useEffect(() => {
    let active = true;
    const refreshApprovals = () => {
      void api
        .listMcpApprovals()
        .then((list) => {
          if (active && Array.isArray(list)) setMcpApprovals(list);
        })
        .catch(() => {});
    };
    refreshApprovals();
    let unsubReq: (() => void) | null = null;
    let unsubRes: (() => void) | null = null;
    void api
      .subscribeMcpApprovalRequested((payload) => {
        if (!active) return;
        setMcpApprovals((prev) =>
          prev.some((p) => p.request_id === payload.request_id) ? prev : [...prev, payload],
        );
      })
      .then((fn) => {
        unsubReq = fn;
      })
      .catch(() => {});
    void api
      .subscribeMcpApprovalResolved((requestId) => {
        if (!active) return;
        setMcpApprovals((prev) => prev.filter((p) => p.request_id !== requestId));
      })
      .then((fn) => {
        unsubRes = fn;
      })
      .catch(() => {});
    const onFocus = () => refreshApprovals();
    window.addEventListener("focus", onFocus);
    return () => {
      active = false;
      unsubReq?.();
      unsubRes?.();
      window.removeEventListener("focus", onFocus);
    };
  }, []);

  const handleResolveMcpApproval = useCallback(
    async (requestId: string, contentHash: string, approved: boolean) => {
      try {
        await api.resolveMcpApproval(requestId, contentHash, approved);
        setMcpApprovals((prev) => prev.filter((p) => p.request_id !== requestId));
      } catch (err) {
        toast.error(translate(lang, "mcp.approvalResolveFailed", { err: String(err) }));
        const fresh = await api.listMcpApprovals().catch(() => [] as import("./types").ApprovalRequestPayload[]);
        setMcpApprovals(Array.isArray(fresh) ? fresh : []);
      }
    },
    [lang],
  );

  const refreshUnsyncedOps = useCallback(async () => {
    try {
      const [ops, outbox, followups] = await Promise.all([
        api.listPendingImapOps().catch(() => [] as PendingImapOp[]),
        api.listOutboxMessages().catch(() => [] as OutboxMessage[]),
        api.listFollowupReminders(null, false).catch(() => [] as FollowupReminderView[]),
      ]);
      setPendingImapOps(ops);
      setFailedOutbox(outbox.filter((o) => o.status === "failed" || o.status === "unknown"));
      setInterruptedOutbox(outbox.filter((o) => o.status === "interrupted_scheduled"));
      setUserScheduledOutbox(
        outbox.filter(
          (o) =>
            o.schedule_kind === "user_scheduled" &&
            (o.status === "scheduled" || o.status === "failed" || o.status === "unknown"),
        ),
      );
      setFollowupReminders(followups);
    } catch {
      // ignore background poll errors
    }
  }, []);

  useEffect(() => {
    void refreshUnsyncedOps();
    let cancelled = false;
    let unsubResult: (() => void) | undefined;
    let unsubRecovered: (() => void) | undefined;
    let unsubFollowupUpd: (() => void) | undefined;
    let unsubFollowupDue: (() => void) | undefined;
    void api
      .subscribeOutboxSendResult((evt) => {
        if (cancelled) return;
        void refreshUnsyncedOps();
        if (evt.schedule_kind === "user_scheduled") {
          if (evt.status === "sent" || evt.status === "sent_copy_saved") {
            toast.success(
              evt.warning
                ? evt.warning
                : translate(lang, "compose.sent"),
            );
          } else if (evt.status === "failed" || evt.status === "unknown") {
            toast.error(
              translate(lang, "schedule.failedToast", {
                err: evt.error || evt.status,
              }),
            );
          }
        }
      })
      .then((fn) => {
        if (cancelled) fn();
        else unsubResult = fn;
      })
      .catch(() => {});
    void api
      .subscribeOutboxRecovered(() => {
        if (!cancelled) void refreshUnsyncedOps();
      })
      .then((fn) => {
        if (cancelled) fn();
        else unsubRecovered = fn;
      })
      .catch(() => {});
    void api
      .subscribeFollowupUpdated(() => {
        if (!cancelled) void refreshUnsyncedOps();
      })
      .then((fn) => {
        if (cancelled) fn();
        else unsubFollowupUpd = fn;
      })
      .catch(() => {});
    void api
      .subscribeFollowupDue((evt) => {
        if (cancelled) return;
        void refreshUnsyncedOps();
        toast(
          translate(lang, "followup.dueToastTitle", {
            subject: evt.subject?.trim() || translate(lang, "common.noSubject"),
          }),
          {
            description: evt.sync_stale
              ? translate(lang, "followup.dueToastStaleDesc")
              : translate(lang, "followup.dueToastDesc"),
            action: {
              label: translate(lang, "followup.viewFollowupsAction"),
              onClick: () => {
                setActiveTabId("mail");
                setActiveSpecialQueue("followups");
              },
            },
          },
        );
      })
      .then((fn) => {
        if (cancelled) fn();
        else unsubFollowupDue = fn;
      })
      .catch(() => {});
    const onWinFocus = () => {
      void api.checkScheduledAndFollowupsNow().catch(() => {});
    };
    window.addEventListener("focus", onWinFocus);
    return () => {
      cancelled = true;
      if (unsubResult) unsubResult();
      if (unsubRecovered) unsubRecovered();
      if (unsubFollowupUpd) unsubFollowupUpd();
      if (unsubFollowupDue) unsubFollowupDue();
      window.removeEventListener("focus", onWinFocus);
    };
  }, [refreshUnsyncedOps, lang]);

  const handleRetryPendingOps = useCallback(
    async (opIds?: number[]) => {
      try {
        const count = await api.retryPendingImapOps(opIds ?? null, null);
        toast.success(translate(lang, "statusBar.unsyncedRetried", { count }));
        await refreshUnsyncedOps();
      } catch (err) {
        toast.error(String(err));
      }
    },
    [lang, refreshUnsyncedOps],
  );

  const handleDiscardPendingOps = useCallback(
    async (opIds: number[]) => {
      try {
        await api.discardPendingImapOps(opIds);
        toast.info(translate(lang, "statusBar.unsyncedDiscarded"));
        await refreshUnsyncedOps();
      } catch (err) {
        toast.error(String(err));
      }
    },
    [lang, refreshUnsyncedOps],
  );

  const handleRetryOutboxItem = useCallback(
    async (outboxId: string) => {
      try {
        await api.retryOutboxMessage(outboxId);
        toast.success(translate(lang, "compose.sent"));
        await refreshUnsyncedOps();
      } catch (err) {
        toast.error(String(err));
        await refreshUnsyncedOps();
      }
    },
    [lang, refreshUnsyncedOps],
  );

  const handleDiscardOutboxItem = useCallback(
    async (outboxId: string) => {
      try {
        await api.discardOutboxMessage(outboxId);
        toast.info(translate(lang, "statusBar.unsyncedDiscarded"));
        await refreshUnsyncedOps();
      } catch (err) {
        toast.error(String(err));
      }
    },
    [lang, refreshUnsyncedOps],
  );

  const handleMoveOutboxToDraft = useCallback(
    async (outboxId: string) => {
      try {
        await api.moveOutboxToDraft(outboxId);
        toast.info(translate(lang, "outbox.interruptedMovedToDraftToast"));
        await refreshUnsyncedOps();
      } catch (err) {
        toast.error(String(err));
        await refreshUnsyncedOps();
      }
    },
    [lang, refreshUnsyncedOps],
  );
  const [bulkLabelMenuOpen, setBulkLabelMenuOpen] = useState(false);
  const [singleLabelMenuTrigger, setSingleLabelMenuTrigger] = useState(0);
  const [dirtyCloseTabId, setDirtyCloseTabId] = useState<string | null>(null);
  const [mcpDirtyCloseConfirmOpen, setMcpDirtyCloseConfirmOpen] = useState(false);
  const [windowCloseConfirmOpen, setWindowCloseConfirmOpen] = useState(
    () => getPreviewQueryParam("quitPrompt") === "scheduled",
  );
  const [permDeleteTarget, setPermDeleteTarget] = useState<{
    ids: string[];
    subject: string;
    allMatching?: boolean;
  } | null>(null);
  const [unsubConfirmTarget, setUnsubConfirmTarget] = useState<{ messageId: string; domain: string } | null>(null);
  const [unsubConfirmBusy, setUnsubConfirmBusy] = useState(false);
  const [rawSourceTarget, setRawSourceTarget] = useState<{ id: string; subject: string } | null>(null);
  const [moveToTarget, setMoveToTarget] = useState<{
    ids: string[];
    accountIds: string[];
    currentFolderId: string | null;
    allMatching: boolean;
    count: number;
  } | null>(null);
  const [cmdkOpen, setCmdkOpen] = useState(() => getPreviewQueryParam("cmdk") === "1");
  const [filterPopoverOpen, setFilterPopoverOpen] = useState(
    () => getPreviewQueryParam("filterPanel") === "1" || getPreviewQueryParam("filterMore") === "1",
  );
  const filterMoreInitiallyExpanded = getPreviewQueryParam("filterMore") === "1";
  const [availableUpdate, setAvailableUpdate] = useState<UpdateCheckResult | null>(null);
  const [updateCheckTrigger, setUpdateCheckTrigger] = useState(0);
  const [dataDirBannerDismissed, setDataDirBannerDismissed] = useState(false);

  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const prevTabIdxRef = useRef<number>(0);
  const skipNextTabSlideRef = useRef<boolean>(false);
  const composeTabSeqRef = useRef(0);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const scrollToIndexRef = useRef<((index: number) => void) | null>(null);
  const markReadTimerRef = useRef<number | null>(null);
  const selectedIdRef = useRef<string | null>(null);

  const mailbox = useMailbox({
    activeMessageTabId: activeTab?.kind === "message" ? activeTab.messageId : null,
    conversationMode: settings.conversationMode,
    mailSort: settings.mailSort,
    lang,
    onFolderRedirects: settings.applyFolderRedirects,
    onMessagesRemoved: (removedIds) => {
      if (removedIds.length === 0) return;
      const removedSet = new Set(removedIds);
      const next = tabsRef.current.filter((t) => !(t.kind === "message" && removedSet.has(t.messageId)));
      if (next.length !== tabsRef.current.length) {
        setTabs(next);
        setActiveTabId((cur) => (next.some((t) => t.id === cur) ? cur : "mail"));
      }
    },
    onDraftDeleted: (deletedDraftId) => {
      setTabs((prev) =>
        prev.map((t) =>
          t.kind === "compose" && t.compose.draftId === deletedDraftId
            ? { ...t, compose: { ...t.compose, draftId: null, dirty: true } }
            : t,
        ),
      );
    },
  });
  selectedIdRef.current = mailbox.selectedId;

  // Cancel any pending delayed mark-read timer on folder/view/mode change or unmount
  useEffect(() => {
    return () => {
      if (markReadTimerRef.current) {
        window.clearTimeout(markReadTimerRef.current);
        markReadTimerRef.current = null;
      }
    };
  }, [
    mailbox.activeFolderId,
    mailbox.specialView,
    mailbox.isDraftsView,
    activeTabId,
    settings.markReadDelayMs,
  ]);

  // Refresh unsynced ops badge shortly after mailbox mutations/folder updates so offline IMAP
  // writeback failures surface immediately in the status bar.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void refreshUnsyncedOps();
    }, 800);
    return () => window.clearTimeout(timer);
  }, [mailbox.messages, mailbox.allFolders, refreshUnsyncedOps]);

  const selectMessageByUser = useCallback(
    (msgId: string, isReadHint?: boolean) => {
      if (markReadTimerRef.current) {
        window.clearTimeout(markReadTimerRef.current);
        markReadTimerRef.current = null;
      }
      mailbox.setSelectedId(msgId);
      selectedIdRef.current = msgId;

      const msg = mailbox.messages.find((m) => m.id === msgId);
      const alreadyRead = isReadHint ?? msg?.is_read ?? true;
      if (alreadyRead || settings.markReadDelayMs < 0) return;

      if (settings.markReadDelayMs === 0) {
        void mailbox.handleToggleRead(msgId, true, false);
        return;
      }
      markReadTimerRef.current = window.setTimeout(() => {
        markReadTimerRef.current = null;
        if (selectedIdRef.current === msgId) {
          void mailbox.handleToggleRead(msgId, true, false);
        }
      }, settings.markReadDelayMs);
    },
    [mailbox, settings.markReadDelayMs],
  );

  const commitSelectionState = useCallback(
    (next: ReturnType<typeof selectSingleRow>, triggerReadTimer: boolean) => {
      const prevActive = mailbox.selectionState.activeId;
      mailbox.applySelectionState(next);
      if (triggerReadTimer && next.activeId && next.activeId !== prevActive) {
        const msg = mailbox.messages.find((m) => m.id === next.activeId);
        selectMessageByUser(next.activeId, msg?.is_read);
      }
      const nextIdx = findRowIndex(mailbox.listItems, next.activeId);
      if (nextIdx >= 0) {
        scrollToIndexRef.current?.(nextIdx);
      }
    },
    [mailbox, selectMessageByUser],
  );

  const handleSelectRow = useCallback(
    (index: number) => {
      const next = selectSingleRow(mailbox.selectionState, mailbox.listItems, index);
      commitSelectionState(next, true);
    },
    [mailbox.selectionState, mailbox.listItems, commitSelectionState],
  );

  const handleToggleRowSelection = useCallback(
    (index: number) => {
      const next = toggleRowSelection(mailbox.selectionState, mailbox.listItems, index);
      mailbox.applySelectionState(next);
    },
    [mailbox],
  );

  const handleRangeSelectRow = useCallback(
    (index: number) => {
      const next = extendRangeSelection(mailbox.selectionState, mailbox.listItems, index);
      mailbox.applySelectionState(next);
      scrollToIndexRef.current?.(index);
    },
    [mailbox],
  );

  const handleMoveActiveByDelta = useCallback(
    (delta: number, extendRange = false) => {
      const next = extendRange
        ? extendRangeByDelta(mailbox.selectionState, mailbox.listItems, delta)
        : moveActiveByDelta(mailbox.selectionState, mailbox.listItems, delta);
      commitSelectionState(next, !extendRange);
    },
    [mailbox.selectionState, mailbox.listItems, commitSelectionState],
  );

  const handleMoveActiveToEdge = useCallback(
    (edge: "start" | "end", extendRange = false) => {
      const idx = edge === "start" ? 0 : Math.max(0, mailbox.listItems.length - 1);
      const next = extendRange
        ? extendRangeSelection(mailbox.selectionState, mailbox.listItems, idx)
        : moveActiveToEdge(mailbox.selectionState, mailbox.listItems, edge);
      commitSelectionState(next, !extendRange);
    },
    [mailbox.selectionState, mailbox.listItems, commitSelectionState],
  );

  const handleSelectAllLoaded = useCallback(() => {
    const next = selectAllLoaded(mailbox.selectionState, mailbox.listItems);
    if (next.selectedIds.size === 0) return;
    mailbox.applySelectionState(next);
    toast.success(translate(lang, "list.selectedAll", { count: next.selectedIds.size }));
  }, [mailbox, lang]);

  const handleSelectAllMatching = useCallback(() => {
    const next = selectAllMatching(mailbox.selectionState, mailbox.listItems);
    mailbox.applySelectionState(next);
  }, [mailbox]);

  // Dismiss context & popover menus on outside click, blur, resize, or external scroll
  useEffect(() => {
    const closeMenus = () => {
      setTabContextMenu(null);
      setMailContextMenu(null);
      setFolderContextMenu(null);
      setLabelContextMenu(null);
      setAccountContextMenu(null);
      setOverflowMenuOpen(false);
      setBulkLabelMenuOpen(false);
    };
    const handleScrollCapture = (e: Event) => {
      if (e.target instanceof Element && e.target.closest(".rf-popover-menu")) {
        return;
      }
      closeMenus();
    };
    window.addEventListener("click", closeMenus);
    window.addEventListener("blur", closeMenus);
    window.addEventListener("resize", closeMenus);
    window.addEventListener("scroll", handleScrollCapture, true);
    return () => {
      window.removeEventListener("click", closeMenus);
      window.removeEventListener("blur", closeMenus);
      window.removeEventListener("resize", closeMenus);
      window.removeEventListener("scroll", handleScrollCapture, true);
    };
  }, []);

  const activeFolderLabel = useMemo(() => {
    const trimmedQuery = mailbox.debouncedQuery.trim();
    if (trimmedQuery) {
      if (
        countStructuredFilters(mailbox.parsedSearchDraft) > 0 ||
        mailbox.searchWarnings.length > 0
      ) {
        return translate(lang, "search.resultsTitle");
      }
      return translate(lang, "app.searchPrefix", { query: trimmedQuery });
    }
    if (mailbox.specialView?.startsWith("label:")) {
      return translate(lang, "app.labelPrefix", { name: mailbox.specialView.slice(6) });
    }
    if (mailbox.specialView === "unified_inbox") return translate(lang, "sidebar.unifiedInbox");
    if (mailbox.specialView === "all") return translate(lang, "sidebar.allMail");
    if (mailbox.specialView === "unread") return translate(lang, "sidebar.unreadMail");
    if (mailbox.specialView === "starred") return translate(lang, "sidebar.starredMail");
    if (mailbox.specialView === "has_attachment") return translate(lang, "sidebar.withAttachment");
    if (mailbox.specialView === "today") return translate(lang, "sidebar.todayMail");
    if (mailbox.activeFolder) {
      return localizeFolderName(mailbox.activeFolder.role, mailbox.activeFolder.display_name, lang);
    }
    return translate(lang, "tab.mail");
  }, [
    lang,
    mailbox.debouncedQuery,
    mailbox.parsedSearchDraft,
    mailbox.searchWarnings,
    mailbox.specialView,
    mailbox.activeFolder,
  ]);

  // Tab openers & close handlers
  const openSingletonTab = useCallback(
    (
      kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments",
      section?: "accounts" | "archive",
      initialSearch?: string,
    ) => {
      const id =
        kind === "filters_labels"
          ? "tab_filters_labels"
          : kind === "mcp"
            ? "tab_mcp"
            : kind === "contacts"
              ? "tab_contacts"
              : kind === "attachments"
                ? "tab_attachments"
                : "tab_accounts_archive";
      setTabs((prev) => {
        const exists = prev.find((t) => t.id === id);
        if (exists) {
          if (kind === "accounts_archive" && section) {
            return prev.map((t) => (t.id === id && t.kind === "accounts_archive" ? { ...t, section } : t));
          }
          if (kind === "contacts" && initialSearch !== undefined) {
            return prev.map((t) => (t.id === id && t.kind === "contacts" ? { ...t, initialSearch } : t));
          }
          return prev;
        }
        if (kind === "filters_labels") {
          return [...prev, { id: "tab_filters_labels", kind: "filters_labels", title: localizedSingletonTitle("filters_labels", lang), closable: true }];
        }
        if (kind === "contacts") {
          return [
            ...prev,
            {
              id: "tab_contacts",
              kind: "contacts",
              title: localizedSingletonTitle("contacts", lang),
              closable: true,
              initialSearch,
            },
          ];
        }
        if (kind === "attachments") {
          return [...prev, { id: "tab_attachments", kind: "attachments", title: localizedSingletonTitle("attachments", lang), closable: true }];
        }
        if (kind === "mcp") {
          return [...prev, { id: "tab_mcp", kind: "mcp", title: localizedSingletonTitle("mcp", lang), closable: true }];
        }
        return [
          ...prev,
          { id: "tab_accounts_archive", kind: "accounts_archive", title: localizedSingletonTitle("accounts_archive", lang), closable: true, section: section ?? "accounts" },
        ];
      });
      setActiveTabId(id);
    },
    [lang],
  );

  const [signatureFocusTarget, setSignatureFocusTarget] = useState<
    import("./types").SignatureFocusTarget | null
  >(null);

  const openSettingsTab = useCallback(
    (
      section?: SettingsSection,
      sigFocus?: { signatureId?: string | null; createForAccountId?: string | null },
    ) => {
      if (sigFocus) {
        setSignatureFocusTarget({
          signatureId: sigFocus.signatureId ?? null,
          createForAccountId: sigFocus.createForAccountId ?? null,
          nonce: Date.now(),
        });
      }
      setTabs((prev) => {
        const exists = prev.find((t) => t.id === "tab_settings");
        if (exists) {
          if (section) {
            return prev.map((t) =>
              t.id === "tab_settings" && t.kind === "settings" ? { ...t, section } : t,
            );
          }
          return prev;
        }
        return [
          ...prev,
          { id: "tab_settings", kind: "settings", title: localizedSingletonTitle("settings", lang), closable: true, section: section ?? "general" },
        ];
      });
      setActiveTabId("tab_settings");
    },
    [lang],
  );

  const openComposeTab = useCallback(
    (init?: Partial<ComposeData> & { title?: string }) => {
      const imapAccounts = mailbox.accounts.filter((a) => a.kind === "imap");
      const chosenAcct =
        imapAccounts.find((a) => a.id === init?.accountId)?.id ??
        imapAccounts.find((a) => a.id === settings.defaultSendAccountId)?.id ??
        imapAccounts.find((a) => a.id === mailbox.activeAccountId)?.id ??
        imapAccounts[0]?.id ??
        "";
      if (!chosenAcct) {
        toast.error(translate(lang, "app.noSendAccount"));
        openSingletonTab("accounts_archive", "accounts");
        return;
      }

      const composeKind = init?.composeKind ?? "new";
      let htmlBody = init?.htmlBody ?? "<p></p>";
      let textBody = init?.textBody ?? "";
      const quotedHtml = init?.quotedHtml ?? "";
      let signatureId: string | null = init?.signatureId ?? null;

      if (!init?.draftId && composeKind !== "draft" && !hasSignatureBlock(htmlBody)) {
        const effectiveSig = resolveEffectiveSignature(
          mailbox.signatures,
          mailbox.signaturesByAccount,
          chosenAcct,
          composeKind,
        );
        if (effectiveSig) {
          signatureId = effectiveSig.kind === "named" ? effectiveSig.signature.id : null;
          htmlBody = applySignatureToHtml(htmlBody, signatureToBlockAttrs(effectiveSig));
          const sigText =
            effectiveSig.kind === "named"
              ? buildSignatureBlockText(effectiveSig.signature)
              : `\r\n\r\n--------------\r\n${effectiveSig.text}`;
          if (sigText) {
            if (composeKind === "new") {
              textBody = textBody ? `${textBody}${sigText}` : sigText;
            } else {
              textBody = `${sigText}${textBody}`;
            }
          }
        }
      }

      const id = init?.draftId ? `cmp_draft_${init.draftId}` : `cmp_${Date.now()}_${++composeTabSeqRef.current}`;
      setTabs((prev) => {
        if (prev.some((t) => t.id === id)) return prev;
        return [
          ...prev,
          {
            id,
            kind: "compose",
            title: init?.title || init?.subject || translate(lang, "tab.newCompose"),
            closable: true,
            compose: {
              accountId: chosenAcct,
              to: init?.to ?? "",
              cc: init?.cc ?? "",
              bcc: init?.bcc ?? "",
              subject: init?.subject ?? "",
              htmlBody,
              textBody,
              quotedHtml,
              inReplyTo: init?.inReplyTo ?? null,
              references: init?.references ?? [],
              attachments: init?.attachments ?? [],
              draftId: init?.draftId ?? null,
              signatureId,
              composeKind,
              followupDelaySecs: init?.followupDelaySecs ?? null,
              followupRemindAt: init?.followupRemindAt ?? null,
              dirty: Boolean(init?.dirty),
            },
          },
        ];
      });
      setActiveTabId(id);
    },
    [
      lang,
      mailbox.accounts,
      mailbox.activeAccountId,
      mailbox.signatures,
      mailbox.signaturesByAccount,
      openSingletonTab,
      settings.defaultSendAccountId,
    ],
  );

  const openDraftInCompose = useCallback(
    (d: Draft) => {
      void api
        .listDraftAttachments(d.id)
        .catch(() => [])
        .then((persisted) => {
          const atts: ComposeAttachment[] = persisted.map((p) => ({
            id: p.id,
            draft_attachment_id: p.id,
            filename: p.filename,
            content_type: p.content_type,
            size_bytes: p.size_bytes,
            content_id: p.content_id ?? undefined,
            is_inline: p.is_inline,
            data_uri: p.data_uri ?? undefined,
          }));
          const rawHtml = d.html_body || `<p>${escapeHtmlInline(d.text_body).replace(/\r?\n/g, "<br/>")}</p>`;
          const hydratedHtml = hydrateDraftInlineImages(rawHtml, atts);
          const { bodyHtml, quotedHtml } = splitQuotedHtmlFromDraft(hydratedHtml);
          const restoredSigId = extractSignatureIdFromHtml(bodyHtml);
          openComposeTab({
            draftId: d.id,
            accountId: d.account_id,
            to: d.to_addrs,
            cc: d.cc_addrs,
            bcc: d.bcc_addrs,
            subject: d.subject,
            htmlBody: bodyHtml,
            quotedHtml,
            signatureId: restoredSigId,
            textBody: d.text_body,
            inReplyTo: d.in_reply_to,
            attachments: atts,
            composeKind: "draft",
            followupDelaySecs: d.followup_delay_secs ?? null,
            followupRemindAt: d.followup_remind_at ?? null,
            title: d.subject || translate(lang, "common.unnamedDraft"),
          });
        });
    },
    [lang, openComposeTab],
  );

  const openMessageTab = useCallback((messageId: string, subject: string) => {
    const knownMsg = mailbox.messages.find((m) => m.id === messageId);
    if (knownMsg) {
      recordRecentPaletteItem({
        kind: "mail",
        id: knownMsg.id,
        title: knownMsg.subject || translate(lang, "common.noSubject"),
        subtitle: knownMsg.from_name || knownMsg.from_addr,
        accountId: knownMsg.account_id,
        folderId: knownMsg.folder_id,
      });
    }
    const id = `msg_tab_${messageId}`;
    skipNextTabSlideRef.current = true;
    runMessageTitleTransition({
      messageId,
      direction: "open",
      motionMode: settings.resolvedMotion,
      update: () => {
        setTabs((prev) => {
          if (prev.some((t) => t.id === id)) return prev;
          return [
            ...prev,
            { id, kind: "message", title: subject || translate(lang, "common.noSubject"), closable: true, messageId },
          ];
        });
        setActiveTabId(id);
      },
    });
  }, [lang, mailbox.messages, settings.resolvedMotion]);

  const forceCloseTab = useCallback(
    (tabId: string) => {
      const prev = tabsRef.current;
      const idx = prev.findIndex((t) => t.id === tabId);
      if (idx <= 0) return;
      const target = prev[idx];
      const next = prev.filter((t) => t.id !== tabId);
      const nextActiveId = next[Math.min(idx, next.length - 1)]?.id ?? "mail";
      const applyClose = () => {
        if (target?.kind === "message") {
          mailbox.evictTabDetails([target.messageId]);
        }
        setTabs(next);
        setActiveTabId((cur) => (cur === tabId ? nextActiveId : cur));
      };
      if (target?.kind === "message" && nextActiveId === "mail") {
        skipNextTabSlideRef.current = true;
        runMessageTitleTransition({
          messageId: target.messageId,
          direction: "close",
          motionMode: settings.resolvedMotion,
          update: applyClose,
        });
      } else {
        applyClose();
      }
    },
    [mailbox.evictTabDetails, settings.resolvedMotion],
  );

  const requestCloseTab = useCallback(
    (tabId: string) => {
      const target = tabs.find((t) => t.id === tabId);
      if (!target || !target.closable) return;
      if (target.kind === "compose" && target.compose.sendingPending) {
        toast.info(translate(lang, "compose.pendingSendCloseBlocked"));
        return;
      }
      if (target.kind === "compose" && target.compose.dirty) {
        setDirtyCloseTabId(tabId);
        return;
      }
      if (target.kind === "mcp" && target.dirty) {
        setMcpDirtyCloseConfirmOpen(true);
        return;
      }
      forceCloseTab(tabId);
    },
    [tabs, forceCloseTab, lang],
  );

  const closeOtherTabs = (keepId: string) => {
    const isProtectedTab = (t: WorkspaceTab) =>
      (t.kind === "compose" && (t.compose.dirty || Boolean(t.compose.sendingPending))) ||
      (t.kind === "mcp" && Boolean(t.dirty));
    const closingIds = tabsRef.current
      .filter((t) => t.closable && t.id !== keepId && !isProtectedTab(t))
      .flatMap((t) => (t.kind === "message" ? [t.messageId] : []));
    mailbox.evictTabDetails(closingIds);
    setTabs((prev) =>
      prev.filter((t) => !t.closable || t.id === keepId || isProtectedTab(t)),
    );
    setActiveTabId(keepId);
  };

  const closeTabsToRight = (pivotId: string) => {
    const idx = tabsRef.current.findIndex((t) => t.id === pivotId);
    if (idx < 0) return;
    const isProtectedTab = (t: WorkspaceTab) =>
      (t.kind === "compose" && (t.compose.dirty || Boolean(t.compose.sendingPending))) ||
      (t.kind === "mcp" && Boolean(t.dirty));
    const closingIds = tabsRef.current
      .filter((t, i) => i > idx && t.closable && !isProtectedTab(t))
      .flatMap((t) => (t.kind === "message" ? [t.messageId] : []));
    mailbox.evictTabDetails(closingIds);
    setTabs((prev) =>
      prev.filter((t, i) => i <= idx || !t.closable || isProtectedTab(t)),
    );
    const activeIdx = tabsRef.current.findIndex((t) => t.id === activeTabId);
    if (activeIdx > idx) setActiveTabId(pivotId);
  };

  const handleReplyAction = useCallback(
    (mode: "reply" | "reply_all" | "forward", initialMsg: RenderedMessage, overrideTo?: string) => {
      void (async () => {
        let msg = initialMsg;
        const needsFullForForward =
          mode === "forward" &&
          msg.header.sync_state === "body_only" &&
          /<img\b[^>]*\bsrc\s*=\s*["']cid:/i.test(msg.sanitized_html ?? "");
        if (msg.header.sync_state === "headers_only" || needsFullForForward) {
          const hydrated = await mailbox.hydrateMessage(msg.header.id, mode === "forward");
          if (hydrated) msg = hydrated;
        }
        const subject = buildReplySubject(msg.header.subject, mode, lang);
        const replyTarget = overrideTo?.trim() || msg.reply_to?.trim() || msg.header.from_addr;
        const chosenImap =
          mailbox.accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
          mailbox.accounts.find((a) => a.kind === "imap");
        const selfAddr = chosenImap?.email.trim().toLowerCase() ?? "";
        const replyTargetBare = extractBareEmail(replyTarget);

        let to = "";
        let cc = "";
        if (mode === "reply") {
          to = replyTarget;
        } else if (mode === "reply_all") {
          to = replyTarget;
          const seen = new Set<string>();
          const mergedCc: string[] = [];
          for (const entry of [
            ...parseEmailList(msg.header.to_addrs),
            ...parseEmailList(msg.header.cc_addrs),
          ]) {
            const bare = extractBareEmail(entry);
            if (!bare || bare === selfAddr || bare === replyTargetBare || seen.has(bare)) continue;
            seen.add(bare);
            mergedCc.push(entry);
          }
          cc = mergedCc.join(", ");
        }

        const references =
          mode === "forward"
            ? []
            : Array.from(
                new Set([
                  ...(msg.header.references ?? []),
                  ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
                ]),
              );

        const htmlLower = (msg.sanitized_html ?? "").toLowerCase();
        const attachments =
          mode === "forward"
            ? msg.attachments
                .filter((att) => {
                  if (att.is_inline) return false;
                  const cid = att.content_id?.trim().replace(/^<|>$/g, "").trim().toLowerCase();
                  return !cid || !htmlLower.includes(`cid:${cid}`);
                })
                .map((att) => ({
                  id: `fwd_${msg.header.id}_${att.part_index}`,
                  filename: att.filename,
                  content_type: att.content_type,
                  size_bytes: att.size_bytes,
                  source_message_id: msg.header.id,
                  source_part_index: att.part_index,
                }))
            : [];

        const fromDisplay = msg.header.from_name
          ? `${msg.header.from_name} <${msg.header.from_addr}>`
          : msg.header.from_addr;
        const dateDisplay = new Date(msg.header.date_ts * 1000).toLocaleString(lang);
        const plainHeader = translate(lang, "app.plainQuoteHeader", {
          date: dateDisplay,
          from: fromDisplay,
        });

        try {
          const quoteFragment = await api.buildReplyQuote({
            chinese_locale: isZh,
            from: fromDisplay,
            date_display: dateDisplay,
            to: msg.header.to_addrs,
            subject: msg.header.subject,
            original_html: msg.sanitized_html,
            original_text: msg.text_body,
          });
          const cleanQuote = DOMPurify.sanitize(quoteFragment, {
            USE_PROFILES: { html: true },
            FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
            FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
          });
          openComposeTab({
            accountId: chosenImap?.id ?? msg.header.account_id,
            to,
            cc,
            bcc: "",
            subject,
            htmlBody: "<p></p>",
            quotedHtml: cleanQuote,
            textBody: formatPlaintextQuote(plainHeader, msg.text_body),
            inReplyTo: mode === "forward" ? null : msg.header.rfc_message_id,
            references,
            attachments,
            composeKind: mode === "forward" ? "forward" : "reply",
          });
        } catch (err) {
          toast.error(translate(lang, "app.quoteError", { err: String(err) }));
        }
      })();
    },
    [isZh, lang, mailbox, openComposeTab],
  );

  const handleEditRemoteDraft = useCallback(
    (initialMsg: RenderedMessage) => {
      void (async () => {
        let msg = initialMsg;
        if (msg.header.sync_state === "headers_only") {
          const hydrated = await mailbox.hydrateMessage(msg.header.id, true);
          if (hydrated) msg = hydrated;
        }
        const chosenImap =
          mailbox.accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
          mailbox.accounts.find((a) => a.kind === "imap");
        const attachments: ComposeAttachment[] = msg.attachments
          .filter((att) => !att.is_inline)
          .map((att) => ({
            id: `rd_${msg.header.id}_${att.part_index}`,
            filename: att.filename,
            content_type: att.content_type,
            size_bytes: att.size_bytes,
            source_message_id: msg.header.id,
            source_part_index: att.part_index,
          }));
        const rawHtml =
          msg.sanitized_html ||
          `<p>${escapeHtmlInline(msg.text_body).replace(/\r?\n/g, "<br/>")}</p>`;
        openComposeTab({
          accountId: chosenImap?.id ?? msg.header.account_id,
          to: msg.header.to_addrs,
          cc: msg.header.cc_addrs,
          bcc: "",
          subject: msg.header.subject,
          htmlBody: rawHtml,
          textBody: msg.text_body,
          inReplyTo: msg.header.in_reply_to,
          references: msg.header.references ?? [],
          attachments,
          composeKind: "draft",
          title: msg.header.subject || translate(lang, "common.unnamedDraft"),
          dirty: true,
        });
      })();
    },
    [lang, mailbox, openComposeTab],
  );

  const handlePopOutQuickReply = useCallback(
    (msg: RenderedMessage, quickText: string) => {
      const subject = buildReplySubject(msg.header.subject, "reply", lang);
      const replyTarget = msg.reply_to?.trim() || msg.header.from_addr;
      const chosenImap =
        mailbox.accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        mailbox.accounts.find((a) => a.kind === "imap");
      const references = Array.from(
        new Set([
          ...(msg.header.references ?? []),
          ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
        ]),
      );
      const fromDisplay = msg.header.from_name
        ? `${msg.header.from_name} <${msg.header.from_addr}>`
        : msg.header.from_addr;
      const dateDisplay = new Date(msg.header.date_ts * 1000).toLocaleString(lang);
      const plainHeader = translate(lang, "app.plainQuoteHeader", {
        date: dateDisplay,
        from: fromDisplay,
      });
      const leadHtml = quickText.trim()
        ? `<p>${escapeHtmlInline(quickText).replace(/\r?\n/g, "<br/>")}</p>`
        : "<p></p>";
      const leadText = quickText.trim()
        ? `${quickText}${formatPlaintextQuote(plainHeader, msg.text_body)}`
        : formatPlaintextQuote(plainHeader, msg.text_body);

      void api
        .buildReplyQuote({
          chinese_locale: isZh,
          from: fromDisplay,
          date_display: dateDisplay,
          to: msg.header.to_addrs,
          subject: msg.header.subject,
          original_html: msg.sanitized_html,
          original_text: msg.text_body,
        })
        .then((quoteFragment) => {
          const cleanQuote = DOMPurify.sanitize(quoteFragment, {
            USE_PROFILES: { html: true },
            FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
            FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
          });
          openComposeTab({
            accountId: chosenImap?.id ?? msg.header.account_id,
            to: replyTarget,
            cc: "",
            bcc: "",
            subject,
            htmlBody: leadHtml,
            quotedHtml: cleanQuote,
            textBody: leadText,
            inReplyTo: msg.header.rfc_message_id,
            references,
            composeKind: "reply",
            dirty: quickText.trim().length > 0,
          });
        })
        .catch(() => {
          openComposeTab({
            accountId: chosenImap?.id ?? msg.header.account_id,
            to: replyTarget,
            subject,
            htmlBody: leadHtml,
            textBody: leadText,
            inReplyTo: msg.header.rfc_message_id,
            references,
            composeKind: "reply",
            dirty: quickText.trim().length > 0,
          });
        });
    },
    [isZh, lang, mailbox.accounts, openComposeTab],
  );

  const jumpToLabelFilter = useCallback(
    (labelName: string) => {
      setActiveTabId("mail");
      mailbox.setSearchInput("");
      mailbox.setSpecialView(`label:${labelName}`);
      mailbox.setActiveFolderId(null);
    },
    [mailbox],
  );

  const searchAddressGlobal = useCallback(
    (query: string) => {
      setActiveTabId("mail");
      mailbox.setSpecialView("all");
      mailbox.setActiveFolderId(null);
      mailbox.setSearchInput(query);
    },
    [mailbox],
  );

  const jumpToFolder = useCallback(
    (accountId: string, folderId: string) => {
      setActiveTabId("mail");
      mailbox.setSpecialView(null);
      mailbox.setSearchInput("");
      mailbox.setActiveAccountId(accountId);
      mailbox.setActiveFolderId(folderId);
    },
    [mailbox],
  );

  const openContactsWithQuery = useCallback(
    (query?: string) => {
      openSingletonTab("contacts", undefined, query ?? "");
    },
    [openSingletonTab],
  );

  const folderMenuNode = useMemo(() => {
    if (!folderContextMenu) return null;
    const acctId = folderContextMenu.account.id;
    const acctFolders = mailbox.foldersByAccount[acctId] ?? [];
    const manualOrder = settings.folderManualOrders[acctId] ?? [];
    const rows = buildFolderTreeRows(
      acctFolders,
      {},
      lang,
      settings.folderSortMode,
      manualOrder,
    );
    return rows.find((r) => r.folder.id === folderContextMenu.folder.id) ?? null;
  }, [
    folderContextMenu,
    mailbox.foldersByAccount,
    settings.folderManualOrders,
    settings.folderSortMode,
    lang,
  ]);

  const handleMoveFolderStep = useCallback(
    (accountId: string, folderId: string, delta: -1 | 1) => {
      const acctFolders = mailbox.foldersByAccount[accountId] ?? [];
      const manualOrder = settings.folderManualOrders[accountId] ?? [];
      const rows = buildFolderTreeRows(
        acctFolders,
        {},
        lang,
        settings.folderSortMode,
        manualOrder,
      );
      const node = rows.find((r) => r.folder.id === folderId);
      if (!node) return;
      const nextSiblings = moveFolderIdByOffset(node.siblingIds, folderId, delta);
      if (nextSiblings === node.siblingIds) return;
      const updated = computeUpdatedAccountFolderOrder(
        acctFolders,
        manualOrder,
        settings.folderSortMode,
        nextSiblings,
        lang,
      );
      settings.setAccountFolderOrder(accountId, updated);
    },
    [
      mailbox.foldersByAccount,
      settings.folderManualOrders,
      settings.folderSortMode,
      settings.setAccountFolderOrder,
      lang,
    ],
  );

  const orderedAccounts = useMemo(
    () => sortByManualOrder(mailbox.accounts, settings.accountOrder),
    [mailbox.accounts, settings.accountOrder],
  );
  const orderedLabels = useMemo(
    () => sortByManualOrder(mailbox.labels, settings.labelOrder),
    [mailbox.labels, settings.labelOrder],
  );

  const handleMoveAccountStep = useCallback(
    (accountId: string, delta: -1 | 1) => {
      const ids = orderedAccounts.map((a) => a.id);
      const next = moveFolderIdByOffset(ids, accountId, delta);
      if (next !== ids) settings.setAccountOrder(next);
    },
    [orderedAccounts, settings.setAccountOrder],
  );

  const handleMoveLabelStep = useCallback(
    (labelId: string, delta: -1 | 1) => {
      const ids = orderedLabels.map((l) => l.id);
      const next = moveFolderIdByOffset(ids, labelId, delta);
      if (next !== ids) settings.setLabelOrder(next);
    },
    [orderedLabels, settings.setLabelOrder],
  );

  const handleHideFolder = useCallback(
    (account: Account, folder: Folder) => {
      settings.hideFolder(account.id, folder.id);
      if (mailbox.activeFolderId === folder.id) {
        mailbox.setActiveFolderId(null);
        mailbox.setSpecialView("all");
      }
      const label = localizeFolderName(folder.role, folder.display_name, lang);
      toast(translate(lang, "ctx.folderHiddenToast", { name: label }), {
        action: {
          label: translate(lang, "mailbox.undo"),
          onClick: () => settings.unhideFolder(account.id, folder.id),
        },
      });
    },
    [lang, mailbox, settings.hideFolder, settings.unhideFolder],
  );

  const handleExportFolderMbox = useCallback(
    (folder: Folder) => {
      void api
        .pickPath("save-mbox")
        .then(async (destPath) => {
          if (!destPath) return;
          const count = await api.exportMbox(folder.id, destPath);
          toast.success(translate(lang, "modal.exportMboxDone", { count, path: destPath }));
        })
        .catch((err) => {
          toast.error(translate(lang, "modal.exportMboxFailed", { err: String(err) }));
        });
    },
    [lang],
  );

  const handleImportMboxToAccount = useCallback(
    (account: Account) => {
      void api
        .pickPath("mbox-file")
        .then(async (sourcePath) => {
          if (!sourcePath) return;
          const stats = await api.importMbox(sourcePath, account.display_name, account.id);
          toast.success(
            translate(lang, "modal.importMboxDone", {
              count: stats.imported,
              dups: stats.skipped_duplicates,
              expunged: stats.skipped_expunged,
            }),
          );
          await Promise.all([mailbox.refreshShellAndAccounts(), mailbox.refreshMessages()]);
        })
        .catch((err) => {
          toast.error(translate(lang, "modal.importMboxFailed", { err: String(err) }));
        });
    },
    [lang, mailbox.refreshMessages, mailbox.refreshShellAndAccounts],
  );

  const handleRenameLabel = useCallback(
    async (label: LabelWithCounts, newName: string) => {
      await api.upsertLabel(label.id, newName, label.color);
      settings.renamePinnedLabel(label.id, newName);
      if (mailbox.specialView === `label:${label.name}`) {
        mailbox.setSpecialView(`label:${newName}`);
      }
      toast.success(translate(lang, "modal.labelUpdated"));
      await Promise.all([mailbox.refreshShellAndAccounts(), mailbox.refreshMessages()]);
    },
    [lang, mailbox, settings.renamePinnedLabel],
  );

  const handleChangeLabelColor = useCallback(
    (label: LabelWithCounts, color: string) => {
      void api
        .upsertLabel(label.id, label.name, color)
        .then(async () => {
          toast.success(translate(lang, "modal.labelUpdated"));
          await Promise.all([mailbox.refreshShellAndAccounts(), mailbox.refreshMessages()]);
        })
        .catch((err) => toast.error(translate(lang, "modal.opFailed", { err: String(err) })));
    },
    [lang, mailbox.refreshMessages, mailbox.refreshShellAndAccounts],
  );

  const handleDeleteLabel = useCallback(
    async (label: LabelWithCounts) => {
      await api.deleteLabel(label.id);
      settings.removePinnedLabel(label.id);
      if (mailbox.specialView === `label:${label.name}`) {
        mailbox.setSpecialView("all");
      }
      toast.success(translate(lang, "modal.labelDeleted", { name: label.name }));
      await Promise.all([mailbox.refreshShellAndAccounts(), mailbox.refreshMessages()]);
    },
    [lang, mailbox, settings.removePinnedLabel],
  );

  const handleUseLabelInFilter = useCallback(
    (label: LabelWithCounts) => {
      setInitialFilterActionLabel({ labelName: label.name, seq: Date.now() });
      openSingletonTab("filters_labels");
    },
    [openSingletonTab],
  );

  const hasModalOpen =
    cmdkOpen ||
    overflowMenuOpen ||
    bulkLabelMenuOpen ||
    Boolean(tabContextMenu) ||
    Boolean(mailContextMenu) ||
    Boolean(folderContextMenu) ||
    Boolean(labelContextMenu) ||
    Boolean(accountContextMenu) ||
    Boolean(folderNameModal) ||
    Boolean(folderInfoTarget) ||
    Boolean(labelRenameModal) ||
    Boolean(labelDeleteTarget) ||
    Boolean(folderDeleteTarget) ||
    Boolean(emptyTrashTarget) ||
    Boolean(dirtyCloseTabId) ||
    mcpDirtyCloseConfirmOpen ||
    mcpApprovals.length > 0 ||
    windowCloseConfirmOpen ||
    Boolean(permDeleteTarget) ||
    Boolean(rawSourceTarget);

  const jumpToMessageTarget = useCallback(
    (target: { account_id: string; folder_id: string; message_id: string }) => {
      mailbox.setSpecialView(null);
      mailbox.setSearchInput("");
      mailbox.pendingSelectIdRef.current = target.message_id;
      mailbox.setActiveAccountId(target.account_id);
      mailbox.setActiveFolderId(target.folder_id);
      mailbox.setSelectedId(target.message_id);
      setActiveTabId("mail");
    },
    [mailbox],
  );

  const activeUserScheduledPending = useMemo(
    () => userScheduledOutbox.filter((o) => o.status === "scheduled"),
    [userScheduledOutbox],
  );
  const dueFollowupCount = useMemo(
    () => followupReminders.filter((f) => f.status === "due").length,
    [followupReminders],
  );

  const {
    isMaximized,
    allowWindowCloseRef,
    handleMinimize,
    handleToggleMax,
    handleMaximizeMouseEnter,
    handleMaximizeMouseLeave,
    handleClose,
  } = useNativeWindowBridge({
    status: mailbox.status,
    accounts: mailbox.accounts,
    allFolders: mailbox.allFolders,
    tabsRef,
    hasScheduledOutbox: activeUserScheduledPending.length > 0,
    closeToTray: settings.closeToTray,
    lang,
    onOpenComposeTab: openComposeTab,
    onSyncActive: mailbox.handleSyncActive,
    onRefreshShellAndAccounts: mailbox.refreshShellAndAccounts,
    onRefreshMessages: mailbox.refreshMessages,
    onJumpToMessageTarget: jumpToMessageTarget,
    onRequestWindowCloseConfirm: () => setWindowCloseConfirmOpen(true),
  });

  const openMoveToForSelection = useCallback(
    (override?: { ids: string[]; msg?: import("./types").MessageHeader }) => {
      if (override && override.ids.length > 0) {
        const acctSet = new Set<string>();
        const fldSet = new Set<string>();
        if (override.msg) {
          acctSet.add(override.msg.account_id);
          fldSet.add(override.msg.folder_id);
        }
        for (const id of override.ids) {
          const m = mailbox.messages.find((x) => x.id === id);
          if (m) {
            acctSet.add(m.account_id);
            fldSet.add(m.folder_id);
          }
        }
        setMoveToTarget({
          ids: override.ids,
          accountIds: Array.from(acctSet),
          currentFolderId: fldSet.size === 1 ? Array.from(fldSet)[0] : null,
          allMatching: false,
          count: override.ids.length,
        });
        return;
      }

      if (activeTab?.kind === "message") {
        const d = mailbox.tabDetails[activeTab.messageId];
        if (!d) return;
        setMoveToTarget({
          ids: [d.header.id],
          accountIds: [d.header.account_id],
          currentFolderId: d.header.folder_id,
          allMatching: false,
          count: 1,
        });
        return;
      }

      if (mailbox.allMatchingSelected) {
        const accountIds =
          mailbox.searchScope === "all" && mailbox.isSearching
            ? mailbox.accounts.map((a) => a.id)
            : mailbox.specialView && !mailbox.isSearching
              ? mailbox.accounts.map((a) => a.id)
              : mailbox.activeAccountId
                ? [mailbox.activeAccountId]
                : mailbox.accounts.map((a) => a.id);
        setMoveToTarget({
          ids: [],
          accountIds,
          currentFolderId:
            !mailbox.specialView && (!mailbox.isSearching || mailbox.searchScope === "folder")
              ? mailbox.activeFolderId
              : null,
          allMatching: true,
          count: mailbox.totalMessages,
        });
        return;
      }

      if (mailbox.checkedIds.size > 0) {
        const ids = Array.from(mailbox.checkedIds);
        const acctSet = new Set<string>();
        const fldSet = new Set<string>();
        for (const id of ids) {
          const m = mailbox.messages.find((x) => x.id === id);
          if (m) {
            acctSet.add(m.account_id);
            fldSet.add(m.folder_id);
          }
        }
        if (acctSet.size === 0 && mailbox.activeAccountId) {
          acctSet.add(mailbox.activeAccountId);
        }
        setMoveToTarget({
          ids,
          accountIds: Array.from(acctSet),
          currentFolderId: fldSet.size === 1 ? Array.from(fldSet)[0] : null,
          allMatching: false,
          count: ids.length,
        });
        return;
      }

      const activeId = mailbox.selectedId ?? mailbox.detail?.header.id ?? null;
      if (!activeId) return;
      const idx = findRowIndex(mailbox.listItems, activeId);
      const ids = idx >= 0 ? [...mailbox.listItems[idx].ids] : [activeId];
      const msg =
        mailbox.messages.find((m) => m.id === activeId) ??
        mailbox.threads.find((th) => th.latest_message.id === activeId)?.latest_message ??
        mailbox.detail?.header ??
        null;
      setMoveToTarget({
        ids,
        accountIds: msg ? [msg.account_id] : mailbox.activeAccountId ? [mailbox.activeAccountId] : [],
        currentFolderId: msg?.folder_id ?? null,
        allMatching: false,
        count: ids.length,
      });
    },
    [activeTab, mailbox],
  );

  useShortcuts({
    activeTab,
    activeTabId,
    tabs,
    shortcutScheme: settings.shortcutScheme,
    conversationMode: settings.conversationMode,
    messages: mailbox.messages,
    threads: mailbox.threads,
    listItems: mailbox.listItems,
    selectedId: mailbox.selectedId,
    checkedIds: mailbox.checkedIds,
    allMatchingSelected: mailbox.allMatchingSelected,
    labels: mailbox.labels,
    detail: mailbox.detail,
    tabDetails: mailbox.tabDetails,
    hasModalOpen,
    onSelectTab: setActiveTabId,
    onRequestCloseTab: requestCloseTab,
    onOpenCompose: () => openComposeTab(),
    onOpenMessageTab: openMessageTab,
    onOpenSingletonTab: openSingletonTab,
    onOpenSettings: openSettingsTab,
    onToggleCmdk: () => setCmdkOpen((v) => !v),
    onDismissOverlays: () => {
      setCmdkOpen(false);
      setOverflowMenuOpen(false);
      setTabContextMenu(null);
      setMailContextMenu(null);
      setFolderContextMenu(null);
      setLabelContextMenu(null);
      setAccountContextMenu(null);
      setFolderNameModal(null);
      setFolderInfoTarget(null);
      setLabelRenameModal(null);
      setLabelDeleteTarget(null);
      setFolderDeleteTarget(null);
      setEmptyTrashTarget(null);
      setBulkLabelMenuOpen(false);
      setDirtyCloseTabId(null);
      setPermDeleteTarget(null);
      setRawSourceTarget(null);
    },
    onToggleLayout: settings.toggleLayout,
    onZoomFont: settings.zoomFont,
    onSyncActive: mailbox.handleSyncActive,
    onFocusSearch: () => {
      setActiveTabId("mail");
      setSearchFocusTrigger((n) => n + 1);
      window.setTimeout(() => searchInputRef.current?.focus(), 0);
    },
    onFindInMessage: () => setFindInMessageTrigger((n) => n + 1),
    onSelectMessage: (id) => selectMessageByUser(id),
    onMoveActiveByDelta: handleMoveActiveByDelta,
    onMoveActiveToEdge: handleMoveActiveToEdge,
    onSelectAllLoaded: handleSelectAllLoaded,
    onClearSelection: mailbox.clearSelection,
    onUndo: mailbox.handleUndo,
    onBulkQueryAction: mailbox.handleBulkQueryAction,
    onScrollToIndex: (idx) => scrollToIndexRef.current?.(idx),
    onReplyAction: handleReplyAction,
    onOpenMoveTo: () => openMoveToForSelection(),
    onMoveRole: mailbox.handleMoveRole,
    onRequestPermanentDelete: (ids, subject, allMatching) =>
      setPermDeleteTarget({
        ids,
        subject: allMatching
          ? translate(lang, "list.selectedAllMatching", { count: mailbox.totalMessages })
          : subject,
        allMatching,
      }),
    onToggleStar: mailbox.handleToggleStar,
    onToggleRead: mailbox.handleToggleRead,
    onSetCheckedIds: mailbox.setCheckedIds,
    onToggleBulkLabelMenu: () => setBulkLabelMenuOpen((v) => !v),
    onOpenSingleLabelMenu: () => setSingleLabelMenuTrigger((n) => n + 1),
    onOpenRawSource: (msg) => setRawSourceTarget({ id: msg.header.id, subject: msg.header.subject }),
  });

  // Silent one-shot startup update check (5s after mount) when enabled in real Tauri runtime
  useEffect(() => {
    if (!isTauriRuntime() || !settings.autoCheckUpdates || !mailbox.status || mailbox.status.demo_mode) {
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void api
        .checkForUpdate()
        .then((res) => {
          if (cancelled || !res.available || !res.version) return;
          setAvailableUpdate(res);
          toast(translate(lang, "app.updateFoundTitle", { version: res.version }), {
            description: translate(lang, "app.updateFoundDesc"),
            action: {
              label: translate(lang, "app.updateFoundAction"),
              onClick: () => openSettingsTab("storage_about"),
            },
          });
        })
        .catch(() => {});
    }, 5000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [lang, settings.autoCheckUpdates, mailbox.status?.demo_mode, openSettingsTab]);

  const currentCommandDetail =
    activeTab?.kind === "message" ? (mailbox.tabDetails[activeTab.messageId] ?? null) : mailbox.detail;

  const handleSetThemePref = useCallback(
    (nextPref: import("./types").ThemePreference, origin?: PointOrigin) => {
      const sysDark =
        typeof window !== "undefined" && typeof window.matchMedia === "function"
          ? window.matchMedia("(prefers-color-scheme: dark)").matches
          : false;
      const nextResolved = nextPref === "system" ? (sysDark ? "dark" : "light") : nextPref;
      if (nextResolved === settings.resolvedTheme) {
        settings.setThemePref(nextPref);
        return;
      }
      void runThemeReveal({
        origin,
        motionMode: settings.resolvedMotion,
        applyTheme: () => settings.setThemePref(nextPref),
      });
    },
    [settings],
  );

  const handleCycleTheme = useCallback(
    (origin?: PointOrigin) => {
      const nextPref =
        settings.themePref === "system"
          ? "light"
          : settings.themePref === "light"
            ? "dark"
            : "system";
      handleSetThemePref(nextPref, origin);
    },
    [settings.themePref, handleSetThemePref],
  );

  // C4: Directional tab switch animation without unmounting kept-alive Mail or Compose tabs
  useLayoutEffect(() => {
    const idx = tabs.findIndex((t) => t.id === activeTabId);
    const prevIdx = prevTabIdxRef.current;
    prevTabIdxRef.current = idx >= 0 ? idx : 0;
    if (skipNextTabSlideRef.current) {
      skipNextTabSlideRef.current = false;
      return;
    }
    if (idx < 0 || idx === prevIdx) return;
    const body = bodyRef.current;
    if (!body) return;
    const visibleChild = Array.from(body.children).find((node): node is HTMLElement => {
      if (!(node instanceof HTMLElement)) return false;
      return window.getComputedStyle(node).display !== "none";
    });
    if (visibleChild) {
      animateDirectionalPanel(visibleChild, "x", idx > prevIdx ? 1 : -1, settings.resolvedMotion);
    }
  }, [activeTabId, tabs, settings.resolvedMotion]);

  const canMoveCurrentSelection = Boolean(
    activeTab?.kind === "message"
      ? mailbox.tabDetails[activeTab.messageId]
      : mailbox.allMatchingSelected || mailbox.checkedIds.size > 0 || mailbox.selectedId || mailbox.detail,
  );

  const activeAccountObj = useMemo(
    () => mailbox.accounts.find((a) => a.id === mailbox.activeAccountId) ?? null,
    [mailbox.accounts, mailbox.activeAccountId],
  );
  const scopeFolderLabel = mailbox.activeFolder
    ? localizeFolderName(mailbox.activeFolder.role, mailbox.activeFolder.display_name, lang)
    : undefined;

  const routineSync = useMemo(
    () =>
      deriveRoutineSyncState({
        accounts: mailbox.accounts,
        activeAccountId: mailbox.activeAccountId,
        accountStatuses: mailbox.accountStatuses,
        syncingAccounts: mailbox.syncingAccounts,
        syncProgressByAccount: mailbox.syncProgressByAccount,
        lastSyncDone: mailbox.lastSyncDone,
        importProgress: mailbox.importProgress,
        updateProgress: mailbox.updateProgress,
        loadingMessages: mailbox.loadingMessages,
        loadingOlder,
        pendingImapOpsCount: pendingImapOps.length,
        failedOutboxCount: failedOutbox.length,
        mcpStatus: mailbox.status,
        lang,
      }),
    [
      mailbox.accounts,
      mailbox.activeAccountId,
      mailbox.accountStatuses,
      mailbox.syncingAccounts,
      mailbox.syncProgressByAccount,
      mailbox.lastSyncDone,
      mailbox.importProgress,
      mailbox.updateProgress,
      mailbox.loadingMessages,
      loadingOlder,
      pendingImapOps.length,
      failedOutbox.length,
      mailbox.status,
      lang,
    ],
  );
  const showSidebarSyncInline = activeTab.kind === "mail" && !railCollapsed;
  const titlebarShowsSync = !showSidebarSyncInline && Boolean(routineSync);
  const hasSyncError = useMemo(
    () =>
      mailbox.accounts.some((a) => {
        if (a.kind !== "imap") return false;
        const st = mailbox.accountStatuses[a.id];
        return Boolean(st && (st.state === "auth_error" || st.state === "error"));
      }),
    [mailbox.accounts, mailbox.accountStatuses],
  );
  const titlebarSyncTooltip = hasSyncError
    ? translate(lang, "statusBar.accountStatusTooltip")
    : titlebarShowsSync
      ? routineSync?.detail
      : undefined;

  return (
    <I18nProvider locale={lang}>
      <div className="rf-app">
      <Toaster
        position="bottom-right"
        offset={{ bottom: 84 }}
        theme={settings.resolvedTheme}
        richColors={false}
      />

      <TitleBar
        tabs={tabs}
        activeTabId={activeTabId}
        overflowMenuOpen={overflowMenuOpen}
        searchInput={mailbox.searchInput}
        searchInputRef={searchInputRef}
        searchFocusTrigger={searchFocusTrigger}
        activeFilterCount={countStructuredFilters(mailbox.parsedSearchDraft)}
        filterPopoverOpen={filterPopoverOpen}
        filterMoreInitiallyExpanded={filterMoreInitiallyExpanded}
        searchScope={mailbox.searchScope}
        activeAccountId={mailbox.activeAccountId}
        activeFolderId={mailbox.activeFolderId}
        accounts={mailbox.accounts}
        foldersByAccount={mailbox.foldersByAccount}
        labels={mailbox.labels}
        savedSearches={mailbox.savedSearches}
        status={mailbox.status}
        hasAccounts={mailbox.accounts.length > 0}
        demoteComposePrimary={activeTab.kind !== "mail"}
        syncing={titlebarShowsSync ? routineSync?.kind === "syncing" : !showSidebarSyncInline && mailbox.syncing}
        syncBusy={routineSync?.kind === "syncing" || mailbox.syncing}
        hasSyncError={hasSyncError}
        syncStatusTooltip={titlebarSyncTooltip}
        syncStatusAria={titlebarShowsSync ? routineSync?.detail : undefined}
        density={settings.density}
        layout={settings.layout}
        accent={settings.accent}
        themePref={settings.themePref}
        isMaximized={isMaximized}
        strokeW={settings.strokeW}
        onOpenCompose={() => openComposeTab()}
        onSelectTab={setActiveTabId}
        onRequestCloseTab={requestCloseTab}
        onOpenTabContextMenu={(tabId, x, y) => {
          setMailContextMenu(null);
          setFolderContextMenu(null);
          setOverflowMenuOpen(false);
          setBulkLabelMenuOpen(false);
          setTabContextMenu({ tabId, x, y });
        }}
        onToggleOverflowMenu={() => {
          setTabContextMenu(null);
          setMailContextMenu(null);
          setFolderContextMenu(null);
          setBulkLabelMenuOpen(false);
          setOverflowMenuOpen((v) => !v);
        }}
        onCloseOverflowMenu={() => setOverflowMenuOpen(false)}
        onSearchInputChange={mailbox.setSearchInput}
        onSearchCommit={mailbox.commitSearchNow}
        onSearchComposingChange={mailbox.setSearchComposing}
        onToggleFilterPopover={() => {
          setTabContextMenu(null);
          setMailContextMenu(null);
          setFolderContextMenu(null);
          setOverflowMenuOpen(false);
          setBulkLabelMenuOpen(false);
          setFilterPopoverOpen((v) => !v);
        }}
        onCloseFilterPopover={() => setFilterPopoverOpen(false)}
        onApplySearchFilters={(payload) => {
          mailbox.applySearchFromPanel(payload);
          setActiveTabId("mail");
        }}
        onSaveSearchPreset={mailbox.handleSaveSearchPreset}
        onRenameSearchPreset={mailbox.handleRenameSearchPreset}
        onDeleteSearchPreset={mailbox.handleDeleteSearchPreset}
        onOpenCmdk={() => setCmdkOpen(true)}
        onOpenMcpTab={() => openSingletonTab("mcp")}
        onSyncActive={() => void mailbox.handleSyncActive()}
        onOpenSyncStatus={() => openSingletonTab("accounts_archive", "accounts")}
        onToggleDensity={settings.toggleDensity}
        onToggleLayout={settings.toggleLayout}
        onToggleAccent={settings.toggleAccent}
        onCycleTheme={handleCycleTheme}
        onMinimize={handleMinimize}
        onToggleMax={handleToggleMax}
        onMaximizeMouseEnter={handleMaximizeMouseEnter}
        onMaximizeMouseLeave={handleMaximizeMouseLeave}
        onCloseWindow={handleClose}
      />

      {mailbox.status?.data_dir_conflict && !dataDirBannerDismissed && activeTab.kind !== "mcp" && (
        <div
          role="alert"
          data-testid="global-data-dir-conflict-banner"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            flexWrap: "wrap",
            gap: 8,
            padding: "6px 14px",
            borderBottom: "1px solid color-mix(in oklch, var(--status-warn) 42%, var(--edge))",
            background: "color-mix(in oklch, var(--status-warn) 10%, var(--surface-0))",
            color: "var(--ink-primary)",
            fontSize: 12,
          }}
        >
          <span style={{ flex: "1 1 260px", minWidth: 0, wordBreak: "break-all" }}>
            {translate(lang, "mcp.dataDirBannerText", {
              active: mailbox.status.data_dir_conflict.active_path,
              alternate: mailbox.status.data_dir_conflict.alternate_path,
            })}
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 24, fontSize: 11.5 }}
              onClick={() => openSingletonTab("mcp")}
            >
              {translate(lang, "mcp.dataDirBannerDetails")}
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 24, fontSize: 11.5 }}
              onClick={() => setDataDirBannerDismissed(true)}
            >
              {translate(lang, "common.close")}
            </button>
          </div>
        </div>
      )}

      {interruptedOutbox.length > 0 && (
        <InterruptedOutboxBanner
          items={interruptedOutbox}
          accounts={mailbox.accounts}
          onSendNow={async (outboxId) => {
            await handleRetryOutboxItem(outboxId);
            await mailbox.refreshMessages();
            await mailbox.refreshDraftCounts();
          }}
          onMoveToDraft={async (outboxId) => {
            await handleMoveOutboxToDraft(outboxId);
            await mailbox.refreshDraftCounts();
            await mailbox.refreshMessages();
          }}
        />
      )}

      {/* Main Body — Keep each Compose tab mounted with its own key to preserve isolated editor & undo stack */}
      <div ref={bodyRef} className={`rf-body${activeTab.kind !== "mail" ? " is-page-view" : ""}`}>
        <Suspense fallback={<div className="rf-empty-state" role="status" aria-live="polite" />}>
        {tabs
          .filter((t): t is Extract<WorkspaceTab, { kind: "compose" }> => t.kind === "compose")
          .map((ctab) => (
            <div
              key={ctab.id}
              style={{
                display: activeTab.id === ctab.id ? "flex" : "none",
                flex: 1,
                minHeight: 0,
                minWidth: 0,
              }}
            >
              <ComposeTab
                tabId={ctab.id}
                isActive={activeTab.id === ctab.id}
                data={ctab.compose}
                accounts={mailbox.accounts}
                signatures={mailbox.signatures}
                legacySignatures={mailbox.signaturesByAccount}
                confirmShortcutSend={settings.confirmShortcutSend}
                autoSaveSecs={settings.composeAutoSaveSecs}
                undoSendSecs={settings.undoSendSecs}
                blockTrackingPixels={settings.blockTrackingPixels}
                onChange={(updater, nextTitle) => {
                  setTabs((prev) =>
                    prev.map((t) =>
                      t.id === ctab.id && t.kind === "compose"
                        ? { ...t, title: nextTitle ?? t.title, compose: updater(t.compose) }
                        : t,
                    ),
                  );
                }}
                onSent={(tid) => {
                  forceCloseTab(tid);
                  void mailbox.refreshMessages();
                  void mailbox.refreshDraftCounts();
                  void refreshUnsyncedOps();
                }}
                onScheduled={(tid, sendAtTs) => {
                  forceCloseTab(tid);
                  void mailbox.refreshDraftCounts();
                  void refreshUnsyncedOps();
                  toast.success(
                    translate(lang, "schedule.scheduledToast", {
                      time: formatLocalDateTimeWithWeekday(sendAtTs, lang),
                    }),
                    {
                      action: {
                        label: translate(lang, "schedule.viewScheduledAction"),
                        onClick: () => {
                          setActiveTabId("mail");
                          setActiveSpecialQueue("scheduled");
                        },
                      },
                    },
                  );
                }}
                onMailto={(to, subject, extra) =>
                  openComposeTab({
                    to,
                    subject: subject ?? "",
                    cc: extra?.cc ?? "",
                    bcc: extra?.bcc ?? "",
                    textBody: extra?.body ?? "",
                    htmlBody: extra?.body
                      ? `<p>${escapeHtmlInline(extra.body).replace(/\r?\n/g, "<br/>")}</p>`
                      : undefined,
                  })
                }
                registerFlushSend={registerComposeFlushSend}
              />
            </div>
          ))}

        {activeTab.kind === "compose" ? null : activeTab.kind === "message" ? (
          <ReadingPane
            detail={mailbox.tabDetails[activeTab.messageId] ?? null}
            allLabels={mailbox.labels}
            trustedSenders={mailbox.trustedSenders}
            remoteImagePolicy={settings.remoteImagePolicy}
            onSetRemoteImagePolicy={settings.setRemoteImagePolicy}
            blockTrackingPixels={settings.blockTrackingPixels}
            accounts={mailbox.accounts}
            folders={mailbox.allFolders}
            resolvedTheme={settings.resolvedTheme}
            darkSafePaper={settings.darkSafePaper}
            onToggleDarkSafePaper={() => settings.setDarkSafePaper((v) => !v)}
            headerExpanded={settings.headerExpanded}
            onToggleHeaderExpanded={settings.toggleHeaderExpanded}
            fontSize={settings.fontSize}
            collapseQuotesDefault={settings.collapseQuotesDefault}
            confirmShortcutSend={settings.confirmShortcutSend}
            conversationMode={settings.conversationMode}
            highlightQuery={mailbox.debouncedQuery}
            isStandaloneTab
            paneLayout="right"
            labelMenuTrigger={singleLabelMenuTrigger}
            findTrigger={activeTab.kind === "message" ? findInMessageTrigger : 0}
            syncPolicy={
              mailbox.tabDetails[activeTab.messageId]
                ? (mailbox.syncPolicies[mailbox.tabDetails[activeTab.messageId].header.account_id] ?? null)
                : null
            }
            hydratingId={mailbox.hydratingId}
            hydrationError={mailbox.hydrationErrors[activeTab.messageId] ?? null}
            onHydrateMessage={mailbox.hydrateMessage}
            onEditRemoteDraft={handleEditRemoteDraft}
            onZoom={settings.zoomFont}
            onSelectMessage={(id) => {
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "message" ? { ...t, messageId: id } : t)),
              );
            }}
            onViewSource={(msg) => setRawSourceTarget({ id: msg.header.id, subject: msg.header.subject })}
            onReply={handleReplyAction}
            onReplyToAddress={(msg, addr) => handleReplyAction("reply", msg, addr)}
            onMailto={(to, subject, extra) =>
              openComposeTab({
                to,
                subject: subject ?? "",
                cc: extra?.cc ?? "",
                bcc: extra?.bcc ?? "",
                textBody: extra?.body ?? "",
                htmlBody: extra?.body ? `<p>${escapeHtmlInline(extra.body).replace(/\r?\n/g, "<br/>")}</p>` : undefined,
              })
            }
            onSearchAddress={searchAddressGlobal}
            onOpenContacts={openContactsWithQuery}
            onQuickSend={mailbox.handleQuickSend}
            onPopOutQuickReply={handlePopOutQuickReply}
            signatures={mailbox.signatures}
            legacySignaturesByAccount={mailbox.signaturesByAccount}
            onOpenSignaturesSettings={() => openSettingsTab("signatures")}
            onTrustSender={mailbox.handleTrustSender}
            onUntrustSender={mailbox.handleUntrustSender}
            onRejectSender={mailbox.handleRejectSender}
            onSelectFolder={jumpToFolder}
            onToggleStar={(id, starred) => void mailbox.handleToggleStar(id, starred)}
            onToggleRead={(id, read) => void mailbox.handleToggleRead(id, read)}
            onToggleLabel={(mid, lbl, attach) => mailbox.handleToggleLabel([mid], lbl, attach)}
            onClickLabelFilter={jumpToLabelFilter}
            onMoveRole={(id, role) => {
              void mailbox.handleMoveRole([id], role);
              forceCloseTab(activeTab.id);
            }}
          />
        ) : activeTab.kind === "filters_labels" ? (
          <FiltersAndLabelsTab
            accounts={mailbox.accounts}
            folders={mailbox.allFolders}
            labels={mailbox.labels}
            initialFilterActionLabel={initialFilterActionLabel}
            onDataChanged={() => {
              void mailbox.refreshShellAndAccounts();
              void mailbox.refreshMessages();
            }}
            onJumpToLabel={jumpToLabelFilter}
          />
        ) : activeTab.kind === "accounts_archive" ? (
          <AccountsAndArchiveTab
            section={activeTab.section}
            accounts={mailbox.accounts}
            folders={mailbox.allFolders}
            signatures={mailbox.signaturesByAccount}
            namedSignatures={mailbox.signatures}
            syncPolicies={mailbox.syncPolicies}
            onChangeSection={(sec) =>
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "accounts_archive" ? { ...t, section: sec } : t)),
              )
            }
            onOpenSignatureSettings={(opts) => openSettingsTab("signatures", opts)}
            onDataChanged={() => {
              void mailbox.refreshShellAndAccounts();
              void mailbox.refreshMessages();
            }}
            onSignatureSaved={() => void mailbox.refreshShellAndAccounts()}
            onPolicySaved={() => void mailbox.refreshSyncPolicies()}
          />
        ) : activeTab.kind === "contacts" ? (
          <ContactsTab
            initialSearch={activeTab.initialSearch}
            onComposeTo={(to) => openComposeTab({ to })}
          />
        ) : activeTab.kind === "attachments" ? (
          <AttachmentsTab
            accounts={mailbox.accounts}
            onLocateMessage={(item) => {
              mailbox.setSpecialView(null);
              mailbox.setSearchInput("");
              mailbox.pendingSelectIdRef.current = item.message_id;
              mailbox.setActiveAccountId(item.account_id);
              mailbox.setActiveFolderId(item.folder_id);
              mailbox.setSelectedId(item.message_id);
              setActiveTabId("mail");
            }}
          />
        ) : activeTab.kind === "mcp" ? (
          <McpTab
            onPolicySaved={() => void mailbox.refreshShellAndAccounts()}
            onDirtyChange={(dirty) => {
              setTabs((prev) =>
                prev.map((tab) =>
                  tab.kind === "mcp" && Boolean(tab.dirty) !== dirty ? { ...tab, dirty } : tab,
                ),
              );
            }}
          />
        ) : activeTab.kind === "settings" ? (
          <SettingsTab
            section={activeTab.section}
            status={mailbox.status}
            accounts={mailbox.accounts}
            folders={mailbox.allFolders}
            hiddenFolderIds={settings.hiddenFolderIds}
            signatures={mailbox.signatures}
            signatureFocusTarget={signatureFocusTarget}
            labels={mailbox.labels}
            trustedSenders={mailbox.trustedSenders}
            remoteImagePolicy={settings.remoteImagePolicy}
            blockTrackingPixels={settings.blockTrackingPixels}
            strokeW={settings.strokeW}
            languagePref={settings.languagePref}
            themePref={settings.themePref}
            motionPref={settings.motionPref}
            accent={settings.accent}
            density={settings.density}
            layout={settings.layout}
            shortcutScheme={settings.shortcutScheme}
            fontSize={settings.fontSize}
            collapseQuotesDefault={settings.collapseQuotesDefault}
            markReadDelayMs={settings.markReadDelayMs}
            confirmShortcutSend={settings.confirmShortcutSend}
            composeAutoSaveSecs={settings.composeAutoSaveSecs}
            undoSendSecs={settings.undoSendSecs}
            closeToTray={settings.closeToTray}
            desktopNotifications={settings.desktopNotifications}
            taskbarBadgeMode={settings.taskbarBadgeMode}
            autoCheckUpdates={settings.autoCheckUpdates}
            defaultSendAccountId={settings.defaultSendAccountId}
            hasDirtyComposeTabs={tabs.some((t) => t.kind === "compose" && t.compose.dirty)}
            initialUpdateInfo={availableUpdate}
            updateCheckTrigger={updateCheckTrigger}
            onChangeSection={(sec) =>
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "settings" ? { ...t, section: sec } : t)),
              )
            }
            onSetLanguagePref={settings.setLanguagePref}
            onSetRemoteImagePolicy={settings.setRemoteImagePolicy}
            onSetBlockTrackingPixels={settings.setBlockTrackingPixels}
            onSetThemePref={handleSetThemePref}
            onSetMotionPref={settings.setMotionPref}
            onSetAccent={settings.setAccent}
            onSetDensity={settings.setDensity}
            onSetLayout={settings.setLayout}
            onSetShortcutScheme={settings.setShortcutScheme}
            onSetFontSize={settings.setFontSize}
            onSetCollapseQuotesDefault={settings.setCollapseQuotesDefault}
            onSetMarkReadDelayMs={settings.setMarkReadDelayMs}
            onSetConfirmShortcutSend={settings.setConfirmShortcutSend}
            onSetComposeAutoSaveSecs={settings.setComposeAutoSaveSecs}
            onSetUndoSendSecs={settings.setUndoSendSecs}
            onSetCloseToTray={settings.setCloseToTray}
            onSetDesktopNotifications={settings.setDesktopNotifications}
            onSetTaskbarBadgeMode={settings.setTaskbarBadgeMode}
            onSetAutoCheckUpdates={settings.setAutoCheckUpdates}
            onSetDefaultSendAccountId={settings.setDefaultSendAccountId}
            onUnhideFolder={settings.unhideFolder}
            onRestoreAllHiddenFolders={settings.restoreAllHiddenFolders}
            onResetPreferences={settings.resetPreferences}
            onRefreshSignatures={mailbox.refreshSignatures}
            onTrustSender={mailbox.handleTrustSender}
            onUntrustSender={mailbox.handleUntrustSender}
            onRebuildIndex={mailbox.handleRebuildIndex}
            onJumpToWorkspaceTab={openSingletonTab}
          />
        ) : null}

        {/* Pinned Main Mail Tab — kept mounted to preserve scroll position, expanded threads, and split state */}
        <div
          style={{
            display: activeTab.kind === "mail" ? "flex" : "none",
            flex: 1,
            minHeight: 0,
            minWidth: 0,
            overflow: "hidden",
          }}
        >
            <Sidebar
              railCollapsed={railCollapsed}
              railWidth={settings.railWidth}
              specialView={mailbox.specialView}
              activeSpecialQueue={activeSpecialQueue}
              scheduledCount={userScheduledOutbox.length}
              dueFollowupCount={dueFollowupCount}
              activeFollowupCount={followupReminders.length}
              onSelectSpecialQueue={(q) => {
                setActiveTabId("mail");
                setActiveSpecialQueue(q);
                void refreshUnsyncedOps();
              }}
              activeFolderId={mailbox.activeFolderId}
              suppressFolderHighlight={mailbox.isSearching && mailbox.searchScope !== "folder"}
              activeTabKind="mail"
              activeAccountsSection={undefined}
              settingsActive={false}
              accounts={mailbox.accounts}
              accountOrder={settings.accountOrder}
              accountColors={settings.accountColors}
              accountStatuses={mailbox.accountStatuses}
              syncingAccounts={mailbox.syncingAccounts}
              foldersByAccount={mailbox.foldersByAccount}
              divergencesByFolder={mailbox.divergencesByFolder}
              hiddenFolderIds={settings.hiddenFolderIds}
              draftCountsByAccount={mailbox.draftCountsByAccount}
              folderSortMode={settings.folderSortMode}
              folderManualOrders={settings.folderManualOrders}
              collapsedAccounts={settings.collapsedAccounts}
              collapsedParents={settings.collapsedParents}
              viewsCollapsed={settings.viewsCollapsed}
              labelsCollapsed={settings.labelsCollapsed}
              footerExpanded={settings.footerExpanded}
              labels={mailbox.labels}
              labelOrder={settings.labelOrder}
              pinnedItems={settings.pinnedItems}
              shortcutScheme={settings.shortcutScheme}
              strokeW={settings.strokeW}
              draggingPayload={draggingPayload}
              mcpStatus={mailbox.status}
              mcpActive={activeTab.kind === "mcp"}
              onOpenMcpTab={() => openSingletonTab("mcp")}
              routineSync={showSidebarSyncInline ? routineSync : null}
              onOpenSyncStatus={() => openSingletonTab("accounts_archive", "accounts")}
              onToggleCollapse={() => setRailCollapsed((v) => !v)}
              onChangeRailWidth={settings.setRailWidth}
              onToggleViewsCollapsed={() => settings.setViewsCollapsed((v) => !v)}
              onToggleLabelsCollapsed={() => settings.setLabelsCollapsed((v) => !v)}
              onToggleFooterExpanded={() => settings.setFooterExpanded((v) => !v)}
              onToggleAccountCollapsed={settings.toggleAccountCollapsed}
              onToggleParentCollapsed={settings.toggleParentCollapsed}
              onSelectSpecialView={(view) => {
                setActiveSpecialQueue(null);
                mailbox.setSearchInput("");
                mailbox.setSpecialView(view);
                mailbox.setActiveFolderId(null);
              }}
              onSelectFolder={(accountId, folderId) => {
                setActiveSpecialQueue(null);
                mailbox.setSearchInput("");
                mailbox.setSpecialView(null);
                mailbox.setActiveAccountId(accountId);
                mailbox.setActiveFolderId(folderId);
              }}
              onJumpToLabel={jumpToLabelFilter}
              onOpenSingletonTab={openSingletonTab}
              onOpenSettings={openSettingsTab}
              onOpenFolderContextMenu={(account, folder, x, y) => {
                setTabContextMenu(null);
                setMailContextMenu(null);
                setLabelContextMenu(null);
                setAccountContextMenu(null);
                setOverflowMenuOpen(false);
                setBulkLabelMenuOpen(false);
                setFolderContextMenu({ account, folder, x, y });
              }}
              onOpenAccountContextMenu={(account, x, y) => {
                setTabContextMenu(null);
                setMailContextMenu(null);
                setFolderContextMenu(null);
                setLabelContextMenu(null);
                setOverflowMenuOpen(false);
                setBulkLabelMenuOpen(false);
                setAccountContextMenu({ account, x, y });
              }}
              onOpenLabelContextMenu={(label, x, y) => {
                setTabContextMenu(null);
                setMailContextMenu(null);
                setFolderContextMenu(null);
                setAccountContextMenu(null);
                setOverflowMenuOpen(false);
                setBulkLabelMenuOpen(false);
                setLabelContextMenu({ label, x, y });
              }}
              onRequestCreateFolder={(accountId, parentFolder) =>
                setFolderNameModal({
                  mode: "create",
                  accountId,
                  parentFolder: parentFolder ?? null,
                  value: "",
                })
              }
              onSyncAccount={(accountId) => void mailbox.handleSyncAccount(accountId)}
              onDropMessagesToFolder={(ids, targetFolderId) => {
                setDraggingPayload(null);
                void mailbox.handleMoveToFolder(ids, targetFolderId);
              }}
              onChangeFolderSortMode={settings.setFolderSortMode}
              onReorderAccountFolders={settings.setAccountFolderOrder}
              onResetAccountFolderOrder={settings.resetFolderOrder}
              onReorderLabels={settings.setLabelOrder}
              onTogglePinItem={settings.togglePinItem}
            />

            {activeSpecialQueue === "scheduled" ? (
              <ScheduledQueuePanel
                items={userScheduledOutbox}
                accounts={mailbox.accounts}
                onSendNow={async (outboxId) => {
                  try {
                    await api.sendScheduledOutboxNow(outboxId);
                    toast.success(translate(lang, "compose.sent"));
                  } catch (err) {
                    toast.error(String(err));
                  }
                  await refreshUnsyncedOps();
                  await mailbox.refreshMessages();
                }}
                onReschedule={async (outboxId, newSendAtTs) => {
                  try {
                    await api.rescheduleOutboxMessage(outboxId, newSendAtTs);
                    toast.success(
                      translate(lang, "schedule.rescheduledToast", {
                        time: formatLocalDateTimeWithWeekday(newSendAtTs, lang),
                      }),
                    );
                    await refreshUnsyncedOps();
                  } catch (err) {
                    toast.error(String(err));
                  }
                }}
                onMoveToDraft={async (outboxId, openInCompose) => {
                  try {
                    const draft = await api.moveOutboxToDraft(outboxId);
                    toast.info(translate(lang, "outbox.interruptedMovedToDraftToast"));
                    await refreshUnsyncedOps();
                    await mailbox.refreshDraftCounts();
                    if (openInCompose) {
                      openDraftInCompose(draft);
                    }
                  } catch (err) {
                    toast.error(String(err));
                    await refreshUnsyncedOps();
                  }
                }}
                onDiscard={async (outboxId) => {
                  try {
                    await api.cancelScheduledSend(outboxId);
                    await api.discardOutboxMessage(outboxId);
                    toast.info(translate(lang, "schedule.discardedToast"));
                    await refreshUnsyncedOps();
                  } catch (err) {
                    toast.error(String(err));
                  }
                }}
                onRetryFailed={async (outboxId) => {
                  await handleRetryOutboxItem(outboxId);
                  await mailbox.refreshMessages();
                }}
              />
            ) : activeSpecialQueue === "followups" ? (
              <FollowupsQueuePanel
                items={followupReminders}
                accounts={mailbox.accounts}
                onOpenOriginal={async (item) => {
                  try {
                    const loc = await api.resolveFollowupLocation(item.id);
                    if (!loc) {
                      toast.info(translate(lang, "followup.originalNotFoundToast"));
                      return;
                    }
                    setActiveSpecialQueue(null);
                    jumpToMessageTarget(loc);
                  } catch (err) {
                    toast.error(String(err));
                  }
                }}
                onComposeFollowup={(item) => {
                  const subj = item.subject.trim();
                  const reSubj =
                    subj.toLowerCase().startsWith("re:") || subj.startsWith("回复:")
                      ? subj
                      : isZh
                        ? `跟进：${subj || translate(lang, "common.noSubject")}`
                        : `Follow up: ${subj || translate(lang, "common.noSubject")}`;
                  openComposeTab({
                    accountId: item.account_id,
                    to: item.to_addrs,
                    subject: reSubj,
                    inReplyTo: item.rfc_message_id,
                    references: [item.rfc_message_id],
                    composeKind: "reply",
                  });
                }}
                onSnooze={async (id, newRemindAt) => {
                  try {
                    await api.snoozeFollowupReminder(id, newRemindAt);
                    toast.success(
                      translate(lang, "followup.snoozedToast", {
                        time: formatLocalDateTimeWithWeekday(newRemindAt, lang),
                      }),
                    );
                    await refreshUnsyncedOps();
                  } catch (err) {
                    toast.error(String(err));
                  }
                }}
                onMarkDone={async (id) => {
                  try {
                    await api.markFollowupDone(id);
                    toast.success(translate(lang, "followup.markedDoneToast"));
                    await refreshUnsyncedOps();
                  } catch (err) {
                    toast.error(String(err));
                  }
                }}
                onCancel={async (id) => {
                  try {
                    await api.cancelFollowupReminder(id);
                    toast.info(translate(lang, "followup.cancelledToast"));
                    await refreshUnsyncedOps();
                  } catch (err) {
                    toast.error(String(err));
                  }
                }}
                onSyncAccount={async (accountId) => {
                  await mailbox.handleSyncAccount(accountId);
                  await api.checkScheduledAndFollowupsNow().catch(() => {});
                  await refreshUnsyncedOps();
                }}
                onCheckNow={async () => {
                  await api.checkScheduledAndFollowupsNow().catch(() => {});
                  await refreshUnsyncedOps();
                }}
              />
            ) : (
            <Group
              key={`${settings.layout}-${mailbox.accounts.length === 0 && !mailbox.isSearching ? "welcome" : "split"}`}
              orientation={settings.layout === "right" ? "horizontal" : "vertical"}
              className="rf-split-root"
              onLayoutChanged={(layoutMap) => {
                const pct = layoutMap["mail-list"];
                if (typeof pct === "number") {
                  if (settings.layout === "right") {
                    settings.setSplitRatioRight(pct);
                  } else {
                    settings.setSplitRatioBottom(pct);
                  }
                }
              }}
            >
              {(mailbox.accounts.length > 0 || mailbox.isSearching) && (
              <>
              <Panel
                id="mail-list"
                defaultSize={`${settings.layout === "right" ? settings.splitRatioRight : settings.splitRatioBottom}%`}
                minSize="22%"
                maxSize="65%"
              >
                <MailList
                  viewKey={mailbox.viewKey}
                  loadedViewKey={mailbox.loadedViewKey}
                  motionMode={settings.resolvedMotion}
                  listMotionIntent={mailbox.listMotionIntent}
                  hasActiveFilter={Boolean(
                    mailbox.debouncedQuery.trim() ||
                      (mailbox.specialView && mailbox.specialView !== "unified_inbox"),
                  )}
                  hasAccounts={mailbox.accounts.length > 0}
                  onClearFilters={() => {
                    mailbox.setSearchInput("");
                    mailbox.setSpecialView(null);
                  }}
                  activeFolderLabel={activeFolderLabel}
                  isInboxView={Boolean(
                    mailbox.specialView === "unified_inbox" ||
                      mailbox.activeFolder?.role === "inbox",
                  )}
                  isDraftsView={mailbox.isDraftsView}
                  density={settings.density}
                  conversationMode={settings.conversationMode}
                  mailSort={settings.mailSort}
                  searchInput={mailbox.searchInput}
                  searchQuery={mailbox.debouncedQuery}
                  searchScope={mailbox.searchScope}
                  searchComposing={mailbox.searchComposing}
                  searchCommitted={mailbox.searchCommitted}
                  searchWarnings={mailbox.searchWarnings}
                  parsedSearchDraft={mailbox.parsedSearchDraft}
                  matchContexts={mailbox.matchContexts}
                  threadMatchContexts={mailbox.threadMatchContexts}
                  localCoverage={mailbox.localCoverage}
                  canScopeFolder={Boolean(mailbox.activeFolderId)}
                  canScopeAccount={Boolean(mailbox.activeAccountId)}
                  scopeFolderLabel={scopeFolderLabel}
                  scopeAccountLabel={activeAccountObj?.display_name}
                  onChangeSearchScope={mailbox.setSearchScope}
                  onApplyFilterDraft={mailbox.applyFilterDraft}
                  onOpenMoveTo={() => openMoveToForSelection()}
                  messages={mailbox.messages}
                  threads={mailbox.threads}
                  totalMessages={mailbox.totalMessages}
                  hasMoreMessages={mailbox.hasMoreMessages}
                  loadingMessages={mailbox.loadingMessages}
                  messagesError={mailbox.messagesError}
                  loadingMore={mailbox.loadingMore}
                  loadMoreFailed={mailbox.loadMoreFailed}
                  canLoadOlder={Boolean(
                    !mailbox.specialView &&
                      !mailbox.debouncedQuery.trim() &&
                      mailbox.activeFolder &&
                      mailbox.accounts.find((a) => a.id === mailbox.activeFolder?.account_id)?.kind === "imap" &&
                      (mailbox.syncPolicies[mailbox.activeFolder.account_id]?.time_window ?? "all") !== "all",
                  )}
                  loadingOlder={loadingOlder}
                  drafts={mailbox.drafts}
                  labels={mailbox.labels}
                  labelsByMsg={mailbox.labelsByMsg}
                  selectedId={mailbox.selectedId}
                  checkedIds={mailbox.checkedIds}
                  allMatchingSelected={mailbox.allMatchingSelected}
                  listItems={mailbox.listItems}
                  bulkLabelMenuOpen={bulkLabelMenuOpen}
                  scrollToIndexRef={scrollToIndexRef}
                  onToggleConversationMode={settings.toggleConversationMode}
                  onSetMailSort={settings.setMailSort}
                  onToggleOperatorChip={mailbox.toggleOperatorChip}
                  onToggleBulkLabelMenu={() => {
                    setTabContextMenu(null);
                    setMailContextMenu(null);
                    setFolderContextMenu(null);
                    setOverflowMenuOpen(false);
                    setBulkLabelMenuOpen((v) => !v);
                  }}
                  onCloseBulkLabelMenu={() => setBulkLabelMenuOpen(false)}
                  onToggleLabel={mailbox.handleToggleLabel}
                  onMoveRole={mailbox.handleMoveRole}
                  onBulkSetFlags={mailbox.handleBulkSetFlags}
                  onBulkQueryAction={mailbox.handleBulkQueryAction}
                  onClearChecked={mailbox.clearSelection}
                  onSetCheckedIds={mailbox.setCheckedIds}
                  onToggleCheck={mailbox.toggleCheck}
                  onSelectRow={handleSelectRow}
                  onToggleRowSelection={handleToggleRowSelection}
                  onRangeSelectRow={handleRangeSelectRow}
                  onMoveActiveByDelta={handleMoveActiveByDelta}
                  onMoveActiveToEdge={handleMoveActiveToEdge}
                  onSelectAllLoaded={handleSelectAllLoaded}
                  onSelectAllMatching={handleSelectAllMatching}
                  onSelectMessage={(m) => selectMessageByUser(m.id, m.is_read)}
                  onOpenMessageTab={openMessageTab}
                  onOpenMailContextMenu={(msg, x, y, threadIds) => {
                    setTabContextMenu(null);
                    setFolderContextMenu(null);
                    setOverflowMenuOpen(false);
                    setBulkLabelMenuOpen(false);
                    mailbox.setSelectedId(msg.id);
                    setMailContextMenu({ msg, x, y, threadIds });
                  }}
                  onToggleStar={mailbox.handleToggleStar}
                  onOpenCompose={openComposeTab}
                  onOpenDraft={openDraftInCompose}
                  onOpenSingletonTab={openSingletonTab}
                  onDeleteDraft={mailbox.handleDeleteDraft}
                  onDragStartMessages={setDraggingPayload}
                  onDragEndMessages={() => setDraggingPayload(null)}
                  onLoadMore={mailbox.loadMoreMessages}
                  onLoadOlder={
                    mailbox.activeFolder
                      ? async () => {
                          const fld = mailbox.activeFolder;
                          if (!fld) return;
                          setLoadingOlder(true);
                          try {
                            await mailbox.loadOlderInFolder(fld.account_id, fld.id);
                          } finally {
                            setLoadingOlder(false);
                          }
                        }
                      : undefined
                  }
                  onRetryMessages={mailbox.refreshMessages}
                  activeFolderDivergence={
                    !mailbox.specialView && !mailbox.isSearching && mailbox.activeFolderId
                      ? (mailbox.divergencesByFolder[mailbox.activeFolderId] ?? null)
                      : null
                  }
                  onDivergenceResolved={() => {
                    void mailbox.refreshShellAndAccounts();
                    void mailbox.refreshMessages({ background: true });
                  }}
                  initialMergeConfirmOpen={
                    !isTauriRuntime() && getPreviewQueryParam("divergence") === "merge"
                  }
                />
              </Panel>

              <Separator className={settings.layout === "right" ? "rf-resize-handle-v" : "rf-resize-handle-h"} />
              </>
              )}

              <Panel minSize="30%">
                <ReadingPane
                  detail={mailbox.detail}
                  loading={mailbox.loadingDetail}
                  error={mailbox.detailError}
                  allLabels={mailbox.labels}
                  trustedSenders={mailbox.trustedSenders}
                  remoteImagePolicy={settings.remoteImagePolicy}
                  onSetRemoteImagePolicy={settings.setRemoteImagePolicy}
                  blockTrackingPixels={settings.blockTrackingPixels}
                  accounts={mailbox.accounts}
                  folders={mailbox.allFolders}
                  resolvedTheme={settings.resolvedTheme}
                  darkSafePaper={settings.darkSafePaper}
                  onToggleDarkSafePaper={() => settings.setDarkSafePaper((v) => !v)}
                  headerExpanded={settings.headerExpanded}
                  onToggleHeaderExpanded={settings.toggleHeaderExpanded}
                  fontSize={settings.fontSize}
                  collapseQuotesDefault={settings.collapseQuotesDefault}
                  confirmShortcutSend={settings.confirmShortcutSend}
                  conversationMode={settings.conversationMode}
                  highlightQuery={mailbox.debouncedQuery}
                  paneLayout={settings.layout}
                  labelMenuTrigger={singleLabelMenuTrigger}
                  findTrigger={activeTab.kind === "mail" ? findInMessageTrigger : 0}
                  syncPolicy={
                    mailbox.detail
                      ? (mailbox.syncPolicies[mailbox.detail.header.account_id] ?? null)
                      : null
                  }
                  hydratingId={mailbox.hydratingId}
                  hydrationError={
                    mailbox.detail ? (mailbox.hydrationErrors[mailbox.detail.header.id] ?? null) : null
                  }
                  onHydrateMessage={mailbox.hydrateMessage}
                  onRetryDetail={mailbox.reloadDetail}
                  onEditRemoteDraft={handleEditRemoteDraft}
                  onZoom={settings.zoomFont}
                  onSelectMessage={(id, isReadHint) => selectMessageByUser(id, isReadHint)}
                  onOpenInTab={openMessageTab}
                  onViewSource={(msg) => setRawSourceTarget({ id: msg.header.id, subject: msg.header.subject })}
                  onReply={handleReplyAction}
                  onReplyToAddress={(msg, addr) => handleReplyAction("reply", msg, addr)}
                  onMailto={(to, subject, extra) =>
                    openComposeTab({
                      to,
                      subject: subject ?? "",
                      cc: extra?.cc ?? "",
                      bcc: extra?.bcc ?? "",
                      textBody: extra?.body ?? "",
                      htmlBody: extra?.body ? `<p>${escapeHtmlInline(extra.body).replace(/\r?\n/g, "<br/>")}</p>` : undefined,
                    })
                  }
                  onSearchAddress={searchAddressGlobal}
                  onOpenContacts={openContactsWithQuery}
                  onQuickSend={mailbox.handleQuickSend}
                  onPopOutQuickReply={handlePopOutQuickReply}
                  signatures={mailbox.signatures}
                  legacySignaturesByAccount={mailbox.signaturesByAccount}
                  onOpenSignaturesSettings={() => openSettingsTab("signatures")}
                  onTrustSender={mailbox.handleTrustSender}
                  onUntrustSender={mailbox.handleUntrustSender}
                  onRejectSender={mailbox.handleRejectSender}
                  onSelectFolder={jumpToFolder}
                  onToggleStar={(id, starred) => void mailbox.handleToggleStar(id, starred)}
                  onToggleRead={(id, read) => void mailbox.handleToggleRead(id, read)}
                  onToggleLabel={(mid, lbl, attach) => mailbox.handleToggleLabel([mid], lbl, attach)}
                  onClickLabelFilter={jumpToLabelFilter}
                  onMoveRole={(id, role) => void mailbox.handleMoveRole([id], role)}
                  multiSelectCount={mailbox.checkedIds.size}
                  allMatchingSelected={mailbox.allMatchingSelected}
                  totalMatchingCount={mailbox.totalMessages}
                  loadedSelectCount={countLoadedIds(mailbox.listItems)}
                  onSelectAllMatching={handleSelectAllMatching}
                  onClearMultiSelection={mailbox.clearSelection}
                  onBulkMarkRead={(isRead) => {
                    if (mailbox.allMatchingSelected) {
                      void mailbox.handleBulkQueryAction(isRead ? "mark_read" : "mark_unread");
                    } else {
                      void mailbox.handleBulkSetFlags(Array.from(mailbox.checkedIds), isRead, undefined);
                    }
                  }}
                  onBulkStar={(isStarred) => {
                    if (mailbox.allMatchingSelected) {
                      void mailbox.handleBulkQueryAction(isStarred ? "star" : "unstar");
                    } else {
                      void mailbox.handleBulkSetFlags(Array.from(mailbox.checkedIds), undefined, isStarred);
                    }
                  }}
                  onBulkMoveRole={(role) => {
                    if (mailbox.allMatchingSelected) {
                      void mailbox.handleBulkQueryAction(role);
                    } else {
                      void mailbox.handleMoveRole(Array.from(mailbox.checkedIds), role);
                    }
                  }}
                  onBulkMoveToFolder={() => openMoveToForSelection()}
                  onBulkApplyLabel={(labelName) => {
                    if (mailbox.allMatchingSelected) {
                      void mailbox.handleBulkQueryAction("add_label", labelName);
                    } else {
                      void mailbox.handleToggleLabel(Array.from(mailbox.checkedIds), labelName, true);
                    }
                  }}
                  onOpenAddAccount={() => openSingletonTab("accounts_archive", "accounts")}
                  onOpenImportArchive={() => openSingletonTab("accounts_archive", "archive")}
                />
              </Panel>
            </Group>
            )}
        </div>
        </Suspense>
      </div>

      <StatusBar
        demoMode={Boolean(mailbox.status?.demo_mode)}
        accounts={mailbox.accounts}
        activeAccountId={mailbox.activeAccountId}
        activeFolder={mailbox.activeFolder}
        accountStatuses={mailbox.accountStatuses}
        syncingAccounts={mailbox.syncingAccounts}
        syncProgressByAccount={mailbox.syncProgressByAccount}
        lastSyncDone={mailbox.lastSyncDone}
        importProgress={mailbox.importProgress}
        updateProgress={mailbox.updateProgress}
        loadingMessages={mailbox.loadingMessages}
        loadingOlder={loadingOlder}
        isMailTab={activeTab.kind === "mail"}
        isDraftsView={mailbox.isDraftsView}
        showFolderUnread={!mailbox.specialView && !mailbox.debouncedQuery.trim() && !mailbox.isDraftsView}
        totalMessages={mailbox.totalMessages}
        checkedCount={mailbox.allMatchingSelected ? mailbox.totalMessages : mailbox.checkedIds.size}
        strokeW={settings.strokeW}
        pendingImapOps={pendingImapOps}
        failedOutbox={failedOutbox}
        mcpStatus={mailbox.status}
        mcpActive={activeTab.kind === "mcp"}
        autoHideWhenIdle
        onOpenMcpTab={() => openSingletonTab("mcp")}
        onRefreshUnsynced={refreshUnsyncedOps}
        onRetryPendingOps={handleRetryPendingOps}
        onDiscardPendingOps={handleDiscardPendingOps}
        onRetryOutboxItem={handleRetryOutboxItem}
        onDiscardOutboxItem={handleDiscardOutboxItem}
        onOpenAccounts={() => openSingletonTab("accounts_archive", "accounts")}
      />

      <WorkspaceContextMenus
        tabContextMenu={tabContextMenu}
        mailContextMenu={mailContextMenu}
        folderContextMenu={folderContextMenu}
        labelContextMenu={labelContextMenu}
        accountContextMenu={accountContextMenu}
        checkedIds={mailbox.checkedIds}
        labels={mailbox.labels}
        labelsByMsg={mailbox.labelsByMsg}
        activeFolderRole={mailbox.activeFolder?.role}
        onDismissTabMenu={() => setTabContextMenu(null)}
        onDismissMailMenu={() => setMailContextMenu(null)}
        onDismissFolderMenu={() => setFolderContextMenu(null)}
        onDismissLabelMenu={() => setLabelContextMenu(null)}
        onDismissAccountMenu={() => setAccountContextMenu(null)}
        onRequestCloseTab={requestCloseTab}
        onCloseOtherTabs={closeOtherTabs}
        onCloseTabsToRight={closeTabsToRight}
        onOpenMessageTab={openMessageTab}
        onReplyMessage={(mode, msg) => {
          void api
            .getMessageDetail(msg.id)
            .then((d) => {
              if (d) handleReplyAction(mode, d);
            })
            .catch((err) => toast.error(String(err)));
        }}
        onViewRawSource={setRawSourceTarget}
        onToggleRead={mailbox.handleToggleRead}
        onToggleStar={mailbox.handleToggleStar}
        onToggleLabel={mailbox.handleToggleLabel}
        onOpenMoveTo={(ids, msg) => openMoveToForSelection({ ids, msg })}
        onMoveRole={mailbox.handleMoveRole}
        onRejectSender={mailbox.handleRejectSender}
        onRequestUnsubscribe={setUnsubConfirmTarget}
        onRequestPermDelete={setPermDeleteTarget}
        onOpenFolderNameModal={setFolderNameModal}
        onMarkFolderAllRead={mailbox.handleMarkFolderAllRead}
        onRequestDeleteFolder={setFolderDeleteTarget}
        onRequestEmptyTrash={setEmptyTrashTarget}
        folderHasChildren={Boolean(folderMenuNode?.hasChildren)}
        isFolderPinned={Boolean(
          folderContextMenu &&
            settings.pinnedItems.some(
              (p) =>
                p.kind === "folder" &&
                p.accountId === folderContextMenu.account.id &&
                p.folderId === folderContextMenu.folder.id,
            ),
        )}
        onSyncFolder={mailbox.handleSyncFolder}
        onOpenFolderInfo={setFolderInfoTarget}
        onHideFolder={handleHideFolder}
        onTogglePinFolder={(accountId, folderId) =>
          settings.togglePinItem({ kind: "folder", accountId, folderId })
        }
        onComposeInAccount={(accountId) => openComposeTab({ accountId })}
        onExportFolderMbox={handleExportFolderMbox}
        onImportMboxToAccount={handleImportMboxToAccount}
        canMoveFolderUp={Boolean(folderMenuNode && folderMenuNode.siblingIndex > 0)}
        canMoveFolderDown={Boolean(
          folderMenuNode && folderMenuNode.siblingIndex < folderMenuNode.siblingIds.length - 1,
        )}
        hasCustomFolderOrder={
          settings.folderSortMode !== "default" ||
          Boolean(
            folderContextMenu &&
              (settings.folderManualOrders[folderContextMenu.account.id]?.length ?? 0) > 0,
          )
        }
        onMoveFolderStep={handleMoveFolderStep}
        onResetFolderOrder={settings.resetFolderOrder}
        isLabelPinned={Boolean(
          labelContextMenu &&
            settings.pinnedItems.some(
              (p) => p.kind === "label" && p.labelId === labelContextMenu.label.id,
            ),
        )}
        canMoveLabelUp={Boolean(
          labelContextMenu &&
            orderedLabels.findIndex((l) => l.id === labelContextMenu.label.id) > 0,
        )}
        canMoveLabelDown={Boolean(
          labelContextMenu &&
            (() => {
              const idx = orderedLabels.findIndex((l) => l.id === labelContextMenu.label.id);
              return idx >= 0 && idx < orderedLabels.length - 1;
            })(),
        )}
        hasCustomLabelOrder={settings.labelOrder.length > 0}
        onRequestRenameLabel={(lbl) => setLabelRenameModal({ label: lbl, value: lbl.name })}
        onChangeLabelColor={handleChangeLabelColor}
        onTogglePinLabel={(lbl) =>
          settings.togglePinItem({ kind: "label", labelId: lbl.id, labelName: lbl.name })
        }
        onUseLabelInFilter={handleUseLabelInFilter}
        onMoveLabelStep={handleMoveLabelStep}
        onResetLabelOrder={() => settings.setLabelOrder([])}
        onRequestDeleteLabel={setLabelDeleteTarget}
        canMoveAccountUp={Boolean(
          accountContextMenu &&
            orderedAccounts.findIndex((a) => a.id === accountContextMenu.account.id) > 0,
        )}
        canMoveAccountDown={Boolean(
          accountContextMenu &&
            (() => {
              const idx = orderedAccounts.findIndex((a) => a.id === accountContextMenu.account.id);
              return idx >= 0 && idx < orderedAccounts.length - 1;
            })(),
        )}
        hasCustomAccountOrder={settings.accountOrder.length > 0}
        currentAccountColor={
          accountContextMenu ? settings.accountColors[accountContextMenu.account.id] : undefined
        }
        onMoveAccountStep={handleMoveAccountStep}
        onResetAccountOrder={() => settings.setAccountOrder([])}
        onChangeAccountColor={settings.setAccountColor}
        onSyncAccount={(accountId) => void mailbox.handleSyncAccount(accountId)}
      />

      <WorkspaceModals
        folderNameModal={folderNameModal}
        setFolderNameModal={setFolderNameModal}
        folderDeleteTarget={folderDeleteTarget}
        setFolderDeleteTarget={setFolderDeleteTarget}
        emptyTrashTarget={emptyTrashTarget}
        setEmptyTrashTarget={setEmptyTrashTarget}
        dirtyCloseTabId={dirtyCloseTabId}
        setDirtyCloseTabId={setDirtyCloseTabId}
        windowCloseConfirmOpen={windowCloseConfirmOpen}
        setWindowCloseConfirmOpen={setWindowCloseConfirmOpen}
        userScheduledOutbox={activeUserScheduledPending}
        permDeleteTarget={permDeleteTarget}
        setPermDeleteTarget={setPermDeleteTarget}
        rawSourceTarget={rawSourceTarget}
        setRawSourceTarget={setRawSourceTarget}
        folderInfoTarget={folderInfoTarget}
        setFolderInfoTarget={setFolderInfoTarget}
        labelRenameModal={labelRenameModal}
        setLabelRenameModal={setLabelRenameModal}
        labelDeleteTarget={labelDeleteTarget}
        setLabelDeleteTarget={setLabelDeleteTarget}
        onRenameLabel={handleRenameLabel}
        onDeleteLabel={handleDeleteLabel}
        cmdkOpen={cmdkOpen}
        setCmdkOpen={setCmdkOpen}
        tabs={tabs}
        onMarkComposeTabSaved={(tabId, draftId) => {
          setTabs((prev) =>
            prev.map((t) =>
              t.id === tabId && t.kind === "compose"
                ? { ...t, compose: { ...t.compose, draftId, dirty: false } }
                : t,
            ),
          );
          void mailbox.refreshDraftCounts();
        }}
        allowWindowCloseRef={allowWindowCloseRef}
        languagePref={settings.languagePref}
        themePref={settings.themePref}
        density={settings.density}
        accent={settings.accent}
        layout={settings.layout}
        shortcutScheme={settings.shortcutScheme}
        canViewRawSource={Boolean(currentCommandDetail)}
        canMoveSelection={canMoveCurrentSelection}
        onCreateFolder={mailbox.handleCreateFolder}
        onRenameFolder={mailbox.handleRenameFolder}
        onDeleteFolder={mailbox.handleDeleteFolder}
        onEmptyTrashFolder={mailbox.handleEmptyTrashFolder}
        onForceCloseTab={forceCloseTab}
        onFlushPendingSends={flushAllPendingSends}
        onDiscardPendingSends={discardAllPendingSends}
        onRefreshMessages={async () => {
          await Promise.all([mailbox.refreshMessages(), mailbox.refreshDraftCounts()]);
        }}
        onDeletePermanently={mailbox.handleDeletePermanently}
        onDeleteAllMatchingPermanently={() => mailbox.handleBulkQueryAction("delete_permanent")}
        accounts={mailbox.accounts}
        labels={mailbox.labels}
        onCompose={(init) => openComposeTab(init)}
        onSync={() => void mailbox.handleSyncActive()}
        onViewCurrentRawSource={() => {
          if (currentCommandDetail) {
            setRawSourceTarget({
              id: currentCommandDetail.header.id,
              subject: currentCommandDetail.header.subject,
            });
          }
        }}
        onOpenMoveTo={() => openMoveToForSelection()}
        onCycleLanguage={settings.cycleLanguage}
        onCycleTheme={() => handleCycleTheme()}
        onToggleDensity={settings.toggleDensity}
        onToggleAccent={settings.toggleAccent}
        onToggleLayout={settings.toggleLayout}
        onCycleShortcuts={settings.cycleShortcutScheme}
        onOpenMcpTab={() => openSingletonTab("mcp")}
        onOpenAccountsTab={() => openSingletonTab("accounts_archive", "accounts")}
        onOpenArchiveTab={() => openSingletonTab("accounts_archive", "archive")}
        onOpenFiltersTab={() => openSingletonTab("filters_labels")}
        onOpenContactsTab={() => openSingletonTab("contacts")}
        onOpenAttachmentsTab={() => openSingletonTab("attachments")}
        onOpenSettings={openSettingsTab}
        onRebuildIndex={() => void mailbox.handleRebuildIndex()}
        onCheckUpdate={() => {
          openSettingsTab("storage_about");
          setUpdateCheckTrigger((n) => n + 1);
        }}
        onLocateMessage={({ messageId, accountId, folderId }) => {
          mailbox.setSpecialView(null);
          mailbox.setSearchInput("");
          mailbox.pendingSelectIdRef.current = messageId;
          mailbox.setActiveAccountId(accountId);
          mailbox.setActiveFolderId(folderId);
          mailbox.setSelectedId(messageId);
          setActiveTabId("mail");
        }}
        onApplySearchToMainList={(query, accountId) => {
          mailbox.applySearchFromPanel({
            query,
            scope: accountId ? "account" : "all",
            accountId: accountId ?? null,
            folderId: null,
          });
          setActiveTabId("mail");
        }}
        onReplyMessageById={(msgId, mode) => {
          void api
            .getMessageDetail(msgId)
            .then((d) => {
              if (d) handleReplyAction(mode, d);
            })
            .catch((err) => toast.error(translate(lang, "mailbox.loadDetailFailed", { err: String(err) })));
        }}
        onArchiveMessage={(msgId) => mailbox.handleMoveRole([msgId], "archive")}
        onToggleReadMessage={mailbox.handleToggleRead}
        onToggleLabelMessage={(msgId, labelName, attach) =>
          mailbox.handleToggleLabel([msgId], labelName, attach)
        }
      />

      <MoveToModal
        open={Boolean(moveToTarget)}
        targetCount={moveToTarget?.count ?? 0}
        allMatching={Boolean(moveToTarget?.allMatching)}
        accounts={mailbox.accounts}
        folders={mailbox.allFolders}
        targetAccountIds={moveToTarget?.accountIds ?? []}
        currentFolderId={moveToTarget?.currentFolderId ?? null}
        onClose={() => setMoveToTarget(null)}
        onSelectFolder={async (folderId) => {
          const tgt = moveToTarget;
          if (!tgt) return;
          if (tgt.allMatching) {
            await mailbox.handleBulkQueryAction("move_to_folder", undefined, {
              targetFolderId: folderId,
            });
          } else {
            await mailbox.handleMoveToFolder(tgt.ids, folderId);
          }
          if (activeTab?.kind === "message" && tgt.ids.includes(activeTab.messageId)) {
            forceCloseTab(activeTab.id);
          }
        }}
      />

      <ConfirmDialog
        open={Boolean(unsubConfirmTarget)}
        title={translate(lang, "reading.unsubscribeConfirmTitle")}
        description={
          unsubConfirmTarget
            ? translate(lang, "reading.unsubscribeConfirmDesc", { domain: unsubConfirmTarget.domain })
            : ""
        }
        confirmLabel={translate(lang, "reading.unsubscribeConfirmBtn")}
        busy={unsubConfirmBusy}
        onCancel={() => !unsubConfirmBusy && setUnsubConfirmTarget(null)}
        onConfirm={() => {
          if (!unsubConfirmTarget) return;
          const target = unsubConfirmTarget;
          setUnsubConfirmBusy(true);
          void api
            .unsubscribeOneClick(target.messageId)
            .then((res) => {
              toast.success(
                translate(lang, "reading.unsubscribeSuccess", {
                  domain: res.domain,
                  status: res.status,
                }),
              );
              setUnsubConfirmTarget(null);
            })
            .catch((err) => {
              toast.error(translate(lang, "reading.unsubscribeFailed", { err: String(err) }));
            })
            .finally(() => {
              setUnsubConfirmBusy(false);
            });
        }}
      />
      <ConfirmDialog
        open={mcpDirtyCloseConfirmOpen}
        title={translate(lang, "mcp.unsavedConfirmCloseTitle")}
        description={translate(lang, "mcp.unsavedConfirmCloseDesc")}
        cancelLabel={translate(lang, "common.cancel")}
        confirmLabel={translate(lang, "mcp.discardChangesBtn")}
        confirmDanger
        onCancel={() => setMcpDirtyCloseConfirmOpen(false)}
        onConfirm={() => {
          setMcpDirtyCloseConfirmOpen(false);
          forceCloseTab("tab_mcp");
        }}
      />
      <McpApprovalModal
        requests={mcpApprovals}
        onResolve={handleResolveMcpApproval}
      />
      </div>
    </I18nProvider>
  );
}

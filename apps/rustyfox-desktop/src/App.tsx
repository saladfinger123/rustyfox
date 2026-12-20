import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import DOMPurify from "dompurify";
import { Group, Panel, Separator } from "react-resizable-panels";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Toaster, toast } from "sonner";
import {
  Archive,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Columns2,
  Copy,
  FileText,
  Filter,
  Folder as FolderIcon,
  FolderInput,
  Inbox,
  Mail,
  MailOpen,
  Minus,
  Monitor,
  Moon,
  Palette,
  PanelBottom,
  Paperclip,
  PenSquare,
  Plus,
  RefreshCw,
  Rows2,
  Rows3,
  Search,
  Send,
  Server,
  Shield,
  Square,
  Star,
  Sun,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "./api";
import { AccountsAndArchiveTab } from "./components/AccountsAndArchiveTab";
import { CommandPalette } from "./components/CommandPalette";
import { ComposeTab } from "./components/ComposeTab";
import { FiltersAndLabelsTab } from "./components/FiltersAndLabelsTab";
import { McpTab } from "./components/McpTab";
import { ReadingPane } from "./components/ReadingPane";
import type {
  AccentMode,
  Account,
  ComposeData,
  DensityMode,
  Draft,
  Folder,
  Label,
  LabelWithCounts,
  MessageHeader,
  PaneLayout,
  RenderedMessage,
  ResolvedTheme,
  ShellStatus,
  ShortcutScheme,
  ThemePreference,
  WorkspaceTab,
} from "./types";

const PAGE_SIZE = 100;

function formatShortDate(ts: number): string {
  const d = new Date(ts * 1000);
  const now = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  if (d.toDateString() === now.toDateString()) {
    return `${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  if (d.getFullYear() === now.getFullYear()) {
    return `${d.getMonth() + 1}/${d.getDate()}`;
  }
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function getQueryParam(key: string): string | null {
  if (typeof window === "undefined") return null;
  return new URLSearchParams(window.location.search).get(key);
}

function getPreviewQueryParam(key: string): string | null {
  if (isTauriRuntime()) return null;
  return getQueryParam(key);
}

function formatPlaintextQuote(headerLine: string, body: string): string {
  const quotedLines = body
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => (line.length > 0 ? `> ${line}` : ">"));
  return `\n\n> ${headerLine}\n${quotedLines.join("\n")}`;
}

function parseEmailList(raw: string): string[] {
  return raw
    .split(/[,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function extractBareEmail(entry: string): string {
  const match = entry.match(/<([^>]+)>/);
  return (match ? match[1] : entry).trim().toLowerCase();
}

function escapeHtmlInline(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function readStored<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const val = localStorage.getItem(key) as T | null;
    if (val && allowed.includes(val)) return val;
  } catch {
    // Ignore storage quota / privacy errors
  }
  return fallback;
}

function roleIcon(role: Folder["role"], strokeW: number) {
  switch (role) {
    case "inbox":
      return <Inbox size={15} strokeWidth={strokeW} />;
    case "sent":
      return <Send size={15} strokeWidth={strokeW} />;
    case "drafts":
      return <FileText size={15} strokeWidth={strokeW} />;
    case "archive":
      return <Archive size={15} strokeWidth={strokeW} />;
    case "trash":
      return <Trash2 size={15} strokeWidth={strokeW} />;
    default:
      return <FolderIcon size={15} strokeWidth={strokeW} />;
  }
}

function tabIcon(tab: WorkspaceTab, strokeW: number) {
  switch (tab.kind) {
    case "mail":
      return <Mail size={13} strokeWidth={strokeW} />;
    case "message":
      return <MailOpen size={13} strokeWidth={strokeW} />;
    case "compose":
      return <PenSquare size={13} strokeWidth={strokeW} />;
    case "filters_labels":
      return <Filter size={13} strokeWidth={strokeW} />;
    case "accounts_archive":
      return <Server size={13} strokeWidth={strokeW} />;
    case "mcp":
      return <Shield size={13} strokeWidth={strokeW} />;
  }
}

function buildInitialTabs(): { tabs: WorkspaceTab[]; activeId: string } {
  const base: WorkspaceTab[] = [{ id: "mail", kind: "mail", title: "邮件", closable: false }];
  const tabParam = getPreviewQueryParam("tab");
  if (tabParam === "compose") {
    base.push({
      id: "cmp_preview",
      kind: "compose",
      title: "回复：2026年Q3增值税专用发票确认",
      closable: true,
      compose: {
        accountId: "demo_acc_1",
        to: "finance@partner.cn",
        cc: "ops@partner.cn",
        bcc: "",
        subject: "回复：2026年Q3增值税专用发票确认",
        htmlBody: "<p>周明你好，</p><p>附件中的发票明细与预算表已核对无误，可安排本月开票。</p>",
        textBody: "周明你好，附件中的发票明细与预算表已核对无误，可安排本月开票。",
        references: [],
        attachments: [],
        dirty: true,
      },
    });
    return { tabs: base, activeId: "cmp_preview" };
  }
  if (tabParam === "filters") {
    base.push({ id: "tab_filters_labels", kind: "filters_labels", title: "过滤器与标签", closable: true });
    return { tabs: base, activeId: "tab_filters_labels" };
  }
  if (tabParam === "mcp") {
    base.push({ id: "tab_mcp", kind: "mcp", title: "MCP 与审计", closable: true });
    return { tabs: base, activeId: "tab_mcp" };
  }
  if (tabParam === "accounts" || tabParam === "archive") {
    base.push({
      id: "tab_accounts_archive",
      kind: "accounts_archive",
      title: "账户与归档",
      closable: true,
      section: tabParam === "archive" ? "archive" : "accounts",
    });
    return { tabs: base, activeId: "tab_accounts_archive" };
  }
  if (tabParam === "message") {
    base.push({
      id: "msg_tab_demo_m1",
      kind: "message",
      title: "2026年Q3增值税专用发票确认与预算清单",
      closable: true,
      messageId: "demo_m1",
    });
    return { tabs: base, activeId: "msg_tab_demo_m1" };
  }
  return { tabs: base, activeId: "mail" };
}

export function App() {
  const [status, setStatus] = useState<ShellStatus | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [foldersByAccount, setFoldersByAccount] = useState<Record<string, Folder[]>>({});
  const [labels, setLabels] = useState<LabelWithCounts[]>([]);
  const [activeAccountId, setActiveAccountId] = useState<string | null>(null);
  const [activeFolderId, setActiveFolderId] = useState<string | null>(null);
  const [specialView, setSpecialView] = useState<string | null>(() => getPreviewQueryParam("view"));

  const [query, setQuery] = useState("");
  const [messages, setMessages] = useState<MessageHeader[]>([]);
  const [totalMessages, setTotalMessages] = useState(0);
  const [hasMoreMessages, setHasMoreMessages] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [labelsByMsg, setLabelsByMsg] = useState<Record<string, Label[]>>({});
  const [trustedSenders, setTrustedSenders] = useState<string[]>([]);
  const [signaturesByAccount, setSignaturesByAccount] = useState<Record<string, string>>({});
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [checkedIds, setCheckedIds] = useState<Set<string>>(new Set());
  const [detail, setDetail] = useState<RenderedMessage | null>(null);
  const [tabDetails, setTabDetails] = useState<Record<string, RenderedMessage>>({});

  // Persisted Macro-inspired Theme (System / Light / Dark) & UI preferences
  const [themePref, setThemePref] = useState<ThemePreference>(() => {
    const qp = getPreviewQueryParam("theme");
    if (qp === "light" || qp === "dark" || qp === "system") return qp;
    return readStored("rf.themePref", ["system", "light", "dark"] as const, "system");
  });
  const [systemDark, setSystemDark] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)").matches : false,
  );
  const resolvedTheme: ResolvedTheme = themePref === "system" ? (systemDark ? "dark" : "light") : themePref;
  const strokeW = resolvedTheme === "dark" ? 1.8 : 1.65;

  const [accent, setAccent] = useState<AccentMode>(() => {
    const qp = getPreviewQueryParam("accent");
    if (qp === "blue" || qp === "copper") return qp;
    return readStored("rf.accent", ["blue", "copper"] as const, "blue");
  });
  const [density, setDensity] = useState<DensityMode>(() => {
    const qp = getPreviewQueryParam("density");
    if (qp === "compact" || qp === "comfortable") return qp;
    return readStored("rf.density", ["compact", "comfortable"] as const, "comfortable");
  });
  const [layout, setLayout] = useState<PaneLayout>(() => {
    const qp = getPreviewQueryParam("layout");
    if (qp === "right" || qp === "bottom") return qp;
    return readStored("rf.layout", ["right", "bottom"] as const, "right");
  });
  const [shortcutScheme, setShortcutScheme] = useState<ShortcutScheme>(() =>
    readStored("rf.shortcutScheme", ["default", "outlook", "gmail"] as const, "default"),
  );
  const [railCollapsed, setRailCollapsed] = useState(false);
  const [fontSize, setFontSize] = useState<number>(() => {
    try {
      const n = Number(localStorage.getItem("rf.fontSize"));
      if (n >= 12 && n <= 20) return n;
    } catch {
      // ignore
    }
    return 14;
  });

  // Thunderbird-style Workspace Tabs
  const initialTabs = useMemo(() => buildInitialTabs(), []);
  const [tabs, setTabs] = useState<WorkspaceTab[]>(initialTabs.tabs);
  const [activeTabId, setActiveTabId] = useState<string>(initialTabs.activeId);
  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const [tabContextMenu, setTabContextMenu] = useState<{ tabId: string; x: number; y: number } | null>(null);
  const [mailContextMenu, setMailContextMenu] = useState<{ msg: MessageHeader; x: number; y: number } | null>(null);
  const [bulkLabelMenuOpen, setBulkLabelMenuOpen] = useState(false);
  const [dirtyCloseTabId, setDirtyCloseTabId] = useState<string | null>(null);
  const [savingDirtyTab, setSavingDirtyTab] = useState(false);
  const [windowCloseConfirmOpen, setWindowCloseConfirmOpen] = useState(false);
  const [savingWindowClose, setSavingWindowClose] = useState(false);

  const [cmdkOpen, setCmdkOpen] = useState(() => getPreviewQueryParam("cmdk") === "1");
  const [syncing, setSyncing] = useState(false);
  const [isMaximized, setIsMaximized] = useState(false);

  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const allowWindowCloseRef = useRef(false);
  const loadingMoreRef = useRef(false);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const listScrollRef = useRef<HTMLDivElement | null>(null);
  const snapTimerRef = useRef<number | null>(null);

  // Listen to OS dark/light theme changes
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", listener);
    return () => mq.removeEventListener("change", listener);
  }, []);

  // Persist & apply theme/preferences + sync Tauri native window theme
  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolvedTheme);
    document.documentElement.setAttribute("data-accent", accent);
    document.documentElement.setAttribute("data-density", density);
    document.documentElement.setAttribute("data-mica", status?.mica_applied && isTauriRuntime() ? "true" : "false");
    try {
      localStorage.setItem("rf.themePref", themePref);
      localStorage.setItem("rf.accent", accent);
      localStorage.setItem("rf.density", density);
      localStorage.setItem("rf.layout", layout);
      localStorage.setItem("rf.shortcutScheme", shortcutScheme);
      localStorage.setItem("rf.fontSize", String(fontSize));
    } catch {
      // ignore
    }
    void api.setWindowTheme(resolvedTheme === "dark");
  }, [resolvedTheme, themePref, accent, density, layout, shortcutScheme, fontSize, status?.mica_applied]);

  // Track Tauri window maximize state + intercept close when unsaved compose tabs exist
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    void win.isMaximized().then(setIsMaximized).catch(() => {});
    let unlistenResize: (() => void) | undefined;
    let unlistenClose: (() => void) | undefined;
    void win
      .onResized(() => {
        void win.isMaximized().then(setIsMaximized).catch(() => {});
      })
      .then((fn) => {
        unlistenResize = fn;
      })
      .catch(() => {});
    void win
      .onCloseRequested((event) => {
        if (allowWindowCloseRef.current) return;
        const hasDirty = tabsRef.current.some((t) => t.kind === "compose" && t.compose.dirty);
        if (hasDirty) {
          event.preventDefault();
          setWindowCloseConfirmOpen(true);
        }
      })
      .then((fn) => {
        unlistenClose = fn;
      })
      .catch(() => {});
    return () => {
      if (unlistenResize) unlistenResize();
      if (unlistenClose) unlistenClose();
    };
  }, []);

  // Dismiss context menus on outside click
  useEffect(() => {
    const closeMenus = () => {
      setTabContextMenu(null);
      setMailContextMenu(null);
      setOverflowMenuOpen(false);
      setBulkLabelMenuOpen(false);
    };
    window.addEventListener("click", closeMenus);
    return () => window.removeEventListener("click", closeMenus);
  }, []);

  const refreshShellAndAccounts = useCallback(async () => {
    const [st, accts, lbls, trusted, sigs] = await Promise.all([
      api.getShellStatus(),
      api.listAccounts(),
      api.listLabels(),
      api.listTrustedRemoteSenders(),
      api.listAccountSignatures(),
    ]);
    setStatus(st);
    setAccounts(accts);
    setLabels(lbls);
    setTrustedSenders(trusted);
    setSignaturesByAccount(sigs);

    const map: Record<string, Folder[]> = {};
    for (const a of accts) {
      map[a.id] = await api.listFolders(a.id);
    }
    setFoldersByAccount(map);

    if (!activeAccountId && !specialView && accts.length > 0) {
      const firstAcct = accts[0];
      setActiveAccountId(firstAcct.id);
      const inbox = map[firstAcct.id]?.find((f) => f.role === "inbox") ?? map[firstAcct.id]?.[0] ?? null;
      setActiveFolderId(inbox?.id ?? null);
    }
  }, [activeAccountId, specialView]);

  useEffect(() => {
    void refreshShellAndAccounts();
  }, [refreshShellAndAccounts]);

  const allFolders = useMemo(() => Object.values(foldersByAccount).flat(), [foldersByAccount]);
  const activeFolder = useMemo(
    () => allFolders.find((f) => f.id === activeFolderId) ?? null,
    [allFolders, activeFolderId],
  );
  const isDraftsView = !specialView && !query.trim() && activeFolder?.role === "drafts";

  const refreshMessages = useCallback(async () => {
    if (isDraftsView) {
      const drfs = await api.listDrafts(activeAccountId);
      setDrafts(drfs);
      setMessages([]);
      setTotalMessages(drfs.length);
      setHasMoreMessages(false);
      setLabelsByMsg({});
      return;
    }
    const page = await api.searchMessages({
      query,
      accountId: activeAccountId,
      folderId: activeFolderId,
      specialView,
      limit: PAGE_SIZE,
      offset: 0,
    });
    const rows = page.items;
    setMessages(rows);
    setTotalMessages(page.total);
    setHasMoreMessages(page.has_more);
    setDrafts([]);
    if (rows.length > 0) {
      const lmap = await api.getLabelsForMessages(rows.map((r) => r.id));
      setLabelsByMsg(lmap);
    } else {
      setLabelsByMsg({});
    }
    setSelectedId((prev) => (prev && rows.some((r) => r.id === prev) ? prev : rows[0]?.id ?? null));
  }, [isDraftsView, query, activeAccountId, activeFolderId, specialView]);

  const loadMoreMessages = useCallback(async () => {
    if (isDraftsView || !hasMoreMessages || loadingMoreRef.current) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      const page = await api.searchMessages({
        query,
        accountId: activeAccountId,
        folderId: activeFolderId,
        specialView,
        limit: PAGE_SIZE,
        offset: messages.length,
      });
      if (page.items.length > 0) {
        setMessages((prev) => {
          const seen = new Set(prev.map((m) => m.id));
          const extra = page.items.filter((m) => !seen.has(m.id));
          return [...prev, ...extra];
        });
        const lmap = await api.getLabelsForMessages(page.items.map((r) => r.id));
        setLabelsByMsg((prev) => ({ ...prev, ...lmap }));
      }
      setTotalMessages(page.total);
      setHasMoreMessages(page.has_more);
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }, [isDraftsView, hasMoreMessages, query, activeAccountId, activeFolderId, specialView, messages.length]);

  useEffect(() => {
    void refreshMessages();
  }, [refreshMessages]);

  const refreshShellRef = useRef(refreshShellAndAccounts);
  refreshShellRef.current = refreshShellAndAccounts;
  const refreshMessagesRef = useRef(refreshMessages);
  refreshMessagesRef.current = refreshMessages;

  // Listen for background IMAP IDLE push updates
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let debounceTimer: number | null = null;
    let unlisten: (() => void) | undefined;
    void listen("mailbox-updated", () => {
      if (debounceTimer) window.clearTimeout(debounceTimer);
      debounceTimer = window.setTimeout(() => {
        void refreshShellRef.current();
        void refreshMessagesRef.current();
      }, 400);
    })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (debounceTimer) window.clearTimeout(debounceTimer);
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    if (!selectedId || isDraftsView) {
      setDetail(null);
      return;
    }
    void api.getMessageDetail(selectedId).then(setDetail);
  }, [selectedId, isDraftsView]);

  // Load details for any open standalone message tabs
  const activeTab = useMemo(() => tabs.find((t) => t.id === activeTabId) ?? tabs[0], [tabs, activeTabId]);
  useEffect(() => {
    if (activeTab?.kind === "message") {
      const mid = activeTab.messageId;
      void api.getMessageDetail(mid).then((d) => {
        if (d) setTabDetails((prev) => ({ ...prev, [mid]: d }));
      });
    }
  }, [activeTab]);

  const activeFolderLabel = useMemo(() => {
    if (query.trim()) return `搜索：${query.trim()}`;
    if (specialView?.startsWith("label:")) return `标签：${specialView.slice(6)}`;
    if (specialView === "all") return "全部邮件";
    if (specialView === "unread") return "未读邮件";
    if (specialView === "starred") return "星标邮件";
    return activeFolder?.display_name ?? "邮件";
  }, [query, specialView, activeFolder]);

  // Virtualized list (messages or drafts)
  const listCount = isDraftsView ? drafts.length : messages.length;
  const rowEstimate = density === "compact" ? 46 : 74;
  const virtualizer = useVirtualizer({
    count: listCount,
    getScrollElement: () => listScrollRef.current,
    estimateSize: () => rowEstimate,
    overscan: 8,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [density, listCount, virtualizer]);

  const virtualItems = virtualizer.getVirtualItems();
  const lastVirtualIndex = virtualItems[virtualItems.length - 1]?.index ?? -1;

  useEffect(() => {
    if (
      !isDraftsView &&
      hasMoreMessages &&
      !loadingMore &&
      lastVirtualIndex >= 0 &&
      lastVirtualIndex >= messages.length - 15
    ) {
      void loadMoreMessages();
    }
  }, [isDraftsView, hasMoreMessages, loadingMore, lastVirtualIndex, messages.length, loadMoreMessages]);

  // Workspace Tab Openers
  const openSingletonTab = useCallback(
    (kind: "filters_labels" | "mcp" | "accounts_archive", section?: "accounts" | "archive") => {
      const id =
        kind === "filters_labels"
          ? "tab_filters_labels"
          : kind === "mcp"
            ? "tab_mcp"
            : "tab_accounts_archive";
      setTabs((prev) => {
        const exists = prev.find((t) => t.id === id);
        if (exists) {
          if (kind === "accounts_archive" && section) {
            return prev.map((t) => (t.id === id && t.kind === "accounts_archive" ? { ...t, section } : t));
          }
          return prev;
        }
        if (kind === "filters_labels") {
          return [...prev, { id: "tab_filters_labels", kind: "filters_labels", title: "过滤器与标签", closable: true }];
        }
        if (kind === "mcp") {
          return [...prev, { id: "tab_mcp", kind: "mcp", title: "MCP 与审计", closable: true }];
        }
        return [
          ...prev,
          { id: "tab_accounts_archive", kind: "accounts_archive", title: "账户与归档", closable: true, section: section ?? "accounts" },
        ];
      });
      setActiveTabId(id);
    },
    [],
  );

  const openComposeTab = useCallback(
    (init?: Partial<ComposeData> & { title?: string }) => {
      const imapAccounts = accounts.filter((a) => a.kind === "imap");
      const chosenAcct =
        imapAccounts.find((a) => a.id === init?.accountId)?.id ??
        imapAccounts.find((a) => a.id === activeAccountId)?.id ??
        imapAccounts[0]?.id ??
        "";
      if (!chosenAcct) {
        toast.error("尚未配置可发信的 IMAP/SMTP 账户，请先在「账户管理」中添加账户");
        openSingletonTab("accounts_archive", "accounts");
        return;
      }

      const sig = (!init?.draftId ? signaturesByAccount[chosenAcct] : undefined)?.trim() ?? "";
      let htmlBody = init?.htmlBody ?? "<p></p>";
      let textBody = init?.textBody ?? "";
      if (sig) {
        const sigHtml = `<p><br/></p><p>-- <br/>${escapeHtmlInline(sig).replace(/\r?\n/g, "<br/>")}</p>`;
        const sigText = `\n\n-- \n${sig}`;
        if (!init?.htmlBody && !init?.textBody) {
          htmlBody = sigHtml;
          textBody = sigText;
        } else if (htmlBody.startsWith("<p></p>")) {
          htmlBody = `<p></p>${sigHtml}${htmlBody.slice("<p></p>".length)}`;
          textBody = `${sigText}${textBody}`;
        }
      }

      const id = init?.draftId ? `cmp_draft_${init.draftId}` : `cmp_${Date.now()}`;
      setTabs((prev) => {
        if (prev.some((t) => t.id === id)) return prev;
        return [
          ...prev,
          {
            id,
            kind: "compose",
            title: init?.title || init?.subject || "新邮件",
            closable: true,
            compose: {
              accountId: chosenAcct,
              to: init?.to ?? "",
              cc: init?.cc ?? "",
              bcc: init?.bcc ?? "",
              subject: init?.subject ?? "",
              htmlBody,
              textBody,
              inReplyTo: init?.inReplyTo ?? null,
              references: init?.references ?? [],
              attachments: init?.attachments ?? [],
              draftId: init?.draftId ?? null,
              dirty: false,
            },
          },
        ];
      });
      setActiveTabId(id);
    },
    [accounts, activeAccountId, openSingletonTab, signaturesByAccount],
  );

  const openMessageTab = useCallback((messageId: string, subject: string) => {
    const id = `msg_tab_${messageId}`;
    setTabs((prev) => {
      if (prev.some((t) => t.id === id)) return prev;
      return [...prev, { id, kind: "message", title: subject || "(无主题)", closable: true, messageId }];
    });
    setActiveTabId(id);
  }, []);

  const forceCloseTab = useCallback(
    (tabId: string) => {
      setTabs((prev) => {
        const idx = prev.findIndex((t) => t.id === tabId);
        if (idx <= 0) return prev; // Keep pinned "mail" tab
        const next = prev.filter((t) => t.id !== tabId);
        setActiveTabId((cur) => (cur === tabId ? (next[Math.min(idx, next.length - 1)]?.id ?? "mail") : cur));
        return next;
      });
    },
    [],
  );

  const requestCloseTab = useCallback(
    (tabId: string) => {
      const target = tabs.find((t) => t.id === tabId);
      if (!target || !target.closable) return;
      if (target.kind === "compose" && target.compose.dirty) {
        setDirtyCloseTabId(tabId);
        return;
      }
      forceCloseTab(tabId);
    },
    [tabs, forceCloseTab],
  );

  const closeOtherTabs = (keepId: string) => {
    setTabs((prev) =>
      prev.filter((t) => !t.closable || t.id === keepId || (t.kind === "compose" && t.compose.dirty)),
    );
    setActiveTabId(keepId);
  };

  const closeTabsToRight = (pivotId: string) => {
    const idx = tabs.findIndex((t) => t.id === pivotId);
    if (idx < 0) return;
    setTabs((prev) =>
      prev.filter((t, i) => i <= idx || !t.closable || (t.kind === "compose" && t.compose.dirty)),
    );
    const activeIdx = tabs.findIndex((t) => t.id === activeTabId);
    if (activeIdx > idx) setActiveTabId(pivotId);
  };

  // Mail Actions
  const handleReplyAction = useCallback(
    (mode: "reply" | "reply_all" | "forward", msg: RenderedMessage) => {
      const prefix = mode === "forward" ? "转发：" : "回复：";
      const subject = msg.header.subject.startsWith(prefix) ? msg.header.subject : `${prefix}${msg.header.subject}`;
      const replyTarget = msg.reply_to?.trim() || msg.header.from_addr;
      const chosenImap =
        accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        accounts.find((a) => a.kind === "imap");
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

      const attachments =
        mode === "forward"
          ? msg.attachments.map((att) => ({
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
      const dateDisplay = new Date(msg.header.date_ts * 1000).toLocaleString();
      const plainHeader = `在 ${dateDisplay}，${fromDisplay} 写道：`;

      void api
        .buildReplyQuote({
          chinese_locale: true,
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
            to,
            cc,
            bcc: "",
            subject,
            htmlBody: `<p></p>${cleanQuote}`,
            textBody: formatPlaintextQuote(plainHeader, msg.text_body),
            inReplyTo: mode === "forward" ? null : msg.header.rfc_message_id,
            references,
            attachments,
          });
        })
        .catch((err) => {
          toast.error(`生成引用内容失败：${String(err)}`);
        });
    },
    [accounts, openComposeTab],
  );

  const refreshDetailIfVisible = useCallback(
    async (ids: string[]) => {
      if (selectedId && ids.includes(selectedId)) {
        const d = await api.getMessageDetail(selectedId);
        setDetail(d);
      }
      for (const id of ids) {
        if (tabDetails[id]) {
          const d = await api.getMessageDetail(id);
          if (d) setTabDetails((prev) => ({ ...prev, [id]: d }));
        }
      }
    },
    [selectedId, tabDetails],
  );

  const handleToggleStar = async (id: string, starred: boolean) => {
    await api.setMessageFlags([id], undefined, starred);
    await refreshMessages();
    await refreshDetailIfVisible([id]);
  };

  const handleToggleRead = async (id: string, read: boolean) => {
    await api.setMessageFlags([id], read, undefined);
    await refreshMessages();
    await refreshShellAndAccounts();
    await refreshDetailIfVisible([id]);
  };

  const handleToggleLabel = async (messageIds: string[], labelName: string, attach: boolean) => {
    await api.setMessagesLabel(messageIds, labelName, attach);
    await refreshMessages();
    await refreshShellAndAccounts();
    await refreshDetailIfVisible(messageIds);
    toast.success(attach ? `已添加标签「${labelName}」` : `已移除标签「${labelName}」`);
  };

  const handleMoveRole = async (ids: string[], role: "archive" | "trash") => {
    if (ids.length === 0) return;
    const folderMap = new Map<string, string>();
    for (const m of messages) folderMap.set(m.id, m.folder_id);
    if (detail) folderMap.set(detail.header.id, detail.header.folder_id);
    for (const td of Object.values(tabDetails)) {
      folderMap.set(td.header.id, td.header.folder_id);
    }
    const originals = ids
      .map((id) => {
        const folder_id = folderMap.get(id);
        return folder_id ? { message_id: id, folder_id } : null;
      })
      .filter((x): x is { message_id: string; folder_id: string } => x !== null);

    await api.moveMessagesToRole(ids, role);
    setCheckedIds(new Set());
    await refreshMessages();
    await refreshShellAndAccounts();
    const label = role === "archive" ? "归档" : "已删除";
    toast(`已移至${label}（${ids.length} 封）`, {
      action: {
        label: "撤销",
        onClick: () => {
          const restoreOp =
            originals.length > 0
              ? api.restoreMessagesToFolders(originals)
              : api.moveMessagesToRole(ids, "inbox");
          void restoreOp.then(() => {
            void refreshMessages();
            void refreshShellAndAccounts();
          });
        },
      },
    });
  };

  const handleTrustSender = useCallback(async (addr: string) => {
    const next = await api.trustRemoteSender(addr);
    setTrustedSenders(next);
    toast.success(`已信任发件人 ${addr}`);
  }, []);

  const handleQuickSend = useCallback(
    async (msg: RenderedMessage, text: string) => {
      const imapAcct =
        accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        accounts.find((a) => a.kind === "imap");
      if (!imapAcct) {
        toast.error("请先添加有效的 IMAP/SMTP 发件账户");
        throw new Error("no imap account");
      }
      const references = Array.from(
        new Set([
          ...(msg.header.references ?? []),
          ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
        ]),
      );
      const res = await api.sendEmail({
        account_id: imapAcct.id,
        to: [msg.reply_to?.trim() || msg.header.from_addr],
        subject: msg.header.subject.startsWith("回复")
          ? msg.header.subject
          : `回复：${msg.header.subject}`,
        text_body: text,
        in_reply_to: msg.header.rfc_message_id,
        references,
        draft_id: `qr_${msg.header.id}`,
      });
      toast.success(`快速回复已发送（${res.mode}）`);
      if (res.warning) {
        toast.warning(res.warning);
      }
      await refreshMessages();
    },
    [accounts, refreshMessages],
  );

  const handleSyncActive = useCallback(async () => {
    const targetId = activeAccountId ?? accounts.find((a) => a.kind === "imap")?.id ?? null;
    if (!targetId) {
      toast.info("尚未配置在线 IMAP 账户");
      return;
    }
    setSyncing(true);
    try {
      const res = await api.syncAccount(targetId);
      const filterNote = res.filters_matched > 0 ? `，规则命中 ${res.filters_matched} 封` : "";
      toast.success(`同步完成：扫描 ${res.folders_synced} 个文件夹，拉取 ${res.messages_fetched} 封${filterNote}`);
      await refreshMessages();
      await refreshShellAndAccounts();
    } catch (err) {
      toast.error(`同步失败：${String(err)}`);
    } finally {
      setSyncing(false);
    }
  }, [activeAccountId, accounts, refreshMessages, refreshShellAndAccounts]);

  const jumpToLabelFilter = (labelName: string) => {
    setActiveTabId("mail");
    setQuery("");
    setSpecialView(`label:${labelName}`);
    setActiveFolderId(null);
  };

  // Multi-Scheme Keyboard Shortcut Engine (Default / Outlook / Gmail) + Thunderbird Tab Shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);

      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      // Global shortcuts (work in all tabs)
      if (ctrl && key === "k") {
        e.preventDefault();
        setCmdkOpen((v) => !v);
        return;
      }
      if (ctrl && key === "w") {
        e.preventDefault();
        requestCloseTab(activeTabId);
        return;
      }
      if (ctrl && e.key === "Tab") {
        e.preventDefault();
        const idx = tabs.findIndex((t) => t.id === activeTabId);
        if (idx >= 0 && tabs.length > 1) {
          const nextIdx = e.shiftKey ? (idx - 1 + tabs.length) % tabs.length : (idx + 1) % tabs.length;
          setActiveTabId(tabs[nextIdx].id);
        }
        return;
      }
      if (ctrl && /^[1-9]$/.test(e.key)) {
        e.preventDefault();
        const num = Number(e.key);
        const dest = num === 9 ? tabs[tabs.length - 1] : tabs[num - 1];
        if (dest) setActiveTabId(dest.id);
        return;
      }
      if (ctrl && key === "n") {
        e.preventDefault();
        openComposeTab();
        return;
      }
      if (ctrl && e.shiftKey && key === "l") {
        e.preventDefault();
        setLayout((l) => (l === "right" ? "bottom" : "right"));
        return;
      }
      if (ctrl && e.shiftKey && (e.key === ">" || e.key === ".")) {
        e.preventDefault();
        setFontSize((s) => Math.min(20, s + 1));
        return;
      }
      if (ctrl && e.shiftKey && (e.key === "<" || e.key === ",")) {
        e.preventDefault();
        setFontSize((s) => Math.max(12, s - 1));
        return;
      }
      if (e.key === "F9") {
        e.preventDefault();
        void handleSyncActive();
        return;
      }
      if (e.key === "Escape") {
        setCmdkOpen(false);
        setTabContextMenu(null);
        setMailContextMenu(null);
        setDirtyCloseTabId(null);
        return;
      }

      if (inInput) return;

      const currentDetail =
        activeTab?.kind === "message" ? (tabDetails[activeTab.messageId] ?? null) : detail;

      // Outlook scheme modifier bindings
      if (shortcutScheme === "outlook") {
        if (ctrl && !e.shiftKey && key === "r" && currentDetail) {
          e.preventDefault();
          handleReplyAction("reply", currentDetail);
          return;
        }
        if (ctrl && e.shiftKey && key === "r" && currentDetail) {
          e.preventDefault();
          handleReplyAction("reply_all", currentDetail);
          return;
        }
        if (ctrl && key === "f" && currentDetail) {
          e.preventDefault();
          handleReplyAction("forward", currentDetail);
          return;
        }
        if (e.key === "Backspace" && currentDetail) {
          e.preventDefault();
          void handleMoveRole([currentDetail.header.id], "archive");
          return;
        }
      }

      // Single-key shortcuts on Mail or standalone Message tab
      if (activeTab?.kind !== "mail" && activeTab?.kind !== "message") return;

      if (e.key === "/") {
        e.preventDefault();
        setActiveTabId("mail");
        setTimeout(() => searchInputRef.current?.focus(), 0);
      } else if (shortcutScheme === "gmail" && key === "c") {
        e.preventDefault();
        openComposeTab();
      } else if ((key === "j" || e.key === "ArrowDown") && activeTab.kind === "mail") {
        e.preventDefault();
        const idx = messages.findIndex((m) => m.id === selectedId);
        if (idx >= 0 && idx + 1 < messages.length) setSelectedId(messages[idx + 1].id);
      } else if ((key === "k" || e.key === "ArrowUp") && activeTab.kind === "mail") {
        e.preventDefault();
        const idx = messages.findIndex((m) => m.id === selectedId);
        if (idx > 0) setSelectedId(messages[idx - 1].id);
      } else if (key === "e" && currentDetail) {
        e.preventDefault();
        void handleMoveRole([currentDetail.header.id], "archive");
      } else if ((e.key === "Delete" || (shortcutScheme === "gmail" && e.key === "#")) && currentDetail) {
        e.preventDefault();
        void handleMoveRole([currentDetail.header.id], "trash");
      } else if (key === "r" && !ctrl && currentDetail && shortcutScheme !== "outlook") {
        e.preventDefault();
        handleReplyAction("reply", currentDetail);
      } else if (key === "a" && !ctrl && currentDetail && shortcutScheme !== "outlook") {
        e.preventDefault();
        handleReplyAction("reply_all", currentDetail);
      } else if (key === "f" && !ctrl && currentDetail && shortcutScheme !== "outlook") {
        e.preventDefault();
        handleReplyAction("forward", currentDetail);
      } else if (key === "l" && !ctrl && currentDetail) {
        e.preventDefault();
        if (labels.length > 0) {
          setBulkLabelMenuOpen((v) => !v);
        } else {
          openSingletonTab("filters_labels");
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeTab,
    activeTabId,
    detail,
    handleReplyAction,
    handleSyncActive,
    labels.length,
    messages,
    openComposeTab,
    openSingletonTab,
    requestCloseTab,
    selectedId,
    shortcutScheme,
    tabDetails,
    tabs,
  ]);

  const toggleOperatorChip = (chip: string) => {
    setQuery((prev) => {
      if (prev.includes(chip)) return prev.replace(chip, "").replace(/\s+/g, " ").trim();
      return prev ? `${prev} ${chip}` : chip;
    });
  };

  const toggleCheck = (id: string) => {
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const cycleTheme = () => {
    setThemePref((cur) => (cur === "system" ? "light" : cur === "light" ? "dark" : "system"));
  };

  // Window control handlers (never blocked by decorum overlay!)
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
      void getCurrentWindow()
        .setFocus()
        .then(() => api.showSnapOverlay())
        .catch(() => {});
    }, 620);
  };
  const handleMaximizeMouseLeave = () => {
    if (snapTimerRef.current) window.clearTimeout(snapTimerRef.current);
  };

  const dirtyTab = tabs.find((t) => t.id === dirtyCloseTabId && t.kind === "compose");

  return (
    <div className="rf-app">
      <Toaster position="bottom-right" theme={resolvedTheme} richColors={false} />

      {/* Integrated 38px Frameless Titlebar + Thunderbird Multi-Tab Strip
          Only .rf-drag-spacer has data-tauri-drag-region so ALL buttons/tabs/inputs receive clicks cleanly. */}
      <header className="rf-titlebar">
        <button type="button" className="rf-btn-primary" onClick={() => openComposeTab()} title="新建邮件 (Ctrl+N)">
          <PenSquare size={13} strokeWidth={strokeW} />
          <span>写邮件</span>
        </button>

        <div className="rf-tabstrip-wrap">
          <div className="rf-tabs" role="tablist">
            {tabs.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={activeTabId === tab.id}
                className={`rf-tab${activeTabId === tab.id ? " active" : ""}`}
                onClick={() => setActiveTabId(tab.id)}
                onAuxClick={(e) => {
                  if (e.button === 1 && tab.closable) {
                    e.preventDefault();
                    requestCloseTab(tab.id);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setTabContextMenu({ tabId: tab.id, x: e.clientX, y: e.clientY });
                }}
                title={tab.title}
              >
                {tabIcon(tab, strokeW)}
                <span className="rf-tab-title">{tab.title}</span>
                {tab.kind === "compose" && tab.compose.dirty && <span className="rf-tab-dirty" title="未保存改动" />}
                {tab.closable && (
                  <span
                    className="rf-tab-close"
                    onClick={(e) => {
                      e.stopPropagation();
                      requestCloseTab(tab.id);
                    }}
                    title="关闭标签 (Ctrl+W)"
                  >
                    <X size={11} />
                  </span>
                )}
              </button>
            ))}
          </div>

          {tabs.length > 2 && (
            <div style={{ position: "relative" }}>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  setOverflowMenuOpen((v) => !v);
                }}
                title="所有已打开标签页"
              >
                <ChevronDown size={13} />
              </button>
              {overflowMenuOpen && (
                <div
                  className="rf-popover-menu"
                  style={{ position: "absolute", top: 32, left: 0 }}
                  onClick={(e) => e.stopPropagation()}
                >
                  {tabs.map((t, idx) => (
                    <button
                      key={t.id}
                      type="button"
                      className="rf-popover-item"
                      onClick={() => {
                        setActiveTabId(t.id);
                        setOverflowMenuOpen(false);
                      }}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6, overflow: "hidden" }}>
                        {tabIcon(t, strokeW)}
                        <span className="rf-tab-title">{t.title}</span>
                      </span>
                      <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>
                        Ctrl+{Math.min(idx + 1, 9)}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Dedicated empty drag spacer — double click maximizes/restores naturally via Tauri */}
        <div className="rf-drag-spacer" data-tauri-drag-region />

        <div className="rf-search-bar">
          <Search size={13} strokeWidth={strokeW} />
          <input
            ref={searchInputRef}
            className="rf-search-input"
            value={query}
            onFocus={() => {
              if (activeTabId !== "mail") setActiveTabId("mail");
            }}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索（中文、from:、label:）"
          />
          {query && (
            <button type="button" className="rf-icon-btn" style={{ width: 20, height: 20 }} onClick={() => setQuery("")}>
              <X size={12} />
            </button>
          )}
          <button type="button" className="rf-search-kbd" onClick={() => setCmdkOpen(true)} title="打开命令面板">
            Ctrl+K
          </button>
        </div>

        <div className="rf-titlebar-right">
          <button
            type="button"
            className={`rf-mcp-pill${activeTabId === "tab_mcp" ? " active" : ""}`}
            onClick={() => openSingletonTab("mcp")}
            title="打开 MCP 控制与审计标签页"
          >
            <span
              className={`rf-mcp-dot${
                status?.mcp_mode === "OFF" ? " off" : status?.mcp_mode === "RW" ? " rw" : ""
              }`}
            />
            <span>
              MCP {status ? status.mcp_endpoint.replace("127.0.0.1", "") : ":47291"} · {status?.mcp_mode ?? "RO"}
            </span>
          </button>

          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => void handleSyncActive()}
            title="立即同步 IMAP (F9)"
          >
            <RefreshCw size={14} strokeWidth={strokeW} className={syncing ? "spin" : undefined} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => setDensity((d) => (d === "compact" ? "comfortable" : "compact"))}
            title={density === "compact" ? "切换舒适密度 (74px)" : "切换紧凑密度 (46px)"}
          >
            {density === "compact" ? <Rows3 size={14} strokeWidth={strokeW} /> : <Rows2 size={14} strokeWidth={strokeW} />}
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => setLayout((l) => (l === "right" ? "bottom" : "right"))}
            title="切换右侧 / 底部阅读区 (Ctrl+Shift+L)"
          >
            {layout === "right" ? <Columns2 size={14} strokeWidth={strokeW} /> : <PanelBottom size={14} strokeWidth={strokeW} />}
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => setAccent((a) => (a === "blue" ? "copper" : "blue"))}
            title={accent === "blue" ? "当前 Macro 蓝（点击切换锈狐铜）" : "当前锈狐铜（点击切换 Macro 蓝）"}
          >
            <Palette size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={cycleTheme}
            title={`主题模式：${themePref === "system" ? "跟随系统" : themePref === "light" ? "浅色" : "深色"}（点击切换）`}
          >
            {themePref === "system" ? (
              <Monitor size={14} strokeWidth={strokeW} />
            ) : themePref === "light" ? (
              <Sun size={14} strokeWidth={strokeW} />
            ) : (
              <Moon size={14} strokeWidth={strokeW} />
            )}
          </button>

          <div className="rf-win-controls">
            <button type="button" className="rf-win-btn" onClick={handleMinimize} aria-label="最小化">
              <Minus size={14} />
            </button>
            <button
              type="button"
              className="rf-win-btn"
              onClick={handleToggleMax}
              onMouseEnter={handleMaximizeMouseEnter}
              onMouseLeave={handleMaximizeMouseLeave}
              aria-label={isMaximized ? "还原" : "最大化"}
              title="悬停显示 Windows 11 贴靠布局"
            >
              {isMaximized ? <Copy size={12} /> : <Square size={12} />}
            </button>
            <button type="button" className="rf-win-btn close" onClick={handleClose} aria-label="关闭">
              <X size={14} />
            </button>
          </div>
        </div>
      </header>

      {/* Main Body — Keep each Compose tab mounted with its own key to preserve isolated editor & undo stack */}
      <div className="rf-body">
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
                data={ctab.compose}
                accounts={accounts}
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
                  void refreshMessages();
                }}
              />
            </div>
          ))}
        {activeTab.kind === "compose" ? null : activeTab.kind === "message" ? (
          <ReadingPane
            detail={tabDetails[activeTab.messageId] ?? null}
            allLabels={labels}
            trustedSenders={trustedSenders}
            resolvedTheme={resolvedTheme}
            fontSize={fontSize}
            isStandaloneTab
            onZoom={(delta) => setFontSize((s) => Math.max(12, Math.min(20, s + delta)))}
            onSelectMessage={(id) => {
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "message" ? { ...t, messageId: id } : t)),
              );
            }}
            onReply={handleReplyAction}
            onMailto={(to, subject) => openComposeTab({ to, subject: subject ?? "" })}
            onQuickSend={handleQuickSend}
            onTrustSender={handleTrustSender}
            onToggleStar={(id, starred) => void handleToggleStar(id, starred)}
            onToggleRead={(id, read) => void handleToggleRead(id, read)}
            onToggleLabel={(mid, lbl, attach) => handleToggleLabel([mid], lbl, attach)}
            onClickLabelFilter={jumpToLabelFilter}
            onMoveRole={(id, role) => {
              void handleMoveRole([id], role);
              forceCloseTab(activeTab.id);
            }}
          />
        ) : activeTab.kind === "filters_labels" ? (
          <FiltersAndLabelsTab
            accounts={accounts}
            folders={allFolders}
            labels={labels}
            onDataChanged={() => {
              void refreshShellAndAccounts();
              void refreshMessages();
            }}
            onJumpToLabel={jumpToLabelFilter}
          />
        ) : activeTab.kind === "accounts_archive" ? (
          <AccountsAndArchiveTab
            section={activeTab.section}
            accounts={accounts}
            folders={allFolders}
            signatures={signaturesByAccount}
            onChangeSection={(sec) =>
              setTabs((prev) =>
                prev.map((t) => (t.id === activeTab.id && t.kind === "accounts_archive" ? { ...t, section: sec } : t)),
              )
            }
            onDataChanged={() => {
              void refreshShellAndAccounts();
              void refreshMessages();
            }}
            onSignatureSaved={() => void refreshShellAndAccounts()}
          />
        ) : activeTab.kind === "mcp" ? (
          <McpTab onPolicySaved={() => void refreshShellAndAccounts()} />
        ) : (
          /* Pinned Main "邮件" Tab */
          <>
            <aside className={`rf-rail${railCollapsed ? " collapsed" : ""}`}>
              <div>
                <div className="rf-rail-section-title" style={{ paddingTop: 2 }}>
                  {!railCollapsed && <span>视图</span>}
                  <button
                    type="button"
                    className="rf-icon-btn"
                    style={{ width: 22, height: 22 }}
                    onClick={() => setRailCollapsed((v) => !v)}
                    title={railCollapsed ? "展开侧栏" : "折叠侧栏"}
                  >
                    {railCollapsed ? <ChevronRight size={13} /> : <ChevronLeft size={13} />}
                  </button>
                </div>

                <button
                  type="button"
                  className={`rf-nav-item${specialView === "all" ? " active" : ""}`}
                  onClick={() => {
                    setSpecialView("all");
                    setActiveFolderId(null);
                  }}
                  title="全部邮件"
                >
                  <span className="rf-nav-left">
                    <Mail size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">全部邮件</span>}
                  </span>
                </button>
                <button
                  type="button"
                  className={`rf-nav-item${specialView === "unread" ? " active" : ""}`}
                  onClick={() => {
                    setSpecialView("unread");
                    setActiveFolderId(null);
                  }}
                  title="未读邮件"
                >
                  <span className="rf-nav-left">
                    <MailOpen size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">未读邮件</span>}
                  </span>
                </button>
                <button
                  type="button"
                  className={`rf-nav-item${specialView === "starred" ? " active" : ""}`}
                  onClick={() => {
                    setSpecialView("starred");
                    setActiveFolderId(null);
                  }}
                  title="星标邮件"
                >
                  <span className="rf-nav-left">
                    <Star size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">星标邮件</span>}
                  </span>
                </button>

                {/* Accounts + Folders */}
                {accounts.map((acct) => {
                  const folders = foldersByAccount[acct.id] ?? [];
                  return (
                    <div key={acct.id} style={{ marginTop: 6 }}>
                      {!railCollapsed && (
                        <div className="rf-rail-section-title">
                          <span className="rf-nav-label" title={acct.email}>
                            {acct.kind === "local_archive" ? acct.display_name : acct.email}
                          </span>
                          <span className="rf-badge-tag">
                            {acct.kind === "local_archive" ? "归档" : "IMAP"}
                          </span>
                        </div>
                      )}
                      {folders.map((fld) => (
                        <button
                          key={fld.id}
                          type="button"
                          className={`rf-nav-item${!specialView && activeFolderId === fld.id ? " active" : ""}`}
                          onClick={() => {
                            setSpecialView(null);
                            setActiveAccountId(acct.id);
                            setActiveFolderId(fld.id);
                          }}
                          title={`${acct.display_name} / ${fld.display_name}`}
                        >
                          <span className="rf-nav-left">
                            {roleIcon(fld.role, strokeW)}
                            {!railCollapsed && <span className="rf-nav-label">{fld.display_name}</span>}
                          </span>
                          {!railCollapsed && fld.unread_count > 0 && (
                            <span className="rf-badge-count">{fld.unread_count}</span>
                          )}
                        </button>
                      ))}
                    </div>
                  );
                })}

                {/* Colored Labels Group */}
                <div style={{ marginTop: 8 }}>
                  <div className="rf-rail-section-title">
                    {!railCollapsed && <span>标签</span>}
                    <button
                      type="button"
                      className="rf-icon-btn"
                      style={{ width: 22, height: 22 }}
                      onClick={() => openSingletonTab("filters_labels")}
                      title="管理标签与邮件过滤器"
                    >
                      <Plus size={12} />
                    </button>
                  </div>
                  {labels.map((lbl) => (
                    <button
                      key={lbl.id}
                      type="button"
                      className={`rf-nav-item${specialView === `label:${lbl.name}` ? " active" : ""}`}
                      onClick={() => jumpToLabelFilter(lbl.name)}
                      title={`${lbl.name} (${lbl.total_count} 封)`}
                    >
                      <span className="rf-nav-left">
                        <span className="rf-label-dot" style={{ background: lbl.color }} />
                        {!railCollapsed && <span className="rf-nav-label">{lbl.name}</span>}
                      </span>
                      {!railCollapsed && lbl.total_count > 0 && (
                        <span className="rf-badge-count">
                          {lbl.unread_count > 0 ? `${lbl.unread_count}/${lbl.total_count}` : lbl.total_count}
                        </span>
                      )}
                    </button>
                  ))}
                </div>
              </div>

              <div className="rf-rail-footer">
                <button
                  type="button"
                  className="rf-nav-item"
                  onClick={() => openSingletonTab("filters_labels")}
                  title="过滤器与标签管理"
                >
                  <span className="rf-nav-left">
                    <Filter size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">过滤器与标签</span>}
                  </span>
                </button>
                <button
                  type="button"
                  className="rf-nav-item"
                  onClick={() => openSingletonTab("accounts_archive", "accounts")}
                  title="添加与管理 IMAP/SMTP 账户"
                >
                  <span className="rf-nav-left">
                    <Plus size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">账户管理</span>}
                  </span>
                </button>
                <button
                  type="button"
                  className="rf-nav-item"
                  onClick={() => openSingletonTab("accounts_archive", "archive")}
                  title="导入 Thunderbird mbox / 开放归档"
                >
                  <span className="rf-nav-left">
                    <FolderInput size={15} strokeWidth={strokeW} />
                    {!railCollapsed && <span className="rf-nav-label">导入 mbox / 归档</span>}
                  </span>
                </button>
                {!railCollapsed && (
                  <div className="rf-rail-meta">
                    <div>RustyFox · {status?.arch ?? "aarch64"}</div>
                    <div>.eml SSOT · {shortcutScheme.toUpperCase()}</div>
                  </div>
                )}
              </div>
            </aside>

            {/* Resizable Message List + Preview Reading Pane */}
            <Group
              key={layout}
              orientation={layout === "right" ? "horizontal" : "vertical"}
              className="rf-split-root"
            >
              <Panel defaultSize={layout === "right" ? "35%" : "42%"} minSize="22%" maxSize="65%">
                <section className="rf-list-pane">
                  <div className="rf-list-toolbar">
                    <strong style={{ fontSize: 13 }}>{activeFolderLabel}</strong>
                    <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                      {isDraftsView
                        ? `${drafts.length} 份草稿`
                        : messages.length < totalMessages
                          ? `${messages.length} / ${totalMessages} 封`
                          : `${totalMessages} 封`}
                    </span>
                  </div>

                  {!isDraftsView && (
                    <div className="rf-filter-chips">
                      <button
                        type="button"
                        className={`rf-chip${query.includes("is:unread") ? " active" : ""}`}
                        onClick={() => toggleOperatorChip("is:unread")}
                      >
                        is:unread
                      </button>
                      <button
                        type="button"
                        className={`rf-chip${query.includes("has:attachment") ? " active" : ""}`}
                        onClick={() => toggleOperatorChip("has:attachment")}
                      >
                        has:attachment
                      </button>
                      <button
                        type="button"
                        className={`rf-chip${query.includes("is:starred") ? " active" : ""}`}
                        onClick={() => toggleOperatorChip("is:starred")}
                      >
                        is:starred
                      </button>
                    </div>
                  )}

                  {checkedIds.size > 0 && !isDraftsView && (
                    <div className="rf-bulk-bar">
                      <span className="tabular">已选 {checkedIds.size} 封</span>
                      <div style={{ display: "flex", gap: 4, position: "relative" }}>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          onClick={(e) => {
                            e.stopPropagation();
                            setBulkLabelMenuOpen((v) => !v);
                          }}
                        >
                          <Tag size={11} />
                          <span>贴标</span>
                        </button>
                        {bulkLabelMenuOpen && (
                          <div
                            className="rf-popover-menu"
                            style={{ position: "absolute", top: 30, left: 0 }}
                            onClick={(e) => e.stopPropagation()}
                          >
                            {labels.map((l) => (
                              <button
                                key={l.id}
                                type="button"
                                className="rf-popover-item"
                                onClick={() => {
                                  void handleToggleLabel(Array.from(checkedIds), l.name, true);
                                  setBulkLabelMenuOpen(false);
                                }}
                              >
                                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                                  <span className="rf-label-dot" style={{ background: l.color }} />
                                  <span>{l.name}</span>
                                </span>
                              </button>
                            ))}
                          </div>
                        )}
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          onClick={() => void handleMoveRole(Array.from(checkedIds), "archive")}
                        >
                          归档
                        </button>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          onClick={() => void handleMoveRole(Array.from(checkedIds), "trash")}
                        >
                          删除
                        </button>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          onClick={() => setCheckedIds(new Set())}
                        >
                          取消
                        </button>
                      </div>
                    </div>
                  )}

                  {listCount === 0 ? (
                    <div className="rf-empty-state">
                      <div>{isDraftsView ? "草稿箱为空" : "当前视图暂无邮件"}</div>
                      <div style={{ display: "flex", gap: 8 }}>
                        <button
                          type="button"
                          className="rf-btn-primary"
                          onClick={() =>
                            isDraftsView ? openComposeTab() : openSingletonTab("accounts_archive", "accounts")
                          }
                        >
                          {isDraftsView ? "新建邮件" : "添加 IMAP 账户"}
                        </button>
                        {!isDraftsView && (
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => openSingletonTab("accounts_archive", "archive")}
                          >
                            导入 Thunderbird mbox
                          </button>
                        )}
                      </div>
                    </div>
                  ) : (
                    <div ref={listScrollRef} className="rf-list-scroll">
                      <div style={{ height: `${virtualizer.getTotalSize()}px`, position: "relative", width: "100%" }}>
                        {virtualItems.map((vRow) => {
                          if (isDraftsView) {
                            const d = drafts[vRow.index];
                            return (
                              <div
                                key={d.id}
                                className="rf-mail-row"
                                style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                                onClick={() =>
                                  openComposeTab({
                                    draftId: d.id,
                                    accountId: d.account_id,
                                    to: d.to_addrs,
                                    cc: d.cc_addrs,
                                    bcc: d.bcc_addrs,
                                    subject: d.subject,
                                    htmlBody: d.html_body || `<p>${d.text_body}</p>`,
                                    textBody: d.text_body,
                                    inReplyTo: d.in_reply_to,
                                    title: d.subject || "未命名草稿",
                                  })
                                }
                              >
                                <div className="rf-mail-top">
                                  <span className="rf-mail-sender">
                                    [草稿] {d.to_addrs || "(未填收件人)"}
                                  </span>
                                  <div className="rf-mail-time">
                                    <span className="rf-mail-time-text tabular mono">{formatShortDate(d.updated_at)}</span>
                                    <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                                      <button
                                        type="button"
                                        className="rf-icon-btn"
                                        style={{ width: 22, height: 22 }}
                                        onClick={() => {
                                          void api.deleteDraft(d.id).then(() => {
                                            toast.success("已删除草稿");
                                            void refreshMessages();
                                          });
                                        }}
                                        title="删除草稿"
                                      >
                                        <Trash2 size={12} />
                                      </button>
                                    </span>
                                  </div>
                                </div>
                                <div className="rf-mail-subject">{d.subject || "(无主题)"}</div>
                                <div className="rf-mail-snippet">{d.text_body}</div>
                              </div>
                            );
                          }

                          const m = messages[vRow.index];
                          const isSelected = m.id === selectedId;
                          const isChecked = checkedIds.has(m.id);
                          const msgLabels = labelsByMsg[m.id] ?? [];

                          return (
                            <div
                              key={m.id}
                              className={`rf-mail-row${isSelected ? " selected" : ""}${m.is_read ? "" : " unread"}`}
                              style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                              onClick={() => {
                                setSelectedId(m.id);
                                if (!m.is_read) void handleToggleRead(m.id, true);
                              }}
                              onDoubleClick={() => openMessageTab(m.id, m.subject)}
                              onAuxClick={(e) => {
                                if (e.button === 1) {
                                  e.preventDefault();
                                  openMessageTab(m.id, m.subject);
                                }
                              }}
                              onContextMenu={(e) => {
                                e.preventDefault();
                                setSelectedId(m.id);
                                setMailContextMenu({ msg: m, x: e.clientX, y: e.clientY });
                              }}
                            >
                              <div className="rf-mail-top">
                                <div className="rf-mail-sender-wrap">
                                  <input
                                    type="checkbox"
                                    checked={isChecked}
                                    onClick={(e) => e.stopPropagation()}
                                    onChange={() => toggleCheck(m.id)}
                                    aria-label={`选择 ${m.subject}`}
                                  />
                                  {!m.is_read && <span className="rf-unread-dot" />}
                                  <span className="rf-mail-sender">{m.from_name || m.from_addr}</span>
                                </div>

                                <div className="rf-mail-time">
                                  <span className="rf-mail-time-text tabular mono">
                                    {m.has_attachment && <Paperclip size={11} style={{ marginRight: 3 }} />}
                                    {m.is_starred && <Star size={11} fill="#d97706" color="#d97706" style={{ marginRight: 3 }} />}
                                    {formatShortDate(m.date_ts)}
                                  </span>
                                  <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                                    <button
                                      type="button"
                                      className="rf-icon-btn"
                                      style={{ width: 22, height: 22 }}
                                      onClick={() => void handleToggleStar(m.id, !m.is_starred)}
                                      title="星标"
                                    >
                                      <Star size={12} fill={m.is_starred ? "#d97706" : "none"} />
                                    </button>
                                    <button
                                      type="button"
                                      className="rf-icon-btn"
                                      style={{ width: 22, height: 22 }}
                                      onClick={() => void handleMoveRole([m.id], "archive")}
                                      title="归档"
                                    >
                                      <Archive size={12} />
                                    </button>
                                    <button
                                      type="button"
                                      className="rf-icon-btn"
                                      style={{ width: 22, height: 22 }}
                                      onClick={() => void handleMoveRole([m.id], "trash")}
                                      title="删除"
                                    >
                                      <Trash2 size={12} />
                                    </button>
                                  </span>
                                </div>
                              </div>

                              <div className="rf-mail-subject-line">
                                <span className="rf-mail-subject">{m.subject}</span>
                                {msgLabels.slice(0, 2).map((lbl) => (
                                  <span
                                    key={lbl.id}
                                    className="rf-label-pill"
                                    style={{ ["--lbl-color" as string]: lbl.color }}
                                  >
                                    {lbl.name}
                                  </span>
                                ))}
                              </div>
                              <div className="rf-mail-snippet">{m.snippet}</div>
                            </div>
                          );
                        })}
                      </div>
                      {!isDraftsView && (hasMoreMessages || loadingMore) && (
                        <div style={{ display: "flex", justifyContent: "center", padding: "10px 0" }}>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={loadingMore}
                            onClick={() => void loadMoreMessages()}
                          >
                            {loadingMore ? "加载中..." : `加载更多（已显示 ${messages.length} / ${totalMessages}）`}
                          </button>
                        </div>
                      )}
                    </div>
                  )}
                </section>
              </Panel>

              <Separator className={layout === "right" ? "rf-resize-handle-v" : "rf-resize-handle-h"} />

              <Panel minSize="30%">
                <ReadingPane
                  detail={detail}
                  allLabels={labels}
                  trustedSenders={trustedSenders}
                  resolvedTheme={resolvedTheme}
                  fontSize={fontSize}
                  onZoom={(delta) => setFontSize((s) => Math.max(12, Math.min(20, s + delta)))}
                  onSelectMessage={(id) => setSelectedId(id)}
                  onOpenInTab={openMessageTab}
                  onReply={handleReplyAction}
                  onMailto={(to, subject) => openComposeTab({ to, subject: subject ?? "" })}
                  onQuickSend={handleQuickSend}
                  onTrustSender={handleTrustSender}
                  onToggleStar={(id, starred) => void handleToggleStar(id, starred)}
                  onToggleRead={(id, read) => void handleToggleRead(id, read)}
                  onToggleLabel={(mid, lbl, attach) => handleToggleLabel([mid], lbl, attach)}
                  onClickLabelFilter={jumpToLabelFilter}
                  onMoveRole={(id, role) => void handleMoveRole([id], role)}
                />
              </Panel>
            </Group>
          </>
        )}
      </div>

      {/* Tab Right-Click Context Menu */}
      {tabContextMenu && (
        <div
          className="rf-popover-menu"
          style={{ left: tabContextMenu.x, top: tabContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            className="rf-popover-item"
            disabled={tabContextMenu.tabId === "mail"}
            onClick={() => {
              requestCloseTab(tabContextMenu.tabId);
              setTabContextMenu(null);
            }}
          >
            <span>关闭当前标签</span>
            <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>Ctrl+W</span>
          </button>
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              closeOtherTabs(tabContextMenu.tabId);
              setTabContextMenu(null);
            }}
          >
            <span>关闭其他标签</span>
          </button>
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              closeTabsToRight(tabContextMenu.tabId);
              setTabContextMenu(null);
            }}
          >
            <span>关闭右侧标签</span>
          </button>
        </div>
      )}

      {/* Mail List Row Right-Click Context Menu */}
      {mailContextMenu && (
        <div
          className="rf-popover-menu"
          style={{ left: mailContextMenu.x, top: mailContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              openMessageTab(mailContextMenu.msg.id, mailContextMenu.msg.subject);
              setMailContextMenu(null);
            }}
          >
            <span>在新标签页中打开</span>
          </button>
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              void handleToggleRead(mailContextMenu.msg.id, !mailContextMenu.msg.is_read);
              setMailContextMenu(null);
            }}
          >
            <span>{mailContextMenu.msg.is_read ? "标为未读" : "标为已读"}</span>
          </button>
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              void handleToggleStar(mailContextMenu.msg.id, !mailContextMenu.msg.is_starred);
              setMailContextMenu(null);
            }}
          >
            <span>{mailContextMenu.msg.is_starred ? "取消星标" : "加星标"}</span>
          </button>
          <div className="rf-popover-sep" />
          {labels.slice(0, 5).map((lbl) => {
            const has = (labelsByMsg[mailContextMenu.msg.id] ?? []).some((x) => x.id === lbl.id);
            return (
              <button
                key={lbl.id}
                type="button"
                className="rf-popover-item"
                onClick={() => {
                  void handleToggleLabel([mailContextMenu.msg.id], lbl.name, !has);
                  setMailContextMenu(null);
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  <span className="rf-label-dot" style={{ background: lbl.color }} />
                  <span>{has ? `移除「${lbl.name}」` : `贴标「${lbl.name}」`}</span>
                </span>
              </button>
            );
          })}
          <div className="rf-popover-sep" />
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              void handleMoveRole([mailContextMenu.msg.id], "archive");
              setMailContextMenu(null);
            }}
          >
            <span>归档</span>
          </button>
          <button
            type="button"
            className="rf-popover-item"
            onClick={() => {
              void handleMoveRole([mailContextMenu.msg.id], "trash");
              setMailContextMenu(null);
            }}
          >
            <span>移至已删除</span>
          </button>
          {activeFolder?.role === "trash" && (
            <button
              type="button"
              className="rf-popover-item"
              onClick={() => {
                const targetId = mailContextMenu.msg.id;
                setMailContextMenu(null);
                void api
                  .deleteMessagesPermanently([targetId])
                  .then(() => {
                    toast.success("已永久删除");
                    void refreshMessages();
                    void refreshShellAndAccounts();
                  })
                  .catch((err) => {
                    toast.error(`彻底删除失败：${String(err)}`);
                  });
              }}
            >
              <span>彻底删除</span>
            </button>
          )}
        </div>
      )}

      {/* Unsaved Compose Tab Close Confirmation */}
      {dirtyTab && dirtyTab.kind === "compose" && (
        <div className="rf-modal-backdrop" onClick={() => !savingDirtyTab && setDirtyCloseTabId(null)}>
          <div className="rf-modal-box" role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
            <strong style={{ fontSize: 14 }}>草稿尚未保存</strong>
            <div style={{ fontSize: 12.5, color: "var(--ink-secondary)" }}>
              标签页「{dirtyTab.title}」存在未保存的编辑内容，关闭前是否存入草稿箱？
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={savingDirtyTab}
                onClick={() => setDirtyCloseTabId(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="rf-btn-danger"
                disabled={savingDirtyTab}
                onClick={() => {
                  const id = dirtyTab.id;
                  setDirtyCloseTabId(null);
                  forceCloseTab(id);
                }}
              >
                丢弃并关闭
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={savingDirtyTab}
                onClick={() => {
                  const c = dirtyTab.compose;
                  const id = dirtyTab.id;
                  setSavingDirtyTab(true);
                  void api
                    .saveDraft({
                      id: c.draftId ?? null,
                      account_id: c.accountId,
                      to_addrs: c.to,
                      cc_addrs: c.cc,
                      bcc_addrs: c.bcc,
                      subject: c.subject,
                      html_body: c.htmlBody,
                      text_body: c.textBody,
                      in_reply_to: c.inReplyTo ?? null,
                    })
                    .then(() => {
                      toast.success("已存入草稿箱");
                      setDirtyCloseTabId(null);
                      forceCloseTab(id);
                      void refreshMessages();
                    })
                    .catch((err) => {
                      toast.error(`保存草稿失败，标签页未关闭：${String(err)}`);
                    })
                    .finally(() => {
                      setSavingDirtyTab(false);
                    });
                }}
              >
                {savingDirtyTab ? "保存中..." : "存草稿并关闭"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Window Close Unsaved Drafts Confirmation */}
      {windowCloseConfirmOpen && (
        <div
          className="rf-modal-backdrop"
          onClick={() => !savingWindowClose && setWindowCloseConfirmOpen(false)}
        >
          <div className="rf-modal-box" role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
            <strong style={{ fontSize: 14 }}>存在未保存的写信标签页</strong>
            <div style={{ fontSize: 12.5, color: "var(--ink-secondary)" }}>
              当前有 {tabs.filter((t) => t.kind === "compose" && t.compose.dirty).length} 个写信标签页包含未保存内容，是否在退出前全部存入草稿箱？
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={savingWindowClose}
                onClick={() => setWindowCloseConfirmOpen(false)}
              >
                取消
              </button>
              <button
                type="button"
                className="rf-btn-danger"
                disabled={savingWindowClose}
                onClick={() => {
                  allowWindowCloseRef.current = true;
                  setWindowCloseConfirmOpen(false);
                  if (isTauriRuntime()) void getCurrentWindow().destroy();
                }}
              >
                丢弃全部并退出
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={savingWindowClose}
                onClick={() => {
                  const dirtyCompose = tabs.filter(
                    (t): t is Extract<WorkspaceTab, { kind: "compose" }> =>
                      t.kind === "compose" && t.compose.dirty,
                  );
                  setSavingWindowClose(true);
                  void (async () => {
                    try {
                      for (const t of dirtyCompose) {
                        const c = t.compose;
                        await api.saveDraft({
                          id: c.draftId ?? null,
                          account_id: c.accountId,
                          to_addrs: c.to,
                          cc_addrs: c.cc,
                          bcc_addrs: c.bcc,
                          subject: c.subject,
                          html_body: c.htmlBody,
                          text_body: c.textBody,
                          in_reply_to: c.inReplyTo ?? null,
                        });
                      }
                      allowWindowCloseRef.current = true;
                      setWindowCloseConfirmOpen(false);
                      if (isTauriRuntime()) await getCurrentWindow().destroy();
                    } catch (err) {
                      toast.error(`保存草稿失败，已取消退出：${String(err)}`);
                    } finally {
                      setSavingWindowClose(false);
                    }
                  })();
                }}
              >
                {savingWindowClose ? "保存中..." : "全部存草稿并退出"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Command Palette (Ctrl+K) */}
      <CommandPalette
        open={cmdkOpen}
        onClose={() => setCmdkOpen(false)}
        themePref={themePref}
        density={density}
        accent={accent}
        layout={layout}
        shortcutScheme={shortcutScheme}
        onCompose={() => openComposeTab()}
        onSync={() => void handleSyncActive()}
        onCycleTheme={cycleTheme}
        onToggleDensity={() => setDensity((d) => (d === "compact" ? "comfortable" : "compact"))}
        onToggleAccent={() => setAccent((a) => (a === "blue" ? "copper" : "blue"))}
        onToggleLayout={() => setLayout((l) => (l === "right" ? "bottom" : "right"))}
        onCycleShortcuts={() =>
          setShortcutScheme((s) => (s === "default" ? "outlook" : s === "outlook" ? "gmail" : "default"))
        }
        onOpenMcpTab={() => openSingletonTab("mcp")}
        onOpenAccountsTab={() => openSingletonTab("accounts_archive", "accounts")}
        onOpenArchiveTab={() => openSingletonTab("accounts_archive", "archive")}
        onOpenFiltersTab={() => openSingletonTab("filters_labels")}
        onRebuildIndex={() => {
          void api.rebuildIndex().then((st) => {
            toast.success(`已从 .eml 目录树重建索引（${st.imported} 封）`);
            void refreshMessages();
          });
        }}
      />
    </div>
  );
}

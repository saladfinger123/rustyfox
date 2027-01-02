import { useCallback, useEffect, useState } from "react";
import { api, isTauriRuntime } from "../api";
import { resolveLanguage } from "../i18n";
import { resolveMotionMode } from "../motion/tokens";
import type {
  AccentMode,
  ComposeAutoSaveSecs,
  DensityMode,
  FolderSortMode,
  LanguagePreference,
  MailSortBy,
  MarkReadDelayMs,
  MotionPreference,
  PaneLayout,
  PinnedSidebarItem,
  RemoteImagePolicy,
  ResolvedLanguage,
  ResolvedMotion,
  ResolvedTheme,
  ShortcutScheme,
  TaskbarBadgeMode,
  ThemePreference,
  UndoSendSecs,
} from "../types";
import { getPreviewQueryParam, readStored } from "../utils/mail";
import { remapFolderIdMapRecords, remapPinnedItems } from "../utils/folderRedirects";

function readBooleanStored(key: string, fallback: boolean): boolean {
  try {
    const val = localStorage.getItem(key);
    if (val === "true") return true;
    if (val === "false") return false;
  } catch {
    // Ignore storage errors
  }
  return fallback;
}

function readAutoSaveSecs(): ComposeAutoSaveSecs {
  try {
    const raw = localStorage.getItem("rf.composeAutoSaveSecs");
    if (raw !== null) {
      const n = Number(raw);
      if (n === 0 || n === 15 || n === 30 || n === 60) return n;
    }
  } catch {
    // Ignore storage errors
  }
  return 30;
}

function readFontSize(): number {
  try {
    const n = Number(localStorage.getItem("rf.fontSize"));
    if (n >= 12 && n <= 20) return n;
  } catch {
    // Ignore storage errors
  }
  return 14;
}

export function readMarkReadDelayMs(): MarkReadDelayMs {
  try {
    const raw = localStorage.getItem("rf.markReadDelayMs");
    if (raw !== null) {
      const n = Number(raw);
      if (n === 0 || n === 2000 || n === 5000 || n === -1) return n;
    }
    // Migrate from legacy rf.markReadOnSelect preference if present
    const legacy = localStorage.getItem("rf.markReadOnSelect");
    if (legacy === "manual") return -1;
    if (legacy === "delay_1s") return 2000;
    if (legacy === "immediate") return 0;
    // Preserve legacy implicit 0ms default for existing users upgrading from builds
    // before rf.markReadDelayMs was written, while giving brand-new users 2000ms.
    if (localStorage.getItem("rf.themePref") !== null) {
      return 0;
    }
  } catch {
    // Ignore storage errors
  }
  return 2000;
}

function readDefaultAccent(): AccentMode {
  const qp = getPreviewQueryParam("accent");
  if (qp === "blue" || qp === "copper") return qp;
  try {
    const stored = localStorage.getItem("rf.accent");
    if (stored === "blue" || stored === "copper") return stored;
    // Existing users upgrading from builds before Direction B keep their previous blue default.
    if (localStorage.getItem("rf.themePref") !== null) {
      return "blue";
    }
  } catch {
    // Ignore storage errors
  }
  return "copper";
}

function readUndoSendSecs(): UndoSendSecs {
  try {
    const raw = localStorage.getItem("rf.undoSendSecs");
    if (raw !== null) {
      const n = Number(raw);
      if (n === 0 || n === 5 || n === 10) return n;
    }
  } catch {
    // Ignore storage errors
  }
  return 5;
}

function readDefaultSendAccountId(): string | null {
  try {
    const val = localStorage.getItem("rf.defaultSendAccountId");
    if (val && val.trim().length > 0) return val;
  } catch {
    // Ignore storage errors
  }
  return null;
}

function readFolderManualOrders(): Record<string, string[]> {
  return readStringArrayMap("rf.folderManualOrders");
}

function readBoolMap(key: string): Record<string, boolean> {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Record<string, boolean> = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof v === "boolean") out[k] = v;
    }
    return out;
  } catch {
    return {};
  }
}

function readStringMap(key: string): Record<string, string> {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof v === "string" && v.trim().length > 0) out[k] = v;
    }
    return out;
  } catch {
    return {};
  }
}

function readStringArray(key: string): string[] {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((x): x is string => typeof x === "string" && x.length > 0);
  } catch {
    return [];
  }
}

function readStringArrayMap(key: string): Record<string, string[]> {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: Record<string, string[]> = {};
    for (const [k, list] of Object.entries(parsed as Record<string, unknown>)) {
      if (Array.isArray(list)) {
        out[k] = list.filter((x): x is string => typeof x === "string" && x.length > 0);
      }
    }
    return out;
  } catch {
    return {};
  }
}

function readRailWidth(): number {
  try {
    const n = Number(localStorage.getItem("rf.railWidth"));
    if (Number.isFinite(n) && n >= 180 && n <= 420) return Math.round(n);
  } catch {
    // Ignore storage errors
  }
  return 224;
}

function readSplitRatio(key: string, fallback: number): number {
  try {
    const n = Number(localStorage.getItem(key));
    if (Number.isFinite(n) && n >= 22 && n <= 65) return Math.round(n * 10) / 10;
  } catch {
    // Ignore storage errors
  }
  return fallback;
}

const PINNABLE_VIEWS = new Set(["unified_inbox", "all", "unread", "starred", "has_attachment", "today"]);

function readPinnedItems(): PinnedSidebarItem[] {
  try {
    const raw = localStorage.getItem("rf.pinnedItems");
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const out: PinnedSidebarItem[] = [];
    for (const item of parsed) {
      if (!item || typeof item !== "object") continue;
      const obj = item as Record<string, unknown>;
      if (obj.kind === "view" && typeof obj.id === "string" && PINNABLE_VIEWS.has(obj.id)) {
        out.push({
          kind: "view",
          id: obj.id as "unified_inbox" | "all" | "unread" | "starred" | "has_attachment" | "today",
        });
      } else if (
        obj.kind === "folder" &&
        typeof obj.accountId === "string" &&
        obj.accountId.length > 0 &&
        typeof obj.folderId === "string" &&
        obj.folderId.length > 0
      ) {
        out.push({ kind: "folder", accountId: obj.accountId, folderId: obj.folderId });
      } else if (
        obj.kind === "label" &&
        typeof obj.labelId === "string" &&
        obj.labelId.length > 0 &&
        typeof obj.labelName === "string" &&
        obj.labelName.length > 0
      ) {
        out.push({ kind: "label", labelId: obj.labelId, labelName: obj.labelName });
      }
    }
    return out;
  } catch {
    return [];
  }
}

export function useSettings() {
  const [languagePref, setLanguagePref] = useState<LanguagePreference>(() => {
    const qp = getPreviewQueryParam("lang")?.toLowerCase();
    if (qp === "en" || qp === "en-us") return "en-US";
    if (qp === "zh" || qp === "zh-cn") return "zh-CN";
    if (qp === "system") return "system";
    return readStored("rf.language", ["system", "zh-CN", "en-US"] as const, "system");
  });
  const [systemLang, setSystemLang] = useState<string>(() =>
    typeof navigator !== "undefined" ? navigator.language || navigator.languages?.[0] || "zh-CN" : "zh-CN",
  );
  const resolvedLanguage: ResolvedLanguage = resolveLanguage(languagePref, systemLang);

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

  const [motionPref, setMotionPref] = useState<MotionPreference>(() => {
    const qp = getPreviewQueryParam("motion");
    if (qp === "system" || qp === "full" || qp === "reduced" || qp === "off") return qp;
    return readStored("rf.motionPref", ["system", "full", "reduced", "off"] as const, "system");
  });
  const [systemReducedMotion, setSystemReducedMotion] = useState<boolean>(() =>
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-reduced-motion: reduce)").matches
      : false,
  );
  const resolvedMotion: ResolvedMotion = resolveMotionMode(motionPref, systemReducedMotion);

  const [accent, setAccent] = useState<AccentMode>(readDefaultAccent);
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
  const [fontSize, setFontSizeState] = useState<number>(readFontSize);

  const [collapseQuotesDefault, setCollapseQuotesDefault] = useState<boolean>(() =>
    readBooleanStored("rf.collapseQuotesDefault", true),
  );
  const [headerExpanded, setHeaderExpanded] = useState<boolean>(() =>
    readBooleanStored("rf.headerExpanded", false),
  );
  const [darkSafePaper, setDarkSafePaper] = useState<boolean>(() =>
    readBooleanStored("rf.darkSafePaper", false),
  );
  const [remoteImagePolicy, setRemoteImagePolicy] = useState<RemoteImagePolicy>(() => {
    const qp = getPreviewQueryParam("remoteImages");
    if (qp === "trusted_only" || qp === "always") return qp;
    return readStored("rf.remoteImagePolicy", ["trusted_only", "always"] as const, "trusted_only");
  });
  const [blockTrackingPixels, setBlockTrackingPixels] = useState<boolean>(() => {
    const qp = getPreviewQueryParam("blockTrackers");
    if (qp === "1" || qp === "true") return true;
    if (qp === "0" || qp === "false") return false;
    return readBooleanStored("rf.blockTrackingPixels", true);
  });
  const [markReadDelayMs, setMarkReadDelayMs] = useState<MarkReadDelayMs>(readMarkReadDelayMs);
  const [confirmShortcutSend, setConfirmShortcutSend] = useState<boolean>(() =>
    readBooleanStored("rf.confirmShortcutSend", false),
  );
  const [composeAutoSaveSecs, setComposeAutoSaveSecs] = useState<ComposeAutoSaveSecs>(readAutoSaveSecs);
  const [undoSendSecs, setUndoSendSecs] = useState<UndoSendSecs>(readUndoSendSecs);
  const [defaultSendAccountId, setDefaultSendAccountId] = useState<string | null>(readDefaultSendAccountId);
  const [conversationMode, setConversationMode] = useState<boolean>(() => {
    const qp = getPreviewQueryParam("conv");
    if (qp === "1" || qp === "true") return true;
    if (qp === "0" || qp === "false") return false;
    return readBooleanStored("rf.conversationMode", false);
  });
  const [mailSort, setMailSort] = useState<MailSortBy>(() =>
    readStored("rf.mailSort", ["date_desc", "date_asc", "from_asc", "subject_asc", "size_desc"] as const, "date_desc"),
  );
  const [folderSortMode, setFolderSortMode] = useState<FolderSortMode>(() =>
    readStored(
      "rf.folderSortMode",
      ["default", "name_asc", "name_desc", "unread_desc", "manual"] as const,
      "default",
    ),
  );
  const [folderManualOrders, setFolderManualOrders] = useState<Record<string, string[]>>(
    readFolderManualOrders,
  );
  const [railWidth, setRailWidthState] = useState<number>(readRailWidth);
  const [collapsedAccounts, setCollapsedAccounts] = useState<Record<string, boolean>>(() =>
    readBoolMap("rf.collapsedAccounts"),
  );
  const [collapsedParents, setCollapsedParents] = useState<Record<string, boolean>>(() =>
    readBoolMap("rf.collapsedParents"),
  );
  const [viewsCollapsed, setViewsCollapsed] = useState<boolean>(() =>
    readBooleanStored("rf.viewsCollapsed", false),
  );
  const [labelsCollapsed, setLabelsCollapsed] = useState<boolean>(() =>
    readBooleanStored("rf.labelsCollapsed", false),
  );
  const [footerExpanded, setFooterExpanded] = useState<boolean>(() => {
    const qp = getPreviewQueryParam("footerExpanded");
    if (qp === "1" || qp === "true") return true;
    if (qp === "0" || qp === "false") return false;
    return readBooleanStored("rf.footerExpanded", false);
  });
  const [accountOrder, setAccountOrder] = useState<string[]>(() =>
    readStringArray("rf.accountOrder"),
  );
  const [accountColors, setAccountColors] = useState<Record<string, string>>(() =>
    readStringMap("rf.accountColors"),
  );
  const [hiddenFolderIds, setHiddenFolderIds] = useState<Record<string, string[]>>(() =>
    readStringArrayMap("rf.hiddenFolderIds"),
  );
  const [labelOrder, setLabelOrder] = useState<string[]>(() => readStringArray("rf.labelOrder"));
  const [pinnedItems, setPinnedItems] = useState<PinnedSidebarItem[]>(readPinnedItems);
  const [closeToTray, setCloseToTray] = useState<boolean>(() =>
    readBooleanStored("rf.closeToTray", true),
  );
  const [desktopNotifications, setDesktopNotifications] = useState<boolean>(() =>
    readBooleanStored("rf.desktopNotifications", true),
  );
  const [taskbarBadgeMode, setTaskbarBadgeMode] = useState<TaskbarBadgeMode>(() => {
    const qp = getPreviewQueryParam("badgeMode");
    if (qp === "count" || qp === "dot" || qp === "off") return qp;
    return readStored("rf.taskbarBadgeMode", ["count", "dot", "off"] as const, "count");
  });
  const [autoCheckUpdates, setAutoCheckUpdates] = useState<boolean>(() =>
    readBooleanStored("rf.autoCheckUpdates", true),
  );

  // Listen to OS dark/light theme, reduced-motion, & language changes
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", listener);
    const rmq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const motionListener = (e: MediaQueryListEvent) => setSystemReducedMotion(e.matches);
    rmq.addEventListener("change", motionListener);
    const onLangChange = () => {
      if (typeof navigator !== "undefined") {
        setSystemLang(navigator.language || navigator.languages?.[0] || "zh-CN");
      }
    };
    window.addEventListener("languagechange", onLangChange);
    return () => {
      mq.removeEventListener("change", listener);
      rmq.removeEventListener("change", motionListener);
      window.removeEventListener("languagechange", onLangChange);
    };
  }, []);

  // Persist root attributes + non-drag localStorage preferences (skip overwriting URL preview overrides)
  useEffect(() => {
    document.documentElement.lang = resolvedLanguage;
    document.documentElement.setAttribute("data-theme", resolvedTheme);
    document.documentElement.setAttribute("data-motion", resolvedMotion);
    document.documentElement.setAttribute("data-accent", accent);
    document.documentElement.setAttribute("data-density", density);
    try {
      if (!getPreviewQueryParam("lang")) localStorage.setItem("rf.language", languagePref);
      if (!getPreviewQueryParam("theme")) localStorage.setItem("rf.themePref", themePref);
      if (!getPreviewQueryParam("motion")) localStorage.setItem("rf.motionPref", motionPref);
      if (!getPreviewQueryParam("accent")) localStorage.setItem("rf.accent", accent);
      if (!getPreviewQueryParam("density")) localStorage.setItem("rf.density", density);
      if (!getPreviewQueryParam("layout")) localStorage.setItem("rf.layout", layout);
      localStorage.setItem("rf.shortcutScheme", shortcutScheme);
      localStorage.setItem("rf.fontSize", String(fontSize));
      localStorage.setItem("rf.collapseQuotesDefault", String(collapseQuotesDefault));
      localStorage.setItem("rf.headerExpanded", String(headerExpanded));
      localStorage.setItem("rf.darkSafePaper", String(darkSafePaper));
      if (!getPreviewQueryParam("remoteImages")) {
        localStorage.setItem("rf.remoteImagePolicy", remoteImagePolicy);
      }
      if (!getPreviewQueryParam("blockTrackers")) {
        localStorage.setItem("rf.blockTrackingPixels", String(blockTrackingPixels));
      }
      localStorage.setItem("rf.markReadDelayMs", String(markReadDelayMs));
      localStorage.setItem("rf.confirmShortcutSend", String(confirmShortcutSend));
      localStorage.setItem("rf.composeAutoSaveSecs", String(composeAutoSaveSecs));
      localStorage.setItem("rf.undoSendSecs", String(undoSendSecs));
      if (!getPreviewQueryParam("conv")) {
        localStorage.setItem("rf.conversationMode", String(conversationMode));
      }
      localStorage.setItem("rf.mailSort", mailSort);
      localStorage.setItem("rf.folderSortMode", folderSortMode);
      localStorage.setItem("rf.folderManualOrders", JSON.stringify(folderManualOrders));
      localStorage.setItem("rf.collapsedAccounts", JSON.stringify(collapsedAccounts));
      localStorage.setItem("rf.collapsedParents", JSON.stringify(collapsedParents));
      localStorage.setItem("rf.viewsCollapsed", String(viewsCollapsed));
      localStorage.setItem("rf.labelsCollapsed", String(labelsCollapsed));
      if (!getPreviewQueryParam("footerExpanded")) {
        localStorage.setItem("rf.footerExpanded", String(footerExpanded));
      }
      localStorage.setItem("rf.accountOrder", JSON.stringify(accountOrder));
      localStorage.setItem("rf.accountColors", JSON.stringify(accountColors));
      localStorage.setItem("rf.hiddenFolderIds", JSON.stringify(hiddenFolderIds));
      localStorage.setItem("rf.labelOrder", JSON.stringify(labelOrder));
      localStorage.setItem("rf.pinnedItems", JSON.stringify(pinnedItems));
      localStorage.setItem("rf.closeToTray", String(closeToTray));
      localStorage.setItem("rf.desktopNotifications", String(desktopNotifications));
      if (!getPreviewQueryParam("badgeMode")) {
        localStorage.setItem("rf.taskbarBadgeMode", taskbarBadgeMode);
      }
      localStorage.setItem("rf.autoCheckUpdates", String(autoCheckUpdates));
      if (defaultSendAccountId) {
        localStorage.setItem("rf.defaultSendAccountId", defaultSendAccountId);
      } else {
        localStorage.removeItem("rf.defaultSendAccountId");
      }
    } catch {
      // ignore storage quota errors
    }
  }, [
    resolvedLanguage,
    languagePref,
    resolvedTheme,
    themePref,
    resolvedMotion,
    motionPref,
    accent,
    density,
    layout,
    shortcutScheme,
    fontSize,
    collapseQuotesDefault,
    headerExpanded,
    darkSafePaper,
    remoteImagePolicy,
    blockTrackingPixels,
    markReadDelayMs,
    confirmShortcutSend,
    composeAutoSaveSecs,
    undoSendSecs,
    conversationMode,
    mailSort,
    folderSortMode,
    folderManualOrders,
    collapsedAccounts,
    collapsedParents,
    viewsCollapsed,
    labelsCollapsed,
    footerExpanded,
    accountOrder,
    accountColors,
    hiddenFolderIds,
    labelOrder,
    pinnedItems,
    closeToTray,
    desktopNotifications,
    taskbarBadgeMode,
    autoCheckUpdates,
    defaultSendAccountId,
  ]);

  // Debounce railWidth writes so dragging the sidebar resizer never thrashes localStorage per pixel.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      try {
        localStorage.setItem("rf.railWidth", String(railWidth));
      } catch {
        // ignore storage quota errors
      }
    }, 180);
    return () => window.clearTimeout(timer);
  }, [railWidth]);

  // Targeted Tauri IPC syncs so sorting/zooming/density toggles never re-apply Mica or rebuild tray
  useEffect(() => {
    void api.setWindowTheme(resolvedTheme === "dark").catch(() => {});
  }, [resolvedTheme]);

  useEffect(() => {
    void api.setAppBehaviorPrefs(closeToTray, desktopNotifications).catch(() => {});
  }, [closeToTray, desktopNotifications]);

  useEffect(() => {
    void api.setTaskbarBadgeMode(taskbarBadgeMode).catch(() => {});
  }, [taskbarBadgeMode]);

  useEffect(() => {
    void api.setAppLanguage(resolvedLanguage).catch(() => {});
  }, [resolvedLanguage]);

  const setFontSize = useCallback((size: number) => {
    setFontSizeState(Math.max(12, Math.min(20, Math.round(size))));
  }, []);

  const zoomFont = useCallback((delta: number) => {
    setFontSizeState((s) => Math.max(12, Math.min(20, s + delta)));
  }, []);

  const cycleLanguage = useCallback(() => {
    setLanguagePref((cur) => (cur === "system" ? "zh-CN" : cur === "zh-CN" ? "en-US" : "system"));
  }, []);

  const cycleTheme = useCallback(() => {
    setThemePref((cur) => (cur === "system" ? "light" : cur === "light" ? "dark" : "system"));
  }, []);

  const toggleDensity = useCallback(() => {
    setDensity((d) => (d === "compact" ? "comfortable" : "compact"));
  }, []);

  const toggleAccent = useCallback(() => {
    setAccent((a) => (a === "blue" ? "copper" : "blue"));
  }, []);

  const toggleLayout = useCallback(() => {
    setLayout((l) => (l === "right" ? "bottom" : "right"));
  }, []);

  const cycleShortcutScheme = useCallback(() => {
    setShortcutScheme((s) => (s === "default" ? "outlook" : s === "outlook" ? "gmail" : "default"));
  }, []);

  const toggleConversationMode = useCallback(() => {
    setConversationMode((v) => !v);
  }, []);

  const toggleHeaderExpanded = useCallback(() => {
    setHeaderExpanded((v) => !v);
  }, []);

  const setAccountFolderOrder = useCallback((accountId: string, orderedIds: string[]) => {
    setFolderSortMode("manual");
    setFolderManualOrders((prev) => ({ ...prev, [accountId]: orderedIds }));
  }, []);

  const resetFolderOrder = useCallback((accountId?: string) => {
    if (!accountId) {
      setFolderSortMode("default");
      setFolderManualOrders({});
      return;
    }
    setFolderManualOrders((prev) => {
      if (!(accountId in prev)) return prev;
      const next = { ...prev };
      delete next[accountId];
      return next;
    });
    setFolderSortMode("default");
  }, []);

  const setRailWidth = useCallback((width: number) => {
    setRailWidthState(Math.max(180, Math.min(420, Math.round(width))));
  }, []);

  const toggleAccountCollapsed = useCallback((accountId: string) => {
    setCollapsedAccounts((prev) => ({ ...prev, [accountId]: !prev[accountId] }));
  }, []);

  const toggleParentCollapsed = useCallback((key: string) => {
    setCollapsedParents((prev) => ({ ...prev, [key]: !prev[key] }));
  }, []);

  const setAccountColor = useCallback((accountId: string, color: string | null) => {
    setAccountColors((prev) => {
      const next = { ...prev };
      if (!color) delete next[accountId];
      else next[accountId] = color;
      return next;
    });
  }, []);

  const hideFolder = useCallback((accountId: string, folderId: string) => {
    setHiddenFolderIds((prev) => {
      const existing = prev[accountId] ?? [];
      if (existing.includes(folderId)) return prev;
      return { ...prev, [accountId]: [...existing, folderId] };
    });
  }, []);

  const unhideFolder = useCallback((accountId: string, folderId: string) => {
    setHiddenFolderIds((prev) => {
      const existing = prev[accountId];
      if (!existing || !existing.includes(folderId)) return prev;
      const nextList = existing.filter((id) => id !== folderId);
      const next = { ...prev };
      if (nextList.length === 0) delete next[accountId];
      else next[accountId] = nextList;
      return next;
    });
  }, []);

  const restoreAllHiddenFolders = useCallback(() => {
    setHiddenFolderIds({});
  }, []);

  const togglePinItem = useCallback((item: PinnedSidebarItem) => {
    const keyOf = (it: PinnedSidebarItem) =>
      it.kind === "view"
        ? `view:${it.id}`
        : it.kind === "folder"
          ? `folder:${it.accountId}:${it.folderId}`
          : `label:${it.labelId}`;
    const targetKey = keyOf(item);
    setPinnedItems((prev) => {
      if (prev.some((it) => keyOf(it) === targetKey)) {
        return prev.filter((it) => keyOf(it) !== targetKey);
      }
      return [...prev, item];
    });
  }, []);

  const renamePinnedLabel = useCallback((labelId: string, newName: string) => {
    setPinnedItems((prev) =>
      prev.map((it) =>
        it.kind === "label" && it.labelId === labelId ? { ...it, labelName: newName } : it,
      ),
    );
  }, []);

  const removePinnedLabel = useCallback((labelId: string) => {
    setPinnedItems((prev) => prev.filter((it) => !(it.kind === "label" && it.labelId === labelId)));
  }, []);

  const applyFolderRedirects = useCallback((map: Record<string, string>) => {
    if (Object.keys(map).length === 0) return;
    setFolderManualOrders((prev) => remapFolderIdMapRecords(prev, map).next);
    setHiddenFolderIds((prev) => remapFolderIdMapRecords(prev, map).next);
    setPinnedItems((prev) => remapPinnedItems(prev, map).next);
  }, []);

  const resetPreferences = useCallback(() => {
    setLanguagePref("system");
    setThemePref("system");
    setMotionPref("system");
    setAccent("copper");
    setDensity("comfortable");
    setLayout("right");
    setShortcutScheme("default");
    setFontSizeState(14);
    setCollapseQuotesDefault(true);
    setHeaderExpanded(false);
    setDarkSafePaper(false);
    setRemoteImagePolicy("trusted_only");
    setBlockTrackingPixels(true);
    setMarkReadDelayMs(2000);
    setConfirmShortcutSend(false);
    setComposeAutoSaveSecs(30);
    setUndoSendSecs(5);
    setConversationMode(false);
    setMailSort("date_desc");
    setFolderSortMode("default");
    setFolderManualOrders({});
    setRailWidthState(224);
    setCollapsedAccounts({});
    setCollapsedParents({});
    setViewsCollapsed(false);
    setLabelsCollapsed(false);
    setFooterExpanded(false);
    setAccountOrder([]);
    setAccountColors({});
    setHiddenFolderIds({});
    setLabelOrder([]);
    setPinnedItems([]);
    setCloseToTray(true);
    setDesktopNotifications(true);
    setTaskbarBadgeMode("count");
    setAutoCheckUpdates(true);
    setDefaultSendAccountId(null);
  }, []);

  const [railCollapsed, setRailCollapsedState] = useState<boolean>(() => {
    const qp = getPreviewQueryParam("sidebarCollapsed");
    if (qp === "1" || qp === "true") return true;
    if (qp === "0" || qp === "false") return false;
    return readBooleanStored("rf.railCollapsed", false);
  });
  const setRailCollapsed = useCallback((next: boolean | ((prev: boolean) => boolean)) => {
    setRailCollapsedState((prev) => {
      const val = typeof next === "function" ? next(prev) : next;
      try {
        localStorage.setItem("rf.railCollapsed", String(val));
      } catch {
        // Ignore storage errors
      }
      return val;
    });
  }, []);

  const [splitRatioRight, setSplitRatioRightState] = useState<number>(() =>
    readSplitRatio("rf.splitRatio.right", 35),
  );
  const setSplitRatioRight = useCallback((pct: number) => {
    const clamped = Math.round(Math.min(65, Math.max(22, pct)) * 10) / 10;
    setSplitRatioRightState(clamped);
    try {
      localStorage.setItem("rf.splitRatio.right", String(clamped));
    } catch {
      // Ignore storage errors
    }
  }, []);

  const [splitRatioBottom, setSplitRatioBottomState] = useState<number>(() =>
    readSplitRatio("rf.splitRatio.bottom", 42),
  );
  const setSplitRatioBottom = useCallback((pct: number) => {
    const clamped = Math.round(Math.min(65, Math.max(22, pct)) * 10) / 10;
    setSplitRatioBottomState(clamped);
    try {
      localStorage.setItem("rf.splitRatio.bottom", String(clamped));
    } catch {
      // Ignore storage errors
    }
  }, []);

  return {
    languagePref,
    resolvedLanguage,
    themePref,
    resolvedTheme,
    motionPref,
    resolvedMotion,
    strokeW,
    accent,
    density,
    layout,
    railCollapsed,
    splitRatioRight,
    splitRatioBottom,
    shortcutScheme,
    fontSize,
    collapseQuotesDefault,
    headerExpanded,
    darkSafePaper,
    remoteImagePolicy,
    blockTrackingPixels,
    markReadDelayMs,
    confirmShortcutSend,
    composeAutoSaveSecs,
    undoSendSecs,
    conversationMode,
    mailSort,
    folderSortMode,
    folderManualOrders,
    railWidth,
    collapsedAccounts,
    collapsedParents,
    viewsCollapsed,
    labelsCollapsed,
    footerExpanded,
    accountOrder,
    accountColors,
    hiddenFolderIds,
    labelOrder,
    pinnedItems,
    closeToTray,
    desktopNotifications,
    taskbarBadgeMode,
    autoCheckUpdates,
    defaultSendAccountId,
    setLanguagePref,
    setThemePref,
    setMotionPref,
    setAccent,
    setDensity,
    setLayout,
    setRailCollapsed,
    setSplitRatioRight,
    setSplitRatioBottom,
    setShortcutScheme,
    setFontSize,
    setCollapseQuotesDefault,
    setHeaderExpanded,
    toggleHeaderExpanded,
    setDarkSafePaper,
    setRemoteImagePolicy,
    setBlockTrackingPixels,
    setMarkReadDelayMs,
    setConfirmShortcutSend,
    setComposeAutoSaveSecs,
    setUndoSendSecs,
    setConversationMode,
    toggleConversationMode,
    setMailSort,
    setFolderSortMode,
    setAccountFolderOrder,
    resetFolderOrder,
    setRailWidth,
    toggleAccountCollapsed,
    toggleParentCollapsed,
    setViewsCollapsed,
    setLabelsCollapsed,
    setFooterExpanded,
    setAccountOrder,
    setAccountColor,
    hideFolder,
    unhideFolder,
    restoreAllHiddenFolders,
    setLabelOrder,
    togglePinItem,
    renamePinnedLabel,
    removePinnedLabel,
    applyFolderRedirects,
    setCloseToTray,
    setDesktopNotifications,
    setTaskbarBadgeMode,
    setAutoCheckUpdates,
    setDefaultSendAccountId,
    zoomFont,
    cycleLanguage,
    cycleTheme,
    toggleDensity,
    toggleAccent,
    toggleLayout,
    cycleShortcutScheme,
    resetPreferences,
  };
}

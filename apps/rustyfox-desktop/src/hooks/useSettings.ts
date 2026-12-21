import { useCallback, useEffect, useState } from "react";
import { api, isTauriRuntime } from "../api";
import { resolveLanguage } from "../i18n";
import type {
  AccentMode,
  ComposeAutoSaveSecs,
  DensityMode,
  LanguagePreference,
  MailSortBy,
  MarkReadOnSelectMode,
  PaneLayout,
  ResolvedLanguage,
  ResolvedTheme,
  ShortcutScheme,
  ThemePreference,
  UndoSendSecs,
} from "../types";
import { getPreviewQueryParam, readStored } from "../utils/mail";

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
  const [markReadOnSelect, setMarkReadOnSelect] = useState<MarkReadOnSelectMode>(() =>
    readStored("rf.markReadOnSelect", ["immediate", "delay_1s", "manual"] as const, "immediate"),
  );
  const [confirmShortcutSend, setConfirmShortcutSend] = useState<boolean>(() =>
    readBooleanStored("rf.confirmShortcutSend", false),
  );
  const [composeAutoSaveSecs, setComposeAutoSaveSecs] = useState<ComposeAutoSaveSecs>(readAutoSaveSecs);
  const [undoSendSecs, setUndoSendSecs] = useState<UndoSendSecs>(readUndoSendSecs);
  const [defaultSendAccountId, setDefaultSendAccountId] = useState<string | null>(readDefaultSendAccountId);
  const [conversationMode, setConversationMode] = useState<boolean>(() =>
    readBooleanStored("rf.conversationMode", false),
  );
  const [mailSort, setMailSort] = useState<MailSortBy>(() =>
    readStored("rf.mailSort", ["date_desc", "date_asc", "from_asc", "subject_asc", "size_desc"] as const, "date_desc"),
  );
  const [closeToTray, setCloseToTray] = useState<boolean>(() =>
    readBooleanStored("rf.closeToTray", true),
  );
  const [desktopNotifications, setDesktopNotifications] = useState<boolean>(() =>
    readBooleanStored("rf.desktopNotifications", true),
  );
  const [autoCheckUpdates, setAutoCheckUpdates] = useState<boolean>(() =>
    readBooleanStored("rf.autoCheckUpdates", true),
  );

  // Listen to OS dark/light theme & language changes
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const listener = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener("change", listener);
    const onLangChange = () => {
      if (typeof navigator !== "undefined") {
        setSystemLang(navigator.language || navigator.languages?.[0] || "zh-CN");
      }
    };
    window.addEventListener("languagechange", onLangChange);
    return () => {
      mq.removeEventListener("change", listener);
      window.removeEventListener("languagechange", onLangChange);
    };
  }, []);

  // Apply root attributes + persist localStorage preferences (without triggering irrelevant IPCs)
  useEffect(() => {
    document.documentElement.lang = resolvedLanguage;
    document.documentElement.setAttribute("data-theme", resolvedTheme);
    document.documentElement.setAttribute("data-accent", accent);
    document.documentElement.setAttribute("data-density", density);
    try {
      localStorage.setItem("rf.language", languagePref);
      localStorage.setItem("rf.themePref", themePref);
      localStorage.setItem("rf.accent", accent);
      localStorage.setItem("rf.density", density);
      localStorage.setItem("rf.layout", layout);
      localStorage.setItem("rf.shortcutScheme", shortcutScheme);
      localStorage.setItem("rf.fontSize", String(fontSize));
      localStorage.setItem("rf.collapseQuotesDefault", String(collapseQuotesDefault));
      localStorage.setItem("rf.headerExpanded", String(headerExpanded));
      localStorage.setItem("rf.darkSafePaper", String(darkSafePaper));
      localStorage.setItem("rf.markReadOnSelect", markReadOnSelect);
      localStorage.setItem("rf.confirmShortcutSend", String(confirmShortcutSend));
      localStorage.setItem("rf.composeAutoSaveSecs", String(composeAutoSaveSecs));
      localStorage.setItem("rf.undoSendSecs", String(undoSendSecs));
      localStorage.setItem("rf.conversationMode", String(conversationMode));
      localStorage.setItem("rf.mailSort", mailSort);
      localStorage.setItem("rf.closeToTray", String(closeToTray));
      localStorage.setItem("rf.desktopNotifications", String(desktopNotifications));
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
    accent,
    density,
    layout,
    shortcutScheme,
    fontSize,
    collapseQuotesDefault,
    headerExpanded,
    darkSafePaper,
    markReadOnSelect,
    confirmShortcutSend,
    composeAutoSaveSecs,
    undoSendSecs,
    conversationMode,
    mailSort,
    closeToTray,
    desktopNotifications,
    autoCheckUpdates,
    defaultSendAccountId,
  ]);

  // Targeted Tauri IPC syncs so sorting/zooming/density toggles never re-apply Mica or rebuild tray
  useEffect(() => {
    void api.setWindowTheme(resolvedTheme === "dark").catch(() => {});
  }, [resolvedTheme]);

  useEffect(() => {
    void api.setAppBehaviorPrefs(closeToTray, desktopNotifications).catch(() => {});
  }, [closeToTray, desktopNotifications]);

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

  const resetPreferences = useCallback(() => {
    setLanguagePref("system");
    setThemePref("system");
    setAccent("blue");
    setDensity("comfortable");
    setLayout("right");
    setShortcutScheme("default");
    setFontSizeState(14);
    setCollapseQuotesDefault(true);
    setHeaderExpanded(false);
    setDarkSafePaper(false);
    setMarkReadOnSelect("immediate");
    setConfirmShortcutSend(false);
    setComposeAutoSaveSecs(30);
    setUndoSendSecs(5);
    setConversationMode(false);
    setMailSort("date_desc");
    setCloseToTray(true);
    setDesktopNotifications(true);
    setAutoCheckUpdates(true);
    setDefaultSendAccountId(null);
  }, []);

  return {
    languagePref,
    resolvedLanguage,
    themePref,
    resolvedTheme,
    strokeW,
    accent,
    density,
    layout,
    shortcutScheme,
    fontSize,
    collapseQuotesDefault,
    headerExpanded,
    darkSafePaper,
    markReadOnSelect,
    confirmShortcutSend,
    composeAutoSaveSecs,
    undoSendSecs,
    conversationMode,
    mailSort,
    closeToTray,
    desktopNotifications,
    autoCheckUpdates,
    defaultSendAccountId,
    setLanguagePref,
    setThemePref,
    setAccent,
    setDensity,
    setLayout,
    setShortcutScheme,
    setFontSize,
    setCollapseQuotesDefault,
    setHeaderExpanded,
    toggleHeaderExpanded,
    setDarkSafePaper,
    setMarkReadOnSelect,
    setConfirmShortcutSend,
    setComposeAutoSaveSecs,
    setUndoSendSecs,
    setConversationMode,
    toggleConversationMode,
    setMailSort,
    setCloseToTray,
    setDesktopNotifications,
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

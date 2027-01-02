import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowRight,
  BookOpen,
  Check,
  Copy,
  Database,
  Download,
  ExternalLink,
  FolderOpen,
  HardDrive,
  Keyboard,
  Palette,
  PenLine,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  Shield,
  Trash2,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { useI18n, type I18nKey, type TranslateFn } from "../i18n";
import { localizeFolderName } from "../i18n";
import { useSegmentedThumbGlide } from "../motion/microInteractions";
import { animateDirectionalPanel, type PointOrigin } from "../motion/spatialTransitions";
import type {
  AccentMode,
  Account,
  ComposeAutoSaveSecs,
  DensityMode,
  Folder,
  LabelWithCounts,
  LanguagePreference,
  MarkReadDelayMs,
  MotionPreference,
  PaneLayout,
  RemoteImagePolicy,
  SettingsSection,
  ShellStatus,
  ShortcutScheme,
  Signature,
  SignatureFocusTarget,
  TaskbarBadgeMode,
  ThemePreference,
  UndoSendSecs,
  UpdateCheckResult,
  UpdateProgressEvent,
} from "../types";
import { ConfirmDialog } from "./ConfirmDialog";
import { SignatureManager } from "./SignatureManager";

interface SettingsTabProps {
  section?: SettingsSection;
  status: ShellStatus | null;
  accounts: Account[];
  folders?: Folder[];
  hiddenFolderIds?: Record<string, string[]>;
  signatures: Signature[];
  signatureFocusTarget?: SignatureFocusTarget | null;
  labels: LabelWithCounts[];
  trustedSenders: string[];
  remoteImagePolicy?: RemoteImagePolicy;
  blockTrackingPixels?: boolean;
  strokeW: number;
  languagePref?: LanguagePreference;
  themePref: ThemePreference;
  motionPref?: MotionPreference;
  accent: AccentMode;
  density: DensityMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  fontSize: number;
  collapseQuotesDefault: boolean;
  markReadDelayMs: MarkReadDelayMs;
  confirmShortcutSend: boolean;
  composeAutoSaveSecs: ComposeAutoSaveSecs;
  undoSendSecs: UndoSendSecs;
  closeToTray: boolean;
  desktopNotifications: boolean;
  taskbarBadgeMode?: TaskbarBadgeMode;
  autoCheckUpdates: boolean;
  defaultSendAccountId: string | null;
  hasDirtyComposeTabs?: boolean;
  initialUpdateInfo?: UpdateCheckResult | null;
  updateCheckTrigger?: number;
  onChangeSection: (section: SettingsSection) => void;
  onSetLanguagePref?: (v: LanguagePreference) => void;
  onSetRemoteImagePolicy?: (v: RemoteImagePolicy) => void;
  onSetBlockTrackingPixels?: (v: boolean) => void;
  onSetThemePref: (v: ThemePreference, origin?: PointOrigin) => void;
  onSetMotionPref?: (v: MotionPreference) => void;
  onSetAccent: (v: AccentMode) => void;
  onSetDensity: (v: DensityMode) => void;
  onSetLayout: (v: PaneLayout) => void;
  onSetShortcutScheme: (v: ShortcutScheme) => void;
  onSetFontSize: (v: number) => void;
  onSetCollapseQuotesDefault: (v: boolean) => void;
  onSetMarkReadDelayMs: (v: MarkReadDelayMs) => void;
  onSetConfirmShortcutSend: (v: boolean) => void;
  onSetComposeAutoSaveSecs: (v: ComposeAutoSaveSecs) => void;
  onSetUndoSendSecs: (v: UndoSendSecs) => void;
  onSetCloseToTray: (v: boolean) => void;
  onSetDesktopNotifications: (v: boolean) => void;
  onSetTaskbarBadgeMode?: (v: TaskbarBadgeMode) => void;
  onSetAutoCheckUpdates: (v: boolean) => void;
  onSetDefaultSendAccountId: (v: string | null) => void;
  onUnhideFolder?: (accountId: string, folderId: string) => void;
  onRestoreAllHiddenFolders?: () => void;
  onResetPreferences: () => void;
  onRefreshSignatures: () => Promise<void>;
  onTrustSender: (addr: string) => Promise<void>;
  onUntrustSender: (addr: string) => Promise<void>;
  onRebuildIndex: () => Promise<void>;
  onJumpToWorkspaceTab: (kind: "accounts_archive" | "filters_labels" | "mcp" | "contacts" | "attachments", sub?: "accounts" | "archive") => void;
}

interface ShortcutItem {
  groupKey: "settings.shortcutGroupGlobal" | "settings.shortcutGroupList" | "settings.shortcutGroupCompose";
  actionKey: I18nKey;
  keys: Record<ShortcutScheme, string>;
  nextPrevKeyKey?: I18nKey;
}

const SHORTCUT_ITEMS: ShortcutItem[] = [
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scCmdk", keys: { default: "Ctrl+K", outlook: "Ctrl+K", gmail: "Ctrl+K" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scSettings", keys: { default: "Ctrl+,", outlook: "Ctrl+,", gmail: "Ctrl+," } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scHelp", keys: { default: "?", outlook: "?", gmail: "?" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scNewCompose", keys: { default: "Ctrl+N", outlook: "Ctrl+N", gmail: "C / Ctrl+N" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scSync", keys: { default: "F5 / F9", outlook: "F9 / F5", gmail: "F5 / F9" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scLayout", keys: { default: "Ctrl+Shift+L", outlook: "Ctrl+Shift+L", gmail: "Ctrl+Shift+L" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scZoom", keys: { default: "Ctrl+Shift+> / <", outlook: "Ctrl+Shift+> / <", gmail: "Ctrl+Shift+> / <" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scSwitchTab", keys: { default: "Ctrl+Tab / Ctrl+Shift+Tab", outlook: "Ctrl+Tab / Ctrl+Shift+Tab", gmail: "Ctrl+Tab / Ctrl+Shift+Tab" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scJumpTab", keys: { default: "Ctrl+1..9", outlook: "Ctrl+1..9", gmail: "Ctrl+1..9" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scCloseTab", keys: { default: "Ctrl+W", outlook: "Ctrl+W", gmail: "Ctrl+W" } },
  { groupKey: "settings.shortcutGroupGlobal", actionKey: "settings.scEsc", keys: { default: "Esc", outlook: "Esc", gmail: "Esc" } },

  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scFocusSearch", keys: { default: "/ / Ctrl+E / F3", outlook: "Ctrl+E / / / F3", gmail: "/ / Ctrl+E / F3" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scNextPrevMail", keys: { default: "", outlook: "", gmail: "" }, nextPrevKeyKey: "settings.scNextPrevMailKey" },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scOpenTab", keys: { default: "Enter", outlook: "Enter", gmail: "O / Enter" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scReadUnread", keys: { default: "Ctrl+Q / Ctrl+U", outlook: "Ctrl+Q / Ctrl+U", gmail: "Ctrl+Q / Ctrl+U" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scStar", keys: { default: "S", outlook: "Insert", gmail: "S" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scLabel", keys: { default: "L", outlook: "L", gmail: "L" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scArchive", keys: { default: "E", outlook: "Backspace", gmail: "E" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scMoveTo", keys: { default: "V", outlook: "V", gmail: "V" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scTrash", keys: { default: "Delete", outlook: "Delete", gmail: "# / Delete" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scPermDelete", keys: { default: "Shift+Delete", outlook: "Shift+Delete", gmail: "Shift+Delete" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scReply", keys: { default: "R / Ctrl+R", outlook: "Ctrl+R", gmail: "R / Ctrl+R" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scReplyAll", keys: { default: "A / Ctrl+Shift+R", outlook: "Ctrl+Shift+R", gmail: "A / Ctrl+Shift+R" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scForward", keys: { default: "F / Ctrl+F", outlook: "Ctrl+F", gmail: "F / Ctrl+F" } },
  { groupKey: "settings.shortcutGroupList", actionKey: "settings.scRawSource", keys: { default: "Ctrl+Alt+U", outlook: "Ctrl+Alt+U", gmail: "Ctrl+Alt+U" } },

  { groupKey: "settings.shortcutGroupCompose", actionKey: "settings.scSend", keys: { default: "Ctrl+Enter", outlook: "Ctrl+Enter", gmail: "Ctrl+Enter" } },
  { groupKey: "settings.shortcutGroupCompose", actionKey: "settings.scSaveDraft", keys: { default: "Ctrl+S", outlook: "Ctrl+S", gmail: "Ctrl+S" } },
  { groupKey: "settings.shortcutGroupCompose", actionKey: "settings.scCloseCompose", keys: { default: "Esc / Ctrl+W", outlook: "Esc / Ctrl+W", gmail: "Esc / Ctrl+W" } },
];

const NAV_SECTIONS: { id: SettingsSection; labelKey: I18nKey }[] = [
  { id: "general", labelKey: "settings.navGeneral" },
  { id: "reading_compose", labelKey: "settings.navReadingCompose" },
  { id: "signatures", labelKey: "settings.navSignatures" },
  { id: "privacy", labelKey: "settings.navPrivacy" },
  { id: "shortcuts", labelKey: "settings.navShortcuts" },
  { id: "storage_about", labelKey: "settings.navStorageAbout" },
];

function shortcutKeysDisplay(item: ShortcutItem, scheme: ShortcutScheme, t: TranslateFn): string {
  return item.nextPrevKeyKey ? t(item.nextPrevKeyKey) : item.keys[scheme];
}

function SectionIcon({ id, strokeW }: { id: SettingsSection; strokeW: number }) {
  switch (id) {
    case "general":
      return <Palette size={15} strokeWidth={strokeW} />;
    case "reading_compose":
      return <BookOpen size={15} strokeWidth={strokeW} />;
    case "signatures":
      return <PenLine size={15} strokeWidth={strokeW} />;
    case "privacy":
      return <Shield size={15} strokeWidth={strokeW} />;
    case "shortcuts":
      return <Keyboard size={15} strokeWidth={strokeW} />;
    case "storage_about":
      return <HardDrive size={15} strokeWidth={strokeW} />;
  }
}

function SettingSwitch({
  checked,
  label,
  onToggle,
}: {
  checked: boolean;
  label: string;
  onToggle: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      className="rf-switch"
      onClick={() => onToggle(!checked)}
    >
      <span className="rf-switch-thumb" />
    </button>
  );
}

export function SettingsTab({
  section = "general",
  status,
  accounts,
  folders = [],
  hiddenFolderIds = {},
  signatures,
  signatureFocusTarget,
  labels,
  trustedSenders,
  remoteImagePolicy = "trusted_only",
  blockTrackingPixels = true,
  strokeW,
  languagePref = "system",
  themePref,
  motionPref = "system",
  accent,
  density,
  layout,
  shortcutScheme,
  fontSize,
  collapseQuotesDefault,
  markReadDelayMs,
  confirmShortcutSend,
  composeAutoSaveSecs,
  undoSendSecs,
  closeToTray,
  desktopNotifications,
  taskbarBadgeMode = "count",
  autoCheckUpdates,
  defaultSendAccountId,
  hasDirtyComposeTabs = false,
  initialUpdateInfo = null,
  updateCheckTrigger = 0,
  onChangeSection,
  onSetLanguagePref,
  onSetRemoteImagePolicy,
  onSetBlockTrackingPixels,
  onSetThemePref,
  onSetMotionPref,
  onSetAccent,
  onSetDensity,
  onSetLayout,
  onSetShortcutScheme,
  onSetFontSize,
  onSetCollapseQuotesDefault,
  onSetMarkReadDelayMs,
  onSetConfirmShortcutSend,
  onSetComposeAutoSaveSecs,
  onSetUndoSendSecs,
  onSetCloseToTray,
  onSetDesktopNotifications,
  onSetTaskbarBadgeMode,
  onSetAutoCheckUpdates,
  onSetDefaultSendAccountId,
  onUnhideFolder,
  onRestoreAllHiddenFolders,
  onResetPreferences,
  onRefreshSignatures,
  onTrustSender,
  onUntrustSender,
  onRebuildIndex,
  onJumpToWorkspaceTab,
}: SettingsTabProps) {
  const { t, lang } = useI18n();
  const [searchQuery, setSearchQuery] = useState("");
  const [shortcutFilter, setShortcutFilter] = useState("");
  const [senderFilter, setSenderFilter] = useState("");
  const [newSenderInput, setNewSenderInput] = useState("");
  const [addingSender, setAddingSender] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [confirmRebuildOpen, setConfirmRebuildOpen] = useState(false);
  const [rebuilding, setRebuilding] = useState(false);
  const [confirmResetOpen, setConfirmResetOpen] = useState(false);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(initialUpdateInfo);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgressEvent | null>(null);
  const [updateSpeedBps, setUpdateSpeedBps] = useState<number>(0);
  const [confirmUpdateRestartOpen, setConfirmUpdateRestartOpen] = useState(false);
  const lastTriggerRef = useRef(0);
  const speedTrackerRef = useRef({ startedAt: 0, lastAt: 0, lastBytes: 0, speedBps: 0 });
  const settingsColumnRef = useRef<HTMLDivElement | null>(null);
  const prevSectionIdxRef = useRef<number>(NAV_SECTIONS.findIndex((s) => s.id === section));

  useSegmentedThumbGlide(
    settingsColumnRef,
    `${languagePref}|${themePref}|${motionPref}|${accent}|${density}|${layout}|${markReadDelayMs}|${undoSendSecs}|${composeAutoSaveSecs}|${shortcutScheme}`,
  );

  useLayoutEffect(() => {
    const nextIdx = NAV_SECTIONS.findIndex((s) => s.id === section);
    const prevIdx = prevSectionIdxRef.current;
    prevSectionIdxRef.current = nextIdx;
    if (prevIdx >= 0 && nextIdx >= 0 && prevIdx !== nextIdx) {
      animateDirectionalPanel(settingsColumnRef.current, "y", nextIdx > prevIdx ? 1 : -1);
    }
  }, [section]);

  useEffect(() => {
    if (initialUpdateInfo) {
      setUpdateInfo(initialUpdateInfo);
      setUpdateError(null);
    }
  }, [initialUpdateInfo]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void listen<UpdateProgressEvent>("update-progress", (evt) => {
      if (!cancelled && evt.payload) {
        const payload = evt.payload;
        setUpdateProgress(payload);
        if (payload.stage === "downloading") {
          const now = Date.now();
          const tr = speedTrackerRef.current;
          if (tr.startedAt === 0 || payload.downloaded < tr.lastBytes) {
            tr.startedAt = now;
            tr.lastAt = now;
            tr.lastBytes = payload.downloaded;
            tr.speedBps = 0;
          } else {
            const dtMs = now - tr.lastAt;
            const dBytes = payload.downloaded - tr.lastBytes;
            if (dtMs >= 250 && dBytes >= 0) {
              const instantBps = (dBytes * 1000) / dtMs;
              tr.speedBps = tr.speedBps > 0 ? tr.speedBps * 0.6 + instantBps * 0.4 : instantBps;
              tr.lastAt = now;
              tr.lastBytes = payload.downloaded;
              setUpdateSpeedBps(tr.speedBps);
            } else if (tr.speedBps === 0 && payload.downloaded > 0 && now - tr.startedAt >= 200) {
              const avgBps = (payload.downloaded * 1000) / (now - tr.startedAt);
              tr.speedBps = avgBps;
              setUpdateSpeedBps(avgBps);
            }
          }
        } else {
          setUpdateSpeedBps(0);
        }
      }
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, []);

  const handleCheckUpdate = useCallback(async () => {
    if (checkingUpdate || installingUpdate) return;
    setCheckingUpdate(true);
    setUpdateError(null);
    try {
      const res = await api.checkForUpdate();
      setUpdateInfo(res);
      if (res.available && res.version) {
        toast.info(t("settings.updateFoundToast", { version: res.version }));
      } else {
        toast.success(t("settings.upToDateToast", { version: res.current_version }));
      }
    } catch (err) {
      const msg = String(err);
      setUpdateError(msg);
      toast.error(msg);
    } finally {
      setCheckingUpdate(false);
    }
  }, [checkingUpdate, installingUpdate, t]);

  useEffect(() => {
    if (updateCheckTrigger > 0 && updateCheckTrigger !== lastTriggerRef.current) {
      lastTriggerRef.current = updateCheckTrigger;
      void handleCheckUpdate();
    }
  }, [updateCheckTrigger, handleCheckUpdate]);

  const performInstallUpdate = async () => {
    if (installingUpdate) return;
    setInstallingUpdate(true);
    setUpdateError(null);
    setUpdateProgress(null);
    setUpdateSpeedBps(0);
    speedTrackerRef.current = { startedAt: Date.now(), lastAt: Date.now(), lastBytes: 0, speedBps: 0 };
    try {
      await api.installPendingUpdate();
    } catch (err) {
      const msg = String(err);
      setUpdateError(msg);
      toast.error(msg);
    } finally {
      setInstallingUpdate(false);
    }
  };

  const imapAccounts = useMemo(() => accounts.filter((a) => a.kind === "imap"), [accounts]);
  const archiveAccounts = useMemo(() => accounts.filter((a) => a.kind === "local_archive"), [accounts]);

  const normalizedSearch = searchQuery.trim().toLowerCase();
  const isSearching = normalizedSearch.length > 0;

  const copyTimerRef = useRef<number | null>(null);
  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const copyText = (key: string, value: string, successMessage: string) => {
    void navigator.clipboard
      .writeText(value)
      .then(() => {
        setCopiedId(key);
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => setCopiedId(null), 1500);
        toast.success(successMessage);
      })
      .catch((err) => toast.error(t("raw.copyFailed", { err: String(err) })));
  };

  const handleAddTrustedSender = async () => {
    const clean = newSenderInput.trim().toLowerCase();
    if (!clean || !clean.includes("@")) {
      toast.error(t("settings.invalidSenderEmail"));
      return;
    }
    setAddingSender(true);
    try {
      await onTrustSender(clean);
      setNewSenderInput("");
    } finally {
      setAddingSender(false);
    }
  };

  const filteredTrustedSenders = useMemo(() => {
    const f = senderFilter.trim().toLowerCase();
    if (!f) return trustedSenders;
    return trustedSenders.filter((s) => s.toLowerCase().includes(f));
  }, [trustedSenders, senderFilter]);

  const effectiveShortcutQuery = (isSearching ? searchQuery : shortcutFilter).trim().toLowerCase();
  const filteredShortcuts = useMemo(() => {
    if (!effectiveShortcutQuery) return SHORTCUT_ITEMS;
    return SHORTCUT_ITEMS.filter(
      (item) =>
        t(item.actionKey).toLowerCase().includes(effectiveShortcutQuery) ||
        t(item.groupKey).toLowerCase().includes(effectiveShortcutQuery) ||
        shortcutKeysDisplay(item, shortcutScheme, t).toLowerCase().includes(effectiveShortcutQuery),
    );
  }, [effectiveShortcutQuery, shortcutScheme, t]);

  // Reset inline confirm modals if tab switches
  useEffect(() => {
    setConfirmRebuildOpen(false);
    setConfirmResetOpen(false);
  }, [section]);

  const matchesKeyword = (...terms: string[]) => {
    if (!normalizedSearch) return true;
    return terms.some((term) => term.toLowerCase().includes(normalizedSearch));
  };

  // Visibility checks per row so global search works seamlessly across all sections
  const showLanguageRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwLanguage"));
  const showThemeRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwTheme"));
  const showMotionRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwMotion"));
  const showAccentRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwAccent"));
  const showDensityRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwDensity"));
  const showLayoutRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwLayout"));
  const showFontSizeRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwFontSize"));
  const showTrayRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwTray"));
  const showNotifyRow = (isSearching || section === "general") && matchesKeyword(t("settings.kwNotify"));
  const showTaskbarBadgeRow =
    (isSearching || section === "general") && matchesKeyword(t("settings.kwTaskbarBadge"));
  const hiddenEntries = useMemo(() => {
    const out: Array<{ account: Account; folder: Folder }> = [];
    for (const acct of accounts) {
      const ids = hiddenFolderIds[acct.id];
      if (!ids || ids.length === 0) continue;
      for (const fid of ids) {
        const fld = folders.find((f) => f.id === fid);
        if (fld) out.push({ account: acct, folder: fld });
      }
    }
    return out;
  }, [accounts, folders, hiddenFolderIds]);
  const showHiddenFoldersRow =
    (hiddenEntries.length > 0 || isSearching) &&
    (isSearching || section === "general") &&
    matchesKeyword(t("settings.kwHiddenFolders"));

  const showMarkReadRow = (isSearching || section === "reading_compose") && matchesKeyword(t("settings.kwMarkRead"));
  const showCollapseQuotesRow = (isSearching || section === "reading_compose") && matchesKeyword(t("settings.kwCollapseQuotes"));
  const showConfirmSendRow = (isSearching || section === "reading_compose") && matchesKeyword(t("settings.kwConfirmSend"));
  const showUndoSendRow = (isSearching || section === "reading_compose") && matchesKeyword(t("settings.kwUndoSend"));
  const showAutoSaveRow = (isSearching || section === "reading_compose") && matchesKeyword(t("settings.kwAutoSave"));
  const showDefaultSenderRow = (isSearching || section === "reading_compose") && matchesKeyword(t("settings.kwDefaultSender"));
  const showSignaturesSection =
    (isSearching || section === "signatures") &&
    (matchesKeyword(t("settings.kwSignatures")) ||
      signatures.some((s) => s.name.toLowerCase().includes(normalizedSearch)));

  const showRemoteImagesRow =
    (isSearching || section === "privacy") && matchesKeyword(t("settings.kwRemoteImages"));
  const showBlockTrackersRow =
    (isSearching || section === "privacy") && matchesKeyword(t("settings.kwBlockTrackers"));
  const showTrustedSendersRow =
    (isSearching || section === "privacy") &&
    (matchesKeyword(t("settings.kwTrustedSenders")) ||
      trustedSenders.some((s) => s.toLowerCase().includes(normalizedSearch)));
  const showSecurityNotesRow = (isSearching || section === "privacy") && matchesKeyword(t("settings.kwSecurity"));

  const showShortcutSchemeRow = (isSearching || section === "shortcuts") && matchesKeyword(t("settings.kwShortcutScheme"));
  const showShortcutTableRow =
    (isSearching || section === "shortcuts") &&
    (matchesKeyword(t("settings.kwShortcutTable")) || filteredShortcuts.length > 0);

  const showPathsRow = (isSearching || section === "storage_about") && matchesKeyword(t("settings.kwPaths"));
  const showRebuildRow = (isSearching || section === "storage_about") && matchesKeyword(t("settings.kwRebuild"));
  const showQuickJumpsRow = (isSearching || section === "storage_about") && matchesKeyword(t("settings.kwQuickJumps"));
  const showUpdateRow = (isSearching || section === "storage_about") && matchesKeyword(t("settings.kwUpdate"));
  const showAboutRow = (isSearching || section === "storage_about") && matchesKeyword(t("settings.kwAbout"));
  const showResetRow = (isSearching || section === "storage_about") && matchesKeyword(t("settings.kwReset"));

  const anyGeneralVisible =
    showLanguageRow ||
    showThemeRow ||
    showMotionRow ||
    showAccentRow ||
    showDensityRow ||
    showLayoutRow ||
    showFontSizeRow ||
    showTrayRow ||
    showNotifyRow ||
    showTaskbarBadgeRow ||
    showHiddenFoldersRow;
  const anyReadingVisible = showMarkReadRow || showCollapseQuotesRow || showConfirmSendRow || showUndoSendRow || showAutoSaveRow || showDefaultSenderRow;
  const anySignaturesVisible = showSignaturesSection;
  const anyPrivacyVisible =
    showRemoteImagesRow || showBlockTrackersRow || showTrustedSendersRow || showSecurityNotesRow;
  const anyShortcutsVisible = showShortcutSchemeRow || showShortcutTableRow;
  const anyStorageVisible = showPathsRow || showRebuildRow || showQuickJumpsRow || showUpdateRow || showAboutRow || showResetRow;
  const anyMatchAtAll =
    anyGeneralVisible ||
    anyReadingVisible ||
    anySignaturesVisible ||
    anyPrivacyVisible ||
    anyShortcutsVisible ||
    anyStorageVisible;

  const selectedDefaultAcctValue =
    defaultSendAccountId && imapAccounts.some((a) => a.id === defaultSendAccountId)
      ? defaultSendAccountId
      : "";

  const currentVersion = status?.app_version ?? "0.1.0";

  const buildDiagnosticsPayload = () =>
    JSON.stringify(
      {
        app: status?.app_name ?? "RustyFox",
        version: currentVersion,
        arch: status?.arch ?? "unknown",
        demo_mode: status?.demo_mode ?? false,
        mica_applied: status?.mica_applied ?? false,
        mica_status: status?.mica_status ?? "unknown",
        decorum_status: status?.decorum_status ?? "unknown",
        mcp_running: status?.mcp_running ?? false,
        mcp_mode: status?.mcp_mode ?? "RO",
        accounts_count: {
          imap: imapAccounts.length,
          local_archive: archiveAccounts.length,
        },
        labels_count: labels.length,
        preferences: {
          languagePref,
          themePref,
          motionPref,
          accent,
          density,
          layout,
          shortcutScheme,
          fontSize,
          collapseQuotesDefault,
          markReadDelayMs,
          confirmShortcutSend,
          composeAutoSaveSecs,
          hasDefaultSendAccount: Boolean(defaultSendAccountId),
        },
      },
      null,
      2,
    );

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Settings size={15} strokeWidth={strokeW} />
          <span>{t("tab.settings")}</span>
        </div>
        <div className="rf-search-bar" style={{ width: 280 }}>
          <Search size={13} strokeWidth={strokeW} />
          <input
            className="rf-search-input"
            aria-label={t("settings.searchAria")}
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder={t("settings.searchPlaceholder")}
          />
          {searchQuery && (
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 20, height: 20 }}
              aria-label={t("settings.clearSearchAria")}
              onClick={() => setSearchQuery("")}
            >
              <X size={12} />
            </button>
          )}
        </div>
      </div>

      <div className="rf-settings-body">
        <nav className="rf-settings-nav" role="tablist" aria-orientation="vertical" aria-label={t("settings.categoriesAria")}>
          {NAV_SECTIONS.map((nav, navIdx) => {
            const active = !isSearching && section === nav.id;
            return (
              <button
                key={nav.id}
                id={`rf-settings-tab-${nav.id}`}
                type="button"
                role="tab"
                aria-selected={active}
                aria-controls="rf-settings-tabpanel"
                className={`rf-nav-item${active ? " active" : ""}`}
                onClick={() => {
                  setSearchQuery("");
                  onChangeSection(nav.id);
                }}
                onKeyDown={(e) => {
                  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                    e.preventDefault();
                    const nextIdx =
                      e.key === "ArrowDown"
                        ? (navIdx + 1) % NAV_SECTIONS.length
                        : (navIdx - 1 + NAV_SECTIONS.length) % NAV_SECTIONS.length;
                    const next = NAV_SECTIONS[nextIdx];
                    setSearchQuery("");
                    onChangeSection(next.id);
                    document.getElementById(`rf-settings-tab-${next.id}`)?.focus();
                  }
                }}
              >
                <span className="rf-nav-left">
                  <SectionIcon id={nav.id} strokeW={strokeW} />
                  <span className="rf-nav-label">{t(nav.labelKey)}</span>
                </span>
              </button>
            );
          })}
        </nav>

        <div
          id="rf-settings-tabpanel"
          className="rf-settings-content"
          role="tabpanel"
          aria-labelledby={!isSearching ? `rf-settings-tab-${section}` : undefined}
        >
          {!anyMatchAtAll ? (
            <div className="rf-empty-state">
              <div>{t("settings.noMatch", { query: searchQuery })}</div>
              <button type="button" className="rf-btn-secondary" onClick={() => setSearchQuery("")}>
                {t("settings.clearSearchBtn")}
              </button>
            </div>
          ) : (
            <div ref={settingsColumnRef} className="rf-settings-column">
              {isSearching && (
                <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-tertiary)", marginBottom: 4 }}>
                  {t("settings.searchingBanner", { query: searchQuery.trim() })}
                </div>
              )}

              {/* 1. General & Appearance */}
              {anyGeneralVisible && (
                <div>
                  <div className="rf-settings-group-title">{t("settings.navGeneral")}</div>

                  {showLanguageRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.langTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.langDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.langAria")}>
                        {(
                          [
                            ["system", t("lang.system")],
                            ["zh-CN", t("lang.zhCN")],
                            ["en-US", t("lang.enUS")],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={languagePref === val}
                            className="rf-segmented-btn"
                            onClick={() => onSetLanguagePref?.(val)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showThemeRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.themeTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.themeDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.themeAria")}>
                        {(
                          [
                            ["system", t("theme.system")],
                            ["light", t("theme.light")],
                            ["dark", t("theme.dark")],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={themePref === val}
                            className="rf-segmented-btn"
                            onClick={(e) => {
                              const r = e.currentTarget.getBoundingClientRect();
                              onSetThemePref(val, { x: r.left + r.width / 2, y: r.top + r.height / 2 });
                            }}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showMotionRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.motionTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.motionDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.motionAria")}>
                        {(
                          [
                            ["system", t("motion.system")],
                            ["full", t("motion.full")],
                            ["reduced", t("motion.reduced")],
                            ["off", t("motion.off")],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={motionPref === val}
                            className="rf-segmented-btn"
                            onClick={() => onSetMotionPref?.(val)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showAccentRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.accentTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.accentDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.accentAria")}>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={accent === "blue"}
                          className="rf-segmented-btn"
                          onClick={() => onSetAccent("blue")}
                        >
                          <span className="rf-label-dot" style={{ background: "#0b63a8" }} />
                          <span>{t("accent.blue")}</span>
                        </button>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={accent === "copper"}
                          className="rf-segmented-btn"
                          onClick={() => onSetAccent("copper")}
                        >
                          <span className="rf-label-dot" style={{ background: "#b43a0a" }} />
                          <span>{t("accent.copper")}</span>
                        </button>
                      </div>
                    </div>
                  )}

                  {showDensityRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.densityTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.densityDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.densityAria")}>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={density === "compact"}
                          className="rf-segmented-btn"
                          onClick={() => onSetDensity("compact")}
                        >
                          {t("density.compact")}
                        </button>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={density === "comfortable"}
                          className="rf-segmented-btn"
                          onClick={() => onSetDensity("comfortable")}
                        >
                          {t("density.comfortable")}
                        </button>
                      </div>
                    </div>
                  )}

                  {showLayoutRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.layoutTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.layoutDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.layoutAria")}>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={layout === "right"}
                          className="rf-segmented-btn"
                          onClick={() => onSetLayout("right")}
                        >
                          {t("settings.layoutRight")}
                        </button>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={layout === "bottom"}
                          className="rf-segmented-btn"
                          onClick={() => onSetLayout("bottom")}
                        >
                          {t("settings.layoutBottom")}
                        </button>
                      </div>
                    </div>
                  )}

                  {showTrayRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.trayTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.trayDesc")}</span>
                      </div>
                      <SettingSwitch
                        checked={closeToTray}
                        label={t("settings.trayTitle")}
                        onToggle={onSetCloseToTray}
                      />
                    </div>
                  )}

                  {showNotifyRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.notifyTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.notifyDesc")}</span>
                      </div>
                      <div style={{ display: "inline-flex", alignItems: "center", gap: 10 }}>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          disabled={!desktopNotifications}
                          onClick={() => {
                            void api
                              .sendTestNotification()
                              .then(() => toast.success(t("settings.notifyTestSent")))
                              .catch((err) => toast.error(t("settings.notifyTestFailed", { err: String(err) })));
                          }}
                        >
                          {t("settings.notifyTestBtn")}
                        </button>
                        <SettingSwitch
                          checked={desktopNotifications}
                          label={t("settings.notifyTitle")}
                          onToggle={onSetDesktopNotifications}
                        />
                      </div>
                    </div>
                  )}

                  {showTaskbarBadgeRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.taskbarBadgeTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.taskbarBadgeDesc")}</span>
                      </div>
                      <div
                        className="rf-segmented"
                        role="radiogroup"
                        aria-label={t("settings.taskbarBadgeTitle")}
                      >
                        {(
                          [
                            ["count", t("settings.taskbarBadgeCount")],
                            ["dot", t("settings.taskbarBadgeDot")],
                            ["off", t("settings.taskbarBadgeOff")],
                          ] as const
                        ).map(([mode, label]) => (
                          <button
                            key={mode}
                            type="button"
                            role="radio"
                            aria-checked={taskbarBadgeMode === mode}
                            className="rf-segmented-btn"
                            onClick={() => onSetTaskbarBadgeMode?.(mode)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showFontSizeRow && (
                    <div className="rf-setting-row vertical">
                      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 16, flexWrap: "wrap" }}>
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">{t("settings.fontSizeTitle")}</span>
                          <span className="rf-setting-desc">{t("settings.fontSizeDesc")}</span>
                        </div>
                        <div style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={fontSize <= 12}
                            onClick={() => onSetFontSize(fontSize - 1)}
                            aria-label={t("settings.fontSizeDecAria")}
                          >
                            A-
                          </button>
                          <input
                            type="range"
                            min={12}
                            max={20}
                            step={1}
                            value={fontSize}
                            aria-label={t("settings.fontSizeSliderAria")}
                            onChange={(e) => onSetFontSize(Number(e.target.value))}
                            style={{ width: 120 }}
                          />
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={fontSize >= 20}
                            onClick={() => onSetFontSize(fontSize + 1)}
                            aria-label={t("settings.fontSizeIncAria")}
                          >
                            A+
                          </button>
                          <span className="mono tabular" style={{ fontSize: 12, minWidth: 36, textAlign: "right" }}>
                            {fontSize}px
                          </span>
                        </div>
                      </div>
                      <div className="rf-font-preview" style={{ fontSize }}>
                        {t("settings.fontPreview")}
                      </div>
                    </div>
                  )}

                  {showHiddenFoldersRow && (
                    <div className="rf-setting-row vertical">
                      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">{t("settings.hiddenFoldersTitle")}</span>
                          <span className="rf-setting-desc">{t("settings.hiddenFoldersDesc")}</span>
                        </div>
                        {hiddenEntries.length > 0 && onRestoreAllHiddenFolders && (
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={onRestoreAllHiddenFolders}
                          >
                            {t("settings.restoreAllFoldersBtn")}
                          </button>
                        )}
                      </div>
                      {hiddenEntries.length === 0 ? (
                        <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>
                          {t("settings.hiddenFoldersEmpty")}
                        </div>
                      ) : (
                        <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                          {hiddenEntries.map(({ account: acct, folder: fld }) => (
                            <div
                              key={`${acct.id}:${fld.id}`}
                              style={{
                                display: "flex",
                                alignItems: "center",
                                justifyContent: "space-between",
                                gap: 12,
                                padding: "5px 8px",
                                border: "1px solid var(--border-hairline)",
                                borderRadius: "var(--radius-control)",
                                background: "var(--surface-1)",
                                fontSize: 12,
                              }}
                            >
                              <span>
                                {acct.display_name} / {localizeFolderName(fld.role, fld.display_name, lang)}
                              </span>
                              {onUnhideFolder && (
                                <button
                                  type="button"
                                  className="rf-btn-secondary"
                                  onClick={() => onUnhideFolder(acct.id, fld.id)}
                                >
                                  {t("settings.restoreFolderBtn")}
                                </button>
                              )}
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* 2. Reading & Compose */}
              {anyReadingVisible && (
                <div>
                  <div className="rf-settings-group-title">{t("settings.navReadingCompose")}</div>

                  {showMarkReadRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.markReadTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.markReadDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.markReadAria")}>
                        {(
                          [
                            [0, t("settings.markReadImmediate")],
                            [2000, t("settings.markReadDelay2s")],
                            [5000, t("settings.markReadDelay5s")],
                            [-1, t("settings.markReadManual")],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={markReadDelayMs === val}
                            className="rf-segmented-btn"
                            onClick={() => onSetMarkReadDelayMs(val)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showCollapseQuotesRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.collapseQuotesTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.collapseQuotesDesc")}</span>
                      </div>
                      <SettingSwitch
                        checked={collapseQuotesDefault}
                        label={t("settings.collapseQuotesTitle")}
                        onToggle={onSetCollapseQuotesDefault}
                      />
                    </div>
                  )}

                  {showConfirmSendRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.confirmSendTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.confirmSendDesc")}</span>
                      </div>
                      <SettingSwitch
                        checked={confirmShortcutSend}
                        label={t("settings.confirmSendAria")}
                        onToggle={onSetConfirmShortcutSend}
                      />
                    </div>
                  )}

                  {showUndoSendRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.undoSendTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.undoSendDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.undoSendAria")}>
                        {(
                          [
                            [0, t("settings.off")],
                            [5, t("settings.secs", { secs: 5 })],
                            [10, t("settings.secs", { secs: 10 })],
                          ] as const
                        ).map(([secs, label]) => (
                          <button
                            key={secs}
                            type="button"
                            role="radio"
                            aria-checked={undoSendSecs === secs}
                            className="rf-segmented-btn"
                            onClick={() => onSetUndoSendSecs(secs)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showAutoSaveRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.autoSaveTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.autoSaveDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.autoSaveAria")}>
                        {(
                          [
                            [0, t("settings.off")],
                            [15, t("settings.secs", { secs: 15 })],
                            [30, t("settings.secs", { secs: 30 })],
                            [60, t("settings.secs", { secs: 60 })],
                          ] as const
                        ).map(([secs, label]) => (
                          <button
                            key={secs}
                            type="button"
                            role="radio"
                            aria-checked={composeAutoSaveSecs === secs}
                            className="rf-segmented-btn"
                            onClick={() => onSetComposeAutoSaveSecs(secs)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showDefaultSenderRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.defaultSenderTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.defaultSenderDesc")}</span>
                      </div>
                      <div style={{ display: "inline-flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                        <select
                          className="rf-input"
                          aria-label={t("settings.defaultSenderTitle")}
                          style={{ minWidth: 220 }}
                          value={selectedDefaultAcctValue}
                          onChange={(e) => onSetDefaultSendAccountId(e.target.value || null)}
                        >
                          <option value="">{t("settings.defaultSenderFollowActive")}</option>
                          {imapAccounts.map((a) => (
                            <option key={a.id} value={a.id}>
                              {a.display_name} &lt;{a.email}&gt;
                            </option>
                          ))}
                        </select>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          onClick={() => onChangeSection("signatures")}
                        >
                          <span>{t("settings.manageSignaturesBtn")}</span>
                          <ArrowRight size={12} />
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* 2.5 Custom Signatures */}
              {anySignaturesVisible && (
                <div>
                  <div className="rf-settings-group-title">{t("settings.navSignatures")}</div>
                  <SignatureManager
                    accounts={accounts}
                    signatures={signatures}
                    focusTarget={signatureFocusTarget}
                    onChanged={onRefreshSignatures}
                  />
                </div>
              )}

              {/* 3. Privacy & Security */}
              {anyPrivacyVisible && (
                <div>
                  <div className="rf-settings-group-title">{t("settings.navPrivacy")}</div>

                  {showRemoteImagesRow && (
                    <div className="rf-setting-row vertical">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.remoteImagesTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.remoteImagesDesc")}</span>
                      </div>
                      <div className="rf-radio-group" role="radiogroup" aria-label={t("settings.remoteImagesTitle")}>
                        <label className={`rf-radio-option${remoteImagePolicy === "trusted_only" ? " active" : ""}`}>
                          <input
                            type="radio"
                            name="rf-remote-image-policy"
                            value="trusted_only"
                            checked={remoteImagePolicy === "trusted_only"}
                            onChange={() => onSetRemoteImagePolicy?.("trusted_only")}
                          />
                          <span className="rf-radio-option-body">
                            <span className="rf-radio-option-label">{t("settings.remoteImagesTrustedOnly")}</span>
                            <span className="rf-radio-option-sub">{t("settings.remoteImagesTrustedOnlyDesc")}</span>
                          </span>
                        </label>
                        <label className={`rf-radio-option${remoteImagePolicy === "always" ? " active" : ""}`}>
                          <input
                            type="radio"
                            name="rf-remote-image-policy"
                            value="always"
                            checked={remoteImagePolicy === "always"}
                            onChange={() => onSetRemoteImagePolicy?.("always")}
                          />
                          <span className="rf-radio-option-body">
                            <span className="rf-radio-option-label">{t("settings.remoteImagesAlways")}</span>
                            <span className="rf-radio-option-sub">{t("settings.remoteImagesAlwaysDesc")}</span>
                          </span>
                        </label>
                      </div>
                      <div className="rf-setting-hint">{t("settings.remoteImagesImpactNote")}</div>
                    </div>
                  )}

                  {showBlockTrackersRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.blockTrackersTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.blockTrackersDesc")}</span>
                      </div>
                      <SettingSwitch
                        checked={blockTrackingPixels}
                        label={t("settings.blockTrackersTitle")}
                        onToggle={(next) => onSetBlockTrackingPixels?.(next)}
                      />
                    </div>
                  )}

                  {showTrustedSendersRow && (
                    <div className="rf-setting-row vertical">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.trustedTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.trustedDesc")}</span>
                      </div>

                      <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                        <input
                          className="rf-input mono"
                          aria-label={t("settings.trustedAddAria")}
                          style={{ flex: 1, minWidth: 220 }}
                          value={newSenderInput}
                          onChange={(e) => setNewSenderInput(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              void handleAddTrustedSender();
                            }
                          }}
                          placeholder={t("settings.trustedAddPlaceholder")}
                        />
                        <button
                          type="button"
                          className="rf-btn-primary"
                          disabled={addingSender || !newSenderInput.trim()}
                          onClick={() => void handleAddTrustedSender()}
                        >
                          {addingSender ? t("settings.adding") : t("settings.addTrustBtn")}
                        </button>
                      </div>

                      {trustedSenders.length > 0 && (
                        <input
                          className="rf-input"
                          aria-label={t("settings.trustedFilterAria")}
                          value={senderFilter}
                          onChange={(e) => setSenderFilter(e.target.value)}
                          placeholder={t("settings.trustedFilterPlaceholder", { count: trustedSenders.length })}
                        />
                      )}

                      {filteredTrustedSenders.length === 0 ? (
                        <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "4px 0" }}>
                          {trustedSenders.length === 0
                            ? t("settings.trustedEmpty")
                            : t("settings.trustedNoMatch")}
                        </div>
                      ) : (
                        <div style={{ borderTop: "1px solid var(--edge)" }}>
                          {filteredTrustedSenders.map((addr) => (
                            <div
                              key={addr}
                              style={{
                                display: "flex",
                                alignItems: "center",
                                justifyContent: "space-between",
                                gap: 10,
                                padding: "8px 0",
                                borderBottom: "1px solid var(--edge)",
                              }}
                            >
                              <span className="mono" style={{ fontSize: 12.5 }}>
                                {addr}
                              </span>
                              <button
                                type="button"
                                className="rf-btn-danger"
                                onClick={() => void onUntrustSender(addr)}
                              >
                                <Trash2 size={12} />
                                <span>{t("settings.removeBtn")}</span>
                              </button>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  )}

                  {showSecurityNotesRow && (
                    <div className="rf-setting-row vertical">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.securityTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.securityDesc")}</span>
                      </div>
                      <div style={{ display: "flex", flexDirection: "column", gap: 6, fontSize: 12, color: "var(--ink-secondary)" }}>
                        <div>{t("settings.secItem1")}</div>
                        <div>{t("settings.secItem2")}</div>
                        <div>{t("settings.secItem3")}</div>
                        <div>{t("settings.secItem4")}</div>
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* 4. Shortcuts */}
              {anyShortcutsVisible && (
                <div>
                  <div className="rf-settings-group-title">{t("settings.navShortcuts")}</div>

                  {showShortcutSchemeRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.shortcutSchemeTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.shortcutSchemeDesc")}</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label={t("settings.shortcutSchemeTitle")}>
                        {(
                          [
                            ["default", t("scheme.default")],
                            ["outlook", t("scheme.outlook")],
                            ["gmail", t("scheme.gmail")],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={shortcutScheme === val}
                            className="rf-segmented-btn"
                            onClick={() => onSetShortcutScheme(val)}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {showShortcutTableRow && (
                    <div className="rf-setting-row vertical">
                      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">{t("settings.shortcutTableTitle")}</span>
                          <span className="rf-setting-desc">{t("settings.shortcutTableDesc")}</span>
                        </div>
                        {!isSearching && (
                          <input
                            className="rf-input"
                            aria-label={t("settings.shortcutFilterAria")}
                            style={{ width: 210 }}
                            value={shortcutFilter}
                            onChange={(e) => setShortcutFilter(e.target.value)}
                            placeholder={t("settings.shortcutFilterPlaceholder")}
                          />
                        )}
                      </div>

                      {filteredShortcuts.length === 0 ? (
                        <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "6px 0" }}>
                          {t("settings.shortcutNoMatch")}
                        </div>
                      ) : (
                        (["settings.shortcutGroupGlobal", "settings.shortcutGroupList", "settings.shortcutGroupCompose"] as const).map((grpKey) => {
                          const rows = filteredShortcuts.filter((i) => i.groupKey === grpKey);
                          if (rows.length === 0) return null;
                          return (
                            <div key={grpKey} style={{ marginTop: 6 }}>
                              <div style={{ fontSize: 11.5, fontWeight: 600, color: "var(--ink-tertiary)", marginBottom: 4 }}>
                                {t(grpKey)}
                              </div>
                              <div className="rf-table-scroll">
                                <table className="rf-shortcut-table">
                                  <thead>
                                    <tr>
                                      <th scope="col">{t("settings.shortcutColAction")}</th>
                                      <th scope="col" style={{ width: 210, textAlign: "right" }}>{t("settings.shortcutColKey")}</th>
                                    </tr>
                                  </thead>
                                  <tbody>
                                    {rows.map((item) => (
                                      <tr key={item.actionKey}>
                                        <td>{t(item.actionKey)}</td>
                                        <td style={{ textAlign: "right" }}>
                                          <span className="rf-search-kbd">{shortcutKeysDisplay(item, shortcutScheme, t)}</span>
                                        </td>
                                      </tr>
                                    ))}
                                  </tbody>
                                </table>
                              </div>
                            </div>
                          );
                        })
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* 5. Storage, Quick Jumps & About */}
              {anyStorageVisible && (
                <div>
                  <div className="rf-settings-group-title">{t("settings.storageGroupTitle")}</div>

                  {showPathsRow && (
                    <>
                      <div className="rf-setting-row">
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">{t("settings.dataDirTitle")}</span>
                          <span className="rf-setting-desc mono" style={{ wordBreak: "break-all" }}>
                            {status?.data_dir || t("settings.readingPlaceholder")}
                          </span>
                        </div>
                        <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={!status?.data_dir}
                            onClick={() => {
                              void api.openDataDir().catch((err) => {
                                toast.error(t("settings.openDataDirFailed", { err: String(err) }));
                              });
                            }}
                          >
                            <FolderOpen size={12} />
                            <span>{t("settings.openDirBtn")}</span>
                          </button>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={!status?.data_dir}
                            onClick={() =>
                              status?.data_dir && copyText("data_dir", status.data_dir, t("settings.dataDirCopied"))
                            }
                          >
                            {copiedId === "data_dir" ? <Check size={12} /> : <Copy size={12} />}
                            <span>{t("settings.copyPathBtn")}</span>
                          </button>
                        </div>
                      </div>

                      <div className="rf-setting-row">
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">{t("settings.policyPathTitle")}</span>
                          <span className="rf-setting-desc mono" style={{ wordBreak: "break-all" }}>
                            {status?.policy_path || t("settings.readingPlaceholder")}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          disabled={!status?.policy_path}
                          onClick={() =>
                            status?.policy_path && copyText("policy_path", status.policy_path, t("settings.policyPathCopied"))
                          }
                        >
                          {copiedId === "policy_path" ? <Check size={12} /> : <Copy size={12} />}
                          <span>{t("settings.copyPathBtn")}</span>
                        </button>
                      </div>
                    </>
                  )}

                  {showRebuildRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.rebuildTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.rebuildDesc")}</span>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        disabled={rebuilding}
                        onClick={() => setConfirmRebuildOpen(true)}
                      >
                        <Database size={13} />
                        <span>{rebuilding ? t("settings.rebuilding") : t("settings.rebuildBtn")}</span>
                      </button>
                    </div>
                  )}

                  {showQuickJumpsRow && (
                    <div className="rf-setting-row vertical">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.quickJumpsTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.quickJumpsDesc")}</span>
                      </div>

                      <div style={{ borderTop: "1px solid var(--edge)" }}>
                        <div
                          style={{
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 10,
                            padding: "10px 0",
                            borderBottom: "1px solid var(--edge)",
                          }}
                        >
                          <div>
                            <div style={{ fontSize: 12.5, fontWeight: 500 }}>{t("tab.accountsArchive")}</div>
                            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              {t("settings.accountsArchiveSummary", {
                                imap: imapAccounts.length,
                                archive: archiveAccounts.length,
                              })}
                            </div>
                          </div>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => onJumpToWorkspaceTab("accounts_archive", "accounts")}
                          >
                            <span>{t("settings.openManagePage")}</span>
                            <ArrowRight size={12} />
                          </button>
                        </div>

                        <div
                          style={{
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 10,
                            padding: "10px 0",
                            borderBottom: "1px solid var(--edge)",
                          }}
                        >
                          <div>
                            <div style={{ fontSize: 12.5, fontWeight: 500 }}>{t("tab.filtersLabels")}</div>
                            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              {t("settings.filtersLabelsSummary", { count: labels.length })}
                            </div>
                          </div>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => onJumpToWorkspaceTab("filters_labels")}
                          >
                            <span>{t("settings.openManagePage")}</span>
                            <ArrowRight size={12} />
                          </button>
                        </div>

                        <div
                          style={{
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 10,
                            padding: "10px 0",
                            borderBottom: "1px solid var(--edge)",
                          }}
                        >
                          <div>
                            <div style={{ fontSize: 12.5, fontWeight: 500, display: "flex", alignItems: "center", gap: 6 }}>
                              <span>{t("tab.mcp")}</span>
                              <span className="rf-badge-tag">
                                {status?.mcp_endpoint ?? "127.0.0.1:47291"} · {status?.mcp_mode ?? "RO"}
                              </span>
                            </div>
                            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              {t("settings.mcpAuditDesc")}
                            </div>
                          </div>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => onJumpToWorkspaceTab("mcp")}
                          >
                            <span>{t("settings.openConsole")}</span>
                            <ArrowRight size={12} />
                          </button>
                        </div>
                      </div>
                    </div>
                  )}

                  {showUpdateRow && (
                    <div className="rf-setting-row vertical">
                      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, width: "100%" }}>
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">{t("settings.updateTitle")}</span>
                          <span className="rf-setting-desc">
                            {t("settings.updateDescPre")}<span className="mono">v{currentVersion}</span>{t("settings.updateDescEnd")}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          disabled={checkingUpdate || installingUpdate}
                          onClick={() => void handleCheckUpdate()}
                        >
                          <RefreshCw size={12} />
                          <span>{checkingUpdate ? t("settings.checkingUpdate") : t("settings.checkUpdateBtn")}</span>
                        </button>
                      </div>

                      <div
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          gap: 12,
                          paddingTop: 6,
                          borderTop: "1px solid var(--edge)",
                        }}
                      >
                        <span style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                          {t("settings.autoCheckUpdates")}
                        </span>
                        <SettingSwitch
                          checked={autoCheckUpdates}
                          onToggle={onSetAutoCheckUpdates}
                          label={t("settings.autoCheckUpdates")}
                        />
                      </div>

                      {updateInfo && !updateInfo.available && !updateError && (
                        <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                          {t("settings.upToDateBanner", { version: updateInfo.current_version })}
                        </div>
                      )}

                      {updateInfo?.available && updateInfo.version && (
                        <div
                          style={{
                            display: "flex",
                            flexDirection: "column",
                            gap: 8,
                            padding: "8px 10px",
                            border: "1px solid var(--edge)",
                            borderRadius: 4,
                            background: "var(--surface-0)",
                          }}
                        >
                          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                            <span style={{ fontSize: 12.5, fontWeight: 600 }}>
                              {t("settings.newVersionLabel")} <span className="mono">v{updateInfo.version}</span>
                            </span>
                            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                              <button
                                type="button"
                                className="rf-btn-secondary"
                                onClick={() => {
                                  void api
                                    .openExternalUrl(
                                      `https://github.com/saladfinger123/rustyfox/releases/tag/v${updateInfo.version}`,
                                    )
                                    .catch((err) => toast.error(t("settings.openBrowserFailed", { err: String(err) })));
                                }}
                              >
                                <ExternalLink size={12} />
                                <span>{t("settings.manualDownloadBtn")}</span>
                              </button>
                              <button
                                type="button"
                                className="rf-btn-primary"
                                disabled={installingUpdate || checkingUpdate}
                                onClick={() => {
                                  if (hasDirtyComposeTabs) {
                                    setConfirmUpdateRestartOpen(true);
                                  } else {
                                    void performInstallUpdate();
                                  }
                                }}
                              >
                                <Download size={12} />
                                <span>{installingUpdate ? t("settings.updatingBtn") : t("settings.downloadInstallBtn")}</span>
                              </button>
                            </div>
                          </div>
                          {(installingUpdate || updateProgress) && (() => {
                            const pct =
                              updateProgress?.stage === "installing"
                                ? 100
                                : updateProgress?.total && updateProgress.total > 0
                                  ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
                                  : 0;
                            const speedText =
                              updateSpeedBps >= 1024 * 1024
                                ? `${(updateSpeedBps / (1024 * 1024)).toFixed(2)} MB/s`
                                : updateSpeedBps > 0
                                  ? `${Math.round(updateSpeedBps / 1024)} KB/s`
                                  : "";
                            const statusText =
                              updateProgress?.stage === "installing"
                                ? t("settings.updateInstalling")
                                : updateProgress?.total
                                  ? `${t("settings.updateProgressPercent", {
                                      pct,
                                      downloaded: Math.round(updateProgress.downloaded / 1024),
                                      total: Math.round(updateProgress.total / 1024),
                                    })}${speedText ? ` · ${speedText}` : ""}`
                                  : updateProgress && updateProgress.downloaded > 0
                                    ? `${t("settings.updateProgressBytes", {
                                        downloaded: Math.round(updateProgress.downloaded / 1024),
                                      })}${speedText ? ` · ${speedText}` : ""}`
                                    : t("settings.updateConnecting");
                            return (
                              <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                                <div
                                  role="progressbar"
                                  aria-valuemin={0}
                                  aria-valuemax={100}
                                  aria-valuenow={pct}
                                  style={{
                                    height: 6,
                                    width: "100%",
                                    borderRadius: 3,
                                    background: "var(--surface-2)",
                                    border: "1px solid var(--edge)",
                                    overflow: "hidden",
                                  }}
                                >
                                  <div
                                    style={{
                                      height: "100%",
                                      width: `${pct}%`,
                                      background: "var(--accent)",
                                      transition: "width 120ms ease-out",
                                    }}
                                  />
                                </div>
                                <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                                  {statusText}
                                </div>
                              </div>
                            );
                          })()}
                          {updateInfo.notes && (
                            <div
                              style={{
                                maxHeight: 160,
                                overflowY: "auto",
                                paddingTop: 8,
                                borderTop: "1px solid var(--edge)",
                                fontSize: 12,
                                color: "var(--ink-secondary)",
                                whiteSpace: "pre-wrap",
                              }}
                            >
                              {updateInfo.notes}
                            </div>
                          )}
                        </div>
                      )}

                      {updateError && (
                        <div
                          role="alert"
                          style={{
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 8,
                            flexWrap: "wrap",
                            fontSize: 12,
                            color: "var(--status-danger)",
                          }}
                        >
                          <span>{updateError}</span>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => {
                              void api
                                .openExternalUrl("https://github.com/saladfinger123/rustyfox/releases")
                                .catch((err) => toast.error(t("settings.openBrowserFailed", { err: String(err) })));
                            }}
                          >
                            <ExternalLink size={12} />
                            <span>{t("settings.gotoReleases")}</span>
                          </button>
                        </div>
                      )}
                    </div>
                  )}

                  {showAboutRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.aboutTitle")}</span>
                        <span className="rf-setting-desc">
                          {t("settings.aboutLine1", { version: currentVersion })} <span className="mono">{status?.arch ?? t("settings.unknown")}</span> ·{" "}
                          {status?.demo_mode ? t("settings.modeDemo") : t("settings.modeNormal")}
                        </span>
                        <span className="rf-setting-desc mono" style={{ fontSize: 11.5 }}>
                          {t("settings.aboutEnvLine", {
                            mica: status?.mica_status ?? t("settings.unknown"),
                            decorum: status?.decorum_status ?? t("settings.unknown"),
                          })}
                        </span>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        onClick={() => {
                          void (async () => {
                            let backendDiag = "";
                            try {
                              backendDiag = await api.getDiagnosticsSummary();
                            } catch {
                              backendDiag = "";
                            }
                            const payload = backendDiag
                              ? `${backendDiag}\n--- ui_state ---\n${buildDiagnosticsPayload()}`
                              : buildDiagnosticsPayload();
                            copyText("diagnostics", payload, t("settings.diagnosticsCopied"));
                          })();
                        }}
                      >
                        {copiedId === "diagnostics" ? <Check size={12} /> : <Copy size={12} />}
                        <span>{t("settings.copyDiagnosticsBtn")}</span>
                      </button>
                    </div>
                  )}

                  {showResetRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">{t("settings.resetTitle")}</span>
                        <span className="rf-setting-desc">{t("settings.resetDesc")}</span>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-danger"
                        onClick={() => setConfirmResetOpen(true)}
                      >
                        <RotateCcw size={13} />
                        <span>{t("settings.resetBtn")}</span>
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      <ConfirmDialog
        open={confirmRebuildOpen}
        title={t("settings.confirmRebuildTitle")}
        description={t("settings.confirmRebuildDesc")}
        cancelLabel={t("common.cancel")}
        confirmLabel={rebuilding ? t("settings.rebuilding") : t("settings.rebuildNow")}
        busy={rebuilding}
        onCancel={() => setConfirmRebuildOpen(false)}
        onConfirm={() => {
          setRebuilding(true);
          void onRebuildIndex()
            .then(() => setConfirmRebuildOpen(false))
            .finally(() => setRebuilding(false));
        }}
      />

      <ConfirmDialog
        open={confirmResetOpen}
        title={t("settings.confirmResetTitle")}
        description={t("settings.confirmResetDesc")}
        cancelLabel={t("common.cancel")}
        confirmLabel={t("settings.resetConfirmBtn")}
        confirmDanger
        onCancel={() => setConfirmResetOpen(false)}
        onConfirm={() => {
          onResetPreferences();
          setConfirmResetOpen(false);
          toast.success(t("settings.resetDoneToast"));
        }}
      />

      <ConfirmDialog
        open={confirmUpdateRestartOpen}
        title={t("settings.confirmUpdateRestartTitle")}
        description={t("settings.confirmUpdateRestartDesc")}
        cancelLabel={t("settings.cancelKeepEditing")}
        confirmLabel={t("settings.continueInstallUpdate")}
        confirmDanger
        busy={installingUpdate}
        onCancel={() => setConfirmUpdateRestartOpen(false)}
        onConfirm={() => {
          setConfirmUpdateRestartOpen(false);
          void performInstallUpdate();
        }}
      />
    </div>
  );
}

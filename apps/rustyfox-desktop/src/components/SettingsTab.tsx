import { useCallback, useEffect, useMemo, useRef, useState } from "react";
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
import type {
  AccentMode,
  Account,
  ComposeAutoSaveSecs,
  DensityMode,
  LabelWithCounts,
  MarkReadOnSelectMode,
  PaneLayout,
  SettingsSection,
  ShellStatus,
  ShortcutScheme,
  Signature,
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
  signatures: Signature[];
  labels: LabelWithCounts[];
  trustedSenders: string[];
  strokeW: number;
  themePref: ThemePreference;
  accent: AccentMode;
  density: DensityMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  fontSize: number;
  collapseQuotesDefault: boolean;
  markReadOnSelect: MarkReadOnSelectMode;
  confirmShortcutSend: boolean;
  composeAutoSaveSecs: ComposeAutoSaveSecs;
  undoSendSecs: UndoSendSecs;
  closeToTray: boolean;
  desktopNotifications: boolean;
  autoCheckUpdates: boolean;
  defaultSendAccountId: string | null;
  hasDirtyComposeTabs?: boolean;
  initialUpdateInfo?: UpdateCheckResult | null;
  updateCheckTrigger?: number;
  onChangeSection: (section: SettingsSection) => void;
  onSetThemePref: (v: ThemePreference) => void;
  onSetAccent: (v: AccentMode) => void;
  onSetDensity: (v: DensityMode) => void;
  onSetLayout: (v: PaneLayout) => void;
  onSetShortcutScheme: (v: ShortcutScheme) => void;
  onSetFontSize: (v: number) => void;
  onSetCollapseQuotesDefault: (v: boolean) => void;
  onSetMarkReadOnSelect: (v: MarkReadOnSelectMode) => void;
  onSetConfirmShortcutSend: (v: boolean) => void;
  onSetComposeAutoSaveSecs: (v: ComposeAutoSaveSecs) => void;
  onSetUndoSendSecs: (v: UndoSendSecs) => void;
  onSetCloseToTray: (v: boolean) => void;
  onSetDesktopNotifications: (v: boolean) => void;
  onSetAutoCheckUpdates: (v: boolean) => void;
  onSetDefaultSendAccountId: (v: string | null) => void;
  onResetPreferences: () => void;
  onRefreshSignatures: () => Promise<void>;
  onTrustSender: (addr: string) => Promise<void>;
  onUntrustSender: (addr: string) => Promise<void>;
  onRebuildIndex: () => Promise<void>;
  onJumpToWorkspaceTab: (kind: "accounts_archive" | "filters_labels" | "mcp" | "contacts" | "attachments", sub?: "accounts" | "archive") => void;
}

interface ShortcutItem {
  group: "全局与标签页" | "邮件列表与阅读" | "写信与快速回复";
  action: string;
  keys: Record<ShortcutScheme, string>;
}

const SHORTCUT_ITEMS: ShortcutItem[] = [
  { group: "全局与标签页", action: "打开 / 关闭命令面板", keys: { default: "Ctrl+K", outlook: "Ctrl+K", gmail: "Ctrl+K" } },
  { group: "全局与标签页", action: "打开软件设置", keys: { default: "Ctrl+,", outlook: "Ctrl+,", gmail: "Ctrl+," } },
  { group: "全局与标签页", action: "打开快捷键速查表", keys: { default: "?", outlook: "?", gmail: "?" } },
  { group: "全局与标签页", action: "新建写邮件标签页", keys: { default: "Ctrl+N", outlook: "Ctrl+N", gmail: "C / Ctrl+N" } },
  { group: "全局与标签页", action: "立即同步当前 IMAP 账户", keys: { default: "F5 / F9", outlook: "F9 / F5", gmail: "F5 / F9" } },
  { group: "全局与标签页", action: "切换右侧 / 底部阅读区布局", keys: { default: "Ctrl+Shift+L", outlook: "Ctrl+Shift+L", gmail: "Ctrl+Shift+L" } },
  { group: "全局与标签页", action: "放大 / 缩小阅读正文字号", keys: { default: "Ctrl+Shift+> / <", outlook: "Ctrl+Shift+> / <", gmail: "Ctrl+Shift+> / <" } },
  { group: "全局与标签页", action: "切换下一个 / 上一个标签页", keys: { default: "Ctrl+Tab / Ctrl+Shift+Tab", outlook: "Ctrl+Tab / Ctrl+Shift+Tab", gmail: "Ctrl+Tab / Ctrl+Shift+Tab" } },
  { group: "全局与标签页", action: "切换到第 N 个标签页（9 为末页）", keys: { default: "Ctrl+1..9", outlook: "Ctrl+1..9", gmail: "Ctrl+1..9" } },
  { group: "全局与标签页", action: "关闭当前标签页", keys: { default: "Ctrl+W", outlook: "Ctrl+W", gmail: "Ctrl+W" } },
  { group: "全局与标签页", action: "关闭弹窗或关闭当前写信页", keys: { default: "Esc", outlook: "Esc", gmail: "Esc" } },

  { group: "邮件列表与阅读", action: "聚焦搜索框", keys: { default: "/ / Ctrl+E / F3", outlook: "Ctrl+E / / / F3", gmail: "/ / Ctrl+E / F3" } },
  { group: "邮件列表与阅读", action: "下一封 / 上一封邮件", keys: { default: "J / K 或 ↓ / ↑", outlook: "J / K 或 ↓ / ↑", gmail: "J / K 或 ↓ / ↑" } },
  { group: "邮件列表与阅读", action: "在独立标签页中打开选中邮件", keys: { default: "Enter", outlook: "Enter", gmail: "O / Enter" } },
  { group: "邮件列表与阅读", action: "标为已读 / 标为未读", keys: { default: "Ctrl+Q / Ctrl+U", outlook: "Ctrl+Q / Ctrl+U", gmail: "Ctrl+Q / Ctrl+U" } },
  { group: "邮件列表与阅读", action: "星标 / 取消星标", keys: { default: "S", outlook: "Insert", gmail: "S" } },
  { group: "邮件列表与阅读", action: "贴标签（批量或当前邮件）", keys: { default: "L", outlook: "L", gmail: "L" } },
  { group: "邮件列表与阅读", action: "归档邮件", keys: { default: "E", outlook: "Backspace", gmail: "E" } },
  { group: "邮件列表与阅读", action: "移至已删除", keys: { default: "Delete", outlook: "Delete", gmail: "# / Delete" } },
  { group: "邮件列表与阅读", action: "永久彻底删除（弹窗确认）", keys: { default: "Shift+Delete", outlook: "Shift+Delete", gmail: "Shift+Delete" } },
  { group: "邮件列表与阅读", action: "回复", keys: { default: "R / Ctrl+R", outlook: "Ctrl+R", gmail: "R / Ctrl+R" } },
  { group: "邮件列表与阅读", action: "全部回复", keys: { default: "A / Ctrl+Shift+R", outlook: "Ctrl+Shift+R", gmail: "A / Ctrl+Shift+R" } },
  { group: "邮件列表与阅读", action: "转发", keys: { default: "F / Ctrl+F", outlook: "Ctrl+F", gmail: "F / Ctrl+F" } },
  { group: "邮件列表与阅读", action: "查看原始邮件源码", keys: { default: "Ctrl+Alt+U", outlook: "Ctrl+Alt+U", gmail: "Ctrl+Alt+U" } },

  { group: "写信与快速回复", action: "发送邮件（写信页与快速回复框）", keys: { default: "Ctrl+Enter", outlook: "Ctrl+Enter", gmail: "Ctrl+Enter" } },
  { group: "写信与快速回复", action: "保存草稿（写信页）", keys: { default: "Ctrl+S", outlook: "Ctrl+S", gmail: "Ctrl+S" } },
  { group: "写信与快速回复", action: "关闭写信页（有改动时提示保存）", keys: { default: "Esc / Ctrl+W", outlook: "Esc / Ctrl+W", gmail: "Esc / Ctrl+W" } },
];

const NAV_SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: "general", label: "通用与外观" },
  { id: "reading_compose", label: "阅读与写信" },
  { id: "signatures", label: "自定义签名" },
  { id: "privacy", label: "隐私与安全" },
  { id: "shortcuts", label: "快捷键" },
  { id: "storage_about", label: "存储与关于" },
];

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
  signatures,
  labels,
  trustedSenders,
  strokeW,
  themePref,
  accent,
  density,
  layout,
  shortcutScheme,
  fontSize,
  collapseQuotesDefault,
  markReadOnSelect,
  confirmShortcutSend,
  composeAutoSaveSecs,
  undoSendSecs,
  closeToTray,
  desktopNotifications,
  autoCheckUpdates,
  defaultSendAccountId,
  hasDirtyComposeTabs = false,
  initialUpdateInfo = null,
  updateCheckTrigger = 0,
  onChangeSection,
  onSetThemePref,
  onSetAccent,
  onSetDensity,
  onSetLayout,
  onSetShortcutScheme,
  onSetFontSize,
  onSetCollapseQuotesDefault,
  onSetMarkReadOnSelect,
  onSetConfirmShortcutSend,
  onSetComposeAutoSaveSecs,
  onSetUndoSendSecs,
  onSetCloseToTray,
  onSetDesktopNotifications,
  onSetAutoCheckUpdates,
  onSetDefaultSendAccountId,
  onResetPreferences,
  onRefreshSignatures,
  onTrustSender,
  onUntrustSender,
  onRebuildIndex,
  onJumpToWorkspaceTab,
}: SettingsTabProps) {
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
  const [confirmUpdateRestartOpen, setConfirmUpdateRestartOpen] = useState(false);
  const lastTriggerRef = useRef(0);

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
        setUpdateProgress(evt.payload);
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
        toast.info(`发现新版本 v${res.version}`);
      } else {
        toast.success(`当前已是最新版本 v${res.current_version}`);
      }
    } catch (err) {
      const msg = String(err);
      setUpdateError(msg);
      toast.error(msg);
    } finally {
      setCheckingUpdate(false);
    }
  }, [checkingUpdate, installingUpdate]);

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

  const copyText = (key: string, value: string, successMessage: string) => {
    void navigator.clipboard
      .writeText(value)
      .then(() => {
        setCopiedId(key);
        window.setTimeout(() => setCopiedId(null), 1500);
        toast.success(successMessage);
      })
      .catch((err) => toast.error(`复制失败：${String(err)}`));
  };

  const handleAddTrustedSender = async () => {
    const clean = newSenderInput.trim().toLowerCase();
    if (!clean || !clean.includes("@")) {
      toast.error("请输入有效的发件人邮箱地址");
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

  const effectiveShortcutQuery = (shortcutFilter || searchQuery).trim().toLowerCase();
  const filteredShortcuts = useMemo(() => {
    if (!effectiveShortcutQuery) return SHORTCUT_ITEMS;
    return SHORTCUT_ITEMS.filter(
      (item) =>
        item.action.toLowerCase().includes(effectiveShortcutQuery) ||
        item.group.toLowerCase().includes(effectiveShortcutQuery) ||
        item.keys[shortcutScheme].toLowerCase().includes(effectiveShortcutQuery),
    );
  }, [effectiveShortcutQuery, shortcutScheme]);

  // Reset inline confirm modals if tab switches
  useEffect(() => {
    setConfirmRebuildOpen(false);
    setConfirmResetOpen(false);
  }, [section]);

  const matchesKeyword = (...terms: string[]) => {
    if (!normalizedSearch) return true;
    return terms.some((t) => t.toLowerCase().includes(normalizedSearch));
  };

  // Visibility checks per row so global search works seamlessly across all 5 sections
  const showThemeRow = (isSearching || section === "general") && matchesKeyword("主题模式 浅色 深色 跟随系统 theme light dark system 外观");
  const showAccentRow = (isSearching || section === "general") && matchesKeyword("强调色 主题色 蓝 铜 accent blue copper 外观");
  const showDensityRow = (isSearching || section === "general") && matchesKeyword("邮件列表密度 紧凑 舒适 density compact comfortable");
  const showLayoutRow = (isSearching || section === "general") && matchesKeyword("阅读窗格布局 右侧分栏 底部阅读 layout right bottom");
  const showFontSizeRow = (isSearching || section === "general") && matchesKeyword("阅读正文字号 字体 大小 font size 缩放 预览");
  const showTrayRow = (isSearching || section === "general") && matchesKeyword("系统托盘 最小化 关闭 后台保活 tray close idle");
  const showNotifyRow = (isSearching || section === "general") && matchesKeyword("桌面通知 原生通知 新邮件提醒 notification toast");

  const showMarkReadRow = (isSearching || section === "reading_compose") && matchesKeyword("选中未读邮件 自动标已读 立即 停留 1秒 手动 mark read");
  const showCollapseQuotesRow = (isSearching || section === "reading_compose") && matchesKeyword("折叠引用 历史引用 blockquote 阅读");
  const showConfirmSendRow = (isSearching || section === "reading_compose") && matchesKeyword("Ctrl+Enter 快捷键发信 二次确认 发送确认 confirm send");
  const showUndoSendRow = (isSearching || section === "reading_compose") && matchesKeyword("撤回发送 延迟发送 5秒 10秒 undo send");
  const showAutoSaveRow = (isSearching || section === "reading_compose") && matchesKeyword("自动保存 草稿 间隔 autosave draft");
  const showDefaultSenderRow = (isSearching || section === "reading_compose") && matchesKeyword("默认发件账户 发件签名 signature 账户");
  const showSignaturesSection =
    (isSearching || section === "signatures") &&
    (matchesKeyword("自定义签名 富文本 签名模板 新建默认 回复默认 signature") ||
      signatures.some((s) => s.name.toLowerCase().includes(normalizedSearch)));

  const showTrustedSendersRow =
    (isSearching || section === "privacy") &&
    (matchesKeyword("信任 远程图片 发件人 白名单 隐私 trusted sender remote image") ||
      trustedSenders.some((s) => s.toLowerCase().includes(normalizedSearch)));
  const showSecurityNotesRow = (isSearching || section === "privacy") && matchesKeyword("内置安全防护 隐私 私网 代理 外链 附件 安全标记");

  const showShortcutSchemeRow = (isSearching || section === "shortcuts") && matchesKeyword("快捷键方案 默认 outlook gmail shortcut scheme");
  const showShortcutTableRow =
    (isSearching || section === "shortcuts") &&
    (matchesKeyword("快捷键速查 表 按键 keybind") || filteredShortcuts.length > 0);

  const showPathsRow = (isSearching || section === "storage_about") && matchesKeyword("数据目录 策略文件 mcp_policy.toml 存储 路径 path");
  const showRebuildRow = (isSearching || section === "storage_about") && matchesKeyword("重建本地索引 索引 全文 search rebuild index");
  const showQuickJumpsRow = (isSearching || section === "storage_about") && matchesKeyword("账户与归档 过滤器与标签 MCP 审计 快捷入口");
  const showUpdateRow = (isSearching || section === "storage_about") && matchesKeyword("更新 检查更新 自动更新 版本升级 软件更新 update");
  const showAboutRow = (isSearching || section === "storage_about") && matchesKeyword("关于 版本 架构 Mica Decorum 诊断信息 about");
  const showResetRow = (isSearching || section === "storage_about") && matchesKeyword("恢复默认偏好 重置 reset preferences");

  const anyGeneralVisible = showThemeRow || showAccentRow || showDensityRow || showLayoutRow || showFontSizeRow || showTrayRow || showNotifyRow;
  const anyReadingVisible = showMarkReadRow || showCollapseQuotesRow || showConfirmSendRow || showUndoSendRow || showAutoSaveRow || showDefaultSenderRow;
  const anySignaturesVisible = showSignaturesSection;
  const anyPrivacyVisible = showTrustedSendersRow || showSecurityNotesRow;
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

  const currentVersion = status?.app_version ?? "0.0.2";

  const buildDiagnosticsPayload = () =>
    JSON.stringify(
      {
        app: status?.app_name ?? "RustyFox",
        version: currentVersion,
        arch: status?.arch ?? "aarch64",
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
          themePref,
          accent,
          density,
          layout,
          shortcutScheme,
          fontSize,
          collapseQuotesDefault,
          markReadOnSelect,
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
          <span>软件设置</span>
        </div>
        <div className="rf-search-bar" style={{ width: 280 }}>
          <Search size={13} strokeWidth={strokeW} />
          <input
            className="rf-search-input"
            aria-label="搜索设置项"
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="搜索设置项、快捷键或白名单..."
          />
          {searchQuery && (
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 20, height: 20 }}
              aria-label="清空设置搜索"
              onClick={() => setSearchQuery("")}
            >
              <X size={12} />
            </button>
          )}
        </div>
      </div>

      <div className="rf-settings-body">
        <nav className="rf-settings-nav" role="tablist" aria-orientation="vertical" aria-label="设置分类">
          {NAV_SECTIONS.map((nav) => {
            const active = !isSearching && section === nav.id;
            return (
              <button
                key={nav.id}
                type="button"
                role="tab"
                aria-selected={active}
                className={`rf-nav-item${active ? " active" : ""}`}
                onClick={() => {
                  setSearchQuery("");
                  onChangeSection(nav.id);
                }}
              >
                <span className="rf-nav-left">
                  <SectionIcon id={nav.id} strokeW={strokeW} />
                  <span className="rf-nav-label">{nav.label}</span>
                </span>
              </button>
            );
          })}
        </nav>

        <div className="rf-settings-content" role="tabpanel">
          {!anyMatchAtAll ? (
            <div className="rf-empty-state">
              <div>未找到匹配「{searchQuery}」的设置项</div>
              <button type="button" className="rf-btn-secondary" onClick={() => setSearchQuery("")}>
                清空搜索
              </button>
            </div>
          ) : (
            <div className="rf-settings-column">
              {isSearching && (
                <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-tertiary)", marginBottom: 4 }}>
                  正在跨全部分类筛选「{searchQuery.trim()}」
                </div>
              )}

              {/* 1. 通用与外观 */}
              {anyGeneralVisible && (
                <div>
                  <div className="rf-settings-group-title">通用与外观</div>

                  {showThemeRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">主题模式</span>
                        <span className="rf-setting-desc">切换浅色、深色或跟随系统外观，并同步原生窗口边框。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="主题模式">
                        {(
                          [
                            ["system", "跟随系统"],
                            ["light", "浅色"],
                            ["dark", "深色"],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={themePref === val}
                            className="rf-segmented-btn"
                            onClick={() => onSetThemePref(val)}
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
                        <span className="rf-setting-title">界面强调色</span>
                        <span className="rf-setting-desc">用于主按钮、选中高亮与焦点轮廓。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="界面强调色">
                        <button
                          type="button"
                          role="radio"
                          aria-checked={accent === "blue"}
                          className="rf-segmented-btn"
                          onClick={() => onSetAccent("blue")}
                        >
                          <span className="rf-label-dot" style={{ background: "#3b6ec8" }} />
                          <span>Macro Blue</span>
                        </button>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={accent === "copper"}
                          className="rf-segmented-btn"
                          onClick={() => onSetAccent("copper")}
                        >
                          <span className="rf-label-dot" style={{ background: "#c2410c" }} />
                          <span>Rust-Fox Copper</span>
                        </button>
                      </div>
                    </div>
                  )}

                  {showDensityRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">邮件列表密度</span>
                        <span className="rf-setting-desc">紧凑模式（46px）展示更多封数，舒适模式（74px）保留正文摘要预览。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="邮件列表密度">
                        <button
                          type="button"
                          role="radio"
                          aria-checked={density === "compact"}
                          className="rf-segmented-btn"
                          onClick={() => onSetDensity("compact")}
                        >
                          紧凑
                        </button>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={density === "comfortable"}
                          className="rf-segmented-btn"
                          onClick={() => onSetDensity("comfortable")}
                        >
                          舒适
                        </button>
                      </div>
                    </div>
                  )}

                  {showLayoutRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">阅读窗格布局</span>
                        <span className="rf-setting-desc">选择邮件列表与正文预览的排布方式（Ctrl+Shift+L）。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="阅读窗格布局">
                        <button
                          type="button"
                          role="radio"
                          aria-checked={layout === "right"}
                          className="rf-segmented-btn"
                          onClick={() => onSetLayout("right")}
                        >
                          右侧分栏
                        </button>
                        <button
                          type="button"
                          role="radio"
                          aria-checked={layout === "bottom"}
                          className="rf-segmented-btn"
                          onClick={() => onSetLayout("bottom")}
                        >
                          底部阅读
                        </button>
                      </div>
                    </div>
                  )}

                  {showTrayRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">关闭窗口时最小化至系统托盘</span>
                        <span className="rf-setting-desc">开启后点击关闭按钮仅隐藏窗口，后台持续运行 IMAP IDLE 推送；需退出请右键托盘图标选择「退出 RustyFox」。</span>
                      </div>
                      <SettingSwitch
                        checked={closeToTray}
                        label="关闭窗口时最小化至系统托盘"
                        onToggle={onSetCloseToTray}
                      />
                    </div>
                  )}

                  {showNotifyRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">Windows 原生新邮件桌面通知</span>
                        <span className="rf-setting-desc">后台同步收到未读收件箱新邮件时弹出系统通知（多封自动合并防刷屏，点击托盘可直达新邮件）。</span>
                      </div>
                      <div style={{ display: "inline-flex", alignItems: "center", gap: 10 }}>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          disabled={!desktopNotifications}
                          onClick={() => {
                            void api
                              .sendTestNotification()
                              .then(() => toast.success("已发送系统测试通知"))
                              .catch((err) => toast.error(`测试通知失败：${String(err)}`));
                          }}
                        >
                          发送测试通知
                        </button>
                        <SettingSwitch
                          checked={desktopNotifications}
                          label="Windows 原生新邮件桌面通知"
                          onToggle={onSetDesktopNotifications}
                        />
                      </div>
                    </div>
                  )}

                  {showFontSizeRow && (
                    <div className="rf-setting-row vertical">
                      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 16, flexWrap: "wrap" }}>
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">阅读正文字号</span>
                          <span className="rf-setting-desc">调节 12px–20px 正文基础字号（也可按 Ctrl+Shift+&gt; / &lt; 快捷缩放）。</span>
                        </div>
                        <div style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={fontSize <= 12}
                            onClick={() => onSetFontSize(fontSize - 1)}
                            aria-label="减小正文字号"
                          >
                            A-
                          </button>
                          <input
                            type="range"
                            min={12}
                            max={20}
                            step={1}
                            value={fontSize}
                            aria-label="正文字号滑块"
                            onChange={(e) => onSetFontSize(Number(e.target.value))}
                            style={{ width: 120 }}
                          />
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={fontSize >= 20}
                            onClick={() => onSetFontSize(fontSize + 1)}
                            aria-label="增大正文字号"
                          >
                            A+
                          </button>
                          <span className="mono tabular" style={{ fontSize: 12, minWidth: 36, textAlign: "right" }}>
                            {fontSize}px
                          </span>
                        </div>
                      </div>
                      <div className="rf-font-preview" style={{ fontSize }}>
                        RustyFox 邮件正文预览：2026 年 Q3 项目进度与发票明细已同步完成。The quick brown fox jumps over the lazy dog.
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* 2. 阅读与写信 */}
              {anyReadingVisible && (
                <div>
                  <div className="rf-settings-group-title">阅读与写信</div>

                  {showMarkReadRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">选中未读邮件自动标为已读</span>
                        <span className="rf-setting-desc">切换其他邮件或文件夹时会自动取消尚未触发的延时标记。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="自动标已读策略">
                        {(
                          [
                            ["immediate", "立即"],
                            ["delay_1s", "停留 1 秒后"],
                            ["manual", "仅手动"],
                          ] as const
                        ).map(([val, label]) => (
                          <button
                            key={val}
                            type="button"
                            role="radio"
                            aria-checked={markReadOnSelect === val}
                            className="rf-segmented-btn"
                            onClick={() => onSetMarkReadOnSelect(val)}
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
                        <span className="rf-setting-title">阅读时默认折叠历史引用内容</span>
                        <span className="rf-setting-desc">隐藏邮件中的引用段落（可在阅读栏上方随时临时展开）。</span>
                      </div>
                      <SettingSwitch
                        checked={collapseQuotesDefault}
                        label="阅读时默认折叠历史引用内容"
                        onToggle={onSetCollapseQuotesDefault}
                      />
                    </div>
                  )}

                  {showConfirmSendRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">Ctrl+Enter 快捷键发信前二次确认</span>
                        <span className="rf-setting-desc">防止误触快捷键立即外发邮件（写信页与快速回复框均生效）。</span>
                      </div>
                      <SettingSwitch
                        checked={confirmShortcutSend}
                        label="快捷键发信前二次确认"
                        onToggle={onSetConfirmShortcutSend}
                      />
                    </div>
                  )}

                  {showUndoSendRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">发送邮件延迟撤回（Undo Send）</span>
                        <span className="rf-setting-desc">点击发送后提供短暂倒计时缓冲，可一键撤销并返回编辑。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="发送延迟撤回时长">
                        {(
                          [
                            [0, "关闭"],
                            [5, "5 秒"],
                            [10, "10 秒"],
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
                        <span className="rf-setting-title">写信草稿自动保存间隔</span>
                        <span className="rf-setting-desc">编辑邮件时按固定停顿间隔自动存入本地草稿箱。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="草稿自动保存间隔">
                        {(
                          [
                            [0, "关闭"],
                            [15, "15 秒"],
                            [30, "30 秒"],
                            [60, "60 秒"],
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
                        <span className="rf-setting-title">默认发件账户</span>
                        <span className="rf-setting-desc">
                          新建写信时优先使用的在线发件账户（若已删除则回退到当前活动账户）。
                        </span>
                      </div>
                      <div style={{ display: "inline-flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                        <select
                          className="rf-input"
                          aria-label="默认发件账户"
                          style={{ minWidth: 220 }}
                          value={selectedDefaultAcctValue}
                          onChange={(e) => onSetDefaultSendAccountId(e.target.value || null)}
                        >
                          <option value="">跟随当前活动账户</option>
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
                          <span>管理自定义签名</span>
                          <ArrowRight size={12} />
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* 2.5 自定义签名 */}
              {anySignaturesVisible && (
                <div>
                  <div className="rf-settings-group-title">自定义签名</div>
                  <SignatureManager
                    accounts={accounts}
                    signatures={signatures}
                    onChanged={onRefreshSignatures}
                  />
                </div>
              )}

              {/* 3. 隐私与安全 */}
              {anyPrivacyVisible && (
                <div>
                  <div className="rf-settings-group-title">隐私与安全</div>

                  {showTrustedSendersRow && (
                    <div className="rf-setting-row vertical">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">已信任远程图片发件人白名单</span>
                        <span className="rf-setting-desc">
                          仅对白名单内发件人自动加载远程图片；其余邮件默认拦截外链追踪像素，需在阅读区手动放行。
                        </span>
                      </div>

                      <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                        <input
                          className="rf-input mono"
                          aria-label="添加信任发件人邮箱"
                          style={{ flex: 1, minWidth: 220 }}
                          value={newSenderInput}
                          onChange={(e) => setNewSenderInput(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              void handleAddTrustedSender();
                            }
                          }}
                          placeholder="输入邮箱地址，例如 billing@partner.cn"
                        />
                        <button
                          type="button"
                          className="rf-btn-primary"
                          disabled={addingSender || !newSenderInput.trim()}
                          onClick={() => void handleAddTrustedSender()}
                        >
                          {addingSender ? "添加中..." : "添加信任"}
                        </button>
                      </div>

                      {trustedSenders.length > 0 && (
                        <input
                          className="rf-input"
                          aria-label="筛选已信任发件人"
                          value={senderFilter}
                          onChange={(e) => setSenderFilter(e.target.value)}
                          placeholder={`筛选已信任发件人（共 ${trustedSenders.length} 位）...`}
                        />
                      )}

                      {filteredTrustedSenders.length === 0 ? (
                        <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "4px 0" }}>
                          {trustedSenders.length === 0 ? "当前尚未信任任何远程图片发件人" : "无匹配的已信任发件人"}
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
                                <span>移除</span>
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
                        <span className="rf-setting-title">内置隐私与安全防护机制</span>
                        <span className="rf-setting-desc">以下边界默认启用并由客户端沙箱与本地内核强制执行：</span>
                      </div>
                      <div style={{ display: "flex", flexDirection: "column", gap: 6, fontSize: 12, color: "var(--ink-secondary)" }}>
                        <div>• 远程图片默认拦截：仅在「本次显示」或发件人位于上方白名单时，经本地私网拦截代理（屏蔽回环/内网地址并拦截 SVG）转内联后展示。</div>
                        <div>• 阅读窗格隔离：邮件正文运行在严格沙箱 iframe 中，仅允许小写 http/https 外链交由系统默认浏览器打开。</div>
                        <div>• 下载附件安全：提取至下载目录时自动过滤非法字符与系统保留名，同名递增防覆盖并写入 Windows 安全区域标记（ZoneId=3）。</div>
                        <div>• 本机 MCP 权限边界：默认仅只读，全部写入与发信开关均须在「MCP 与审计」页面由用户显式开启。</div>
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* 4. 快捷键 */}
              {anyShortcutsVisible && (
                <div>
                  <div className="rf-settings-group-title">快捷键</div>

                  {showShortcutSchemeRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">快捷键方案</span>
                        <span className="rf-setting-desc">切换方案后下方速查表及全局键位立即同步生效。</span>
                      </div>
                      <div className="rf-segmented" role="radiogroup" aria-label="快捷键方案">
                        {(
                          [
                            ["default", "默认"],
                            ["outlook", "Outlook"],
                            ["gmail", "Gmail"],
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
                          <span className="rf-setting-title">快捷键速查表</span>
                          <span className="rf-setting-desc">注：单键快捷键在输入框内不触发，在邮件正文阅读区中自动透传生效。</span>
                        </div>
                        {!isSearching && (
                          <input
                            className="rf-input"
                            aria-label="过滤快捷键"
                            style={{ width: 210 }}
                            value={shortcutFilter}
                            onChange={(e) => setShortcutFilter(e.target.value)}
                            placeholder="筛选功能或按键..."
                          />
                        )}
                      </div>

                      {filteredShortcuts.length === 0 ? (
                        <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "6px 0" }}>
                          无匹配的快捷键条目
                        </div>
                      ) : (
                        (["全局与标签页", "邮件列表与阅读", "写信与快速回复"] as const).map((grp) => {
                          const rows = filteredShortcuts.filter((i) => i.group === grp);
                          if (rows.length === 0) return null;
                          return (
                            <div key={grp} style={{ marginTop: 6 }}>
                              <div style={{ fontSize: 11.5, fontWeight: 600, color: "var(--ink-tertiary)", marginBottom: 4 }}>
                                {grp}
                              </div>
                              <table className="rf-shortcut-table">
                                <thead>
                                  <tr>
                                    <th>操作说明</th>
                                    <th style={{ width: 210, textAlign: "right" }}>当前按键</th>
                                  </tr>
                                </thead>
                                <tbody>
                                  {rows.map((item) => (
                                    <tr key={item.action}>
                                      <td>{item.action}</td>
                                      <td style={{ textAlign: "right" }}>
                                        <span className="rf-search-kbd">{item.keys[shortcutScheme]}</span>
                                      </td>
                                    </tr>
                                  ))}
                                </tbody>
                              </table>
                            </div>
                          );
                        })
                      )}
                    </div>
                  )}
                </div>
              )}

              {/* 5. 存储、快捷入口与关于 */}
              {anyStorageVisible && (
                <div>
                  <div className="rf-settings-group-title">存储、快捷入口与关于</div>

                  {showPathsRow && (
                    <>
                      <div className="rf-setting-row">
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">本地邮件与数据库目录</span>
                          <span className="rf-setting-desc mono" style={{ wordBreak: "break-all" }}>
                            {status?.data_dir || "(读取中...)"}
                          </span>
                        </div>
                        <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={!status?.data_dir}
                            onClick={() => {
                              void api.openDataDir().catch((err) => {
                                toast.error(`无法打开数据目录：${String(err)}`);
                              });
                            }}
                          >
                            <FolderOpen size={12} />
                            <span>打开目录</span>
                          </button>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={!status?.data_dir}
                            onClick={() =>
                              status?.data_dir && copyText("data_dir", status.data_dir, "已复制数据目录路径")
                            }
                          >
                            {copiedId === "data_dir" ? <Check size={12} /> : <Copy size={12} />}
                            <span>复制路径</span>
                          </button>
                        </div>
                      </div>

                      <div className="rf-setting-row">
                        <div className="rf-setting-info">
                          <span className="rf-setting-title">MCP 安全策略配置文件</span>
                          <span className="rf-setting-desc mono" style={{ wordBreak: "break-all" }}>
                            {status?.policy_path || "(读取中...)"}
                          </span>
                        </div>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          disabled={!status?.policy_path}
                          onClick={() =>
                            status?.policy_path && copyText("policy_path", status.policy_path, "已复制策略文件路径")
                          }
                        >
                          {copiedId === "policy_path" ? <Check size={12} /> : <Copy size={12} />}
                          <span>复制路径</span>
                        </button>
                      </div>
                    </>
                  )}

                  {showRebuildRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">重建本地邮件索引</span>
                        <span className="rf-setting-desc">
                          重新扫描磁盘上的标准邮件文件树并重建全文检索索引（不会删除已存邮件或账户配置）。
                        </span>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        disabled={rebuilding}
                        onClick={() => setConfirmRebuildOpen(true)}
                      >
                        <Database size={13} />
                        <span>{rebuilding ? "重建中..." : "重建本地索引"}</span>
                      </button>
                    </div>
                  )}

                  {showQuickJumpsRow && (
                    <div className="rf-setting-row vertical">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">专项管理入口</span>
                        <span className="rf-setting-desc">当前账户、规则与本机 MCP 状态摘要及直达入口：</span>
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
                            <div style={{ fontSize: 12.5, fontWeight: 500 }}>账户与归档</div>
                            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              在线 IMAP 账户 {imapAccounts.length} 个 · 本地归档 {archiveAccounts.length} 个
                            </div>
                          </div>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => onJumpToWorkspaceTab("accounts_archive", "accounts")}
                          >
                            <span>打开管理页</span>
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
                            <div style={{ fontSize: 12.5, fontWeight: 500 }}>过滤器与标签</div>
                            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              当前已配置彩色标签 {labels.length} 个
                            </div>
                          </div>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => onJumpToWorkspaceTab("filters_labels")}
                          >
                            <span>打开管理页</span>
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
                              <span>MCP 与审计</span>
                              <span className="rf-badge-tag">
                                {status?.mcp_endpoint ?? "127.0.0.1:47291"} · {status?.mcp_mode ?? "RO"}
                              </span>
                            </div>
                            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              管理本地 HTTP/stdio MCP 权限开关与实时调用审计日志
                            </div>
                          </div>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            onClick={() => onJumpToWorkspaceTab("mcp")}
                          >
                            <span>打开控制台</span>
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
                          <span className="rf-setting-title">软件更新</span>
                          <span className="rf-setting-desc">
                            从 GitHub Releases 校验 minisign 签名并安全升级客户端（当前版本 <span className="mono">v{currentVersion}</span>）
                          </span>
                        </div>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          disabled={checkingUpdate || installingUpdate}
                          onClick={() => void handleCheckUpdate()}
                        >
                          <RefreshCw size={12} />
                          <span>{checkingUpdate ? "检查中..." : "检查更新"}</span>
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
                        <span style={{ fontSize: 12, color: "var(--ink-secondary)" }}>启动时自动检查更新</span>
                        <SettingSwitch
                          checked={autoCheckUpdates}
                          onToggle={onSetAutoCheckUpdates}
                          label="启动时自动检查更新"
                        />
                      </div>

                      {updateInfo && !updateInfo.available && !updateError && (
                        <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                          当前已是最新版本 v{updateInfo.current_version}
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
                          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                            <span style={{ fontSize: 12.5, fontWeight: 600 }}>
                              发现新版本 <span className="mono">v{updateInfo.version}</span>
                            </span>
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
                              <span>{installingUpdate ? "更新中..." : "下载并安装"}</span>
                            </button>
                          </div>
                          {updateInfo.notes && (
                            <div style={{ fontSize: 12, color: "var(--ink-secondary)", whiteSpace: "pre-wrap" }}>
                              {updateInfo.notes}
                            </div>
                          )}
                          {updateProgress && (
                            <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                              {updateProgress.stage === "installing"
                                ? "已完成下载，正在启动安装并重启..."
                                : updateProgress.total
                                  ? `正在下载：${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}% (${Math.round(updateProgress.downloaded / 1024)} / ${Math.round(updateProgress.total / 1024)} KB)`
                                  : `正在下载：${Math.round(updateProgress.downloaded / 1024)} KB`}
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
                                .catch((err) => toast.error(`无法打开浏览器：${String(err)}`));
                            }}
                          >
                            <ExternalLink size={12} />
                            <span>前往 GitHub Releases</span>
                          </button>
                        </div>
                      )}
                    </div>
                  )}

                  {showAboutRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">关于 RustyFox 与运行环境</span>
                        <span className="rf-setting-desc">
                          版本 {currentVersion} · 架构 <span className="mono">{status?.arch ?? "aarch64"}</span> ·{" "}
                          {status?.demo_mode ? "演示数据集模式" : "正常存储模式"}
                        </span>
                        <span className="rf-setting-desc mono" style={{ fontSize: 11.5 }}>
                          窗口材质：{status?.mica_status ?? "未知"} · 贴靠支持：{status?.decorum_status ?? "未知"}
                        </span>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        onClick={() =>
                          copyText("diagnostics", buildDiagnosticsPayload(), "已复制非敏感环境诊断信息")
                        }
                      >
                        {copiedId === "diagnostics" ? <Check size={12} /> : <Copy size={12} />}
                        <span>复制诊断信息</span>
                      </button>
                    </div>
                  )}

                  {showResetRow && (
                    <div className="rf-setting-row">
                      <div className="rf-setting-info">
                        <span className="rf-setting-title">恢复默认界面偏好</span>
                        <span className="rf-setting-desc">
                          仅重置主题、强调色、密度、布局、阅读/写信与快捷键方案，不会改动账户、邮件、签名或白名单。
                        </span>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-danger"
                        onClick={() => setConfirmResetOpen(true)}
                      >
                        <RotateCcw size={13} />
                        <span>恢复默认偏好</span>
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
        title="确认重建本地邮件索引？"
        description="将重新扫描本地邮件文件并重建全文搜索索引，不会删除现有邮件或账户数据。"
        cancelLabel="取消"
        confirmLabel={rebuilding ? "重建中..." : "立即重建"}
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
        title="确认恢复默认偏好？"
        description="将把主题、强调色、密度、阅读/写信与快捷键偏好还原为出厂默认值；您的邮箱账户、邮件、签名与白名单不受影响。"
        cancelLabel="取消"
        confirmLabel="恢复默认"
        confirmDanger
        onCancel={() => setConfirmResetOpen(false)}
        onConfirm={() => {
          onResetPreferences();
          setConfirmResetOpen(false);
          toast.success("已恢复默认界面偏好");
        }}
      />

      <ConfirmDialog
        open={confirmUpdateRestartOpen}
        title="确认安装更新并重启？"
        description="检测到存在未保存的写信标签页。更新安装完成后将自动重启 RustyFox，未保存正文将会丢失，建议先存为草稿。"
        cancelLabel="取消并保留编辑"
        confirmLabel="继续安装更新"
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

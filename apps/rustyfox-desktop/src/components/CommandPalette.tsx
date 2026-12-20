import { useEffect, useRef } from "react";
import { Command } from "cmdk";
import type { AccentMode, DensityMode, PaneLayout, SettingsSection, ShortcutScheme, ThemePreference } from "../types";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  themePref: ThemePreference;
  density: DensityMode;
  accent: AccentMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  canViewRawSource?: boolean;
  onCompose: () => void;
  onSync: () => void;
  onViewRawSource?: () => void;
  onCycleTheme: () => void;
  onToggleDensity: () => void;
  onToggleAccent: () => void;
  onToggleLayout: () => void;
  onCycleShortcuts: () => void;
  onOpenMcpTab: () => void;
  onOpenAccountsTab: () => void;
  onOpenArchiveTab: () => void;
  onOpenFiltersTab: () => void;
  onOpenContactsTab: () => void;
  onOpenAttachmentsTab: () => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onRebuildIndex: () => void;
  onCheckUpdate?: () => void;
}

const THEME_LABELS: Record<ThemePreference, string> = {
  system: "跟随系统",
  light: "浅色",
  dark: "深色",
};

const SCHEME_LABELS: Record<ShortcutScheme, string> = {
  default: "默认",
  outlook: "Outlook",
  gmail: "Gmail",
};

export function CommandPalette({
  open,
  onClose,
  themePref,
  density,
  accent,
  layout,
  shortcutScheme,
  canViewRawSource = false,
  onCompose,
  onSync,
  onViewRawSource,
  onCycleTheme,
  onToggleDensity,
  onToggleAccent,
  onToggleLayout,
  onCycleShortcuts,
  onOpenMcpTab,
  onOpenAccountsTab,
  onOpenArchiveTab,
  onOpenFiltersTab,
  onOpenContactsTab,
  onOpenAttachmentsTab,
  onOpenSettings,
  onRebuildIndex,
  onCheckUpdate,
}: CommandPaletteProps) {
  const previousFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    return () => {
      previousFocusRef.current?.focus();
    };
  }, [open]);

  if (!open) return null;

  const run = (fn: () => void) => {
    fn();
    onClose();
  };

  return (
    <div className="rf-cmdk-backdrop" onClick={onClose}>
      <div
        className="rf-cmdk-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="命令面板"
        onClick={(e) => e.stopPropagation()}
      >
        <Command label="RustyFox 命令面板">
          <Command.Input autoFocus placeholder="输入命令、工作区标签或设置（ESC 关闭）..." />
          <Command.List>
            <Command.Empty>未匹配到相关命令</Command.Empty>

            <Command.Group heading="邮件与标签页">
              <Command.Item onSelect={() => run(onCompose)}>
                <span>新建邮件标签页</span>
                <span className="rf-search-kbd">{shortcutScheme === "gmail" ? "C" : "Ctrl+N"}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onSync)}>
                <span>立即同步当前 IMAP 账户</span>
                <span className="rf-search-kbd">{shortcutScheme === "outlook" ? "F9" : "F5"}</span>
              </Command.Item>
              {canViewRawSource && onViewRawSource && (
                <Command.Item onSelect={() => run(onViewRawSource)}>
                  <span>查看当前邮件原始源码</span>
                  <span className="rf-search-kbd">Ctrl+Alt+U</span>
                </Command.Item>
              )}
              <Command.Item onSelect={() => run(onOpenAttachmentsTab)}>
                <span>打开附件管理中心（按类型浏览、预览与另存历史附件）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenContactsTab)}>
                <span>打开通讯录与联系人管理（支持 .vcf 导入）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenFiltersTab)}>
                <span>打开过滤器（邮件规则）与标签管理</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings())}>
                <span>打开软件设置</span>
                <span className="rf-search-kbd">Ctrl+,</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading="设置分区直达">
              <Command.Item onSelect={() => run(() => onOpenSettings("general"))}>
                <span>设置：通用与外观</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("reading_compose"))}>
                <span>设置：阅读与写信</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("signatures"))}>
                <span>设置：自定义签名管理</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("privacy"))}>
                <span>设置：隐私与安全</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("shortcuts"))}>
                <span>设置：快捷键速查与方案</span>
                <span className="rf-search-kbd">?</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("storage_about"))}>
                <span>设置：存储与关于</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading="外观与快捷键（自动持久化）">
              <Command.Item onSelect={() => run(onCycleTheme)}>
                <span>切换主题模式（当前：{THEME_LABELS[themePref]}）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleDensity)}>
                <span>切换列表密度（当前：{density === "compact" ? "紧凑" : "舒适"}）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleAccent)}>
                <span>切换强调色（当前：{accent === "blue" ? "静谧蓝" : "锈狐铜"}）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleLayout)}>
                <span>切换阅读区布局（当前：{layout === "right" ? "右侧预览" : "底部预览"}）</span>
                <span className="rf-search-kbd">Ctrl+Shift+L</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onCycleShortcuts)}>
                <span>切换快捷键方案（当前：{SCHEME_LABELS[shortcutScheme]}）</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading="MCP 与归档管理">
              <Command.Item onSelect={() => run(onOpenMcpTab)}>
                <span>打开 MCP 本地服务与审计日志</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenAccountsTab)}>
                <span>打开邮箱账户配置</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenArchiveTab)}>
                <span>打开导入与本地归档管理</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onRebuildIndex)}>
                <span>重建本地邮件全文索引</span>
              </Command.Item>
              {onCheckUpdate && (
                <Command.Item onSelect={() => run(onCheckUpdate)}>
                  <span>检查软件更新</span>
                </Command.Item>
              )}
            </Command.Group>
          </Command.List>
        </Command>
      </div>
    </div>
  );
}

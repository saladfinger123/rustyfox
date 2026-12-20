import { Command } from "cmdk";
import type { AccentMode, DensityMode, PaneLayout, ShortcutScheme, ThemePreference } from "../types";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  themePref: ThemePreference;
  density: DensityMode;
  accent: AccentMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  onCompose: () => void;
  onSync: () => void;
  onCycleTheme: () => void;
  onToggleDensity: () => void;
  onToggleAccent: () => void;
  onToggleLayout: () => void;
  onCycleShortcuts: () => void;
  onOpenMcpTab: () => void;
  onOpenAccountsTab: () => void;
  onOpenArchiveTab: () => void;
  onOpenFiltersTab: () => void;
  onRebuildIndex: () => void;
}

const THEME_LABELS: Record<ThemePreference, string> = {
  system: "跟随系统",
  light: "浅色 (Macro Light)",
  dark: "深色 (Macro Dark)",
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
  onCompose,
  onSync,
  onCycleTheme,
  onToggleDensity,
  onToggleAccent,
  onToggleLayout,
  onCycleShortcuts,
  onOpenMcpTab,
  onOpenAccountsTab,
  onOpenArchiveTab,
  onOpenFiltersTab,
  onRebuildIndex,
}: CommandPaletteProps) {
  if (!open) return null;

  const run = (fn: () => void) => {
    fn();
    onClose();
  };

  return (
    <div className="rf-cmdk-backdrop" onClick={onClose}>
      <div className="rf-cmdk-dialog" onClick={(e) => e.stopPropagation()}>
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
                <span className="rf-search-kbd">F9</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenFiltersTab)}>
                <span>打开过滤器（邮件规则）与标签管理标签页</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading="外观与快捷键（自动持久化）">
              <Command.Item onSelect={() => run(onCycleTheme)}>
                <span>切换主题模式（当前：{THEME_LABELS[themePref]}）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleDensity)}>
                <span>切换列表密度（当前：{density === "compact" ? "紧凑 46px" : "舒适 74px"}）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleAccent)}>
                <span>切换强调色（当前：{accent === "blue" ? "Macro 蓝" : "锈狐铜"}）</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleLayout)}>
                <span>切换阅读区布局（当前：{layout === "right" ? "右侧预览" : "底部预览"}）</span>
                <span className="rf-search-kbd">Ctrl+Shift+L</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onCycleShortcuts)}>
                <span>切换快捷键方案（当前：{SCHEME_LABELS[shortcutScheme]}）</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading="MCP 与开放存储">
              <Command.Item onSelect={() => run(onOpenMcpTab)}>
                <span>打开 MCP 本地服务与审计日志标签页</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenAccountsTab)}>
                <span>打开 IMAP / SMTP 账户配置标签页</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenArchiveTab)}>
                <span>打开 Thunderbird mbox / 标准 .eml 归档标签页</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onRebuildIndex)}>
                <span>从标准 .eml 目录树重建 SQLite / FTS5 索引</span>
              </Command.Item>
            </Command.Group>
          </Command.List>
        </Command>
      </div>
    </div>
  );
}

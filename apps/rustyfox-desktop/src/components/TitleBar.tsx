import {
  ChevronDown,
  Columns2,
  Copy,
  Filter,
  Mail,
  MailOpen,
  Minus,
  Monitor,
  Moon,
  Palette,
  PanelBottom,
  Paperclip,
  PenSquare,
  RefreshCw,
  Rows2,
  Rows3,
  Search,
  Server,
  Settings,
  Shield,
  Square,
  Sun,
  Users,
  X,
} from "lucide-react";
import { useEffect, useRef, type RefObject } from "react";
import { BrandMark } from "./BrandMark";
import { useI18n } from "../i18n";
import type {
  AccentMode,
  DensityMode,
  PaneLayout,
  ShellStatus,
  ThemePreference,
  WorkspaceTab,
} from "../types";

interface TitleBarProps {
  tabs: WorkspaceTab[];
  activeTabId: string;
  overflowMenuOpen: boolean;
  searchInput: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  status: ShellStatus | null;
  syncing: boolean;
  density: DensityMode;
  layout: PaneLayout;
  accent: AccentMode;
  themePref: ThemePreference;
  isMaximized: boolean;
  strokeW: number;
  onOpenCompose: () => void;
  onSelectTab: (tabId: string) => void;
  onRequestCloseTab: (tabId: string) => void;
  onOpenTabContextMenu: (tabId: string, x: number, y: number) => void;
  onToggleOverflowMenu: () => void;
  onCloseOverflowMenu: () => void;
  onSearchInputChange: (val: string) => void;
  onOpenCmdk: () => void;
  onOpenMcpTab: () => void;
  onSyncActive: () => void;
  onToggleDensity: () => void;
  onToggleLayout: () => void;
  onToggleAccent: () => void;
  onCycleTheme: () => void;
  onMinimize: () => void;
  onToggleMax: () => void;
  onMaximizeMouseEnter: () => void;
  onMaximizeMouseLeave: () => void;
  onCloseWindow: () => void;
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
    case "contacts":
      return <Users size={13} strokeWidth={strokeW} />;
    case "attachments":
      return <Paperclip size={13} strokeWidth={strokeW} />;
    case "mcp":
      return <Shield size={13} strokeWidth={strokeW} />;
    case "settings":
      return <Settings size={13} strokeWidth={strokeW} />;
  }
}

export function TitleBar({
  tabs,
  activeTabId,
  overflowMenuOpen,
  searchInput,
  searchInputRef,
  status,
  syncing,
  density,
  layout,
  accent,
  themePref,
  isMaximized,
  strokeW,
  onOpenCompose,
  onSelectTab,
  onRequestCloseTab,
  onOpenTabContextMenu,
  onToggleOverflowMenu,
  onCloseOverflowMenu,
  onSearchInputChange,
  onOpenCmdk,
  onOpenMcpTab,
  onSyncActive,
  onToggleDensity,
  onToggleLayout,
  onToggleAccent,
  onCycleTheme,
  onMinimize,
  onToggleMax,
  onMaximizeMouseEnter,
  onMaximizeMouseLeave,
  onCloseWindow,
}: TitleBarProps) {
  const { t } = useI18n();
  const tabsContainerRef = useRef<HTMLDivElement | null>(null);
  const tabItemRefs = useRef<Record<string, HTMLDivElement | null>>({});

  useEffect(() => {
    const activeEl = tabItemRefs.current[activeTabId];
    activeEl?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [activeTabId, tabs.length]);
  const themeLabel =
    themePref === "system"
      ? t("theme.system")
      : themePref === "light"
        ? t("theme.light")
        : t("theme.dark");
  return (
    <header className="rf-titlebar">
      <span className="rf-brand-mark" title="RustyFox" aria-label="RustyFox">
        <BrandMark size={18} />
      </span>

      <button
        type="button"
        className="rf-btn-primary"
        onClick={onOpenCompose}
        title={t("titlebar.composeTooltip")}
      >
        <PenSquare size={13} strokeWidth={strokeW} />
        <span>{t("titlebar.compose")}</span>
      </button>

      {tabs.length > 1 && (
        <div className="rf-tabstrip-wrap">
          <div
            ref={tabsContainerRef}
            className="rf-tabs"
            role="tablist"
            aria-label={t("titlebar.tablistAria")}
            onWheel={(e) => {
              const el = tabsContainerRef.current;
              if (!el) return;
              if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
                el.scrollLeft += e.deltaY;
              }
            }}
          >
            {tabs.map((tab) => (
              <div
                key={tab.id}
                ref={(el) => {
                  tabItemRefs.current[tab.id] = el;
                }}
                className={`rf-tab${activeTabId === tab.id ? " active" : ""}`}
                onMouseDown={(e) => {
                  if (e.button === 1 && tab.closable) {
                    e.preventDefault();
                  }
                }}
                onAuxClick={(e) => {
                  if (e.button === 1 && tab.closable) {
                    e.preventDefault();
                    onRequestCloseTab(tab.id);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onOpenTabContextMenu(tab.id, e.clientX, e.clientY);
                }}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={activeTabId === tab.id}
                  className="rf-tab-main"
                  onClick={() => onSelectTab(tab.id)}
                  title={tab.title}
                >
                  {tabIcon(tab, strokeW)}
                  <span className="rf-tab-title">{tab.title}</span>
                  {tab.kind === "compose" && tab.compose.dirty && (
                    <span
                      className="rf-tab-dirty"
                      aria-label={t("titlebar.dirtyLabel")}
                      title={t("titlebar.dirtyLabel")}
                    />
                  )}
                </button>
                {tab.closable && (
                  <button
                    type="button"
                    className="rf-tab-close"
                    onClick={() => onRequestCloseTab(tab.id)}
                    aria-label={t("titlebar.closeTabAria", { title: tab.title })}
                    title={t("titlebar.closeTabTooltip")}
                  >
                    <X size={11} />
                  </button>
                )}
              </div>
            ))}
          </div>

          {tabs.length > 2 && (
            <div style={{ position: "relative" }}>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleOverflowMenu();
                }}
                aria-label={t("titlebar.allTabsAria")}
                aria-expanded={overflowMenuOpen}
                title={t("titlebar.allTabsAria")}
              >
                <ChevronDown size={13} />
              </button>
              {overflowMenuOpen && (
                <div
                  className="rf-popover-menu"
                  role="menu"
                  style={{ position: "absolute", top: 32, left: 0 }}
                  onClick={(e) => e.stopPropagation()}
                >
                  {tabs.map((tItem, idx) => {
                    const shortcutHint =
                      idx < 8 ? `Ctrl+${idx + 1}` : idx === tabs.length - 1 ? "Ctrl+9" : "";
                    return (
                      <button
                        key={tItem.id}
                        type="button"
                        role="menuitem"
                        className={`rf-popover-item${activeTabId === tItem.id ? " active" : ""}`}
                        onClick={() => {
                          onSelectTab(tItem.id);
                          onCloseOverflowMenu();
                        }}
                      >
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 6, overflow: "hidden" }}>
                          {tabIcon(tItem, strokeW)}
                          <span className="rf-tab-title">{tItem.title}</span>
                          {tItem.kind === "compose" && tItem.compose.dirty && (
                            <span className="rf-tab-dirty" aria-label={t("titlebar.dirtyLabel")} />
                          )}
                        </span>
                        {shortcutHint && (
                          <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>
                            {shortcutHint}
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {/* Dedicated empty drag spacer — double click maximizes/restores naturally via Tauri */}
      <div className="rf-drag-spacer" data-tauri-drag-region />

      <div className="rf-search-bar">
        <Search size={13} strokeWidth={strokeW} />
        <input
          ref={searchInputRef}
          className="rf-search-input"
          aria-label={t("titlebar.searchAria")}
          value={searchInput}
          onFocus={() => {
            if (activeTabId !== "mail") onSelectTab("mail");
          }}
          onChange={(e) => onSearchInputChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              if (searchInput) {
                onSearchInputChange("");
              } else {
                searchInputRef.current?.blur();
              }
            }
          }}
          placeholder={t("titlebar.searchPlaceholder")}
        />
        {searchInput && (
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 20, height: 20 }}
            onClick={() => onSearchInputChange("")}
            aria-label={t("titlebar.clearSearchAria")}
          >
            <X size={12} />
          </button>
        )}
        <button type="button" className="rf-search-kbd" onClick={onOpenCmdk} title={t("titlebar.cmdkTooltip")}>
          Ctrl+K
        </button>
      </div>

      <div className="rf-titlebar-right">
        <button
          type="button"
          className={`rf-mcp-pill${activeTabId === "tab_mcp" ? " active" : ""}`}
          onClick={onOpenMcpTab}
          title={t("titlebar.mcpTooltip")}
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
          onClick={onSyncActive}
          aria-label={t("titlebar.syncAria")}
          title={t("titlebar.syncTooltip")}
        >
          <RefreshCw size={14} strokeWidth={strokeW} className={syncing ? "spin" : undefined} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          onClick={onToggleDensity}
          aria-label={density === "compact" ? t("titlebar.toComfortable") : t("titlebar.toCompact")}
          title={density === "compact" ? t("titlebar.toComfortable") : t("titlebar.toCompact")}
        >
          {density === "compact" ? <Rows3 size={14} strokeWidth={strokeW} /> : <Rows2 size={14} strokeWidth={strokeW} />}
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          onClick={onToggleLayout}
          aria-label={t("titlebar.layoutAria")}
          title={t("titlebar.layoutTooltip")}
        >
          {layout === "right" ? <Columns2 size={14} strokeWidth={strokeW} /> : <PanelBottom size={14} strokeWidth={strokeW} />}
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          onClick={onToggleAccent}
          aria-label={t("titlebar.accentAria")}
          title={accent === "blue" ? t("titlebar.accentBlueTip") : t("titlebar.accentCopperTip")}
        >
          <Palette size={14} strokeWidth={strokeW} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          onClick={onCycleTheme}
          aria-label={t("titlebar.themeAria")}
          title={t("titlebar.themeTooltip", { theme: themeLabel })}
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
          <button type="button" className="rf-win-btn" onClick={onMinimize} aria-label={t("titlebar.minimizeAria")}>
            <Minus size={14} />
          </button>
          <button
            type="button"
            className="rf-win-btn"
            onClick={onToggleMax}
            onMouseEnter={onMaximizeMouseEnter}
            onMouseLeave={onMaximizeMouseLeave}
            aria-label={isMaximized ? t("titlebar.restoreAria") : t("titlebar.maximizeAria")}
            title={t("titlebar.maximizeTooltip")}
          >
            {isMaximized ? <Copy size={12} /> : <Square size={12} />}
          </button>
          <button type="button" className="rf-win-btn close" onClick={onCloseWindow} aria-label={t("titlebar.closeAria")}>
            <X size={14} />
          </button>
        </div>
      </div>
    </header>
  );
}

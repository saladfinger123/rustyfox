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
  SlidersHorizontal,
  Square,
  Sun,
  Users,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type RefObject } from "react";
import { BrandMark } from "./BrandMark";
import { useI18n } from "../i18n";
import type { PointOrigin } from "../motion/spatialTransitions";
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
  searchFocusTrigger?: number;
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
  onOpenMcpTab?: () => void;
  onSyncActive: () => void;
  onToggleDensity: () => void;
  onToggleLayout: () => void;
  onToggleAccent: () => void;
  onCycleTheme: (origin?: PointOrigin) => void;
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
  searchFocusTrigger = 0,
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
  const [viewMenuOpen, setViewMenuOpen] = useState(false);
  const [narrowSearchOpen, setNarrowSearchOpen] = useState(false);

  const pinnedMailTab = tabs.find((tab) => tab.id === "mail") ?? null;
  const scrollableTabs = pinnedMailTab ? tabs.filter((tab) => tab.id !== "mail") : tabs;

  useEffect(() => {
    const activeEl = tabItemRefs.current[activeTabId];
    activeEl?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [activeTabId, tabs.length]);

  useEffect(() => {
    const onResize = () => {
      const activeEl = tabItemRefs.current[activeTabId];
      activeEl?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [activeTabId]);

  useEffect(() => {
    if (!viewMenuOpen) return;
    const close = () => setViewMenuOpen(false);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, [viewMenuOpen]);

  useEffect(() => {
    if (searchFocusTrigger <= 0) return;
    setNarrowSearchOpen(true);
    window.setTimeout(() => {
      searchInputRef.current?.focus();
    }, 0);
  }, [searchFocusTrigger, searchInputRef]);

  const themeLabel =
    themePref === "system"
      ? t("theme.system")
      : themePref === "light"
        ? t("theme.light")
        : t("theme.dark");

  const renderTabItem = (tab: WorkspaceTab, pinned = false) => (
    <div
      key={tab.id}
      ref={(el) => {
        tabItemRefs.current[tab.id] = el;
      }}
      className={`rf-tab${pinned ? " rf-tab-pinned" : ""}${activeTabId === tab.id ? " active" : ""}`}
      data-tab-id={tab.id}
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
        <span
          className="rf-tab-title"
          data-vt-tab-msg-id={tab.kind === "message" ? tab.messageId : undefined}
        >
          {tab.title}
        </span>
        {((tab.kind === "compose" && tab.compose.dirty) ||
          (tab.kind === "mcp" && Boolean(tab.dirty))) && (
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
  );

  const isNarrowSearchVisible = narrowSearchOpen || Boolean(searchInput);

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
        <div className="rf-tabstrip-wrap" role="tablist" aria-label={t("titlebar.tablistAria")}>
          {pinnedMailTab && renderTabItem(pinnedMailTab, true)}
          <div
            ref={tabsContainerRef}
            className="rf-tabs"
            onWheel={(e) => {
              const el = tabsContainerRef.current;
              if (!el) return;
              if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
                el.scrollLeft += e.deltaY;
              }
            }}
          >
            {scrollableTabs.map((tab) => renderTabItem(tab, false))}
          </div>

          {tabs.length > 2 && (
            <div style={{ position: "relative", flexShrink: 0 }}>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  setViewMenuOpen(false);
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
                  style={{ position: "absolute", top: 32, right: 0 }}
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
      <div
        className={`rf-drag-spacer${tabs.length > 1 ? " has-tabs" : ""}`}
        data-tauri-drag-region
      />

      <button
        type="button"
        className="rf-icon-btn rf-search-toggle"
        onClick={() => {
          setNarrowSearchOpen(true);
          window.setTimeout(() => searchInputRef.current?.focus(), 0);
        }}
        aria-label={t("titlebar.searchAria")}
        title={t("titlebar.searchPlaceholder")}
      >
        <Search size={14} strokeWidth={strokeW} />
      </button>

      <div className={`rf-search-bar${isNarrowSearchVisible ? " narrow-open" : ""}`}>
        <Search size={13} strokeWidth={strokeW} />
        <input
          ref={searchInputRef}
          className="rf-search-input"
          aria-label={t("titlebar.searchAria")}
          value={searchInput}
          onFocus={() => {
            if (activeTabId !== "mail") onSelectTab("mail");
          }}
          onBlur={() => {
            if (!searchInput.trim()) {
              setNarrowSearchOpen(false);
            }
          }}
          onChange={(e) => onSearchInputChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              if (searchInput) {
                onSearchInputChange("");
              } else {
                setNarrowSearchOpen(false);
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
          className="rf-icon-btn"
          onClick={onSyncActive}
          aria-label={t("titlebar.syncAria")}
          title={t("titlebar.syncTooltip")}
        >
          <RefreshCw size={14} strokeWidth={strokeW} className={syncing ? "spin" : undefined} />
        </button>

        <div style={{ position: "relative" }}>
          <button
            type="button"
            className="rf-icon-btn"
            aria-label={t("titlebar.viewMenuAria")}
            aria-expanded={viewMenuOpen}
            title={t("titlebar.viewMenuTooltip")}
            onClick={(e) => {
              e.stopPropagation();
              onCloseOverflowMenu();
              setViewMenuOpen((v) => !v);
            }}
          >
            <SlidersHorizontal size={14} strokeWidth={strokeW} />
          </button>
          {viewMenuOpen && (
            <div
              className="rf-popover-menu"
              role="menu"
              aria-label={t("titlebar.viewMenuAria")}
              style={{ position: "absolute", top: 32, right: 0, minWidth: 192 }}
              onClick={(e) => e.stopPropagation()}
            >
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  onToggleDensity();
                  setViewMenuOpen(false);
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  {density === "compact" ? (
                    <Rows3 size={13} strokeWidth={strokeW} />
                  ) : (
                    <Rows2 size={13} strokeWidth={strokeW} />
                  )}
                  <span>{t("titlebar.densityMenu")}</span>
                </span>
                <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                  {density === "compact" ? t("titlebar.densityCompact") : t("titlebar.densityComfortable")}
                </span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  onToggleLayout();
                  setViewMenuOpen(false);
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  {layout === "right" ? (
                    <Columns2 size={13} strokeWidth={strokeW} />
                  ) : (
                    <PanelBottom size={13} strokeWidth={strokeW} />
                  )}
                  <span>{t("titlebar.layoutMenu")}</span>
                </span>
                <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                  {layout === "right" ? t("titlebar.layoutRight") : t("titlebar.layoutBottom")}
                </span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  onToggleAccent();
                  setViewMenuOpen(false);
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  <Palette size={13} strokeWidth={strokeW} />
                  <span>{t("titlebar.accentMenu")}</span>
                </span>
                <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                  {accent === "blue" ? t("titlebar.accentBlue") : t("titlebar.accentCopper")}
                </span>
              </button>
            </div>
          )}
        </div>

        <button
          type="button"
          className="rf-icon-btn"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            onCycleTheme({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
          }}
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

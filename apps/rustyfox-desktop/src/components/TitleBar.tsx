import {
  ChevronDown,
  Columns2,
  Copy,
  Filter,
  ListFilter,
  Mail,
  MailOpen,
  Minus,
  Monitor,
  Moon,
  Palette,
  PanelBottom,
  PanelsTopLeft,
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
import {
  useEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { BrandMark } from "./BrandMark";
import { SearchFilterPopover, type SearchFilterApplyPayload } from "./SearchFilterPopover";
import { useI18n } from "../i18n";
import type { PointOrigin } from "../motion/spatialTransitions";
import type {
  AccentMode,
  Account,
  DensityMode,
  Folder,
  LabelWithCounts,
  PaneLayout,
  SavedSearch,
  SearchScope,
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
  activeFilterCount?: number;
  filterPopoverOpen?: boolean;
  filterMoreInitiallyExpanded?: boolean;
  searchScope?: SearchScope;
  activeAccountId?: string | null;
  activeFolderId?: string | null;
  accounts?: Account[];
  foldersByAccount?: Record<string, Folder[]>;
  labels?: LabelWithCounts[];
  savedSearches?: SavedSearch[];
  status: ShellStatus | null;
  hasAccounts?: boolean;
  demoteComposePrimary?: boolean;
  syncing: boolean;
  syncBusy?: boolean;
  hasSyncError?: boolean;
  syncStatusTooltip?: string;
  syncStatusAria?: string;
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
  onSearchCommit?: (val?: string) => void;
  onSearchComposingChange?: (composing: boolean) => void;
  onToggleFilterPopover?: () => void;
  onCloseFilterPopover?: () => void;
  onApplySearchFilters?: (payload: SearchFilterApplyPayload) => void;
  onSaveSearchPreset?: (params: {
    id?: string | null;
    name: string;
    query: string;
    accountId: string | null;
    folderId: string | null;
  }) => Promise<SavedSearch | null>;
  onRenameSearchPreset?: (id: string, name: string) => Promise<void>;
  onDeleteSearchPreset?: (id: string) => Promise<void>;
  onOpenCmdk: () => void;
  onOpenMcpTab?: () => void;
  onSyncActive: () => void;
  onOpenSyncStatus?: () => void;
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
  activeFilterCount = 0,
  filterPopoverOpen = false,
  filterMoreInitiallyExpanded = false,
  searchScope = "all",
  activeAccountId = null,
  activeFolderId = null,
  accounts = [],
  foldersByAccount = {},
  labels = [],
  savedSearches = [],
  hasAccounts = true,
  demoteComposePrimary = false,
  syncing,
  syncBusy,
  hasSyncError = false,
  syncStatusTooltip,
  syncStatusAria,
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
  onSearchCommit,
  onSearchComposingChange,
  onToggleFilterPopover,
  onCloseFilterPopover,
  onApplySearchFilters,
  onSaveSearchPreset,
  onRenameSearchPreset,
  onDeleteSearchPreset,
  onOpenCmdk,
  onSyncActive,
  onOpenSyncStatus,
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

  const isNarrowSearchVisible = narrowSearchOpen || Boolean(searchInput) || filterPopoverOpen;

  return (
    <header className="rf-titlebar">
      <span className="rf-brand-mark" title="RustyFox" aria-label="RustyFox">
        <BrandMark size={18} />
      </span>

      <button
        type="button"
        className={hasAccounts && !demoteComposePrimary ? "rf-btn-primary" : "rf-btn-secondary"}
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

      <div className={`rf-search-bar-wrap${isNarrowSearchVisible ? " narrow-open" : ""}`}>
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
            if (!searchInput.trim() && !filterPopoverOpen) {
              setNarrowSearchOpen(false);
            }
          }}
          onCompositionStart={() => onSearchComposingChange?.(true)}
          onCompositionEnd={(e) => {
            onSearchComposingChange?.(false);
            onSearchInputChange(e.currentTarget.value);
          }}
          onChange={(e) => onSearchInputChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === "Enter") {
              e.preventDefault();
              onSearchCommit?.(e.currentTarget.value);
              return;
            }
            if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              if (filterPopoverOpen) {
                onCloseFilterPopover?.();
              } else if (searchInput) {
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
        {onToggleFilterPopover && (
          <button
            type="button"
            data-search-filter-trigger="true"
            className={`rf-search-filter-btn${filterPopoverOpen || activeFilterCount > 0 ? " active" : ""}`}
            aria-label={t("search.filterBtnAria")}
            aria-expanded={filterPopoverOpen}
            aria-haspopup="dialog"
            title={t("search.filterBtn")}
            onClick={() => {
              if (activeTabId !== "mail") onSelectTab("mail");
              onToggleFilterPopover();
            }}
          >
            <ListFilter size={12} strokeWidth={strokeW} />
            <span className="rf-search-filter-btn-text">{t("search.filterBtn")}</span>
            {activeFilterCount > 0 && (
              <span className="rf-search-filter-badge tabular">{activeFilterCount}</span>
            )}
          </button>
        )}
        <button type="button" className="rf-search-kbd" onClick={onOpenCmdk} title={t("titlebar.cmdkTooltip")}>
          Ctrl+K
        </button>
      </div>
      {onApplySearchFilters && onCloseFilterPopover && (
        <SearchFilterPopover
          open={filterPopoverOpen}
          initialMoreExpanded={filterMoreInitiallyExpanded}
          currentQuery={searchInput}
          currentScope={searchScope}
          activeAccountId={activeAccountId}
          activeFolderId={activeFolderId}
          accounts={accounts}
          foldersByAccount={foldersByAccount}
          labels={labels}
          savedSearches={savedSearches}
          onClose={onCloseFilterPopover}
          onApply={onApplySearchFilters}
          onSavePreset={
            onSaveSearchPreset ?? (async () => null)
          }
          onRenamePreset={onRenameSearchPreset ?? (async () => {})}
          onDeletePreset={onDeleteSearchPreset ?? (async () => {})}
        />
      )}
      </div>

      <div className="rf-titlebar-right">
        <button
          type="button"
          className={`rf-icon-btn${syncing ? " is-syncing" : ""}`}
          aria-busy={syncing || syncBusy ? true : undefined}
          onClick={() => {
            if (hasSyncError && onOpenSyncStatus) {
              onOpenSyncStatus();
              return;
            }
            if (syncing || syncBusy) {
              return;
            }
            onSyncActive();
          }}
          aria-label={syncStatusAria ?? t("titlebar.syncAria")}
          title={syncStatusTooltip ?? t("titlebar.syncTooltip")}
        >
          <RefreshCw size={14} strokeWidth={strokeW} className={syncing ? "spin" : undefined} />
        </button>
        {syncStatusAria && (
          <span className="rf-sr-only" role="status" aria-live="polite">
            {syncStatusAria}
          </span>
        )}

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
            <PanelsTopLeft size={14} strokeWidth={strokeW} />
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

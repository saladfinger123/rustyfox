import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MailList } from "../components/MailList";
import { ReadingPane } from "../components/ReadingPane";
import { SenderAvatar, getSenderAvatarTone, getSenderInitials } from "../components/SenderAvatar";
import { Sidebar } from "../components/Sidebar";
import { StackedThreadCard } from "../components/StackedThreadCard";
import { StatusBar, deriveRoutineSyncState } from "../components/StatusBar";
import { TitleBar } from "../components/TitleBar";
import { useMailbox } from "../hooks/useMailbox";
import { useSettings } from "../hooks/useSettings";
import { I18nProvider } from "../i18n";
import type { Account, WorkspaceTab } from "../types";
import { buildSandboxedSrcDoc } from "../utils/emailHtml";
import { formatShortDate } from "../utils/mail";

const SAMPLE_ACCOUNT: Account = {
  id: "acc_1",
  kind: "imap",
  email: "user@example.com",
  display_name: "User",
  imap_host: "imap.example.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.example.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "user@example.com",
  send_imap_id: false,
  auto_append_sent: true,
};

function ensureMatchMedia() {
  if (typeof window.matchMedia !== "function") {
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      value: (query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener: () => {},
        removeListener: () => {},
        addEventListener: () => {},
        removeEventListener: () => {},
        dispatchEvent: () => false,
      }),
    });
  }
}

describe("Direction B visual polish behaviors", () => {
  beforeEach(() => {
    localStorage.clear();
    ensureMatchMedia();
  });

  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
  });

  it("defaults brand-new users to copper accent while preserving saved blue and legacy profiles", () => {
    const fresh = renderHook(() => useSettings());
    expect(fresh.result.current.accent).toBe("copper");
    expect(document.documentElement.getAttribute("data-accent")).toBe("copper");
    act(() => fresh.result.current.toggleAccent());
    expect(fresh.result.current.accent).toBe("blue");
    fresh.unmount();

    // Existing saved blue preference must not be overwritten.
    localStorage.clear();
    localStorage.setItem("rf.accent", "blue");
    const savedBlue = renderHook(() => useSettings());
    expect(savedBlue.result.current.accent).toBe("blue");
    expect(document.documentElement.getAttribute("data-accent")).toBe("blue");
    savedBlue.unmount();

    // Legacy profile with rf.themePref set but missing rf.accent keeps blue.
    localStorage.clear();
    localStorage.setItem("rf.themePref", "dark");
    const legacyProfile = renderHook(() => useSettings());
    expect(legacyProfile.result.current.accent).toBe("blue");
    legacyProfile.unmount();
  });

  it("demotes TitleBar Compose button when no accounts exist and restores primary CTA when accounts exist", () => {
    const mailTab: WorkspaceTab = { id: "mail", kind: "mail", title: "邮件", closable: false };
    const baseProps = {
      tabs: [mailTab],
      activeTabId: "mail",
      overflowMenuOpen: false,
      searchInput: "",
      searchInputRef: createRef<HTMLInputElement>(),
      status: null,
      syncing: false,
      density: "comfortable" as const,
      layout: "right" as const,
      accent: "copper" as const,
      themePref: "dark" as const,
      isMaximized: false,
      strokeW: 1.8,
      onOpenCompose: vi.fn(),
      onSelectTab: vi.fn(),
      onRequestCloseTab: vi.fn(),
      onOpenTabContextMenu: vi.fn(),
      onToggleOverflowMenu: vi.fn(),
      onCloseOverflowMenu: vi.fn(),
      onSearchInputChange: vi.fn(),
      onOpenCmdk: vi.fn(),
      onSyncActive: vi.fn(),
      onToggleDensity: vi.fn(),
      onToggleLayout: vi.fn(),
      onToggleAccent: vi.fn(),
      onCycleTheme: vi.fn(),
      onMinimize: vi.fn(),
      onToggleMax: vi.fn(),
      onMaximizeMouseEnter: vi.fn(),
      onMaximizeMouseLeave: vi.fn(),
      onCloseWindow: vi.fn(),
    };

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <TitleBar {...baseProps} hasAccounts={false} />
      </I18nProvider>,
    );
    const composeBtnNoAcct = screen.getByRole("button", { name: "写邮件" });
    expect(composeBtnNoAcct.className).toContain("rf-btn-secondary");
    expect(composeBtnNoAcct.className).not.toContain("rf-btn-primary");

    rerender(
      <I18nProvider locale="zh-CN">
        <TitleBar {...baseProps} hasAccounts={true} />
      </I18nProvider>,
    );
    const composeBtnWithAcct = screen.getByRole("button", { name: "写邮件" });
    expect(composeBtnWithAcct.className).toContain("rf-btn-primary");
  });

  it("renders First-Run Welcome workspace with BrandMark and CTAs when accounts are empty, and idle prompt when accounts exist", () => {
    const onOpenAddAccount = vi.fn();
    const onOpenImportArchive = vi.fn();
    const commonProps = {
      detail: null,
      allLabels: [],
      trustedSenders: [],
      resolvedTheme: "dark" as const,
      fontSize: 14,
      onZoom: vi.fn(),
      onSelectMessage: vi.fn(),
      onReply: vi.fn(),
      onMailto: vi.fn(),
      onQuickSend: vi.fn(async () => {}),
      onTrustSender: vi.fn(async () => {}),
      onToggleStar: vi.fn(),
      onToggleRead: vi.fn(),
      onToggleLabel: vi.fn(async () => {}),
      onClickLabelFilter: vi.fn(),
      onMoveRole: vi.fn(),
      onOpenAddAccount,
      onOpenImportArchive,
    };

    const { container, rerender } = render(
      <I18nProvider locale="zh-CN">
        <ReadingPane {...commonProps} accounts={[]} />
      </I18nProvider>,
    );

    expect(screen.getByText("欢迎使用 RustyFox")).toBeTruthy();
    expect(container.querySelector(".rf-welcome-mark svg")).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "添加邮箱账户" }));
    expect(onOpenAddAccount).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "从其他邮件客户端导入" }));
    expect(onOpenImportArchive).toHaveBeenCalledTimes(1);

    // English welcome renders with zero CJK leftovers.
    rerender(
      <I18nProvider locale="en-US">
        <ReadingPane {...commonProps} accounts={[]} />
      </I18nProvider>,
    );
    expect(screen.getByText("Welcome to RustyFox")).toBeTruthy();
    expect(container.textContent).not.toMatch(/[\u4e00-\u9fff]/);

    // With an account configured, ReadingPane falls back to idle reading prompt + shortcut keycaps.
    rerender(
      <I18nProvider locale="zh-CN">
        <ReadingPane {...commonProps} accounts={[SAMPLE_ACCOUNT]} />
      </I18nProvider>,
    );
    expect(screen.queryByText("欢迎使用 RustyFox")).toBeNull();
    expect(screen.getByText(/选择一封邮件查看正文/)).toBeTruthy();
    expect(container.querySelectorAll("kbd.rf-kbd").length).toBeGreaterThanOrEqual(4);
  });

  it("renders quiet no-account empty state in MailList without duplicating primary CTA", () => {
    const { container } = render(
      <I18nProvider locale="zh-CN">
        <MailList
          activeFolderLabel="统一收件箱"
          hasAccounts={false}
          isInboxView
          isDraftsView={false}
          density="comfortable"
          conversationMode={false}
          mailSort="date_desc"
          searchInput=""
          messages={[]}
          threads={[]}
          totalMessages={0}
          hasMoreMessages={false}
          loadingMessages={false}
          messagesError={null}
          loadingMore={false}
          drafts={[]}
          labels={[]}
          labelsByMsg={{}}
          selectedId={null}
          checkedIds={new Set()}
          bulkLabelMenuOpen={false}
          scrollToIndexRef={{ current: null }}
          onToggleConversationMode={vi.fn()}
          onSetMailSort={vi.fn()}
          onToggleOperatorChip={vi.fn()}
          onToggleBulkLabelMenu={vi.fn()}
          onCloseBulkLabelMenu={vi.fn()}
          onToggleLabel={vi.fn(async () => {})}
          onMoveRole={vi.fn(async () => {})}
          onBulkSetFlags={vi.fn(async () => {})}
          onClearChecked={vi.fn()}
          onSetCheckedIds={vi.fn()}
          onToggleCheck={vi.fn()}
          onSelectMessage={vi.fn()}
          onOpenMessageTab={vi.fn()}
          onOpenMailContextMenu={vi.fn()}
          onToggleStar={vi.fn()}
          onOpenCompose={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onDeleteDraft={vi.fn(async () => {})}
          onDragStartMessages={vi.fn()}
          onDragEndMessages={vi.fn()}
          onLoadMore={vi.fn()}
          onRetryMessages={vi.fn(async () => {})}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("尚未配置邮箱账户")).toBeTruthy();
    expect(container.querySelector(".rf-btn-primary")).toBeNull();
  });

  it("renders a quiet single-row Sidebar footer icon bar + MCP trigger by default and expands to labeled rows", () => {
    const onOpenSingletonTab = vi.fn();
    const onOpenMcpTab = vi.fn();
    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          footerExpanded={false}
          specialView="unified_inbox"
          activeFolderId={null}
          accounts={[]}
          foldersByAccount={{}}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.8}
          draggingPayload={null}
          onOpenMcpTab={onOpenMcpTab}
          onToggleCollapse={vi.fn()}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={onOpenSingletonTab}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
        />
      </I18nProvider>,
    );

    // Compact 1-row icon bar exposes accessible labels & triggers singleton tabs + MCP
    expect(screen.getByRole("button", { name: "附件中心" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "通讯录" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "过滤器与标签" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "账户管理" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "导入与本地归档" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "软件设置" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "账户管理" }));
    expect(onOpenSingletonTab).toHaveBeenCalledWith("accounts_archive", "accounts");

    fireEvent.click(screen.getByRole("button", { name: /MCP · RO/ }));
    expect(onOpenMcpTab).toHaveBeenCalledTimes(1);

    // Active unified_inbox item exposes aria-current="page".
    const inboxItem = screen.getByRole("button", { name: "统一收件箱" });
    expect(inboxItem.getAttribute("aria-current")).toBe("page");

    // Expanding footer shows full labeled rows.
    rerender(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          footerExpanded={true}
          specialView="unified_inbox"
          activeFolderId={null}
          accounts={[]}
          foldersByAccount={{}}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.8}
          draggingPayload={null}
          onOpenMcpTab={onOpenMcpTab}
          onToggleCollapse={vi.fn()}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={onOpenSingletonTab}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(screen.getByText("附件中心")).toBeTruthy();
    expect(screen.getByText("软件设置")).toBeTruthy();
  });

  it("auto-hides StatusBar for idle and routine sync without floating overlays, and reveals docked bar on errors", () => {
    const baseProps = {
      demoMode: false,
      accounts: [SAMPLE_ACCOUNT],
      activeAccountId: "acc_1",
      activeFolder: null,
      accountStatuses: {},
      syncingAccounts: {},
      syncProgressByAccount: {},
      lastSyncDone: null,
      importProgress: null,
      updateProgress: null,
      loadingMessages: false,
      loadingOlder: false,
      isMailTab: true,
      isDraftsView: false,
      showFolderUnread: false,
      totalMessages: 8,
      checkedCount: 0,
      strokeW: 1.65,
      autoHideWhenIdle: true,
      onOpenMcpTab: vi.fn(),
      onOpenAccounts: vi.fn(),
    };
    const { container, rerender } = render(
      <I18nProvider locale="zh-CN">
        <StatusBar {...baseProps} />
      </I18nProvider>,
    );
    // Idle -> hidden (0px)
    expect(container.querySelector(".rf-statusbar")).toBeNull();
    expect(container.querySelector(".rf-sync-float-pill")).toBeNull();

    // Routine background sync -> neither docked statusbar nor floating overlay
    rerender(
      <I18nProvider locale="zh-CN">
        <StatusBar {...baseProps} syncingAccounts={{ acc_1: true }} />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-statusbar")).toBeNull();
    expect(container.querySelector(".rf-sync-float-pill")).toBeNull();

    // Urgent sync error -> docked bottom statusbar appears
    rerender(
      <I18nProvider locale="zh-CN">
        <StatusBar
          {...baseProps}
          accountStatuses={{
            acc_1: {
              account_id: "acc_1",
              state: "error",
              last_error: "IMAP timeout",
              last_sync_ts: null,
            },
          }}
        />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-statusbar")).not.toBeNull();
  });

  it("renders routine sync inline in Sidebar bottom row when expanded and in TitleBar refresh icon when collapsed/non-mail", () => {
    const routineZh = deriveRoutineSyncState({
      accounts: [SAMPLE_ACCOUNT],
      activeAccountId: "acc_1",
      accountStatuses: {},
      syncingAccounts: { acc_1: true },
      syncProgressByAccount: {
        acc_1: {
          account_id: "acc_1",
          stage: "syncing_folder",
          host: "imap.example.com",
          folder_name: "INBOX",
          folder_index: 2,
          folder_total: 5,
          fetched: 0,
          total: 0,
          detail: "",
        },
      },
      lastSyncDone: null,
      importProgress: null,
      updateProgress: null,
      loadingMessages: false,
      loadingOlder: false,
      lang: "zh-CN",
    });
    expect(routineZh?.kind).toBe("syncing");
    expect(routineZh?.shortLabel).toBe("同步中");
    expect(routineZh?.detail).toContain("user@example.com");
    expect(routineZh?.detail).toContain("INBOX");
    expect(routineZh?.detail).toContain("2/5");

    const routineEnDone = deriveRoutineSyncState({
      accounts: [SAMPLE_ACCOUNT],
      activeAccountId: "acc_1",
      accountStatuses: {},
      syncingAccounts: {},
      syncProgressByAccount: {},
      lastSyncDone: { accountId: "acc_1", folders: 4, fetched: 3, ts: Date.now() },
      importProgress: null,
      updateProgress: null,
      loadingMessages: false,
      loadingOlder: false,
      lang: "en-US",
    });
    expect(routineEnDone?.kind).toBe("done");
    expect(routineEnDone?.shortLabel).toBe("Synced");
    expect(routineEnDone?.detail).toContain("user@example.com");

    // Docked alert suppresses routine inline indicator
    const suppressedByError = deriveRoutineSyncState({
      accounts: [SAMPLE_ACCOUNT],
      activeAccountId: "acc_1",
      accountStatuses: {
        acc_1: { account_id: "acc_1", state: "error", last_error: "timeout", last_sync_ts: null },
      },
      syncingAccounts: { acc_1: true },
      syncProgressByAccount: {},
      lastSyncDone: null,
      importProgress: null,
      updateProgress: null,
      loadingMessages: false,
      loadingOlder: false,
      lang: "zh-CN",
    });
    expect(suppressedByError).toBeNull();

    // Expanded Sidebar shows inline status on the same row as MCP · RO and opens account status on click
    const onOpenSyncStatus = vi.fn();
    const { container: sidebarBox, rerender: rerenderSidebar } = render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          specialView={null}
          activeFolderId={null}
          accounts={[SAMPLE_ACCOUNT]}
          foldersByAccount={{ acc_1: [] }}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          mcpStatus={null}
          routineSync={routineZh}
          onOpenMcpTab={vi.fn()}
          onOpenSyncStatus={onOpenSyncStatus}
          onToggleCollapse={vi.fn()}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
        />
      </I18nProvider>,
    );
    const inlineBtn = sidebarBox.querySelector(".rf-rail-status-row .rf-rail-sync-inline") as HTMLButtonElement | null;
    expect(inlineBtn).not.toBeNull();
    expect(inlineBtn?.getAttribute("role")).toBe("status");
    expect(inlineBtn?.textContent).toBe("同步中");
    expect(inlineBtn?.getAttribute("title")).toContain("user@example.com");
    expect(inlineBtn?.querySelector("svg.spin")).not.toBeNull();
    fireEvent.click(inlineBtn!);
    expect(onOpenSyncStatus).toHaveBeenCalledTimes(1);

    // Collapsed Sidebar hides the inline label
    rerenderSidebar(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed
          specialView={null}
          activeFolderId={null}
          accounts={[SAMPLE_ACCOUNT]}
          foldersByAccount={{ acc_1: [] }}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          routineSync={routineZh}
          onOpenMcpTab={vi.fn()}
          onOpenSyncStatus={onOpenSyncStatus}
          onToggleCollapse={vi.fn()}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(sidebarBox.querySelector(".rf-rail-sync-inline")).toBeNull();

    // TitleBar spins existing Refresh icon + preserves tooltip & role=status;
    // clicking while syncing is a no-op (no duplicate sync, no jump to accounts);
    // clicking when idle or just-done triggers onSyncActive; clicking on error opens accounts.
    const onTitleSyncActive = vi.fn();
    const onTitleSyncInspect = vi.fn();
    const baseTitleProps = {
      tabs: [{ id: "mail", kind: "mail", title: "邮件", closable: false } as WorkspaceTab],
      activeTabId: "mail",
      overflowMenuOpen: false,
      searchInput: "",
      searchInputRef: createRef<HTMLInputElement>(),
      status: null,
      density: "comfortable" as const,
      layout: "right" as const,
      accent: "copper" as const,
      themePref: "dark" as const,
      isMaximized: false,
      strokeW: 1.65,
      onOpenCompose: vi.fn(),
      onSelectTab: vi.fn(),
      onRequestCloseTab: vi.fn(),
      onOpenTabContextMenu: vi.fn(),
      onToggleOverflowMenu: vi.fn(),
      onCloseOverflowMenu: vi.fn(),
      onSearchInputChange: vi.fn(),
      onOpenCmdk: vi.fn(),
      onSyncActive: onTitleSyncActive,
      onOpenSyncStatus: onTitleSyncInspect,
      onToggleDensity: vi.fn(),
      onToggleLayout: vi.fn(),
      onToggleAccent: vi.fn(),
      onCycleTheme: vi.fn(),
      onMinimize: vi.fn(),
      onToggleMax: vi.fn(),
      onMaximizeMouseEnter: vi.fn(),
      onMaximizeMouseLeave: vi.fn(),
      onCloseWindow: vi.fn(),
    };
    const { container: titleBox, rerender: rerenderTitle } = render(
      <I18nProvider locale="zh-CN">
        <TitleBar
          {...baseTitleProps}
          syncing
          syncBusy
          syncStatusTooltip={routineZh?.detail}
          syncStatusAria={routineZh?.detail}
        />
      </I18nProvider>,
    );
    const refreshBtn = titleBox.querySelector(".rf-titlebar-right .rf-icon-btn.is-syncing") as HTMLButtonElement | null;
    expect(refreshBtn).not.toBeNull();
    expect(refreshBtn?.getAttribute("aria-busy")).toBe("true");
    expect(refreshBtn?.querySelector("svg.spin")).not.toBeNull();
    expect(refreshBtn?.getAttribute("title")).toContain("INBOX");
    const liveStatus = titleBox.querySelector('.rf-sr-only[role="status"]');
    expect(liveStatus?.textContent).toContain("user@example.com");
    fireEvent.click(refreshBtn!);
    expect(onTitleSyncActive).not.toHaveBeenCalled();
    expect(onTitleSyncInspect).not.toHaveBeenCalled();

    // Recently completed ("done") -> clicking refreshes rather than jumping to accounts
    rerenderTitle(
      <I18nProvider locale="zh-CN">
        <TitleBar
          {...baseTitleProps}
          syncing={false}
          syncBusy={false}
          syncStatusTooltip={routineEnDone?.detail}
          syncStatusAria={routineEnDone?.detail}
        />
      </I18nProvider>,
    );
    const doneRefreshBtn = titleBox.querySelector(".rf-titlebar-right .rf-icon-btn") as HTMLButtonElement | null;
    expect(doneRefreshBtn).not.toBeNull();
    expect(doneRefreshBtn?.querySelector("svg.spin")).toBeNull();
    fireEvent.click(doneRefreshBtn!);
    expect(onTitleSyncActive).toHaveBeenCalledTimes(1);
    expect(onTitleSyncInspect).not.toHaveBeenCalled();

    // Idle -> clicking refreshes
    rerenderTitle(
      <I18nProvider locale="zh-CN">
        <TitleBar {...baseTitleProps} syncing={false} syncBusy={false} />
      </I18nProvider>,
    );
    fireEvent.click(titleBox.querySelector(".rf-titlebar-right .rf-icon-btn")!);
    expect(onTitleSyncActive).toHaveBeenCalledTimes(2);
    expect(onTitleSyncInspect).not.toHaveBeenCalled();

    // Sync error -> clicking opens accounts status page
    rerenderTitle(
      <I18nProvider locale="zh-CN">
        <TitleBar {...baseTitleProps} syncing={false} syncBusy={false} hasSyncError />
      </I18nProvider>,
    );
    fireEvent.click(titleBox.querySelector(".rf-titlebar-right .rf-icon-btn")!);
    expect(onTitleSyncInspect).toHaveBeenCalledTimes(1);
    expect(onTitleSyncActive).toHaveBeenCalledTimes(2);
  });

  it("formats human-readable relative dates for today, yesterday, and prior years", () => {
    const now = new Date();
    const todayTs = Math.floor(new Date(now.getFullYear(), now.getMonth(), now.getDate(), 14, 20, 0).getTime() / 1000);
    const yestTs = Math.floor(new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1, 10, 0, 0).getTime() / 1000);
    const oldTs = Math.floor(new Date(now.getFullYear() - 1, 5, 15, 10, 0, 0).getTime() / 1000);

    expect(formatShortDate(todayTs, "zh-CN")).toBe("今天 14:20");
    expect(formatShortDate(todayTs, "en-US")).toBe("Today 14:20");
    expect(formatShortDate(yestTs, "zh-CN")).toBe("昨天");
    expect(formatShortDate(yestTs, "en-US")).toBe("Yesterday");
    expect(formatShortDate(oldTs, "zh-CN")).toBe(`${now.getFullYear() - 1}年6月15日`);
    expect(formatShortDate(oldTs, "en-US")).toBe(`Jun 15, ${now.getFullYear() - 1}`);
  });

  it("derives deterministic local sender initials and tones without network calls", () => {
    expect(getSenderInitials("周明 · 财务部", "finance@partner.cn")).toBe("周");
    expect(getSenderInitials("GitHub Actions", "noreply@github.com")).toBe("GA");
    expect(getSenderInitials("", "ops@partner.cn")).toBe("O");
    const t1 = getSenderAvatarTone("finance@partner.cn");
    const t2 = getSenderAvatarTone("FINANCE@PARTNER.CN");
    expect(t1).toBe(t2);
    expect(t1).toBeGreaterThanOrEqual(0);
    expect(t1).toBeLessThan(8);

    // Verify 8 demo senders distribute cleanly across the 8-tone palette (>= 6 unique tones).
    const demoSenders = [
      "finance@partner.cn",
      "linhua@qq.com",
      "chen@163.com",
      "noreply@github.com",
      "digest@design.example",
      "ops@ops.example",
      "cloud-ops@partner.cn",
      "security@partner.cn",
    ];
    const uniqueTones = new Set(demoSenders.map((addr) => getSenderAvatarTone(addr)));
    expect(uniqueTones.size).toBeGreaterThanOrEqual(6);

    const { container } = render(<SenderAvatar name="林华" email="linhua@qq.com" size="md" />);
    const el = container.querySelector(".rf-avatar");
    expect(el?.textContent).toBe("林");
    expect(el?.getAttribute("aria-hidden")).toBe("true");
  });

  it("renders a solid amber-filled Star icon in ReadingPane toolbar when message is starred", () => {
    const { container } = render(
      <I18nProvider locale="zh-CN">
        <ReadingPane
          detail={{
            header: {
              id: "msg_star",
              account_id: "acc_1",
              folder_id: "fld_inbox",
              imap_uid: 1,
              rfc_message_id: "<star@example.com>",
              in_reply_to: null,
              references: [],
              thread_id: "thr_star",
              subject: "Starred message",
              from_addr: "linhua@qq.com",
              from_name: "林华",
              to_addrs: "me@example.com",
              cc_addrs: "",
              date_ts: 1700000000,
              snippet: "Preview",
              is_read: true,
              is_starred: true,
              has_attachment: false,
              size_bytes: 1024,
              eml_rel_path: "Mail/acc_1/INBOX/2026-12/msg_star.eml",
              content_sha256: "sha_star",
              sync_state: "full",
              sender_auth: "pass",
            },
            text_body: "Hello",
            sanitized_html: "<p>Hello</p>",
            attachments: [],
            labels: [],
            thread: [],
            reply_to: null,
            one_click_unsubscribe_url: null,
            auth_info: null,
            warnings: [],
          }}
          loading={false}
          allLabels={[]}
          trustedSenders={[]}
          resolvedTheme="dark"
          fontSize={14}
          accounts={[SAMPLE_ACCOUNT]}
          onZoom={vi.fn()}
          onSelectMessage={vi.fn()}
          onReply={vi.fn()}
          onMailto={vi.fn()}
          onQuickSend={vi.fn(async () => {})}
          onTrustSender={vi.fn(async () => {})}
          onToggleStar={vi.fn()}
          onToggleRead={vi.fn()}
          onToggleLabel={vi.fn(async () => {})}
          onClickLabelFilter={vi.fn()}
          onMoveRole={vi.fn()}
          onOpenAddAccount={vi.fn()}
          onOpenImportArchive={vi.fn()}
        />
      </I18nProvider>,
    );

    const starBtn = screen.getByRole("button", { name: /星标/ });
    const svg = starBtn.querySelector("svg");
    expect(svg?.getAttribute("fill")).toBe("#d97706");
    expect(svg?.getAttribute("stroke")).toBe("#d97706");

    // Sender name sits directly before the expand-details chevron toggle (not after it).
    const summaryLeft = container.querySelector(".rf-hdr-summary-left");
    expect(summaryLeft?.firstElementChild?.classList.contains("rf-addr-link")).toBe(true);
    expect(summaryLeft?.lastElementChild?.classList.contains("rf-hdr-toggle")).toBe(true);
  });

  it("defaults useMailbox specialView to unified_inbox when no accounts exist", async () => {
    mockIPC((cmd) => {
      switch (cmd) {
        case "get_shell_status":
          return {
            app_name: "RustyFox",
            app_version: "0.3.1",
            arch: "aarch64",
            demo_mode: false,
            data_dir: "C:\\temp",
            mica_applied: false,
            mica_status: "solid",
            decorum_status: "ok",
            mcp_endpoint: "127.0.0.1:47291",
            mcp_running: true,
            mcp_mode: "RO",
            policy_path: "C:\\temp\\mcp_policy.toml",
          };
        case "list_accounts":
        case "list_labels":
        case "list_trusted_remote_senders":
        case "list_signatures":
        case "list_drafts":
        case "list_account_statuses":
          return [];
        case "list_account_signatures":
          return {};
        case "search_messages":
          return { items: [], threads: [], total: 0, offset: 0, has_more: false };
        default:
          return null;
      }
    });

    const { result } = renderHook(() =>
      useMailbox({
        activeMessageTabId: null,
        conversationMode: false,
        mailSort: "date_desc",
      }),
    );

    await waitFor(() => expect(result.current.specialView).toBe("unified_inbox"));
    expect(result.current.accounts).toEqual([]);
  });

  it("virtualizes 1,000 messages cleanly at v4 row heights (84px comfortable / 52px compact) with bounded DOM nodes", () => {
    const baseTs = Math.floor(Date.now() / 1000) - 86400 * 30;
    const many = Array.from({ length: 1000 }, (_, i) => ({
      id: `long_${i}`,
      account_id: "acc_1",
      folder_id: "fld_inbox",
      imap_uid: i + 1,
      rfc_message_id: `<long_${i}@example.com>`,
      in_reply_to: null,
      references: [],
      thread_id: `thr_${i}`,
      subject: `Long list message ${i}`,
      from_name: `Sender ${i % 8}`,
      from_addr: `sender${i % 8}@example.com`,
      to_addrs: "user@example.com",
      cc_addrs: "",
      date_ts: baseTs - i * 3600,
      snippet: `Summary line for message ${i}`,
      is_read: i % 3 !== 0,
      is_starred: false,
      has_attachment: i % 5 === 0,
      size_bytes: 2048,
      eml_rel_path: `Mail/acc_1/INBOX/long_${i}.eml`,
      content_sha256: `sha_${i}`,
      sync_state: "full" as const,
      sender_auth: "pass" as const,
    }));
    const listItems = many.map((m) => ({ key: m.id, ids: [m.id] }));
    const scrollToIndexRef = createRef<((idx: number) => void) | null>();
    const origRect = Element.prototype.getBoundingClientRect;
    const origOffsetHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    const origClientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
    const origRO = globalThis.ResizeObserver;
    Element.prototype.getBoundingClientRect = function () {
      if ((this as HTMLElement).classList?.contains("rf-list-scroll")) {
        return { width: 380, height: 640, top: 0, left: 0, bottom: 640, right: 380, x: 0, y: 0, toJSON: () => {} } as DOMRect;
      }
      return origRect.call(this);
    };
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
      configurable: true,
      get() {
        return (this as HTMLElement).classList?.contains("rf-list-scroll") ? 640 : 0;
      },
    });
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get() {
        return (this as HTMLElement).classList?.contains("rf-list-scroll") ? 640 : 0;
      },
    });
    globalThis.ResizeObserver = class MockResizeObserver {
      private cb: ResizeObserverCallback;
      constructor(cb: ResizeObserverCallback) {
        this.cb = cb;
      }
      observe(target: Element) {
        this.cb(
          [
            {
              target,
              contentRect: { width: 380, height: 640 } as DOMRectReadOnly,
              borderBoxSize: [{ inlineSize: 380, blockSize: 640 }] as unknown as ReadonlyArray<ResizeObserverSize>,
              contentBoxSize: [{ inlineSize: 380, blockSize: 640 }] as unknown as ReadonlyArray<ResizeObserverSize>,
              devicePixelContentBoxSize: [],
            },
          ],
          this as unknown as ResizeObserver,
        );
      }
      unobserve() {}
      disconnect() {}
    };
    try {
      const commonListProps = {
        activeFolderLabel: "收件箱",
        isInboxView: true,
        isDraftsView: false,
        hasAccounts: true,
        conversationMode: false,
        mailSort: "date_desc" as const,
        searchInput: "",
        messages: many,
        threads: [],
        totalMessages: 1000,
        hasMoreMessages: false,
        loadingMessages: false,
        messagesError: null,
        loadingMore: false,
        drafts: [],
        labels: [],
        labelsByMsg: {},
        selectedId: "long_0",
        checkedIds: new Set<string>(),
        allMatchingSelected: false,
        listItems,
        bulkLabelMenuOpen: false,
        scrollToIndexRef,
        onToggleConversationMode: vi.fn(),
        onSetMailSort: vi.fn(),
        onToggleOperatorChip: vi.fn(),
        onToggleBulkLabelMenu: vi.fn(),
        onCloseBulkLabelMenu: vi.fn(),
        onToggleLabel: vi.fn(),
        onMoveRole: vi.fn(),
        onBulkSetFlags: vi.fn(),
        onBulkQueryAction: vi.fn(),
        onClearChecked: vi.fn(),
        onSetCheckedIds: vi.fn(),
        onToggleCheck: vi.fn(),
        onSelectRow: vi.fn(),
        onToggleRowSelection: vi.fn(),
        onRangeSelectRow: vi.fn(),
        onMoveActiveByDelta: vi.fn(),
        onMoveActiveToEdge: vi.fn(),
        onSelectAllLoaded: vi.fn(),
        onSelectAllMatching: vi.fn(),
        onSelectMessage: vi.fn(),
        onOpenMessageTab: vi.fn(),
        onOpenMailContextMenu: vi.fn(),
        onToggleStar: vi.fn(),
        onOpenCompose: vi.fn(),
        onOpenSingletonTab: vi.fn(),
        onDeleteDraft: vi.fn(),
        onLoadMore: vi.fn(),
        onRetryMessages: vi.fn(),
      };

      const { container, rerender } = render(
        <I18nProvider locale="zh-CN">
          <MailList {...commonListProps} density="comfortable" />
        </I18nProvider>,
      );

      // Bounded virtual window (< 40 DOM rows mounted out of 1,000)
      const mountedComfort = container.querySelectorAll(".rf-mail-row").length;
      expect(mountedComfort).toBeGreaterThan(0);
      expect(mountedComfort).toBeLessThan(40);
      const innerComfort = container.querySelector(".rf-list-scroll > div") as HTMLElement;
      expect(parseInt(innerComfort.style.height, 10)).toBeGreaterThanOrEqual(1000 * 84);

      // Scroll deep into the 1,000-row list (row 500) -> virtualizer mounts target window and stays bounded
      const scrollEl = container.querySelector(".rf-list-scroll") as HTMLDivElement;
      scrollEl.scrollTop = 500 * 84;
      fireEvent.scroll(scrollEl);
      const mountedMid = container.querySelectorAll(".rf-mail-row").length;
      expect(mountedMid).toBeGreaterThan(0);
      expect(mountedMid).toBeLessThan(40);
      expect(container.querySelector('[data-row-key="long_500"]')).not.toBeNull();

      // Switch to compact density -> virtualizer re-measures cleanly to 52px rows
      rerender(
        <I18nProvider locale="zh-CN">
          <MailList {...commonListProps} density="compact" />
        </I18nProvider>,
      );
      const mountedCompact = container.querySelectorAll(".rf-mail-row").length;
      expect(mountedCompact).toBeGreaterThan(0);
      expect(mountedCompact).toBeLessThan(45);
      const innerCompact = container.querySelector(".rf-list-scroll > div") as HTMLElement;
      expect(parseInt(innerCompact.style.height, 10)).toBeGreaterThanOrEqual(1000 * 52);
      expect(parseInt(innerCompact.style.height, 10)).toBeLessThan(1000 * 84);
    } finally {
      Element.prototype.getBoundingClientRect = origRect;
      if (origOffsetHeight) Object.defineProperty(HTMLElement.prototype, "offsetHeight", origOffsetHeight);
      if (origClientHeight) Object.defineProperty(HTMLElement.prototype, "clientHeight", origClientHeight);
      globalThis.ResizeObserver = origRO;
    }
  });

  it("places thread expand toggle on trailing count badge (flush sender), supports ArrowRight/Left, exposes label title/aria, and right-aligns search match pill with compact thread iframe", async () => {
    mockIPC((cmd) => {
      if (cmd === "list_thread_headers") {
        return [
          {
            id: "t_old",
            account_id: "acc_1",
            folder_id: "fld_inbox",
            imap_uid: 1,
            rfc_message_id: "<t_old@example.com>",
            in_reply_to: null,
            references: [],
            thread_id: "thr_1",
            subject: "二期方案评审纪要",
            from_name: "陈默",
            from_addr: "chenmo@eastlab.cn",
            to_addrs: "user@example.com",
            cc_addrs: "",
            date_ts: 1797740000,
            snippet: "旧回复",
            is_read: true,
            is_starred: false,
            has_attachment: false,
            size_bytes: 1024,
            eml_rel_path: "Mail/acc_1/INBOX/t_old.eml",
            content_sha256: "sha_old",
            sync_state: "full",
            sender_auth: "pass",
          },
        ];
      }
      return null;
    });

    const latestMsg = {
      id: "t_new",
      account_id: "acc_1",
      folder_id: "fld_inbox",
      imap_uid: 2,
      rfc_message_id: "<t_new@example.com>",
      in_reply_to: "<t_old@example.com>",
      references: ["<t_old@example.com>"],
      thread_id: "thr_1",
      subject: "回复：二期方案评审纪要",
      from_name: "林华",
      from_addr: "linhua@qq.com",
      to_addrs: "user@example.com",
      cc_addrs: "",
      date_ts: 1797750000,
      snippet: "已确认进度",
      is_read: false,
      is_starred: false,
      has_attachment: false,
      size_bytes: 1200,
      eml_rel_path: "Mail/acc_1/INBOX/t_new.eml",
      content_sha256: "sha_new",
      sync_state: "full" as const,
      sender_auth: "pass" as const,
    };

    const origRO = globalThis.ResizeObserver;
    const origOffsetHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    const origClientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
      configurable: true,
      get() { return (this as HTMLElement).classList?.contains("rf-list-scroll") ? 600 : 0; },
    });
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get() { return (this as HTMLElement).classList?.contains("rf-list-scroll") ? 600 : 0; },
    });
    globalThis.ResizeObserver = class {
      private cb: ResizeObserverCallback;
      constructor(cb: ResizeObserverCallback) { this.cb = cb; }
      observe(target: Element) {
        this.cb([{ target, contentRect: { width: 320, height: 600 } as DOMRectReadOnly } as ResizeObserverEntry], this as unknown as ResizeObserver);
      }
      unobserve() {}
      disconnect() {}
    };

    try {
      const { container } = render(
        <I18nProvider locale="zh-CN">
          <MailList
            activeFolderLabel="收件箱"
            isInboxView
            isDraftsView={false}
            hasAccounts
            density="comfortable"
            conversationMode
            mailSort="date_desc"
            searchInput=""
            messages={[latestMsg]}
            threads={[
              {
                thread_id: "thr_1",
                latest_message: latestMsg,
                thread_count: 3,
                unread_count: 1,
                participants: ["陈默", "林华"],
                has_attachment: false,
                any_starred: false,
                message_ids: ["t_old", "t_new"],
              },
            ]}
            totalMessages={1}
            hasMoreMessages={false}
            loadingMessages={false}
            messagesError={null}
            loadingMore={false}
            drafts={[]}
            labels={[{ id: "lbl_1", name: "项目评审", color: "#2563eb", total_count: 1, unread_count: 1 }]}
            labelsByMsg={{ t_new: [{ id: "lbl_1", name: "项目评审", color: "#2563eb" }] }}
            selectedId="t_new"
            checkedIds={new Set()}
            allMatchingSelected={false}
            listItems={[{ key: "t_new", ids: ["t_old", "t_new"] }]}
            bulkLabelMenuOpen={false}
            scrollToIndexRef={createRef()}
            onToggleConversationMode={vi.fn()}
            onSetMailSort={vi.fn()}
            onToggleOperatorChip={vi.fn()}
            onToggleBulkLabelMenu={vi.fn()}
            onCloseBulkLabelMenu={vi.fn()}
            onToggleLabel={vi.fn()}
            onMoveRole={vi.fn()}
            onBulkSetFlags={vi.fn()}
            onBulkQueryAction={vi.fn()}
            onClearChecked={vi.fn()}
            onSetCheckedIds={vi.fn()}
            onToggleCheck={vi.fn()}
            onSelectRow={vi.fn()}
            onToggleRowSelection={vi.fn()}
            onRangeSelectRow={vi.fn()}
            onMoveActiveByDelta={vi.fn()}
            onMoveActiveToEdge={vi.fn()}
            onSelectAllLoaded={vi.fn()}
            onSelectAllMatching={vi.fn()}
            onSelectMessage={vi.fn()}
            onOpenMessageTab={vi.fn()}
            onOpenMailContextMenu={vi.fn()}
            onToggleStar={vi.fn()}
            onOpenCompose={vi.fn()}
            onOpenSingletonTab={vi.fn()}
            onDeleteDraft={vi.fn()}
            onLoadMore={vi.fn()}
            onRetryMessages={vi.fn()}
          />
        </I18nProvider>,
      );

      // Sender wrapper starts with unread dot / sender (no leading invisible chevron button)
      const senderWrap = container.querySelector(".rf-mail-sender-wrap") as HTMLElement;
      expect(senderWrap.firstElementChild?.tagName).not.toBe("BUTTON");
      const expandBtn = senderWrap.querySelector(".rf-thread-count-btn") as HTMLButtonElement;
      expect(expandBtn).not.toBeNull();
      expect(expandBtn.getAttribute("aria-expanded")).toBe("false");

      // Label carries accessible title & aria-label for narrow dot mode
      const rowLabel = container.querySelector(".rf-mail-row-label") as HTMLElement;
      expect(rowLabel.getAttribute("title")).toBe("项目评审");
      expect(rowLabel.getAttribute("aria-label")).toBe("项目评审");

      // Keyboard ArrowRight expands focused thread, ArrowLeft collapses it
      const listbox = container.querySelector('[role="listbox"]') as HTMLElement;
      fireEvent.keyDown(listbox, { key: "ArrowRight" });
      await waitFor(() => expect(expandBtn.getAttribute("aria-expanded")).toBe("true"));
      fireEvent.keyDown(listbox, { key: "ArrowLeft" });
      await waitFor(() => expect(expandBtn.getAttribute("aria-expanded")).toBe("false"));
    } finally {
      if (origOffsetHeight) Object.defineProperty(HTMLElement.prototype, "offsetHeight", origOffsetHeight);
      if (origClientHeight) Object.defineProperty(HTMLElement.prototype, "clientHeight", origClientHeight);
      globalThis.ResizeObserver = origRO;
    }

    // StackedThreadCard right-aligns search match pill with date in .rf-conv-head-right
    const { container: cardContainer } = render(
      <I18nProvider locale="zh-CN">
        <StackedThreadCard
          item={{
            header: latestMsg,
            text_body: "已确认进度",
            sanitized_html: "<p>已确认进度</p>",
            attachments: [],
            body_loaded: true,
            reply_to: null,
            warnings: [],
          }}
          expanded
          isCurrent
          isSearchMatch
          fontSize={14}
          darkPaper
          collapseQuotes={false}
          highlightTerms={["进度"]}
          strokeW={1.65}
          accounts={[SAMPLE_ACCOUNT]}
          folders={[]}
          trustedSenders={[]}
          shouldLoadRemote={false}
          loadingRemote={false}
          resolvedImages={{}}
          onToggleExpand={vi.fn()}
          onRetryLoad={vi.fn()}
          onReplyItem={vi.fn()}
          onMailto={vi.fn()}
          onTrustSender={vi.fn(async () => {})}
          onExportEml={vi.fn()}
          onPreviewAttachment={vi.fn()}
          onBindIframeEvents={vi.fn()}
        />
      </I18nProvider>,
    );
    const headRight = cardContainer.querySelector(".rf-conv-head-right");
    expect(headRight?.querySelector(".rf-thread-match-pill")).not.toBeNull();
    // Compact thread iframe omits excess 36px bottom padding
    const compactDoc = buildSandboxedSrcDoc("<p>Hello</p>", 14, true, false, [], "zh-CN", true);
    expect(compactDoc).toContain("padding: 4px 0 6px;");
  });
});

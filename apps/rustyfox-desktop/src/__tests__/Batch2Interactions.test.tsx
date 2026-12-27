import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { MailList } from "../components/MailList";
import { MoveToModal, readRecentMoveFolderIds, recordRecentMoveFolder } from "../components/MoveToModal";
import { Sidebar } from "../components/Sidebar";
import { WorkspaceContextMenus } from "../components/WorkspaceContextMenus";
import { readMarkReadDelayMs } from "../hooks/useSettings";
import { useShortcuts } from "../hooks/useShortcuts";
import { I18nProvider } from "../i18n";
import type { Account, Folder, MessageHeader, SearchScope, WorkspaceTab } from "../types";
import { extractHighlightTerms, splitHighlightSegments } from "../utils/mail";

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize }: { count: number; estimateSize: (i: number) => number }) => {
    let start = 0;
    const items = Array.from({ length: count }, (_, index) => {
      const size = estimateSize(index);
      const item = { key: index, index, start, size, end: start + size, lane: 0 };
      start += size;
      return item;
    });
    return {
      getVirtualItems: () => items,
      getTotalSize: () => start,
      scrollToIndex: vi.fn(),
      measure: vi.fn(),
    };
  },
}));

const ACCOUNTS: Account[] = [
  {
    id: "acc1",
    kind: "imap",
    email: "work@example.com",
    display_name: "Work",
    imap_host: "imap.example.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.example.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "work@example.com",
    send_imap_id: false,
    auto_append_sent: true,
  },
  {
    id: "acc2",
    kind: "imap",
    email: "personal@example.com",
    display_name: "Personal",
    imap_host: "imap.example.com",
    imap_port: 993,
    imap_tls: "implicit_tls",
    smtp_host: "smtp.example.com",
    smtp_port: 465,
    smtp_tls: "implicit_tls",
    username: "personal@example.com",
    send_imap_id: false,
    auto_append_sent: true,
  },
];

const FOLDERS: Folder[] = [
  { id: "f1_inbox", account_id: "acc1", imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 1, last_uid: 10, unread_count: 3 },
  { id: "f1_archive", account_id: "acc1", imap_name: "Archive", display_name: "归档", role: "archive", uid_validity: 1, last_uid: 5, unread_count: 0 },
  { id: "f1_proj", account_id: "acc1", imap_name: "Projects", display_name: "项目归档", role: "custom", uid_validity: 1, last_uid: 2, unread_count: 1 },
  { id: "f1_trash", account_id: "acc1", imap_name: "Trash", display_name: "已删除", role: "trash", uid_validity: 1, last_uid: 1, unread_count: 9 },
  { id: "f2_inbox", account_id: "acc2", imap_name: "INBOX", display_name: "收件箱", role: "inbox", uid_validity: 1, last_uid: 8, unread_count: 4 },
  { id: "f2_sent", account_id: "acc2", imap_name: "Sent", display_name: "已发送", role: "sent", uid_validity: 1, last_uid: 3, unread_count: 2 },
];

function makeMsg(id: string, subject: string, snippet: string): MessageHeader {
  return {
    id,
    account_id: "acc1",
    folder_id: "f1_inbox",
    imap_uid: 1,
    rfc_message_id: `<${id}@example.com>`,
    in_reply_to: null,
    references: [],
    thread_id: `thr_${id}`,
    subject,
    from_name: "Alice",
    from_addr: "alice@example.com",
    to_addrs: "work@example.com",
    cc_addrs: "",
    date_ts: Math.floor(Date.now() / 1000),
    snippet,
    is_read: false,
    is_starred: false,
    has_attachment: false,
    size_bytes: 512,
    eml_rel_path: `Mail/acc1/INBOX/${id}.eml`,
    content_sha256: `sha_${id}`,
    sync_state: "full",
    sender_auth: "unverifiable",
  };
}

describe("Batch 2 (D1 Move To, D2 Search Scope & Highlights, D3 Default Read Delay, D4 Unified Inbox)", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
  });

  it("D4: Sidebar shows Unified Inbox with inbox-only unread sum across accounts and previewApi filters only inbox folders", async () => {
    const onSelectSpecialView = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          specialView={null}
          activeFolderId="f1_inbox"
          accounts={ACCOUNTS}
          foldersByAccount={{
            acc1: FOLDERS.filter((f) => f.account_id === "acc1"),
            acc2: FOLDERS.filter((f) => f.account_id === "acc2"),
          }}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={() => {}}
          onSelectSpecialView={onSelectSpecialView}
          onSelectFolder={() => {}}
          onJumpToLabel={() => {}}
          onOpenSingletonTab={() => {}}
          onOpenSettings={() => {}}
          onOpenFolderContextMenu={() => {}}
          onRequestCreateFolder={() => {}}
          onDropMessagesToFolder={() => {}}
        />
      </I18nProvider>,
    );

    // Unified Inbox badge = 3 (acc1 inbox) + 4 (acc2 inbox) = 7, excluding custom(1), sent(2), trash(9)
    const unifiedBtn = screen.getByTitle("统一收件箱 (7)");
    fireEvent.click(unifiedBtn);
    expect(onSelectSpecialView).toHaveBeenCalledWith("unified_inbox");

    // Preview API unified_inbox returns ONLY inbox-role messages (excludes arch_2025 custom archive folder)
    const unifiedPage = await api.searchMessages({
      query: "",
      specialView: "unified_inbox",
      limit: 50,
      offset: 0,
    });
    expect(unifiedPage.items.length).toBeGreaterThan(0);
    expect(unifiedPage.items.every((m) => m.folder_id === "demo_inbox")).toBe(true);
  });

  it("D1: MoveToModal filters folders, prioritizes recent folders, disables current folder, and triggers via V shortcut & context menu", async () => {
    recordRecentMoveFolder("f1_proj");
    expect(readRecentMoveFolderIds()).toEqual(["f1_proj"]);

    const onSelectFolder = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <MoveToModal
          open={true}
          targetCount={2}
          accounts={ACCOUNTS}
          folders={FOLDERS}
          targetAccountIds={["acc1"]}
          currentFolderId="f1_inbox"
          onSelectFolder={onSelectFolder}
          onClose={onClose}
        />
      </I18nProvider>,
    );

    // Recent section appears first with "项目归档", and current folder "收件箱" is disabled
    expect(screen.getByText("最近使用")).toBeTruthy();
    const inboxOption = screen.getByRole("option", { name: /收件箱/ }) as HTMLButtonElement;
    expect(inboxOption.disabled).toBe(true);

    // Filter by "归档" and press Enter -> selects "项目归档" (or first enabled match)
    const input = screen.getByLabelText("搜索目标文件夹");
    fireEvent.change(input, { target: { value: "项目" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => {
      expect(onSelectFolder).toHaveBeenCalledWith("f1_proj");
      expect(onClose).toHaveBeenCalled();
    });

    cleanup();

    // Verify V shortcut & mail context menu entry
    const onOpenMoveToShortcut = vi.fn();
    const onOpenMoveToMenu = vi.fn();
    const msg = makeMsg("m1", "测试主题", "摘要");
    const mailTab: WorkspaceTab = { id: "mail", kind: "mail", title: "邮件", closable: false };

    function ShortcutProbe() {
      useShortcuts({
        activeTab: mailTab,
        activeTabId: "mail",
        tabs: [mailTab],
        shortcutScheme: "default",
        messages: [msg],
        selectedId: "m1",
        checkedIds: new Set(),
        labels: [],
        detail: null,
        tabDetails: {},
        hasModalOpen: false,
        onSelectTab: () => {},
        onRequestCloseTab: () => {},
        onOpenCompose: () => {},
        onOpenMessageTab: () => {},
        onOpenSingletonTab: () => {},
        onOpenSettings: () => {},
        onToggleCmdk: () => {},
        onDismissOverlays: () => {},
        onToggleLayout: () => {},
        onZoomFont: () => {},
        onSyncActive: () => {},
        onFocusSearch: () => {},
        onSelectMessage: () => {},
        onScrollToIndex: () => {},
        onReplyAction: () => {},
        onOpenMoveTo: onOpenMoveToShortcut,
        onMoveRole: async () => {},
        onRequestPermanentDelete: () => {},
        onToggleStar: async () => {},
        onToggleRead: async () => {},
        onToggleBulkLabelMenu: () => {},
        onOpenSingleLabelMenu: () => {},
        onOpenRawSource: () => {},
      });
      return (
        <WorkspaceContextMenus
          tabContextMenu={null}
          mailContextMenu={{ msg, x: 40, y: 40 }}
          folderContextMenu={null}
          labels={[]}
          labelsByMsg={{}}
          onDismissTabMenu={() => {}}
          onDismissMailMenu={() => {}}
          onDismissFolderMenu={() => {}}
          onRequestCloseTab={() => {}}
          onCloseOtherTabs={() => {}}
          onCloseTabsToRight={() => {}}
          onOpenMessageTab={() => {}}
          onViewRawSource={() => {}}
          onToggleRead={async () => {}}
          onToggleStar={async () => {}}
          onToggleLabel={async () => {}}
          onOpenMoveTo={onOpenMoveToMenu}
          onMoveRole={async () => {}}
          onRejectSender={async () => {}}
          onRequestPermDelete={() => {}}
          onOpenFolderNameModal={() => {}}
          onMarkFolderAllRead={async () => {}}
          onRequestDeleteFolder={() => {}}
          onRequestEmptyTrash={() => {}}
        />
      );
    }

    render(
      <I18nProvider locale="zh-CN">
        <ShortcutProbe />
      </I18nProvider>,
    );

    const moveMenuItem = screen.getByRole("menuitem", { name: /移动到…/ });
    fireEvent.click(moveMenuItem);
    expect(onOpenMoveToMenu).toHaveBeenCalledWith(["m1"], msg);

    // Close menu and trigger V shortcut
    cleanup();
    function ShortcutOnly() {
      useShortcuts({
        activeTab: mailTab,
        activeTabId: "mail",
        tabs: [mailTab],
        shortcutScheme: "default",
        messages: [msg],
        selectedId: "m1",
        checkedIds: new Set(),
        labels: [],
        detail: null,
        tabDetails: {},
        hasModalOpen: false,
        onSelectTab: () => {},
        onRequestCloseTab: () => {},
        onOpenCompose: () => {},
        onOpenMessageTab: () => {},
        onOpenSingletonTab: () => {},
        onOpenSettings: () => {},
        onToggleCmdk: () => {},
        onDismissOverlays: () => {},
        onToggleLayout: () => {},
        onZoomFont: () => {},
        onSyncActive: () => {},
        onFocusSearch: () => {},
        onSelectMessage: () => {},
        onScrollToIndex: () => {},
        onReplyAction: () => {},
        onOpenMoveTo: onOpenMoveToShortcut,
        onMoveRole: async () => {},
        onRequestPermanentDelete: () => {},
        onToggleStar: async () => {},
        onToggleRead: async () => {},
        onToggleBulkLabelMenu: () => {},
        onOpenSingleLabelMenu: () => {},
        onOpenRawSource: () => {},
      });
      return <div />;
    }
    render(<ShortcutOnly />);
    fireEvent.keyDown(window, { key: "v" });
    expect(onOpenMoveToShortcut).toHaveBeenCalledTimes(1);
  });

  it("D2: Search scope bar switches folder/account/all, highlights subject & snippet, and Sidebar suppresses folder highlight during global search", () => {
    expect(extractHighlightTerms("is:unread 发票 invoice")).toEqual(["发票", "invoice"]);
    const segs = splitHighlightSegments("Q3 发票明细 Invoice", ["发票", "invoice"]);
    expect(segs.filter((s) => s.match).map((s) => s.text)).toEqual(["发票", "Invoice"]);

    const onChangeSearchScope = vi.fn<(s: SearchScope) => void>();
    const scrollToIndexRef = { current: null };
    const msgs = [makeMsg("m1", "Q3 发票明细", "请查收本期 invoice 对账单")];

    function ListProbe() {
      const ref = useRef<((i: number) => void) | null>(scrollToIndexRef.current);
      return (
        <I18nProvider locale="zh-CN">
          <MailList
            activeFolderLabel="搜索：发票"
            isDraftsView={false}
            density="comfortable"
            conversationMode={false}
            mailSort="date_desc"
            searchInput="is:unread 发票 invoice"
            searchQuery="is:unread 发票 invoice"
            searchScope="folder"
            canScopeFolder={true}
            canScopeAccount={true}
            scopeFolderLabel="收件箱"
            scopeAccountLabel="Work"
            onChangeSearchScope={onChangeSearchScope}
            messages={msgs}
            threads={[]}
            totalMessages={1}
            hasMoreMessages={false}
            loadingMessages={false}
            messagesError={null}
            loadingMore={false}
            drafts={[]}
            labels={[]}
            labelsByMsg={{}}
            selectedId="m1"
            checkedIds={new Set()}
            bulkLabelMenuOpen={false}
            scrollToIndexRef={ref}
            onToggleConversationMode={() => {}}
            onSetMailSort={() => {}}
            onToggleOperatorChip={() => {}}
            onToggleBulkLabelMenu={() => {}}
            onCloseBulkLabelMenu={() => {}}
            onToggleLabel={async () => {}}
            onMoveRole={async () => {}}
            onBulkSetFlags={async () => {}}
            onClearChecked={() => {}}
            onSetCheckedIds={() => {}}
            onToggleCheck={() => {}}
            onSelectMessage={() => {}}
            onOpenMessageTab={() => {}}
            onOpenMailContextMenu={() => {}}
            onToggleStar={async () => {}}
            onOpenCompose={() => {}}
            onOpenSingletonTab={() => {}}
            onDeleteDraft={async () => {}}
            onLoadMore={async () => {}}
            onRetryMessages={async () => {}}
          />
        </I18nProvider>
      );
    }

    const { container } = render(<ListProbe />);
    const scopeGroup = screen.getByRole("radiogroup", { name: "搜索范围" });
    expect(scopeGroup).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: "全部邮件" }));
    expect(onChangeSearchScope).toHaveBeenCalledWith("all");

    const marks = Array.from(container.querySelectorAll("mark.rf-list-hl")).map((el) => el.textContent);
    expect(marks).toEqual(["发票", "invoice"]);

    cleanup();

    // Sidebar suppresses folder .active when searching globally
    const { container: sbContainer } = render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          specialView={null}
          activeFolderId="f1_inbox"
          suppressFolderHighlight={true}
          accounts={[ACCOUNTS[0]]}
          foldersByAccount={{ acc1: FOLDERS.filter((f) => f.account_id === "acc1") }}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={() => {}}
          onSelectSpecialView={() => {}}
          onSelectFolder={() => {}}
          onJumpToLabel={() => {}}
          onOpenSingletonTab={() => {}}
          onOpenSettings={() => {}}
          onOpenFolderContextMenu={() => {}}
          onRequestCreateFolder={() => {}}
          onDropMessagesToFolder={() => {}}
        />
      </I18nProvider>,
    );
    expect(sbContainer.querySelector(".rf-nav-item.active")).toBeNull();
  });

  it("D3: Defaults markReadDelayMs to 2000ms for new users while preserving existing users' preferences", () => {
    // Brand-new user (clean storage) -> 2000ms
    localStorage.clear();
    expect(readMarkReadDelayMs()).toBe(2000);

    // Existing user with explicit 0ms -> preserved
    localStorage.clear();
    localStorage.setItem("rf.markReadDelayMs", "0");
    expect(readMarkReadDelayMs()).toBe(0);

    // Existing user with explicit manual (-1) -> preserved
    localStorage.clear();
    localStorage.setItem("rf.markReadDelayMs", "-1");
    expect(readMarkReadDelayMs()).toBe(-1);

    // Existing user migrating from legacy rf.markReadOnSelect="immediate" -> preserved as 0
    localStorage.clear();
    localStorage.setItem("rf.markReadOnSelect", "immediate");
    expect(readMarkReadDelayMs()).toBe(0);

    // Existing user upgrading from older build with rf.themePref persisted but no rf.markReadDelayMs -> preserved as 0
    localStorage.clear();
    localStorage.setItem("rf.themePref", "dark");
    expect(readMarkReadDelayMs()).toBe(0);
  });
});

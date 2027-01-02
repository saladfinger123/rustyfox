import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AccountsAndArchiveTab } from "../components/AccountsAndArchiveTab";
import { MailList } from "../components/MailList";
import { McpTab } from "../components/McpTab";
import { StatusBar } from "../components/StatusBar";
import { TitleBar } from "../components/TitleBar";
import { I18nProvider } from "../i18n";
import type { McpSettingsSnapshot, MessageHeader, ShellStatus } from "../types";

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

const BASE_SHELL: ShellStatus = {
  app_name: "RustyFox",
  app_version: "0.2.0",
  arch: "aarch64",
  data_dir: "C:\\demo",
  policy_path: "C:\\demo\\mcp_policy.toml",
  mcp_endpoint: "127.0.0.1:47291",
  mcp_running: true,
  mcp_mode: "RO",
  mica_applied: true,
  mica_status: "ok",
  decorum_status: "ok",
  demo_mode: true,
};

describe("Batch 3 (D5 TitleBar/StatusBar MCP, D6 Header/Attachments, D7 List-first, D8 Plain Copy & 24px Hit Target)", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  it("D5: removes MCP pill from TitleBar and shows quiet RO / highlighted RW & ERR states in StatusBar", () => {
    const searchRef = { current: null };
    const { container: tbContainer } = render(
      <I18nProvider locale="zh-CN">
        <TitleBar
          tabs={[{ id: "mail", kind: "mail", title: "邮件", closable: false }]}
          activeTabId="mail"
          overflowMenuOpen={false}
          searchInput=""
          searchInputRef={searchRef}
          status={BASE_SHELL}
          syncing={false}
          density="comfortable"
          layout="right"
          accent="blue"
          themePref="system"
          isMaximized={false}
          strokeW={1.65}
          onOpenCompose={() => {}}
          onSelectTab={() => {}}
          onRequestCloseTab={() => {}}
          onOpenTabContextMenu={() => {}}
          onToggleOverflowMenu={() => {}}
          onCloseOverflowMenu={() => {}}
          onSearchInputChange={() => {}}
          onOpenCmdk={() => {}}
          onSyncActive={() => {}}
          onToggleDensity={() => {}}
          onToggleLayout={() => {}}
          onToggleAccent={() => {}}
          onCycleTheme={() => {}}
          onMinimize={() => {}}
          onToggleMax={() => {}}
          onMaximizeMouseEnter={() => {}}
          onMaximizeMouseLeave={() => {}}
          onCloseWindow={() => {}}
        />
      </I18nProvider>,
    );
    expect(tbContainer.querySelector(".rf-mcp-pill")).toBeNull();

    const onOpenMcpTab = vi.fn();
    const { rerender, container } = render(
      <I18nProvider locale="zh-CN">
        <StatusBar
          demoMode={true}
          accounts={[]}
          activeAccountId={null}
          activeFolder={null}
          accountStatuses={{}}
          syncingAccounts={{}}
          syncProgressByAccount={{}}
          lastSyncDone={null}
          importProgress={null}
          updateProgress={null}
          loadingMessages={false}
          loadingOlder={false}
          isMailTab={true}
          isDraftsView={false}
          showFolderUnread={false}
          totalMessages={5}
          checkedCount={0}
          strokeW={1.65}
          mcpStatus={BASE_SHELL}
          onOpenMcpTab={onOpenMcpTab}
          onOpenAccounts={() => {}}
        />
      </I18nProvider>,
    );
    const mcpRoBtn = container.querySelector(".rf-statusbar-mcp") as HTMLButtonElement;
    expect(mcpRoBtn).not.toBeNull();
    expect(mcpRoBtn.textContent).toBe("MCP · RO");
    expect(mcpRoBtn.classList.contains("warn")).toBe(false);
    expect(mcpRoBtn.classList.contains("err")).toBe(false);
    fireEvent.click(mcpRoBtn);
    expect(onOpenMcpTab).toHaveBeenCalledTimes(1);

    // RW mode gets .warn highlight
    rerender(
      <I18nProvider locale="zh-CN">
        <StatusBar
          demoMode={true}
          accounts={[]}
          activeAccountId={null}
          activeFolder={null}
          accountStatuses={{}}
          syncingAccounts={{}}
          syncProgressByAccount={{}}
          lastSyncDone={null}
          importProgress={null}
          updateProgress={null}
          loadingMessages={false}
          loadingOlder={false}
          isMailTab={true}
          isDraftsView={false}
          showFolderUnread={false}
          totalMessages={5}
          checkedCount={0}
          strokeW={1.65}
          mcpStatus={{ ...BASE_SHELL, mcp_mode: "RW" }}
          onOpenMcpTab={onOpenMcpTab}
          onOpenAccounts={() => {}}
        />
      </I18nProvider>,
    );
    const mcpRwBtn = container.querySelector(".rf-statusbar-mcp") as HTMLButtonElement;
    expect(mcpRwBtn.classList.contains("warn")).toBe(true);
    expect(mcpRwBtn.textContent).toBe("MCP · RW");

    // Stopped unexpectedly gets .err highlight
    rerender(
      <I18nProvider locale="zh-CN">
        <StatusBar
          demoMode={true}
          accounts={[]}
          activeAccountId={null}
          activeFolder={null}
          accountStatuses={{}}
          syncingAccounts={{}}
          syncProgressByAccount={{}}
          lastSyncDone={null}
          importProgress={null}
          updateProgress={null}
          loadingMessages={false}
          loadingOlder={false}
          isMailTab={true}
          isDraftsView={false}
          showFolderUnread={false}
          totalMessages={5}
          checkedCount={0}
          strokeW={1.65}
          mcpStatus={{ ...BASE_SHELL, mcp_running: false, mcp_mode: "RO" }}
          onOpenMcpTab={onOpenMcpTab}
          onOpenAccounts={() => {}}
        />
      </I18nProvider>,
    );
    const mcpErrBtn = container.querySelector(".rf-statusbar-mcp") as HTMLButtonElement;
    expect(mcpErrBtn.classList.contains("err")).toBe(true);
    expect(mcpErrBtn.textContent).toBe("MCP · ERR");
  });

  it("D7: AccountsAndArchiveTab expands add form automatically only when accounts list is empty", () => {
    render(
      <I18nProvider locale="zh-CN">
        <AccountsAndArchiveTab
          section="accounts"
          accounts={[]}
          folders={[]}
          signatures={{}}
          onChangeSection={() => {}}
          onDataChanged={() => {}}
          onSignatureSaved={() => {}}
        />
      </I18nProvider>,
    );
    expect(screen.getByPlaceholderText("name@qq.com / name@163.com / name@company.com")).toBeTruthy();
  });

  it("D8: McpTab keeps technical field names in tooltips while showing plain purpose labels, and MailList wraps checkboxes in .rf-check-hit", async () => {
    const snapshot: McpSettingsSnapshot = {
      policy: {
        server: { http_enabled: true, http_bind: "127.0.0.1:47291", require_bearer_token: true },
        permissions: {
          allow_read: true,
          hide_auth_messages: true,
          allow_draft: false,
          allow_attachment_write: false,
          allow_mark_read_flag: false,
          allow_move_archive_label: false,
          allow_delete: false,
          allow_permanent_delete: false,
          allow_send: false,
        },
        limits: {
          max_sends_per_hour: 20,
          max_attachment_read_mb: 10,
          max_recipients_per_send: 20,
          approval_timeout_secs: 55,
          allowed_accounts: [],
          allowed_recipient_domains: [],
        },
      },
      bearer_token: "rfx_test_1234567890abcdef",
      token_warning: null,
      endpoint: "127.0.0.1:47291",
      running: true,
      mode_badge: "RO",
      policy_path: "C:\\demo\\mcp_policy.toml",
      stdio_config_json: "{}",
      mcp_client_configs: [],
    };
    mockIPC((cmd) => {
      if (cmd === "get_mcp_settings") return snapshot;
      if (cmd === "list_mcp_audit_log") return [];
      if (cmd === "list_skill_targets") return [];
      return null;
    });

    const { container } = render(
      <I18nProvider locale="zh-CN">
        <McpTab onPolicySaved={() => {}} />
      </I18nProvider>,
    );
    const moveLabel = await screen.findByText("允许移动、归档与贴标签");
    expect(moveLabel.textContent).not.toContain("allow_move_archive_label");
    expect(moveLabel.closest("label")?.getAttribute("title")).toContain("allow_move_archive_label");
    const rateLabel = screen.getByText("每小时发信上限");
    expect(rateLabel.textContent).not.toContain("SQLite");
    expect(rateLabel.closest("label")?.getAttribute("title")).toContain("max_sends_per_hour");
    expect(container.textContent).not.toContain("mcp_audit_log");

    cleanup();

    const onToggleRowSelection = vi.fn();
    const msg: MessageHeader = {
      id: "m1",
      account_id: "acc1",
      folder_id: "f1",
      imap_uid: 1,
      rfc_message_id: "<m1@x.com>",
      in_reply_to: null,
      references: [],
      thread_id: "t1",
      subject: "Hello",
      from_name: "Alice",
      from_addr: "alice@x.com",
      to_addrs: "me@x.com",
      cc_addrs: "",
      date_ts: Math.floor(Date.now() / 1000),
      snippet: "body",
      is_read: false,
      is_starred: false,
      has_attachment: false,
      size_bytes: 100,
      eml_rel_path: "a.eml",
      content_sha256: "sha",
      sync_state: "full",
      sender_auth: "unverifiable",
    };

    function ListProbe() {
      const ref = useRef<((i: number) => void) | null>(null);
      return (
        <I18nProvider locale="zh-CN">
          <MailList
            activeFolderLabel="收件箱"
            isDraftsView={false}
            density="comfortable"
            conversationMode={false}
            mailSort="date_desc"
            searchInput=""
            messages={[msg]}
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
            onToggleRowSelection={onToggleRowSelection}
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

    const { container: listContainer } = render(<ListProbe />);
    const hitWrap = listContainer.querySelector(".rf-check-hit") as HTMLElement;
    expect(hitWrap).not.toBeNull();
    // Clicking outer 24x24 hit wrapper triggers toggle once without selecting/opening the row
    fireEvent.click(hitWrap);
    expect(onToggleRowSelection).toHaveBeenCalledTimes(1);
    expect(onToggleRowSelection).toHaveBeenCalledWith(0);
  });
});

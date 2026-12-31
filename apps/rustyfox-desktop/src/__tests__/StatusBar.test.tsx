import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { StatusBar, type StatusBarProps } from "../components/StatusBar";
import { I18nProvider } from "../i18n";
import type { Account, Folder } from "../types";

afterEach(cleanup);

const baseAccount: Account = {
  id: "acc_1",
  kind: "imap",
  email: "alice@example.com",
  display_name: "Alice",
  imap_host: "imap.example.com",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.example.com",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "alice@example.com",
  send_imap_id: false,
  auto_append_sent: true,
};

const inboxFolder: Folder = {
  id: "fld_inbox",
  account_id: "acc_1",
  imap_name: "INBOX",
  display_name: "INBOX",
  role: "inbox",
  uid_validity: 1,
  last_uid: 100,
  unread_count: 18,
};

function renderStatusBar(overrides: Partial<StatusBarProps> = {}, locale: "zh-CN" | "en-US" = "zh-CN") {
  const onOpenAccounts = vi.fn();
  const props: StatusBarProps = {
    demoMode: false,
    accounts: [baseAccount],
    activeAccountId: "acc_1",
    activeFolder: inboxFolder,
    accountStatuses: {
      acc_1: {
        account_id: "acc_1",
        state: "connected",
        last_sync_ts: 1797913000,
        last_error: null,
      },
    },
    syncingAccounts: {},
    syncProgressByAccount: {},
    lastSyncDone: null,
    importProgress: null,
    updateProgress: null,
    loadingMessages: false,
    loadingOlder: false,
    isMailTab: true,
    isDraftsView: false,
    showFolderUnread: true,
    totalMessages: 1580,
    checkedCount: 0,
    strokeW: 1.8,
    onOpenAccounts,
    ...overrides,
  };
  return {
    onOpenAccounts,
    ...render(
      <I18nProvider locale={locale}>
        <StatusBar {...props} />
      </I18nProvider>,
    ),
  };
}

describe("StatusBar", () => {
  it("renders idle connected status with unread and total counts", () => {
    renderStatusBar();
    const bar = screen.getByRole("contentinfo", { name: "状态栏" });
    expect(bar.textContent).toContain("alice@example.com");
    expect(bar.textContent).toContain("IDLE 已连接");
    expect(bar.textContent).toContain("未读 18");
    expect(bar.textContent).toContain("共 1580 封");
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("shows live connecting and determinate fetching sync progress", () => {
    const { rerender } = renderStatusBar(
      {
        syncProgressByAccount: {
          acc_1: {
            account_id: "acc_1",
            stage: "connecting",
            folder_name: null,
            folder_index: 0,
            folder_total: 0,
            fetched: 0,
            total: 0,
            host: "imap.example.com",
            detail: null,
          },
        },
      },
      "en-US",
    );
    expect(screen.getByText("alice@example.com: Connecting to imap.example.com...")).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBeNull();

    rerender(
      <I18nProvider locale="en-US">
        <StatusBar
          demoMode={false}
          accounts={[baseAccount]}
          activeAccountId="acc_1"
          activeFolder={inboxFolder}
          accountStatuses={{}}
          syncingAccounts={{ acc_1: true }}
          syncProgressByAccount={{
            acc_1: {
              account_id: "acc_1",
              stage: "fetching",
              folder_name: "Project Alpha",
              folder_index: 2,
              folder_total: 4,
              fetched: 25,
              total: 50,
              host: null,
              detail: null,
            },
          }}
          lastSyncDone={null}
          importProgress={null}
          updateProgress={null}
          loadingMessages={false}
          loadingOlder={false}
          isMailTab
          isDraftsView={false}
          showFolderUnread
          totalMessages={0}
          checkedCount={3}
          strokeW={1.8}
          onOpenAccounts={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(screen.getByText("alice@example.com: Fetching Project Alpha (25/50)")).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("38");
    expect(screen.getByText("3 selected")).toBeTruthy();
  });

  it("displays archive import progress and update download percentage", () => {
    const { rerender } = renderStatusBar({
      importProgress: {
        phase: "mbox",
        current_folder: "Archive 2025",
        folders_touched: 1,
        imported: 42,
        skipped_expunged: 0,
        skipped_duplicates: 1,
        errors: 0,
        done: false,
      },
    });
    expect(screen.getByText("正在导入 Archive 2025（已导入 42 封）...")).toBeTruthy();
    expect(screen.getByRole("progressbar")).toBeTruthy();

    rerender(
      <I18nProvider locale="zh-CN">
        <StatusBar
          demoMode={false}
          accounts={[baseAccount]}
          activeAccountId="acc_1"
          activeFolder={inboxFolder}
          accountStatuses={{}}
          syncingAccounts={{}}
          syncProgressByAccount={{}}
          lastSyncDone={null}
          importProgress={null}
          updateProgress={{ stage: "downloading", downloaded: 5 * 1024 * 1024, total: 10 * 1024 * 1024 }}
          loadingMessages={false}
          loadingOlder={false}
          isMailTab={false}
          isDraftsView={false}
          showFolderUnread={false}
          totalMessages={10}
          checkedCount={0}
          strokeW={1.8}
          onOpenAccounts={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(screen.getByText(/5\.00 MB \/ 10\.00 MB \(50%\)/)).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("50");
    expect(screen.queryByText("共 10 封")).toBeNull();
  });

  it("surfaces sync error as clickable action to open Accounts", () => {
    const { onOpenAccounts } = renderStatusBar({
      accountStatuses: {
        acc_1: {
          account_id: "acc_1",
          state: "auth_error",
          last_sync_ts: null,
          last_error: "535 Authentication failed",
        },
      },
    });
    const errBtn = screen.getByRole("button", { name: /535 Authentication failed/ });
    fireEvent.click(errBtn);
    expect(onOpenAccounts).toHaveBeenCalledTimes(1);
  });
});

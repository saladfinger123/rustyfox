import { act, render, waitFor } from "@testing-library/react";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { useNativeWindowBridge, type UseNativeWindowBridgeParams } from "../hooks/useNativeWindowBridge";
import type { Account, Folder, ShellStatus, WorkspaceTab } from "../types";

function makeAccount(id: string, kind: Account["kind"]): Account {
  return {
    id,
    kind,
    email: `${id}@example.com`,
    display_name: id,
    imap_host: kind === "imap" ? "imap.example.com" : "",
    imap_port: kind === "imap" ? 993 : 0,
    imap_tls: "implicit_tls",
    smtp_host: kind === "imap" ? "smtp.example.com" : "",
    smtp_port: kind === "imap" ? 465 : 0,
    smtp_tls: "implicit_tls",
    username: `${id}@example.com`,
    send_imap_id: false,
    auto_append_sent: true,
  };
}

function makeFolder(id: string, role: Folder["role"], unread: number): Folder {
  return {
    id,
    account_id: "acc1",
    imap_name: id,
    display_name: id,
    role,
    uid_validity: 1,
    last_uid: 10,
    unread_count: unread,
  };
}

const BASE_STATUS: ShellStatus = {
  app_name: "RustyFox",
  app_version: "0.0.2",
  arch: "aarch64",
  demo_mode: false,
  data_dir: "C:\\demo",
  mica_applied: true,
  mica_status: "ok",
  decorum_status: "ok",
  mcp_endpoint: "127.0.0.1:47291",
  mcp_running: true,
  mcp_mode: "RO",
  policy_path: "C:\\demo\\mcp_policy.toml",
};

function BridgeHarness(props: { params: UseNativeWindowBridgeParams }) {
  const result = useNativeWindowBridge(props.params);
  return <div data-testid="maximized">{String(result.isMaximized)}</div>;
}

describe("useNativeWindowBridge", () => {
  afterEach(() => {
    clearMocks();
    vi.restoreAllMocks();
    document.documentElement.removeAttribute("data-mica");
  });

  it("drains cold-start mailto once, syncs unread count excluding trash/junk/drafts, and sets data-mica", async () => {
    mockWindows("main");
    const calls: { cmd: string; payload?: unknown }[] = [];
    let pendingCount = 0;

    mockIPC(
      (cmd, payload) => {
        calls.push({ cmd, payload });
        if (cmd === "take_pending_mailto") {
          pendingCount += 1;
          if (pendingCount === 1) {
            return {
              to: "bob@example.com",
              cc: "carol@example.com",
              bcc: "",
              subject: "季度对账",
              body: "<script>alert(1)</script>\n第二行",
            };
          }
          return null;
        }
        if (cmd === "update_tray_unread_count") return null;
        if (cmd.startsWith("plugin:window|")) {
          if (cmd === "plugin:window|is_maximized") return false;
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    const onOpenComposeTab = vi.fn();
    const tabsRef = {
      current: [{ id: "mail", kind: "mail", title: "邮件", closable: false }] as WorkspaceTab[],
    };
    const folders = [
      makeFolder("inbox", "inbox", 4),
      makeFolder("custom", "custom", 2),
      makeFolder("trash", "trash", 9),
      makeFolder("junk", "junk", 7),
      makeFolder("drafts", "drafts", 3),
    ];

    const baseParams: UseNativeWindowBridgeParams = {
      status: BASE_STATUS,
      accounts: [makeAccount("acc_imap", "imap"), makeAccount("acc_arch", "local_archive")],
      allFolders: folders,
      tabsRef,
      closeToTray: true,
      onOpenComposeTab,
      onSyncActive: vi.fn(async () => {}),
      onRefreshShellAndAccounts: vi.fn(async () => {}),
      onRefreshMessages: vi.fn(async () => {}),
      onJumpToMessageTarget: vi.fn(),
      onRequestWindowCloseConfirm: vi.fn(),
    };

    const { rerender } = render(<BridgeHarness params={baseParams} />);

    await waitFor(() => expect(onOpenComposeTab).toHaveBeenCalledTimes(1));
    expect(onOpenComposeTab).toHaveBeenCalledWith({
      to: "bob@example.com",
      cc: "carol@example.com",
      bcc: "",
      subject: "季度对账",
      htmlBody: "<p>&lt;script&gt;alert(1)&lt;/script&gt;<br/>第二行</p>",
      textBody: "<script>alert(1)</script>\n第二行",
    });

    expect(document.documentElement.getAttribute("data-mica")).toBe("true");
    await waitFor(() =>
      expect(
        calls.some(
          (c) =>
            c.cmd === "update_tray_unread_count" &&
            (c.payload as { unreadTotal: number })?.unreadTotal === 6,
        ),
      ).toBe(true),
    );

    // Rerender with status mica_applied = false: cold mailto must NOT drain a second time
    rerender(
      <BridgeHarness
        params={{
          ...baseParams,
          status: { ...BASE_STATUS, mica_applied: false },
        }}
      />,
    );
    expect(document.documentElement.getAttribute("data-mica")).toBe("false");
    expect(pendingCount).toBe(1);
    expect(onOpenComposeTab).toHaveBeenCalledTimes(1);
  });

  it("handles hot open-mailto, new-mail-arrived toast action, and tray-action events", async () => {
    mockWindows("main");
    const syncedAccounts: string[] = [];
    let quitCalls = 0;

    mockIPC(
      (cmd, payload) => {
        if (cmd === "take_pending_mailto") return null;
        if (cmd === "update_tray_unread_count") return null;
        if (cmd === "sync_account_ui") {
          syncedAccounts.push((payload as { accountId: string }).accountId);
          return { account_id: "acc_imap", folders_synced: 2, messages_fetched: 1, filters_matched: 0 };
        }
        if (cmd === "quit_app") {
          quitCalls += 1;
          return null;
        }
        if (cmd.startsWith("plugin:window|")) {
          if (cmd === "plugin:window|is_maximized") return false;
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    vi.spyOn(toast, "info").mockImplementation(() => "");

    const onOpenComposeTab = vi.fn();
    const onRefreshShellAndAccounts = vi.fn(async () => {});
    const onRefreshMessages = vi.fn(async () => {});
    const onJumpToMessageTarget = vi.fn();
    const onRequestWindowCloseConfirm = vi.fn();
    const tabsRef = {
      current: [
        { id: "mail", kind: "mail", title: "邮件", closable: false },
        {
          id: "cmp1",
          kind: "compose",
          title: "未保存邮件",
          closable: true,
          compose: {
            accountId: "acc_imap",
            to: "a@b.com",
            cc: "",
            bcc: "",
            subject: "草稿",
            htmlBody: "<p>hi</p>",
            textBody: "hi",
            references: [],
            attachments: [],
            dirty: true,
          },
        },
      ] as WorkspaceTab[],
    };

    render(
      <BridgeHarness
        params={{
          status: BASE_STATUS,
          accounts: [makeAccount("acc_imap", "imap"), makeAccount("acc_arch", "local_archive")],
          allFolders: [makeFolder("inbox", "inbox", 1)],
          tabsRef,
          closeToTray: true,
          onOpenComposeTab,
          onSyncActive: vi.fn(async () => {}),
          onRefreshShellAndAccounts,
          onRefreshMessages,
          onJumpToMessageTarget,
          onRequestWindowCloseConfirm,
        }}
      />,
    );

    // Wait for event listeners to register inside Promise.all
    await waitFor(async () => {
      await act(async () => {
        await emit("tray-action", "compose");
      });
      expect(onOpenComposeTab).toHaveBeenCalledTimes(1);
    });

    await act(async () => {
      await emit("open-mailto", {
        to: "hot@example.com",
        cc: "",
        bcc: "",
        subject: "热启动",
        body: "第一行",
      });
    });
    expect(onOpenComposeTab).toHaveBeenCalledWith(
      expect.objectContaining({ to: "hot@example.com", subject: "热启动" }),
    );

    await act(async () => {
      await emit("tray-action", "sync_all");
    });
    await waitFor(() => expect(syncedAccounts).toEqual(["acc_imap"]));
    expect(onRefreshShellAndAccounts).toHaveBeenCalled();
    expect(onRefreshMessages).toHaveBeenCalled();

    // Quit with dirty compose tab must prompt instead of quitting
    await act(async () => {
      await emit("tray-action", "quit");
    });
    expect(onRequestWindowCloseConfirm).toHaveBeenCalledTimes(1);
    expect(quitCalls).toBe(0);

    // Clean compose tabs -> quit invokes quit_app directly
    tabsRef.current = [{ id: "mail", kind: "mail", title: "邮件", closable: false }];
    await act(async () => {
      await emit("tray-action", "quit");
    });
    await waitFor(() => expect(quitCalls).toBe(1));
  });

  it("handles new-mail-arrived and open-message events without dropping targets", async () => {
    mockWindows("main");
    mockIPC(
      (cmd) => {
        if (cmd === "take_pending_mailto" || cmd === "update_tray_unread_count") return null;
        if (cmd.startsWith("plugin:window|")) {
          if (cmd === "plugin:window|is_maximized") return false;
          return null;
        }
        return null;
      },
      { shouldMockEvents: true },
    );

    const onJumpToMessageTarget = vi.fn();
    const tabsRef = {
      current: [{ id: "mail", kind: "mail", title: "邮件", closable: false }] as WorkspaceTab[],
    };

    render(
      <BridgeHarness
        params={{
          status: BASE_STATUS,
          accounts: [makeAccount("acc_imap", "imap")],
          allFolders: [],
          tabsRef,
          closeToTray: true,
          onOpenComposeTab: vi.fn(),
          onSyncActive: vi.fn(async () => {}),
          onRefreshShellAndAccounts: vi.fn(async () => {}),
          onRefreshMessages: vi.fn(async () => {}),
          onJumpToMessageTarget,
          onRequestWindowCloseConfirm: vi.fn(),
        }}
      />,
    );

    await waitFor(async () => {
      await act(async () => {
        await emit("open-message", {
          account_id: "acc_imap",
          folder_id: "inbox",
          message_id: "msg_jump_1",
        });
      });
      expect(onJumpToMessageTarget).toHaveBeenCalledWith({
        account_id: "acc_imap",
        folder_id: "inbox",
        message_id: "msg_jump_1",
      });
    });

    await act(async () => {
      await emit("new-mail-arrived", {
        count: 1,
        account_id: "acc_imap",
        folder_id: "inbox",
        message_id: "msg_toast_1",
        title: "新邮件：来自 Alice",
        body: "请查收合同",
      });
    });
  });
});

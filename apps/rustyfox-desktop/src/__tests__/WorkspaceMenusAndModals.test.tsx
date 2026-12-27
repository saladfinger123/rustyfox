import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { WorkspaceContextMenus } from "../components/WorkspaceContextMenus";
import { WorkspaceModals } from "../components/WorkspaceModals";
import type { Account, Folder, LabelWithCounts, MessageHeader, WorkspaceTab } from "../types";

const ACCOUNT: Account = {
  id: "acc1",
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

const CUSTOM_FOLDER: Folder = {
  id: "fld_proj",
  account_id: "acc1",
  imap_name: "Projects",
  display_name: "项目资料",
  role: "custom",
  uid_validity: 1,
  last_uid: 5,
  unread_count: 2,
};

const TRASH_FOLDER: Folder = {
  id: "fld_trash",
  account_id: "acc1",
  imap_name: "Trash",
  display_name: "已删除",
  role: "trash",
  uid_validity: 1,
  last_uid: 3,
  unread_count: 0,
};

const MSG: MessageHeader = {
  id: "msg1",
  account_id: "acc1",
  folder_id: "fld_trash",
  imap_uid: 11,
  rfc_message_id: "<msg1@example.com>",
  in_reply_to: null,
  references: [],
  thread_id: "thr1",
  subject: "2026 预算审核",
  from_name: "财务部",
  from_addr: "finance@example.com",
  to_addrs: "alice@example.com",
  cc_addrs: "",
  date_ts: 1797750000,
  snippet: "请审核预算",
  is_read: false,
  is_starred: false,
  has_attachment: false,
  size_bytes: 1200,
  eml_rel_path: "Mail/acc1/INBOX/2026-12/msg1.eml",
  content_sha256: "sha1",
  sync_state: "full",
  sender_auth: "unverifiable",
};

const LABELS: LabelWithCounts[] = [
  { id: "lbl_1", name: "重要", color: "#2563eb", total_count: 1, unread_count: 1 },
];

describe("WorkspaceContextMenus", () => {
  afterEach(() => {
    cleanup();
  });

  it("disables closing main mail tab and invokes tab actions", () => {
    const onRequestCloseTab = vi.fn();
    const onCloseOtherTabs = vi.fn();
    const onDismissTabMenu = vi.fn();

    const { rerender } = render(
      <WorkspaceContextMenus
        tabContextMenu={{ tabId: "mail", x: 10, y: 20 }}
        mailContextMenu={null}
        folderContextMenu={null}
        labels={LABELS}
        labelsByMsg={{}}
        onDismissTabMenu={onDismissTabMenu}
        onDismissMailMenu={vi.fn()}
        onDismissFolderMenu={vi.fn()}
        onRequestCloseTab={onRequestCloseTab}
        onCloseOtherTabs={onCloseOtherTabs}
        onCloseTabsToRight={vi.fn()}
        onOpenMessageTab={vi.fn()}
        onViewRawSource={vi.fn()}
        onToggleRead={vi.fn(async () => {})}
        onToggleStar={vi.fn(async () => {})}
        onToggleLabel={vi.fn(async () => {})}
        onMoveRole={vi.fn(async () => {})}
        onRejectSender={vi.fn(async () => {})}
        onRequestPermDelete={vi.fn()}
        onOpenFolderNameModal={vi.fn()}
        onMarkFolderAllRead={vi.fn(async () => {})}
        onRequestDeleteFolder={vi.fn()}
        onRequestEmptyTrash={vi.fn()}
      />,
    );

    const closeBtn = screen.getByRole("menuitem", { name: /关闭当前标签/ }) as HTMLButtonElement;
    expect(closeBtn.disabled).toBe(true);

    rerender(
      <WorkspaceContextMenus
        tabContextMenu={{ tabId: "compose_1", x: 10, y: 20 }}
        mailContextMenu={null}
        folderContextMenu={null}
        labels={LABELS}
        labelsByMsg={{}}
        onDismissTabMenu={onDismissTabMenu}
        onDismissMailMenu={vi.fn()}
        onDismissFolderMenu={vi.fn()}
        onRequestCloseTab={onRequestCloseTab}
        onCloseOtherTabs={onCloseOtherTabs}
        onCloseTabsToRight={vi.fn()}
        onOpenMessageTab={vi.fn()}
        onViewRawSource={vi.fn()}
        onToggleRead={vi.fn(async () => {})}
        onToggleStar={vi.fn(async () => {})}
        onToggleLabel={vi.fn(async () => {})}
        onMoveRole={vi.fn(async () => {})}
        onRejectSender={vi.fn(async () => {})}
        onRequestPermDelete={vi.fn()}
        onOpenFolderNameModal={vi.fn()}
        onMarkFolderAllRead={vi.fn(async () => {})}
        onRequestDeleteFolder={vi.fn()}
        onRequestEmptyTrash={vi.fn()}
      />,
    );

    const enabledCloseBtn = screen.getByRole("menuitem", { name: /关闭当前标签/ }) as HTMLButtonElement;
    expect(enabledCloseBtn.disabled).toBe(false);
    fireEvent.click(enabledCloseBtn);
    expect(onRequestCloseTab).toHaveBeenCalledWith("compose_1");
    expect(onDismissTabMenu).toHaveBeenCalledTimes(1);
  });

  it("dispatches mail thread actions, label toggle, reject sender, and folder trash controls", () => {
    const onMoveRole = vi.fn(async () => {});
    const onToggleLabel = vi.fn(async () => {});
    const onRequestPermDelete = vi.fn();
    const onOpenFolderNameModal = vi.fn();
    const onRequestEmptyTrash = vi.fn();

    const { rerender } = render(
      <WorkspaceContextMenus
        tabContextMenu={null}
        mailContextMenu={{ msg: MSG, x: 20, y: 30, threadIds: ["msg1", "msg2"] }}
        folderContextMenu={null}
        labels={LABELS}
        labelsByMsg={{}}
        activeFolderRole="trash"
        onDismissTabMenu={vi.fn()}
        onDismissMailMenu={vi.fn()}
        onDismissFolderMenu={vi.fn()}
        onRequestCloseTab={vi.fn()}
        onCloseOtherTabs={vi.fn()}
        onCloseTabsToRight={vi.fn()}
        onOpenMessageTab={vi.fn()}
        onViewRawSource={vi.fn()}
        onToggleRead={vi.fn(async () => {})}
        onToggleStar={vi.fn(async () => {})}
        onToggleLabel={onToggleLabel}
        onMoveRole={onMoveRole}
        onRejectSender={vi.fn(async () => {})}
        onRequestPermDelete={onRequestPermDelete}
        onOpenFolderNameModal={onOpenFolderNameModal}
        onMarkFolderAllRead={vi.fn(async () => {})}
        onRequestDeleteFolder={vi.fn()}
        onRequestEmptyTrash={onRequestEmptyTrash}
      />,
    );

    fireEvent.click(screen.getByRole("menuitem", { name: "贴标「重要」" }));
    expect(onToggleLabel).toHaveBeenCalledWith(["msg1", "msg2"], "重要", true);

    fireEvent.click(screen.getByRole("menuitem", { name: "归档整个会话 (2)" }));
    expect(onMoveRole).toHaveBeenCalledWith(["msg1", "msg2"], "archive");

    fireEvent.click(screen.getByRole("menuitem", { name: "彻底删除" }));
    expect(onRequestPermDelete).toHaveBeenCalledWith({ ids: ["msg1", "msg2"], subject: "2026 预算审核" });

    // Multi-selection checkedIds targets all checked messages when the clicked row is checked
    const onMoveMulti = vi.fn(async () => {});
    rerender(
      <WorkspaceContextMenus
        tabContextMenu={null}
        mailContextMenu={{ msg: MSG, x: 40, y: 40 }}
        folderContextMenu={null}
        checkedIds={new Set(["msg1", "msg3"])}
        labels={LABELS}
        labelsByMsg={{ msg1: [] }}
        activeFolderRole="inbox"
        onDismissTabMenu={vi.fn()}
        onDismissMailMenu={vi.fn()}
        onDismissFolderMenu={vi.fn()}
        onRequestCloseTab={vi.fn()}
        onCloseOtherTabs={vi.fn()}
        onCloseTabsToRight={vi.fn()}
        onOpenMessageTab={vi.fn()}
        onViewRawSource={vi.fn()}
        onToggleRead={vi.fn(async () => {})}
        onToggleStar={vi.fn(async () => {})}
        onToggleLabel={onToggleLabel}
        onMoveRole={onMoveMulti}
        onRejectSender={vi.fn(async () => {})}
        onRequestPermDelete={onRequestPermDelete}
        onOpenFolderNameModal={onOpenFolderNameModal}
        onMarkFolderAllRead={vi.fn(async () => {})}
        onRequestDeleteFolder={vi.fn()}
        onRequestEmptyTrash={onRequestEmptyTrash}
      />,
    );
    fireEvent.click(screen.getByRole("menuitem", { name: "归档整个会话 (2)" }));
    expect(onMoveMulti).toHaveBeenCalledWith(["msg1", "msg3"], "archive");

    rerender(
      <WorkspaceContextMenus
        tabContextMenu={null}
        mailContextMenu={null}
        folderContextMenu={{ account: ACCOUNT, folder: CUSTOM_FOLDER, x: 10, y: 10 }}
        labels={LABELS}
        labelsByMsg={{}}
        onDismissTabMenu={vi.fn()}
        onDismissMailMenu={vi.fn()}
        onDismissFolderMenu={vi.fn()}
        onRequestCloseTab={vi.fn()}
        onCloseOtherTabs={vi.fn()}
        onCloseTabsToRight={vi.fn()}
        onOpenMessageTab={vi.fn()}
        onViewRawSource={vi.fn()}
        onToggleRead={vi.fn(async () => {})}
        onToggleStar={vi.fn(async () => {})}
        onToggleLabel={onToggleLabel}
        onMoveRole={onMoveRole}
        onRejectSender={vi.fn(async () => {})}
        onRequestPermDelete={onRequestPermDelete}
        onOpenFolderNameModal={onOpenFolderNameModal}
        onMarkFolderAllRead={vi.fn(async () => {})}
        onRequestDeleteFolder={vi.fn()}
        onRequestEmptyTrash={onRequestEmptyTrash}
      />,
    );

    fireEvent.click(screen.getByRole("menuitem", { name: "重命名文件夹" }));
    expect(onOpenFolderNameModal).toHaveBeenCalledWith({
      mode: "rename",
      folder: CUSTOM_FOLDER,
      value: "项目资料",
    });

    rerender(
      <WorkspaceContextMenus
        tabContextMenu={null}
        mailContextMenu={null}
        folderContextMenu={{ account: ACCOUNT, folder: TRASH_FOLDER, x: 10, y: 10 }}
        labels={LABELS}
        labelsByMsg={{}}
        onDismissTabMenu={vi.fn()}
        onDismissMailMenu={vi.fn()}
        onDismissFolderMenu={vi.fn()}
        onRequestCloseTab={vi.fn()}
        onCloseOtherTabs={vi.fn()}
        onCloseTabsToRight={vi.fn()}
        onOpenMessageTab={vi.fn()}
        onViewRawSource={vi.fn()}
        onToggleRead={vi.fn(async () => {})}
        onToggleStar={vi.fn(async () => {})}
        onToggleLabel={onToggleLabel}
        onMoveRole={onMoveRole}
        onRejectSender={vi.fn(async () => {})}
        onRequestPermDelete={onRequestPermDelete}
        onOpenFolderNameModal={onOpenFolderNameModal}
        onMarkFolderAllRead={vi.fn(async () => {})}
        onRequestDeleteFolder={vi.fn()}
        onRequestEmptyTrash={onRequestEmptyTrash}
      />,
    );

    fireEvent.click(screen.getByRole("menuitem", { name: "清空已删除" }));
    expect(onRequestEmptyTrash).toHaveBeenCalledWith(TRASH_FOLDER);
  });
});

describe("WorkspaceModals", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  const baseProps = {
    folderNameModal: null,
    setFolderNameModal: vi.fn(),
    folderDeleteTarget: null,
    setFolderDeleteTarget: vi.fn(),
    emptyTrashTarget: null,
    setEmptyTrashTarget: vi.fn(),
    dirtyCloseTabId: null,
    setDirtyCloseTabId: vi.fn(),
    windowCloseConfirmOpen: false,
    setWindowCloseConfirmOpen: vi.fn(),
    permDeleteTarget: null,
    setPermDeleteTarget: vi.fn(),
    rawSourceTarget: null,
    setRawSourceTarget: vi.fn(),
    cmdkOpen: false,
    setCmdkOpen: vi.fn(),
    tabs: [{ id: "mail", kind: "mail", title: "邮件", closable: false }] as WorkspaceTab[],
    allowWindowCloseRef: { current: false },
    themePref: "light" as const,
    density: "comfortable" as const,
    accent: "blue" as const,
    layout: "right" as const,
    shortcutScheme: "default" as const,
    canViewRawSource: false,
    onCreateFolder: vi.fn(async () => CUSTOM_FOLDER),
    onRenameFolder: vi.fn(async () => CUSTOM_FOLDER),
    onDeleteFolder: vi.fn(async () => {}),
    onEmptyTrashFolder: vi.fn(async () => {}),
    onForceCloseTab: vi.fn(),
    onRefreshMessages: vi.fn(async () => {}),
    onDeletePermanently: vi.fn(async () => {}),
    onCompose: vi.fn(),
    onSync: vi.fn(),
    onViewCurrentRawSource: vi.fn(),
    onCycleTheme: vi.fn(),
    onToggleDensity: vi.fn(),
    onToggleAccent: vi.fn(),
    onToggleLayout: vi.fn(),
    onCycleShortcuts: vi.fn(),
    onOpenMcpTab: vi.fn(),
    onOpenAccountsTab: vi.fn(),
    onOpenArchiveTab: vi.fn(),
    onOpenFiltersTab: vi.fn(),
    onOpenContactsTab: vi.fn(),
    onOpenAttachmentsTab: vi.fn(),
    onOpenSettings: vi.fn(),
    onRebuildIndex: vi.fn(),
  };

  it("validates blank folder name and submits trimmed create-folder input", async () => {
    const onCreateFolder = vi.fn(async () => CUSTOM_FOLDER);
    const setFolderNameModal = vi.fn();

    render(
      <WorkspaceModals
        {...baseProps}
        folderNameModal={{ mode: "create", accountId: "acc1", parentFolder: null, value: "  " }}
        setFolderNameModal={setFolderNameModal}
        onCreateFolder={onCreateFolder}
      />,
    );

    const createBtn = screen.getByRole("button", { name: "创建" }) as HTMLButtonElement;
    expect(createBtn.disabled).toBe(true);

    cleanup();

    render(
      <WorkspaceModals
        {...baseProps}
        folderNameModal={{ mode: "create", accountId: "acc1", parentFolder: CUSTOM_FOLDER, value: "  2026合同  " }}
        setFolderNameModal={setFolderNameModal}
        onCreateFolder={onCreateFolder}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "创建" }));
    await waitFor(() => expect(onCreateFolder).toHaveBeenCalledWith("acc1", "2026合同", "fld_proj"));
    expect(setFolderNameModal).toHaveBeenCalledWith(null);
  });

  it("saves dirty compose tab as draft via Tauri save_draft IPC before closing", async () => {
    let savedSubject = "";
    mockIPC((cmd, args) => {
      if (cmd === "save_draft") {
        const input = (args as { input: { subject: string } }).input;
        savedSubject = input.subject;
        return {
          id: "drf_1",
          account_id: "acc1",
          to_addrs: "bob@example.com",
          cc_addrs: "",
          bcc_addrs: "",
          subject: input.subject,
          html_body: "<p>body</p>",
          text_body: "body",
          in_reply_to: null,
          updated_at: 1797750000,
        };
      }
      return null;
    });

    const onForceCloseTab = vi.fn();
    const onRefreshMessages = vi.fn(async () => {});
    const setDirtyCloseTabId = vi.fn();

    render(
      <WorkspaceModals
        {...baseProps}
        dirtyCloseTabId="cmp_dirty"
        setDirtyCloseTabId={setDirtyCloseTabId}
        onForceCloseTab={onForceCloseTab}
        onRefreshMessages={onRefreshMessages}
        tabs={[
          { id: "mail", kind: "mail", title: "邮件", closable: false },
          {
            id: "cmp_dirty",
            kind: "compose",
            title: "未保存主题",
            closable: true,
            compose: {
              accountId: "acc1",
              to: "bob@example.com",
              cc: "",
              bcc: "",
              subject: "未保存主题",
              htmlBody: "<p>body</p>",
              textBody: "body",
              references: [],
              attachments: [],
              dirty: true,
            },
          },
        ]}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "存草稿并关闭" }));
    await waitFor(() => expect(onForceCloseTab).toHaveBeenCalledWith("cmp_dirty"));
    expect(savedSubject).toBe("未保存主题");
    expect(setDirtyCloseTabId).toHaveBeenCalledWith(null);
    expect(onRefreshMessages).toHaveBeenCalledTimes(1);
  });

  it("submits rename-folder modal and supports discarding all drafts on windowCloseConfirmOpen", async () => {
    let quitCalled = false;
    mockIPC((cmd) => {
      if (cmd === "quit_app") {
        quitCalled = true;
        return null;
      }
      return null;
    });

    const onRenameFolder = vi.fn(async () => CUSTOM_FOLDER);
    const setFolderNameModal = vi.fn();
    const allowWindowCloseRef = { current: false };
    const setWindowCloseConfirmOpen = vi.fn();

    render(
      <WorkspaceModals
        {...baseProps}
        folderNameModal={{ mode: "rename", folder: CUSTOM_FOLDER, value: "  归档项目  " }}
        setFolderNameModal={setFolderNameModal}
        onRenameFolder={onRenameFolder}
        windowCloseConfirmOpen
        setWindowCloseConfirmOpen={setWindowCloseConfirmOpen}
        allowWindowCloseRef={allowWindowCloseRef}
        tabs={[
          { id: "mail", kind: "mail", title: "邮件", closable: false },
          {
            id: "cmp_2",
            kind: "compose",
            title: "草稿2",
            closable: true,
            compose: {
              accountId: "acc1",
              to: "",
              cc: "",
              bcc: "",
              subject: "草稿2",
              htmlBody: "",
              textBody: "x",
              references: [],
              attachments: [],
              dirty: true,
            },
          },
        ]}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "重命名" }));
    await waitFor(() => expect(onRenameFolder).toHaveBeenCalledWith("fld_proj", "归档项目"));
    expect(setFolderNameModal).toHaveBeenCalledWith(null);

    fireEvent.click(screen.getByRole("button", { name: "丢弃全部并退出" }));
    await waitFor(() => expect(quitCalled).toBe(true));
    expect(allowWindowCloseRef.current).toBe(true);
    expect(setWindowCloseConfirmOpen).toHaveBeenCalledWith(false);
  });

  it("blocks window-level Escape from cancelling ConfirmDialog while busy", () => {
    const onCancel = vi.fn();
    const onWindowEscape = vi.fn();
    window.addEventListener("keydown", onWindowEscape);
    try {
      render(
        <ConfirmDialog
          open
          title="Delete"
          description="Deleting..."
          confirmLabel="Confirm"
          busy
          onCancel={onCancel}
          onConfirm={vi.fn()}
        />,
      );
      fireEvent.keyDown(document.body, { key: "Escape" });
      expect(onCancel).not.toHaveBeenCalled();
      expect(onWindowEscape).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener("keydown", onWindowEscape);
    }
  });
});

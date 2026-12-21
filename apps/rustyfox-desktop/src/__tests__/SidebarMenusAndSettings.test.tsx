import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SettingsTab } from "../components/SettingsTab";
import { WorkspaceContextMenus } from "../components/WorkspaceContextMenus";
import { WorkspaceModals } from "../components/WorkspaceModals";
import { I18nProvider } from "../i18n";
import type { Account, Folder, LabelWithCounts } from "../types";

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

const INBOX: Folder = {
  id: "f_inbox",
  account_id: "acc1",
  imap_name: "INBOX",
  display_name: "收件箱",
  role: "inbox",
  uid_validity: 1,
  last_uid: 10,
  unread_count: 1,
};

const CUSTOM_FOLDER: Folder = {
  id: "f_proj",
  account_id: "acc1",
  imap_name: "Projects",
  display_name: "项目",
  role: "custom",
  uid_validity: 1,
  last_uid: 5,
  unread_count: 2,
};

const LABEL: LabelWithCounts = {
  id: "l1",
  name: "合同",
  color: "#16a34a",
  total_count: 3,
  unread_count: 1,
};

describe("Sidebar context menus, modals, and hidden-folder settings", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  it("wires folder context menu actions and hides Hide option on inbox", () => {
    const onComposeInAccount = vi.fn();
    const onSyncFolder = vi.fn(async () => {});
    const onOpenFolderInfo = vi.fn();
    const onHideFolder = vi.fn();
    const onTogglePinFolder = vi.fn();
    const onExportFolderMbox = vi.fn();
    const onImportMboxToAccount = vi.fn();

    const baseProps = {
      tabContextMenu: null,
      mailContextMenu: null,
      labels: [LABEL],
      labelsByMsg: {},
      onDismissTabMenu: vi.fn(),
      onDismissMailMenu: vi.fn(),
      onDismissFolderMenu: vi.fn(),
      onRequestCloseTab: vi.fn(),
      onCloseOtherTabs: vi.fn(),
      onCloseTabsToRight: vi.fn(),
      onOpenMessageTab: vi.fn(),
      onViewRawSource: vi.fn(),
      onToggleRead: vi.fn(async () => {}),
      onToggleStar: vi.fn(async () => {}),
      onToggleLabel: vi.fn(async () => {}),
      onMoveRole: vi.fn(async () => {}),
      onRejectSender: vi.fn(async () => {}),
      onRequestPermDelete: vi.fn(),
      onOpenFolderNameModal: vi.fn(),
      onMarkFolderAllRead: vi.fn(async () => {}),
      onRequestDeleteFolder: vi.fn(),
      onRequestEmptyTrash: vi.fn(),
      folderHasChildren: true,
      isFolderPinned: false,
      onSyncFolder,
      onOpenFolderInfo,
      onHideFolder,
      onTogglePinFolder,
      onComposeInAccount,
      onExportFolderMbox,
      onImportMboxToAccount,
    };

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <WorkspaceContextMenus
          {...baseProps}
          folderContextMenu={{ account: ACCOUNT, folder: INBOX, x: 10, y: 10 }}
        />
      </I18nProvider>,
    );
    expect(screen.queryByRole("menuitem", { name: "隐藏此文件夹" })).toBeNull();

    rerender(
      <I18nProvider locale="zh-CN">
        <WorkspaceContextMenus
          {...baseProps}
          folderContextMenu={{ account: ACCOUNT, folder: CUSTOM_FOLDER, x: 10, y: 10 }}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("menuitem", { name: "新建邮件" }));
    expect(onComposeInAccount).toHaveBeenCalledWith("acc1");

    fireEvent.click(screen.getByRole("menuitem", { name: "立即同步此文件夹" }));
    expect(onSyncFolder).toHaveBeenCalledWith("acc1", "f_proj", false);

    fireEvent.click(screen.getByRole("menuitem", { name: "同步全部子文件夹" }));
    expect(onSyncFolder).toHaveBeenCalledWith("acc1", "f_proj", true);

    fireEvent.click(screen.getByRole("menuitem", { name: "置顶到收藏" }));
    expect(onTogglePinFolder).toHaveBeenCalledWith("acc1", "f_proj");

    fireEvent.click(screen.getByRole("menuitem", { name: "隐藏此文件夹" }));
    expect(onHideFolder).toHaveBeenCalledWith(ACCOUNT, CUSTOM_FOLDER);

    fireEvent.click(screen.getByRole("menuitem", { name: "文件夹路径与统计" }));
    expect(onOpenFolderInfo).toHaveBeenCalledWith(CUSTOM_FOLDER);

    fireEvent.click(screen.getByRole("menuitem", { name: "导出此文件夹 (.mbox)" }));
    expect(onExportFolderMbox).toHaveBeenCalledWith(CUSTOM_FOLDER);

    fireEvent.click(screen.getByRole("menuitem", { name: "导入 .mbox 到此账户" }));
    expect(onImportMboxToAccount).toHaveBeenCalledWith(ACCOUNT);
  });

  it("wires label and account context menus completely", () => {
    const onRequestRenameLabel = vi.fn();
    const onChangeLabelColor = vi.fn();
    const onTogglePinLabel = vi.fn();
    const onUseLabelInFilter = vi.fn();
    const onMoveLabelStep = vi.fn();
    const onResetLabelOrder = vi.fn();
    const onRequestDeleteLabel = vi.fn();
    const onSyncAccount = vi.fn();
    const onChangeAccountColor = vi.fn();
    const onMoveAccountStep = vi.fn();
    const onResetAccountOrder = vi.fn();

    const baseProps = {
      tabContextMenu: null,
      mailContextMenu: null,
      folderContextMenu: null,
      labels: [LABEL],
      labelsByMsg: {},
      onDismissTabMenu: vi.fn(),
      onDismissMailMenu: vi.fn(),
      onDismissFolderMenu: vi.fn(),
      onRequestCloseTab: vi.fn(),
      onCloseOtherTabs: vi.fn(),
      onCloseTabsToRight: vi.fn(),
      onOpenMessageTab: vi.fn(),
      onViewRawSource: vi.fn(),
      onToggleRead: vi.fn(async () => {}),
      onToggleStar: vi.fn(async () => {}),
      onToggleLabel: vi.fn(async () => {}),
      onMoveRole: vi.fn(async () => {}),
      onRejectSender: vi.fn(async () => {}),
      onRequestPermDelete: vi.fn(),
      onOpenFolderNameModal: vi.fn(),
      onMarkFolderAllRead: vi.fn(async () => {}),
      onRequestDeleteFolder: vi.fn(),
      onRequestEmptyTrash: vi.fn(),
    };

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <WorkspaceContextMenus
          {...baseProps}
          labelContextMenu={{ label: LABEL, x: 10, y: 10 }}
          isLabelPinned={false}
          canMoveLabelUp
          canMoveLabelDown
          hasCustomLabelOrder
          onRequestRenameLabel={onRequestRenameLabel}
          onChangeLabelColor={onChangeLabelColor}
          onTogglePinLabel={onTogglePinLabel}
          onUseLabelInFilter={onUseLabelInFilter}
          onMoveLabelStep={onMoveLabelStep}
          onResetLabelOrder={onResetLabelOrder}
          onRequestDeleteLabel={onRequestDeleteLabel}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("menuitem", { name: "重命名标签" }));
    expect(onRequestRenameLabel).toHaveBeenCalledWith(LABEL);
    fireEvent.click(screen.getByRole("button", { name: "修改颜色 #2563eb" }));
    expect(onChangeLabelColor).toHaveBeenCalledWith(LABEL, "#2563eb");
    fireEvent.click(screen.getByRole("menuitem", { name: "置顶到收藏" }));
    expect(onTogglePinLabel).toHaveBeenCalledWith(LABEL);
    fireEvent.click(screen.getByRole("menuitem", { name: "设为过滤规则目标" }));
    expect(onUseLabelInFilter).toHaveBeenCalledWith(LABEL);
    fireEvent.click(screen.getByRole("menuitem", { name: "上移标签" }));
    expect(onMoveLabelStep).toHaveBeenCalledWith("l1", -1);
    fireEvent.click(screen.getByRole("menuitem", { name: "下移标签" }));
    expect(onMoveLabelStep).toHaveBeenCalledWith("l1", 1);
    fireEvent.click(screen.getByRole("menuitem", { name: "恢复标签默认顺序" }));
    expect(onResetLabelOrder).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("menuitem", { name: "删除标签" }));
    expect(onRequestDeleteLabel).toHaveBeenCalledWith(LABEL);

    rerender(
      <I18nProvider locale="zh-CN">
        <WorkspaceContextMenus
          {...baseProps}
          accountContextMenu={{ account: ACCOUNT, x: 10, y: 10 }}
          canMoveAccountUp
          canMoveAccountDown
          hasCustomAccountOrder
          currentAccountColor="#2563eb"
          onSyncAccount={onSyncAccount}
          onChangeAccountColor={onChangeAccountColor}
          onMoveAccountStep={onMoveAccountStep}
          onResetAccountOrder={onResetAccountOrder}
        />
      </I18nProvider>,
    );

    fireEvent.click(screen.getByRole("menuitem", { name: "同步此账户" }));
    expect(onSyncAccount).toHaveBeenCalledWith("acc1");
    fireEvent.click(screen.getByRole("button", { name: "区分色点 #16a34a" }));
    expect(onChangeAccountColor).toHaveBeenCalledWith("acc1", "#16a34a");
    fireEvent.click(screen.getByRole("button", { name: "无" }));
    expect(onChangeAccountColor).toHaveBeenCalledWith("acc1", null);
    fireEvent.click(screen.getByRole("menuitem", { name: "上移账户" }));
    expect(onMoveAccountStep).toHaveBeenCalledWith("acc1", -1);
    fireEvent.click(screen.getByRole("menuitem", { name: "恢复账户默认顺序" }));
    expect(onResetAccountOrder).toHaveBeenCalledTimes(1);
  });

  it("loads FolderInfoModal and enforces LabelRenameModal unchanged-name skip and in-flight Escape guard", async () => {
    const opened: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "get_folder_stats") {
        return {
          folder_id: "f_proj",
          account_id: "acc1",
          display_name: "项目",
          imap_name: "Projects",
          message_count: 12,
          unread_count: 3,
          total_size_bytes: 2048,
          disk_size_bytes: 4096,
          storage_path: "C:\\Mail\\acc1\\Projects",
        };
      }
      if (cmd === "open_folder_dir") {
        opened.push((args as { folderId: string }).folderId);
        return null;
      }
      return null;
    });
    const setFolderInfoTarget = vi.fn();
    const setLabelRenameModal = vi.fn();
    let resolveRename: () => void = () => {};
    const onRenameLabel = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveRename = resolve;
        }),
    );

    const commonModalProps = {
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
      tabs: [],
      allowWindowCloseRef: { current: false },
      themePref: "light" as const,
      density: "comfortable" as const,
      accent: "blue" as const,
      layout: "right" as const,
      shortcutScheme: "default" as const,
      canViewRawSource: false,
      onCreateFolder: vi.fn(async () => {}),
      onRenameFolder: vi.fn(async () => {}),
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

    const { rerender } = render(
      <I18nProvider locale="zh-CN">
        <WorkspaceModals
          {...commonModalProps}
          folderInfoTarget={CUSTOM_FOLDER}
          setFolderInfoTarget={setFolderInfoTarget}
        />
      </I18nProvider>,
    );

    await waitFor(() => {
      expect(screen.getByText("C:\\Mail\\acc1\\Projects")).toBeTruthy();
    });
    expect(screen.getByText("12")).toBeTruthy();
    expect(screen.getByText("3")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "打开目录" }));
    await waitFor(() => {
      expect(opened).toEqual(["f_proj"]);
    });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(setFolderInfoTarget).toHaveBeenCalledWith(null);

    // Unchanged name closes modal without calling onRenameLabel.
    rerender(
      <I18nProvider locale="zh-CN">
        <WorkspaceModals
          {...commonModalProps}
          labelRenameModal={{ label: LABEL, value: "  合同  " }}
          setLabelRenameModal={setLabelRenameModal}
          onRenameLabel={onRenameLabel}
        />
      </I18nProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "重命名" }));
    expect(onRenameLabel).not.toHaveBeenCalled();
    expect(setLabelRenameModal).toHaveBeenCalledWith(null);

    // In-flight rename blocks Escape dismissal until settled.
    setLabelRenameModal.mockClear();
    rerender(
      <I18nProvider locale="zh-CN">
        <WorkspaceModals
          {...commonModalProps}
          labelRenameModal={{ label: LABEL, value: "正式合同" }}
          setLabelRenameModal={setLabelRenameModal}
          onRenameLabel={onRenameLabel}
        />
      </I18nProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "重命名" }));
    expect(onRenameLabel).toHaveBeenCalledWith(LABEL, "正式合同");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(setLabelRenameModal).not.toHaveBeenCalled();
    resolveRename();
    await waitFor(() => {
      expect(setLabelRenameModal).toHaveBeenCalledWith(null);
    });
  });

  it("restores individual and all hidden folders from SettingsTab", () => {
    const onUnhideFolder = vi.fn();
    const onRestoreAllHiddenFolders = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <SettingsTab
          section="general"
          status={null}
          accounts={[ACCOUNT]}
          folders={[INBOX, CUSTOM_FOLDER]}
          hiddenFolderIds={{ acc1: ["f_proj"] }}
          signatures={[]}
          labels={[LABEL]}
          trustedSenders={[]}
          strokeW={1.65}
          themePref="light"
          accent="blue"
          density="comfortable"
          layout="right"
          shortcutScheme="default"
          fontSize={14}
          collapseQuotesDefault={false}
          markReadOnSelect="immediate"
          confirmShortcutSend={false}
          composeAutoSaveSecs={30}
          undoSendSecs={5}
          closeToTray
          desktopNotifications
          autoCheckUpdates
          defaultSendAccountId={null}
          onChangeSection={vi.fn()}
          onSetThemePref={vi.fn()}
          onSetAccent={vi.fn()}
          onSetDensity={vi.fn()}
          onSetLayout={vi.fn()}
          onSetShortcutScheme={vi.fn()}
          onSetFontSize={vi.fn()}
          onSetCollapseQuotesDefault={vi.fn()}
          onSetMarkReadOnSelect={vi.fn()}
          onSetConfirmShortcutSend={vi.fn()}
          onSetComposeAutoSaveSecs={vi.fn()}
          onSetUndoSendSecs={vi.fn()}
          onSetCloseToTray={vi.fn()}
          onSetDesktopNotifications={vi.fn()}
          onSetAutoCheckUpdates={vi.fn()}
          onSetDefaultSendAccountId={vi.fn()}
          onUnhideFolder={onUnhideFolder}
          onRestoreAllHiddenFolders={onRestoreAllHiddenFolders}
          onResetPreferences={vi.fn()}
          onRefreshSignatures={vi.fn(async () => {})}
          onTrustSender={vi.fn(async () => {})}
          onUntrustSender={vi.fn(async () => {})}
          onRebuildIndex={vi.fn(async () => {})}
          onJumpToWorkspaceTab={vi.fn()}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("Alice / 项目")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "恢复显示" }));
    expect(onUnhideFolder).toHaveBeenCalledWith("acc1", "f_proj");
    fireEvent.click(screen.getByRole("button", { name: "全部恢复" }));
    expect(onRestoreAllHiddenFolders).toHaveBeenCalledTimes(1);
  });
});

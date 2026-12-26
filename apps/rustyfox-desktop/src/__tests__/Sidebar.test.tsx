import { cleanup, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  Sidebar,
  buildFolderTreeRows,
  computeUpdatedAccountFolderOrder,
  moveFolderIdByOffset,
  reorderFolderIds,
} from "../components/Sidebar";
import { I18nProvider } from "../i18n";
import type { Account, Folder } from "../types";

const ACCOUNT: Account = {
  id: "acc1",
  kind: "imap",
  email: "user@corp.sa",
  display_name: "User",
  imap_host: "imap.corp.sa",
  imap_port: 993,
  imap_tls: "implicit_tls",
  smtp_host: "smtp.corp.sa",
  smtp_port: 465,
  smtp_tls: "implicit_tls",
  username: "user@corp.sa",
  send_imap_id: false,
  auto_append_sent: true,
};

function mkFolder(
  id: string,
  role: Folder["role"],
  displayName: string,
  unreadCount = 0,
): Folder {
  return {
    id,
    account_id: "acc1",
    imap_name: displayName,
    display_name: displayName,
    role,
    uid_validity: 1,
    last_uid: 1,
    unread_count: unreadCount,
  };
}

// Deliberately shuffled in screenshot order (Trash before Inbox) plus sibling & nested custom folders.
const SHUFFLED_FOLDERS: Folder[] = [
  mkFolder("f_trash", "trash", "已删除", 0),
  mkFolder("f_sent", "sent", "已发送", 0),
  mkFolder("f_archive", "archive", "归档", 1),
  mkFolder("f_inbox", "inbox", "收件箱", 3),
  mkFolder("f_drafts", "drafts", "草稿箱", 0),
  mkFolder("f_junk", "junk", "垃圾邮件", 2),
  mkFolder("f_a_dash_b", "custom", "a-b", 1),
  mkFolder("f_a", "custom", "a", 0),
  mkFolder("f_a_sub_2", "custom", "a/Q10", 4),
  mkFolder("f_a_sub_1", "custom", "a/Q2", 1),
  mkFolder("f_zeta", "custom", "Zeta", 7),
];

describe("Sidebar folder sorting & reorder", () => {
  afterEach(() => {
    cleanup();
  });

  it("sorts system folders canonically and keeps tree hierarchy intact", () => {
    const rows = buildFolderTreeRows(SHUFFLED_FOLDERS, {}, "zh-CN", "default", []);
    expect(rows.map((r) => r.folder.id)).toEqual([
      "f_inbox",
      "f_sent",
      "f_drafts",
      "f_archive",
      "f_junk",
      "f_trash",
      "f_a",
      "f_a_sub_1", // Q2 before Q10 (numeric natural sort)
      "f_a_sub_2",
      "f_a_dash_b", // must NOT interleave between `a` and `a/*`
      "f_zeta",
    ]);
  });

  it("sorts custom siblings by name_desc and unread_desc while keeping system roles pinned", () => {
    const desc = buildFolderTreeRows(SHUFFLED_FOLDERS, {}, "zh-CN", "name_desc", []);
    expect(desc.slice(0, 6).map((r) => r.folder.id)).toEqual([
      "f_inbox",
      "f_sent",
      "f_drafts",
      "f_archive",
      "f_junk",
      "f_trash",
    ]);
    expect(desc.slice(6).map((r) => r.folder.id)).toEqual([
      "f_zeta",
      "f_a_dash_b",
      "f_a",
      "f_a_sub_2", // Q10 before Q2 in desc
      "f_a_sub_1",
    ]);

    const byUnread = buildFolderTreeRows(SHUFFLED_FOLDERS, {}, "zh-CN", "unread_desc", []);
    expect(byUnread.slice(6).map((r) => r.folder.id)).toEqual([
      "f_zeta", // 7
      "f_a_dash_b", // 1
      "f_a", // 0
      "f_a_sub_2", // 4
      "f_a_sub_1", // 1
    ]);
  });

  it("reorders sibling IDs, moves by offset, and preserves collapsed subfolders in account order", () => {
    expect(reorderFolderIds(["a", "b", "c"], "c", "a", "before")).toEqual(["c", "a", "b"]);
    expect(reorderFolderIds(["a", "b", "c"], "a", "b", "after")).toEqual(["b", "a", "c"]);
    expect(moveFolderIdByOffset(["a", "b", "c"], "b", -1)).toEqual(["b", "a", "c"]);
    expect(moveFolderIdByOffset(["a", "b", "c"], "a", -1)).toEqual(["a", "b", "c"]);

    const updated = computeUpdatedAccountFolderOrder(
      SHUFFLED_FOLDERS,
      [],
      "default",
      ["f_archive", "f_inbox", "f_sent", "f_drafts", "f_junk", "f_trash", "f_a", "f_a_dash_b", "f_zeta"],
      "zh-CN",
    );
    expect(updated.slice(0, 2)).toEqual(["f_archive", "f_inbox"]);
    // Collapsed/unmentioned child IDs remain preserved in the account order list.
    expect(updated).toContain("f_a_sub_1");
    expect(updated).toContain("f_a_sub_2");
  });

  it("opens sort menu, switches mode, resets order, and supports sibling drag-drop reorder", () => {
    const onChangeSort = vi.fn();
    const onReorder = vi.fn();
    const onReset = vi.fn();

    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          specialView={null}
          activeFolderId="f_inbox"
          accounts={[ACCOUNT]}
          foldersByAccount={{ acc1: SHUFFLED_FOLDERS }}
          folderSortMode="default"
          folderManualOrders={{}}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={vi.fn()}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
          onChangeFolderSortMode={onChangeSort}
          onReorderAccountFolders={onReorder}
          onResetAccountFolderOrder={onReset}
        />
      </I18nProvider>,
    );

    // Visual order in DOM starts with 收件箱, not 已删除.
    const inboxBtn = screen.getByRole("button", { name: /^收件箱/ });
    const trashBtn = screen.getByRole("button", { name: /已删除/ });
    expect(inboxBtn.compareDocumentPosition(trashBtn) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    // Open sort popover and switch to unread_desc
    fireEvent.click(screen.getByRole("button", { name: "排序 User 的文件夹" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "未读数优先" }));
    expect(onChangeSort).toHaveBeenCalledWith("unread_desc");

    // Drag 已删除 before 收件箱 -> triggers manual reorder callback
    const dt = {
      data: {} as Record<string, string>,
      effectAllowed: "",
      dropEffect: "",
      setData(k: string, v: string) {
        this.data[k] = v;
      },
      getData(k: string) {
        return this.data[k] ?? "";
      },
    };
    Object.defineProperty(inboxBtn, "getBoundingClientRect", {
      value: () => ({ top: 0, height: 32, left: 0, right: 200, bottom: 32, width: 200 }),
    });
    fireEvent.dragStart(trashBtn, { dataTransfer: dt });
    const overEvt = createEvent.dragOver(inboxBtn, { dataTransfer: dt });
    Object.defineProperty(overEvt, "clientY", { value: 4 });
    fireEvent(inboxBtn, overEvt);
    const dropEvt = createEvent.drop(inboxBtn, { dataTransfer: dt });
    Object.defineProperty(dropEvt, "clientY", { value: 4 });
    fireEvent(inboxBtn, dropEvt);
    expect(onReorder).toHaveBeenCalledTimes(1);
    const reordered = onReorder.mock.calls[0][1] as string[];
    expect(reordered[0]).toBe("f_trash");
    expect(reordered[1]).toBe("f_inbox");
  });

  it("shows drafts count, collapsed aggregate unread, status dot, and hover sync action", () => {
    const onSync = vi.fn();
    const onToggleAcct = vi.fn();
    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          specialView={null}
          activeFolderId={null}
          accounts={[ACCOUNT]}
          accountColors={{ acc1: "#16a34a" }}
          accountStatuses={{
            acc1: { account_id: "acc1", state: "auth_error", last_sync_ts: null, last_error: "535 invalid" },
          }}
          foldersByAccount={{
            acc1: [
              mkFolder("f_inbox", "inbox", "收件箱", 3),
              mkFolder("f_drafts", "drafts", "草稿箱", 9),
              mkFolder("f_trash", "trash", "已删除", 5),
              mkFolder("f_junk", "junk", "垃圾邮件", 4),
              mkFolder("f_archive", "archive", "归档", 2),
            ],
          }}
          draftCountsByAccount={{ acc1: 2 }}
          collapsedAccounts={{}}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={vi.fn()}
          onToggleAccountCollapsed={onToggleAcct}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onSyncAccount={onSync}
          onDropMessagesToFolder={vi.fn()}
        />
      </I18nProvider>,
    );

    // Drafts badge shows 2 drafts rather than 9 unread_count.
    const draftsBtn = screen.getByRole("button", { name: /草稿箱/ });
    expect(draftsBtn.textContent).toContain("2");
    expect(draftsBtn.textContent).not.toContain("9");

    // Auth error dot exposes status tooltip including error text.
    const statusDot = screen.getByLabelText(/认证失败/);
    expect(statusDot.getAttribute("title")).toContain("535 invalid");

    // Sync button calls onSyncAccount for acc1.
    fireEvent.click(screen.getByRole("button", { name: "同步 User" }));
    expect(onSync).toHaveBeenCalledWith("acc1");

    // Empty labels shows concise tightened note; folder filter hidden because < 12 folders.
    expect(screen.getByText("暂无标签")).toBeTruthy();
    expect(screen.queryByPlaceholderText("过滤文件夹...")).toBeNull();

    // Collapsed account shows aggregate unread = inbox(3) + archive(2) = 5 (excludes trash/junk/drafts).
    cleanup();
    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          specialView={null}
          activeFolderId={null}
          accounts={[ACCOUNT]}
          foldersByAccount={{
            acc1: [
              mkFolder("f_inbox", "inbox", "收件箱", 3),
              mkFolder("f_drafts", "drafts", "草稿箱", 9),
              mkFolder("f_trash", "trash", "已删除", 5),
              mkFolder("f_junk", "junk", "垃圾邮件", 4),
              mkFolder("f_archive", "archive", "归档", 2),
            ],
          }}
          collapsedAccounts={{ acc1: true }}
          labels={[]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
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
    const headerRow = screen.getByRole("button", { name: /user@corp\.sa/ }).parentElement!;
    expect(headerRow.textContent).toContain("5");
  });

  it("shows on-demand filter only at >=12 folders, supports resize, pinned items, label reorder, and omits controls when collapsed", () => {
    const manyFolders = Array.from({ length: 12 }, (_, idx) =>
      idx === 0 ? mkFolder("f_in", "inbox", "收件箱", 1) : mkFolder(`f_${idx}`, "custom", `Folder${idx}`, 0),
    );
    const onResize = vi.fn();
    const onReorderLabels = vi.fn();
    const onFooterToggle = vi.fn();
    const labels = [
      { id: "l1", name: "财务", color: "#d97706", total_count: 2, unread_count: 1 },
      { id: "l2", name: "合同", color: "#16a34a", total_count: 3, unread_count: 0 },
    ];

    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          railWidth={240}
          specialView={null}
          activeFolderId="f_in"
          accounts={[ACCOUNT]}
          foldersByAccount={{ acc1: manyFolders }}
          labels={labels}
          pinnedItems={[{ kind: "label", labelId: "l2", labelName: "合同" }]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={vi.fn()}
          onChangeRailWidth={onResize}
          onToggleFooterExpanded={onFooterToggle}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
          onReorderLabels={onReorderLabels}
        />
      </I18nProvider>,
    );

    const filterInput = screen.getByPlaceholderText("过滤文件夹...");
    fireEvent.change(filterInput, { target: { value: "Folder11" } });
    expect(screen.getByRole("button", { name: /Folder11/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Folder2$/ })).toBeNull();

    // Pinned section rendered.
    expect(screen.getByText("收藏")).toBeTruthy();

    // Resizer responds to keyboard arrows.
    const resizer = screen.getByRole("separator", { name: "调整侧栏宽度" });
    fireEvent.keyDown(resizer, { key: "ArrowRight" });
    expect(onResize).toHaveBeenCalledWith(256);

    // Compact footer toggle expands tool rows.
    fireEvent.click(screen.getByRole("button", { name: "展开底部工具菜单" }));
    expect(onFooterToggle).toHaveBeenCalledTimes(1);

    // Collapsed 52px rail keeps sort menu, filter input, and resizer excluded.
    cleanup();
    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed
          specialView={null}
          activeFolderId="f_in"
          accounts={[ACCOUNT]}
          foldersByAccount={{ acc1: manyFolders }}
          labels={labels}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={vi.fn()}
          onChangeRailWidth={onResize}
          onChangeFolderSortMode={vi.fn()}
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
    expect(screen.queryByPlaceholderText("过滤文件夹...")).toBeNull();
    expect(screen.queryByRole("button", { name: /排序/ })).toBeNull();
    expect(screen.queryByRole("separator", { name: "调整侧栏宽度" })).toBeNull();
  });

  it("supports pinning quick views, hides hidden pinned folders, reorders labels, and guards resizer", () => {
    const onTogglePinItem = vi.fn();
    const onReorderLabels = vi.fn();
    const onResize = vi.fn();
    const labels = [
      { id: "l1", name: "财务", color: "#d97706", total_count: 2, unread_count: 1 },
      { id: "l2", name: "合同", color: "#16a34a", total_count: 3, unread_count: 0 },
    ];
    const folders = [
      mkFolder("f_in", "inbox", "收件箱", 1),
      mkFolder("f_hidden", "custom", "归档旧", 0),
    ];

    render(
      <I18nProvider locale="zh-CN">
        <Sidebar
          railCollapsed={false}
          railWidth={240}
          specialView={null}
          activeFolderId="f_in"
          accounts={[ACCOUNT]}
          foldersByAccount={{ acc1: folders }}
          hiddenFolderIds={{ acc1: ["f_hidden"] }}
          labels={labels}
          pinnedItems={[
            { kind: "view", id: "has_attachment" },
            { kind: "folder", accountId: "acc1", folderId: "f_hidden" },
          ]}
          shortcutScheme="default"
          strokeW={1.65}
          draggingPayload={null}
          onToggleCollapse={vi.fn()}
          onChangeRailWidth={onResize}
          onSelectSpecialView={vi.fn()}
          onSelectFolder={vi.fn()}
          onJumpToLabel={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onOpenSettings={vi.fn()}
          onOpenFolderContextMenu={vi.fn()}
          onRequestCreateFolder={vi.fn()}
          onDropMessagesToFolder={vi.fn()}
          onReorderLabels={onReorderLabels}
          onTogglePinItem={onTogglePinItem}
        />
      </I18nProvider>,
    );

    // Hidden pinned folder must not appear in sidebar even under Pinned.
    expect(screen.queryByRole("button", { name: /归档旧/ })).toBeNull();

    // Right-click quick view -> pin Today.
    fireEvent.contextMenu(screen.getByRole("button", { name: "今日邮件" }), { clientX: 20, clientY: 20 });
    fireEvent.click(screen.getByRole("menuitem", { name: "置顶到收藏" }));
    expect(onTogglePinItem).toHaveBeenCalledWith({ kind: "view", id: "today" });

    // Right-click pinned view inside Pinned -> unpin has_attachment.
    const pinnedButtons = screen.getAllByRole("button", { name: "含附件" });
    fireEvent.contextMenu(pinnedButtons[1], { clientX: 30, clientY: 30 });
    fireEvent.click(screen.getByRole("menuitem", { name: "取消收藏置顶" }));
    expect(onTogglePinItem).toHaveBeenCalledWith({ kind: "view", id: "has_attachment" });

    // Drag label l2 before l1 -> calls onReorderLabels(["l2", "l1"]).
    const financeLbl = screen.getByRole("button", { name: /财务/ });
    const contractLbl = screen.getByRole("button", { name: /合同/ });
    const dt = {
      data: {} as Record<string, string>,
      effectAllowed: "",
      dropEffect: "",
      setData(k: string, v: string) {
        this.data[k] = v;
      },
      getData(k: string) {
        return this.data[k] ?? "";
      },
    };
    Object.defineProperty(financeLbl, "getBoundingClientRect", {
      value: () => ({ top: 0, height: 28, left: 0, right: 200, bottom: 28, width: 200 }),
    });
    fireEvent.dragStart(contractLbl, { dataTransfer: dt });
    const overEvt = createEvent.dragOver(financeLbl, { dataTransfer: dt });
    Object.defineProperty(overEvt, "clientY", { value: 4 });
    fireEvent(financeLbl, overEvt);
    const dropEvt = createEvent.drop(financeLbl, { dataTransfer: dt });
    Object.defineProperty(dropEvt, "clientY", { value: 4 });
    fireEvent(financeLbl, dropEvt);
    expect(onReorderLabels).toHaveBeenCalledWith(["l2", "l1"]);

    // Right-click on resizer does not initiate drag; blur cleans up left-click drag.
    const resizer = screen.getByRole("separator", { name: "调整侧栏宽度" });
    fireEvent.mouseDown(resizer, { button: 2, clientX: 240 });
    fireEvent.mouseMove(window, { clientX: 300 });
    expect(onResize).not.toHaveBeenCalled();

    fireEvent.mouseDown(resizer, { button: 0, clientX: 240 });
    fireEvent.mouseMove(window, { clientX: 280 });
    expect(onResize).toHaveBeenCalledWith(280);
    onResize.mockClear();
    fireEvent.blur(window);
    fireEvent.mouseMove(window, { clientX: 320 });
    expect(onResize).not.toHaveBeenCalled();
  });
});

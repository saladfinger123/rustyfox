import type { Account, Folder, FolderRole, LabelWithCounts, MessageHeader } from "../types";
import type { FolderNameModalState } from "./WorkspaceModals";

export interface TabContextMenuState {
  tabId: string;
  x: number;
  y: number;
}

export interface MailContextMenuState {
  msg: MessageHeader;
  x: number;
  y: number;
  threadIds?: string[];
}

export interface FolderContextMenuState {
  account: Account;
  folder: Folder;
  x: number;
  y: number;
}

export interface WorkspaceContextMenusProps {
  tabContextMenu: TabContextMenuState | null;
  mailContextMenu: MailContextMenuState | null;
  folderContextMenu: FolderContextMenuState | null;
  labels: LabelWithCounts[];
  labelsByMsg: Record<string, { id: string; name: string; color: string }[]>;
  activeFolderRole?: FolderRole;
  onDismissTabMenu: () => void;
  onDismissMailMenu: () => void;
  onDismissFolderMenu: () => void;
  onRequestCloseTab: (tabId: string) => void;
  onCloseOtherTabs: (tabId: string) => void;
  onCloseTabsToRight: (tabId: string) => void;
  onOpenMessageTab: (messageId: string, subject: string) => void;
  onViewRawSource: (target: { id: string; subject: string }) => void;
  onToggleRead: (id: string, read: boolean) => Promise<void>;
  onToggleStar: (id: string, starred: boolean) => Promise<void>;
  onToggleLabel: (ids: string[], labelName: string, attach: boolean) => Promise<void>;
  onMoveRole: (ids: string[], role: "archive" | "trash" | "junk") => Promise<void>;
  onRejectSender: (msg: MessageHeader) => Promise<void>;
  onRequestPermDelete: (target: { ids: string[]; subject: string }) => void;
  onOpenFolderNameModal: (modal: FolderNameModalState) => void;
  onMarkFolderAllRead: (folderId: string) => Promise<void>;
  onRequestDeleteFolder: (folder: Folder) => void;
  onRequestEmptyTrash: (folder: Folder) => void;
}

export function WorkspaceContextMenus({
  tabContextMenu,
  mailContextMenu,
  folderContextMenu,
  labels,
  labelsByMsg,
  activeFolderRole,
  onDismissTabMenu,
  onDismissMailMenu,
  onDismissFolderMenu,
  onRequestCloseTab,
  onCloseOtherTabs,
  onCloseTabsToRight,
  onOpenMessageTab,
  onViewRawSource,
  onToggleRead,
  onToggleStar,
  onToggleLabel,
  onMoveRole,
  onRejectSender,
  onRequestPermDelete,
  onOpenFolderNameModal,
  onMarkFolderAllRead,
  onRequestDeleteFolder,
  onRequestEmptyTrash,
}: WorkspaceContextMenusProps) {
  return (
    <>
      {/* Tab Right-Click Context Menu */}
      {tabContextMenu && (
        <div
          className="rf-popover-menu"
          role="menu"
          style={{ left: tabContextMenu.x, top: tabContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            disabled={tabContextMenu.tabId === "mail"}
            onClick={() => {
              onRequestCloseTab(tabContextMenu.tabId);
              onDismissTabMenu();
            }}
          >
            <span>关闭当前标签</span>
            <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>Ctrl+W</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              onCloseOtherTabs(tabContextMenu.tabId);
              onDismissTabMenu();
            }}
          >
            <span>关闭其他标签</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              onCloseTabsToRight(tabContextMenu.tabId);
              onDismissTabMenu();
            }}
          >
            <span>关闭右侧标签</span>
          </button>
        </div>
      )}

      {/* Mail List Row Right-Click Context Menu */}
      {mailContextMenu && (
        <div
          className="rf-popover-menu"
          role="menu"
          style={{ left: mailContextMenu.x, top: mailContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              onOpenMessageTab(mailContextMenu.msg.id, mailContextMenu.msg.subject);
              onDismissMailMenu();
            }}
          >
            <span>在新标签页中打开</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              onViewRawSource({ id: mailContextMenu.msg.id, subject: mailContextMenu.msg.subject });
              onDismissMailMenu();
            }}
          >
            <span>查看原始源码</span>
            <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>Ctrl+Alt+U</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void onToggleRead(mailContextMenu.msg.id, !mailContextMenu.msg.is_read);
              onDismissMailMenu();
            }}
          >
            <span>{mailContextMenu.msg.is_read ? "标为未读" : "标为已读"}</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void onToggleStar(mailContextMenu.msg.id, !mailContextMenu.msg.is_starred);
              onDismissMailMenu();
            }}
          >
            <span>{mailContextMenu.msg.is_starred ? "取消星标" : "加星标"}</span>
          </button>
          <div className="rf-popover-sep" />
          {labels.slice(0, 5).map((lbl) => {
            const has = (labelsByMsg[mailContextMenu.msg.id] ?? []).some((x) => x.id === lbl.id);
            return (
              <button
                key={lbl.id}
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  void onToggleLabel([mailContextMenu.msg.id], lbl.name, !has);
                  onDismissMailMenu();
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  <span className="rf-label-dot" style={{ background: lbl.color }} />
                  <span>{has ? `移除「${lbl.name}」` : `贴标「${lbl.name}」`}</span>
                </span>
              </button>
            );
          })}
          <div className="rf-popover-sep" />
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const ids = mailContextMenu.threadIds?.length ? mailContextMenu.threadIds : [mailContextMenu.msg.id];
              void onMoveRole(ids, "archive");
              onDismissMailMenu();
            }}
          >
            <span>
              {mailContextMenu.threadIds && mailContextMenu.threadIds.length > 1
                ? `归档整个会话 (${mailContextMenu.threadIds.length})`
                : "归档"}
            </span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const ids = mailContextMenu.threadIds?.length ? mailContextMenu.threadIds : [mailContextMenu.msg.id];
              void onMoveRole(ids, "junk");
              onDismissMailMenu();
            }}
          >
            <span>标为垃圾邮件（移入 Junk）</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const msg = mailContextMenu.msg;
              onDismissMailMenu();
              void onRejectSender(msg);
            }}
          >
            <span>拒收此发件人（建规则并移入垃圾邮件）</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const ids = mailContextMenu.threadIds?.length ? mailContextMenu.threadIds : [mailContextMenu.msg.id];
              void onMoveRole(ids, "trash");
              onDismissMailMenu();
            }}
          >
            <span>
              {mailContextMenu.threadIds && mailContextMenu.threadIds.length > 1
                ? `删除整个会话 (${mailContextMenu.threadIds.length})`
                : "移至已删除"}
            </span>
          </button>
          {activeFolderRole === "trash" && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                onRequestPermDelete({
                  ids: [mailContextMenu.msg.id],
                  subject: mailContextMenu.msg.subject,
                });
                onDismissMailMenu();
              }}
            >
              <span>彻底删除</span>
            </button>
          )}
        </div>
      )}

      {/* Folder Right-Click Context Menu */}
      {folderContextMenu && (
        <div
          className="rf-popover-menu"
          role="menu"
          style={{ left: folderContextMenu.x, top: folderContextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const target = folderContextMenu;
              onDismissFolderMenu();
              onOpenFolderNameModal({
                mode: "create",
                accountId: target.account.id,
                parentFolder: target.folder.role === "custom" ? target.folder : null,
                value: "",
              });
            }}
          >
            <span>
              {folderContextMenu.folder.role === "custom" ? "在此目录下新建子文件夹" : "新建文件夹"}
            </span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const fid = folderContextMenu.folder.id;
              onDismissFolderMenu();
              void onMarkFolderAllRead(fid);
            }}
          >
            <span>全部标为已读</span>
          </button>
          {folderContextMenu.folder.role === "custom" && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const fld = folderContextMenu.folder;
                  const leaf = fld.display_name.split("/").pop() ?? fld.display_name;
                  onDismissFolderMenu();
                  onOpenFolderNameModal({ mode: "rename", folder: fld, value: leaf });
                }}
              >
                <span>重命名文件夹</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const fld = folderContextMenu.folder;
                  onDismissFolderMenu();
                  onRequestDeleteFolder(fld);
                }}
              >
                <span>删除文件夹</span>
              </button>
            </>
          )}
          {folderContextMenu.folder.role === "trash" && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const fld = folderContextMenu.folder;
                  onDismissFolderMenu();
                  onRequestEmptyTrash(fld);
                }}
              >
                <span>清空已删除</span>
              </button>
            </>
          )}
        </div>
      )}
    </>
  );
}

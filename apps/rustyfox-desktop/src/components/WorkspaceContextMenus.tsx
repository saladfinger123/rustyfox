import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type React from "react";
import { useI18n } from "../i18n";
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
  checkedIds?: Set<string>;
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

export function useClampedMenuPosition(
  anchorX: number | undefined,
  anchorY: number | undefined,
  menuRef: React.RefObject<HTMLDivElement | null>,
  onDismiss: () => void,
) {
  const [pos, setPos] = useState<{ left: number; top: number }>({
    left: anchorX ?? 0,
    top: anchorY ?? 0,
  });

  useLayoutEffect(() => {
    if (anchorX === undefined || anchorY === undefined) return;
    const el = menuRef.current;
    if (!el) {
      setPos({ left: anchorX, top: anchorY });
      return;
    }
    const pad = 8;
    const rect = el.getBoundingClientRect();
    const menuWidth = el.offsetWidth || rect.width;
    const menuHeight = el.offsetHeight || rect.height;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    let left = anchorX;
    let top = anchorY;
    if (left + menuWidth > vw - pad) {
      left = Math.max(pad, vw - menuWidth - pad);
    }
    if (top + menuHeight > vh - pad) {
      const flippedTop = anchorY - menuHeight;
      top = flippedTop >= pad ? flippedTop : Math.max(pad, vh - menuHeight - pad);
    }
    setPos({ left: Math.max(pad, left), top: Math.max(pad, top) });
  }, [anchorX, anchorY, menuRef]);

  useEffect(() => {
    if (anchorX === undefined || anchorY === undefined) return;
    const focusTimer = window.setTimeout(() => {
      const firstEnabled = menuRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])");
      firstEnabled?.focus();
    }, 0);
    return () => window.clearTimeout(focusTimer);
  }, [anchorX, anchorY, menuRef]);

  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onDismiss();
      return;
    }
    const items = Array.from(
      menuRef.current?.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]:not([disabled])') ?? [],
    );
    if (items.length === 0) return;
    const curIdx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      items[(curIdx + 1) % items.length].focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[(curIdx - 1 + items.length) % items.length].focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      items[0].focus();
    } else if (e.key === "End") {
      e.preventDefault();
      items[items.length - 1].focus();
    }
  };

  return { pos, handleMenuKeyDown };
}

export function WorkspaceContextMenus({
  tabContextMenu,
  mailContextMenu,
  folderContextMenu,
  checkedIds,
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
  const { t } = useI18n();
  const tabMenuRef = useRef<HTMLDivElement | null>(null);
  const mailMenuRef = useRef<HTMLDivElement | null>(null);
  const folderMenuRef = useRef<HTMLDivElement | null>(null);

  const tabMenuPos = useClampedMenuPosition(tabContextMenu?.x, tabContextMenu?.y, tabMenuRef, onDismissTabMenu);
  const mailMenuPos = useClampedMenuPosition(mailContextMenu?.x, mailContextMenu?.y, mailMenuRef, onDismissMailMenu);
  const folderMenuPos = useClampedMenuPosition(folderContextMenu?.x, folderContextMenu?.y, folderMenuRef, onDismissFolderMenu);

  const mailTargetIds = (() => {
    if (!mailContextMenu) return [];
    if (checkedIds && checkedIds.size > 0 && checkedIds.has(mailContextMenu.msg.id)) {
      return Array.from(checkedIds);
    }
    if (mailContextMenu.threadIds && mailContextMenu.threadIds.length > 0) {
      return mailContextMenu.threadIds;
    }
    return [mailContextMenu.msg.id];
  })();

  return (
    <>
      {/* Tab Right-Click Context Menu */}
      {tabContextMenu && (
        <div
          ref={tabMenuRef}
          className="rf-popover-menu"
          role="menu"
          style={{ left: tabMenuPos.pos.left, top: tabMenuPos.pos.top }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={tabMenuPos.handleMenuKeyDown}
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
            <span>{t("ctx.closeCurrentTab")}</span>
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
            <span>{t("ctx.closeOtherTabs")}</span>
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
            <span>{t("ctx.closeTabsToRight")}</span>
          </button>
        </div>
      )}

      {/* Mail List Row Right-Click Context Menu */}
      {mailContextMenu && (
        <div
          ref={mailMenuRef}
          className="rf-popover-menu"
          role="menu"
          style={{
            left: mailMenuPos.pos.left,
            top: mailMenuPos.pos.top,
            maxHeight: "calc(100vh - 16px)",
            overflowY: "auto",
          }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={mailMenuPos.handleMenuKeyDown}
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
            <span>{t("ctx.openInNewTab")}</span>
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
            <span>{t("ctx.viewRawSource")}</span>
            <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>Ctrl+Alt+U</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const nextRead = !mailContextMenu.msg.is_read;
              void Promise.all(mailTargetIds.map((id) => onToggleRead(id, nextRead)));
              onDismissMailMenu();
            }}
          >
            <span>{mailContextMenu.msg.is_read ? t("ctx.markUnread") : t("ctx.markRead")}</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              const nextStar = !mailContextMenu.msg.is_starred;
              void Promise.all(mailTargetIds.map((id) => onToggleStar(id, nextStar)));
              onDismissMailMenu();
            }}
          >
            <span>{mailContextMenu.msg.is_starred ? t("ctx.unstar") : t("ctx.star")}</span>
          </button>
          {labels.length > 0 && (
            <>
              <div className="rf-popover-sep" />
              <div style={{ maxHeight: 160, overflowY: "auto", display: "flex", flexDirection: "column", gap: 1 }}>
                {labels.map((lbl) => {
                  const has = (labelsByMsg[mailContextMenu.msg.id] ?? []).some((x) => x.id === lbl.id);
                  return (
                    <button
                      key={lbl.id}
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        void onToggleLabel(mailTargetIds, lbl.name, !has);
                        onDismissMailMenu();
                      }}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <span className="rf-label-dot" style={{ background: lbl.color }} />
                        <span>
                          {has
                            ? t("ctx.removeLabel", { name: lbl.name })
                            : t("ctx.addLabel", { name: lbl.name })}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
            </>
          )}
          <div className="rf-popover-sep" />
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void onMoveRole(mailTargetIds, "archive");
              onDismissMailMenu();
            }}
          >
            <span>
              {mailTargetIds.length > 1
                ? t("ctx.archiveThread", { count: mailTargetIds.length })
                : t("ctx.archive")}
            </span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void onMoveRole(mailTargetIds, "junk");
              onDismissMailMenu();
            }}
          >
            <span>{t("ctx.markSpam")}</span>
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
            <span>{t("ctx.rejectSender")}</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="rf-popover-item"
            onClick={() => {
              void onMoveRole(mailTargetIds, "trash");
              onDismissMailMenu();
            }}
          >
            <span>
              {mailTargetIds.length > 1
                ? t("ctx.deleteThread", { count: mailTargetIds.length })
                : t("ctx.moveToTrash")}
            </span>
          </button>
          {activeFolderRole === "trash" && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                onRequestPermDelete({
                  ids: mailTargetIds,
                  subject: mailContextMenu.msg.subject,
                });
                onDismissMailMenu();
              }}
            >
              <span>{t("ctx.permDelete")}</span>
            </button>
          )}
        </div>
      )}

      {/* Folder Right-Click Context Menu */}
      {folderContextMenu && (
        <div
          ref={folderMenuRef}
          className="rf-popover-menu"
          role="menu"
          style={{ left: folderMenuPos.pos.left, top: folderMenuPos.pos.top }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={folderMenuPos.handleMenuKeyDown}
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
              {folderContextMenu.folder.role === "custom" ? t("ctx.newSubfolder") : t("ctx.newFolder")}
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
            <span>{t("ctx.markAllRead")}</span>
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
                <span>{t("ctx.renameFolder")}</span>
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
                <span>{t("ctx.deleteFolder")}</span>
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
                <span>{t("ctx.emptyTrash")}</span>
              </button>
            </>
          )}
        </div>
      )}
    </>
  );
}

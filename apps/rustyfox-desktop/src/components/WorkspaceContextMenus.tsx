import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type React from "react";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { Account, Folder, FolderRole, LabelWithCounts, MessageHeader } from "../types";
import { ACCOUNT_DOT_SWATCHES, LABEL_SWATCHES } from "./Sidebar";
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

export interface LabelContextMenuState {
  label: LabelWithCounts;
  x: number;
  y: number;
}

export interface AccountContextMenuState {
  account: Account;
  x: number;
  y: number;
}

export interface WorkspaceContextMenusProps {
  tabContextMenu: TabContextMenuState | null;
  mailContextMenu: MailContextMenuState | null;
  folderContextMenu: FolderContextMenuState | null;
  labelContextMenu?: LabelContextMenuState | null;
  accountContextMenu?: AccountContextMenuState | null;
  checkedIds?: Set<string>;
  labels: LabelWithCounts[];
  labelsByMsg: Record<string, { id: string; name: string; color: string }[]>;
  activeFolderRole?: FolderRole;
  onDismissTabMenu: () => void;
  onDismissMailMenu: () => void;
  onDismissFolderMenu: () => void;
  onDismissLabelMenu?: () => void;
  onDismissAccountMenu?: () => void;
  onRequestCloseTab: (tabId: string) => void;
  onCloseOtherTabs: (tabId: string) => void;
  onCloseTabsToRight: (tabId: string) => void;
  onOpenMessageTab: (messageId: string, subject: string) => void;
  onReplyMessage?: (mode: "reply" | "reply_all" | "forward", msg: MessageHeader) => void;
  onViewRawSource: (target: { id: string; subject: string }) => void;
  onToggleRead: (id: string, read: boolean) => Promise<void>;
  onToggleStar: (id: string, starred: boolean) => Promise<void>;
  onToggleLabel: (ids: string[], labelName: string, attach: boolean) => Promise<void>;
  onOpenMoveTo?: (ids: string[], msg: MessageHeader) => void;
  onMoveRole: (ids: string[], role: "archive" | "trash" | "junk") => Promise<void>;
  onRejectSender: (msg: MessageHeader) => Promise<void>;
  onRequestUnsubscribe?: (target: { messageId: string; domain: string }) => void;
  onRequestPermDelete: (target: { ids: string[]; subject: string }) => void;
  onOpenFolderNameModal: (modal: FolderNameModalState) => void;
  onMarkFolderAllRead: (folderId: string) => Promise<void>;
  onRequestDeleteFolder: (folder: Folder) => void;
  onRequestEmptyTrash: (folder: Folder) => void;
  folderHasChildren?: boolean;
  isFolderPinned?: boolean;
  onSyncFolder?: (accountId: string, folderId: string, includeSubfolders: boolean) => Promise<void>;
  onOpenFolderInfo?: (folder: Folder) => void;
  onHideFolder?: (account: Account, folder: Folder) => void;
  onTogglePinFolder?: (accountId: string, folderId: string) => void;
  onComposeInAccount?: (accountId: string) => void;
  onExportFolderMbox?: (folder: Folder) => void;
  onImportMboxToAccount?: (account: Account) => void;
  canMoveFolderUp?: boolean;
  canMoveFolderDown?: boolean;
  hasCustomFolderOrder?: boolean;
  onMoveFolderStep?: (accountId: string, folderId: string, delta: -1 | 1) => void;
  onResetFolderOrder?: (accountId: string) => void;
  isLabelPinned?: boolean;
  canMoveLabelUp?: boolean;
  canMoveLabelDown?: boolean;
  hasCustomLabelOrder?: boolean;
  onRequestRenameLabel?: (label: LabelWithCounts) => void;
  onChangeLabelColor?: (label: LabelWithCounts, color: string) => void;
  onTogglePinLabel?: (label: LabelWithCounts) => void;
  onUseLabelInFilter?: (label: LabelWithCounts) => void;
  onMoveLabelStep?: (labelId: string, delta: -1 | 1) => void;
  onResetLabelOrder?: () => void;
  onRequestDeleteLabel?: (label: LabelWithCounts) => void;
  canMoveAccountUp?: boolean;
  canMoveAccountDown?: boolean;
  hasCustomAccountOrder?: boolean;
  currentAccountColor?: string;
  onMoveAccountStep?: (accountId: string, delta: -1 | 1) => void;
  onResetAccountOrder?: () => void;
  onChangeAccountColor?: (accountId: string, color: string | null) => void;
  onSyncAccount?: (accountId: string) => void;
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
    const clamp = () => {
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
    };
    clamp();
    const el = menuRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(clamp);
    ro.observe(el);
    return () => ro.disconnect();
  }, [anchorX, anchorY, menuRef]);

  useEffect(() => {
    if (anchorX === undefined || anchorY === undefined) return;
    const prevFocus = document.activeElement as HTMLElement | null;
    const focusTimer = window.setTimeout(() => {
      const firstEnabled = menuRef.current?.querySelector<HTMLButtonElement>(
        'button[role="menuitem"]:not([disabled]), button:not([disabled])',
      );
      firstEnabled?.focus();
    }, 0);
    return () => {
      window.clearTimeout(focusTimer);
      const active = document.activeElement;
      if (!active || active === document.body || menuRef.current?.contains(active)) {
        prevFocus?.focus();
      }
    };
  }, [anchorX, anchorY, menuRef]);

  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onDismiss();
      return;
    }
    if (e.key === "Tab") {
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
  labelContextMenu = null,
  accountContextMenu = null,
  checkedIds,
  labels,
  labelsByMsg,
  activeFolderRole,
  onDismissTabMenu,
  onDismissMailMenu,
  onDismissFolderMenu,
  onDismissLabelMenu = () => {},
  onDismissAccountMenu = () => {},
  onRequestCloseTab,
  onCloseOtherTabs,
  onCloseTabsToRight,
  onOpenMessageTab,
  onReplyMessage,
  onViewRawSource,
  onToggleRead,
  onToggleStar,
  onToggleLabel,
  onOpenMoveTo,
  onMoveRole,
  onRejectSender,
  onRequestUnsubscribe,
  onRequestPermDelete,
  onOpenFolderNameModal,
  onMarkFolderAllRead,
  onRequestDeleteFolder,
  onRequestEmptyTrash,
  folderHasChildren = false,
  isFolderPinned = false,
  onSyncFolder,
  onOpenFolderInfo,
  onHideFolder,
  onTogglePinFolder,
  onComposeInAccount,
  onExportFolderMbox,
  onImportMboxToAccount,
  canMoveFolderUp = false,
  canMoveFolderDown = false,
  hasCustomFolderOrder = false,
  onMoveFolderStep,
  onResetFolderOrder,
  isLabelPinned = false,
  canMoveLabelUp = false,
  canMoveLabelDown = false,
  hasCustomLabelOrder = false,
  onRequestRenameLabel,
  onChangeLabelColor,
  onTogglePinLabel,
  onUseLabelInFilter,
  onMoveLabelStep,
  onResetLabelOrder,
  onRequestDeleteLabel,
  canMoveAccountUp = false,
  canMoveAccountDown = false,
  hasCustomAccountOrder = false,
  currentAccountColor,
  onMoveAccountStep,
  onResetAccountOrder,
  onChangeAccountColor,
  onSyncAccount,
}: WorkspaceContextMenusProps) {
  const { t } = useI18n();
  const tabMenuRef = useRef<HTMLDivElement | null>(null);
  const mailMenuRef = useRef<HTMLDivElement | null>(null);
  const folderMenuRef = useRef<HTMLDivElement | null>(null);
  const labelMenuRef = useRef<HTMLDivElement | null>(null);
  const accountMenuRef = useRef<HTMLDivElement | null>(null);

  const tabMenuPos = useClampedMenuPosition(tabContextMenu?.x, tabContextMenu?.y, tabMenuRef, onDismissTabMenu);
  const mailMenuPos = useClampedMenuPosition(mailContextMenu?.x, mailContextMenu?.y, mailMenuRef, onDismissMailMenu);
  const folderMenuPos = useClampedMenuPosition(folderContextMenu?.x, folderContextMenu?.y, folderMenuRef, onDismissFolderMenu);
  const labelMenuPos = useClampedMenuPosition(labelContextMenu?.x, labelContextMenu?.y, labelMenuRef, onDismissLabelMenu);
  const accountMenuPos = useClampedMenuPosition(accountContextMenu?.x, accountContextMenu?.y, accountMenuRef, onDismissAccountMenu);
  const [mailUnsubInfo, setMailUnsubInfo] = useState<{ messageId: string; domain: string } | null>(null);

  useEffect(() => {
    if (!mailContextMenu || !onRequestUnsubscribe) {
      setMailUnsubInfo(null);
      return;
    }
    let cancelled = false;
    const mid = mailContextMenu.msg.id;
    setMailUnsubInfo(null);
    void api
      .getMessageUnsubscribeInfo(mid)
      .then((info) => {
        if (!cancelled && info) {
          setMailUnsubInfo({ messageId: mid, domain: info.domain });
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [mailContextMenu, onRequestUnsubscribe]);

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
          {onReplyMessage && (
            <>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  onReplyMessage("reply", mailContextMenu.msg);
                  onDismissMailMenu();
                }}
              >
                <span>{t("ctx.reply")}</span>
                <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>R</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  onReplyMessage("reply_all", mailContextMenu.msg);
                  onDismissMailMenu();
                }}
              >
                <span>{t("ctx.replyAll")}</span>
                <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>A</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  onReplyMessage("forward", mailContextMenu.msg);
                  onDismissMailMenu();
                }}
              >
                <span>{t("ctx.forward")}</span>
                <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>F</span>
              </button>
              <div className="rf-popover-sep" />
            </>
          )}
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
          {onOpenMoveTo && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const msg = mailContextMenu.msg;
                const ids = [...mailTargetIds];
                onDismissMailMenu();
                onOpenMoveTo(ids, msg);
              }}
            >
              <span>{t("ctx.moveToFolder")}</span>
              <span className="mono" style={{ fontSize: 10, color: "var(--ink-tertiary)" }}>V</span>
            </button>
          )}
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
          {mailUnsubInfo && mailUnsubInfo.messageId === mailContextMenu.msg.id && onRequestUnsubscribe && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const target = mailUnsubInfo;
                onDismissMailMenu();
                onRequestUnsubscribe(target);
              }}
            >
              <span>{t("ctx.unsubscribe")}</span>
            </button>
          )}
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
          style={{
            left: folderMenuPos.pos.left,
            top: folderMenuPos.pos.top,
            maxHeight: "calc(100vh - 16px)",
            overflowY: "auto",
          }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={folderMenuPos.handleMenuKeyDown}
        >
          {onComposeInAccount && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const aid = folderContextMenu.account.id;
                onDismissFolderMenu();
                onComposeInAccount(aid);
              }}
            >
              <span>{t("ctx.composeInAccount")}</span>
            </button>
          )}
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
          {folderContextMenu.account.kind === "imap" && onSyncFolder && (
            <>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                onClick={() => {
                  const target = folderContextMenu;
                  onDismissFolderMenu();
                  void onSyncFolder(target.account.id, target.folder.id, false);
                }}
              >
                <span>{t("ctx.syncThisFolder")}</span>
              </button>
              {folderHasChildren && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const target = folderContextMenu;
                    onDismissFolderMenu();
                    void onSyncFolder(target.account.id, target.folder.id, true);
                  }}
                >
                  <span>{t("ctx.syncFolderWithSubs")}</span>
                </button>
              )}
            </>
          )}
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
          {(onTogglePinFolder || onHideFolder || onOpenFolderInfo) && <div className="rf-popover-sep" />}
          {onTogglePinFolder && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const target = folderContextMenu;
                onDismissFolderMenu();
                onTogglePinFolder(target.account.id, target.folder.id);
              }}
            >
              <span>{isFolderPinned ? t("ctx.unpinFromFavorites") : t("ctx.pinToFavorites")}</span>
            </button>
          )}
          {onHideFolder && folderContextMenu.folder.role !== "inbox" && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const target = folderContextMenu;
                onDismissFolderMenu();
                onHideFolder(target.account, target.folder);
              }}
            >
              <span>{t("ctx.hideFolder")}</span>
            </button>
          )}
          {onOpenFolderInfo && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const fld = folderContextMenu.folder;
                onDismissFolderMenu();
                onOpenFolderInfo(fld);
              }}
            >
              <span>{t("ctx.folderInfo")}</span>
            </button>
          )}
          {(onExportFolderMbox || onImportMboxToAccount) && (
            <>
              <div className="rf-popover-sep" />
              {onExportFolderMbox && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const fld = folderContextMenu.folder;
                    onDismissFolderMenu();
                    onExportFolderMbox(fld);
                  }}
                >
                  <span>{t("ctx.exportFolderMbox")}</span>
                </button>
              )}
              {onImportMboxToAccount && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const acct = folderContextMenu.account;
                    onDismissFolderMenu();
                    onImportMboxToAccount(acct);
                  }}
                >
                  <span>{t("ctx.importMboxToAccount")}</span>
                </button>
              )}
            </>
          )}
          {onMoveFolderStep && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                disabled={!canMoveFolderUp}
                onClick={() => {
                  const target = folderContextMenu;
                  onDismissFolderMenu();
                  onMoveFolderStep(target.account.id, target.folder.id, -1);
                }}
              >
                <span>{t("ctx.moveFolderUp")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                disabled={!canMoveFolderDown}
                onClick={() => {
                  const target = folderContextMenu;
                  onDismissFolderMenu();
                  onMoveFolderStep(target.account.id, target.folder.id, 1);
                }}
              >
                <span>{t("ctx.moveFolderDown")}</span>
              </button>
              {hasCustomFolderOrder && onResetFolderOrder && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    const aid = folderContextMenu.account.id;
                    onDismissFolderMenu();
                    onResetFolderOrder(aid);
                  }}
                >
                  <span>{t("ctx.resetFolderOrder")}</span>
                </button>
              )}
            </>
          )}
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

      {/* Label Right-Click Context Menu */}
      {labelContextMenu && (
        <div
          ref={labelMenuRef}
          className="rf-popover-menu"
          role="menu"
          style={{ left: labelMenuPos.pos.left, top: labelMenuPos.pos.top }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={labelMenuPos.handleMenuKeyDown}
        >
          {onRequestRenameLabel && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const lbl = labelContextMenu.label;
                onDismissLabelMenu();
                onRequestRenameLabel(lbl);
              }}
            >
              <span>{t("ctx.renameLabel")}</span>
            </button>
          )}
          {onChangeLabelColor && (
            <div style={{ padding: "4px 2px" }}>
              <div style={{ fontSize: 10.5, color: "var(--ink-tertiary)", padding: "0 8px 2px" }}>
                {t("ctx.changeLabelColor")}
              </div>
              <div className="rf-swatch-row">
                {LABEL_SWATCHES.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    aria-label={`${t("ctx.changeLabelColor")} ${hex}`}
                    className={`rf-swatch-btn${labelContextMenu.label.color.toLowerCase() === hex.toLowerCase() ? " active" : ""}`}
                    style={{ background: hex, borderColor: "transparent" }}
                    onClick={() => {
                      const lbl = labelContextMenu.label;
                      onDismissLabelMenu();
                      onChangeLabelColor(lbl, hex);
                    }}
                  />
                ))}
              </div>
            </div>
          )}
          {onTogglePinLabel && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const lbl = labelContextMenu.label;
                onDismissLabelMenu();
                onTogglePinLabel(lbl);
              }}
            >
              <span>{isLabelPinned ? t("ctx.unpinFromFavorites") : t("ctx.pinToFavorites")}</span>
            </button>
          )}
          {onUseLabelInFilter && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const lbl = labelContextMenu.label;
                onDismissLabelMenu();
                onUseLabelInFilter(lbl);
              }}
            >
              <span>{t("ctx.createFilterForLabel")}</span>
            </button>
          )}
          {onMoveLabelStep && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                disabled={!canMoveLabelUp}
                onClick={() => {
                  const id = labelContextMenu.label.id;
                  onDismissLabelMenu();
                  onMoveLabelStep(id, -1);
                }}
              >
                <span>{t("ctx.moveLabelUp")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                disabled={!canMoveLabelDown}
                onClick={() => {
                  const id = labelContextMenu.label.id;
                  onDismissLabelMenu();
                  onMoveLabelStep(id, 1);
                }}
              >
                <span>{t("ctx.moveLabelDown")}</span>
              </button>
              {hasCustomLabelOrder && onResetLabelOrder && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    onDismissLabelMenu();
                    onResetLabelOrder();
                  }}
                >
                  <span>{t("ctx.resetLabelOrder")}</span>
                </button>
              )}
            </>
          )}
          {onRequestDeleteLabel && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                style={{ color: "var(--status-danger)" }}
                onClick={() => {
                  const lbl = labelContextMenu.label;
                  onDismissLabelMenu();
                  onRequestDeleteLabel(lbl);
                }}
              >
                <span>{t("ctx.deleteLabel")}</span>
              </button>
            </>
          )}
        </div>
      )}

      {/* Account Header Right-Click Context Menu */}
      {accountContextMenu && (
        <div
          ref={accountMenuRef}
          className="rf-popover-menu"
          role="menu"
          style={{ left: accountMenuPos.pos.left, top: accountMenuPos.pos.top }}
          onClick={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onKeyDown={accountMenuPos.handleMenuKeyDown}
        >
          {accountContextMenu.account.kind === "imap" && onSyncAccount && (
            <button
              type="button"
              role="menuitem"
              className="rf-popover-item"
              onClick={() => {
                const id = accountContextMenu.account.id;
                onDismissAccountMenu();
                onSyncAccount(id);
              }}
            >
              <span>{t("ctx.syncAccountNow")}</span>
            </button>
          )}
          {onChangeAccountColor && (
            <div style={{ padding: "4px 2px" }}>
              <div style={{ fontSize: 10.5, color: "var(--ink-tertiary)", padding: "0 8px 2px" }}>
                {t("ctx.accountColorDot")}
              </div>
              <div className="rf-swatch-row">
                <button
                  type="button"
                  aria-label={t("ctx.clearAccountColor")}
                  title={t("ctx.clearAccountColor")}
                  className={`rf-swatch-btn${!currentAccountColor ? " active" : ""}`}
                  style={{ fontSize: 9, color: "var(--ink-tertiary)" }}
                  onClick={() => {
                    const id = accountContextMenu.account.id;
                    onDismissAccountMenu();
                    onChangeAccountColor(id, null);
                  }}
                >
                  ×
                </button>
                {ACCOUNT_DOT_SWATCHES.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    aria-label={`${t("ctx.accountColorDot")} ${hex}`}
                    className={`rf-swatch-btn${currentAccountColor?.toLowerCase() === hex.toLowerCase() ? " active" : ""}`}
                    style={{ background: hex, borderColor: "transparent" }}
                    onClick={() => {
                      const id = accountContextMenu.account.id;
                      onDismissAccountMenu();
                      onChangeAccountColor(id, hex);
                    }}
                  />
                ))}
              </div>
            </div>
          )}
          {onMoveAccountStep && (
            <>
              <div className="rf-popover-sep" />
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                disabled={!canMoveAccountUp}
                onClick={() => {
                  const id = accountContextMenu.account.id;
                  onDismissAccountMenu();
                  onMoveAccountStep(id, -1);
                }}
              >
                <span>{t("ctx.moveAccountUp")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="rf-popover-item"
                disabled={!canMoveAccountDown}
                onClick={() => {
                  const id = accountContextMenu.account.id;
                  onDismissAccountMenu();
                  onMoveAccountStep(id, 1);
                }}
              >
                <span>{t("ctx.moveAccountDown")}</span>
              </button>
              {hasCustomAccountOrder && onResetAccountOrder && (
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    onDismissAccountMenu();
                    onResetAccountOrder();
                  }}
                >
                  <span>{t("ctx.resetAccountOrder")}</span>
                </button>
              )}
            </>
          )}
        </div>
      )}
    </>
  );
}

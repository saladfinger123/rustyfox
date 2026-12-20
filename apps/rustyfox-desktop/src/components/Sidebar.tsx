import { useState } from "react";
import {
  Archive,
  ChevronLeft,
  ChevronRight,
  FileText,
  Filter,
  Folder as FolderIcon,
  FolderInput,
  Inbox,
  Mail,
  MailOpen,
  Paperclip,
  Plus,
  Send,
  Settings,
  Star,
  Trash2,
  Users,
} from "lucide-react";
import type {
  Account,
  DragMessagesPayload,
  Folder,
  LabelWithCounts,
  SettingsSection,
  ShortcutScheme,
} from "../types";
import { SCHEME_LABELS } from "../utils/mail";

interface SidebarProps {
  railCollapsed: boolean;
  specialView: string | null;
  activeFolderId: string | null;
  settingsActive?: boolean;
  accounts: Account[];
  foldersByAccount: Record<string, Folder[]>;
  labels: LabelWithCounts[];
  shortcutScheme: ShortcutScheme;
  strokeW: number;
  draggingPayload: DragMessagesPayload | null;
  onToggleCollapse: () => void;
  onSelectSpecialView: (view: "all" | "unread" | "starred") => void;
  onSelectFolder: (accountId: string, folderId: string) => void;
  onJumpToLabel: (labelName: string) => void;
  onOpenSingletonTab: (
    kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments",
    section?: "accounts" | "archive",
  ) => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onOpenFolderContextMenu: (account: Account, folder: Folder, x: number, y: number) => void;
  onRequestCreateFolder: (accountId: string, parentFolder?: Folder | null) => void;
  onDropMessagesToFolder: (ids: string[], targetFolderId: string) => void;
}

function roleIcon(role: Folder["role"], strokeW: number) {
  switch (role) {
    case "inbox":
      return <Inbox size={15} strokeWidth={strokeW} />;
    case "sent":
      return <Send size={15} strokeWidth={strokeW} />;
    case "drafts":
      return <FileText size={15} strokeWidth={strokeW} />;
    case "archive":
      return <Archive size={15} strokeWidth={strokeW} />;
    case "trash":
      return <Trash2 size={15} strokeWidth={strokeW} />;
    default:
      return <FolderIcon size={15} strokeWidth={strokeW} />;
  }
}

export function Sidebar({
  railCollapsed,
  specialView,
  activeFolderId,
  settingsActive = false,
  accounts,
  foldersByAccount,
  labels,
  shortcutScheme,
  strokeW,
  draggingPayload,
  onToggleCollapse,
  onSelectSpecialView,
  onSelectFolder,
  onJumpToLabel,
  onOpenSingletonTab,
  onOpenSettings,
  onOpenFolderContextMenu,
  onRequestCreateFolder,
  onDropMessagesToFolder,
}: SidebarProps) {
  const [dropFolderId, setDropFolderId] = useState<string | null>(null);
  return (
    <aside className={`rf-rail${railCollapsed ? " collapsed" : ""}`} aria-label="账户与文件夹导航">
      <div>
        <div className="rf-rail-section-title" style={{ paddingTop: 2 }}>
          {!railCollapsed && <span>视图</span>}
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            onClick={onToggleCollapse}
            aria-label={railCollapsed ? "展开侧栏" : "折叠侧栏"}
            title={railCollapsed ? "展开侧栏" : "折叠侧栏"}
          >
            {railCollapsed ? <ChevronRight size={13} /> : <ChevronLeft size={13} />}
          </button>
        </div>

        <button
          type="button"
          className={`rf-nav-item${specialView === "all" ? " active" : ""}`}
          aria-current={specialView === "all" ? "page" : undefined}
          onClick={() => onSelectSpecialView("all")}
          title="全部邮件"
        >
          <span className="rf-nav-left">
            <Mail size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">全部邮件</span>}
          </span>
        </button>
        <button
          type="button"
          className={`rf-nav-item${specialView === "unread" ? " active" : ""}`}
          aria-current={specialView === "unread" ? "page" : undefined}
          onClick={() => onSelectSpecialView("unread")}
          title="未读邮件"
        >
          <span className="rf-nav-left">
            <MailOpen size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">未读邮件</span>}
          </span>
        </button>
        <button
          type="button"
          className={`rf-nav-item${specialView === "starred" ? " active" : ""}`}
          aria-current={specialView === "starred" ? "page" : undefined}
          onClick={() => onSelectSpecialView("starred")}
          title="星标邮件"
        >
          <span className="rf-nav-left">
            <Star size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">星标邮件</span>}
          </span>
        </button>

        {/* Accounts + Folders */}
        {accounts.map((acct) => {
          const folders = foldersByAccount[acct.id] ?? [];
          return (
            <div key={acct.id} style={{ marginTop: 6 }}>
              {!railCollapsed && (
                <div className="rf-rail-section-title">
                  <span className="rf-nav-label" title={acct.email}>
                    {acct.kind === "local_archive" ? acct.display_name : acct.email}
                  </span>
                  <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                    <span className="rf-badge-tag">
                      {acct.kind === "local_archive" ? "归档" : "IMAP"}
                    </span>
                    <button
                      type="button"
                      className="rf-icon-btn"
                      style={{ width: 20, height: 20 }}
                      onClick={() => onRequestCreateFolder(acct.id, null)}
                      aria-label={`在 ${acct.display_name} 新建文件夹`}
                      title="新建文件夹"
                    >
                      <Plus size={12} />
                    </button>
                  </div>
                </div>
              )}
              {folders.map((fld) => {
                const isCurrent = !specialView && activeFolderId === fld.id;
                const canDrop = Boolean(
                  draggingPayload &&
                    draggingPayload.accountId === acct.id &&
                    draggingPayload.folderId !== fld.id &&
                    fld.role !== "drafts",
                );
                const isDropTarget = canDrop && dropFolderId === fld.id;
                return (
                  <button
                    key={fld.id}
                    type="button"
                    className={`rf-nav-item${isCurrent ? " active" : ""}${isDropTarget ? " drop-target" : ""}`}
                    aria-current={isCurrent ? "page" : undefined}
                    onClick={() => onSelectFolder(acct.id, fld.id)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      onOpenFolderContextMenu(acct, fld, e.clientX, e.clientY);
                    }}
                    onDragOver={(e) => {
                      if (!canDrop) return;
                      e.preventDefault();
                      e.dataTransfer.dropEffect = "move";
                      if (dropFolderId !== fld.id) setDropFolderId(fld.id);
                    }}
                    onDragLeave={(e) => {
                      if (!e.currentTarget.contains(e.relatedTarget as Node | null) && dropFolderId === fld.id) {
                        setDropFolderId(null);
                      }
                    }}
                    onDrop={(e) => {
                      if (!canDrop || !draggingPayload) return;
                      e.preventDefault();
                      setDropFolderId(null);
                      onDropMessagesToFolder(draggingPayload.ids, fld.id);
                    }}
                    title={`${acct.display_name} / ${fld.display_name}`}
                  >
                    <span className="rf-nav-left">
                      {roleIcon(fld.role, strokeW)}
                      {!railCollapsed && <span className="rf-nav-label">{fld.display_name}</span>}
                    </span>
                    {!railCollapsed && fld.unread_count > 0 && (
                      <span className="rf-badge-count">{fld.unread_count}</span>
                    )}
                  </button>
                );
              })}
            </div>
          );
        })}

        {/* Colored Labels Group */}
        <div style={{ marginTop: 8 }}>
          <div className="rf-rail-section-title">
            {!railCollapsed && <span>标签</span>}
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 22, height: 22 }}
              onClick={() => onOpenSingletonTab("filters_labels")}
              aria-label="管理标签与邮件过滤器"
              title="管理标签与邮件过滤器"
            >
              <Plus size={12} />
            </button>
          </div>
          {labels.map((lbl) => (
            <button
              key={lbl.id}
              type="button"
              className={`rf-nav-item${specialView === `label:${lbl.name}` ? " active" : ""}`}
              aria-current={specialView === `label:${lbl.name}` ? "page" : undefined}
              onClick={() => onJumpToLabel(lbl.name)}
              title={`${lbl.name} (${lbl.total_count} 封)`}
            >
              <span className="rf-nav-left">
                <span className="rf-label-dot" style={{ background: lbl.color }} />
                {!railCollapsed && <span className="rf-nav-label">{lbl.name}</span>}
              </span>
              {!railCollapsed && lbl.total_count > 0 && (
                <span className="rf-badge-count">
                  {lbl.unread_count > 0 ? `${lbl.unread_count}/${lbl.total_count}` : lbl.total_count}
                </span>
              )}
            </button>
          ))}
        </div>
      </div>

      <div className="rf-rail-footer">
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("attachments")}
          title="附件管理中心（按类型浏览、预览与另存历史附件）"
        >
          <span className="rf-nav-left">
            <Paperclip size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">附件中心</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("contacts")}
          title="通讯录与历史联系人"
        >
          <span className="rf-nav-left">
            <Users size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">通讯录</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("filters_labels")}
          title="过滤器与标签管理"
        >
          <span className="rf-nav-left">
            <Filter size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">过滤器与标签</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("accounts_archive", "accounts")}
          title="添加与管理邮箱账户"
        >
          <span className="rf-nav-left">
            <Plus size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">账户管理</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("accounts_archive", "archive")}
          title="导入本地归档与备份"
        >
          <span className="rf-nav-left">
            <FolderInput size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">导入与本地归档</span>}
          </span>
        </button>
        <button
          type="button"
          className={`rf-nav-item${settingsActive ? " active" : ""}`}
          onClick={() => onOpenSettings()}
          title="软件设置 (Ctrl+,)"
        >
          <span className="rf-nav-left">
            <Settings size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">软件设置</span>}
          </span>
        </button>
        {!railCollapsed && (
          <div className="rf-rail-meta">
            <div>RustyFox 桌面邮件</div>
            <div>快捷键：{SCHEME_LABELS[shortcutScheme]}</div>
          </div>
        )}
      </div>
    </aside>
  );
}

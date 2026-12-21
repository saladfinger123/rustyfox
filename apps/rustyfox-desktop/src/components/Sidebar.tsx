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
import { localizeFolderName, useI18n } from "../i18n";
import type {
  Account,
  DragMessagesPayload,
  Folder,
  LabelWithCounts,
  SettingsSection,
  ShortcutScheme,
} from "../types";
import { getSchemeLabel } from "../utils/mail";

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
  const { lang, t } = useI18n();
  return (
    <aside className={`rf-rail${railCollapsed ? " collapsed" : ""}`} aria-label={t("sidebar.navAria")}>
      <div>
        <div className="rf-rail-section-title" style={{ paddingTop: 2 }}>
          {!railCollapsed && <span>{t("sidebar.viewsHeading")}</span>}
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            onClick={onToggleCollapse}
            aria-label={railCollapsed ? t("sidebar.expandAria") : t("sidebar.collapseAria")}
            title={railCollapsed ? t("sidebar.expandAria") : t("sidebar.collapseAria")}
          >
            {railCollapsed ? <ChevronRight size={13} /> : <ChevronLeft size={13} />}
          </button>
        </div>

        <button
          type="button"
          className={`rf-nav-item${specialView === "all" ? " active" : ""}`}
          aria-current={specialView === "all" ? "page" : undefined}
          onClick={() => onSelectSpecialView("all")}
          title={t("sidebar.allMail")}
        >
          <span className="rf-nav-left">
            <Mail size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.allMail")}</span>}
          </span>
        </button>
        <button
          type="button"
          className={`rf-nav-item${specialView === "unread" ? " active" : ""}`}
          aria-current={specialView === "unread" ? "page" : undefined}
          onClick={() => onSelectSpecialView("unread")}
          title={t("sidebar.unreadMail")}
        >
          <span className="rf-nav-left">
            <MailOpen size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.unreadMail")}</span>}
          </span>
        </button>
        <button
          type="button"
          className={`rf-nav-item${specialView === "starred" ? " active" : ""}`}
          aria-current={specialView === "starred" ? "page" : undefined}
          onClick={() => onSelectSpecialView("starred")}
          title={t("sidebar.starredMail")}
        >
          <span className="rf-nav-left">
            <Star size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.starredMail")}</span>}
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
                      {acct.kind === "local_archive" ? t("sidebar.archiveBadge") : "IMAP"}
                    </span>
                    <button
                      type="button"
                      className="rf-icon-btn"
                      style={{ width: 20, height: 20 }}
                      onClick={() => onRequestCreateFolder(acct.id, null)}
                      aria-label={t("sidebar.newFolderAria", { account: acct.display_name })}
                      title={t("sidebar.newFolderTitle")}
                    >
                      <Plus size={12} />
                    </button>
                  </div>
                </div>
              )}
              {folders.map((fld) => {
                const isCurrent = !specialView && activeFolderId === fld.id;
                const folderDisplay = localizeFolderName(fld.role, fld.display_name, lang);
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
                    title={`${acct.display_name} / ${folderDisplay}`}
                  >
                    <span className="rf-nav-left">
                      {roleIcon(fld.role, strokeW)}
                      {!railCollapsed && <span className="rf-nav-label">{folderDisplay}</span>}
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
            {!railCollapsed && <span>{t("sidebar.labelsHeading")}</span>}
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 22, height: 22 }}
              onClick={() => onOpenSingletonTab("filters_labels")}
              aria-label={t("sidebar.manageLabelsTitle")}
              title={t("sidebar.manageLabelsTitle")}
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
              title={t("sidebar.labelCountTitle", { name: lbl.name, count: lbl.total_count })}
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
          title={t("sidebar.attachmentsTip")}
        >
          <span className="rf-nav-left">
            <Paperclip size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.attachments")}</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("contacts")}
          title={t("sidebar.contactsTip")}
        >
          <span className="rf-nav-left">
            <Users size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.contacts")}</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("filters_labels")}
          title={t("sidebar.filtersLabelsTip")}
        >
          <span className="rf-nav-left">
            <Filter size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.filtersLabels")}</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("accounts_archive", "accounts")}
          title={t("sidebar.accountsTip")}
        >
          <span className="rf-nav-left">
            <Plus size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.accounts")}</span>}
          </span>
        </button>
        <button
          type="button"
          className="rf-nav-item"
          onClick={() => onOpenSingletonTab("accounts_archive", "archive")}
          title={t("sidebar.importArchiveTip")}
        >
          <span className="rf-nav-left">
            <FolderInput size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.importArchive")}</span>}
          </span>
        </button>
        <button
          type="button"
          className={`rf-nav-item${settingsActive ? " active" : ""}`}
          onClick={() => onOpenSettings()}
          title={t("sidebar.settingsTip")}
        >
          <span className="rf-nav-left">
            <Settings size={15} strokeWidth={strokeW} />
            {!railCollapsed && <span className="rf-nav-label">{t("sidebar.settings")}</span>}
          </span>
        </button>
        {!railCollapsed && (
          <div className="rf-rail-meta">
            <div>{t("sidebar.footerTitle")}</div>
            <div>{t("sidebar.footerShortcuts", { scheme: getSchemeLabel(shortcutScheme, lang) })}</div>
          </div>
        )}
      </div>
    </aside>
  );
}

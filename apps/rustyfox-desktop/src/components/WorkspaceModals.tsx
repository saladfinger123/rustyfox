import { useState, type MutableRefObject } from "react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import type {
  AccentMode,
  ComposeData,
  DensityMode,
  Folder,
  PaneLayout,
  SettingsSection,
  ShortcutScheme,
  ThemePreference,
  WorkspaceTab,
} from "../types";
import { prepareHtmlForCidSend } from "../utils/signatures";
import { CommandPalette } from "./CommandPalette";
import { ConfirmDialog } from "./ConfirmDialog";
import { RawSourceModal } from "./RawSourceModal";

export type FolderNameModalState =
  | { mode: "create"; accountId: string; parentFolder: Folder | null; value: string }
  | { mode: "rename"; folder: Folder; value: string };

async function saveComposeDataAsDraft(c: ComposeData) {
  await api.saveDraft({
    id: c.draftId ?? null,
    account_id: c.accountId,
    to_addrs: c.to,
    cc_addrs: c.cc,
    bcc_addrs: c.bcc,
    subject: c.subject,
    html_body: prepareHtmlForCidSend(c.htmlBody, c.attachments),
    text_body: c.textBody,
    in_reply_to: c.inReplyTo ?? null,
    attachments: c.attachments.map((att) => ({
      id: att.id,
      filename: att.filename,
      content_type: att.content_type,
      base64: att.draft_attachment_id ? undefined : att.base64,
      source_message_id: att.source_message_id,
      source_part_index: att.source_part_index,
      draft_attachment_id: att.draft_attachment_id,
      content_id: att.content_id,
      is_inline: att.is_inline,
    })),
  });
}

export interface WorkspaceModalsProps {
  folderNameModal: FolderNameModalState | null;
  setFolderNameModal: React.Dispatch<React.SetStateAction<FolderNameModalState | null>>;
  folderDeleteTarget: Folder | null;
  setFolderDeleteTarget: (folder: Folder | null) => void;
  emptyTrashTarget: Folder | null;
  setEmptyTrashTarget: (folder: Folder | null) => void;
  dirtyCloseTabId: string | null;
  setDirtyCloseTabId: (id: string | null) => void;
  windowCloseConfirmOpen: boolean;
  setWindowCloseConfirmOpen: (open: boolean) => void;
  permDeleteTarget: { ids: string[]; subject: string } | null;
  setPermDeleteTarget: (target: { ids: string[]; subject: string } | null) => void;
  rawSourceTarget: { id: string; subject: string } | null;
  setRawSourceTarget: (target: { id: string; subject: string } | null) => void;
  cmdkOpen: boolean;
  setCmdkOpen: (open: boolean) => void;
  tabs: WorkspaceTab[];
  allowWindowCloseRef: MutableRefObject<boolean>;
  themePref: ThemePreference;
  density: DensityMode;
  accent: AccentMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  canViewRawSource: boolean;
  onCreateFolder: (accountId: string, name: string, parentId: string | null) => Promise<unknown>;
  onRenameFolder: (folderId: string, name: string) => Promise<unknown>;
  onDeleteFolder: (folderId: string) => Promise<void>;
  onEmptyTrashFolder: (folderId: string) => Promise<void>;
  onForceCloseTab: (tabId: string) => void;
  onRefreshMessages: () => Promise<void>;
  onDeletePermanently: (ids: string[]) => Promise<void>;
  onCompose: () => void;
  onSync: () => void;
  onViewCurrentRawSource: () => void;
  onCycleTheme: () => void;
  onToggleDensity: () => void;
  onToggleAccent: () => void;
  onToggleLayout: () => void;
  onCycleShortcuts: () => void;
  onOpenMcpTab: () => void;
  onOpenAccountsTab: () => void;
  onOpenArchiveTab: () => void;
  onOpenFiltersTab: () => void;
  onOpenContactsTab: () => void;
  onOpenAttachmentsTab: () => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onRebuildIndex: () => void;
  onCheckUpdate?: () => void;
}

export function WorkspaceModals({
  folderNameModal,
  setFolderNameModal,
  folderDeleteTarget,
  setFolderDeleteTarget,
  emptyTrashTarget,
  setEmptyTrashTarget,
  dirtyCloseTabId,
  setDirtyCloseTabId,
  windowCloseConfirmOpen,
  setWindowCloseConfirmOpen,
  permDeleteTarget,
  setPermDeleteTarget,
  rawSourceTarget,
  setRawSourceTarget,
  cmdkOpen,
  setCmdkOpen,
  tabs,
  allowWindowCloseRef,
  themePref,
  density,
  accent,
  layout,
  shortcutScheme,
  canViewRawSource,
  onCreateFolder,
  onRenameFolder,
  onDeleteFolder,
  onEmptyTrashFolder,
  onForceCloseTab,
  onRefreshMessages,
  onDeletePermanently,
  onCompose,
  onSync,
  onViewCurrentRawSource,
  onCycleTheme,
  onToggleDensity,
  onToggleAccent,
  onToggleLayout,
  onCycleShortcuts,
  onOpenMcpTab,
  onOpenAccountsTab,
  onOpenArchiveTab,
  onOpenFiltersTab,
  onOpenContactsTab,
  onOpenAttachmentsTab,
  onOpenSettings,
  onRebuildIndex,
  onCheckUpdate,
}: WorkspaceModalsProps) {
  const [savingFolderModal, setSavingFolderModal] = useState(false);
  const [deletingFolder, setDeletingFolder] = useState(false);
  const [emptyingTrash, setEmptyingTrash] = useState(false);
  const [savingDirtyTab, setSavingDirtyTab] = useState(false);
  const [savingWindowClose, setSavingWindowClose] = useState(false);
  const [deletingPerm, setDeletingPerm] = useState(false);

  const dirtyTab = tabs.find((t) => t.id === dirtyCloseTabId && t.kind === "compose");

  const submitFolderModal = () => {
    if (!folderNameModal) return;
    const trimmed = folderNameModal.value.trim();
    if (!trimmed || savingFolderModal) return;
    setSavingFolderModal(true);
    const op =
      folderNameModal.mode === "create"
        ? onCreateFolder(
            folderNameModal.accountId,
            trimmed,
            folderNameModal.parentFolder?.id ?? null,
          )
        : onRenameFolder(folderNameModal.folder.id, trimmed);
    void op
      .then(() => setFolderNameModal(null))
      .catch((err) => toast.error(`操作失败：${String(err)}`))
      .finally(() => setSavingFolderModal(false));
  };

  return (
    <>
      {/* Create / Rename Folder Modal */}
      {folderNameModal && (
        <div
          className="rf-modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-labelledby="rf-folder-modal-title"
          onClick={() => !savingFolderModal && setFolderNameModal(null)}
        >
          <div className="rf-modal-box" onClick={(e) => e.stopPropagation()}>
            <strong id="rf-folder-modal-title" style={{ fontSize: 14 }}>
              {folderNameModal.mode === "create"
                ? folderNameModal.parentFolder
                  ? `在「${folderNameModal.parentFolder.display_name}」下新建子文件夹`
                  : "新建文件夹"
                : `重命名文件夹「${folderNameModal.folder.display_name}」`}
            </strong>
            <input
              autoFocus
              className="rf-input"
              aria-label="文件夹名称"
              value={folderNameModal.value}
              disabled={savingFolderModal}
              placeholder="输入文件夹名称（不含 / 或 \\）"
              onChange={(e) =>
                setFolderNameModal((prev) => (prev ? { ...prev, value: e.target.value } : null))
              }
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  if (!savingFolderModal) setFolderNameModal(null);
                } else if (e.key === "Enter") {
                  e.preventDefault();
                  submitFolderModal();
                }
              }}
            />
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={savingFolderModal}
                onClick={() => setFolderNameModal(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={savingFolderModal || !folderNameModal.value.trim()}
                onClick={submitFolderModal}
              >
                {savingFolderModal ? "处理中..." : folderNameModal.mode === "create" ? "创建" : "重命名"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Delete Custom Folder Confirmation */}
      <ConfirmDialog
        open={Boolean(folderDeleteTarget)}
        title="确认删除文件夹？"
        description={
          folderDeleteTarget
            ? `将从本地与服务器删除文件夹「${folderDeleteTarget.display_name}」及其中的全部邮件，删除后不可恢复。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={deletingFolder ? "删除中..." : "确认删除"}
        confirmDanger
        busy={deletingFolder}
        onCancel={() => setFolderDeleteTarget(null)}
        onConfirm={() => {
          if (!folderDeleteTarget) return;
          setDeletingFolder(true);
          void onDeleteFolder(folderDeleteTarget.id)
            .then(() => setFolderDeleteTarget(null))
            .catch((err) => toast.error(`删除文件夹失败：${String(err)}`))
            .finally(() => setDeletingFolder(false));
        }}
      />

      {/* Empty Trash Confirmation */}
      <ConfirmDialog
        open={Boolean(emptyTrashTarget)}
        title="确认清空废纸篓？"
        description={
          emptyTrashTarget
            ? `将永久清空「${emptyTrashTarget.display_name}」中的全部邮件，删除后不可恢复。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={emptyingTrash ? "清空中..." : "清空已删除"}
        confirmDanger
        busy={emptyingTrash}
        onCancel={() => setEmptyTrashTarget(null)}
        onConfirm={() => {
          if (!emptyTrashTarget) return;
          setEmptyingTrash(true);
          void onEmptyTrashFolder(emptyTrashTarget.id)
            .then(() => setEmptyTrashTarget(null))
            .catch((err) => toast.error(`清空废纸篓失败：${String(err)}`))
            .finally(() => setEmptyingTrash(false));
        }}
      />

      {/* Unsaved Compose Tab Close Confirmation */}
      <ConfirmDialog
        open={Boolean(dirtyTab && dirtyTab.kind === "compose")}
        title="草稿尚未保存"
        description={
          dirtyTab && dirtyTab.kind === "compose"
            ? `标签页「${dirtyTab.title}」存在未保存的编辑内容，关闭前是否存入草稿箱？`
            : ""
        }
        cancelLabel="取消"
        secondaryLabel="丢弃并关闭"
        secondaryDanger
        confirmLabel={savingDirtyTab ? "保存中..." : "存草稿并关闭"}
        busy={savingDirtyTab}
        onCancel={() => setDirtyCloseTabId(null)}
        onSecondary={() => {
          if (!dirtyTab) return;
          const id = dirtyTab.id;
          setDirtyCloseTabId(null);
          onForceCloseTab(id);
        }}
        onConfirm={() => {
          if (!dirtyTab || dirtyTab.kind !== "compose") return;
          const id = dirtyTab.id;
          setSavingDirtyTab(true);
          void saveComposeDataAsDraft(dirtyTab.compose)
            .then(() => {
              toast.success("已存入草稿箱");
              setDirtyCloseTabId(null);
              onForceCloseTab(id);
              void onRefreshMessages();
            })
            .catch((err) => {
              toast.error(`保存草稿失败，标签页未关闭：${String(err)}`);
            })
            .finally(() => {
              setSavingDirtyTab(false);
            });
        }}
      />

      {/* Window Close Unsaved Drafts Confirmation */}
      <ConfirmDialog
        open={windowCloseConfirmOpen}
        title="存在未保存的写信标签页"
        description={`当前有 ${tabs.filter((t) => t.kind === "compose" && t.compose.dirty).length} 个写信标签页包含未保存内容，是否在退出前全部存入草稿箱？`}
        cancelLabel="取消"
        secondaryLabel="丢弃全部并退出"
        secondaryDanger
        confirmLabel={savingWindowClose ? "保存中..." : "全部存草稿并退出"}
        busy={savingWindowClose}
        onCancel={() => setWindowCloseConfirmOpen(false)}
        onSecondary={() => {
          allowWindowCloseRef.current = true;
          setWindowCloseConfirmOpen(false);
          if (isTauriRuntime()) void api.quitApp();
        }}
        onConfirm={() => {
          const dirtyCompose = tabs.filter(
            (t): t is Extract<WorkspaceTab, { kind: "compose" }> =>
              t.kind === "compose" && t.compose.dirty,
          );
          setSavingWindowClose(true);
          void (async () => {
            try {
              for (const t of dirtyCompose) {
                await saveComposeDataAsDraft(t.compose);
              }
              allowWindowCloseRef.current = true;
              setWindowCloseConfirmOpen(false);
              if (isTauriRuntime()) await api.quitApp();
            } catch (err) {
              toast.error(`保存草稿失败，已取消退出：${String(err)}`);
            } finally {
              setSavingWindowClose(false);
            }
          })();
        }}
      />

      {/* Permanent Delete Confirmation (Shift+Delete / Trash Context Menu) */}
      <ConfirmDialog
        open={Boolean(permDeleteTarget)}
        title="确认彻底删除邮件？"
        description={
          permDeleteTarget
            ? `此操作将从本地与服务器永久删除「${permDeleteTarget.subject || "(无主题)"}」，删除后不可恢复。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={deletingPerm ? "删除中..." : "彻底删除"}
        confirmDanger
        busy={deletingPerm}
        onCancel={() => setPermDeleteTarget(null)}
        onConfirm={() => {
          if (!permDeleteTarget) return;
          const ids = permDeleteTarget.ids;
          setDeletingPerm(true);
          void onDeletePermanently(ids)
            .then(() => {
              setPermDeleteTarget(null);
            })
            .finally(() => {
              setDeletingPerm(false);
            });
        }}
      />

      {/* Raw Email Source Modal (Ctrl+Alt+U) */}
      <RawSourceModal
        open={Boolean(rawSourceTarget)}
        messageId={rawSourceTarget?.id ?? null}
        subject={rawSourceTarget?.subject ?? ""}
        onClose={() => setRawSourceTarget(null)}
      />

      {/* Command Palette (Ctrl+K) */}
      <CommandPalette
        open={cmdkOpen}
        onClose={() => setCmdkOpen(false)}
        themePref={themePref}
        density={density}
        accent={accent}
        layout={layout}
        shortcutScheme={shortcutScheme}
        canViewRawSource={canViewRawSource}
        onCompose={onCompose}
        onSync={onSync}
        onViewRawSource={onViewCurrentRawSource}
        onCycleTheme={onCycleTheme}
        onToggleDensity={onToggleDensity}
        onToggleAccent={onToggleAccent}
        onToggleLayout={onToggleLayout}
        onCycleShortcuts={onCycleShortcuts}
        onOpenMcpTab={onOpenMcpTab}
        onOpenAccountsTab={onOpenAccountsTab}
        onOpenArchiveTab={onOpenArchiveTab}
        onOpenFiltersTab={onOpenFiltersTab}
        onOpenContactsTab={onOpenContactsTab}
        onOpenAttachmentsTab={onOpenAttachmentsTab}
        onOpenSettings={onOpenSettings}
        onRebuildIndex={onRebuildIndex}
        onCheckUpdate={onCheckUpdate}
      />
    </>
  );
}

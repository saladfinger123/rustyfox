import { useEffect, useRef, useState, type MutableRefObject } from "react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import type {
  AccentMode,
  ComposeData,
  DensityMode,
  Folder,
  LanguagePreference,
  PaneLayout,
  SettingsSection,
  ShortcutScheme,
  ThemePreference,
  WorkspaceTab,
} from "../types";
import { localizeFolderName, useI18n } from "../i18n";
import { prepareHtmlForCidSend } from "../utils/signatures";
import { CommandPalette } from "./CommandPalette";
import { ConfirmDialog } from "./ConfirmDialog";
import { RawSourceModal } from "./RawSourceModal";

export type FolderNameModalState =
  | { mode: "create"; accountId: string; parentFolder: Folder | null; value: string }
  | { mode: "rename"; folder: Folder; value: string };

async function saveComposeDataAsDraft(c: ComposeData): Promise<string> {
  const combinedHtml = c.quotedHtml ? `${c.htmlBody}${c.quotedHtml}` : c.htmlBody;
  const saved = await api.saveDraft({
    id: c.draftId ?? null,
    account_id: c.accountId,
    to_addrs: c.to,
    cc_addrs: c.cc,
    bcc_addrs: c.bcc,
    subject: c.subject,
    html_body: prepareHtmlForCidSend(combinedHtml, c.attachments),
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
  return saved.id;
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
  onMarkComposeTabSaved?: (tabId: string, draftId: string) => void;
  allowWindowCloseRef: MutableRefObject<boolean>;
  languagePref?: LanguagePreference;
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
  onCycleLanguage?: () => void;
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
  onMarkComposeTabSaved,
  allowWindowCloseRef,
  languagePref,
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
  onCycleLanguage,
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
  const { t, lang } = useI18n();
  const [savingFolderModal, setSavingFolderModal] = useState(false);
  const [deletingFolder, setDeletingFolder] = useState(false);
  const [emptyingTrash, setEmptyingTrash] = useState(false);
  const [savingDirtyTab, setSavingDirtyTab] = useState(false);
  const [savingWindowClose, setSavingWindowClose] = useState(false);
  const [deletingPerm, setDeletingPerm] = useState(false);
  const folderDialogRef = useRef<HTMLDivElement | null>(null);
  const folderPrevFocusRef = useRef<HTMLElement | null>(null);
  const lastFolderModalRef = useRef<FolderNameModalState | null>(null);
  if (folderNameModal) lastFolderModalRef.current = folderNameModal;
  const folderSnap = folderNameModal ?? lastFolderModalRef.current;
  const folderPresence = useAnimatedPresence(Boolean(folderNameModal));

  useEffect(() => {
    if (!folderNameModal) return;
    folderPrevFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const onWinKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!savingFolderModal) setFolderNameModal(null);
      }
    };
    window.addEventListener("keydown", onWinKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onWinKeyDown, true);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || folderDialogRef.current?.contains(active)) {
        folderPrevFocusRef.current?.focus();
      }
    };
  }, [Boolean(folderNameModal), savingFolderModal, setFolderNameModal]);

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
      .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })))
      .finally(() => setSavingFolderModal(false));
  };

  return (
    <>
      {/* Create / Rename Folder Modal */}
      {folderPresence.mounted && folderSnap && (
        <div
          className="rf-modal-backdrop"
          data-state={folderPresence.state}
          onTransitionEnd={folderPresence.onTransitionEnd}
          onClick={() => !savingFolderModal && setFolderNameModal(null)}
        >
          <div
            ref={folderDialogRef}
            className="rf-modal-box"
            tabIndex={-1}
            data-state={folderPresence.state}
            role="dialog"
            aria-modal="true"
            aria-labelledby="rf-folder-modal-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Tab") {
                const box = folderDialogRef.current;
                if (!box) return;
                const focusables = Array.from(
                  box.querySelectorAll<HTMLElement>(
                    'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])',
                  ),
                );
                if (focusables.length === 0) {
                  e.preventDefault();
                  return;
                }
                const first = focusables[0];
                const last = focusables[focusables.length - 1];
                if (e.shiftKey && document.activeElement === first) {
                  e.preventDefault();
                  last.focus();
                } else if (!e.shiftKey && document.activeElement === last) {
                  e.preventDefault();
                  first.focus();
                }
              }
            }}
          >
            <strong id="rf-folder-modal-title" style={{ fontSize: 14 }}>
              {folderSnap.mode === "create"
                ? folderSnap.parentFolder
                  ? t("modal.createSubfolderTitle", {
                      parent: localizeFolderName(
                        folderSnap.parentFolder.role,
                        folderSnap.parentFolder.display_name,
                        lang,
                      ),
                    })
                  : t("modal.createFolderTitle")
                : t("modal.renameFolderTitle", {
                    name: localizeFolderName(
                      folderSnap.folder.role,
                      folderSnap.folder.display_name,
                      lang,
                    ),
                  })}
            </strong>
            <input
              autoFocus
              className="rf-input"
              aria-label={t("modal.folderNameLabel")}
              value={folderNameModal?.value ?? folderSnap.value}
              disabled={savingFolderModal}
              placeholder={t("modal.folderNamePlaceholder")}
              onChange={(e) =>
                setFolderNameModal((prev) => (prev ? { ...prev, value: e.target.value } : null))
              }
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                if (e.key === "Escape") {
                  e.preventDefault();
                  e.stopPropagation();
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
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={savingFolderModal || !(folderNameModal?.value ?? folderSnap.value).trim()}
                onClick={submitFolderModal}
              >
                {savingFolderModal
                  ? t("common.processing")
                  : folderSnap.mode === "create"
                    ? t("modal.create")
                    : t("modal.rename")}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Delete Custom Folder Confirmation */}
      <ConfirmDialog
        open={Boolean(folderDeleteTarget)}
        title={t("modal.deleteFolderTitle")}
        description={
          folderDeleteTarget
            ? t("modal.deleteFolderDesc", {
                name: localizeFolderName(
                  folderDeleteTarget.role,
                  folderDeleteTarget.display_name,
                  lang,
                ),
              })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={deletingFolder ? t("common.deleting") : t("modal.confirmDelete")}
        confirmDanger
        busy={deletingFolder}
        onCancel={() => setFolderDeleteTarget(null)}
        onConfirm={() => {
          if (!folderDeleteTarget) return;
          setDeletingFolder(true);
          void onDeleteFolder(folderDeleteTarget.id)
            .then(() => setFolderDeleteTarget(null))
            .catch((err) => toast.error(t("modal.deleteFolderFailed", { err: String(err) })))
            .finally(() => setDeletingFolder(false));
        }}
      />

      {/* Empty Trash Confirmation */}
      <ConfirmDialog
        open={Boolean(emptyTrashTarget)}
        title={t("modal.emptyTrashTitle")}
        description={
          emptyTrashTarget
            ? t("modal.emptyTrashDesc", {
                name: localizeFolderName(
                  emptyTrashTarget.role,
                  emptyTrashTarget.display_name,
                  lang,
                ),
              })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={emptyingTrash ? t("modal.emptying") : t("modal.emptyTrashConfirm")}
        confirmDanger
        busy={emptyingTrash}
        onCancel={() => setEmptyTrashTarget(null)}
        onConfirm={() => {
          if (!emptyTrashTarget) return;
          setEmptyingTrash(true);
          void onEmptyTrashFolder(emptyTrashTarget.id)
            .then(() => setEmptyTrashTarget(null))
            .catch((err) => toast.error(t("modal.emptyTrashFailed", { err: String(err) })))
            .finally(() => setEmptyingTrash(false));
        }}
      />

      {/* Unsaved Compose Tab Close Confirmation */}
      <ConfirmDialog
        open={Boolean(dirtyTab && dirtyTab.kind === "compose")}
        title={t("modal.unsavedDraftTitle")}
        description={
          dirtyTab && dirtyTab.kind === "compose"
            ? t("modal.unsavedDraftDesc", { title: dirtyTab.title })
            : ""
        }
        cancelLabel={t("common.cancel")}
        secondaryLabel={t("modal.discardAndClose")}
        secondaryDanger
        confirmLabel={savingDirtyTab ? t("common.saving") : t("modal.saveDraftAndClose")}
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
              toast.success(t("modal.savedToDrafts"));
              setDirtyCloseTabId(null);
              onForceCloseTab(id);
              void onRefreshMessages();
            })
            .catch((err) => {
              toast.error(t("modal.saveDraftTabFailed", { err: String(err) }));
            })
            .finally(() => {
              setSavingDirtyTab(false);
            });
        }}
      />

      {/* Window Close Unsaved Drafts Confirmation */}
      <ConfirmDialog
        open={windowCloseConfirmOpen}
        title={t("modal.unsavedExitTitle")}
        description={t("modal.unsavedExitDesc", {
          count: tabs.filter((t) => t.kind === "compose" && t.compose.dirty).length,
        })}
        cancelLabel={t("common.cancel")}
        secondaryLabel={t("modal.discardAllAndQuit")}
        secondaryDanger
        confirmLabel={savingWindowClose ? t("common.saving") : t("modal.saveAllAndQuit")}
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
              for (const tab of dirtyCompose) {
                const savedId = await saveComposeDataAsDraft(tab.compose);
                onMarkComposeTabSaved?.(tab.id, savedId);
              }
              allowWindowCloseRef.current = true;
              setWindowCloseConfirmOpen(false);
              if (isTauriRuntime()) await api.quitApp();
            } catch (err) {
              toast.error(t("modal.saveDraftQuitFailed", { err: String(err) }));
            } finally {
              setSavingWindowClose(false);
            }
          })();
        }}
      />

      {/* Permanent Delete Confirmation (Shift+Delete / Trash Context Menu) */}
      <ConfirmDialog
        open={Boolean(permDeleteTarget)}
        title={t("modal.permDeleteTitle")}
        description={
          permDeleteTarget
            ? t("modal.permDeleteDesc", {
                subject: permDeleteTarget.subject || t("common.noSubject"),
              })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={deletingPerm ? t("common.deleting") : t("modal.permDeleteConfirm")}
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
        languagePref={languagePref}
        themePref={themePref}
        density={density}
        accent={accent}
        layout={layout}
        shortcutScheme={shortcutScheme}
        canViewRawSource={canViewRawSource}
        onCompose={onCompose}
        onSync={onSync}
        onViewRawSource={onViewCurrentRawSource}
        onCycleLanguage={onCycleLanguage}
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

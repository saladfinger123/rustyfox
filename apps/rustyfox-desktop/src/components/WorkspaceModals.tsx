import { useEffect, useRef, useState, type MutableRefObject } from "react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import type {
  AccentMode,
  Account,
  ComposeData,
  DensityMode,
  Folder,
  FolderStats,
  LabelWithCounts,
  LanguagePreference,
  OutboxMessage,
  PaneLayout,
  SettingsSection,
  ShortcutScheme,
  ThemePreference,
  WorkspaceTab,
} from "../types";
import { formatLocalDateTimeWithWeekday } from "../utils/scheduleTime";
import { localizeFolderName, useI18n } from "../i18n";
import { formatSize } from "../utils/mail";
import { prepareHtmlForCidSend } from "../utils/signatures";
import { CommandPalette } from "./CommandPalette";
import { ConfirmDialog } from "./ConfirmDialog";
import { RawSourceModal } from "./RawSourceModal";

export type FolderNameModalState =
  | { mode: "create"; accountId: string; parentFolder: Folder | null; value: string }
  | { mode: "rename"; folder: Folder; value: string };

export interface LabelRenameModalState {
  label: LabelWithCounts;
  value: string;
}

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
  userScheduledOutbox?: OutboxMessage[];
  permDeleteTarget: { ids: string[]; subject: string; allMatching?: boolean } | null;
  setPermDeleteTarget: (target: { ids: string[]; subject: string; allMatching?: boolean } | null) => void;
  rawSourceTarget: { id: string; subject: string } | null;
  setRawSourceTarget: (target: { id: string; subject: string } | null) => void;
  folderInfoTarget?: Folder | null;
  setFolderInfoTarget?: (folder: Folder | null) => void;
  labelRenameModal?: LabelRenameModalState | null;
  setLabelRenameModal?: React.Dispatch<React.SetStateAction<LabelRenameModalState | null>>;
  labelDeleteTarget?: LabelWithCounts | null;
  setLabelDeleteTarget?: (label: LabelWithCounts | null) => void;
  onRenameLabel?: (label: LabelWithCounts, newName: string) => Promise<void>;
  onDeleteLabel?: (label: LabelWithCounts) => Promise<void>;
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
  canMoveSelection?: boolean;
  onCreateFolder: (accountId: string, name: string, parentId: string | null) => Promise<unknown>;
  onRenameFolder: (folderId: string, name: string) => Promise<unknown>;
  onDeleteFolder: (folderId: string) => Promise<void>;
  onEmptyTrashFolder: (folderId: string) => Promise<void>;
  onForceCloseTab: (tabId: string) => void;
  onFlushPendingSends?: () => Promise<void>;
  onDiscardPendingSends?: () => Promise<void>;
  onRefreshMessages: () => Promise<void>;
  onDeletePermanently: (ids: string[]) => Promise<void>;
  onDeleteAllMatchingPermanently?: () => Promise<void>;
  accounts?: Account[];
  labels?: LabelWithCounts[];
  onCompose: (init?: { to?: string; subject?: string }) => void;
  onSync: () => void;
  onViewCurrentRawSource: () => void;
  onOpenMoveTo?: () => void;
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
  onLocateMessage?: (target: { messageId: string; accountId: string; folderId: string }) => void;
  onApplySearchToMainList?: (query: string, accountId: string | null) => void;
  onReplyMessageById?: (messageId: string, mode: "reply" | "reply_all") => void;
  onArchiveMessage?: (messageId: string) => Promise<void> | void;
  onToggleReadMessage?: (messageId: string, read: boolean) => Promise<void> | void;
  onToggleLabelMessage?: (messageId: string, labelName: string, attach: boolean) => Promise<void> | void;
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
  userScheduledOutbox = [],
  permDeleteTarget,
  setPermDeleteTarget,
  rawSourceTarget,
  setRawSourceTarget,
  folderInfoTarget = null,
  setFolderInfoTarget = () => {},
  labelRenameModal = null,
  setLabelRenameModal = () => {},
  labelDeleteTarget = null,
  setLabelDeleteTarget = () => {},
  onRenameLabel,
  onDeleteLabel,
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
  canMoveSelection = false,
  onCreateFolder,
  onRenameFolder,
  onDeleteFolder,
  onEmptyTrashFolder,
  onForceCloseTab,
  onFlushPendingSends,
  onDiscardPendingSends,
  onRefreshMessages,
  onDeletePermanently,
  onDeleteAllMatchingPermanently,
  accounts = [],
  labels = [],
  onCompose,
  onSync,
  onViewCurrentRawSource,
  onOpenMoveTo,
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
  onLocateMessage,
  onApplySearchToMainList,
  onReplyMessageById,
  onArchiveMessage,
  onToggleReadMessage,
  onToggleLabelMessage,
}: WorkspaceModalsProps) {
  const { t, lang } = useI18n();
  const [savingFolderModal, setSavingFolderModal] = useState(false);
  const [deletingFolder, setDeletingFolder] = useState(false);
  const [emptyingTrash, setEmptyingTrash] = useState(false);
  const [savingDirtyTab, setSavingDirtyTab] = useState(false);
  const [savingWindowClose, setSavingWindowClose] = useState(false);
  const [deletingPerm, setDeletingPerm] = useState(false);
  const [folderStats, setFolderStats] = useState<FolderStats | null>(null);
  const [loadingFolderStats, setLoadingFolderStats] = useState(false);
  const [folderStatsError, setFolderStatsError] = useState<string | null>(null);
  const [savingLabelRename, setSavingLabelRename] = useState(false);
  const [deletingLabel, setDeletingLabel] = useState(false);
  const folderDialogRef = useRef<HTMLDivElement | null>(null);
  const folderInfoDialogRef = useRef<HTMLDivElement | null>(null);
  const folderInfoPrevFocusRef = useRef<HTMLElement | null>(null);
  const labelRenameDialogRef = useRef<HTMLDivElement | null>(null);
  const labelRenamePrevFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!folderInfoTarget) {
      setFolderStats(null);
      setFolderStatsError(null);
      return;
    }
    let cancelled = false;
    setLoadingFolderStats(true);
    setFolderStatsError(null);
    void api
      .getFolderStats(folderInfoTarget.id)
      .then((res) => {
        if (!cancelled) setFolderStats(res);
      })
      .catch((err) => {
        if (!cancelled) setFolderStatsError(String(err));
      })
      .finally(() => {
        if (!cancelled) setLoadingFolderStats(false);
      });
    return () => {
      cancelled = true;
    };
  }, [folderInfoTarget]);

  useEffect(() => {
    if (!folderInfoTarget) return;
    folderInfoPrevFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const onWinKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        setFolderInfoTarget(null);
      }
    };
    window.addEventListener("keydown", onWinKeyDown, true);
    const focusTimer = window.setTimeout(() => {
      folderInfoDialogRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus();
    }, 0);
    return () => {
      window.clearTimeout(focusTimer);
      window.removeEventListener("keydown", onWinKeyDown, true);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || folderInfoDialogRef.current?.contains(active)) {
        folderInfoPrevFocusRef.current?.focus();
      }
    };
  }, [Boolean(folderInfoTarget), setFolderInfoTarget]);

  useEffect(() => {
    if (!labelRenameModal) return;
    labelRenamePrevFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const onWinKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!savingLabelRename) setLabelRenameModal(null);
      }
    };
    window.addEventListener("keydown", onWinKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onWinKeyDown, true);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || labelRenameDialogRef.current?.contains(active)) {
        labelRenamePrevFocusRef.current?.focus();
      }
    };
  }, [Boolean(labelRenameModal), savingLabelRename, setLabelRenameModal]);

  const trapModalTab = (e: React.KeyboardEvent<HTMLDivElement>, ref: React.RefObject<HTMLDivElement | null>) => {
    if (e.key !== "Tab") return;
    const box = ref.current;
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
  };

  const submitLabelRename = () => {
    if (!labelRenameModal || !onRenameLabel || savingLabelRename) return;
    const trimmed = labelRenameModal.value.trim();
    if (!trimmed) return;
    if (trimmed === labelRenameModal.label.name) {
      setLabelRenameModal(null);
      return;
    }
    setSavingLabelRename(true);
    void onRenameLabel(labelRenameModal.label, trimmed)
      .then(() => setLabelRenameModal(null))
      .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })))
      .finally(() => setSavingLabelRename(false));
  };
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

      {/* Window Close Unsaved Drafts / Pending Sends / Scheduled Sends Confirmation */}
      {(() => {
        const pendingSendCount = tabs.filter(
          (t) => t.kind === "compose" && Boolean(t.compose.sendingPending),
        ).length;
        const dirtyCount = tabs.filter((t) => t.kind === "compose" && t.compose.dirty).length;
        const hasPendingSends = pendingSendCount > 0;
        const scheduledCount = userScheduledOutbox.length;
        const earliestTs =
          scheduledCount > 0
            ? Math.min(...userScheduledOutbox.map((item) => item.not_before))
            : 0;
        const earliestLabel =
          earliestTs > 0 ? formatLocalDateTimeWithWeekday(earliestTs, lang) : "";
        const scheduledOnly = scheduledCount > 0 && !hasPendingSends && dirtyCount === 0;

        const baseTitle = scheduledOnly
          ? t("modal.quitScheduledTitle", { count: scheduledCount })
          : hasPendingSends
            ? t("modal.quitPendingSendTitle", { count: pendingSendCount })
            : t("modal.unsavedExitTitle");
        const baseDesc = scheduledOnly
          ? t("modal.quitScheduledDesc", {
              count: scheduledCount,
              earliest: earliestLabel,
            })
          : hasPendingSends
            ? t("modal.quitPendingSendDesc")
            : t("modal.unsavedExitDesc", { count: dirtyCount });
        const fullDesc =
          !scheduledOnly && scheduledCount > 0
            ? `${baseDesc}\n\n${t("modal.quitScheduledAppend", {
                count: scheduledCount,
                earliest: earliestLabel,
              })}`
            : baseDesc;

        return (
          <ConfirmDialog
            open={windowCloseConfirmOpen}
            title={baseTitle}
            description={fullDesc}
            cancelLabel={scheduledOnly ? t("modal.quitStayOpen") : t("common.cancel")}
            secondaryLabel={
              scheduledOnly
                ? undefined
                : hasPendingSends
                  ? t("modal.discardPendingAndQuit")
                  : t("modal.discardAllAndQuit")
            }
            secondaryDanger={!scheduledOnly}
            confirmLabel={
              savingWindowClose
                ? t("common.saving")
                : scheduledOnly
                  ? t("modal.quitAnyway")
                  : hasPendingSends
                    ? t("modal.flushAndQuit")
                    : t("modal.saveAllAndQuit")
            }
            busy={savingWindowClose}
            onCancel={() => setWindowCloseConfirmOpen(false)}
            onSecondary={
              scheduledOnly
                ? undefined
                : () => {
                    setSavingWindowClose(true);
                    void (async () => {
                      try {
                        if (hasPendingSends && onDiscardPendingSends) {
                          // Only cancels undo-window sends; backend preserves user_scheduled rows.
                          await onDiscardPendingSends();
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
                  }
            }
            onConfirm={() => {
              if (scheduledOnly) {
                // Never flush early and never cancel user_scheduled messages on quit.
                allowWindowCloseRef.current = true;
                setWindowCloseConfirmOpen(false);
                if (isTauriRuntime()) void api.quitApp();
                return;
              }
              const dirtyCompose = tabs.filter(
                (t): t is Extract<WorkspaceTab, { kind: "compose" }> =>
                  t.kind === "compose" && t.compose.dirty && !t.compose.sendingPending,
              );
              setSavingWindowClose(true);
              void (async () => {
                try {
                  if (hasPendingSends && onFlushPendingSends) {
                    // Only flushes undo-window sends; backend preserves user_scheduled rows.
                    await onFlushPendingSends();
                  }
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
        );
      })()}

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
          const isAllMatching = Boolean(permDeleteTarget.allMatching);
          setDeletingPerm(true);
          const op =
            isAllMatching && onDeleteAllMatchingPermanently
              ? onDeleteAllMatchingPermanently()
              : onDeletePermanently(ids);
          void op
            .then(() => {
              setPermDeleteTarget(null);
            })
            .catch((err) => {
              toast.error(String(err));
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

      {/* Folder Info / Stats Modal */}
      {folderInfoTarget && (
        <div
          className="rf-modal-backdrop"
          data-state="open"
          onClick={() => setFolderInfoTarget(null)}
        >
          <div
            ref={folderInfoDialogRef}
            className="rf-modal-box"
            role="dialog"
            aria-modal="true"
            aria-labelledby="rf-folder-info-title"
            tabIndex={-1}
            style={{ width: 460 }}
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => trapModalTab(e, folderInfoDialogRef)}
          >
            <strong id="rf-folder-info-title" style={{ fontSize: 14 }}>
              {t("modal.folderInfoTitle", {
                name: localizeFolderName(
                  folderInfoTarget.role,
                  folderInfoTarget.display_name,
                  lang,
                ),
              })}
            </strong>
            {loadingFolderStats ? (
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                {t("modal.folderInfoLoading")}
              </div>
            ) : folderStatsError ? (
              <div style={{ fontSize: 12, color: "var(--status-danger)" }}>
                {t("modal.folderInfoFailed", { err: folderStatsError })}
              </div>
            ) : folderStats ? (
              <div style={{ display: "flex", flexDirection: "column", gap: 8, fontSize: 12 }}>
                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
                  <div>
                    <div style={{ color: "var(--ink-tertiary)", fontSize: 11 }}>{t("modal.folderInfoMessages")}</div>
                    <div className="tabular" style={{ fontWeight: 600 }}>{folderStats.message_count}</div>
                  </div>
                  <div>
                    <div style={{ color: "var(--ink-tertiary)", fontSize: 11 }}>{t("modal.folderInfoUnread")}</div>
                    <div className="tabular" style={{ fontWeight: 600 }}>{folderStats.unread_count}</div>
                  </div>
                  <div>
                    <div style={{ color: "var(--ink-tertiary)", fontSize: 11 }}>{t("modal.folderInfoIndexedSize")}</div>
                    <div className="tabular" style={{ fontWeight: 600 }}>{formatSize(folderStats.total_size_bytes)}</div>
                  </div>
                  <div>
                    <div style={{ color: "var(--ink-tertiary)", fontSize: 11 }}>{t("modal.folderInfoDiskSize")}</div>
                    <div className="tabular" style={{ fontWeight: 600 }}>{formatSize(folderStats.disk_size_bytes)}</div>
                  </div>
                </div>
                {folderStats.storage_path && (
                  <div>
                    <div style={{ color: "var(--ink-tertiary)", fontSize: 11, marginBottom: 4 }}>
                      {t("modal.folderInfoPath")}
                    </div>
                    <div
                      className="mono"
                      style={{
                        fontSize: 11,
                        padding: "6px 8px",
                        border: "1px solid var(--border-hairline)",
                        borderRadius: "var(--radius-control)",
                        background: "var(--surface-1)",
                        wordBreak: "break-all",
                      }}
                    >
                      {folderStats.storage_path}
                    </div>
                  </div>
                )}
              </div>
            ) : null}
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              {folderStats?.storage_path && (
                <>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    onClick={() => {
                      void navigator.clipboard
                        ?.writeText(folderStats.storage_path)
                        .then(() => toast.success(t("modal.pathCopied")))
                        .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })));
                    }}
                  >
                    {t("modal.copyPath")}
                  </button>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    onClick={() => {
                      void api
                        .openFolderDir(folderInfoTarget.id)
                        .catch((err) => toast.error(t("modal.openDirFailed", { err: String(err) })));
                    }}
                  >
                    {t("modal.openInExplorer")}
                  </button>
                </>
              )}
              <button
                type="button"
                className="rf-btn-primary"
                onClick={() => setFolderInfoTarget(null)}
              >
                {t("common.close")}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Rename Label Modal */}
      {labelRenameModal && onRenameLabel && (
        <div
          className="rf-modal-backdrop"
          data-state="open"
          onClick={() => !savingLabelRename && setLabelRenameModal(null)}
        >
          <div
            ref={labelRenameDialogRef}
            className="rf-modal-box"
            role="dialog"
            aria-modal="true"
            aria-labelledby="rf-label-rename-title"
            tabIndex={-1}
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => trapModalTab(e, labelRenameDialogRef)}
          >
            <strong id="rf-label-rename-title" style={{ fontSize: 14 }}>
              {t("modal.renameLabelTitle", { name: labelRenameModal.label.name })}
            </strong>
            <input
              autoFocus
              className="rf-input"
              aria-label={t("modal.labelNameLabel")}
              value={labelRenameModal.value}
              disabled={savingLabelRename}
              placeholder={t("modal.labelNamePlaceholder")}
              onChange={(e) =>
                setLabelRenameModal((prev) => (prev ? { ...prev, value: e.target.value } : null))
              }
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  submitLabelRename();
                }
              }}
            />
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={savingLabelRename}
                onClick={() => setLabelRenameModal(null)}
              >
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={savingLabelRename || !labelRenameModal.value.trim()}
                onClick={submitLabelRename}
              >
                {savingLabelRename ? t("common.processing") : t("modal.rename")}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Delete Label Confirmation */}
      <ConfirmDialog
        open={Boolean(labelDeleteTarget && onDeleteLabel)}
        title={t("modal.deleteLabelTitle")}
        description={t("modal.deleteLabelDesc", { name: labelDeleteTarget?.name ?? "" })}
        cancelLabel={t("common.cancel")}
        confirmLabel={deletingLabel ? t("common.deleting") : t("modal.confirmDelete")}
        confirmDanger
        busy={deletingLabel}
        onCancel={() => !deletingLabel && setLabelDeleteTarget(null)}
        onConfirm={() => {
          if (!labelDeleteTarget || !onDeleteLabel) return;
          setDeletingLabel(true);
          void onDeleteLabel(labelDeleteTarget)
            .then(() => setLabelDeleteTarget(null))
            .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })))
            .finally(() => setDeletingLabel(false));
        }}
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
        canMoveSelection={canMoveSelection}
        accounts={accounts}
        labels={labels}
        onCompose={onCompose}
        onSync={onSync}
        onViewRawSource={onViewCurrentRawSource}
        onOpenMoveTo={onOpenMoveTo}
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
        onLocateMessage={onLocateMessage}
        onApplySearchToMainList={onApplySearchToMainList}
        onReplyMessageById={onReplyMessageById}
        onArchiveMessage={onArchiveMessage}
        onToggleReadMessage={onToggleReadMessage}
        onToggleLabelMessage={onToggleLabelMessage}
      />
    </>
  );
}

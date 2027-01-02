import { useEffect, useId, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Database,
  FolderInput,
  FolderOpen,
  HardDriveDownload,
  MailPlus,
  Pencil,
  Server,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { localizeFolderName, translate, useI18n } from "../i18n";
import type {
  Account,
  AccountSyncPolicy,
  ClientImportResult,
  Folder,
  ImportProgress,
  ImportStats,
  PendingAccountSetup,
  Signature,
} from "../types";
import { getPreviewQueryParam } from "../utils/mail";
import { AccountFormPanel, formatSyncPolicySummary } from "./AccountFormPanel";
import { ClientImportPanel } from "./ClientImportPanel";
import { ConfirmDialog } from "./ConfirmDialog";
import { ProviderLogo } from "./ProviderLogo";

interface AccountsAndArchiveTabProps {
  section: "accounts" | "archive";
  accounts: Account[];
  folders: Folder[];
  signatures: Record<string, string>;
  namedSignatures?: Signature[];
  syncPolicies?: Record<string, AccountSyncPolicy>;
  onChangeSection: (section: "accounts" | "archive") => void;
  onOpenSignatureSettings?: (opts: {
    signatureId?: string | null;
    createForAccountId?: string | null;
  }) => void;
  onDataChanged: () => void;
  onSignatureSaved: () => void;
  onPolicySaved?: () => void;
}

export function AccountsAndArchiveTab({
  section,
  accounts,
  folders,
  signatures,
  namedSignatures = [],
  syncPolicies,
  onChangeSection,
  onOpenSignatureSettings,
  onDataChanged,
  onSignatureSaved,
  onPolicySaved,
}: AccountsAndArchiveTabProps) {
  const { t, lang } = useI18n();
  const [editingAccount, setEditingAccount] = useState<Account | null>(() =>
    getPreviewQueryParam("acctMode") === "edit"
      ? accounts.find((a) => a.kind === "imap") ?? null
      : null,
  );
  const [prefillPending, setPrefillPending] = useState<PendingAccountSetup | null>(null);
  const [persistedImportResult, setPersistedImportResult] =
    useState<ClientImportResult | null>(null);
  const [completedPendingEmails, setCompletedPendingEmails] = useState<string[]>([]);
  const [accountFormOpen, setAccountFormOpen] = useState(
    () =>
      accounts.length === 0 ||
      getPreviewQueryParam("acctMode") === "add" ||
      getPreviewQueryParam("acctMode") === "prefill" ||
      getPreviewQueryParam("acctMode") === "prefill_smtp_diff" ||
      Boolean(getPreviewQueryParam("acctEmail")),
  );

  useEffect(() => {
    if (isTauriRuntime()) return;
    const mode = getPreviewQueryParam("acctMode");
    if (mode !== "prefill" && mode !== "prefill_smtp_diff") return;
    let cancelled = false;
    void api
      .getPreviewPendingPrefill()
      .then((pending) => {
        if (!cancelled && pending) {
          setPrefillPending(pending);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);
  const [recentlyAddedId, setRecentlyAddedId] = useState<string | null>(null);
  const showAccountForm =
    accountFormOpen || Boolean(editingAccount) || Boolean(prefillPending) || accounts.length === 0;

  const [deleteTarget, setDeleteTarget] = useState<Account | null>(null);
  const [deleteLocalEmls, setDeleteLocalEmls] = useState(false);
  const [deletingAcct, setDeletingAcct] = useState(false);
  const [deleteStage, setDeleteStage] = useState<"stopping_sync" | "deleting_data" | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [confirmRebuildOpen, setConfirmRebuildOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const deleteDialogRef = useRef<HTMLDivElement | null>(null);
  const deletePrevFocusRef = useRef<HTMLElement | null>(null);
  const lastDeleteTargetRef = useRef<Account | null>(null);
  const activeDeleteAccountIdRef = useRef<string | null>(null);
  if (deleteTarget) lastDeleteTargetRef.current = deleteTarget;
  activeDeleteAccountIdRef.current = deleteTarget?.id ?? null;
  const deleteSnap = deleteTarget ?? lastDeleteTargetRef.current;
  const deletePresence = useAnimatedPresence(Boolean(deleteTarget));

  const [mboxSource, setMboxSource] = useState("");
  const [archiveName, setArchiveName] = useState(() => translate(lang, "acct.defaultArchiveName"));
  const [mergeAccountId, setMergeAccountId] = useState("");
  const [exportFolderId, setExportFolderId] = useState("");
  const [exportDestPath, setExportDestPath] = useState("");
  const [lastStats, setLastStats] = useState<ImportStats | null>(null);
  const [importProgress, setImportProgress] = useState<ImportProgress | null>(null);
  const localArchiveNameId = useId();

  useEffect(() => {
    if (!recentlyAddedId) return;
    const timer = window.setTimeout(() => {
      setRecentlyAddedId(null);
    }, 3600);
    return () => window.clearTimeout(timer);
  }, [recentlyAddedId]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const unlisteners: (() => void)[] = [];
    void Promise.all([
      listen<ImportProgress>("import-progress", (event) => {
        setImportProgress(event.payload);
      }),
      listen<{ account_id: string; stage: string; detail?: string | null }>(
        "account-delete-progress",
        (event) => {
          const p = event.payload;
          if (!p || p.account_id !== activeDeleteAccountIdRef.current) return;
          if (p.stage === "stopping_sync" || p.stage === "deleting_data") {
            setDeleteStage(p.stage);
          } else if (p.stage === "done" || p.stage === "error") {
            setDeleteStage(null);
          }
        },
      ),
    ])
      .then((fns) => {
        if (cancelled) {
          for (const fn of fns) fn();
        } else {
          unlisteners.push(...fns);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      for (const fn of unlisteners) fn();
    };
  }, []);

  useEffect(() => {
    if (folders.length === 0) {
      if (exportFolderId) setExportFolderId("");
      return;
    }
    if (!exportFolderId || !folders.some((f) => f.id === exportFolderId)) {
      setExportFolderId(folders[0].id);
    }
  }, [folders, exportFolderId]);

  useEffect(() => {
    if (!deleteTarget) return;
    deletePrevFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!deletingAcct) setDeleteTarget(null);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    const raf = window.requestAnimationFrame(() => {
      const cancelBtn = deleteDialogRef.current?.querySelector<HTMLElement>("button:not([disabled])");
      cancelBtn?.focus();
    });
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.cancelAnimationFrame(raf);
      releaseScroll();
      const prev = deletePrevFocusRef.current;
      if (prev && prev.isConnected) prev.focus();
    };
  }, [deleteTarget, deletingAcct]);

  const closeAccountForm = () => {
    const returnToImport = Boolean(prefillPending && persistedImportResult);
    setEditingAccount(null);
    setPrefillPending(null);
    setAccountFormOpen(false);
    if (returnToImport) {
      onChangeSection("archive");
    }
  };

  const closeDeleteModal = () => {
    if (deletingAcct) return;
    setDeleteTarget(null);
    setDeleteLocalEmls(false);
    setDeleteStage(null);
    setDeleteError(null);
  };

  const handleConfirmDeleteAccount = async () => {
    if (!deleteTarget) return;
    setDeletingAcct(true);
    setDeleteError(null);
    setDeleteStage("stopping_sync");
    try {
      await api.deleteAccount(deleteTarget.id, deleteLocalEmls);
      toast.success(
        deleteLocalEmls
          ? t("acct.deletedWithFiles", { email: deleteTarget.email })
          : t("acct.deletedKeepFiles", { email: deleteTarget.email }),
      );
      if (editingAccount?.id === deleteTarget.id) {
        closeAccountForm();
      }
      setDeleteTarget(null);
      setDeleteLocalEmls(false);
      setDeleteStage(null);
      setDeleteError(null);
      onDataChanged();
    } catch (err) {
      const msg = String(err);
      setDeleteError(msg);
      toast.error(t("acct.deleteFailed", { err: msg }));
    } finally {
      setDeletingAcct(false);
      setDeleteStage(null);
    }
  };

  const handleImportMbox = async () => {
    if (!mboxSource.trim()) {
      toast.error(t("acct.needMboxPath"));
      return;
    }
    setBusy(true);
    setImportProgress(null);
    try {
      const stats = await api.importMbox(mboxSource, archiveName, mergeAccountId || undefined);
      setLastStats(stats);
      toast.success(
        t("acct.importMboxDone", {
          imported: stats.imported,
          skipped: stats.skipped_expunged,
        }),
      );
      onDataChanged();
    } catch (err) {
      setImportProgress(null);
      toast.error(t("acct.importMboxFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleImportEml = async () => {
    if (!mboxSource.trim()) {
      toast.error(t("acct.needEmlPath"));
      return;
    }
    setBusy(true);
    setImportProgress(null);
    try {
      const stats = await api.importEml(mboxSource, archiveName, mergeAccountId || undefined);
      setLastStats(stats);
      toast.success(t("acct.importEmlDone", { imported: stats.imported }));
      onDataChanged();
    } catch (err) {
      setImportProgress(null);
      toast.error(t("acct.importEmlFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleRebuildIndex = async () => {
    setBusy(true);
    try {
      const stats = await api.rebuildIndex();
      setLastStats(stats);
      if (stats.errors > 0) {
        toast.warning(
          t("acct.rebuildDoneWithErrors", {
            imported: stats.imported,
            errors: stats.errors,
          }),
        );
      } else {
        toast.success(t("acct.rebuildDone", { imported: stats.imported }));
      }
      onDataChanged();
    } catch (err) {
      toast.error(t("mailbox.indexRebuildFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleExportMbox = async () => {
    if (!exportFolderId || !exportDestPath.trim()) {
      toast.error(t("acct.needExportTarget"));
      return;
    }
    setBusy(true);
    try {
      const count = await api.exportMbox(exportFolderId, exportDestPath);
      toast.success(t("acct.exportMboxDone", { count, path: exportDestPath }));
    } catch (err) {
      toast.error(t("acct.exportMboxFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const imapAccounts = accounts.filter((a) => a.kind === "imap");

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Server size={15} strokeWidth={1.75} aria-hidden="true" />
          <span>{t("acct.headerTitle")}</span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            type="button"
            className={`rf-btn-secondary${section === "accounts" ? " active" : ""}`}
            onClick={() => onChangeSection("accounts")}
          >
            <MailPlus size={13} aria-hidden="true" />
            <span>{t("acct.tabAccounts")}</span>
          </button>
          <button
            type="button"
            className={`rf-btn-secondary${section === "archive" ? " active" : ""}`}
            onClick={() => onChangeSection("archive")}
          >
            <FolderInput size={13} aria-hidden="true" />
            <span>{t("acct.tabArchive")}</span>
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {section === "accounts" ? (
          showAccountForm ? (
            <AccountFormPanel
              key={
                editingAccount
                  ? `edit:${editingAccount.id}`
                  : prefillPending
                    ? `prefill:${prefillPending.email}`
                    : "add"
              }
              editingAccount={editingAccount}
              prefill={prefillPending}
              canGoBack={Boolean(editingAccount || prefillPending || accounts.length > 0)}
              backLabel={
                prefillPending && persistedImportResult
                  ? t("cimp.backToImportResult")
                  : undefined
              }
              folders={folders}
              signatures={signatures}
              namedSignatures={namedSignatures}
              syncPolicies={syncPolicies}
              onCancel={closeAccountForm}
              onOpenImportClients={() => {
                setEditingAccount(null);
                setPrefillPending(null);
                setAccountFormOpen(false);
                onChangeSection("archive");
              }}
              onOpenSignatureSettings={onOpenSignatureSettings}
              onAccountSaved={(saved, isNew) => {
                const fromPending = prefillPending;
                setEditingAccount(null);
                setPrefillPending(null);
                setAccountFormOpen(false);
                if (isNew) {
                  setRecentlyAddedId(saved.id);
                }
                if (fromPending) {
                  setCompletedPendingEmails((prev) =>
                    Array.from(new Set([...prev, saved.email.trim().toLowerCase()])),
                  );
                  if (persistedImportResult) {
                    onChangeSection("archive");
                  }
                }
                onDataChanged();
              }}
              onSignatureSaved={onSignatureSaved}
              onPolicySaved={onPolicySaved}
              onDataChanged={onDataChanged}
            />
          ) : (
            <div className="rf-acct-list-shell">
              <div className="rf-acct-list-head">
                <span className="rf-acct-list-count">
                  {t("acct.configuredList", { count: accounts.length })}
                </span>
                <button
                  type="button"
                  className="rf-btn-primary"
                  onClick={() => {
                    setEditingAccount(null);
                    setAccountFormOpen(true);
                  }}
                >
                  <MailPlus size={13} aria-hidden="true" />
                  <span>{t("acct.addTitle")}</span>
                </button>
              </div>

              <div className="rf-acct-list">
                {accounts.map((a) => {
                  const sp = a.kind === "imap" ? syncPolicies?.[a.id] : undefined;
                  const isJustAdded = recentlyAddedId === a.id;
                  return (
                    <div
                      key={a.id}
                      className="rf-acct-row"
                      data-recently-added={isJustAdded ? "true" : undefined}
                    >
                      <div className="rf-acct-row-left">
                        <ProviderLogo
                          imapHost={a.imap_host}
                          kind={a.kind}
                          size={24}
                          decorative
                          className="rf-acct-row-logo"
                        />
                        <div className="rf-acct-row-meta">
                          <div className="rf-acct-row-top">
                            <strong className="rf-acct-row-name">{a.display_name}</strong>
                            {a.kind === "local_archive" && (
                              <span className="rf-badge-tag">{t("reading.localArchiveTag")}</span>
                            )}
                            {sp && (
                              <span className="rf-badge-tag">
                                {formatSyncPolicySummary(sp, t)}
                              </span>
                            )}
                            {isJustAdded && (
                              <span className="rf-acct-added-pill">
                                {t("acct.justAddedBadge")}
                              </span>
                            )}
                          </div>
                          <div className="rf-acct-row-email mono">{a.email}</div>
                        </div>
                      </div>
                      <div className="rf-acct-row-actions">
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          onClick={() => {
                            setEditingAccount(a);
                            setAccountFormOpen(true);
                          }}
                          title={t("acct.editAccountTip")}
                        >
                          <Pencil size={12} aria-hidden="true" />
                          <span>{t("common.edit")}</span>
                        </button>
                        <button
                          type="button"
                          className="rf-btn-danger"
                          onClick={() => {
                            setDeleteTarget(a);
                            setDeleteLocalEmls(false);
                            setDeleteStage(null);
                            setDeleteError(null);
                          }}
                          title={t("acct.deleteAccountTip")}
                        >
                          <Trash2 size={12} aria-hidden="true" />
                          <span>{t("common.delete")}</span>
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )
        ) : (
          <div className="rf-page-stack">
            <ClientImportPanel
              accounts={accounts}
              completedPendingEmails={completedPendingEmails}
              persistedResult={persistedImportResult}
              onResultChange={setPersistedImportResult}
              onDataChanged={onDataChanged}
              onSetupPendingAccount={(pending) => {
                setEditingAccount(null);
                setPrefillPending(pending);
                setAccountFormOpen(true);
                onChangeSection("accounts");
              }}
            />

            <div className="rf-cimp-manual-divider">
              <div className="rf-cimp-group-label">{t("acct.manualImportTitle")}</div>
              <div className="rf-page-grid">
                <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{t("acct.importHeading")}</span>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                {t("acct.importDesc")}
              </div>
              <div className="rf-field">
                <label>{t("acct.sourcePathLabel")}</label>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  <input
                    className="rf-input mono"
                    style={{ flex: 1, minWidth: 220 }}
                    value={mboxSource}
                    readOnly
                    placeholder={t("acct.sourcePathPlaceholder")}
                  />
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={busy}
                    onClick={() => {
                      void api
                        .pickPath("mbox-file")
                        .then((picked) => {
                          if (picked) setMboxSource(picked);
                        })
                        .catch((err) => toast.error(String(err)));
                    }}
                  >
                    <FolderOpen size={13} aria-hidden="true" />
                    <span>{t("acct.chooseFile")}</span>
                  </button>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={busy}
                    onClick={() => {
                      void api
                        .pickPath("folder")
                        .then((picked) => {
                          if (picked) setMboxSource(picked);
                        })
                        .catch((err) => toast.error(String(err)));
                    }}
                  >
                    <FolderOpen size={13} aria-hidden="true" />
                    <span>{t("acct.chooseDir")}</span>
                  </button>
                </div>
              </div>
              <div className="rf-field">
                <label>{t("acct.importTargetLabel")}</label>
                <select
                  className="rf-input"
                  value={mergeAccountId}
                  onChange={(e) => setMergeAccountId(e.target.value)}
                >
                  <option value="">{t("acct.newLocalArchiveOption")}</option>
                  {imapAccounts.map((a) => (
                    <option key={a.id} value={a.id}>
                      {t("acct.mergeIntoImapOption", { email: a.email })}
                    </option>
                  ))}
                </select>
              </div>
              {!mergeAccountId && (
                <div className="rf-field">
                  <label htmlFor={localArchiveNameId}>{t("acct.localArchiveNameLabel")}</label>
                  <input
                    id={localArchiveNameId}
                    className="rf-input"
                    value={archiveName}
                    onChange={(e) => setArchiveName(e.target.value)}
                  />
                </div>
              )}
              <div style={{ display: "flex", gap: 8 }}>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  disabled={busy}
                  onClick={() => void handleImportMbox()}
                >
                  <FolderInput size={13} aria-hidden="true" />
                  <span>{t("acct.importMboxBtn")}</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  disabled={busy}
                  onClick={() => void handleImportEml()}
                >
                  <span>{t("acct.importEmlBtn")}</span>
                </button>
              </div>
              {importProgress && !importProgress.done && (
                <div className="rf-rule-row" role="status" aria-live="polite" style={{ fontSize: 12 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
                    <strong>
                      {t("acct.importingFolder", {
                        folder: importProgress.current_folder || t("acct.preparing"),
                      })}
                    </strong>
                    <span className="mono tabular">
                      {t("acct.importedCount", { count: importProgress.imported })}
                    </span>
                  </div>
                  <div style={{ color: "var(--ink-secondary)" }}>
                    {t("acct.importProgressStats", {
                      folders: importProgress.folders_touched,
                      dups: importProgress.skipped_duplicates,
                      expunged: importProgress.skipped_expunged,
                      errors: importProgress.errors,
                    })}
                  </div>
                </div>
              )}
              {lastStats && (
                <div className="rf-code-block">
                  {t("acct.importStatsSummary", {
                    folders: lastStats.folders_touched,
                    imported: lastStats.imported,
                    expunged: lastStats.skipped_expunged,
                    dups: lastStats.skipped_duplicates,
                    errors: lastStats.errors,
                  })}
                </div>
              )}
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{t("acct.exportHeading")}</span>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                {t("acct.exportDesc")}
              </div>
              <div className="rf-field">
                <label>{t("acct.exportFolderLabel")}</label>
                <select
                  className="rf-input"
                  value={exportFolderId}
                  onChange={(e) => setExportFolderId(e.target.value)}
                >
                  <option value="">{t("acct.chooseFolderPlaceholder")}</option>
                  {folders.map((f) => (
                    <option key={f.id} value={f.id}>
                      {localizeFolderName(f.role, f.display_name, lang)} ({f.imap_name})
                    </option>
                  ))}
                </select>
              </div>
              <div className="rf-field">
                <label>{t("acct.exportDestLabel")}</label>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  <input
                    className="rf-input mono"
                    style={{ flex: 1, minWidth: 160 }}
                    value={exportDestPath}
                    readOnly
                    placeholder={t("acct.exportDestPlaceholder")}
                  />
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={busy}
                    onClick={() => {
                      void api
                        .pickPath("save-mbox")
                        .then((picked) => {
                          if (picked) setExportDestPath(picked);
                        })
                        .catch((err) => toast.error(String(err)));
                    }}
                  >
                    <FolderOpen size={13} aria-hidden="true" />
                    <span>{t("acct.chooseSavePath")}</span>
                  </button>
                </div>
              </div>
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  disabled={busy}
                  onClick={() => void handleExportMbox()}
                >
                  <HardDriveDownload size={13} aria-hidden="true" />
                  <span>{t("acct.exportArchiveBtn")}</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  disabled={busy}
                  onClick={() => setConfirmRebuildOpen(true)}
                >
                  <Database size={13} aria-hidden="true" />
                  <span>{t("acct.rebuildFtsBtn")}</span>
                </button>
              </div>
            </div>
          </div>
          </div>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirmRebuildOpen}
        title={t("acct.rebuildTitle")}
        description={t("acct.rebuildDesc")}
        confirmLabel={busy ? t("common.processing") : t("acct.rebuildFtsBtn")}
        busy={busy}
        onCancel={() => !busy && setConfirmRebuildOpen(false)}
        onConfirm={() => {
          setConfirmRebuildOpen(false);
          void handleRebuildIndex();
        }}
      />

      {deletePresence.mounted && deleteSnap && (
        <div
          className="rf-modal-backdrop"
          data-state={deletePresence.state}
          onTransitionEnd={deletePresence.onTransitionEnd}
          onClick={() => closeDeleteModal()}
        >
          <div
            ref={deleteDialogRef}
            className="rf-modal-box"
            data-state={deletePresence.state}
            role="dialog"
            aria-modal="true"
            aria-labelledby="rf-del-acct-title"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Tab") {
                const box = deleteDialogRef.current;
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
            <strong id="rf-del-acct-title" style={{ fontSize: 14 }}>
              {t("acct.deleteAccountModalTitle", { email: deleteSnap.email })}
            </strong>
            <div style={{ fontSize: 12.5, color: "var(--ink-secondary)", lineHeight: 1.5 }}>
              {t("acct.deleteAccountModalDesc")}
            </div>
            <label className="rf-toggle-row" style={{ padding: "8px 0" }}>
              <span style={{ fontSize: 12 }}>{t("acct.deleteLocalEmlsCheck")}</span>
              <input
                type="checkbox"
                checked={deleteLocalEmls}
                disabled={deletingAcct}
                onChange={(e) => setDeleteLocalEmls(e.target.checked)}
              />
            </label>
            {deletingAcct && (
              <div
                role="status"
                aria-live="polite"
                style={{ fontSize: 12, color: "var(--ink-secondary)" }}
              >
                {deleteStage === "deleting_data"
                  ? t("acct.deleteStageDeletingData")
                  : t("acct.deleteStageStoppingSync")}
              </div>
            )}
            {deleteError && !deletingAcct && (
              <div
                role="alert"
                style={{
                  fontSize: 12,
                  padding: "8px 10px",
                  border: "1px solid var(--status-danger)",
                  borderRadius: 4,
                  background: "var(--surface-1)",
                  color: "var(--status-danger)",
                }}
              >
                {t("acct.deleteFailed", { err: deleteError })}
              </div>
            )}
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={deletingAcct}
                onClick={() => closeDeleteModal()}
              >
                {deleteError ? t("common.close") : t("common.cancel")}
              </button>
              <button
                type="button"
                className="rf-btn-danger"
                disabled={deletingAcct}
                onClick={() => void handleConfirmDeleteAccount()}
              >
                {deletingAcct
                  ? deleteStage === "deleting_data"
                    ? t("acct.deleteStageDeletingData")
                    : t("acct.deleteStageStoppingSync")
                  : deleteError
                    ? t("common.retry")
                    : t("modal.confirmDelete")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertCircle,
  AlertTriangle,
  ArrowRight,
  Check,
  FolderOpen,
  Info,
  Loader2,
  RefreshCw,
  Square,
  Users,
} from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { useI18n } from "../i18n";
import type {
  Account,
  ClientImportProgress,
  ClientImportResult,
  ClientKind,
  DiscoveredAccountSummary,
  DiscoveredProfileSummary,
  DiskSpaceCheck,
  PendingAccountSetup,
} from "../types";

export interface ClientImportPanelProps {
  accounts: Account[];
  completedPendingEmails: string[];
  persistedResult?: ClientImportResult | null;
  onResultChange?: (res: ClientImportResult | null) => void;
  onDataChanged: () => void;
  onSetupPendingAccount: (pending: PendingAccountSetup) => void;
}

type WizardStep = "discover" | "progress" | "result";

function clientLabel(kind: ClientKind): string {
  switch (kind) {
    case "thunderbird":
      return "Thunderbird";
    case "betterbird":
      return "Betterbird";
    case "sea_monkey":
      return "SeaMonkey";
  }
}

export function formatImportBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const kb = 1024;
  const mb = kb * 1024;
  const gb = mb * 1024;
  if (bytes >= gb) return `${(bytes / gb).toFixed(2)} GB`;
  if (bytes >= mb) return `${(bytes / mb).toFixed(1)} MB`;
  if (bytes >= kb) return `${Math.max(1, Math.round(bytes / kb))} KB`;
  return `${Math.round(bytes)} B`;
}

function buildDefaultSelectionForProfile(profile: DiscoveredProfileSummary): {
  mailIds: Set<string>;
  imapIds: Set<string>;
  contacts: boolean;
} {
  const mailIds = new Set<string>();
  const imapIds = new Set<string>();
  for (const a of profile.accounts) {
    if (a.default_import_mail && a.storage_format !== "unsupported") {
      mailIds.add(a.id);
    }
    if (
      a.source_kind === "imap" &&
      a.imap_settings &&
      !a.imap_settings.already_in_rustyfox &&
      !a.imap_settings.requires_oauth_unsupported
    ) {
      imapIds.add(a.id);
    }
  }
  return {
    mailIds,
    imapIds,
    contacts: profile.contacts_count > 0,
  };
}

export function ClientImportPanel({
  accounts,
  completedPendingEmails,
  persistedResult,
  onResultChange,
  onDataChanged,
  onSetupPendingAccount,
}: ClientImportPanelProps) {
  const { t } = useI18n();

  const [step, setStep] = useState<WizardStep>(() => (persistedResult ? "result" : "discover"));
  const [scanning, setScanning] = useState<boolean>(() => !persistedResult);
  const [profiles, setProfiles] = useState<DiscoveredProfileSummary[]>([]);
  const [activeProfileId, setActiveProfileId] = useState<string>("");
  const [selectedMailIds, setSelectedMailIds] = useState<Set<string>>(() => new Set());
  const [selectedImapIds, setSelectedImapIds] = useState<Set<string>>(() => new Set());
  const [importContacts, setImportContacts] = useState<boolean>(true);
  const [diskCheck, setDiskCheck] = useState<DiskSpaceCheck | null>(null);
  const [authorizingAccountId, setAuthorizingAccountId] = useState<string | null>(null);

  const [progress, setProgress] = useState<ClientImportProgress | null>(null);
  const [cancelling, setCancelling] = useState<boolean>(false);
  const [result, setResult] = useState<ClientImportResult | null>(() => persistedResult ?? null);
  const [scanError, setScanError] = useState<string | null>(null);

  const activeProfile = useMemo(
    () => profiles.find((p) => p.id === activeProfileId) ?? profiles[0] ?? null,
    [profiles, activeProfileId],
  );

  const applyProfileDefaults = useCallback((prof: DiscoveredProfileSummary | null) => {
    if (!prof) {
      setSelectedMailIds(new Set());
      setSelectedImapIds(new Set());
      setImportContacts(false);
      setDiskCheck(null);
      return;
    }
    const defs = buildDefaultSelectionForProfile(prof);
    setSelectedMailIds(defs.mailIds);
    setSelectedImapIds(defs.imapIds);
    setImportContacts(defs.contacts);
  }, []);

  const runScan = useCallback(async () => {
    setScanning(true);
    setScanError(null);
    try {
      const raw = await api.scanEmailClients();
      const list = Array.isArray(raw) ? raw : [];
      setProfiles(list);
      const preferred = list.find((p) => p.is_default) ?? list[0] ?? null;
      setActiveProfileId(preferred?.id ?? "");
      applyProfileDefaults(preferred);
    } catch (err) {
      const msg = String(err);
      setScanError(msg);
      toast.error(t("cimp.scanFailed", { err: msg }));
    } finally {
      setScanning(false);
    }
  }, [applyProfileDefaults, t]);

  const initialPersistedResultRef = useRef(persistedResult);
  const onResultChangeRef = useRef(onResultChange);
  onResultChangeRef.current = onResultChange;
  const onDataChangedRef = useRef(onDataChanged);
  onDataChangedRef.current = onDataChanged;
  const runScanRef = useRef(runScan);
  runScanRef.current = runScan;
  const inFlightStartRef = useRef(false);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    let receivedTerminalDone = false;

    const settleAfterTerminalDone = async () => {
      if (inFlightStartRef.current) return;
      try {
        const snap = await api.getClientImportState();
        if (cancelled) return;
        if (snap && snap.phase === "finished" && snap.result) {
          setResult(snap.result);
          onResultChangeRef.current?.(snap.result);
          setStep("result");
          setScanning(false);
          onDataChangedRef.current();
          return;
        }
        if (snap && snap.phase === "idle") {
          setProgress(null);
          setStep("discover");
          await runScanRef.current();
        }
      } catch {
        // ignore transient query errors
      }
    };

    void (async () => {
      // 1. Subscribe BEFORE querying initial state so a `done=true` event emitted between
      //    subscribe and the first `getClientImportState()` response can never be missed.
      if (isTauriRuntime()) {
        try {
          const fn = await listen<ClientImportProgress>("client-import-progress", (ev) => {
            if (cancelled) return;
            setProgress(ev.payload);
            if (ev.payload.done) {
              receivedTerminalDone = true;
              void settleAfterTerminalDone();
            }
          });
          if (cancelled) {
            fn();
            return;
          }
          unlisten = fn;
        } catch {
          // Non-Tauri or mocked environment without event listener plugin
        }
      }

      if (cancelled) return;

      // 2. Query backend runtime state AFTER the event listener is active.
      try {
        const snap = await api.getClientImportState();
        if (cancelled) return;
        if (snap && snap.phase === "finished" && snap.result) {
          setResult(snap.result);
          onResultChangeRef.current?.(snap.result);
          setStep("result");
          setScanning(false);
          return;
        }
        if (snap && snap.phase === "running") {
          // If a terminal `done=true` arrived while the initial query was in flight, do not
          // clobber with stale `running` state — re-read the committed final state instead.
          if (receivedTerminalDone) {
            void settleAfterTerminalDone();
            return;
          }
          setProgress(
            snap.progress ?? {
              phase: "preparing",
              current_account: "",
              current_folder: "",
              folders_touched: 0,
              imported_messages: 0,
              skipped_duplicates: 0,
              skipped_expunged: 0,
              failed_folders: 0,
              failed_messages: 0,
              contacts_added: 0,
              contacts_merged: 0,
              done: false,
              cancelled: false,
            },
          );
          setStep("progress");
          setScanning(false);
          return;
        }
      } catch {
        // Fallback to local persisted result or fresh scan if state query is unavailable.
      }

      if (cancelled || receivedTerminalDone) return;
      if (initialPersistedResultRef.current) {
        setResult(initialPersistedResultRef.current);
        setStep("result");
        setScanning(false);
        return;
      }
      await runScanRef.current();
    })();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const mailIdsKey = useMemo(
    () => Array.from(selectedMailIds).sort().join(","),
    [selectedMailIds],
  );

  useEffect(() => {
    if (step !== "discover" || !activeProfile) {
      return;
    }
    const mailIds = mailIdsKey ? mailIdsKey.split(",") : [];
    if (mailIds.length === 0) {
      setDiskCheck(null);
      return;
    }
    let stale = false;
    void api
      .checkClientImportDiskSpace(activeProfile.id, mailIds)
      .then((chk) => {
        if (!stale) setDiskCheck(chk);
      })
      .catch(() => {
        if (!stale) setDiskCheck(null);
      });
    return () => {
      stale = true;
    };
  }, [step, activeProfile, mailIdsKey]);

  const handleSelectProfile = (prof: DiscoveredProfileSummary) => {
    setActiveProfileId(prof.id);
    applyProfileDefaults(prof);
  };

  const handlePickManualFolder = async () => {
    try {
      const picked = await api.pickPath("folder");
      if (!picked) return;
      setScanning(true);
      const raw = await api.inspectManualClientProfile(picked);
      const found = Array.isArray(raw) ? raw : [];
      setProfiles((prev) => {
        const existingIds = new Set(found.map((f) => f.id));
        const kept = prev.filter((p) => !existingIds.has(p.id));
        return [...found, ...kept];
      });
      if (found[0]) {
        setActiveProfileId(found[0].id);
        applyProfileDefaults(found[0]);
      }
    } catch (err) {
      toast.error(t("cimp.inspectManualFailed", { err: String(err) }));
    } finally {
      setScanning(false);
    }
  };

  const handlePickExternalAccountFolder = async (accountId: string) => {
    if (!activeProfile) return;
    try {
      const picked = await api.pickPath("folder");
      if (!picked) return;
      setAuthorizingAccountId(accountId);
      const updated = await api.authorizeExternalAccountStorage(
        activeProfile.id,
        accountId,
        picked,
      );
      setProfiles((prev) => prev.map((p) => (p.id === updated.id ? updated : p)));
      const updatedAcct = updated.accounts.find((a) => a.id === accountId);
      if (updatedAcct?.default_import_mail && updatedAcct.storage_format !== "unsupported") {
        setSelectedMailIds((prev) => {
          const next = new Set(prev);
          next.add(accountId);
          return next;
        });
      }
    } catch (err) {
      toast.error(t("cimp.authorizeExternalFailed", { err: String(err) }));
    } finally {
      setAuthorizingAccountId(null);
    }
  };

  const toggleMailId = (id: string) => {
    setSelectedMailIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const toggleImapId = (id: string) => {
    setSelectedImapIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const hasAnySelection =
    selectedMailIds.size > 0 ||
    selectedImapIds.size > 0 ||
    (importContacts && (activeProfile?.contacts_count ?? 0) > 0);

  const diskInsufficient = Boolean(diskCheck && !diskCheck.sufficient);

  const handleStartImport = async () => {
    if (!activeProfile) return;
    if (!hasAnySelection) {
      toast.error(t("cimp.nothingSelected"));
      return;
    }
    setStep("progress");
    setCancelling(false);
    setProgress({
      phase: "preparing",
      current_account: "",
      current_folder: "",
      folders_touched: 0,
      imported_messages: 0,
      skipped_duplicates: 0,
      skipped_expunged: 0,
      failed_folders: 0,
      failed_messages: 0,
      contacts_added: 0,
      contacts_merged: 0,
      done: false,
      cancelled: false,
    });
    inFlightStartRef.current = true;
    try {
      const res = await api.startClientImport({
        profile_id: activeProfile.id,
        import_mail_account_ids: Array.from(selectedMailIds),
        import_contacts: importContacts && activeProfile.contacts_count > 0,
        extract_imap_account_ids: Array.from(selectedImapIds),
      });
      setResult(res);
      onResultChange?.(res);
      setStep("result");
      onDataChanged();
    } catch (err) {
      setStep("discover");
      toast.error(t("cimp.importFailed", { err: String(err) }));
    } finally {
      inFlightStartRef.current = false;
      setCancelling(false);
    }
  };

  const handleCancelImport = async () => {
    setCancelling(true);
    try {
      await api.cancelClientImport();
    } catch {
      // ignore
    }
  };

  const existingImapEmails = useMemo(() => {
    const set = new Set<string>();
    for (const a of accounts) {
      if (a.kind === "imap") set.add(a.email.trim().toLowerCase());
    }
    for (const e of completedPendingEmails) {
      set.add(e.trim().toLowerCase());
    }
    return set;
  }, [accounts, completedPendingEmails]);

  const localAccounts = useMemo(
    () =>
      (activeProfile?.accounts ?? []).filter(
        (a) => a.source_kind === "local_folders" || a.source_kind === "pop3",
      ),
    [activeProfile],
  );

  const imapAccounts = useMemo(
    () => (activeProfile?.accounts ?? []).filter((a) => a.source_kind === "imap"),
    [activeProfile],
  );

  const localizeFailureReason = (reason: string): string => {
    const lower = reason.trim().toLowerCase();
    if (lower === "permission denied") return t("cimp.errPermissionDenied");
    if (lower === "file not found") return t("cimp.errFileNotFound");
    if (lower === "invalid or corrupted file data") return t("cimp.errCorruptedData");
    if (lower === "invalid_mbox_header") return t("cimp.errInvalidMboxHeader");
    if (lower === "message_too_large") return t("cimp.errMessageTooLarge");
    if (lower === "line_too_long") return t("cimp.errLineTooLong");
    if (lower === "unreadable_message_file") return t("cimp.errUnreadableMessage");
    return reason;
  };

  const localizeFatalError = (code: string): string => {
    const lower = code.trim().toLowerCase();
    if (lower === "disk_full") return t("cimp.fatalDiskFull");
    if (lower === "database_locked") return t("cimp.fatalDbLocked");
    if (lower === "permission_denied") return t("cimp.fatalPermissionDenied");
    if (lower === "storage_write_failed") return t("cimp.fatalStorageWriteFailed");
    return code;
  };

  const localizeWarning = (code: string): string => {
    if (code === "prefs_missing_or_unreadable") return t("cimp.warnPrefsUnreadable");
    if (code === "blocked_unsafe_storage_path") return t("cimp.warnExternalStorage");
    if (code === "blocked_unsafe_signature_path") return t("cimp.warnExternalSignature");
    return t("cimp.warnGeneric", { detail: code });
  };

  const renderLocalAccountRow = (a: DiscoveredAccountSummary) => {
    const unsupported = a.storage_format === "unsupported";
    const needsExternalPick = a.external_storage_required && !a.external_storage_authorized;
    const selectable = !unsupported && a.has_local_mail && !needsExternalPick;
    const disabled = !selectable || Boolean(activeProfile?.client_running);
    const checked = selectedMailIds.has(a.id) && selectable;
    const kindText =
      a.source_kind === "local_folders" ? t("cimp.kindLocalFolders") : t("cimp.kindPop3Archive");
    const isAuthorizing = authorizingAccountId === a.id;
    return (
      <div key={a.id} className="rf-cimp-row" data-testid={`cimp-account-row-${a.id}`}>
        <label className="rf-cimp-row-main">
          <input
            type="checkbox"
            checked={checked}
            disabled={disabled}
            onChange={() => toggleMailId(a.id)}
          />
          <div className="rf-cimp-row-text">
            <div className="rf-cimp-row-top">
              <span className="rf-cimp-row-name">{a.display_name}</span>
              <span className="rf-badge-tag">{kindText}</span>
              {unsupported && (
                <span className="rf-cimp-badge-warn">{t("cimp.unsupportedFormatBadge")}</span>
              )}
              {needsExternalPick && (
                <span className="rf-cimp-badge-warn">{t("cimp.externalStorageNotice")}</span>
              )}
              {a.external_storage_required && a.external_storage_authorized && (
                <span className="rf-cimp-badge-ok">{t("cimp.externalStorageAuthorizedBadge")}</span>
              )}
            </div>
            <div className="rf-cimp-row-meta">
              {unsupported
                ? a.unsupported_format_label || t("cimp.unsupportedFormatBadge")
                : needsExternalPick
                  ? t("cimp.externalStorageNotice")
                  : a.external_storage_authorized && !a.has_local_mail
                    ? t("cimp.externalStorageEmpty")
                    : t("cimp.folderSizeMeta", {
                        folders: a.folder_count,
                        size: formatImportBytes(a.estimated_bytes),
                      })}
            </div>
          </div>
        </label>
        {a.external_storage_required && (
          <button
            type="button"
            className="rf-btn-secondary"
            style={{ height: 28, fontSize: 12, flexShrink: 0 }}
            disabled={Boolean(activeProfile?.client_running) || isAuthorizing}
            onClick={() => void handlePickExternalAccountFolder(a.id)}
          >
            <FolderOpen size={12} aria-hidden="true" />
            <span>{t("cimp.chooseExternalFolderBtn")}</span>
          </button>
        )}
      </div>
    );
  };

  const renderImapAccountRow = (a: DiscoveredAccountSummary) => {
    const cfg = a.imap_settings;
    const alreadyAdded = Boolean(
      cfg?.already_in_rustyfox ||
        (cfg?.email && existingImapEmails.has(cfg.email.trim().toLowerCase())),
    );
    const msUnsupported = Boolean(cfg?.requires_oauth_unsupported);
    const settingsChecked = selectedImapIds.has(a.id);
    const cacheChecked = selectedMailIds.has(a.id);
    const unsupportedStore = a.storage_format === "unsupported";
    const needsExternalPick = a.external_storage_required && !a.external_storage_authorized;
    const lockedByRunning = Boolean(activeProfile?.client_running);
    const isAuthorizing = authorizingAccountId === a.id;

    return (
      <div key={a.id} className="rf-cimp-row" data-testid={`cimp-account-row-${a.id}`}>
        <div className="rf-cimp-row-main">
          <input
            type="checkbox"
            aria-label={cfg?.email || a.display_name}
            checked={settingsChecked && !alreadyAdded && !msUnsupported}
            disabled={alreadyAdded || msUnsupported || !cfg || lockedByRunning}
            onChange={() => toggleImapId(a.id)}
          />
          <div className="rf-cimp-row-text">
            <div className="rf-cimp-row-top">
              <span className="rf-cimp-row-name">{cfg?.email || a.display_name}</span>
              <span className="rf-badge-tag">{t("cimp.kindImap")}</span>
              {alreadyAdded && (
                <span className="rf-cimp-badge-ok">
                  <Check size={11} aria-hidden="true" />
                  <span>{t("cimp.alreadyAddedBadge")}</span>
                </span>
              )}
              {!alreadyAdded && msUnsupported && (
                <span className="rf-cimp-badge-warn">{t("cimp.oauthUnsupportedBadge")}</span>
              )}
              {!alreadyAdded && !msUnsupported && cfg?.needs_tls_choice && (
                <span className="rf-cimp-badge-warn">{t("cimp.plaintextBadge")}</span>
              )}
              {unsupportedStore && (
                <span className="rf-cimp-badge-warn">{t("cimp.unsupportedFormatBadge")}</span>
              )}
            </div>
            {!alreadyAdded && cfg && (
              <div className="rf-cimp-row-meta">
                {msUnsupported ? t("cimp.oauthUnsupportedDesc") : t("cimp.imapSettingsCheck")}
              </div>
            )}
            {!alreadyAdded && cfg?.external_signature_skipped && (
              <div className="rf-cimp-row-meta">{t("cimp.externalSignatureSkippedHint")}</div>
            )}
            {needsExternalPick && (
              <div style={{ display: "flex", alignItems: "center", gap: 8, marginTop: 4, flexWrap: "wrap" }}>
                <span className="rf-cimp-row-meta">{t("cimp.externalStorageNotice")}</span>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  style={{ height: 26, fontSize: 11.5 }}
                  disabled={lockedByRunning || isAuthorizing}
                  onClick={() => void handlePickExternalAccountFolder(a.id)}
                >
                  <FolderOpen size={12} aria-hidden="true" />
                  <span>{t("cimp.chooseExternalFolderBtn")}</span>
                </button>
              </div>
            )}
            {a.has_local_mail && !unsupportedStore && !needsExternalPick && (
              <label className="rf-cimp-subcheck">
                <input
                  type="checkbox"
                  checked={cacheChecked}
                  disabled={lockedByRunning}
                  onChange={() => toggleMailId(a.id)}
                />
                <span>
                  {t("cimp.imapOfflineCacheCheck", {
                    folders: a.folder_count,
                    size: formatImportBytes(a.estimated_bytes),
                  })}
                </span>
              </label>
            )}
          </div>
        </div>
      </div>
    );
  };

  return (
    <section className="rf-cimp-shell" data-testid="client-import-panel">
      <div className="rf-cimp-header">
        <div>
          <h2 className="rf-cimp-title">{t("cimp.title")}</h2>
          <p className="rf-cimp-subtitle">{t("cimp.subtitle")}</p>
        </div>
      </div>

      <div className="rf-cimp-steps" aria-label={t("cimp.title")}>
        <span
          className={`rf-cimp-step${step === "discover" ? " is-active" : " is-done"}`}
        >
          {t("cimp.stepDiscover")}
        </span>
        <span
          className={`rf-cimp-step${
            step === "progress" ? " is-active" : step === "result" ? " is-done" : ""
          }`}
        >
          {t("cimp.stepProgress")}
        </span>
        <span className={`rf-cimp-step${step === "result" ? " is-active" : ""}`}>
          {t("cimp.stepResult")}
        </span>
      </div>

      {/* Step 1: Discover & select */}
      {step === "discover" && (
        <>
          {scanning ? (
            <div className="rf-cimp-callout" role="status" aria-live="polite">
              <Loader2 size={15} className="spin" aria-hidden="true" />
              <span>{t("cimp.scanning")}</span>
            </div>
          ) : !activeProfile ? (
            <div className="rf-cimp-empty" data-testid="client-import-not-found">
              <strong style={{ fontSize: 13.5, color: "var(--ink-primary)" }}>
                {t("cimp.notFoundTitle")}
              </strong>
              <span style={{ fontSize: 12.5, color: "var(--ink-secondary)", lineHeight: 1.5 }}>
                {t("cimp.notFoundDesc")}
              </span>
              {scanError && (
                <div style={{ fontSize: 12, color: "var(--status-danger)" }}>{scanError}</div>
              )}
              <div className="rf-cimp-actions">
                <button
                  type="button"
                  className="rf-btn-primary"
                  onClick={() => void handlePickManualFolder()}
                >
                  <FolderOpen size={13} aria-hidden="true" />
                  <span>{t("cimp.pickFolderBtn")}</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  onClick={() => void runScan()}
                >
                  <RefreshCw size={13} aria-hidden="true" />
                  <span>{t("cimp.rescanBtn")}</span>
                </button>
              </div>
            </div>
          ) : (
            <>
              <div className="rf-cimp-profile-bar">
                <div className="rf-cimp-profile-tabs" role="group" aria-label={t("cimp.profileSwitchLabel")}>
                  {profiles.map((p) => {
                    const isActive = p.id === activeProfile.id;
                    return (
                      <button
                        key={p.id}
                        type="button"
                        className={`rf-chip${isActive ? " active" : ""}`}
                        aria-pressed={isActive}
                        onClick={() => handleSelectProfile(p)}
                      >
                        <span>
                          {clientLabel(p.client_kind)} · {p.profile_name}
                        </span>
                        {p.is_default && (
                          <span style={{ marginLeft: 4, opacity: 0.8 }}>({t("cimp.defaultTag")})</span>
                        )}
                        {p.is_manual && (
                          <span style={{ marginLeft: 4, opacity: 0.8 }}>({t("cimp.manualTag")})</span>
                        )}
                      </button>
                    );
                  })}
                </div>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    style={{ height: 28, fontSize: 12 }}
                    onClick={() => void handlePickManualFolder()}
                  >
                    <FolderOpen size={12} aria-hidden="true" />
                    <span>{t("cimp.pickFolderBtn")}</span>
                  </button>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    style={{ height: 28, fontSize: 12 }}
                    onClick={() => void runScan()}
                  >
                    <RefreshCw size={12} aria-hidden="true" />
                    <span>{t("cimp.rescanBtn")}</span>
                  </button>
                </div>
              </div>

              {activeProfile.client_running && (
                <div
                  className="rf-cimp-callout is-warn"
                  role="alert"
                  data-testid="client-import-running-warning"
                >
                  <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" />
                  <div className="rf-cimp-callout-body">
                    <strong>
                      {t("cimp.runningTitle", {
                        client: clientLabel(activeProfile.client_kind),
                      })}
                    </strong>
                    <span>{t("cimp.runningDesc")}</span>
                    <div style={{ marginTop: 4 }}>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        style={{ height: 28, fontSize: 12 }}
                        onClick={() => void runScan()}
                      >
                        <RefreshCw size={12} aria-hidden="true" />
                        <span>{t("cimp.recheckBtn")}</span>
                      </button>
                    </div>
                  </div>
                </div>
              )}

              {activeProfile.warnings.length > 0 && (
                <div
                  className="rf-cimp-callout is-warn"
                  role="status"
                  data-testid="client-import-warnings"
                >
                  <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" />
                  <div className="rf-cimp-callout-body">
                    {activeProfile.warnings.map((w, idx) => (
                      <div key={`${w}-${idx}`}>{localizeWarning(w)}</div>
                    ))}
                  </div>
                </div>
              )}

              <div className="rf-cimp-callout">
                <Info size={14} strokeWidth={1.8} aria-hidden="true" />
                <span>{t("cimp.passwordNotice")}</span>
              </div>

              {localAccounts.length > 0 && (
                <div className="rf-cimp-group">
                  <div className="rf-cimp-group-label">{t("cimp.sectionLocalMail")}</div>
                  <div className="rf-cimp-list">{localAccounts.map(renderLocalAccountRow)}</div>
                </div>
              )}

              {imapAccounts.length > 0 && (
                <div className="rf-cimp-group">
                  <div className="rf-cimp-group-label">{t("cimp.sectionOnlineAccounts")}</div>
                  <div className="rf-cimp-list">{imapAccounts.map(renderImapAccountRow)}</div>
                </div>
              )}

              {(activeProfile.contacts_count > 0 || activeProfile.has_unsupported_legacy_contacts) && (
                <div className="rf-cimp-group">
                  <div className="rf-cimp-group-label">{t("cimp.sectionContacts")}</div>
                  <div className="rf-cimp-list">
                    {activeProfile.contacts_count > 0 ? (
                      <label className="rf-cimp-row">
                        <div className="rf-cimp-row-main">
                          <input
                            type="checkbox"
                            checked={importContacts}
                            disabled={activeProfile.client_running}
                            onChange={(e) => setImportContacts(e.target.checked)}
                          />
                          <div className="rf-cimp-row-text">
                            <div className="rf-cimp-row-top">
                              <Users size={13} aria-hidden="true" />
                              <span className="rf-cimp-row-name">
                                {t("cimp.contactsCheck", { count: activeProfile.contacts_count })}
                              </span>
                            </div>
                          </div>
                        </div>
                      </label>
                    ) : (
                      <div className="rf-cimp-row">
                        <span className="rf-cimp-row-meta">{t("cimp.legacyContactsNotice")}</span>
                      </div>
                    )}
                  </div>
                </div>
              )}

              {diskCheck && (
                <div
                  className={`rf-cimp-callout${diskCheck.sufficient ? "" : " is-danger"}`}
                  role={diskCheck.sufficient ? "status" : "alert"}
                  data-testid="client-import-disk-check"
                >
                  {diskCheck.sufficient ? (
                    <Info size={14} aria-hidden="true" />
                  ) : (
                    <AlertCircle size={15} aria-hidden="true" />
                  )}
                  <span>
                    {diskCheck.sufficient
                      ? t("cimp.diskSummaryOk", {
                          required: formatImportBytes(diskCheck.required_bytes),
                          available: formatImportBytes(diskCheck.available_bytes),
                        })
                      : t("cimp.diskSummaryShort", {
                          required: formatImportBytes(diskCheck.required_bytes),
                          available: formatImportBytes(diskCheck.available_bytes),
                          shortfall: formatImportBytes(diskCheck.shortfall_bytes),
                        })}
                  </span>
                </div>
              )}

              <div className="rf-cimp-actions">
                <button
                  type="button"
                  className="rf-btn-primary"
                  disabled={activeProfile.client_running || diskInsufficient || !hasAnySelection}
                  onClick={() => void handleStartImport()}
                >
                  <span>{t("cimp.startImportBtn")}</span>
                  <ArrowRight size={13} aria-hidden="true" />
                </button>
              </div>
            </>
          )}
        </>
      )}

      {/* Step 2: Progress */}
      {step === "progress" && (
        <div
          className="rf-cimp-progress-panel"
          role="status"
          aria-live="polite"
          data-testid="client-import-progress"
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Loader2 size={15} className="spin" aria-hidden="true" />
            <strong style={{ fontSize: 13.5, color: "var(--ink-primary)" }}>
              {t("cimp.progressTitle", {
                client: activeProfile ? clientLabel(activeProfile.client_kind) : "Thunderbird",
              })}
            </strong>
          </div>

          <div style={{ fontSize: 12.5, color: "var(--ink-secondary)", lineHeight: 1.5 }}>
            {progress?.phase === "contacts" ? (
              <div>{t("cimp.progressContacts")}</div>
            ) : progress?.current_folder ? (
              <>
                {progress.current_account && (
                  <div>{t("cimp.progressAccount", { account: progress.current_account })}</div>
                )}
                <div>{t("cimp.progressFolder", { folder: progress.current_folder })}</div>
              </>
            ) : (
              <div>{t("cimp.progressPreparing")}</div>
            )}
          </div>

          <div className="mono tabular" style={{ fontSize: 12, color: "var(--ink-primary)" }}>
            {t("cimp.progressStats", {
              imported: progress?.imported_messages ?? 0,
              dups: progress?.skipped_duplicates ?? 0,
              expunged: progress?.skipped_expunged ?? 0,
              failedMsgs: progress?.failed_messages ?? 0,
              failedFolders: progress?.failed_folders ?? 0,
            })}
          </div>

          <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>{t("cimp.cancelHint")}</div>

          <div className="rf-cimp-actions">
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={cancelling}
              onClick={() => void handleCancelImport()}
            >
              <Square size={12} aria-hidden="true" />
              <span>{cancelling ? t("cimp.cancellingBtn") : t("cimp.cancelBtn")}</span>
            </button>
          </div>
        </div>
      )}

      {/* Step 3: Result & Pending accounts */}
      {step === "result" && result && (
        <div style={{ display: "flex", flexDirection: "column", gap: 14 }} data-testid="client-import-result">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
            <strong style={{ fontSize: 14.5, color: "var(--ink-primary)" }}>
              {result.fatal_error
                ? t("cimp.resultFatalTitle")
                : result.cancelled
                  ? t("cimp.resultCancelledTitle")
                  : t("cimp.resultDoneTitle")}
            </strong>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 28, fontSize: 12 }}
              onClick={() => {
                void api.clearClientImportResult().catch(() => {});
                setResult(null);
                onResultChange?.(null);
                setStep("discover");
                void runScan();
              }}
            >
              <span>{t("cimp.importMoreBtn")}</span>
            </button>
          </div>

          {result.fatal_error && (
            <div
              className="rf-cimp-callout is-danger"
              role="alert"
              data-testid="client-import-fatal-error"
            >
              <AlertCircle size={15} aria-hidden="true" />
              <div className="rf-cimp-callout-body">
                <span>
                  {t("cimp.fatalErrorSummary", {
                    count: result.imported_messages,
                    reason: localizeFatalError(result.fatal_error),
                  })}
                </span>
              </div>
            </div>
          )}

          <div className="rf-cimp-stat-grid">
            <div className="rf-cimp-stat-cell">
              <span className="rf-cimp-stat-k">{t("cimp.statImported")}</span>
              <span className="rf-cimp-stat-v">{result.imported_messages}</span>
            </div>
            <div className="rf-cimp-stat-cell">
              <span className="rf-cimp-stat-k">{t("cimp.statSkipped")}</span>
              <span className="rf-cimp-stat-v">
                {result.skipped_duplicates + result.skipped_expunged}
              </span>
            </div>
            <div className="rf-cimp-stat-cell">
              <span className="rf-cimp-stat-k">{t("cimp.statContacts")}</span>
              <span className="rf-cimp-stat-v">
                {result.contacts_added} / {result.contacts_merged}
              </span>
            </div>
            <div className="rf-cimp-stat-cell">
              <span className="rf-cimp-stat-k">{t("cimp.statFailedMessages")}</span>
              <span className="rf-cimp-stat-v">{result.failed_messages_count ?? 0}</span>
            </div>
            <div className="rf-cimp-stat-cell">
              <span className="rf-cimp-stat-k">{t("cimp.statFailed")}</span>
              <span className="rf-cimp-stat-v">{result.failed_folders.length}</span>
            </div>
          </div>

          {(result.failed_messages?.length ?? 0) > 0 && (
            <div
              className="rf-cimp-callout is-warn"
              role="alert"
              data-testid="client-import-failed-messages"
            >
              <AlertTriangle size={15} aria-hidden="true" />
              <div className="rf-cimp-callout-body">
                <strong>{t("cimp.failedMessagesTitle")}</strong>
                {result.failed_messages.map((item, idx) => (
                  <div key={`${item.folder_name}-${item.reason}-${idx}`} style={{ fontSize: 12 }}>
                    {t("cimp.failedMessageRow", {
                      folder: item.folder_name,
                      count: item.count,
                      reason: localizeFailureReason(item.reason),
                    })}
                  </div>
                ))}
              </div>
            </div>
          )}

          {result.failed_folders.length > 0 && (
            <div
              className="rf-cimp-callout is-warn"
              role="alert"
              data-testid="client-import-failed-folders"
            >
              <AlertTriangle size={15} aria-hidden="true" />
              <div className="rf-cimp-callout-body">
                <strong>{t("cimp.failedFoldersTitle")}</strong>
                {result.failed_folders.map((item, idx) => (
                  <div key={`${item.folder_name}-${idx}`} style={{ fontSize: 12 }}>
                    <span style={{ fontWeight: 600 }}>{item.folder_name}</span>:{" "}
                    {localizeFailureReason(item.reason)}
                  </div>
                ))}
              </div>
            </div>
          )}

          {result.pending_accounts.length > 0 && (
            <div className="rf-cimp-group" data-testid="pending-accounts-section">
              <div className="rf-cimp-group-label">
                {t("cimp.pendingAccountsTitle", { count: result.pending_accounts.length })}
              </div>
              <div className="rf-cimp-row-meta" style={{ marginBottom: 4 }}>
                {t("cimp.pendingAccountsDesc")}
              </div>
              <div className="rf-cimp-list">
                {result.pending_accounts.map((p) => {
                  const isDone = existingImapEmails.has(p.email.trim().toLowerCase());
                  return (
                    <div key={p.email} className="rf-cimp-row">
                      <div className="rf-cimp-row-text">
                        <div className="rf-cimp-row-top">
                          <span className="rf-cimp-row-name">{p.display_name || p.email}</span>
                          <span className="rf-cimp-row-meta mono">{p.email}</span>
                          {isDone && (
                            <span className="rf-cimp-badge-ok">
                              <Check size={11} aria-hidden="true" />
                              <span>{t("cimp.accountDoneBadge")}</span>
                            </span>
                          )}
                          {!isDone && p.requires_oauth_unsupported && (
                            <span className="rf-cimp-badge-warn">
                              {t("cimp.oauthUnsupportedBadge")}
                            </span>
                          )}
                          {!isDone && p.needs_tls_choice && (
                            <span className="rf-cimp-badge-warn">{t("cimp.plaintextBadge")}</span>
                          )}
                        </div>
                        <div className="rf-cimp-row-meta mono">
                          {p.imap_host}:{p.imap_port}
                          {p.smtp_host ? ` · ${p.smtp_host}:${p.smtp_port}` : ""}
                        </div>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        style={{ height: 28, fontSize: 12, flexShrink: 0 }}
                        disabled={isDone}
                        onClick={() => onSetupPendingAccount(p)}
                      >
                        <span>{isDone ? t("cimp.accountDoneBadge") : t("cimp.setupAccountBtn")}</span>
                      </button>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {result.already_added_emails.length > 0 && (
            <div className="rf-cimp-callout">
              <Info size={14} aria-hidden="true" />
              <span>
                {t("cimp.alreadyAddedTitle", {
                  emails: result.already_added_emails.join(", "),
                })}
              </span>
            </div>
          )}

          {(result.unsupported_oauth_emails?.length ?? 0) > 0 && (
            <div className="rf-cimp-callout is-warn">
              <AlertTriangle size={14} aria-hidden="true" />
              <span>
                {t("cimp.unsupportedOauthResultNotice", {
                  emails: result.unsupported_oauth_emails.join(", "),
                })}
              </span>
            </div>
          )}
        </div>
      )}
    </section>
  );
}

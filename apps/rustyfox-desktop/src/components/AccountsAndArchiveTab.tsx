import { useEffect, useId, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Database,
  Eye,
  EyeOff,
  FolderInput,
  FolderOpen,
  HardDriveDownload,
  Loader2,
  MailPlus,
  Pencil,
  PlugZap,
  RefreshCw,
  Server,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { localizeFolderName, localizePreset, translate, useI18n } from "../i18n";
import type {
  Account,
  AccountSyncPolicy,
  DiscoveredMailConfig,
  DiscoverySource,
  Folder,
  FolderRoleOverride,
  HydrateOnOpen,
  ImapConnectionTestResult,
  ImportProgress,
  ImportStats,
  ProviderPreset,
  RetentionPolicy,
  SyncDownloadScope,
  SyncTimeWindow,
} from "../types";

type SpecialFolderRoleKey = "sent" | "drafts" | "trash" | "junk" | "archive";
const SPECIAL_FOLDER_ROLES: SpecialFolderRoleKey[] = [
  "sent",
  "drafts",
  "trash",
  "junk",
  "archive",
];
const EMPTY_ROLE_OVERRIDES: Record<SpecialFolderRoleKey, string> = {
  sent: "",
  drafts: "",
  trash: "",
  junk: "",
  archive: "",
};
import { ConfirmDialog } from "./ConfirmDialog";
import { isValidRecipientEntry } from "./RecipientInput";

interface AccountsAndArchiveTabProps {
  section: "accounts" | "archive";
  accounts: Account[];
  folders: Folder[];
  signatures: Record<string, string>;
  syncPolicies?: Record<string, AccountSyncPolicy>;
  onChangeSection: (section: "accounts" | "archive") => void;
  onDataChanged: () => void;
  onSignatureSaved: () => void;
  onPolicySaved?: () => void;
}

function makeDefaultSyncPolicy(accountId = ""): AccountSyncPolicy {
  return {
    account_id: accountId,
    auto_sync_enabled: true,
    time_window: "all",
    since_date: null,
    download_scope: "full",
    max_auto_download_mb: 0,
    download_inline_images_kb: 512,
    sync_junk_and_trash: true,
    excluded_folders: [],
    max_messages_per_folder: 500,
    hydrate_on_open: "auto_body",
    retention_policy: "keep_local",
    sync_interval_mins: 30,
  };
}

type SyncPresetId = "skip" | "light" | "balanced" | "full" | "headers" | "custom";

function detectSyncPreset(p: AccountSyncPolicy): SyncPresetId {
  if (!p.auto_sync_enabled && p.time_window === "new_only") return "skip";
  if (p.auto_sync_enabled && p.time_window === "days30" && p.download_scope === "body_only") {
    return "light";
  }
  if (
    p.auto_sync_enabled &&
    p.time_window === "days90" &&
    p.download_scope === "full" &&
    p.max_auto_download_mb === 10
  ) {
    return "balanced";
  }
  if (
    p.auto_sync_enabled &&
    p.time_window === "all" &&
    p.download_scope === "full" &&
    p.max_auto_download_mb === 0
  ) {
    return "full";
  }
  if (p.auto_sync_enabled && p.time_window === "days30" && p.download_scope === "headers_only") {
    return "headers";
  }
  return "custom";
}

export function AccountsAndArchiveTab({
  section,
  accounts,
  folders,
  signatures,
  syncPolicies,
  onChangeSection,
  onDataChanged,
  onSignatureSaved,
  onPolicySaved,
}: AccountsAndArchiveTabProps) {
  const { t, lang } = useI18n();
  const [email, setEmail] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [imapHost, setImapHost] = useState("");
  const [imapPortDraft, setImapPortDraft] = useState("993");
  const [imapTls, setImapTls] = useState<"implicit_tls" | "start_tls">("implicit_tls");
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPortDraft, setSmtpPortDraft] = useState("465");
  const [smtpTls, setSmtpTls] = useState<"implicit_tls" | "start_tls">("implicit_tls");
  const [sendImapId, setSendImapId] = useState(false);
  const [autoAppendSent, setAutoAppendSent] = useState(true);
  const [matchedPreset, setMatchedPreset] = useState<ProviderPreset | null>(null);
  const [discoveredConfig, setDiscoveredConfig] = useState<DiscoveredMailConfig | null>(null);
  const [manualExpanded, setManualExpanded] = useState(false);
  const [showPassword, setShowPassword] = useState(false);
  const [autoStage, setAutoStage] = useState<null | "discovering" | "verifying" | "saving">(null);
  const [detecting, setDetecting] = useState(false);
  const [editingAccount, setEditingAccount] = useState<Account | null>(null);
  const [accountFormOpen, setAccountFormOpen] = useState(() => accounts.length === 0);
  const showAccountForm = accountFormOpen || Boolean(editingAccount) || accounts.length === 0;
  const [testingConn, setTestingConn] = useState(false);
  const [testResult, setTestResult] = useState<ImapConnectionTestResult | null>(null);
  const [testError, setTestError] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<Account | null>(null);
  const [deleteLocalEmls, setDeleteLocalEmls] = useState(false);
  const [deletingAcct, setDeletingAcct] = useState(false);
  const [deleteStage, setDeleteStage] = useState<"stopping_sync" | "deleting_data" | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [confirmRebuildOpen, setConfirmRebuildOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const presetSeqRef = useRef(0);
  const manualTouchedRef = useRef(false);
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
  const [sigDrafts, setSigDrafts] = useState<Record<string, string>>({});
  const [savingSigId, setSavingSigId] = useState<string | null>(null);
  const [syncPolicyDraft, setSyncPolicyDraft] = useState<AccountSyncPolicy>(() => makeDefaultSyncPolicy(""));
  const [syncPolicyExpanded, setSyncPolicyExpanded] = useState(false);
  const [syncAdvancedOpen, setSyncAdvancedOpen] = useState(false);
  const [savingPolicy, setSavingPolicy] = useState(false);
  const [roleOverridesDraft, setRoleOverridesDraft] = useState<Record<SpecialFolderRoleKey, string>>({
    ...EMPTY_ROLE_OVERRIDES,
  });
  const [savingRoleOverrides, setSavingRoleOverrides] = useState(false);
  const editPolicySeqRef = useRef(0);
  const localArchiveNameId = useId();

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
    setSigDrafts((prev) => {
      const next = { ...prev };
      for (const a of accounts) {
        if (a.kind === "imap" && next[a.id] === undefined) {
          next[a.id] = signatures[a.id] ?? "";
        }
      }
      return next;
    });
  }, [accounts, signatures]);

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

  const parseStrictPort = (raw: string): number | null => {
    if (!/^\d+$/.test(raw.trim())) return null;
    const n = Number.parseInt(raw.trim(), 10);
    if (!Number.isInteger(n) || n < 1 || n > 65535) return null;
    return n;
  };

  const resetAccountForm = () => {
    setEditingAccount(null);
    setAccountFormOpen(false);
    setEmail("");
    setDisplayName("");
    setPassword("");
    setShowPassword(false);
    setImapHost("");
    setImapPortDraft("993");
    setImapTls("implicit_tls");
    setSmtpHost("");
    setSmtpPortDraft("465");
    setSmtpTls("implicit_tls");
    setSendImapId(false);
    setAutoAppendSent(true);
    setMatchedPreset(null);
    setDiscoveredConfig(null);
    setManualExpanded(false);
    setAutoStage(null);
    setDetecting(false);
    manualTouchedRef.current = false;
    setTestResult(null);
    setTestError(null);
    editPolicySeqRef.current += 1;
    setSyncPolicyDraft(makeDefaultSyncPolicy(""));
    setSyncAdvancedOpen(false);
    setRoleOverridesDraft({ ...EMPTY_ROLE_OVERRIDES });
  };

  const startEditAccount = (acct: Account) => {
    setAccountFormOpen(true);
    setEditingAccount(acct);
    setEmail(acct.email);
    setDisplayName(acct.display_name);
    setPassword("");
    setShowPassword(false);
    setImapHost(acct.imap_host);
    setImapPortDraft(String(acct.imap_port || 993));
    setImapTls(acct.imap_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSmtpHost(acct.smtp_host);
    setSmtpPortDraft(String(acct.smtp_port || 465));
    setSmtpTls(acct.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSendImapId(acct.send_imap_id);
    setAutoAppendSent(acct.auto_append_sent);
    setMatchedPreset(null);
    setDiscoveredConfig(null);
    setManualExpanded(true);
    setAutoStage(null);
    setDetecting(false);
    manualTouchedRef.current = true;
    setTestResult(null);
    setTestError(null);
    setSyncAdvancedOpen(false);
    if (acct.kind === "imap") {
      setSyncPolicyDraft(syncPolicies?.[acct.id] ?? makeDefaultSyncPolicy(acct.id));
      setRoleOverridesDraft({ ...EMPTY_ROLE_OVERRIDES });
      const seq = ++editPolicySeqRef.current;
      void api
        .getAccountSyncPolicy(acct.id)
        .then((p) => {
          if (editPolicySeqRef.current === seq) {
            setSyncPolicyDraft(p);
          }
        })
        .catch(() => {
          // keep fallback draft on transient fetch error
        });
      void api
        .getFolderRoleOverrides(acct.id)
        .then((rows) => {
          if (editPolicySeqRef.current === seq) {
            const next: Record<SpecialFolderRoleKey, string> = { ...EMPTY_ROLE_OVERRIDES };
            for (const row of rows) {
              if (SPECIAL_FOLDER_ROLES.includes(row.role as SpecialFolderRoleKey)) {
                next[row.role as SpecialFolderRoleKey] = row.folder_id;
              }
            }
            setRoleOverridesDraft(next);
          }
        })
        .catch(() => {
          // keep default Auto-detect on transient fetch error
        });
    } else {
      setSyncPolicyDraft(makeDefaultSyncPolicy(acct.id));
      setRoleOverridesDraft({ ...EMPTY_ROLE_OVERRIDES });
    }
  };

  const applyDiscoveredConfig = (cfg: DiscoveredMailConfig) => {
    setDiscoveredConfig(cfg);
    setImapHost(cfg.imap_host);
    setImapPortDraft(String(cfg.imap_port));
    setImapTls(cfg.imap_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSmtpHost(cfg.smtp_host);
    setSmtpPortDraft(String(cfg.smtp_port));
    setSmtpTls(cfg.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSendImapId(cfg.send_imap_id);
    setAutoAppendSent(cfg.auto_append_sent);
  };

  const sourceLabel = (src: DiscoverySource): string => {
    switch (src) {
      case "preset":
        return t("acct.sourcePreset");
      case "autoconfig_domain":
        return t("acct.sourceAutoconfigDomain");
      case "ispdb":
        return t("acct.sourceIspdb");
      case "dns_srv":
        return t("acct.sourceDnsSrv");
      case "dns_mx":
        return t("acct.sourceDnsMx");
      case "host_probe":
        return t("acct.sourceHostProbe");
    }
  };

  const tlsDisplay = (mode: "implicit_tls" | "start_tls"): string =>
    mode === "start_tls" ? "STARTTLS" : "SSL/TLS";

  const handleEmailChange = async (val: string) => {
    const prevDomain = email.trim().split("@")[1]?.toLowerCase() ?? "";
    const nextDomain = val.trim().split("@")[1]?.toLowerCase() ?? "";
    setEmail(val);
    setTestResult(null);
    setTestError(null);
    const seq = ++presetSeqRef.current;
    if (!manualTouchedRef.current && prevDomain !== nextDomain) {
      setDiscoveredConfig(null);
      setImapHost("");
      setImapPortDraft("993");
      setImapTls("implicit_tls");
      setSmtpHost("");
      setSmtpPortDraft("465");
      setSmtpTls("implicit_tls");
      setSendImapId(false);
      setAutoAppendSent(true);
    }
    if (val.includes("@")) {
      let preset: ProviderPreset | null = null;
      try {
        preset = await api.lookupPreset(val);
      } catch {
        return;
      }
      if (presetSeqRef.current !== seq) return;
      setMatchedPreset(preset);
      if (preset && !manualTouchedRef.current) {
        applyDiscoveredConfig({
          email: val.trim(),
          domain: nextDomain,
          source: "preset",
          provider_label: preset.label,
          imap_host: preset.imap_host,
          imap_port: preset.imap_port,
          imap_tls: preset.imap_tls,
          smtp_host: preset.smtp_host,
          smtp_port: preset.smtp_port,
          smtp_tls: preset.smtp_tls,
          send_imap_id: preset.send_imap_id,
          auto_append_sent: preset.auto_append_sent,
          requires_oauth: preset.requires_oauth,
          auth_hint: preset.auth_hint,
        });
      }
    } else {
      setMatchedPreset(null);
      if (!manualTouchedRef.current) {
        setDiscoveredConfig(null);
      }
    }
  };

  const handleDetectServers = async (silentOnSuccess = false) => {
    const cleanEmail = email.trim();
    if (!isValidRecipientEntry(cleanEmail)) {
      if (!silentOnSuccess) toast.error(t("acct.invalidEmail"));
      return;
    }
    setDetecting(true);
    setTestError(null);
    try {
      const cfg = await api.discoverMailConfig(cleanEmail);
      manualTouchedRef.current = false;
      applyDiscoveredConfig(cfg);
      if (!silentOnSuccess) {
        toast.success(t("acct.detectSuccess", { source: sourceLabel(cfg.source) }));
      }
    } catch (err) {
      if (!silentOnSuccess) {
        const msg = String(err) || t("acct.detectFailedFallback");
        setTestError(msg);
        toast.error(msg);
      }
    } finally {
      setDetecting(false);
    }
  };

  const handleTestConnection = async () => {
    if (!isValidRecipientEntry(email.trim())) {
      toast.error(t("acct.invalidEmail"));
      return;
    }
    const parsedImapPort = parseStrictPort(imapPortDraft);
    const parsedSmtpPort = parseStrictPort(smtpPortDraft);
    if (parsedImapPort === null || parsedSmtpPort === null) {
      toast.error(t("acct.invalidPort"));
      return;
    }
    if (!editingAccount && isPersonalOauth) {
      const msg = t("acct.oauthPersonalNotice");
      setTestError(msg);
      toast.error(msg);
      return;
    }
    setTestingConn(true);
    setTestResult(null);
    setTestError(null);
    try {
      const res = await api.testImapConnection({
        account_id: editingAccount?.id ?? null,
        email: email.trim(),
        password: password || undefined,
        imap_host: imapHost.trim() || undefined,
        imap_port: parsedImapPort,
        imap_tls: imapTls,
        send_imap_id: sendImapId,
        smtp_host: smtpHost.trim() || undefined,
        smtp_port: parsedSmtpPort,
        smtp_tls: smtpTls,
        try_smtp_fallback: false,
      });
      setTestResult(res);
      if (res.smtp_tested && !res.smtp_ok) {
        const msg = res.smtp_error ?? t("acct.smtpFailed", { err: t("common.unknownError") });
        setTestError(msg);
        toast.error(msg);
      } else {
        toast.success(t("acct.testSuccess", { count: res.folder_count }));
      }
    } catch (err) {
      const msg = requiresOauth ? t("acct.oauthPersonalNotice") : String(err);
      setTestError(msg);
      toast.error(msg);
    } finally {
      setTestingConn(false);
    }
  };

  const handleAutoSetupAndAdd = async () => {
    const cleanEmail = email.trim();
    if (!isValidRecipientEntry(cleanEmail)) {
      toast.error(t("acct.invalidEmail"));
      return;
    }
    if (isPersonalOauth) {
      const msg = t("acct.oauthPersonalNotice");
      setTestError(msg);
      toast.error(msg);
      return;
    }
    if (!password.trim()) {
      toast.error(t("acct.needPassword"));
      return;
    }

    setBusy(true);
    setTestResult(null);
    setTestError(null);

    try {
      let activeCfg = discoveredConfig;
      const needsDiscover =
        !activeCfg ||
        activeCfg.email.toLowerCase() !== cleanEmail.toLowerCase() ||
        !imapHost.trim() ||
        !smtpHost.trim();

      let curImapHost = imapHost.trim();
      let curImapPort = parseStrictPort(imapPortDraft) ?? 993;
      let curImapTls: "implicit_tls" | "start_tls" = imapTls;
      let curSmtpHost = smtpHost.trim();
      let curSmtpPort = parseStrictPort(smtpPortDraft) ?? 465;
      let curSmtpTls: "implicit_tls" | "start_tls" = smtpTls;
      let curSendImapId = sendImapId;
      let curAutoAppendSent = autoAppendSent;

      if (needsDiscover) {
        setAutoStage("discovering");
        try {
          activeCfg = await api.discoverMailConfig(cleanEmail);
          manualTouchedRef.current = false;
          applyDiscoveredConfig(activeCfg);
          curImapHost = activeCfg.imap_host;
          curImapPort = activeCfg.imap_port;
          curImapTls = activeCfg.imap_tls === "start_tls" ? "start_tls" : "implicit_tls";
          curSmtpHost = activeCfg.smtp_host;
          curSmtpPort = activeCfg.smtp_port;
          curSmtpTls = activeCfg.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls";
          curSendImapId = activeCfg.send_imap_id;
          curAutoAppendSent = activeCfg.auto_append_sent;
          if (activeCfg.requires_oauth && activeCfg.source === "preset") {
            const msg = t("acct.oauthPersonalNotice");
            setTestError(msg);
            toast.error(msg);
            return;
          }
        } catch (err) {
          const msg = String(err);
          setTestError(msg);
          setManualExpanded(true);
          toast.error(msg);
          return;
        }
      }

      setAutoStage("verifying");
      let verifyRes: ImapConnectionTestResult;
      try {
        verifyRes = await api.testImapConnection({
          account_id: null,
          email: cleanEmail,
          password,
          imap_host: curImapHost,
          imap_port: curImapPort,
          imap_tls: curImapTls,
          send_imap_id: curSendImapId,
          smtp_host: curSmtpHost,
          smtp_port: curSmtpPort,
          smtp_tls: curSmtpTls,
          try_smtp_fallback: true,
        });
      } catch (err) {
        const rawErr = String(err);
        const isOauthCfg = Boolean(activeCfg?.requires_oauth || requiresOauth);
        const msg = isOauthCfg
          ? t("acct.oauthPersonalNotice")
          : `${rawErr} (${t("acct.verifyFailedExpandHint")})`;
        setTestError(msg);
        if (!isOauthCfg) setManualExpanded(true);
        toast.error(msg);
        return;
      }

      if (verifyRes.resolved_smtp_port && verifyRes.resolved_smtp_tls) {
        const nextSmtpTls = verifyRes.resolved_smtp_tls === "start_tls" ? "start_tls" : "implicit_tls";
        if (verifyRes.resolved_smtp_port !== curSmtpPort || nextSmtpTls !== curSmtpTls) {
          curSmtpPort = verifyRes.resolved_smtp_port;
          curSmtpTls = nextSmtpTls;
          setSmtpPortDraft(String(curSmtpPort));
          setSmtpTls(curSmtpTls);
          toast.info(t("acct.smtpFallbackSwitched", { port: curSmtpPort, tls: tlsDisplay(curSmtpTls) }));
        }
      }

      setTestResult(verifyRes);
      if (verifyRes.smtp_tested && !verifyRes.smtp_ok) {
        const isOauthCfg = Boolean(activeCfg?.requires_oauth || requiresOauth);
        const baseErr = verifyRes.smtp_error ?? t("acct.smtpFailed", { err: t("common.unknownError") });
        const msg = isOauthCfg
          ? t("acct.oauthPersonalNotice")
          : `${baseErr} (${t("acct.verifyFailedExpandHint")})`;
        setTestError(msg);
        if (!isOauthCfg) setManualExpanded(true);
        toast.error(msg);
        return;
      }

      setAutoStage("saving");
      const acct = await api.addImapAccount({
        email: cleanEmail,
        display_name: displayName.trim() || cleanEmail.split("@")[0],
        password,
        imap_host: curImapHost,
        imap_port: curImapPort,
        imap_tls: curImapTls,
        smtp_host: curSmtpHost,
        smtp_port: curSmtpPort,
        smtp_tls: curSmtpTls,
        send_imap_id: curSendImapId,
        auto_append_sent: curAutoAppendSent,
        sync_policy: syncPolicyDraft,
      });
      toast.success(t("acct.autoAddedVerified", { email: acct.email }));
      resetAccountForm();
      onPolicySaved?.();
      onDataChanged();
    } catch (err) {
      const msg = t("acct.addFailed", { err: String(err) });
      setTestError(msg);
      toast.error(msg);
    } finally {
      setAutoStage(null);
      setBusy(false);
    }
  };

  const handleSaveAccount = async () => {
    if (editingAccount) {
      const isImap = editingAccount.kind === "imap";
      const parsedImapPort = isImap ? parseStrictPort(imapPortDraft) : undefined;
      const parsedSmtpPort = isImap ? parseStrictPort(smtpPortDraft) : undefined;
      if (isImap && (parsedImapPort === null || parsedSmtpPort === null)) {
        toast.error(t("acct.invalidPort"));
        return;
      }
      const buildRoleOverridesPayload = (): FolderRoleOverride[] | null => {
        const out: FolderRoleOverride[] = [];
        const seen = new Set<string>();
        for (const r of SPECIAL_FOLDER_ROLES) {
          const fid = roleOverridesDraft[r]?.trim();
          if (!fid) continue;
          if (seen.has(fid)) {
            toast.error(t("accounts.specialFoldersDuplicateErr"));
            return null;
          }
          seen.add(fid);
          out.push({ role: r, folder_id: fid });
        }
        return out;
      };
      const overridesPayload = isImap ? buildRoleOverridesPayload() : [];
      if (isImap && overridesPayload === null) {
        return;
      }
      setBusy(true);
      try {
        const updated = await api.updateImapAccount({
          id: editingAccount.id,
          display_name: displayName.trim() || editingAccount.email.split("@")[0],
          password: password || undefined,
          imap_host: isImap ? imapHost.trim() || undefined : undefined,
          imap_port: parsedImapPort ?? undefined,
          imap_tls: isImap ? imapTls : undefined,
          smtp_host: isImap ? smtpHost.trim() || undefined : undefined,
          smtp_port: parsedSmtpPort ?? undefined,
          smtp_tls: isImap ? smtpTls : undefined,
          send_imap_id: isImap ? sendImapId : undefined,
          auto_append_sent: isImap ? autoAppendSent : undefined,
          sync_policy: isImap ? { ...syncPolicyDraft, account_id: editingAccount.id } : undefined,
        });
        if (isImap && overridesPayload) {
          await api.setFolderRoleOverrides(editingAccount.id, overridesPayload);
        }
        toast.success(t("acct.updated", { email: updated.email }));
        resetAccountForm();
        onPolicySaved?.();
        onDataChanged();
      } catch (err) {
        toast.error(t("acct.updateFailed", { err: String(err) }));
      } finally {
        setBusy(false);
      }
      return;
    }

    const cleanEmail = email.trim();
    if (!isValidRecipientEntry(cleanEmail)) {
      toast.error(t("acct.invalidEmail"));
      return;
    }
    if (!password.trim()) {
      toast.error(t("acct.needPassword"));
      return;
    }
    const parsedImapPort = parseStrictPort(imapPortDraft);
    const parsedSmtpPort = parseStrictPort(smtpPortDraft);
    if (parsedImapPort === null || parsedSmtpPort === null) {
      toast.error(t("acct.invalidPort"));
      return;
    }
    setBusy(true);
    try {
      const acct = await api.addImapAccount({
        email: cleanEmail,
        display_name: displayName.trim() || cleanEmail.split("@")[0],
        password,
        imap_host: imapHost.trim() || undefined,
        imap_port: parsedImapPort,
        imap_tls: imapTls,
        smtp_host: smtpHost.trim() || undefined,
        smtp_port: parsedSmtpPort,
        smtp_tls: smtpTls,
        send_imap_id: sendImapId,
        auto_append_sent: autoAppendSent,
        sync_policy: syncPolicyDraft,
      });
      toast.success(t("acct.added", { email: acct.email }));
      resetAccountForm();
      onPolicySaved?.();
      onDataChanged();
    } catch (err) {
      toast.error(t("acct.addFailed", { err: String(err) }));
    } finally {
      setBusy(false);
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
        resetAccountForm();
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
      toast.success(t("acct.rebuildDone", { imported: stats.imported }));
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
  const localizedPreset = matchedPreset ? localizePreset(matchedPreset, lang) : null;
  const activeDomain = email.trim().split("@")[1]?.toLowerCase() ?? "";
  const requiresOauth = Boolean(matchedPreset?.requires_oauth || discoveredConfig?.requires_oauth);
  const isPersonalOauth = Boolean(
    matchedPreset?.requires_oauth || (discoveredConfig?.source === "preset" && discoveredConfig.requires_oauth),
  );
  const effectiveLabel =
    localizedPreset?.label ?? discoveredConfig?.provider_label ?? null;
  const effectiveAuthHint =
    requiresOauth && !isPersonalOauth
      ? t("acct.oauthM365Hint")
      : (localizedPreset?.auth_hint ?? discoveredConfig?.auth_hint ?? null);
  const showManualSection = editingAccount ? editingAccount.kind === "imap" : manualExpanded;

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Server size={15} strokeWidth={1.75} />
          <span>{t("acct.headerTitle")}</span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            type="button"
            className={`rf-btn-secondary${section === "accounts" ? " active" : ""}`}
            onClick={() => onChangeSection("accounts")}
          >
            <MailPlus size={13} />
            <span>{t("acct.tabAccounts")}</span>
          </button>
          <button
            type="button"
            className={`rf-btn-secondary${section === "archive" ? " active" : ""}`}
            onClick={() => onChangeSection("archive")}
          >
            <FolderInput size={13} />
            <span>{t("acct.tabArchive")}</span>
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {section === "accounts" ? (
          <div className="rf-page-stack">
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{t("acct.configuredList", { count: accounts.length })}</span>
                {!showAccountForm && (
                  <button
                    type="button"
                    className="rf-btn-primary"
                    onClick={() => {
                      resetAccountForm();
                      setAccountFormOpen(true);
                    }}
                  >
                    <MailPlus size={13} />
                    <span>{t("acct.addTitle")}</span>
                  </button>
                )}
              </div>
              {accounts.length === 0 && (
                <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>
                  {t("acct.addSubtitle")}
                </div>
              )}
              {accounts.map((a) => (
                <div key={a.id} className="rf-rule-row">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                    <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                      <strong style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                        {a.display_name}
                      </strong>
                      <span className="rf-badge-tag">
                        {a.kind === "local_archive" ? t("reading.localArchiveTag") : "IMAP+SMTP"}
                      </span>
                      {a.kind === "imap" && syncPolicies?.[a.id] && (() => {
                        const sp = syncPolicies[a.id];
                        const winMap: Record<SyncTimeWindow, string> = {
                          all: t("accounts.syncWindowAll"),
                          days7: t("accounts.syncWindowDays7"),
                          days30: t("accounts.syncWindowDays30"),
                          days90: t("accounts.syncWindowDays90"),
                          days180: t("accounts.syncWindowDays180"),
                          days365: t("accounts.syncWindowDays365"),
                          since_date: sp.since_date || t("accounts.syncWindowSinceDate"),
                          new_only: t("accounts.syncWindowNewOnly"),
                        };
                        const scopeMap: Record<SyncDownloadScope, string> = {
                          headers_only: t("accounts.syncScopeHeadersOnly"),
                          body_only: t("accounts.syncScopeBodyOnly"),
                          full: t("accounts.syncScopeFull"),
                        };
                        return (
                          <span className="rf-badge-tag">
                            {!sp.auto_sync_enabled
                              ? t("accounts.syncBadgeDisabled")
                              : t("accounts.syncBadgeSummary", {
                                  window: winMap[sp.time_window],
                                  scope: scopeMap[sp.download_scope],
                                })}
                          </span>
                        );
                      })()}
                    </div>
                    <div style={{ display: "inline-flex", alignItems: "center", gap: 4, flexShrink: 0 }}>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        onClick={() => startEditAccount(a)}
                        title={t("acct.editAccountTip")}
                      >
                        <Pencil size={12} />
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
                        <Trash2 size={12} />
                        <span>{t("common.delete")}</span>
                      </button>
                    </div>
                  </div>
                  <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                    {a.email}
                  </div>
                  {a.kind === "imap" && (
                    <>
                      <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                        IMAP {a.imap_host}:{a.imap_port} · SMTP {a.smtp_host}:{a.smtp_port}
                      </div>
                      <div style={{ marginTop: 8, display: "flex", flexDirection: "column", gap: 6 }}>
                        <label style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                          {t("acct.sendSigLabel")}
                        </label>
                        <div style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                          {t("acct.sigLegacyHint")}
                        </div>
                        <textarea
                          className="rf-input"
                          rows={2}
                          style={{ height: "auto", padding: "6px 8px", resize: "vertical" }}
                          value={sigDrafts[a.id] ?? signatures[a.id] ?? ""}
                          onChange={(e) =>
                            setSigDrafts((prev) => ({
                              ...prev,
                              [a.id]: e.target.value,
                            }))
                          }
                          placeholder={t("acct.sendSigPlaceholder")}
                        />
                        <div style={{ display: "flex", justifyContent: "flex-end" }}>
                          <button
                            type="button"
                            className="rf-btn-secondary"
                            disabled={savingSigId === a.id}
                            onClick={() => {
                              const text = sigDrafts[a.id] ?? signatures[a.id] ?? "";
                              setSavingSigId(a.id);
                              void api
                                .setAccountSignature(a.id, text)
                                .then(() => {
                                  toast.success(t("acct.sigSaved"));
                                  onSignatureSaved();
                                })
                                .catch((err) => {
                                  toast.error(t("acct.saveSigFailed", { err: String(err) }));
                                })
                                .finally(() => {
                                  setSavingSigId(null);
                                });
                            }}
                          >
                            {savingSigId === a.id ? t("common.saving") : t("acct.saveSigBtn")}
                          </button>
                        </div>
                      </div>
                    </>
                  )}
                </div>
              ))}
            </div>

            {showAccountForm && (
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>
                  {editingAccount
                    ? t("acct.editTitle", { email: editingAccount.email })
                    : t("acct.addTitle")}
                </span>
                {(editingAccount || accounts.length > 0) && (
                  <button type="button" className="rf-btn-secondary" onClick={resetAccountForm}>
                    {editingAccount ? t("contacts.cancelEdit") : t("common.cancel")}
                  </button>
                )}
              </div>
              {!editingAccount && (
                <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                  {t("acct.addSubtitle")}
                </div>
              )}
              <div className="rf-field">
                <label>{t("acct.emailLabel")}</label>
                <input
                  type="email"
                  className="rf-input"
                  value={email}
                  disabled={Boolean(editingAccount) || busy}
                  onChange={(e) => void handleEmailChange(e.target.value)}
                  placeholder={t("acct.emailPlaceholder")}
                />
              </div>
              {(!editingAccount || editingAccount.kind === "imap") && (
                <div className="rf-field">
                  <label>{t("acct.passwordLabel")}</label>
                  <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                    <input
                      type={showPassword ? "text" : "password"}
                      className="rf-input"
                      style={{ flex: 1, minWidth: 0 }}
                      value={password}
                      disabled={busy}
                      onChange={(e) => setPassword(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && !busy && !testingConn) {
                          e.preventDefault();
                          if (editingAccount || manualExpanded) {
                            void handleSaveAccount();
                          } else {
                            void handleAutoSetupAndAdd();
                          }
                        }
                      }}
                      placeholder={editingAccount ? t("acct.passwordKeepHint") : t("acct.passwordPlaceholder")}
                    />
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      aria-label={showPassword ? t("acct.hidePassword") : t("acct.showPassword")}
                      title={showPassword ? t("acct.hidePassword") : t("acct.showPassword")}
                      onClick={() => setShowPassword((v) => !v)}
                      style={{ padding: "0 8px", flexShrink: 0 }}
                    >
                      {showPassword ? <EyeOff size={14} /> : <Eye size={14} />}
                    </button>
                  </div>
                </div>
              )}
              <div className="rf-field">
                <label>{t("acct.displayNameLabel")}</label>
                <input
                  className="rf-input"
                  value={displayName}
                  disabled={busy}
                  onChange={(e) => setDisplayName(e.target.value)}
                  placeholder={t("acct.displayNamePlaceholder")}
                />
              </div>
              {!editingAccount && discoveredConfig && (
                <div
                  style={{
                    fontSize: 11.5,
                    color: "var(--ink-secondary)",
                    padding: "8px 10px",
                    border: "1px solid var(--edge)",
                    borderRadius: 4,
                    background: "var(--surface-1)",
                    display: "flex",
                    flexDirection: "column",
                    gap: 4,
                  }}
                >
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                    <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                      <span style={{ color: "var(--ink-primary)", fontWeight: 600 }}>
                        {effectiveLabel
                          ? t("acct.matchedPresetPrefix", { label: effectiveLabel })
                          : t("acct.detectedSummary", { source: sourceLabel(discoveredConfig.source) })}
                      </span>
                      <span className="rf-badge-tag">{sourceLabel(discoveredConfig.source)}</span>
                    </div>
                    {!manualExpanded && (
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        style={{ height: 22, padding: "0 8px", fontSize: 11 }}
                        onClick={() => setManualExpanded(true)}
                      >
                        {t("acct.modifyServersBtn")}
                      </button>
                    )}
                  </div>
                  {imapHost.trim() && smtpHost.trim() && (
                    <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                      IMAP {imapHost}:{imapPortDraft} ({tlsDisplay(imapTls)}) · SMTP {smtpHost}:{smtpPortDraft} ({tlsDisplay(smtpTls)})
                    </div>
                  )}
                  {effectiveAuthHint && (
                    <div
                      style={{
                        lineHeight: 1.45,
                        color: requiresOauth ? "var(--status-danger)" : undefined,
                      }}
                    >
                      {effectiveAuthHint}
                    </div>
                  )}
                </div>
              )}
              {!editingAccount && (
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 8,
                    paddingTop: 2,
                  }}
                >
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    style={{ fontSize: 11.5 }}
                    aria-expanded={manualExpanded}
                    onClick={() => {
                      const next = !manualExpanded;
                      setManualExpanded(next);
                      if (next && !imapHost.trim() && !smtpHost.trim() && isValidRecipientEntry(email.trim())) {
                        void handleDetectServers(true);
                      }
                    }}
                  >
                    {manualExpanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                    <span>{manualExpanded ? t("acct.manualToggleClose") : t("acct.manualToggleOpen")}</span>
                  </button>
                  {manualExpanded && (
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      style={{ fontSize: 11.5 }}
                      disabled={detecting || busy}
                      onClick={() => void handleDetectServers(false)}
                    >
                      <RefreshCw size={12} className={detecting ? "spin" : undefined} />
                      <span>{detecting ? t("acct.detectingServers") : t("acct.detectServersBtn")}</span>
                    </button>
                  )}
                </div>
              )}
              {showManualSection && (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 8,
                    padding: editingAccount ? 0 : "10px",
                    border: editingAccount ? "none" : "1px solid var(--edge)",
                    borderRadius: 4,
                    background: editingAccount ? "transparent" : "var(--surface-1)",
                  }}
                >
                  <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) 78px 112px", gap: 8 }}>
                    <div className="rf-field" style={{ minWidth: 0 }}>
                      <label>{t("acct.imapHost")}</label>
                      <input
                        className="rf-input mono"
                        value={imapHost}
                        onChange={(e) => {
                          manualTouchedRef.current = true;
                          setImapHost(e.target.value);
                        }}
                        placeholder="imap.qq.com"
                      />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.port")}</label>
                      <input
                        type="number"
                        min={1}
                        max={65535}
                        className="rf-input mono tabular"
                        value={imapPortDraft}
                        onChange={(e) => {
                          manualTouchedRef.current = true;
                          setImapPortDraft(e.target.value);
                        }}
                      />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.tlsMode")}</label>
                      <select
                        className="rf-input"
                        value={imapTls}
                        onChange={(e) => {
                          manualTouchedRef.current = true;
                          setImapTls(e.target.value === "start_tls" ? "start_tls" : "implicit_tls");
                        }}
                      >
                        <option value="implicit_tls">SSL/TLS</option>
                        <option value="start_tls">STARTTLS</option>
                      </select>
                    </div>
                  </div>
                  <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) 78px 112px", gap: 8 }}>
                    <div className="rf-field" style={{ minWidth: 0 }}>
                      <label>{t("acct.smtpHost")}</label>
                      <input
                        className="rf-input mono"
                        value={smtpHost}
                        onChange={(e) => {
                          manualTouchedRef.current = true;
                          setSmtpHost(e.target.value);
                        }}
                        placeholder="smtp.qq.com"
                      />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.port")}</label>
                      <input
                        type="number"
                        min={1}
                        max={65535}
                        className="rf-input mono tabular"
                        value={smtpPortDraft}
                        onChange={(e) => {
                          manualTouchedRef.current = true;
                          setSmtpPortDraft(e.target.value);
                        }}
                      />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.tlsMode")}</label>
                      <select
                        className="rf-input"
                        value={smtpTls}
                        onChange={(e) => {
                          manualTouchedRef.current = true;
                          setSmtpTls(e.target.value === "start_tls" ? "start_tls" : "implicit_tls");
                        }}
                      >
                        <option value="implicit_tls">SSL/TLS</option>
                        <option value="start_tls">STARTTLS</option>
                      </select>
                    </div>
                  </div>
                  <label className="rf-toggle-row">
                    <span>{t("acct.sendImapId")}</span>
                    <input type="checkbox" checked={sendImapId} onChange={(e) => setSendImapId(e.target.checked)} />
                  </label>
                  <label className="rf-toggle-row">
                    <span>{t("acct.autoAppendSent")}</span>
                    <input type="checkbox" checked={autoAppendSent} onChange={(e) => setAutoAppendSent(e.target.checked)} />
                  </label>
                </div>
              )}

              {(!editingAccount || editingAccount.kind === "imap") && (() => {
                const activePreset = detectSyncPreset(syncPolicyDraft);
                const applyPreset = (id: Exclude<SyncPresetId, "custom">) => {
                  setSyncPolicyDraft((prev) => {
                    const base = { ...prev };
                    if (id === "skip") {
                      return {
                        ...base,
                        auto_sync_enabled: false,
                        time_window: "new_only",
                        since_date: null,
                        download_scope: "full",
                      };
                    }
                    if (id === "light") {
                      return {
                        ...base,
                        auto_sync_enabled: true,
                        time_window: "days30",
                        since_date: null,
                        download_scope: "body_only",
                        max_auto_download_mb: 10,
                      };
                    }
                    if (id === "balanced") {
                      return {
                        ...base,
                        auto_sync_enabled: true,
                        time_window: "days90",
                        since_date: null,
                        download_scope: "full",
                        max_auto_download_mb: 10,
                      };
                    }
                    if (id === "headers") {
                      return {
                        ...base,
                        auto_sync_enabled: true,
                        time_window: "days30",
                        since_date: null,
                        download_scope: "headers_only",
                        hydrate_on_open: "auto_body",
                      };
                    }
                    return {
                      ...base,
                      auto_sync_enabled: true,
                      time_window: "all",
                      since_date: null,
                      download_scope: "full",
                      max_auto_download_mb: 0,
                    };
                  });
                };
                const presets: { id: Exclude<SyncPresetId, "custom">; label: string; desc: string }[] = [
                  { id: "skip", label: t("accounts.syncPresetSkipLabel"), desc: t("accounts.syncPresetSkipDesc") },
                  { id: "light", label: t("accounts.syncPresetLightLabel"), desc: t("accounts.syncPresetLightDesc") },
                  { id: "balanced", label: t("accounts.syncPresetBalancedLabel"), desc: t("accounts.syncPresetBalancedDesc") },
                  { id: "full", label: t("accounts.syncPresetFullLabel"), desc: t("accounts.syncPresetFullDesc") },
                  { id: "headers", label: t("accounts.syncPresetHeadersLabel"), desc: t("accounts.syncPresetHeadersDesc") },
                ];
                const acctFolders = editingAccount
                  ? folders.filter((f) => f.account_id === editingAccount.id)
                  : [];
                const showPolicyBody = Boolean(editingAccount) || syncPolicyExpanded;
                return (
                  <div
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      gap: 10,
                      padding: "10px 0",
                      borderTop: "1px solid var(--edge)",
                      borderBottom: "1px solid var(--edge)",
                    }}
                  >
                    <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                      <button
                        type="button"
                        onClick={() => !editingAccount && setSyncPolicyExpanded((v) => !v)}
                        aria-expanded={showPolicyBody}
                        style={{
                          border: 0,
                          background: "transparent",
                          padding: 0,
                          cursor: editingAccount ? "default" : "pointer",
                          color: "inherit",
                          textAlign: "left",
                          display: "inline-flex",
                          alignItems: "center",
                          gap: 6,
                        }}
                      >
                        {!editingAccount && (
                          showPolicyBody ? <ChevronDown size={13} /> : <ChevronRight size={13} />
                        )}
                        <div>
                          <strong style={{ fontSize: 12.5 }}>{t("accounts.syncPolicyTitle")}</strong>
                          <div style={{ fontSize: 11.5, color: "var(--ink-secondary)", marginTop: 2 }}>
                            {t("accounts.syncPolicyDesc")}
                          </div>
                        </div>
                      </button>
                      {editingAccount && (
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          style={{ height: 26, fontSize: 11.5 }}
                          disabled={savingPolicy}
                          onClick={() => {
                            setSavingPolicy(true);
                            void api
                              .saveAccountSyncPolicy({ ...syncPolicyDraft, account_id: editingAccount.id })
                              .then((saved) => {
                                setSyncPolicyDraft(saved);
                                onPolicySaved?.();
                                toast.success(t("accounts.syncPolicySaved"));
                              })
                              .catch((err) => {
                                toast.error(t("accounts.syncPolicySaveFailed", { err: String(err) }));
                              })
                              .finally(() => setSavingPolicy(false));
                          }}
                        >
                          {savingPolicy ? t("common.saving") : t("accounts.syncPolicySaveBtn")}
                        </button>
                      )}
                    </div>

                    {showPolicyBody && (
                    <>
                    <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
                      {presets.map((p) => (
                        <button
                          key={p.id}
                          type="button"
                          className={`rf-chip${activePreset === p.id ? " active" : ""}`}
                          aria-pressed={activePreset === p.id}
                          title={p.desc}
                          onClick={() => applyPreset(p.id)}
                        >
                          {p.label}
                        </button>
                      ))}
                    </div>
                    {activePreset !== "custom" && (
                      <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                        {presets.find((p) => p.id === activePreset)?.desc}
                      </div>
                    )}

                    <label className="rf-toggle-row">
                      <span>{t("accounts.syncAutoEnabled")}</span>
                      <input
                        type="checkbox"
                        checked={syncPolicyDraft.auto_sync_enabled}
                        onChange={(e) =>
                          setSyncPolicyDraft((prev) => ({ ...prev, auto_sync_enabled: e.target.checked }))
                        }
                      />
                    </label>
                    {!syncPolicyDraft.auto_sync_enabled && (
                      <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                        {t("accounts.syncAutoDisabledHint")}
                      </div>
                    )}

                    <div className="rf-field-grid">
                      <div className="rf-field">
                        <label>{t("accounts.syncTimeWindowLabel")}</label>
                        <select
                          className="rf-input"
                          value={syncPolicyDraft.time_window}
                          onChange={(e) => {
                            const tw = e.target.value as SyncTimeWindow;
                            setSyncPolicyDraft((prev) => ({
                              ...prev,
                              time_window: tw,
                              since_date:
                                tw === "since_date"
                                  ? prev.since_date || new Date().toISOString().slice(0, 10)
                                  : null,
                            }));
                          }}
                        >
                          <option value="all">{t("accounts.syncWindowAll")}</option>
                          <option value="days7">{t("accounts.syncWindowDays7")}</option>
                          <option value="days30">{t("accounts.syncWindowDays30")}</option>
                          <option value="days90">{t("accounts.syncWindowDays90")}</option>
                          <option value="days180">{t("accounts.syncWindowDays180")}</option>
                          <option value="days365">{t("accounts.syncWindowDays365")}</option>
                          <option value="since_date">{t("accounts.syncWindowSinceDate")}</option>
                          <option value="new_only">{t("accounts.syncWindowNewOnly")}</option>
                        </select>
                      </div>

                      <div className="rf-field">
                        <label>{t("accounts.syncDownloadScopeLabel")}</label>
                        <select
                          className="rf-input"
                          value={syncPolicyDraft.download_scope}
                          onChange={(e) =>
                            setSyncPolicyDraft((prev) => ({
                              ...prev,
                              download_scope: e.target.value as SyncDownloadScope,
                            }))
                          }
                        >
                          <option value="headers_only">{t("accounts.syncScopeHeadersOnly")}</option>
                          <option value="body_only">{t("accounts.syncScopeBodyOnly")}</option>
                          <option value="full">{t("accounts.syncScopeFull")}</option>
                        </select>
                      </div>
                    </div>

                    {syncPolicyDraft.time_window === "since_date" && (
                      <div className="rf-field">
                        <label>{t("accounts.syncSinceDateLabel")}</label>
                        <input
                          className="rf-input"
                          type="date"
                          value={syncPolicyDraft.since_date ?? ""}
                          onChange={(e) =>
                            setSyncPolicyDraft((prev) => ({ ...prev, since_date: e.target.value || null }))
                          }
                        />
                      </div>
                    )}

                    <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                      {syncPolicyDraft.download_scope === "headers_only"
                        ? t("accounts.syncScopeHeadersDesc")
                        : syncPolicyDraft.download_scope === "body_only"
                          ? t("accounts.syncScopeBodyDesc")
                          : t("accounts.syncScopeFullDesc")}
                    </div>

                    <div>
                      <button
                        type="button"
                        className="rf-nav-item"
                        style={{ height: 24, padding: "0 2px", fontSize: 12 }}
                        onClick={() => setSyncAdvancedOpen((v) => !v)}
                      >
                        <span className="rf-nav-left">
                          {syncAdvancedOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                          <span>
                            {syncAdvancedOpen
                              ? t("accounts.syncAdvancedToggleHide")
                              : t("accounts.syncAdvancedToggleShow")}
                          </span>
                        </span>
                      </button>
                    </div>

                    {syncAdvancedOpen && (
                      <div style={{ display: "flex", flexDirection: "column", gap: 10, paddingTop: 4, borderTop: "1px solid var(--edge)" }}>
                        <div className="rf-field-grid">
                          <div className="rf-field">
                            <label>{t("accounts.syncMaxDownloadMbLabel")}</label>
                            <input
                              className="rf-input mono tabular"
                              type="number"
                              min={0}
                              value={syncPolicyDraft.max_auto_download_mb}
                              onChange={(e) =>
                                setSyncPolicyDraft((prev) => ({
                                  ...prev,
                                  max_auto_download_mb: Math.max(0, Number.parseInt(e.target.value, 10) || 0),
                                }))
                              }
                            />
                            <span style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                              {t("accounts.syncMaxDownloadMbHint")}
                            </span>
                          </div>
                          <div className="rf-field">
                            <label>{t("accounts.syncInlineKbLabel")}</label>
                            <input
                              className="rf-input mono tabular"
                              type="number"
                              min={0}
                              value={syncPolicyDraft.download_inline_images_kb}
                              onChange={(e) =>
                                setSyncPolicyDraft((prev) => ({
                                  ...prev,
                                  download_inline_images_kb: Math.max(0, Number.parseInt(e.target.value, 10) || 0),
                                }))
                              }
                            />
                            <span style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                              {t("accounts.syncInlineKbHint")}
                            </span>
                          </div>
                        </div>

                        <div className="rf-field-grid">
                          <div className="rf-field">
                            <label>{t("accounts.syncHydrateOnOpenLabel")}</label>
                            <select
                              className="rf-input"
                              value={syncPolicyDraft.hydrate_on_open}
                              onChange={(e) =>
                                setSyncPolicyDraft((prev) => ({
                                  ...prev,
                                  hydrate_on_open: e.target.value as HydrateOnOpen,
                                }))
                              }
                            >
                              <option value="auto_body">{t("accounts.syncHydrateAutoBody")}</option>
                              <option value="auto_full">{t("accounts.syncHydrateAutoFull")}</option>
                              <option value="manual">{t("accounts.syncHydrateManual")}</option>
                            </select>
                          </div>
                          <div className="rf-field">
                            <label>{t("accounts.syncRetentionLabel")}</label>
                            <select
                              className="rf-input"
                              value={syncPolicyDraft.retention_policy}
                              onChange={(e) =>
                                setSyncPolicyDraft((prev) => ({
                                  ...prev,
                                  retention_policy: e.target.value as RetentionPolicy,
                                }))
                              }
                            >
                              <option value="keep_local">{t("accounts.syncRetentionKeepLocal")}</option>
                              <option value="prune_to_headers">{t("accounts.syncRetentionPruneToHeaders")}</option>
                              <option value="prune_local">{t("accounts.syncRetentionPruneLocal")}</option>
                            </select>
                          </div>
                        </div>
                        <div style={{ fontSize: 11, color: "var(--ink-secondary)" }}>
                          {t("accounts.syncRetentionSafetyNote")}
                        </div>

                        <div className="rf-field-grid">
                          <div className="rf-field">
                            <label>{t("accounts.syncMaxPerFolderLabel")}</label>
                            <input
                              className="rf-input mono tabular"
                              type="number"
                              min={10}
                              value={syncPolicyDraft.max_messages_per_folder}
                              onChange={(e) =>
                                setSyncPolicyDraft((prev) => ({
                                  ...prev,
                                  max_messages_per_folder: Math.max(10, Number.parseInt(e.target.value, 10) || 10),
                                }))
                              }
                            />
                          </div>
                          <div className="rf-field">
                            <label>{t("accounts.syncIntervalMinsLabel")}</label>
                            <input
                              className="rf-input mono tabular"
                              type="number"
                              min={0}
                              value={syncPolicyDraft.sync_interval_mins}
                              onChange={(e) =>
                                setSyncPolicyDraft((prev) => ({
                                  ...prev,
                                  sync_interval_mins: Math.max(0, Number.parseInt(e.target.value, 10) || 0),
                                }))
                              }
                            />
                            <span style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                              {t("accounts.syncIntervalMinsHint")}
                            </span>
                          </div>
                        </div>

                        <label className="rf-toggle-row">
                          <span>{t("accounts.syncJunkTrashLabel")}</span>
                          <input
                            type="checkbox"
                            checked={syncPolicyDraft.sync_junk_and_trash}
                            onChange={(e) =>
                              setSyncPolicyDraft((prev) => ({ ...prev, sync_junk_and_trash: e.target.checked }))
                            }
                          />
                        </label>

                        <div className="rf-field">
                          <label>{t("accounts.syncExcludedFoldersLabel")}</label>
                          {acctFolders.length === 0 ? (
                            <div style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                              {t("accounts.syncExcludedFoldersEmpty")}
                            </div>
                          ) : (
                            <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
                              {acctFolders.map((f) => {
                                const excluded = syncPolicyDraft.excluded_folders.includes(f.imap_name);
                                return (
                                  <label key={f.id} style={{ display: "inline-flex", alignItems: "center", gap: 4, fontSize: 12 }}>
                                    <input
                                      type="checkbox"
                                      checked={excluded}
                                      onChange={(e) => {
                                        const check = e.target.checked;
                                        setSyncPolicyDraft((prev) => ({
                                          ...prev,
                                          excluded_folders: check
                                            ? Array.from(new Set([...prev.excluded_folders, f.imap_name]))
                                            : prev.excluded_folders.filter((n) => n !== f.imap_name),
                                        }));
                                      }}
                                    />
                                    <span>{localizeFolderName(f.role, f.display_name, lang)}</span>
                                  </label>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      </div>
                    )}
                    </>
                    )}
                  </div>
                );
              })()}
              {editingAccount && editingAccount.kind === "imap" && (() => {
                const selectableFolders = folders.filter(
                  (f) =>
                    f.account_id === editingAccount.id &&
                    f.role !== "inbox" &&
                    f.imap_name.toLowerCase() !== "inbox",
                );
                const roleLabelMap: Record<SpecialFolderRoleKey, string> = {
                  sent: t("accounts.specialRoleSent"),
                  drafts: t("accounts.specialRoleDrafts"),
                  trash: t("accounts.specialRoleTrash"),
                  junk: t("accounts.specialRoleJunk"),
                  archive: t("accounts.specialRoleArchive"),
                };
                const handleSaveRoleOverrides = () => {
                  const payload: FolderRoleOverride[] = [];
                  const seen = new Set<string>();
                  for (const r of SPECIAL_FOLDER_ROLES) {
                    const fid = roleOverridesDraft[r]?.trim();
                    if (!fid) continue;
                    if (seen.has(fid)) {
                      toast.error(t("accounts.specialFoldersDuplicateErr"));
                      return;
                    }
                    seen.add(fid);
                    payload.push({ role: r, folder_id: fid });
                  }
                  setSavingRoleOverrides(true);
                  void api
                    .setFolderRoleOverrides(editingAccount.id, payload)
                    .then((saved) => {
                      const next: Record<SpecialFolderRoleKey, string> = { ...EMPTY_ROLE_OVERRIDES };
                      for (const row of saved) {
                        if (SPECIAL_FOLDER_ROLES.includes(row.role as SpecialFolderRoleKey)) {
                          next[row.role as SpecialFolderRoleKey] = row.folder_id;
                        }
                      }
                      setRoleOverridesDraft(next);
                      onDataChanged();
                      toast.success(t("accounts.specialFoldersSaved"));
                    })
                    .catch((err) => {
                      toast.error(t("accounts.specialFoldersSaveFailed", { err: String(err) }));
                    })
                    .finally(() => setSavingRoleOverrides(false));
                };
                return (
                  <div
                    data-testid="special-folder-mapping-section"
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      gap: 10,
                      padding: "10px 0",
                      borderBottom: "1px solid var(--edge)",
                    }}
                  >
                    <div
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                        gap: 8,
                        flexWrap: "wrap",
                      }}
                    >
                      <div>
                        <strong style={{ fontSize: 12.5 }}>{t("accounts.specialFoldersTitle")}</strong>
                        <div style={{ fontSize: 11.5, color: "var(--ink-secondary)", marginTop: 2 }}>
                          {t("accounts.specialFoldersDesc")}
                        </div>
                      </div>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        style={{ height: 26, fontSize: 11.5 }}
                        disabled={savingRoleOverrides || selectableFolders.length === 0}
                        onClick={handleSaveRoleOverrides}
                      >
                        {savingRoleOverrides ? t("common.saving") : t("accounts.specialFoldersSaveBtn")}
                      </button>
                    </div>
                    {selectableFolders.length === 0 ? (
                      <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                        {t("accounts.specialFoldersEmpty")}
                      </div>
                    ) : (
                      <div
                        style={{
                          display: "grid",
                          gridTemplateColumns: "repeat(auto-fit, minmax(200px, 1fr))",
                          gap: 8,
                        }}
                      >
                        {SPECIAL_FOLDER_ROLES.map((roleKey) => {
                          const currentVal = roleOverridesDraft[roleKey] ?? "";
                          const usedByOther = new Set<string>(
                            SPECIAL_FOLDER_ROLES.filter((other) => other !== roleKey)
                              .map((other) => roleOverridesDraft[other])
                              .filter((v): v is string => Boolean(v)),
                          );
                          const selectId = `rf-special-role-${roleKey}`;
                          return (
                            <div className="rf-field" key={roleKey} style={{ minWidth: 0 }}>
                              <label htmlFor={selectId}>{roleLabelMap[roleKey]}</label>
                              <select
                                id={selectId}
                                className="rf-input"
                                value={currentVal}
                                onChange={(e) => {
                                  const val = e.target.value;
                                  if (val && usedByOther.has(val)) {
                                    toast.error(t("accounts.specialFoldersDuplicateErr"));
                                    return;
                                  }
                                  setRoleOverridesDraft((prev) => ({
                                    ...prev,
                                    [roleKey]: val,
                                  }));
                                }}
                              >
                                <option value="">{t("accounts.specialFoldersAuto")}</option>
                                {selectableFolders.map((f) => {
                                  const taken = usedByOther.has(f.id);
                                  const fullPath = f.display_name || f.imap_name;
                                  return (
                                    <option key={f.id} value={f.id} disabled={taken}>
                                      {taken
                                        ? `${fullPath}${t("accounts.specialFoldersInUseSuffix")}`
                                        : fullPath}
                                    </option>
                                  );
                                })}
                              </select>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                );
              })()}
              {autoStage && (
                <div
                  role="status"
                  aria-live="polite"
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 8,
                    fontSize: 12,
                    padding: "8px 10px",
                    border: "1px solid var(--edge)",
                    borderRadius: 4,
                    background: "var(--surface-1)",
                    color: "var(--ink-primary)",
                  }}
                >
                  <Loader2 size={13} className="spin" />
                  <span>
                    {autoStage === "discovering"
                      ? t("acct.stageDiscovering", { domain: activeDomain || email.trim() })
                      : autoStage === "verifying"
                        ? t("acct.stageVerifying")
                        : t("acct.stageSaving")}
                  </span>
                </div>
              )}
              {testResult && (
                <div
                  role="status"
                  style={{
                    fontSize: 12,
                    padding: "8px 10px",
                    border: "1px solid var(--edge)",
                    borderRadius: 4,
                    background: "var(--surface-1)",
                    color: "var(--ink-primary)",
                  }}
                >
                  <div>
                    <strong>{t("acct.testOk")}</strong> ·{" "}
                    {t("acct.testSummary", {
                      folders: testResult.folder_count,
                      idle: testResult.idle_supported ? t("acct.supported") : t("acct.unsupported"),
                      rfcId: testResult.id_handshake_sent ? t("acct.idSent") : t("acct.idNotTriggered"),
                    })}
                  </div>
                  {testResult.smtp_tested && testResult.smtp_ok && (
                    <div style={{ marginTop: 3, fontSize: 11.5, color: "var(--ink-secondary)", display: "flex", alignItems: "center", gap: 4 }}>
                      <Check size={12} />
                      <span>
                        {t("acct.smtpOk", {
                          port: testResult.resolved_smtp_port ?? smtpPortDraft,
                          tls: tlsDisplay(
                            testResult.resolved_smtp_tls === "start_tls" ? "start_tls" : "implicit_tls",
                          ),
                        })}
                      </span>
                    </div>
                  )}
                  {testResult.sample_folders.length > 0 && (
                    <div style={{ marginTop: 3, fontSize: 11.5, color: "var(--ink-secondary)" }}>
                      {t("acct.sampleFolders", {
                        folders: testResult.sample_folders.join(t("reading.keywordSep")),
                      })}
                    </div>
                  )}
                </div>
              )}
              {testError && (
                <div
                  role="alert"
                  style={{
                    fontSize: 12,
                    padding: "8px 10px",
                    border: "1px solid var(--edge)",
                    borderRadius: 4,
                    background: "var(--surface-1)",
                    color: "var(--status-danger)",
                  }}
                >
                  {testError}
                </div>
              )}
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                {!editingAccount && !manualExpanded ? (
                  <button
                    type="button"
                    className="rf-btn-primary"
                    disabled={busy || testingConn || detecting}
                    onClick={() => void handleAutoSetupAndAdd()}
                  >
                    {busy && <Loader2 size={13} className="spin" />}
                    <span>{busy ? t("common.processing") : t("acct.autoSetupBtn")}</span>
                  </button>
                ) : (
                  <>
                    {(!editingAccount || editingAccount.kind === "imap") && (
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        disabled={testingConn || busy}
                        onClick={() => void handleTestConnection()}
                      >
                        <PlugZap size={13} />
                        <span>{testingConn ? t("acct.testingConn") : t("acct.testConnBtn")}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="rf-btn-primary"
                      disabled={busy || testingConn}
                      onClick={() => void handleSaveAccount()}
                    >
                      {busy ? t("common.saving") : editingAccount ? t("acct.saveChanges") : t("acct.saveAccount")}
                    </button>
                  </>
                )}
              </div>
            </div>
            )}
          </div>
        ) : (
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
                    <FolderOpen size={13} />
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
                    <FolderOpen size={13} />
                    <span>{t("acct.chooseDir")}</span>
                  </button>
                </div>
              </div>
              <div className="rf-field">
                <label>{t("acct.importTargetLabel")}</label>
                <select className="rf-input" value={mergeAccountId} onChange={(e) => setMergeAccountId(e.target.value)}>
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
                  <input id={localArchiveNameId} className="rf-input" value={archiveName} onChange={(e) => setArchiveName(e.target.value)} />
                </div>
              )}
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleImportMbox()}>
                  <FolderInput size={13} />
                  <span>{t("acct.importMboxBtn")}</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleImportEml()}>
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
                <select className="rf-input" value={exportFolderId} onChange={(e) => setExportFolderId(e.target.value)}>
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
                    <FolderOpen size={13} />
                    <span>{t("acct.chooseSavePath")}</span>
                  </button>
                </div>
              </div>
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleExportMbox()}>
                  <HardDriveDownload size={13} />
                  <span>{t("acct.exportArchiveBtn")}</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => setConfirmRebuildOpen(true)}>
                  <Database size={13} />
                  <span>{t("acct.rebuildFtsBtn")}</span>
                </button>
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

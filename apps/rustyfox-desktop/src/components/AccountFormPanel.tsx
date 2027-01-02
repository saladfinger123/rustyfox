import { useEffect, useId, useRef, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  ArrowLeft,
  Check,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Eye,
  EyeOff,
  FolderInput,
  Info,
  KeyRound,
  Loader2,
  PenLine,
  PlugZap,
  Plus,
  RefreshCw,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import {
  applyQuickDomainToEmail,
  classifyAccountError,
  getProviderUiMeta,
  hasCompleteEmailDomain,
  QUICK_PROVIDERS,
  resolveProviderHelpUrl,
  type ClassifiedAccountError,
} from "../data/providerMeta";
import { localizeFolderName, localizePreset, useI18n, type TranslateFn } from "../i18n";
import type {
  Account,
  AccountSyncPolicy,
  DiscoveredMailConfig,
  DiscoverySource,
  Folder,
  FolderRoleOverride,
  HydrateOnOpen,
  ImapConnectionTestResult,
  PendingAccountSetup,
  ProviderPreset,
  RetentionPolicy,
  Signature,
  SyncDownloadScope,
  SyncTimeWindow,
} from "../types";
import {
  buildSignatureIframeSrcDoc,
  countMissingSignatureImages,
  plainTextToSignatureHtml,
  resolveDefaultSignature,
} from "../utils/signatures";
import { getPreviewQueryParam } from "../utils/mail";
import { ProviderLogo } from "./ProviderLogo";
import { isValidRecipientEntry } from "./RecipientInput";

export type SpecialFolderRoleKey = "sent" | "drafts" | "trash" | "junk" | "archive";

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

export function makeDefaultSyncPolicy(accountId = ""): AccountSyncPolicy {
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

export type SyncPresetId = "skip" | "light" | "balanced" | "full" | "headers" | "custom";

export function detectSyncPreset(p: AccountSyncPolicy): SyncPresetId {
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

export function formatSyncPolicySummary(sp: AccountSyncPolicy, t: TranslateFn): string {
  if (!sp.auto_sync_enabled) {
    return t("accounts.syncBadgeDisabled");
  }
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
  return t("accounts.syncBadgeSummary", {
    window: winMap[sp.time_window],
    scope: scopeMap[sp.download_scope],
  });
}

function parseStrictPort(raw: string): number | null {
  if (!/^\d+$/.test(raw.trim())) return null;
  const n = Number.parseInt(raw.trim(), 10);
  if (!Number.isInteger(n) || n < 1 || n > 65535) return null;
  return n;
}

function tlsDisplay(mode: "implicit_tls" | "start_tls"): string {
  return mode === "start_tls" ? "STARTTLS" : "SSL/TLS";
}

interface InlineErrorBoxProps {
  error: ClassifiedAccountError;
  t: TranslateFn;
}

function InlineErrorBox({ error, t }: InlineErrorBoxProps) {
  const [showRaw, setShowRaw] = useState(false);

  return (
    <div className="rf-acct-error-box" role="alert">
      <div className="rf-acct-error-head">
        <AlertCircle size={14} strokeWidth={1.8} className="rf-acct-error-icon" aria-hidden="true" />
        <span className="rf-acct-error-summary">{t(error.summaryKey)}</span>
      </div>
      {error.rawError && (
        <div className="rf-acct-error-raw-wrap">
          <button
            type="button"
            className="rf-acct-raw-toggle"
            aria-expanded={showRaw}
            onClick={() => setShowRaw((v) => !v)}
          >
            {showRaw ? <ChevronDown size={12} aria-hidden="true" /> : <ChevronRight size={12} aria-hidden="true" />}
            <span>{showRaw ? t("acct.hideRawError") : t("acct.showRawError")}</span>
          </button>
          {showRaw && <pre className="rf-acct-error-raw mono">{error.rawError}</pre>}
        </div>
      )}
    </div>
  );
}

export interface AccountFormPanelProps {
  editingAccount: Account | null;
  prefill?: PendingAccountSetup | null;
  canGoBack: boolean;
  backLabel?: string;
  folders: Folder[];
  signatures: Record<string, string>;
  namedSignatures?: Signature[];
  syncPolicies?: Record<string, AccountSyncPolicy>;
  onCancel: () => void;
  onOpenImportClients?: () => void;
  onOpenSignatureSettings?: (opts: {
    signatureId?: string | null;
    createForAccountId?: string | null;
  }) => void;
  onAccountSaved: (account: Account, isNew: boolean) => void;
  onSignatureSaved: () => void;
  onPolicySaved?: () => void;
  onDataChanged: () => void;
}

function prefillClientLabel(kind: PendingAccountSetup["source_client"]): string {
  switch (kind) {
    case "thunderbird":
      return "Thunderbird";
    case "betterbird":
      return "Betterbird";
    case "sea_monkey":
      return "SeaMonkey";
  }
}

/**
 * Synchronous host-based provider flags matching `rustyfox_proto::autoconfig::apply_provider_heuristics`,
 * so NetEase hosts (including custom domains hosted on `imap.163.com` / `imap.qiye.163.com`)
 * never miss RFC 2971 IMAP ID even before async preset lookup resolves.
 */
const CROSS_DOMAIN_CONFIRM_MARKER = "CROSS_DOMAIN_HOST_CONFIRM_REQUIRED";

function isCrossDomainConfirmError(err: unknown): boolean {
  return String(err).includes(CROSS_DOMAIN_CONFIRM_MARKER);
}

function makeHostCheckKey(email: string, imapHost: string, smtpHost: string): string {
  return [
    email.trim().toLowerCase(),
    imapHost.trim().toLowerCase(),
    smtpHost.trim().toLowerCase(),
  ].join("|");
}

function makeHostConfirmFingerprint(
  email: string,
  imapHost: string,
  imapPort: string | number,
  imapTls: string,
  smtpHost: string,
  smtpPort: string | number,
  smtpTls: string,
): string {
  return [
    email.trim().toLowerCase(),
    imapHost.trim().toLowerCase(),
    String(imapPort).trim(),
    imapTls,
    smtpHost.trim().toLowerCase(),
    String(smtpPort).trim(),
    smtpTls,
  ].join("|");
}

function inferHostProviderFlags(host: string): { sendImapId: boolean; autoAppendSent: boolean } {
  const lower = host.trim().toLowerCase();
  const sendImapId =
    lower.endsWith(".163.com") ||
    lower.endsWith(".126.com") ||
    lower.endsWith(".yeah.net") ||
    lower.endsWith(".netease.com") ||
    lower === "imap.qiye.163.com" ||
    lower === "imaphz.qiye.163.com";
  const autoAppendSent = !(lower.endsWith(".gmail.com") || lower.endsWith(".googlemail.com"));
  return { sendImapId, autoAppendSent };
}

export function AccountFormPanel({
  editingAccount,
  prefill,
  canGoBack,
  backLabel,
  folders,
  signatures,
  namedSignatures = [],
  syncPolicies,
  onCancel,
  onOpenImportClients,
  onOpenSignatureSettings,
  onAccountSaved,
  onSignatureSaved,
  onPolicySaved,
  onDataChanged,
}: AccountFormPanelProps) {
  const { t, lang } = useI18n();
  const emailInputId = useId();
  const passwordInputId = useId();
  const displayNameInputId = useId();
  const usernameInputId = useId();
  const signatureInputId = useId();

  const [email, setEmail] = useState(() => editingAccount?.email ?? prefill?.email ?? "");
  const [displayName, setDisplayName] = useState(
    () => editingAccount?.display_name ?? prefill?.display_name ?? "",
  );
  const [username, setUsername] = useState(
    () => editingAccount?.username ?? prefill?.username ?? "",
  );
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);

  const [imapHost, setImapHost] = useState(
    () => editingAccount?.imap_host ?? prefill?.imap_host ?? "",
  );
  const [imapPortDraft, setImapPortDraft] = useState(() =>
    String(editingAccount?.imap_port || prefill?.imap_port || 993),
  );
  const [imapTls, setImapTls] = useState<"implicit_tls" | "start_tls" | "">(() => {
    if (editingAccount) {
      return editingAccount.imap_tls === "start_tls" ? "start_tls" : "implicit_tls";
    }
    if (prefill) {
      if (prefill.imap_security === "plaintext" || prefill.imap_security === "try_start_tls") {
        return "";
      }
      return prefill.imap_security === "start_tls" ? "start_tls" : "implicit_tls";
    }
    return "implicit_tls";
  });
  const [smtpHost, setSmtpHost] = useState(
    () => editingAccount?.smtp_host ?? prefill?.smtp_host ?? "",
  );
  const [smtpPortDraft, setSmtpPortDraft] = useState(() =>
    String(editingAccount?.smtp_port || prefill?.smtp_port || 465),
  );
  const [smtpTls, setSmtpTls] = useState<"implicit_tls" | "start_tls" | "">(() => {
    if (editingAccount) {
      return editingAccount.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls";
    }
    if (prefill) {
      if (
        prefill.smtp_host &&
        (prefill.smtp_security === "plaintext" || prefill.smtp_security === "try_start_tls")
      ) {
        return "";
      }
      return prefill.smtp_security === "start_tls" ? "start_tls" : "implicit_tls";
    }
    return "implicit_tls";
  });
  const [sendImapId, setSendImapId] = useState(() =>
    editingAccount
      ? editingAccount.send_imap_id
      : inferHostProviderFlags(prefill?.imap_host ?? "").sendImapId,
  );
  const [autoAppendSent, setAutoAppendSent] = useState(() =>
    editingAccount
      ? editingAccount.auto_append_sent
      : inferHostProviderFlags(prefill?.imap_host ?? "").autoAppendSent,
  );

  const [matchedPreset, setMatchedPreset] = useState<ProviderPreset | null>(null);
  const [discoveredConfig, setDiscoveredConfig] = useState<DiscoveredMailConfig | null>(null);
  const [confirmedHostFingerprint, setConfirmedHostFingerprint] = useState<string | null>(null);
  const [backendHostCheck, setBackendHostCheck] = useState<{
    key: string;
    requiresConfirm: boolean;
  } | null>(null);
  const [forcedConfirmKey, setForcedConfirmKey] = useState<string | null>(null);
  const hostConfirmBoxRef = useRef<HTMLDivElement | null>(null);
  const [pendingQuickDomain, setPendingQuickDomain] = useState<string | null>(null);
  const [otherSelected, setOtherSelected] = useState(false);
  const [changingProvider, setChangingProvider] = useState(false);

  const hasPrefillCustomDetails = Boolean(
    prefill &&
      (prefill.needs_tls_choice ||
        Boolean(prefill.smtp_username) ||
        prefill.external_signature_skipped ||
        (prefill.username &&
          prefill.username.trim().toLowerCase() !== prefill.email.trim().toLowerCase()) ||
        prefill.signature_text.trim().length > 0),
  );

  const [moreOptionsOpen, setMoreOptionsOpen] = useState(
    () =>
      Boolean(editingAccount) ||
      hasPrefillCustomDetails ||
      getPreviewQueryParam("acctMore") === "1",
  );
  const [manualHostTouched, setManualHostTouched] = useState(() =>
    Boolean(editingAccount || (prefill && prefill.imap_host.trim())),
  );
  const [canSaveAnyway, setCanSaveAnyway] = useState(false);

  const [autoStage, setAutoStage] = useState<null | "discovering" | "verifying" | "saving">(null);
  const [detecting, setDetecting] = useState(false);
  const [testingConn, setTestingConn] = useState(false);
  const [busy, setBusy] = useState(false);
  const [testResult, setTestResult] = useState<ImapConnectionTestResult | null>(null);
  const [errorState, setErrorState] = useState<ClassifiedAccountError | null>(null);

  const [sigDraft, setSigDraft] = useState(() =>
    editingAccount ? (signatures[editingAccount.id] ?? "") : (prefill?.signature_text ?? ""),
  );
  const [sigHtmlDraft] = useState<string | null>(() => prefill?.signature_html ?? null);
  const [importPrefillSig, setImportPrefillSig] = useState(true);
  const [sigChooserOpen, setSigChooserOpen] = useState(false);
  const [savingSig, setSavingSig] = useState(false);

  const [syncPolicyDraft, setSyncPolicyDraft] = useState<AccountSyncPolicy>(() =>
    editingAccount
      ? (syncPolicies?.[editingAccount.id] ?? makeDefaultSyncPolicy(editingAccount.id))
      : makeDefaultSyncPolicy(""),
  );
  const [syncAdvancedOpen, setSyncAdvancedOpen] = useState(false);
  const [savingPolicy, setSavingPolicy] = useState(false);
  const [roleOverridesDraft, setRoleOverridesDraft] = useState<Record<SpecialFolderRoleKey, string>>(
    { ...EMPTY_ROLE_OVERRIDES },
  );
  const [savingRoleOverrides, setSavingRoleOverrides] = useState(false);

  const presetSeqRef = useRef(0);
  const detectSeqRef = useRef(0);
  const latestEmailRef = useRef(editingAccount?.email ?? prefill?.email ?? "");
  const manualHostTouchedRef = useRef(
    Boolean(editingAccount || (prefill && prefill.imap_host.trim())),
  );
  const manualSendImapIdTouchedRef = useRef(Boolean(editingAccount));
  const manualAutoAppendSentTouchedRef = useRef(Boolean(editingAccount));
  const editPolicySeqRef = useRef(0);
  const emailInputRef = useRef<HTMLInputElement | null>(null);
  const passwordInputRef = useRef<HTMLInputElement | null>(null);
  const serverSectionRef = useRef<HTMLDivElement | null>(null);
  const quickProviderBtnsRef = useRef<Array<HTMLButtonElement | null>>([]);

  const markManualHostTouched = () => {
    manualHostTouchedRef.current = true;
    setManualHostTouched(true);
  };

  // Sync edit mode fields when editingAccount changes.
  useEffect(() => {
    if (!editingAccount) return;
    latestEmailRef.current = editingAccount.email;
    setEmail(editingAccount.email);
    setDisplayName(editingAccount.display_name);
    setUsername(editingAccount.username);
    setPassword("");
    setShowPassword(false);
    setImapHost(editingAccount.imap_host);
    setImapPortDraft(String(editingAccount.imap_port || 993));
    setImapTls(editingAccount.imap_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSmtpHost(editingAccount.smtp_host);
    setSmtpPortDraft(String(editingAccount.smtp_port || 465));
    setSmtpTls(editingAccount.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSendImapId(editingAccount.send_imap_id);
    setAutoAppendSent(editingAccount.auto_append_sent);
    setMatchedPreset(null);
    setDiscoveredConfig(null);
    setConfirmedHostFingerprint(null);
    setBackendHostCheck(null);
    setForcedConfirmKey(null);
    setPendingQuickDomain(null);
    setOtherSelected(false);
    setChangingProvider(false);
    setMoreOptionsOpen(true);
    setManualHostTouched(true);
    manualHostTouchedRef.current = true;
    manualSendImapIdTouchedRef.current = true;
    manualAutoAppendSentTouchedRef.current = true;
    setCanSaveAnyway(false);
    setTestResult(null);
    setErrorState(null);
    setSyncAdvancedOpen(false);
    setSigDraft(signatures[editingAccount.id] ?? "");

    if (editingAccount.kind === "imap") {
      setSyncPolicyDraft(syncPolicies?.[editingAccount.id] ?? makeDefaultSyncPolicy(editingAccount.id));
      setRoleOverridesDraft({ ...EMPTY_ROLE_OVERRIDES });
      const seq = ++editPolicySeqRef.current;
      void api
        .getAccountSyncPolicy(editingAccount.id)
        .then((p) => {
          if (editPolicySeqRef.current === seq) {
            setSyncPolicyDraft(p);
          }
        })
        .catch(() => {});
      void api
        .getFolderRoleOverrides(editingAccount.id)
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
        .catch(() => {});
    } else {
      setSyncPolicyDraft(makeDefaultSyncPolicy(editingAccount.id));
      setRoleOverridesDraft({ ...EMPTY_ROLE_OVERRIDES });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editingAccount]);

  // Auto-focus email (or password when prefilled) on entering Add mode, and look up preset
  // metadata for prefilled accounts without overwriting their imported server/TLS settings.
  useEffect(() => {
    if (editingAccount) return;
    if (prefill?.email) {
      let stale = false;
      void api
        .lookupPreset(prefill.email)
        .then((preset) => {
          if (stale || !preset) return;
          setMatchedPreset(preset);
          if (!manualSendImapIdTouchedRef.current) {
            setSendImapId(preset.send_imap_id);
          }
          if (!manualAutoAppendSentTouchedRef.current) {
            setAutoAppendSent(preset.auto_append_sent);
          }
        })
        .catch(() => {});
      const raf = window.requestAnimationFrame(() => {
        if (!prefill.requires_oauth_unsupported && !prefill.needs_tls_choice) {
          passwordInputRef.current?.focus();
        }
      });
      return () => {
        stale = true;
        window.cancelAnimationFrame(raf);
      };
    }
    const raf = window.requestAnimationFrame(() => {
      emailInputRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(raf);
  }, [editingAccount, prefill]);

  // Dev-only preview state initializer for deterministic headless visual QA.
  useEffect(() => {
    if (editingAccount) return;
    const previewEmail = getPreviewQueryParam("acctEmail");
    const previewErr = getPreviewQueryParam("acctErr");
    if (previewEmail) {
      void handleEmailChange(previewEmail);
    }
    if (previewErr === "auth") {
      setPassword("demo-wrong-code-1234");
      setErrorState(
        classifyAccountError(
          'IMAP 连接测试失败: imap protocol error: login failed: No(Response { code: Some(AuthenticationFailed), information: "Invalid credentials" })',
          { stage: "verifying", isPreset: true },
        ),
      );
      setCanSaveAnyway(true);
    } else if (previewErr === "custom_auth") {
      setPassword("demo-wrong-pw");
      setImapHost("imap.acme-corp.example");
      setSmtpHost("smtp.acme-corp.example");
      setMoreOptionsOpen(true);
      setCanSaveAnyway(true);
      setErrorState(
        classifyAccountError(
          'IMAP 连接测试失败: imap protocol error: login failed: No(Response { code: Some(AuthenticationFailed), information: "Invalid credentials" })',
          { stage: "verifying", isPreset: false },
        ),
      );
    } else if (previewErr === "smtp") {
      setPassword("demo-secret-1234");
      setImapHost("imap.acme-corp.example");
      setSmtpHost("smtp.acme-corp.example");
      setMoreOptionsOpen(true);
      setCanSaveAnyway(true);
      setTestResult({
        ok: true,
        idle_supported: true,
        id_handshake_sent: false,
        folder_count: 6,
        capabilities: ["IMAP4rev1", "IDLE"],
        sample_folders: ["INBOX", "Sent", "Archive"],
        smtp_tested: true,
        smtp_ok: false,
        smtp_error: "SMTP connection timed out on smtp.acme-corp.example:465",
        resolved_smtp_port: null,
        resolved_smtp_tls: null,
      });
      setErrorState(
        classifyAccountError("SMTP connection timed out on smtp.acme-corp.example:465", {
          stage: "verifying",
          isSmtpFailure: true,
          isPreset: false,
        }),
      );
    } else if (previewErr === "server") {
      setMoreOptionsOpen(true);
      setCanSaveAnyway(true);
      setErrorState(
        classifyAccountError("IMAP 连接测试失败: io error: login failed: connection lost", {
          stage: "verifying",
          isPreset: false,
        }),
      );
    } else if (previewErr === "cross_domain") {
      const demoEmail = previewEmail || "alice@corp-demo.example";
      const demoDomain = demoEmail.split("@")[1] ?? "corp-demo.example";
      latestEmailRef.current = demoEmail;
      setEmail(demoEmail);
      setPassword("demo-app-password");
      applyDiscoveredConfig({
        email: demoEmail,
        domain: demoDomain,
        source: "autoconfig_domain",
        provider_label: "External Mail Relay",
        imap_host: "imap.mail-relay.other-host.example",
        imap_port: 993,
        imap_tls: "implicit_tls",
        smtp_host: "smtp.mail-relay.other-host.example",
        smtp_port: 465,
        smtp_tls: "implicit_tls",
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        requires_host_confirmation: true,
        auth_hint: null,
      });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const applyDiscoveredConfig = (
    cfg: DiscoveredMailConfig,
    opts?: { preserveTouchedFlags?: boolean },
  ) => {
    const preserve = Boolean(opts?.preserveTouchedFlags);
    setDiscoveredConfig(cfg);
    setConfirmedHostFingerprint(null);
    setImapHost(cfg.imap_host);
    setImapPortDraft(String(cfg.imap_port));
    setImapTls(cfg.imap_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSmtpHost(cfg.smtp_host);
    setSmtpPortDraft(String(cfg.smtp_port));
    setSmtpTls(cfg.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls");
    if (!preserve || !manualSendImapIdTouchedRef.current) {
      setSendImapId(cfg.send_imap_id);
    }
    if (!preserve || !manualAutoAppendSentTouchedRef.current) {
      setAutoAppendSent(cfg.auto_append_sent);
    }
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

  const handleEmailChange = async (val: string) => {
    const prevDomain = latestEmailRef.current.trim().split("@")[1]?.toLowerCase() ?? "";
    const nextDomain = val.trim().split("@")[1]?.toLowerCase() ?? "";
    const domainChanged = !editingAccount && prevDomain !== nextDomain;

    latestEmailRef.current = val;
    setEmail(val);
    setTestResult(null);
    setErrorState(null);
    if (val.includes("@")) {
      setPendingQuickDomain(null);
    }

    const seq = ++presetSeqRef.current;

    // In Add mode, ANY domain change unconditionally invalidates in-flight discovery
    // and clears stale server settings, login username, manual flags, discovered config,
    // and matched preset so credentials can never be sent to a previous provider's host.
    // Editing only the local part before "@" preserves manual server settings and checkboxes.
    if (domainChanged) {
      detectSeqRef.current += 1;
      setDetecting(false);
      manualHostTouchedRef.current = false;
      setManualHostTouched(false);
      manualSendImapIdTouchedRef.current = false;
      manualAutoAppendSentTouchedRef.current = false;
      setCanSaveAnyway(false);
      setMatchedPreset(null);
      setDiscoveredConfig(null);
      setConfirmedHostFingerprint(null);
      setBackendHostCheck(null);
      setForcedConfirmKey(null);
      setUsername("");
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
        // Leave stale server/preset cleared; submission will discover for the new domain.
        return;
      }
      if (presetSeqRef.current !== seq) return;
      setMatchedPreset(preset);
      if (preset) {
        setChangingProvider(false);
        setOtherSelected(false);
        if (!manualHostTouchedRef.current) {
          applyDiscoveredConfig(
            {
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
              requires_host_confirmation: false,
              auth_hint: preset.auth_hint,
            },
            { preserveTouchedFlags: true },
          );
        }
      } else if (hasCompleteEmailDomain(val)) {
        setChangingProvider(false);
      }
    } else {
      setMatchedPreset(null);
      if (!manualHostTouchedRef.current) {
        setDiscoveredConfig(null);
      }
    }
  };

  const commitPendingDomain = (focusPasswordAfter = false) => {
    if (!pendingQuickDomain) return false;
    const completed = applyQuickDomainToEmail(email, pendingQuickDomain);
    if (!completed) return false;
    setPendingQuickDomain(null);
    setChangingProvider(false);
    void handleEmailChange(completed).then(() => {
      if (focusPasswordAfter) {
        window.requestAnimationFrame(() => {
          passwordInputRef.current?.focus();
        });
      }
    });
    return true;
  };

  const handleSelectQuickProvider = (domain: string | null) => {
    setErrorState(null);
    setTestResult(null);
    if (!domain) {
      setPendingQuickDomain(null);
      setOtherSelected(true);
      emailInputRef.current?.focus();
      return;
    }
    setOtherSelected(false);
    const completed = applyQuickDomainToEmail(email, domain);
    if (completed) {
      setPendingQuickDomain(null);
      setChangingProvider(false);
      void handleEmailChange(completed).then(() => {
        window.requestAnimationFrame(() => {
          passwordInputRef.current?.focus();
        });
      });
    } else {
      setPendingQuickDomain(domain);
      emailInputRef.current?.focus();
    }
  };

  const handleQuickProviderKeyDown = (idx: number, e: React.KeyboardEvent<HTMLButtonElement>) => {
    const count = QUICK_PROVIDERS.length;
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (idx + 1) % count;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (idx - 1 + count) % count;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      quickProviderBtnsRef.current[nextIdx]?.focus();
    }
  };

  const handleDetectServers = async (silentOnSuccess = false) => {
    const cleanEmail = email.trim();
    if (!isValidRecipientEntry(cleanEmail)) {
      if (!silentOnSuccess) toast.error(t("acct.invalidEmail"));
      return;
    }
    const seq = ++detectSeqRef.current;
    const reqDomain = cleanEmail.split("@")[1]?.toLowerCase() ?? "";
    setDetecting(true);
    setErrorState(null);
    try {
      const cfg = await api.discoverMailConfig(cleanEmail);
      const currentDomain = latestEmailRef.current.trim().split("@")[1]?.toLowerCase() ?? "";
      if (detectSeqRef.current !== seq || currentDomain !== reqDomain) {
        return;
      }
      manualHostTouchedRef.current = false;
      setManualHostTouched(false);
      applyDiscoveredConfig(cfg, { preserveTouchedFlags: true });
      if (!silentOnSuccess) {
        toast.success(t("acct.detectSuccess", { source: sourceLabel(cfg.source) }));
      }
    } catch (err) {
      const currentDomain = latestEmailRef.current.trim().split("@")[1]?.toLowerCase() ?? "";
      if (detectSeqRef.current !== seq || currentDomain !== reqDomain) {
        return;
      }
      if (!silentOnSuccess) {
        const raw = String(err) || t("acct.detectFailedFallback");
        setErrorState(classifyAccountError(raw, { stage: "discovering", isPreset: false }));
        setMoreOptionsOpen(true);
        toast.error(raw);
      }
    } finally {
      if (detectSeqRef.current === seq) {
        setDetecting(false);
      }
    }
  };

  const localizedPreset = matchedPreset ? localizePreset(matchedPreset, lang) : null;
  const activeDomain = email.trim().split("@")[1]?.toLowerCase() ?? "";
  const requiresOauth = Boolean(
    matchedPreset?.requires_oauth ||
      discoveredConfig?.requires_oauth ||
      prefill?.requires_oauth_unsupported,
  );
  const isPersonalOauth = Boolean(
    matchedPreset?.requires_oauth ||
      prefill?.requires_oauth_unsupported ||
      (discoveredConfig?.source === "preset" && discoveredConfig.requires_oauth),
  );
  const missingTlsChoice =
    !editingAccount && (imapTls === "" || (Boolean(smtpHost.trim()) && smtpTls === ""));
  const activeImapHost =
    matchedPreset?.imap_host ?? discoveredConfig?.imap_host ?? (imapHost.trim() || null);
  const providerMeta = getProviderUiMeta(activeImapHost);
  const helpUrl = resolveProviderHelpUrl(providerMeta, lang);
  const domainComplete = hasCompleteEmailDomain(email);
  const providerIdentified =
    !editingAccount &&
    !changingProvider &&
    Boolean(matchedPreset || discoveredConfig || domainComplete);

  const editHostsChanged = Boolean(
    editingAccount &&
      editingAccount.kind === "imap" &&
      (imapHost.trim().toLowerCase() !== editingAccount.imap_host.trim().toLowerCase() ||
        smtpHost.trim().toLowerCase() !== editingAccount.smtp_host.trim().toLowerCase()),
  );
  const currentHostCheckKey = makeHostCheckKey(email, imapHost, smtpHost);
  const currentHostFingerprint = makeHostConfirmFingerprint(
    email,
    imapHost,
    imapPortDraft,
    imapTls || "implicit_tls",
    smtpHost,
    smtpPortDraft,
    smtpTls || "implicit_tls",
  );
  const discoveredMatchesCurrentHosts = Boolean(
    discoveredConfig &&
      discoveredConfig.domain.toLowerCase() === activeDomain &&
      discoveredConfig.imap_host.trim().toLowerCase() === imapHost.trim().toLowerCase() &&
      discoveredConfig.smtp_host.trim().toLowerCase() === smtpHost.trim().toLowerCase() &&
      typeof discoveredConfig.requires_host_confirmation === "boolean",
  );
  const presetMatchesCurrentHosts = Boolean(
    matchedPreset &&
      matchedPreset.imap_host.trim().toLowerCase() === imapHost.trim().toLowerCase() &&
      (!smtpHost.trim() ||
        matchedPreset.smtp_host.trim().toLowerCase() === smtpHost.trim().toLowerCase()),
  );
  const shouldQueryBackendHostCheck = Boolean(
    !isPersonalOauth &&
      email.includes("@") &&
      imapHost.trim() &&
      (!editingAccount || editHostsChanged) &&
      !discoveredMatchesCurrentHosts &&
      !presetMatchesCurrentHosts,
  );

  useEffect(() => {
    if (!shouldQueryBackendHostCheck) return;
    let cancelled = false;
    let settled = false;
    const key = currentHostCheckKey;
    const cleanEmail = email.trim();
    const curImap = imapHost.trim();
    const curSmtp = smtpHost.trim() || null;
    // Fail closed if the backend check has not returned promptly.
    const pendingTimer = window.setTimeout(() => {
      if (cancelled || settled) return;
      settled = true;
      setBackendHostCheck({ key, requiresConfirm: true });
    }, 350);
    void api
      .checkCrossDomainHostConfirmation(cleanEmail, curImap, curSmtp)
      .then((res) => {
        if (cancelled || settled) return;
        settled = true;
        window.clearTimeout(pendingTimer);
        // Fail closed: any non-boolean response treats host as requiring confirmation.
        setBackendHostCheck({
          key,
          requiresConfirm: typeof res === "boolean" ? res : true,
        });
      })
      .catch(() => {
        if (cancelled || settled) return;
        settled = true;
        window.clearTimeout(pendingTimer);
        setBackendHostCheck({ key, requiresConfirm: true });
      });
    return () => {
      cancelled = true;
      window.clearTimeout(pendingTimer);
    };
  }, [shouldQueryBackendHostCheck, currentHostCheckKey, email, imapHost, smtpHost]);

  const isForcedConfirm = forcedConfirmKey === currentHostCheckKey;
  const needsCrossDomainConfirm = Boolean(
    !isPersonalOauth &&
      (isForcedConfirm ||
        (imapHost.trim() &&
          (!editingAccount || editHostsChanged) &&
          (discoveredMatchesCurrentHosts
            ? Boolean(discoveredConfig?.requires_host_confirmation)
            : presetMatchesCurrentHosts
              ? false
              : backendHostCheck?.key === currentHostCheckKey
                ? backendHostCheck.requiresConfirm
                : false))),
  );
  const isCrossDomainConfirmed =
    !needsCrossDomainConfirm ||
    (confirmedHostFingerprint !== null && confirmedHostFingerprint === currentHostFingerprint);

  const resolveBackendRequiresConfirm = async (
    targetEmail: string,
    targetImap: string,
    targetSmtp: string,
    activeCfg: DiscoveredMailConfig | null,
  ): Promise<boolean> => {
    const key = makeHostCheckKey(targetEmail, targetImap, targetSmtp);
    if (forcedConfirmKey === key) return true;
    const targetDomain = targetEmail.trim().split("@")[1]?.toLowerCase() ?? "";
    if (
      activeCfg &&
      activeCfg.domain.toLowerCase() === targetDomain &&
      activeCfg.imap_host.trim().toLowerCase() === targetImap.trim().toLowerCase() &&
      activeCfg.smtp_host.trim().toLowerCase() === targetSmtp.trim().toLowerCase() &&
      typeof activeCfg.requires_host_confirmation === "boolean"
    ) {
      return activeCfg.requires_host_confirmation;
    }
    if (
      matchedPreset &&
      matchedPreset.imap_host.trim().toLowerCase() === targetImap.trim().toLowerCase() &&
      (!targetSmtp.trim() ||
        matchedPreset.smtp_host.trim().toLowerCase() === targetSmtp.trim().toLowerCase())
    ) {
      return false;
    }
    if (backendHostCheck?.key === key) {
      return backendHostCheck.requiresConfirm;
    }
    let timerId: number | null = null;
    try {
      const res = await Promise.race<unknown>([
        api.checkCrossDomainHostConfirmation(
          targetEmail.trim(),
          targetImap.trim(),
          targetSmtp.trim() || null,
        ),
        new Promise<true>((resolve) => {
          timerId = window.setTimeout(() => resolve(true), 350);
        }),
      ]);
      const requires = typeof res === "boolean" ? res : true;
      setBackendHostCheck({ key, requiresConfirm: requires });
      return requires;
    } catch {
      setBackendHostCheck({ key, requiresConfirm: true });
      return true;
    } finally {
      if (timerId !== null) window.clearTimeout(timerId);
    }
  };

  const handleCrossDomainBackendRejection = (targetCheckKey: string) => {
    setForcedConfirmKey(targetCheckKey);
    setConfirmedHostFingerprint(null);
    setErrorState(null);
    toast.warning(t("acct.crossDomainConfirmRequiredToast"));
    window.requestAnimationFrame(() => {
      hostConfirmBoxRef.current?.scrollIntoView?.({ block: "nearest" });
    });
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
      toast.error(t("acct.oauthPersonalNotice"));
      return;
    }
    if (missingTlsChoice) {
      setMoreOptionsOpen(true);
      setErrorState({
        category: "server",
        summaryKey: "acct.needTlsChoice",
        rawError: "",
        shouldExpandServer: true,
      });
      toast.error(t("acct.needTlsChoice"));
      return;
    }
    const cleanEmail = email.trim();
    const curImap = imapHost.trim();
    const curSmtp = smtpHost.trim();
    const checkNeeded =
      forcedConfirmKey === currentHostCheckKey ||
      (Boolean(curImap) &&
        (!editingAccount || editHostsChanged) &&
        (await resolveBackendRequiresConfirm(cleanEmail, curImap, curSmtp, discoveredConfig)));
    const confirmedForCurrent =
      confirmedHostFingerprint !== null && confirmedHostFingerprint === currentHostFingerprint;
    if (checkNeeded && !confirmedForCurrent) {
      setForcedConfirmKey(currentHostCheckKey);
      toast.warning(t("acct.crossDomainConfirmRequiredToast"));
      hostConfirmBoxRef.current?.scrollIntoView?.({ block: "nearest" });
      return;
    }
    setTestingConn(true);
    setTestResult(null);
    setErrorState(null);
    const hostFlags = inferHostProviderFlags(imapHost);
    const effectiveSendImapId = sendImapId || hostFlags.sendImapId;
    try {
      const res = await api.testImapConnection({
        account_id: editingAccount?.id ?? null,
        email: cleanEmail,
        username: username.trim() || undefined,
        password: password || undefined,
        imap_host: curImap || undefined,
        imap_port: parsedImapPort,
        imap_tls: imapTls || "implicit_tls",
        send_imap_id: effectiveSendImapId,
        smtp_host: curSmtp || undefined,
        smtp_port: parsedSmtpPort,
        smtp_tls: smtpTls || "implicit_tls",
        try_smtp_fallback: false,
        confirm_cross_domain_hosts: checkNeeded && confirmedForCurrent,
      });
      setTestResult(res);
      if (res.smtp_tested && !res.smtp_ok) {
        const raw = res.smtp_error ?? t("acct.smtpFailed", { err: t("common.unknownError") });
        const classified = classifyAccountError(raw, {
          stage: "test",
          isSmtpFailure: true,
          isPreset: Boolean(matchedPreset),
        });
        setErrorState(classified);
        if (!editingAccount && imapHost.trim()) setCanSaveAnyway(true);
        if (classified.shouldExpandServer) {
          setMoreOptionsOpen(true);
        }
        toast.error(raw);
      } else {
        toast.success(t("acct.testSuccess", { count: res.folder_count }));
      }
    } catch (err) {
      if (isCrossDomainConfirmError(err)) {
        handleCrossDomainBackendRejection(currentHostCheckKey);
        return;
      }
      const raw = requiresOauth ? t("acct.oauthPersonalNotice") : String(err);
      const classified = classifyAccountError(raw, {
        stage: "test",
        isPreset: Boolean(matchedPreset),
      });
      setErrorState(classified);
      if (!editingAccount && !requiresOauth && imapHost.trim()) setCanSaveAnyway(true);
      if (!requiresOauth && classified.shouldExpandServer) {
        setMoreOptionsOpen(true);
      }
      toast.error(raw);
    } finally {
      setTestingConn(false);
    }
  };

  /**
   * Primary Add flow (both primary CTA click and Enter key):
   * Always verifies IMAP/SMTP before calling addImapAccount.
   * When the user manually edited server settings, uses those exact form values without
   * overwriting them via auto-discovery.
   */
  const handleVerifyAndAdd = async () => {
    const cleanEmail = email.trim();
    if (!isValidRecipientEntry(cleanEmail)) {
      toast.error(t("acct.invalidEmail"));
      return;
    }
    if (isPersonalOauth) {
      toast.error(t("acct.oauthPersonalNotice"));
      return;
    }
    if (missingTlsChoice) {
      setMoreOptionsOpen(true);
      setErrorState({
        category: "server",
        summaryKey: "acct.needTlsChoice",
        rawError: "",
        shouldExpandServer: true,
      });
      toast.error(t("acct.needTlsChoice"));
      return;
    }
    if (!password.trim()) {
      toast.error(t("acct.needPassword"));
      passwordInputRef.current?.focus();
      return;
    }

    const cleanDomain = cleanEmail.split("@")[1]?.toLowerCase() ?? "";
    const useManualHost = manualHostTouchedRef.current || manualHostTouched;

    let curImapHost = imapHost.trim();
    let curImapPort = parseStrictPort(imapPortDraft);
    let curImapTls: "implicit_tls" | "start_tls" =
      imapTls === "start_tls" ? "start_tls" : "implicit_tls";
    let curSmtpHost = smtpHost.trim();
    let curSmtpPort = parseStrictPort(smtpPortDraft);
    let curSmtpTls: "implicit_tls" | "start_tls" =
      smtpTls === "start_tls" ? "start_tls" : "implicit_tls";
    let curSendImapId = sendImapId;
    let curAutoAppendSent = autoAppendSent;

    if (useManualHost) {
      if (!curImapHost) {
        setMoreOptionsOpen(true);
        setErrorState({
          category: "server",
          summaryKey: "acct.needImapHost",
          rawError: "",
          shouldExpandServer: true,
        });
        toast.error(t("acct.needImapHost"));
        return;
      }
      if (curImapPort === null || curSmtpPort === null) {
        setMoreOptionsOpen(true);
        toast.error(t("acct.invalidPort"));
        return;
      }
    }

    setBusy(true);
    setTestResult(null);
    setErrorState(null);

    try {
      let activeCfg =
        discoveredConfig && discoveredConfig.domain.toLowerCase() === cleanDomain
          ? discoveredConfig
          : null;

      const needsDiscover =
        !useManualHost && (!activeCfg || !curImapHost || !curSmtpHost);

      if (needsDiscover) {
        setAutoStage("discovering");
        try {
          activeCfg = await api.discoverMailConfig(cleanEmail);
          applyDiscoveredConfig(activeCfg, { preserveTouchedFlags: true });
          curImapHost = activeCfg.imap_host;
          curImapPort = activeCfg.imap_port;
          curImapTls = activeCfg.imap_tls === "start_tls" ? "start_tls" : "implicit_tls";
          curSmtpHost = activeCfg.smtp_host;
          curSmtpPort = activeCfg.smtp_port;
          curSmtpTls = activeCfg.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls";
          curSendImapId = manualSendImapIdTouchedRef.current
            ? sendImapId
            : activeCfg.send_imap_id;
          curAutoAppendSent = manualAutoAppendSentTouchedRef.current
            ? autoAppendSent
            : activeCfg.auto_append_sent;
          if (activeCfg.requires_oauth && activeCfg.source === "preset") {
            toast.error(t("acct.oauthPersonalNotice"));
            return;
          }
        } catch (err) {
          const raw = String(err);
          setErrorState(classifyAccountError(raw, { stage: "discovering", isPreset: false }));
          setMoreOptionsOpen(true);
          toast.error(raw);
          window.requestAnimationFrame(() => {
            serverSectionRef.current?.scrollIntoView?.({ block: "nearest" });
          });
          return;
        }
      }

      const finalImapPort = curImapPort ?? 993;
      const finalSmtpPort = curSmtpPort ?? 465;
      const targetCheckKey = makeHostCheckKey(cleanEmail, curImapHost, curSmtpHost);
      const targetRequiresConfirm = await resolveBackendRequiresConfirm(
        cleanEmail,
        curImapHost,
        curSmtpHost,
        activeCfg,
      );
      const targetFingerprint = makeHostConfirmFingerprint(
        cleanEmail,
        curImapHost,
        finalImapPort,
        curImapTls,
        curSmtpHost,
        finalSmtpPort,
        curSmtpTls,
      );
      if (targetRequiresConfirm && confirmedHostFingerprint !== targetFingerprint) {
        setForcedConfirmKey(targetCheckKey);
        toast.warning(t("acct.crossDomainConfirmRequiredToast"));
        window.requestAnimationFrame(() => {
          hostConfirmBoxRef.current?.scrollIntoView?.({ block: "nearest" });
        });
        return;
      }

      const hostFlags = inferHostProviderFlags(curImapHost);
      curSendImapId = curSendImapId || hostFlags.sendImapId;
      if (!manualAutoAppendSentTouchedRef.current && !hostFlags.autoAppendSent) {
        curAutoAppendSent = false;
      }

      setAutoStage("verifying");
      let verifyRes: ImapConnectionTestResult;
      try {
        verifyRes = await api.testImapConnection({
          account_id: null,
          email: cleanEmail,
          username: username.trim() || undefined,
          password,
          imap_host: curImapHost,
          imap_port: finalImapPort,
          imap_tls: curImapTls,
          send_imap_id: curSendImapId,
          smtp_host: curSmtpHost || undefined,
          smtp_port: finalSmtpPort,
          smtp_tls: curSmtpTls,
          try_smtp_fallback: !useManualHost,
          confirm_cross_domain_hosts: targetRequiresConfirm,
        });
      } catch (err) {
        if (isCrossDomainConfirmError(err)) {
          handleCrossDomainBackendRejection(targetCheckKey);
          return;
        }
        const rawErr = String(err);
        const isOauthCfg = Boolean(activeCfg?.requires_oauth || requiresOauth);
        if (isOauthCfg) {
          setErrorState({
            category: "general",
            summaryKey: "acct.oauthPersonalNotice",
            rawError: rawErr,
            shouldExpandServer: false,
          });
          toast.error(t("acct.oauthPersonalNotice"));
          return;
        }
        const classified = classifyAccountError(rawErr, {
          stage: "verifying",
          isPreset: Boolean(matchedPreset || activeCfg?.source === "preset"),
        });
        setErrorState(classified);
        if (curImapHost) setCanSaveAnyway(true);
        if (classified.shouldExpandServer) {
          setMoreOptionsOpen(true);
          window.requestAnimationFrame(() => {
            serverSectionRef.current?.scrollIntoView?.({ block: "nearest" });
          });
        }
        toast.error(rawErr);
        return;
      }

      let resolvedSmtpPort = finalSmtpPort;
      if (!useManualHost && verifyRes.resolved_smtp_port && verifyRes.resolved_smtp_tls) {
        const nextSmtpTls =
          verifyRes.resolved_smtp_tls === "start_tls" ? "start_tls" : "implicit_tls";
        if (verifyRes.resolved_smtp_port !== resolvedSmtpPort || nextSmtpTls !== curSmtpTls) {
          resolvedSmtpPort = verifyRes.resolved_smtp_port;
          curSmtpTls = nextSmtpTls;
          setSmtpPortDraft(String(resolvedSmtpPort));
          setSmtpTls(curSmtpTls);
          toast.info(
            t("acct.smtpFallbackSwitched", {
              port: resolvedSmtpPort,
              tls: tlsDisplay(curSmtpTls),
            }),
          );
        }
      }

      setTestResult(verifyRes);
      if (verifyRes.smtp_tested && !verifyRes.smtp_ok) {
        const isOauthCfg = Boolean(activeCfg?.requires_oauth || requiresOauth);
        const rawErr =
          verifyRes.smtp_error ?? t("acct.smtpFailed", { err: t("common.unknownError") });
        if (isOauthCfg) {
          setErrorState({
            category: "general",
            summaryKey: "acct.oauthPersonalNotice",
            rawError: rawErr,
            shouldExpandServer: false,
          });
          toast.error(t("acct.oauthPersonalNotice"));
          return;
        }
        const classified = classifyAccountError(rawErr, {
          stage: "verifying",
          isSmtpFailure: true,
          isPreset: Boolean(matchedPreset || activeCfg?.source === "preset"),
        });
        setErrorState(classified);
        if (curImapHost) setCanSaveAnyway(true);
        setMoreOptionsOpen(true);
        toast.error(rawErr);
        return;
      }

      setAutoStage("saving");
      const acct = await api.addImapAccount({
        email: cleanEmail,
        display_name: displayName.trim() || cleanEmail.split("@")[0],
        username: username.trim() || undefined,
        password,
        imap_host: curImapHost,
        imap_port: finalImapPort,
        imap_tls: curImapTls,
        smtp_host: curSmtpHost || undefined,
        smtp_port: resolvedSmtpPort,
        smtp_tls: curSmtpTls,
        send_imap_id: curSendImapId,
        auto_append_sent: curAutoAppendSent,
        sync_policy: syncPolicyDraft,
        confirm_cross_domain_hosts: targetRequiresConfirm,
      });
      const plainSig = sigDraft.trim();
      const useOriginalHtml = Boolean(sigHtmlDraft);
      let sigSavedOk = true;
      if (importPrefillSig && (plainSig || useOriginalHtml)) {
        try {
          if (plainSig && !useOriginalHtml) {
            await api.setAccountSignature(acct.id, plainSig);
          }
          await api.upsertSignature({
            name: acct.display_name || acct.email,
            account_id: acct.id,
            html_body:
              useOriginalHtml && sigHtmlDraft ? sigHtmlDraft : plainTextToSignatureHtml(plainSig),
            text_body: plainSig,
            is_default_new: true,
            is_default_reply: true,
            include_separator: !useOriginalHtml,
          });
          onSignatureSaved();
        } catch (sigErr) {
          sigSavedOk = false;
          toast.warning(
            t("acct.addedSigSaveFailed", { email: acct.email, err: String(sigErr) }),
          );
        }
      }
      if (sigSavedOk) {
        toast.success(t("acct.autoAddedVerified", { email: acct.email }));
      }
      onPolicySaved?.();
      onAccountSaved(acct, true);
    } catch (err) {
      if (isCrossDomainConfirmError(err)) {
        handleCrossDomainBackendRejection(makeHostCheckKey(cleanEmail, curImapHost, curSmtpHost));
        return;
      }
      const raw = String(err);
      setErrorState(
        classifyAccountError(raw, {
          stage: "saving",
          isPreset: Boolean(matchedPreset),
        }),
      );
      toast.error(t("acct.addFailed", { err: raw }));
    } finally {
      setAutoStage(null);
      setBusy(false);
    }
  };

  /**
   * Secondary explicit bypass for offline/special servers (Add mode) OR normal Edit mode save.
   */
  const handleSaveWithoutVerify = async () => {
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
      const editConfirmRequired =
        isImap &&
        (forcedConfirmKey === currentHostCheckKey ||
          (editHostsChanged &&
            (await resolveBackendRequiresConfirm(
              editingAccount.email,
              imapHost.trim(),
              smtpHost.trim(),
              null,
            ))));
      const confirmedForEdit =
        confirmedHostFingerprint !== null && confirmedHostFingerprint === currentHostFingerprint;
      if (editConfirmRequired && !confirmedForEdit) {
        setForcedConfirmKey(currentHostCheckKey);
        toast.warning(t("acct.crossDomainConfirmRequiredToast"));
        hostConfirmBoxRef.current?.scrollIntoView?.({ block: "nearest" });
        return;
      }
      setBusy(true);
      setErrorState(null);
      try {
        const updated = await api.updateImapAccount({
          id: editingAccount.id,
          display_name: displayName.trim() || editingAccount.email.split("@")[0],
          username: isImap ? username.trim() || undefined : undefined,
          password: password || undefined,
          imap_host: isImap ? imapHost.trim() || undefined : undefined,
          imap_port: parsedImapPort ?? undefined,
          imap_tls: isImap ? (imapTls || "implicit_tls") : undefined,
          smtp_host: isImap ? smtpHost.trim() || undefined : undefined,
          smtp_port: parsedSmtpPort ?? undefined,
          smtp_tls: isImap ? (smtpTls || "implicit_tls") : undefined,
          send_imap_id: isImap ? sendImapId : undefined,
          auto_append_sent: isImap ? autoAppendSent : undefined,
          sync_policy: isImap ? { ...syncPolicyDraft, account_id: editingAccount.id } : undefined,
          confirm_cross_domain_hosts: editConfirmRequired && confirmedForEdit,
        });
        if (isImap && overridesPayload) {
          await api.setFolderRoleOverrides(editingAccount.id, overridesPayload);
        }
        toast.success(t("acct.updated", { email: updated.email }));
        onPolicySaved?.();
        onAccountSaved(updated, false);
      } catch (err) {
        if (isCrossDomainConfirmError(err)) {
          handleCrossDomainBackendRejection(currentHostCheckKey);
          return;
        }
        const raw = String(err);
        setErrorState(classifyAccountError(raw, { stage: "saving", isPreset: false }));
        toast.error(t("acct.updateFailed", { err: raw }));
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
    if (isPersonalOauth) {
      toast.error(t("acct.oauthPersonalNotice"));
      return;
    }
    if (missingTlsChoice) {
      setMoreOptionsOpen(true);
      setErrorState({
        category: "server",
        summaryKey: "acct.needTlsChoice",
        rawError: "",
        shouldExpandServer: true,
      });
      toast.error(t("acct.needTlsChoice"));
      return;
    }
    if (!password.trim()) {
      toast.error(t("acct.needPassword"));
      passwordInputRef.current?.focus();
      return;
    }
    const parsedImapPort = parseStrictPort(imapPortDraft);
    const parsedSmtpPort = parseStrictPort(smtpPortDraft);
    if (parsedImapPort === null || parsedSmtpPort === null) {
      toast.error(t("acct.invalidPort"));
      return;
    }
    const addConfirmRequired =
      forcedConfirmKey === currentHostCheckKey ||
      (Boolean(imapHost.trim()) &&
        (await resolveBackendRequiresConfirm(
          cleanEmail,
          imapHost.trim(),
          smtpHost.trim(),
          discoveredConfig,
        )));
    const confirmedForAdd =
      confirmedHostFingerprint !== null && confirmedHostFingerprint === currentHostFingerprint;
    if (addConfirmRequired && !confirmedForAdd) {
      setForcedConfirmKey(currentHostCheckKey);
      toast.warning(t("acct.crossDomainConfirmRequiredToast"));
      hostConfirmBoxRef.current?.scrollIntoView?.({ block: "nearest" });
      return;
    }
    setBusy(true);
    setErrorState(null);
    const hostFlags = inferHostProviderFlags(imapHost);
    const effectiveSendImapId = sendImapId || hostFlags.sendImapId;
    const effectiveAutoAppendSent =
      !manualAutoAppendSentTouchedRef.current && !hostFlags.autoAppendSent
        ? false
        : autoAppendSent;
    try {
      const acct = await api.addImapAccount({
        email: cleanEmail,
        display_name: displayName.trim() || cleanEmail.split("@")[0],
        username: username.trim() || undefined,
        password,
        imap_host: imapHost.trim() || undefined,
        imap_port: parsedImapPort,
        imap_tls: imapTls || "implicit_tls",
        smtp_host: smtpHost.trim() || undefined,
        smtp_port: parsedSmtpPort,
        smtp_tls: smtpTls || "implicit_tls",
        send_imap_id: effectiveSendImapId,
        auto_append_sent: effectiveAutoAppendSent,
        sync_policy: syncPolicyDraft,
        confirm_cross_domain_hosts: addConfirmRequired && confirmedForAdd,
      });
      const plainSig = sigDraft.trim();
      const useOriginalHtml = Boolean(sigHtmlDraft);
      let sigSavedOk = true;
      if (importPrefillSig && (plainSig || useOriginalHtml)) {
        try {
          if (plainSig && !useOriginalHtml) {
            await api.setAccountSignature(acct.id, plainSig);
          }
          await api.upsertSignature({
            name: acct.display_name || acct.email,
            account_id: acct.id,
            html_body:
              useOriginalHtml && sigHtmlDraft ? sigHtmlDraft : plainTextToSignatureHtml(plainSig),
            text_body: plainSig,
            is_default_new: true,
            is_default_reply: true,
            include_separator: !useOriginalHtml,
          });
          onSignatureSaved();
        } catch (sigErr) {
          sigSavedOk = false;
          toast.warning(
            t("acct.addedSigSaveFailed", { email: acct.email, err: String(sigErr) }),
          );
        }
      }
      if (sigSavedOk) {
        toast.success(t("acct.added", { email: acct.email }));
      }
      onPolicySaved?.();
      onAccountSaved(acct, true);
    } catch (err) {
      if (isCrossDomainConfirmError(err)) {
        handleCrossDomainBackendRejection(currentHostCheckKey);
        return;
      }
      const raw = String(err);
      setErrorState(classifyAccountError(raw, { stage: "saving", isPreset: Boolean(matchedPreset) }));
      toast.error(t("acct.addFailed", { err: raw }));
    } finally {
      setBusy(false);
    }
  };

  const handleConvertLegacySignature = async () => {
    if (!editingAccount) return;
    const legacyText = (signatures[editingAccount.id] ?? "").trim();
    if (!legacyText) return;
    setSavingSig(true);
    try {
      const created = await api.upsertSignature({
        id: null,
        name: editingAccount.display_name || editingAccount.email,
        account_id: editingAccount.id,
        html_body: plainTextToSignatureHtml(legacyText),
        text_body: legacyText,
        is_default_new: true,
        is_default_reply: true,
        include_separator: true,
      });
      await api.setAccountSignature(editingAccount.id, "");
      onSignatureSaved();
      toast.success(t("acct.sigConverted", { name: created.name }));
      onOpenSignatureSettings?.({ signatureId: created.id });
    } catch (err) {
      toast.error(t("acct.saveSigFailed", { err: String(err) }));
    } finally {
      setSavingSig(false);
    }
  };

  const handleQuickAssignSignature = async (sigId: string) => {
    if (!editingAccount) return;
    setSavingSig(true);
    try {
      const targetSig = namedSignatures.find((s) => s.id === sigId);
      if (!sigId) {
        await api.setDefaultSignature(editingAccount.id, "new", null);
        await api.setDefaultSignature(editingAccount.id, "reply", null);
      } else if (targetSig && targetSig.account_id === editingAccount.id) {
        await api.setDefaultSignature(editingAccount.id, "new", targetSig.id);
        await api.setDefaultSignature(editingAccount.id, "reply", targetSig.id);
      } else if (targetSig) {
        const bound = await api.upsertSignature({
          id: null,
          name: targetSig.name,
          account_id: editingAccount.id,
          html_body: targetSig.html_body,
          text_body: targetSig.text_body,
          is_default_new: true,
          is_default_reply: true,
          include_separator: targetSig.include_separator,
        });
        toast.success(t("acct.sigAssigned", { name: bound.name }));
        onSignatureSaved();
        setSigChooserOpen(false);
        return;
      }
      onSignatureSaved();
      setSigChooserOpen(false);
      toast.success(t("sig.defaultNewUpdated"));
    } catch (err) {
      toast.error(t("acct.saveSigFailed", { err: String(err) }));
    } finally {
      setSavingSig(false);
    }
  };

  const passwordLabel = editingAccount
    ? t("acct.passwordLabel")
    : providerMeta
      ? t(providerMeta.passwordLabelKey)
      : t("acct.pwLabel.generic");

  const passwordPlaceholder = editingAccount
    ? t("acct.passwordKeepHint")
    : providerMeta?.secretKind === "auth_code"
      ? t("acct.pwPlaceholder.authCode")
      : providerMeta?.secretKind === "app_password"
        ? t("acct.pwPlaceholder.appPassword")
        : t("acct.passwordPlaceholder");

  const emailPlaceholder = pendingQuickDomain
    ? t("acct.emailPrefixPlaceholder")
    : otherSelected
      ? t("acct.emailOtherPlaceholder")
      : t("acct.emailPlaceholder");

  const syncSummary = formatSyncPolicySummary(syncPolicyDraft, t);

  const renderServerFields = () => {
    const smtpFailed = Boolean(testResult && testResult.smtp_tested && !testResult.smtp_ok);
    return (
      <div ref={serverSectionRef} className="rf-acct-subsection">
        <div className="rf-acct-subsection-head">
          <span className="rf-acct-subsection-title">{t("acct.serverSectionTitle")}</span>
          <div className="rf-acct-subsection-actions">
            {!editingAccount && (
              <button
                type="button"
                className="rf-btn-secondary"
                style={{ height: 26, fontSize: 11.5 }}
                disabled={detecting || busy}
                onClick={() => void handleDetectServers(false)}
              >
                <RefreshCw size={12} className={detecting ? "spin" : undefined} aria-hidden="true" />
                <span>{detecting ? t("acct.detectingServers") : t("acct.detectServersBtn")}</span>
              </button>
            )}
          </div>
        </div>

        <div className="rf-field">
          <label htmlFor={usernameInputId}>{t("acct.usernameLabel")}</label>
          <input
            id={usernameInputId}
            className="rf-input mono"
            value={username}
            disabled={busy}
            onChange={(e) => setUsername(e.target.value)}
            placeholder={t("acct.usernamePlaceholder")}
          />
        </div>

        <div className="rf-acct-server-grid">
          <div className="rf-field" style={{ minWidth: 0 }}>
            <label>{t("acct.imapHost")}</label>
            <input
              className="rf-input mono"
              value={imapHost}
              onChange={(e) => {
                markManualHostTouched();
                setConfirmedHostFingerprint(null);
                const nextHost = e.target.value;
                setImapHost(nextHost);
                const inferred = inferHostProviderFlags(nextHost);
                if (!manualSendImapIdTouchedRef.current) {
                  setSendImapId(inferred.sendImapId);
                }
                if (!manualAutoAppendSentTouchedRef.current) {
                  setAutoAppendSent(inferred.autoAppendSent);
                }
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
                markManualHostTouched();
                setConfirmedHostFingerprint(null);
                setImapPortDraft(e.target.value);
              }}
            />
          </div>
          <div className="rf-field">
            <label>{t("acct.tlsMode")}</label>
            <select
              className="rf-input"
              aria-label={`IMAP ${t("acct.tlsMode")}`}
              value={imapTls}
              onChange={(e) => {
                markManualHostTouched();
                setConfirmedHostFingerprint(null);
                const v = e.target.value;
                setImapTls(v === "start_tls" ? "start_tls" : v === "implicit_tls" ? "implicit_tls" : "");
              }}
            >
              {imapTls === "" && <option value="">{t("acct.selectTlsPlaceholder")}</option>}
              <option value="implicit_tls">SSL/TLS</option>
              <option value="start_tls">STARTTLS</option>
            </select>
          </div>
        </div>

        <div className="rf-acct-server-grid">
          <div className="rf-field" style={{ minWidth: 0 }}>
            <label>{t("acct.smtpHost")}</label>
            <input
              className="rf-input mono"
              value={smtpHost}
              onChange={(e) => {
                markManualHostTouched();
                setConfirmedHostFingerprint(null);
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
                markManualHostTouched();
                setConfirmedHostFingerprint(null);
                setSmtpPortDraft(e.target.value);
              }}
            />
          </div>
          <div className="rf-field">
            <label>{t("acct.tlsMode")}</label>
            <select
              className="rf-input"
              aria-label={`SMTP ${t("acct.tlsMode")}`}
              value={smtpTls}
              onChange={(e) => {
                markManualHostTouched();
                setConfirmedHostFingerprint(null);
                const v = e.target.value;
                setSmtpTls(v === "start_tls" ? "start_tls" : v === "implicit_tls" ? "implicit_tls" : "");
              }}
            >
              {smtpTls === "" && <option value="">{t("acct.selectTlsPlaceholder")}</option>}
              <option value="implicit_tls">SSL/TLS</option>
              <option value="start_tls">STARTTLS</option>
            </select>
          </div>
        </div>

        <label className="rf-toggle-row">
          <span>{t("acct.sendImapId")}</span>
          <input
            type="checkbox"
            checked={sendImapId}
            onChange={(e) => {
              manualSendImapIdTouchedRef.current = true;
              setSendImapId(e.target.checked);
            }}
          />
        </label>
        <label className="rf-toggle-row">
          <span>{t("acct.autoAppendSent")}</span>
          <input
            type="checkbox"
            checked={autoAppendSent}
            onChange={(e) => {
              manualAutoAppendSentTouchedRef.current = true;
              setAutoAppendSent(e.target.checked);
            }}
          />
        </label>

        {errorState?.category === "server" && <InlineErrorBox error={errorState} t={t} />}

        {testResult && !smtpFailed && (
          <div role="status" className="rf-acct-test-ok">
            <div>
              <strong>{t("acct.testOk")}</strong> ·{" "}
              {t("acct.testSummary", {
                folders: testResult.folder_count,
                idle: testResult.idle_supported ? t("acct.supported") : t("acct.unsupported"),
                rfcId: testResult.id_handshake_sent ? t("acct.idSent") : t("acct.idNotTriggered"),
              })}
            </div>
            {testResult.smtp_tested && testResult.smtp_ok && (
              <div className="rf-acct-test-ok-sub">
                <Check size={12} aria-hidden="true" />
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
              <div className="rf-acct-test-ok-sub">
                {t("acct.sampleFolders", {
                  folders: testResult.sample_folders.join(t("reading.keywordSep")),
                })}
              </div>
            )}
          </div>
        )}
      </div>
    );
  };

  const renderSyncPolicyFields = () => {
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

    return (
      <div className="rf-acct-subsection">
        <div className="rf-acct-subsection-head">
          <div>
            <span className="rf-acct-subsection-title">{t("accounts.syncPolicyTitle")}</span>
            <div className="rf-acct-field-hint">{t("accounts.syncPolicyDesc")}</div>
          </div>
          {editingAccount && (
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 26, fontSize: 11.5, flexShrink: 0 }}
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
          <div className="rf-acct-field-hint">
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
          <div className="rf-acct-field-hint">{t("accounts.syncAutoDisabledHint")}</div>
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

        <div className="rf-acct-field-hint">
          {syncPolicyDraft.download_scope === "headers_only"
            ? t("accounts.syncScopeHeadersDesc")
            : syncPolicyDraft.download_scope === "body_only"
              ? t("accounts.syncScopeBodyDesc")
              : t("accounts.syncScopeFullDesc")}
        </div>

        <div>
          <button
            type="button"
            className="rf-acct-raw-toggle"
            aria-expanded={syncAdvancedOpen}
            onClick={() => setSyncAdvancedOpen((v) => !v)}
          >
            {syncAdvancedOpen ? <ChevronDown size={13} aria-hidden="true" /> : <ChevronRight size={13} aria-hidden="true" />}
            <span>
              {syncAdvancedOpen
                ? t("accounts.syncAdvancedToggleHide")
                : t("accounts.syncAdvancedToggleShow")}
            </span>
          </button>
        </div>

        {syncAdvancedOpen && (
          <div className="rf-acct-advanced-sync">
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
                <span className="rf-acct-field-hint">{t("accounts.syncMaxDownloadMbHint")}</span>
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
                      download_inline_images_kb: Math.max(
                        0,
                        Number.parseInt(e.target.value, 10) || 0,
                      ),
                    }))
                  }
                />
                <span className="rf-acct-field-hint">{t("accounts.syncInlineKbHint")}</span>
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
            <div className="rf-acct-field-hint">{t("accounts.syncRetentionSafetyNote")}</div>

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
                      max_messages_per_folder: Math.max(
                        10,
                        Number.parseInt(e.target.value, 10) || 10,
                      ),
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
                <span className="rf-acct-field-hint">{t("accounts.syncIntervalMinsHint")}</span>
              </div>
            </div>

            <label className="rf-toggle-row">
              <span>{t("accounts.syncJunkTrashLabel")}</span>
              <input
                type="checkbox"
                checked={syncPolicyDraft.sync_junk_and_trash}
                onChange={(e) =>
                  setSyncPolicyDraft((prev) => ({
                    ...prev,
                    sync_junk_and_trash: e.target.checked,
                  }))
                }
              />
            </label>

            <div className="rf-field">
              <label>{t("accounts.syncExcludedFoldersLabel")}</label>
              {acctFolders.length === 0 ? (
                <div className="rf-acct-field-hint">{t("accounts.syncExcludedFoldersEmpty")}</div>
              ) : (
                <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
                  {acctFolders.map((f) => {
                    const excluded = syncPolicyDraft.excluded_folders.includes(f.imap_name);
                    return (
                      <label
                        key={f.id}
                        style={{ display: "inline-flex", alignItems: "center", gap: 4, fontSize: 12 }}
                      >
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
      </div>
    );
  };

  const renderSpecialFolderMapping = () => {
    if (!editingAccount || editingAccount.kind !== "imap") return null;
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
      <div className="rf-acct-subsection" data-testid="special-folder-mapping-section">
        <div className="rf-acct-subsection-head">
          <div>
            <span className="rf-acct-subsection-title">{t("accounts.specialFoldersTitle")}</span>
            <div className="rf-acct-field-hint">{t("accounts.specialFoldersDesc")}</div>
          </div>
          <button
            type="button"
            className="rf-btn-secondary"
            style={{ height: 26, fontSize: 11.5, flexShrink: 0 }}
            disabled={savingRoleOverrides || selectableFolders.length === 0}
            onClick={handleSaveRoleOverrides}
          >
            {savingRoleOverrides ? t("common.saving") : t("accounts.specialFoldersSaveBtn")}
          </button>
        </div>
        {selectableFolders.length === 0 ? (
          <div className="rf-acct-field-hint">{t("accounts.specialFoldersEmpty")}</div>
        ) : (
          <div className="rf-field-grid">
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
                          {taken ? `${fullPath}${t("accounts.specialFoldersInUseSuffix")}` : fullPath}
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
  };

  const primarySubmitLabel = editingAccount
    ? busy
      ? t("common.saving")
      : t("acct.saveChanges")
    : busy
      ? t("common.processing")
      : t("acct.autoSetupBtn");

  const stageText =
    autoStage === "discovering"
      ? t("acct.stageShortDiscovering")
      : autoStage === "verifying"
        ? t("acct.stageShortVerifying")
        : autoStage === "saving"
          ? t("acct.stageShortSaving")
          : null;

  const showCollapsedServerError =
    !editingAccount && !moreOptionsOpen && errorState?.category === "server";

  return (
    <div className="rf-acct-form-shell">
      {canGoBack && (
        <div>
          <button type="button" className="rf-acct-back-btn" onClick={onCancel}>
            <ArrowLeft size={14} strokeWidth={1.75} aria-hidden="true" />
            <span>{backLabel || t("acct.backToList")}</span>
          </button>
        </div>
      )}

      {!editingAccount && prefill && (
        <div className="rf-cimp-callout" data-testid="acct-prefill-banner">
          <Info size={14} strokeWidth={1.8} aria-hidden="true" />
          <span>
            {t("acct.prefillBanner", {
              client: prefillClientLabel(prefill.source_client),
            })}
          </span>
        </div>
      )}

      <div className="rf-acct-form-header">
        {editingAccount ? (
          <div className="rf-acct-edit-title-row">
            <ProviderLogo
              imapHost={editingAccount.imap_host}
              kind={editingAccount.kind}
              size={24}
              decorative
            />
            <div style={{ minWidth: 0 }}>
              <h2 className="rf-acct-form-title">
                {t("acct.editTitle", { email: editingAccount.email })}
              </h2>
            </div>
          </div>
        ) : (
          <>
            <h2 className="rf-acct-form-title">{t("acct.addTitle")}</h2>
            <p className="rf-acct-form-subtitle">{t("acct.addSubtitle")}</p>
          </>
        )}
      </div>

      {/* Step 1: Email input (auto-focused in add mode) */}
      {!editingAccount && (
        <div className="rf-field">
          <label htmlFor={emailInputId}>{t("acct.emailLabel")}</label>
          <div className="rf-acct-email-wrap">
            <input
              ref={emailInputRef}
              id={emailInputId}
              type="email"
              className={`rf-input rf-acct-email-input${pendingQuickDomain ? " has-suffix" : ""}`}
              value={email}
              disabled={busy}
              autoComplete="email"
              onChange={(e) => void handleEmailChange(e.target.value)}
              onKeyDown={(e) => {
                if (pendingQuickDomain && !email.includes("@")) {
                  if (e.key === "Enter" && email.trim()) {
                    e.preventDefault();
                    commitPendingDomain(true);
                  } else if (e.key === "Tab" && !e.shiftKey && email.trim()) {
                    commitPendingDomain(false);
                  }
                }
              }}
              onBlur={(e) => {
                if (pendingQuickDomain && email.trim() && !email.includes("@")) {
                  const nextEl = e.relatedTarget as HTMLElement | null;
                  if (!nextEl?.closest("[data-quick-provider]")) {
                    commitPendingDomain(false);
                  }
                }
              }}
              placeholder={emailPlaceholder}
            />
            {pendingQuickDomain && !email.includes("@") && (
              <button
                type="button"
                className="rf-acct-domain-suffix mono"
                tabIndex={-1}
                title={t("acct.completeDomainTip", { domain: pendingQuickDomain })}
                onClick={() => {
                  if (!commitPendingDomain(true)) {
                    emailInputRef.current?.focus();
                  }
                }}
              >
                @{pendingQuickDomain}
              </button>
            )}
          </div>
        </div>
      )}

      {/* Quick-pick providers (collapsed once provider identified) */}
      {!editingAccount && !providerIdentified && (
        <div className="rf-provider-quick-section">
          <div className="rf-acct-micro-label">{t("acct.quickProvidersLabel")}</div>
          <div
            className="rf-provider-quick-grid"
            role="group"
            aria-label={t("acct.quickProvidersLabel")}
          >
            {QUICK_PROVIDERS.map((item, idx) => {
              const isSelected =
                (item.domain !== null && pendingQuickDomain === item.domain) ||
                (item.domain === null && otherSelected);
              return (
                <button
                  key={item.id}
                  ref={(el) => {
                    quickProviderBtnsRef.current[idx] = el;
                  }}
                  type="button"
                  data-quick-provider={item.id}
                  className={`rf-provider-quick-btn${isSelected ? " active" : ""}`}
                  aria-pressed={isSelected}
                  disabled={busy}
                  onClick={() => handleSelectQuickProvider(item.domain)}
                  onKeyDown={(e) => handleQuickProviderKeyDown(idx, e)}
                >
                  <ProviderLogo imapHost={item.imapHost} size={18} decorative />
                  <span>{t(item.labelKey)}</span>
                </button>
              );
            })}
          </div>
          {onOpenImportClients && !prefill && (
            <div className="rf-acct-import-entry" data-testid="add-account-import-entry">
              <div className="rf-acct-import-entry-text">
                <span className="rf-acct-micro-label">{t("acct.importFromClientsBtn")}</span>
                <span className="rf-acct-field-hint">{t("acct.importFromClientsHint")}</span>
              </div>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={busy}
                onClick={onOpenImportClients}
              >
                <FolderInput size={13} aria-hidden="true" />
                <span>{t("acct.importFromClientsBtn")}</span>
              </button>
            </div>
          )}
        </div>
      )}

      {/* Step 2: Provider identity row (Add mode, after identification) */}
      {providerIdentified && (
        <div className="rf-provider-id-row" data-testid="provider-identity-row">
          <div className="rf-provider-id-main">
            <ProviderLogo
              imapHost={matchedPreset?.imap_host ?? discoveredConfig?.imap_host ?? null}
              size={22}
              decorative
            />
            <div className="rf-provider-id-text">
              <span className="rf-provider-id-name">
                {localizedPreset?.label ?? discoveredConfig?.provider_label ?? activeDomain}
              </span>
              {!matchedPreset && !discoveredConfig && (
                <span className="rf-badge-tag">{t("acct.customDomainTag")}</span>
              )}
              {discoveredConfig && discoveredConfig.source !== "preset" && (
                <span className="rf-badge-tag">{sourceLabel(discoveredConfig.source)}</span>
              )}
            </div>
          </div>
          <button
            type="button"
            className="rf-acct-change-btn"
            disabled={busy}
            onClick={() => {
              setChangingProvider(true);
              setErrorState(null);
              window.requestAnimationFrame(() => {
                emailInputRef.current?.focus();
                emailInputRef.current?.select();
              });
            }}
          >
            {t("acct.changeProvider")}
          </button>
        </div>
      )}

      {/* OAuth unsupported branch: block password & disable submit */}
      {providerIdentified && isPersonalOauth && (
        <div className="rf-acct-callout is-unsupported" role="alert">
          <div className="rf-acct-callout-head">
            <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" />
            <strong>{t("acct.oauthUnsupportedTitle")}</strong>
          </div>
          <p className="rf-acct-callout-body">{t("acct.oauthPersonalNotice")}</p>
          {helpUrl && (
            <button
              type="button"
              className="rf-acct-help-link"
              onClick={() => void api.openExternalUrl(helpUrl)}
            >
              <span>{t("acct.openMicrosoftNotice")}</span>
              <ExternalLink size={12} aria-hidden="true" />
            </button>
          )}
        </div>
      )}

      {/* Supported preset or custom domain password section (Add mode) */}
      {providerIdentified && !isPersonalOauth && (
        <div className="rf-acct-step-body">
          {missingTlsChoice && (
            <div
              className="rf-cimp-callout is-warn"
              role="alert"
              data-testid="prefill-plaintext-warning"
            >
              <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" />
              <div className="rf-cimp-callout-body">
                <strong>{t("acct.prefillPlaintextTitle")}</strong>
                <span>{t("acct.prefillPlaintextBody")}</span>
              </div>
            </div>
          )}

          {prefill?.smtp_username &&
            activeDomain === (prefill.email.trim().split("@")[1]?.toLowerCase() ?? "") && (
              <div
                className="rf-cimp-callout is-warn"
                role="status"
                data-testid="acct-smtp-username-notice"
              >
                <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" />
                <span>
                  {t("acct.prefillSmtpUsernameDiff", {
                    smtpUser: prefill.smtp_username,
                    imapUser: username.trim() || prefill.username || prefill.email,
                  })}
                </span>
              </div>
            )}

          {/* Guidance ABOVE the password input */}
          {providerMeta ? (
            <div className="rf-acct-guidance" data-testid="provider-auth-guidance">
              {providerMeta.notWebPassword && (
                <div className="rf-acct-guidance-warn">
                  <KeyRound size={13} strokeWidth={1.85} aria-hidden="true" />
                  <span>
                    {providerMeta.secretKind === "app_password"
                      ? t("acct.notWebPasswordAppPw")
                      : t("acct.notWebPasswordAuthCode")}
                  </span>
                </div>
              )}
              <p className="rf-acct-guidance-steps">{t(providerMeta.stepsKey)}</p>
              {prefill && (prefill.imap_auth_oauth || prefill.smtp_auth_oauth) && (
                <p className="rf-acct-guidance-steps">{t("acct.prefillOauthHint")}</p>
              )}
              {helpUrl && (
                <button
                  type="button"
                  className="rf-acct-help-link"
                  onClick={() => void api.openExternalUrl(helpUrl)}
                >
                  <span>{t("acct.openOfficialGuide")}</span>
                  <ExternalLink size={12} aria-hidden="true" />
                </button>
              )}
            </div>
          ) : (Boolean(prefill && (prefill.imap_auth_oauth || prefill.smtp_auth_oauth)) ||
              (!discoveredConfig && !imapHost.trim())) ? (
            <div className="rf-acct-guidance is-neutral" data-testid="custom-domain-guidance">
              <div className="rf-acct-guidance-neutral-row">
                <Info size={13} strokeWidth={1.8} aria-hidden="true" />
                <span>
                  {prefill && (prefill.imap_auth_oauth || prefill.smtp_auth_oauth)
                    ? t("acct.prefillOauthHint")
                    : t("acct.customDomainHint", { domain: activeDomain })}
                </span>
              </div>
            </div>
          ) : null}

          <div className="rf-field">
            <label htmlFor={passwordInputId}>{passwordLabel}</label>
            <div className="rf-acct-pw-row">
              <input
                ref={passwordInputRef}
                id={passwordInputId}
                type={showPassword ? "text" : "password"}
                className="rf-input"
                style={{ flex: 1, minWidth: 0 }}
                value={password}
                disabled={busy}
                autoComplete="current-password"
                onChange={(e) => setPassword(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !busy && !testingConn) {
                    e.preventDefault();
                    void handleVerifyAndAdd();
                  }
                }}
                placeholder={passwordPlaceholder}
              />
              <button
                type="button"
                className="rf-btn-secondary"
                aria-label={showPassword ? t("acct.hidePassword") : t("acct.showPassword")}
                title={showPassword ? t("acct.hidePassword") : t("acct.showPassword")}
                onClick={() => setShowPassword((v) => !v)}
                style={{ padding: "0 8px", flexShrink: 0 }}
              >
                {showPassword ? <EyeOff size={14} aria-hidden="true" /> : <Eye size={14} aria-hidden="true" />}
              </button>
            </div>
            <span className="rf-acct-field-hint">{t("acct.credentialSafeHint")}</span>
          </div>

          {errorState?.category === "auth" && <InlineErrorBox error={errorState} t={t} />}

          {/* Single collapsible "More options" containing Display Name, Manual Server, Sync Policy */}
          <div className="rf-acct-more-wrap">
            <button
              type="button"
              className="rf-acct-more-trigger"
              aria-expanded={moreOptionsOpen}
              onClick={() => setMoreOptionsOpen((v) => !v)}
            >
              <span className="rf-acct-more-left">
                {moreOptionsOpen ? (
                  <ChevronDown size={14} aria-hidden="true" />
                ) : (
                  <ChevronRight size={14} aria-hidden="true" />
                )}
                <span>{t("acct.moreOptionsLabel")}</span>
              </span>
              {!moreOptionsOpen && (
                <span className="rf-acct-more-summary">
                  {t("acct.moreOptionsSummary", { summary: syncSummary })}
                </span>
              )}
            </button>

            {moreOptionsOpen && (
              <div className="rf-acct-more-body">
                <div className="rf-field">
                  <label htmlFor={displayNameInputId}>{t("acct.displayNameLabel")}</label>
                  <input
                    id={displayNameInputId}
                    className="rf-input"
                    value={displayName}
                    disabled={busy}
                    onChange={(e) => setDisplayName(e.target.value)}
                    placeholder={t("acct.displayNamePlaceholder")}
                  />
                </div>
                {prefill && (Boolean(sigHtmlDraft) || sigDraft.trim().length > 0 || prefill.external_signature_skipped) && (
                  <div className="rf-field">
                    <label htmlFor={signatureInputId}>{t("acct.prefillSignatureLabel")}</label>
                    {prefill.external_signature_skipped && (
                      <span className="rf-acct-field-hint">
                        {t("acct.prefillExternalSigSkipped")}
                      </span>
                    )}
                    {(Boolean(sigHtmlDraft) || sigDraft.trim().length > 0) && (
                      <div className="rf-acct-sig-card">
                        <label className="rf-inline-check" htmlFor={signatureInputId}>
                          <input
                            id={signatureInputId}
                            type="checkbox"
                            checked={importPrefillSig}
                            disabled={busy}
                            onChange={(e) => setImportPrefillSig(e.target.checked)}
                          />
                          <span>{t("acct.prefillImportSigCheck")}</span>
                        </label>
                        {sigHtmlDraft && countMissingSignatureImages(sigHtmlDraft) > 0 && (
                          <div className="rf-acct-field-hint">
                            {t("acct.prefillMissingImagesHint", {
                              count: countMissingSignatureImages(sigHtmlDraft),
                            })}
                          </div>
                        )}
                        <iframe
                          className="rf-acct-sig-preview-frame"
                          title={t("acct.prefillSignatureLabel")}
                          sandbox="allow-same-origin"
                          srcDoc={buildSignatureIframeSrcDoc(
                            sigHtmlDraft || plainTextToSignatureHtml(sigDraft),
                            {
                              editable: false,
                              minHeightPx: 68,
                              padding: "8px 10px",
                              missingLabel: t("sig.clickToAddImg"),
                            },
                          )}
                        />
                      </div>
                    )}
                  </div>
                )}
                {renderServerFields()}
                {renderSyncPolicyFields()}
              </div>
            )}
          </div>
        </div>
      )}

      {/* Edit mode single-column body */}
      {editingAccount && (
        <div className="rf-acct-step-body">
          <div className="rf-field">
            <label htmlFor={displayNameInputId}>{t("acct.displayNameLabel")}</label>
            <input
              id={displayNameInputId}
              className="rf-input"
              value={displayName}
              disabled={busy}
              onChange={(e) => setDisplayName(e.target.value)}
              placeholder={t("acct.displayNamePlaceholder")}
            />
          </div>

          {editingAccount.kind === "imap" && (
            <>
              <div className="rf-field">
                <label htmlFor={passwordInputId}>{passwordLabel}</label>
                <div className="rf-acct-pw-row">
                  <input
                    ref={passwordInputRef}
                    id={passwordInputId}
                    type={showPassword ? "text" : "password"}
                    className="rf-input"
                    style={{ flex: 1, minWidth: 0 }}
                    value={password}
                    disabled={busy}
                    onChange={(e) => setPassword(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !busy && !testingConn) {
                        e.preventDefault();
                        void handleSaveWithoutVerify();
                      }
                    }}
                    placeholder={passwordPlaceholder}
                  />
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    aria-label={showPassword ? t("acct.hidePassword") : t("acct.showPassword")}
                    title={showPassword ? t("acct.hidePassword") : t("acct.showPassword")}
                    onClick={() => setShowPassword((v) => !v)}
                    style={{ padding: "0 8px", flexShrink: 0 }}
                  >
                    {showPassword ? <EyeOff size={14} aria-hidden="true" /> : <Eye size={14} aria-hidden="true" />}
                  </button>
                </div>
              </div>

              {errorState?.category === "auth" && <InlineErrorBox error={errorState} t={t} />}

              {/* Account Signature preview + direct jump to rich signature editor */}
              {(() => {
                const activeNewSig = resolveDefaultSignature(namedSignatures, editingAccount.id, "new");
                const activeReplySig = resolveDefaultSignature(namedSignatures, editingAccount.id, "reply");
                const activeSig = activeNewSig ?? activeReplySig;
                const legacyPlain = (signatures[editingAccount.id] ?? "").trim();
                const selectableSigs = namedSignatures.filter(
                  (s) => s.account_id === editingAccount.id || s.account_id === null,
                );
                const previewHtml = activeSig
                  ? activeSig.html_body.trim() || plainTextToSignatureHtml(activeSig.text_body)
                  : legacyPlain
                    ? plainTextToSignatureHtml(legacyPlain)
                    : "";
                return (
                  <div className="rf-acct-subsection">
                    <div className="rf-acct-subsection-head">
                      <div>
                        <span className="rf-acct-subsection-title">
                          {t("acct.sendSigLabel")}
                        </span>
                        <div className="rf-acct-field-hint">
                          {activeSig
                            ? t("acct.sigActiveSummary", {
                                name: activeSig.name,
                                scope:
                                  activeSig.account_id === editingAccount.id
                                    ? t("acct.sigScopeAccount")
                                    : t("sig.globalBadge"),
                              })
                            : legacyPlain
                              ? t("acct.sigLegacyActiveHint")
                              : t("acct.sigNoneHint")}
                        </div>
                      </div>
                      <div style={{ display: "inline-flex", alignItems: "center", gap: 6, flexWrap: "wrap", flexShrink: 0 }}>
                        {activeSig ? (
                          <>
                            <button
                              type="button"
                              className="rf-btn-secondary"
                              style={{ height: 26, fontSize: 11.5 }}
                              onClick={() =>
                                onOpenSignatureSettings?.({ signatureId: activeSig.id })
                              }
                            >
                              <PenLine size={12} aria-hidden="true" />
                              <span>{t("acct.editSigBtn")}</span>
                            </button>
                            <button
                              type="button"
                              className="rf-btn-secondary"
                              style={{ height: 26, fontSize: 11.5 }}
                              onClick={() => setSigChooserOpen((v) => !v)}
                            >
                              <span>{t("acct.chooseSigBtn")}</span>
                            </button>
                          </>
                        ) : legacyPlain ? (
                          <>
                            <button
                              type="button"
                              className="rf-btn-primary"
                              style={{ height: 26, fontSize: 11.5 }}
                              disabled={savingSig}
                              onClick={() => void handleConvertLegacySignature()}
                            >
                              <PenLine size={12} aria-hidden="true" />
                              <span>{t("acct.convertLegacySigBtn")}</span>
                            </button>
                            {selectableSigs.length > 0 && (
                              <button
                                type="button"
                                className="rf-btn-secondary"
                                style={{ height: 26, fontSize: 11.5 }}
                                onClick={() => setSigChooserOpen((v) => !v)}
                              >
                                <span>{t("acct.chooseSigBtn")}</span>
                              </button>
                            )}
                          </>
                        ) : (
                          <>
                            <button
                              type="button"
                              className="rf-btn-secondary"
                              style={{ height: 26, fontSize: 11.5 }}
                              onClick={() =>
                                onOpenSignatureSettings?.({
                                  createForAccountId: editingAccount.id,
                                })
                              }
                            >
                              <Plus size={12} aria-hidden="true" />
                              <span>{t("acct.createSigBtn")}</span>
                            </button>
                            {selectableSigs.length > 0 && (
                              <button
                                type="button"
                                className="rf-btn-secondary"
                                style={{ height: 26, fontSize: 11.5 }}
                                onClick={() => setSigChooserOpen((v) => !v)}
                              >
                                <span>{t("acct.chooseSigBtn")}</span>
                              </button>
                            )}
                          </>
                        )}
                      </div>
                    </div>

                    {sigChooserOpen && (
                      <div className="rf-acct-sig-chooser">
                        <select
                          id={signatureInputId}
                          className="rf-input"
                          aria-label={t("acct.chooseSigBtn")}
                          disabled={savingSig}
                          value={activeSig?.id ?? ""}
                          onChange={(e) => void handleQuickAssignSignature(e.target.value)}
                        >
                          <option value="">{t("compose.noSig")}</option>
                          {selectableSigs.map((s) => (
                            <option key={s.id} value={s.id}>
                              {s.name}
                              {s.account_id === null ? t("sig.globalParen") : ""}
                            </option>
                          ))}
                        </select>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          style={{ height: 28, fontSize: 11.5, flexShrink: 0 }}
                          onClick={() =>
                            onOpenSignatureSettings?.({
                              createForAccountId: editingAccount.id,
                            })
                          }
                        >
                          <Plus size={12} aria-hidden="true" />
                          <span>{t("acct.createSigBtn")}</span>
                        </button>
                      </div>
                    )}

                    {previewHtml && (
                      <div className="rf-acct-sig-card">
                        <iframe
                          className="rf-acct-sig-preview-frame"
                          title={t("acct.sigPreviewTitle")}
                          sandbox="allow-same-origin"
                          srcDoc={buildSignatureIframeSrcDoc(previewHtml, {
                            includeSeparator: activeSig ? activeSig.include_separator : true,
                            editable: false,
                            minHeightPx: 72,
                            padding: "8px 10px",
                            missingLabel: t("sig.clickToAddImg"),
                          })}
                        />
                      </div>
                    )}
                  </div>
                );
              })()}

              {renderServerFields()}
              {renderSyncPolicyFields()}
              {renderSpecialFolderMapping()}
            </>
          )}
        </div>
      )}

      {/* Cross-domain server hostname confirmation gate (RF-04) */}
      {needsCrossDomainConfirm && (
        <div
          ref={hostConfirmBoxRef}
          className="rf-acct-host-confirm"
          role="region"
          aria-label={t("acct.crossDomainConfirmTitle")}
          data-testid="cross-domain-host-confirm"
        >
          <div className="rf-acct-host-confirm-head">
            <AlertTriangle size={15} strokeWidth={1.8} aria-hidden="true" />
            <strong>{t("acct.crossDomainConfirmTitle")}</strong>
            {discoveredConfig && discoveredConfig.source !== "preset" && (
              <span className="rf-badge-tag">{sourceLabel(discoveredConfig.source)}</span>
            )}
          </div>
          <p className="rf-acct-host-confirm-desc">
            {t("acct.crossDomainConfirmDesc", { domain: activeDomain || email.trim() })}
          </p>
          <div className="rf-acct-host-confirm-list">
            <div className="rf-acct-host-confirm-row">
              <span className="rf-acct-host-confirm-proto">{t("acct.crossDomainConfirmImap")}</span>
              <span className="rf-acct-host-confirm-host mono">
                {imapHost.trim()}:{imapPortDraft || "993"} ·{" "}
                {tlsDisplay(imapTls === "start_tls" ? "start_tls" : "implicit_tls")}
              </span>
            </div>
            {smtpHost.trim() && (
              <div className="rf-acct-host-confirm-row">
                <span className="rf-acct-host-confirm-proto">
                  {t("acct.crossDomainConfirmSmtp")}
                </span>
                <span className="rf-acct-host-confirm-host mono">
                  {smtpHost.trim()}:{smtpPortDraft || "465"} ·{" "}
                  {tlsDisplay(smtpTls === "start_tls" ? "start_tls" : "implicit_tls")}
                </span>
              </div>
            )}
          </div>
          <div className="rf-acct-host-confirm-footer">
            <label className="rf-acct-host-confirm-check">
              <input
                type="checkbox"
                data-testid="cross-domain-host-confirm-checkbox"
                checked={isCrossDomainConfirmed}
                disabled={busy || testingConn}
                onChange={(e) =>
                  setConfirmedHostFingerprint(e.target.checked ? currentHostFingerprint : null)
                }
              />
              <span>{t("acct.crossDomainConfirmCheck")}</span>
            </label>
            {!editingAccount && !moreOptionsOpen && (
              <div>
                <button
                  type="button"
                  className="rf-acct-raw-toggle"
                  onClick={() => {
                    setMoreOptionsOpen(true);
                    window.requestAnimationFrame(() => {
                      serverSectionRef.current?.scrollIntoView?.({ block: "nearest" });
                    });
                  }}
                >
                  {t("acct.crossDomainConfirmEdit")}
                </button>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Keep general errors OR server errors visible when More Options is collapsed */}
      {(errorState?.category === "general" || showCollapsedServerError) && errorState && (
        <InlineErrorBox error={errorState} t={t} />
      )}

      {/* Submit row: shown in Edit mode or once provider is identified in Add mode */}
      {(editingAccount || providerIdentified) && (
        <div className="rf-acct-submit-row">
          <button
            type="button"
            className="rf-btn-primary"
            disabled={busy || testingConn || detecting || (!editingAccount && isPersonalOauth)}
            onClick={() => {
              if (editingAccount) {
                void handleSaveWithoutVerify();
              } else {
                void handleVerifyAndAdd();
              }
            }}
          >
            {busy && <Loader2 size={13} className="spin" aria-hidden="true" />}
            <span>{primarySubmitLabel}</span>
          </button>

          {stageText && (
            <span className="rf-acct-stage-inline" role="status" aria-live="polite">
              <Loader2 size={13} className="spin" aria-hidden="true" />
              <span>{stageText}</span>
            </span>
          )}

          {!stageText && !editingAccount && canSaveAnyway && !isPersonalOauth && (
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={busy || testingConn}
              onClick={() => void handleSaveWithoutVerify()}
            >
              <span>{t("acct.saveAnywayBtn")}</span>
            </button>
          )}

          {!stageText &&
            ((editingAccount && editingAccount.kind === "imap") ||
              (!editingAccount && moreOptionsOpen && !isPersonalOauth)) && (
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={testingConn || busy}
                onClick={() => void handleTestConnection()}
              >
                <PlugZap size={13} aria-hidden="true" />
                <span>{testingConn ? t("acct.testingConn") : t("acct.testConnBtn")}</span>
              </button>
            )}
        </div>
      )}
    </div>
  );
}

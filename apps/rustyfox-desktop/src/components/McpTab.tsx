import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  Eye,
  EyeOff,
  FolderOutput,
  RefreshCw,
  Shield,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import { getPreviewQueryParam } from "../utils/mail";
import type {
  AuditLogEntry,
  McpPolicy,
  McpSettingsSnapshot,
  SkillInstallState,
  SkillTargetStatus,
  WritePermission,
} from "../types";
import { ConfirmDialog } from "./ConfirmDialog";

interface McpTabProps {
  onPolicySaved: () => void;
  onDirtyChange?: (dirty: boolean) => void;
}

function fmtTs(ts: number): string {
  const d = new Date(ts * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

export function McpTab({ onPolicySaved, onDirtyChange }: McpTabProps) {
  const { t, lang } = useI18n();
  const isZh = lang.startsWith("zh");
  const tokenInputId = useId();
  const accountsInputId = useId();
  const domainsInputId = useId();
  const clientConfigSelectId = useId();
  const [snapshot, setSnapshot] = useState<McpSettingsSnapshot | null>(null);
  const [policy, setPolicy] = useState<McpPolicy | null>(null);
  const [audits, setAudits] = useState<AuditLogEntry[]>([]);
  const [skillTargets, setSkillTargets] = useState<SkillTargetStatus[]>([]);
  const [selectedSkillIds, setSelectedSkillIds] = useState<string[]>([]);
  const [showOtherSkills, setShowOtherSkills] = useState(
    () => getPreviewQueryParam("expandOtherSkills") === "1",
  );
  const [skillBusy, setSkillBusy] = useState(false);
  const [pendingOverwriteTarget, setPendingOverwriteTarget] = useState<SkillTargetStatus | null>(null);
  const [pendingExportConflictDir, setPendingExportConflictDir] = useState<string | null>(null);
  const [selectedClientConfigId, setSelectedClientConfigId] = useState<string>(
    () => getPreviewQueryParam("clientConfig") ?? "claude_code",
  );
  const [auditFilter, setAuditFilter] = useState<"all" | "denied" | "allowed">("all");
  const [showToken, setShowToken] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [domainsDraft, setDomainsDraft] = useState("");
  const [accountsDraft, setAccountsDraft] = useState("");
  const [maxSendsDraft, setMaxSendsDraft] = useState("20");
  const [maxRecipientsDraft, setMaxRecipientsDraft] = useState("20");
  const [maxAttachMbDraft, setMaxAttachMbDraft] = useState("10");
  const [approvalTimeoutDraft, setApprovalTimeoutDraft] = useState("55");
  const [pendingDirectAllow, setPendingDirectAllow] = useState<{
    field: "allow_delete" | "allow_permanent_delete" | "allow_send";
    label: string;
  } | null>(null);
  const [confirmDisableHideAuthOpen, setConfirmDisableHideAuthOpen] = useState(false);
  const [confirmRefreshOpen, setConfirmRefreshOpen] = useState(false);
  const [timeoutRangeHint, setTimeoutRangeHint] = useState<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);

  const syncDraftsFromPolicy = useCallback((p: McpPolicy) => {
    setDomainsDraft(p.limits.allowed_recipient_domains.join(", "));
    setAccountsDraft(p.limits.allowed_accounts.join(", "));
    setMaxSendsDraft(String(p.limits.max_sends_per_hour));
    setMaxRecipientsDraft(String(p.limits.max_recipients_per_send));
    setMaxAttachMbDraft(String(p.limits.max_attachment_read_mb));
    setApprovalTimeoutDraft(String(p.limits.approval_timeout_secs ?? 55));
  }, []);

  const defaultSelectedSkillIds = (targets: SkillTargetStatus[]): string[] => {
    const hasShared = targets.some(
      (item) => item.target_id === "shared_agents" && (item.detected || item.state !== "not_installed"),
    );
    return targets
      .filter((item) => {
        if (!item.detected) return false;
        // Only pre-check `not_installed` and `update_available`; never pre-check `up_to_date`
        // or `user_modified` (user-modified files require explicit overwrite confirmation).
        if (item.state !== "not_installed" && item.state !== "update_available") return false;
        // Newer Windsurf/Devin also reads `~/.agents/skills/`; avoid pre-checking legacy
        // `~/.codeium/windsurf/skills/` when shared_agents is already detected/installed.
        if (item.target_id === "windsurf" && hasShared && item.state === "not_installed") {
          return false;
        }
        return true;
      })
      .map((item) => item.target_id);
  };

  const refreshSkillTargets = useCallback(async () => {
    try {
      const targets = await api.listSkillTargets();
      const safeTargets = Array.isArray(targets) ? targets : [];
      setSkillTargets(safeTargets);
      setSelectedSkillIds((prev) => {
        if (prev.length > 0) {
          const valid = new Set(safeTargets.map((item) => item.target_id));
          return prev.filter((id) => valid.has(id));
        }
        return defaultSelectedSkillIds(safeTargets);
      });
    } catch {
      setSkillTargets([]);
    }
  }, []);

  const loadAll = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const [s, logs, targets] = await Promise.all([
        api.getMcpSettings(),
        api.listMcpAuditLog(100),
        api.listSkillTargets().catch(() => [] as SkillTargetStatus[]),
      ]);
      setSnapshot(s);
      setPolicy(s.policy);
      syncDraftsFromPolicy(s.policy);
      const safeLogs = Array.isArray(logs) ? logs : [];
      const safeTargets = Array.isArray(targets) ? targets : [];
      setAudits(safeLogs);
      setSkillTargets(safeTargets);
      setSelectedSkillIds((prev) => {
        if (prev.length > 0) {
          const valid = new Set(safeTargets.map((item) => item.target_id));
          return prev.filter((id) => valid.has(id));
        }
        return defaultSelectedSkillIds(safeTargets);
      });
      if (s.mcp_client_configs && s.mcp_client_configs.length > 0) {
        setSelectedClientConfigId((cur) =>
          s.mcp_client_configs.some((c) => c.id === cur) ? cur : s.mcp_client_configs[0].id,
        );
      }
    } catch (err) {
      const msg = String(err);
      setLoadError(msg);
      toast.error(t("mcp.loadFailed", { err: msg }));
    } finally {
      setLoading(false);
    }
  }, [syncDraftsFromPolicy, t]);

  useEffect(() => {
    void loadAll();
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, [loadAll]);

  const copyText = (key: string, value: string) => {
    void navigator.clipboard
      .writeText(value)
      .then(() => {
        setCopiedKey(key);
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => setCopiedKey(null), 1500);
        toast.success(t("mcp.copied"));
      })
      .catch((err) => {
        toast.error(t("mcp.copyFailed", { err: String(err) }));
      });
  };

  const clampInt = (raw: string, fallback: number, min: number, max: number) => {
    const parsed = Number.parseInt(raw.trim(), 10);
    if (!Number.isFinite(parsed)) return fallback;
    return Math.max(min, Math.min(max, parsed));
  };

  const splitList = (raw: string) =>
    raw
      .split(/[,，\n]+/)
      .map((s) => s.trim())
      .filter(Boolean);

  const buildNormalizedPolicy = useCallback(
    (base: McpPolicy): McpPolicy => ({
      ...base,
      limits: {
        ...base.limits,
        max_sends_per_hour: clampInt(maxSendsDraft, base.limits.max_sends_per_hour, 1, 500),
        max_recipients_per_send: clampInt(maxRecipientsDraft, base.limits.max_recipients_per_send, 1, 100),
        max_attachment_read_mb: clampInt(maxAttachMbDraft, base.limits.max_attachment_read_mb, 1, 100),
        approval_timeout_secs: clampInt(
          approvalTimeoutDraft,
          base.limits.approval_timeout_secs ?? 55,
          15,
          300,
        ),
        allowed_accounts: splitList(accountsDraft),
        allowed_recipient_domains: splitList(domainsDraft),
      },
    }),
    [
      accountsDraft,
      approvalTimeoutDraft,
      domainsDraft,
      maxAttachMbDraft,
      maxRecipientsDraft,
      maxSendsDraft,
    ],
  );

  const isDirty = useMemo(() => {
    if (!policy || !snapshot) return false;
    return JSON.stringify(buildNormalizedPolicy(policy)) !== JSON.stringify(snapshot.policy);
  }, [policy, snapshot, buildNormalizedPolicy]);

  const onDirtyChangeRef = useRef(onDirtyChange);
  onDirtyChangeRef.current = onDirtyChange;

  useEffect(() => {
    onDirtyChangeRef.current?.(isDirty);
  }, [isDirty]);

  useEffect(() => {
    return () => {
      onDirtyChangeRef.current?.(false);
    };
  }, []);

  type BoolPermField =
    | "allow_read"
    | "hide_auth_messages"
    | "allow_draft"
    | "allow_attachment_write"
    | "allow_mark_read_flag"
    | "allow_move_archive_label";
  type TriPermField = "allow_delete" | "allow_permanent_delete" | "allow_send";

  const updatePerm = (field: BoolPermField, value: boolean) => {
    if (!policy) return;
    setPolicy({
      ...policy,
      permissions: { ...policy.permissions, [field]: value },
    });
  };

  const requestTriPerm = (field: TriPermField, nextValue: WritePermission, label: string) => {
    if (!policy) return;
    if (policy.permissions[field] === nextValue) return;
    if (nextValue === true) {
      // Decision 2: switching to direct `true` requires an explicit secondary confirmation.
      setPendingDirectAllow({ field, label });
      return;
    }
    setPolicy({
      ...policy,
      permissions: { ...policy.permissions, [field]: nextValue },
    });
  };

  const renderTriPermRow = (
    field: TriPermField,
    label: string,
    title: string,
    dangerTone: boolean,
    withTopDivider = false,
  ) => {
    if (!policy) return null;
    const cur = policy.permissions[field] as WritePermission;
    const activeColor =
      cur === false
        ? "var(--ink-primary)"
        : cur === true && dangerTone
          ? "var(--status-danger)"
          : "var(--status-warn)";
    const modes: Array<{ value: WritePermission; text: string }> = [
      { value: false, text: t("mcp.permModeOff") },
      { value: "ask", text: t("mcp.permModeAsk") },
      { value: true, text: t("mcp.permModeAllow") },
    ];
    return (
      <div
        className="rf-toggle-row"
        title={title}
        style={{
          ...(withTopDivider
            ? {
                borderTop: "1px solid color-mix(in oklch, var(--status-warn) 35%, var(--edge))",
                marginTop: 4,
                paddingTop: 10,
              }
            : {}),
          gap: 10,
        }}
      >
        <span
          style={{ color: activeColor, flex: 1, cursor: "pointer" }}
          onClick={() => {
            // Clicking label when off defaults to `ask` (Decision 2).
            if (cur === false) requestTriPerm(field, "ask", label);
            else requestTriPerm(field, false, label);
          }}
        >
          {label}
        </span>
        <div
          role="radiogroup"
          aria-label={label}
          style={{ display: "inline-flex", gap: 3, flexShrink: 0 }}
        >
          {modes.map((m, idx) => {
            const selected = cur === m.value;
            return (
              <button
                key={String(m.value)}
                type="button"
                role="radio"
                aria-checked={selected}
                tabIndex={selected ? 0 : -1}
                className={`rf-chip${selected ? " active" : ""}`}
                style={{ fontSize: 11, height: 24, padding: "0 7px" }}
                onClick={() => requestTriPerm(field, m.value, label)}
                onKeyDown={(e) => {
                  if (
                    e.key !== "ArrowLeft" &&
                    e.key !== "ArrowRight" &&
                    e.key !== "ArrowUp" &&
                    e.key !== "ArrowDown"
                  ) {
                    return;
                  }
                  e.preventDefault();
                  const delta = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : -1;
                  const nextIdx = (idx + delta + modes.length) % modes.length;
                  const nextMode = modes[nextIdx];
                  requestTriPerm(field, nextMode.value, label);
                  const radios =
                    e.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>('[role="radio"]');
                  radios?.[nextIdx]?.focus();
                }}
              >
                {m.text}
              </button>
            );
          })}
        </div>
      </div>
    );
  };

  const handleSave = async () => {
    if (!policy) return;
    const nextPolicy = buildNormalizedPolicy(policy);
    setPolicy(nextPolicy);
    syncDraftsFromPolicy(nextPolicy);
    setSaving(true);
    try {
      await api.saveMcpPolicy(nextPolicy);
      toast.success(t("mcp.policySaved"));
      await loadAll();
      onPolicySaved();
    } catch (err) {
      toast.error(t("mcp.policySaveFailed", { err: String(err) }));
    } finally {
      setSaving(false);
    }
  };

  const toggleSkillSelection = (targetId: string) => {
    setSelectedSkillIds((prev) =>
      prev.includes(targetId) ? prev.filter((id) => id !== targetId) : [...prev, targetId],
    );
  };

  const runSkillInstall = async (targetIds: string[], force: boolean) => {
    if (targetIds.length === 0) return;
    setSkillBusy(true);
    try {
      const outcomes = await api.installSkillTargets(targetIds, force);
      const installedCount = outcomes.filter((o) => !o.skipped_conflict).length;
      const conflictCount = outcomes.filter((o) => o.skipped_conflict).length;
      if (installedCount > 0) {
        toast.success(t("mcp.skillsInstalledToast", { count: installedCount }));
      }
      if (conflictCount > 0) {
        toast.warning(t("mcp.skillsConflictToast", { count: conflictCount }));
      }
      await refreshSkillTargets();
    } catch (err) {
      toast.error(t("mcp.skillsInstallFailed", { err: String(err) }));
    } finally {
      setSkillBusy(false);
    }
  };

  const handleUninstallSkill = async (target: SkillTargetStatus) => {
    setSkillBusy(true);
    try {
      await api.uninstallSkillTarget(target.target_id);
      toast.success(
        t("mcp.skillsUninstalledToast", { name: isZh ? target.title_zh : target.title_en }),
      );
      await refreshSkillTargets();
    } catch (err) {
      toast.error(t("mcp.skillsUninstallFailed", { err: String(err) }));
    } finally {
      setSkillBusy(false);
    }
  };

  const handleExportSkill = async (force = false, explicitDir?: string) => {
    const dest = explicitDir ?? (await api.pickDirectory(t("mcp.skillsExportFolder")));
    if (!dest) return;
    setSkillBusy(true);
    try {
      const written = await api.exportSkillToDir(dest, force);
      toast.success(t("mcp.skillsExportedToast", { path: written }));
    } catch (err) {
      const msg = String(err);
      if (!force && msg.includes("Existing modified SKILL.md")) {
        setPendingExportConflictDir(dest);
      } else {
        toast.error(t("mcp.skillsExportFailed", { err: msg }));
      }
    } finally {
      setSkillBusy(false);
    }
  };

  const skillStateMeta = (state: SkillInstallState) => {
    switch (state) {
      case "up_to_date":
        return { text: t("mcp.skillsStateUpToDate"), color: "var(--status-ok)" };
      case "update_available":
        return { text: t("mcp.skillsStateUpdateAvailable"), color: "var(--accent)" };
      case "user_modified":
        return { text: t("mcp.skillsStateUserModified"), color: "var(--status-warn)" };
      default:
        return { text: t("mcp.skillsStateNotInstalled"), color: "var(--ink-tertiary)" };
    }
  };

  const detectedSkillTargets = useMemo(
    () => skillTargets.filter((item) => item.detected),
    [skillTargets],
  );
  const undetectedSkillTargets = useMemo(
    () => skillTargets.filter((item) => !item.detected),
    [skillTargets],
  );
  const activeClientConfig = useMemo(() => {
    const list = snapshot?.mcp_client_configs ?? [];
    return list.find((c) => c.id === selectedClientConfigId) ?? list[0] ?? null;
  }, [snapshot, selectedClientConfigId]);

  const showClaudeSharedOverlapNote = useMemo(() => {
    const shared = skillTargets.find((item) => item.target_id === "shared_agents");
    const claude = skillTargets.find((item) => item.target_id === "claude_code");
    const sharedActive =
      selectedSkillIds.includes("shared_agents") ||
      (shared != null && shared.state !== "not_installed");
    const claudeActive =
      selectedSkillIds.includes("claude_code") ||
      (claude != null && claude.state !== "not_installed");
    return sharedActive && claudeActive;
  }, [skillTargets, selectedSkillIds]);

  const showWindsurfOverlapNote = useMemo(() => {
    const windsurf = skillTargets.find((item) => item.target_id === "windsurf");
    return Boolean(
      windsurf &&
        (showOtherSkills ||
          windsurf.detected ||
          windsurf.state !== "not_installed" ||
          selectedSkillIds.includes("windsurf")),
    );
  }, [skillTargets, selectedSkillIds, showOtherSkills]);

  const renderSkillRow = (item: SkillTargetStatus) => {
    const checked = selectedSkillIds.includes(item.target_id);
    const meta = skillStateMeta(item.state);
    const title = isZh ? item.title_zh : item.title_en;
    return (
      <div
        key={item.target_id}
        style={{
          display: "flex",
          alignItems: "flex-start",
          justifyContent: "space-between",
          flexWrap: "wrap",
          gap: 10,
          padding: "8px 10px",
          border: "1px solid var(--edge)",
          borderRadius: 6,
          background: "var(--surface-0)",
        }}
      >
        <label style={{ display: "flex", alignItems: "flex-start", gap: 8, flex: "1 1 240px", minWidth: 0, cursor: "pointer" }}>
          <input
            type="checkbox"
            checked={checked}
            disabled={skillBusy}
            onChange={() => toggleSkillSelection(item.target_id)}
            style={{ marginTop: 2, flexShrink: 0 }}
          />
          <div style={{ display: "flex", flexDirection: "column", gap: 2, minWidth: 0 }}>
            <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
              <span style={{ fontWeight: 500, fontSize: 12.5, color: "var(--ink-primary)" }}>{title}</span>
              <span
                className="mono"
                style={{
                  fontSize: 11,
                  padding: "0 5px",
                  borderRadius: 4,
                  border: "1px solid var(--edge)",
                  color: meta.color,
                  whiteSpace: "nowrap",
                }}
              >
                {meta.text}
              </span>
            </div>
            <div className="mono" style={{ fontSize: 11, color: "var(--ink-secondary)", wordBreak: "break-all" }}>
              {item.display_dir}
            </div>
            {item.covered_agents.length > 1 && (
              <div style={{ fontSize: 11.5, color: "var(--ink-secondary)", lineHeight: 1.4 }}>
                {t("mcp.skillsCoversAgents", { agents: item.covered_agents.join(" · ") })}
              </div>
            )}
            {item.detected_agents.length > 0 && (
              <div style={{ fontSize: 11, color: "var(--ink-tertiary)", lineHeight: 1.35 }}>
                {t("mcp.skillsDetectedAgents", { agents: item.detected_agents.join(" · ") })}
              </div>
            )}
          </div>
        </label>
        <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap", flexShrink: 0 }}>
          {item.state === "update_available" && (
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={skillBusy}
              onClick={() => void runSkillInstall([item.target_id], false)}
            >
              {t("mcp.skillsUpdateOne")}
            </button>
          )}
          {item.state === "user_modified" && (
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={skillBusy}
              onClick={() => setPendingOverwriteTarget(item)}
            >
              {t("mcp.skillsOverwriteOne")}
            </button>
          )}
          {item.state !== "not_installed" && (
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={skillBusy}
              aria-label={`${t("mcp.skillsUninstallOne")} ${title}`}
              onClick={() => void handleUninstallSkill(item)}
            >
              <Trash2 size={12} />
              <span>{t("mcp.skillsUninstallOne")}</span>
            </button>
          )}
        </div>
      </div>
    );
  };

  const filteredAudits = audits.filter((a) => {
    if (auditFilter === "denied") return !a.allowed;
    if (auditFilter === "allowed") return a.allowed;
    return true;
  });

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header" style={{ flexWrap: "wrap", rowGap: 8 }}>
        <div className="rf-page-title">
          <Shield size={15} strokeWidth={1.75} />
          <span>{t("mcp.headerTitle")}</span>
          {isDirty && (
            <span
              className="mono"
              style={{
                fontSize: 11,
                padding: "1px 6px",
                borderRadius: 4,
                border: "1px solid color-mix(in oklch, var(--status-warn) 45%, var(--edge))",
                background: "color-mix(in oklch, var(--status-warn) 10%, var(--surface-0))",
                color: "var(--status-warn)",
              }}
            >
              {t("mcp.unsavedBadge")}
            </span>
          )}
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <button
            type="button"
            className="rf-btn-secondary"
            onClick={() => {
              if (isDirty) {
                setConfirmRefreshOpen(true);
              } else {
                void loadAll();
              }
            }}
          >
            <RefreshCw size={13} />
            <span>{t("mcp.refreshStatus")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-primary"
            disabled={saving || !policy || !snapshot || !isDirty}
            onClick={() => void handleSave()}
          >
            {saving ? t("common.saving") : t("mcp.savePolicy")}
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {loading && !snapshot ? (
          <div className="rf-empty-state" role="status" aria-live="polite">
            <div>{t("mcp.loadingStatus")}</div>
          </div>
        ) : loadError && !snapshot ? (
          <div className="rf-empty-state" role="alert">
            <div style={{ color: "var(--status-danger)" }}>
              {t("mcp.loadErrorEmpty", { err: loadError })}
            </div>
            <button type="button" className="rf-btn-secondary" onClick={() => void loadAll()}>
              {t("common.retry")}
            </button>
          </div>
        ) : snapshot && policy ? (
          <div className="rf-page-stack">
            {snapshot.data_dir_conflict && (
              <div
                role="alert"
                data-testid="data-dir-conflict-card"
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: 6,
                  padding: "10px 12px",
                  border: "1px solid color-mix(in oklch, var(--status-warn) 45%, var(--edge))",
                  borderRadius: 6,
                  background: "color-mix(in oklch, var(--status-warn) 8%, var(--surface-canvas))",
                  color: "var(--ink-primary)",
                }}
              >
                <div style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 600, fontSize: 12.5, color: "var(--status-warn)" }}>
                  <AlertTriangle size={14} style={{ flexShrink: 0 }} />
                  <span>{t("mcp.dataDirConflictTitle")}</span>
                </div>
                <div style={{ fontSize: 12, color: "var(--ink-secondary)", lineHeight: 1.45 }}>
                  {t("mcp.dataDirConflictDesc")}
                </div>
                <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-primary)", wordBreak: "break-all" }}>
                  {t("mcp.dataDirConflictActive", {
                    path: snapshot.data_dir_conflict.active_path,
                    messages: snapshot.data_dir_conflict.active_messages,
                    accounts: snapshot.data_dir_conflict.active_accounts,
                  })}
                </div>
                <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)", wordBreak: "break-all" }}>
                  {t("mcp.dataDirConflictAlternate", {
                    path: snapshot.data_dir_conflict.alternate_path,
                    messages: snapshot.data_dir_conflict.alternate_messages,
                    accounts: snapshot.data_dir_conflict.alternate_accounts,
                  })}
                </div>
                <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)", lineHeight: 1.4 }}>
                  {t("mcp.dataDirConflictHint")}
                </div>
              </div>
            )}
            <div className="rf-page-grid">
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>{t("mcp.transportHeading")}</span>
                  <span className="mono" style={{ fontSize: 11, color: "var(--ink-secondary)" }}>
                    {snapshot.running && snapshot.mode_badge !== "OFF" ? t("mcp.running") : t("mcp.stopped")} ·{" "}
                    {snapshot.mode_badge}
                  </span>
                </div>
                <div className="mono" style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                  {t("mcp.endpointLabel", { endpoint: snapshot.endpoint })}
                </div>
                <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                  {t("mcp.policyFileLabel", { path: snapshot.policy_path })}
                </div>

                {snapshot.token_warning && (
                  <div
                    role="alert"
                    style={{
                      padding: "8px 10px",
                      border: "1px solid color-mix(in oklch, var(--status-warn) 42%, var(--edge))",
                      borderRadius: 4,
                      background: "color-mix(in oklch, var(--status-warn) 10%, var(--surface-0))",
                      color: "var(--ink-primary)",
                      fontSize: 12,
                      lineHeight: 1.45,
                    }}
                  >
                    {snapshot.token_warning}
                  </div>
                )}

                <div className="rf-field">
                  <label htmlFor={tokenInputId}>{t("mcp.tokenLabel")}</label>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      id={tokenInputId}
                      className="rf-input mono"
                      style={{ flex: 1 }}
                      readOnly
                      value={
                        showToken
                          ? snapshot.bearer_token
                          : `${snapshot.bearer_token.slice(0, 8)}••••••••••••••••${snapshot.bearer_token.slice(-6)}`
                      }
                    />
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => setShowToken((v) => !v)}
                      aria-label={showToken ? t("mcp.hide") : t("mcp.show")}
                      title={showToken ? t("mcp.hide") : t("mcp.show")}
                    >
                      {showToken ? <EyeOff size={13} /> : <Eye size={13} />}
                    </button>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => copyText("token", snapshot.bearer_token)}
                    >
                      {copiedKey === "token" ? <Check size={13} /> : <Copy size={13} />}
                      <span>{t("common.copy")}</span>
                    </button>
                  </div>
                </div>

                <div className="rf-field">
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
                    <label htmlFor={clientConfigSelectId} style={{ flex: "1 1 200px" }}>{t("mcp.clientConfigLabel")}</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      style={{ flexShrink: 0 }}
                      onClick={() =>
                        copyText(
                          "stdio",
                          activeClientConfig ? activeClientConfig.snippet : snapshot.stdio_config_json,
                        )
                      }
                    >
                      {copiedKey === "stdio" ? <Check size={12} /> : <Copy size={12} />}
                      <span>{t("mcp.copySnippet")}</span>
                    </button>
                  </div>
                  {snapshot.mcp_client_configs && snapshot.mcp_client_configs.length > 0 && (
                    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                      <select
                        id={clientConfigSelectId}
                        className="rf-input"
                        value={activeClientConfig?.id ?? ""}
                        onChange={(e) => setSelectedClientConfigId(e.target.value)}
                      >
                        {snapshot.mcp_client_configs.map((cfg) => (
                          <option key={cfg.id} value={cfg.id}>
                            {isZh ? cfg.label_zh : cfg.label_en}
                          </option>
                        ))}
                      </select>
                      {activeClientConfig && (
                        <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)", overflowWrap: "anywhere" }}>
                          {t("mcp.clientConfigTarget", {
                            file: isZh ? activeClientConfig.target_file_zh : activeClientConfig.target_file,
                          })}
                        </div>
                      )}
                    </div>
                  )}
                  <pre className="rf-code-block">
                    {activeClientConfig ? activeClientConfig.snippet : snapshot.stdio_config_json}
                  </pre>
                </div>
              </div>

              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>{t("mcp.permHeading")}</span>
                </div>

                <label className="rf-toggle-row" title="server.http_enabled (127.0.0.1)">
                  <span>{t("mcp.permHttpEnabled")}</span>
                  <input
                    type="checkbox"
                    checked={policy.server.http_enabled}
                    onChange={(e) =>
                      setPolicy({ ...policy, server: { ...policy.server, http_enabled: e.target.checked } })
                    }
                  />
                </label>
                <label className="rf-toggle-row" title="permissions.allow_read">
                  <span>{t("mcp.permAllowRead")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_read}
                    onChange={(e) => updatePerm("allow_read", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row" title="permissions.hide_auth_messages">
                  <span>{t("mcp.permHideAuthMessages")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.hide_auth_messages ?? true}
                    onChange={(e) => {
                      if (!e.target.checked) {
                        setConfirmDisableHideAuthOpen(true);
                      } else {
                        updatePerm("hide_auth_messages", true);
                      }
                    }}
                  />
                </label>
                <label className="rf-toggle-row" title="permissions.allow_draft">
                  <span>{t("mcp.permAllowDraft")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_draft}
                    onChange={(e) => updatePerm("allow_draft", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row" title="permissions.allow_attachment_write">
                  <span>{t("mcp.permAllowAttachWrite")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_attachment_write}
                    onChange={(e) => updatePerm("allow_attachment_write", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row" title="permissions.allow_mark_read_flag">
                  <span>{t("mcp.permAllowMarkReadFlag")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_mark_read_flag}
                    onChange={(e) => updatePerm("allow_mark_read_flag", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row" title="permissions.allow_move_archive_label">
                  <span>{t("mcp.permAllowMoveArchiveLabel")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_move_archive_label}
                    onChange={(e) => updatePerm("allow_move_archive_label", e.target.checked)}
                  />
                </label>
                {renderTriPermRow("allow_delete", t("mcp.permAllowDelete"), "permissions.allow_delete", false, true)}
                {renderTriPermRow("allow_permanent_delete", t("mcp.permAllowPermDelete"), "permissions.allow_permanent_delete", true)}
                {renderTriPermRow("allow_send", t("mcp.permAllowSend"), "permissions.allow_send", true)}
                <label className="rf-toggle-row" title="limits.max_sends_per_hour (SQLite rolling 1h window)">
                  <span>{t("mcp.limitMaxSendsHour")}</span>
                  <input
                    type="number"
                    min={1}
                    max={500}
                    className="rf-input tabular mono"
                    style={{ width: 88, height: 26 }}
                    value={maxSendsDraft}
                    onChange={(e) => setMaxSendsDraft(e.target.value)}
                    onBlur={() => {
                      const nextVal = clampInt(maxSendsDraft, policy.limits.max_sends_per_hour, 1, 500);
                      setMaxSendsDraft(String(nextVal));
                      setPolicy((prev) =>
                        prev ? { ...prev, limits: { ...prev.limits, max_sends_per_hour: nextVal } } : prev,
                      );
                    }}
                  />
                </label>
                <label className="rf-toggle-row" title="limits.max_recipients_per_send">
                  <span>{t("mcp.limitMaxRecipients")}</span>
                  <input
                    type="number"
                    min={1}
                    max={100}
                    className="rf-input tabular mono"
                    style={{ width: 88, height: 26 }}
                    value={maxRecipientsDraft}
                    onChange={(e) => setMaxRecipientsDraft(e.target.value)}
                    onBlur={() => {
                      const nextVal = clampInt(
                        maxRecipientsDraft,
                        policy.limits.max_recipients_per_send,
                        1,
                        100,
                      );
                      setMaxRecipientsDraft(String(nextVal));
                      setPolicy((prev) =>
                        prev ? { ...prev, limits: { ...prev.limits, max_recipients_per_send: nextVal } } : prev,
                      );
                    }}
                  />
                </label>
                <label className="rf-toggle-row" title="limits.max_attachment_read_mb">
                  <span>{t("mcp.limitMaxAttachReadMb")}</span>
                  <input
                    type="number"
                    min={1}
                    max={100}
                    className="rf-input tabular mono"
                    style={{ width: 88, height: 26 }}
                    value={maxAttachMbDraft}
                    onChange={(e) => setMaxAttachMbDraft(e.target.value)}
                    onBlur={() => {
                      const nextVal = clampInt(
                        maxAttachMbDraft,
                        policy.limits.max_attachment_read_mb,
                        1,
                        100,
                      );
                      setMaxAttachMbDraft(String(nextVal));
                      setPolicy((prev) =>
                        prev ? { ...prev, limits: { ...prev.limits, max_attachment_read_mb: nextVal } } : prev,
                      );
                    }}
                  />
                </label>
                <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
                  <label className="rf-toggle-row" title="limits.approval_timeout_secs (15..=300)">
                    <span>{t("mcp.limitApprovalTimeoutSecs")}</span>
                    <input
                      type="number"
                      min={15}
                      max={300}
                      className="rf-input tabular mono"
                      style={{ width: 88, height: 26 }}
                      value={approvalTimeoutDraft}
                      onChange={(e) => {
                        setApprovalTimeoutDraft(e.target.value);
                        setTimeoutRangeHint(null);
                      }}
                      onBlur={() => {
                        const rawParsed = Number.parseInt(approvalTimeoutDraft.trim(), 10);
                        const nextVal = clampInt(
                          approvalTimeoutDraft,
                          policy.limits.approval_timeout_secs ?? 55,
                          15,
                          300,
                        );
                        if (!Number.isFinite(rawParsed) || rawParsed !== nextVal) {
                          setTimeoutRangeHint(t("mcp.limitRangeClampedHint", { min: 15, max: 300 }));
                        } else {
                          setTimeoutRangeHint(null);
                        }
                        setApprovalTimeoutDraft(String(nextVal));
                        setPolicy((prev) =>
                          prev ? { ...prev, limits: { ...prev.limits, approval_timeout_secs: nextVal } } : prev,
                        );
                      }}
                    />
                  </label>
                  {timeoutRangeHint && (
                    <div
                      role="status"
                      style={{ fontSize: 11, color: "var(--status-warn)", textAlign: "right" }}
                    >
                      {timeoutRangeHint}
                    </div>
                  )}
                </div>
                <div className="rf-field" style={{ marginTop: 8 }}>
                  <label htmlFor={accountsInputId}>{t("mcp.limitAccountsLabel")}</label>
                  <input
                    id={accountsInputId}
                    className="rf-input mono"
                    placeholder={t("mcp.limitAccountsPlaceholder")}
                    value={accountsDraft}
                    onChange={(e) => setAccountsDraft(e.target.value)}
                    onBlur={() => {
                      const nextList = splitList(accountsDraft);
                      setPolicy((prev) =>
                        prev ? { ...prev, limits: { ...prev.limits, allowed_accounts: nextList } } : prev,
                      );
                    }}
                  />
                </div>
                <div className="rf-field" style={{ marginTop: 8 }}>
                  <label htmlFor={domainsInputId}>{t("mcp.limitDomainsLabel")}</label>
                  <input
                    id={domainsInputId}
                    className="rf-input mono"
                    placeholder={t("mcp.limitDomainsPlaceholder")}
                    value={domainsDraft}
                    onChange={(e) => setDomainsDraft(e.target.value)}
                    onBlur={() => {
                      const nextList = splitList(domainsDraft);
                      setPolicy((prev) =>
                        prev
                          ? { ...prev, limits: { ...prev.limits, allowed_recipient_domains: nextList } }
                          : prev,
                      );
                    }}
                  />
                </div>
              </div>
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading" style={{ flexWrap: "wrap", rowGap: 8 }}>
                <span>
                  {t("mcp.skillsHeading", {
                    version: skillTargets[0]?.bundled_version ?? "0.4.2",
                  })}
                </span>
                <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={skillBusy}
                    onClick={() => void handleExportSkill(false)}
                  >
                    <FolderOutput size={13} />
                    <span>{t("mcp.skillsExportFolder")}</span>
                  </button>
                  <button
                    type="button"
                    className="rf-btn-primary"
                    disabled={skillBusy || selectedSkillIds.length === 0}
                    onClick={() => void runSkillInstall(selectedSkillIds, false)}
                  >
                    <Download size={13} />
                    <span>
                      {skillBusy
                        ? t("mcp.skillsInstalling")
                        : t("mcp.skillsInstallSelected", { count: selectedSkillIds.length })}
                    </span>
                  </button>
                </div>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)", lineHeight: 1.45 }}>
                {t("mcp.skillsSubnote")}
              </div>
              {showClaudeSharedOverlapNote && (
                <div
                  role="note"
                  data-testid="skills-overlap-note"
                  style={{
                    padding: "7px 10px",
                    border: "1px solid var(--edge)",
                    borderRadius: 6,
                    background: "var(--surface-0)",
                    fontSize: 11.5,
                    color: "var(--ink-secondary)",
                    lineHeight: 1.45,
                  }}
                >
                  {t("mcp.skillsOverlapClaudeShared")}
                </div>
              )}
              {showWindsurfOverlapNote && (
                <div
                  role="note"
                  style={{
                    padding: "6px 10px",
                    border: "1px solid var(--edge)",
                    borderRadius: 6,
                    background: "var(--surface-0)",
                    fontSize: 11.5,
                    color: "var(--ink-tertiary)",
                    lineHeight: 1.4,
                  }}
                >
                  {t("mcp.skillsOverlapWindsurf")}
                </div>
              )}
              {detectedSkillTargets.length > 0 && (
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  <div style={{ fontSize: 11.5, fontWeight: 500, color: "var(--ink-secondary)" }}>
                    {t("mcp.skillsDetectedGroup", { count: detectedSkillTargets.length })}
                  </div>
                  {detectedSkillTargets.map(renderSkillRow)}
                </div>
              )}
              {undetectedSkillTargets.length > 0 && (
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    style={{ alignSelf: "flex-start" }}
                    onClick={() => setShowOtherSkills((v) => !v)}
                  >
                    {showOtherSkills ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                    <span>
                      {showOtherSkills ? t("mcp.skillsHideOther") : t("mcp.skillsShowOther")} (
                      {undetectedSkillTargets.length})
                    </span>
                  </button>
                  {showOtherSkills && (
                    <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                      <div style={{ fontSize: 11.5, fontWeight: 500, color: "var(--ink-tertiary)" }}>
                        {t("mcp.skillsOtherGroup", { count: undetectedSkillTargets.length })}
                      </div>
                      {undetectedSkillTargets.map(renderSkillRow)}
                    </div>
                  )}
                </div>
              )}
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{t("mcp.auditHeading", { count: filteredAudits.length })}</span>
                <div style={{ display: "flex", gap: 4 }}>
                  {(["all", "allowed", "denied"] as const).map((f) => (
                    <button
                      key={f}
                      type="button"
                      className={`rf-chip${auditFilter === f ? " active" : ""}`}
                      onClick={() => setAuditFilter(f)}
                    >
                      {f === "all"
                        ? t("common.all")
                        : f === "allowed"
                          ? t("mcp.auditAllowed")
                          : t("mcp.auditDenied")}
                    </button>
                  ))}
                </div>
              </div>
              {filteredAudits.length === 0 ? (
                <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>{t("mcp.auditEmpty")}</div>
              ) : (
                <div className="rf-table-scroll">
                  <table className="rf-audit-table">
                    <thead>
                      <tr>
                        <th scope="col">{t("mcp.colTime")}</th>
                        <th scope="col">{t("mcp.colTransport")}</th>
                        <th scope="col">{t("mcp.colTool")}</th>
                        <th scope="col">{t("mcp.colArgs")}</th>
                        <th scope="col">{t("mcp.colStatus")}</th>
                        <th scope="col">{t("mcp.colDetail")}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {filteredAudits.map((a) => (
                        <tr key={a.id}>
                          <td className="tabular">{fmtTs(a.ts)}</td>
                          <td>{a.transport}</td>
                          <td>{a.tool_name}</td>
                          <td style={{ color: "var(--ink-secondary)" }}>{a.args_digest}</td>
                          <td className={a.allowed ? "rf-audit-ok" : "rf-audit-deny"}>
                            {a.allowed ? a.outcome : t("mcp.auditDenied")}
                          </td>
                          <td style={{ color: "var(--ink-secondary)" }}>{a.detail}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          </div>
        ) : null}
      </div>

      <ConfirmDialog
        open={confirmRefreshOpen}
        title={t("mcp.unsavedConfirmRefreshTitle")}
        description={t("mcp.unsavedConfirmRefreshDesc")}
        cancelLabel={t("common.cancel")}
        confirmLabel={t("mcp.discardChangesBtn")}
        confirmDanger
        onCancel={() => setConfirmRefreshOpen(false)}
        onConfirm={() => {
          setConfirmRefreshOpen(false);
          setTimeoutRangeHint(null);
          void loadAll();
        }}
      />

      <ConfirmDialog
        open={confirmDisableHideAuthOpen}
        title={t("mcp.confirmDisableHideAuthTitle")}
        description={t("mcp.confirmDisableHideAuthDesc")}
        cancelLabel={t("common.cancel")}
        confirmLabel={t("mcp.confirmDisableHideAuthBtn")}
        confirmDanger
        onCancel={() => setConfirmDisableHideAuthOpen(false)}
        onConfirm={() => {
          setConfirmDisableHideAuthOpen(false);
          updatePerm("hide_auth_messages", false);
        }}
      />

      <ConfirmDialog
        open={Boolean(pendingDirectAllow)}
        title={t("mcp.confirmDirectAllowTitle")}
        description={
          pendingDirectAllow
            ? t("mcp.confirmDirectAllowDesc", { perm: pendingDirectAllow.label })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={t("mcp.confirmDirectAllowBtn")}
        confirmDanger
        onCancel={() => setPendingDirectAllow(null)}
        onConfirm={() => {
          if (!pendingDirectAllow) return;
          const field = pendingDirectAllow.field;
          setPendingDirectAllow(null);
          setPolicy((prev) =>
            prev
              ? { ...prev, permissions: { ...prev.permissions, [field]: true } }
              : prev,
          );
        }}
      />

      <ConfirmDialog
        open={Boolean(pendingOverwriteTarget)}
        title={t("mcp.skillsConflictTitle")}
        description={
          pendingOverwriteTarget
            ? t("mcp.skillsConflictDesc", {
                path: pendingOverwriteTarget.display_dir,
                version: pendingOverwriteTarget.bundled_version,
              })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={t("mcp.skillsConflictConfirmBtn")}
        confirmDanger
        onCancel={() => setPendingOverwriteTarget(null)}
        onConfirm={() => {
          if (!pendingOverwriteTarget) return;
          const tid = pendingOverwriteTarget.target_id;
          setPendingOverwriteTarget(null);
          void runSkillInstall([tid], true);
        }}
      />

      <ConfirmDialog
        open={Boolean(pendingExportConflictDir)}
        title={t("mcp.skillsExportConflictTitle")}
        description={t("mcp.skillsExportConflictDesc")}
        cancelLabel={t("common.cancel")}
        confirmLabel={t("mcp.skillsConflictConfirmBtn")}
        confirmDanger
        onCancel={() => setPendingExportConflictDir(null)}
        onConfirm={() => {
          if (!pendingExportConflictDir) return;
          const dir = pendingExportConflictDir;
          setPendingExportConflictDir(null);
          void handleExportSkill(true, dir);
        }}
      />
    </div>
  );
}

import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { Check, Copy, Eye, EyeOff, RefreshCw, Shield } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { AuditLogEntry, McpPolicy, McpSettingsSnapshot, WritePermission } from "../types";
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
  const { t } = useI18n();
  const tokenInputId = useId();
  const accountsInputId = useId();
  const domainsInputId = useId();
  const [snapshot, setSnapshot] = useState<McpSettingsSnapshot | null>(null);
  const [policy, setPolicy] = useState<McpPolicy | null>(null);
  const [audits, setAudits] = useState<AuditLogEntry[]>([]);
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

  const loadAll = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const [s, logs] = await Promise.all([api.getMcpSettings(), api.listMcpAuditLog(100)]);
      setSnapshot(s);
      setPolicy(s.policy);
      syncDraftsFromPolicy(s.policy);
      setAudits(logs);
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

  const filteredAudits = audits.filter((a) => {
    if (auditFilter === "denied") return !a.allowed;
    if (auditFilter === "allowed") return a.allowed;
    return true;
  });

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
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
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                    <label>{t("mcp.stdioLabel")}</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => copyText("stdio", snapshot.stdio_config_json)}
                    >
                      {copiedKey === "stdio" ? <Check size={12} /> : <Copy size={12} />}
                      <span>{t("mcp.copyJson")}</span>
                    </button>
                  </div>
                  <pre className="rf-code-block">{snapshot.stdio_config_json}</pre>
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
    </div>
  );
}

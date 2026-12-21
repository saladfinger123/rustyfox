import { useEffect, useState } from "react";
import { Check, Copy, Eye, EyeOff, RefreshCw, Shield } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { AuditLogEntry, McpPolicy, McpSettingsSnapshot } from "../types";

interface McpTabProps {
  onPolicySaved: () => void;
}

function fmtTs(ts: number): string {
  const d = new Date(ts * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

export function McpTab({ onPolicySaved }: McpTabProps) {
  const { t } = useI18n();
  const [snapshot, setSnapshot] = useState<McpSettingsSnapshot | null>(null);
  const [policy, setPolicy] = useState<McpPolicy | null>(null);
  const [audits, setAudits] = useState<AuditLogEntry[]>([]);
  const [auditFilter, setAuditFilter] = useState<"all" | "denied" | "allowed">("all");
  const [showToken, setShowToken] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const loadAll = async () => {
    try {
      const [s, logs] = await Promise.all([api.getMcpSettings(), api.listMcpAuditLog(100)]);
      setSnapshot(s);
      setPolicy(s.policy);
      setAudits(logs);
    } catch (err) {
      toast.error(t("mcp.loadFailed", { err: String(err) }));
    }
  };

  useEffect(() => {
    void loadAll();
  }, []);

  const copyText = (key: string, value: string) => {
    void navigator.clipboard.writeText(value).then(() => {
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1500);
      toast.success(t("mcp.copied"));
    });
  };

  const updatePerm = (field: keyof McpPolicy["permissions"], value: boolean) => {
    if (!policy) return;
    setPolicy({
      ...policy,
      permissions: { ...policy.permissions, [field]: value },
    });
  };

  const handleSave = async () => {
    if (!policy) return;
    setSaving(true);
    try {
      await api.saveMcpPolicy(policy);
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
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <button type="button" className="rf-btn-secondary" onClick={() => void loadAll()}>
            <RefreshCw size={13} />
            <span>{t("mcp.refreshStatus")}</span>
          </button>
          <button type="button" className="rf-btn-primary" disabled={saving || !policy} onClick={() => void handleSave()}>
            {saving ? t("common.saving") : t("mcp.savePolicy")}
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {snapshot && policy && (
          <div className="rf-page-stack">
            <div className="rf-page-grid">
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>{t("mcp.transportHeading")}</span>
                  <span className="mono" style={{ fontSize: 11, color: "var(--ink-secondary)" }}>
                    {snapshot.running ? t("mcp.running") : t("mcp.stopped")} · {snapshot.mode_badge}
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
                      border: "1px solid var(--edge)",
                      borderRadius: 4,
                      background: "var(--surface-0)",
                      color: "var(--ink-primary)",
                      fontSize: 12,
                      lineHeight: 1.45,
                    }}
                  >
                    {snapshot.token_warning}
                  </div>
                )}

                <div className="rf-field">
                  <label>{t("mcp.tokenLabel")}</label>
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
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

                <label className="rf-toggle-row">
                  <span>{t("mcp.permHttpEnabled")}</span>
                  <input
                    type="checkbox"
                    checked={policy.server.http_enabled}
                    onChange={(e) =>
                      setPolicy({ ...policy, server: { ...policy.server, http_enabled: e.target.checked } })
                    }
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowRead")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_read}
                    onChange={(e) => updatePerm("allow_read", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowDraft")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_draft}
                    onChange={(e) => updatePerm("allow_draft", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowAttachWrite")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_attachment_write}
                    onChange={(e) => updatePerm("allow_attachment_write", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowMarkReadFlag")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_mark_read_flag}
                    onChange={(e) => updatePerm("allow_mark_read_flag", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowMoveArchiveLabel")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_move_archive_label}
                    onChange={(e) => updatePerm("allow_move_archive_label", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowDelete")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_delete}
                    onChange={(e) => updatePerm("allow_delete", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>{t("mcp.permAllowSend")}</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_send}
                    onChange={(e) => updatePerm("allow_send", e.target.checked)}
                  />
                </label>
                <div className="rf-toggle-row">
                  <span>{t("mcp.limitMaxSendsHour")}</span>
                  <input
                    type="number"
                    min={1}
                    max={500}
                    className="rf-input tabular mono"
                    style={{ width: 88, height: 26 }}
                    value={policy.limits.max_sends_per_hour}
                    onChange={(e) =>
                      setPolicy({
                        ...policy,
                        limits: {
                          ...policy.limits,
                          max_sends_per_hour: Math.max(1, Math.min(500, Number(e.target.value) || 1)),
                        },
                      })
                    }
                  />
                </div>
                <div className="rf-toggle-row">
                  <span>{t("mcp.limitMaxRecipients")}</span>
                  <input
                    type="number"
                    min={1}
                    max={100}
                    className="rf-input tabular mono"
                    style={{ width: 88, height: 26 }}
                    value={policy.limits.max_recipients_per_send}
                    onChange={(e) =>
                      setPolicy({
                        ...policy,
                        limits: {
                          ...policy.limits,
                          max_recipients_per_send: Math.max(1, Math.min(100, Number(e.target.value) || 1)),
                        },
                      })
                    }
                  />
                </div>
                <div className="rf-field" style={{ marginTop: 8 }}>
                  <label>{t("mcp.limitDomainsLabel")}</label>
                  <input
                    className="rf-input mono"
                    placeholder={t("mcp.limitDomainsPlaceholder")}
                    value={policy.limits.allowed_recipient_domains.join(", ")}
                    onChange={(e) =>
                      setPolicy({
                        ...policy,
                        limits: {
                          ...policy.limits,
                          allowed_recipient_domains: e.target.value
                            .split(/[,，]+/)
                            .map((s) => s.trim())
                            .filter(Boolean),
                        },
                      })
                    }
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
                <table className="rf-audit-table">
                  <thead>
                    <tr>
                      <th>{t("mcp.colTime")}</th>
                      <th>{t("mcp.colTransport")}</th>
                      <th>{t("mcp.colTool")}</th>
                      <th>{t("mcp.colArgs")}</th>
                      <th>{t("mcp.colStatus")}</th>
                      <th>{t("mcp.colDetail")}</th>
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
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

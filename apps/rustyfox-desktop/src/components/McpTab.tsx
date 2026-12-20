import { useEffect, useState } from "react";
import { Check, Copy, Eye, EyeOff, RefreshCw, Shield } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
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
      toast.error(`读取 MCP 状态失败：${String(err)}`);
    }
  };

  useEffect(() => {
    void loadAll();
  }, []);

  const copyText = (key: string, value: string) => {
    void navigator.clipboard.writeText(value).then(() => {
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1500);
      toast.success("已复制到剪贴板");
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
      toast.success("已写入本地 mcp_policy.toml（即时生效）");
      await loadAll();
      onPolicySaved();
    } catch (err) {
      toast.error(`保存策略失败：${String(err)}`);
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
          <span>MCP 本地服务、权限边界与实时审计</span>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <button type="button" className="rf-btn-secondary" onClick={() => void loadAll()}>
            <RefreshCw size={13} />
            <span>刷新状态</span>
          </button>
          <button type="button" className="rf-btn-primary" disabled={saving || !policy} onClick={() => void handleSave()}>
            {saving ? "保存中..." : "保存安全策略"}
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {snapshot && policy && (
          <div className="rf-page-stack">
            <div className="rf-page-grid">
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>Streamable HTTP 与 stdio 双模连接</span>
                  <span className="mono" style={{ fontSize: 11, color: "var(--ink-secondary)" }}>
                    {snapshot.running ? "运行中" : "已停止"} · {snapshot.mode_badge}
                  </span>
                </div>
                <div className="mono" style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                  服务地址：http://{snapshot.endpoint}/mcp
                </div>
                <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                  策略文件：{snapshot.policy_path}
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
                  <label>Bearer Token（仅 127.0.0.1 回环，存于 Windows 凭据管理器）</label>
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
                      title={showToken ? "隐藏" : "显示"}
                    >
                      {showToken ? <EyeOff size={13} /> : <Eye size={13} />}
                    </button>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => copyText("token", snapshot.bearer_token)}
                    >
                      {copiedKey === "token" ? <Check size={13} /> : <Copy size={13} />}
                      <span>复制</span>
                    </button>
                  </div>
                </div>

                <div className="rf-field">
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                    <label>客户端 stdio 配置片段（桌面端运行时自动代理转发）</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => copyText("stdio", snapshot.stdio_config_json)}
                    >
                      {copiedKey === "stdio" ? <Check size={12} /> : <Copy size={12} />}
                      <span>复制 JSON</span>
                    </button>
                  </div>
                  <pre className="rf-code-block">{snapshot.stdio_config_json}</pre>
                </div>
              </div>

              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>工具权限边界（MCP 协议无权修改此配置）</span>
                </div>

                <label className="rf-toggle-row">
                  <span>启用本机 HTTP MCP 服务（127.0.0.1）</span>
                  <input
                    type="checkbox"
                    checked={policy.server.http_enabled}
                    onChange={(e) =>
                      setPolicy({ ...policy, server: { ...policy.server, http_enabled: e.target.checked } })
                    }
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许只读检索、标签与过滤器查看（allow_read）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_read}
                    onChange={(e) => updatePerm("allow_read", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许创建与更新草稿（allow_draft）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_draft}
                    onChange={(e) => updatePerm("allow_draft", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许导出附件至 McpExports（allow_attachment_write）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_attachment_write}
                    onChange={(e) => updatePerm("allow_attachment_write", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许标为已读/未读与星标（allow_mark_read_flag）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_mark_read_flag}
                    onChange={(e) => updatePerm("allow_mark_read_flag", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许移动、归档与贴标签（allow_move_archive_label）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_move_archive_label}
                    onChange={(e) => updatePerm("allow_move_archive_label", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许移至废纸篓（allow_delete）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_delete}
                    onChange={(e) => updatePerm("allow_delete", e.target.checked)}
                  />
                </label>
                <label className="rf-toggle-row">
                  <span>允许直接发送邮件（allow_send，默认关闭）</span>
                  <input
                    type="checkbox"
                    checked={policy.permissions.allow_send}
                    onChange={(e) => updatePerm("allow_send", e.target.checked)}
                  />
                </label>
                <div className="rf-toggle-row">
                  <span>每小时发信上限（SQLite 滚动窗口限流）</span>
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
                  <span>单封最大收件人数（max_recipients_per_send）</span>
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
                  <label>允许的外发收件人域名白名单（留空不限，逗号分隔）</label>
                  <input
                    className="rf-input mono"
                    placeholder="例如：company.com, partner.cn"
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
                <span>实时调用审计日志（SQLite mcp_audit_log · 共 {filteredAudits.length} 条）</span>
                <div style={{ display: "flex", gap: 4 }}>
                  {(["all", "allowed", "denied"] as const).map((f) => (
                    <button
                      key={f}
                      type="button"
                      className={`rf-chip${auditFilter === f ? " active" : ""}`}
                      onClick={() => setAuditFilter(f)}
                    >
                      {f === "all" ? "全部" : f === "allowed" ? "已放行" : "已拦截"}
                    </button>
                  ))}
                </div>
              </div>
              {filteredAudits.length === 0 ? (
                <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>暂无匹配的审计记录</div>
              ) : (
                <table className="rf-audit-table">
                  <thead>
                    <tr>
                      <th>时间</th>
                      <th>通道</th>
                      <th>工具</th>
                      <th>参数摘要</th>
                      <th>状态</th>
                      <th>详情</th>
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
                          {a.allowed ? a.outcome : "已拦截"}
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

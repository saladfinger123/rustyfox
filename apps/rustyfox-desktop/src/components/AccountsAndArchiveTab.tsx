import { useEffect, useState } from "react";
import { Database, FolderInput, HardDriveDownload, MailPlus, Server } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import type { Account, Folder, ImportStats, ProviderPreset } from "../types";

interface AccountsAndArchiveTabProps {
  section: "accounts" | "archive";
  accounts: Account[];
  folders: Folder[];
  signatures: Record<string, string>;
  onChangeSection: (section: "accounts" | "archive") => void;
  onDataChanged: () => void;
  onSignatureSaved: () => void;
}

export function AccountsAndArchiveTab({
  section,
  accounts,
  folders,
  signatures,
  onChangeSection,
  onDataChanged,
  onSignatureSaved,
}: AccountsAndArchiveTabProps) {
  const [email, setEmail] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [imapHost, setImapHost] = useState("");
  const [imapPort, setImapPort] = useState(993);
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState(465);
  const [sendImapId, setSendImapId] = useState(false);
  const [autoAppendSent, setAutoAppendSent] = useState(true);
  const [matchedPreset, setMatchedPreset] = useState<ProviderPreset | null>(null);
  const [busy, setBusy] = useState(false);

  const [mboxSource, setMboxSource] = useState("");
  const [archiveName, setArchiveName] = useState("Thunderbird 离线归档");
  const [mergeAccountId, setMergeAccountId] = useState("");
  const [exportFolderId, setExportFolderId] = useState("");
  const [exportDestPath, setExportDestPath] = useState("");
  const [lastStats, setLastStats] = useState<ImportStats | null>(null);
  const [sigDrafts, setSigDrafts] = useState<Record<string, string>>({});
  const [savingSigId, setSavingSigId] = useState<string | null>(null);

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
    if (!exportFolderId && folders.length > 0) {
      setExportFolderId(folders[0].id);
    }
  }, [folders, exportFolderId]);

  const handleEmailChange = async (val: string) => {
    setEmail(val);
    if (val.includes("@")) {
      const preset = await api.lookupPreset(val);
      setMatchedPreset(preset);
      if (preset) {
        setImapHost(preset.imap_host);
        setImapPort(preset.imap_port);
        setSmtpHost(preset.smtp_host);
        setSmtpPort(preset.smtp_port);
        setSendImapId(preset.send_imap_id);
        setAutoAppendSent(preset.auto_append_sent);
      }
    } else {
      setMatchedPreset(null);
    }
  };

  const handleAddAccount = async () => {
    if (!email.includes("@")) {
      toast.error("请输入有效的邮箱地址");
      return;
    }
    setBusy(true);
    try {
      const acct = await api.addImapAccount({
        email,
        display_name: displayName || email.split("@")[0],
        password,
        imap_host: imapHost || undefined,
        imap_port: imapPort,
        smtp_host: smtpHost || undefined,
        smtp_port: smtpPort,
        send_imap_id: sendImapId,
        auto_append_sent: autoAppendSent,
      });
      toast.success(`已添加 IMAP/SMTP 账户 ${acct.email}`);
      setEmail("");
      setPassword("");
      onDataChanged();
    } catch (err) {
      toast.error(`添加账户失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleImportMbox = async () => {
    if (!mboxSource.trim()) {
      toast.error("请填写 Thunderbird mbox 文件或目录路径");
      return;
    }
    setBusy(true);
    try {
      const stats = await api.importMbox(mboxSource, archiveName, mergeAccountId || undefined);
      setLastStats(stats);
      toast.success(`流式导入完成：新增 ${stats.imported} 封，跳过已删 ${stats.skipped_expunged} 封`);
      onDataChanged();
    } catch (err) {
      toast.error(`导入 mbox 失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleImportEml = async () => {
    if (!mboxSource.trim()) {
      toast.error("请填写 .eml 目录路径");
      return;
    }
    setBusy(true);
    try {
      const stats = await api.importEml(mboxSource, archiveName, mergeAccountId || undefined);
      setLastStats(stats);
      toast.success(`已导入 ${stats.imported} 封标准 .eml 邮件`);
      onDataChanged();
    } catch (err) {
      toast.error(`导入 .eml 失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleRebuildIndex = async () => {
    setBusy(true);
    try {
      const stats = await api.rebuildIndex();
      setLastStats(stats);
      toast.success(`已从 .eml 目录树重建 SQLite/FTS5 索引（${stats.imported} 封）`);
      onDataChanged();
    } catch (err) {
      toast.error(`重建索引失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleExportMbox = async () => {
    if (!exportFolderId || !exportDestPath.trim()) {
      toast.error("请选择文件夹并填写目标 mbox 文件路径");
      return;
    }
    setBusy(true);
    try {
      const count = await api.exportMbox(exportFolderId, exportDestPath);
      toast.success(`已无损导出 ${count} 封邮件至 ${exportDestPath}`);
    } catch (err) {
      toast.error(`导出 mbox 失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const imapAccounts = accounts.filter((a) => a.kind === "imap");

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Server size={15} strokeWidth={1.75} />
          <span>账户配置与开放归档管理</span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            type="button"
            className={`rf-btn-secondary${section === "accounts" ? " active" : ""}`}
            onClick={() => onChangeSection("accounts")}
          >
            <MailPlus size={13} />
            <span>IMAP / SMTP 账户</span>
          </button>
          <button
            type="button"
            className={`rf-btn-secondary${section === "archive" ? " active" : ""}`}
            onClick={() => onChangeSection("archive")}
          >
            <FolderInput size={13} />
            <span>Thunderbird / .eml 归档</span>
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {section === "accounts" ? (
          <div className="rf-page-grid">
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>新增 IMAP + SMTP 账户（纯 TLS，不含 POP3）</span>
              </div>
              <div className="rf-field">
                <label>邮箱地址（自动匹配 QQ 邮箱、163/126、Gmail、iCloud、Outlook 等预设）</label>
                <input
                  className="rf-input"
                  value={email}
                  onChange={(e) => void handleEmailChange(e.target.value)}
                  placeholder="name@qq.com / name@163.com / name@gmail.com"
                />
              </div>
              {matchedPreset && (
                <div
                  style={{
                    fontSize: 11.5,
                    color: "var(--ink-secondary)",
                    padding: "7px 10px",
                    border: "1px solid var(--border-hairline)",
                    borderRadius: 5,
                    background: "var(--surface-1)",
                  }}
                >
                  <strong>已匹配预设：{matchedPreset.label}</strong>
                  <div style={{ marginTop: 2 }}>{matchedPreset.auth_hint}</div>
                </div>
              )}
              <div className="rf-field">
                <label>显示名称</label>
                <input
                  className="rf-input"
                  value={displayName}
                  onChange={(e) => setDisplayName(e.target.value)}
                  placeholder="可选，默认取邮箱前缀"
                />
              </div>
              <div className="rf-field">
                <label>客户端授权码 / 应用密码（加密存入 Windows 凭据管理器）</label>
                <input
                  type="password"
                  className="rf-input"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="16 位授权码或 App Password"
                />
              </div>
              <div style={{ display: "grid", gridTemplateColumns: "1fr 88px", gap: 8 }}>
                <div className="rf-field">
                  <label>IMAP 服务器</label>
                  <input className="rf-input mono" value={imapHost} onChange={(e) => setImapHost(e.target.value)} placeholder="imap.qq.com" />
                </div>
                <div className="rf-field">
                  <label>端口</label>
                  <input type="number" className="rf-input mono tabular" value={imapPort} onChange={(e) => setImapPort(Number(e.target.value) || 993)} />
                </div>
              </div>
              <div style={{ display: "grid", gridTemplateColumns: "1fr 88px", gap: 8 }}>
                <div className="rf-field">
                  <label>SMTP 服务器</label>
                  <input className="rf-input mono" value={smtpHost} onChange={(e) => setSmtpHost(e.target.value)} placeholder="smtp.qq.com" />
                </div>
                <div className="rf-field">
                  <label>端口</label>
                  <input type="number" className="rf-input mono tabular" value={smtpPort} onChange={(e) => setSmtpPort(Number(e.target.value) || 465)} />
                </div>
              </div>
              <label className="rf-toggle-row">
                <span>发送 RFC 2971 IMAP ID 握手（网易 163/126/yeah 必需）</span>
                <input type="checkbox" checked={sendImapId} onChange={(e) => setSendImapId(e.target.checked)} />
              </label>
              <label className="rf-toggle-row">
                <span>发信后自动写入已发送（Gmail 需关闭以避免重复）</span>
                <input type="checkbox" checked={autoAppendSent} onChange={(e) => setAutoAppendSent(e.target.checked)} />
              </label>
              <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleAddAccount()}>
                {busy ? "保存中..." : "保存账户"}
              </button>
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>已配置账户（共 {accounts.length} 个）</span>
              </div>
              {accounts.map((a) => (
                <div key={a.id} className="rf-rule-row">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <strong>{a.display_name}</strong>
                    <span className="rf-badge-tag">{a.kind === "local_archive" ? "本地归档" : "IMAP+SMTP"}</span>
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
                        <label style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>发件签名</label>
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
                          placeholder="可选：新建或回复邮件时自动附加的纯文本签名"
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
                                  toast.success("签名已保存");
                                  onSignatureSaved();
                                })
                                .catch((err) => {
                                  toast.error(`保存签名失败：${String(err)}`);
                                })
                                .finally(() => {
                                  setSavingSigId(null);
                                });
                            }}
                          >
                            {savingSigId === a.id ? "保存中..." : "保存签名"}
                          </button>
                        </div>
                      </div>
                    </>
                  )}
                </div>
              ))}
            </div>
          </div>
        ) : (
          <div className="rf-page-grid">
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>Thunderbird mbox / 标准 .eml 流式导入</span>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                基于 <code>BufReader</code> 逐封流式切分（支持 20 GB+ 单文件）、自动保留 <code>.sbd</code> 子目录层级、解析{" "}
                <code>X-Mozilla-Status</code> 并跳过 <code>0x0008</code> 已删残留；每 500 封批量提交 SQLite/FTS5。
              </div>
              <div className="rf-field">
                <label>源路径（单个 mbox 文件、Thunderbird Mail 目录或 .eml 目录）</label>
                <input
                  className="rf-input mono"
                  value={mboxSource}
                  onChange={(e) => setMboxSource(e.target.value)}
                  placeholder="D:\Backup\Thunderbird\Profiles\xxx\Mail"
                />
              </div>
              <div className="rf-field">
                <label>导入目标</label>
                <select className="rf-input" value={mergeAccountId} onChange={(e) => setMergeAccountId(e.target.value)}>
                  <option value="">新建/追加到独立本地归档账户（与在线 IMAP 隔离）</option>
                  {imapAccounts.map((a) => (
                    <option key={a.id} value={a.id}>
                      按 Message-ID 去重合并至：{a.email}
                    </option>
                  ))}
                </select>
              </div>
              {!mergeAccountId && (
                <div className="rf-field">
                  <label>本地归档账户名称</label>
                  <input className="rf-input" value={archiveName} onChange={(e) => setArchiveName(e.target.value)} />
                </div>
              )}
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleImportMbox()}>
                  <FolderInput size={13} />
                  <span>流式导入 mbox</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleImportEml()}>
                  <span>导入 .eml 目录</span>
                </button>
              </div>
              {lastStats && (
                <pre className="rf-code-block">
                  {`account: ${lastStats.account_id} | folders: ${lastStats.folders_touched}\nimported: ${lastStats.imported} | skipped_expunged: ${lastStats.skipped_expunged} | duplicates: ${lastStats.skipped_duplicates} | errors: ${lastStats.errors}`}
                </pre>
              )}
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>零锁定标准导出（export-mbox）与索引重建</span>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                所有邮件以标准 RFC 5322 <code>.eml</code> 文件树存盘，可随时无损导出为 <code>mbox</code> 或删除数据库后一键重建 SQLite/FTS5 索引。
              </div>
              <div className="rf-field">
                <label>选择导出文件夹</label>
                <select className="rf-input" value={exportFolderId} onChange={(e) => setExportFolderId(e.target.value)}>
                  <option value="">请选择文件夹...</option>
                  {folders.map((f) => (
                    <option key={f.id} value={f.id}>
                      {f.display_name} ({f.imap_name})
                    </option>
                  ))}
                </select>
              </div>
              <div className="rf-field">
                <label>导出目标 mbox 路径</label>
                <input
                  className="rf-input mono"
                  value={exportDestPath}
                  onChange={(e) => setExportDestPath(e.target.value)}
                  placeholder="D:\Export\Inbox.mbox"
                />
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleExportMbox()}>
                  <HardDriveDownload size={13} />
                  <span>无损导出 mbox</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleRebuildIndex()}>
                  <Database size={13} />
                  <span>从 .eml 目录重建索引</span>
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

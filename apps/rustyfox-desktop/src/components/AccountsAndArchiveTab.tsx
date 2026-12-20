import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Database, FolderInput, FolderOpen, HardDriveDownload, MailPlus, Pencil, PlugZap, Server, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import type { Account, Folder, ImapConnectionTestResult, ImportProgress, ImportStats, ProviderPreset } from "../types";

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
  const [imapTls, setImapTls] = useState<"implicit_tls" | "start_tls">("implicit_tls");
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState(465);
  const [smtpTls, setSmtpTls] = useState<"implicit_tls" | "start_tls">("implicit_tls");
  const [sendImapId, setSendImapId] = useState(false);
  const [autoAppendSent, setAutoAppendSent] = useState(true);
  const [matchedPreset, setMatchedPreset] = useState<ProviderPreset | null>(null);
  const [editingAccount, setEditingAccount] = useState<Account | null>(null);
  const [testingConn, setTestingConn] = useState(false);
  const [testResult, setTestResult] = useState<ImapConnectionTestResult | null>(null);
  const [testError, setTestError] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<Account | null>(null);
  const [deleteLocalEmls, setDeleteLocalEmls] = useState(false);
  const [deletingAcct, setDeletingAcct] = useState(false);
  const [busy, setBusy] = useState(false);

  const [mboxSource, setMboxSource] = useState("");
  const [archiveName, setArchiveName] = useState("Thunderbird 离线归档");
  const [mergeAccountId, setMergeAccountId] = useState("");
  const [exportFolderId, setExportFolderId] = useState("");
  const [exportDestPath, setExportDestPath] = useState("");
  const [lastStats, setLastStats] = useState<ImportStats | null>(null);
  const [importProgress, setImportProgress] = useState<ImportProgress | null>(null);
  const [sigDrafts, setSigDrafts] = useState<Record<string, string>>({});
  const [savingSigId, setSavingSigId] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void listen<ImportProgress>("import-progress", (event) => {
      setImportProgress(event.payload);
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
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
    if (!exportFolderId && folders.length > 0) {
      setExportFolderId(folders[0].id);
    }
  }, [folders, exportFolderId]);

  useEffect(() => {
    if (!deleteTarget) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !deletingAcct) {
        e.preventDefault();
        setDeleteTarget(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [deleteTarget, deletingAcct]);

  const resetAccountForm = () => {
    setEditingAccount(null);
    setEmail("");
    setDisplayName("");
    setPassword("");
    setImapHost("");
    setImapPort(993);
    setImapTls("implicit_tls");
    setSmtpHost("");
    setSmtpPort(465);
    setSmtpTls("implicit_tls");
    setSendImapId(false);
    setAutoAppendSent(true);
    setMatchedPreset(null);
    setTestResult(null);
    setTestError(null);
  };

  const startEditAccount = (acct: Account) => {
    setEditingAccount(acct);
    setEmail(acct.email);
    setDisplayName(acct.display_name);
    setPassword("");
    setImapHost(acct.imap_host);
    setImapPort(acct.imap_port || 993);
    setImapTls(acct.imap_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSmtpHost(acct.smtp_host);
    setSmtpPort(acct.smtp_port || 465);
    setSmtpTls(acct.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls");
    setSendImapId(acct.send_imap_id);
    setAutoAppendSent(acct.auto_append_sent);
    setMatchedPreset(null);
    setTestResult(null);
    setTestError(null);
  };

  const handleEmailChange = async (val: string) => {
    setEmail(val);
    setTestResult(null);
    setTestError(null);
    if (val.includes("@")) {
      const preset = await api.lookupPreset(val);
      setMatchedPreset(preset);
      if (preset) {
        setImapHost(preset.imap_host);
        setImapPort(preset.imap_port);
        setImapTls(preset.imap_tls === "start_tls" ? "start_tls" : "implicit_tls");
        setSmtpHost(preset.smtp_host);
        setSmtpPort(preset.smtp_port);
        setSmtpTls(preset.smtp_tls === "start_tls" ? "start_tls" : "implicit_tls");
        setSendImapId(preset.send_imap_id);
        setAutoAppendSent(preset.auto_append_sent);
      }
    } else {
      setMatchedPreset(null);
    }
  };

  const handleTestConnection = async () => {
    if (!email.includes("@")) {
      toast.error("请输入有效的邮箱地址");
      return;
    }
    setTestingConn(true);
    setTestResult(null);
    setTestError(null);
    try {
      const res = await api.testImapConnection({
        account_id: editingAccount?.id ?? null,
        email,
        password: password || undefined,
        imap_host: imapHost || undefined,
        imap_port: imapPort,
        imap_tls: imapTls,
        send_imap_id: sendImapId,
      });
      setTestResult(res);
      toast.success(`IMAP 连接测试成功（发现 ${res.folder_count} 个文件夹）`);
    } catch (err) {
      const msg = String(err);
      setTestError(msg);
      toast.error(msg);
    } finally {
      setTestingConn(false);
    }
  };

  const handleSaveAccount = async () => {
    if (editingAccount) {
      setBusy(true);
      try {
        const updated = await api.updateImapAccount({
          id: editingAccount.id,
          display_name: displayName || editingAccount.email.split("@")[0],
          password: password || undefined,
          imap_host: editingAccount.kind === "imap" ? imapHost || undefined : undefined,
          imap_port: editingAccount.kind === "imap" ? imapPort : undefined,
          imap_tls: editingAccount.kind === "imap" ? imapTls : undefined,
          smtp_host: editingAccount.kind === "imap" ? smtpHost || undefined : undefined,
          smtp_port: editingAccount.kind === "imap" ? smtpPort : undefined,
          smtp_tls: editingAccount.kind === "imap" ? smtpTls : undefined,
          send_imap_id: editingAccount.kind === "imap" ? sendImapId : undefined,
          auto_append_sent: editingAccount.kind === "imap" ? autoAppendSent : undefined,
        });
        toast.success(`已更新账户 ${updated.email}`);
        resetAccountForm();
        onDataChanged();
      } catch (err) {
        toast.error(`更新账户失败：${String(err)}`);
      } finally {
        setBusy(false);
      }
      return;
    }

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
        imap_tls: imapTls,
        smtp_host: smtpHost || undefined,
        smtp_port: smtpPort,
        smtp_tls: smtpTls,
        send_imap_id: sendImapId,
        auto_append_sent: autoAppendSent,
      });
      toast.success(`已添加 IMAP/SMTP 账户 ${acct.email}`);
      resetAccountForm();
      onDataChanged();
    } catch (err) {
      toast.error(`添加账户失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleConfirmDeleteAccount = async () => {
    if (!deleteTarget) return;
    setDeletingAcct(true);
    try {
      await api.deleteAccount(deleteTarget.id, deleteLocalEmls);
      toast.success(
        deleteLocalEmls
          ? `已删除账户 ${deleteTarget.email} 及本地邮件目录`
          : `已移除账户 ${deleteTarget.email}（保留本地邮件文件）`,
      );
      if (editingAccount?.id === deleteTarget.id) {
        resetAccountForm();
      }
      setDeleteTarget(null);
      setDeleteLocalEmls(false);
      onDataChanged();
    } catch (err) {
      toast.error(`删除账户失败：${String(err)}`);
    } finally {
      setDeletingAcct(false);
    }
  };

  const handleImportMbox = async () => {
    if (!mboxSource.trim()) {
      toast.error("请先选择或填写 Thunderbird mbox 文件 / 目录路径");
      return;
    }
    setBusy(true);
    setImportProgress(null);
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
      toast.error("请先选择或填写标准邮件目录路径");
      return;
    }
    setBusy(true);
    setImportProgress(null);
    try {
      const stats = await api.importEml(mboxSource, archiveName, mergeAccountId || undefined);
      setLastStats(stats);
      toast.success(`已导入 ${stats.imported} 封邮件`);
      onDataChanged();
    } catch (err) {
      toast.error(`导入邮件目录失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleRebuildIndex = async () => {
    setBusy(true);
    try {
      const stats = await api.rebuildIndex();
      setLastStats(stats);
      toast.success(`已重建邮件全文索引（共 ${stats.imported} 封）`);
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
                <span>
                  {editingAccount
                    ? `编辑账户：${editingAccount.email}`
                    : "新增 IMAP + SMTP 账户（纯 TLS，不含 POP3）"}
                </span>
                {editingAccount && (
                  <button type="button" className="rf-btn-secondary" onClick={resetAccountForm}>
                    取消编辑
                  </button>
                )}
              </div>
              <div className="rf-field">
                <label>邮箱地址（自动匹配 QQ 邮箱、163/126、Gmail、iCloud、Outlook 等预设）</label>
                <input
                  className="rf-input"
                  value={email}
                  disabled={Boolean(editingAccount)}
                  onChange={(e) => void handleEmailChange(e.target.value)}
                  placeholder="name@qq.com / name@163.com / name@gmail.com"
                />
              </div>
              {matchedPreset && !editingAccount && (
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
              {(!editingAccount || editingAccount.kind === "imap") && (
                <>
                  <div className="rf-field">
                    <label>客户端授权码 / 应用密码（加密存入 Windows 凭据管理器）</label>
                    <input
                      type="password"
                      className="rf-input"
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                      placeholder={editingAccount ? "留空则保留当前已保存授权码" : "16 位授权码或 App Password"}
                    />
                  </div>
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 80px 116px", gap: 8 }}>
                    <div className="rf-field">
                      <label>IMAP 服务器</label>
                      <input className="rf-input mono" value={imapHost} onChange={(e) => setImapHost(e.target.value)} placeholder="imap.qq.com" />
                    </div>
                    <div className="rf-field">
                      <label>端口</label>
                      <input type="number" className="rf-input mono tabular" value={imapPort} onChange={(e) => setImapPort(Number(e.target.value) || 993)} />
                    </div>
                    <div className="rf-field">
                      <label>TLS 模式</label>
                      <select
                        className="rf-input"
                        value={imapTls}
                        onChange={(e) => setImapTls(e.target.value === "start_tls" ? "start_tls" : "implicit_tls")}
                      >
                        <option value="implicit_tls">SSL/TLS</option>
                        <option value="start_tls">STARTTLS</option>
                      </select>
                    </div>
                  </div>
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 80px 116px", gap: 8 }}>
                    <div className="rf-field">
                      <label>SMTP 服务器</label>
                      <input className="rf-input mono" value={smtpHost} onChange={(e) => setSmtpHost(e.target.value)} placeholder="smtp.qq.com" />
                    </div>
                    <div className="rf-field">
                      <label>端口</label>
                      <input type="number" className="rf-input mono tabular" value={smtpPort} onChange={(e) => setSmtpPort(Number(e.target.value) || 465)} />
                    </div>
                    <div className="rf-field">
                      <label>TLS 模式</label>
                      <select
                        className="rf-input"
                        value={smtpTls}
                        onChange={(e) => setSmtpTls(e.target.value === "start_tls" ? "start_tls" : "implicit_tls")}
                      >
                        <option value="implicit_tls">SSL/TLS</option>
                        <option value="start_tls">STARTTLS</option>
                      </select>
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
                </>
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
                    <strong>连接正常</strong> · 发现 {testResult.folder_count} 个目录 · IDLE{" "}
                    {testResult.idle_supported ? "支持" : "不支持"} · RFC 2971 ID{" "}
                    {testResult.id_handshake_sent ? "已握手" : "未触发"}
                  </div>
                  {testResult.sample_folders.length > 0 && (
                    <div style={{ marginTop: 3, fontSize: 11.5, color: "var(--ink-secondary)" }}>
                      目录示例：{testResult.sample_folders.join("、")}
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
                {(!editingAccount || editingAccount.kind === "imap") && (
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={testingConn || busy}
                    onClick={() => void handleTestConnection()}
                  >
                    <PlugZap size={13} />
                    <span>{testingConn ? "测试中..." : "测试连接"}</span>
                  </button>
                )}
                <button
                  type="button"
                  className="rf-btn-primary"
                  disabled={busy || testingConn}
                  onClick={() => void handleSaveAccount()}
                >
                  {busy ? "保存中..." : editingAccount ? "保存修改" : "保存账户"}
                </button>
              </div>
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>已配置账户（共 {accounts.length} 个）</span>
              </div>
              {accounts.map((a) => (
                <div key={a.id} className="rf-rule-row">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                    <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                      <strong>{a.display_name}</strong>
                      <span className="rf-badge-tag">{a.kind === "local_archive" ? "本地归档" : "IMAP+SMTP"}</span>
                    </div>
                    <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        onClick={() => startEditAccount(a)}
                        title="编辑账户"
                      >
                        <Pencil size={12} />
                        <span>编辑</span>
                      </button>
                      <button
                        type="button"
                        className="rf-btn-danger"
                        onClick={() => {
                          setDeleteTarget(a);
                          setDeleteLocalEmls(false);
                        }}
                        title="删除账户"
                      >
                        <Trash2 size={12} />
                        <span>删除</span>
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
                <span>Thunderbird mbox / 标准邮件目录流式导入</span>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                支持 20 GB 以上大型归档逐行流式读取，自动保留子目录层级并跳过 Thunderbird 已删残留邮件；导入过程分段提交以保障数据安全。
              </div>
              <div className="rf-field">
                <label>源路径（单个 mbox 文件、Thunderbird Mail 目录或邮件文件夹）</label>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  <input
                    className="rf-input mono"
                    style={{ flex: 1, minWidth: 220 }}
                    value={mboxSource}
                    onChange={(e) => setMboxSource(e.target.value)}
                    placeholder="D:\Backup\Thunderbird\Profiles\xxx\Mail"
                  />
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={busy}
                    onClick={() => {
                      void api.pickPath("mbox-file").then((picked) => {
                        if (picked) setMboxSource(picked);
                      });
                    }}
                  >
                    <FolderOpen size={13} />
                    <span>选择文件</span>
                  </button>
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={busy}
                    onClick={() => {
                      void api.pickPath("folder").then((picked) => {
                        if (picked) setMboxSource(picked);
                      });
                    }}
                  >
                    <FolderOpen size={13} />
                    <span>选择目录</span>
                  </button>
                </div>
              </div>
              <div className="rf-field">
                <label>导入目标</label>
                <select className="rf-input" value={mergeAccountId} onChange={(e) => setMergeAccountId(e.target.value)}>
                  <option value="">新建/追加到独立本地归档账户（与在线 IMAP 隔离）</option>
                  {imapAccounts.map((a) => (
                    <option key={a.id} value={a.id}>
                      按邮件唯一标识去重合并至：{a.email}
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
                  <span>导入邮件目录</span>
                </button>
              </div>
              {importProgress && !importProgress.done && (
                <div className="rf-rule-row" role="status" aria-live="polite" style={{ fontSize: 12 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
                    <strong>正在导入：{importProgress.current_folder || "准备中"}</strong>
                    <span className="mono tabular">已导入 {importProgress.imported} 封</span>
                  </div>
                  <div style={{ color: "var(--ink-secondary)" }}>
                    目录数 {importProgress.folders_touched} · 跳过重复 {importProgress.skipped_duplicates} · 跳过已删{" "}
                    {importProgress.skipped_expunged} · 异常 {importProgress.errors}
                  </div>
                </div>
              )}
              {lastStats && (
                <div className="rf-code-block">
                  导入完成：目录 {lastStats.folders_touched} 个 · 新增 {lastStats.imported} 封 · 跳过已删{" "}
                  {lastStats.skipped_expunged} 封 · 跳过重复 {lastStats.skipped_duplicates} 封 · 异常 {lastStats.errors}
                </div>
              )}
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>开放归档导出与索引重建</span>
              </div>
              <div style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
                所有邮件均以开放标准格式存盘，可随时无损导出为通用归档文件或重新扫描重建全文索引。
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
                <label>导出保存路径</label>
                <div style={{ display: "flex", gap: 6 }}>
                  <input
                    className="rf-input mono"
                    style={{ flex: 1 }}
                    value={exportDestPath}
                    onChange={(e) => setExportDestPath(e.target.value)}
                    placeholder="D:\Export\Inbox.mbox"
                  />
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    disabled={busy}
                    onClick={() => {
                      void api.pickPath("save-mbox").then((picked) => {
                        if (picked) setExportDestPath(picked);
                      });
                    }}
                  >
                    <FolderOpen size={13} />
                    <span>选择保存位置</span>
                  </button>
                </div>
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleExportMbox()}>
                  <HardDriveDownload size={13} />
                  <span>导出归档</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleRebuildIndex()}>
                  <Database size={13} />
                  <span>重建全文索引</span>
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
      {deleteTarget && (
        <div
          className="rf-modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-labelledby="rf-del-acct-title"
          onClick={() => !deletingAcct && setDeleteTarget(null)}
        >
          <div className="rf-modal-box" onClick={(e) => e.stopPropagation()}>
            <strong id="rf-del-acct-title" style={{ fontSize: 14 }}>
              确认删除账户「{deleteTarget.email}」？
            </strong>
            <div style={{ fontSize: 12.5, color: "var(--ink-secondary)", lineHeight: 1.5 }}>
              将移除该账户配置、凭据管理器中的密码及本地索引记录；不会影响远端邮箱服务器上的邮件。
            </div>
            <label className="rf-toggle-row" style={{ padding: "8px 0" }}>
              <span style={{ fontSize: 12 }}>同时删除本地磁盘上的 .eml 邮件目录（不可恢复）</span>
              <input
                type="checkbox"
                checked={deleteLocalEmls}
                disabled={deletingAcct}
                onChange={(e) => setDeleteLocalEmls(e.target.checked)}
              />
            </label>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={deletingAcct}
                onClick={() => setDeleteTarget(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="rf-btn-danger"
                disabled={deletingAcct}
                onClick={() => void handleConfirmDeleteAccount()}
              >
                {deletingAcct ? "删除中..." : "确认删除"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

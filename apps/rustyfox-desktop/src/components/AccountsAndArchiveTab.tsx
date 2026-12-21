import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Database, FolderInput, FolderOpen, HardDriveDownload, MailPlus, Pencil, PlugZap, Server, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { localizeFolderName, localizePreset, translate, useI18n } from "../i18n";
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
  const { t, lang } = useI18n();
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
  const [archiveName, setArchiveName] = useState(() => translate(lang, "acct.defaultArchiveName"));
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
      toast.error(t("acct.invalidEmail"));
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
      toast.success(t("acct.testSuccess", { count: res.folder_count }));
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
        toast.success(t("acct.updated", { email: updated.email }));
        resetAccountForm();
        onDataChanged();
      } catch (err) {
        toast.error(t("acct.updateFailed", { err: String(err) }));
      } finally {
        setBusy(false);
      }
      return;
    }

    if (!email.includes("@")) {
      toast.error(t("acct.invalidEmail"));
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
      toast.success(t("acct.added", { email: acct.email }));
      resetAccountForm();
      onDataChanged();
    } catch (err) {
      toast.error(t("acct.addFailed", { err: String(err) }));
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
          ? t("acct.deletedWithFiles", { email: deleteTarget.email })
          : t("acct.deletedKeepFiles", { email: deleteTarget.email }),
      );
      if (editingAccount?.id === deleteTarget.id) {
        resetAccountForm();
      }
      setDeleteTarget(null);
      setDeleteLocalEmls(false);
      onDataChanged();
    } catch (err) {
      toast.error(t("acct.deleteFailed", { err: String(err) }));
    } finally {
      setDeletingAcct(false);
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
          <div className="rf-page-grid">
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>
                  {editingAccount
                    ? t("acct.editTitle", { email: editingAccount.email })
                    : t("acct.addTitle")}
                </span>
                {editingAccount && (
                  <button type="button" className="rf-btn-secondary" onClick={resetAccountForm}>
                    {t("contacts.cancelEdit")}
                  </button>
                )}
              </div>
              <div className="rf-field">
                <label>{t("acct.emailLabel")}</label>
                <input
                  className="rf-input"
                  value={email}
                  disabled={Boolean(editingAccount)}
                  onChange={(e) => void handleEmailChange(e.target.value)}
                  placeholder="name@qq.com / name@163.com / name@gmail.com"
                />
              </div>
              {localizedPreset && !editingAccount && (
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
                  <strong>{t("acct.matchedPresetPrefix", { label: localizedPreset.label })}</strong>
                  <div style={{ marginTop: 2 }}>{localizedPreset.auth_hint}</div>
                </div>
              )}
              <div className="rf-field">
                <label>{t("acct.displayNameLabel")}</label>
                <input
                  className="rf-input"
                  value={displayName}
                  onChange={(e) => setDisplayName(e.target.value)}
                  placeholder={t("acct.displayNamePlaceholder")}
                />
              </div>
              {(!editingAccount || editingAccount.kind === "imap") && (
                <>
                  <div className="rf-field">
                    <label>{t("acct.passwordLabel")}</label>
                    <input
                      type="password"
                      className="rf-input"
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                      placeholder={editingAccount ? t("acct.passwordKeepHint") : t("acct.passwordPlaceholder")}
                    />
                  </div>
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 80px 116px", gap: 8 }}>
                    <div className="rf-field">
                      <label>{t("acct.imapHost")}</label>
                      <input className="rf-input mono" value={imapHost} onChange={(e) => setImapHost(e.target.value)} placeholder="imap.qq.com" />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.port")}</label>
                      <input type="number" className="rf-input mono tabular" value={imapPort} onChange={(e) => setImapPort(Number(e.target.value) || 993)} />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.tlsMode")}</label>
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
                      <label>{t("acct.smtpHost")}</label>
                      <input className="rf-input mono" value={smtpHost} onChange={(e) => setSmtpHost(e.target.value)} placeholder="smtp.qq.com" />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.port")}</label>
                      <input type="number" className="rf-input mono tabular" value={smtpPort} onChange={(e) => setSmtpPort(Number(e.target.value) || 465)} />
                    </div>
                    <div className="rf-field">
                      <label>{t("acct.tlsMode")}</label>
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
                    <span>{t("acct.sendImapId")}</span>
                    <input type="checkbox" checked={sendImapId} onChange={(e) => setSendImapId(e.target.checked)} />
                  </label>
                  <label className="rf-toggle-row">
                    <span>{t("acct.autoAppendSent")}</span>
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
                    <strong>{t("acct.testOk")}</strong> ·{" "}
                    {t("acct.testSummary", {
                      folders: testResult.folder_count,
                      idle: testResult.idle_supported ? t("acct.supported") : t("acct.unsupported"),
                      rfcId: testResult.id_handshake_sent ? t("acct.idSent") : t("acct.idNotTriggered"),
                    })}
                  </div>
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
              </div>
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{t("acct.configuredList", { count: accounts.length })}</span>
              </div>
              {accounts.map((a) => (
                <div key={a.id} className="rf-rule-row">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                    <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                      <strong>{a.display_name}</strong>
                      <span className="rf-badge-tag">
                        {a.kind === "local_archive" ? t("reading.localArchiveTag") : "IMAP+SMTP"}
                      </span>
                    </div>
                    <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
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
                      void api.pickPath("mbox-file").then((picked) => {
                        if (picked) setMboxSource(picked);
                      });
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
                      void api.pickPath("folder").then((picked) => {
                        if (picked) setMboxSource(picked);
                      });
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
                  <label>{t("acct.localArchiveNameLabel")}</label>
                  <input className="rf-input" value={archiveName} onChange={(e) => setArchiveName(e.target.value)} />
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
                <div style={{ display: "flex", gap: 6 }}>
                  <input
                    className="rf-input mono"
                    style={{ flex: 1 }}
                    value={exportDestPath}
                    readOnly
                    placeholder={t("acct.exportDestPlaceholder")}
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
                    <span>{t("acct.chooseSavePath")}</span>
                  </button>
                </div>
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleExportMbox()}>
                  <HardDriveDownload size={13} />
                  <span>{t("acct.exportArchiveBtn")}</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleRebuildIndex()}>
                  <Database size={13} />
                  <span>{t("acct.rebuildFtsBtn")}</span>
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
              {t("acct.deleteAccountModalTitle", { email: deleteTarget.email })}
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
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={deletingAcct}
                onClick={() => setDeleteTarget(null)}
              >
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="rf-btn-danger"
                disabled={deletingAcct}
                onClick={() => void handleConfirmDeleteAccount()}
              >
                {deletingAcct ? t("common.deleting") : t("modal.confirmDelete")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

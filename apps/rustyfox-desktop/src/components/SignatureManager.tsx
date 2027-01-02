import { useEffect, useRef, useState } from "react";
import { Copy, Plus, Save, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { Account, Signature, SignatureFocusTarget } from "../types";
import { getPreviewQueryParam } from "../utils/mail";
import { signatureHtmlToText } from "../utils/signatures";
import { ConfirmDialog } from "./ConfirmDialog";
import { RichSignatureEditor } from "./RichSignatureEditor";

interface SignatureManagerProps {
  accounts: Account[];
  signatures: Signature[];
  focusTarget?: SignatureFocusTarget | null;
  onChanged: () => Promise<void>;
}

export function SignatureManager({
  accounts,
  signatures,
  focusTarget,
  onChanged,
}: SignatureManagerProps) {
  const { t } = useI18n();
  const sendableAccounts = accounts.filter((a) => a.kind === "imap");
  const sigPreviewParam = getPreviewQueryParam("sigMode");
  const initialSelected = (() => {
    if (sigPreviewParam === "missing") {
      return signatures.find((s) => s.id === "sig_demo_missing")?.id ?? signatures[0]?.id ?? null;
    }
    return signatures[0]?.id ?? null;
  })();

  const [selectedId, setSelectedId] = useState<string | null>(initialSelected);
  const [name, setName] = useState("");
  const [accountId, setAccountId] = useState<string>("");
  const [htmlBody, setHtmlBody] = useState<string>("");
  const [originalHtmlBody, setOriginalHtmlBody] = useState<string>("");
  const [htmlModified, setHtmlModified] = useState(false);
  const [isDefaultNew, setIsDefaultNew] = useState(false);
  const [isDefaultReply, setIsDefaultReply] = useState(false);
  const [includeSeparator, setIncludeSeparator] = useState(false);
  const [formDirty, setFormDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Signature | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [editorSessionKey, setEditorSessionKey] = useState("init");
  const loadedSigKeyRef = useRef<string | null>(null);
  const handledFocusNonceRef = useRef<number | null>(null);
  const newSeqRef = useRef(0);

  const loadIntoForm = (
    sig: Signature | null,
    createScopeAccountId?: string | null,
  ) => {
    setFormDirty(false);
    setHtmlModified(false);
    if (!sig) {
      const seq = ++newSeqRef.current;
      const defaultHtml = t("sig.defaultHtml");
      loadedSigKeyRef.current = `__new__${seq}`;
      setSelectedId(null);
      setName(t("sig.defaultName"));
      setAccountId(createScopeAccountId ?? "");
      setHtmlBody(defaultHtml);
      setOriginalHtmlBody(defaultHtml);
      setIsDefaultNew(Boolean(createScopeAccountId));
      setIsDefaultReply(Boolean(createScopeAccountId));
      // Requirement E: newly created or imported HTML signatures default separator OFF
      setIncludeSeparator(false);
      setEditorSessionKey(`new_${seq}`);
      return;
    }
    const key = `${sig.id}:${sig.updated_at}`;
    loadedSigKeyRef.current = key;
    setSelectedId(sig.id);
    setName(sig.name);
    setAccountId(sig.account_id ?? "");
    const raw = sig.html_body || "";
    setHtmlBody(raw);
    setOriginalHtmlBody(raw);
    setIsDefaultNew(sig.is_default_new);
    setIsDefaultReply(sig.is_default_reply);
    setIncludeSeparator(sig.include_separator ?? true);
    setEditorSessionKey(key);
  };

  // Handle deep-link focus from Account Edit page ("Edit signature" / "Create signature")
  useEffect(() => {
    if (!focusTarget || handledFocusNonceRef.current === focusTarget.nonce) return;
    handledFocusNonceRef.current = focusTarget.nonce;
    if (focusTarget.createForAccountId) {
      loadIntoForm(null, focusTarget.createForAccountId);
      return;
    }
    if (focusTarget.signatureId) {
      const target = signatures.find((s) => s.id === focusTarget.signatureId);
      if (target) {
        loadIntoForm(target);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusTarget, signatures]);

  useEffect(() => {
    if (formDirty) return;
    if (selectedId) {
      const found = signatures.find((s) => s.id === selectedId);
      if (found) {
        const key = `${found.id}:${found.updated_at}`;
        if (loadedSigKeyRef.current !== key) {
          loadIntoForm(found);
        }
        return;
      }
    }
    if (signatures.length > 0 && selectedId === null && loadedSigKeyRef.current === null) {
      const preferred =
        sigPreviewParam === "missing"
          ? signatures.find((s) => s.id === "sig_demo_missing") ?? signatures[0]
          : signatures[0];
      loadIntoForm(preferred);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signatures, selectedId, formDirty]);

  const handleSave = async () => {
    const cleanName = name.trim();
    if (!cleanName) {
      toast.error(t("sig.needName"));
      return;
    }
    setSaving(true);
    try {
      // Requirement A: when saving without modifying HTML, pass exact original DB HTML untouched!
      const htmlToSave = selectedId && !htmlModified ? originalHtmlBody : htmlBody;
      const derivedText = signatureHtmlToText(htmlToSave);
      const saved = await api.upsertSignature({
        id: selectedId,
        name: cleanName,
        account_id: accountId || null,
        html_body: htmlToSave,
        text_body: derivedText,
        is_default_new: isDefaultNew,
        is_default_reply: isDefaultReply,
        include_separator: includeSeparator,
      });
      const key = `${saved.id}:${saved.updated_at}`;
      loadedSigKeyRef.current = key;
      setSelectedId(saved.id);
      setHtmlBody(saved.html_body);
      setOriginalHtmlBody(saved.html_body);
      setIncludeSeparator(saved.include_separator);
      setHtmlModified(false);
      setFormDirty(false);
      setEditorSessionKey(key);
      await onChanged();
      toast.success(t("sig.saved", { name: saved.name }));
    } catch (err) {
      toast.error(t("sig.saveFailed", { err: String(err) }));
    } finally {
      setSaving(false);
    }
  };

  const handleDuplicate = async (sig: Signature) => {
    try {
      const copy = await api.upsertSignature({
        id: null,
        name: t("sig.copyName", { name: sig.name }),
        account_id: sig.account_id,
        html_body: sig.html_body,
        text_body: sig.text_body,
        is_default_new: false,
        is_default_reply: false,
        include_separator: sig.include_separator,
      });
      await onChanged();
      loadIntoForm(copy);
      toast.success(t("sig.duplicated", { name: copy.name }));
    } catch (err) {
      toast.error(t("sig.duplicateFailed", { err: String(err) }));
    }
  };

  const handleDefaultChange = async (
    acctId: string | null,
    kind: "new" | "reply",
    sigId: string,
  ) => {
    try {
      await api.setDefaultSignature(acctId, kind, sigId || null);
      await onChanged();
      toast.success(kind === "new" ? t("sig.defaultNewUpdated") : t("sig.defaultReplyUpdated"));
    } catch (err) {
      toast.error(t("sig.defaultUpdateFailed", { err: String(err) }));
    }
  };

  const globalSigs = signatures.filter((s) => s.account_id === null);
  const globalDefNew = globalSigs.find((s) => s.is_default_new)?.id ?? "";
  const globalDefReply = globalSigs.find((s) => s.is_default_reply)?.id ?? "";

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      {/* Global + Per-account default signature matrix */}
      <div className="rf-setting-row vertical">
        <div className="rf-setting-info">
          <span className="rf-setting-title">{t("sig.perAccountTitle")}</span>
          <span className="rf-setting-desc">{t("sig.perAccountDesc")}</span>
        </div>
        <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "minmax(140px, 1fr) 1fr 1fr",
              gap: 8,
              alignItems: "center",
              padding: "8px 10px",
              border: "1px solid var(--border-strong)",
              borderRadius: 6,
              background: "var(--surface-2)",
            }}
          >
            <div style={{ minWidth: 0 }}>
              <div style={{ fontSize: 12.5, fontWeight: 600 }}>{t("sig.globalDefaultRowTitle")}</div>
              <div style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>{t("sig.globalDefaultRowDesc")}</div>
            </div>
            <div className="rf-field">
              <label>{t("sig.newMailDefaultLabel")}</label>
              <select
                className="rf-input"
                value={globalDefNew}
                onChange={(e) => void handleDefaultChange(null, "new", e.target.value)}
              >
                <option value="">{t("compose.noSig")}</option>
                {globalSigs.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
            </div>
            <div className="rf-field">
              <label>{t("sig.replyDefaultLabel")}</label>
              <select
                className="rf-input"
                value={globalDefReply}
                onChange={(e) => void handleDefaultChange(null, "reply", e.target.value)}
              >
                <option value="">{t("compose.noSig")}</option>
                {globalSigs.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
            </div>
          </div>

          {sendableAccounts.map((acct) => {
            const acctScoped = signatures.filter((s) => s.account_id === acct.id);
            const defNew = acctScoped.find((s) => s.is_default_new)?.id ?? "";
            const defReply = acctScoped.find((s) => s.is_default_reply)?.id ?? "";
            return (
              <div
                key={acct.id}
                style={{
                  display: "grid",
                  gridTemplateColumns: "minmax(140px, 1fr) 1fr 1fr",
                  gap: 8,
                  alignItems: "center",
                  padding: "8px 10px",
                  border: "1px solid var(--edge)",
                  borderRadius: 6,
                  background: "var(--surface-2)",
                }}
                title={acctScoped.length === 0 ? t("sig.onlyAccountScopedNote") : undefined}
              >
                <div style={{ minWidth: 0 }}>
                  <div style={{ fontSize: 12.5, fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {acct.display_name}
                  </div>
                  <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {acct.email}
                  </div>
                </div>
                <div className="rf-field">
                  <label>{t("sig.newMailDefaultLabel")}</label>
                  <select
                    className="rf-input"
                    value={defNew}
                    onChange={(e) => void handleDefaultChange(acct.id, "new", e.target.value)}
                  >
                    <option value="">{t("sig.followGlobalOption")}</option>
                    {acctScoped.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="rf-field">
                  <label>{t("sig.replyDefaultLabel")}</label>
                  <select
                    className="rf-input"
                    value={defReply}
                    onChange={(e) => void handleDefaultChange(acct.id, "reply", e.target.value)}
                  >
                    <option value="">{t("sig.followGlobalOption")}</option>
                    {acctScoped.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {/* Signature list + isolated HTML editor */}
      <div className="rf-sig-grid">
        <div className="rf-sig-list">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", paddingBottom: 8, borderBottom: "1px solid var(--edge)" }}>
            <span style={{ fontSize: 12, fontWeight: 600, color: "var(--ink-secondary)" }}>
              {t("sig.templatesHeading", { count: signatures.length })}
            </span>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => loadIntoForm(null)}
            >
              <Plus size={12} />
              <span>{t("sig.newBtn")}</span>
            </button>
          </div>
          {signatures.length === 0 ? (
            <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "12px 4px" }}>
              {t("sig.emptyHint")}
            </div>
          ) : (
            signatures.map((sig) => {
              const acct = accounts.find((a) => a.id === sig.account_id);
              const isSelected = selectedId === sig.id;
              return (
                <div
                  key={sig.id}
                  role="button"
                  tabIndex={0}
                  className={`rf-sig-item${isSelected ? " active" : ""}`}
                  onClick={() => loadIntoForm(sig)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      loadIntoForm(sig);
                    }
                  }}
                >
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6 }}>
                    <strong style={{ fontSize: 12.5, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                      {sig.name}
                    </strong>
                    <div style={{ display: "inline-flex", gap: 2, flexShrink: 0 }}>
                      <button
                        type="button"
                        className="rf-icon-btn"
                        style={{ width: 22, height: 22 }}
                        title={t("sig.duplicateTip")}
                        aria-label={t("sig.duplicateTip")}
                        onClick={(e) => {
                          e.stopPropagation();
                          void handleDuplicate(sig);
                        }}
                      >
                        <Copy size={11} />
                      </button>
                      <button
                        type="button"
                        className="rf-icon-btn"
                        style={{ width: 22, height: 22 }}
                        title={t("sig.deleteTip")}
                        aria-label={t("sig.deleteTip")}
                        onClick={(e) => {
                          e.stopPropagation();
                          setDeleteTarget(sig);
                        }}
                      >
                        <Trash2 size={11} />
                      </button>
                    </div>
                  </div>
                  <div style={{ display: "flex", alignItems: "center", gap: 4, flexWrap: "wrap", marginTop: 4 }}>
                    <span
                      className="rf-badge-tag"
                      style={{ maxWidth: "100%", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
                      title={acct ? acct.email : t("sig.globalBadge")}
                    >
                      {acct ? acct.email : t("sig.globalBadge")}
                    </span>
                    {sig.is_default_new && <span className="rf-badge-tag">{t("sig.newBadge")}</span>}
                    {sig.is_default_reply && <span className="rf-badge-tag">{t("sig.replyBadge")}</span>}
                  </div>
                </div>
              );
            })
          )}
        </div>

        <div className="rf-sig-editor-pane">
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
            <div className="rf-field">
              <label>{t("sig.nameLabel")}</label>
              <input
                className="rf-input"
                value={name}
                onChange={(e) => {
                  setName(e.target.value);
                  setFormDirty(true);
                }}
                placeholder={t("sig.namePlaceholder")}
              />
            </div>
            <div className="rf-field">
              <label>{t("sig.scopeLabel")}</label>
              <select
                className="rf-input"
                value={accountId}
                onChange={(e) => {
                  setAccountId(e.target.value);
                  setFormDirty(true);
                }}
              >
                <option value="">{t("sig.scopeGlobalOption")}</option>
                {sendableAccounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.display_name} ({a.email})
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div style={{ display: "flex", gap: 16, flexWrap: "wrap" }}>
            <label className="rf-inline-check">
              <input
                type="checkbox"
                checked={isDefaultNew}
                onChange={(e) => {
                  setIsDefaultNew(e.target.checked);
                  setFormDirty(true);
                }}
              />
              <span>{t("sig.setDefaultNewCheck")}</span>
            </label>
            <label className="rf-inline-check">
              <input
                type="checkbox"
                checked={isDefaultReply}
                onChange={(e) => {
                  setIsDefaultReply(e.target.checked);
                  setFormDirty(true);
                }}
              />
              <span>{t("sig.setDefaultReplyCheck")}</span>
            </label>
            <label className="rf-inline-check">
              <input
                type="checkbox"
                checked={includeSeparator}
                onChange={(e) => {
                  setIncludeSeparator(e.target.checked);
                  setFormDirty(true);
                }}
              />
              <span>{t("sig.includeSeparatorCheck")}</span>
            </label>
          </div>

          <RichSignatureEditor
            value={htmlBody}
            sessionKey={editorSessionKey}
            includeSeparator={includeSeparator}
            initialMode={sigPreviewParam === "source" ? "source" : "visual"}
            minHeightPx={195}
            disabled={saving}
            onChangeHtml={(next) => {
              setHtmlBody(next);
              setHtmlModified(true);
              setFormDirty(true);
            }}
            onImportedHtml={() => {
              // Imported HTML signatures default separator OFF unless user explicitly turns it on
              if (!selectedId) {
                setIncludeSeparator(false);
              }
            }}
          />

          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
            <span style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
              {t("sig.pasteAndImportHint")}
            </span>
            <button
              type="button"
              className="rf-btn-primary"
              disabled={saving}
              onClick={() => void handleSave()}
            >
              <Save size={13} />
              <span>{saving ? t("common.saving") : selectedId ? t("sig.saveChangesBtn") : t("sig.createBtn")}</span>
            </button>
          </div>
        </div>
      </div>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title={t("sig.deleteTitle")}
        description={deleteTarget ? t("sig.deleteDesc", { name: deleteTarget.name }) : ""}
        cancelLabel={t("common.cancel")}
        confirmLabel={deleting ? t("common.deleting") : t("sig.deleteConfirm")}
        confirmDanger
        busy={deleting}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={() => {
          if (!deleteTarget) return;
          setDeleting(true);
          void api
            .deleteSignature(deleteTarget.id)
            .then(async () => {
              if (selectedId === deleteTarget.id) {
                loadIntoForm(null);
              }
              setDeleteTarget(null);
              await onChanged();
              toast.success(t("sig.deleted"));
            })
            .catch((err) => toast.error(t("sig.deleteFailed", { err: String(err) })))
            .finally(() => setDeleting(false));
        }}
      />
    </div>
  );
}

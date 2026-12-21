import { useEffect, useState } from "react";
import { EditorContent, useEditor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import {
  Bold,
  Code,
  Copy,
  Italic,
  List,
  ListOrdered,
  Minus,
  Plus,
  Save,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { Account, Signature } from "../types";
import { ConfirmDialog } from "./ConfirmDialog";

interface SignatureManagerProps {
  accounts: Account[];
  signatures: Signature[];
  onChanged: () => Promise<void>;
}

export function SignatureManager({
  accounts,
  signatures,
  onChanged,
}: SignatureManagerProps) {
  const { t } = useI18n();
  const sendableAccounts = accounts.filter((a) => a.kind === "imap");
  const [selectedId, setSelectedId] = useState<string | null>(signatures[0]?.id ?? null);
  const [name, setName] = useState("");
  const [accountId, setAccountId] = useState<string>("");
  const [isDefaultNew, setIsDefaultNew] = useState(false);
  const [isDefaultReply, setIsDefaultReply] = useState(false);
  const [saving, setSaving] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Signature | null>(null);
  const [deleting, setDeleting] = useState(false);

  const editor = useEditor({
    extensions: [StarterKit],
    content: "<p></p>",
  });

  const loadIntoForm = (sig: Signature | null) => {
    if (!sig) {
      setSelectedId(null);
      setName(t("sig.defaultName"));
      setAccountId("");
      setIsDefaultNew(false);
      setIsDefaultReply(false);
      editor?.commands.setContent(t("sig.defaultHtml"));
      return;
    }
    setSelectedId(sig.id);
    setName(sig.name);
    setAccountId(sig.account_id ?? "");
    setIsDefaultNew(sig.is_default_new);
    setIsDefaultReply(sig.is_default_reply);
    editor?.commands.setContent(sig.html_body || "<p></p>");
  };

  useEffect(() => {
    if (!editor) return;
    if (selectedId) {
      const found = signatures.find((s) => s.id === selectedId);
      if (found) {
        setName(found.name);
        setAccountId(found.account_id ?? "");
        setIsDefaultNew(found.is_default_new);
        setIsDefaultReply(found.is_default_reply);
        if (editor.getHTML() !== found.html_body) {
          editor.commands.setContent(found.html_body || "<p></p>");
        }
        return;
      }
    }
    if (signatures.length > 0 && selectedId === null && name === "") {
      loadIntoForm(signatures[0]);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor, signatures]);

  const handleSave = async () => {
    if (!editor) return;
    const cleanName = name.trim();
    if (!cleanName) {
      toast.error(t("sig.needName"));
      return;
    }
    setSaving(true);
    try {
      const saved = await api.upsertSignature({
        id: selectedId,
        name: cleanName,
        account_id: accountId || null,
        html_body: editor.getHTML(),
        text_body: editor.getText(),
        is_default_new: isDefaultNew,
        is_default_reply: isDefaultReply,
      });
      setSelectedId(saved.id);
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
      });
      await onChanged();
      loadIntoForm(copy);
      toast.success(t("sig.duplicated", { name: copy.name }));
    } catch (err) {
      toast.error(t("sig.duplicateFailed", { err: String(err) }));
    }
  };

  const handleAccountDefaultChange = async (
    acctId: string,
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

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      {/* Per-account default signature matrix */}
      {sendableAccounts.length > 0 && (
        <div className="rf-setting-row vertical">
          <div className="rf-setting-info">
            <span className="rf-setting-title">{t("sig.perAccountTitle")}</span>
            <span className="rf-setting-desc">
              {t("sig.perAccountDesc")}
            </span>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            {sendableAccounts.map((acct) => {
              const eligible = signatures.filter(
                (s) => s.account_id === acct.id || s.account_id === null,
              );
              const defNew =
                signatures.find((s) => s.account_id === acct.id && s.is_default_new)?.id ?? "";
              const defReply =
                signatures.find((s) => s.account_id === acct.id && s.is_default_reply)?.id ?? "";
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
                      onChange={(e) => void handleAccountDefaultChange(acct.id, "new", e.target.value)}
                    >
                      <option value="">{t("sig.followGlobalOption")}</option>
                      {eligible.map((s) => (
                        <option key={s.id} value={s.id}>
                          {s.name}
                          {s.account_id === null ? t("sig.globalParen") : ""}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="rf-field">
                    <label>{t("sig.replyDefaultLabel")}</label>
                    <select
                      className="rf-input"
                      value={defReply}
                      onChange={(e) => void handleAccountDefaultChange(acct.id, "reply", e.target.value)}
                    >
                      <option value="">{t("sig.followGlobalOption")}</option>
                      {eligible.map((s) => (
                        <option key={s.id} value={s.id}>
                          {s.name}
                          {s.account_id === null ? t("sig.globalParen") : ""}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Signature list + rich editor */}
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
                  className={`rf-sig-item${isSelected ? " active" : ""}`}
                  onClick={() => loadIntoForm(sig)}
                >
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 6 }}>
                    <strong style={{ fontSize: 12.5, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                      {sig.name}
                    </strong>
                    <div style={{ display: "inline-flex", gap: 2 }}>
                      <button
                        type="button"
                        className="rf-icon-btn"
                        style={{ width: 22, height: 22 }}
                        title={t("sig.duplicateTip")}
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
                    <span className="rf-badge-tag">{acct ? acct.email : t("sig.globalBadge")}</span>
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
                onChange={(e) => setName(e.target.value)}
                placeholder={t("sig.namePlaceholder")}
              />
            </div>
            <div className="rf-field">
              <label>{t("sig.scopeLabel")}</label>
              <select
                className="rf-input"
                value={accountId}
                onChange={(e) => setAccountId(e.target.value)}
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
            <label className="rf-toggle-row" style={{ gap: 6 }}>
              <input
                type="checkbox"
                checked={isDefaultNew}
                onChange={(e) => setIsDefaultNew(e.target.checked)}
              />
              <span>{t("sig.setDefaultNewCheck")}</span>
            </label>
            <label className="rf-toggle-row" style={{ gap: 6 }}>
              <input
                type="checkbox"
                checked={isDefaultReply}
                onChange={(e) => setIsDefaultReply(e.target.checked)}
              />
              <span>{t("sig.setDefaultReplyCheck")}</span>
            </label>
          </div>

          <div className="rf-sig-editor-box">
            <div className="rf-editor-toolbar">
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("bold") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleBold().run()}
                title={t("compose.fmtBold")}
              >
                <Bold size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("italic") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleItalic().run()}
                title={t("compose.fmtItalic")}
              >
                <Italic size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("bulletList") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleBulletList().run()}
                title={t("compose.fmtBulletList")}
              >
                <List size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("orderedList") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleOrderedList().run()}
                title={t("compose.fmtOrderedList")}
              >
                <ListOrdered size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("code") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleCode().run()}
                title={t("sig.monoCodeTip")}
              >
                <Code size={13} />
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={() => editor?.chain().focus().setHorizontalRule().run()}
                title={t("sig.hrTip")}
              >
                <Minus size={13} />
              </button>
            </div>
            <EditorContent editor={editor} className="rf-tiptap-wrap rf-sig-tiptap" />
          </div>

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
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

import { useEffect, useRef, useState } from "react";
import { Node as TiptapNode, mergeAttributes } from "@tiptap/core";
import { EditorContent, useEditor, useEditorState } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import {
  Bold,
  Code,
  Copy,
  Image as ImageIcon,
  Italic,
  Link2,
  List,
  ListOrdered,
  Minus,
  Plus,
  Save,
  Trash2,
  Underline as UnderlineIcon,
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

const SigInlineImage = TiptapNode.create({
  name: "inlineImage",
  inline: true,
  group: "inline",
  draggable: true,
  addAttributes() {
    return {
      src: { default: null },
      alt: { default: "" },
    };
  },
  parseHTML() {
    return [{ tag: "img[src]" }];
  },
  renderHTML({ HTMLAttributes }) {
    return ["img", mergeAttributes(HTMLAttributes, { class: "rf-inline-img" })];
  },
});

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
  const [formDirty, setFormDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Signature | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [linkOpen, setLinkOpen] = useState(false);
  const [linkUrl, setLinkUrl] = useState("");
  const loadedSigKeyRef = useRef<string | null>(null);
  const imgInputRef = useRef<HTMLInputElement | null>(null);

  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        link: { openOnClick: false },
      }),
      SigInlineImage,
    ],
    content: "<p></p>",
    onUpdate: () => {
      setFormDirty(true);
    },
  });

  const editorState = useEditorState({
    editor,
    selector: ({ editor: ed }) => ({
      bold: ed?.isActive("bold") ?? false,
      italic: ed?.isActive("italic") ?? false,
      underline: ed?.isActive("underline") ?? false,
      link: ed?.isActive("link") ?? false,
      bulletList: ed?.isActive("bulletList") ?? false,
      orderedList: ed?.isActive("orderedList") ?? false,
      code: ed?.isActive("code") ?? false,
    }),
  });

  const loadIntoForm = (sig: Signature | null) => {
    setFormDirty(false);
    if (!sig) {
      loadedSigKeyRef.current = "__new__";
      setSelectedId(null);
      setName(t("sig.defaultName"));
      setAccountId("");
      setIsDefaultNew(false);
      setIsDefaultReply(false);
      editor?.commands.setContent(t("sig.defaultHtml"), { emitUpdate: false });
      return;
    }
    loadedSigKeyRef.current = `${sig.id}:${sig.updated_at}`;
    setSelectedId(sig.id);
    setName(sig.name);
    setAccountId(sig.account_id ?? "");
    setIsDefaultNew(sig.is_default_new);
    setIsDefaultReply(sig.is_default_reply);
    editor?.commands.setContent(sig.html_body || "<p></p>", { emitUpdate: false });
  };

  useEffect(() => {
    if (!editor) return;
    if (formDirty) return;
    if (selectedId) {
      const found = signatures.find((s) => s.id === selectedId);
      if (found) {
        const key = `${found.id}:${found.updated_at}`;
        if (loadedSigKeyRef.current !== key) {
          loadedSigKeyRef.current = key;
          setName(found.name);
          setAccountId(found.account_id ?? "");
          setIsDefaultNew(found.is_default_new);
          setIsDefaultReply(found.is_default_reply);
          editor.commands.setContent(found.html_body || "<p></p>", { emitUpdate: false });
        }
        return;
      }
    }
    if (signatures.length > 0 && selectedId === null && loadedSigKeyRef.current === null) {
      loadIntoForm(signatures[0]);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editor, signatures, selectedId, formDirty]);

  const handleInsertImageFile = (file: File) => {
    if (!editor) return;
    if (file.size > 2 * 1024 * 1024) {
      toast.error(t("compose.imageTooLarge"));
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      const src = typeof reader.result === "string" ? reader.result : "";
      if (!src.startsWith("data:image/") || src.includes("image/svg")) return;
      editor
        .chain()
        .focus()
        .insertContent({ type: "inlineImage", attrs: { src, alt: file.name || "signature-logo" } })
        .run();
      setFormDirty(true);
    };
    reader.readAsDataURL(file);
  };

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
      loadedSigKeyRef.current = `${saved.id}:${saved.updated_at}`;
      setSelectedId(saved.id);
      setFormDirty(false);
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
          <input
            ref={imgInputRef}
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            style={{ display: "none" }}
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) handleInsertImageFile(f);
              e.target.value = "";
            }}
          />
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
          </div>

          <div
            className="rf-sig-editor-box"
            onPaste={(e) => {
              const items = Array.from(e.clipboardData?.items ?? []);
              const imgItem = items.find((it) => it.kind === "file" && it.type.startsWith("image/"));
              const file = imgItem?.getAsFile();
              if (file) {
                e.preventDefault();
                handleInsertImageFile(file);
              }
            }}
          >
            <div className="rf-editor-toolbar">
              <button
                type="button"
                className={`rf-icon-btn${editorState?.bold ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleBold().run()}
                title={t("compose.fmtBold")}
                aria-label={t("compose.fmtBold")}
              >
                <Bold size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editorState?.italic ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleItalic().run()}
                title={t("compose.fmtItalic")}
                aria-label={t("compose.fmtItalic")}
              >
                <Italic size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editorState?.underline ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleUnderline().run()}
                title={t("sig.fmtUnderline")}
                aria-label={t("sig.fmtUnderline")}
              >
                <UnderlineIcon size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editorState?.link || linkOpen ? " active" : ""}`}
                onClick={() => {
                  const href = (editor?.getAttributes("link").href as string | undefined) ?? "";
                  setLinkUrl(href);
                  setLinkOpen((v) => !v);
                }}
                title={t("compose.fmtLink")}
                aria-label={t("compose.fmtLink")}
              >
                <Link2 size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editorState?.bulletList ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleBulletList().run()}
                title={t("compose.fmtBulletList")}
                aria-label={t("compose.fmtBulletList")}
              >
                <List size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editorState?.orderedList ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleOrderedList().run()}
                title={t("compose.fmtOrderedList")}
                aria-label={t("compose.fmtOrderedList")}
              >
                <ListOrdered size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editorState?.code ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleCode().run()}
                title={t("sig.monoCodeTip")}
                aria-label={t("sig.monoCodeTip")}
              >
                <Code size={13} />
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={() => editor?.chain().focus().setHorizontalRule().run()}
                title={t("sig.hrTip")}
                aria-label={t("sig.hrTip")}
              >
                <Minus size={13} />
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={() => imgInputRef.current?.click()}
                title={t("sig.fmtImage")}
                aria-label={t("sig.fmtImage")}
              >
                <ImageIcon size={13} />
              </button>
              {linkOpen && (
                <div style={{ display: "inline-flex", alignItems: "center", gap: 4, marginLeft: 6 }}>
                  <input
                    className="rf-input"
                    style={{ height: 22, width: 180, fontSize: 11.5 }}
                    value={linkUrl}
                    onChange={(e) => setLinkUrl(e.target.value)}
                    placeholder={t("compose.fmtLinkPlaceholder")}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        const href = linkUrl.trim();
                        if (/^(?:https?:\/\/|mailto:)/i.test(href)) {
                          editor?.chain().focus().extendMarkRange("link").setLink({ href }).run();
                        } else if (!href) {
                          editor?.chain().focus().extendMarkRange("link").unsetLink().run();
                        }
                        setLinkOpen(false);
                      } else if (e.key === "Escape") {
                        setLinkOpen(false);
                      }
                    }}
                  />
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    style={{ height: 22, fontSize: 11 }}
                    onClick={() => {
                      const href = linkUrl.trim();
                      if (/^(?:https?:\/\/|mailto:)/i.test(href)) {
                        editor?.chain().focus().extendMarkRange("link").setLink({ href }).run();
                      } else if (!href) {
                        editor?.chain().focus().extendMarkRange("link").unsetLink().run();
                      }
                      setLinkOpen(false);
                    }}
                  >
                    {t("compose.fmtLinkApply")}
                  </button>
                </div>
              )}
            </div>
            <EditorContent editor={editor} className="rf-sig-tiptap" />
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

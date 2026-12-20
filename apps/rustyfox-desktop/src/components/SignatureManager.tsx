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
      setName("新签名");
      setAccountId("");
      setIsDefaultNew(false);
      setIsDefaultReply(false);
      editor?.commands.setContent("<p>祝好，<br/>你的名字</p>");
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
      toast.error("请填写签名名称");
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
      toast.success(`已保存签名「${saved.name}」`);
    } catch (err) {
      toast.error(`保存签名失败：${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleDuplicate = async (sig: Signature) => {
    try {
      const copy = await api.upsertSignature({
        id: null,
        name: `${sig.name} 副本`,
        account_id: sig.account_id,
        html_body: sig.html_body,
        text_body: sig.text_body,
        is_default_new: false,
        is_default_reply: false,
      });
      await onChanged();
      loadIntoForm(copy);
      toast.success(`已复制签名「${copy.name}」`);
    } catch (err) {
      toast.error(`复制签名失败：${String(err)}`);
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
      toast.success(kind === "new" ? "已更新新建邮件默认签名" : "已更新回复/转发默认签名");
    } catch (err) {
      toast.error(`更新默认签名失败：${String(err)}`);
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      {/* Per-account default signature matrix */}
      {sendableAccounts.length > 0 && (
        <div className="rf-setting-row vertical">
          <div className="rf-setting-info">
            <span className="rf-setting-title">按账户分配默认签名</span>
            <span className="rf-setting-desc">
              新建邮件与回复/转发可分别指定不同签名，发信时自动插入在正文底部与引用块上方（带规范分隔线）。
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
                    <label>新建邮件默认</label>
                    <select
                      className="rf-input"
                      value={defNew}
                      onChange={(e) => void handleAccountDefaultChange(acct.id, "new", e.target.value)}
                    >
                      <option value="">无 / 跟随全局默认</option>
                      {eligible.map((s) => (
                        <option key={s.id} value={s.id}>
                          {s.name}
                          {s.account_id === null ? "（全局）" : ""}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="rf-field">
                    <label>回复 / 转发默认</label>
                    <select
                      className="rf-input"
                      value={defReply}
                      onChange={(e) => void handleAccountDefaultChange(acct.id, "reply", e.target.value)}
                    >
                      <option value="">无 / 跟随全局默认</option>
                      {eligible.map((s) => (
                        <option key={s.id} value={s.id}>
                          {s.name}
                          {s.account_id === null ? "（全局）" : ""}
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
              签名模板（{signatures.length}）
            </span>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => loadIntoForm(null)}
            >
              <Plus size={12} />
              <span>新建</span>
            </button>
          </div>
          {signatures.length === 0 ? (
            <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "12px 4px" }}>
              暂无签名，点击上方「新建」创建第一套富文本签名。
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
                        title="复制签名"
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
                        title="删除签名"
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
                    <span className="rf-badge-tag">{acct ? acct.email : "全局通用"}</span>
                    {sig.is_default_new && <span className="rf-badge-tag">新邮件默认</span>}
                    {sig.is_default_reply && <span className="rf-badge-tag">回复默认</span>}
                  </div>
                </div>
              );
            })
          )}
        </div>

        <div className="rf-sig-editor-pane">
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
            <div className="rf-field">
              <label>签名名称</label>
              <input
                className="rf-input"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="例如：正式商务 / 英文简洁"
              />
            </div>
            <div className="rf-field">
              <label>适用账户范围</label>
              <select
                className="rf-input"
                value={accountId}
                onChange={(e) => setAccountId(e.target.value)}
              >
                <option value="">全局通用（全部账户可用）</option>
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
              <span>设为该范围「新建邮件」默认签名</span>
            </label>
            <label className="rf-toggle-row" style={{ gap: 6 }}>
              <input
                type="checkbox"
                checked={isDefaultReply}
                onChange={(e) => setIsDefaultReply(e.target.checked)}
              />
              <span>设为该范围「回复 / 转发」默认签名</span>
            </label>
          </div>

          <div className="rf-sig-editor-box">
            <div className="rf-editor-toolbar">
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("bold") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleBold().run()}
                title="加粗"
              >
                <Bold size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("italic") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleItalic().run()}
                title="斜体"
              >
                <Italic size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("bulletList") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleBulletList().run()}
                title="无序列表"
              >
                <List size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("orderedList") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleOrderedList().run()}
                title="有序列表"
              >
                <ListOrdered size={13} />
              </button>
              <button
                type="button"
                className={`rf-icon-btn${editor?.isActive("code") ? " active" : ""}`}
                onClick={() => editor?.chain().focus().toggleCode().run()}
                title="等宽代码"
              >
                <Code size={13} />
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                onClick={() => editor?.chain().focus().setHorizontalRule().run()}
                title="插入分割线"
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
              <span>{saving ? "保存中..." : selectedId ? "保存签名修改" : "创建签名"}</span>
            </button>
          </div>
        </div>
      </div>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="确认删除签名？"
        description={deleteTarget ? `将永久删除签名「${deleteTarget.name}」。` : ""}
        cancelLabel="取消"
        confirmLabel={deleting ? "删除中..." : "删除签名"}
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
              toast.success("已删除签名");
            })
            .catch((err) => toast.error(`删除签名失败：${String(err)}`))
            .finally(() => setDeleting(false));
        }}
      />
    </div>
  );
}

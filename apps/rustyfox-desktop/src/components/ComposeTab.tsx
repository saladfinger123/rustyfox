import { useRef, useState } from "react";
import { useEditor, EditorContent } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import {
  Bold,
  Code,
  Italic,
  List,
  ListOrdered,
  Quote,
  Redo2,
  Save,
  Send,
  Undo2,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import type { Account, ComposeData } from "../types";

interface ComposeTabProps {
  tabId: string;
  data: ComposeData;
  accounts: Account[];
  onChange: (updater: (prev: ComposeData) => ComposeData, nextTitle?: string) => void;
  onSent: (tabId: string) => void;
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function ComposeTab({ tabId, data, accounts, onChange, onSent }: ComposeTabProps) {
  const [sending, setSending] = useState(false);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  const initialContent =
    data.htmlBody || `<p>${escapeHtml(data.textBody).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;

  const editor = useEditor({
    extensions: [StarterKit],
    content: initialContent,
    onUpdate: ({ editor: ed }) => {
      const htmlBody = ed.getHTML();
      const textBody = ed.getText();
      onChangeRef.current((prev) => ({
        ...prev,
        htmlBody,
        textBody,
        dirty: true,
      }));
    },
  });

  const handleSaveDraft = async () => {
    if (!data.accountId) {
      toast.error("请先添加或选择有效的发件账户");
      return;
    }
    try {
      const saved = await api.saveDraft({
        id: data.draftId ?? null,
        account_id: data.accountId,
        to_addrs: data.to,
        cc_addrs: data.cc,
        subject: data.subject,
        html_body: data.htmlBody,
        text_body: data.textBody,
        in_reply_to: data.inReplyTo ?? null,
      });
      onChange((prev) => ({ ...prev, draftId: saved.id, dirty: false }));
      toast.success("草稿已保存至草稿箱");
    } catch (err) {
      toast.error(`保存草稿失败：${String(err)}`);
    }
  };

  const handleSend = async () => {
    if (!data.accountId) {
      toast.error("请先添加或选择有效的发件账户");
      return;
    }
    const toList = data.to
      .split(/[,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (toList.length === 0) {
      toast.error("请填写至少一个收件人");
      return;
    }
    const ccList = data.cc
      .split(/[,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);

    setSending(true);
    try {
      const res = await api.sendEmail({
        account_id: data.accountId,
        to: toList,
        cc: ccList,
        subject: data.subject || "(无主题)",
        text_body: data.textBody,
        html_body: data.htmlBody,
        in_reply_to: data.inReplyTo ?? null,
        draft_id: data.draftId ?? null,
      });
      toast.success(`邮件已发送（${res.mode} · ${res.eml_rel_path}）`);
      onSent(tabId);
    } catch (err) {
      toast.error(`发送失败：${String(err)}`);
    } finally {
      setSending(false);
    }
  };

  return (
    <div
      className="rf-compose-pane"
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
          e.preventDefault();
          void handleSend();
        } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
          e.preventDefault();
          void handleSaveDraft();
        }
      }}
    >
      <div className="rf-compose-bar">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <button type="button" className="rf-btn-primary" disabled={sending} onClick={() => void handleSend()}>
            <Send size={13} strokeWidth={1.75} />
            <span>{sending ? "发送中..." : "发送 (Ctrl+Enter)"}</span>
          </button>
          <button type="button" className="rf-btn-secondary" onClick={() => void handleSaveDraft()}>
            <Save size={13} strokeWidth={1.75} />
            <span>存草稿 (Ctrl+S)</span>
          </button>
          {data.dirty && (
            <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
              未保存改动
            </span>
          )}
        </div>
        <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
          RFC 5322 · SMTP TLS
        </span>
      </div>

      <div className="rf-compose-fields">
        <div className="rf-compose-row">
          <span className="rf-compose-label">发件账户</span>
          <select
            className="rf-compose-select"
            value={data.accountId}
            onChange={(e) => onChange((prev) => ({ ...prev, accountId: e.target.value, dirty: true }))}
          >
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.display_name} &lt;{a.email}&gt;{a.kind === "local_archive" ? " [本地归档]" : ""}
              </option>
            ))}
          </select>
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">收件人</span>
          <input
            className="rf-compose-input"
            value={data.to}
            onChange={(e) => onChange((prev) => ({ ...prev, to: e.target.value, dirty: true }))}
            placeholder="多个收件人用逗号分隔，例如 alice@qq.com, bob@163.com"
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">抄送</span>
          <input
            className="rf-compose-input"
            value={data.cc}
            onChange={(e) => onChange((prev) => ({ ...prev, cc: e.target.value, dirty: true }))}
            placeholder="可选"
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">主题</span>
          <input
            className="rf-compose-input"
            value={data.subject}
            onChange={(e) =>
              onChange(
                (prev) => ({ ...prev, subject: e.target.value, dirty: true }),
                e.target.value || "新邮件",
              )
            }
            placeholder="邮件主题"
          />
        </div>
      </div>

      <div className="rf-tiptap-toolbar">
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
          className={`rf-icon-btn${editor?.isActive("blockquote") ? " active" : ""}`}
          onClick={() => editor?.chain().focus().toggleBlockquote().run()}
          title="引用块"
        >
          <Quote size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editor?.isActive("code") ? " active" : ""}`}
          onClick={() => editor?.chain().focus().toggleCode().run()}
          title="行内代码"
        >
          <Code size={13} />
        </button>
        <button type="button" className="rf-icon-btn" onClick={() => editor?.chain().focus().undo().run()} title="撤销">
          <Undo2 size={13} />
        </button>
        <button type="button" className="rf-icon-btn" onClick={() => editor?.chain().focus().redo().run()} title="重做">
          <Redo2 size={13} />
        </button>
      </div>

      <div className="rf-tiptap-editor">
        <EditorContent editor={editor} />
      </div>
    </div>
  );
}

import { useCallback, useEffect, useRef, useState } from "react";
import { useEditor, EditorContent } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import {
  Bold,
  Code,
  Italic,
  List,
  ListOrdered,
  Paperclip,
  Quote,
  Redo2,
  Save,
  Send,
  Undo2,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import type { Account, ComposeAttachment, ComposeAutoSaveSecs, ComposeData } from "../types";
import { ConfirmDialog } from "./ConfirmDialog";

interface ComposeTabProps {
  tabId: string;
  data: ComposeData;
  accounts: Account[];
  confirmShortcutSend?: boolean;
  autoSaveSecs?: ComposeAutoSaveSecs;
  onChange: (updater: (prev: ComposeData) => ComposeData, nextTitle?: string) => void;
  onSent: (tabId: string) => void;
}

const MAX_ATTACHMENT_BYTES = 25 * 1024 * 1024;

function formatAttachSize(bytes?: number): string {
  if (!bytes || bytes <= 0) return "";
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function readFileAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const commaIdx = result.indexOf(",");
      resolve(commaIdx >= 0 ? result.slice(commaIdx + 1) : result);
    };
    reader.onerror = () => reject(reader.error ?? new Error("读取文件失败"));
    reader.readAsDataURL(file);
  });
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function ComposeTab({
  tabId,
  data,
  accounts,
  confirmShortcutSend = false,
  autoSaveSecs = 30,
  onChange,
  onSent,
}: ComposeTabProps) {
  const [sending, setSending] = useState(false);
  const [confirmSendOpen, setConfirmSendOpen] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [lastAutoSavedAt, setLastAutoSavedAt] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const editSeqRef = useRef(0);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  const sendableAccounts = accounts.filter((a) => a.kind === "imap");
  const canSendAccount = sendableAccounts.some((a) => a.id === data.accountId);

  const emitDirtyChange = useCallback(
    (updater: (prev: ComposeData) => ComposeData, nextTitle?: string) => {
      editSeqRef.current += 1;
      onChangeRef.current(updater, nextTitle);
    },
    [],
  );

  const initialContent =
    data.htmlBody || `<p>${escapeHtml(data.textBody).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;

  const editor = useEditor({
    extensions: [StarterKit],
    content: initialContent,
    onUpdate: ({ editor: ed }) => {
      const htmlBody = ed.getHTML();
      const textBody = ed.getText();
      emitDirtyChange((prev) => ({
        ...prev,
        htmlBody,
        textBody,
        dirty: true,
      }));
    },
  });

  const handleAttachFiles = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0) return;
    const added: ComposeAttachment[] = [];
    for (const file of Array.from(fileList)) {
      if (file.size > MAX_ATTACHMENT_BYTES) {
        toast.error(`附件「${file.name}」超过 25 MB 限制，已跳过`);
        continue;
      }
      try {
        const base64 = await readFileAsBase64(file);
        added.push({
          id: `att_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`,
          filename: file.name,
          content_type: file.type || "application/octet-stream",
          size_bytes: file.size,
          base64,
        });
      } catch (err) {
        toast.error(`读取附件「${file.name}」失败：${String(err)}`);
      }
    }
    if (added.length > 0) {
      emitDirtyChange((prev) => ({
        ...prev,
        attachments: [...prev.attachments, ...added],
        dirty: true,
      }));
    }
  };

  useEffect(() => {
    const hasContent =
      Boolean(data.to.trim()) ||
      Boolean(data.cc.trim()) ||
      Boolean(data.bcc.trim()) ||
      Boolean(data.subject.trim()) ||
      Boolean(data.textBody.trim());
    if (!data.dirty || !data.accountId || !canSendAccount || sending || !hasContent || autoSaveSecs === 0) {
      return;
    }
    const capturedSeq = editSeqRef.current;
    const timer = window.setTimeout(() => {
      void api
        .saveDraft({
          id: data.draftId ?? null,
          account_id: data.accountId,
          to_addrs: data.to,
          cc_addrs: data.cc,
          bcc_addrs: data.bcc,
          subject: data.subject,
          html_body: data.htmlBody,
          text_body: data.textBody,
          in_reply_to: data.inReplyTo ?? null,
        })
        .then((saved) => {
          const now = new Date();
          const pad = (n: number) => String(n).padStart(2, "0");
          setLastAutoSavedAt(`${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`);
          onChangeRef.current((prev) => ({
            ...prev,
            draftId: saved.id,
            dirty: editSeqRef.current === capturedSeq ? false : prev.dirty,
          }));
        })
        .catch(() => {
          // Keep dirty=true so manual save / close guard still protects content.
        });
    }, autoSaveSecs * 1000);
    return () => window.clearTimeout(timer);
  }, [
    data.dirty,
    data.accountId,
    data.draftId,
    data.to,
    data.cc,
    data.bcc,
    data.subject,
    data.htmlBody,
    data.textBody,
    data.inReplyTo,
    canSendAccount,
    sending,
    autoSaveSecs,
  ]);

  const handleSaveDraft = async () => {
    if (!data.accountId || !canSendAccount) {
      toast.error("请先添加或选择有效的 IMAP 发件账户");
      return;
    }
    const capturedSeq = editSeqRef.current;
    try {
      const saved = await api.saveDraft({
        id: data.draftId ?? null,
        account_id: data.accountId,
        to_addrs: data.to,
        cc_addrs: data.cc,
        bcc_addrs: data.bcc,
        subject: data.subject,
        html_body: data.htmlBody,
        text_body: data.textBody,
        in_reply_to: data.inReplyTo ?? null,
      });
      const now = new Date();
      const pad = (n: number) => String(n).padStart(2, "0");
      setLastAutoSavedAt(`${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`);
      onChange((prev) => ({
        ...prev,
        draftId: saved.id,
        dirty: editSeqRef.current === capturedSeq ? false : prev.dirty,
      }));
      toast.success("草稿已保存至草稿箱");
    } catch (err) {
      toast.error(`保存草稿失败：${String(err)}`);
    }
  };

  const handleSend = async () => {
    if (!data.accountId || !canSendAccount) {
      toast.error("请先添加或选择有效的 IMAP 发件账户");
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
    const bccList = data.bcc
      .split(/[,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);

    setSending(true);
    try {
      const res = await api.sendEmail({
        account_id: data.accountId,
        to: toList,
        cc: ccList,
        bcc: bccList,
        subject: data.subject || "(无主题)",
        text_body: data.textBody,
        html_body: data.htmlBody,
        in_reply_to: data.inReplyTo ?? null,
        references: data.references,
        attachments: data.attachments.map((att) => ({
          filename: att.filename,
          content_type: att.content_type,
          base64: att.base64,
          source_message_id: att.source_message_id,
          source_part_index: att.source_part_index,
        })),
        draft_id: data.draftId ?? null,
      });
      toast.success(res.mode === "demo" ? "演示模式：邮件已模拟发送" : "邮件已发送");
      if (res.warning) {
        toast.warning(res.warning);
      }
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
      style={dragOver ? { outline: "1px dashed var(--accent)", outlineOffset: -2 } : undefined}
      onDragOver={(e) => {
        e.preventDefault();
        if (!dragOver) setDragOver(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setDragOver(false);
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        setDragOver(false);
        void handleAttachFiles(e.dataTransfer.files);
      }}
      onKeyDown={(e) => {
        if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
          e.preventDefault();
          if (confirmShortcutSend && !sending && canSendAccount && data.to.trim().length > 0) {
            setConfirmSendOpen(true);
          } else {
            void handleSend();
          }
        } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
          e.preventDefault();
          void handleSaveDraft();
        }
      }}
    >
      <input
        ref={fileInputRef}
        type="file"
        multiple
        style={{ display: "none" }}
        onChange={(e) => {
          void handleAttachFiles(e.target.files);
          e.target.value = "";
        }}
      />
      <div className="rf-compose-bar">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <button
            type="button"
            className="rf-btn-primary"
            disabled={sending || sendableAccounts.length === 0 || !canSendAccount}
            onClick={() => void handleSend()}
          >
            <Send size={13} strokeWidth={1.75} />
            <span>{sending ? "发送中..." : "发送 (Ctrl+Enter)"}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={sendableAccounts.length === 0 || !canSendAccount}
            onClick={() => void handleSaveDraft()}
          >
            <Save size={13} strokeWidth={1.75} />
            <span>存草稿 (Ctrl+S)</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            onClick={() => fileInputRef.current?.click()}
          >
            <Paperclip size={13} strokeWidth={1.75} />
            <span>添加附件</span>
          </button>
          {data.dirty ? (
            <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
              未保存改动
            </span>
          ) : (
            lastAutoSavedAt && (
              <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                已自动保存 {lastAutoSavedAt}
              </span>
            )
          )}
        </div>
        <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
          加密传输 · 已就绪
        </span>
      </div>

      <div className="rf-compose-fields">
        <div className="rf-compose-row">
          <span className="rf-compose-label">发件账户</span>
          <select
            className="rf-compose-select"
            value={canSendAccount ? data.accountId : ""}
            onChange={(e) => emitDirtyChange((prev) => ({ ...prev, accountId: e.target.value, dirty: true }))}
          >
            {sendableAccounts.length === 0 ? (
              <option value="" disabled>
                暂无可发信的 IMAP 账户
              </option>
            ) : (
              sendableAccounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.display_name} &lt;{a.email}&gt;
                </option>
              ))
            )}
          </select>
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">收件人</span>
          <input
            className="rf-compose-input"
            value={data.to}
            onChange={(e) => emitDirtyChange((prev) => ({ ...prev, to: e.target.value, dirty: true }))}
            placeholder="多个收件人用逗号分隔，例如 alice@qq.com, bob@163.com"
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">抄送</span>
          <input
            className="rf-compose-input"
            value={data.cc}
            onChange={(e) => emitDirtyChange((prev) => ({ ...prev, cc: e.target.value, dirty: true }))}
            placeholder="可选"
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">密送</span>
          <input
            className="rf-compose-input"
            value={data.bcc}
            onChange={(e) => emitDirtyChange((prev) => ({ ...prev, bcc: e.target.value, dirty: true }))}
            placeholder="可选（Bcc）"
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">主题</span>
          <input
            className="rf-compose-input"
            value={data.subject}
            onChange={(e) =>
              emitDirtyChange(
                (prev) => ({ ...prev, subject: e.target.value, dirty: true }),
                e.target.value || "新邮件",
              )
            }
            placeholder="邮件主题"
          />
        </div>
      </div>

      {data.attachments.length > 0 && (
        <div className="rf-attachments" style={{ padding: "8px 16px", borderBottom: "1px solid var(--border)" }}>
          {data.attachments.map((att) => (
            <span key={att.id} className="rf-attach-chip" style={{ cursor: "default" }}>
              <Paperclip size={12} strokeWidth={1.7} />
              <span>{att.filename}</span>
              {att.size_bytes !== undefined && att.size_bytes > 0 && (
                <span className="tabular" style={{ color: "var(--ink-tertiary)" }}>
                  {formatAttachSize(att.size_bytes)}
                </span>
              )}
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 18, height: 18 }}
                title="移除附件"
                onClick={() =>
                  emitDirtyChange((prev) => ({
                    ...prev,
                    attachments: prev.attachments.filter((x) => x.id !== att.id),
                    dirty: true,
                  }))
                }
              >
                <X size={11} />
              </button>
            </span>
          ))}
        </div>
      )}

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

      <ConfirmDialog
        open={confirmSendOpen}
        title="确认发送此邮件？"
        description={`将发送至 ${data.to.trim() || "(未填收件人)"} · 主题「${data.subject.trim() || "(无主题)"}」`}
        cancelLabel="继续编辑"
        confirmLabel="立即发送"
        onCancel={() => setConfirmSendOpen(false)}
        onConfirm={() => {
          setConfirmSendOpen(false);
          void handleSend();
        }}
      />
    </div>
  );
}

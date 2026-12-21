import { useCallback, useEffect, useRef, useState } from "react";
import { Node as TiptapNode, mergeAttributes } from "@tiptap/core";
import { useEditor, EditorContent } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import {
  Bold,
  Code,
  Image as ImageIcon,
  Italic,
  List,
  ListOrdered,
  Paperclip,
  PenLine,
  Quote,
  Redo2,
  Save,
  Send,
  Undo2,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type {
  Account,
  ComposeAttachment,
  ComposeAutoSaveSecs,
  ComposeData,
  Signature,
  UndoSendSecs,
} from "../types";
import {
  applySignatureToHtml,
  prepareHtmlForCidSend,
  resolveDefaultSignature,
} from "../utils/signatures";
import { ConfirmDialog } from "./ConfirmDialog";
import { RecipientInput, type RecipientInputHandle } from "./RecipientInput";
import { formatSize, parseEmailList } from "../utils/mail";

interface ComposeTabProps {
  tabId: string;
  data: ComposeData;
  accounts: Account[];
  signatures: Signature[];
  confirmShortcutSend?: boolean;
  autoSaveSecs?: ComposeAutoSaveSecs;
  undoSendSecs?: UndoSendSecs;
  onChange: (updater: (prev: ComposeData) => ComposeData, nextTitle?: string) => void;
  onSent: (tabId: string) => void;
}

const MAX_ATTACHMENT_BYTES = 25 * 1024 * 1024;

const InlineImage = TiptapNode.create({
  name: "inlineImage",
  inline: true,
  group: "inline",
  draggable: true,
  addAttributes() {
    return {
      src: { default: null },
      alt: { default: "" },
      "data-cid": { default: null },
    };
  },
  parseHTML() {
    return [{ tag: "img[src]" }];
  },
  renderHTML({ HTMLAttributes }) {
    return ["img", mergeAttributes(HTMLAttributes, { class: "rf-inline-img" })];
  },
});

const SignatureBlock = TiptapNode.create({
  name: "signatureBlock",
  group: "block",
  content: "block+",
  defining: true,
  addAttributes() {
    return {
      "data-rf-signature": { default: "1" },
      "data-rf-sig-id": { default: "" },
    };
  },
  parseHTML() {
    return [{ tag: 'div[data-rf-signature="1"]' }];
  },
  renderHTML({ HTMLAttributes }) {
    return ["div", mergeAttributes(HTMLAttributes, { class: "rf-sig-block" }), 0];
  },
});

function formatAttachSize(bytes?: number): string {
  if (!bytes || bytes <= 0) return "";
  return formatSize(bytes);
}

function readFileAsBase64(file: File, readErrMsg = "Failed to read file"): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const commaIdx = result.indexOf(",");
      resolve(commaIdx >= 0 ? result.slice(commaIdx + 1) : result);
    };
    reader.onerror = () => reject(reader.error ?? new Error(readErrMsg));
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

function toDraftAttachmentPayload(attachments: ComposeAttachment[]) {
  return attachments.map((att) => ({
    id: att.id,
    filename: att.filename,
    content_type: att.content_type,
    base64: att.draft_attachment_id ? undefined : att.base64,
    source_message_id: att.source_message_id,
    source_part_index: att.source_part_index,
    draft_attachment_id: att.draft_attachment_id,
    content_id: att.content_id,
    is_inline: att.is_inline,
  }));
}

export function ComposeTab({
  tabId,
  data,
  accounts,
  signatures,
  confirmShortcutSend = false,
  autoSaveSecs = 30,
  undoSendSecs = 5,
  onChange,
  onSent,
}: ComposeTabProps) {
  const { t } = useI18n();
  const [sending, setSending] = useState(false);
  const [undoCountdown, setUndoCountdown] = useState<number | null>(null);
  const [confirmSendOpen, setConfirmSendOpen] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [lastAutoSavedAt, setLastAutoSavedAt] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const toInputRef = useRef<RecipientInputHandle | null>(null);
  const ccInputRef = useRef<RecipientInputHandle | null>(null);
  const bccInputRef = useRef<RecipientInputHandle | null>(null);
  const editSeqRef = useRef(0);
  const undoTimerRef = useRef<number | null>(null);
  const undoIntervalRef = useRef<number | null>(null);
  const undoToastIdRef = useRef<string | number | null>(null);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const dataRef = useRef(data);
  dataRef.current = data;

  const sendableAccounts = accounts.filter((a) => a.kind === "imap");
  const canSendAccount = sendableAccounts.some((a) => a.id === data.accountId);
  const availableSignatures = signatures.filter(
    (s) => s.account_id === null || s.account_id === data.accountId,
  );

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
    extensions: [StarterKit, InlineImage, SignatureBlock],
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

  const clearUndoTimers = useCallback(() => {
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    if (undoIntervalRef.current !== null) {
      window.clearInterval(undoIntervalRef.current);
      undoIntervalRef.current = null;
    }
    if (undoToastIdRef.current !== null) {
      toast.dismiss(undoToastIdRef.current);
      undoToastIdRef.current = null;
    }
    setUndoCountdown(null);
  }, []);

  useEffect(() => {
    return () => {
      clearUndoTimers();
    };
  }, [clearUndoTimers]);

  const handleAttachFiles = async (fileList: FileList | File[] | null) => {
    if (!fileList) return;
    const files = Array.isArray(fileList) ? fileList : Array.from(fileList);
    if (files.length === 0) return;
    const added: ComposeAttachment[] = [];
    for (const file of files) {
      if (file.size > MAX_ATTACHMENT_BYTES) {
        toast.error(t("compose.attachTooLarge", { name: file.name }));
        continue;
      }
      try {
        const base64 = await readFileAsBase64(file, t("compose.readFileFailed"));
        added.push({
          id: `att_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`,
          filename: file.name || "attachment.bin",
          content_type: file.type || "application/octet-stream",
          size_bytes: file.size,
          base64,
          is_inline: false,
        });
      } catch (err) {
        toast.error(t("compose.readAttachFailed", { name: file.name, err: String(err) }));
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

  const handlePasteInlineImage = async (file: File) => {
    if (file.size > MAX_ATTACHMENT_BYTES) {
      toast.error(t("compose.imageTooLarge"));
      return;
    }
    try {
      const mime = file.type || "image/png";
      const ext = mime.split("/")[1]?.replace(/[^a-z0-9]/gi, "") || "png";
      const filename = file.name && file.name !== "image.png" ? file.name : `paste_${Date.now()}.${ext}`;
      const base64 = await readFileAsBase64(file, t("compose.readFileFailed"));
      const cid = `inline_${Date.now()}_${Math.random().toString(36).slice(2, 8)}@rustyfox.local`;
      const dataUri = `data:${mime};base64,${base64}`;
      const newAtt: ComposeAttachment = {
        id: `att_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`,
        filename,
        content_type: mime,
        size_bytes: file.size,
        base64,
        content_id: cid,
        is_inline: true,
        data_uri: dataUri,
      };
      emitDirtyChange((prev) => ({
        ...prev,
        attachments: [...prev.attachments, newAtt],
        dirty: true,
      }));
      editor
        ?.chain()
        .focus()
        .insertContent({
          type: "inlineImage",
          attrs: { src: dataUri, alt: filename, "data-cid": cid },
        })
        .run();
      toast.success(t("compose.imagePasted", { name: filename }));
    } catch (err) {
      toast.error(t("compose.pasteImageFailed", { err: String(err) }));
    }
  };

  const handleApplySignature = useCallback(
    (sigId: string | null) => {
      if (!editor) return;
      const sig = sigId ? signatures.find((s) => s.id === sigId) ?? null : null;
      const nextHtml = applySignatureToHtml(editor.getHTML(), sig);
      editor.commands.setContent(nextHtml, { emitUpdate: false });
      const nextText = editor.getText();
      emitDirtyChange((prev) => ({
        ...prev,
        signatureId: sig?.id ?? null,
        htmlBody: editor.getHTML(),
        textBody: nextText,
        dirty: true,
      }));
    },
    [editor, signatures, emitDirtyChange],
  );

  const handleSwitchAccount = (nextAccountId: string) => {
    const defSig = resolveDefaultSignature(signatures, nextAccountId, data.composeKind ?? "new");
    if (editor) {
      const nextHtml = applySignatureToHtml(editor.getHTML(), defSig);
      editor.commands.setContent(nextHtml, { emitUpdate: false });
      const nextText = editor.getText();
      emitDirtyChange((prev) => ({
        ...prev,
        accountId: nextAccountId,
        signatureId: defSig?.id ?? null,
        htmlBody: editor.getHTML(),
        textBody: nextText,
        dirty: true,
      }));
    } else {
      emitDirtyChange((prev) => ({
        ...prev,
        accountId: nextAccountId,
        signatureId: defSig?.id ?? null,
        dirty: true,
      }));
    }
  };

  const syncStagedAttachments = useCallback(async (draftId: string) => {
    try {
      const persisted = await api.listDraftAttachments(draftId);
      if (persisted.length === 0) return;
      onChangeRef.current((prev) => {
        if (prev.draftId !== draftId) return prev;
        const byId = new Map(persisted.map((p) => [p.id, p]));
        return {
          ...prev,
          attachments: prev.attachments.map((att) => {
            const matched = byId.get(att.draft_attachment_id ?? att.id);
            if (!matched) return att;
            return {
              ...att,
              id: matched.id,
              draft_attachment_id: matched.id,
              size_bytes: matched.size_bytes,
              data_uri: att.data_uri ?? matched.data_uri ?? undefined,
            };
          }),
        };
      });
    } catch {
      // ignore sync error
    }
  }, []);

  useEffect(() => {
    const hasContent =
      Boolean(data.to.trim()) ||
      Boolean(data.cc.trim()) ||
      Boolean(data.bcc.trim()) ||
      Boolean(data.subject.trim()) ||
      Boolean(data.textBody.trim()) ||
      data.attachments.length > 0;
    if (
      autoSaveSecs <= 0 ||
      !data.dirty ||
      !data.accountId ||
      !canSendAccount ||
      sending ||
      undoCountdown !== null ||
      !hasContent
    ) {
      return;
    }
    const capturedSeq = editSeqRef.current;
    const timer = window.setTimeout(() => {
      const snap = dataRef.current;
      const htmlToSave = prepareHtmlForCidSend(snap.htmlBody, snap.attachments);
      void api
        .saveDraft({
          id: snap.draftId ?? null,
          account_id: snap.accountId,
          to_addrs: snap.to,
          cc_addrs: snap.cc,
          bcc_addrs: snap.bcc,
          subject: snap.subject,
          html_body: htmlToSave,
          text_body: snap.textBody,
          in_reply_to: snap.inReplyTo ?? null,
          attachments: toDraftAttachmentPayload(snap.attachments),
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
          if (snap.attachments.length > 0) {
            void syncStagedAttachments(saved.id);
          }
        })
        .catch(() => {
          // Keep dirty=true so manual save / close guard still protects content.
        });
    }, autoSaveSecs * 1000);
    return () => window.clearTimeout(timer);
  }, [
    autoSaveSecs,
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
    data.attachments.length,
    canSendAccount,
    sending,
    undoCountdown,
    syncStagedAttachments,
  ]);

  const handleSaveDraft = async () => {
    if (!data.accountId || !canSendAccount) {
      toast.error(t("compose.noValidImap"));
      return;
    }
    const capturedSeq = editSeqRef.current;
    try {
      const htmlToSave = prepareHtmlForCidSend(data.htmlBody, data.attachments);
      const saved = await api.saveDraft({
        id: data.draftId ?? null,
        account_id: data.accountId,
        to_addrs: data.to,
        cc_addrs: data.cc,
        bcc_addrs: data.bcc,
        subject: data.subject,
        html_body: htmlToSave,
        text_body: data.textBody,
        in_reply_to: data.inReplyTo ?? null,
        attachments: toDraftAttachmentPayload(data.attachments),
      });
      const now = new Date();
      const pad = (n: number) => String(n).padStart(2, "0");
      setLastAutoSavedAt(`${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`);
      onChange((prev) => ({
        ...prev,
        draftId: saved.id,
        dirty: editSeqRef.current === capturedSeq ? false : prev.dirty,
      }));
      if (data.attachments.length > 0) {
        await syncStagedAttachments(saved.id);
      }
      toast.success(t("compose.draftSaved"));
    } catch (err) {
      toast.error(t("compose.saveDraftFailed", { err: String(err) }));
    }
  };

  const flushPendingRecipients = useCallback(() => {
    const nextTo = toInputRef.current ? toInputRef.current.flush() : dataRef.current.to;
    const nextCc = ccInputRef.current ? ccInputRef.current.flush() : dataRef.current.cc;
    const nextBcc = bccInputRef.current ? bccInputRef.current.flush() : dataRef.current.bcc;
    if (
      nextTo !== dataRef.current.to ||
      nextCc !== dataRef.current.cc ||
      nextBcc !== dataRef.current.bcc
    ) {
      dataRef.current = { ...dataRef.current, to: nextTo, cc: nextCc, bcc: nextBcc };
    }
    return dataRef.current;
  }, []);

  const executeSendNow = useCallback(async () => {
    clearUndoTimers();
    const snap = flushPendingRecipients();
    if (!snap.accountId || !sendableAccounts.some((a) => a.id === snap.accountId)) {
      toast.error(t("compose.noValidImap"));
      return;
    }
    const toList = parseEmailList(snap.to);
    if (toList.length === 0) {
      toast.error(t("compose.needRecipient"));
      return;
    }
    const ccList = parseEmailList(snap.cc);
    const bccList = parseEmailList(snap.bcc);

    setSending(true);
    try {
      const htmlForSend = prepareHtmlForCidSend(snap.htmlBody, snap.attachments);
      const res = await api.sendEmail({
        account_id: snap.accountId,
        to: toList,
        cc: ccList,
        bcc: bccList,
        subject: snap.subject || t("common.noSubject"),
        text_body: snap.textBody,
        html_body: htmlForSend,
        in_reply_to: snap.inReplyTo ?? null,
        references: snap.references,
        attachments: snap.attachments.map((att) => ({
          filename: att.filename,
          content_type: att.content_type,
          base64: att.draft_attachment_id ? undefined : att.base64,
          source_message_id: att.source_message_id,
          source_part_index: att.source_part_index,
          draft_attachment_id: att.draft_attachment_id,
          content_id: att.content_id,
          is_inline: att.is_inline,
        })),
        draft_id: snap.draftId ?? null,
      });
      toast.success(
        res.mode === "demo" || res.mode === "demo-local" ? t("compose.demoSent") : t("compose.sent"),
      );
      if (res.warning) {
        toast.warning(res.warning);
      }
      onSent(tabId);
    } catch (err) {
      toast.error(t("compose.sendFailed", { err: String(err) }));
    } finally {
      setSending(false);
    }
  }, [clearUndoTimers, flushPendingRecipients, onSent, sendableAccounts, tabId, t]);

  const handleSend = () => {
    if (sending || undoCountdown !== null) return;
    const snap = flushPendingRecipients();
    if (!snap.accountId || !canSendAccount) {
      toast.error(t("compose.noValidImap"));
      return;
    }
    const toList = parseEmailList(snap.to);
    if (toList.length === 0) {
      toast.error(t("compose.needRecipient"));
      return;
    }
    if (undoSendSecs <= 0) {
      void executeSendNow();
      return;
    }
    setUndoCountdown(undoSendSecs);
    let remaining = undoSendSecs;
    undoIntervalRef.current = window.setInterval(() => {
      remaining -= 1;
      if (remaining > 0) {
        setUndoCountdown(remaining);
      }
    }, 1000);
    undoTimerRef.current = window.setTimeout(() => {
      void executeSendNow();
    }, undoSendSecs * 1000);
    undoToastIdRef.current = toast(
      t("compose.undoScheduled", { secs: undoSendSecs, subject: data.subject || t("common.noSubject") }),
      {
        duration: undoSendSecs * 1000 + 400,
        action: {
          label: t("compose.undoSend"),
          onClick: () => {
            clearUndoTimers();
            toast.info(t("compose.sendCancelled"));
          },
        },
      },
    );
  };

  const regularAttachments = data.attachments.filter((a) => !a.is_inline);
  const inlineAttachments = data.attachments.filter((a) => a.is_inline);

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
          const snap = flushPendingRecipients();
          if (confirmShortcutSend && !sending && undoCountdown === null && canSendAccount && parseEmailList(snap.to).length > 0) {
            setConfirmSendOpen(true);
          } else {
            handleSend();
          }
        } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
          e.preventDefault();
          void handleSaveDraft();
        } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "a") {
          e.preventDefault();
          fileInputRef.current?.click();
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
        <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
          {undoCountdown !== null ? (
            <>
              <button
                type="button"
                className="rf-btn-danger"
                onClick={() => {
                  clearUndoTimers();
                  toast.info(t("compose.sendCancelled"));
                }}
              >
                {t("compose.undoCountdown", { secs: undoCountdown })}
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                onClick={() => void executeSendNow()}
              >
                {t("reading.sendNow")}
              </button>
            </>
          ) : (
            <button
              type="button"
              className="rf-btn-primary"
              disabled={sending || sendableAccounts.length === 0 || !canSendAccount}
              onClick={handleSend}
            >
              <Send size={13} strokeWidth={1.75} />
              <span>{sending ? t("reading.sending") : t("compose.sendWithShortcut")}</span>
            </button>
          )}
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={sendableAccounts.length === 0 || !canSendAccount || undoCountdown !== null}
            onClick={() => void handleSaveDraft()}
          >
            <Save size={13} strokeWidth={1.75} />
            <span>{t("compose.saveDraftWithShortcut")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={undoCountdown !== null}
            onClick={() => fileInputRef.current?.click()}
            title={t("compose.addAttachTip")}
          >
            <Paperclip size={13} strokeWidth={1.75} />
            <span>{t("compose.addAttach")}</span>
          </button>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
            <PenLine size={12} style={{ color: "var(--ink-tertiary)" }} />
            <select
              className="rf-input"
              aria-label={t("compose.selectSigAria")}
              disabled={undoCountdown !== null}
              style={{ height: 28, fontSize: 12, padding: "0 8px", minWidth: 120 }}
              value={data.signatureId ?? ""}
              onChange={(e) => handleApplySignature(e.target.value || null)}
            >
              <option value="">{t("compose.noSig")}</option>
              {availableSignatures.map((s) => (
                <option key={s.id} value={s.id}>
                  {t("compose.sigOption", { name: s.name })}
                </option>
              ))}
            </select>
          </div>
          {data.dirty ? (
            <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
              {t("titlebar.dirtyLabel")}
            </span>
          ) : (
            lastAutoSavedAt && (
              <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                {t("compose.autoSavedAt", { time: lastAutoSavedAt })}
              </span>
            )
          )}
        </div>
        <span className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
          {t("compose.pasteDropHint")}
        </span>
      </div>

      <div className="rf-compose-fields">
        <div className="rf-compose-row">
          <span className="rf-compose-label">{t("compose.fromAccount")}</span>
          <select
            className="rf-compose-select"
            disabled={undoCountdown !== null}
            value={canSendAccount ? data.accountId : ""}
            onChange={(e) => handleSwitchAccount(e.target.value)}
          >
            {sendableAccounts.length === 0 ? (
              <option value="" disabled>
                {t("compose.noSendableAccount")}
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
          <span className="rf-compose-label">{t("compose.toLabel")}</span>
          <RecipientInput
            ref={toInputRef}
            ariaLabel={t("compose.toLabel")}
            value={data.to}
            placeholder={t("compose.toPlaceholder")}
            onChange={(next) => emitDirtyChange((prev) => ({ ...prev, to: next, dirty: true }))}
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">{t("compose.ccLabel")}</span>
          <RecipientInput
            ref={ccInputRef}
            ariaLabel={t("compose.ccLabel")}
            value={data.cc}
            placeholder={t("compose.ccPlaceholder")}
            onChange={(next) => emitDirtyChange((prev) => ({ ...prev, cc: next, dirty: true }))}
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">{t("compose.bccLabel")}</span>
          <RecipientInput
            ref={bccInputRef}
            ariaLabel={t("compose.bccLabel")}
            value={data.bcc}
            placeholder={t("compose.bccPlaceholder")}
            onChange={(next) => emitDirtyChange((prev) => ({ ...prev, bcc: next, dirty: true }))}
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">{t("compose.subjectLabel")}</span>
          <input
            className="rf-compose-input"
            disabled={undoCountdown !== null}
            value={data.subject}
            onChange={(e) =>
              emitDirtyChange(
                (prev) => ({ ...prev, subject: e.target.value, dirty: true }),
                e.target.value || t("tab.newCompose"),
              )
            }
            placeholder={t("compose.subjectPlaceholder")}
          />
        </div>
      </div>

      {(regularAttachments.length > 0 || inlineAttachments.length > 0) && (
        <div className="rf-attachments" style={{ padding: "8px 16px", borderBottom: "1px solid var(--border)" }}>
          {regularAttachments.map((att) => (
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
                title={t("compose.removeAttachTip")}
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
          {inlineAttachments.map((att) => (
            <span key={att.id} className="rf-attach-chip" style={{ cursor: "default" }} title={t("compose.inlineChipTip")}>
              <ImageIcon size={12} strokeWidth={1.7} />
              <span>{t("compose.inlinePrefix", { name: att.filename })}</span>
              {att.size_bytes !== undefined && att.size_bytes > 0 && (
                <span className="tabular" style={{ color: "var(--ink-tertiary)" }}>
                  {formatAttachSize(att.size_bytes)}
                </span>
              )}
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 18, height: 18 }}
                title={t("compose.removeInlineTip")}
                onClick={() => {
                  if (editor && att.content_id) {
                    const doc = new DOMParser().parseFromString(editor.getHTML(), "text/html");
                    doc.querySelectorAll(`img[data-cid="${att.content_id}"]`).forEach((el) => el.remove());
                    editor.commands.setContent(doc.body.innerHTML, { emitUpdate: false });
                  }
                  emitDirtyChange((prev) => ({
                    ...prev,
                    htmlBody: editor?.getHTML() ?? prev.htmlBody,
                    textBody: editor?.getText() ?? prev.textBody,
                    attachments: prev.attachments.filter((x) => x.id !== att.id),
                    dirty: true,
                  }));
                }}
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
          className={`rf-icon-btn${editor?.isActive("blockquote") ? " active" : ""}`}
          onClick={() => editor?.chain().focus().toggleBlockquote().run()}
          title={t("compose.fmtQuote")}
        >
          <Quote size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editor?.isActive("code") ? " active" : ""}`}
          onClick={() => editor?.chain().focus().toggleCode().run()}
          title={t("compose.fmtCode")}
        >
          <Code size={13} />
        </button>
        <button type="button" className="rf-icon-btn" onClick={() => editor?.chain().focus().undo().run()} title={t("compose.fmtUndo")}>
          <Undo2 size={13} />
        </button>
        <button type="button" className="rf-icon-btn" onClick={() => editor?.chain().focus().redo().run()} title={t("compose.fmtRedo")}>
          <Redo2 size={13} />
        </button>
      </div>

      <div
        className="rf-tiptap-editor"
        onPaste={(e) => {
          const items = Array.from(e.clipboardData?.items ?? []);
          const imageFiles: File[] = [];
          const otherFiles: File[] = [];
          for (const item of items) {
            if (item.kind !== "file") continue;
            const file = item.getAsFile();
            if (!file) continue;
            if (file.type.startsWith("image/")) {
              imageFiles.push(file);
            } else {
              otherFiles.push(file);
            }
          }
          if (imageFiles.length > 0 || otherFiles.length > 0) {
            e.preventDefault();
            for (const img of imageFiles) {
              void handlePasteInlineImage(img);
            }
            if (otherFiles.length > 0) {
              void handleAttachFiles(otherFiles);
            }
          }
        }}
      >
        <EditorContent editor={editor} />
      </div>

      <ConfirmDialog
        open={confirmSendOpen}
        title={t("compose.confirmSendTitle")}
        description={t("compose.confirmSendDesc", {
          to: data.to.trim() || t("list.noRecipients"),
          subject: data.subject.trim() || t("common.noSubject"),
        })}
        cancelLabel={t("compose.keepEditing")}
        confirmLabel={
          undoSendSecs > 0
            ? t("compose.sendWithUndo", { secs: undoSendSecs })
            : t("reading.sendNow")
        }
        onCancel={() => setConfirmSendOpen(false)}
        onConfirm={() => {
          setConfirmSendOpen(false);
          handleSend();
        }}
      />
    </div>
  );
}

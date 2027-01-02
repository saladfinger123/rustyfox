import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Node as TiptapNode, mergeAttributes, type Editor } from "@tiptap/core";
import {
  EditorContent,
  NodeViewWrapper,
  ReactNodeViewRenderer,
  useEditor,
  useEditorState,
  type NodeViewProps,
} from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import DOMPurify from "dompurify";
import {
  AlertCircle,
  Bell,
  Bold,
  CalendarClock,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Code,
  Heading2,
  Image as ImageIcon,
  Italic,
  Link2,
  List,
  ListOrdered,
  Minus,
  Paperclip,
  PenLine,
  Quote,
  Redo2,
  RemoveFormatting,
  Save,
  Send,
  Strikethrough,
  Trash2,
  Underline as UnderlineIcon,
  Undo2,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n, type TranslateFn } from "../i18n";
import { UndoCountdownRing } from "../motion/microInteractions";
import {
  FoldedEnvelopeIcon,
  animateEnvelopeUnfold,
  launchSendEnvelopeFlight,
} from "../motion/signatureMotion";
import type {
  Account,
  ComposeAttachment,
  ComposeAutoSaveSecs,
  ComposeData,
  OutboxSendEvent,
  OutgoingWarning,
  Signature,
  UndoSendSecs,
} from "../types";
import {
  buildSignatureBlockTextFromAttrs,
  buildSignatureIframeSrcDoc,
  countMissingSignatureImages,
  countMissingSignatureImagesInComposeHtml,
  encodeSignatureAttrHtml,
  extractSignatureAttrsFromElement,
  isQuoteDividerText,
  prepareComposeHtmlAndAttachments,
  resolveEffectiveSignature,
  signatureToBlockAttrs,
  type SignatureBlockAttrs,
} from "../utils/signatures";
import { ConfirmDialog } from "./ConfirmDialog";
import { ScheduleTimeModal } from "./ScheduleTimeModal";
import {
  FOLLOWUP_PRESETS,
  buildScheduledSendPresets,
  formatLocalDateTimeWithWeekday,
} from "../utils/scheduleTime";

function readComposePreviewParam(key: string): string | null {
  if (typeof window === "undefined") return null;
  try {
    return new URLSearchParams(window.location.search).get(key);
  } catch {
    return null;
  }
}
import { RichSignatureEditor } from "./RichSignatureEditor";
import { adaptHtmlForDarkPaper, stripTrackingPixelsFromHtml } from "../utils/emailHtml";
import { RecipientInput, isValidRecipientEntry, type RecipientInputHandle } from "./RecipientInput";
import {
  detectMissingAttachmentHint,
  formatOutgoingWarning,
  formatSize,
  parseEmailList,
} from "../utils/mail";

interface ComposeTabProps {
  tabId: string;
  isActive?: boolean;
  data: ComposeData;
  accounts: Account[];
  signatures: Signature[];
  legacySignatures?: Record<string, string>;
  confirmShortcutSend?: boolean;
  autoSaveSecs?: ComposeAutoSaveSecs;
  undoSendSecs?: UndoSendSecs;
  blockTrackingPixels?: boolean;
  onChange: (updater: (prev: ComposeData) => ComposeData, nextTitle?: string) => void;
  onSent: (tabId: string) => void;
  onScheduled?: (tabId: string, sendAtTs: number) => void;
  onMailto?: (
    to: string,
    subject?: string,
    extra?: { cc?: string; bcc?: string; body?: string },
  ) => void;
  registerFlushSend?: (tabId: string, fn: (() => Promise<void>) | null) => void;
}

const MAX_ATTACHMENT_BYTES = 25 * 1024 * 1024;
const OUTBOX_UNKNOWN_PREFIX = "[OUTBOX_UNKNOWN]";

function parseOutboxError(raw: string): { isUnknown: boolean; message: string } {
  const trimmed = raw.trim();
  if (trimmed.startsWith(OUTBOX_UNKNOWN_PREFIX)) {
    return {
      isUnknown: true,
      message: trimmed.slice(OUTBOX_UNKNOWN_PREFIX.length).trim() || trimmed,
    };
  }
  return { isUnknown: false, message: trimmed };
}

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

interface SignatureBlockStorage {
  getSignatureLabel?: (sigId: string, customized: boolean) => string;
  onEditForThisEmail?: (attrs: SignatureBlockAttrs) => void;
}

function bindSandboxedPreviewLinkInterceptor(
  iframe: HTMLIFrameElement | null,
  t: TranslateFn,
  onMailto?: (
    to: string,
    subject?: string,
    extra?: { cc?: string; bcc?: string; body?: string },
  ) => void,
): (() => void) | null {
  const doc = iframe?.contentDocument;
  if (!doc) return null;

  doc.querySelectorAll("a[href], area[href]").forEach((el) => {
    const h = (el.getAttribute("href") ?? "").trim();
    if (h && !el.getAttribute("title") && !h.startsWith("#")) {
      el.setAttribute("title", h);
    }
  });

  const handleAnchorEvent = (evt: MouseEvent) => {
    if (evt.type === "auxclick" && evt.button === 2) return;
    const target = evt.target as HTMLElement | null;
    const anchor = target?.closest("a, area") as HTMLAnchorElement | HTMLAreaElement | null;
    if (!anchor) return;
    const href = (anchor.getAttribute("href") ?? anchor.href ?? "").trim();
    if (!href) return;
    evt.preventDefault();
    evt.stopPropagation();

    if (href.startsWith("#")) {
      let targetId = href.slice(1);
      try {
        targetId = decodeURIComponent(targetId);
      } catch {
        // Ignore malformed percent-encoding in fragment.
      }
      if (!targetId) {
        doc.documentElement?.scrollTo({ top: 0, behavior: "smooth" });
        return;
      }
      const byId =
        doc.getElementById(targetId) ?? doc.querySelector(`[name="${CSS.escape(targetId)}"]`);
      if (byId) {
        byId.scrollIntoView({ behavior: "smooth", block: "start" });
      }
      return;
    }

    if (href.toLowerCase().startsWith("mailto:")) {
      if (!onMailto) return;
      try {
        const parsed = new URL(href);
        const cleanTo = decodeURIComponent(parsed.pathname).replace(/[\x00-\x1f\x7f]/g, "");
        const rawSubject = parsed.searchParams.get("subject");
        const cleanSubject = rawSubject ? rawSubject.replace(/[\x00-\x1f\x7f]/g, "") : undefined;
        const rawCc = parsed.searchParams.get("cc");
        const rawBcc = parsed.searchParams.get("bcc");
        const rawBody = parsed.searchParams.get("body");
        if (rawCc || rawBcc || rawBody) {
          onMailto(cleanTo, cleanSubject, {
            cc: rawCc?.replace(/[\x00-\x1f\x7f]/g, "") || undefined,
            bcc: rawBcc?.replace(/[\x00-\x1f\x7f]/g, "") || undefined,
            body: rawBody || undefined,
          });
        } else {
          onMailto(cleanTo, cleanSubject);
        }
      } catch {
        toast.error(t("reading.invalidMailto"));
      }
      return;
    }

    try {
      const parsed = new URL(href);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        toast.error(t("reading.blockedProtocol", { protocol: parsed.protocol }));
        return;
      }
      void api.openExternalUrl(parsed.toString()).catch((err) => {
        toast.error(t("reading.blockedLink", { err: String(err) }));
      });
    } catch {
      toast.error(t("reading.invalidExternalLink"));
    }
  };

  doc.addEventListener("click", handleAnchorEvent, true);
  doc.addEventListener("auxclick", handleAnchorEvent, true);
  return () => {
    doc.removeEventListener("click", handleAnchorEvent, true);
    doc.removeEventListener("auxclick", handleAnchorEvent, true);
  };
}

function SignatureBlockNodeView({
  node,
  deleteNode,
  editor,
  selected,
}: NodeViewProps) {
  const { t } = useI18n();
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const sigLinkCleanupRef = useRef<(() => void) | null>(null);
  const [frameHeight, setFrameHeight] = useState(96);

  useEffect(() => () => sigLinkCleanupRef.current?.(), []);

  const sigId = String(node.attrs.sigId ?? "");
  const rawHtml = String(node.attrs.rawHtml ?? "");
  const includeSeparator = Boolean(node.attrs.includeSeparator);
  const customized = Boolean(node.attrs.customized);
  const editable = editor.isEditable;
  const missingCount = useMemo(() => countMissingSignatureImages(rawHtml), [rawHtml]);

  const storage = (
    editor.storage as unknown as { signatureBlock?: SignatureBlockStorage }
  ).signatureBlock;
  const label = storage?.getSignatureLabel
    ? storage.getSignatureLabel(sigId, customized)
    : customized
      ? t("compose.sigCustomBadge")
      : t("compose.sigBlockLabel");

  const srcDoc = useMemo(
    () =>
      buildSignatureIframeSrcDoc(rawHtml, {
        includeSeparator,
        editable: false,
        minHeightPx: 44,
        padding: "8px 10px",
        missingLabel: t("sig.clickToAddImg"),
      }),
    [rawHtml, includeSeparator, t],
  );

  const syncFrameHeight = useCallback(() => {
    const doc = iframeRef.current?.contentDocument;
    if (!doc) return;
    const h = Math.max(
      doc.body?.scrollHeight ?? 0,
      doc.documentElement?.scrollHeight ?? 0,
    );
    if (h > 0) {
      setFrameHeight(Math.max(48, Math.min(440, h + 4)));
    }
  }, []);

  return (
    <NodeViewWrapper
      className={`rf-compose-sig-atomic${selected ? " is-selected" : ""}`}
      data-rf-sig-node="1"
      contentEditable={false}
    >
      <div className="rf-compose-sig-bar">
        <span className="rf-compose-sig-title">
          <PenLine size={11} aria-hidden="true" />
          <span>{label}</span>
          {missingCount > 0 && (
            <span className="rf-compose-sig-warn-badge">
              {t("sig.missingShortBadge", { count: missingCount })}
            </span>
          )}
        </span>
        <div className="rf-compose-sig-actions">
          <button
            type="button"
            className="rf-btn-secondary rf-compose-sig-btn"
            disabled={!editable}
            onClick={() =>
              storage?.onEditForThisEmail?.({
                sigId,
                rawHtml,
                includeSeparator,
                customized,
              })
            }
          >
            <span>{t("compose.editThisEmailSigBtn")}</span>
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            disabled={!editable}
            title={t("compose.removeSigBtn")}
            aria-label={t("compose.removeSigBtn")}
            onClick={() => deleteNode()}
          >
            <Trash2 size={11} />
          </button>
        </div>
      </div>
      <div className="rf-compose-sig-paper">
        <iframe
          ref={iframeRef}
          className="rf-compose-sig-frame"
          style={{ height: frameHeight }}
          title={label}
          sandbox="allow-same-origin"
          srcDoc={srcDoc}
          onLoad={() => {
            syncFrameHeight();
            sigLinkCleanupRef.current?.();
            sigLinkCleanupRef.current = bindSandboxedPreviewLinkInterceptor(iframeRef.current, t);
            const imgs = iframeRef.current?.contentDocument?.querySelectorAll("img");
            imgs?.forEach((img) => {
              img.addEventListener("load", syncFrameHeight, { once: true });
            });
          }}
        />
      </div>
    </NodeViewWrapper>
  );
}

const SignatureBlock = TiptapNode.create({
  name: "signatureBlock",
  group: "block",
  atom: true,
  selectable: true,
  draggable: false,
  defining: true,
  isolating: true,
  addStorage(): SignatureBlockStorage {
    return {};
  },
  addAttributes() {
    return {
      sigId: { default: "" },
      rawHtml: { default: "" },
      includeSeparator: { default: false },
      customized: { default: false },
    };
  },
  parseHTML() {
    return [
      {
        tag: 'div[data-rf-signature="1"]',
        getAttrs: (el) => {
          if (typeof el === "string") return false;
          const attrs = extractSignatureAttrsFromElement(el);
          return {
            sigId: attrs.sigId,
            rawHtml: attrs.rawHtml,
            includeSeparator: attrs.includeSeparator,
            customized: Boolean(attrs.customized),
          };
        },
      },
    ];
  },
  renderHTML({ node }) {
    const attrs: Record<string, string> = {
      "data-rf-signature": "1",
      "data-rf-sig-id": String(node.attrs.sigId ?? ""),
      "data-rf-sig-sep": node.attrs.includeSeparator ? "1" : "0",
      "data-rf-sig-html": encodeSignatureAttrHtml(String(node.attrs.rawHtml ?? "")),
    };
    if (node.attrs.customized) {
      attrs["data-rf-sig-custom"] = "1";
    }
    return ["div", attrs];
  },
  renderText({ node }) {
    return buildSignatureBlockTextFromAttrs({
      sigId: String(node.attrs.sigId ?? ""),
      rawHtml: String(node.attrs.rawHtml ?? ""),
      includeSeparator: Boolean(node.attrs.includeSeparator),
      customized: Boolean(node.attrs.customized),
    });
  },
  addNodeView() {
    return ReactNodeViewRenderer(SignatureBlockNodeView);
  },
});

function findInlineQuoteInsertPos(doc: Editor["state"]["doc"]): number | null {
  let firstQuotePos: number | null = null;
  let prevOffset = 0;
  let prevWasDivider = false;
  doc.forEach((child, offset) => {
    if (firstQuotePos !== null) return;
    if (child.type.name === "blockquote") {
      firstQuotePos = prevWasDivider ? prevOffset : offset;
      return;
    }
    prevOffset = offset;
    prevWasDivider = child.type.name === "paragraph" && isQuoteDividerText(child.textContent);
  });
  return firstQuotePos;
}

export function replaceSignatureNodeInEditor(
  editor: Editor,
  attrs: SignatureBlockAttrs | null,
): void {
  const { state, view } = editor;
  const sigType = state.schema.nodes.signatureBlock;
  if (!sigType) return;
  let tr = state.tr;
  const found: Array<{ from: number; to: number }> = [];
  state.doc.descendants((node, pos) => {
    if (node.type.name === "signatureBlock") {
      found.push({ from: pos, to: pos + node.nodeSize });
    }
  });
  if (attrs) {
    const nextNode = sigType.create({
      sigId: attrs.sigId,
      rawHtml: attrs.rawHtml,
      includeSeparator: attrs.includeSeparator,
      customized: Boolean(attrs.customized),
    });
    if (found.length > 0) {
      for (let i = found.length - 1; i >= 1; i--) {
        tr = tr.delete(found[i].from, found[i].to);
      }
      tr = tr.replaceWith(found[0].from, found[0].to, nextNode);
    } else {
      const quotePos = findInlineQuoteInsertPos(tr.doc);
      tr = tr.insert(quotePos ?? tr.doc.content.size, nextNode);
    }
  } else {
    for (let i = found.length - 1; i >= 0; i--) {
      tr = tr.delete(found[i].from, found[i].to);
    }
  }
  view.dispatch(tr);
}

function readActiveSignatureIdFromEditor(editor: Editor): string | null {
  let foundId: string | null = null;
  editor.state.doc.descendants((node) => {
    if (node.type.name === "signatureBlock" && foundId === null) {
      const id = String(node.attrs.sigId ?? "").trim();
      foundId = id && id !== "__legacy__" ? id : null;
    }
  });
  return foundId;
}

function collectSignatureOnlyInlineCids(editor: Editor | null): Set<string> {
  const sigCids = new Set<string>();
  const bodyCids = new Set<string>();
  if (!editor || typeof DOMParser === "undefined") return sigCids;
  editor.state.doc.descendants((node) => {
    if (node.type.name === "inlineImage") {
      const cid = String(node.attrs["data-cid"] ?? "").trim().replace(/^<|>$/g, "").trim();
      if (cid) bodyCids.add(cid);
    } else if (node.type.name === "signatureBlock") {
      const rawHtml = String(node.attrs.rawHtml ?? "");
      if (rawHtml) {
        const doc = new DOMParser().parseFromString(rawHtml, "text/html");
        doc.querySelectorAll("img").forEach((img) => {
          const cidAttr = img.getAttribute("data-cid")?.trim();
          const src = img.getAttribute("src")?.trim() ?? "";
          const cidFromSrc = src.toLowerCase().startsWith("cid:") ? src.slice(4).trim() : "";
          const cid = (cidAttr || cidFromSrc).replace(/^<|>$/g, "").trim();
          if (cid) sigCids.add(cid);
        });
      }
    }
  });
  for (const cid of bodyCids) {
    sigCids.delete(cid);
  }
  return sigCids;
}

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

const RASTER_IMAGE_TYPES = new Set([
  "image/png",
  "image/jpeg",
  "image/jpg",
  "image/gif",
  "image/webp",
  "image/bmp",
]);

export function ComposeTab({
  tabId,
  isActive = true,
  data,
  accounts,
  signatures,
  legacySignatures,
  confirmShortcutSend = false,
  autoSaveSecs = 30,
  undoSendSecs = 5,
  blockTrackingPixels = true,
  onChange,
  onSent,
  onScheduled,
  onMailto,
  registerFlushSend,
}: ComposeTabProps) {
  const { t, lang } = useI18n();
  const [quoteThemeDark, setQuoteThemeDark] = useState(
    () => typeof document !== "undefined" && document.documentElement.getAttribute("data-theme") === "dark",
  );
  useEffect(() => {
    if (typeof document === "undefined" || typeof MutationObserver === "undefined") return;
    const sync = () => setQuoteThemeDark(document.documentElement.getAttribute("data-theme") === "dark");
    const mo = new MutationObserver(sync);
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => mo.disconnect();
  }, []);
  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState<string | null>(null);
  const [sendErrorUnknown, setSendErrorUnknown] = useState(false);
  const [undoCountdown, setUndoCountdown] = useState<number | null>(null);
  const [confirmSendOpen, setConfirmSendOpen] = useState(false);
  const [confirmMissingSigImg, setConfirmMissingSigImg] = useState<{
    count: number;
    scheduleTs: number | null;
  } | null>(null);
  const [scheduleMenuOpen, setScheduleMenuOpen] = useState(
    () => Boolean(isActive) && readComposePreviewParam("scheduleMenu") === "1",
  );
  const [scheduleCustomOpen, setScheduleCustomOpen] = useState(
    () => Boolean(isActive) && readComposePreviewParam("scheduleCustom") === "1",
  );
  const [followupMenuOpen, setFollowupMenuOpen] = useState(
    () => Boolean(isActive) && readComposePreviewParam("followupMenu") === "1",
  );
  const [followupCustomOpen, setFollowupCustomOpen] = useState(false);
  const scheduleMenuRef = useRef<HTMLDivElement | null>(null);
  const followupMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!scheduleMenuOpen && !followupMenuOpen) return;
    const onDocClick = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (scheduleMenuOpen && scheduleMenuRef.current && !scheduleMenuRef.current.contains(target)) {
        setScheduleMenuOpen(false);
      }
      if (followupMenuOpen && followupMenuRef.current && !followupMenuRef.current.contains(target)) {
        setFollowupMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setScheduleMenuOpen(false);
        setFollowupMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocClick);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("keydown", onKey);
    };
  }, [scheduleMenuOpen, followupMenuOpen]);
  const [confirmMissingAttach, setConfirmMissingAttach] = useState<{
    scheduleTs: number | null;
  } | null>(null);
  const [outgoingWarnDialog, setOutgoingWarnDialog] = useState<{
    warnings: OutgoingWarning[];
    checkError: string | null;
    scheduleTs: number | null;
  } | null>(null);
  const [attachmentHintDismissed, setAttachmentHintDismissed] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const [lastAutoSavedAt, setLastAutoSavedAt] = useState<string | null>(null);
  const [quoteExpanded, setQuoteExpanded] = useState(
    () => Boolean(data.quotedHtml && data.quotedHtml.includes('data-rf-preview-expanded="1"')),
  );
  const [sigEditModal, setSigEditModal] = useState<{
    sigId: string;
    rawHtml: string;
    includeSeparator: boolean;
    sessionKey: string;
  } | null>(null);
  const [linkPopoverOpen, setLinkPopoverOpen] = useState(false);
  const [linkUrlInput, setLinkUrlInput] = useState("");
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const inlineImageInputRef = useRef<HTMLInputElement | null>(null);
  const quoteIframeRef = useRef<HTMLIFrameElement | null>(null);
  const quoteLinkCleanupRef = useRef<(() => void) | null>(null);
  const onMailtoRef = useRef(onMailto);
  onMailtoRef.current = onMailto;
  useEffect(() => () => quoteLinkCleanupRef.current?.(), []);
  const composePaneRef = useRef<HTMLDivElement | null>(null);
  const sendDockRef = useRef<HTMLDivElement | null>(null);
  const toInputRef = useRef<RecipientInputHandle | null>(null);
  const ccInputRef = useRef<RecipientInputHandle | null>(null);
  const bccInputRef = useRef<RecipientInputHandle | null>(null);
  const subjectInputRef = useRef<HTMLInputElement | null>(null);
  const lastFocusTargetRef = useRef<"to" | "cc" | "bcc" | "subject" | "editor" | null>(null);
  const lastEditorSelectionRef = useRef<{ from: number; to: number } | null>(null);
  const lastSubjectSelectionRef = useRef<{ start: number | null; end: number | null }>({
    start: null,
    end: null,
  });
  const hasInitialFocusedRef = useRef(false);
  const wasActiveRef = useRef(false);
  const editSeqRef = useRef(0);
  const undoIntervalRef = useRef<number | null>(null);
  const undoToastIdRef = useRef<string | number | null>(null);
  const scheduledOutboxIdRef = useRef<string | null>(null);
  const failedOutboxIdRef = useRef<string | null>(null);
  const staleFailedOutboxIdRef = useRef<string | null>(null);
  const saveInFlightRef = useRef<Promise<string | null> | null>(null);
  const sendInFlightRef = useRef(false);
  const sentFlagRef = useRef(false);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const dataRef = useRef(data);
  dataRef.current = data;

  const sendableAccounts = accounts.filter((a) => a.kind === "imap");
  const canSendAccount = sendableAccounts.some((a) => a.id === data.accountId);
  const availableSignatures = signatures.filter(
    (s) => s.account_id === null || s.account_id === data.accountId,
  );
  const isLocked = sending || undoCountdown !== null;

  const emitDirtyChange = useCallback(
    (updater: (prev: ComposeData) => ComposeData, nextTitle?: string) => {
      editSeqRef.current += 1;
      failedOutboxIdRef.current = null;
      onChangeRef.current(updater, nextTitle);
    },
    [],
  );

  const initialContent =
    data.htmlBody || `<p>${escapeHtml(data.textBody).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>")}</p>`;

  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        link: { openOnClick: false },
      }),
      InlineImage,
      SignatureBlock,
    ],
    content: initialContent,
    onFocus: ({ editor: ed }) => {
      lastFocusTargetRef.current = "editor";
      lastEditorSelectionRef.current = {
        from: ed.state.selection.from,
        to: ed.state.selection.to,
      };
    },
    onSelectionUpdate: ({ editor: ed }) => {
      lastEditorSelectionRef.current = {
        from: ed.state.selection.from,
        to: ed.state.selection.to,
      };
    },
    onUpdate: ({ editor: ed }) => {
      const htmlBody = ed.getHTML();
      const textBody = ed.getText();
      const activeSigId = readActiveSignatureIdFromEditor(ed);
      emitDirtyChange((prev) => ({
        ...prev,
        htmlBody,
        textBody,
        signatureId: activeSigId,
        dirty: true,
      }));
    },
  });

  useEffect(() => {
    if (!editor) return;
    const storage = (
      editor.storage as unknown as { signatureBlock?: SignatureBlockStorage }
    ).signatureBlock;
    if (!storage) return;
    storage.getSignatureLabel = (sigId: string, customized: boolean) => {
      if (customized) return t("compose.sigCustomBadge");
      const matched = signatures.find((s) => s.id === sigId);
      if (matched) return t("compose.sigOption", { name: matched.name });
      return t("compose.sigBlockLabel");
    };
    storage.onEditForThisEmail = (attrs: SignatureBlockAttrs) => {
      if (isLocked) return;
      setSigEditModal({
        sigId: attrs.sigId,
        rawHtml: attrs.rawHtml,
        includeSeparator: attrs.includeSeparator,
        sessionKey: `cmp_sig_edit_${Date.now()}`,
      });
    };
  }, [editor, signatures, isLocked, t]);

  const editorState = useEditorState({
    editor,
    selector: ({ editor: ed }) => ({
      bold: ed?.isActive("bold") ?? false,
      italic: ed?.isActive("italic") ?? false,
      underline: ed?.isActive("underline") ?? false,
      strike: ed?.isActive("strike") ?? false,
      h2: ed?.isActive("heading", { level: 2 }) ?? false,
      link: ed?.isActive("link") ?? false,
      bulletList: ed?.isActive("bulletList") ?? false,
      orderedList: ed?.isActive("orderedList") ?? false,
      blockquote: ed?.isActive("blockquote") ?? false,
      code: ed?.isActive("code") ?? false,
      canUndo: ed?.can().undo() ?? false,
      canRedo: ed?.can().redo() ?? false,
    }),
  });

  useEffect(() => {
    editor?.setEditable(!isLocked, false);
  }, [editor, isLocked]);

  useEffect(() => {
    if (Boolean(dataRef.current.sendingPending) !== isLocked) {
      onChangeRef.current((prev) => ({ ...prev, sendingPending: isLocked }));
    }
  }, [isLocked]);

  const clearUndoTimers = useCallback(() => {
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
    if (!fileList || isLocked) return;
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
    if (isLocked) return;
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
      if (!editor || isLocked) return;
      const sig = sigId ? signatures.find((s) => s.id === sigId) ?? null : null;
      const attrs = sig ? signatureToBlockAttrs(sig) : null;
      replaceSignatureNodeInEditor(editor, attrs);
    },
    [editor, signatures, isLocked],
  );

  const handleSwitchAccount = (nextAccountId: string) => {
    if (isLocked) return;
    const effSig = resolveEffectiveSignature(
      signatures,
      legacySignatures,
      nextAccountId,
      data.composeKind ?? "new",
    );
    const nextSigId = effSig?.kind === "named" ? effSig.signature.id : null;
    const hasUserContent =
      Boolean(data.to.trim()) ||
      Boolean(data.cc.trim()) ||
      Boolean(data.bcc.trim()) ||
      Boolean(data.subject.trim()) ||
      data.attachments.length > 0;
    if (editor) {
      replaceSignatureNodeInEditor(editor, effSig ? signatureToBlockAttrs(effSig) : null);
      emitDirtyChange((prev) => ({
        ...prev,
        accountId: nextAccountId,
        signatureId: nextSigId,
        dirty: prev.dirty || hasUserContent,
      }));
    } else {
      emitDirtyChange((prev) => ({
        ...prev,
        accountId: nextAccountId,
        signatureId: nextSigId,
        dirty: prev.dirty || hasUserContent,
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

  const persistDraftSerialized = useCallback(
    async (notifySuccess: boolean): Promise<string | null> => {
      if (saveInFlightRef.current) {
        return saveInFlightRef.current;
      }
      const run = (async (): Promise<string | null> => {
        if (sentFlagRef.current) return null;
        const snap = flushPendingRecipients();
        if (!snap.accountId || !sendableAccounts.some((a) => a.id === snap.accountId)) {
          if (notifySuccess) toast.error(t("compose.noValidImap"));
          return null;
        }
        const capturedSeq = editSeqRef.current;
        const liveHtml = editor && !editor.isDestroyed ? editor.getHTML() : snap.htmlBody;
        const liveText = editor && !editor.isDestroyed ? editor.getText() : snap.textBody;
        const combinedRaw = snap.quotedHtml ? `${liveHtml}${snap.quotedHtml}` : liveHtml;
        const { html: htmlToSave, attachments: cleanAttachments } =
          prepareComposeHtmlAndAttachments(combinedRaw, snap.attachments, "draft");
        const saved = await api.saveDraft({
          id: snap.draftId ?? null,
          account_id: snap.accountId,
          to_addrs: snap.to,
          cc_addrs: snap.cc,
          bcc_addrs: snap.bcc,
          subject: snap.subject,
          html_body: htmlToSave,
          text_body: liveText,
          in_reply_to: snap.inReplyTo ?? null,
          attachments: toDraftAttachmentPayload(cleanAttachments),
          followup_delay_secs: snap.followupDelaySecs ?? null,
          followup_remind_at: snap.followupRemindAt ?? null,
        });
        if (sentFlagRef.current) {
          // If email finished sending while draft save was in flight, delete the zombie draft
          void api.deleteDraft(saved.id).catch(() => {});
          return null;
        }
        const now = new Date();
        const pad = (n: number) => String(n).padStart(2, "0");
        setLastAutoSavedAt(`${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`);
        const isUnchangedSinceSave = editSeqRef.current === capturedSeq;
        dataRef.current = {
          ...dataRef.current,
          draftId: saved.id,
          ...(isUnchangedSinceSave ? { attachments: cleanAttachments } : {}),
        };
        onChangeRef.current((prev) => ({
          ...prev,
          draftId: saved.id,
          attachments: isUnchangedSinceSave ? cleanAttachments : prev.attachments,
          dirty: isUnchangedSinceSave ? false : prev.dirty,
        }));
        if (cleanAttachments.length > 0) {
          await syncStagedAttachments(saved.id);
        }
        if (notifySuccess) toast.success(t("compose.draftSaved"));
        return saved.id;
      })();

      saveInFlightRef.current = run;
      try {
        return await run;
      } catch (err) {
        if (notifySuccess) {
          toast.error(t("compose.saveDraftFailed", { err: String(err) }));
        }
        return null;
      } finally {
        if (saveInFlightRef.current === run) {
          saveInFlightRef.current = null;
        }
      }
    },
    [editor, flushPendingRecipients, sendableAccounts, syncStagedAttachments, t],
  );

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
    const timer = window.setTimeout(() => {
      void persistDraftSerialized(false);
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
    data.quotedHtml,
    data.inReplyTo,
    data.followupDelaySecs,
    data.followupRemindAt,
    data.attachments.length,
    canSendAccount,
    sending,
    undoCountdown,
    persistDraftSerialized,
  ]);

  const shouldFocusBodyInitially =
    data.composeKind === "reply" ||
    data.composeKind === "draft" ||
    Boolean(data.draftId);

  useEffect(() => {
    if (!isActive) {
      wasActiveRef.current = false;
      return;
    }
    const becomingActive = !wasActiveRef.current;
    if (!hasInitialFocusedRef.current) {
      if (shouldFocusBodyInitially && !editor) return;
      let cancelled = false;
      const applyInitialFocus = () => {
        if (cancelled) return;
        if (shouldFocusBodyInitially) {
          if (!editor || editor.isDestroyed) return;
          editor.commands.focus("start");
          lastFocusTargetRef.current = "editor";
        } else {
          toInputRef.current?.focus();
          lastFocusTargetRef.current = "to";
        }
        hasInitialFocusedRef.current = true;
        wasActiveRef.current = true;
      };
      const frame = window.requestAnimationFrame(applyInitialFocus);
      return () => {
        cancelled = true;
        window.cancelAnimationFrame(frame);
      };
    }
    if (!becomingActive) return;
    let cancelled = false;
    const frame = window.requestAnimationFrame(() => {
      if (cancelled) return;
      wasActiveRef.current = true;
      const target = lastFocusTargetRef.current;
      if (target === "to") {
        toInputRef.current?.focus();
      } else if (target === "cc") {
        ccInputRef.current?.focus();
      } else if (target === "bcc") {
        bccInputRef.current?.focus();
      } else if (target === "subject") {
        const el = subjectInputRef.current;
        if (el) {
          el.focus();
          const { start, end } = lastSubjectSelectionRef.current;
          if (start !== null && end !== null) {
            try {
              el.setSelectionRange(start, end);
            } catch {
              // ignore non-selectable input edge cases
            }
          }
        }
      } else if (target === "editor" && editor && !editor.isDestroyed) {
        const saved = lastEditorSelectionRef.current;
        if (saved) {
          const maxPos = editor.state.doc.content.size;
          const from = Math.max(0, Math.min(saved.from, maxPos));
          const to = Math.max(0, Math.min(saved.to, maxPos));
          editor.chain().focus().setTextSelection({ from, to }).run();
        } else {
          editor.commands.focus("start");
        }
      } else if (shouldFocusBodyInitially) {
        editor?.commands.focus("start");
      } else {
        toInputRef.current?.focus();
      }
    });
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(frame);
    };
  }, [isActive, editor, shouldFocusBodyInitially]);

  const handleSaveDraft = () => {
    void persistDraftSerialized(true);
  };

  const validateRecipientsForSend = useCallback(
    (snap: ComposeData): { toList: string[]; ccList: string[]; bccList: string[] } | null => {
      const toList = parseEmailList(snap.to);
      if (toList.length === 0) {
        toast.error(t("compose.needRecipient"));
        return null;
      }
      const ccList = parseEmailList(snap.cc);
      const bccList = parseEmailList(snap.bcc);
      const invalid = [...toList, ...ccList, ...bccList].filter((entry) => !isValidRecipientEntry(entry));
      if (invalid.length > 0) {
        toast.error(t("compose.invalidRecipients", { entries: invalid.join(", ") }));
        return null;
      }
      return { toList, ccList, bccList };
    },
    [t],
  );

  const buildSendPayload = useCallback(
    (snap: ComposeData, validated: { toList: string[]; ccList: string[]; bccList: string[] }) => {
      const liveHtml = editor && !editor.isDestroyed ? editor.getHTML() : snap.htmlBody;
      const liveText = editor && !editor.isDestroyed ? editor.getText() : snap.textBody;
      const combinedRaw = snap.quotedHtml ? `${liveHtml}${snap.quotedHtml}` : liveHtml;
      const { html: htmlForSend, attachments: cleanAttachments } =
        prepareComposeHtmlAndAttachments(combinedRaw, snap.attachments, "send");
      return {
        account_id: snap.accountId,
        to: validated.toList,
        cc: validated.ccList,
        bcc: validated.bccList,
        subject: snap.subject || t("common.noSubject"),
        text_body: liveText,
        html_body: htmlForSend,
        in_reply_to: snap.inReplyTo ?? null,
        references: snap.references,
        attachments: cleanAttachments.map((att) => ({
          filename: att.filename,
          content_type: att.content_type,
          base64: att.draft_attachment_id ? undefined : att.base64,
          source_message_id: att.source_message_id,
          source_part_index: att.source_part_index,
          draft_attachment_id: att.draft_attachment_id,
          content_id: att.content_id,
          is_inline: att.is_inline,
        })),
        draft_id: dataRef.current.draftId ?? snap.draftId ?? null,
        followup_delay_secs: snap.followupDelaySecs ?? null,
        followup_remind_at: snap.followupRemindAt ?? null,
      };
    },
    [editor, t],
  );

  const handleOutboxSendEvent = useCallback(
    (evt: OutboxSendEvent) => {
      if (!scheduledOutboxIdRef.current || evt.outbox_id !== scheduledOutboxIdRef.current) {
        return;
      }
      scheduledOutboxIdRef.current = null;
      clearUndoTimers();
      sendInFlightRef.current = false;
      setSending(false);
      if (evt.status === "sent" || evt.status === "sent_copy_saved") {
        sentFlagRef.current = true;
        failedOutboxIdRef.current = null;
        staleFailedOutboxIdRef.current = null;
        setSendError(null);
        setSendErrorUnknown(false);
        launchSendEnvelopeFlight({
          sourceEl: sendDockRef.current ?? composePaneRef.current,
          accountId: dataRef.current.accountId,
        });
        toast.success(
          evt.mode === "demo" || evt.mode === "demo-local" ? t("compose.demoSent") : t("compose.sent"),
        );
        if (evt.warning) {
          toast.warning(evt.warning);
        }
        onSent(tabId);
      } else {
        const isUnknown = evt.status === "unknown";
        failedOutboxIdRef.current = isUnknown ? null : evt.outbox_id;
        staleFailedOutboxIdRef.current = isUnknown ? null : evt.outbox_id;
        setSendErrorUnknown(isUnknown);
        const parsedErr = parseOutboxError(evt.error || evt.status);
        const errText = parsedErr.message;
        setSendError(errText);
        if (!isUnknown) {
          animateEnvelopeUnfold(composePaneRef.current);
        }
        toast.error(
          isUnknown
            ? t("compose.sendUnknownBanner", { err: errText })
            : t("compose.sendFailed", { err: errText }),
        );
      }
    },
    [clearUndoTimers, onSent, tabId, t],
  );

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void api
      .subscribeOutboxSendResult((evt) => {
        if (!cancelled) handleOutboxSendEvent(evt);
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
  }, [handleOutboxSendEvent]);

  const cancelScheduledSend = useCallback(async () => {
    const oid = scheduledOutboxIdRef.current;
    if (!oid) {
      clearUndoTimers();
      return;
    }
    try {
      const cancelled = await api.cancelScheduledSend(oid);
      if (cancelled) {
        scheduledOutboxIdRef.current = null;
        sendInFlightRef.current = false;
        clearUndoTimers();
        toast.info(t("compose.sendCancelled"));
      } else {
        toast.info(t("compose.cancelTooLate"));
      }
    } catch (err) {
      toast.error(String(err));
    }
  }, [clearUndoTimers, t]);

  const executeSendNow = useCallback(async () => {
    if (sendInFlightRef.current || sentFlagRef.current) return;
    sendInFlightRef.current = true;
    clearUndoTimers();
    try {
      if (saveInFlightRef.current) {
        await saveInFlightRef.current.catch(() => null);
      }
      const snap = flushPendingRecipients();
      if (!snap.accountId || !sendableAccounts.some((a) => a.id === snap.accountId)) {
        toast.error(t("compose.noValidImap"));
        return;
      }
      const validated = validateRecipientsForSend(snap);
      if (!validated) return;

      setSending(true);
      setSendError(null);
      setSendErrorUnknown(false);
      const staleFailedId = staleFailedOutboxIdRef.current ?? failedOutboxIdRef.current;
      if (staleFailedId) {
        failedOutboxIdRef.current = null;
        staleFailedOutboxIdRef.current = null;
        void api.discardOutboxMessage(staleFailedId).catch(() => {});
      }
      const res = await api.sendEmail(buildSendPayload(snap, validated));
      sentFlagRef.current = true;
      launchSendEnvelopeFlight({
        sourceEl: sendDockRef.current ?? composePaneRef.current,
        accountId: snap.accountId,
      });
      toast.success(
        res.mode === "demo" || res.mode === "demo-local" ? t("compose.demoSent") : t("compose.sent"),
      );
      if (res.warning) {
        toast.warning(res.warning);
      }
      onSent(tabId);
    } catch (err) {
      const { isUnknown, message: errText } = parseOutboxError(String(err));
      setSendErrorUnknown(isUnknown);
      setSendError(errText);
      if (!isUnknown) {
        animateEnvelopeUnfold(composePaneRef.current);
      }
      toast.error(
        isUnknown
          ? t("compose.sendUnknownBanner", { err: errText })
          : t("compose.sendFailed", { err: errText }),
      );
    } finally {
      sendInFlightRef.current = false;
      setSending(false);
    }
  }, [buildSendPayload, clearUndoTimers, flushPendingRecipients, validateRecipientsForSend, onSent, sendableAccounts, tabId, t]);

  const flushScheduledSendNow = useCallback(async () => {
    if (sendInFlightRef.current) return;
    if (scheduledOutboxIdRef.current) {
      const oid = scheduledOutboxIdRef.current;
      sendInFlightRef.current = true;
      setSending(true);
      try {
        const flushed = await api.flushScheduledOutbox(oid);
        if (flushed === 0) {
          // Already claimed by timer or cancelled — avoid leaving the compose tab locked.
          sendInFlightRef.current = false;
          setSending(false);
        }
      } catch (err) {
        sendInFlightRef.current = false;
        setSending(false);
        const { isUnknown, message: errText } = parseOutboxError(String(err));
        setSendErrorUnknown(isUnknown);
        setSendError(errText);
        toast.error(
          isUnknown
            ? t("compose.sendUnknownBanner", { err: errText })
            : t("compose.sendFailed", { err: errText }),
        );
      }
      return;
    }
    await executeSendNow();
  }, [executeSendNow, t]);

  const retryFailedSend = useCallback(async () => {
    if (sendInFlightRef.current) return;
    const failedId = failedOutboxIdRef.current;
    if (!failedId) {
      await executeSendNow();
      return;
    }
    sendInFlightRef.current = true;
    setSending(true);
    setSendError(null);
    setSendErrorUnknown(false);
    try {
      const res = await api.retryOutboxMessage(failedId);
      failedOutboxIdRef.current = null;
      staleFailedOutboxIdRef.current = null;
      sentFlagRef.current = true;
      launchSendEnvelopeFlight({
        sourceEl: sendDockRef.current ?? composePaneRef.current,
        accountId: dataRef.current.accountId,
      });
      toast.success(
        res.mode === "demo" || res.mode === "demo-local" ? t("compose.demoSent") : t("compose.sent"),
      );
      if (res.warning) {
        toast.warning(res.warning);
      }
      onSent(tabId);
    } catch (err) {
      const { isUnknown, message: errText } = parseOutboxError(String(err));
      if (isUnknown) {
        failedOutboxIdRef.current = null;
        staleFailedOutboxIdRef.current = null;
      }
      setSendErrorUnknown(isUnknown);
      setSendError(errText);
      if (!isUnknown) {
        animateEnvelopeUnfold(composePaneRef.current);
      }
      toast.error(
        isUnknown
          ? t("compose.sendUnknownBanner", { err: errText })
          : t("compose.sendFailed", { err: errText }),
      );
    } finally {
      sendInFlightRef.current = false;
      setSending(false);
    }
  }, [executeSendNow, onSent, tabId, t]);

  const handleSend = useCallback((
    skipMissingAttachCheck = false,
    skipOutgoingWarnCheck = false,
    skipMissingSigImgCheck = false,
    scheduledSendAtTs: number | null = null,
  ) => {
    if (sendInFlightRef.current || sentFlagRef.current || sending || undoCountdown !== null || scheduledOutboxIdRef.current !== null) return;
    // Schedule intent is passed strictly per send/confirmation chain; default is always immediate send.
    const targetScheduleTs = scheduledSendAtTs ?? null;

    const snap = flushPendingRecipients();
    if (!snap.accountId || !canSendAccount) {
      toast.error(t("compose.noValidImap"));
      return;
    }
    const validated = validateRecipientsForSend(snap);
    if (!validated) {
      return;
    }
    if (targetScheduleTs !== null) {
      const nowSec = Math.floor(Date.now() / 1000);
      if (targetScheduleTs <= nowSec) {
        toast.error(t("schedule.errorPastTime"));
        return;
      }
      if (snap.followupRemindAt && snap.followupRemindAt <= targetScheduleTs) {
        toast.error(t("followup.errorAfterSchedule"));
        return;
      }
    }
    const liveHtml = editor ? editor.getHTML() : snap.htmlBody;
    const missingSigImgs = countMissingSignatureImagesInComposeHtml(liveHtml);
    if (!skipMissingSigImgCheck && missingSigImgs > 0) {
      setConfirmMissingSigImg({ count: missingSigImgs, scheduleTs: targetScheduleTs });
      return;
    }
    const hasRegularAttach = snap.attachments.some((a) => !a.is_inline);
    if (
      !skipMissingAttachCheck &&
      !attachmentHintDismissed &&
      !hasRegularAttach &&
      detectMissingAttachmentHint(snap.subject, snap.htmlBody, snap.textBody)
    ) {
      setConfirmMissingAttach({ scheduleTs: targetScheduleTs });
      return;
    }

    sendInFlightRef.current = true;
    setSending(true);
    setSendError(null);
    setSendErrorUnknown(false);

    void (async () => {
      if (!skipOutgoingWarnCheck) {
        try {
          const warnings = await api.checkOutgoingRecipients(
            snap.accountId,
            validated.toList,
            validated.ccList,
            validated.bccList,
            snap.inReplyTo ?? null,
          );
          if (warnings.length > 0) {
            sendInFlightRef.current = false;
            setSending(false);
            setOutgoingWarnDialog({ warnings, checkError: null, scheduleTs: targetScheduleTs });
            return;
          }
        } catch (err) {
          sendInFlightRef.current = false;
          setSending(false);
          setOutgoingWarnDialog({ warnings: [], checkError: String(err), scheduleTs: targetScheduleTs });
          return;
        }
      }

      if (targetScheduleTs !== null) {
        try {
          if (saveInFlightRef.current) {
            await saveInFlightRef.current.catch(() => null);
          }
          const scheduled = await api.scheduleUserSendEmail(
            buildSendPayload(dataRef.current, validated),
            targetScheduleTs,
          );
          sentFlagRef.current = true;
          sendInFlightRef.current = false;
          setSending(false);
          if (onScheduled) {
            onScheduled(tabId, scheduled.not_before);
          } else {
            toast.success(
              t("schedule.scheduledToast", {
                time: formatLocalDateTimeWithWeekday(scheduled.not_before, lang),
              }),
            );
            onSent(tabId);
          }
        } catch (err) {
          sendInFlightRef.current = false;
          setSending(false);
          const errText = String(err);
          setSendError(errText);
          toast.error(t("compose.sendFailed", { err: errText }));
        }
        return;
      }

      if (undoSendSecs <= 0) {
        sendInFlightRef.current = false;
        setSending(false);
        void executeSendNow();
        return;
      }

      const staleFailedId = staleFailedOutboxIdRef.current ?? failedOutboxIdRef.current;
      if (staleFailedId) {
        failedOutboxIdRef.current = null;
        staleFailedOutboxIdRef.current = null;
        void api.discardOutboxMessage(staleFailedId).catch(() => {});
      }
      try {
        if (saveInFlightRef.current) {
          await saveInFlightRef.current.catch(() => null);
        }
        const scheduled = await api.scheduleSendEmail(
          buildSendPayload(dataRef.current, validated),
          undoSendSecs,
        );
        scheduledOutboxIdRef.current = scheduled.outbox_id;
        sendInFlightRef.current = false;
        setSending(false);
        setUndoCountdown(undoSendSecs);
        let remaining = undoSendSecs;
        undoIntervalRef.current = window.setInterval(() => {
          remaining -= 1;
          if (remaining > 0) {
            setUndoCountdown(remaining);
          } else if (undoIntervalRef.current !== null) {
            window.clearInterval(undoIntervalRef.current);
            undoIntervalRef.current = null;
          }
        }, 1000);
        undoToastIdRef.current = toast(
          t("compose.undoScheduled", { secs: undoSendSecs, subject: snap.subject || t("common.noSubject") }),
          {
            duration: undoSendSecs * 1000 + 600,
            action: {
              label: t("compose.undoSend"),
              onClick: () => {
                void cancelScheduledSend();
              },
            },
          },
        );
      } catch (err) {
        sendInFlightRef.current = false;
        setSending(false);
        const errText = String(err);
        setSendError(errText);
        toast.error(t("compose.sendFailed", { err: errText }));
      }
    })();
  }, [sending, undoCountdown, flushPendingRecipients, canSendAccount, validateRecipientsForSend, attachmentHintDismissed, undoSendSecs, executeSendNow, buildSendPayload, cancelScheduledSend, onScheduled, onSent, tabId, lang, editor, t]);

  useEffect(() => {
    if (!registerFlushSend) return;
    if (undoCountdown !== null) {
      registerFlushSend(tabId, flushScheduledSendNow);
    } else {
      registerFlushSend(tabId, null);
    }
    return () => {
      registerFlushSend(tabId, null);
    };
  }, [registerFlushSend, tabId, undoCountdown, flushScheduledSendNow]);

  const removeInlineImageByCid = (cidToRemove: string) => {
    if (!editor || isLocked) return;
    const { state, dispatch } = editor.view;
    let tr = state.tr;
    const deletions: Array<{ from: number; to: number }> = [];
    state.doc.descendants((node, pos) => {
      if (node.type.name === "inlineImage" && node.attrs["data-cid"] === cidToRemove) {
        deletions.push({ from: pos, to: pos + node.nodeSize });
      }
    });
    for (let i = deletions.length - 1; i >= 0; i--) {
      tr = tr.delete(deletions[i].from, deletions[i].to);
    }
    if (deletions.length > 0) {
      dispatch(tr);
    }
  };

  const quotePreviewDoc = useMemo(() => {
    if (!quoteExpanded || !data.quotedHtml) return "";
    const strippedQuote = stripTrackingPixelsFromHtml(data.quotedHtml, blockTrackingPixels);
    let clean = DOMPurify.sanitize(strippedQuote, {
      USE_PROFILES: { html: true },
      FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
      FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
    });
    const isDark = quoteThemeDark;
    if (isDark && typeof DOMParser !== "undefined") {
      try {
        const doc = new DOMParser().parseFromString(clean, "text/html");
        adaptHtmlForDarkPaper(doc);
        clean = doc.body.innerHTML;
      } catch {
        // Fallback to raw sanitized quote if DOMParser fails
      }
    }
    const bg = isDark ? "#1d1d20" : "#ffffff";
    const fg = isDark ? "#e6e6ea" : "#171719";
    const border = isDark ? "#3e3e44" : "#e4e4e1";
    const thBg = isDark ? "#26262a" : "#f3f3f2";
    const colorScheme = isDark ? "dark" : "light";
    return `<!doctype html><html><head><meta charset="utf-8" /><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none';" /><style>:root{color-scheme:${colorScheme};}body{margin:0;padding:12px 14px;background:${bg};color:${fg};font-family:"Segoe UI Variable Text","Microsoft YaHei UI",system-ui,sans-serif;font-size:12.5px;line-height:1.55;}img{max-width:100%;height:auto;}table{max-width:100%;border-collapse:collapse;}th{background:${thBg};color:${fg};}blockquote{margin:8px 0 0 0;padding-left:10px;border-left:2px solid ${border};}</style></head><body>${clean}</body></html>`;
  }, [quoteExpanded, data.quotedHtml, quoteThemeDark, blockTrackingPixels]);

  const regularAttachments = data.attachments.filter((a) => !a.is_inline);
  const sigOnlyInlineCids = useMemo(
    () => collectSignatureOnlyInlineCids(editor),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [editor, data.htmlBody],
  );
  const inlineAttachments = data.attachments.filter((a) => {
    if (!a.is_inline) return false;
    const cid = a.content_id?.trim().replace(/^<|>$/g, "").trim();
    return !(cid && sigOnlyInlineCids.has(cid));
  });
  const missingAttachmentHint = useMemo(
    () =>
      regularAttachments.length === 0 &&
      detectMissingAttachmentHint(data.subject, data.htmlBody, data.textBody),
    [regularAttachments.length, data.subject, data.htmlBody, data.textBody],
  );
  useEffect(() => {
    if (regularAttachments.length > 0 && attachmentHintDismissed) {
      setAttachmentHintDismissed(false);
    }
  }, [regularAttachments.length, attachmentHintDismissed]);

  return (
    <div
      ref={composePaneRef}
      className="rf-compose-pane"
      style={dragOver ? { outline: "1px dashed var(--accent)", outlineOffset: -2 } : undefined}
      onDragOver={(e) => {
        if (isLocked) return;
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
        if (e.nativeEvent.isComposing || e.keyCode === 229) return;
        if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
          e.preventDefault();
          const snap = flushPendingRecipients();
          if (confirmShortcutSend && !sending && undoCountdown === null && canSendAccount && validateRecipientsForSend(snap)) {
            setConfirmSendOpen(true);
          } else {
            handleSend(false, false, false, null);
          }
        } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
          e.preventDefault();
          handleSaveDraft();
        } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "a") {
          e.preventDefault();
          if (!isLocked) fileInputRef.current?.click();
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
      <input
        ref={inlineImageInputRef}
        type="file"
        accept="image/png,image/jpeg,image/gif,image/webp,image/bmp"
        style={{ display: "none" }}
        onChange={(e) => {
          const file = e.target.files?.[0];
          if (file) void handlePasteInlineImage(file);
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
                onClick={() => void cancelScheduledSend()}
              >
                {t("compose.undoCountdown", { secs: undoCountdown })}
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                disabled={sending}
                onClick={() => void flushScheduledSendNow()}
              >
                {t("reading.sendNow")}
              </button>
            </>
          ) : (
            <div ref={scheduleMenuRef} className="rf-send-split-wrap">
              <div className="rf-send-split">
                <button
                  type="button"
                  className="rf-btn-primary rf-send-split-main"
                  disabled={sending || sendableAccounts.length === 0 || !canSendAccount}
                  onClick={() => handleSend(false, false, false, null)}
                >
                  <Send size={13} strokeWidth={1.75} />
                  <span>{sending ? t("reading.sending") : t("compose.sendWithShortcut")}</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-primary rf-send-split-caret"
                  disabled={sending || sendableAccounts.length === 0 || !canSendAccount}
                  aria-label={t("schedule.menuTriggerAria")}
                  title={t("schedule.menuTriggerAria")}
                  aria-haspopup="menu"
                  aria-expanded={scheduleMenuOpen}
                  data-testid="compose-schedule-trigger"
                  onClick={() => {
                    setFollowupMenuOpen(false);
                    setScheduleMenuOpen((v) => !v);
                  }}
                >
                  <ChevronDown size={13} strokeWidth={1.9} />
                </button>
              </div>
              {scheduleMenuOpen && (
                <div
                  className="rf-popover-menu rf-schedule-menu"
                  role="menu"
                  data-testid="compose-schedule-menu"
                >
                  <div className="rf-schedule-menu-head">
                    <Clock size={12} strokeWidth={1.75} aria-hidden="true" />
                    <span>{t("schedule.menuHeading")}</span>
                  </div>
                  {buildScheduledSendPresets(new Date(), lang).map((preset) => (
                    <button
                      key={preset.id}
                      type="button"
                      role="menuitem"
                      className="rf-popover-item rf-schedule-preset-item"
                      data-testid={`schedule-preset-${preset.id}`}
                      onClick={() => {
                        setScheduleMenuOpen(false);
                        handleSend(false, false, false, preset.timestampSec);
                      }}
                    >
                      <span className="rf-schedule-preset-label">{t(preset.labelKey)}</span>
                      <span className="rf-schedule-preset-time tabular">{preset.detailLabel}</span>
                    </button>
                  ))}
                  <div className="rf-popover-sep" />
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    data-testid="schedule-custom-option"
                    onClick={() => {
                      setScheduleMenuOpen(false);
                      setScheduleCustomOpen(true);
                    }}
                  >
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <CalendarClock size={13} strokeWidth={1.75} aria-hidden="true" />
                      <span>{t("schedule.customOption")}</span>
                    </span>
                  </button>
                  <div className="rf-schedule-menu-foot">{t("schedule.localRuntimeNotice")}</div>
                </div>
              )}
            </div>
          )}
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={sendableAccounts.length === 0 || !canSendAccount || isLocked}
            onClick={handleSaveDraft}
          >
            <Save size={13} strokeWidth={1.75} />
            <span>{t("compose.saveDraftWithShortcut")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={isLocked}
            onClick={() => fileInputRef.current?.click()}
            title={t("compose.addAttachTip")}
          >
            <Paperclip size={13} strokeWidth={1.75} />
            <span>{t("compose.addAttach")}</span>
          </button>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
            <PenLine size={12} style={{ color: "var(--ink-tertiary)" }} />
            <select
              className="rf-input rf-compose-sig-select"
              aria-label={t("compose.selectSigAria")}
              disabled={isLocked}
              style={{ height: 28, fontSize: 12, padding: "0 8px", minWidth: 112, border: 0, background: "color-mix(in oklch, var(--content-0) 6%, transparent)" }}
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

          <div ref={followupMenuRef} className="rf-followup-picker-wrap">
            {(() => {
              const activeFollowupLabel =
                data.followupDelaySecs === 7 * 86400
                  ? t("followup.composeActive1w")
                  : data.followupDelaySecs && data.followupDelaySecs > 0
                    ? t("followup.composeActiveDays", {
                        days: Math.max(1, Math.round(data.followupDelaySecs / 86400)),
                      })
                    : data.followupRemindAt && data.followupRemindAt > 0
                      ? t("followup.composeActiveAt", {
                          time: formatLocalDateTimeWithWeekday(data.followupRemindAt, lang),
                        })
                      : null;
              return (
                <>
                  <button
                    type="button"
                    className={`rf-btn-secondary rf-compose-followup-btn${activeFollowupLabel ? " is-active" : ""}`}
                    disabled={isLocked}
                    aria-haspopup="menu"
                    aria-expanded={followupMenuOpen}
                    data-testid="compose-followup-trigger"
                    onClick={() => {
                      setScheduleMenuOpen(false);
                      setFollowupMenuOpen((v) => !v);
                    }}
                  >
                    <Bell size={12} strokeWidth={1.75} aria-hidden="true" />
                    <span>{activeFollowupLabel ?? t("followup.composeBtn")}</span>
                  </button>
                  {followupMenuOpen && (
                    <div
                      className="rf-popover-menu rf-followup-menu"
                      role="menu"
                      data-testid="compose-followup-menu"
                    >
                      <button
                        type="button"
                        role="menuitemradio"
                        aria-checked={!activeFollowupLabel}
                        className="rf-popover-item"
                        onClick={() => {
                          setFollowupMenuOpen(false);
                          editSeqRef.current += 1;
                          onChange((prev) => ({
                            ...prev,
                            followupDelaySecs: null,
                            followupRemindAt: null,
                            dirty: true,
                          }));
                        }}
                      >
                        <span>{t("followup.offOption")}</span>
                        {!activeFollowupLabel && <Check size={12} />}
                      </button>
                      {FOLLOWUP_PRESETS.map((p) => {
                        const checked = data.followupDelaySecs === p.delaySecs && !data.followupRemindAt;
                        return (
                          <button
                            key={p.id}
                            type="button"
                            role="menuitemradio"
                            aria-checked={checked}
                            className="rf-popover-item"
                            data-testid={`compose-followup-${p.id}`}
                            onClick={() => {
                              setFollowupMenuOpen(false);
                              editSeqRef.current += 1;
                              onChange((prev) => ({
                                ...prev,
                                followupDelaySecs: p.delaySecs,
                                followupRemindAt: null,
                                dirty: true,
                              }));
                            }}
                          >
                            <span>{t(p.labelKey)}</span>
                            {checked && <Check size={12} />}
                          </button>
                        );
                      })}
                      <div className="rf-popover-sep" />
                      <button
                        type="button"
                        role="menuitem"
                        className="rf-popover-item"
                        data-testid="compose-followup-custom"
                        onClick={() => {
                          setFollowupMenuOpen(false);
                          setFollowupCustomOpen(true);
                        }}
                      >
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <CalendarClock size={12} strokeWidth={1.75} aria-hidden="true" />
                          <span>{t("schedule.customOption")}</span>
                        </span>
                      </button>
                      <div className="rf-schedule-menu-foot">{t("followup.scheduleRelativeHint")}</div>
                    </div>
                  )}
                </>
              );
            })()}
          </div>
        </div>
        <div style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
          {data.dirty ? (
            <span style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
              {t("titlebar.dirtyLabel")}
            </span>
          ) : (
            lastAutoSavedAt && (
              <span className="tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                {t("compose.autoSavedAt", { time: lastAutoSavedAt })}
              </span>
            )
          )}
        </div>
      </div>

      {(undoCountdown !== null || (sendError && sendErrorUnknown)) && (
        <div
          ref={sendDockRef}
          className={`rf-send-dock${sendErrorUnknown && undoCountdown === null ? " is-unknown" : ""}`}
          data-send-dock-state={undoCountdown !== null ? "scheduled" : "unknown"}
          role="status"
          aria-live="polite"
        >
          <span className="rf-send-dock-left">
            <FoldedEnvelopeIcon size={20} className="rf-send-dock-icon" />
            {undoCountdown !== null && <UndoCountdownRing durationMs={Math.max(1000, undoSendSecs * 1000)} />}
            <span className="rf-send-dock-text">
              {undoCountdown !== null
                ? t("compose.sendDockTitle")
                : t("compose.sendDockUnknown")}
            </span>
          </span>
          {data.subject.trim() && (
            <span className="rf-send-dock-subj">{data.subject.trim()}</span>
          )}
        </div>
      )}

      <div className="rf-compose-scroll">
        <div className="rf-compose-measure">
          <div className="rf-compose-fields">
        <div className="rf-compose-row">
          <label className="rf-compose-label" htmlFor={`compose-from-${tabId}`}>
            {t("compose.fromAccount")}
          </label>
          <select
            id={`compose-from-${tabId}`}
            className="rf-compose-select"
            style={{ maxWidth: 380, flex: "0 1 380px" }}
            disabled={isLocked}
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
            disabled={isLocked}
            value={data.to}
            placeholder={t("compose.toPlaceholder")}
            onFieldFocus={() => {
              lastFocusTargetRef.current = "to";
            }}
            onChange={(next) => emitDirtyChange((prev) => ({ ...prev, to: next, dirty: true }))}
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">{t("compose.ccLabel")}</span>
          <RecipientInput
            ref={ccInputRef}
            ariaLabel={t("compose.ccLabel")}
            disabled={isLocked}
            value={data.cc}
            placeholder={t("compose.ccPlaceholder")}
            onFieldFocus={() => {
              lastFocusTargetRef.current = "cc";
            }}
            onChange={(next) => emitDirtyChange((prev) => ({ ...prev, cc: next, dirty: true }))}
          />
        </div>
        <div className="rf-compose-row">
          <span className="rf-compose-label">{t("compose.bccLabel")}</span>
          <RecipientInput
            ref={bccInputRef}
            ariaLabel={t("compose.bccLabel")}
            disabled={isLocked}
            value={data.bcc}
            placeholder={t("compose.bccPlaceholder")}
            onFieldFocus={() => {
              lastFocusTargetRef.current = "bcc";
            }}
            onChange={(next) => emitDirtyChange((prev) => ({ ...prev, bcc: next, dirty: true }))}
          />
        </div>
        <div className="rf-compose-row is-subject">
          <label className="rf-compose-label" htmlFor={`compose-subj-${tabId}`}>
            {t("compose.subjectLabel")}
          </label>
          <input
            ref={subjectInputRef}
            id={`compose-subj-${tabId}`}
            className="rf-compose-input"
            disabled={isLocked}
            value={data.subject}
            onFocus={(e) => {
              lastFocusTargetRef.current = "subject";
              lastSubjectSelectionRef.current = {
                start: e.currentTarget.selectionStart,
                end: e.currentTarget.selectionEnd,
              };
            }}
            onSelect={(e) => {
              lastSubjectSelectionRef.current = {
                start: e.currentTarget.selectionStart,
                end: e.currentTarget.selectionEnd,
              };
            }}
            onChange={(e) => {
              lastSubjectSelectionRef.current = {
                start: e.currentTarget.selectionStart,
                end: e.currentTarget.selectionEnd,
              };
              emitDirtyChange(
                (prev) => ({ ...prev, subject: e.target.value, dirty: true }),
                e.target.value || t("tab.newCompose"),
              );
            }}
            placeholder={t("compose.subjectPlaceholder")}
          />
        </div>
      </div>

      {sendError && (
        <div className="rf-compose-error-bar" role="alert">
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6, minWidth: 0 }}>
            <AlertCircle size={13} strokeWidth={1.7} style={{ flexShrink: 0, color: "var(--status-danger)" }} />
            <span style={{ overflow: "hidden", textOverflow: "ellipsis" }}>
              {sendErrorUnknown
                ? t("compose.sendUnknownBanner", { err: sendError })
                : t("compose.sendErrorBanner", { err: sendError })}
            </span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
            {!sendErrorUnknown && (
              <button
                type="button"
                className="rf-btn-danger"
                style={{ height: 24, fontSize: 11.5 }}
                disabled={sending}
                onClick={() => void retryFailedSend()}
              >
                {t("compose.retrySendBtn")}
              </button>
            )}
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 22, height: 22 }}
              aria-label={t("compose.dismissErrorAria")}
              title={t("compose.dismissErrorAria")}
              onClick={() => {
                setSendError(null);
                setSendErrorUnknown(false);
              }}
            >
              <X size={12} />
            </button>
          </div>
        </div>
      )}

      {missingAttachmentHint && !attachmentHintDismissed && (
        <div className="rf-compose-hint-bar" role="status" aria-live="polite">
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <Paperclip size={13} strokeWidth={1.7} />
            <span>{t("compose.missingAttachBanner")}</span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 24, fontSize: 11.5 }}
              disabled={isLocked}
              onClick={() => fileInputRef.current?.click()}
            >
              {t("compose.missingAttachAddBtn")}
            </button>
            <button
              type="button"
              className="rf-icon-btn"
              style={{ width: 22, height: 22 }}
              aria-label={t("compose.missingAttachDismissBtn")}
              title={t("compose.missingAttachDismissBtn")}
              onClick={() => setAttachmentHintDismissed(true)}
            >
              <X size={12} />
            </button>
          </div>
        </div>
      )}

      {(regularAttachments.length > 0 || inlineAttachments.length > 0) && (
        <div className="rf-attachments rf-attachments-compose">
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
                disabled={isLocked}
                style={{ width: 18, height: 18 }}
                title={t("compose.removeAttachTip")}
                aria-label={t("compose.removeAttachTip")}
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
                disabled={isLocked}
                style={{ width: 18, height: 18 }}
                title={t("compose.removeInlineTip")}
                aria-label={t("compose.removeInlineTip")}
                onClick={() => {
                  if (att.content_id) {
                    removeInlineImageByCid(att.content_id);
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

      <div className="rf-tiptap-toolbar" style={{ flexWrap: "wrap" }}>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.bold ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleBold().run()}
          title={t("compose.fmtBold")}
          aria-label={t("compose.fmtBold")}
        >
          <Bold size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.italic ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleItalic().run()}
          title={t("compose.fmtItalic")}
          aria-label={t("compose.fmtItalic")}
        >
          <Italic size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.underline ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleUnderline().run()}
          title={t("compose.fmtUnderline")}
          aria-label={t("compose.fmtUnderline")}
        >
          <UnderlineIcon size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.strike ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleStrike().run()}
          title={t("compose.fmtStrike")}
          aria-label={t("compose.fmtStrike")}
        >
          <Strikethrough size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.h2 ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleHeading({ level: 2 }).run()}
          title={t("compose.fmtHeading")}
          aria-label={t("compose.fmtHeading")}
        >
          <Heading2 size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.link || linkPopoverOpen ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => {
            const currentHref = (editor?.getAttributes("link").href as string | undefined) ?? "";
            setLinkUrlInput(currentHref);
            setLinkPopoverOpen((v) => !v);
          }}
          title={t("compose.fmtLink")}
          aria-label={t("compose.fmtLink")}
        >
          <Link2 size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.bulletList ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleBulletList().run()}
          title={t("compose.fmtBulletList")}
          aria-label={t("compose.fmtBulletList")}
        >
          <List size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.orderedList ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleOrderedList().run()}
          title={t("compose.fmtOrderedList")}
          aria-label={t("compose.fmtOrderedList")}
        >
          <ListOrdered size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.blockquote ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleBlockquote().run()}
          title={t("compose.fmtQuote")}
          aria-label={t("compose.fmtQuote")}
        >
          <Quote size={13} />
        </button>
        <button
          type="button"
          className={`rf-icon-btn${editorState?.code ? " active" : ""}`}
          disabled={isLocked}
          onClick={() => editor?.chain().focus().toggleCode().run()}
          title={t("compose.fmtCode")}
          aria-label={t("compose.fmtCode")}
        >
          <Code size={13} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          disabled={isLocked}
          onClick={() => editor?.chain().focus().setHorizontalRule().run()}
          title={t("compose.fmtHr")}
          aria-label={t("compose.fmtHr")}
        >
          <Minus size={13} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          disabled={isLocked}
          onClick={() => inlineImageInputRef.current?.click()}
          title={t("compose.fmtImage")}
          aria-label={t("compose.fmtImage")}
        >
          <ImageIcon size={13} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          disabled={isLocked}
          onClick={() => editor?.chain().focus().unsetAllMarks().clearNodes().run()}
          title={t("compose.fmtClear")}
          aria-label={t("compose.fmtClear")}
        >
          <RemoveFormatting size={13} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          disabled={isLocked || !editorState?.canUndo}
          onClick={() => editor?.chain().focus().undo().run()}
          title={t("compose.fmtUndo")}
          aria-label={t("compose.fmtUndo")}
        >
          <Undo2 size={13} />
        </button>
        <button
          type="button"
          className="rf-icon-btn"
          disabled={isLocked || !editorState?.canRedo}
          onClick={() => editor?.chain().focus().redo().run()}
          title={t("compose.fmtRedo")}
          aria-label={t("compose.fmtRedo")}
        >
          <Redo2 size={13} />
        </button>

        {linkPopoverOpen && !isLocked && (
          <div style={{ display: "inline-flex", alignItems: "center", gap: 4, marginLeft: 8 }}>
            <input
              className="rf-input"
              style={{ height: 24, width: 220, fontSize: 12 }}
              value={linkUrlInput}
              onChange={(e) => setLinkUrlInput(e.target.value)}
              placeholder={t("compose.fmtLinkPlaceholder")}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  const href = linkUrlInput.trim();
                  if (/^(?:https?:\/\/|mailto:)/i.test(href)) {
                    editor?.chain().focus().extendMarkRange("link").setLink({ href }).run();
                  } else if (!href) {
                    editor?.chain().focus().extendMarkRange("link").unsetLink().run();
                  }
                  setLinkPopoverOpen(false);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  setLinkPopoverOpen(false);
                }
              }}
            />
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 24, fontSize: 11.5 }}
              onClick={() => {
                const href = linkUrlInput.trim();
                if (/^(?:https?:\/\/|mailto:)/i.test(href)) {
                  editor?.chain().focus().extendMarkRange("link").setLink({ href }).run();
                } else if (!href) {
                  editor?.chain().focus().extendMarkRange("link").unsetLink().run();
                }
                setLinkPopoverOpen(false);
              }}
            >
              {t("compose.fmtLinkApply")}
            </button>
            {editorState?.link && (
              <button
                type="button"
                className="rf-btn-secondary"
                style={{ height: 24, fontSize: 11.5 }}
                onClick={() => {
                  editor?.chain().focus().extendMarkRange("link").unsetLink().run();
                  setLinkPopoverOpen(false);
                }}
              >
                {t("compose.fmtLinkUnlink")}
              </button>
            )}
          </div>
        )}
      </div>

      <div
        className="rf-tiptap-editor"
        onPaste={(e) => {
          if (isLocked) {
            e.preventDefault();
            return;
          }
          const items = Array.from(e.clipboardData?.items ?? []);
          const imageFiles: File[] = [];
          const otherFiles: File[] = [];
          for (const item of items) {
            if (item.kind !== "file") continue;
            const file = item.getAsFile();
            if (!file) continue;
            if (RASTER_IMAGE_TYPES.has(file.type.toLowerCase())) {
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

      {data.quotedHtml && data.quotedHtml.trim().length > 0 && (
        <div className="rf-preserved-quote-card">
          <div className="rf-preserved-quote-bar">
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 24, fontSize: 11.5 }}
              onClick={() => setQuoteExpanded((v) => !v)}
            >
              {quoteExpanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
              <span>{t("compose.preservedQuoteLabel")}</span>
              <span>· {quoteExpanded ? t("compose.quoteCollapse") : t("compose.quoteExpand")}</span>
            </button>
            <div style={{ display: "inline-flex", gap: 6 }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={isLocked}
                style={{ height: 24, fontSize: 11.5 }}
                onClick={() => {
                  if (!editor || !data.quotedHtml) return;
                  const safeQuote = stripTrackingPixelsFromHtml(data.quotedHtml, blockTrackingPixels);
                  const combined = `${editor.getHTML()}${safeQuote}`;
                  editor.commands.setContent(combined, { emitUpdate: false });
                  emitDirtyChange((prev) => ({
                    ...prev,
                    htmlBody: editor.getHTML(),
                    textBody: editor.getText(),
                    quotedHtml: "",
                    dirty: true,
                  }));
                }}
              >
                {t("compose.quoteEditInline")}
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                disabled={isLocked}
                style={{ width: 24, height: 24 }}
                title={t("compose.quoteRemove")}
                aria-label={t("compose.quoteRemove")}
                onClick={() =>
                  emitDirtyChange((prev) => ({
                    ...prev,
                    quotedHtml: "",
                    dirty: true,
                  }))
                }
              >
                <Trash2 size={12} />
              </button>
            </div>
          </div>
          {quoteExpanded && (
            <iframe
              ref={quoteIframeRef}
              className="rf-preserved-quote-frame"
              title={t("compose.preservedQuoteLabel")}
              sandbox="allow-same-origin"
              srcDoc={quotePreviewDoc}
              onLoad={() => {
                quoteLinkCleanupRef.current?.();
                quoteLinkCleanupRef.current = bindSandboxedPreviewLinkInterceptor(
                  quoteIframeRef.current,
                  t,
                  (to, subject, extra) =>
                    extra
                      ? onMailtoRef.current?.(to, subject, extra)
                      : onMailtoRef.current?.(to, subject),
                );
              }}
            />
          )}
        </div>
      )}
        </div>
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
          handleSend(false, false, false, null);
        }}
      />

      <ConfirmDialog
        open={Boolean(confirmMissingSigImg)}
        title={t("compose.missingSigImgTitle")}
        description={t("compose.missingSigImgDesc", { count: confirmMissingSigImg?.count ?? 0 })}
        cancelLabel={t("compose.missingSigImgGoBack")}
        secondaryLabel={t("compose.missingSigImgEditBtn")}
        confirmLabel={t("compose.missingSigImgSendAnyway")}
        initialFocus="cancel"
        onCancel={() => setConfirmMissingSigImg(null)}
        onSecondary={() => {
          setConfirmMissingSigImg(null);
          if (!editor) return;
          let active: SignatureBlockAttrs | null = null;
          editor.state.doc.descendants((node) => {
            if (node.type.name === "signatureBlock" && !active) {
              active = {
                sigId: String(node.attrs.sigId ?? ""),
                rawHtml: String(node.attrs.rawHtml ?? ""),
                includeSeparator: Boolean(node.attrs.includeSeparator),
                customized: Boolean(node.attrs.customized),
              };
            }
          });
          if (active) {
            const cur = active as SignatureBlockAttrs;
            setSigEditModal({
              sigId: cur.sigId,
              rawHtml: cur.rawHtml,
              includeSeparator: cur.includeSeparator,
              sessionKey: `override_${Date.now()}`,
            });
          }
        }}
        onConfirm={() => {
          const carriedScheduleTs = confirmMissingSigImg?.scheduleTs ?? null;
          setConfirmMissingSigImg(null);
          handleSend(false, false, true, carriedScheduleTs);
        }}
      />

      <ConfirmDialog
        open={Boolean(confirmMissingAttach)}
        title={t("compose.missingAttachDialogTitle")}
        description={t("compose.missingAttachDialogDesc")}
        cancelLabel={t("compose.keepEditing")}
        secondaryLabel={t("compose.missingAttachAddBtn")}
        confirmLabel={t("compose.missingAttachSendAnyway")}
        initialFocus="cancel"
        onCancel={() => setConfirmMissingAttach(null)}
        onSecondary={() => {
          setConfirmMissingAttach(null);
          fileInputRef.current?.click();
        }}
        onConfirm={() => {
          const carriedScheduleTs = confirmMissingAttach?.scheduleTs ?? null;
          setConfirmMissingAttach(null);
          handleSend(true, false, true, carriedScheduleTs);
        }}
      />

      {sigEditModal && (
        <div
          className="rf-modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={t("compose.editThisEmailSigTitle")}
          onKeyDown={(e) => {
            if (e.key === "Escape") setSigEditModal(null);
          }}
        >
          <div className="rf-modal rf-sig-override-modal">
            <div className="rf-modal-header">
              <div>
                <h3 style={{ margin: 0, fontSize: 15, fontWeight: 600 }}>
                  {t("compose.editThisEmailSigTitle")}
                </h3>
                <div style={{ fontSize: 12, color: "var(--ink-tertiary)", marginTop: 2 }}>
                  {t("compose.editThisEmailSigDesc")}
                </div>
              </div>
              <button
                type="button"
                className="rf-icon-btn"
                aria-label={t("common.close")}
                onClick={() => setSigEditModal(null)}
              >
                <X size={14} />
              </button>
            </div>
            <div className="rf-modal-body" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <label className="rf-inline-check">
                <input
                  type="checkbox"
                  checked={sigEditModal.includeSeparator}
                  onChange={(e) =>
                    setSigEditModal((prev) =>
                      prev ? { ...prev, includeSeparator: e.target.checked } : null,
                    )
                  }
                />
                <span>{t("sig.includeSeparatorCheck")}</span>
              </label>
              <RichSignatureEditor
                value={sigEditModal.rawHtml}
                sessionKey={sigEditModal.sessionKey}
                includeSeparator={sigEditModal.includeSeparator}
                minHeightPx={180}
                onChangeHtml={(next) =>
                  setSigEditModal((prev) => (prev ? { ...prev, rawHtml: next } : null))
                }
              />
            </div>
            <div className="rf-modal-footer">
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => setSigEditModal(null)}
              >
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="rf-btn-primary"
                onClick={() => {
                  if (!editor || !sigEditModal) return;
                  void api
                    .sanitizeSignatureHtml(sigEditModal.rawHtml)
                    .then((res) => {
                      replaceSignatureNodeInEditor(editor, {
                        sigId: sigEditModal.sigId,
                        rawHtml: res.html_body,
                        includeSeparator: sigEditModal.includeSeparator,
                        customized: true,
                      });
                      setSigEditModal(null);
                    })
                    .catch((err) => toast.error(String(err)));
                }}
              >
                {t("compose.applyThisEmailSigBtn")}
              </button>
            </div>
          </div>
        </div>
      )}

      <ScheduleTimeModal
        open={scheduleCustomOpen}
        mode="schedule_send"
        busy={sending}
        onCancel={() => setScheduleCustomOpen(false)}
        onConfirm={(ts) => {
          setScheduleCustomOpen(false);
          handleSend(false, false, false, ts);
        }}
      />

      <ScheduleTimeModal
        open={followupCustomOpen}
        mode="followup"
        initialTimestampSec={data.followupRemindAt ?? null}
        onCancel={() => setFollowupCustomOpen(false)}
        onConfirm={(ts) => {
          setFollowupCustomOpen(false);
          editSeqRef.current += 1;
          onChange((prev) => ({
            ...prev,
            followupDelaySecs: null,
            followupRemindAt: ts,
            dirty: true,
          }));
        }}
      />

      <ConfirmDialog
        open={Boolean(outgoingWarnDialog)}
        title={t("compose.outgoingWarnTitle")}
        description={
          outgoingWarnDialog
            ? outgoingWarnDialog.checkError
              ? t("compose.outgoingWarnCheckFailed", { err: outgoingWarnDialog.checkError })
              : outgoingWarnDialog.warnings
                  .map((w) => formatOutgoingWarning(w, t))
                  .join("\n")
            : ""
        }
        cancelLabel={t("compose.outgoingWarnCancelBtn")}
        confirmLabel={t("compose.outgoingWarnSendAnywayBtn")}
        confirmDanger
        onCancel={() => {
          setOutgoingWarnDialog(null);
        }}
        onConfirm={() => {
          const carriedScheduleTs = outgoingWarnDialog?.scheduleTs ?? null;
          setOutgoingWarnDialog(null);
          handleSend(true, true, true, carriedScheduleTs);
        }}
      />
    </div>
  );
}

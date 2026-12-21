import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import DOMPurify from "dompurify";
import {
  Archive,
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  ExternalLink,
  Eye,
  FileCode,
  FileDown,
  FolderDown,
  Forward,
  MailOpen,
  Maximize2,
  Paperclip,
  Printer,
  Reply,
  ReplyAll,
  ShieldAlert,
  Star,
  Sun,
  Tag,
  Trash2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import type { AttachmentMeta, LabelWithCounts, RenderedMessage, ResolvedTheme, ThreadItem } from "../types";
import { buildReplySubject, formatSize } from "../utils/mail";
import { AttachmentPreviewModal } from "./AttachmentPreviewModal";
import { ConfirmDialog } from "./ConfirmDialog";

interface ReadingPaneProps {
  detail: RenderedMessage | null;
  loading?: boolean;
  error?: string | null;
  allLabels: LabelWithCounts[];
  trustedSenders: string[];
  resolvedTheme: ResolvedTheme;
  fontSize: number;
  collapseQuotesDefault?: boolean;
  confirmShortcutSend?: boolean;
  conversationMode?: boolean;
  highlightQuery?: string;
  isStandaloneTab?: boolean;
  labelMenuTrigger?: number;
  onZoom: (delta: number) => void;
  onSelectMessage: (id: string) => void;
  onOpenInTab?: (id: string, subject: string) => void;
  onViewSource?: (detail: RenderedMessage) => void;
  onReply: (mode: "reply" | "reply_all" | "forward", detail: RenderedMessage) => void;
  onMailto: (to: string, subject?: string) => void;
  onQuickSend: (detail: RenderedMessage, text: string) => Promise<void>;
  onPopOutQuickReply?: (detail: RenderedMessage, text: string) => void;
  onTrustSender: (senderAddr: string) => Promise<void>;
  onToggleStar: (id: string, starred: boolean) => void;
  onToggleRead: (id: string, read: boolean) => void;
  onToggleLabel: (messageId: string, labelName: string, attach: boolean) => Promise<void>;
  onClickLabelFilter: (labelName: string) => void;
  onMoveRole: (id: string, role: "archive" | "trash") => void;
}

function formatDateTime(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function extractHighlightTerms(rawQuery: string): string[] {
  const cleaned = rawQuery
    .replace(/\b(?:from|to|cc|subject|folder|label|after|before|has|is):(?:"[^"]*"|\S+)/gi, " ")
    .replace(/(?:^|\s)-\S+/g, " ")
    .replace(/["']/g, " ")
    .trim();
  if (!cleaned) return [];
  const terms = cleaned
    .split(/\s+/)
    .map((t) => t.trim())
    .filter((t) => t.length >= 1);
  return Array.from(new Set(terms)).slice(0, 8);
}

export function applyTextNodeHighlights(html: string, terms: string[]): string {
  if (terms.length === 0) return html;
  try {
    const doc = new DOMParser().parseFromString(html, "text/html");
    const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    const regex = new RegExp(`(${escaped.join("|")})`, "gi");
    const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
    const textNodes: Text[] = [];
    let current = walker.nextNode();
    while (current) {
      const parentTag = current.parentElement?.tagName;
      if (
        parentTag !== "SCRIPT" &&
        parentTag !== "STYLE" &&
        parentTag !== "MARK" &&
        current.nodeValue &&
        regex.test(current.nodeValue)
      ) {
        textNodes.push(current as Text);
      }
      regex.lastIndex = 0;
      current = walker.nextNode();
    }
    for (const node of textNodes) {
      const val = node.nodeValue ?? "";
      regex.lastIndex = 0;
      const parts = val.split(regex);
      if (parts.length <= 1) continue;
      const frag = doc.createDocumentFragment();
      parts.forEach((part, idx) => {
        if (!part) return;
        if (idx % 2 === 1) {
          const mark = doc.createElement("mark");
          mark.className = "rf-hl";
          mark.textContent = part;
          frag.appendChild(mark);
        } else {
          frag.appendChild(doc.createTextNode(part));
        }
      });
      node.parentNode?.replaceChild(frag, node);
    }
    return doc.body.innerHTML;
  } catch {
    return html;
  }
}

export function buildSandboxedSrcDoc(
  bodyHtml: string,
  fontSize: number,
  darkPaper: boolean,
  collapseQuotes: boolean,
  highlightTerms: string[] = [],
): string {
  let clean = DOMPurify.sanitize(bodyHtml, {
    USE_PROFILES: { html: true },
    FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
    FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
  });
  if (highlightTerms.length > 0) {
    clean = applyTextNodeHighlights(clean, highlightTerms);
  }
  const bg = darkPaper ? "#191919" : "#ffffff";
  const fg = darkPaper ? "#eaeaea" : "#161616";
  const muted = darkPaper ? "#adadad" : "#666666";
  const border = darkPaper ? "#2c2c2c" : "#e4e4e4";
  const linkColor = darkPaper ? "#78a6f2" : "#2e64c5";
  const markBg = darkPaper ? "#664d03" : "#fef08a";
  const markFg = darkPaper ? "#fff8dc" : "#161616";
  const quoteDisplay = collapseQuotes ? "display: none;" : "";
  const darkTableFix = darkPaper
    ? `html { color-scheme: dark; }
  table, tr, td, th, thead, tbody { background-color: transparent !important; color: ${fg} !important; border-color: ${border} !important; }
  th { background-color: #242424 !important; font-weight: 600; }`
    : `html { color-scheme: light; }`;

  return `<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid:; style-src 'unsafe-inline';" />
<style>
  ${darkTableFix}
  html, body { margin: 0; padding: 0; background: ${bg}; color: ${fg}; }
  body { padding: 16px 20px; font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif; font-size: ${fontSize}px; line-height: 1.65; word-break: break-word; }
  a { color: ${linkColor}; text-decoration: underline; }
  img { max-width: 100%; height: auto; }
  table { border-color: ${border}; }
  blockquote { margin: 12px 0; padding: 6px 12px; border-left: 2px solid ${border}; color: ${muted}; ${quoteDisplay} }
  mark.rf-hl { background: ${markBg}; color: ${markFg}; padding: 0 2px; border-radius: 2px; }
  code { font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.92em; padding: 1px 4px; border-radius: 3px; background: ${darkPaper ? "#242424" : "#f2f2f2"}; }
</style>
</head>
<body>${clean}</body>
</html>`;
}

export function prepareBodyHtmlWithRemoteImages(
  sanitizedHtml: string | null,
  textBody: string,
  shouldLoadRemote: boolean,
  resolvedImages: Record<string, string>,
): { html: string; isPlainText: boolean } {
  if (!sanitizedHtml) {
    const escaped = textBody
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/\n/g, "<br/>");
    return { html: `<p>${escaped}</p>`, isPlainText: true };
  }
  try {
    const doc = new DOMParser().parseFromString(sanitizedHtml, "text/html");
    doc.querySelectorAll("img[src]").forEach((img) => {
      const origSrc = (img.getAttribute("src") ?? "").trim();
      if (!/^https?:\/\//i.test(origSrc)) return;
      const resolved = shouldLoadRemote ? resolvedImages[origSrc] : undefined;
      if (resolved) {
        img.setAttribute("src", resolved);
      } else {
        img.removeAttribute("src");
        if (!img.getAttribute("alt")) {
          img.setAttribute("alt", "[已拦截远程图片]");
        }
      }
    });
    return { html: doc.body.innerHTML, isPlainText: false };
  } catch {
    return { html: sanitizedHtml, isPlainText: false };
  }
}

export function safeEmlFilename(subject: string, id: string): string {
  const clean = subject.replace(/[<>:"/\\|?*]/g, "_").trim().slice(0, 60);
  return `${clean || id}.eml`;
}

interface AttachmentStripProps {
  messageId: string;
  attachments: AttachmentMeta[];
  strokeW: number;
  onPreview: (messageId: string, att: AttachmentMeta) => void;
}

function AttachmentStrip({ messageId, attachments, strokeW, onPreview }: AttachmentStripProps) {
  if (attachments.length === 0) return null;

  const handleSaveAs = async (att: AttachmentMeta) => {
    try {
      const dest = await api.pickSaveAttachmentPath(att.filename);
      if (!dest) return;
      const saved = await api.extractAttachmentToPath(messageId, att.part_index, dest);
      toast.success(`已保存附件至 ${saved}`);
    } catch (err) {
      toast.error(`另存附件失败：${String(err)}`);
    }
  };

  const handleSaveAll = async () => {
    try {
      const dir = await api.pickDirectory("选择保存全部附件的目录");
      if (!dir) return;
      const paths = await api.extractAllAttachmentsToDir(messageId, dir);
      toast.success(`已保存全部 ${paths.length} 个附件至 ${dir}`);
    } catch (err) {
      toast.error(`批量保存附件失败：${String(err)}`);
    }
  };

  return (
    <div className="rf-attachments">
      {attachments.map((att) => (
        <div key={att.id} className="rf-attach-chip-group">
          <button
            type="button"
            className="rf-attach-chip-main"
            onClick={() => onPreview(messageId, att)}
            title="点击预览附件"
          >
            <Paperclip size={12} strokeWidth={strokeW} />
            <span style={{ maxWidth: 180, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
              {att.filename}
            </span>
            <span className="tabular" style={{ color: "var(--ink-tertiary)" }}>
              {formatSize(att.size_bytes)}
            </span>
          </button>
          <button
            type="button"
            className="rf-attach-chip-act"
            onClick={() => onPreview(messageId, att)}
            title="预览"
            aria-label={`预览 ${att.filename}`}
          >
            <Eye size={11} />
          </button>
          <button
            type="button"
            className="rf-attach-chip-act"
            onClick={() => {
              void api
                .extractAttachment(messageId, att.part_index, att.filename)
                .then((dest) => toast.success(`已下载至 ${dest}`))
                .catch((err) => toast.error(`下载附件失败：${String(err)}`));
            }}
            title="快速下载至 Downloads"
            aria-label={`下载 ${att.filename}`}
          >
            <Download size={11} />
          </button>
          <button
            type="button"
            className="rf-attach-chip-act"
            onClick={() => void handleSaveAs(att)}
            title="另存为…"
            aria-label={`另存为 ${att.filename}`}
          >
            <FileDown size={11} />
          </button>
        </div>
      ))}
      {attachments.length > 1 && (
        <button type="button" className="rf-btn-secondary" style={{ height: 26, fontSize: 11.5 }} onClick={() => void handleSaveAll()}>
          <FolderDown size={12} />
          <span>全部保存 ({attachments.length})</span>
        </button>
      )}
    </div>
  );
}

interface StackedThreadCardProps {
  item: ThreadItem;
  expanded: boolean;
  isCurrent: boolean;
  fontSize: number;
  darkPaper: boolean;
  collapseQuotes: boolean;
  highlightTerms: string[];
  strokeW: number;
  shouldLoadRemote: boolean;
  resolvedImages: Record<string, string>;
  onToggleExpand: () => void;
  onReplyItem: (mode: "reply" | "reply_all" | "forward", item: ThreadItem) => void;
  onViewSourceItem?: (item: ThreadItem) => void;
  onExportEml: (messageId: string, subject: string) => void;
  onPreviewAttachment: (messageId: string, att: AttachmentMeta) => void;
  onBindIframeEvents: (iframe: HTMLIFrameElement | null, autoResize: boolean) => void;
}

function StackedThreadCard({
  item,
  expanded,
  isCurrent,
  fontSize,
  darkPaper,
  collapseQuotes,
  highlightTerms,
  strokeW,
  shouldLoadRemote,
  resolvedImages,
  onToggleExpand,
  onReplyItem,
  onViewSourceItem,
  onExportEml,
  onPreviewAttachment,
  onBindIframeEvents,
}: StackedThreadCardProps) {
  const cardIframeRef = useRef<HTMLIFrameElement | null>(null);
  const srcDoc = useMemo(() => {
    if (!expanded) return "";
    const { html, isPlainText } = prepareBodyHtmlWithRemoteImages(
      item.sanitized_html,
      item.text_body,
      shouldLoadRemote,
      resolvedImages,
    );
    return buildSandboxedSrcDoc(html, fontSize, darkPaper, isPlainText ? false : collapseQuotes, highlightTerms);
  }, [expanded, item.sanitized_html, item.text_body, shouldLoadRemote, resolvedImages, fontSize, darkPaper, collapseQuotes, highlightTerms]);

  return (
    <article className={`rf-conv-card${expanded ? " expanded" : ""}${isCurrent ? " current" : ""}`}>
      <div
        className="rf-conv-card-head"
        role="button"
        tabIndex={0}
        aria-expanded={expanded}
        onClick={onToggleExpand}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onToggleExpand();
          }
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0, flex: 1 }}>
          {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          {!item.header.is_read && <span className="rf-unread-dot" aria-label="未读" />}
          <strong style={{ fontSize: 12.5, flexShrink: 0 }}>{item.header.from_name || item.header.from_addr}</strong>
          {!expanded && (
            <span
              style={{
                fontSize: 12,
                color: "var(--ink-secondary)",
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
              }}
            >
              {item.header.snippet}
            </span>
          )}
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
          {item.attachments.length > 0 && (
            <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", display: "inline-flex", alignItems: "center", gap: 2 }}>
              <Paperclip size={11} />
              {item.attachments.length}
            </span>
          )}
          <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
            {formatDateTime(item.header.date_ts)}
          </span>
        </div>
      </div>

      {expanded && (
        <div className="rf-conv-card-body">
          <div className="rf-conv-card-subbar">
            <div style={{ fontSize: 11.5, color: "var(--ink-secondary)", display: "flex", flexWrap: "wrap", gap: 8 }}>
              <span>发件人：{item.header.from_addr}</span>
              <span>收件人：{item.header.to_addrs}</span>
              {item.header.cc_addrs && <span>抄送：{item.header.cc_addrs}</span>}
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
              <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title="回复此封" onClick={() => onReplyItem("reply", item)}>
                <Reply size={12} strokeWidth={strokeW} />
              </button>
              <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title="全部回复" onClick={() => onReplyItem("reply_all", item)}>
                <ReplyAll size={12} strokeWidth={strokeW} />
              </button>
              <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title="转发此封" onClick={() => onReplyItem("forward", item)}>
                <Forward size={12} strokeWidth={strokeW} />
              </button>
              {onViewSourceItem && (
                <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title="查看原始源码" onClick={() => onViewSourceItem(item)}>
                  <FileCode size={12} strokeWidth={strokeW} />
                </button>
              )}
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 24, height: 24 }}
                title="导出为 .eml"
                onClick={() => onExportEml(item.header.id, item.header.subject)}
              >
                <FileDown size={12} strokeWidth={strokeW} />
              </button>
            </div>
          </div>

          {item.attachments.length > 0 && (
            <div style={{ padding: "6px 14px", borderBottom: "1px solid var(--edge)" }}>
              <AttachmentStrip
                messageId={item.header.id}
                attachments={item.attachments}
                strokeW={strokeW}
                onPreview={onPreviewAttachment}
              />
            </div>
          )}

          <iframe
            ref={cardIframeRef}
            className={`rf-conv-iframe${darkPaper ? " dark-paper" : ""}`}
            title={`会话邮件 ${item.header.subject}`}
            sandbox="allow-same-origin"
            srcDoc={srcDoc}
            onLoad={() => onBindIframeEvents(cardIframeRef.current, true)}
          />
        </div>
      )}
    </article>
  );
}

export function ReadingPane({
  detail,
  loading = false,
  error = null,
  allLabels,
  trustedSenders,
  resolvedTheme,
  fontSize,
  collapseQuotesDefault = true,
  confirmShortcutSend = false,
  conversationMode = false,
  highlightQuery = "",
  isStandaloneTab = false,
  labelMenuTrigger = 0,
  onZoom,
  onSelectMessage,
  onOpenInTab,
  onViewSource,
  onReply,
  onMailto,
  onQuickSend,
  onPopOutQuickReply,
  onTrustSender,
  onToggleStar,
  onToggleRead,
  onToggleLabel,
  onClickLabelFilter,
  onMoveRole,
}: ReadingPaneProps) {
  const [darkSafePaper, setDarkSafePaper] = useState(false);
  const [collapseQuotes, setCollapseQuotes] = useState(collapseQuotesDefault);
  const [showThreadList, setShowThreadList] = useState(true);
  const [expandedCards, setExpandedCards] = useState<Record<string, boolean>>({});
  const [labelMenuOpen, setLabelMenuOpen] = useState(false);
  const [quickLabelInput, setQuickLabelInput] = useState("");
  const [quickReply, setQuickReply] = useState("");
  const [sendingQuick, setSendingQuick] = useState(false);
  const [confirmQuickSendOpen, setConfirmQuickSendOpen] = useState(false);
  const [allowRemoteForMsg, setAllowRemoteForMsg] = useState(false);
  const [resolvedImages, setResolvedImages] = useState<Record<string, string>>({});
  const [loadingRemote, setLoadingRemote] = useState(false);
  const [previewTarget, setPreviewTarget] = useState<{ messageId: string; att: AttachmentMeta } | null>(null);
  const draftTimerRef = useRef<number | null>(null);
  const hadQuickDraftRef = useRef(false);
  const quickEditedRef = useRef(false);
  const quickLabelInputRef = useRef<HTMLInputElement | null>(null);
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const onMailtoRef = useRef(onMailto);
  onMailtoRef.current = onMailto;
  const strokeW = resolvedTheme === "dark" ? 1.8 : 1.65;

  const isStackedConv = Boolean(conversationMode && detail && detail.thread.length > 1);
  const highlightTerms = useMemo(() => extractHighlightTerms(highlightQuery), [highlightQuery]);

  // Initialize stacked conversation card expansion: unread + selected + latest expanded; older read collapsed.
  useEffect(() => {
    if (!detail || !conversationMode || detail.thread.length <= 1) {
      setExpandedCards({});
      return;
    }
    const next: Record<string, boolean> = {};
    detail.thread.forEach((item, idx) => {
      const isLatest = idx === detail.thread.length - 1;
      const isCurrent = item.header.id === detail.header.id;
      next[item.header.id] = isLatest || isCurrent || !item.header.is_read;
    });
    setExpandedCards(next);
  }, [detail?.header.thread_id, detail?.header.id, detail?.thread.length, conversationMode]);

  useEffect(() => {
    setCollapseQuotes(collapseQuotesDefault);
  }, [detail?.header.id, collapseQuotesDefault]);

  useEffect(() => {
    if (labelMenuTrigger <= 0 || !detail) return;
    setLabelMenuOpen(true);
    window.setTimeout(() => quickLabelInputRef.current?.focus(), 0);
  }, [labelMenuTrigger, detail]);

  useEffect(() => {
    setQuickReply("");
    setLabelMenuOpen(false);
    setAllowRemoteForMsg(false);
    setResolvedImages({});
    setLoadingRemote(false);
    hadQuickDraftRef.current = false;
    quickEditedRef.current = false;

    const msgId = detail?.header.id;
    if (!msgId) return;
    let cancelled = false;
    void api
      .getDraft(`qr_${msgId}`)
      .then((draft) => {
        if (!cancelled && draft && draft.text_body.trim().length > 0 && !quickEditedRef.current) {
          hadQuickDraftRef.current = true;
          setQuickReply(draft.text_body);
        }
      })
      .catch(() => {
        // ignore draft restore errors
      });
    return () => {
      cancelled = true;
    };
  }, [detail?.header.id]);

  // 200ms debounced Quick Reply draft autosave / cleanup
  useEffect(() => {
    if (!detail) return;
    if (draftTimerRef.current) window.clearTimeout(draftTimerRef.current);
    const trimmed = quickReply.trim();
    if (trimmed.length === 0) {
      if (!hadQuickDraftRef.current) return;
      draftTimerRef.current = window.setTimeout(() => {
        hadQuickDraftRef.current = false;
        void api.deleteDraft(`qr_${detail.header.id}`).catch(() => {});
      }, 200);
      return () => {
        if (draftTimerRef.current) window.clearTimeout(draftTimerRef.current);
      };
    }
    draftTimerRef.current = window.setTimeout(() => {
      hadQuickDraftRef.current = true;
      void api.saveDraft({
        id: `qr_${detail.header.id}`,
        account_id: detail.header.account_id,
        to_addrs: detail.reply_to?.trim() || detail.header.from_addr,
        subject: buildReplySubject(detail.header.subject, "reply"),
        text_body: quickReply,
        in_reply_to: detail.header.rfc_message_id,
      });
    }, 200);
    return () => {
      if (draftTimerRef.current) window.clearTimeout(draftTimerRef.current);
    };
  }, [detail, quickReply]);

  const effectiveDarkPaper = resolvedTheme === "dark" && !darkSafePaper;

  const hasQuote = useMemo(() => {
    if (!detail) return false;
    if (isStackedConv) {
      return detail.thread.some((item) => item.sanitized_html?.includes("<blockquote"));
    }
    return Boolean(detail.sanitized_html?.includes("<blockquote"));
  }, [detail, isStackedConv]);

  const trustedSet = useMemo(
    () => new Set(trustedSenders.map((s) => s.trim().toLowerCase()).filter(Boolean)),
    [trustedSenders],
  );

  const isSenderTrusted = useCallback(
    (addr: string | undefined) => Boolean(addr && trustedSet.has(addr.trim().toLowerCase())),
    [trustedSet],
  );

  const remoteImageAnalysis = useMemo(() => {
    const empty = {
      allowedUrls: [] as string[],
      blockedUrls: [] as string[],
      blockedSenders: [] as string[],
    };
    if (!detail) return empty;
    const sources: Array<{ fromAddr: string; html: string }> = isStackedConv
      ? detail.thread
          .filter((t) => Boolean(t.sanitized_html))
          .map((t) => ({ fromAddr: t.header.from_addr, html: t.sanitized_html as string }))
      : detail.sanitized_html
        ? [{ fromAddr: detail.header.from_addr, html: detail.sanitized_html }]
        : [];
    const allowedSet = new Set<string>();
    const blockedSet = new Set<string>();
    const blockedSenderMap = new Map<string, string>();
    for (const srcItem of sources) {
      const itemAllowed = allowRemoteForMsg || isSenderTrusted(srcItem.fromAddr);
      let hasRemoteInItem = false;
      try {
        const doc = new DOMParser().parseFromString(srcItem.html, "text/html");
        doc.querySelectorAll("img[src]").forEach((img) => {
          const src = (img.getAttribute("src") ?? "").trim();
          if (/^https?:\/\//i.test(src)) {
            hasRemoteInItem = true;
            if (itemAllowed) {
              allowedSet.add(src);
            } else {
              blockedSet.add(src);
            }
          }
        });
      } catch {
        // ignore parse errors
      }
      if (hasRemoteInItem && !itemAllowed && srcItem.fromAddr.trim()) {
        const key = srcItem.fromAddr.trim().toLowerCase();
        if (!blockedSenderMap.has(key)) {
          blockedSenderMap.set(key, srcItem.fromAddr.trim());
        }
      }
    }
    return {
      allowedUrls: Array.from(allowedSet),
      blockedUrls: Array.from(blockedSet),
      blockedSenders: Array.from(blockedSenderMap.values()),
    };
  }, [detail, isStackedConv, allowRemoteForMsg, isSenderTrusted]);

  const senderTrusted = isSenderTrusted(detail?.header.from_addr);
  const shouldLoadRemote = remoteImageAnalysis.allowedUrls.length > 0;
  const shouldLoadSingleRemote = Boolean(
    detail && (allowRemoteForMsg || senderTrusted) && remoteImageAnalysis.allowedUrls.length > 0,
  );

  useEffect(() => {
    if (!shouldLoadRemote) return;
    let cancelled = false;
    setLoadingRemote(true);
    void api
      .fetchRemoteImages(remoteImageAnalysis.allowedUrls)
      .then((map) => {
        if (!cancelled) setResolvedImages(map);
      })
      .catch((err) => {
        if (!cancelled) toast.error(`加载远程图片失败：${String(err)}`);
      })
      .finally(() => {
        if (!cancelled) setLoadingRemote(false);
      });
    return () => {
      cancelled = true;
    };
  }, [shouldLoadRemote, remoteImageAnalysis.allowedUrls]);

  const srcDoc = useMemo(() => {
    if (!detail || isStackedConv) return "";
    const { html, isPlainText } = prepareBodyHtmlWithRemoteImages(
      detail.sanitized_html,
      detail.text_body,
      shouldLoadSingleRemote,
      resolvedImages,
    );
    return buildSandboxedSrcDoc(html, fontSize, effectiveDarkPaper, isPlainText ? false : collapseQuotes, highlightTerms);
  }, [detail, isStackedConv, fontSize, effectiveDarkPaper, collapseQuotes, shouldLoadSingleRemote, resolvedImages, highlightTerms]);

  const bindIframeEvents = useCallback((iframe: HTMLIFrameElement | null, autoResize: boolean) => {
    try {
      const doc = iframe?.contentDocument;
      if (!doc) return;
      if (autoResize && iframe) {
        const updateHeight = () => {
          const h = Math.max(doc.documentElement.scrollHeight, doc.body?.scrollHeight ?? 0, 90);
          iframe.style.height = `${Math.min(h + 8, 3000)}px`;
        };
        updateHeight();
        window.setTimeout(updateHeight, 120);
      }

      const handleAnchorEvent = (evt: MouseEvent) => {
        if (evt.type === "auxclick" && evt.button === 2) return;
        const target = evt.target as HTMLElement | null;
        const anchor = target?.closest("a") as HTMLAnchorElement | null;
        if (!anchor) return;
        const href = (anchor.getAttribute("href") ?? anchor.href ?? "").trim();
        if (!href) return;
        evt.preventDefault();
        evt.stopPropagation();

        if (href.toLowerCase().startsWith("mailto:")) {
          try {
            const parsed = new URL(href);
            onMailtoRef.current(
              decodeURIComponent(parsed.pathname),
              parsed.searchParams.get("subject") ?? undefined,
            );
          } catch {
            toast.error("无法解析 mailto 链接");
          }
          return;
        }
        try {
          const parsed = new URL(href);
          if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
            toast.error(`已拦截非安全协议链接：${parsed.protocol}`);
            return;
          }
          void api.openExternalUrl(parsed.toString()).catch((err) => {
            toast.error(`链接已拦截：${String(err)}`);
          });
        } catch {
          toast.error("已拦截无效外链");
        }
      };
      doc.addEventListener("click", handleAnchorEvent, true);
      doc.addEventListener("auxclick", handleAnchorEvent, true);

      const handleIframeKeyDown = (evt: KeyboardEvent) => {
        const t = evt.target as HTMLElement | null;
        if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable)) {
          return;
        }
        const ctrl = evt.ctrlKey || evt.metaKey;
        const lower = evt.key.toLowerCase();
        const isSingleKey =
          !ctrl &&
          !evt.altKey &&
          (["j", "k", "r", "a", "f", "s", "e", "l", "c", "o", "/", "#", "?"].includes(lower) ||
            ["Delete", "Backspace", "Escape", "F3", "F5", "F9", "Insert", "Enter"].includes(evt.key) ||
            (evt.shiftKey && evt.key === "Delete"));
        const isAppModifier =
          (ctrl && !evt.altKey && ["k", "w", "n", "r", "q", "u", "e", "f", "p", "tab", ","].includes(lower)) ||
          (ctrl && !evt.altKey && /^[1-9]$/.test(evt.key)) ||
          (ctrl && !evt.altKey && evt.shiftKey && ["l", "r", ">", ".", "<", ","].includes(lower)) ||
          (ctrl && evt.altKey && lower === "u");
        if (!isSingleKey && !isAppModifier) return;

        const forwarded = new KeyboardEvent("keydown", {
          key: evt.key,
          code: evt.code,
          ctrlKey: evt.ctrlKey,
          metaKey: evt.metaKey,
          shiftKey: evt.shiftKey,
          altKey: evt.altKey,
          bubbles: true,
          cancelable: true,
        });
        window.dispatchEvent(forwarded);
        if (forwarded.defaultPrevented) {
          evt.preventDefault();
          evt.stopPropagation();
        }
      };
      doc.addEventListener("keydown", handleIframeKeyDown);
    } catch {
      // Sandboxed iframe blocks cross-origin navigation by default.
    }
  }, []);

  const handleExportEml = useCallback(async (messageId: string, subject: string) => {
    try {
      const dest = await api.pickSaveEmlPath(safeEmlFilename(subject, messageId));
      if (!dest) return;
      const saved = await api.exportMessageEml(messageId, dest);
      toast.success(`已导出 .eml 至 ${saved}`);
    } catch (err) {
      toast.error(`导出 .eml 失败：${String(err)}`);
    }
  }, []);

  const handlePrint = useCallback(() => {
    if (!detail) return;
    try {
      if (!isStackedConv && iframeRef.current?.contentWindow) {
        iframeRef.current.contentWindow.focus();
        iframeRef.current.contentWindow.print();
        return;
      }
    } catch {
      // fall back to window.print()
    }
    window.print();
  }, [detail, isStackedConv]);

  // Ctrl+P prints the currently displayed message
  useEffect(() => {
    if (!detail) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        handlePrint();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [detail, handlePrint]);

  const handleQuickReplySubmit = async () => {
    if (!detail || !quickReply.trim() || sendingQuick) return;
    setSendingQuick(true);
    try {
      await onQuickSend(detail, quickReply.trim());
      hadQuickDraftRef.current = false;
      quickEditedRef.current = false;
      setQuickReply("");
    } catch (err) {
      toast.error(`发送快速回复失败：${String(err)}`);
    } finally {
      setSendingQuick(false);
    }
  };

  if (loading && !detail) {
    return (
      <section className="rf-reading-pane" aria-label="邮件正文">
        <div className="rf-empty-state" role="status" aria-live="polite">
          <div>正在读取邮件正文...</div>
        </div>
      </section>
    );
  }

  if (error && !detail) {
    return (
      <section className="rf-reading-pane" aria-label="邮件正文">
        <div className="rf-empty-state" role="alert">
          <div style={{ color: "var(--status-danger)" }}>加载邮件正文失败：{error}</div>
        </div>
      </section>
    );
  }

  if (!detail) {
    return (
      <section className="rf-reading-pane" aria-label="邮件正文">
        <div className="rf-empty-state">
          <div>选择一封邮件查看正文，双击或中键点击可在独立标签页打开</div>
          <div className="mono" style={{ fontSize: 11 }}>
            Ctrl+K 命令面板 · Ctrl+N 写邮件 · Ctrl+P 打印 · L 贴标签 · S 星标 · Ctrl+W 关闭标签
          </div>
        </div>
      </section>
    );
  }

  const attachedNames = new Set(detail.labels.map((l) => l.name.toLowerCase()));

  const toRenderedFromItem = (item: ThreadItem): RenderedMessage => ({
    header: item.header,
    text_body: item.text_body,
    sanitized_html: item.sanitized_html,
    attachments: item.attachments,
    labels: item.header.id === detail.header.id ? detail.labels : [],
    thread: detail.thread,
    reply_to: item.header.id === detail.header.id ? detail.reply_to : null,
  });

  return (
    <section className="rf-reading-pane">
      <div className="rf-reading-toolbar">
        <div className="rf-reading-actions">
          <button type="button" className="rf-btn-secondary" onClick={() => onReply("reply", detail)}>
            <Reply size={13} strokeWidth={strokeW} />
            <span>回复</span>
          </button>
          <button type="button" className="rf-btn-secondary" onClick={() => onReply("reply_all", detail)}>
            <ReplyAll size={13} strokeWidth={strokeW} />
            <span>全部回复</span>
          </button>
          <button type="button" className="rf-btn-secondary" onClick={() => onReply("forward", detail)}>
            <Forward size={13} strokeWidth={strokeW} />
            <span>转发</span>
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => onToggleStar(detail.header.id, !detail.header.is_starred)}
            title="星标 / 取消星标"
          >
            <Star
              size={14}
              strokeWidth={strokeW}
              fill={detail.header.is_starred ? "currentColor" : "none"}
              color={detail.header.is_starred ? "#d97706" : "currentColor"}
            />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => onToggleRead(detail.header.id, !detail.header.is_read)}
            title={detail.header.is_read ? "标为未读" : "标为已读"}
          >
            <MailOpen size={14} strokeWidth={strokeW} />
          </button>

          {/* Label Picker Trigger */}
          <div style={{ position: "relative" }}>
            <button
              type="button"
              className={`rf-btn-secondary${labelMenuOpen ? " active" : ""}`}
              aria-expanded={labelMenuOpen}
              onClick={() => setLabelMenuOpen((v) => !v)}
              title="贴标签 (L)"
            >
              <Tag size={12} strokeWidth={strokeW} />
              <span>标签</span>
            </button>
            {labelMenuOpen && (
              <div
                className="rf-popover-menu"
                role="menu"
                style={{ position: "absolute", top: 30, left: 0, width: 210 }}
                onClick={(e) => e.stopPropagation()}
              >
                {allLabels.map((lbl) => {
                  const has = attachedNames.has(lbl.name.toLowerCase());
                  return (
                    <button
                      key={lbl.id}
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => void onToggleLabel(detail.header.id, lbl.name, !has)}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <span className="rf-label-dot" style={{ background: lbl.color }} />
                        <span>{lbl.name}</span>
                      </span>
                      {has && <Check size={12} />}
                    </button>
                  );
                })}
                <div className="rf-popover-sep" />
                <div style={{ display: "flex", gap: 4, padding: "4px 4px 2px" }}>
                  <input
                    ref={quickLabelInputRef}
                    className="rf-input"
                    aria-label="新建并贴标"
                    style={{ height: 24, flex: 1, fontSize: 11.5 }}
                    placeholder="新建并贴标..."
                    value={quickLabelInput}
                    onChange={(e) => setQuickLabelInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && quickLabelInput.trim()) {
                        const name = quickLabelInput.trim();
                        setQuickLabelInput("");
                        void onToggleLabel(detail.header.id, name, true);
                      } else if (e.key === "Escape") {
                        setLabelMenuOpen(false);
                      }
                    }}
                  />
                </div>
              </div>
            )}
          </div>

          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => onMoveRole(detail.header.id, "archive")}
            aria-label="归档"
            title="归档 (E)"
          >
            <Archive size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => onMoveRole(detail.header.id, "trash")}
            aria-label="移至已删除"
            title="移至已删除 (Del)"
          >
            <Trash2 size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => void handleExportEml(detail.header.id, detail.header.subject)}
            aria-label="导出为 .eml"
            title="导出为 .eml"
          >
            <FileDown size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={handlePrint}
            aria-label="打印邮件"
            title="打印 (Ctrl+P)"
          >
            <Printer size={14} strokeWidth={strokeW} />
          </button>
          {onViewSource && (
            <button
              type="button"
              className="rf-icon-btn"
              onClick={() => onViewSource(detail)}
              aria-label="查看原始邮件源码"
              title="查看原始邮件源码 (Ctrl+Alt+U)"
            >
              <FileCode size={14} strokeWidth={strokeW} />
            </button>
          )}
          {!isStandaloneTab && onOpenInTab && (
            <button
              type="button"
              className="rf-icon-btn"
              onClick={() => onOpenInTab(detail.header.id, detail.header.subject)}
              aria-label="在独立标签页中打开"
              title="在独立标签页中打开"
            >
              <ExternalLink size={14} strokeWidth={strokeW} />
            </button>
          )}
        </div>

        <div className="rf-reading-actions">
          {highlightTerms.length > 0 && (
            <span className="rf-badge-tag" title={`正文高亮关键词：${highlightTerms.join("、")}`}>
              高亮 {highlightTerms.length} 词
            </span>
          )}
          {isStackedConv && (
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => {
                const allOpen = detail.thread.every((t) => expandedCards[t.header.id]);
                const next: Record<string, boolean> = {};
                detail.thread.forEach((t, idx) => {
                  next[t.header.id] = allOpen ? idx === detail.thread.length - 1 : true;
                });
                setExpandedCards(next);
              }}
            >
              {detail.thread.every((t) => expandedCards[t.header.id]) ? "折叠历史" : "全部展开"}
            </button>
          )}
          {hasQuote && (
            <button
              type="button"
              className={`rf-btn-secondary${!collapseQuotes ? " active" : ""}`}
              onClick={() => setCollapseQuotes((v) => !v)}
            >
              {collapseQuotes ? "展开引用" : "折叠引用"}
            </button>
          )}
          {resolvedTheme === "dark" && (
            <button
              type="button"
              className={`rf-btn-secondary${darkSafePaper ? " active" : ""}`}
              onClick={() => setDarkSafePaper((v) => !v)}
              title="切换 HTML 邮件原色白底 / 深色纸面"
            >
              <Sun size={12} />
              <span>{darkSafePaper ? "原色白底" : "深色纸面"}</span>
            </button>
          )}
          <button type="button" className="rf-icon-btn" onClick={() => onZoom(-1)} title="缩小正文 (Ctrl+Shift+<)">
            <ZoomOut size={13} />
          </button>
          <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", minWidth: 28, textAlign: "center" }}>
            {fontSize}px
          </span>
          <button type="button" className="rf-icon-btn" onClick={() => onZoom(1)} title="放大正文 (Ctrl+Shift+>)">
            <ZoomIn size={13} />
          </button>
        </div>
      </div>

      <div className="rf-reading-head">
        <div style={{ display: "flex", alignItems: "flex-start", justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
          <h1 className="rf-reading-subject">
            {detail.header.subject}
            {isStackedConv && (
              <span className="rf-thread-count-badge mono tabular" style={{ marginLeft: 8, verticalAlign: "middle" }}>
                {detail.thread.length} 封会话
              </span>
            )}
          </h1>
          {detail.labels.length > 0 && (
            <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
              {detail.labels.map((lbl) => (
                <span
                  key={lbl.id}
                  className="rf-label-pill"
                  style={{ ["--lbl-color" as string]: lbl.color }}
                >
                  <button
                    type="button"
                    className="rf-label-pill-btn"
                    onClick={() => onClickLabelFilter(lbl.name)}
                    title={`按标签「${lbl.name}」筛选`}
                  >
                    <span className="rf-label-dot" style={{ width: 6, height: 6, background: lbl.color }} />
                    <span>{lbl.name}</span>
                  </button>
                  <button
                    type="button"
                    className="rf-label-pill-remove"
                    onClick={() => void onToggleLabel(detail.header.id, lbl.name, false)}
                    aria-label={`移除标签 ${lbl.name}`}
                    title="移除标签"
                  >
                    <X size={10} />
                  </button>
                </span>
              ))}
            </div>
          )}
        </div>

        {!isStackedConv && (
          <>
            <div className="rf-reading-meta">
              <span>
                发件人：<strong>{detail.header.from_name || detail.header.from_addr}</strong> &lt;
                {detail.header.from_addr}&gt;
              </span>
              <span>收件人：{detail.header.to_addrs}</span>
              {detail.header.cc_addrs && <span>抄送：{detail.header.cc_addrs}</span>}
              <span className="tabular mono">{formatDateTime(detail.header.date_ts)}</span>
              <span className="mono" style={{ color: "var(--ink-tertiary)" }}>
                {detail.header.imap_uid === null ? "本地归档" : "已同步"}
              </span>
            </div>

            <AttachmentStrip
              messageId={detail.header.id}
              attachments={detail.attachments}
              strokeW={strokeW}
              onPreview={(mid, att) => setPreviewTarget({ messageId: mid, att })}
            />
          </>
        )}
      </div>

      {!isStackedConv && detail.thread.length > 1 && (
        <div className="rf-thread-strip">
          <button
            type="button"
            className="rf-nav-item"
            style={{ height: 22, padding: "0 2px", fontSize: 11.5 }}
            onClick={() => setShowThreadList((v) => !v)}
          >
            <span className="rf-nav-left">
              {showThreadList ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
              <span>会话串（{detail.thread.length} 封）</span>
            </span>
          </button>
          {showThreadList &&
            detail.thread.map((item) => (
              <button
                key={item.header.id}
                type="button"
                className={`rf-thread-card${item.header.id === detail.header.id ? " current" : ""}`}
                aria-current={item.header.id === detail.header.id ? "true" : undefined}
                onClick={() => onSelectMessage(item.header.id)}
              >
                <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
                  <strong>{item.header.from_name || item.header.from_addr}</strong>
                  <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
                    {formatDateTime(item.header.date_ts)}
                  </span>
                </div>
                <div style={{ color: "var(--ink-secondary)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {item.header.snippet}
                </div>
              </button>
            ))}
        </div>
      )}

      {remoteImageAnalysis.blockedUrls.length > 0 && !allowRemoteForMsg && (
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
            padding: "6px 16px",
            background: "var(--surface-1)",
            borderBottom: "1px solid var(--border)",
            fontSize: 12,
            color: "var(--ink-secondary)",
            flexWrap: "wrap",
          }}
        >
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <ShieldAlert size={13} strokeWidth={strokeW} />
            <span>已拦截 {remoteImageAnalysis.blockedUrls.length} 张远程图片以保护隐私</span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => setAllowRemoteForMsg(true)}
            >
              本次显示
            </button>
            {remoteImageAnalysis.blockedSenders.length === 1 && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => void onTrustSender(remoteImageAnalysis.blockedSenders[0])}
              >
                总是信任此发件人
              </button>
            )}
          </div>
        </div>
      )}
      {loadingRemote && (
        <div
          className="mono"
          style={{
            padding: "4px 16px",
            background: "var(--surface-1)",
            borderBottom: "1px solid var(--border)",
            fontSize: 11,
            color: "var(--ink-tertiary)",
          }}
        >
          正在安全加载远程图片...
        </div>
      )}

      {isStackedConv ? (
        <div className="rf-conv-stack">
          {detail.thread.map((item) => (
            <StackedThreadCard
              key={item.header.id}
              item={item}
              expanded={Boolean(expandedCards[item.header.id])}
              isCurrent={item.header.id === detail.header.id}
              fontSize={fontSize}
              darkPaper={effectiveDarkPaper}
              collapseQuotes={collapseQuotes}
              highlightTerms={highlightTerms}
              strokeW={strokeW}
              shouldLoadRemote={allowRemoteForMsg || isSenderTrusted(item.header.from_addr)}
              resolvedImages={resolvedImages}
              onToggleExpand={() =>
                setExpandedCards((prev) => ({
                  ...prev,
                  [item.header.id]: !prev[item.header.id],
                }))
              }
              onReplyItem={(mode, it) => onReply(mode, toRenderedFromItem(it))}
              onViewSourceItem={onViewSource ? (it) => onViewSource(toRenderedFromItem(it)) : undefined}
              onExportEml={(mid, subj) => void handleExportEml(mid, subj)}
              onPreviewAttachment={(mid, att) => setPreviewTarget({ messageId: mid, att })}
              onBindIframeEvents={bindIframeEvents}
            />
          ))}
        </div>
      ) : (
        <div className="rf-reading-body">
          <iframe
            ref={iframeRef}
            className={`rf-iframe-paper${effectiveDarkPaper ? " dark-paper" : ""}`}
            title="邮件正文"
            sandbox="allow-same-origin"
            srcDoc={srcDoc}
            onLoad={() => bindIframeEvents(iframeRef.current, false)}
          />
        </div>
      )}

      <div className="rf-quick-reply">
        <input
          value={quickReply}
          onChange={(e) => {
            quickEditedRef.current = true;
            setQuickReply(e.target.value);
          }}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
              e.preventDefault();
              if (confirmShortcutSend && quickReply.trim().length > 0 && !sendingQuick) {
                setConfirmQuickSendOpen(true);
              } else {
                void handleQuickReplySubmit();
              }
            }
          }}
          placeholder={`快速回复给 ${detail.header.from_name || detail.header.from_addr}（自动保存草稿 · Ctrl+Enter 发送）`}
        />
        {onPopOutQuickReply && (
          <button
            type="button"
            className="rf-btn-secondary"
            title="弹出为完整写信标签页（可加附件、排版、选签名）"
            onClick={() => {
              const draftText = quickReply;
              hadQuickDraftRef.current = false;
              quickEditedRef.current = false;
              setQuickReply("");
              void api.deleteDraft(`qr_${detail.header.id}`).catch(() => {});
              onPopOutQuickReply(detail, draftText);
            }}
          >
            <Maximize2 size={12} strokeWidth={strokeW} />
            <span>弹出写信</span>
          </button>
        )}
        <button
          type="button"
          className="rf-btn-primary"
          disabled={quickReply.trim().length === 0 || sendingQuick}
          onClick={() => void handleQuickReplySubmit()}
        >
          {sendingQuick ? "发送中..." : "发送"}
        </button>
      </div>

      <ConfirmDialog
        open={confirmQuickSendOpen}
        title="确认发送快速回复？"
        description={`将回复至 ${detail.reply_to?.trim() || detail.header.from_addr}`}
        cancelLabel="取消"
        confirmLabel="立即发送"
        onCancel={() => setConfirmQuickSendOpen(false)}
        onConfirm={() => {
          setConfirmQuickSendOpen(false);
          void handleQuickReplySubmit();
        }}
      />

      <AttachmentPreviewModal
        open={previewTarget !== null}
        messageId={previewTarget?.messageId ?? null}
        partIndex={previewTarget?.att.part_index ?? null}
        filename={previewTarget?.att.filename ?? ""}
        onClose={() => setPreviewTarget(null)}
      />
    </section>
  );
}

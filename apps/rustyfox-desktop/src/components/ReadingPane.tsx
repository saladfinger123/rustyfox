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
import { translate, useI18n } from "../i18n";
import type {
  AttachmentMeta,
  LabelWithCounts,
  RenderedMessage,
  ResolvedLanguage,
  ResolvedTheme,
  ThreadItem,
} from "../types";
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
  lang: ResolvedLanguage = "zh-CN",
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
<html lang="${lang}">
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
  blockedImageAlt = translate("zh-CN", "reading.blockedImageAlt"),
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
          img.setAttribute("alt", blockedImageAlt);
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
  const { t } = useI18n();
  if (attachments.length === 0) return null;

  const handleSaveAs = async (att: AttachmentMeta) => {
    try {
      const dest = await api.pickSaveAttachmentPath(att.filename);
      if (!dest) return;
      const saved = await api.extractAttachmentToPath(messageId, att.part_index, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("reading.saveAttachFailed", { err: String(err) }));
    }
  };

  const handleSaveAll = async () => {
    try {
      const dir = await api.pickDirectory(t("reading.pickSaveAllDir"));
      if (!dir) return;
      const paths = await api.extractAllAttachmentsToDir(messageId, dir);
      toast.success(t("reading.savedAllAttach", { count: paths.length, dir }));
    } catch (err) {
      toast.error(t("reading.saveAllFailed", { err: String(err) }));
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
            title={t("reading.clickPreviewAttach")}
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
            title={t("attach.previewBtn")}
            aria-label={t("reading.previewAria", { filename: att.filename })}
          >
            <Eye size={11} />
          </button>
          <button
            type="button"
            className="rf-attach-chip-act"
            onClick={() => {
              void api
                .extractAttachment(messageId, att.part_index, att.filename)
                .then((dest) => toast.success(t("reading.downloadedTo", { path: dest })))
                .catch((err) => toast.error(t("reading.downloadFailed", { err: String(err) })));
            }}
            title={t("reading.quickDownloadTip")}
            aria-label={t("reading.downloadAria", { filename: att.filename })}
          >
            <Download size={11} />
          </button>
          <button
            type="button"
            className="rf-attach-chip-act"
            onClick={() => void handleSaveAs(att)}
            title={t("preview.saveAsEllipsis")}
            aria-label={t("reading.saveAsAria", { filename: att.filename })}
          >
            <FileDown size={11} />
          </button>
        </div>
      ))}
      {attachments.length > 1 && (
        <button type="button" className="rf-btn-secondary" style={{ height: 26, fontSize: 11.5 }} onClick={() => void handleSaveAll()}>
          <FolderDown size={12} />
          <span>{t("reading.saveAllBtn", { count: attachments.length })}</span>
        </button>
      )}
    </div>
  );
}

interface StackedThreadCardProps {
  item: ThreadItem;
  expanded: boolean;
  loadingBody?: boolean;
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
  loadingBody = false,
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
  const { t, lang } = useI18n();
  const cardIframeRef = useRef<HTMLIFrameElement | null>(null);
  const srcDoc = useMemo(() => {
    if (!expanded || !item.body_loaded) return "";
    const { html, isPlainText } = prepareBodyHtmlWithRemoteImages(
      item.sanitized_html,
      item.text_body,
      shouldLoadRemote,
      resolvedImages,
      t("reading.blockedImageAlt"),
    );
    return buildSandboxedSrcDoc(html, fontSize, darkPaper, isPlainText ? false : collapseQuotes, highlightTerms, lang);
  }, [expanded, item.body_loaded, item.sanitized_html, item.text_body, shouldLoadRemote, resolvedImages, fontSize, darkPaper, collapseQuotes, highlightTerms, t, lang]);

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
          {!item.header.is_read && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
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
          {(item.attachments.length > 0 || (!item.body_loaded && item.header.has_attachment)) && (
            <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", display: "inline-flex", alignItems: "center", gap: 2 }}>
              <Paperclip size={11} />
              {item.attachments.length > 0 ? item.attachments.length : null}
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
              <span>{t("reading.fromColon")}{item.header.from_addr}</span>
              <span>{t("reading.toColon")}{item.header.to_addrs}</span>
              {item.header.cc_addrs && <span>{t("reading.ccColon")}{item.header.cc_addrs}</span>}
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
              <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title={t("reading.replyThis")} onClick={() => onReplyItem("reply", item)}>
                <Reply size={12} strokeWidth={strokeW} />
              </button>
              <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title={t("reading.replyAll")} onClick={() => onReplyItem("reply_all", item)}>
                <ReplyAll size={12} strokeWidth={strokeW} />
              </button>
              <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title={t("reading.forwardThis")} onClick={() => onReplyItem("forward", item)}>
                <Forward size={12} strokeWidth={strokeW} />
              </button>
              {onViewSourceItem && (
                <button type="button" className="rf-icon-btn" style={{ width: 24, height: 24 }} title={t("ctx.viewRawSource")} onClick={() => onViewSourceItem(item)}>
                  <FileCode size={12} strokeWidth={strokeW} />
                </button>
              )}
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 24, height: 24 }}
                title={t("reading.exportEml")}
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

          {!item.body_loaded ? (
            <div className="rf-empty-state" role="status" aria-live="polite" style={{ padding: "16px", minHeight: 56 }}>
              <div>{loadingBody ? t("reading.loading") : t("reading.loading")}</div>
            </div>
          ) : (
            <iframe
              ref={cardIframeRef}
              className={`rf-conv-iframe${darkPaper ? " dark-paper" : ""}`}
              title={t("reading.threadMsgTitle", { subject: item.header.subject })}
              sandbox="allow-same-origin"
              srcDoc={srcDoc}
              onLoad={() => onBindIframeEvents(cardIframeRef.current, true)}
            />
          )}
        </div>
      )}
    </article>
  );
}

const MAX_AUTO_EXPAND_UNREAD = 3;
const MAX_EXPAND_ALL_LOAD = 20;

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
  const { t, lang } = useI18n();
  const [darkSafePaper, setDarkSafePaper] = useState(false);
  const [collapseQuotes, setCollapseQuotes] = useState(collapseQuotesDefault);
  const [showThreadList, setShowThreadList] = useState(true);
  const [expandedCards, setExpandedCards] = useState<Record<string, boolean>>({});
  const [loadedItems, setLoadedItems] = useState<Record<string, ThreadItem>>({});
  const [loadingItemIds, setLoadingItemIds] = useState<Record<string, boolean>>({});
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
  const loadedItemsRef = useRef<Record<string, ThreadItem>>({});
  loadedItemsRef.current = loadedItems;
  const inFlightItemRef = useRef<Record<string, Promise<ThreadItem | null>>>({});
  const activeThreadIdRef = useRef<string | null>(null);
  const strokeW = resolvedTheme === "dark" ? 1.8 : 1.65;

  const isStackedConv = Boolean(conversationMode && detail && detail.thread.length > 1);
  const highlightTerms = useMemo(() => extractHighlightTerms(highlightQuery), [highlightQuery]);

  const effectiveThread = useMemo(() => {
    if (!detail) return [];
    return detail.thread.map((item) => loadedItems[item.header.id] ?? item);
  }, [detail, loadedItems]);

  useEffect(() => {
    const threadId = detail?.header.thread_id ?? null;
    if (activeThreadIdRef.current !== threadId) {
      activeThreadIdRef.current = threadId;
      inFlightItemRef.current = {};
      setLoadedItems((prev) => (Object.keys(prev).length === 0 ? prev : {}));
      setLoadingItemIds((prev) => (Object.keys(prev).length === 0 ? prev : {}));
    }
  }, [detail?.header.thread_id]);

  const ensureItemLoaded = useCallback(async (item: ThreadItem): Promise<ThreadItem> => {
    const existing = loadedItemsRef.current[item.header.id];
    if (existing?.body_loaded) return existing;
    if (item.body_loaded) return item;
    const inflight = inFlightItemRef.current[item.header.id];
    if (inflight) {
      return (await inflight) ?? item;
    }
    const targetThreadId = item.header.thread_id;
    setLoadingItemIds((prev) => ({ ...prev, [item.header.id]: true }));
    const req = api
      .getThreadItemBody(item.header.id)
      .then((fetched) => {
        if (fetched && activeThreadIdRef.current === targetThreadId) {
          setLoadedItems((prev) => ({ ...prev, [item.header.id]: fetched }));
        }
        return fetched;
      })
      .catch(() => null)
      .finally(() => {
        delete inFlightItemRef.current[item.header.id];
        if (activeThreadIdRef.current === targetThreadId) {
          setLoadingItemIds((prev) => {
            if (!prev[item.header.id]) return prev;
            const next = { ...prev };
            delete next[item.header.id];
            return next;
          });
        }
      });
    inFlightItemRef.current[item.header.id] = req;
    return (await req) ?? item;
  }, []);

  // Initialize stacked conversation card expansion: selected + latest + up to 3 latest unread expanded; older collapsed.
  useEffect(() => {
    if (!detail || !conversationMode || detail.thread.length <= 1) {
      setExpandedCards({});
      return;
    }
    const next: Record<string, boolean> = {};
    const autoUnreadIds = new Set<string>();
    for (let i = detail.thread.length - 1; i >= 0 && autoUnreadIds.size < MAX_AUTO_EXPAND_UNREAD; i--) {
      const candidate = detail.thread[i];
      if (!candidate.header.is_read && candidate.header.id !== detail.header.id && i !== detail.thread.length - 1) {
        autoUnreadIds.add(candidate.header.id);
      }
    }
    const toLoad: ThreadItem[] = [];
    detail.thread.forEach((item, idx) => {
      const isLatest = idx === detail.thread.length - 1;
      const isCurrent = item.header.id === detail.header.id;
      const shouldExpand = isLatest || isCurrent || autoUnreadIds.has(item.header.id);
      next[item.header.id] = shouldExpand;
      if (shouldExpand && !item.body_loaded && !loadedItemsRef.current[item.header.id]) {
        toLoad.push(item);
      }
    });
    setExpandedCards(next);
    for (const item of toLoad) {
      void ensureItemLoaded(item);
    }
  }, [detail, conversationMode, ensureItemLoaded]);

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
        subject: buildReplySubject(detail.header.subject, "reply", lang),
        text_body: quickReply,
        in_reply_to: detail.header.rfc_message_id,
      });
    }, 200);
    return () => {
      if (draftTimerRef.current) window.clearTimeout(draftTimerRef.current);
    };
  }, [detail, quickReply, lang]);

  const effectiveDarkPaper = resolvedTheme === "dark" && !darkSafePaper;

  const hasQuote = useMemo(() => {
    if (!detail) return false;
    if (isStackedConv) {
      return effectiveThread.some((item) => item.body_loaded && item.sanitized_html?.includes("<blockquote"));
    }
    return Boolean(detail.sanitized_html?.includes("<blockquote"));
  }, [detail, isStackedConv, effectiveThread]);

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
      ? effectiveThread
          .filter((t) => t.body_loaded && Boolean(t.sanitized_html))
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
  }, [detail, isStackedConv, effectiveThread, allowRemoteForMsg, isSenderTrusted]);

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
        if (!cancelled) toast.error(t("reading.loadRemoteFailed", { err: String(err) }));
      })
      .finally(() => {
        if (!cancelled) setLoadingRemote(false);
      });
    return () => {
      cancelled = true;
    };
  }, [shouldLoadRemote, remoteImageAnalysis.allowedUrls, t]);

  const srcDoc = useMemo(() => {
    if (!detail || isStackedConv) return "";
    const { html, isPlainText } = prepareBodyHtmlWithRemoteImages(
      detail.sanitized_html,
      detail.text_body,
      shouldLoadSingleRemote,
      resolvedImages,
      t("reading.blockedImageAlt"),
    );
    return buildSandboxedSrcDoc(html, fontSize, effectiveDarkPaper, isPlainText ? false : collapseQuotes, highlightTerms, lang);
  }, [detail, isStackedConv, fontSize, effectiveDarkPaper, collapseQuotes, shouldLoadSingleRemote, resolvedImages, highlightTerms, t, lang]);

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
      toast.success(t("reading.exportedEml", { path: saved }));
    } catch (err) {
      toast.error(t("reading.exportEmlFailed", { err: String(err) }));
    }
  }, [t]);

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
      toast.error(t("reading.quickSendFailed", { err: String(err) }));
    } finally {
      setSendingQuick(false);
    }
  };

  if (loading && !detail) {
    return (
      <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
        <div className="rf-empty-state" role="status" aria-live="polite">
          <div>{t("reading.loading")}</div>
        </div>
      </section>
    );
  }

  if (error && !detail) {
    return (
      <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
        <div className="rf-empty-state" role="alert">
          <div style={{ color: "var(--status-danger)" }}>
            {t("mailbox.loadDetailFailed", { err: error })}
          </div>
        </div>
      </section>
    );
  }

  if (!detail) {
    return (
      <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
        <div className="rf-empty-state">
          <div>{t("reading.emptyPrompt")}</div>
          <div className="mono" style={{ fontSize: 11 }}>
            {t("reading.emptyShortcuts")}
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
            <span>{t("reading.reply")}</span>
          </button>
          <button type="button" className="rf-btn-secondary" onClick={() => onReply("reply_all", detail)}>
            <ReplyAll size={13} strokeWidth={strokeW} />
            <span>{t("reading.replyAll")}</span>
          </button>
          <button type="button" className="rf-btn-secondary" onClick={() => onReply("forward", detail)}>
            <Forward size={13} strokeWidth={strokeW} />
            <span>{t("reading.forward")}</span>
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => onToggleStar(detail.header.id, !detail.header.is_starred)}
            title={t("reading.toggleStarTip")}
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
            title={detail.header.is_read ? t("ctx.markUnread") : t("ctx.markRead")}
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
              title={t("reading.labelKeyTip")}
            >
              <Tag size={12} strokeWidth={strokeW} />
              <span>{t("reading.labelBtn")}</span>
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
                    aria-label={t("reading.newLabelAria")}
                    style={{ height: 24, flex: 1, fontSize: 11.5 }}
                    placeholder={t("reading.newLabelPlaceholder")}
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
            aria-label={t("ctx.archive")}
            title={t("list.archiveKeyTip")}
          >
            <Archive size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => onMoveRole(detail.header.id, "trash")}
            aria-label={t("ctx.moveToTrash")}
            title={t("reading.trashKeyTip")}
          >
            <Trash2 size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={() => void handleExportEml(detail.header.id, detail.header.subject)}
            aria-label={t("reading.exportEml")}
            title={t("reading.exportEml")}
          >
            <FileDown size={14} strokeWidth={strokeW} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={handlePrint}
            aria-label={t("reading.printAria")}
            title={t("reading.printKeyTip")}
          >
            <Printer size={14} strokeWidth={strokeW} />
          </button>
          {onViewSource && (
            <button
              type="button"
              className="rf-icon-btn"
              onClick={() => onViewSource(detail)}
              aria-label={t("ctx.viewRawSource")}
              title={t("reading.viewSourceKeyTip")}
            >
              <FileCode size={14} strokeWidth={strokeW} />
            </button>
          )}
          {!isStandaloneTab && onOpenInTab && (
            <button
              type="button"
              className="rf-icon-btn"
              onClick={() => onOpenInTab(detail.header.id, detail.header.subject)}
              aria-label={t("reading.openInTab")}
              title={t("reading.openInTab")}
            >
              <ExternalLink size={14} strokeWidth={strokeW} />
            </button>
          )}
        </div>

        <div className="rf-reading-actions">
          {highlightTerms.length > 0 && (
            <span
              className="rf-badge-tag"
              title={t("reading.highlightTitle", { terms: highlightTerms.join(t("reading.keywordSep")) })}
            >
              {t("reading.highlightBadge", { count: highlightTerms.length })}
            </span>
          )}
          {isStackedConv && (
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => {
                const allOpen = effectiveThread.every((thr) => expandedCards[thr.header.id]);
                const next: Record<string, boolean> = {};
                if (allOpen) {
                  effectiveThread.forEach((thr, idx) => {
                    next[thr.header.id] = idx === effectiveThread.length - 1;
                  });
                  setExpandedCards(next);
                  return;
                }
                let unloadedBudget = MAX_EXPAND_ALL_LOAD;
                const toLoad: ThreadItem[] = [];
                for (let i = effectiveThread.length - 1; i >= 0; i--) {
                  const thr = effectiveThread[i];
                  if (thr.body_loaded) {
                    next[thr.header.id] = true;
                  } else if (unloadedBudget > 0) {
                    next[thr.header.id] = true;
                    unloadedBudget -= 1;
                    toLoad.push(thr);
                  }
                }
                setExpandedCards(next);
                for (const thr of toLoad) {
                  void ensureItemLoaded(thr);
                }
              }}
            >
              {effectiveThread.every((thr) => expandedCards[thr.header.id])
                ? t("reading.collapseHistory")
                : t("reading.expandAll")}
            </button>
          )}
          {hasQuote && (
            <button
              type="button"
              className={`rf-btn-secondary${!collapseQuotes ? " active" : ""}`}
              onClick={() => setCollapseQuotes((v) => !v)}
            >
              {collapseQuotes ? t("reading.expandQuotes") : t("reading.collapseQuotes")}
            </button>
          )}
          {resolvedTheme === "dark" && (
            <button
              type="button"
              className={`rf-btn-secondary${darkSafePaper ? " active" : ""}`}
              onClick={() => setDarkSafePaper((v) => !v)}
              title={t("reading.paperToggleTip")}
            >
              <Sun size={12} />
              <span>{darkSafePaper ? t("reading.paperLight") : t("reading.paperDark")}</span>
            </button>
          )}
          <button type="button" className="rf-icon-btn" onClick={() => onZoom(-1)} title={t("reading.zoomOutTip")}>
            <ZoomOut size={13} />
          </button>
          <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", minWidth: 28, textAlign: "center" }}>
            {fontSize}px
          </span>
          <button type="button" className="rf-icon-btn" onClick={() => onZoom(1)} title={t("reading.zoomInTip")}>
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
                {t("reading.threadBadge", { count: detail.thread.length })}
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
                    title={t("reading.filterByLabelTip", { name: lbl.name })}
                  >
                    <span className="rf-label-dot" style={{ width: 6, height: 6, background: lbl.color }} />
                    <span>{lbl.name}</span>
                  </button>
                  <button
                    type="button"
                    className="rf-label-pill-remove"
                    onClick={() => void onToggleLabel(detail.header.id, lbl.name, false)}
                    aria-label={t("reading.removeLabelAria", { name: lbl.name })}
                    title={t("reading.removeLabelTip")}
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
                {t("reading.fromColon")}
                <strong>{detail.header.from_name || detail.header.from_addr}</strong> &lt;
                {detail.header.from_addr}&gt;
              </span>
              <span>{t("reading.toColon")}{detail.header.to_addrs}</span>
              {detail.header.cc_addrs && <span>{t("reading.ccColon")}{detail.header.cc_addrs}</span>}
              <span className="tabular mono">{formatDateTime(detail.header.date_ts)}</span>
              <span className="mono" style={{ color: "var(--ink-tertiary)" }}>
                {detail.header.imap_uid === null ? t("reading.localArchiveTag") : t("reading.syncedTag")}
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
              <span>{t("reading.threadStrip", { count: detail.thread.length })}</span>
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
            <span>
              {t("reading.blockedRemoteBanner", {
                count: remoteImageAnalysis.blockedUrls.length,
              })}
            </span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => setAllowRemoteForMsg(true)}
            >
              {t("reading.showOnce")}
            </button>
            {remoteImageAnalysis.blockedSenders.length === 1 && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => void onTrustSender(remoteImageAnalysis.blockedSenders[0])}
              >
                {t("reading.alwaysTrustSender")}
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
          {t("reading.loadingRemote")}
        </div>
      )}

      {isStackedConv ? (
        <div className="rf-conv-stack">
          {effectiveThread.map((item) => (
            <StackedThreadCard
              key={item.header.id}
              item={item}
              expanded={Boolean(expandedCards[item.header.id])}
              loadingBody={Boolean(loadingItemIds[item.header.id])}
              isCurrent={item.header.id === detail.header.id}
              fontSize={fontSize}
              darkPaper={effectiveDarkPaper}
              collapseQuotes={collapseQuotes}
              highlightTerms={highlightTerms}
              strokeW={strokeW}
              shouldLoadRemote={allowRemoteForMsg || isSenderTrusted(item.header.from_addr)}
              resolvedImages={resolvedImages}
              onToggleExpand={() => {
                const nextOpen = !expandedCards[item.header.id];
                setExpandedCards((prev) => ({
                  ...prev,
                  [item.header.id]: nextOpen,
                }));
                if (nextOpen && !item.body_loaded) {
                  void ensureItemLoaded(item);
                }
              }}
              onReplyItem={(mode, it) => {
                void ensureItemLoaded(it).then((loaded) => onReply(mode, toRenderedFromItem(loaded)));
              }}
              onViewSourceItem={
                onViewSource
                  ? (it) => {
                      void ensureItemLoaded(it).then((loaded) => onViewSource(toRenderedFromItem(loaded)));
                    }
                  : undefined
              }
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
            title={t("reading.paneAria")}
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
          placeholder={t("reading.quickReplyPlaceholder", {
            name: detail.header.from_name || detail.header.from_addr,
          })}
        />
        {onPopOutQuickReply && (
          <button
            type="button"
            className="rf-btn-secondary"
            title={t("reading.popOutTip")}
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
            <span>{t("reading.popOutBtn")}</span>
          </button>
        )}
        <button
          type="button"
          className="rf-btn-primary"
          disabled={quickReply.trim().length === 0 || sendingQuick}
          onClick={() => void handleQuickReplySubmit()}
        >
          {sendingQuick ? t("reading.sending") : t("reading.sendBtn")}
        </button>
      </div>

      <ConfirmDialog
        open={confirmQuickSendOpen}
        title={t("reading.confirmQuickTitle")}
        description={t("reading.confirmQuickDesc", {
          addr: detail.reply_to?.trim() || detail.header.from_addr,
        })}
        cancelLabel={t("common.cancel")}
        confirmLabel={t("reading.sendNow")}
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

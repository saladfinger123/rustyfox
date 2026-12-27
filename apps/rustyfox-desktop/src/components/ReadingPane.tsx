import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import DOMPurify from "dompurify";
import {
  Archive,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  Cloud,
  Download,
  Edit3,
  ExternalLink,
  Eye,
  FileCode,
  FileDown,
  FolderDown,
  FolderInput,
  Forward,
  KeyRound,
  Loader2,
  Mail,
  MailOpen,
  MailX,
  Maximize2,
  MoreHorizontal,
  Paperclip,
  Printer,
  Reply,
  ReplyAll,
  Search,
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
import { useAnchoredPopover } from "../hooks/useAnchoredPopover";
import { translate, useI18n } from "../i18n";
import { triggerStarBurst } from "../motion/microInteractions";
import { notifyReadingIframeThemeReady } from "../motion/spatialTransitions";
import type {
  Account,
  AccountSyncPolicy,
  AttachmentMeta,
  Folder,
  LabelWithCounts,
  MessageHeader,
  OutgoingWarning,
  RenderedMessage,
  ResolvedLanguage,
  ResolvedTheme,
  ThreadItem,
  TnefAttachmentInfo,
  TnefListing,
} from "../types";
import {
  buildReplySubject,
  detectLinkDomainMismatch,
  extractHttpsHost,
  formatOutgoingWarning,
  formatSize,
} from "../utils/mail";
import { AttachmentPreviewModal } from "./AttachmentPreviewModal";
import { ConfirmDialog } from "./ConfirmDialog";
import {
  MessageHeaderMeta,
  SubjectContextMenu,
  type SubjectMenuState,
} from "./MessageHeaderMeta";

interface MailtoExtra {
  cc?: string;
  bcc?: string;
  body?: string;
}

interface ReadingPaneProps {
  detail: RenderedMessage | null;
  loading?: boolean;
  error?: string | null;
  allLabels: LabelWithCounts[];
  trustedSenders: string[];
  accounts?: Account[];
  folders?: Folder[];
  resolvedTheme: ResolvedTheme;
  darkSafePaper?: boolean;
  onToggleDarkSafePaper?: () => void;
  headerExpanded?: boolean;
  onToggleHeaderExpanded?: () => void;
  fontSize: number;
  collapseQuotesDefault?: boolean;
  confirmShortcutSend?: boolean;
  conversationMode?: boolean;
  highlightQuery?: string;
  isStandaloneTab?: boolean;
  paneLayout?: "right" | "bottom";
  labelMenuTrigger?: number;
  findTrigger?: number;
  syncPolicy?: AccountSyncPolicy | null;
  hydratingId?: string | null;
  hydrationError?: string | null;
  onHydrateMessage?: (messageId: string, downloadFull: boolean) => Promise<RenderedMessage | null | void>;
  onRetryDetail?: () => void;
  onEditRemoteDraft?: (detail: RenderedMessage) => void;
  onZoom: (delta: number) => void;
  onSelectMessage: (id: string, isReadHint?: boolean) => void;
  onOpenInTab?: (id: string, subject: string) => void;
  onViewSource?: (detail: RenderedMessage) => void;
  onReply: (mode: "reply" | "reply_all" | "forward", detail: RenderedMessage) => void;
  onReplyToAddress?: (detail: RenderedMessage, targetAddr: string) => void;
  onMailto: (to: string, subject?: string, extra?: MailtoExtra) => void;
  onSearchAddress?: (query: string) => void;
  onOpenContacts?: (query?: string) => void;
  onQuickSend: (detail: RenderedMessage, text: string) => Promise<void>;
  onPopOutQuickReply?: (detail: RenderedMessage, text: string) => void;
  onTrustSender: (senderAddr: string) => Promise<void>;
  onUntrustSender?: (senderAddr: string) => Promise<void> | void;
  onRejectSender?: (header: MessageHeader) => Promise<void> | void;
  onSelectFolder?: (accountId: string, folderId: string) => void;
  onToggleStar: (id: string, starred: boolean) => void;
  onToggleRead: (id: string, read: boolean) => void;
  onToggleLabel: (messageId: string, labelName: string, attach: boolean) => Promise<void>;
  onClickLabelFilter: (labelName: string) => void;
  onMoveRole: (id: string, role: "archive" | "trash") => void;
  multiSelectCount?: number;
  allMatchingSelected?: boolean;
  totalMatchingCount?: number;
  loadedSelectCount?: number;
  onSelectAllMatching?: () => void;
  onClearMultiSelection?: () => void;
  onBulkMarkRead?: (isRead: boolean) => void;
  onBulkStar?: (isStarred: boolean) => void;
  onBulkMoveRole?: (role: "archive" | "junk" | "trash") => void;
  onBulkMoveToFolder?: () => void;
  onBulkApplyLabel?: (labelName: string) => void;
}

function formatDateTime(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

import { extractHighlightTerms } from "../utils/mail";
export { extractHighlightTerms };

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

const NAMED_COLORS: Record<string, [number, number, number]> = {
  black: [0, 0, 0],
  white: [255, 255, 255],
  gray: [128, 128, 128],
  grey: [128, 128, 128],
  darkgray: [169, 169, 169],
  darkgrey: [169, 169, 169],
  dimgray: [105, 105, 105],
  dimgrey: [105, 105, 105],
  silver: [192, 192, 192],
  lightgray: [211, 211, 211],
  lightgrey: [211, 211, 211],
  gainsboro: [220, 220, 220],
  whitesmoke: [245, 245, 245],
  snow: [255, 250, 250],
  ivory: [255, 255, 240],
  beige: [245, 245, 220],
  cornsilk: [255, 248, 220],
  linen: [250, 240, 230],
  aliceblue: [240, 248, 255],
  ghostwhite: [248, 248, 255],
  floralwhite: [255, 250, 240],
  seashell: [255, 245, 238],
  navy: [0, 0, 128],
  darkblue: [0, 0, 139],
  midnightblue: [25, 25, 112],
  darkslategray: [47, 79, 79],
  darkslategrey: [47, 79, 79],
  maroon: [128, 0, 0],
  darkred: [139, 0, 0],
};

function parseCssColor(raw: string): { r: number; g: number; b: number; a: number } | null {
  const val = raw.trim().toLowerCase().replace(/\s*!important\s*$/, "");
  if (!val || val === "transparent" || val === "inherit" || val === "initial" || val === "none") {
    return null;
  }
  const named = NAMED_COLORS[val];
  if (named) return { r: named[0], g: named[1], b: named[2], a: 1 };
  const hex = val.match(/^#([0-9a-f]{3,8})$/);
  if (hex) {
    const h = hex[1];
    if (h.length === 3 || h.length === 4) {
      return {
        r: parseInt(h[0] + h[0], 16),
        g: parseInt(h[1] + h[1], 16),
        b: parseInt(h[2] + h[2], 16),
        a: h.length === 4 ? parseInt(h[3] + h[3], 16) / 255 : 1,
      };
    }
    if (h.length === 6 || h.length === 8) {
      return {
        r: parseInt(h.slice(0, 2), 16),
        g: parseInt(h.slice(2, 4), 16),
        b: parseInt(h.slice(4, 6), 16),
        a: h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1,
      };
    }
  }
  const rgb = val.match(/^rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)(?:\s*[,/]\s*([0-9.]+%?))?\s*\)$/);
  if (rgb) {
    let a = 1;
    if (rgb[4]) {
      a = rgb[4].endsWith("%") ? parseFloat(rgb[4]) / 100 : parseFloat(rgb[4]);
    }
    return {
      r: Math.min(255, Math.max(0, Number(rgb[1]))),
      g: Math.min(255, Math.max(0, Number(rgb[2]))),
      b: Math.min(255, Math.max(0, Number(rgb[3]))),
      a,
    };
  }
  return null;
}

function relativeLuminance(r: number, g: number, b: number): number {
  const lin = (c: number) => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function colorSaturation(r: number, g: number, b: number): number {
  const max = Math.max(r, g, b) / 255;
  const min = Math.min(r, g, b) / 255;
  if (max === 0 || max === min) return 0;
  // Use HSV saturation so near-white tinted surfaces (#f8fafc, #f1f5f9) stay neutral rather than inflating HSL saturation.
  return (max - min) / max;
}

export function adaptHtmlForDarkPaper(doc: Document): void {
  const adjustNode = (el: HTMLElement, insidePreservedSurface: boolean) => {
    const rawBg = el.style.backgroundColor || el.getAttribute("bgcolor") || "";
    const parsedBg = parseCssColor(rawBg);
    let childPreserved = insidePreservedSurface;

    if (parsedBg && parsedBg.a > 0.15) {
      const lum = relativeLuminance(parsedBg.r, parsedBg.g, parsedBg.b);
      const sat = colorSaturation(parsedBg.r, parsedBg.g, parsedBg.b);
      const chroma = (Math.max(parsedBg.r, parsedBg.g, parsedBg.b) - Math.min(parsedBg.r, parsedBg.g, parsedBg.b)) / 255;
      if (lum > 0.72 && (sat < 0.25 || chroma < 0.12)) {
        // Remap bright white/light neutral container surfaces to dark paper
        el.style.backgroundColor = lum > 0.9 ? "#191919" : "#222222";
        if (el.hasAttribute("bgcolor")) el.removeAttribute("bgcolor");
        childPreserved = false;
      } else if (lum > 0.55 || sat >= 0.25) {
        // Keep brand CTA button / colored alert background and ensure light preserved surfaces don't inherit white dark-paper ink
        if (lum > 0.55 && !el.style.color && !(el.tagName === "FONT" && el.hasAttribute("color"))) {
          el.style.color = "#161616";
        }
        childPreserved = true;
      } else if (lum < 0.12 && sat < 0.2) {
        el.style.backgroundColor = "#1f1f1f";
        if (el.hasAttribute("bgcolor")) el.removeAttribute("bgcolor");
        childPreserved = false;
      }
    }

    if (!childPreserved) {
      const rawColor =
        el.style.color || (el.tagName === "FONT" ? el.getAttribute("color") ?? "" : "");
      const parsedColor = parseCssColor(rawColor);
      if (parsedColor) {
        const lum = relativeLuminance(parsedColor.r, parsedColor.g, parsedColor.b);
        const sat = colorSaturation(parsedColor.r, parsedColor.g, parsedColor.b);
        if (lum < 0.28) {
          if (sat < 0.25) {
            el.style.color = lum < 0.08 ? "#eaeaea" : "#b8b8b8";
          } else {
            // Brighten dark saturated brand links/accents on dark paper
            el.style.color = `rgb(${Math.min(255, Math.round(parsedColor.r * 0.55 + 115))}, ${Math.min(255, Math.round(parsedColor.g * 0.55 + 115))}, ${Math.min(255, Math.round(parsedColor.b * 0.55 + 115))})`;
          }
          if (el.tagName === "FONT" && el.hasAttribute("color")) {
            el.removeAttribute("color");
          }
        }
      }

      for (const prop of [
        "borderColor",
        "borderTopColor",
        "borderRightColor",
        "borderBottomColor",
        "borderLeftColor",
      ] as const) {
        const rawBorder = el.style[prop];
        if (rawBorder) {
          const bc = parseCssColor(rawBorder);
          if (bc && relativeLuminance(bc.r, bc.g, bc.b) > 0.72) {
            el.style[prop] = "#2e2e2e";
          }
        }
      }
    }

    for (const child of Array.from(el.children)) {
      if (child instanceof HTMLElement) {
        adjustNode(child, childPreserved);
      }
    }
  };

  if (doc.body) {
    adjustNode(doc.body, false);
  }
}

function escapeHtmlPlain(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function linkifyPlainLine(escapedLine: string): string {
  return escapedLine.replace(
    /((?:https?:\/\/|mailto:)[^\s<>"'\u3002\uff0c\uff1b\uff1a\uff1f\uff01\u3001\uff08\uff09\u3010\u3011\u300a\u300b]+)/gi,
    (match) => {
      const stripped = match.replace(/[.,);:!?]+$/, "");
      const suffix = match.slice(stripped.length);
      return `<a href="${stripped}">${stripped}</a>${suffix}`;
    },
  );
}

export function formatPlaintextToSafeHtml(textBody: string): string {
  const lines = textBody.replace(/\r\n/g, "\n").split("\n");
  const blocks: string[] = [];
  let quoteBuf: string[] = [];
  let textBuf: string[] = [];

  const flushText = () => {
    if (textBuf.length === 0) return;
    blocks.push(`<div class="rf-plain-seg">${textBuf.join("\n")}</div>`);
    textBuf = [];
  };
  const flushQuote = () => {
    if (quoteBuf.length === 0) return;
    blocks.push(`<blockquote class="rf-quote rf-plain-quote">${quoteBuf.join("\n")}</blockquote>`);
    quoteBuf = [];
  };

  for (const line of lines) {
    const trimmedStart = line.trimStart();
    if (trimmedStart.startsWith("&gt;") || trimmedStart.startsWith(">")) {
      flushText();
      quoteBuf.push(linkifyPlainLine(escapeHtmlPlain(line)));
    } else {
      flushQuote();
      textBuf.push(linkifyPlainLine(escapeHtmlPlain(line)));
    }
  }
  flushText();
  flushQuote();
  return `<div class="rf-plain-body">${blocks.join("")}</div>`;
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
  if (darkPaper) {
    try {
      const darkDoc = new DOMParser().parseFromString(clean, "text/html");
      adaptHtmlForDarkPaper(darkDoc);
      clean = darkDoc.body.innerHTML;
    } catch {
      // Fallback to CSS base colors
    }
  }
  if (highlightTerms.length > 0) {
    clean = applyTextNodeHighlights(clean, highlightTerms);
  }
  const bg = darkPaper ? "#191919" : "#ffffff";
  const fg = darkPaper ? "#eaeaea" : "#161616";
  const muted = darkPaper ? "#adadad" : "#666666";
  const border = darkPaper ? "#2c2c2c" : "#e4e4e4";
  const quoteBorder = darkPaper ? "#464646" : "#e4e4e4";
  const linkColor = darkPaper ? "#78a6f2" : "#2e64c5";
  const markBg = darkPaper ? "#664d03" : "#fef08a";
  const markFg = darkPaper ? "#fff8dc" : "#161616";
  const quoteCollapseCss = collapseQuotes
    ? `.rf-quote-wrap, .rf-quote, .rf-quote-divider, .gmail_quote, .yahoo_quoted, blockquote[type="cite"], #divRplyFwdMsg { display: none; }`
    : "";
  const darkBaseCss = darkPaper
    ? `html { color-scheme: dark; }
  th { background-color: #242424; font-weight: 600; }
  table, th, td { border-color: ${border} !important; }
  .rf-quote-meta, .rf-quote-divider { color: ${muted} !important; }
  blockquote.rf-quote { border-left-color: ${quoteBorder} !important; }`
    : `html { color-scheme: light; }
  .rf-quote-meta { color: #57534e; }`;

  return `<!doctype html>
<html lang="${lang}">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none';" />
<style>
  *, *::before, *::after { box-sizing: border-box; }
  ${darkBaseCss}
  html, body { margin: 0; padding: 0; background: ${bg}; color: ${fg}; }
  body { padding: 16px 20px; font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif; font-size: ${fontSize}px; line-height: 1.65; word-break: break-word; overflow-wrap: anywhere; }
  a { color: ${linkColor}; text-decoration: underline; }
  img { max-width: 100%; height: auto; }
  img[data-rf-blocked="1"] { display: inline-block; padding: 2px 6px; border: 1px dashed ${border}; border-radius: 4px; font-size: 11px; color: ${muted}; }
  table { max-width: 100%; border-color: ${border}; border-collapse: collapse; }
  pre { overflow-x: auto; max-width: 100%; white-space: pre-wrap; padding: 10px 12px; border-radius: 4px; background: ${darkPaper ? "#242424" : "#f5f5f5"}; border: 1px solid ${border}; font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.9em; }
  hr { border: 0; border-top: 1px solid ${border}; margin: 14px 0; }
  .rf-plain-body { white-space: pre-wrap; overflow-wrap: anywhere; max-width: 78ch; }
  blockquote { margin: 12px 0; padding: 6px 12px; border-left: 2px solid ${quoteBorder}; color: ${muted}; }
  ${quoteCollapseCss}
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
  remoteFetchState: "idle" | "loading" | "done" = "done",
  loadingImageAlt = translate("zh-CN", "reading.loadingImageAlt"),
  failedImageAlt = translate("zh-CN", "reading.failedImageAlt"),
): { html: string; isPlainText: boolean } {
  if (!sanitizedHtml || !sanitizedHtml.trim()) {
    return { html: formatPlaintextToSafeHtml(textBody), isPlainText: true };
  }
  try {
    const doc = new DOMParser().parseFromString(sanitizedHtml, "text/html");
    doc.querySelectorAll("img[src]").forEach((img) => {
      const origSrc = (img.getAttribute("src") ?? "").trim();
      if (!/^https?:\/\//i.test(origSrc)) return;
      const resolved = shouldLoadRemote ? resolvedImages[origSrc] : undefined;
      if (resolved) {
        img.setAttribute("src", resolved);
        img.removeAttribute("data-rf-blocked");
      } else {
        const w = Number(img.getAttribute("width") ?? "");
        const h = Number(img.getAttribute("height") ?? "");
        const isTrackingPixel = (w > 0 && w <= 2) || (h > 0 && h <= 2);
        img.removeAttribute("src");
        if (isTrackingPixel) {
          (img as HTMLElement).style.display = "none";
          return;
        }
        img.setAttribute("data-rf-blocked", "1");
        if (!img.getAttribute("alt")) {
          if (!shouldLoadRemote) {
            img.setAttribute("alt", blockedImageAlt);
          } else if (remoteFetchState === "loading") {
            img.setAttribute("alt", loadingImageAlt);
          } else {
            img.setAttribute("alt", failedImageAlt);
          }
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

function filterVisibleAttachments(attachments: AttachmentMeta[], htmlBody: string | null | undefined): AttachmentMeta[] {
  if (!attachments.length) return attachments;
  const html = htmlBody ?? "";
  return attachments.filter((att) => {
    if (att.is_inline) return false;
    const cid = att.content_id?.trim().replace(/^<|>$/g, "").trim();
    if (!cid) return true;
    const escaped = cid.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    return !new RegExp(`cid:${escaped}(?:$|["'\\s>/?#&])`, "i").test(html);
  });
}

function isTnefAttachmentMeta(att: AttachmentMeta): boolean {
  const ct = (att.content_type || "").split(";")[0].trim().toLowerCase();
  if (ct === "application/ms-tnef" || ct === "application/vnd.ms-tnef") {
    return true;
  }
  return (att.filename || "").trim().toLowerCase() === "winmail.dat";
}

interface AttachmentStripProps {
  messageId: string;
  attachments: AttachmentMeta[];
  htmlBody?: string | null;
  strokeW: number;
  onPreview: (messageId: string, att: AttachmentMeta, tnefInner?: TnefAttachmentInfo) => void;
}

function AttachmentStrip({ messageId, attachments, htmlBody, strokeW, onPreview }: AttachmentStripProps) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const [singleRowLimit, setSingleRowLimit] = useState<number | null>(null);
  const [tnefState, setTnefState] = useState<
    Record<string, { open: boolean; loading: boolean; listing?: TnefListing; error?: string }>
  >({});
  const containerRef = useRef<HTMLDivElement | null>(null);
  const clickTimerRef = useRef<number | null>(null);
  const currentMessageIdRef = useRef(messageId);
  currentMessageIdRef.current = messageId;
  useEffect(() => {
    setExpanded(false);
    setSingleRowLimit(null);
    setTnefState({});
  }, [messageId]);
  useEffect(() => {
    return () => {
      if (clickTimerRef.current !== null) {
        window.clearTimeout(clickTimerRef.current);
      }
    };
  }, []);
  const visibleAttachments = useMemo(
    () => filterVisibleAttachments(attachments, htmlBody),
    [attachments, htmlBody],
  );

  useEffect(() => {
    const el = containerRef.current;
    if (!el || visibleAttachments.length <= 1) {
      setSingleRowLimit(null);
      return;
    }
    const recompute = () => {
      const w = el.clientWidth;
      if (w <= 0) {
        setSingleRowLimit(null);
        return;
      }
      // Reserve space for "+N more" + "Save all" controls so collapsed strip stays strictly on 1 row
      const reservePx = visibleAttachments.length > 1 ? 220 : 0;
      const budget = Math.max(180, w - reservePx);
      const estimatedChipPx = 256;
      const fit = Math.max(1, Math.floor(budget / estimatedChipPx));
      setSingleRowLimit(fit < visibleAttachments.length ? fit : null);
    };
    recompute();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(recompute);
    ro.observe(el);
    return () => ro.disconnect();
  }, [visibleAttachments.length]);

  if (visibleAttachments.length === 0) return null;
  const fallbackThreshold = 4;
  const effectiveThreshold = singleRowLimit ?? fallbackThreshold;
  const hiddenCount =
    !expanded && visibleAttachments.length > effectiveThreshold
      ? visibleAttachments.length - effectiveThreshold
      : 0;
  const displayedAttachments =
    hiddenCount > 0 ? visibleAttachments.slice(0, effectiveThreshold) : visibleAttachments;

  const handleOpenSystemApp = (att: AttachmentMeta) => {
    void api
      .openAttachmentWithSystemApp(messageId, att.part_index, att.filename)
      .catch((err) => toast.error(t("reading.openAttachmentFailed", { err: String(err) })));
  };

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

  const handleToggleTnef = (att: AttachmentMeta) => {
    const reqMessageId = messageId;
    const idx = att.part_index;
    const key = `${reqMessageId}:${idx}`;
    const cur = tnefState[key];
    if (cur?.open) {
      setTnefState((prev) => ({ ...prev, [key]: { ...prev[key], open: false } }));
      return;
    }
    if (cur?.listing) {
      setTnefState((prev) => ({ ...prev, [key]: { ...prev[key], open: true } }));
      return;
    }
    setTnefState((prev) => ({ ...prev, [key]: { open: true, loading: true } }));
    void api
      .listTnefAttachments(reqMessageId, idx)
      .then((listing) => {
        if (currentMessageIdRef.current !== reqMessageId) return;
        setTnefState((prev) => ({ ...prev, [key]: { open: true, loading: false, listing } }));
      })
      .catch((err) => {
        if (currentMessageIdRef.current !== reqMessageId) return;
        setTnefState((prev) => ({
          ...prev,
          [key]: { open: true, loading: false, error: String(err) },
        }));
      });
  };

  const handleSaveTnefAs = async (att: AttachmentMeta, inner: TnefAttachmentInfo) => {
    try {
      const dest = await api.pickSaveAttachmentPath(inner.filename);
      if (!dest) return;
      const saved = await api.extractTnefAttachmentToPath(messageId, att.part_index, inner.index, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("reading.saveAttachFailed", { err: String(err) }));
    }
  };

  const handleOpenTnefSystem = (att: AttachmentMeta, inner: TnefAttachmentInfo) => {
    void api
      .openTnefAttachmentWithSystemApp(messageId, att.part_index, inner.index)
      .catch((err) => toast.error(t("reading.openAttachmentFailed", { err: String(err) })));
  };

  const openTnefEntries = visibleAttachments.filter(
    (att) => isTnefAttachmentMeta(att) && tnefState[`${messageId}:${att.part_index}`]?.open,
  );

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
      <div
        ref={containerRef}
        className={`rf-attachments${!expanded && hiddenCount > 0 ? " rf-attachments-collapsed" : ""}`}
      >
        {displayedAttachments.map((att) => {
          const isTnef = isTnefAttachmentMeta(att);
          const tState = tnefState[`${messageId}:${att.part_index}`];
          return (
            <div key={att.id} className="rf-attach-chip-group">
              <button
                type="button"
                className="rf-attach-chip-main"
                aria-expanded={isTnef ? Boolean(tState?.open) : undefined}
                onClick={() => {
                  if (isTnef) {
                    handleToggleTnef(att);
                    return;
                  }
                  if (clickTimerRef.current !== null) {
                    window.clearTimeout(clickTimerRef.current);
                  }
                  clickTimerRef.current = window.setTimeout(() => {
                    clickTimerRef.current = null;
                    onPreview(messageId, att);
                  }, 220);
                }}
                onDoubleClick={(e) => {
                  if (isTnef) return;
                  e.preventDefault();
                  if (clickTimerRef.current !== null) {
                    window.clearTimeout(clickTimerRef.current);
                    clickTimerRef.current = null;
                  }
                  handleOpenSystemApp(att);
                }}
                title={
                  att.is_cached === false
                    ? `${t("reading.uncachedAttachmentTip")} · ${t("reading.openAttachmentSystemTip")}`
                    : t("reading.openAttachmentSystemTip")
                }
              >
                <Paperclip size={12} strokeWidth={strokeW} style={{ flexShrink: 0 }} />
                {att.is_cached === false && (
                  <span title={t("reading.uncachedAttachmentTip")} style={{ display: "inline-flex", color: "var(--ink-tertiary)", flexShrink: 0 }}>
                    <Cloud size={11} />
                  </span>
                )}
                <span style={{ maxWidth: 180, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {att.filename}
                </span>
                <span className="tabular" style={{ color: "var(--ink-tertiary)", whiteSpace: "nowrap", flexShrink: 0 }}>
                  {formatSize(att.size_bytes)}
                </span>
              </button>
              {isTnef ? (
                <button
                  type="button"
                  className="rf-attach-chip-act"
                  style={{ width: "auto", padding: "0 6px", fontSize: 11, whiteSpace: "nowrap" }}
                  aria-expanded={Boolean(tState?.open)}
                  onClick={() => handleToggleTnef(att)}
                  title={tState?.open ? t("reading.tnefCollapse") : t("reading.tnefExpand")}
                >
                  {tState?.open ? t("reading.tnefCollapse") : t("reading.tnefExpand")}
                </button>
              ) : (
                <button
                  type="button"
                  className="rf-attach-chip-act"
                  onClick={() => onPreview(messageId, att)}
                  title={t("attach.previewBtn")}
                  aria-label={t("reading.previewAria", { filename: att.filename })}
                >
                  <Eye size={11} />
                </button>
              )}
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
          );
        })}
        {hiddenCount > 0 && (
          <button
            type="button"
            className="rf-btn-secondary"
            style={{ height: 26, fontSize: 11.5 }}
            onClick={() => setExpanded(true)}
          >
            <span>{t("reading.showMoreAttach", { count: hiddenCount })}</span>
          </button>
        )}
        {expanded && visibleAttachments.length > effectiveThreshold && (
          <button
            type="button"
            className="rf-btn-secondary"
            style={{ height: 26, fontSize: 11.5 }}
            onClick={() => setExpanded(false)}
          >
            <span>{t("reading.collapseAttach")}</span>
          </button>
        )}
        {visibleAttachments.length > 1 && (
          <button type="button" className="rf-btn-secondary" style={{ height: 26, fontSize: 11.5 }} onClick={() => void handleSaveAll()}>
            <FolderDown size={12} />
            <span>{t("reading.saveAllBtn", { count: visibleAttachments.length })}</span>
          </button>
        )}
      </div>
      {openTnefEntries.map((att) => {
        const st = tnefState[`${messageId}:${att.part_index}`];
        if (!st) return null;
        return (
          <div
            key={`tnef_${att.id}`}
            style={{
              borderLeft: "2px solid var(--edge)",
              paddingLeft: 10,
              display: "flex",
              flexDirection: "column",
              gap: 6,
            }}
          >
            {st.loading ? (
              <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                {t("reading.tnefLoading")}
              </div>
            ) : st.error ? (
              <div style={{ fontSize: 11.5, color: "var(--status-danger)" }}>
                {t("reading.tnefLoadFailed", { err: st.error })}
              </div>
            ) : st.listing ? (
              <>
                {st.listing.files.length > 0 ? (
                  <div className="rf-attachments">
                    {st.listing.files.map((inner) => (
                      <div key={`tnef_${att.part_index}_${inner.index}`} className="rf-attach-chip-group">
                        <button
                          type="button"
                          className="rf-attach-chip-main"
                          onClick={() => {
                            if (clickTimerRef.current !== null) {
                              window.clearTimeout(clickTimerRef.current);
                            }
                            clickTimerRef.current = window.setTimeout(() => {
                              clickTimerRef.current = null;
                              onPreview(messageId, att, inner);
                            }, 220);
                          }}
                          onDoubleClick={(e) => {
                            e.preventDefault();
                            if (clickTimerRef.current !== null) {
                              window.clearTimeout(clickTimerRef.current);
                              clickTimerRef.current = null;
                            }
                            handleOpenTnefSystem(att, inner);
                          }}
                          title={t("reading.openAttachmentSystemTip")}
                        >
                          <Paperclip size={11} strokeWidth={strokeW} style={{ flexShrink: 0 }} />
                          <span style={{ maxWidth: 180, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                            {inner.filename}
                          </span>
                          <span className="tabular" style={{ color: "var(--ink-tertiary)", whiteSpace: "nowrap", flexShrink: 0 }}>
                            {formatSize(inner.size_bytes)}
                          </span>
                        </button>
                        <button
                          type="button"
                          className="rf-attach-chip-act"
                          onClick={() => onPreview(messageId, att, inner)}
                          title={t("attach.previewBtn")}
                          aria-label={t("reading.previewAria", { filename: inner.filename })}
                        >
                          <Eye size={11} />
                        </button>
                        <button
                          type="button"
                          className="rf-attach-chip-act"
                          onClick={() => {
                            void api
                              .extractTnefAttachment(messageId, att.part_index, inner.index)
                              .then((dest) => toast.success(t("reading.downloadedTo", { path: dest })))
                              .catch((err) => toast.error(t("reading.downloadFailed", { err: String(err) })));
                          }}
                          title={t("reading.quickDownloadTip")}
                          aria-label={t("reading.downloadAria", { filename: inner.filename })}
                        >
                          <Download size={11} />
                        </button>
                        <button
                          type="button"
                          className="rf-attach-chip-act"
                          onClick={() => void handleSaveTnefAs(att, inner)}
                          title={t("preview.saveAsEllipsis")}
                          aria-label={t("reading.saveAsAria", { filename: inner.filename })}
                        >
                          <FileDown size={11} />
                        </button>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                    {t("reading.tnefEmpty")}
                  </div>
                )}
                {st.listing.partial_warning && (
                  <div style={{ fontSize: 11.5, color: "var(--status-warn)" }}>
                    {t("reading.tnefPartialWarn")}
                  </div>
                )}
                {st.listing.unexpandable_items.length > 0 && (
                  <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                    {t("reading.tnefUnexpandable", {
                      items: st.listing.unexpandable_items.join(", "),
                    })}
                  </div>
                )}
              </>
            ) : null}
          </div>
        );
      })}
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
  accounts: Account[];
  folders: Folder[];
  trustedSenders: string[];
  shouldLoadRemote: boolean;
  loadingRemote: boolean;
  resolvedImages: Record<string, string>;
  onToggleExpand: () => void;
  onRetryLoad: (item: ThreadItem) => void;
  onReplyItem: (mode: "reply" | "reply_all" | "forward", item: ThreadItem) => void;
  onReplyOnlyItem?: (item: ThreadItem, targetAddr: string) => void;
  onMailto: (to: string) => void;
  onSearchAddress?: (query: string) => void;
  onOpenContacts?: (query?: string) => void;
  onTrustSender: (senderAddr: string) => Promise<void>;
  onUntrustSender?: (senderAddr: string) => Promise<void> | void;
  onRejectSender?: (header: MessageHeader) => Promise<void> | void;
  onSelectFolder?: (accountId: string, folderId: string) => void;
  onViewSourceItem?: (item: ThreadItem) => void;
  onExportEml: (messageId: string, subject: string) => void;
  onPreviewAttachment: (messageId: string, att: AttachmentMeta, tnefInner?: TnefAttachmentInfo) => void;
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
  accounts,
  folders,
  trustedSenders,
  shouldLoadRemote,
  loadingRemote,
  resolvedImages,
  onToggleExpand,
  onRetryLoad,
  onReplyItem,
  onReplyOnlyItem,
  onMailto,
  onSearchAddress,
  onOpenContacts,
  onTrustSender,
  onUntrustSender,
  onRejectSender,
  onSelectFolder,
  onViewSourceItem,
  onExportEml,
  onPreviewAttachment,
  onBindIframeEvents,
}: StackedThreadCardProps) {
  const { t, lang } = useI18n();
  const cardIframeRef = useRef<HTMLIFrameElement | null>(null);
  const [headerExpanded, setHeaderExpanded] = useState(false);
  const visibleThreadAttachments = useMemo(
    () => filterVisibleAttachments(item.attachments, item.sanitized_html),
    [item.attachments, item.sanitized_html],
  );
  const srcDoc = useMemo(() => {
    if (!expanded || !item.body_loaded) return "";
    const { html, isPlainText } = prepareBodyHtmlWithRemoteImages(
      item.sanitized_html,
      item.text_body,
      shouldLoadRemote,
      resolvedImages,
      t("reading.blockedImageAlt"),
      loadingRemote ? "loading" : "done",
      t("reading.loadingImageAlt"),
      t("reading.failedImageAlt"),
    );
    return buildSandboxedSrcDoc(html, fontSize, darkPaper, isPlainText ? false : collapseQuotes, highlightTerms, lang);
  }, [expanded, item.body_loaded, item.sanitized_html, item.text_body, shouldLoadRemote, loadingRemote, resolvedImages, fontSize, darkPaper, collapseQuotes, highlightTerms, t, lang]);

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
          {(visibleThreadAttachments.length > 0 || (!item.body_loaded && item.header.has_attachment)) && (
            <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", display: "inline-flex", alignItems: "center", gap: 2 }}>
              <Paperclip size={11} />
              {visibleThreadAttachments.length > 0 ? visibleThreadAttachments.length : null}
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
            <MessageHeaderMeta
              header={item.header}
              replyTo={item.reply_to ?? null}
              warnings={item.warnings}
              variant="compact"
              expanded={headerExpanded}
              onToggleExpanded={() => setHeaderExpanded((v) => !v)}
              accounts={accounts}
              folders={folders}
              trustedSenders={trustedSenders}
              strokeW={strokeW}
              onMailto={onMailto}
              onReplyOnly={
                onReplyOnlyItem ? (addr) => onReplyOnlyItem(item, addr) : undefined
              }
              onSearchAddress={onSearchAddress}
              onOpenContacts={onOpenContacts}
              onTrustSender={onTrustSender}
              onUntrustSender={onUntrustSender}
              onRejectSender={onRejectSender}
              onSelectFolder={onSelectFolder}
            />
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

          {visibleThreadAttachments.length > 0 && (
            <div style={{ padding: "6px 14px", borderBottom: "1px solid var(--edge)" }}>
              <AttachmentStrip
                messageId={item.header.id}
                attachments={visibleThreadAttachments}
                htmlBody={item.sanitized_html}
                strokeW={strokeW}
                onPreview={onPreviewAttachment}
              />
            </div>
          )}

          {!item.body_loaded ? (
            <div className="rf-empty-state" role="status" aria-live="polite" style={{ padding: "16px", minHeight: 56, gap: 8 }}>
              {loadingBody ? (
                <div>{t("reading.loading")}</div>
              ) : (
                <>
                  <div style={{ color: "var(--status-danger)" }}>{t("reading.loadItemFailed")}</div>
                  <button type="button" className="rf-btn-secondary" onClick={() => onRetryLoad(item)}>
                    {t("reading.retryLoad")}
                  </button>
                </>
              )}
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
  accounts = [],
  folders = [],
  resolvedTheme,
  darkSafePaper: darkSafePaperProp,
  onToggleDarkSafePaper,
  headerExpanded: headerExpandedProp,
  onToggleHeaderExpanded,
  fontSize,
  collapseQuotesDefault = true,
  confirmShortcutSend = false,
  conversationMode = false,
  highlightQuery = "",
  isStandaloneTab = false,
  paneLayout = "right",
  labelMenuTrigger = 0,
  findTrigger = 0,
  syncPolicy = null,
  hydratingId = null,
  hydrationError = null,
  onHydrateMessage,
  onRetryDetail,
  onEditRemoteDraft,
  onZoom,
  onSelectMessage,
  onOpenInTab,
  onViewSource,
  onReply,
  onReplyToAddress,
  onMailto,
  onSearchAddress,
  onOpenContacts,
  onQuickSend,
  onPopOutQuickReply,
  onTrustSender,
  onUntrustSender,
  onRejectSender,
  onSelectFolder,
  onToggleStar,
  onToggleRead,
  onToggleLabel,
  onClickLabelFilter,
  onMoveRole,
  multiSelectCount = 0,
  allMatchingSelected = false,
  totalMatchingCount = 0,
  loadedSelectCount = 0,
  onSelectAllMatching,
  onClearMultiSelection,
  onBulkMarkRead,
  onBulkStar,
  onBulkMoveRole,
  onBulkMoveToFolder,
  onBulkApplyLabel,
}: ReadingPaneProps) {
  const { t, lang } = useI18n();
  const [localDarkSafePaper, setLocalDarkSafePaper] = useState(false);
  const darkSafePaper = darkSafePaperProp ?? localDarkSafePaper;
  const toggleDarkSafePaper = onToggleDarkSafePaper ?? (() => setLocalDarkSafePaper((v) => !v));
  const [localHeaderExpanded, setLocalHeaderExpanded] = useState(false);
  const headerExpanded = headerExpandedProp ?? localHeaderExpanded;
  const toggleHeaderExpanded =
    onToggleHeaderExpanded ?? (() => setLocalHeaderExpanded((v) => !v));
  const [subjectMenu, setSubjectMenu] = useState<SubjectMenuState | null>(null);
  const [collapseQuotes, setCollapseQuotes] = useState(collapseQuotesDefault);
  const [showThreadList, setShowThreadList] = useState(paneLayout !== "bottom");
  useEffect(() => {
    setShowThreadList(paneLayout !== "bottom");
  }, [paneLayout]);
  const [expandedCards, setExpandedCards] = useState<Record<string, boolean>>({});
  const prevThreadInitKeyRef = useRef<string | null>(null);
  const [loadedItems, setLoadedItems] = useState<Record<string, ThreadItem>>({});
  const [loadingItemIds, setLoadingItemIds] = useState<Record<string, boolean>>({});
  const [multiLabelMenuOpen, setMultiLabelMenuOpen] = useState(false);
  const [labelMenuOpen, setLabelMenuOpen] = useState(false);
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);
  const [quickLabelInput, setQuickLabelInput] = useState("");
  const [findOpen, setFindOpen] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const [findMatchCount, setFindMatchCount] = useState(0);
  const [findActiveIndex, setFindActiveIndex] = useState(0);
  const findInputRef = useRef<HTMLInputElement | null>(null);
  const findMarksRef = useRef<HTMLElement[]>([]);
  const paneRef = useRef<HTMLElement | null>(null);
  const [quickReply, setQuickReply] = useState("");
  const [sendingQuick, setSendingQuick] = useState(false);
  const [confirmQuickSendOpen, setConfirmQuickSendOpen] = useState(false);
  const [quickOutgoingWarnDialog, setQuickOutgoingWarnDialog] = useState<{
    warnings: OutgoingWarning[];
    replyToMismatch?: { replyTo: string; from: string };
    checkError?: string;
  } | null>(null);

  useEffect(() => {
    setQuickOutgoingWarnDialog(null);
  }, [detail?.header.id]);
  const [allowRemoteForMsgId, setAllowRemoteForMsgId] = useState<string | null>(null);
  const allowRemoteForMsg = Boolean(detail && allowRemoteForMsgId === detail.header.id);
  const [resolvedImages, setResolvedImages] = useState<Record<string, string>>({});
  const [loadingRemote, setLoadingRemote] = useState(false);
  const [previewTarget, setPreviewTarget] = useState<{
    messageId: string;
    partIndex: number;
    filename: string;
    tnefIndex: number | null;
  } | null>(null);
  const [hoveredLink, setHoveredLink] = useState<{
    href: string;
    mismatch: { displayedHost: string; actualHost: string } | null;
  } | null>(null);
  const [linkMismatchConfirm, setLinkMismatchConfirm] = useState<{
    displayedHost: string;
    actualHost: string;
    href: string;
  } | null>(null);
  const [localHydratingId, setLocalHydratingId] = useState<string | null>(null);
  const [localHydrationErrors, setLocalHydrationErrors] = useState<Record<string, string>>({});
  const [unsubConfirm, setUnsubConfirm] = useState<{ messageId: string; domain: string } | null>(null);
  const [unsubBusy, setUnsubBusy] = useState(false);
  const [unsubscribedIds, setUnsubscribedIds] = useState<Set<string>>(() => new Set());
  const [otpCopiedKey, setOtpCopiedKey] = useState<string | null>(null);
  const otpCopiedTimerRef = useRef<number | null>(null);
  const autoHydratedIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    return () => {
      if (otpCopiedTimerRef.current !== null) {
        window.clearTimeout(otpCopiedTimerRef.current);
        otpCopiedTimerRef.current = null;
      }
      if (iframeRef.current) {
        iframeCleanupRef.current.get(iframeRef.current)?.();
      }
    };
  }, []);
  const draftTimerRef = useRef<number | null>(null);
  const hadQuickDraftRef = useRef(false);
  const quickEditedRef = useRef(false);
  const quickLabelInputRef = useRef<HTMLInputElement | null>(null);
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const iframeCleanupRef = useRef<WeakMap<HTMLIFrameElement, () => void>>(new WeakMap());
  const onMailtoRef = useRef(onMailto);
  onMailtoRef.current = onMailto;
  const tRef = useRef(t);
  tRef.current = t;
  const resolvedImagesRef = useRef<Record<string, string>>({});
  resolvedImagesRef.current = resolvedImages;
  const loadedItemsRef = useRef<Record<string, ThreadItem>>({});
  loadedItemsRef.current = loadedItems;
  const inFlightItemRef = useRef<Record<string, Promise<ThreadItem | null>>>({});
  const activeThreadIdRef = useRef<string | null>(null);
  const strokeW = resolvedTheme === "dark" ? 1.8 : 1.65;

  const closeLabelMenu = useCallback(() => setLabelMenuOpen(false), []);
  const closeMoreMenu = useCallback(() => setMoreMenuOpen(false), []);

  const labelPopover = useAnchoredPopover({
    open: labelMenuOpen,
    onClose: closeLabelMenu,
    menuWidth: 210,
    menuHeight: 240,
    align: "left",
  });

  const morePopover = useAnchoredPopover({
    open: moreMenuOpen,
    onClose: closeMoreMenu,
    menuWidth: 248,
    menuHeight: 300,
    align: "right",
    keyboardNavigation: true,
  });

  const clearFindMarks = useCallback(() => {
    const iframes: HTMLIFrameElement[] = [];
    if (iframeRef.current) iframes.push(iframeRef.current);
    if (paneRef.current) {
      paneRef.current.querySelectorAll("iframe.rf-conv-iframe").forEach((el) => {
        if (el instanceof HTMLIFrameElement) iframes.push(el);
      });
    }
    for (const frame of iframes) {
      try {
        const doc = frame.contentDocument;
        if (!doc) continue;
        doc.querySelectorAll("mark[data-rf-find='1']").forEach((mark) => {
          const parent = mark.parentNode;
          if (!parent) return;
          parent.replaceChild(doc.createTextNode(mark.textContent ?? ""), mark);
          parent.normalize();
        });
      } catch {
        // Ignore cross-origin / unloaded frames
      }
    }
    findMarksRef.current = [];
  }, []);

  const runInMessageFind = useCallback(
    (query: string, focusIndex = 0) => {
      clearFindMarks();
      const q = query.trim();
      if (!q) {
        setFindMatchCount(0);
        setFindActiveIndex(0);
        return;
      }
      const lowerQ = q.toLowerCase();
      const iframes: HTMLIFrameElement[] = [];
      if (iframeRef.current) iframes.push(iframeRef.current);
      if (paneRef.current) {
        paneRef.current.querySelectorAll("iframe.rf-conv-iframe").forEach((el) => {
          if (el instanceof HTMLIFrameElement) iframes.push(el);
        });
      }
      const marks: HTMLElement[] = [];
      for (const frame of iframes) {
        try {
          const doc = frame.contentDocument;
          if (!doc?.body) continue;
          const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
          const textNodes: Text[] = [];
          let cur = walker.nextNode();
          while (cur) {
            const parentTag = cur.parentElement?.tagName;
            if (parentTag !== "STYLE" && parentTag !== "SCRIPT" && (cur.nodeValue ?? "").toLowerCase().includes(lowerQ)) {
              textNodes.push(cur as Text);
            }
            cur = walker.nextNode();
          }
          for (const node of textNodes) {
            const text = node.nodeValue ?? "";
            const lower = text.toLowerCase();
            let cursor = 0;
            let idx = lower.indexOf(lowerQ, cursor);
            if (idx < 0) continue;
            const frag = doc.createDocumentFragment();
            while (idx >= 0) {
              if (idx > cursor) frag.appendChild(doc.createTextNode(text.slice(cursor, idx)));
              const m = doc.createElement("mark");
              m.setAttribute("data-rf-find", "1");
              m.style.background = "#fde047";
              m.style.color = "#161616";
              m.style.padding = "0 1px";
              m.style.borderRadius = "2px";
              m.textContent = text.slice(idx, idx + q.length);
              frag.appendChild(m);
              marks.push(m);
              cursor = idx + q.length;
              idx = lower.indexOf(lowerQ, cursor);
            }
            if (cursor < text.length) frag.appendChild(doc.createTextNode(text.slice(cursor)));
            node.parentNode?.replaceChild(frag, node);
          }
        } catch {
          // Ignore unloaded frames
        }
      }
      findMarksRef.current = marks;
      setFindMatchCount(marks.length);
      if (marks.length > 0) {
        const clamped = ((focusIndex % marks.length) + marks.length) % marks.length;
        setFindActiveIndex(clamped);
        marks.forEach((m, i) => {
          m.style.background = i === clamped ? "#f97316" : "#fde047";
          m.style.color = i === clamped ? "#ffffff" : "#161616";
        });
        marks[clamped].scrollIntoView({ block: "center", behavior: "smooth" });
      } else {
        setFindActiveIndex(0);
      }
    },
    [clearFindMarks],
  );

  const stepFindMatch = useCallback((delta: number) => {
    const marks = findMarksRef.current;
    if (marks.length === 0) return;
    setFindActiveIndex((prev) => {
      const next = ((prev + delta) % marks.length + marks.length) % marks.length;
      marks.forEach((m, i) => {
        m.style.background = i === next ? "#f97316" : "#fde047";
        m.style.color = i === next ? "#ffffff" : "#161616";
      });
      marks[next].scrollIntoView({ block: "center", behavior: "smooth" });
      return next;
    });
  }, []);

  useEffect(() => {
    if (findTrigger <= 0) return;
    setFindOpen(true);
    window.setTimeout(() => {
      findInputRef.current?.focus();
      findInputRef.current?.select();
    }, 0);
  }, [findTrigger]);

  useEffect(() => {
    if (!findOpen) {
      clearFindMarks();
      setFindMatchCount(0);
      setFindActiveIndex(0);
      return;
    }
    runInMessageFind(findQuery, 0);
  }, [findOpen, findQuery, detail?.header.id, runInMessageFind, clearFindMarks]);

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
  // Only re-initialize when the active thread/message/mode changes so 2s auto-mark-read does not collapse manually expanded cards.
  useEffect(() => {
    if (!detail || !conversationMode || detail.thread.length <= 1) {
      prevThreadInitKeyRef.current = null;
      setExpandedCards({});
      return;
    }
    const threadKey = `${detail.header.thread_id}|${detail.header.id}|${detail.thread.length}`;
    if (prevThreadInitKeyRef.current === threadKey) {
      return;
    }
    prevThreadInitKeyRef.current = threadKey;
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
    setMoreMenuOpen(false);
    setLabelMenuOpen(true);
    window.setTimeout(() => quickLabelInputRef.current?.focus(), 0);
  }, [labelMenuTrigger, detail]);

  useEffect(() => {
    setQuickReply("");
    setLabelMenuOpen(false);
    setMoreMenuOpen(false);
    setSubjectMenu(null);
    setAllowRemoteForMsgId(null);
    resolvedImagesRef.current = {};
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
      void api
        .saveDraft({
          id: `qr_${detail.header.id}`,
          account_id: detail.header.account_id,
          to_addrs: detail.reply_to?.trim() || detail.header.from_addr,
          subject: buildReplySubject(detail.header.subject, "reply", lang),
          text_body: quickReply,
          in_reply_to: detail.header.rfc_message_id,
        })
        .catch(() => {});
    }, 200);
    return () => {
      if (draftTimerRef.current) window.clearTimeout(draftTimerRef.current);
    };
  }, [detail, quickReply, lang]);

  const effectiveDarkPaper = resolvedTheme === "dark" && !darkSafePaper;

  const hasQuote = useMemo(() => {
    if (!detail) return false;
    const matchQuote = (html: string | null | undefined, text?: string) => {
      if (html) {
        return /(?:<blockquote|class=["'][^"']*(?:rf-quote|gmail_quote|yahoo_quoted)|id=["']divRplyFwdMsg["'])/i.test(
          html,
        );
      }
      return Boolean(text && /(?:^|\n)\s*>/.test(text));
    };
    if (isStackedConv) {
      return effectiveThread.some(
        (item) => item.body_loaded && matchQuote(item.sanitized_html, item.text_body),
      );
    }
    return matchQuote(detail.sanitized_html, detail.text_body);
  }, [detail, isStackedConv, effectiveThread]);

  const trustedSet = useMemo(
    () => new Set(trustedSenders.map((s) => s.trim().toLowerCase()).filter(Boolean)),
    [trustedSenders],
  );

  const isSenderTrusted = useCallback(
    (addr: string | undefined) => Boolean(addr && trustedSet.has(addr.trim().toLowerCase())),
    [trustedSet],
  );

  // Decision 1 (A3): auto-load remote images ONLY when the sender is trusted AND
  // receiving-server Authentication-Results passed (`sender_auth === "pass"`).
  // `fail` and `unverifiable` never auto-load; manual load remains available per message.
  const isSenderAutoRemoteAllowed = useCallback(
    (header: { from_addr?: string; sender_auth?: string } | undefined) =>
      Boolean(header && isSenderTrusted(header.from_addr) && header.sender_auth === "pass"),
    [isSenderTrusted],
  );

  const triggerHydrate = useCallback(
    async (messageId: string, downloadFull: boolean): Promise<boolean> => {
      if (onHydrateMessage) {
        const res = await onHydrateMessage(messageId, downloadFull);
        return Boolean(res);
      }
      setLocalHydratingId(messageId);
      setLocalHydrationErrors((prev) => {
        if (!(messageId in prev)) return prev;
        const next = { ...prev };
        delete next[messageId];
        return next;
      });
      try {
        await api.hydrateMessageContent(messageId, downloadFull);
        toast.success(t("reading.hydrateSuccess"));
        return true;
      } catch (err) {
        const msg = String(err);
        setLocalHydrationErrors((prev) => ({ ...prev, [messageId]: msg }));
        toast.error(t("reading.hydrateFailed", { err: msg }));
        return false;
      } finally {
        setLocalHydratingId((prev) => (prev === messageId ? null : prev));
      }
    },
    [onHydrateMessage, t],
  );

  useEffect(() => {
    const curId = detail?.header.id;
    const syncState = detail?.header.sync_state;
    if (!curId || syncState !== "headers_only") return;
    if (!syncPolicy || syncPolicy.hydrate_on_open === "manual") return;
    if (autoHydratedIdsRef.current.has(curId)) return;
    autoHydratedIdsRef.current.add(curId);
    void triggerHydrate(curId, syncPolicy.hydrate_on_open === "auto_full").then((ok) => {
      if (!ok) {
        autoHydratedIdsRef.current.delete(curId);
      }
    });
  }, [detail?.header.id, detail?.header.sync_state, syncPolicy, triggerHydrate]);

  const effectiveHydrationError = detail
    ? (hydrationError ?? localHydrationErrors[detail.header.id] ?? null)
    : null;
  const preferFullHydrateFallback = Boolean(
    effectiveHydrationError &&
      /bodystructure|no body sections|auto-hydration cap/i.test(effectiveHydrationError),
  );
  const unresolvedCidCount = useMemo(() => {
    if (!detail || detail.header.sync_state !== "body_only" || !detail.sanitized_html) return 0;
    const matches = detail.sanitized_html.match(/<img\b[^>]*\bsrc\s*=\s*["']cid:[^"']+["']/gi);
    return matches ? matches.length : 0;
  }, [detail]);
  const isRemoteDraftMsg = useMemo(() => {
    if (!detail) return false;
    return folders.some((f) => f.id === detail.header.folder_id && f.role === "drafts");
  }, [detail, folders]);

  const isHydratingCurrent = Boolean(
    detail && (hydratingId === detail.header.id || localHydratingId === detail.header.id),
  );

  const remoteImageAnalysis = useMemo(() => {
    const empty = {
      allowedUrls: [] as string[],
      blockedUrls: [] as string[],
      blockedSenders: [] as string[],
      trustedBlockedFail: false,
      trustedBlockedUnverifiable: false,
    };
    if (!detail) return empty;
    const sources: Array<{ fromAddr: string; senderAuth: string; html: string }> = isStackedConv
      ? effectiveThread
          .filter((t) => t.body_loaded && Boolean(t.sanitized_html))
          .map((t) => ({
            fromAddr: t.header.from_addr,
            senderAuth: t.header.sender_auth ?? "unverifiable",
            html: t.sanitized_html as string,
          }))
      : detail.sanitized_html
        ? [
            {
              fromAddr: detail.header.from_addr,
              senderAuth: detail.header.sender_auth ?? "unverifiable",
              html: detail.sanitized_html,
            },
          ]
        : [];
    const allowedSet = new Set<string>();
    const blockedSet = new Set<string>();
    const blockedSenderMap = new Map<string, string>();
    let trustedBlockedFail = false;
    let trustedBlockedUnverifiable = false;
    for (const srcItem of sources) {
      const addrTrusted = isSenderTrusted(srcItem.fromAddr);
      const itemAllowed =
        allowRemoteForMsg ||
        isSenderAutoRemoteAllowed({
          from_addr: srcItem.fromAddr,
          sender_auth: srcItem.senderAuth,
        });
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
      if (hasRemoteInItem && !itemAllowed) {
        if (addrTrusted) {
          if (srcItem.senderAuth === "fail") {
            trustedBlockedFail = true;
          } else {
            trustedBlockedUnverifiable = true;
          }
        } else if (srcItem.fromAddr.trim()) {
          const key = srcItem.fromAddr.trim().toLowerCase();
          if (!blockedSenderMap.has(key)) {
            blockedSenderMap.set(key, srcItem.fromAddr.trim());
          }
        }
      }
    }
    return {
      allowedUrls: Array.from(allowedSet),
      blockedUrls: Array.from(blockedSet),
      blockedSenders: Array.from(blockedSenderMap.values()),
      trustedBlockedFail,
      trustedBlockedUnverifiable,
    };
  }, [detail, isStackedConv, effectiveThread, allowRemoteForMsg, isSenderTrusted, isSenderAutoRemoteAllowed]);

  const senderAutoRemoteAllowed = isSenderAutoRemoteAllowed(detail?.header);
  const allowedUrlsKey = useMemo(
    () => [...remoteImageAnalysis.allowedUrls].sort().join("\n"),
    [remoteImageAnalysis.allowedUrls],
  );
  const shouldLoadRemote = allowedUrlsKey.length > 0;
  const shouldLoadSingleRemote = Boolean(
    detail && (allowRemoteForMsg || senderAutoRemoteAllowed) && shouldLoadRemote,
  );

  useEffect(() => {
    if (!shouldLoadRemote) return;
    const urlsToFetch = allowedUrlsKey
      .split("\n")
      .filter((u) => u && !(u in resolvedImagesRef.current));
    if (urlsToFetch.length === 0) return;
    let cancelled = false;
    setLoadingRemote(true);
    void api
      .fetchRemoteImages(urlsToFetch)
      .then((map) => {
        if (!cancelled) setResolvedImages((prev) => ({ ...prev, ...map }));
      })
      .catch((err) => {
        if (!cancelled) toast.error(tRef.current("reading.loadRemoteFailed", { err: String(err) }));
      })
      .finally(() => {
        if (!cancelled) setLoadingRemote(false);
      });
    return () => {
      cancelled = true;
    };
  }, [shouldLoadRemote, allowedUrlsKey, detail?.header.id]);

  const srcDoc = useMemo(() => {
    if (!detail || isStackedConv) return "";
    const { html, isPlainText } = prepareBodyHtmlWithRemoteImages(
      detail.sanitized_html,
      detail.text_body,
      shouldLoadSingleRemote,
      resolvedImages,
      t("reading.blockedImageAlt"),
      loadingRemote ? "loading" : "done",
      t("reading.loadingImageAlt"),
      t("reading.failedImageAlt"),
    );
    return buildSandboxedSrcDoc(html, fontSize, effectiveDarkPaper, isPlainText ? false : collapseQuotes, highlightTerms, lang);
  }, [detail, isStackedConv, fontSize, effectiveDarkPaper, collapseQuotes, shouldLoadSingleRemote, loadingRemote, resolvedImages, highlightTerms, t, lang]);

  const bindIframeEvents = useCallback((iframe: HTMLIFrameElement | null, autoResize: boolean) => {
    notifyReadingIframeThemeReady();
    try {
      if (!iframe) return;
      iframeCleanupRef.current.get(iframe)?.();
      const doc = iframe.contentDocument;
      if (!doc) return;
      const cleanups: Array<() => void> = [];

      if (autoResize) {
        const updateHeight = () => {
          const h = Math.max(doc.documentElement?.scrollHeight ?? 0, doc.body?.scrollHeight ?? 0, 90);
          const next = `${Math.min(h + 12, 20000)}px`;
          if (iframe.style.height !== next) {
            iframe.style.height = next;
          }
        };
        updateHeight();
        const t1 = window.setTimeout(updateHeight, 120);
        cleanups.push(() => window.clearTimeout(t1));

        if (typeof ResizeObserver !== "undefined" && doc.body) {
          const ro = new ResizeObserver(() => updateHeight());
          ro.observe(doc.body);
          cleanups.push(() => ro.disconnect());
        }
        const onImgLoad = () => updateHeight();
        doc.querySelectorAll("img").forEach((img) => {
          img.addEventListener("load", onImgLoad);
          cleanups.push(() => img.removeEventListener("load", onImgLoad));
        });
      }

      // Add destination URL tooltips on links missing explicit titles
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
            // Fall back to raw fragment when malformed percent-encoding is encountered.
          }
          if (!targetId) {
            doc.documentElement?.scrollTo({ top: 0, behavior: "smooth" });
            return;
          }
          const byId = doc.getElementById(targetId) ?? doc.querySelector(`[name="${CSS.escape(targetId)}"]`);
          if (byId) {
            byId.scrollIntoView({ behavior: "smooth", block: "start" });
          } else {
            toast.info(tRef.current("reading.anchorNotFound", { id: targetId }));
          }
          return;
        }

        if (href.toLowerCase().startsWith("mailto:")) {
          try {
            const parsed = new URL(href);
            const cleanTo = decodeURIComponent(parsed.pathname).replace(/[\x00-\x1f\x7f]/g, "");
            const rawSubject = parsed.searchParams.get("subject");
            const cleanSubject = rawSubject ? rawSubject.replace(/[\x00-\x1f\x7f]/g, "") : undefined;
            const rawCc = parsed.searchParams.get("cc");
            const rawBcc = parsed.searchParams.get("bcc");
            const rawBody = parsed.searchParams.get("body");
            if (rawCc || rawBcc || rawBody) {
              onMailtoRef.current(cleanTo, cleanSubject, {
                cc: rawCc?.replace(/[\x00-\x1f\x7f]/g, "") || undefined,
                bcc: rawBcc?.replace(/[\x00-\x1f\x7f]/g, "") || undefined,
                body: rawBody || undefined,
              });
            } else {
              onMailtoRef.current(cleanTo, cleanSubject);
            }
          } catch {
            toast.error(tRef.current("reading.invalidMailto"));
          }
          return;
        }
        try {
          const parsed = new URL(href);
          if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
            toast.error(tRef.current("reading.blockedProtocol", { protocol: parsed.protocol }));
            return;
          }
          const finalHref = parsed.toString();
          const mismatch = detectLinkDomainMismatch(anchor.textContent ?? "", finalHref);
          if (mismatch) {
            setLinkMismatchConfirm({
              displayedHost: mismatch.displayedHost,
              actualHost: mismatch.actualHost,
              href: finalHref,
            });
            return;
          }
          void api.openExternalUrl(finalHref).catch((err) => {
            toast.error(tRef.current("reading.blockedLink", { err: String(err) }));
          });
        } catch {
          toast.error(tRef.current("reading.invalidExternalLink"));
        }
      };
      doc.addEventListener("click", handleAnchorEvent, true);
      doc.addEventListener("auxclick", handleAnchorEvent, true);
      cleanups.push(() => {
        doc.removeEventListener("click", handleAnchorEvent, true);
        doc.removeEventListener("auxclick", handleAnchorEvent, true);
      });

      const handleAnchorHover = (evt: MouseEvent) => {
        const target = evt.target as HTMLElement | null;
        const anchor = target?.closest("a[href], area[href]") as HTMLAnchorElement | HTMLAreaElement | null;
        if (!anchor) {
          setHoveredLink(null);
          return;
        }
        const rawHref = (anchor.getAttribute("href") ?? anchor.href ?? "").trim();
        if (!rawHref || rawHref.startsWith("#")) {
          setHoveredLink(null);
          return;
        }
        const mismatch = detectLinkDomainMismatch(anchor.textContent ?? "", rawHref);
        setHoveredLink({ href: rawHref, mismatch });
      };
      const handleAnchorLeave = () => setHoveredLink(null);
      doc.addEventListener("mouseover", handleAnchorHover, true);
      doc.addEventListener("mouseleave", handleAnchorLeave);
      cleanups.push(() => {
        doc.removeEventListener("mouseover", handleAnchorHover, true);
        doc.removeEventListener("mouseleave", handleAnchorLeave);
        setHoveredLink(null);
      });

      const handleIframeMouseDown = () => {
        window.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
        window.dispatchEvent(new MouseEvent("click", { bubbles: true }));
      };
      doc.addEventListener("mousedown", handleIframeMouseDown, true);
      cleanups.push(() => doc.removeEventListener("mousedown", handleIframeMouseDown, true));

      const handleIframeKeyDown = (evt: KeyboardEvent) => {
        if (evt.isComposing || evt.keyCode === 229) return;
        const targetEl = evt.target as HTMLElement | null;
        if (targetEl && (targetEl.tagName === "INPUT" || targetEl.tagName === "TEXTAREA" || targetEl.isContentEditable)) {
          return;
        }
        const ctrl = evt.ctrlKey || evt.metaKey;
        const lower = evt.key.toLowerCase();
        if (evt.key === "Enter" && !ctrl && !evt.altKey && targetEl?.closest("a, area, button, summary")) {
          return;
        }
        const isSingleKey =
          !ctrl &&
          !evt.altKey &&
          (["j", "k", "r", "a", "f", "s", "e", "l", "c", "o", "v", "/", "#", "?"].includes(lower) ||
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
      cleanups.push(() => doc.removeEventListener("keydown", handleIframeKeyDown));

      iframeCleanupRef.current.set(iframe, () => {
        for (const fn of cleanups) fn();
      });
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
    const esc = escapeHtmlPlain;
    const itemsToPrint = isStackedConv
      ? effectiveThread.filter((it) => it.body_loaded)
      : [
          {
            header: detail.header,
            text_body: detail.text_body,
            sanitized_html: detail.sanitized_html,
            attachments: detail.attachments,
            body_loaded: true,
          },
        ];

    const sectionsHtml = itemsToPrint
      .map((item) => {
        const { html } = prepareBodyHtmlWithRemoteImages(
          item.sanitized_html,
          item.text_body,
          allowRemoteForMsg || isSenderAutoRemoteAllowed(item.header),
          resolvedImages,
          t("reading.blockedImageAlt"),
        );
        const cleanBody = DOMPurify.sanitize(html, {
          USE_PROFILES: { html: true },
          FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
          FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
        });
        const fromStr = item.header.from_name
          ? `${item.header.from_name} <${item.header.from_addr}>`
          : item.header.from_addr;
        return `<article class="rf-print-msg">
          <div class="rf-print-meta">
            <div><strong>${esc(t("reading.fromColon"))}</strong>${esc(fromStr)}</div>
            <div><strong>${esc(t("reading.toColon"))}</strong>${esc(item.header.to_addrs)}</div>
            ${item.header.cc_addrs ? `<div><strong>${esc(t("reading.ccColon"))}</strong>${esc(item.header.cc_addrs)}</div>` : ""}
            <div><strong>${esc(formatDateTime(item.header.date_ts))}</strong></div>
          </div>
          <div class="rf-print-body">${cleanBody}</div>
        </article>`;
      })
      .join("<hr/>");

    const printDoc = `<!doctype html><html><head><meta charset="utf-8" /><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none';" /><title>${esc(detail.header.subject)}</title>
      <style>
        body { font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif; color: #161616; background: #fff; margin: 24px; font-size: 13px; line-height: 1.6; }
        h1 { font-size: 18px; margin: 0 0 12px; }
        .rf-print-meta { font-size: 12px; color: #444; background: #f6f6f6; padding: 10px 12px; border: 1px solid #e2e2e2; border-radius: 4px; margin-bottom: 14px; }
        .rf-print-body img { max-width: 100%; height: auto; }
        .rf-print-body table { max-width: 100%; border-collapse: collapse; }
        hr { border: 0; border-top: 1px solid #ddd; margin: 20px 0; }
      </style></head><body><h1>${esc(detail.header.subject)}</h1>${sectionsHtml}</body></html>`;

    try {
      const printFrame = document.createElement("iframe");
      printFrame.style.position = "fixed";
      printFrame.style.width = "0";
      printFrame.style.height = "0";
      printFrame.style.border = "0";
      printFrame.setAttribute("sandbox", "allow-same-origin allow-modals");
      printFrame.srcdoc = printDoc;
      let removed = false;
      const cleanup = () => {
        if (removed) return;
        removed = true;
        printFrame.remove();
      };
      printFrame.onload = () => {
        const win = printFrame.contentWindow;
        const fallbackTimer = window.setTimeout(cleanup, 60000);
        win?.addEventListener("afterprint", () => {
          window.clearTimeout(fallbackTimer);
          cleanup();
        }, { once: true });
        try {
          win?.focus();
          win?.print();
        } catch {
          window.clearTimeout(fallbackTimer);
          cleanup();
        }
      };
      document.body.appendChild(printFrame);
    } catch {
      window.print();
    }
  }, [detail, isStackedConv, effectiveThread, allowRemoteForMsg, isSenderAutoRemoteAllowed, resolvedImages, t]);

  // Ctrl+P prints the currently displayed message (only when this ReadingPane is visible and no modal is open)
  useEffect(() => {
    if (!detail) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (paneRef.current && paneRef.current.offsetParent === null) return;
      if (
        document.querySelector(
          '[role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]',
        )
      ) {
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        handlePrint();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [detail, handlePrint]);

  const handleQuickReplySubmit = async (bypassOutgoingWarn = false) => {
    if (!detail || !quickReply.trim() || sendingQuick) return;
    setSendingQuick(true);
    try {
      if (!bypassOutgoingWarn) {
        const replyToTrimmed = detail.reply_to?.trim() ?? "";
        const targetAddr = replyToTrimmed || detail.header.from_addr;
        const replyToMismatch =
          replyToTrimmed &&
          replyToTrimmed.toLowerCase() !== detail.header.from_addr.trim().toLowerCase()
            ? { replyTo: replyToTrimmed, from: detail.header.from_addr }
            : undefined;
        const imapAcct =
          accounts.find((a) => a.id === detail.header.account_id && a.kind === "imap") ??
          accounts.find((a) => a.kind === "imap");
        const checkAcctId = imapAcct?.id ?? detail.header.account_id;
        let warnings: OutgoingWarning[] = [];
        let checkError: string | undefined;
        if (checkAcctId && targetAddr) {
          try {
            const res = await api.checkOutgoingRecipients(
              checkAcctId,
              [targetAddr],
              [],
              [],
              detail.header.rfc_message_id ?? null,
            );
            if (Array.isArray(res)) warnings = res;
          } catch (err) {
            checkError = String(err);
          }
        }
        if (warnings.length > 0 || replyToMismatch || checkError) {
          setQuickOutgoingWarnDialog({ warnings, replyToMismatch, checkError });
          return;
        }
      }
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

  if (!isStandaloneTab && (multiSelectCount > 0 || allMatchingSelected)) {
    const shownCount = allMatchingSelected ? totalMatchingCount : multiSelectCount;
    const canExpandAll =
      !allMatchingSelected &&
      Boolean(onSelectAllMatching) &&
      totalMatchingCount > loadedSelectCount &&
      multiSelectCount >= loadedSelectCount &&
      loadedSelectCount > 0;
    return (
      <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
        <div className="rf-multi-select-pane">
          <strong className="tabular" style={{ fontSize: 16, color: "var(--ink-primary)" }}>
            {allMatchingSelected
              ? t("reading.multiSelectAllTitle", { count: shownCount })
              : t("reading.multiSelectTitle", { count: shownCount })}
          </strong>
          {canExpandAll && onSelectAllMatching && (
            <button
              type="button"
              className="rf-bulk-link-btn"
              onClick={onSelectAllMatching}
            >
              {t("list.selectAllMatchingHint", {
                loaded: loadedSelectCount,
                total: totalMatchingCount,
              })}
            </button>
          )}
          <div className="rf-multi-select-actions">
            {onBulkMoveToFolder && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={onBulkMoveToFolder}
              >
                <FolderInput size={13} />
                <span>{t("ctx.moveToFolder")}</span>
              </button>
            )}
            {onBulkMoveRole && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onBulkMoveRole("archive")}
              >
                <Archive size={13} />
                <span>{t("ctx.archive")}</span>
              </button>
            )}
            {onBulkMarkRead && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onBulkMarkRead(true)}
              >
                <MailOpen size={13} />
                <span>{t("list.bulkReadBtn")}</span>
              </button>
            )}
            {onBulkMarkRead && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onBulkMarkRead(false)}
              >
                <Mail size={13} />
                <span>{t("list.bulkUnreadBtn")}</span>
              </button>
            )}
            {onBulkStar && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onBulkStar(true)}
              >
                <Star size={13} />
                <span>{t("list.bulkStarBtn")}</span>
              </button>
            )}
            {onBulkApplyLabel && allLabels.length > 0 && (
              <div style={{ position: "relative" }}>
                <button
                  type="button"
                  className="rf-btn-secondary"
                  aria-expanded={multiLabelMenuOpen}
                  onClick={(e) => {
                    e.stopPropagation();
                    setMultiLabelMenuOpen((v) => !v);
                  }}
                >
                  <Tag size={13} />
                  <span>{t("list.bulkLabelBtn")}</span>
                </button>
                {multiLabelMenuOpen && (
                  <div
                    className="rf-popover-menu"
                    role="menu"
                    style={{ position: "absolute", top: 32, left: 0 }}
                    onClick={(e) => e.stopPropagation()}
                  >
                    {allLabels.map((l) => (
                      <button
                        key={l.id}
                        type="button"
                        role="menuitem"
                        className="rf-popover-item"
                        onClick={() => {
                          onBulkApplyLabel(l.name);
                          setMultiLabelMenuOpen(false);
                        }}
                      >
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <span className="rf-label-dot" style={{ background: l.color }} />
                          <span>{l.name}</span>
                        </span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
            {onBulkMoveRole && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onBulkMoveRole("junk")}
              >
                <ShieldAlert size={13} />
                <span>{t("list.bulkJunkBtn")}</span>
              </button>
            )}
            {onBulkMoveRole && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onBulkMoveRole("trash")}
              >
                <Trash2 size={13} />
                <span>{t("common.delete")}</span>
              </button>
            )}
            {onClearMultiSelection && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={onClearMultiSelection}
              >
                <X size={13} />
                <span>{t("reading.clearSelectionBtn")}</span>
              </button>
            )}
          </div>
          <div className="mono" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
            {t("reading.multiSelectEscHint")}
          </div>
        </div>
      </section>
    );
  }

  if (error && !detail) {
    return (
      <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
        <div className="rf-empty-state" role="alert" style={{ gap: 10 }}>
          <div style={{ color: "var(--status-danger)" }}>
            {t("mailbox.loadDetailFailed", { err: error })}
          </div>
          {onRetryDetail && (
            <button type="button" className="rf-btn-secondary" onClick={onRetryDetail}>
              {t("reading.retryLoad")}
            </button>
          )}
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
    reply_to: item.reply_to ?? (item.header.id === detail.header.id ? detail.reply_to : null),
    one_click_unsubscribe_url: item.header.id === detail.header.id ? detail.one_click_unsubscribe_url : null,
    auth_info: item.header.id === detail.header.id ? detail.auth_info : null,
    warnings:
      item.warnings && item.warnings.length > 0
        ? item.warnings
        : item.header.id === detail.header.id
          ? detail.warnings
          : [],
  });

  const unsubscribeDomain = detail.one_click_unsubscribe_url
    ? extractHttpsHost(detail.one_click_unsubscribe_url)
    : "";
  const isUnsubscribed = unsubscribedIds.has(detail.header.id);
  const authOtp = detail.auth_info?.otp_code ?? null;
  const authMagic = detail.auth_info?.magic_link ?? null;
  const currentOtpKey = authOtp ? `${detail.header.id}:${authOtp}` : null;

  const allThreadExpanded = isStackedConv && effectiveThread.every((thr) => expandedCards[thr.header.id]);

  const handleToggleThreadAll = () => {
    const next: Record<string, boolean> = {};
    if (allThreadExpanded) {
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
  };

  return (
    <section ref={paneRef} className="rf-reading-pane" aria-label={t("reading.paneAria")}>
      <div className="rf-reading-toolbar">
        <div className="rf-reading-actions">
          <button type="button" className="rf-btn-secondary" onClick={() => onReply("reply", detail)}>
            <Reply size={13} strokeWidth={strokeW} />
            <span>{t("reading.reply")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            aria-label={t("reading.replyAll")}
            title={t("reading.replyAll")}
            onClick={() => onReply("reply_all", detail)}
          >
            <ReplyAll size={13} strokeWidth={strokeW} />
            <span className="rf-toolbar-label">{t("reading.replyAll")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            aria-label={t("reading.forward")}
            title={t("reading.forward")}
            onClick={() => onReply("forward", detail)}
          >
            <Forward size={13} strokeWidth={strokeW} />
            <span className="rf-toolbar-label">{t("reading.forward")}</span>
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            onClick={(e) => {
              if (!detail.header.is_starred) triggerStarBurst(e.currentTarget);
              onToggleStar(detail.header.id, !detail.header.is_starred);
            }}
            aria-label={t("reading.toggleStarTip")}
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
            aria-label={detail.header.is_read ? t("ctx.markUnread") : t("ctx.markRead")}
            title={detail.header.is_read ? t("ctx.markUnread") : t("ctx.markRead")}
          >
            {detail.header.is_read ? (
              <Mail size={14} strokeWidth={strokeW} />
            ) : (
              <MailOpen size={14} strokeWidth={strokeW} />
            )}
          </button>

          {/* Label Picker Trigger */}
          <div ref={labelPopover.wrapRef} style={{ position: "relative" }}>
            <button
              ref={labelPopover.triggerRef}
              type="button"
              className={`rf-btn-secondary${labelMenuOpen ? " active" : ""}`}
              aria-label={t("reading.labelBtn")}
              aria-haspopup="menu"
              aria-expanded={labelMenuOpen}
              onClick={(e) => {
                e.stopPropagation();
                setMoreMenuOpen(false);
                setLabelMenuOpen((v) => !v);
              }}
              title={t("reading.labelKeyTip")}
            >
              <Tag size={12} strokeWidth={strokeW} />
              <span className="rf-toolbar-label">{t("reading.labelBtn")}</span>
            </button>
            {labelMenuOpen && labelPopover.pos && (
              <div
                ref={labelPopover.menuRef}
                className="rf-popover-menu"
                role="menu"
                style={{ position: "fixed", top: labelPopover.pos.y, left: labelPopover.pos.x, width: 210 }}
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
                      if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                      if (e.key === "Enter" && quickLabelInput.trim()) {
                        const name = quickLabelInput.trim();
                        setQuickLabelInput("");
                        void onToggleLabel(detail.header.id, name, true);
                      } else if (e.key === "Escape") {
                        e.stopPropagation();
                        labelPopover.closeAndFocusTrigger();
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
          {unsubscribeDomain && (
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={isUnsubscribed || unsubBusy}
              aria-label={isUnsubscribed ? t("reading.unsubscribedBtn") : t("reading.unsubscribeBtn")}
              onClick={() =>
                setUnsubConfirm({ messageId: detail.header.id, domain: unsubscribeDomain })
              }
              title={unsubscribeDomain}
            >
              <MailX size={13} strokeWidth={strokeW} />
              <span className="rf-toolbar-label">
                {isUnsubscribed ? t("reading.unsubscribedBtn") : t("reading.unsubscribeBtn")}
              </span>
            </button>
          )}
        </div>

        <div className="rf-reading-actions">
          {highlightTerms.length > 0 && (
            <span
              className="rf-badge-tag rf-toolbar-hl-badge"
              title={t("reading.highlightTitle", { terms: highlightTerms.join(t("reading.keywordSep")) })}
            >
              {t("reading.highlightBadge", { count: highlightTerms.length })}
            </span>
          )}
          <div ref={morePopover.wrapRef} style={{ position: "relative" }}>
            <button
              ref={morePopover.triggerRef}
              type="button"
              className={`rf-icon-btn${moreMenuOpen ? " active" : ""}`}
              aria-label={t("reading.moreActions")}
              title={t("reading.moreActions")}
              aria-haspopup="menu"
              aria-expanded={moreMenuOpen}
              onClick={(e) => {
                e.stopPropagation();
                setLabelMenuOpen(false);
                setMoreMenuOpen((v) => !v);
              }}
              onKeyDown={(e) => {
                if (!moreMenuOpen && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
                  e.preventDefault();
                  setLabelMenuOpen(false);
                  setMoreMenuOpen(true);
                }
              }}
            >
              <MoreHorizontal size={15} strokeWidth={strokeW} />
            </button>
            {moreMenuOpen && morePopover.pos && (
              <div
                ref={morePopover.menuRef}
                className="rf-popover-menu"
                role="menu"
                aria-label={t("reading.moreActions")}
                style={{ position: "fixed", top: morePopover.pos.y, left: morePopover.pos.x, width: 248 }}
                onClick={(e) => e.stopPropagation()}
              >
                <div className="rf-popover-section">{t("reading.menuSectionDisplay")}</div>
                {hasQuote && (
                  <button
                    type="button"
                    role="menuitem"
                    className={`rf-popover-item${!collapseQuotes ? " active" : ""}`}
                    onClick={() => {
                      setCollapseQuotes((v) => !v);
                      morePopover.closeAndFocusTrigger();
                    }}
                  >
                    <span>{collapseQuotes ? t("reading.expandQuotes") : t("reading.collapseQuotes")}</span>
                    {!collapseQuotes && <Check size={12} />}
                  </button>
                )}
                {isStackedConv && (
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      handleToggleThreadAll();
                      morePopover.closeAndFocusTrigger();
                    }}
                  >
                    <span>{allThreadExpanded ? t("reading.collapseHistory") : t("reading.expandAll")}</span>
                  </button>
                )}
                {resolvedTheme === "dark" && (
                  <button
                    type="button"
                    role="menuitemcheckbox"
                    aria-checked={darkSafePaper}
                    className={`rf-popover-item${darkSafePaper ? " active" : ""}`}
                    title={t("reading.paperToggleTip")}
                    onClick={() => {
                      toggleDarkSafePaper();
                      morePopover.closeAndFocusTrigger();
                    }}
                  >
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <Sun size={13} strokeWidth={strokeW} />
                      <span>{t("reading.paperLight")}</span>
                    </span>
                    {darkSafePaper && <Check size={12} />}
                  </button>
                )}
                <div className="rf-popover-zoom-row">
                  <span>{t("reading.fontSizeLabel")}</span>
                  <div className="rf-popover-zoom-controls">
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-icon-btn"
                      style={{ width: 24, height: 22 }}
                      onClick={() => onZoom(-1)}
                      aria-label={t("reading.zoomOutTip")}
                      title={t("reading.zoomOutTip")}
                    >
                      <ZoomOut size={13} />
                    </button>
                    <span
                      className="mono tabular"
                      style={{ fontSize: 11, color: "var(--ink-secondary)", minWidth: 30, textAlign: "center" }}
                    >
                      {fontSize}px
                    </span>
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-icon-btn"
                      style={{ width: 24, height: 22 }}
                      onClick={() => onZoom(1)}
                      aria-label={t("reading.zoomInTip")}
                      title={t("reading.zoomInTip")}
                    >
                      <ZoomIn size={13} />
                    </button>
                  </div>
                </div>

                <div className="rf-popover-sep" />
                <div className="rf-popover-section">{t("reading.menuSectionMessage")}</div>
                {!isStandaloneTab && onOpenInTab && (
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      closeMoreMenu();
                      onOpenInTab(detail.header.id, detail.header.subject);
                    }}
                  >
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <ExternalLink size={13} strokeWidth={strokeW} />
                      <span>{t("reading.openInTab")}</span>
                    </span>
                  </button>
                )}
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    morePopover.closeAndFocusTrigger();
                    void handleExportEml(detail.header.id, detail.header.subject);
                  }}
                >
                  <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                    <FileDown size={13} strokeWidth={strokeW} />
                    <span>{t("reading.exportEml")}</span>
                  </span>
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    morePopover.closeAndFocusTrigger();
                    handlePrint();
                  }}
                >
                  <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                    <Printer size={13} strokeWidth={strokeW} />
                    <span>{t("reading.printMenu")}</span>
                  </span>
                  <span className="rf-popover-kbd">Ctrl+P</span>
                </button>
                {onViewSource && (
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
                    onClick={() => {
                      closeMoreMenu();
                      onViewSource(detail);
                    }}
                  >
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <FileCode size={13} strokeWidth={strokeW} />
                      <span>{t("ctx.viewRawSource")}</span>
                    </span>
                    <span className="rf-popover-kbd">Ctrl+Alt+U</span>
                  </button>
                )}
              </div>
            )}
          </div>
        </div>
      </div>

      {findOpen && (
        <div className="rf-find-bar" role="search">
          <Search size={13} strokeWidth={strokeW} style={{ color: "var(--ink-tertiary)", flexShrink: 0 }} />
          <input
            ref={findInputRef}
            type="text"
            className="rf-input rf-find-input"
            placeholder={t("reading.findPlaceholder")}
            aria-label={t("reading.findPlaceholder")}
            value={findQuery}
            onChange={(e) => setFindQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === "Enter") {
                e.preventDefault();
                stepFindMatch(e.shiftKey ? -1 : 1);
              } else if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                setFindOpen(false);
              }
            }}
          />
          <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", minWidth: 46 }}>
            {findQuery.trim()
              ? findMatchCount > 0
                ? t("reading.findCounter", { current: findActiveIndex + 1, total: findMatchCount })
                : t("reading.findNoMatch")
              : ""}
          </span>
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            disabled={findMatchCount === 0}
            title={t("reading.findPrev")}
            aria-label={t("reading.findPrev")}
            onClick={() => stepFindMatch(-1)}
          >
            <ChevronUp size={13} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            disabled={findMatchCount === 0}
            title={t("reading.findNext")}
            aria-label={t("reading.findNext")}
            onClick={() => stepFindMatch(1)}
          >
            <ChevronDown size={13} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            title={t("reading.findClose")}
            aria-label={t("reading.findClose")}
            onClick={() => setFindOpen(false)}
          >
            <X size={13} />
          </button>
        </div>
      )}

      {isRemoteDraftMsg && onEditRemoteDraft && (
        <div
          role="status"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
            padding: "6px 16px",
            background: "var(--surface-1)",
            borderBottom: "1px solid var(--border-hairline)",
            fontSize: 12,
            color: "var(--ink-secondary)",
          }}
        >
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <Cloud size={13} strokeWidth={strokeW} />
            <span>{t("reading.remoteDraftBanner")}</span>
          </span>
          <button
            type="button"
            className="rf-btn-primary"
            onClick={() => onEditRemoteDraft(detail)}
          >
            <Edit3 size={12} />
            <span>{t("reading.editRemoteDraftBtn")}</span>
          </button>
        </div>
      )}

      <div className="rf-reading-head">
        <div style={{ display: "flex", alignItems: "flex-start", justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
          <h1
            className="rf-reading-subject"
            onContextMenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setSubjectMenu({ x: e.clientX, y: e.clientY });
            }}
          >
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
            <MessageHeaderMeta
              header={detail.header}
              replyTo={detail.reply_to}
              warnings={detail.warnings}
              variant="main"
              expanded={headerExpanded}
              onToggleExpanded={toggleHeaderExpanded}
              accounts={accounts}
              folders={folders}
              trustedSenders={trustedSenders}
              strokeW={strokeW}
              onMailto={(to) => onMailto(to)}
              onReplyOnly={
                onReplyToAddress ? (addr) => onReplyToAddress(detail, addr) : undefined
              }
              onSearchAddress={onSearchAddress}
              onOpenContacts={onOpenContacts}
              onTrustSender={onTrustSender}
              onUntrustSender={onUntrustSender}
              onRejectSender={onRejectSender}
              onSelectFolder={onSelectFolder}
            />

            <AttachmentStrip
              messageId={detail.header.id}
              attachments={detail.attachments}
              htmlBody={detail.sanitized_html}
              strokeW={strokeW}
              onPreview={(mid, att, inner) =>
                setPreviewTarget({
                  messageId: mid,
                  partIndex: att.part_index,
                  filename: inner ? inner.filename : att.filename,
                  tnefIndex: inner ? inner.index : null,
                })
              }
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
                onClick={() => onSelectMessage(item.header.id, item.header.is_read)}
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

      {(authOtp || authMagic) && (
        <div className="rf-auth-banner" role="region" aria-label={authOtp ? t("otp.label") : t("otp.magicLinkLabel")}>
          {authOtp && (
            <div className="rf-auth-banner-group">
              <KeyRound size={13} strokeWidth={strokeW} />
              <span className="rf-auth-banner-label">{t("otp.label")}</span>
              <span className="rf-auth-otp-code mono tabular">{authOtp}</span>
              <button
                type="button"
                className="rf-btn-secondary"
                style={{ height: 24, fontSize: 11.5 }}
                onClick={() => {
                  void navigator.clipboard
                    ?.writeText(authOtp)
                    .then(() => {
                      if (otpCopiedTimerRef.current !== null) {
                        window.clearTimeout(otpCopiedTimerRef.current);
                      }
                      setOtpCopiedKey(currentOtpKey);
                      otpCopiedTimerRef.current = window.setTimeout(() => {
                        otpCopiedTimerRef.current = null;
                        setOtpCopiedKey(null);
                      }, 2000);
                      toast.success(t("otp.copiedToast", { code: authOtp }));
                    })
                    .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })));
                }}
              >
                {otpCopiedKey === currentOtpKey ? <Check size={12} /> : null}
                <span>{otpCopiedKey === currentOtpKey ? t("otp.copiedBtn") : t("otp.copyBtn")}</span>
              </button>
            </div>
          )}
          {authMagic && (
            <div className="rf-auth-banner-group">
              <ExternalLink size={13} strokeWidth={strokeW} />
              <span className="rf-auth-banner-label">{t("otp.magicLinkLabel")}</span>
              <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                {authMagic.domain}
              </span>
              <button
                type="button"
                className="rf-btn-secondary"
                style={{ height: 24, fontSize: 11.5 }}
                onClick={() => {
                  void api
                    .openExternalUrl(authMagic.url)
                    .catch((err) => toast.error(t("modal.opFailed", { err: String(err) })));
                }}
              >
                {t("otp.openLinkBtn")}
              </button>
            </div>
          )}
        </div>
      )}

      {detail.header.sync_state === "headers_only" && (
        <div
          role="status"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 10,
            padding: "10px 16px",
            background: "var(--surface-1)",
            borderBottom: "1px solid var(--border-hairline)",
            fontSize: 12,
            flexWrap: "wrap",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 8, color: "var(--ink-secondary)" }}>
            <Cloud size={15} strokeWidth={strokeW} />
            <div>
              <div style={{ fontWeight: 600, color: "var(--ink-primary)" }}>
                {t("reading.headersOnlyBannerTitle")}
              </div>
              <div
                style={{
                  fontSize: 11.5,
                  color: effectiveHydrationError ? "var(--status-danger)" : undefined,
                }}
              >
                {effectiveHydrationError
                  ? preferFullHydrateFallback
                    ? t("reading.hydrateFallbackHint", { err: effectiveHydrationError })
                    : t("reading.hydrateFailed", { err: effectiveHydrationError })
                  : t("reading.headersOnlyBannerDesc")}
              </div>
            </div>
          </div>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className={preferFullHydrateFallback ? "rf-btn-secondary" : "rf-btn-primary"}
              disabled={isHydratingCurrent}
              onClick={() => void triggerHydrate(detail.header.id, false)}
            >
              {isHydratingCurrent ? <Loader2 size={12} className="spin" /> : <Download size={12} />}
              <span>
                {isHydratingCurrent
                  ? t("reading.hydratingBtn")
                  : effectiveHydrationError
                    ? t("reading.retryLoad")
                    : t("reading.downloadBodyBtn")}
              </span>
            </button>
            <button
              type="button"
              className={preferFullHydrateFallback ? "rf-btn-primary" : "rf-btn-secondary"}
              disabled={isHydratingCurrent}
              onClick={() => void triggerHydrate(detail.header.id, true)}
            >
              <FileDown size={12} />
              <span>{t("reading.downloadFullEmlBtn")}</span>
            </button>
          </div>
        </div>
      )}

      {detail.header.sync_state === "body_only" && (
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 8,
            padding: "6px 16px",
            background: "var(--surface-1)",
            borderBottom: "1px solid var(--border-hairline)",
            fontSize: 12,
            color: "var(--ink-secondary)",
            flexWrap: "wrap",
          }}
        >
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <Cloud size={13} strokeWidth={strokeW} />
            <span>
              {unresolvedCidCount > 0
                ? t("reading.missingInlineBanner", { count: unresolvedCidCount })
                : t("reading.bodyOnlyBanner")}
            </span>
          </span>
          <button
            type="button"
            className={unresolvedCidCount > 0 ? "rf-btn-primary" : "rf-btn-secondary"}
            disabled={isHydratingCurrent}
            onClick={() => void triggerHydrate(detail.header.id, true)}
          >
            {isHydratingCurrent ? <Loader2 size={12} className="spin" /> : <FileDown size={12} />}
            <span>
              {isHydratingCurrent
                ? t("reading.hydratingBtn")
                : unresolvedCidCount > 0
                  ? t("reading.loadMissingInlineBtn")
                  : t("reading.downloadFullEmlBtn")}
            </span>
          </button>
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
            borderBottom: "1px solid var(--border-hairline)",
            fontSize: 12,
            color: "var(--ink-secondary)",
            flexWrap: "wrap",
          }}
        >
          <span
            style={{
              display: "inline-flex",
              alignItems: "center",
              gap: 6,
              color: remoteImageAnalysis.trustedBlockedFail
                ? "var(--status-danger)"
                : undefined,
            }}
          >
            <ShieldAlert size={13} strokeWidth={strokeW} />
            <span>
              {remoteImageAnalysis.trustedBlockedFail
                ? t("reading.blockedRemoteAuthFail", {
                    count: remoteImageAnalysis.blockedUrls.length,
                  })
                : remoteImageAnalysis.trustedBlockedUnverifiable
                  ? t("reading.blockedRemoteAuthUnverifiable", {
                      count: remoteImageAnalysis.blockedUrls.length,
                    })
                  : t("reading.blockedRemoteBanner", {
                      count: remoteImageAnalysis.blockedUrls.length,
                    })}
            </span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => setAllowRemoteForMsgId(detail.header.id)}
            >
              {t("reading.showOnce")}
            </button>
            {remoteImageAnalysis.blockedSenders.length === 1 ? (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => void onTrustSender(remoteImageAnalysis.blockedSenders[0])}
              >
                {t("reading.alwaysTrustSender")}
              </button>
            ) : remoteImageAnalysis.blockedSenders.length > 1 ? (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => {
                  for (const s of remoteImageAnalysis.blockedSenders) {
                    void onTrustSender(s);
                  }
                }}
              >
                {t("reading.alwaysTrustAllSenders")}
              </button>
            ) : null}
          </div>
        </div>
      )}
      {loadingRemote && (
        <div
          className="mono"
          style={{
            padding: "4px 16px",
            background: "var(--surface-1)",
            borderBottom: "1px solid var(--border-hairline)",
            fontSize: 11,
            color: "var(--ink-tertiary)",
          }}
        >
          {t("reading.loadingRemote")}
        </div>
      )}

      <div className="rf-reading-viewport">
        {isStackedConv ? (
          <div className="rf-conv-stack" data-dark-safe-paper={darkSafePaper ? "1" : "0"}>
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
              accounts={accounts}
              folders={folders}
              trustedSenders={trustedSenders}
              shouldLoadRemote={allowRemoteForMsg || isSenderAutoRemoteAllowed(item.header)}
              loadingRemote={loadingRemote}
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
              onRetryLoad={(it) => void ensureItemLoaded(it)}
              onReplyItem={(mode, it) => {
                void ensureItemLoaded(it).then((loaded) => {
                  if (!loaded.body_loaded) {
                    toast.error(t("reading.loadItemFailed"));
                    return;
                  }
                  onReply(mode, toRenderedFromItem(loaded));
                });
              }}
              onReplyOnlyItem={
                onReplyToAddress
                  ? (it, addr) => {
                      void ensureItemLoaded(it).then((loaded) => {
                        if (!loaded.body_loaded) {
                          toast.error(t("reading.loadItemFailed"));
                          return;
                        }
                        onReplyToAddress(toRenderedFromItem(loaded), addr);
                      });
                    }
                  : undefined
              }
              onMailto={(to) => onMailto(to)}
              onSearchAddress={onSearchAddress}
              onOpenContacts={onOpenContacts}
              onTrustSender={onTrustSender}
              onUntrustSender={onUntrustSender}
              onRejectSender={onRejectSender}
              onSelectFolder={onSelectFolder}
              onViewSourceItem={
                onViewSource
                  ? (it) => {
                      void ensureItemLoaded(it).then((loaded) => onViewSource(toRenderedFromItem(loaded)));
                    }
                  : undefined
              }
              onExportEml={(mid, subj) => void handleExportEml(mid, subj)}
              onPreviewAttachment={(mid, att, inner) =>
                setPreviewTarget({
                  messageId: mid,
                  partIndex: att.part_index,
                  filename: inner ? inner.filename : att.filename,
                  tnefIndex: inner ? inner.index : null,
                })
              }
              onBindIframeEvents={bindIframeEvents}
            />
          ))}
        </div>
        ) : (
          <div className="rf-reading-body">
            <iframe
              ref={iframeRef}
              className={`rf-iframe-paper${effectiveDarkPaper ? " dark-paper" : ""}`}
              data-dark-safe-paper={darkSafePaper ? "1" : "0"}
              title={t("reading.paneAria")}
              sandbox="allow-same-origin"
              srcDoc={srcDoc}
              onLoad={() => bindIframeEvents(iframeRef.current, false)}
            />
          </div>
        )}
        {hoveredLink && (
          <div
            role="status"
            className="mono"
            style={{
              position: "absolute",
              left: 0,
              right: 0,
              bottom: 0,
              padding: "3px 10px",
              fontSize: 11,
              lineHeight: 1.4,
              background: "var(--surface-1)",
              borderTop: "1px solid var(--edge)",
              color: hoveredLink.mismatch ? "var(--status-danger)" : "var(--ink-secondary)",
              overflow: "hidden",
              textOverflow: "ellipsis",
              whiteSpace: "nowrap",
              pointerEvents: "none",
              zIndex: 5,
            }}
          >
            {hoveredLink.mismatch
              ? t("reading.linkHoverMismatch", {
                  href: hoveredLink.href,
                  displayed: hoveredLink.mismatch.displayedHost,
                })
              : hoveredLink.href}
          </div>
        )}
      </div>

      <div className="rf-quick-reply">
        <input
          value={quickReply}
          onChange={(e) => {
            quickEditedRef.current = true;
            setQuickReply(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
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
            name:
              detail.reply_to?.trim() &&
              detail.reply_to.trim().toLowerCase() !== detail.header.from_addr.trim().toLowerCase()
                ? detail.reply_to.trim()
                : detail.header.from_name || detail.header.from_addr,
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

      <ConfirmDialog
        open={Boolean(quickOutgoingWarnDialog)}
        title={t("compose.outgoingWarnTitle")}
        description={
          quickOutgoingWarnDialog
            ? [
                ...(quickOutgoingWarnDialog.replyToMismatch
                  ? [
                      t("reading.quickReplyToMismatchWarn", {
                        replyTo: quickOutgoingWarnDialog.replyToMismatch.replyTo,
                        from: quickOutgoingWarnDialog.replyToMismatch.from,
                      }),
                    ]
                  : []),
                ...quickOutgoingWarnDialog.warnings.map((w) => formatOutgoingWarning(w, t)),
                ...(quickOutgoingWarnDialog.checkError
                  ? [t("compose.outgoingWarnCheckFailed", { err: quickOutgoingWarnDialog.checkError })]
                  : []),
              ].join("\n")
            : ""
        }
        cancelLabel={t("compose.outgoingWarnCancelBtn")}
        confirmLabel={t("compose.outgoingWarnSendAnywayBtn")}
        confirmDanger
        onCancel={() => setQuickOutgoingWarnDialog(null)}
        onConfirm={() => {
          setQuickOutgoingWarnDialog(null);
          void handleQuickReplySubmit(true);
        }}
      />

      <AttachmentPreviewModal
        open={previewTarget !== null}
        messageId={previewTarget?.messageId ?? null}
        partIndex={previewTarget?.partIndex ?? null}
        tnefIndex={previewTarget?.tnefIndex ?? null}
        filename={previewTarget?.filename ?? ""}
        onClose={() => setPreviewTarget(null)}
      />

      <SubjectContextMenu
        menu={subjectMenu}
        header={detail.header}
        onDismiss={() => setSubjectMenu(null)}
      />

      <ConfirmDialog
        open={Boolean(linkMismatchConfirm)}
        title={t("reading.linkMismatchTitle")}
        description={
          linkMismatchConfirm
            ? t("reading.linkMismatchDesc", {
                displayed: linkMismatchConfirm.displayedHost,
                actual: linkMismatchConfirm.actualHost,
                href: linkMismatchConfirm.href,
              })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={t("reading.linkMismatchOpenBtn")}
        confirmDanger
        onCancel={() => setLinkMismatchConfirm(null)}
        onConfirm={() => {
          if (!linkMismatchConfirm) return;
          const targetHref = linkMismatchConfirm.href;
          setLinkMismatchConfirm(null);
          void api.openExternalUrl(targetHref).catch((err) => {
            toast.error(t("reading.blockedLink", { err: String(err) }));
          });
        }}
      />

      <ConfirmDialog
        open={Boolean(unsubConfirm)}
        title={t("reading.unsubscribeConfirmTitle")}
        description={
          unsubConfirm
            ? t("reading.unsubscribeConfirmDesc", { domain: unsubConfirm.domain })
            : ""
        }
        confirmLabel={t("reading.unsubscribeConfirmBtn")}
        busy={unsubBusy}
        onCancel={() => !unsubBusy && setUnsubConfirm(null)}
        onConfirm={() => {
          if (!unsubConfirm) return;
          const target = unsubConfirm;
          setUnsubBusy(true);
          void api
            .unsubscribeOneClick(target.messageId)
            .then((res) => {
              setUnsubscribedIds((prev) => {
                const next = new Set(prev);
                next.add(target.messageId);
                return next;
              });
              toast.success(t("reading.unsubscribeSuccess", { domain: res.domain, status: res.status }));
              setUnsubConfirm(null);
            })
            .catch((err) => {
              toast.error(t("reading.unsubscribeFailed", { err: String(err) }));
            })
            .finally(() => {
              setUnsubBusy(false);
            });
        }}
      />
    </section>
  );
}

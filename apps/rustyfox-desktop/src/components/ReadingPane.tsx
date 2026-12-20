import { useEffect, useMemo, useRef, useState } from "react";
import DOMPurify from "dompurify";
import {
  Archive,
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  ExternalLink,
  FileCode,
  Forward,
  MailOpen,
  Maximize2,
  Paperclip,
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
import type { LabelWithCounts, RenderedMessage, ResolvedTheme } from "../types";
import { buildReplySubject } from "../utils/mail";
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

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function formatDateTime(ts: number): string {
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function buildSandboxedSrcDoc(
  bodyHtml: string,
  fontSize: number,
  darkPaper: boolean,
  collapseQuotes: boolean,
): string {
  const clean = DOMPurify.sanitize(bodyHtml, {
    USE_PROFILES: { html: true },
    FORBID_TAGS: ["script", "iframe", "object", "embed", "form"],
    FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover"],
  });
  const bg = darkPaper ? "#191919" : "#ffffff";
  const fg = darkPaper ? "#eaeaea" : "#161616";
  const muted = darkPaper ? "#adadad" : "#666666";
  const border = darkPaper ? "#2c2c2c" : "#e4e4e4";
  const linkColor = darkPaper ? "#78a6f2" : "#2e64c5";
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
  body { padding: 18px 22px; font-family: "Segoe UI Variable Text", "Microsoft YaHei UI", system-ui, sans-serif; font-size: ${fontSize}px; line-height: 1.65; word-break: break-word; }
  a { color: ${linkColor}; text-decoration: underline; }
  img { max-width: 100%; height: auto; }
  table { border-color: ${border}; }
  blockquote { margin: 12px 0; padding: 6px 12px; border-left: 2px solid ${border}; color: ${muted}; ${quoteDisplay} }
  code { font-family: "Cascadia Mono", Consolas, monospace; font-size: 0.92em; padding: 1px 4px; border-radius: 3px; background: ${darkPaper ? "#242424" : "#f2f2f2"}; }
</style>
</head>
<body>${clean}</body>
</html>`;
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
  const [labelMenuOpen, setLabelMenuOpen] = useState(false);
  const [quickLabelInput, setQuickLabelInput] = useState("");
  const [quickReply, setQuickReply] = useState("");
  const [sendingQuick, setSendingQuick] = useState(false);
  const [confirmQuickSendOpen, setConfirmQuickSendOpen] = useState(false);
  const [allowRemoteForMsg, setAllowRemoteForMsg] = useState(false);
  const [resolvedImages, setResolvedImages] = useState<Record<string, string>>({});
  const [loadingRemote, setLoadingRemote] = useState(false);
  const draftTimerRef = useRef<number | null>(null);
  const hadQuickDraftRef = useRef(false);
  const quickEditedRef = useRef(false);
  const quickLabelInputRef = useRef<HTMLInputElement | null>(null);
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const onMailtoRef = useRef(onMailto);
  onMailtoRef.current = onMailto;
  const strokeW = resolvedTheme === "dark" ? 1.8 : 1.65;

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
    return Boolean(detail.sanitized_html?.includes("<blockquote"));
  }, [detail]);

  const remoteImageUrls = useMemo(() => {
    if (!detail?.sanitized_html) return [] as string[];
    try {
      const doc = new DOMParser().parseFromString(detail.sanitized_html, "text/html");
      const seen = new Set<string>();
      doc.querySelectorAll("img[src]").forEach((img) => {
        const src = (img.getAttribute("src") ?? "").trim();
        if (/^https?:\/\//i.test(src)) {
          seen.add(src);
        }
      });
      return Array.from(seen);
    } catch {
      return [] as string[];
    }
  }, [detail?.sanitized_html]);

  const senderTrusted = Boolean(
    detail && trustedSenders.some((s) => s.toLowerCase() === detail.header.from_addr.trim().toLowerCase()),
  );
  const shouldLoadRemote = remoteImageUrls.length > 0 && (senderTrusted || allowRemoteForMsg);

  useEffect(() => {
    if (!shouldLoadRemote) return;
    let cancelled = false;
    setLoadingRemote(true);
    void api
      .fetchRemoteImages(remoteImageUrls)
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
  }, [shouldLoadRemote, remoteImageUrls]);

  const srcDoc = useMemo(() => {
    if (!detail) return "";
    if (detail.sanitized_html) {
      let htmlInput = detail.sanitized_html;
      if (remoteImageUrls.length > 0) {
        try {
          const doc = new DOMParser().parseFromString(detail.sanitized_html, "text/html");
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
          htmlInput = doc.body.innerHTML;
        } catch {
          // fallback to original sanitized_html
        }
      }
      return buildSandboxedSrcDoc(htmlInput, fontSize, effectiveDarkPaper, collapseQuotes);
    }
    const escaped = detail.text_body
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/\n/g, "<br/>");
    return buildSandboxedSrcDoc(`<p>${escaped}</p>`, fontSize, effectiveDarkPaper, false);
  }, [detail, fontSize, effectiveDarkPaper, collapseQuotes, remoteImageUrls.length, shouldLoadRemote, resolvedImages]);

  // Intercept link clicks (including middle-click auxclick) inside the srcdoc iframe.
  const handleIframeLoad = () => {
    try {
      const doc = iframeRef.current?.contentDocument;
      if (!doc) return;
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
          (ctrl && !evt.altKey && ["k", "w", "n", "r", "q", "u", "e", "f", "tab", ","].includes(lower)) ||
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
      // Sandboxed iframe without allow-popups blocks navigation by default.
    }
  };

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
            Ctrl+K 命令面板 · Ctrl+N 写邮件 · L 贴标签 · S 星标 · Ctrl+W 关闭标签
          </div>
        </div>
      </section>
    );
  }

  const attachedNames = new Set(detail.labels.map((l) => l.name.toLowerCase()));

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
          <h1 className="rf-reading-subject">{detail.header.subject}</h1>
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

        {detail.attachments.length > 0 && (
          <div className="rf-attachments">
            {detail.attachments.map((att) => (
              <button
                key={att.id}
                type="button"
                className="rf-attach-chip"
                onClick={() => {
                  void api
                    .extractAttachment(detail.header.id, att.part_index, att.filename)
                    .then((dest) => toast.success(`已提取附件至 ${dest}`))
                    .catch((err) => toast.error(`附件提取失败：${String(err)}`));
                }}
              >
                <Paperclip size={12} strokeWidth={strokeW} />
                <span>{att.filename}</span>
                <span className="tabular" style={{ color: "var(--ink-tertiary)" }}>
                  {formatSize(att.size_bytes)}
                </span>
                <Download size={11} />
              </button>
            ))}
          </div>
        )}
      </div>

      {detail.thread.length > 1 && (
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

      {remoteImageUrls.length > 0 && !senderTrusted && !allowRemoteForMsg && (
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
            <span>已拦截 {remoteImageUrls.length} 张远程图片以保护隐私</span>
          </span>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => setAllowRemoteForMsg(true)}
            >
              本次显示
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => void onTrustSender(detail.header.from_addr)}
            >
              总是信任此发件人
            </button>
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

      <div className="rf-reading-body">
        <iframe
          ref={iframeRef}
          className={`rf-iframe-paper${effectiveDarkPaper ? " dark-paper" : ""}`}
          title="邮件正文"
          sandbox="allow-same-origin"
          srcDoc={srcDoc}
          onLoad={handleIframeLoad}
        />
      </div>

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
    </section>
  );
}

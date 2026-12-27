import { useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, FileCode, FileDown, Forward, Paperclip, Reply, ReplyAll } from "lucide-react";
import { useI18n } from "../i18n";
import type {
  Account,
  AttachmentMeta,
  Folder,
  MessageHeader,
  ThreadItem,
  TnefAttachmentInfo,
} from "../types";
import {
  buildSandboxedSrcDoc,
  filterVisibleAttachments,
  formatDateTime,
  prepareBodyHtmlWithRemoteImages,
} from "../utils/emailHtml";
import { AttachmentStrip } from "./AttachmentStrip";
import { MessageHeaderMeta } from "./MessageHeaderMeta";

export interface StackedThreadCardProps {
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

export function StackedThreadCard({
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


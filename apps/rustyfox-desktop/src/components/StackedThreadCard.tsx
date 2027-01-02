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
  prepareBodyHtmlWithRemoteImages,
} from "../utils/emailHtml";
import { formatFullDateTime, formatShortDate } from "../utils/mail";
import { AttachmentStrip } from "./AttachmentStrip";
import { MeetingInviteCard } from "./MeetingInviteCard";
import { MessageHeaderMeta } from "./MessageHeaderMeta";
import { SenderAvatar } from "./SenderAvatar";

export interface StackedThreadCardProps {
  item: ThreadItem;
  expanded: boolean;
  loadingBody?: boolean;
  isCurrent: boolean;
  isSearchMatch?: boolean;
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
  blockTrackingPixels?: boolean;
  blockedTrackerUrls?: ReadonlySet<string>;
  blockedTrackerCount?: number;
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
  onSelectMessage?: (messageId: string) => void;
}

export function StackedThreadCard({
  item,
  expanded,
  loadingBody = false,
  isCurrent,
  isSearchMatch = false,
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
  blockTrackingPixels = true,
  blockedTrackerUrls,
  blockedTrackerCount = 0,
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
  onSelectMessage,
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
      { blockTrackingPixels, blockedTrackerUrls },
    );
    return buildSandboxedSrcDoc(html, fontSize, darkPaper, isPlainText ? false : collapseQuotes, highlightTerms, lang, true);
  }, [expanded, item.body_loaded, item.sanitized_html, item.text_body, shouldLoadRemote, loadingRemote, resolvedImages, blockTrackingPixels, blockedTrackerUrls, fontSize, darkPaper, collapseQuotes, highlightTerms, t, lang]);

  const inlineRightMeta = expanded && !headerExpanded;
  const rightMetaNode = (
    <div
      className="rf-conv-head-right"
      onClick={
        inlineRightMeta
          ? (e) => {
              e.stopPropagation();
              onToggleExpand();
            }
          : undefined
      }
    >
      {expanded && (
        <div className="rf-conv-card-actions" onClick={(e) => e.stopPropagation()}>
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
      )}
      {isSearchMatch && (
        <span className="rf-thread-match-pill">{t("search.threadMatchedCardBadge")}</span>
      )}
      {(visibleThreadAttachments.length > 0 || (!item.body_loaded && item.header.has_attachment)) && !expanded && (
        <span className="tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)", display: "inline-flex", alignItems: "center", gap: 2 }}>
          <Paperclip size={11} />
          {visibleThreadAttachments.length > 0 ? visibleThreadAttachments.length : null}
        </span>
      )}
      <span
        className="tabular"
        style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}
        title={formatFullDateTime(item.header.date_ts, lang)}
      >
        {formatShortDate(item.header.date_ts, lang)}
      </span>
      <span className="rf-conv-chevron" aria-hidden="true">
        {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
      </span>
    </div>
  );

  return (
    <article
      data-thread-card-id={item.header.id}
      className={`rf-conv-card rf-conv-item${expanded ? " expanded" : ""}${isCurrent ? " current" : ""}${isSearchMatch ? " search-match" : ""}`}
    >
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
        <div className="rf-conv-head-left">
          <SenderAvatar
            name={item.header.from_name}
            email={item.header.from_addr}
            size={expanded ? "md" : "sm"}
          />
          {!expanded ? (
            <>
              {!item.header.is_read && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
              <strong className="rf-conv-sender">{item.header.from_name || item.header.from_addr}</strong>
              <span className="rf-conv-snippet">
                {item.header.snippet}
              </span>
            </>
          ) : (
            <div className="rf-conv-expanded-meta" onClick={(e) => e.stopPropagation()}>
              <div className="rf-conv-expanded-top">
                {!item.header.is_read && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
                <MessageHeaderMeta
                  header={item.header}
                  replyTo={item.reply_to ?? null}
                  warnings={item.warnings}
                  variant="compact"
                  compactRightSlot={inlineRightMeta ? rightMetaNode : undefined}
                  expanded={headerExpanded}
                  onToggleExpanded={() => setHeaderExpanded((v) => !v)}
                  accounts={accounts}
                  folders={folders}
                  trustedSenders={trustedSenders}
                  blockedTrackerCount={blockedTrackerCount}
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
              </div>
            </div>
          )}
        </div>
        {!inlineRightMeta && rightMetaNode}
      </div>

      {expanded && (
        <div className="rf-conv-card-body">
          {visibleThreadAttachments.length > 0 && (
            <div className="rf-conv-card-attach">
              <AttachmentStrip
                messageId={item.header.id}
                attachments={visibleThreadAttachments}
                htmlBody={item.sanitized_html}
                strokeW={strokeW}
                onPreview={onPreviewAttachment}
              />
            </div>
          )}

          {item.calendar_invite && (
            <div className="rf-conv-card-meeting">
              <MeetingInviteCard
                messageId={item.header.id}
                senderDisplay={item.header.from_name || item.header.from_addr}
                inviteState={item.calendar_invite}
                strokeW={strokeW}
                compact
                onSelectMessage={onSelectMessage}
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


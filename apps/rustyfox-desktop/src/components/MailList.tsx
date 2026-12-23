import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ChevronDown,
  ChevronRight,
  Cloud,
  Mail,
  MailOpen,
  MessagesSquare,
  Paperclip,
  ShieldAlert,
  Star,
  Tag,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n, type TranslateFn } from "../i18n";
import type {
  ComposeData,
  DensityMode,
  Draft,
  DragMessagesPayload,
  Label,
  LabelWithCounts,
  MailSortBy,
  MessageHeader,
  ThreadSummary,
} from "../types";
import { escapeHtmlInline, formatShortDate, hasRecentOtpHint } from "../utils/mail";
import { ConfirmDialog } from "./ConfirmDialog";

function hasOperatorChip(input: string, chip: string): boolean {
  const escaped = chip.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(?:^|\\s)${escaped}(?=\\s|$)`).test(input);
}

interface MailListProps {
  viewKey?: string;
  hasActiveFilter?: boolean;
  onClearFilters?: () => void;
  activeFolderLabel: string;
  isDraftsView: boolean;
  density: DensityMode;
  conversationMode: boolean;
  mailSort: MailSortBy;
  searchInput: string;
  messages: MessageHeader[];
  threads: ThreadSummary[];
  totalMessages: number;
  hasMoreMessages: boolean;
  loadingMessages: boolean;
  messagesError: string | null;
  loadingMore: boolean;
  loadMoreFailed?: boolean;
  canLoadOlder?: boolean;
  loadingOlder?: boolean;
  drafts: Draft[];
  labels: LabelWithCounts[];
  labelsByMsg: Record<string, Label[]>;
  selectedId: string | null;
  checkedIds: Set<string>;
  bulkLabelMenuOpen: boolean;
  scrollToIndexRef: React.MutableRefObject<((index: number) => void) | null>;
  onToggleConversationMode: () => void;
  onSetMailSort: (sort: MailSortBy) => void;
  onToggleOperatorChip: (chip: string) => void;
  onToggleBulkLabelMenu: () => void;
  onCloseBulkLabelMenu: () => void;
  onToggleLabel: (messageIds: string[], labelName: string, attach: boolean) => Promise<void>;
  onMoveRole: (ids: string[], role: "archive" | "trash" | "junk") => Promise<void>;
  onBulkSetFlags: (ids: string[], isRead?: boolean, isStarred?: boolean) => Promise<void>;
  onClearChecked: () => void;
  onSetCheckedIds: (next: Set<string>) => void;
  onToggleCheck: (id: string) => void;
  onSelectMessage: (msg: MessageHeader) => void;
  onOpenMessageTab: (messageId: string, subject: string) => void;
  onOpenMailContextMenu: (msg: MessageHeader, x: number, y: number, threadMessageIds?: string[]) => void;
  onToggleStar: (id: string, starred: boolean) => Promise<void>;
  onOpenCompose: (init?: Partial<ComposeData> & { title?: string }) => void;
  onOpenDraft?: (draft: Draft) => void;
  onOpenSingletonTab: (
    kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts" | "attachments",
    section?: "accounts" | "archive",
  ) => void;
  onDeleteDraft: (draftId: string) => Promise<void>;
  onDragStartMessages?: (payload: DragMessagesPayload) => void;
  onDragEndMessages?: () => void;
  onLoadMore: () => Promise<void>;
  onLoadOlder?: () => Promise<void>;
  onRetryMessages: () => Promise<void>;
}

type DisplayRow =
  | { kind: "group"; id: string; label: string }
  | { kind: "draft"; id: string; draft: Draft }
  | { kind: "thread"; id: string; thread: ThreadSummary; itemIndex: number }
  | { kind: "thread_child"; id: string; msg: MessageHeader; threadId: string }
  | { kind: "message"; id: string; msg: MessageHeader; itemIndex: number };

function dateGroupInfo(ts: number, t: TranslateFn): { key: string; label: string } {
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfYesterday = startOfToday - 86_400_000;
  const dayOfWeek = (now.getDay() + 6) % 7; // Monday = 0
  const startOfWeek = startOfToday - dayOfWeek * 86_400_000;
  const ms = ts * 1000;
  if (ms >= startOfToday) return { key: "today", label: t("list.today") };
  if (ms >= startOfYesterday) return { key: "yesterday", label: t("list.yesterday") };
  if (ms >= startOfWeek) return { key: "thisWeek", label: t("list.thisWeek") };
  return { key: "earlier", label: t("list.earlier") };
}

export function MailList({
  viewKey,
  hasActiveFilter = false,
  onClearFilters,
  activeFolderLabel,
  isDraftsView,
  density,
  conversationMode,
  mailSort,
  searchInput,
  messages,
  threads,
  totalMessages,
  hasMoreMessages,
  loadingMessages,
  messagesError,
  loadingMore,
  loadMoreFailed = false,
  canLoadOlder = false,
  loadingOlder = false,
  drafts,
  labels,
  labelsByMsg,
  selectedId,
  checkedIds,
  bulkLabelMenuOpen,
  scrollToIndexRef,
  onToggleConversationMode,
  onSetMailSort,
  onToggleOperatorChip,
  onToggleBulkLabelMenu,
  onCloseBulkLabelMenu,
  onToggleLabel,
  onMoveRole,
  onBulkSetFlags,
  onClearChecked,
  onSetCheckedIds,
  onToggleCheck,
  onSelectMessage,
  onOpenMessageTab,
  onOpenMailContextMenu,
  onToggleStar,
  onOpenCompose,
  onOpenDraft,
  onOpenSingletonTab,
  onDeleteDraft,
  onDragStartMessages,
  onDragEndMessages,
  onLoadMore,
  onLoadOlder,
  onRetryMessages,
}: MailListProps) {
  const { t } = useI18n();
  const listScrollRef = useRef<HTMLDivElement | null>(null);
  const lastAnchorIndexRef = useRef<number | null>(null);
  const threadExpandSeqRef = useRef<Record<string, number>>({});
  const [expandedThreads, setExpandedThreads] = useState<Record<string, MessageHeader[]>>({});
  const [loadingThreadIds, setLoadingThreadIds] = useState<Set<string>>(() => new Set());
  const [deleteDraftTarget, setDeleteDraftTarget] = useState<Draft | null>(null);

  // Reset expanded thread sub-lists and invalidate in-flight expand requests when switching context
  useEffect(() => {
    for (const k of Object.keys(threadExpandSeqRef.current)) {
      threadExpandSeqRef.current[k] = (threadExpandSeqRef.current[k] ?? 0) + 1;
    }
    setExpandedThreads({});
    setLoadingThreadIds(new Set());
    lastAnchorIndexRef.current = null;
    if (listScrollRef.current) {
      listScrollRef.current.scrollTop = 0;
    }
  }, [viewKey ?? activeFolderLabel, conversationMode, mailSort, isDraftsView]);

  const showDateGroups = !isDraftsView && (mailSort === "date_desc" || mailSort === "date_asc");

  const displayRows: DisplayRow[] = useMemo(() => {
    if (isDraftsView) {
      const localRows: DisplayRow[] = drafts.map((d) => ({ kind: "draft", id: d.id, draft: d }));
      const remoteRows: DisplayRow[] = messages.map((m, idx) => ({
        kind: "message",
        id: m.id,
        msg: m,
        itemIndex: idx,
      }));
      return [...localRows, ...remoteRows];
    }
    const rows: DisplayRow[] = [];
    let lastGroup = "";
    if (conversationMode) {
      threads.forEach((thr, idx) => {
        if (showDateGroups) {
          const grp = dateGroupInfo(thr.latest_message.date_ts, t);
          if (grp.key !== lastGroup) {
            lastGroup = grp.key;
            rows.push({ kind: "group", id: `grp_${grp.key}_${idx}`, label: grp.label });
          }
        }
        rows.push({ kind: "thread", id: `thr_${thr.thread_id}`, thread: thr, itemIndex: idx });
        const children = expandedThreads[thr.thread_id];
        if (children && children.length > 0) {
          for (const child of children) {
            rows.push({
              kind: "thread_child",
              id: `ch_${thr.thread_id}_${child.id}`,
              msg: child,
              threadId: thr.thread_id,
            });
          }
        }
      });
      return rows;
    }

    messages.forEach((m, idx) => {
      if (showDateGroups) {
        const grp = dateGroupInfo(m.date_ts, t);
        if (grp.key !== lastGroup) {
          lastGroup = grp.key;
          rows.push({ kind: "group", id: `grp_${grp.key}_${idx}`, label: grp.label });
        }
      }
      rows.push({ kind: "message", id: m.id, msg: m, itemIndex: idx });
    });
    return rows;
  }, [isDraftsView, drafts, conversationMode, threads, messages, showDateGroups, expandedThreads, t]);

  const rowEstimate = density === "compact" ? 46 : 74;

  const virtualizer = useVirtualizer({
    count: displayRows.length,
    getScrollElement: () => listScrollRef.current,
    getItemKey: (index) => displayRows[index]?.id ?? index,
    estimateSize: (index) => {
      const row = displayRows[index];
      if (!row) return rowEstimate;
      if (row.kind === "group") return 26;
      if (row.kind === "thread_child") return density === "compact" ? 38 : 54;
      return rowEstimate;
    },
    overscan: 8,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [density, virtualizer]);

  useEffect(() => {
    scrollToIndexRef.current = (itemIdx: number) => {
      const rowIndex = displayRows.findIndex(
        (r) => (r.kind === "message" || r.kind === "thread") && r.itemIndex === itemIdx,
      );
      if (rowIndex >= 0) {
        virtualizer.scrollToIndex(rowIndex, { align: "auto" });
      }
    };
    return () => {
      scrollToIndexRef.current = null;
    };
  }, [scrollToIndexRef, virtualizer, displayRows]);

  const virtualItems = virtualizer.getVirtualItems();
  const lastVirtualIndex = virtualItems[virtualItems.length - 1]?.index ?? -1;

  useEffect(() => {
    if (
      !isDraftsView &&
      hasMoreMessages &&
      !loadingMore &&
      !loadMoreFailed &&
      lastVirtualIndex >= 0 &&
      lastVirtualIndex >= displayRows.length - 15
    ) {
      void onLoadMore();
    }
  }, [isDraftsView, hasMoreMessages, loadingMore, loadMoreFailed, lastVirtualIndex, displayRows.length, onLoadMore]);

  const handleToggleThreadExpand = useCallback(async (threadId: string) => {
    if (expandedThreads[threadId] || loadingThreadIds.has(threadId)) {
      threadExpandSeqRef.current[threadId] = (threadExpandSeqRef.current[threadId] ?? 0) + 1;
      setLoadingThreadIds((prev) => {
        if (!prev.has(threadId)) return prev;
        const next = new Set(prev);
        next.delete(threadId);
        return next;
      });
      setExpandedThreads((prev) => {
        if (!prev[threadId]) return prev;
        const next = { ...prev };
        delete next[threadId];
        return next;
      });
      return;
    }
    const seq = (threadExpandSeqRef.current[threadId] ?? 0) + 1;
    threadExpandSeqRef.current[threadId] = seq;
    setLoadingThreadIds((prev) => new Set(prev).add(threadId));
    try {
      const children = await api.listThreadHeaders(threadId);
      if (threadExpandSeqRef.current[threadId] === seq) {
        setExpandedThreads((prev) => ({ ...prev, [threadId]: children }));
      }
    } catch (err) {
      if (threadExpandSeqRef.current[threadId] === seq) {
        toast.error(t("list.expandThreadFailed", { err: String(err) }));
      }
    } finally {
      if (threadExpandSeqRef.current[threadId] === seq) {
        setLoadingThreadIds((prev) => {
          if (!prev.has(threadId)) return prev;
          const next = new Set(prev);
          next.delete(threadId);
          return next;
        });
      }
    }
  }, [expandedThreads, loadingThreadIds, t]);

  const handleCheckboxRangeClick = useCallback(
    (itemIndex: number, idsForRow: string[], shiftKey: boolean) => {
      const fallbackAnchor = selectedId
        ? conversationMode
          ? threads.findIndex((thr) => thr.message_ids.includes(selectedId))
          : messages.findIndex((msg) => msg.id === selectedId)
        : -1;
      const anchorIndex =
        lastAnchorIndexRef.current !== null
          ? lastAnchorIndexRef.current
          : fallbackAnchor >= 0
            ? fallbackAnchor
            : null;
      if (shiftKey && anchorIndex !== null) {
        const start = Math.min(anchorIndex, itemIndex);
        const end = Math.max(anchorIndex, itemIndex);
        const next = new Set(checkedIds);
        if (conversationMode) {
          for (let i = start; i <= end; i += 1) {
            const t = threads[i];
            if (t) t.message_ids.forEach((id) => next.add(id));
          }
        } else {
          for (let i = start; i <= end; i += 1) {
            const m = messages[i];
            if (m) next.add(m.id);
          }
        }
        onSetCheckedIds(next);
      } else {
        lastAnchorIndexRef.current = itemIndex;
        if (idsForRow.length === 1) {
          onToggleCheck(idsForRow[0]);
        } else {
          const allChecked = idsForRow.every((id) => checkedIds.has(id));
          const next = new Set(checkedIds);
          if (allChecked) idsForRow.forEach((id) => next.delete(id));
          else idsForRow.forEach((id) => next.add(id));
          onSetCheckedIds(next);
        }
      }
    },
    [checkedIds, conversationMode, threads, messages, selectedId, onSetCheckedIds, onToggleCheck],
  );

  const handleSelectAllInList = useCallback(() => {
    if (isDraftsView) return;
    const allIds = conversationMode
      ? threads.flatMap((t) => t.message_ids)
      : messages.map((m) => m.id);
    if (allIds.length === 0) return;
    onSetCheckedIds(new Set(allIds));
    toast.success(t("list.selectedAll", { count: allIds.length }));
  }, [isDraftsView, conversationMode, threads, messages, onSetCheckedIds, t]);

  const rawItemCount = isDraftsView ? drafts.length : conversationMode ? threads.length : messages.length;

  return (
    <section
      className="rf-list-pane"
      aria-label={t("list.paneAria")}
      onKeyDown={(e) => {
        const tgt = e.target as HTMLElement | null;
        if (tgt && (tgt.tagName === "INPUT" || tgt.tagName === "TEXTAREA" || tgt.tagName === "SELECT" || tgt.isContentEditable)) {
          return;
        }
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
          e.preventDefault();
          handleSelectAllInList();
        }
      }}
    >
      <div className="rf-list-toolbar">
        <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
          <strong style={{ fontSize: 13, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {activeFolderLabel}
          </strong>
          <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", flexShrink: 0 }}>
            {isDraftsView
              ? t("list.countDrafts", { count: drafts.length })
              : rawItemCount < totalMessages
                ? `${rawItemCount}/${totalMessages}`
                : conversationMode
                  ? t("list.countThreads", { count: totalMessages })
                  : t("list.countMessages", { count: totalMessages })}
          </span>
        </div>

        {!isDraftsView && (
          <div style={{ display: "flex", alignItems: "center", gap: 4, flexShrink: 0 }}>
            <button
              type="button"
              className={`rf-chip${conversationMode ? " active" : ""}`}
              aria-pressed={conversationMode}
              onClick={onToggleConversationMode}
              title={conversationMode ? t("list.convTooltipOn") : t("list.convTooltipOff")}
              style={{ display: "inline-flex", alignItems: "center", gap: 3, height: 22 }}
            >
              <MessagesSquare size={11} />
              <span>{conversationMode ? t("list.convLabel") : t("list.singleLabel")}</span>
            </button>
            <select
              className="rf-list-sort-select"
              value={mailSort}
              onChange={(e) => onSetMailSort(e.target.value as MailSortBy)}
              aria-label={t("list.sortAria")}
              title={t("list.sortTitle")}
            >
              <option value="date_desc">{t("list.sortDateDesc")}</option>
              <option value="date_asc">{t("list.sortDateAsc")}</option>
              <option value="from_asc">{t("list.sortFromAsc")}</option>
              <option value="subject_asc">{t("list.sortSubjectAsc")}</option>
              <option value="size_desc">{t("list.sortSizeDesc")}</option>
            </select>
          </div>
        )}
      </div>

      {!isDraftsView && (
        <div className="rf-filter-chips">
          <button
            type="button"
            className={`rf-chip${hasOperatorChip(searchInput, "is:unread") ? " active" : ""}`}
            aria-pressed={hasOperatorChip(searchInput, "is:unread")}
            onClick={() => onToggleOperatorChip("is:unread")}
          >
            {t("list.chipUnread")}
          </button>
          <button
            type="button"
            className={`rf-chip${hasOperatorChip(searchInput, "has:attachment") ? " active" : ""}`}
            aria-pressed={hasOperatorChip(searchInput, "has:attachment")}
            onClick={() => onToggleOperatorChip("has:attachment")}
          >
            {t("list.chipHasAttach")}
          </button>
          <button
            type="button"
            className={`rf-chip${hasOperatorChip(searchInput, "is:starred") ? " active" : ""}`}
            aria-pressed={hasOperatorChip(searchInput, "is:starred")}
            onClick={() => onToggleOperatorChip("is:starred")}
          >
            {t("list.chipStarred")}
          </button>
        </div>
      )}

      {checkedIds.size > 0 && !isDraftsView && (
        <div className="rf-bulk-bar" style={{ flexWrap: "wrap", gap: 4 }}>
          <span className="tabular" style={{ fontSize: 11.5 }}>
            {t("list.selectedCount", { count: checkedIds.size })}
          </span>
          <div style={{ display: "flex", gap: 4, position: "relative", flexWrap: "wrap" }}>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title={t("list.bulkMarkReadTip")}
              onClick={() => void onBulkSetFlags(Array.from(checkedIds), true, undefined)}
            >
              <MailOpen size={11} />
              <span>{t("list.bulkReadBtn")}</span>
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title={t("list.bulkMarkUnreadTip")}
              onClick={() => void onBulkSetFlags(Array.from(checkedIds), false, undefined)}
            >
              <Mail size={11} />
              <span>{t("list.bulkUnreadBtn")}</span>
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title={t("list.bulkStarTip")}
              onClick={() => void onBulkSetFlags(Array.from(checkedIds), undefined, true)}
            >
              <Star size={11} />
              <span>{t("list.bulkStarBtn")}</span>
            </button>
            <div style={{ position: "relative" }}>
              <button
                type="button"
                className="rf-btn-secondary"
                style={{ height: 22, padding: "0 6px", fontSize: 11 }}
                aria-expanded={bulkLabelMenuOpen}
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleBulkLabelMenu();
                }}
              >
                <Tag size={11} />
                <span>{t("list.bulkLabelBtn")}</span>
              </button>
              {bulkLabelMenuOpen && (
                <div
                  className="rf-popover-menu"
                  role="menu"
                  style={{ position: "absolute", top: 26, left: 0 }}
                  onClick={(e) => e.stopPropagation()}
                >
                  {labels.map((l) => (
                    <button
                      key={l.id}
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        void onToggleLabel(Array.from(checkedIds), l.name, true);
                        onCloseBulkLabelMenu();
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
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              onClick={() => void onMoveRole(Array.from(checkedIds), "archive")}
            >
              {t("ctx.archive")}
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title={t("list.bulkJunkTip")}
              onClick={() => void onMoveRole(Array.from(checkedIds), "junk")}
            >
              <ShieldAlert size={11} />
              <span>{t("list.bulkJunkBtn")}</span>
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              onClick={() => void onMoveRole(Array.from(checkedIds), "trash")}
            >
              {t("common.delete")}
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              onClick={onClearChecked}
            >
              {t("common.cancel")}
            </button>
          </div>
        </div>
      )}

      {loadingMessages && rawItemCount === 0 ? (
        <div className="rf-empty-state" role="status" aria-live="polite">
          <div>{t("list.loading")}</div>
        </div>
      ) : messagesError && rawItemCount === 0 ? (
        <div className="rf-empty-state" role="alert">
          <div style={{ color: "var(--status-danger)" }}>
            {t("mailbox.loadListFailed", { err: messagesError })}
          </div>
          <button type="button" className="rf-btn-secondary" onClick={() => void onRetryMessages()}>
            {t("common.retry")}
          </button>
        </div>
      ) : rawItemCount === 0 ? (
        <div className="rf-empty-state">
          <div>
            {isDraftsView
              ? t("list.draftsEmpty")
              : hasActiveFilter
                ? t("list.emptySearchView")
                : t("list.emptyView")}
          </div>
          <div style={{ display: "flex", gap: 8 }}>
            {hasActiveFilter && !isDraftsView && onClearFilters ? (
              <button type="button" className="rf-btn-secondary" onClick={onClearFilters}>
                {t("list.clearFiltersBtn")}
              </button>
            ) : (
              <>
                <button
                  type="button"
                  className="rf-btn-primary"
                  onClick={() => (isDraftsView ? onOpenCompose() : onOpenSingletonTab("accounts_archive", "accounts"))}
                >
                  {isDraftsView ? t("list.newMail") : t("list.addAccount")}
                </button>
                {!isDraftsView && (
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    onClick={() => onOpenSingletonTab("accounts_archive", "archive")}
                  >
                    {t("list.importArchive")}
                  </button>
                )}
              </>
            )}
          </div>
        </div>
      ) : (
        <div
          ref={listScrollRef}
          className="rf-list-scroll"
          role="listbox"
          aria-label={activeFolderLabel}
        >
          <div style={{ height: `${virtualizer.getTotalSize()}px`, position: "relative", width: "100%" }}>
            {virtualItems.map((vRow) => {
              const row = displayRows[vRow.index];
              if (!row) return null;

              if (row.kind === "group") {
                return (
                  <div
                    key={row.id}
                    className="rf-list-date-group"
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                  >
                    <span>{row.label}</span>
                  </div>
                );
              }

              if (row.kind === "draft") {
                const d = row.draft;
                const openDraft = () => {
                  if (onOpenDraft) {
                    onOpenDraft(d);
                    return;
                  }
                  onOpenCompose({
                    draftId: d.id,
                    accountId: d.account_id,
                    to: d.to_addrs,
                    cc: d.cc_addrs,
                    bcc: d.bcc_addrs,
                    subject: d.subject,
                    htmlBody: d.html_body || `<p>${escapeHtmlInline(d.text_body).replace(/\r?\n/g, "<br />")}</p>`,
                    textBody: d.text_body,
                    inReplyTo: d.in_reply_to,
                    title: d.subject || t("common.unnamedDraft"),
                  });
                };
                return (
                  <div
                    key={d.id}
                    role="option"
                    aria-selected={false}
                    tabIndex={0}
                    className="rf-mail-row"
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                    onClick={openDraft}
                    onKeyDown={(e) => {
                      if (e.target !== e.currentTarget) return;
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        openDraft();
                      }
                    }}
                  >
                    <div className="rf-mail-top">
                      <span className="rf-mail-sender">
                        {t("list.draftTag", { to: d.to_addrs || t("list.noRecipients") })}
                      </span>
                      <div className="rf-mail-time">
                        <span className="rf-mail-time-text tabular mono">{formatShortDate(d.updated_at)}</span>
                        <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => setDeleteDraftTarget(d)}
                            aria-label={t("list.deleteDraft")}
                            title={t("list.deleteDraft")}
                          >
                            <Trash2 size={12} />
                          </button>
                        </span>
                      </div>
                    </div>
                    <div className="rf-mail-subject">{d.subject || t("common.noSubject")}</div>
                    <div className="rf-mail-snippet">{d.text_body}</div>
                  </div>
                );
              }

              if (row.kind === "thread_child") {
                const m = row.msg;
                const isSelected = m.id === selectedId;
                return (
                  <div
                    key={row.id}
                    role="option"
                    aria-selected={isSelected}
                    tabIndex={0}
                    className={`rf-mail-row rf-thread-child-row${isSelected ? " selected" : ""}${m.is_read ? "" : " unread"}`}
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                    onClick={() => onSelectMessage(m)}
                    onDoubleClick={() => onOpenMessageTab(m.id, m.subject)}
                    onMouseDown={(e) => {
                      if (e.button === 1) e.preventDefault();
                    }}
                    onAuxClick={(e) => {
                      if (e.button === 1) {
                        e.preventDefault();
                        onOpenMessageTab(m.id, m.subject);
                      }
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      onOpenMailContextMenu(m, e.clientX, e.clientY);
                    }}
                    onKeyDown={(e) => {
                      if (e.target !== e.currentTarget) return;
                      if (e.key === "Enter") {
                        e.preventDefault();
                        onOpenMessageTab(m.id, m.subject);
                      } else if (e.key === " ") {
                        e.preventDefault();
                        onSelectMessage(m);
                      }
                    }}
                  >
                    <div className="rf-mail-top">
                      <div className="rf-mail-sender-wrap">
                        {!m.is_read && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
                        <span className="rf-mail-sender" style={{ fontSize: 12 }}>
                          {m.from_name || m.from_addr}
                        </span>
                      </div>
                      <span className="rf-mail-time-text tabular mono">
                        {m.sync_state === "headers_only" && (
                          <span title={t("mailList.headersOnlyBadge")} style={{ display: "inline-flex", marginRight: 3, verticalAlign: "middle", color: "var(--ink-tertiary)" }}>
                            <Cloud size={10} />
                          </span>
                        )}
                        {m.has_attachment && <Paperclip size={10} style={{ marginRight: 3 }} />}
                        {formatShortDate(m.date_ts)}
                      </span>
                    </div>
                    <div className="rf-mail-snippet" style={{ fontSize: 11.5 }}>
                      {m.snippet}
                    </div>
                  </div>
                );
              }

              if (row.kind === "thread") {
                const thr = row.thread;
                const m = thr.latest_message;
                const isSelected = thr.message_ids.includes(selectedId ?? "");
                const isChecked = thr.message_ids.every((id) => checkedIds.has(id));
                const msgLabels = labelsByMsg[m.id] ?? [];
                const isExpanded = Boolean(expandedThreads[thr.thread_id]);
                const participantsText =
                  thr.participants.length > 0 ? thr.participants.join(", ") : m.from_name || m.from_addr;

                return (
                  <div
                    key={row.id}
                    role="option"
                    aria-selected={isSelected}
                    tabIndex={0}
                    draggable
                    className={`rf-mail-row${isSelected ? " selected" : ""}${thr.unread_count > 0 ? " unread" : ""}`}
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                    onDragStart={(e) => {
                      const matchedThreads =
                        isChecked && checkedIds.size > 0
                          ? threads.filter(
                              (item) =>
                                item.latest_message.account_id === m.account_id &&
                                item.message_ids.some((id) => checkedIds.has(id)),
                            )
                          : [thr];
                      const dragIds =
                        isChecked && checkedIds.size > 0
                          ? Array.from(
                              new Set(
                                matchedThreads.flatMap((item) =>
                                  item.message_ids.filter((id) => checkedIds.has(id)),
                                ),
                              ),
                            )
                          : thr.message_ids;
                      const finalIds = dragIds.length > 0 ? dragIds : thr.message_ids;
                      const folderIds = Array.from(
                        new Set(matchedThreads.map((item) => item.latest_message.folder_id)),
                      );
                      e.dataTransfer.effectAllowed = "move";
                      e.dataTransfer.setData("text/plain", finalIds.join(","));
                      onDragStartMessages?.({
                        accountId: m.account_id,
                        folderId: m.folder_id,
                        folderIds: folderIds.length > 0 ? folderIds : [m.folder_id],
                        ids: finalIds,
                      });
                    }}
                    onDragEnd={() => onDragEndMessages?.()}
                    onClick={(e) => {
                      if (e.shiftKey) {
                        e.preventDefault();
                        handleCheckboxRangeClick(row.itemIndex, thr.message_ids, true);
                        return;
                      }
                      lastAnchorIndexRef.current = row.itemIndex;
                      onSelectMessage(m);
                    }}
                    onDoubleClick={() => onOpenMessageTab(m.id, m.subject)}
                    onMouseDown={(e) => {
                      if (e.button === 1) e.preventDefault();
                    }}
                    onAuxClick={(e) => {
                      if (e.button === 1) {
                        e.preventDefault();
                        onOpenMessageTab(m.id, m.subject);
                      }
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      onOpenMailContextMenu(m, e.clientX, e.clientY, thr.message_ids);
                    }}
                    onKeyDown={(e) => {
                      if (e.target !== e.currentTarget) return;
                      if (e.key === "Enter") {
                        e.preventDefault();
                        onOpenMessageTab(m.id, m.subject);
                      } else if (e.key === " ") {
                        e.preventDefault();
                        onSelectMessage(m);
                      }
                    }}
                  >
                    <div className="rf-mail-top">
                      <div className="rf-mail-sender-wrap">
                        <input
                          type="checkbox"
                          checked={isChecked}
                          onClick={(e) => {
                            e.stopPropagation();
                            handleCheckboxRangeClick(row.itemIndex, thr.message_ids, e.shiftKey);
                          }}
                          onChange={() => {}}
                          aria-label={t("list.selectThreadAria", { subject: m.subject })}
                        />
                        {thr.thread_count > 1 && (
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 16, height: 16 }}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleToggleThreadExpand(thr.thread_id);
                            }}
                            title={isExpanded ? t("list.collapseThread") : t("list.expandThread")}
                            aria-label={isExpanded ? t("list.collapseThread") : t("list.expandThread")}
                          >
                            {isExpanded ? <ChevronDown size={11} /> : <ChevronRight size={11} />}
                          </button>
                        )}
                        {thr.unread_count > 0 && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
                        <span className="rf-mail-sender">{participantsText}</span>
                        {thr.thread_count > 1 && (
                          <span className="rf-thread-count-badge mono tabular" title={t("list.threadCountTitle", { count: thr.thread_count })}>
                            {loadingThreadIds.has(thr.thread_id) ? "…" : thr.thread_count}
                          </span>
                        )}
                      </div>

                      <div className="rf-mail-time">
                        <span className="rf-mail-time-text tabular mono">
                          {m.sync_state === "headers_only" && (
                            <span title={t("mailList.headersOnlyBadge")} style={{ display: "inline-flex", marginRight: 3, verticalAlign: "middle", color: "var(--ink-tertiary)" }}>
                              <Cloud size={11} />
                            </span>
                          )}
                          {thr.has_attachment && <Paperclip size={11} style={{ marginRight: 3 }} />}
                          {thr.any_starred && <Star size={11} fill="#d97706" color="#d97706" style={{ marginRight: 3 }} />}
                          {formatShortDate(m.date_ts)}
                        </span>
                        <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onBulkSetFlags(thr.message_ids, undefined, !thr.any_starred)}
                            aria-label={thr.any_starred ? t("ctx.unstar") : t("ctx.star")}
                            title={t("list.starThreadTitle")}
                          >
                            <Star size={12} fill={thr.any_starred ? "#d97706" : "none"} />
                          </button>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onMoveRole(thr.message_ids, "archive")}
                            aria-label={t("list.archiveThreadAria")}
                            title={t("list.archiveThreadTip")}
                          >
                            <Archive size={12} />
                          </button>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onMoveRole(thr.message_ids, "trash")}
                            aria-label={t("list.deleteThreadAria")}
                            title={t("list.deleteThreadTip")}
                          >
                            <Trash2 size={12} />
                          </button>
                        </span>
                      </div>
                    </div>

                    <div className="rf-mail-subject-line">
                      <span className="rf-mail-subject">{m.subject}</span>
                      {hasRecentOtpHint(m) && (
                        <span className="rf-otp-badge mono">{t("otp.badge")}</span>
                      )}
                      {msgLabels.slice(0, 2).map((lbl) => (
                        <span
                          key={lbl.id}
                          className="rf-label-pill"
                          style={{ ["--lbl-color" as string]: lbl.color }}
                        >
                          {lbl.name}
                        </span>
                      ))}
                    </div>
                    <div className="rf-mail-snippet">{m.snippet}</div>
                  </div>
                );
              }

              // Single message row
              const m = row.msg;
              const isSelected = m.id === selectedId;
              const isChecked = checkedIds.has(m.id);
              const msgLabels = labelsByMsg[m.id] ?? [];

              return (
                <div
                  key={m.id}
                  role="option"
                  aria-selected={isSelected}
                  tabIndex={0}
                  draggable
                  className={`rf-mail-row${isSelected ? " selected" : ""}${m.is_read ? "" : " unread"}`}
                  style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                  onDragStart={(e) => {
                    const matched =
                      checkedIds.has(m.id) && checkedIds.size > 0
                        ? messages.filter(
                            (item) => checkedIds.has(item.id) && item.account_id === m.account_id,
                          )
                        : [m];
                    const dragIds = matched.length > 0 ? matched.map((item) => item.id) : [m.id];
                    const folderIds = Array.from(
                      new Set((matched.length > 0 ? matched : [m]).map((item) => item.folder_id)),
                    );
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/plain", dragIds.join(","));
                    onDragStartMessages?.({
                      accountId: m.account_id,
                      folderId: m.folder_id,
                      folderIds,
                      ids: dragIds,
                    });
                  }}
                  onDragEnd={() => onDragEndMessages?.()}
                  onClick={(e) => {
                    if (e.shiftKey) {
                      e.preventDefault();
                      handleCheckboxRangeClick(row.itemIndex, [m.id], true);
                      return;
                    }
                    lastAnchorIndexRef.current = row.itemIndex;
                    onSelectMessage(m);
                  }}
                  onDoubleClick={() => onOpenMessageTab(m.id, m.subject)}
                  onMouseDown={(e) => {
                    if (e.button === 1) e.preventDefault();
                  }}
                  onAuxClick={(e) => {
                    if (e.button === 1) {
                      e.preventDefault();
                      onOpenMessageTab(m.id, m.subject);
                    }
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    onOpenMailContextMenu(m, e.clientX, e.clientY);
                  }}
                  onKeyDown={(e) => {
                    if (e.target !== e.currentTarget) return;
                    if (e.key === "Enter") {
                      e.preventDefault();
                      onOpenMessageTab(m.id, m.subject);
                    } else if (e.key === " ") {
                      e.preventDefault();
                      onSelectMessage(m);
                    }
                  }}
                >
                  <div className="rf-mail-top">
                    <div className="rf-mail-sender-wrap">
                      <input
                        type="checkbox"
                        checked={isChecked}
                        onClick={(e) => {
                          e.stopPropagation();
                          handleCheckboxRangeClick(row.itemIndex, [m.id], e.shiftKey);
                        }}
                        onChange={() => {}}
                        aria-label={t("list.selectMsgAria", { subject: m.subject })}
                      />
                      {!m.is_read && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
                      {isDraftsView && (
                        <span
                          className="rf-label-pill"
                          style={{
                            fontSize: 10,
                            padding: "0 5px",
                            height: 16,
                            lineHeight: "16px",
                            flexShrink: 0,
                            display: "inline-flex",
                            alignItems: "center",
                            gap: 2,
                          }}
                        >
                          <Cloud size={9} />
                          <span>{t("mailList.remoteDraftBadge")}</span>
                        </span>
                      )}
                      <span className="rf-mail-sender">{m.from_name || m.from_addr}</span>
                    </div>

                    <div className="rf-mail-time">
                      <span className="rf-mail-time-text tabular mono">
                        {m.sync_state === "headers_only" && (
                          <span title={t("mailList.headersOnlyBadge")} style={{ display: "inline-flex", marginRight: 3, verticalAlign: "middle", color: "var(--ink-tertiary)" }}>
                            <Cloud size={11} />
                          </span>
                        )}
                        {m.has_attachment && <Paperclip size={11} style={{ marginRight: 3 }} />}
                        {m.is_starred && <Star size={11} fill="#d97706" color="#d97706" style={{ marginRight: 3 }} />}
                        {formatShortDate(m.date_ts)}
                      </span>
                      <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          style={{ width: 22, height: 22 }}
                          onClick={() => void onToggleStar(m.id, !m.is_starred)}
                          aria-label={m.is_starred ? t("ctx.unstar") : t("ctx.star")}
                          title={t("list.starKeyTip")}
                        >
                          <Star size={12} fill={m.is_starred ? "#d97706" : "none"} />
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          style={{ width: 22, height: 22 }}
                          onClick={() => void onMoveRole([m.id], "archive")}
                          aria-label={t("ctx.archive")}
                          title={t("list.archiveKeyTip")}
                        >
                          <Archive size={12} />
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          style={{ width: 22, height: 22 }}
                          onClick={() => void onMoveRole([m.id], "trash")}
                          aria-label={t("common.delete")}
                          title={t("list.deleteKeyTip")}
                        >
                          <Trash2 size={12} />
                        </button>
                      </span>
                    </div>
                  </div>

                  <div className="rf-mail-subject-line">
                    <span className="rf-mail-subject">{m.subject}</span>
                    {hasRecentOtpHint(m) && (
                      <span className="rf-otp-badge mono">{t("otp.badge")}</span>
                    )}
                    {msgLabels.slice(0, 2).map((lbl) => (
                      <span
                        key={lbl.id}
                        className="rf-label-pill"
                        style={{ ["--lbl-color" as string]: lbl.color }}
                      >
                        {lbl.name}
                      </span>
                    ))}
                  </div>
                  <div className="rf-mail-snippet">{m.snippet}</div>
                </div>
              );
            })}
          </div>
          {!isDraftsView && (hasMoreMessages || loadingMore) && (
            <div style={{ display: "flex", justifyContent: "center", padding: "10px 0" }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={loadingMore}
                onClick={() => void onLoadMore()}
              >
                {loadingMore
                  ? t("common.loading")
                  : t("list.loadMore", { shown: rawItemCount, total: totalMessages })}
              </button>
            </div>
          )}
          {!isDraftsView && canLoadOlder && onLoadOlder && (
            <div style={{ display: "flex", justifyContent: "center", padding: "6px 0 12px" }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={loadingOlder}
                onClick={() => void onLoadOlder()}
              >
                <Cloud size={12} />
                <span>{loadingOlder ? t("mailList.loadingOlderBtn") : t("mailList.loadOlderBtn")}</span>
              </button>
            </div>
          )}
        </div>
      )}

      <ConfirmDialog
        open={Boolean(deleteDraftTarget)}
        title={t("list.deleteDraftTitle")}
        description={t("list.deleteDraftDesc", {
          subject: deleteDraftTarget?.subject || t("common.unnamedDraft"),
        })}
        confirmLabel={t("common.delete")}
        confirmDanger
        onCancel={() => setDeleteDraftTarget(null)}
        onConfirm={async () => {
          if (!deleteDraftTarget) return;
          const targetId = deleteDraftTarget.id;
          setDeleteDraftTarget(null);
          await onDeleteDraft(targetId);
        }}
      />
    </section>
  );
}

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Cloud,
  FolderInput,
  Mail,
  MailOpen,
  MessagesSquare,
  MoreHorizontal,
  Paperclip,
  ShieldAlert,
  Star,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import {
  countLoadedIds,
  findRowIndex,
  isRowSelected,
  type ListItemEntry,
} from "../hooks/listSelection";
import { useI18n, type TranslateFn } from "../i18n";
import { safeAnimate } from "../motion/animate";
import { triggerStarBurst } from "../motion/microInteractions";
import { InboxZeroFoxMark, attachStackedDragImage } from "../motion/signatureMotion";
import { MOTION_DURATIONS, MOTION_EASINGS } from "../motion/tokens";
import {
  useListMotion,
  type ListMotionIntent,
  type ListMotionRowDescriptor,
} from "../motion/useListMotion";
import type {
  BulkQueryAction,
  ComposeData,
  DensityMode,
  Draft,
  DragMessagesPayload,
  Label,
  LabelWithCounts,
  MailSortBy,
  MessageHeader,
  ResolvedMotion,
  SearchScope,
  ThreadSummary,
} from "../types";
import {
  escapeHtmlInline,
  extractHighlightTerms,
  formatShortDate,
  hasRecentOtpHint,
  splitHighlightSegments,
} from "../utils/mail";
import { ConfirmDialog } from "./ConfirmDialog";

function hasOperatorChip(input: string, chip: string): boolean {
  const escaped = chip.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(?:^|\\s)${escaped}(?=\\s|$)`).test(input);
}

interface MailListProps {
  viewKey?: string;
  loadedViewKey?: string;
  motionMode?: ResolvedMotion;
  listMotionIntent?: ListMotionIntent | null;
  hasActiveFilter?: boolean;
  onClearFilters?: () => void;
  activeFolderLabel: string;
  isInboxView?: boolean;
  isDraftsView: boolean;
  density: DensityMode;
  conversationMode: boolean;
  mailSort: MailSortBy;
  searchInput: string;
  searchQuery?: string;
  searchScope?: SearchScope;
  canScopeFolder?: boolean;
  canScopeAccount?: boolean;
  scopeFolderLabel?: string;
  scopeAccountLabel?: string;
  onChangeSearchScope?: (scope: SearchScope) => void;
  onOpenMoveTo?: () => void;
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
  allMatchingSelected?: boolean;
  listItems?: ListItemEntry[];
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
  onBulkQueryAction?: (action: BulkQueryAction, labelName?: string) => Promise<void>;
  onClearChecked: () => void;
  onSetCheckedIds: (next: Set<string>) => void;
  onToggleCheck: (id: string) => void;
  onSelectRow?: (index: number) => void;
  onToggleRowSelection?: (index: number) => void;
  onRangeSelectRow?: (index: number) => void;
  onMoveActiveByDelta?: (delta: number, extendRange?: boolean) => void;
  onMoveActiveToEdge?: (edge: "start" | "end", extendRange?: boolean) => void;
  onSelectAllLoaded?: () => void;
  onSelectAllMatching?: () => void;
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
  loadedViewKey,
  motionMode = "full",
  listMotionIntent = null,
  hasActiveFilter = false,
  onClearFilters,
  activeFolderLabel,
  isInboxView = false,
  isDraftsView,
  density,
  conversationMode,
  mailSort,
  searchInput,
  searchQuery,
  searchScope = "all",
  canScopeFolder = false,
  canScopeAccount = false,
  scopeFolderLabel,
  scopeAccountLabel,
  onChangeSearchScope,
  onOpenMoveTo,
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
  allMatchingSelected = false,
  listItems: listItemsProp,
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
  onBulkQueryAction,
  onClearChecked,
  onSetCheckedIds,
  onToggleCheck,
  onSelectRow,
  onToggleRowSelection,
  onRangeSelectRow,
  onMoveActiveByDelta,
  onMoveActiveToEdge,
  onSelectAllLoaded,
  onSelectAllMatching,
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
  const effectiveHighlightQuery = searchQuery ?? searchInput;
  const highlightTerms = useMemo(
    () => extractHighlightTerms(effectiveHighlightQuery),
    [effectiveHighlightQuery],
  );
  const renderHighlighted = useCallback(
    (text: string) => {
      if (!text || highlightTerms.length === 0) return text;
      const segs = splitHighlightSegments(text, highlightTerms);
      if (segs.length === 1 && !segs[0].match) return text;
      return segs.map((seg, idx) =>
        seg.match ? (
          <mark key={idx} className="rf-list-hl">
            {seg.text}
          </mark>
        ) : (
          <span key={idx}>{seg.text}</span>
        ),
      );
    },
    [highlightTerms],
  );
  const listScrollRef = useRef<HTMLDivElement | null>(null);
  const subbarRef = useRef<HTMLDivElement | null>(null);
  const prevHasMultiRef = useRef<boolean | null>(null);
  const ghostLayerRef = useRef<HTMLDivElement | null>(null);
  const rowElementsRef = useRef<Map<string, HTMLDivElement>>(new Map());
  const motionRowElsRef = useRef<Map<string, HTMLDivElement>>(new Map());
  const listHasFocusRef = useRef(false);
  const lastAnchorIndexRef = useRef<number | null>(null);
  const threadExpandSeqRef = useRef<Record<string, number>>({});
  const [expandedThreads, setExpandedThreads] = useState<Record<string, MessageHeader[]>>({});
  const [loadingThreadIds, setLoadingThreadIds] = useState<Set<string>>(() => new Set());
  const [deleteDraftTarget, setDeleteDraftTarget] = useState<Draft | null>(null);
  const [bulkMoreOpen, setBulkMoreOpen] = useState(false);
  const prevInboxViewRef = useRef<{
    viewKey: string;
    count: number;
    intentId: number | null;
  }>({
    viewKey: loadedViewKey ?? viewKey ?? "",
    count: 0,
    intentId: null,
  });
  const [inboxZeroClearedKey, setInboxZeroClearedKey] = useState<string | null>(null);

  const items: ListItemEntry[] = useMemo(() => {
    if (listItemsProp) return listItemsProp;
    if (isDraftsView) return messages.map((m) => ({ key: m.id, ids: [m.id] }));
    if (conversationMode) {
      return threads.map((thr) => ({
        key: thr.latest_message.id,
        ids: thr.message_ids.length > 0 ? thr.message_ids : [thr.latest_message.id],
      }));
    }
    return messages.map((m) => ({ key: m.id, ids: [m.id] }));
  }, [listItemsProp, isDraftsView, conversationMode, threads, messages]);

  const hasMulti = !isDraftsView && (checkedIds.size > 0 || allMatchingSelected);
  const loadedIdCount = useMemo(() => countLoadedIds(items), [items]);
  const loadedRowCount = conversationMode ? threads.length : loadedIdCount;
  const canExpandAllMatching =
    hasMulti &&
    !allMatchingSelected &&
    Boolean(onSelectAllMatching) &&
    totalMessages > loadedRowCount &&
    checkedIds.size >= loadedIdCount &&
    loadedIdCount > 0;

  useEffect(() => {
    if (!hasMulti) {
      setBulkMoreOpen(false);
    }
  }, [hasMulti]);

  // C3: In-place flip-swap animation between filter chips bar and bulk actions bar (fixed 34px height, 0px row shift)
  useLayoutEffect(() => {
    if (isDraftsView) {
      prevHasMultiRef.current = null;
      return;
    }
    const prev = prevHasMultiRef.current;
    prevHasMultiRef.current = hasMulti;
    if (prev === null || prev === hasMulti) return;
    const el = subbarRef.current;
    if (!el) return;
    const fromY = hasMulti ? 8 : -8;
    const handle = safeAnimate(
      el,
      [
        { translate: `0px ${fromY}px`, opacity: 0 },
        { translate: "0px 0px", opacity: 1 },
      ],
      {
        duration: MOTION_DURATIONS.fast,
        easing: MOTION_EASINGS.out,
        motionMode,
        reducedKeyframes: [{ opacity: 0 }, { opacity: 1 }],
        reducedDuration: MOTION_DURATIONS.reducedFade,
      },
    );
    return () => handle.cancel();
  }, [hasMulti, isDraftsView, motionMode]);

  useEffect(() => {
    if (!bulkMoreOpen) return;
    const close = () => setBulkMoreOpen(false);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, [bulkMoreOpen]);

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
            rows.push({ kind: "group", id: `grp_${grp.key}`, label: grp.label });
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
          rows.push({ kind: "group", id: `grp_${grp.key}`, label: grp.label });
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

  const mountedMotionRows: ListMotionRowDescriptor[] = useMemo(() => {
    const out: ListMotionRowDescriptor[] = [];
    for (const vRow of virtualItems) {
      const row = displayRows[vRow.index];
      if (!row) continue;
      let matchIds: string[] = [];
      if (row.kind === "message") matchIds = [row.msg.id];
      else if (row.kind === "thread") matchIds = row.thread.message_ids;
      else if (row.kind === "thread_child") matchIds = [row.msg.id];
      else if (row.kind === "draft") matchIds = [row.draft.id];
      out.push({
        rowId: row.id,
        matchIds,
        top: vRow.start,
        height: vRow.size,
      });
    }
    return out;
  }, [virtualItems, displayRows]);

  const effectiveMotionViewKey = `${viewKey ?? activeFolderLabel}|${conversationMode ? "1" : "0"}|${mailSort}|${isDraftsView ? "1" : "0"}`;
  const { newArrivalCount, freshArrivalIds, jumpToNewArrivals } = useListMotion({
    viewKey: effectiveMotionViewKey,
    motionMode,
    mountedRows: mountedMotionRows,
    rowElsRef: motionRowElsRef,
    ghostLayerRef,
    listScrollRef,
    intent: listMotionIntent,
    rowEstimate,
  });

  const activeRowKey = useMemo(() => {
    if (isDraftsView) {
      if (selectedId && messages.some((m) => m.id === selectedId)) return selectedId;
      return drafts[0]?.id ?? messages[0]?.id ?? null;
    }
    if (selectedId) {
      for (const children of Object.values(expandedThreads)) {
        if (children.some((c) => c.id === selectedId)) {
          return `child:${selectedId}`;
        }
      }
      const idx = findRowIndex(items, selectedId);
      if (idx >= 0) return items[idx].key;
    }
    return items[0]?.key ?? null;
  }, [isDraftsView, selectedId, messages, drafts, expandedThreads, items]);

  const activeRowMounted = useMemo(() => {
    if (!activeRowKey) return false;
    return virtualItems.some((vRow) => {
      const row = displayRows[vRow.index];
      if (!row) return false;
      if (row.kind === "message") return row.msg.id === activeRowKey;
      if (row.kind === "thread") return row.thread.latest_message.id === activeRowKey;
      if (row.kind === "thread_child") return `child:${row.msg.id}` === activeRowKey;
      if (row.kind === "draft") return row.draft.id === activeRowKey;
      return false;
    });
  }, [activeRowKey, virtualItems, displayRows]);

  // Synchronize DOM keyboard focus with activeId (single Tab stop; container fallback when virtualized out).
  useEffect(() => {
    if (!listHasFocusRef.current) return;
    if (activeRowKey) {
      const el = rowElementsRef.current.get(activeRowKey);
      if (el) {
        if (document.activeElement !== el) {
          el.focus({ preventScroll: true });
        }
        return;
      }
    }
    const container = listScrollRef.current;
    if (container && document.activeElement !== container) {
      container.focus({ preventScroll: true });
    }
  }, [activeRowKey, activeRowMounted, virtualItems]);

  useEffect(() => {
    if (
      hasMoreMessages &&
      !loadingMore &&
      !loadMoreFailed &&
      lastVirtualIndex >= 0 &&
      lastVirtualIndex >= displayRows.length - 15
    ) {
      void onLoadMore();
    }
  }, [hasMoreMessages, loadingMore, loadMoreFailed, lastVirtualIndex, displayRows.length, onLoadMore]);

  const handleToggleThreadExpand = useCallback(async (threadId: string, accountId?: string) => {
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
      const children = await api.listThreadHeaders(threadId, accountId ?? null);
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

  const handleRowPlainClick = useCallback(
    (itemIndex: number, msg: MessageHeader) => {
      lastAnchorIndexRef.current = itemIndex;
      if (onSelectRow) {
        onSelectRow(itemIndex);
      } else {
        onClearChecked();
        onSelectMessage(msg);
      }
    },
    [onSelectRow, onClearChecked, onSelectMessage],
  );

  const handleRowToggleCheck = useCallback(
    (itemIndex: number, idsForRow: string[]) => {
      lastAnchorIndexRef.current = itemIndex;
      if (onToggleRowSelection) {
        onToggleRowSelection(itemIndex);
        return;
      }
      if (idsForRow.length === 1) {
        onToggleCheck(idsForRow[0]);
      } else {
        const allChecked = idsForRow.every((id) => checkedIds.has(id));
        const next = new Set(checkedIds);
        if (allChecked) idsForRow.forEach((id) => next.delete(id));
        else idsForRow.forEach((id) => next.add(id));
        onSetCheckedIds(next);
      }
    },
    [onToggleRowSelection, onToggleCheck, checkedIds, onSetCheckedIds],
  );

  const handleRowRangeSelect = useCallback(
    (itemIndex: number, idsForRow: string[]) => {
      if (onRangeSelectRow) {
        onRangeSelectRow(itemIndex);
        return;
      }
      const fallbackAnchor = selectedId ? findRowIndex(items, selectedId) : -1;
      const anchorIndex =
        lastAnchorIndexRef.current !== null
          ? lastAnchorIndexRef.current
          : fallbackAnchor >= 0
            ? fallbackAnchor
            : itemIndex;
      const start = Math.min(anchorIndex, itemIndex);
      const end = Math.max(anchorIndex, itemIndex);
      const next = new Set<string>();
      for (let i = start; i <= end; i += 1) {
        const entry = items[i];
        if (entry) entry.ids.forEach((id) => next.add(id));
      }
      if (next.size === 0) idsForRow.forEach((id) => next.add(id));
      onSetCheckedIds(next);
    },
    [onRangeSelectRow, selectedId, items, onSetCheckedIds],
  );

  const handleSelectAllInList = useCallback(() => {
    if (isDraftsView) return;
    if (onSelectAllLoaded) {
      onSelectAllLoaded();
      return;
    }
    const allIds = items.flatMap((it) => it.ids);
    if (allIds.length === 0) return;
    onSetCheckedIds(new Set(allIds));
    toast.success(t("list.selectedAll", { count: allIds.length }));
  }, [isDraftsView, onSelectAllLoaded, items, onSetCheckedIds, t]);

  const openActiveMessage = useCallback(() => {
    if (isDraftsView) {
      if (activeRowKey) {
        const d = drafts.find((x) => x.id === activeRowKey);
        if (d) {
          if (onOpenDraft) {
            onOpenDraft(d);
          } else {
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
          }
          return;
        }
      }
    }
    const targetId = selectedId ?? (activeRowKey?.startsWith("child:") ? activeRowKey.slice(6) : activeRowKey);
    if (!targetId) return;
    for (const children of Object.values(expandedThreads)) {
      const child = children.find((c) => c.id === targetId);
      if (child) {
        onOpenMessageTab(child.id, child.subject);
        return;
      }
    }
    if (conversationMode) {
      const thr = threads.find((tr) => tr.latest_message.id === targetId || tr.message_ids.includes(targetId));
      if (thr) {
        onOpenMessageTab(thr.latest_message.id, thr.latest_message.subject);
        return;
      }
    }
    const msg = messages.find((m) => m.id === targetId);
    if (msg) {
      onOpenMessageTab(msg.id, msg.subject);
    }
  }, [
    isDraftsView,
    activeRowKey,
    drafts,
    onOpenDraft,
    onOpenCompose,
    selectedId,
    expandedThreads,
    conversationMode,
    threads,
    messages,
    onOpenMessageTab,
    t,
  ]);

  const handleBulkMove = useCallback(
    (role: "archive" | "junk" | "trash") => {
      if (allMatchingSelected && onBulkQueryAction) {
        void onBulkQueryAction(role);
      } else {
        void onMoveRole(Array.from(checkedIds), role);
      }
    },
    [allMatchingSelected, onBulkQueryAction, onMoveRole, checkedIds],
  );

  const handleBulkFlags = useCallback(
    (isRead?: boolean, isStarred?: boolean) => {
      if (allMatchingSelected && onBulkQueryAction) {
        if (isRead !== undefined) {
          void onBulkQueryAction(isRead ? "mark_read" : "mark_unread");
        } else if (isStarred !== undefined) {
          void onBulkQueryAction(isStarred ? "star" : "unstar");
        }
      } else {
        void onBulkSetFlags(Array.from(checkedIds), isRead, isStarred);
      }
    },
    [allMatchingSelected, onBulkQueryAction, onBulkSetFlags, checkedIds],
  );

  const handleBulkLabel = useCallback(
    (labelName: string) => {
      if (allMatchingSelected && onBulkQueryAction) {
        void onBulkQueryAction("add_label", labelName);
      } else {
        void onToggleLabel(Array.from(checkedIds), labelName, true);
      }
    },
    [allMatchingSelected, onBulkQueryAction, onToggleLabel, checkedIds],
  );

  const handleListboxKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      const tgt = e.target as HTMLElement | null;
      if (
        tgt &&
        (tgt.tagName === "INPUT" ||
          tgt.tagName === "TEXTAREA" ||
          tgt.tagName === "SELECT" ||
          tgt.isContentEditable)
      ) {
        return;
      }
      const ctrl = e.ctrlKey || e.metaKey;
      if (ctrl && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        handleSelectAllInList();
        return;
      }
      if (e.key === "Escape" && hasMulti) {
        e.preventDefault();
        setBulkMoreOpen(false);
        onClearChecked();
        return;
      }
      if (isDraftsView || items.length === 0) {
        if (e.key === "Enter" && !ctrl && !e.altKey) {
          e.preventDefault();
          openActiveMessage();
        }
        return;
      }
      if (!ctrl && !e.altKey) {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          if (onMoveActiveByDelta) {
            onMoveActiveByDelta(1, e.shiftKey);
          } else {
            const cur = findRowIndex(items, selectedId);
            const next = cur < 0 ? 0 : Math.min(items.length - 1, cur + 1);
            const targetMsg = conversationMode ? threads[next]?.latest_message : messages[next];
            if (targetMsg) {
              if (e.shiftKey) handleRowRangeSelect(next, items[next].ids);
              else handleRowPlainClick(next, targetMsg);
              scrollToIndexRef.current?.(next);
            }
          }
          return;
        }
        if (e.key === "ArrowUp") {
          e.preventDefault();
          if (onMoveActiveByDelta) {
            onMoveActiveByDelta(-1, e.shiftKey);
          } else {
            const cur = findRowIndex(items, selectedId);
            const prev = cur <= 0 ? 0 : cur - 1;
            const targetMsg = conversationMode ? threads[prev]?.latest_message : messages[prev];
            if (targetMsg) {
              if (e.shiftKey) handleRowRangeSelect(prev, items[prev].ids);
              else handleRowPlainClick(prev, targetMsg);
              scrollToIndexRef.current?.(prev);
            }
          }
          return;
        }
        if (e.key === "Home" || e.key === "End") {
          e.preventDefault();
          const edge = e.key === "Home" ? "start" : "end";
          if (onMoveActiveToEdge) {
            onMoveActiveToEdge(edge, e.shiftKey);
          } else {
            const idx = edge === "start" ? 0 : items.length - 1;
            const targetMsg = conversationMode ? threads[idx]?.latest_message : messages[idx];
            if (targetMsg) {
              if (e.shiftKey) handleRowRangeSelect(idx, items[idx].ids);
              else handleRowPlainClick(idx, targetMsg);
              scrollToIndexRef.current?.(idx);
            }
          }
          return;
        }
        if (e.key === "PageDown" || e.key === "PageUp") {
          e.preventDefault();
          const step = e.key === "PageDown" ? 10 : -10;
          if (onMoveActiveByDelta) {
            onMoveActiveByDelta(step, e.shiftKey);
          } else {
            const cur = findRowIndex(items, selectedId);
            const base = cur < 0 ? 0 : cur;
            const idx = Math.max(0, Math.min(items.length - 1, base + step));
            const targetMsg = conversationMode ? threads[idx]?.latest_message : messages[idx];
            if (targetMsg) {
              if (e.shiftKey) handleRowRangeSelect(idx, items[idx].ids);
              else handleRowPlainClick(idx, targetMsg);
              scrollToIndexRef.current?.(idx);
            }
          }
          return;
        }
        if (e.key === "Enter" && tgt?.tagName !== "BUTTON") {
          e.preventDefault();
          openActiveMessage();
          return;
        }
        if (e.key === " " && tgt?.tagName !== "BUTTON") {
          e.preventDefault();
          const cur = findRowIndex(items, selectedId);
          if (cur >= 0) {
            handleRowToggleCheck(cur, items[cur].ids);
          }
        }
      }
    },
    [
      handleSelectAllInList,
      hasMulti,
      onClearChecked,
      isDraftsView,
      items,
      openActiveMessage,
      onMoveActiveByDelta,
      onMoveActiveToEdge,
      selectedId,
      conversationMode,
      threads,
      messages,
      handleRowRangeSelect,
      handleRowPlainClick,
      handleRowToggleCheck,
      scrollToIndexRef,
    ],
  );

  const rawItemCount = isDraftsView
    ? drafts.length + messages.length
    : conversationMode
      ? threads.length
      : messages.length;

  useEffect(() => {
    const curKey = viewKey ?? "";
    const effLoadedKey = loadedViewKey ?? curKey;
    // Never record stale rows from the previous folder under a newly selected viewKey.
    if (loadingMessages || effLoadedKey !== curKey) return;

    const intentId = listMotionIntent?.seq ?? null;
    const isExplicitClearIntent =
      listMotionIntent !== null &&
      listMotionIntent !== undefined &&
      (listMotionIntent.kind === "archive" ||
        listMotionIntent.kind === "delete" ||
        listMotionIntent.kind === "move");

    const prev = prevInboxViewRef.current;
    if (prev.viewKey !== curKey) {
      setInboxZeroClearedKey(null);
      prevInboxViewRef.current = { viewKey: curKey, count: rawItemCount, intentId };
      return;
    }
    if (rawItemCount > 0 || totalMessages > 0) {
      if (inboxZeroClearedKey !== null) setInboxZeroClearedKey(null);
      prevInboxViewRef.current = { viewKey: curKey, count: rawItemCount, intentId };
      return;
    }
    if (
      prev.count > 0 &&
      rawItemCount === 0 &&
      totalMessages === 0 &&
      isInboxView &&
      !isDraftsView &&
      !hasActiveFilter &&
      isExplicitClearIntent &&
      intentId !== prev.intentId
    ) {
      setInboxZeroClearedKey(curKey);
    }
    prevInboxViewRef.current = { viewKey: curKey, count: rawItemCount, intentId };
  }, [
    viewKey,
    loadedViewKey,
    rawItemCount,
    totalMessages,
    isInboxView,
    isDraftsView,
    hasActiveFilter,
    loadingMessages,
    listMotionIntent,
    inboxZeroClearedKey,
  ]);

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
              ? t("list.countDrafts", { count: drafts.length + Math.max(messages.length, totalMessages) })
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

      {!isDraftsView && Boolean((searchQuery ?? "").trim()) && onChangeSearchScope && (
        <div
          className="rf-search-scope-bar"
          role="radiogroup"
          aria-label={t("list.searchScopeAria")}
        >
          <span className="rf-search-scope-prefix">{t("list.searchScopePrefix")}</span>
          {canScopeFolder && (
            <button
              type="button"
              role="radio"
              aria-checked={searchScope === "folder"}
              className={`rf-scope-btn${searchScope === "folder" ? " active" : ""}`}
              onClick={() => onChangeSearchScope("folder")}
              title={scopeFolderLabel}
            >
              {scopeFolderLabel || t("list.searchScopeFolder")}
            </button>
          )}
          {canScopeAccount && (
            <button
              type="button"
              role="radio"
              aria-checked={searchScope === "account"}
              className={`rf-scope-btn${searchScope === "account" ? " active" : ""}`}
              onClick={() => onChangeSearchScope("account")}
              title={scopeAccountLabel}
            >
              {scopeAccountLabel || t("list.searchScopeAccount")}
            </button>
          )}
          <button
            type="button"
            role="radio"
            aria-checked={searchScope === "all"}
            className={`rf-scope-btn${searchScope === "all" ? " active" : ""}`}
            onClick={() => onChangeSearchScope("all")}
          >
            {t("list.searchScopeAll")}
          </button>
        </div>
      )}

      {!isDraftsView &&
        (hasMulti ? (
          <div className="rf-list-subbar rf-bulk-bar" role="toolbar" aria-label={t("list.bulkMoreAria")}>
            <div ref={subbarRef} className="rf-list-subbar-inner rf-bulk-bar-inner">
            <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
              <span className="rf-bulk-bar-count tabular">
                {allMatchingSelected
                  ? t("list.selectedAllMatching", { count: totalMessages })
                  : t("list.selectedCount", { count: checkedIds.size })}
              </span>
              {canExpandAllMatching && onSelectAllMatching && (
                <button
                  type="button"
                  className="rf-bulk-link-btn"
                  onClick={onSelectAllMatching}
                >
                  {t("list.selectAllMatchingBtn", { count: totalMessages })}
                </button>
              )}
            </div>
            <div className="rf-bulk-bar-actions">
              {onOpenMoveTo && (
                <button
                  type="button"
                  className="rf-icon-btn"
                  style={{ width: 24, height: 24 }}
                  title={t("list.bulkMoveToTip")}
                  aria-label={t("ctx.moveToFolder")}
                  onClick={onOpenMoveTo}
                >
                  <FolderInput size={13} />
                </button>
              )}
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 24, height: 24 }}
                title={t("ctx.archive")}
                aria-label={t("ctx.archive")}
                onClick={() => handleBulkMove("archive")}
              >
                <Archive size={13} />
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 24, height: 24 }}
                title={t("common.delete")}
                aria-label={t("common.delete")}
                onClick={() => handleBulkMove("trash")}
              >
                <Trash2 size={13} />
              </button>
              <button
                type="button"
                className="rf-icon-btn"
                style={{ width: 24, height: 24 }}
                title={t("list.bulkMarkReadTip")}
                aria-label={t("list.bulkMarkReadTip")}
                onClick={() => handleBulkFlags(true, undefined)}
              >
                <MailOpen size={13} />
              </button>
              <div style={{ position: "relative" }}>
                <button
                  type="button"
                  className="rf-icon-btn"
                  style={{ width: 24, height: 24 }}
                  aria-label={t("list.bulkMoreAria")}
                  title={t("list.bulkMoreAria")}
                  aria-expanded={bulkMoreOpen || bulkLabelMenuOpen}
                  onClick={(e) => {
                    e.stopPropagation();
                    onCloseBulkLabelMenu();
                    setBulkMoreOpen((v) => !v);
                  }}
                >
                  <MoreHorizontal size={13} />
                </button>
                {bulkMoreOpen && (
                  <div
                    className="rf-popover-menu"
                    role="menu"
                    style={{ position: "absolute", top: 28, right: 0 }}
                    onClick={(e) => e.stopPropagation()}
                  >
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        handleBulkFlags(false, undefined);
                        setBulkMoreOpen(false);
                      }}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <Mail size={12} />
                        <span>{t("list.bulkMarkUnreadTip")}</span>
                      </span>
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        handleBulkFlags(undefined, true);
                        setBulkMoreOpen(false);
                      }}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <Star size={12} />
                        <span>{t("list.bulkStarTip")}</span>
                      </span>
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        handleBulkFlags(undefined, false);
                        setBulkMoreOpen(false);
                      }}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <Star size={12} />
                        <span>{t("list.bulkUnstarBtn")}</span>
                      </span>
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        handleBulkMove("junk");
                        setBulkMoreOpen(false);
                      }}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <ShieldAlert size={12} />
                        <span>{t("list.bulkJunkTip")}</span>
                      </span>
                    </button>
                    {canExpandAllMatching && onSelectAllMatching && (
                      <button
                        type="button"
                        role="menuitem"
                        className="rf-popover-item"
                        onClick={() => {
                          onSelectAllMatching();
                          setBulkMoreOpen(false);
                        }}
                      >
                        <span>{t("list.selectAllMatchingBtn", { count: totalMessages })}</span>
                      </button>
                    )}
                    {labels.length > 0 && (
                      <>
                        <div className="rf-popover-sep" />
                        {labels.map((l) => (
                          <button
                            key={l.id}
                            type="button"
                            role="menuitem"
                            className="rf-popover-item"
                            onClick={() => {
                              handleBulkLabel(l.name);
                              setBulkMoreOpen(false);
                            }}
                          >
                            <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                              <span className="rf-label-dot" style={{ background: l.color }} />
                              <span>{l.name}</span>
                            </span>
                          </button>
                        ))}
                      </>
                    )}
                  </div>
                )}
                {bulkLabelMenuOpen && !bulkMoreOpen && (
                  <div
                    className="rf-popover-menu"
                    role="menu"
                    style={{ position: "absolute", top: 28, right: 0 }}
                    onClick={(e) => e.stopPropagation()}
                  >
                    {labels.map((l) => (
                      <button
                        key={l.id}
                        type="button"
                        role="menuitem"
                        className="rf-popover-item"
                        onClick={() => {
                          handleBulkLabel(l.name);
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
                className="rf-icon-btn"
                style={{ width: 24, height: 24 }}
                title={t("common.cancel")}
                aria-label={t("common.cancel")}
                onClick={onClearChecked}
              >
                <X size={13} />
              </button>
            </div>
            </div>
          </div>
        ) : (
          <div className="rf-list-subbar rf-filter-chips">
            <div ref={subbarRef} className="rf-list-subbar-inner rf-filter-chips-inner">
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
          </div>
        ))}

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
          {inboxZeroClearedKey === (viewKey ?? "") && isInboxView && !isDraftsView && !hasActiveFilter ? (
            <div className="rf-inbox-zero" data-inbox-zero="true">
              <InboxZeroFoxMark animate={motionMode === "full"} />
              <div className="rf-inbox-zero-title">{t("list.inboxZeroTitle")}</div>
            </div>
          ) : (
            <div>
              {isDraftsView
                ? t("list.draftsEmpty")
                : hasActiveFilter
                  ? t("list.emptySearchView")
                  : t("list.emptyView")}
            </div>
          )}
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
        <div className="rf-list-viewport-wrap">
          {!isDraftsView && newArrivalCount > 0 && (
            <button
              type="button"
              className="rf-new-mail-banner"
              aria-label={t("list.newMailBannerAria", { count: newArrivalCount })}
              onClick={jumpToNewArrivals}
            >
              <ArrowUp size={12} />
              <span className="tabular">{t("list.newMailBanner", { count: newArrivalCount })}</span>
            </button>
          )}
        <div
          ref={listScrollRef}
          className="rf-list-scroll"
          role="listbox"
          aria-label={activeFolderLabel}
          aria-multiselectable={!isDraftsView}
          tabIndex={activeRowMounted ? -1 : 0}
          onFocus={() => {
            listHasFocusRef.current = true;
          }}
          onBlur={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
              listHasFocusRef.current = false;
            }
          }}
          onKeyDown={handleListboxKeyDown}
        >
          <div style={{ height: `${virtualizer.getTotalSize()}px`, position: "relative", width: "100%" }}>
            <div ref={ghostLayerRef} className="rf-list-ghost-layer" aria-hidden="true" />
            {virtualItems.map((vRow) => {
              const row = displayRows[vRow.index];
              if (!row) return null;

              if (row.kind === "group") {
                return (
                  <div
                    key={row.id}
                    ref={(el) => {
                      if (el) motionRowElsRef.current.set(row.id, el);
                      else motionRowElsRef.current.delete(row.id);
                    }}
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
                const isActiveDraft = activeRowKey === d.id;
                return (
                  <div
                    key={d.id}
                    ref={(el) => {
                      if (el) {
                        rowElementsRef.current.set(d.id, el);
                        motionRowElsRef.current.set(row.id, el);
                      } else {
                        rowElementsRef.current.delete(d.id);
                        motionRowElsRef.current.delete(row.id);
                      }
                    }}
                    role="option"
                    aria-selected={isActiveDraft}
                    tabIndex={isActiveDraft ? 0 : -1}
                    data-row-key={d.id}
                    className="rf-mail-row"
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                    onClick={(e) => {
                      listHasFocusRef.current = true;
                      e.currentTarget.focus({ preventScroll: true });
                      openDraft();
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
                            tabIndex={-1}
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
                const childKey = `child:${m.id}`;
                const isSelected = m.id === selectedId;
                const isActiveRow = activeRowKey === childKey;
                return (
                  <div
                    key={row.id}
                    ref={(el) => {
                      if (el) {
                        rowElementsRef.current.set(childKey, el);
                        motionRowElsRef.current.set(row.id, el);
                      } else {
                        rowElementsRef.current.delete(childKey);
                        motionRowElsRef.current.delete(row.id);
                      }
                    }}
                    role="option"
                    aria-selected={isSelected}
                    tabIndex={isActiveRow ? 0 : -1}
                    data-row-key={childKey}
                    className={`rf-mail-row rf-thread-child-row${isSelected ? " selected" : ""}${m.is_read ? "" : " unread"}`}
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                    onClick={(e) => {
                      listHasFocusRef.current = true;
                      e.currentTarget.focus({ preventScroll: true });
                      onClearChecked();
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
                      {renderHighlighted(m.snippet)}
                    </div>
                  </div>
                );
              }

              if (row.kind === "thread") {
                const thr = row.thread;
                const m = thr.latest_message;
                const rowKey = m.id;
                const isSelected = thr.message_ids.includes(selectedId ?? "");
                const isActiveRow = activeRowKey === rowKey;
                const isChecked = isRowSelected(checkedIds, { key: rowKey, ids: thr.message_ids });
                const msgLabels = labelsByMsg[m.id] ?? [];
                const isExpanded = Boolean(expandedThreads[thr.thread_id]);
                const participantsText =
                  thr.participants.length > 0 ? thr.participants.join(", ") : m.from_name || m.from_addr;

                const isFreshArrival = thr.message_ids.some((id) => freshArrivalIds.has(id));
                return (
                  <div
                    key={row.id}
                    ref={(el) => {
                      if (el) {
                        rowElementsRef.current.set(rowKey, el);
                        motionRowElsRef.current.set(row.id, el);
                      } else {
                        rowElementsRef.current.delete(rowKey);
                        motionRowElsRef.current.delete(row.id);
                      }
                    }}
                    role="option"
                    aria-selected={isChecked || (!hasMulti && isSelected)}
                    data-row-key={rowKey}
                    data-active={isSelected ? "true" : undefined}
                    data-checked={isChecked ? "true" : undefined}
                    data-new-arrival={isFreshArrival ? "true" : undefined}
                    tabIndex={isActiveRow ? 0 : -1}
                    draggable
                    className={`rf-mail-row${isSelected ? " selected" : ""}${isChecked ? " checked" : ""}${thr.unread_count > 0 ? " unread" : ""}`}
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
                      attachStackedDragImage(e.dataTransfer, {
                        count: finalIds.length,
                        label: m.subject || m.from_name || m.from_addr,
                        motionMode,
                      });
                      onDragStartMessages?.({
                        accountId: m.account_id,
                        folderId: m.folder_id,
                        folderIds: folderIds.length > 0 ? folderIds : [m.folder_id],
                        ids: finalIds,
                      });
                    }}
                    onDragEnd={() => onDragEndMessages?.()}
                    onClick={(e) => {
                      listHasFocusRef.current = true;
                      e.currentTarget.focus({ preventScroll: true });
                      if (e.shiftKey) {
                        e.preventDefault();
                        handleRowRangeSelect(row.itemIndex, thr.message_ids);
                        return;
                      }
                      if (e.ctrlKey || e.metaKey) {
                        e.preventDefault();
                        handleRowToggleCheck(row.itemIndex, thr.message_ids);
                        return;
                      }
                      handleRowPlainClick(row.itemIndex, m);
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
                  >
                    <div className="rf-mail-top">
                      <div className="rf-mail-sender-wrap">
                        <span
                          className="rf-check-hit"
                          onClick={(e) => {
                            e.stopPropagation();
                            if (e.shiftKey) handleRowRangeSelect(row.itemIndex, thr.message_ids);
                            else handleRowToggleCheck(row.itemIndex, thr.message_ids);
                          }}
                        >
                          <input
                            type="checkbox"
                            tabIndex={-1}
                            checked={isChecked}
                            onChange={() => {}}
                            aria-label={t("list.selectThreadAria", { subject: m.subject })}
                          />
                        </span>
                        {thr.thread_count > 1 && (
                          <button
                            type="button"
                            tabIndex={-1}
                            className="rf-icon-btn"
                            style={{ width: 16, height: 16 }}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleToggleThreadExpand(thr.thread_id, thr.latest_message.account_id);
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
                            tabIndex={-1}
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={(e) => {
                              if (!thr.any_starred) triggerStarBurst(e.currentTarget, motionMode);
                              void onBulkSetFlags(thr.message_ids, undefined, !thr.any_starred);
                            }}
                            aria-label={thr.any_starred ? t("ctx.unstar") : t("ctx.star")}
                            title={t("list.starThreadTitle")}
                          >
                            <Star size={12} fill={thr.any_starred ? "#d97706" : "none"} />
                          </button>
                          <button
                            type="button"
                            tabIndex={-1}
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
                            tabIndex={-1}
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
                      <span className="rf-mail-subject" data-vt-msg-id={m.id}>{renderHighlighted(m.subject)}</span>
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
                    <div className="rf-mail-snippet">{renderHighlighted(m.snippet)}</div>
                  </div>
                );
              }

              // Single message row
              const m = row.msg;
              const rowKey = m.id;
              const isSelected = m.id === selectedId;
              const isActiveRow = activeRowKey === rowKey;
              const isChecked = checkedIds.has(m.id);
              const msgLabels = labelsByMsg[m.id] ?? [];

              const isFreshArrival = freshArrivalIds.has(m.id);
              return (
                <div
                  key={m.id}
                  ref={(el) => {
                    if (el) {
                      rowElementsRef.current.set(rowKey, el);
                      motionRowElsRef.current.set(row.id, el);
                    } else {
                      rowElementsRef.current.delete(rowKey);
                      motionRowElsRef.current.delete(row.id);
                    }
                  }}
                  role="option"
                  aria-selected={isChecked || (!hasMulti && isSelected)}
                  data-row-key={rowKey}
                  data-active={isSelected ? "true" : undefined}
                  data-checked={isChecked ? "true" : undefined}
                  data-new-arrival={isFreshArrival ? "true" : undefined}
                  tabIndex={isActiveRow ? 0 : -1}
                  draggable
                  className={`rf-mail-row${isSelected ? " selected" : ""}${isChecked ? " checked" : ""}${m.is_read ? "" : " unread"}`}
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
                    attachStackedDragImage(e.dataTransfer, {
                      count: dragIds.length,
                      label: m.subject || m.from_name || m.from_addr,
                      motionMode,
                    });
                    onDragStartMessages?.({
                      accountId: m.account_id,
                      folderId: m.folder_id,
                      folderIds,
                      ids: dragIds,
                    });
                  }}
                  onDragEnd={() => onDragEndMessages?.()}
                  onClick={(e) => {
                    listHasFocusRef.current = true;
                    e.currentTarget.focus({ preventScroll: true });
                    if (e.shiftKey) {
                      e.preventDefault();
                      handleRowRangeSelect(row.itemIndex, [m.id]);
                      return;
                    }
                    if (e.ctrlKey || e.metaKey) {
                      e.preventDefault();
                      handleRowToggleCheck(row.itemIndex, [m.id]);
                      return;
                    }
                    handleRowPlainClick(row.itemIndex, m);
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
                >
                  <div className="rf-mail-top">
                    <div className="rf-mail-sender-wrap">
                      <span
                        className="rf-check-hit"
                        onClick={(e) => {
                          e.stopPropagation();
                          if (e.shiftKey) handleRowRangeSelect(row.itemIndex, [m.id]);
                          else handleRowToggleCheck(row.itemIndex, [m.id]);
                        }}
                      >
                        <input
                          type="checkbox"
                          tabIndex={-1}
                          checked={isChecked}
                          onChange={() => {}}
                          aria-label={t("list.selectMsgAria", { subject: m.subject })}
                        />
                      </span>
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
                          tabIndex={-1}
                          className="rf-icon-btn"
                          style={{ width: 22, height: 22 }}
                          onClick={(e) => {
                            if (!m.is_starred) triggerStarBurst(e.currentTarget, motionMode);
                            void onToggleStar(m.id, !m.is_starred);
                          }}
                          aria-label={m.is_starred ? t("ctx.unstar") : t("ctx.star")}
                          title={t("list.starKeyTip")}
                        >
                          <Star size={12} fill={m.is_starred ? "#d97706" : "none"} />
                        </button>
                        <button
                          type="button"
                          tabIndex={-1}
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
                          tabIndex={-1}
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
                    <span className="rf-mail-subject" data-vt-msg-id={m.id}>{renderHighlighted(m.subject)}</span>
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
                  <div className="rf-mail-snippet">{renderHighlighted(m.snippet)}</div>
                </div>
              );
            })}
          </div>
          {(hasMoreMessages || loadingMore) && (
            <div style={{ display: "flex", justifyContent: "center", padding: "10px 0" }}>
              <button
                type="button"
                className="rf-btn-secondary"
                disabled={loadingMore}
                onClick={() => void onLoadMore()}
              >
                {loadingMore
                  ? t("common.loading")
                  : t("list.loadMore", {
                      shown: isDraftsView ? messages.length : rawItemCount,
                      total: totalMessages,
                    })}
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

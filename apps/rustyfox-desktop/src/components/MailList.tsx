import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  AlertCircle,
  Archive,
  ArrowUp,
  ArrowUpDown,
  Check,
  ChevronDown,
  ChevronRight,
  Cloud,
  FolderInput,
  Inbox,
  Info,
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
import { FolderDivergenceBanner } from "./FolderDivergenceBanner";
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
  FolderSyncDivergence,
  Label,
  LabelWithCounts,
  MailSortBy,
  MessageHeader,
  ResolvedMotion,
  SearchFilterDraft,
  SearchLocalCoverage,
  SearchMatchContext,
  SearchScope,
  SearchWarning,
  ThreadSummary,
} from "../types";
import {
  escapeHtmlInline,
  extractHighlightTerms,
  formatFullDateTime,
  formatShortDate,
  getPreviewQueryParam,
  hasRecentOtpHint,
  splitHighlightSegments,
} from "../utils/mail";
import {
  buildActiveFilterChips,
  computeVisibleExtraChipCount,
  estimateFilterChipWidth,
  formatLocalCoverageReasons,
  formatSearchWarningMessage,
  isHalfTypedSearchInput,
  matchFieldBadgeLabel,
} from "../utils/searchUi";
import { ConfirmDialog } from "./ConfirmDialog";
import { SenderAvatar } from "./SenderAvatar";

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
  hasAccounts?: boolean;
  onClearFilters?: () => void;
  activeFolderLabel: string;
  isInboxView?: boolean;
  isDraftsView: boolean;
  density: DensityMode;
  conversationMode: boolean;
  mailSort: MailSortBy;
  searchInput: string;
  searchQuery?: string;
  searchComposing?: boolean;
  searchCommitted?: boolean;
  parsedSearchDraft?: SearchFilterDraft;
  searchWarnings?: SearchWarning[];
  matchContexts?: Record<string, SearchMatchContext>;
  threadMatchContexts?: Record<string, SearchMatchContext>;
  localCoverage?: SearchLocalCoverage | null;
  onApplyFilterDraft?: (nextDraft: SearchFilterDraft) => void;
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
  activeFolderDivergence?: FolderSyncDivergence | null;
  onDivergenceResolved?: () => void;
  initialMergeConfirmOpen?: boolean;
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
  hasAccounts = true,
  onClearFilters,
  activeFolderLabel,
  isInboxView = false,
  isDraftsView,
  density,
  conversationMode,
  mailSort,
  searchInput,
  searchQuery,
  searchComposing = false,
  searchCommitted = false,
  parsedSearchDraft,
  searchWarnings = [],
  matchContexts = {},
  threadMatchContexts = {},
  localCoverage = null,
  onApplyFilterDraft,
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
  activeFolderDivergence = null,
  onDivergenceResolved,
  initialMergeConfirmOpen = false,
}: MailListProps) {
  const { t, lang } = useI18n();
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
  const [viewMenuOpen, setViewMenuOpen] = useState(false);
  const viewMenuRef = useRef<HTMLDivElement | null>(null);
  const [coverageDetailsOpen, setCoverageDetailsOpen] = useState(
    () => getPreviewQueryParam("expandCoverage") === "1",
  );

  useEffect(() => {
    if (!viewMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (viewMenuRef.current && !viewMenuRef.current.contains(e.target as Node)) {
        setViewMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setViewMenuOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [viewMenuOpen]);

  const isActiveSearch = Boolean((searchQuery ?? "").trim());
  const isUnreadChipActive = parsedSearchDraft
    ? parsedSearchDraft.is_unread === true
    : hasOperatorChip(searchInput, "is:unread");
  const isHasAttachChipActive = parsedSearchDraft
    ? parsedSearchDraft.has_attachment === true
    : hasOperatorChip(searchInput, "has:attachment");
  const isStarredChipActive = parsedSearchDraft
    ? parsedSearchDraft.is_starred === true
    : hasOperatorChip(searchInput, "is:starred");

  const activeExtraChips = useMemo(
    () => (parsedSearchDraft ? buildActiveFilterChips(parsedSearchDraft, t) : []),
    [parsedSearchDraft, t],
  );
  const [chipsExpanded, setChipsExpanded] = useState(
    () => getPreviewQueryParam("chipsExpanded") === "1",
  );
  const [chipsContainerWidth, setChipsContainerWidth] = useState(0);
  const chipWidthCacheRef = useRef<Map<string, number>>(new Map());
  const leadingWidthsRef = useRef<number[]>([44, 56, 44, 3]);
  const clearBtnWidthRef = useRef<number>(40);

  useEffect(() => {
    if (!isActiveSearch) {
      setChipsExpanded(false);
    }
  }, [isActiveSearch]);

  useLayoutEffect(() => {
    const el = subbarRef.current;
    if (!el) return;
    const measure = () => {
      const w = Math.floor(el.clientWidth || el.getBoundingClientRect().width);
      if (w > 0) setChipsContainerWidth(w);
      const leadingEls = el.querySelectorAll<HTMLElement>("[data-leading-chip]");
      if (leadingEls.length > 0) {
        const measuredLeading = Array.from(leadingEls)
          .map((node) => Math.ceil(node.getBoundingClientRect().width))
          .filter((n) => n > 0);
        if (measuredLeading.length === leadingEls.length) {
          leadingWidthsRef.current = measuredLeading;
        }
      }
      const clearEl = el.querySelector<HTMLElement>("[data-clear-chips-btn]");
      if (clearEl) {
        const cw = Math.ceil(clearEl.getBoundingClientRect().width);
        if (cw > 0) clearBtnWidthRef.current = cw;
      }
      const chipEls = el.querySelectorAll<HTMLElement>("[data-extra-chip-key]");
      chipEls.forEach((node) => {
        const key = node.dataset.extraChipKey;
        const cw = Math.ceil(node.getBoundingClientRect().width);
        if (key && cw > 0) {
          chipWidthCacheRef.current.set(key, cw);
        }
      });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [activeExtraChips, chipsExpanded, isDraftsView]);

  const visibleExtraCount = useMemo(() => {
    if (activeExtraChips.length === 0 || chipsContainerWidth <= 0) {
      return activeExtraChips.length;
    }
    const extraWidths = activeExtraChips.map(
      (c) => chipWidthCacheRef.current.get(c.key) ?? estimateFilterChipWidth(c.label),
    );
    return computeVisibleExtraChipCount(
      chipsContainerWidth,
      leadingWidthsRef.current,
      extraWidths,
      clearBtnWidthRef.current,
      36,
      6,
      2,
    );
  }, [activeExtraChips, chipsContainerWidth]);

  const hiddenExtraCount = Math.max(0, activeExtraChips.length - visibleExtraCount);
  const displayedExtraChips =
    chipsExpanded || hiddenExtraCount === 0
      ? activeExtraChips
      : activeExtraChips.slice(0, visibleExtraCount);
  const hasAnyRemovableFilter =
    activeExtraChips.length > 0 ||
    isUnreadChipActive ||
    isHasAttachChipActive ||
    isStarredChipActive ||
    Boolean(searchInput.trim());

  const showWarnings = useMemo(() => {
    if (!isActiveSearch || searchWarnings.length === 0 || searchComposing) return false;
    if (searchCommitted) return true;
    if (searchInput !== (searchQuery ?? "")) return false;
    return !isHalfTypedSearchInput(searchInput);
  }, [isActiveSearch, searchWarnings.length, searchComposing, searchCommitted, searchInput, searchQuery]);

  const coverageReasons = useMemo(
    () => (localCoverage?.may_be_incomplete ? formatLocalCoverageReasons(localCoverage, t) : []),
    [localCoverage, t],
  );

  useEffect(() => {
    if (!isActiveSearch) setCoverageDetailsOpen(false);
  }, [isActiveSearch]);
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

  const rowEstimate = density === "compact" ? 52 : 84;

  const virtualizer = useVirtualizer({
    count: displayRows.length,
    getScrollElement: () => listScrollRef.current,
    getItemKey: (index) => displayRows[index]?.id ?? index,
    estimateSize: (index) => {
      const row = displayRows[index];
      if (!row) return rowEstimate;
      if (row.kind === "group") return 32;
      if (row.kind === "thread_child") return density === "compact" ? 42 : 58;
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
        if (e.key === "ArrowRight" && conversationMode && !e.shiftKey && !e.altKey) {
          const cur = findRowIndex(items, selectedId);
          const thr = cur >= 0 ? threads[cur] : undefined;
          if (thr && thr.thread_count > 1 && !expandedThreads[thr.thread_id]) {
            e.preventDefault();
            void handleToggleThreadExpand(thr.thread_id, thr.latest_message.account_id);
          }
          return;
        }
        if (e.key === "ArrowLeft" && conversationMode && !e.shiftKey && !e.altKey) {
          const cur = findRowIndex(items, selectedId);
          const thr = cur >= 0 ? threads[cur] : undefined;
          if (thr && expandedThreads[thr.thread_id]) {
            e.preventDefault();
            void handleToggleThreadExpand(thr.thread_id, thr.latest_message.account_id);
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
      expandedThreads,
      handleToggleThreadExpand,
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
      className={`rf-list-pane${hasMulti ? " is-multi-select" : ""}`}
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
        <div className="rf-list-title-wrap">
          <h2 className="rf-list-title">
            {activeFolderLabel}
          </h2>
          {hasAccounts && (
            <span className="rf-list-count-pill tabular">
              {isDraftsView
                ? t("list.countDrafts", { count: drafts.length + Math.max(messages.length, totalMessages) })
                : rawItemCount < totalMessages
                  ? `${rawItemCount}/${totalMessages}`
                  : conversationMode
                    ? t("list.countThreads", { count: totalMessages })
                    : t("list.countMessages", { count: totalMessages })}
            </span>
          )}
        </div>

        {!isDraftsView && hasAccounts && (
          <div className="rf-list-toolbar-actions">
            {!isActiveSearch && (
              <div className="rf-list-quick-seg" role="group" aria-label={t("list.viewSectionQuickFilter")}>
                <button
                  type="button"
                  className={`rf-list-seg-btn${!isUnreadChipActive ? " active" : ""}`}
                  aria-pressed={!isUnreadChipActive}
                  onClick={() => {
                    if (isUnreadChipActive) onToggleOperatorChip("is:unread");
                  }}
                >
                  {t("list.allShort")}
                </button>
                <button
                  type="button"
                  className={`rf-list-seg-btn${isUnreadChipActive ? " active" : ""}`}
                  aria-pressed={isUnreadChipActive}
                  onClick={() => {
                    if (!isUnreadChipActive) onToggleOperatorChip("is:unread");
                  }}
                >
                  {t("list.chipUnread")}
                </button>
              </div>
            )}
            <div ref={viewMenuRef} style={{ position: "relative" }}>
              <button
                type="button"
                className={`rf-icon-btn rf-list-options-btn${viewMenuOpen || conversationMode || mailSort !== "date_desc" ? " has-active" : ""}`}
                aria-label={t("list.viewOptionsAria")}
                aria-expanded={viewMenuOpen}
                aria-haspopup="menu"
                title={t("list.viewOptionsTitle")}
                onClick={(e) => {
                  e.stopPropagation();
                  setViewMenuOpen((v) => !v);
                }}
              >
                <ArrowUpDown size={13} />
              </button>
              {viewMenuOpen && (
                <div
                  className="rf-popover-menu rf-list-options-menu"
                  role="menu"
                  aria-label={t("list.viewOptionsAria")}
                  onClick={(e) => e.stopPropagation()}
                >
                  <div className="rf-popover-section-label">{t("list.viewSectionMode")}</div>
                  <button
                    type="button"
                    role="menuitemradio"
                    aria-checked={!conversationMode}
                    className={`rf-popover-item${!conversationMode ? " active" : ""}`}
                    onClick={() => {
                      if (conversationMode) onToggleConversationMode();
                      setViewMenuOpen(false);
                    }}
                  >
                    <span>{t("list.singleLabel")}</span>
                    {!conversationMode && <Check size={12} />}
                  </button>
                  <button
                    type="button"
                    role="menuitemradio"
                    aria-checked={conversationMode}
                    className={`rf-popover-item${conversationMode ? " active" : ""}`}
                    onClick={() => {
                      if (!conversationMode) onToggleConversationMode();
                      setViewMenuOpen(false);
                    }}
                  >
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <MessagesSquare size={12} />
                      <span>{t("list.convLabel")}</span>
                    </span>
                    {conversationMode && <Check size={12} />}
                  </button>
                  <div className="rf-popover-sep" />
                  <div className="rf-popover-section-label">{t("list.viewSectionSort")}</div>
                  {(
                    [
                      ["date_desc", t("list.sortDateDesc")],
                      ["date_asc", t("list.sortDateAsc")],
                      ["from_asc", t("list.sortFromAsc")],
                      ["subject_asc", t("list.sortSubjectAsc")],
                      ["size_desc", t("list.sortSizeDesc")],
                    ] as const
                  ).map(([val, label]) => (
                    <button
                      key={val}
                      type="button"
                      role="menuitemradio"
                      aria-checked={mailSort === val}
                      className={`rf-popover-item${mailSort === val ? " active" : ""}`}
                      onClick={() => {
                        onSetMailSort(val);
                        setViewMenuOpen(false);
                      }}
                    >
                      <span>{label}</span>
                      {mailSort === val && <Check size={12} />}
                    </button>
                  ))}
                  <div className="rf-popover-sep" />
                  <div className="rf-popover-section-label">{t("list.viewSectionQuickFilter")}</div>
                  <button
                    type="button"
                    role="menuitemcheckbox"
                    aria-checked={isUnreadChipActive}
                    className={`rf-popover-item${isUnreadChipActive ? " active" : ""}`}
                    onClick={() => {
                      onToggleOperatorChip("is:unread");
                      setViewMenuOpen(false);
                    }}
                  >
                    <span>{t("list.chipUnread")}</span>
                    {isUnreadChipActive && <Check size={12} />}
                  </button>
                  <button
                    type="button"
                    role="menuitemcheckbox"
                    aria-checked={isHasAttachChipActive}
                    className={`rf-popover-item${isHasAttachChipActive ? " active" : ""}`}
                    onClick={() => {
                      onToggleOperatorChip("has:attachment");
                      setViewMenuOpen(false);
                    }}
                  >
                    <span>{t("list.chipHasAttach")}</span>
                    {isHasAttachChipActive && <Check size={12} />}
                  </button>
                  <button
                    type="button"
                    role="menuitemcheckbox"
                    aria-checked={isStarredChipActive}
                    className={`rf-popover-item${isStarredChipActive ? " active" : ""}`}
                    onClick={() => {
                      onToggleOperatorChip("is:starred");
                      setViewMenuOpen(false);
                    }}
                  >
                    <span>{t("list.chipStarred")}</span>
                    {isStarredChipActive && <Check size={12} />}
                  </button>
                </div>
              )}
            </div>
          </div>
        )}
      </div>

      {!isDraftsView && isActiveSearch && onChangeSearchScope && (
        <div
          className="rf-search-scope-bar"
          role="radiogroup"
          aria-label={t("list.searchScopeAria")}
        >
          <div className="rf-scope-segmented">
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
        ) : (isActiveSearch || activeExtraChips.length > 0 || isHasAttachChipActive || isStarredChipActive) ? (
          <div
            className={`rf-list-subbar rf-filter-chips${activeExtraChips.length > 0 ? " has-extra-chips" : ""}${chipsExpanded ? " is-expanded" : ""}`}
          >
            <div
              ref={subbarRef}
              className={`rf-list-subbar-inner rf-filter-chips-inner${activeExtraChips.length > 0 ? " has-extra-chips" : ""}`}
            >
            <button
              type="button"
              data-leading-chip="unread"
              className={`rf-chip${isUnreadChipActive ? " active" : ""}`}
              aria-pressed={isUnreadChipActive}
              onClick={() => onToggleOperatorChip("is:unread")}
            >
              {t("list.chipUnread")}
            </button>
            <button
              type="button"
              data-leading-chip="attach"
              className={`rf-chip${isHasAttachChipActive ? " active" : ""}`}
              aria-pressed={isHasAttachChipActive}
              onClick={() => onToggleOperatorChip("has:attachment")}
            >
              {t("list.chipHasAttach")}
            </button>
            <button
              type="button"
              data-leading-chip="starred"
              className={`rf-chip${isStarredChipActive ? " active" : ""}`}
              aria-pressed={isStarredChipActive}
              onClick={() => onToggleOperatorChip("is:starred")}
            >
              {t("list.chipStarred")}
            </button>
            {activeExtraChips.length > 0 && parsedSearchDraft && onApplyFilterDraft && (
              <>
                <span data-leading-chip="divider" className="rf-chip-divider" aria-hidden="true" />
                {displayedExtraChips.map((chip) => (
                  <span key={chip.key} data-extra-chip-key={chip.key} className="rf-active-filter-chip">
                    <span className="rf-active-filter-chip-text" title={chip.label}>
                      {chip.label}
                    </span>
                    <button
                      type="button"
                      className="rf-active-filter-chip-rm"
                      aria-label={t("search.removeChipAria", { label: chip.label })}
                      onClick={() => onApplyFilterDraft(chip.removeFromDraft(parsedSearchDraft))}
                    >
                      <X size={10} />
                    </button>
                  </span>
                ))}
                {!chipsExpanded && hiddenExtraCount > 0 && (
                  <button
                    type="button"
                    className="rf-chip rf-chip-more tabular"
                    aria-expanded={false}
                    aria-label={t("search.moreChipsTitle", { count: hiddenExtraCount })}
                    title={t("search.moreChipsTitle", { count: hiddenExtraCount })}
                    onClick={() => setChipsExpanded(true)}
                  >
                    +{hiddenExtraCount}
                  </button>
                )}
                {chipsExpanded && hiddenExtraCount > 0 && (
                  <button
                    type="button"
                    className="rf-chip rf-chip-clear"
                    aria-expanded
                    onClick={() => setChipsExpanded(false)}
                  >
                    {t("search.collapseChips")}
                  </button>
                )}
              </>
            )}
            {hasAnyRemovableFilter && activeExtraChips.length > 0 && onClearFilters && (
              <button
                type="button"
                data-clear-chips-btn="true"
                className="rf-chip rf-chip-clear"
                onClick={onClearFilters}
              >
                {t("search.clearAllChips")}
              </button>
            )}
            </div>
          </div>
        ) : null)}

      {!isDraftsView && showWarnings && (
        <div className="rf-search-warning-bar" role="status" aria-live="polite">
          <AlertCircle size={13} className="rf-search-warning-icon" />
          <div className="rf-search-warning-list">
            {searchWarnings.slice(0, 2).map((w, idx) => (
              <span key={`${w.kind}:${w.raw}:${idx}`}>{formatSearchWarningMessage(w, t)}</span>
            ))}
          </div>
        </div>
      )}

      {!isDraftsView && !isActiveSearch && activeFolderDivergence && onDivergenceResolved && (
        <FolderDivergenceBanner
          divergence={activeFolderDivergence}
          onResolved={onDivergenceResolved}
          initialMergeConfirmOpen={initialMergeConfirmOpen}
        />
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
        !hasAccounts && !isDraftsView && !hasActiveFilter ? (
          <div className="rf-empty-state rf-list-empty-no-acct">
            <div className="rf-empty-icon-box" aria-hidden="true">
              <Inbox size={20} strokeWidth={1.65} />
            </div>
            <div className="rf-list-empty-title">{t("list.noAccountsTitle")}</div>
            <div className="rf-list-empty-hint">{t("list.noAccountsHint")}</div>
          </div>
        ) : (
        <div className="rf-empty-state">
          {inboxZeroClearedKey === (viewKey ?? "") && isInboxView && !isDraftsView && !hasActiveFilter ? (
            <div className="rf-inbox-zero" data-inbox-zero="true">
              <InboxZeroFoxMark animate={motionMode === "full"} />
              <div className="rf-inbox-zero-title">{t("list.inboxZeroTitle")}</div>
            </div>
          ) : (
            <div className="rf-list-empty-title">
              {isDraftsView
                ? t("list.draftsEmpty")
                : hasActiveFilter
                  ? t("list.emptySearchView")
                  : t("list.emptyView")}
            </div>
          )}
          <div style={{ display: "flex", gap: 8, flexWrap: "wrap", justifyContent: "center" }}>
            {hasActiveFilter && !isDraftsView ? (
              <>
                {isActiveSearch &&
                  searchScope !== "all" &&
                  onChangeSearchScope &&
                  !searchWarnings.some(
                    (w) => w.kind === "invalid_value" || w.kind === "unsupported_negation",
                  ) && (
                  <button
                    type="button"
                    className="rf-btn-primary"
                    onClick={() => onChangeSearchScope("all")}
                  >
                    {t("search.searchAllMailBtn")}
                  </button>
                )}
                {onClearFilters && (
                  <button type="button" className="rf-btn-secondary" onClick={onClearFilters}>
                    {t("list.clearFiltersBtn")}
                  </button>
                )}
              </>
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
        )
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
                        <span className="rf-mail-time-text tabular" title={formatFullDateTime(d.updated_at, lang)}>
                          {formatShortDate(d.updated_at, lang)}
                        </span>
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
                      <span className="rf-mail-time-text tabular" title={formatFullDateTime(m.date_ts, lang)}>
                        {m.sync_state === "headers_only" && (
                          <span title={t("mailList.headersOnlyBadge")} style={{ display: "inline-flex", marginRight: 3, verticalAlign: "middle", color: "var(--ink-tertiary)" }}>
                            <Cloud size={10} />
                          </span>
                        )}
                        {m.has_attachment && <Paperclip size={10} style={{ marginRight: 3 }} />}
                        {formatShortDate(m.date_ts, lang)}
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
                const thrHitCtx = isActiveSearch ? threadMatchContexts[thr.thread_id] : undefined;
                const matchedId =
                  thrHitCtx?.matched_message_id && thr.message_ids.includes(thrHitCtx.matched_message_id)
                    ? thrHitCtx.matched_message_id
                    : m.id;
                const rowKey = matchedId;
                const isSelected = thr.message_ids.includes(selectedId ?? "");
                const isActiveRow = activeRowKey === rowKey;
                const isChecked = isRowSelected(checkedIds, { key: rowKey, ids: thr.message_ids });
                const msgLabels = labelsByMsg[m.id] ?? [];
                const isExpanded = Boolean(expandedThreads[thr.thread_id]);
                const participantsText =
                  thr.participants.length > 0 ? thr.participants.join(", ") : m.from_name || m.from_addr;
                const thrMatchBadge = thrHitCtx ? matchFieldBadgeLabel(thrHitCtx.matched_field, t) : null;
                const thrSnippetText = thrHitCtx?.excerpt || m.snippet;
                const matchedEarlierPos =
                  thr.thread_count > 1 && thrHitCtx && matchedId !== m.id
                    ? thr.message_ids.indexOf(matchedId)
                    : -1;
                const matchedEarlierLabel =
                  thr.thread_count > 1 && thrHitCtx && matchedId !== m.id
                    ? matchedEarlierPos >= 0
                      ? t("search.threadMatchedPos", {
                          pos: matchedEarlierPos + 1,
                          total: thr.thread_count,
                        })
                      : t("search.threadMatchedEarlier")
                    : null;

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
                      handleRowPlainClick(row.itemIndex, matchedId === m.id ? m : { ...m, id: matchedId });
                    }}
                    onDoubleClick={() => onOpenMessageTab(matchedId, m.subject)}
                    onMouseDown={(e) => {
                      if (e.button === 1) e.preventDefault();
                    }}
                    onAuxClick={(e) => {
                      if (e.button === 1) {
                        e.preventDefault();
                        onOpenMessageTab(matchedId, m.subject);
                      }
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      onOpenMailContextMenu(m, e.clientX, e.clientY, thr.message_ids);
                    }}
                  >
                    <div className="rf-avatar-check-slot">
                      <SenderAvatar
                        name={m.from_name || participantsText}
                        email={m.from_addr}
                        size={density === "compact" ? "sm" : "md"}
                      />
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
                    </div>
                    <div className="rf-mail-body-col">
                    <div className="rf-mail-top">
                      <div className="rf-mail-sender-wrap">
                        {thr.unread_count > 0 && <span className="rf-unread-dot" aria-label={t("list.unreadAria")} />}
                        <span className="rf-mail-sender">{participantsText}</span>
                        {thr.thread_count > 1 && (
                          <button
                            type="button"
                            tabIndex={-1}
                            className="rf-thread-count-btn tabular"
                            aria-expanded={isExpanded}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleToggleThreadExpand(thr.thread_id, thr.latest_message.account_id);
                            }}
                            title={isExpanded ? t("list.collapseThread") : `${t("list.threadCountTitle", { count: thr.thread_count })} · ${t("list.expandThread")}`}
                            aria-label={isExpanded ? t("list.collapseThread") : t("list.expandThread")}
                          >
                            <span>{loadingThreadIds.has(thr.thread_id) ? "…" : thr.thread_count}</span>
                            {isExpanded ? <ChevronDown size={10} /> : <ChevronRight size={10} />}
                          </button>
                        )}
                      </div>

                      <div className="rf-mail-time">
                        <span className="rf-mail-time-text tabular" title={formatFullDateTime(m.date_ts, lang)}>
                          {m.sync_state === "headers_only" && (
                            <span title={t("mailList.headersOnlyBadge")} style={{ display: "inline-flex", marginRight: 3, verticalAlign: "middle", color: "var(--ink-tertiary)" }}>
                              <Cloud size={11} />
                            </span>
                          )}
                          {thr.has_attachment && <Paperclip size={11} style={{ marginRight: 3 }} />}
                          {thr.any_starred && <Star size={11} fill="#d97706" color="#d97706" style={{ marginRight: 3 }} />}
                          {formatShortDate(m.date_ts, lang)}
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
                            <Star
                              size={12}
                              fill={thr.any_starred ? "#d97706" : "none"}
                              color={thr.any_starred ? "#d97706" : "currentColor"}
                            />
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
                          className="rf-label-pill rf-mail-row-label"
                          style={{ ["--lbl-color" as string]: lbl.color }}
                          title={lbl.name}
                          aria-label={lbl.name}
                        >
                          <span className="rf-mail-row-label-text">{lbl.name}</span>
                        </span>
                      ))}
                    </div>
                    <div className="rf-mail-snippet">
                      {matchedEarlierLabel && (
                        <span className="rf-match-field-pill">{matchedEarlierLabel}</span>
                      )}
                      {thrMatchBadge && (
                        <span className="rf-match-field-pill">{thrMatchBadge}</span>
                      )}
                      {renderHighlighted(thrSnippetText)}
                    </div>
                    </div>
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
              const msgHitCtx = isActiveSearch ? matchContexts[m.id] : undefined;
              const msgMatchBadge = msgHitCtx ? matchFieldBadgeLabel(msgHitCtx.matched_field, t) : null;
              const msgSnippetText = msgHitCtx?.excerpt || m.snippet;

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
                  <div className="rf-avatar-check-slot">
                    <SenderAvatar
                      name={m.from_name}
                      email={m.from_addr}
                      size={density === "compact" ? "sm" : "md"}
                    />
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
                  </div>
                  <div className="rf-mail-body-col">
                  <div className="rf-mail-top">
                    <div className="rf-mail-sender-wrap">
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
                      <span className="rf-mail-time-text tabular" title={formatFullDateTime(m.date_ts, lang)}>
                        {m.sync_state === "headers_only" && (
                          <span title={t("mailList.headersOnlyBadge")} style={{ display: "inline-flex", marginRight: 3, verticalAlign: "middle", color: "var(--ink-tertiary)" }}>
                            <Cloud size={11} />
                          </span>
                        )}
                        {m.has_attachment && <Paperclip size={11} style={{ marginRight: 3 }} />}
                        {m.is_starred && <Star size={11} fill="#d97706" color="#d97706" style={{ marginRight: 3 }} />}
                        {formatShortDate(m.date_ts, lang)}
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
                          <Star
                            size={12}
                            fill={m.is_starred ? "#d97706" : "none"}
                            color={m.is_starred ? "#d97706" : "currentColor"}
                          />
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
                        className="rf-label-pill rf-mail-row-label"
                        style={{ ["--lbl-color" as string]: lbl.color }}
                        title={lbl.name}
                        aria-label={lbl.name}
                      >
                        <span className="rf-mail-row-label-text">{lbl.name}</span>
                      </span>
                    ))}
                  </div>
                  <div className="rf-mail-snippet">
                    {msgMatchBadge && (
                      <span className="rf-match-field-pill">{msgMatchBadge}</span>
                    )}
                    {renderHighlighted(msgSnippetText)}
                  </div>
                  </div>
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
                className="rf-btn-ghost"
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

      {!isDraftsView && isActiveSearch && (
        <div className="rf-search-local-footer" role="note">
          {localCoverage?.may_be_incomplete ? (
            <>
              <button
                type="button"
                className="rf-search-local-toggle"
                aria-expanded={coverageDetailsOpen}
                aria-label={t("search.localCoverageToggleAria")}
                onClick={() => setCoverageDetailsOpen((v) => !v)}
              >
                <Info size={11} style={{ flexShrink: 0 }} />
                <span className="rf-search-local-text">
                  {t("search.localMaybeIncomplete")}
                  {coverageReasons[0] ? ` · ${coverageReasons[0]}` : ""}
                </span>
                {coverageReasons.length > 1 && (
                  <ChevronDown
                    size={11}
                    style={{
                      flexShrink: 0,
                      transform: coverageDetailsOpen ? "rotate(180deg)" : undefined,
                    }}
                  />
                )}
              </button>
              {coverageDetailsOpen && coverageReasons.length > 0 && (
                <ul className="rf-search-local-reasons">
                  {coverageReasons.map((reason, idx) => (
                    <li key={idx}>{reason}</li>
                  ))}
                </ul>
              )}
            </>
          ) : (
            <span className="rf-search-local-muted">
              <Info size={11} style={{ flexShrink: 0 }} />
              <span>{t("search.localOnlyHint")}</span>
            </span>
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

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import DOMPurify from "dompurify";
import {
  Archive,
  Bell,
  CalendarClock,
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
  Image as ImageIcon,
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
  Server,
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
  RemoteImagePolicy,
  RenderedMessage,
  ResolvedLanguage,
  ResolvedTheme,
  Signature,
  ThreadItem,
  TnefAttachmentInfo,
  TnefListing,
} from "../types";
import {
  countMissingSignatureImages,
  resolveEffectiveSignature,
} from "../utils/signatures";
import {
  buildReplySubject,
  detectLinkDomainMismatch,
  extractHttpsHost,
  formatOutgoingWarning,
  formatSize,
  getPreviewQueryParam,
} from "../utils/mail";
import { AttachmentPreviewModal } from "./AttachmentPreviewModal";
import { BrandMark } from "./BrandMark";
import { ConfirmDialog } from "./ConfirmDialog";
import { ScheduleTimeModal } from "./ScheduleTimeModal";
import { FOLLOWUP_PRESETS, formatLocalDateTimeWithWeekday } from "../utils/scheduleTime";
import type { FollowupReminder } from "../types";
import { SenderAvatar } from "./SenderAvatar";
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
  remoteImagePolicy?: RemoteImagePolicy;
  onSetRemoteImagePolicy?: (v: RemoteImagePolicy) => void;
  blockTrackingPixels?: boolean;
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
  onOpenAddAccount?: () => void;
  onOpenImportArchive?: () => void;
  signatures?: Signature[];
  legacySignaturesByAccount?: Record<string, string>;
  onOpenSignaturesSettings?: () => void;
}

import {
  adaptHtmlForDarkPaper,
  analyzeHtmlRemoteImages,
  applyTextNodeHighlights,
  buildSandboxedSrcDoc,
  escapeHtmlPlain,
  evaluateRemoteImagePolicy,
  extractHighlightTerms,
  filterVisibleAttachments,
  formatDateTime,
  formatPlaintextToSafeHtml,
  prepareBodyHtmlWithRemoteImages,
  safeEmlFilename,
} from "../utils/emailHtml";
import { AttachmentStrip } from "./AttachmentStrip";
import { MeetingInviteCard } from "./MeetingInviteCard";
import { StackedThreadCard } from "./StackedThreadCard";

export {
  adaptHtmlForDarkPaper,
  applyTextNodeHighlights,
  buildSandboxedSrcDoc,
  extractHighlightTerms,
  formatPlaintextToSafeHtml,
  prepareBodyHtmlWithRemoteImages,
  safeEmlFilename,
};

const MAX_AUTO_EXPAND_UNREAD = 3;
const MAX_EXPAND_ALL_LOAD = 20;

export function ReadingPane({
  detail,
  loading = false,
  error = null,
  allLabels,
  trustedSenders,
  remoteImagePolicy = "trusted_only",
  onSetRemoteImagePolicy,
  blockTrackingPixels = true,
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
  onOpenAddAccount,
  onOpenImportArchive,
  signatures = [],
  legacySignaturesByAccount,
  onOpenSignaturesSettings,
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
  const [remoteMenuOpen, setRemoteMenuOpen] = useState(false);
  const remoteMenuWrapRef = useRef<HTMLDivElement | null>(null);
  const [quickLabelInput, setQuickLabelInput] = useState("");
  const [findOpen, setFindOpen] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const [findMatchCount, setFindMatchCount] = useState(0);
  const [findActiveIndex, setFindActiveIndex] = useState(0);
  const findInputRef = useRef<HTMLInputElement | null>(null);
  const findMarksRef = useRef<HTMLElement[]>([]);
  const paneRef = useRef<HTMLElement | null>(null);
  const [quickReply, setQuickReply] = useState("");
  const [quickReplyFocused, setQuickReplyFocused] = useState(false);
  const [sendingQuick, setSendingQuick] = useState(false);
  const [confirmQuickSendOpen, setConfirmQuickSendOpen] = useState(false);
  const [quickMissingSigImgCount, setQuickMissingSigImgCount] = useState(0);
  const [quickOutgoingWarnDialog, setQuickOutgoingWarnDialog] = useState<{
    warnings: OutgoingWarning[];
    replyToMismatch?: { replyTo: string; from: string };
    checkError?: string;
  } | null>(null);

  useEffect(() => {
    setQuickOutgoingWarnDialog(null);
    setQuickMissingSigImgCount(0);
    setQuickReplyFocused(false);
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
  const [followupReminder, setFollowupReminder] = useState<FollowupReminder | null>(null);
  const [followupMenuOpen, setFollowupMenuOpen] = useState(false);
  const [followupCustomOpen, setFollowupCustomOpen] = useState(false);
  const [followupBusy, setFollowupBusy] = useState(false);
  const followupMenuRef = useRef<HTMLDivElement | null>(null);

  const isSentMessage = useMemo(() => {
    if (!detail) return false;
    const rfcId = detail.header.rfc_message_id?.trim() ?? "";
    if (!rfcId) return false;
    const fld = folders.find((f) => f.id === detail.header.folder_id);
    if (fld?.role === "sent") return true;
    const fromLower = detail.header.from_addr.trim().toLowerCase();
    return Boolean(fromLower && accounts.some((a) => a.email.trim().toLowerCase() === fromLower));
  }, [detail, folders, accounts]);

  const refreshMessageFollowup = useCallback(() => {
    if (!detail || !isSentMessage || !detail.header.rfc_message_id) {
      setFollowupReminder(null);
      return;
    }
    const aid = detail.header.account_id;
    const rfcId = detail.header.rfc_message_id;
    void api
      .getMessageFollowup(aid, rfcId)
      .then((res) => {
        if (res && (res.status === "pending" || res.status === "due")) {
          setFollowupReminder(res);
        } else {
          setFollowupReminder(null);
        }
      })
      .catch(() => setFollowupReminder(null));
  }, [detail, isSentMessage]);

  useEffect(() => {
    refreshMessageFollowup();
    if (!isSentMessage) return;
    let cancelled = false;
    let unsub: (() => void) | undefined;
    void api
      .subscribeFollowupUpdated(() => {
        if (!cancelled) refreshMessageFollowup();
      })
      .then((fn) => {
        if (cancelled) fn();
        else unsub = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (unsub) unsub();
    };
  }, [refreshMessageFollowup, isSentMessage]);

  useEffect(() => {
    if (!followupMenuOpen) return;
    const onDocClick = (e: MouseEvent) => {
      if (followupMenuRef.current && !followupMenuRef.current.contains(e.target as Node | null)) {
        setFollowupMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setFollowupMenuOpen(false);
    };
    document.addEventListener("mousedown", onDocClick);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("keydown", onKey);
    };
  }, [followupMenuOpen]);

  const applyMessageFollowupAt = useCallback(
    async (remindAtTs: number) => {
      if (!detail || !detail.header.rfc_message_id) return;
      setFollowupBusy(true);
      try {
        const res = await api.setMessageFollowup({
          accountId: detail.header.account_id,
          messageId: detail.header.id,
          rfcMessageId: detail.header.rfc_message_id,
          subject: detail.header.subject,
          toAddrs: detail.header.to_addrs,
          sentAt: detail.header.date_ts || Math.floor(Date.now() / 1000),
          remindAt: remindAtTs,
        });
        if (res.status === "replied") {
          setFollowupReminder(null);
          toast.info(t("followup.alreadyRepliedToast"));
        } else {
          setFollowupReminder(res);
          toast.success(
            t("followup.setSuccessToast", {
              time: formatLocalDateTimeWithWeekday(res.remind_at, lang),
            }),
          );
        }
      } catch (err) {
        toast.error(String(err));
      } finally {
        setFollowupBusy(false);
      }
    },
    [detail, lang, t],
  );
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
    // When opening a thread on a non-latest message (e.g. search hit in an earlier reply),
    // smoothly scroll that matched message card into view.
    if (
      detail.thread.length > 1 &&
      detail.header.id !== detail.thread[detail.thread.length - 1].header.id
    ) {
      const targetId = detail.header.id;
      window.setTimeout(() => {
        const el = document.querySelector(`[data-thread-card-id="${CSS.escape(targetId)}"]`);
        if (el instanceof HTMLElement && typeof el.scrollIntoView === "function") {
          el.scrollIntoView({ behavior: "smooth", block: "nearest" });
        }
      }, 60);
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

  const junkFolderIds = useMemo(
    () => new Set(folders.filter((f) => f.role === "junk").map((f) => f.id)),
    [folders],
  );

  const evaluateHeaderRemote = useCallback(
    (header: { from_addr?: string; sender_auth?: string; folder_id?: string } | undefined) =>
      evaluateRemoteImagePolicy({
        header,
        policy: remoteImagePolicy,
        allowForMessage: allowRemoteForMsg,
        trustedSet,
        junkFolderIds,
      }),
    [remoteImagePolicy, allowRemoteForMsg, trustedSet, junkFolderIds],
  );

  useEffect(() => {
    setRemoteMenuOpen(false);
  }, [detail?.header.id, remoteImagePolicy, allowRemoteForMsg]);

  useEffect(() => {
    if (!remoteMenuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (remoteMenuWrapRef.current && !remoteMenuWrapRef.current.contains(e.target as Node)) {
        setRemoteMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setRemoteMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [remoteMenuOpen]);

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
  const visibleAttachments = useMemo(
    () => (detail ? filterVisibleAttachments(detail.attachments, detail.sanitized_html) : []),
    [detail],
  );
  const autoOpenedPreviewRef = useRef(false);
  useEffect(() => {
    if (autoOpenedPreviewRef.current) return;
    if (getPreviewQueryParam("openPreview") !== "1") return;
    if (!detail || visibleAttachments.length === 0) return;
    autoOpenedPreviewRef.current = true;
    const first = visibleAttachments[0];
    setPreviewTarget({
      messageId: detail.header.id,
      partIndex: first.part_index,
      filename: first.filename,
      tnefIndex: null,
    });
  }, [detail, visibleAttachments]);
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
      blockedTrackerUrls: [] as string[],
      blockedTrackerUrlSet: new Set<string>(),
      blockedTrackerCountById: {} as Record<string, number>,
      blockedSenders: [] as string[],
      blockedAuthFail: false,
      blockedJunk: false,
      trustedBlockedUnverifiable: false,
    };
    if (!detail) return empty;
    const sources: Array<{
      id: string;
      fromAddr: string;
      senderAuth: string;
      folderId: string;
      html: string;
    }> = isStackedConv
      ? effectiveThread
          .filter((t) => t.body_loaded && Boolean(t.sanitized_html))
          .map((t) => ({
            id: t.header.id,
            fromAddr: t.header.from_addr,
            senderAuth: t.header.sender_auth ?? "unverifiable",
            folderId: t.header.folder_id,
            html: t.sanitized_html as string,
          }))
      : detail.sanitized_html
        ? [
            {
              id: detail.header.id,
              fromAddr: detail.header.from_addr,
              senderAuth: detail.header.sender_auth ?? "unverifiable",
              folderId: detail.header.folder_id,
              html: detail.sanitized_html,
            },
          ]
        : [];

    // First pass: resolve same-URL dual-use across the message / thread so a URL used as a normal
    // image anywhere is never blocked as a tracker.
    const perSourceAnalyses = sources.map((srcItem) => ({
      srcItem,
      analysis: analyzeHtmlRemoteImages(srcItem.html, blockTrackingPixels),
    }));
    const globalNormalSet = new Set<string>();
    const globalTrackerCandidates = new Set<string>();
    for (const { analysis } of perSourceAnalyses) {
      for (const u of analysis.normalUrls) globalNormalSet.add(u);
      for (const u of analysis.trackerUrls) globalTrackerCandidates.add(u);
    }
    const blockedTrackerUrlSet = new Set<string>();
    if (blockTrackingPixels) {
      for (const u of globalTrackerCandidates) {
        if (!globalNormalSet.has(u)) {
          blockedTrackerUrlSet.add(u);
        }
      }
    }

    const allowedSet = new Set<string>();
    const blockedSet = new Set<string>();
    const blockedTrackerCountById: Record<string, number> = {};
    const blockedSenderMap = new Map<string, string>();
    let blockedAuthFail = false;
    let blockedJunk = false;
    let trustedBlockedUnverifiable = false;
    for (const { srcItem, analysis } of perSourceAnalyses) {
      const effDecision = evaluateHeaderRemote({
        from_addr: srcItem.fromAddr,
        sender_auth: srcItem.senderAuth,
        folder_id: srcItem.folderId,
      });
      let hasNormalRemoteInItem = false;
      let itemTrackerCount = 0;
      for (const u of analysis.allRemoteUrls) {
        if (blockedTrackerUrlSet.has(u)) {
          itemTrackerCount += 1;
          continue;
        }
        hasNormalRemoteInItem = true;
        if (effDecision.allowed) {
          allowedSet.add(u);
        } else {
          blockedSet.add(u);
        }
      }
      if (itemTrackerCount > 0) {
        blockedTrackerCountById[srcItem.id] = itemTrackerCount;
      }
      if (hasNormalRemoteInItem && !effDecision.allowed) {
        if (effDecision.reason === "sender_auth_fail") {
          blockedAuthFail = true;
        } else if (effDecision.reason === "junk_folder") {
          blockedJunk = true;
        } else if (effDecision.reason === "trusted_auth_unverifiable") {
          trustedBlockedUnverifiable = true;
        } else if (effDecision.reason === "untrusted_sender" && srcItem.fromAddr.trim()) {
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
      blockedTrackerUrls: Array.from(blockedTrackerUrlSet),
      blockedTrackerUrlSet,
      blockedTrackerCountById,
      blockedSenders: Array.from(blockedSenderMap.values()),
      blockedAuthFail,
      blockedJunk,
      trustedBlockedUnverifiable,
    };
  }, [detail, isStackedConv, effectiveThread, evaluateHeaderRemote, blockTrackingPixels]);

  const allowedUrlsKey = useMemo(
    () => [...remoteImageAnalysis.allowedUrls].sort().join("\n"),
    [remoteImageAnalysis.allowedUrls],
  );
  const shouldLoadRemote = allowedUrlsKey.length > 0;
  const shouldLoadSingleRemote = Boolean(
    detail && evaluateHeaderRemote(detail.header).allowed && shouldLoadRemote,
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
      {
        blockTrackingPixels,
        blockedTrackerUrls: remoteImageAnalysis.blockedTrackerUrlSet,
      },
    );
    return buildSandboxedSrcDoc(html, fontSize, effectiveDarkPaper, isPlainText ? false : collapseQuotes, highlightTerms, lang);
  }, [detail, isStackedConv, fontSize, effectiveDarkPaper, collapseQuotes, shouldLoadSingleRemote, loadingRemote, resolvedImages, blockTrackingPixels, remoteImageAnalysis.blockedTrackerUrlSet, highlightTerms, t, lang]);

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
          const body = doc.body;
          if (!body) return;
          // Measure intrinsic body content height (not documentElement.scrollHeight, which ratchets with viewport height).
          const rectH = Math.ceil(body.getBoundingClientRect().height);
          const h = Math.max(body.scrollHeight, rectH, 40);
          const next = `${Math.min(h + 4, 20000)}px`;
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
          evaluateHeaderRemote(item.header).allowed,
          resolvedImages,
          t("reading.blockedImageAlt"),
          "done",
          t("reading.loadingImageAlt"),
          t("reading.failedImageAlt"),
          {
            blockTrackingPixels,
            blockedTrackerUrls: remoteImageAnalysis.blockedTrackerUrlSet,
          },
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
  }, [detail, isStackedConv, effectiveThread, evaluateHeaderRemote, resolvedImages, t]);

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

  const handleQuickReplySubmit = async (
    bypassOutgoingWarn = false,
    bypassMissingSigImg = false,
  ) => {
    if (!detail || !quickReply.trim() || sendingQuick) return;
    const imapAcct =
      accounts.find((a) => a.id === detail.header.account_id && a.kind === "imap") ??
      accounts.find((a) => a.kind === "imap");
    const checkAcctId = imapAcct?.id ?? detail.header.account_id;
    if (!bypassMissingSigImg && signatures.length > 0) {
      const effSig = resolveEffectiveSignature(
        signatures,
        legacySignaturesByAccount,
        checkAcctId,
        "reply",
      );
      if (effSig && effSig.kind === "named") {
        const missing = countMissingSignatureImages(effSig.signature.html_body);
        if (missing > 0) {
          setQuickMissingSigImgCount(missing);
          return;
        }
      }
    }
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
    if (accounts.length === 0 && !isStandaloneTab) {
      return (
        <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
          <div className="rf-welcome-stage">
            <div className="rf-welcome-inner">
              <div className="rf-welcome-mark" aria-hidden="true">
                <BrandMark size={44} />
              </div>

              <div className="rf-welcome-copy">
                <h1 className="rf-welcome-title">{t("reading.welcomeTitle")}</h1>
                <p className="rf-welcome-subtitle">{t("reading.welcomeSubtitle")}</p>
              </div>

              <div className="rf-welcome-actions">
                {onOpenAddAccount && (
                  <button
                    type="button"
                    className="rf-btn-primary rf-btn-lg"
                    onClick={onOpenAddAccount}
                  >
                    <Server size={14} strokeWidth={1.8} />
                    <span>{t("list.addAccount")}</span>
                  </button>
                )}
                {onOpenImportArchive && (
                  <button
                    type="button"
                    className="rf-btn-secondary rf-btn-lg"
                    onClick={onOpenImportArchive}
                  >
                    <FolderInput size={14} strokeWidth={1.8} />
                    <span>{t("acct.importFromClientsBtn")}</span>
                  </button>
                )}
              </div>

              <div className="rf-welcome-specs">
                <div className="rf-welcome-spec">
                  <span className="rf-welcome-spec-k">{t("reading.welcomeSpecProtoKey")}</span>
                  <span className="rf-welcome-spec-v">{t("reading.welcomeSpecProtoVal")}</span>
                </div>
                <div className="rf-welcome-spec">
                  <span className="rf-welcome-spec-k">{t("reading.welcomeSpecStorageKey")}</span>
                  <span className="rf-welcome-spec-v">{t("reading.welcomeSpecStorageVal")}</span>
                </div>
                <div className="rf-welcome-spec">
                  <span className="rf-welcome-spec-k">{t("reading.welcomeSpecMcpKey")}</span>
                  <span className="rf-welcome-spec-v">{t("reading.welcomeSpecMcpVal")}</span>
                </div>
              </div>

              <div className="rf-welcome-shortcuts">
                <span className="rf-kbd-group">
                  <kbd className="rf-kbd">Ctrl+K</kbd>
                  <span>{t("reading.welcomeShortcutCmdk")}</span>
                </span>
                <span className="rf-kbd-group">
                  <kbd className="rf-kbd">Ctrl+,</kbd>
                  <span>{t("reading.welcomeShortcutSettings")}</span>
                </span>
              </div>
            </div>
          </div>
        </section>
      );
    }

    return (
      <section className="rf-reading-pane" aria-label={t("reading.paneAria")}>
        <div className="rf-empty-state rf-reading-idle">
          <div className="rf-reading-idle-mark" aria-hidden="true">
            <BrandMark size={28} />
          </div>
          <div className="rf-reading-idle-prompt">{t("reading.emptyPrompt")}</div>
          <div className="rf-reading-idle-shortcuts">
            <span className="rf-kbd-group">
              <kbd className="rf-kbd">Ctrl+K</kbd>
              <span>{t("reading.shortcutCmdk")}</span>
            </span>
            <span className="rf-kbd-group">
              <kbd className="rf-kbd">Ctrl+N</kbd>
              <span>{t("reading.shortcutCompose")}</span>
            </span>
            <span className="rf-kbd-group">
              <kbd className="rf-kbd">L</kbd>
              <span>{t("reading.shortcutLabel")}</span>
            </span>
            <span className="rf-kbd-group">
              <kbd className="rf-kbd">S</kbd>
              <span>{t("reading.shortcutStar")}</span>
            </span>
            <span className="rf-kbd-group">
              <kbd className="rf-kbd">Ctrl+W</kbd>
              <span>{t("reading.shortcutCloseTab")}</span>
            </span>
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
            className="rf-btn-ghost"
            aria-label={t("reading.replyAll")}
            title={t("reading.replyAll")}
            onClick={() => onReply("reply_all", detail)}
          >
            <ReplyAll size={13} strokeWidth={strokeW} />
            <span className="rf-toolbar-label">{t("reading.replyAll")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-ghost"
            aria-label={t("reading.forward")}
            title={t("reading.forward")}
            onClick={() => onReply("forward", detail)}
          >
            <Forward size={13} strokeWidth={strokeW} />
            <span className="rf-toolbar-label">{t("reading.forward")}</span>
          </button>
          <span className="rf-toolbar-sep" aria-hidden="true" />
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
              fill={detail.header.is_starred ? "#d97706" : "none"}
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
              className={`rf-btn-ghost${labelMenuOpen ? " active" : ""}`}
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
          {isSentMessage && (
            <div ref={followupMenuRef} className="rf-followup-picker-wrap">
              <button
                type="button"
                className={`rf-btn-ghost${followupReminder ? " active" : ""}`}
                disabled={followupBusy}
                aria-haspopup="menu"
                aria-expanded={followupMenuOpen}
                data-testid="reading-followup-trigger"
                onClick={(e) => {
                  e.stopPropagation();
                  setLabelMenuOpen(false);
                  setMoreMenuOpen(false);
                  setFollowupMenuOpen((v) => !v);
                }}
              >
                <Bell size={13} strokeWidth={strokeW} />
                <span className="rf-toolbar-label">{t("followup.readingBtn")}</span>
              </button>
              {followupMenuOpen && (
                <div
                  className="rf-popover-menu rf-followup-menu"
                  role="menu"
                  data-testid="reading-followup-menu"
                  onClick={(e) => e.stopPropagation()}
                >
                  {FOLLOWUP_PRESETS.map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      role="menuitem"
                      className="rf-popover-item"
                      onClick={() => {
                        setFollowupMenuOpen(false);
                        const remindAt = Math.floor(Date.now() / 1000) + p.delaySecs;
                        void applyMessageFollowupAt(remindAt);
                      }}
                    >
                      <span>{t(p.labelKey)}</span>
                    </button>
                  ))}
                  <div className="rf-popover-sep" />
                  <button
                    type="button"
                    role="menuitem"
                    className="rf-popover-item"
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
                  {followupReminder && (
                    <>
                      <div className="rf-popover-sep" />
                      <button
                        type="button"
                        role="menuitem"
                        className="rf-popover-item"
                        onClick={() => {
                          setFollowupMenuOpen(false);
                          void api.markFollowupDone(followupReminder.id).then(() => {
                            setFollowupReminder(null);
                            toast.success(t("followup.markedDoneToast"));
                          });
                        }}
                      >
                        <Check size={12} aria-hidden="true" />
                        <span>{t("followup.markDoneBtn")}</span>
                      </button>
                      <button
                        type="button"
                        role="menuitem"
                        className="rf-popover-item"
                        onClick={() => {
                          setFollowupMenuOpen(false);
                          void api.cancelFollowupReminder(followupReminder.id).then(() => {
                            setFollowupReminder(null);
                            toast.info(t("followup.cancelledToast"));
                          });
                        }}
                      >
                        <X size={12} aria-hidden="true" />
                        <span>{t("followup.cancelReminderBtn")}</span>
                      </button>
                    </>
                  )}
                </div>
              )}
            </div>
          )}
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
        <div className="rf-reading-measure">
        <div style={{ display: "flex", alignItems: "flex-start", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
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
              <span className="rf-thread-count-badge tabular" style={{ marginLeft: 8, verticalAlign: "middle" }}>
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

        {followupReminder && (
          <div
            className={`rf-followup-inline-bar${followupReminder.status === "due" ? " is-due" : ""}`}
            role="status"
            data-testid="reading-followup-banner"
          >
            <span className="rf-followup-inline-text tabular">
              <Bell size={13} strokeWidth={1.75} aria-hidden="true" />
              <span>
                {followupReminder.status === "due"
                  ? t("followup.readingBannerDue", {
                      time: formatLocalDateTimeWithWeekday(followupReminder.remind_at, lang),
                    })
                  : t("followup.readingBannerPending", {
                      time: formatLocalDateTimeWithWeekday(followupReminder.remind_at, lang),
                    })}
              </span>
            </span>
            <div className="rf-followup-inline-actions">
              <button
                type="button"
                className="rf-btn-ghost rf-queue-btn"
                disabled={followupBusy}
                onClick={() => setFollowupCustomOpen(true)}
              >
                {t("followup.readingChangeBtn")}
              </button>
              <button
                type="button"
                className="rf-btn-ghost rf-queue-btn"
                disabled={followupBusy}
                onClick={() => {
                  setFollowupBusy(true);
                  void api
                    .markFollowupDone(followupReminder.id)
                    .then(() => {
                      setFollowupReminder(null);
                      toast.success(t("followup.markedDoneToast"));
                    })
                    .finally(() => setFollowupBusy(false));
                }}
              >
                {t("followup.markDoneBtn")}
              </button>
              <button
                type="button"
                className="rf-btn-ghost rf-queue-btn"
                disabled={followupBusy}
                onClick={() => {
                  setFollowupBusy(true);
                  void api
                    .cancelFollowupReminder(followupReminder.id)
                    .then(() => {
                      setFollowupReminder(null);
                      toast.info(t("followup.cancelledToast"));
                    })
                    .finally(() => setFollowupBusy(false));
                }}
              >
                {t("followup.cancelReminderBtn")}
              </button>
            </div>
          </div>
        )}

        {!isStackedConv && (
          <div className="rf-reading-meta-row">
            <SenderAvatar
              name={detail.header.from_name}
              email={detail.header.from_addr}
              size="lg"
              className="rf-reading-avatar"
            />
            <div style={{ flex: 1, minWidth: 0 }}>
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
                blockedTrackerCount={
                  remoteImageAnalysis.blockedUrls.length > 0 && !allowRemoteForMsg
                    ? 0
                    : remoteImageAnalysis.blockedTrackerUrls.length
                }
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
            </div>
          </div>
        )}
        </div>
      </div>

      {!isStackedConv && visibleAttachments.length > 0 && (
        <div className="rf-reading-attach-bar" role="region" aria-label={t("reading.attachBarRegionAria")}>
          <div className="rf-reading-measure">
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
          </div>
        </div>
      )}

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
                  <span className="tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)" }}>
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

      {!isStackedConv && detail.calendar_invite && (
        <div className="rf-reading-meeting-wrap">
          <div className="rf-reading-measure">
            <MeetingInviteCard
              messageId={detail.header.id}
              senderDisplay={detail.header.from_name || detail.header.from_addr}
              inviteState={detail.calendar_invite}
              strokeW={strokeW}
              onSelectMessage={(mid) => onSelectMessage(mid)}
            />
          </div>
        </div>
      )}

      {detail.header.sync_state === "headers_only" && (
        <div role="status" className="rf-headers-only-banner">
          <div className="rf-reading-measure rf-headers-only-banner-inner">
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
              {effectiveHydrationError && (
                <button
                  type="button"
                  className={preferFullHydrateFallback ? "rf-btn-primary" : "rf-btn-secondary"}
                  disabled={isHydratingCurrent}
                  onClick={() => void triggerHydrate(detail.header.id, true)}
                >
                  <FileDown size={12} />
                  <span>{t("reading.loadFullMessageFallbackBtn")}</span>
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {detail.header.sync_state === "body_only" && unresolvedCidCount > 0 && (
        <div role="status" className="rf-inline-img-bar">
          <div className="rf-reading-measure rf-inline-img-bar-inner">
            <span className="rf-inline-img-bar-text">
              <ImageIcon size={13} strokeWidth={strokeW} aria-hidden="true" />
              <span>{t("reading.missingInlineBanner", { count: unresolvedCidCount })}</span>
            </span>
            <button
              type="button"
              className="rf-btn-secondary rf-inline-img-btn"
              disabled={isHydratingCurrent}
              onClick={() => void triggerHydrate(detail.header.id, true)}
            >
              {isHydratingCurrent ? <Loader2 size={12} className="spin" /> : <ImageIcon size={12} strokeWidth={strokeW} />}
              <span>
                {isHydratingCurrent
                  ? t("reading.hydratingBtn")
                  : t("reading.loadMissingInlineBtn")}
              </span>
            </button>
          </div>
        </div>
      )}

      {remoteImageAnalysis.blockedUrls.length > 0 && !allowRemoteForMsg && (() => {
        const canTrustSenders = remoteImageAnalysis.blockedSenders.length > 0;
        const canEnableAlwaysShow =
          remoteImagePolicy !== "always" &&
          Boolean(onSetRemoteImagePolicy) &&
          !remoteImageAnalysis.blockedAuthFail &&
          !remoteImageAnalysis.blockedJunk;
        const hasSecondaryActions = canTrustSenders || canEnableAlwaysShow;
        const handleTrustBlockedSenders = () => {
          setRemoteMenuOpen(false);
          if (remoteImageAnalysis.blockedSenders.length === 1) {
            void onTrustSender(remoteImageAnalysis.blockedSenders[0]);
          } else {
            for (const s of remoteImageAnalysis.blockedSenders) {
              void onTrustSender(s);
            }
          }
        };
        const handleEnableAlwaysShow = () => {
          setRemoteMenuOpen(false);
          onSetRemoteImagePolicy?.("always");
          toast.success(t("reading.alwaysShowRemoteEnabledToast"));
        };
        const trustLabel =
          remoteImageAnalysis.blockedSenders.length > 1
            ? t("reading.alwaysTrustAllSenders")
            : t("reading.alwaysTrustSender");
        const baseBannerText = remoteImageAnalysis.blockedAuthFail
          ? t("reading.blockedRemoteAuthFail", {
              count: remoteImageAnalysis.blockedUrls.length,
            })
          : remoteImageAnalysis.blockedJunk
            ? t("reading.blockedRemoteJunk", {
                count: remoteImageAnalysis.blockedUrls.length,
              })
            : remoteImageAnalysis.trustedBlockedUnverifiable
              ? t("reading.blockedRemoteAuthUnverifiable", {
                  count: remoteImageAnalysis.blockedUrls.length,
                })
              : t("reading.blockedRemoteBanner", {
                  count: remoteImageAnalysis.blockedUrls.length,
                });
        const bannerText =
          remoteImageAnalysis.blockedTrackerUrls.length > 0
            ? `${baseBannerText} · ${t("reading.blockedTrackersShort", {
                count: remoteImageAnalysis.blockedTrackerUrls.length,
              })}`
            : baseBannerText;
        return (
          <div className="rf-remote-img-bar" role="region" aria-label={t("reading.remoteImgBannerAria")}>
            <div className="rf-reading-measure rf-remote-img-bar-inner">
              <span
                className={`rf-remote-img-bar-text${remoteImageAnalysis.blockedAuthFail ? " is-danger" : ""}`}
              >
                <ShieldAlert size={13} strokeWidth={strokeW} style={{ flexShrink: 0 }} aria-hidden="true" />
                <span>{bannerText}</span>
              </span>
              <div className="rf-remote-img-actions">
                <button
                  type="button"
                  className="rf-btn-secondary rf-remote-img-btn"
                  onClick={() => setAllowRemoteForMsgId(detail.header.id)}
                >
                  {t("reading.showOnce")}
                </button>
                {hasSecondaryActions && (
                  <>
                    <div className="rf-remote-img-secondary-inline">
                      {canTrustSenders && (
                        <button
                          type="button"
                          className="rf-btn-ghost rf-remote-img-btn"
                          onClick={handleTrustBlockedSenders}
                        >
                          {trustLabel}
                        </button>
                      )}
                      {canEnableAlwaysShow && (
                        <button
                          type="button"
                          className="rf-btn-ghost rf-remote-img-btn"
                          onClick={handleEnableAlwaysShow}
                        >
                          {t("reading.alwaysShowRemoteBtn")}
                        </button>
                      )}
                    </div>
                    <div className="rf-remote-img-overflow-wrap" ref={remoteMenuWrapRef}>
                      <button
                        type="button"
                        className="rf-icon-btn"
                        style={{ width: 24, height: 24 }}
                        aria-label={t("reading.remoteImgMoreAria")}
                        title={t("reading.remoteImgMoreAria")}
                        aria-haspopup="menu"
                        aria-expanded={remoteMenuOpen}
                        onClick={() => setRemoteMenuOpen((v) => !v)}
                      >
                        <MoreHorizontal size={13} strokeWidth={strokeW} />
                      </button>
                      {remoteMenuOpen && (
                        <div className="rf-popover rf-remote-img-menu" role="menu">
                          {canTrustSenders && (
                            <button
                              type="button"
                              role="menuitem"
                              className="rf-menu-item"
                              onClick={handleTrustBlockedSenders}
                            >
                              {trustLabel}
                            </button>
                          )}
                          {canEnableAlwaysShow && (
                            <button
                              type="button"
                              role="menuitem"
                              className="rf-menu-item"
                              onClick={handleEnableAlwaysShow}
                            >
                              {t("reading.alwaysShowRemoteBtn")}
                            </button>
                          )}
                        </div>
                      )}
                    </div>
                  </>
                )}
              </div>
            </div>
          </div>
        );
      })()}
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
              isSearchMatch={
                item.header.id === detail.header.id &&
                Boolean(highlightQuery.trim())
              }
              fontSize={fontSize}
              darkPaper={effectiveDarkPaper}
              collapseQuotes={collapseQuotes}
              highlightTerms={highlightTerms}
              strokeW={strokeW}
              accounts={accounts}
              folders={folders}
              trustedSenders={trustedSenders}
              shouldLoadRemote={evaluateHeaderRemote(item.header).allowed}
              loadingRemote={loadingRemote}
              resolvedImages={resolvedImages}
              blockTrackingPixels={blockTrackingPixels}
              blockedTrackerUrls={remoteImageAnalysis.blockedTrackerUrlSet}
              blockedTrackerCount={
                remoteImageAnalysis.blockedUrls.length > 0 && !allowRemoteForMsg
                  ? 0
                  : (remoteImageAnalysis.blockedTrackerCountById[item.header.id] ?? 0)
              }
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
              onSelectMessage={(mid) => onSelectMessage(mid)}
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

      <div
        className={`rf-quick-reply${quickReplyFocused || quickReply.length > 0 ? " is-expanded" : ""}`}
        onBlur={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null) && quickReply.trim().length === 0) {
            setQuickReplyFocused(false);
          }
        }}
      >
        <div className="rf-quick-reply-inner">
        <div className="rf-quick-reply-field">
          <Reply size={13} strokeWidth={strokeW} className="rf-quick-reply-icon" aria-hidden="true" />
          <input
            value={quickReply}
            onFocus={() => setQuickReplyFocused(true)}
            onChange={(e) => {
              quickEditedRef.current = true;
              setQuickReply(e.target.value);
            }}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === "Escape" && quickReply.trim().length === 0) {
                setQuickReplyFocused(false);
                e.currentTarget.blur();
                return;
              }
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
        </div>
        {(quickReplyFocused || quickReply.length > 0) && (
          <div className="rf-quick-reply-actions">
            {onPopOutQuickReply && (
              <button
                type="button"
                className="rf-btn-ghost"
                title={t("reading.popOutTip")}
                onClick={() => {
                  const draftText = quickReply;
                  hadQuickDraftRef.current = false;
                  quickEditedRef.current = false;
                  setQuickReply("");
                  setQuickReplyFocused(false);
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
        )}
        </div>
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
        open={quickMissingSigImgCount > 0}
        title={t("compose.missingSigImgTitle")}
        description={t("reading.quickMissingSigImgDesc", { count: quickMissingSigImgCount })}
        cancelLabel={t("compose.missingSigImgGoBack")}
        secondaryLabel={onOpenSignaturesSettings ? t("reading.openSignaturesBtn") : undefined}
        confirmLabel={t("compose.missingSigImgSendAnyway")}
        initialFocus="cancel"
        onCancel={() => setQuickMissingSigImgCount(0)}
        onSecondary={
          onOpenSignaturesSettings
            ? () => {
                setQuickMissingSigImgCount(0);
                onOpenSignaturesSettings();
              }
            : undefined
        }
        onConfirm={() => {
          setQuickMissingSigImgCount(0);
          void handleQuickReplySubmit(false, true);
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
          void handleQuickReplySubmit(true, true);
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
      <ScheduleTimeModal
        open={followupCustomOpen}
        mode="followup"
        initialTimestampSec={followupReminder?.remind_at ?? null}
        busy={followupBusy}
        onCancel={() => setFollowupCustomOpen(false)}
        onConfirm={(ts) => {
          setFollowupCustomOpen(false);
          void applyMessageFollowupAt(ts);
        }}
      />
    </section>
  );
}

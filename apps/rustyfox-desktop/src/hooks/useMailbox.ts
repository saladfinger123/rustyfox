import { createElement, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { localizeFolderName, translate, type I18nKey } from "../i18n";
import { UndoCountdownRing } from "../motion/microInteractions";
import type {
  Account,
  AccountConnectionStatus,
  AccountSyncPolicy,
  BulkQueryAction,
  Draft,
  Folder,
  FolderSyncDivergence,
  ImportProgress,
  Label,
  LabelWithCounts,
  MailSortBy,
  MessageHeader,
  RenderedMessage,
  ResolvedLanguage,
  SavedSearch,
  SearchFilterDraft,
  SearchLocalCoverage,
  SearchMatchContext,
  SearchScope,
  SearchWarning,
  ShellStatus,
  Signature,
  SyncProgressEvent,
  SyncSummary,
  ThreadSummary,
  UpdateProgressEvent,
} from "../types";
import type { LastSyncDoneState } from "../components/StatusBar";
import type { ListExitKind, ListMotionIntent } from "../motion/useListMotion";
import type { ListItemEntry, ListSelectionState } from "./listSelection";
import { UNDO_TOAST_DURATION_MS, UndoStack, type UndoEntry } from "./undoStack";
import { PAGE_SIZE, buildReplySubject, getPreviewQueryParam } from "../utils/mail";
import { applyFolderIdRedirectsToLocalStorage, remapFolderId } from "../utils/folderRedirects";
import { EMPTY_SEARCH_FILTER_DRAFT } from "../utils/searchUi";
import {
  buildQuickReplyWithSignature,
  resolveEffectiveSignature,
} from "../utils/signatures";

export function mergeHeadMessages(prev: MessageHeader[], incoming: MessageHeader[]): MessageHeader[] {
  if (prev.length === 0) return incoming;
  const incomingIds = new Set(incoming.map((m) => m.id));
  return [...incoming, ...prev.filter((m) => !incomingIds.has(m.id))];
}

export function mergeHeadThreads(prev: ThreadSummary[], incoming: ThreadSummary[]): ThreadSummary[] {
  if (prev.length === 0) return incoming;
  const incomingIds = new Set(incoming.map((t) => t.thread_id));
  return [...incoming, ...prev.filter((t) => !incomingIds.has(t.thread_id))];
}

interface UseMailboxOptions {
  activeMessageTabId: string | null;
  conversationMode: boolean;
  mailSort: MailSortBy;
  lang?: ResolvedLanguage;
  onMessagesRemoved?: (ids: string[]) => void;
  onDraftDeleted?: (draftId: string) => void;
  onFolderRedirects?: (map: Record<string, string>) => void;
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function useMailbox({
  activeMessageTabId,
  conversationMode,
  mailSort,
  lang = "zh-CN",
  onMessagesRemoved,
  onDraftDeleted,
  onFolderRedirects,
}: UseMailboxOptions) {
  const onMessagesRemovedRef = useRef(onMessagesRemoved);
  onMessagesRemovedRef.current = onMessagesRemoved;
  const onDraftDeletedRef = useRef(onDraftDeleted);
  onDraftDeletedRef.current = onDraftDeleted;
  const onFolderRedirectsRef = useRef(onFolderRedirects);
  onFolderRedirectsRef.current = onFolderRedirects;
  const langRef = useRef<ResolvedLanguage>(lang);
  langRef.current = lang;
  const t = useCallback(
    (key: I18nKey, vars?: Record<string, string | number>) => translate(langRef.current, key, vars),
    [],
  );
  const [status, setStatus] = useState<ShellStatus | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [foldersByAccount, setFoldersByAccount] = useState<Record<string, Folder[]>>({});
  const [divergencesByFolder, setDivergencesByFolder] = useState<Record<string, FolderSyncDivergence>>({});
  const [labels, setLabels] = useState<LabelWithCounts[]>([]);
  const [activeAccountId, setActiveAccountId] = useState<string | null>(null);
  const [activeFolderId, setActiveFolderId] = useState<string | null>(null);
  const [specialView, setSpecialView] = useState<string | null>(() => getPreviewQueryParam("view"));

  const [searchInput, setSearchInputState] = useState(() => getPreviewQueryParam("q") ?? "");
  const [debouncedQuery, setDebouncedQuery] = useState(() => getPreviewQueryParam("q") ?? "");
  const [searchScopePref, setSearchScopePref] = useState<SearchScope | null>(null);
  const [searchComposing, setSearchComposing] = useState(false);
  const [searchCommitted, setSearchCommitted] = useState(() => Boolean(getPreviewQueryParam("q")));
  const [searchWarnings, setSearchWarnings] = useState<SearchWarning[]>([]);
  const [matchContexts, setMatchContexts] = useState<Record<string, SearchMatchContext>>({});
  const [threadMatchContexts, setThreadMatchContexts] = useState<Record<string, SearchMatchContext>>({});
  const [localCoverage, setLocalCoverage] = useState<SearchLocalCoverage | null>(null);
  const [parsedSearchDraft, setParsedSearchDraft] = useState<SearchFilterDraft>(EMPTY_SEARCH_FILTER_DRAFT);
  const [savedSearches, setSavedSearches] = useState<SavedSearch[]>([]);
  const parseDraftSeqRef = useRef(0);

  const [messages, setMessages] = useState<MessageHeader[]>([]);
  const [threads, setThreads] = useState<ThreadSummary[]>([]);
  const [totalMessages, setTotalMessages] = useState(0);
  const [hasMoreMessages, setHasMoreMessages] = useState(false);
  const [loadingMessages, setLoadingMessages] = useState(false);
  const [messagesError, setMessagesError] = useState<string | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [loadMoreFailed, setLoadMoreFailed] = useState(false);

  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [labelsByMsg, setLabelsByMsg] = useState<Record<string, Label[]>>({});
  const [trustedSenders, setTrustedSenders] = useState<string[]>([]);
  const [signaturesByAccount, setSignaturesByAccount] = useState<Record<string, string>>({});
  const [signatures, setSignatures] = useState<Signature[]>([]);

  const [selectedId, setSelectedId] = useState<string | null>(() => getPreviewQueryParam("select"));
  const selectedIdRef = useRef<string | null>(null);
  selectedIdRef.current = selectedId;
  const [checkedIds, setCheckedIdsState] = useState<Set<string>>(new Set());
  const [anchorId, setAnchorId] = useState<string | null>(null);
  const [allMatchingSelected, setAllMatchingSelected] = useState(false);

  const setCheckedIds = useCallback(
    (next: Set<string> | ((prev: Set<string>) => Set<string>)) => {
      setCheckedIdsState((prev) => {
        const resolved = typeof next === "function" ? next(prev) : next;
        if (resolved.size === 0) {
          setAllMatchingSelected(false);
        }
        return resolved;
      });
    },
    [],
  );

  const clearSelection = useCallback(() => {
    setCheckedIdsState(new Set());
    setAllMatchingSelected(false);
  }, []);
  const [detail, setDetail] = useState<RenderedMessage | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [detailReloadSeq, setDetailReloadSeq] = useState(0);
  const [hydratingId, setHydratingId] = useState<string | null>(null);
  const [hydrationErrors, setHydrationErrors] = useState<Record<string, string>>({});
  const [tabDetails, setTabDetails] = useState<Record<string, RenderedMessage>>({});
  const [syncPolicies, setSyncPolicies] = useState<Record<string, AccountSyncPolicy>>({});
  const [accountStatuses, setAccountStatuses] = useState<Record<string, AccountConnectionStatus>>({});
  const [draftCountsByAccount, setDraftCountsByAccount] = useState<Record<string, number>>({});
  const [syncingAccounts, setSyncingAccounts] = useState<Record<string, boolean>>({});
  const syncCountRef = useRef<Record<string, number>>({});
  const [syncProgressByAccount, setSyncProgressByAccount] = useState<Record<string, SyncProgressEvent>>({});
  const [lastSyncDone, setLastSyncDone] = useState<LastSyncDoneState | null>(null);
  const [importProgress, setImportProgress] = useState<ImportProgress | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgressEvent | null>(null);
  const syncDoneTimerRef = useRef<number | null>(null);
  const importDoneTimerRef = useRef<number | null>(null);
  const pinnedUnreadMsgRef = useRef<{ msg: MessageHeader; index: number } | null>(null);
  const pinnedUnreadThrRef = useRef<{ thr: ThreadSummary; index: number } | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [listMotionIntent, setListMotionIntent] = useState<ListMotionIntent | null>(null);
  const motionIntentSeqRef = useRef(0);
  const pendingMotionIntentRef = useRef<ListMotionIntent | null>(null);

  const makeMotionIntent = useCallback(
    (
      payload:
        | { kind: ListExitKind; ids: string[]; repeat?: boolean }
        | { kind: "undo_restore"; ids: string[]; sourceKind: ListExitKind }
        | { kind: "new_arrival"; ids: string[] },
    ): ListMotionIntent => {
      const seq = ++motionIntentSeqRef.current;
      return { ...payload, seq } as ListMotionIntent;
    },
    [],
  );

  const shellReqSeqRef = useRef(0);
  const messagesReqSeqRef = useRef(0);
  const bgRefreshSeqRef = useRef(0);
  const detailReqSeqRef = useRef(0);
  const tabDetailSeqRef = useRef<Record<string, number>>({});
  const loadingMoreRef = useRef(false);
  const syncingRef = useRef(false);
  const undoStackRef = useRef(new UndoStack());
  const undoSeqRef = useRef(0);
  const undoRunningRef = useRef(false);
  const pendingSelectIdRef = useRef<string | null>(null);
  const searchInputRefVal = useRef("");
  searchInputRefVal.current = searchInput;
  const messagesRef = useRef<MessageHeader[]>([]);
  messagesRef.current = messages;
  const threadsRef = useRef<ThreadSummary[]>([]);
  threadsRef.current = threads;

  // 200ms debounced search query; clearing input triggers immediate reset.
  // Hold debounce while Chinese IME composition is active so halfway pinyin never flashes results/warnings.
  useEffect(() => {
    if (searchComposing) return;
    if (searchInput === "") {
      setDebouncedQuery("");
      setSearchScopePref(null);
      setSearchCommitted(false);
      setSearchWarnings([]);
      setMatchContexts({});
      setThreadMatchContexts({});
      setLocalCoverage(null);
      setParsedSearchDraft(EMPTY_SEARCH_FILTER_DRAFT);
      return;
    }
    const timer = window.setTimeout(() => {
      setDebouncedQuery(searchInput);
    }, 200);
    return () => window.clearTimeout(timer);
  }, [searchInput, searchComposing]);

  // Keep backend-parsed SearchFilterDraft synchronized with debouncedQuery as single source of truth.
  useEffect(() => {
    if (!debouncedQuery.trim()) {
      setParsedSearchDraft(EMPTY_SEARCH_FILTER_DRAFT);
      return;
    }
    const seq = ++parseDraftSeqRef.current;
    void api
      .parseSearchQuery(debouncedQuery)
      .then((res) => {
        if (parseDraftSeqRef.current !== seq) return;
        setParsedSearchDraft(res.draft);
      })
      .catch(() => {
        // ignore transient parse errors
      });
  }, [debouncedQuery]);

  const setSearchInput = useCallback((value: string) => {
    searchInputRefVal.current = value;
    setSearchCommitted(false);
    setSearchInputState(value);
  }, []);

  const commitSearchNow = useCallback((overrideValue?: string) => {
    const val = overrideValue ?? searchInputRefVal.current;
    searchInputRefVal.current = val;
    setSearchInputState(val);
    setDebouncedQuery(val);
    setSearchCommitted(Boolean(val.trim()));
  }, []);

  const applyFilterDraft = useCallback(async (nextDraft: SearchFilterDraft) => {
    try {
      const formatted = await api.formatSearchQuery(nextDraft);
      searchInputRefVal.current = formatted;
      setParsedSearchDraft(nextDraft);
      setSearchInputState(formatted);
      setDebouncedQuery(formatted);
      setSearchCommitted(Boolean(formatted.trim()));
    } catch {
      // ignore
    }
  }, []);

  const toggleOperatorChip = useCallback(
    (chip: string) => {
      const prev = searchInputRefVal.current;
      void api
        .parseSearchQuery(prev)
        .then(async (res) => {
          const d: SearchFilterDraft = { ...res.draft };
          if (chip === "is:unread") {
            d.is_unread = d.is_unread === true ? null : true;
          } else if (chip === "has:attachment") {
            d.has_attachment = d.has_attachment === true ? null : true;
          } else if (chip === "is:starred") {
            d.is_starred = d.is_starred === true ? null : true;
          } else {
            const chipRe = new RegExp(`(?:^|\\s)${escapeRegExp(chip)}(?=\\s|$)`, "g");
            const hasChip = chipRe.test(prev);
            const next = hasChip
              ? prev.replace(chipRe, " ").replace(/\s+/g, " ").trim()
              : prev.trim()
                ? `${prev.trim()} ${chip}`
                : chip;
            searchInputRefVal.current = next;
            setSearchInputState(next);
            setDebouncedQuery(next);
            return;
          }
          const next = await api.formatSearchQuery(d);
          searchInputRefVal.current = next;
          setParsedSearchDraft(d);
          setSearchInputState(next);
          setDebouncedQuery(next);
          setSearchCommitted(Boolean(next.trim()));
        })
        .catch(() => {
          const chipRe = new RegExp(`(?:^|\\s)${escapeRegExp(chip)}(?=\\s|$)`, "g");
          const hasChip = chipRe.test(prev);
          const next = hasChip
            ? prev.replace(chipRe, " ").replace(/\s+/g, " ").trim()
            : prev.trim()
              ? `${prev.trim()} ${chip}`
              : chip;
          searchInputRefVal.current = next;
          setSearchInputState(next);
          setDebouncedQuery(next);
        });
    },
    [],
  );

  const refreshSavedSearches = useCallback(async () => {
    try {
      const list = await api.listSavedSearches();
      setSavedSearches(list);
    } catch {
      // ignore transient errors
    }
  }, []);

  const handleSaveSearchPreset = useCallback(
    async (params: {
      id?: string | null;
      name: string;
      query: string;
      accountId: string | null;
      folderId: string | null;
    }): Promise<SavedSearch | null> => {
      try {
        const saved = await api.saveSearchPreset(params);
        await refreshSavedSearches();
        toast.success(t("search.savedToast", { name: saved.name }));
        return saved;
      } catch (err) {
        toast.error(String(err));
        return null;
      }
    },
    [refreshSavedSearches, t],
  );

  const handleRenameSearchPreset = useCallback(
    async (id: string, name: string) => {
      try {
        const renamed = await api.renameSavedSearch(id, name);
        await refreshSavedSearches();
        if (renamed) {
          toast.success(t("search.renamedToast", { name: renamed.name }));
        }
      } catch (err) {
        toast.error(String(err));
      }
    },
    [refreshSavedSearches, t],
  );

  const handleDeleteSearchPreset = useCallback(
    async (id: string) => {
      const target = savedSearches.find((s) => s.id === id);
      try {
        const ok = await api.deleteSavedSearch(id);
        await refreshSavedSearches();
        if (ok && target) {
          toast.success(t("search.deletedToast", { name: target.name }));
        }
      } catch (err) {
        toast.error(String(err));
      }
    },
    [savedSearches, refreshSavedSearches, t],
  );

  const applySearchFromPanel = useCallback(
    (payload: { query: string; scope: SearchScope; accountId: string | null; folderId: string | null }) => {
      if (payload.scope === "folder" && payload.accountId && payload.folderId) {
        setSpecialView(null);
        setActiveAccountId(payload.accountId);
        setActiveFolderId(payload.folderId);
        setSearchScopePref("folder");
      } else if (payload.scope === "account" && payload.accountId) {
        setSpecialView(null);
        setActiveAccountId(payload.accountId);
        setSearchScopePref("account");
      } else {
        setSearchScopePref("all");
      }
      searchInputRefVal.current = payload.query;
      setSearchInputState(payload.query);
      setDebouncedQuery(payload.query);
      setSearchCommitted(Boolean(payload.query.trim()));
    },
    [],
  );

  const activeAccountIdRef = useRef(activeAccountId);
  activeAccountIdRef.current = activeAccountId;
  const activeFolderIdRef = useRef(activeFolderId);
  activeFolderIdRef.current = activeFolderId;
  const specialViewRef = useRef(specialView);
  specialViewRef.current = specialView;

  const syncFolderRedirects = useCallback(async () => {
    try {
      const redirects = await api.listFolderIdRedirects();
      if (!redirects || redirects.length === 0) return;
      const { map } = applyFolderIdRedirectsToLocalStorage(redirects);
      if (Object.keys(map).length === 0) return;
      onFolderRedirectsRef.current?.(map);
      setActiveFolderId((cur) => (cur ? remapFolderId(cur, map) : cur));
    } catch {
      // Ignore transient lookup errors
    }
  }, []);

  const refreshShellAndAccounts = useCallback(async () => {
    const seq = ++shellReqSeqRef.current;
    try {
      const [st, accts, lbls, trusted, sigs, namedSigs, allDrafts, statuses, savedList, divList] = await Promise.all([
        api.getShellStatus(),
        api.listAccounts(),
        api.listLabels(),
        api.listTrustedRemoteSenders(),
        api.listAccountSignatures(),
        api.listSignatures(),
        api.listDrafts(null).catch(() => null),
        api.listAccountStatuses().catch(() => null),
        api.listSavedSearches().catch(() => null),
        api.listFolderSyncDivergences(null).catch(() => null),
      ]);
      await syncFolderRedirects();
      const folderPairs = await Promise.all(
        accts.map(async (a) => [a.id, await api.listFolders(a.id)] as const),
      );
      const policyPairs = await Promise.all(
        accts
          .filter((a) => a.kind === "imap")
          .map(async (a) => {
            try {
              return [a.id, await api.getAccountSyncPolicy(a.id)] as const;
            } catch {
              return null;
            }
          }),
      );
      if (shellReqSeqRef.current !== seq) return;

      const map: Record<string, Folder[]> = {};
      for (const [id, list] of folderPairs) {
        map[id] = list;
      }
      const policyMap: Record<string, AccountSyncPolicy> = {};
      for (const pair of policyPairs) {
        if (pair) policyMap[pair[0]] = pair[1];
      }
      const liveAcctIds = new Set(accts.map((a) => a.id));
      setStatus(st);
      setAccounts(accts);
      setLabels(lbls);
      setTrustedSenders(trusted);
      setSignaturesByAccount(sigs);
      setSignatures(namedSigs);
      setFoldersByAccount(map);
      if (divList !== null) {
        const divMap: Record<string, FolderSyncDivergence> = {};
        for (const d of divList) {
          divMap[d.folder_id] = d;
        }
        setDivergencesByFolder(divMap);
      }
      setSyncPolicies(policyMap);
      if (savedList !== null) {
        setSavedSearches(savedList);
      }
      if (allDrafts !== null) {
        const draftCounts: Record<string, number> = {};
        for (const d of allDrafts) {
          draftCounts[d.account_id] = (draftCounts[d.account_id] ?? 0) + 1;
        }
        setDraftCountsByAccount(draftCounts);
      }
      if (statuses !== null) {
        const statusMap: Record<string, AccountConnectionStatus> = {};
        for (const s of statuses) {
          if (liveAcctIds.has(s.account_id)) statusMap[s.account_id] = s;
        }
        setAccountStatuses((prev) => {
          const next: Record<string, AccountConnectionStatus> = {};
          for (const [aid, entry] of Object.entries(prev)) {
            if (liveAcctIds.has(aid)) next[aid] = entry;
          }
          return { ...next, ...statusMap };
        });
      }

      const curAcctId = activeAccountIdRef.current;
      const curFolderId = activeFolderIdRef.current;
      const acctExists = curAcctId ? accts.some((a) => a.id === curAcctId) : false;
      if (accts.length === 0) {
        if (curAcctId !== null) setActiveAccountId(null);
        if (curFolderId !== null) setActiveFolderId(null);
        if (!specialViewRef.current) setSpecialView("unified_inbox");
      } else if ((!curAcctId && !specialViewRef.current) || (curAcctId && !acctExists)) {
        const firstAcct = accts[0];
        setActiveAccountId(firstAcct.id);
        const wantSent = getPreviewQueryParam("sentFollowup") === "1";
        const initialFolder = wantSent
          ? (map[firstAcct.id]?.find((f) => f.role === "sent") ??
            map[firstAcct.id]?.find((f) => f.role === "inbox") ??
            map[firstAcct.id]?.[0] ??
            null)
          : (map[firstAcct.id]?.find((f) => f.role === "inbox") ?? map[firstAcct.id]?.[0] ?? null);
        setActiveFolderId(initialFolder?.id ?? null);
        if (wantSent && !selectedIdRef.current) {
          setSelectedId("demo_m_sent_1");
        }
      } else if (!curAcctId && accts.length > 0) {
        const firstAcct = accts[0];
        setActiveAccountId(firstAcct.id);
      } else if (curAcctId && curFolderId) {
        const acctFolders = map[curAcctId] ?? [];
        if (!acctFolders.some((f) => f.id === curFolderId)) {
          const inbox = acctFolders.find((f) => f.role === "inbox") ?? acctFolders[0] ?? null;
          setActiveFolderId(inbox?.id ?? null);
        }
      }
    } catch (err) {
      if (shellReqSeqRef.current === seq) {
        toast.error(t("mailbox.loadShellFailed", { err: String(err) }));
      }
    }
  }, [t]);

  const refreshAccountFolders = useCallback(async (accountId: string) => {
    const seq = ++shellReqSeqRef.current;
    try {
      const [list, lbls] = await Promise.all([api.listFolders(accountId), api.listLabels()]);
      if (shellReqSeqRef.current !== seq) return;
      setFoldersByAccount((prev) => ({ ...prev, [accountId]: list }));
      setLabels(lbls);
    } catch (err) {
      if (shellReqSeqRef.current === seq) {
        toast.error(t("mailbox.refreshFoldersFailed", { err: String(err) }));
      }
    }
  }, [t]);

  const refreshFoldersAndLabelsOnly = useCallback(async () => {
    const seq = ++shellReqSeqRef.current;
    try {
      const [accts, lbls, allDrafts, divList] = await Promise.all([
        api.listAccounts(),
        api.listLabels(),
        api.listDrafts(null).catch(() => null),
        api.listFolderSyncDivergences(null).catch(() => null),
      ]);
      const folderPairs = await Promise.all(
        accts.map(async (a) => [a.id, await api.listFolders(a.id)] as const),
      );
      if (shellReqSeqRef.current !== seq) return;
      const map: Record<string, Folder[]> = {};
      for (const [id, list] of folderPairs) {
        map[id] = list;
      }
      setAccounts(accts);
      setLabels(lbls);
      setFoldersByAccount(map);
      if (divList !== null) {
        const divMap: Record<string, FolderSyncDivergence> = {};
        for (const d of divList) {
          divMap[d.folder_id] = d;
        }
        setDivergencesByFolder(divMap);
      }
      if (allDrafts !== null) {
        const draftCounts: Record<string, number> = {};
        for (const d of allDrafts) {
          draftCounts[d.account_id] = (draftCounts[d.account_id] ?? 0) + 1;
        }
        setDraftCountsByAccount(draftCounts);
      }
    } catch {
      // ignore transient background refresh errors
    }
  }, []);

  useEffect(() => {
    void refreshShellAndAccounts();
  }, [refreshShellAndAccounts]);

  const allFolders = useMemo(() => Object.values(foldersByAccount).flat(), [foldersByAccount]);
  const activeFolder = useMemo(
    () => allFolders.find((f) => f.id === activeFolderId) ?? null,
    [allFolders, activeFolderId],
  );
  const isSearching = debouncedQuery.trim().length > 0;
  const searchScope: SearchScope = useMemo(() => {
    if (searchScopePref === "folder") {
      if (activeFolderId) return "folder";
      return activeAccountId ? "account" : "all";
    }
    if (searchScopePref === "account") {
      return activeAccountId ? "account" : "all";
    }
    if (searchScopePref === "all") return "all";
    // Auto default: current folder when browsing a folder, otherwise all mail
    if (!specialView && activeFolderId) return "folder";
    return "all";
  }, [searchScopePref, activeFolderId, activeAccountId, specialView]);

  const effectiveQueryAccountId = useMemo(() => {
    if (!isSearching) return activeAccountId;
    return searchScope === "all" ? null : activeAccountId;
  }, [isSearching, searchScope, activeAccountId]);

  const effectiveQueryFolderId = useMemo(() => {
    if (!isSearching) return activeFolderId;
    return searchScope === "folder" ? activeFolderId : null;
  }, [isSearching, searchScope, activeFolderId]);

  const effectiveQuerySpecialView = useMemo(() => {
    if (!isSearching) return specialView;
    if (searchScopePref === "all") return "all";
    if (searchScopePref === "folder" || searchScopePref === "account") return null;
    // Auto scope preserves active special views (unified_inbox, unread, starred, label:*, today).
    return specialView ?? (searchScope === "all" ? "all" : null);
  }, [isSearching, searchScopePref, searchScope, specialView]);

  const isDraftsView = !specialView && !isSearching && activeFolder?.role === "drafts";
  const viewKey = `${effectiveQueryAccountId ?? ""}|${effectiveQueryFolderId ?? ""}|${effectiveQuerySpecialView ?? ""}|${debouncedQuery}|${isSearching ? searchScope : ""}|${conversationMode ? "1" : "0"}|${mailSort}|${isDraftsView ? "1" : "0"}`;
  const [loadedViewKey, setLoadedViewKey] = useState(viewKey);
  const loadedViewKeyRef = useRef(loadedViewKey);
  loadedViewKeyRef.current = loadedViewKey;

  useEffect(() => {
    setCheckedIdsState(new Set());
    setAnchorId(null);
    setAllMatchingSelected(false);
  }, [
    effectiveQueryAccountId,
    effectiveQueryFolderId,
    effectiveQuerySpecialView,
    debouncedQuery,
    conversationMode,
    mailSort,
    isDraftsView,
  ]);

  const listItems: ListItemEntry[] = useMemo(() => {
    if (isDraftsView) {
      return messages.map((m) => ({ key: m.id, ids: [m.id] }));
    }
    if (conversationMode) {
      return threads.map((thr) => {
        const matchedId = threadMatchContexts[thr.thread_id]?.matched_message_id;
        const key =
          matchedId && thr.message_ids.includes(matchedId)
            ? matchedId
            : thr.latest_message.id;
        return {
          key,
          ids: thr.message_ids.length > 0 ? thr.message_ids : [thr.latest_message.id],
        };
      });
    }
    return messages.map((m) => ({ key: m.id, ids: [m.id] }));
  }, [isDraftsView, conversationMode, threads, messages, threadMatchContexts]);

  const selectionState: ListSelectionState = useMemo(
    () => ({
      activeId: selectedId,
      selectedIds: checkedIds,
      anchorId,
      allMatchingSelected,
    }),
    [selectedId, checkedIds, anchorId, allMatchingSelected],
  );

  const applySelectionState = useCallback((next: ListSelectionState) => {
    setSelectedId(next.activeId);
    selectedIdRef.current = next.activeId;
    setCheckedIdsState(next.selectedIds);
    setAnchorId(next.anchorId);
    setAllMatchingSelected(next.allMatchingSelected);
  }, []);

  // Keep only the currently selected read row alive inside the Unread view;
  // once selection moves away or view changes, prune stale read rows immediately.
  useEffect(() => {
    if (specialView !== "unread") {
      pinnedUnreadMsgRef.current = null;
      pinnedUnreadThrRef.current = null;
      return;
    }
    const curSelected = selectedId;
    if (pinnedUnreadMsgRef.current && pinnedUnreadMsgRef.current.msg.id !== curSelected) {
      const staleId = pinnedUnreadMsgRef.current.msg.id;
      pinnedUnreadMsgRef.current = null;
      const hadReadStale = messagesRef.current.some((m) => m.id === staleId && m.is_read);
      if (hadReadStale) {
        setMessages((prev) => prev.filter((m) => !(m.id === staleId && m.is_read)));
        setTotalMessages((prev) => Math.max(0, prev - 1));
      }
    }
    if (pinnedUnreadThrRef.current && !pinnedUnreadThrRef.current.thr.message_ids.includes(curSelected ?? "")) {
      const staleThrId = pinnedUnreadThrRef.current.thr.thread_id;
      pinnedUnreadThrRef.current = null;
      setThreads((prev) => prev.filter((t) => !(t.thread_id === staleThrId && t.unread_count === 0)));
    }
  }, [selectedId, specialView]);

  const refreshMessages = useCallback(
    async (options?: { background?: boolean; explicit?: boolean }) => {
      const background = Boolean(options?.background);
      if (options?.explicit) {
        pinnedUnreadMsgRef.current = null;
        pinnedUnreadThrRef.current = null;
      }
      const fgSeq = background ? messagesReqSeqRef.current : ++messagesReqSeqRef.current;
      const bgSeq = background ? ++bgRefreshSeqRef.current : bgRefreshSeqRef.current;
      if (!background) {
        if (loadedViewKeyRef.current !== viewKey) {
          // Clear previous view's rows immediately on view switch so failed loads show error UI, never stale rows.
          setMessages([]);
          setThreads([]);
          setDrafts([]);
          setTotalMessages(0);
          setHasMoreMessages(false);
        }
        setLoadingMessages(true);
        setMessagesError(null);
        setLoadMoreFailed(false);
      }
      try {
        if (isDraftsView) {
          const [drfs, remotePage] = await Promise.all([
            api.listDrafts(activeAccountId),
            activeFolderId
              ? api.searchMessages({
                  query: "",
                  accountId: activeAccountId,
                  folderId: activeFolderId,
                  specialView: null,
                  sortBy: mailSort,
                  groupByThread: false,
                  limit: PAGE_SIZE,
                  offset: 0,
                })
              : Promise.resolve({ items: [] as MessageHeader[], threads: [], total: 0, offset: 0, has_more: false }),
          ]);
          if (messagesReqSeqRef.current !== fgSeq) return;
          if (background && bgRefreshSeqRef.current !== bgSeq) return;
          setDrafts(drfs);
          if (activeAccountId) {
            setDraftCountsByAccount((prev) => ({
              ...prev,
              [activeAccountId]: drfs.length + remotePage.total,
            }));
          }
          setMessages(remotePage.items);
          setThreads([]);
          setTotalMessages(drfs.length + remotePage.total);
          setHasMoreMessages(remotePage.has_more);
          setLabelsByMsg({});
          setLoadedViewKey(viewKey);
          setSelectedId((prev) => {
            if (prev && remotePage.items.some((r) => r.id === prev)) return prev;
            return remotePage.items[0]?.id ?? null;
          });
          return;
        }
        const loadedCount = conversationMode ? threadsRef.current.length : messagesRef.current.length;
        const limit = PAGE_SIZE;
        const page = await api.searchMessages({
          query: debouncedQuery,
          accountId: effectiveQueryAccountId,
          folderId: effectiveQueryFolderId,
          specialView: effectiveQuerySpecialView,
          sortBy: mailSort,
          groupByThread: conversationMode,
          limit,
          offset: 0,
        });
        if (messagesReqSeqRef.current !== fgSeq) return;
        if (background && bgRefreshSeqRef.current !== bgSeq) return;
        setSearchWarnings(page.warnings ?? []);
        setMatchContexts(page.match_contexts ?? {});
        setThreadMatchContexts(page.thread_match_contexts ?? {});
        setLocalCoverage(page.local_coverage ?? null);
        const keepPinnedUnread =
          specialView === "unread" &&
          !options?.explicit &&
          selectedIdRef.current !== null;
        let rows = page.items;
        let incomingThreads = page.threads ?? [];
        let pageTotal = page.total;
        if (keepPinnedUnread) {
          const sel = selectedIdRef.current;
          const pinnedMsg = pinnedUnreadMsgRef.current;
          if (pinnedMsg && pinnedMsg.msg.id === sel && !rows.some((r) => r.id === sel)) {
            const nextRows = [...rows];
            const insertAt = Math.min(pinnedMsg.index, nextRows.length);
            nextRows.splice(insertAt, 0, { ...pinnedMsg.msg, is_read: true });
            rows = nextRows;
            pageTotal += 1;
          }
          const pinnedThr = pinnedUnreadThrRef.current;
          if (
            conversationMode &&
            pinnedThr &&
            sel !== null &&
            pinnedThr.thr.message_ids.includes(sel) &&
            !incomingThreads.some((th) => th.thread_id === pinnedThr.thr.thread_id)
          ) {
            const nextThrs = [...incomingThreads];
            const insertAt = Math.min(pinnedThr.index, nextThrs.length);
            nextThrs.splice(insertAt, 0, {
              ...pinnedThr.thr,
              unread_count: 0,
              latest_message: { ...pinnedThr.thr.latest_message, is_read: true },
            });
            incomingThreads = nextThrs;
          }
        }
        const prevKnownIds = new Set(
          conversationMode
            ? threadsRef.current.map((th) => th.thread_id)
            : messagesRef.current.map((m) => m.id),
        );
        const isSameViewBackground =
          background &&
          loadedViewKeyRef.current === viewKey &&
          mailSort === "date_desc" &&
          prevKnownIds.size > 0;
        const newlyArrivedIds = isSameViewBackground
          ? conversationMode
            ? incomingThreads
                .filter((th) => !prevKnownIds.has(th.thread_id))
                .map((th) => th.latest_message.id)
            : rows.filter((m) => !prevKnownIds.has(m.id)).map((m) => m.id)
          : [];

        const pendingIntent = pendingMotionIntentRef.current;
        pendingMotionIntentRef.current = null;
        if (pendingIntent) {
          setListMotionIntent(pendingIntent);
        } else if (newlyArrivedIds.length > 0) {
          setListMotionIntent(makeMotionIntent({ kind: "new_arrival", ids: newlyArrivedIds }));
        }

        const useHeadMerge = background && mailSort === "date_desc" && loadedCount > PAGE_SIZE;

        if (useHeadMerge) {
          const addedCount = conversationMode
            ? incomingThreads.filter((th) => !prevKnownIds.has(th.thread_id)).length
            : rows.filter((m) => !prevKnownIds.has(m.id)).length;
          const totalLoaded =
            prevKnownIds.size === 0
              ? conversationMode
                ? incomingThreads.length
                : rows.length
              : prevKnownIds.size + addedCount;

          setMessages((prev) => mergeHeadMessages(prev, rows));
          setThreads((prev) => mergeHeadThreads(prev, incomingThreads));
          setTotalMessages(pageTotal);
          setHasMoreMessages(totalLoaded < pageTotal);
          setDrafts([]);
          setSelectedId((prev) => prev ?? (rows[0]?.id ?? null));
        } else {
          setMessages(rows);
          setThreads(incomingThreads);
          setTotalMessages(pageTotal);
          setHasMoreMessages(page.has_more);
          setDrafts([]);
          setLoadedViewKey(viewKey);
          const pendingTarget = pendingSelectIdRef.current;
          pendingSelectIdRef.current = null;
          if (pendingTarget) {
            setSelectedId(pendingTarget);
          } else if (background) {
            setSelectedId((prev) => prev ?? (rows[0]?.id ?? null));
          } else {
            const firstKey =
              conversationMode && incomingThreads.length > 0
                ? (page.thread_match_contexts?.[incomingThreads[0].thread_id]?.matched_message_id ??
                  incomingThreads[0].latest_message.id)
                : (rows[0]?.id ?? null);
            setSelectedId((prev) => {
              if (!prev) return firstKey;
              if (rows.some((r) => r.id === prev)) return prev;
              if (conversationMode && incomingThreads.some((th) => th.message_ids.includes(prev))) {
                return prev;
              }
              return firstKey;
            });
          }
        }

        if (rows.length > 0) {
          const lmap = await api.getLabelsForMessages(rows.map((r) => r.id));
          if (messagesReqSeqRef.current !== fgSeq) return;
          if (background && bgRefreshSeqRef.current !== bgSeq) return;
          if (background) {
            setLabelsByMsg((prev) => ({ ...prev, ...lmap }));
          } else {
            setLabelsByMsg(lmap);
          }
        } else if (!background) {
          setLabelsByMsg({});
        }
      } catch (err) {
        if (!background && messagesReqSeqRef.current === fgSeq) {
          const msg = String(err);
          setMessagesError(msg);
          toast.error(t("mailbox.loadListFailed", { err: msg }));
        }
      } finally {
        if (!background && messagesReqSeqRef.current === fgSeq) {
          setLoadingMessages(false);
        }
      }
    },
    [
      isDraftsView,
      debouncedQuery,
      activeAccountId,
      activeFolderId,
      effectiveQueryAccountId,
      effectiveQueryFolderId,
      effectiveQuerySpecialView,
      specialView,
      mailSort,
      conversationMode,
      viewKey,
      makeMotionIntent,
      t,
    ],
  );

  const loadMoreMessages = useCallback(async () => {
    if (isDraftsView || !hasMoreMessages || loadingMoreRef.current) return;
    const baseSeq = messagesReqSeqRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      const currentOffset = conversationMode ? threads.length : messages.length;
      const page = await api.searchMessages({
        query: debouncedQuery,
        accountId: effectiveQueryAccountId,
        folderId: effectiveQueryFolderId,
        specialView: effectiveQuerySpecialView,
        sortBy: mailSort,
        groupByThread: conversationMode,
        limit: PAGE_SIZE,
        offset: currentOffset,
      });
      if (messagesReqSeqRef.current !== baseSeq) return;
      if (page.items.length > 0) {
        setMessages((prev) => {
          const seen = new Set(prev.map((m) => m.id));
          const extra = page.items.filter((m) => !seen.has(m.id));
          return [...prev, ...extra];
        });
        if (conversationMode && page.threads?.length) {
          setThreads((prev) => {
            const seen = new Set(prev.map((t) => t.thread_id));
            const extra = page.threads.filter((t) => !seen.has(t.thread_id));
            return [...prev, ...extra];
          });
        }
        if (page.match_contexts && Object.keys(page.match_contexts).length > 0) {
          setMatchContexts((prev) => ({ ...prev, ...page.match_contexts }));
        }
        if (page.thread_match_contexts && Object.keys(page.thread_match_contexts).length > 0) {
          setThreadMatchContexts((prev) => ({ ...prev, ...page.thread_match_contexts }));
        }
        const lmap = await api.getLabelsForMessages(page.items.map((r) => r.id));
        if (messagesReqSeqRef.current !== baseSeq) return;
        setLabelsByMsg((prev) => ({ ...prev, ...lmap }));
      }
      setTotalMessages(page.total);
      setHasMoreMessages(page.has_more);
      setLoadMoreFailed(false);
    } catch (err) {
      if (messagesReqSeqRef.current === baseSeq) {
        setLoadMoreFailed(true);
        toast.error(t("mailbox.loadMoreFailed", { err: String(err) }));
      }
    } finally {
      if (messagesReqSeqRef.current === baseSeq) {
        loadingMoreRef.current = false;
        setLoadingMore(false);
      } else {
        loadingMoreRef.current = false;
      }
    }
  }, [
    isDraftsView,
    hasMoreMessages,
    debouncedQuery,
    effectiveQueryAccountId,
    effectiveQueryFolderId,
    effectiveQuerySpecialView,
    mailSort,
    conversationMode,
    messages.length,
    threads.length,
    t,
  ]);

  useEffect(() => {
    void refreshMessages();
  }, [refreshMessages]);

  // Selected message detail with stale-response race guard
  useEffect(() => {
    if (!selectedId) {
      detailReqSeqRef.current += 1;
      setDetail(null);
      setLoadingDetail(false);
      setDetailError(null);
      return;
    }
    const seq = ++detailReqSeqRef.current;
    setLoadingDetail(true);
    setDetailError(null);
    void api
      .getMessageDetail(selectedId)
      .then((d) => {
        if (detailReqSeqRef.current === seq) {
          setDetail(d);
        }
      })
      .catch((err) => {
        if (detailReqSeqRef.current === seq) {
          const msg = String(err);
          setDetailError(msg);
          toast.error(t("mailbox.loadDetailFailed", { err: msg }));
        }
      })
      .finally(() => {
        if (detailReqSeqRef.current === seq) {
          setLoadingDetail(false);
        }
      });
  }, [selectedId, detailReloadSeq, t]);

  const reloadDetail = useCallback(() => {
    setDetailReloadSeq((n) => n + 1);
  }, []);

  // Standalone message tab detail with stale-response race guard
  useEffect(() => {
    if (!activeMessageTabId) return;
    const mid = activeMessageTabId;
    const seq = (tabDetailSeqRef.current[mid] ?? 0) + 1;
    tabDetailSeqRef.current[mid] = seq;
    void api
      .getMessageDetail(mid)
      .then((d) => {
        if (tabDetailSeqRef.current[mid] === seq && d) {
          setTabDetails((prev) => ({ ...prev, [mid]: d }));
        }
      })
      .catch((err) => {
        if (tabDetailSeqRef.current[mid] === seq) {
          toast.error(t("mailbox.loadTabFailed", { err: String(err) }));
        }
      });
  }, [activeMessageTabId, t]);

  const refreshFoldersAndLabelsRef = useRef(refreshFoldersAndLabelsOnly);
  refreshFoldersAndLabelsRef.current = refreshFoldersAndLabelsOnly;
  const refreshMessagesRef = useRef(refreshMessages);
  refreshMessagesRef.current = refreshMessages;
  const refreshShellAndAccountsRef = useRef(refreshShellAndAccounts);
  refreshShellAndAccountsRef.current = refreshShellAndAccounts;

  // Listen for background IMAP IDLE push updates
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let debounceTimer: number | null = null;
    let unlisten: (() => void) | undefined;
    void listen("mailbox-updated", () => {
      if (debounceTimer) window.clearTimeout(debounceTimer);
      debounceTimer = window.setTimeout(() => {
        void refreshFoldersAndLabelsRef.current();
        void refreshMessagesRef.current({ background: true });
      }, 400);
    })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (debounceTimer) window.clearTimeout(debounceTimer);
      if (unlisten) unlisten();
    };
  }, []);

  // Listen for live per-account connection status transitions
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void listen<AccountConnectionStatus>("account-status-changed", (evt) => {
      const payload = evt.payload;
      if (!payload?.account_id) return;
      setAccountStatuses((prev) => ({ ...prev, [payload.account_id]: payload }));
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, []);

  // Listen for live sync, archive import, and software update progress for the bottom status bar
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    const unlisteners: (() => void)[] = [];
    void Promise.all([
      listen<SyncProgressEvent>("sync-progress", (evt) => {
        const p = evt.payload;
        if (!p?.account_id) return;
        if (p.stage === "done") {
          setSyncProgressByAccount((prev) => {
            if (!(p.account_id in prev)) return prev;
            const next = { ...prev };
            delete next[p.account_id];
            return next;
          });
          setLastSyncDone({
            accountId: p.account_id,
            folders: p.folder_total,
            fetched: p.fetched,
            ts: Date.now(),
          });
          if (syncDoneTimerRef.current) window.clearTimeout(syncDoneTimerRef.current);
          syncDoneTimerRef.current = window.setTimeout(() => {
            syncDoneTimerRef.current = null;
            setLastSyncDone(null);
          }, 6000);
        } else if (p.stage === "error" || p.stage === "cancelled") {
          setSyncProgressByAccount((prev) => {
            if (!(p.account_id in prev)) return prev;
            const next = { ...prev };
            delete next[p.account_id];
            return next;
          });
        } else {
          if (syncDoneTimerRef.current) {
            window.clearTimeout(syncDoneTimerRef.current);
            syncDoneTimerRef.current = null;
          }
          setLastSyncDone(null);
          setSyncProgressByAccount((prev) => ({ ...prev, [p.account_id]: p }));
        }
      }),
      listen<ImportProgress>("import-progress", (evt) => {
        const p = evt.payload;
        if (!p) return;
        setImportProgress(p);
        if (importDoneTimerRef.current) {
          window.clearTimeout(importDoneTimerRef.current);
          importDoneTimerRef.current = null;
        }
        if (p.done) {
          importDoneTimerRef.current = window.setTimeout(() => {
            importDoneTimerRef.current = null;
            setImportProgress(null);
          }, 6000);
        }
      }),
      listen<UpdateProgressEvent>("update-progress", (evt) => {
        setUpdateProgress(evt.payload ?? null);
      }),
      listen<string>("otp-copied", (evt) => {
        if (evt.payload) {
          toast.success(t("otp.copiedToast", { code: evt.payload }));
        }
      }),
      listen<{ account_id: string; count: number }>("folders-merged", (evt) => {
        const p = evt.payload;
        if (!p || !p.count) return;
        toast.info(t("folder.mergedToast", { count: p.count }));
        void syncFolderRedirects().finally(() => {
          void refreshFoldersAndLabelsRef.current();
          void refreshMessagesRef.current({ background: true });
        });
      }),
      listen<{ account_id: string; imap_name: string; display_name: string }>(
        "folder-auto-created",
        (evt) => {
          const p = evt.payload;
          if (!p) return;
          toast.info(t("folder.autoCreatedToast", { name: p.display_name || p.imap_name }));
          void refreshFoldersAndLabelsRef.current();
        },
      ),
      listen<{
        account_id: string;
        count: number;
        src_folder_imap: string;
        src_folder_display: string;
        target_folder_imap: string;
        reason: string;
      }>("imap-move-rolled-back", (evt) => {
        const p = evt.payload;
        if (!p) return;
        const folder = p.src_folder_display || p.src_folder_imap;
        const reason = (p.reason || "").trim();
        toast.warning(
          reason
            ? t("folder.moveRolledBackWithReasonToast", {
                count: p.count,
                folder,
                reason: reason.length > 96 ? `${reason.slice(0, 93)}...` : reason,
              })
            : t("folder.moveRolledBackToast", {
                count: p.count,
                folder,
              }),
        );
        void refreshFoldersAndLabelsRef.current();
        void refreshMessagesRef.current({ background: true });
      }),
      listen<{
        account_id: string;
        items: Array<{
          account_id: string;
          role: string;
          old_folder_id: string;
          old_display_name: string;
        }>;
      }>("folder-role-override-reset", (evt) => {
        const items = evt.payload?.items;
        if (!items || items.length === 0) return;
        const roleLabel = (r: string) => {
          switch (r) {
            case "sent":
              return t("accounts.specialRoleSent");
            case "drafts":
              return t("accounts.specialRoleDrafts");
            case "trash":
              return t("accounts.specialRoleTrash");
            case "junk":
              return t("accounts.specialRoleJunk");
            case "archive":
              return t("accounts.specialRoleArchive");
            default:
              return r;
          }
        };
        for (const item of items) {
          toast.warning(
            t("folder.roleOverrideResetToast", {
              role: roleLabel(item.role),
              folder: item.old_display_name,
            }),
          );
        }
        void refreshFoldersAndLabelsRef.current();
      }),
      listen("folder-divergence-changed", () => {
        void refreshFoldersAndLabelsRef.current();
      }),
    ])
      .then((fns) => {
        if (cancelled) fns.forEach((fn) => fn());
        else unlisteners.push(...fns);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (syncDoneTimerRef.current) {
        window.clearTimeout(syncDoneTimerRef.current);
        syncDoneTimerRef.current = null;
      }
      if (importDoneTimerRef.current) {
        window.clearTimeout(importDoneTimerRef.current);
        importDoneTimerRef.current = null;
      }
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  const refreshDetailIfVisible = useCallback(
    async (ids: string[]) => {
      const targetSelectedId = selectedIdRef.current;
      if (targetSelectedId && ids.includes(targetSelectedId)) {
        const seq = ++detailReqSeqRef.current;
        try {
          const d = await api.getMessageDetail(targetSelectedId);
          if (detailReqSeqRef.current === seq && selectedIdRef.current === targetSelectedId) {
            setDetail(d);
          }
        } catch (err) {
          toast.error(t("mailbox.refreshDetailFailed", { err: String(err) }));
        }
      }
      for (const id of ids) {
        if (tabDetails[id]) {
          const seq = (tabDetailSeqRef.current[id] ?? 0) + 1;
          tabDetailSeqRef.current[id] = seq;
          try {
            const d = await api.getMessageDetail(id);
            if (tabDetailSeqRef.current[id] === seq && d) {
              setTabDetails((prev) => ({ ...prev, [id]: d }));
            }
          } catch {
            // Keep existing cached tab detail on transient error
          }
        }
      }
    },
    [tabDetails, t],
  );

  const executeUndoEntry = useCallback(
    async (entry: UndoEntry) => {
      if (undoRunningRef.current) return;
      undoRunningRef.current = true;
      if (entry.toastId !== undefined) {
        toast.dismiss(entry.toastId);
      }
      try {
        await entry.undo();
        toast.success(t("mailbox.undone", { label: entry.label }));
      } catch (err) {
        toast.error(t("mailbox.undoFailed", { err: String(err) }));
      } finally {
        undoRunningRef.current = false;
      }
    },
    [t],
  );

  const registerUndoAction = useCallback(
    (label: string, undo: () => Promise<void>) => {
      const id = `undo_${++undoSeqRef.current}`;
      const entry: UndoEntry = { id, label, undo };
      undoStackRef.current.push(entry);
      entry.toastId = toast(label, {
        duration: UNDO_TOAST_DURATION_MS,
        icon: createElement(UndoCountdownRing, { durationMs: UNDO_TOAST_DURATION_MS }),
        action: {
          label: t("mailbox.undo"),
          onClick: () => {
            if (undoRunningRef.current) return;
            const taken = undoStackRef.current.takeById(id);
            if (taken) {
              void executeUndoEntry(taken);
            }
          },
        },
      });
    },
    [executeUndoEntry, t],
  );

  const handleUndo = useCallback(async () => {
    if (undoRunningRef.current) return;
    const entry = undoStackRef.current.popLatest();
    if (!entry) return;
    await executeUndoEntry(entry);
  }, [executeUndoEntry]);

  const handleToggleStar = useCallback(
    async (id: string, starred: boolean, recordUndo = true) => {
      const prevMsg =
        messagesRef.current.find((m) => m.id === id) ??
        (detail?.header.id === id
          ? detail.header
          : detail?.thread.find((it) => it.header.id === id)?.header ?? tabDetails[id]?.header) ??
        null;
      const prevStarred = prevMsg ? prevMsg.is_starred : !starred;
      setMessages((prev) => prev.map((m) => (m.id === id ? { ...m, is_starred: starred } : m)));
      setThreads((prev) =>
        prev.map((thr) =>
          thr.message_ids.includes(id)
            ? {
                ...thr,
                any_starred: starred ? true : thr.latest_message.id === id ? false : thr.any_starred,
                latest_message:
                  thr.latest_message.id === id
                    ? { ...thr.latest_message, is_starred: starred }
                    : thr.latest_message,
              }
            : thr,
        ),
      );
      setDetail((prev) =>
        prev && prev.header.id === id ? { ...prev, header: { ...prev.header, is_starred: starred } } : prev,
      );
      setTabDetails((prev) =>
        prev[id]
          ? { ...prev, [id]: { ...prev[id], header: { ...prev[id].header, is_starred: starred } } }
          : prev,
      );
      try {
        await api.setMessageFlags([id], undefined, starred);
        if (recordUndo && prevStarred !== starred) {
          const label = starred ? t("mailbox.starredSingle") : t("mailbox.unstarredSingle");
          registerUndoAction(label, async () => {
            await api.setMessageFlags([id], undefined, prevStarred);
            await Promise.all([refreshMessagesRef.current(), refreshDetailIfVisible([id])]);
          });
        }
      } catch (err) {
        toast.error(t("mailbox.updateStarFailed", { err: String(err) }));
        await refreshMessages();
        await refreshDetailIfVisible([id]);
      }
    },
    [detail, tabDetails, registerUndoAction, refreshMessages, refreshDetailIfVisible, t],
  );

  const handleToggleRead = useCallback(
    async (id: string, read: boolean, recordUndo = true) => {
      const targetMsg =
        messages.find((m) => m.id === id) ??
        (detail?.header.id === id
          ? detail.header
          : detail?.thread.find((it) => it.header.id === id)?.header ?? tabDetails[id]?.header) ??
        null;
      const prevRead = targetMsg ? targetMsg.is_read : !read;
      const delta = targetMsg && targetMsg.is_read !== read ? (read ? -1 : 1) : 0;

      if (specialView === "unread" && selectedIdRef.current === id) {
        if (!read) {
          if (pinnedUnreadMsgRef.current?.msg.id === id) pinnedUnreadMsgRef.current = null;
          if (pinnedUnreadThrRef.current?.thr.message_ids.includes(id)) pinnedUnreadThrRef.current = null;
        } else {
          const msgIdx = messages.findIndex((m) => m.id === id);
          if (msgIdx >= 0) {
            pinnedUnreadMsgRef.current = { msg: { ...messages[msgIdx], is_read: true }, index: msgIdx };
          } else if (targetMsg) {
            pinnedUnreadMsgRef.current = { msg: { ...targetMsg, is_read: true }, index: 0 };
          }
          const thrIdx = threads.findIndex((thr) => thr.message_ids.includes(id));
          if (thrIdx >= 0) {
            pinnedUnreadThrRef.current = {
              thr: {
                ...threads[thrIdx],
                unread_count: Math.max(0, threads[thrIdx].unread_count + delta),
                latest_message:
                  threads[thrIdx].latest_message.id === id
                    ? { ...threads[thrIdx].latest_message, is_read: true }
                    : threads[thrIdx].latest_message,
              },
              index: thrIdx,
            };
          }
        }
      }

      setMessages((prev) => prev.map((m) => (m.id === id ? { ...m, is_read: read } : m)));
      if (delta !== 0) {
        setThreads((prev) =>
          prev.map((thr) =>
            thr.message_ids.includes(id)
              ? {
                  ...thr,
                  unread_count: Math.max(0, thr.unread_count + delta),
                  latest_message:
                    thr.latest_message.id === id
                      ? { ...thr.latest_message, is_read: read }
                      : thr.latest_message,
                }
              : thr,
          ),
        );
        const msgLabels = labelsByMsg[id] ?? [];
        if (msgLabels.length > 0) {
          const attachedIds = new Set(msgLabels.map((l) => l.id));
          setLabels((prev) =>
            prev.map((l) =>
              attachedIds.has(l.id) ? { ...l, unread_count: Math.max(0, l.unread_count + delta) } : l,
            ),
          );
        }
      }
      setDetail((prev) =>
        prev
          ? {
              ...prev,
              header: prev.header.id === id ? { ...prev.header, is_read: read } : prev.header,
              thread: prev.thread.map((it) =>
                it.header.id === id ? { ...it, header: { ...it.header, is_read: read } } : it,
              ),
            }
          : prev,
      );
      setTabDetails((prev) =>
        prev[id]
          ? { ...prev, [id]: { ...prev[id], header: { ...prev[id].header, is_read: read } } }
          : prev,
      );
      if (targetMsg && delta !== 0) {
        setFoldersByAccount((prev) => {
          const list = prev[targetMsg.account_id];
          if (!list) return prev;
          return {
            ...prev,
            [targetMsg.account_id]: list.map((f) =>
              f.id === targetMsg.folder_id
                ? { ...f, unread_count: Math.max(0, f.unread_count + delta) }
                : f,
            ),
          };
        });
      }

      try {
        await api.setMessageFlags([id], read, undefined);
        if (recordUndo && prevRead !== read) {
          const label = read ? t("mailbox.markedReadSingle") : t("mailbox.markedUnreadSingle");
          registerUndoAction(label, async () => {
            await api.setMessageFlags([id], prevRead, undefined);
            await Promise.all([
              refreshMessagesRef.current(),
              refreshShellAndAccountsRef.current(),
              refreshDetailIfVisible([id]),
            ]);
          });
        }
      } catch (err) {
        toast.error(t("mailbox.updateReadFailed", { err: String(err) }));
        if (targetMsg) {
          await refreshAccountFolders(targetMsg.account_id);
        }
        await refreshMessages();
        await refreshDetailIfVisible([id]);
      }
    },
    [messages, threads, specialView, detail, tabDetails, labelsByMsg, registerUndoAction, refreshAccountFolders, refreshMessages, refreshDetailIfVisible, t],
  );

  const handleToggleLabel = useCallback(
    async (messageIds: string[], labelName: string, attach: boolean) => {
      try {
        await api.setMessagesLabel(messageIds, labelName, attach);
        await Promise.all([refreshMessages(), refreshShellAndAccounts(), refreshDetailIfVisible(messageIds)]);
        toast.success(
          attach
            ? t("mailbox.labelAdded", { name: labelName })
            : t("mailbox.labelRemoved", { name: labelName }),
        );
      } catch (err) {
        toast.error(t("mailbox.updateLabelFailed", { err: String(err) }));
      }
    },
    [refreshMessages, refreshShellAndAccounts, refreshDetailIfVisible, t],
  );

  const computeNextNeighborId = useCallback(
    (removedIds: string[]): string | null => {
      const removed = new Set(removedIds);
      if (conversationMode && !isDraftsView) {
        const list = threadsRef.current;
        const firstIdx = list.findIndex((th) => th.message_ids.some((id) => removed.has(id)));
        if (firstIdx < 0) return null;
        for (let i = firstIdx + 1; i < list.length; i++) {
          if (!list[i].message_ids.every((id) => removed.has(id))) {
            return list[i].latest_message.id;
          }
        }
        for (let i = firstIdx - 1; i >= 0; i--) {
          if (!list[i].message_ids.every((id) => removed.has(id))) {
            return list[i].latest_message.id;
          }
        }
        return null;
      }
      const list = messagesRef.current;
      const firstIdx = list.findIndex((m) => removed.has(m.id));
      if (firstIdx < 0) return null;
      for (let i = firstIdx + 1; i < list.length; i++) {
        if (!removed.has(list[i].id)) return list[i].id;
      }
      for (let i = firstIdx - 1; i >= 0; i--) {
        if (!removed.has(list[i].id)) return list[i].id;
      }
      return null;
    },
    [conversationMode, isDraftsView],
  );

  const applyOptimisticRemoval = useCallback(
    (removedIds: string[], nextNeighbor: string | null, intent: ListMotionIntent) => {
      const removedSet = new Set(removedIds);
      const removedMsgCount = messagesRef.current.filter((m) => removedSet.has(m.id)).length;
      const removedThrCount = threadsRef.current.filter((th) =>
        th.message_ids.every((id) => removedSet.has(id)),
      ).length;
      setListMotionIntent(intent);
      setCheckedIds(new Set());
      setMessages((prev) => prev.filter((m) => !removedSet.has(m.id)));
      setThreads((prev) => prev.filter((th) => !th.message_ids.every((id) => removedSet.has(id))));
      const decrement = conversationMode ? removedThrCount : removedMsgCount;
      if (decrement > 0) {
        setTotalMessages((prev) => Math.max(0, prev - decrement));
      }
      if (selectedIdRef.current && removedSet.has(selectedIdRef.current)) {
        setSelectedId(nextNeighbor);
        selectedIdRef.current = nextNeighbor;
      } else if (nextNeighbor) {
        pendingSelectIdRef.current = nextNeighbor;
      }
    },
    [conversationMode, setCheckedIds],
  );

  const handleMoveRole = useCallback(
    async (ids: string[], role: "archive" | "trash" | "junk", opts?: { repeat?: boolean }) => {
      if (ids.length === 0) return;
      const nextNeighbor = computeNextNeighborId(ids);
      const exitKind: ListExitKind = role === "archive" ? "archive" : "delete";
      try {
        const movedItems = await api.moveMessagesToRole(ids, role);
        const intentIds = movedItems.length > 0 ? movedItems.map((it) => it.message_id) : ids;
        const intent = makeMotionIntent({ kind: exitKind, ids: intentIds, repeat: opts?.repeat });
        const canOptimisticallyRemove =
          !isDraftsView &&
          ((activeFolderId !== null && !isSearching && activeFolder?.role !== role) ||
            (specialView === "unified_inbox" && !isSearching) ||
            (specialView !== null && (role === "trash" || role === "junk")));
        if (canOptimisticallyRemove) {
          applyOptimisticRemoval(intentIds, nextNeighbor, intent);
          await Promise.all([refreshMessages({ background: true }), refreshFoldersAndLabelsOnly()]);
        } else {
          setCheckedIds(new Set());
          if (nextNeighbor) pendingSelectIdRef.current = nextNeighbor;
          pendingMotionIntentRef.current = intent;
          await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        }
        const label =
          role === "archive"
            ? t("ctx.archive")
            : role === "junk"
              ? t("folder.junk")
              : t("folder.trash");
        const toastMsg = t("mailbox.movedToRole", { role: label, count: movedItems.length || ids.length });
        registerUndoAction(toastMsg, async () => {
          pendingMotionIntentRef.current = makeMotionIntent({
            kind: "undo_restore",
            ids: intentIds,
            sourceKind: exitKind,
          });
          if (movedItems.length > 0) {
            await api.restoreMessagesToFolders(movedItems);
          } else {
            await api.moveMessagesToRole(ids, "inbox");
          }
          await Promise.all([refreshMessagesRef.current(), refreshShellAndAccountsRef.current()]);
        });
      } catch (err) {
        toast.error(t("mailbox.moveFailed", { err: String(err) }));
      }
    },
    [
      computeNextNeighborId,
      makeMotionIntent,
      isDraftsView,
      isSearching,
      activeFolderId,
      activeFolder?.role,
      specialView,
      applyOptimisticRemoval,
      refreshMessages,
      refreshFoldersAndLabelsOnly,
      refreshShellAndAccounts,
      setCheckedIds,
      registerUndoAction,
      t,
    ],
  );

  const handleBulkSetFlags = useCallback(
    async (ids: string[], isRead?: boolean, isStarred?: boolean) => {
      if (ids.length === 0) return;
      const byId = new Map(messagesRef.current.map((m) => [m.id, m]));
      const prevReadTrue: string[] = [];
      const prevReadFalse: string[] = [];
      const prevStarTrue: string[] = [];
      const prevStarFalse: string[] = [];
      for (const id of ids) {
        const m = byId.get(id);
        if (isRead !== undefined) {
          const wasRead = m ? m.is_read : !isRead;
          if (wasRead) prevReadTrue.push(id);
          else prevReadFalse.push(id);
        }
        if (isStarred !== undefined) {
          const wasStar = m ? m.is_starred : !isStarred;
          if (wasStar) prevStarTrue.push(id);
          else prevStarFalse.push(id);
        }
      }
      try {
        await api.setMessageFlags(ids, isRead, isStarred);
        setCheckedIds(new Set());
        await Promise.all([refreshMessages(), refreshShellAndAccounts(), refreshDetailIfVisible(ids)]);
        if (isRead !== undefined) {
          const label = isRead
            ? t("mailbox.bulkRead", { count: ids.length })
            : t("mailbox.bulkUnread", { count: ids.length });
          registerUndoAction(label, async () => {
            if (prevReadTrue.length > 0) await api.setMessageFlags(prevReadTrue, true, undefined);
            if (prevReadFalse.length > 0) await api.setMessageFlags(prevReadFalse, false, undefined);
            await Promise.all([
              refreshMessagesRef.current(),
              refreshShellAndAccountsRef.current(),
              refreshDetailIfVisible(ids),
            ]);
          });
        } else if (isStarred !== undefined) {
          const label = isStarred
            ? t("mailbox.bulkStar", { count: ids.length })
            : t("mailbox.bulkUnstar", { count: ids.length });
          registerUndoAction(label, async () => {
            if (prevStarTrue.length > 0) await api.setMessageFlags(prevStarTrue, undefined, true);
            if (prevStarFalse.length > 0) await api.setMessageFlags(prevStarFalse, undefined, false);
            await Promise.all([
              refreshMessagesRef.current(),
              refreshShellAndAccountsRef.current(),
              refreshDetailIfVisible(ids),
            ]);
          });
        }
      } catch (err) {
        toast.error(t("mailbox.bulkUpdateFailed", { err: String(err) }));
      }
    },
    [registerUndoAction, refreshMessages, refreshShellAndAccounts, refreshDetailIfVisible, t],
  );

  const handleRejectSender = useCallback(
    async (msg: MessageHeader) => {
      const sender = msg.from_addr.trim().toLowerCase();
      if (!sender) return;
      try {
        await api.upsertFilter({
          name: t("mailbox.rejectRuleName", { sender }),
          enabled: true,
          match_mode: "all",
          account_id: msg.account_id,
          conditions: [{ field: "from", op: "contains", value: sender }],
          actions: [{ type: "move_to_junk" }],
          stop_processing: true,
        });
        const report = await api.runFiltersOnFolder(msg.folder_id, null, false);
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        toast.success(t("mailbox.rejectSuccess", { sender, count: report.matched }));
      } catch (err) {
        toast.error(t("mailbox.rejectFailed", { err: String(err) }));
      }
    },
    [refreshMessages, refreshShellAndAccounts, t],
  );

  const handleMoveToFolder = useCallback(
    async (ids: string[], targetFolderId: string, opts?: { repeat?: boolean }) => {
      if (ids.length === 0) return;
      const nextNeighbor = computeNextNeighborId(ids);
      const targetFolder = allFolders.find((f) => f.id === targetFolderId);
      const targetName = targetFolder
        ? localizeFolderName(targetFolder.role, targetFolder.display_name, langRef.current)
        : t("mailbox.targetFolder");
      try {
        const movedItems = await api.moveMessagesToFolder(ids, targetFolderId);
        if (movedItems.length === 0) {
          toast.info(t("mailbox.moveSkipped"));
          return;
        }
        const intentIds = movedItems.map((it) => it.message_id);
        const intent = makeMotionIntent({ kind: "move", ids: intentIds, repeat: opts?.repeat });
        const canOptimisticallyRemove =
          !isDraftsView &&
          ((activeFolderId !== null && !isSearching && activeFolderId !== targetFolderId) ||
            (specialView === "unified_inbox" && !isSearching && targetFolder?.role !== "inbox"));
        if (canOptimisticallyRemove) {
          applyOptimisticRemoval(intentIds, nextNeighbor, intent);
          await Promise.all([refreshMessages({ background: true }), refreshFoldersAndLabelsOnly()]);
        } else {
          setCheckedIds(new Set());
          if (nextNeighbor) pendingSelectIdRef.current = nextNeighbor;
          pendingMotionIntentRef.current = intent;
          await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        }
        const toastMsg = t("mailbox.movedToFolder", { name: targetName, count: movedItems.length });
        registerUndoAction(toastMsg, async () => {
          pendingMotionIntentRef.current = makeMotionIntent({
            kind: "undo_restore",
            ids: intentIds,
            sourceKind: "move",
          });
          await api.restoreMessagesToFolders(movedItems);
          await Promise.all([refreshMessagesRef.current(), refreshShellAndAccountsRef.current()]);
        });
      } catch (err) {
        toast.error(t("mailbox.moveFailed", { err: String(err) }));
      }
    },
    [
      computeNextNeighborId,
      allFolders,
      makeMotionIntent,
      isDraftsView,
      isSearching,
      activeFolderId,
      specialView,
      applyOptimisticRemoval,
      refreshMessages,
      refreshFoldersAndLabelsOnly,
      refreshShellAndAccounts,
      setCheckedIds,
      registerUndoAction,
      t,
    ],
  );

  const handleCreateFolder = useCallback(
    async (accountId: string, name: string, parentFolderId?: string | null) => {
      const created = await api.createFolder(accountId, name, parentFolderId);
      toast.success(t("mailbox.folderCreated", { name: created.display_name }));
      await refreshShellAndAccounts();
      return created;
    },
    [refreshShellAndAccounts, t],
  );

  const handleRenameFolder = useCallback(
    async (folderId: string, newName: string) => {
      const updated = await api.renameFolder(folderId, newName);
      toast.success(t("mailbox.folderRenamed", { name: updated.display_name }));
      await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
      return updated;
    },
    [refreshShellAndAccounts, refreshMessages, t],
  );

  const handleDeleteFolder = useCallback(
    async (folderId: string) => {
      const removed = await api.deleteFolder(folderId);
      if (activeFolderId === folderId) {
        setActiveFolderId(null);
        setSpecialView("all");
      }
      toast.success(
        removed > 0
          ? t("mailbox.folderDeletedWithCount", { count: removed })
          : t("mailbox.folderDeleted"),
      );
      await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
    },
    [activeFolderId, refreshShellAndAccounts, refreshMessages, t],
  );

  const handleMarkFolderAllRead = useCallback(
    async (folderId: string) => {
      try {
        const count = await api.markFolderAllRead(folderId);
        toast.success(
          count > 0
            ? t("mailbox.markAllReadDone", { count })
            : t("mailbox.markAllReadNone"),
        );
        await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
      } catch (err) {
        toast.error(t("mailbox.markAllReadFailed", { err: String(err) }));
      }
    },
    [refreshShellAndAccounts, refreshMessages, t],
  );

  const handleEmptyTrashFolder = useCallback(
    async (folderId: string) => {
      const count = await api.emptyTrashFolder(folderId);
      toast.success(t("mailbox.trashEmptied", { count }));
      await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
    },
    [refreshShellAndAccounts, refreshMessages, t],
  );

  const handleDeletePermanently = useCallback(
    async (ids: string[], opts?: { repeat?: boolean }) => {
      if (ids.length === 0) return;
      const nextNeighbor = computeNextNeighborId(ids);
      try {
        await api.deleteMessagesPermanently(ids);
        onMessagesRemovedRef.current?.(ids);
        const intent = makeMotionIntent({ kind: "delete", ids, repeat: opts?.repeat });
        applyOptimisticRemoval(ids, nextNeighbor, intent);
        toast.success(t("mailbox.permDeleted", { count: ids.length }));
        await Promise.all([refreshMessages({ background: true }), refreshFoldersAndLabelsOnly()]);
      } catch (err) {
        toast.error(t("mailbox.permDeleteFailed", { err: String(err) }));
      }
    },
    [
      computeNextNeighborId,
      makeMotionIntent,
      applyOptimisticRemoval,
      refreshMessages,
      refreshFoldersAndLabelsOnly,
      t,
    ],
  );

  const handleTrustSender = useCallback(async (addr: string) => {
    try {
      const next = await api.trustRemoteSender(addr);
      setTrustedSenders(next);
      toast.success(t("mailbox.trustedAdded", { addr }));
    } catch (err) {
      toast.error(t("mailbox.trustedAddFailed", { err: String(err) }));
    }
  }, [t]);

  const handleUntrustSender = useCallback(async (addr: string) => {
    try {
      const next = await api.untrustRemoteSender(addr);
      setTrustedSenders(next);
      toast.success(t("mailbox.trustedRemoved", { addr }));
    } catch (err) {
      toast.error(t("mailbox.trustedRemoveFailed", { err: String(err) }));
    }
  }, [t]);

  const handleQuickSend = useCallback(
    async (msg: RenderedMessage, text: string) => {
      const imapAcct =
        accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        accounts.find((a) => a.kind === "imap");
      if (!imapAcct) {
        toast.error(t("mailbox.noImapSmtpAccount"));
        throw new Error("no imap account");
      }
      const references = Array.from(
        new Set([
          ...(msg.header.references ?? []),
          ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
        ]),
      );
      const effectiveSig = resolveEffectiveSignature(
        signatures,
        signaturesByAccount,
        imapAcct.id,
        "reply",
      );
      const quickPayload = buildQuickReplyWithSignature(text, effectiveSig);
      const res = await api.sendEmail({
        account_id: imapAcct.id,
        to: [msg.reply_to?.trim() || msg.header.from_addr],
        subject: buildReplySubject(msg.header.subject, "reply", langRef.current),
        text_body: quickPayload.text_body,
        html_body: quickPayload.html_body,
        attachments:
          quickPayload.attachments.length > 0
            ? quickPayload.attachments.map((att) => ({
                filename: att.filename,
                content_type: att.content_type,
                base64: att.base64,
                content_id: att.content_id,
                is_inline: att.is_inline,
              }))
            : undefined,
        in_reply_to: msg.header.rfc_message_id,
        references,
        draft_id: `qr_${msg.header.id}`,
      });
      toast.success(res.mode === "demo" ? t("mailbox.quickReplyDemoSent") : t("mailbox.quickReplySent"));
      if (res.warning) {
        toast.warning(res.warning);
      }
      await refreshMessages();
    },
    [accounts, signatures, signaturesByAccount, refreshMessages, t],
  );

  const markAccountSyncStart = useCallback((accountId: string) => {
    syncCountRef.current[accountId] = (syncCountRef.current[accountId] ?? 0) + 1;
    setSyncingAccounts((prev) => (prev[accountId] ? prev : { ...prev, [accountId]: true }));
  }, []);

  const markAccountSyncEnd = useCallback((accountId: string) => {
    const nextCount = Math.max(0, (syncCountRef.current[accountId] ?? 1) - 1);
    if (nextCount === 0) {
      delete syncCountRef.current[accountId];
      setSyncingAccounts((prev) => {
        if (!(accountId in prev)) return prev;
        const next = { ...prev };
        delete next[accountId];
        return next;
      });
    } else {
      syncCountRef.current[accountId] = nextCount;
    }
  }, []);

  const handleSyncAccount = useCallback(
    async (accountId: string) => {
      const target = accounts.find((a) => a.id === accountId && a.kind === "imap");
      if (!target) {
        toast.info(t("mailbox.noOnlineImap"));
        return;
      }
      markAccountSyncStart(accountId);
      try {
        const res = await api.syncAccount(accountId);
        const filterNote =
          res.filters_matched > 0
            ? t("mailbox.syncFilterNote", { count: res.filters_matched })
            : "";
        toast.success(
          t("mailbox.syncDone", {
            folders: res.folders_synced,
            fetched: res.messages_fetched,
            filterNote,
          }),
        );
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
      } catch (err) {
        toast.error(t("mailbox.syncFailed", { err: String(err) }));
      } finally {
        markAccountSyncEnd(accountId);
      }
    },
    [accounts, markAccountSyncEnd, markAccountSyncStart, refreshMessages, refreshShellAndAccounts, t],
  );

  const handleSyncFolder = useCallback(
    async (accountId: string, folderId: string, includeSubfolders: boolean) => {
      markAccountSyncStart(accountId);
      try {
        const res = await api.syncFolder(accountId, folderId, includeSubfolders);
        const filterNote =
          res.filters_matched > 0
            ? t("mailbox.syncFilterNote", { count: res.filters_matched })
            : "";
        toast.success(
          t("mailbox.syncDone", {
            folders: res.folders_synced,
            fetched: res.messages_fetched,
            filterNote,
          }),
        );
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
      } catch (err) {
        toast.error(t("mailbox.syncFailed", { err: String(err) }));
      } finally {
        markAccountSyncEnd(accountId);
      }
    },
    [markAccountSyncEnd, markAccountSyncStart, refreshMessages, refreshShellAndAccounts, t],
  );

  const handleSyncActive = useCallback(async () => {
    if (syncingRef.current) return;
    const activeAcct = accounts.find((a) => a.id === activeAccountId && a.kind === "imap");
    const targetId = activeAcct?.id ?? accounts.find((a) => a.kind === "imap")?.id ?? null;
    if (!targetId) {
      toast.info(t("mailbox.noOnlineImap"));
      return;
    }
    syncingRef.current = true;
    setSyncing(true);
    try {
      await handleSyncAccount(targetId);
    } finally {
      syncingRef.current = false;
      setSyncing(false);
    }
  }, [activeAccountId, accounts, handleSyncAccount, t]);

  const refreshDraftCounts = useCallback(async () => {
    try {
      const allDrafts = await api.listDrafts(null);
      const draftCounts: Record<string, number> = {};
      for (const d of allDrafts) {
        draftCounts[d.account_id] = (draftCounts[d.account_id] ?? 0) + 1;
      }
      setDraftCountsByAccount(draftCounts);
    } catch {
      // ignore transient errors
    }
  }, []);

  const handleDeleteDraft = useCallback(
    async (draftId: string) => {
      try {
        await api.deleteDraft(draftId);
        onDraftDeletedRef.current?.(draftId);
        toast.success(t("mailbox.draftDeleted"));
        await Promise.all([refreshMessages(), refreshDraftCounts()]);
      } catch (err) {
        toast.error(t("mailbox.draftDeleteFailed", { err: String(err) }));
      }
    },
    [refreshMessages, refreshDraftCounts, t],
  );

  const handleRebuildIndex = useCallback(async () => {
    try {
      const st = await api.rebuildIndex();
      if (st.errors > 0) {
        toast.warning(
          t("mailbox.indexRebuiltWithErrors", {
            count: st.imported,
            errors: st.errors,
          }),
        );
      } else {
        toast.success(t("mailbox.indexRebuilt", { count: st.imported }));
      }
      await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
    } catch (err) {
      toast.error(t("mailbox.indexRebuildFailed", { err: String(err) }));
    }
  }, [refreshMessages, refreshShellAndAccounts, t]);

  const handleBulkQueryAction = useCallback(
    async (
      action: BulkQueryAction,
      labelName?: string,
      opts?: { repeat?: boolean; targetFolderId?: string },
    ) => {
      try {
        const res = await api.bulkActionByQuery({
          query: debouncedQuery,
          accountId: effectiveQueryAccountId,
          folderId: effectiveQueryFolderId,
          specialView: effectiveQuerySpecialView,
          action,
          labelName: labelName ?? null,
          targetFolderId: opts?.targetFolderId ?? null,
        });
        clearSelection();
        if (
          (action === "archive" ||
            action === "junk" ||
            action === "trash" ||
            action === "move_to_folder" ||
            action === "delete_permanent") &&
          (res.moved_items.length > 0 || res.affected > 0)
        ) {
          pendingMotionIntentRef.current = makeMotionIntent({
            kind:
              action === "archive"
                ? "archive"
                : action === "move_to_folder"
                  ? "move"
                  : "delete",
            ids: res.moved_items.map((it) => it.message_id),
            repeat: opts?.repeat,
          });
        }
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        if (action === "archive" || action === "junk" || action === "trash") {
          const roleLabel =
            action === "archive"
              ? t("ctx.archive")
              : action === "junk"
                ? t("folder.junk")
                : t("folder.trash");
          const movedItems = res.moved_items;
          const toastMsg = t("mailbox.movedToRole", { role: roleLabel, count: res.affected });
          if (movedItems.length > 0) {
            registerUndoAction(toastMsg, async () => {
              pendingMotionIntentRef.current = makeMotionIntent({
                kind: "undo_restore",
                ids: movedItems.map((it) => it.message_id),
                sourceKind: action === "archive" ? "archive" : "delete",
              });
              await api.restoreMessagesToFolders(movedItems);
              await Promise.all([refreshMessagesRef.current(), refreshShellAndAccountsRef.current()]);
            });
          } else {
            toast(toastMsg);
          }
        } else if (action === "move_to_folder") {
          const targetFolder = allFolders.find((f) => f.id === opts?.targetFolderId);
          const targetName = targetFolder
            ? localizeFolderName(targetFolder.role, targetFolder.display_name, langRef.current)
            : t("mailbox.targetFolder");
          const movedItems = res.moved_items;
          const toastMsg = t("mailbox.movedToFolder", { name: targetName, count: res.affected });
          if (movedItems.length > 0) {
            registerUndoAction(toastMsg, async () => {
              pendingMotionIntentRef.current = makeMotionIntent({
                kind: "undo_restore",
                ids: movedItems.map((it) => it.message_id),
                sourceKind: "move",
              });
              await api.restoreMessagesToFolders(movedItems);
              await Promise.all([refreshMessagesRef.current(), refreshShellAndAccountsRef.current()]);
            });
          } else {
            toast(toastMsg);
          }
        } else if (action === "mark_read" || action === "mark_unread") {
          toast.success(
            action === "mark_read"
              ? t("mailbox.bulkRead", { count: res.affected })
              : t("mailbox.bulkUnread", { count: res.affected }),
          );
        } else if (action === "star" || action === "unstar") {
          toast.success(
            action === "star"
              ? t("mailbox.bulkStar", { count: res.affected })
              : t("mailbox.bulkUnstar", { count: res.affected }),
          );
        } else if ((action === "add_label" || action === "remove_label") && labelName) {
          toast.success(
            action === "add_label"
              ? t("mailbox.labelAdded", { name: labelName })
              : t("mailbox.labelRemoved", { name: labelName }),
          );
        } else if (action === "delete_permanent") {
          toast.success(t("mailbox.permDeleted", { count: res.affected }));
        }
      } catch (err) {
        toast.error(t("mailbox.bulkUpdateFailed", { err: String(err) }));
      }
    },
    [
      debouncedQuery,
      effectiveQueryAccountId,
      effectiveQueryFolderId,
      effectiveQuerySpecialView,
      allFolders,
      clearSelection,
      makeMotionIntent,
      registerUndoAction,
      refreshMessages,
      refreshShellAndAccounts,
      t,
    ],
  );

  const toggleCheck = useCallback((id: string) => {
    setCheckedIdsState((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    setAllMatchingSelected(false);
  }, []);

  const refreshSignatures = useCallback(async () => {
    try {
      const list = await api.listSignatures();
      setSignatures(list);
    } catch {
      // ignore transient errors
    }
  }, []);

  const refreshSyncPolicies = useCallback(async () => {
    try {
      const pairs = await Promise.all(
        accounts
          .filter((a) => a.kind === "imap")
          .map(async (a) => [a.id, await api.getAccountSyncPolicy(a.id)] as const),
      );
      const map: Record<string, AccountSyncPolicy> = {};
      for (const [id, p] of pairs) {
        map[id] = p;
      }
      setSyncPolicies(map);
    } catch {
      // ignore transient errors
    }
  }, [accounts]);

  const hydrateMessage = useCallback(
    async (messageId: string, downloadFull: boolean): Promise<RenderedMessage | null> => {
      setHydratingId(messageId);
      setHydrationErrors((prev) => {
        if (!(messageId in prev)) return prev;
        const next = { ...prev };
        delete next[messageId];
        return next;
      });
      try {
        const updated = await api.hydrateMessageContent(messageId, downloadFull);
        setDetail((prev) => (prev?.header.id === messageId ? updated : prev));
        setTabDetails((prev) => (messageId in prev ? { ...prev, [messageId]: updated } : prev));
        setMessages((prev) => prev.map((m) => (m.id === messageId ? updated.header : m)));
        return updated;
      } catch (err) {
        const msg = String(err);
        setHydrationErrors((prev) => ({ ...prev, [messageId]: msg }));
        toast.error(t("reading.hydrateFailed", { err: msg }));
        return null;
      } finally {
        setHydratingId((prev) => (prev === messageId ? null : prev));
      }
    },
    [t],
  );

  const loadOlderInFolder = useCallback(
    async (accountId: string, folderId: string): Promise<SyncSummary | null> => {
      try {
        const summary = await api.syncFolderOlder(accountId, folderId, 50);
        if (summary.messages_fetched > 0) {
          toast.success(t("mailList.loadOlderDone", { count: summary.messages_fetched }));
        } else {
          toast.info(t("mailList.loadOlderEmpty"));
        }
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        return summary;
      } catch (err) {
        toast.error(t("mailList.loadOlderFailed", { err: String(err) }));
        return null;
      }
    },
    [refreshMessages, refreshShellAndAccounts, t],
  );

  const evictTabDetails = useCallback((messageIds: string[]) => {
    if (messageIds.length === 0) return;
    for (const id of messageIds) {
      delete tabDetailSeqRef.current[id];
    }
    setTabDetails((prev) => {
      let changed = false;
      const next = { ...prev };
      for (const id of messageIds) {
        if (id in next) {
          delete next[id];
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, []);

  return {
    status,
    accounts,
    foldersByAccount,
    divergencesByFolder,
    allFolders,
    activeFolder,
    labels,
    activeAccountId,
    setActiveAccountId,
    activeFolderId,
    setActiveFolderId,
    specialView,
    setSpecialView,
    searchInput,
    debouncedQuery,
    isSearching,
    searchComposing,
    setSearchComposing,
    searchCommitted,
    searchWarnings,
    matchContexts,
    threadMatchContexts,
    localCoverage,
    parsedSearchDraft,
    savedSearches,
    refreshSavedSearches,
    handleSaveSearchPreset,
    handleRenameSearchPreset,
    handleDeleteSearchPreset,
    applyFilterDraft,
    applySearchFromPanel,
    commitSearchNow,
    searchScope,
    setSearchScope: setSearchScopePref,
    setSearchInput,
    toggleOperatorChip,
    isDraftsView,
    viewKey,
    loadedViewKey,
    listMotionIntent,
    messages,
    threads,
    totalMessages,
    hasMoreMessages,
    loadingMessages,
    messagesError,
    loadingMore,
    loadMoreFailed,
    drafts,
    labelsByMsg,
    trustedSenders,
    signaturesByAccount,
    signatures,
    refreshSignatures,
    selectedId,
    setSelectedId,
    pendingSelectIdRef,
    checkedIds,
    setCheckedIds,
    anchorId,
    setAnchorId,
    allMatchingSelected,
    setAllMatchingSelected,
    listItems,
    selectionState,
    applySelectionState,
    clearSelection,
    toggleCheck,
    handleUndo,
    handleBulkQueryAction,
    detail,
    loadingDetail,
    detailError,
    reloadDetail,
    hydratingId,
    hydrationErrors,
    tabDetails,
    syncPolicies,
    accountStatuses,
    draftCountsByAccount,
    syncingAccounts,
    syncProgressByAccount,
    lastSyncDone,
    importProgress,
    updateProgress,
    refreshSyncPolicies,
    refreshDraftCounts,
    hydrateMessage,
    loadOlderInFolder,
    evictTabDetails,
    syncing,
    refreshShellAndAccounts,
    refreshMessages,
    loadMoreMessages,
    handleToggleStar,
    handleToggleRead,
    handleToggleLabel,
    handleMoveRole,
    handleBulkSetFlags,
    handleRejectSender,
    handleMoveToFolder,
    handleCreateFolder,
    handleRenameFolder,
    handleDeleteFolder,
    handleMarkFolderAllRead,
    handleEmptyTrashFolder,
    handleDeletePermanently,
    handleTrustSender,
    handleUntrustSender,
    handleQuickSend,
    handleSyncAccount,
    handleSyncFolder,
    handleSyncActive,
    handleDeleteDraft,
    handleRebuildIndex,
  };
}

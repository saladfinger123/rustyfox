import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import type {
  Account,
  Draft,
  Folder,
  Label,
  LabelWithCounts,
  MailSortBy,
  MessageHeader,
  RenderedMessage,
  ShellStatus,
  Signature,
  ThreadSummary,
} from "../types";
import { PAGE_SIZE, buildReplySubject, getPreviewQueryParam } from "../utils/mail";

interface UseMailboxOptions {
  activeMessageTabId: string | null;
  conversationMode: boolean;
  mailSort: MailSortBy;
}

export function useMailbox({
  activeMessageTabId,
  conversationMode,
  mailSort,
}: UseMailboxOptions) {
  const [status, setStatus] = useState<ShellStatus | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [foldersByAccount, setFoldersByAccount] = useState<Record<string, Folder[]>>({});
  const [labels, setLabels] = useState<LabelWithCounts[]>([]);
  const [activeAccountId, setActiveAccountId] = useState<string | null>(null);
  const [activeFolderId, setActiveFolderId] = useState<string | null>(null);
  const [specialView, setSpecialView] = useState<string | null>(() => getPreviewQueryParam("view"));

  const [searchInput, setSearchInputState] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");

  const [messages, setMessages] = useState<MessageHeader[]>([]);
  const [threads, setThreads] = useState<ThreadSummary[]>([]);
  const [totalMessages, setTotalMessages] = useState(0);
  const [hasMoreMessages, setHasMoreMessages] = useState(false);
  const [loadingMessages, setLoadingMessages] = useState(false);
  const [messagesError, setMessagesError] = useState<string | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);

  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [labelsByMsg, setLabelsByMsg] = useState<Record<string, Label[]>>({});
  const [trustedSenders, setTrustedSenders] = useState<string[]>([]);
  const [signaturesByAccount, setSignaturesByAccount] = useState<Record<string, string>>({});
  const [signatures, setSignatures] = useState<Signature[]>([]);

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [checkedIds, setCheckedIds] = useState<Set<string>>(new Set());
  const [detail, setDetail] = useState<RenderedMessage | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [tabDetails, setTabDetails] = useState<Record<string, RenderedMessage>>({});
  const [syncing, setSyncing] = useState(false);

  const shellReqSeqRef = useRef(0);
  const messagesReqSeqRef = useRef(0);
  const detailReqSeqRef = useRef(0);
  const tabDetailSeqRef = useRef<Record<string, number>>({});
  const loadingMoreRef = useRef(false);

  // 200ms debounced search query; clearing input triggers immediate reset
  useEffect(() => {
    if (searchInput === "") {
      setDebouncedQuery("");
      return;
    }
    const timer = window.setTimeout(() => {
      setDebouncedQuery(searchInput);
    }, 200);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const setSearchInput = useCallback((value: string) => {
    setSearchInputState(value);
  }, []);

  const toggleOperatorChip = useCallback((chip: string) => {
    setSearchInputState((prev) => {
      const next = prev.includes(chip)
        ? prev.replace(chip, "").replace(/\s+/g, " ").trim()
        : prev
          ? `${prev} ${chip}`
          : chip;
      setDebouncedQuery(next);
      return next;
    });
  }, []);

  const activeAccountIdRef = useRef(activeAccountId);
  activeAccountIdRef.current = activeAccountId;
  const specialViewRef = useRef(specialView);
  specialViewRef.current = specialView;

  const refreshShellAndAccounts = useCallback(async () => {
    const seq = ++shellReqSeqRef.current;
    try {
      const [st, accts, lbls, trusted, sigs, namedSigs] = await Promise.all([
        api.getShellStatus(),
        api.listAccounts(),
        api.listLabels(),
        api.listTrustedRemoteSenders(),
        api.listAccountSignatures(),
        api.listSignatures(),
      ]);
      const folderPairs = await Promise.all(
        accts.map(async (a) => [a.id, await api.listFolders(a.id)] as const),
      );
      if (shellReqSeqRef.current !== seq) return;

      const map: Record<string, Folder[]> = {};
      for (const [id, list] of folderPairs) {
        map[id] = list;
      }
      setStatus(st);
      setAccounts(accts);
      setLabels(lbls);
      setTrustedSenders(trusted);
      setSignaturesByAccount(sigs);
      setSignatures(namedSigs);
      setFoldersByAccount(map);

      if (!activeAccountIdRef.current && !specialViewRef.current && accts.length > 0) {
        const firstAcct = accts[0];
        setActiveAccountId(firstAcct.id);
        const inbox = map[firstAcct.id]?.find((f) => f.role === "inbox") ?? map[firstAcct.id]?.[0] ?? null;
        setActiveFolderId(inbox?.id ?? null);
      }
    } catch (err) {
      if (shellReqSeqRef.current === seq) {
        toast.error(`加载账户与文件夹失败：${String(err)}`);
      }
    }
  }, []);

  const refreshAccountFolders = useCallback(async (accountId: string) => {
    try {
      const [list, lbls] = await Promise.all([api.listFolders(accountId), api.listLabels()]);
      setFoldersByAccount((prev) => ({ ...prev, [accountId]: list }));
      setLabels(lbls);
    } catch (err) {
      toast.error(`刷新文件夹失败：${String(err)}`);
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
  const isDraftsView = !specialView && !debouncedQuery.trim() && activeFolder?.role === "drafts";

  const refreshMessages = useCallback(async () => {
    const seq = ++messagesReqSeqRef.current;
    setLoadingMessages(true);
    setMessagesError(null);
    try {
      if (isDraftsView) {
        const drfs = await api.listDrafts(activeAccountId);
        if (messagesReqSeqRef.current !== seq) return;
        setDrafts(drfs);
        setMessages([]);
        setThreads([]);
        setTotalMessages(drfs.length);
        setHasMoreMessages(false);
        setLabelsByMsg({});
        return;
      }
      const page = await api.searchMessages({
        query: debouncedQuery,
        accountId: activeAccountId,
        folderId: activeFolderId,
        specialView,
        sortBy: mailSort,
        groupByThread: conversationMode,
        limit: PAGE_SIZE,
        offset: 0,
      });
      if (messagesReqSeqRef.current !== seq) return;
      const rows = page.items;
      setMessages(rows);
      setThreads(page.threads ?? []);
      setTotalMessages(page.total);
      setHasMoreMessages(page.has_more);
      setDrafts([]);
      setSelectedId((prev) => (prev && rows.some((r) => r.id === prev) ? prev : rows[0]?.id ?? null));

      if (rows.length > 0) {
        const lmap = await api.getLabelsForMessages(rows.map((r) => r.id));
        if (messagesReqSeqRef.current !== seq) return;
        setLabelsByMsg(lmap);
      } else {
        setLabelsByMsg({});
      }
    } catch (err) {
      if (messagesReqSeqRef.current === seq) {
        const msg = String(err);
        setMessagesError(msg);
        toast.error(`加载邮件列表失败：${msg}`);
      }
    } finally {
      if (messagesReqSeqRef.current === seq) {
        setLoadingMessages(false);
      }
    }
  }, [isDraftsView, debouncedQuery, activeAccountId, activeFolderId, specialView, mailSort, conversationMode]);

  const loadMoreMessages = useCallback(async () => {
    if (isDraftsView || !hasMoreMessages || loadingMoreRef.current) return;
    const baseSeq = messagesReqSeqRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      const currentOffset = conversationMode ? threads.length : messages.length;
      const page = await api.searchMessages({
        query: debouncedQuery,
        accountId: activeAccountId,
        folderId: activeFolderId,
        specialView,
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
        const lmap = await api.getLabelsForMessages(page.items.map((r) => r.id));
        if (messagesReqSeqRef.current !== baseSeq) return;
        setLabelsByMsg((prev) => ({ ...prev, ...lmap }));
      }
      setTotalMessages(page.total);
      setHasMoreMessages(page.has_more);
    } catch (err) {
      toast.error(`加载更多邮件失败：${String(err)}`);
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }, [
    isDraftsView,
    hasMoreMessages,
    debouncedQuery,
    activeAccountId,
    activeFolderId,
    specialView,
    mailSort,
    conversationMode,
    messages.length,
    threads.length,
  ]);

  useEffect(() => {
    void refreshMessages();
  }, [refreshMessages]);

  // Selected message detail with stale-response race guard
  useEffect(() => {
    if (!selectedId || isDraftsView) {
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
          toast.error(`加载邮件正文失败：${msg}`);
        }
      })
      .finally(() => {
        if (detailReqSeqRef.current === seq) {
          setLoadingDetail(false);
        }
      });
  }, [selectedId, isDraftsView]);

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
          toast.error(`加载标签页邮件失败：${String(err)}`);
        }
      });
  }, [activeMessageTabId]);

  const refreshShellRef = useRef(refreshShellAndAccounts);
  refreshShellRef.current = refreshShellAndAccounts;
  const refreshMessagesRef = useRef(refreshMessages);
  refreshMessagesRef.current = refreshMessages;

  // Listen for background IMAP IDLE push updates
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    let debounceTimer: number | null = null;
    let unlisten: (() => void) | undefined;
    void listen("mailbox-updated", () => {
      if (debounceTimer) window.clearTimeout(debounceTimer);
      debounceTimer = window.setTimeout(() => {
        void refreshShellRef.current();
        void refreshMessagesRef.current();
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

  const refreshDetailIfVisible = useCallback(
    async (ids: string[]) => {
      if (selectedId && ids.includes(selectedId)) {
        const seq = ++detailReqSeqRef.current;
        try {
          const d = await api.getMessageDetail(selectedId);
          if (detailReqSeqRef.current === seq) {
            setDetail(d);
          }
        } catch (err) {
          toast.error(`刷新邮件详情失败：${String(err)}`);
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
    [selectedId, tabDetails],
  );

  const handleToggleStar = useCallback(
    async (id: string, starred: boolean) => {
      setMessages((prev) => prev.map((m) => (m.id === id ? { ...m, is_starred: starred } : m)));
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
      } catch (err) {
        toast.error(`更新星标状态失败：${String(err)}`);
        await refreshMessages();
        await refreshDetailIfVisible([id]);
      }
    },
    [refreshMessages, refreshDetailIfVisible],
  );

  const handleToggleRead = useCallback(
    async (id: string, read: boolean) => {
      const targetMsg =
        messages.find((m) => m.id === id) ??
        (detail?.header.id === id ? detail.header : tabDetails[id]?.header) ??
        null;
      const delta = targetMsg && targetMsg.is_read !== read ? (read ? -1 : 1) : 0;

      setMessages((prev) => prev.map((m) => (m.id === id ? { ...m, is_read: read } : m)));
      setDetail((prev) =>
        prev && prev.header.id === id ? { ...prev, header: { ...prev.header, is_read: read } } : prev,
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
      } catch (err) {
        toast.error(`更新已读状态失败：${String(err)}`);
        if (targetMsg) {
          await refreshAccountFolders(targetMsg.account_id);
        }
        await refreshMessages();
        await refreshDetailIfVisible([id]);
      }
    },
    [messages, detail, tabDetails, refreshAccountFolders, refreshMessages, refreshDetailIfVisible],
  );

  const handleToggleLabel = useCallback(
    async (messageIds: string[], labelName: string, attach: boolean) => {
      try {
        await api.setMessagesLabel(messageIds, labelName, attach);
        await Promise.all([refreshMessages(), refreshShellAndAccounts(), refreshDetailIfVisible(messageIds)]);
        toast.success(attach ? `已添加标签「${labelName}」` : `已移除标签「${labelName}」`);
      } catch (err) {
        toast.error(`更新标签失败：${String(err)}`);
      }
    },
    [refreshMessages, refreshShellAndAccounts, refreshDetailIfVisible],
  );

  const handleMoveRole = useCallback(
    async (ids: string[], role: "archive" | "trash" | "junk") => {
      if (ids.length === 0) return;
      const folderMap = new Map<string, string>();
      for (const m of messages) folderMap.set(m.id, m.folder_id);
      if (detail) folderMap.set(detail.header.id, detail.header.folder_id);
      for (const td of Object.values(tabDetails)) {
        folderMap.set(td.header.id, td.header.folder_id);
      }
      const originals = ids
        .map((id) => {
          const folder_id = folderMap.get(id);
          return folder_id ? { message_id: id, folder_id } : null;
        })
        .filter((x): x is { message_id: string; folder_id: string } => x !== null);

      try {
        await api.moveMessagesToRole(ids, role);
        setCheckedIds(new Set());
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        const label = role === "archive" ? "归档" : role === "junk" ? "垃圾邮件" : "已删除";
        toast(`已移至${label}（${ids.length} 封）`, {
          action: {
            label: "撤销",
            onClick: () => {
              const restoreOp =
                originals.length > 0
                  ? api.restoreMessagesToFolders(originals)
                  : api.moveMessagesToRole(ids, "inbox");
              void restoreOp
                .then(() => Promise.all([refreshMessages(), refreshShellAndAccounts()]))
                .catch((err) => toast.error(`撤销移动失败：${String(err)}`));
            },
          },
        });
      } catch (err) {
        toast.error(`移动邮件失败：${String(err)}`);
      }
    },
    [messages, detail, tabDetails, refreshMessages, refreshShellAndAccounts],
  );

  const handleBulkSetFlags = useCallback(
    async (ids: string[], isRead?: boolean, isStarred?: boolean) => {
      if (ids.length === 0) return;
      try {
        await api.setMessageFlags(ids, isRead, isStarred);
        setCheckedIds(new Set());
        await Promise.all([refreshMessages(), refreshShellAndAccounts(), refreshDetailIfVisible(ids)]);
        if (isRead !== undefined) {
          toast.success(isRead ? `已将 ${ids.length} 封标为已读` : `已将 ${ids.length} 封标为未读`);
        } else if (isStarred !== undefined) {
          toast.success(isStarred ? `已为 ${ids.length} 封加星标` : `已取消 ${ids.length} 封星标`);
        }
      } catch (err) {
        toast.error(`批量更新状态失败：${String(err)}`);
      }
    },
    [refreshMessages, refreshShellAndAccounts, refreshDetailIfVisible],
  );

  const handleRejectSender = useCallback(
    async (msg: MessageHeader) => {
      const sender = msg.from_addr.trim().toLowerCase();
      if (!sender) return;
      try {
        await api.upsertFilter({
          name: `拒收发件人：${sender}`,
          enabled: true,
          match_mode: "all",
          account_id: msg.account_id,
          conditions: [{ field: "from", op: "contains", value: sender }],
          actions: [{ type: "move_to_junk" }],
          stop_processing: true,
        });
        const report = await api.runFiltersOnFolder(msg.folder_id, null, false);
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        toast.success(`已添加拒收规则「${sender}」，并将 ${report.matched} 封邮件移入垃圾邮件`);
      } catch (err) {
        toast.error(`拒收发件人失败：${String(err)}`);
      }
    },
    [refreshMessages, refreshShellAndAccounts],
  );

  const handleMoveToFolder = useCallback(
    async (ids: string[], targetFolderId: string) => {
      if (ids.length === 0) return;
      const folderMap = new Map<string, string>();
      for (const m of messages) folderMap.set(m.id, m.folder_id);
      if (detail) folderMap.set(detail.header.id, detail.header.folder_id);
      for (const td of Object.values(tabDetails)) {
        folderMap.set(td.header.id, td.header.folder_id);
      }
      const originals = ids
        .map((id) => {
          const folder_id = folderMap.get(id);
          return folder_id ? { message_id: id, folder_id } : null;
        })
        .filter((x): x is { message_id: string; folder_id: string } => x !== null);

      const targetName = allFolders.find((f) => f.id === targetFolderId)?.display_name ?? "目标文件夹";
      try {
        const moved = await api.moveMessagesToFolder(ids, targetFolderId);
        if (moved === 0) {
          toast.info("未移动跨账户或同目录邮件");
          return;
        }
        setCheckedIds(new Set());
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
        toast(`已移至「${targetName}」（${moved} 封）`, {
          action:
            originals.length > 0
              ? {
                  label: "撤销",
                  onClick: () => {
                    void api
                      .restoreMessagesToFolders(originals)
                      .then(() => Promise.all([refreshMessages(), refreshShellAndAccounts()]))
                      .catch((err) => toast.error(`撤销移动失败：${String(err)}`));
                  },
                }
              : undefined,
        });
      } catch (err) {
        toast.error(`移动邮件失败：${String(err)}`);
      }
    },
    [messages, detail, tabDetails, allFolders, refreshMessages, refreshShellAndAccounts],
  );

  const handleCreateFolder = useCallback(
    async (accountId: string, name: string, parentFolderId?: string | null) => {
      const created = await api.createFolder(accountId, name, parentFolderId);
      toast.success(`已创建文件夹「${created.display_name}」`);
      await refreshShellAndAccounts();
      return created;
    },
    [refreshShellAndAccounts],
  );

  const handleRenameFolder = useCallback(
    async (folderId: string, newName: string) => {
      const updated = await api.renameFolder(folderId, newName);
      toast.success(`已重命名为「${updated.display_name}」`);
      await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
      return updated;
    },
    [refreshShellAndAccounts, refreshMessages],
  );

  const handleDeleteFolder = useCallback(
    async (folderId: string) => {
      const removed = await api.deleteFolder(folderId);
      if (activeFolderId === folderId) {
        setActiveFolderId(null);
        setSpecialView("all");
      }
      toast.success(`已删除文件夹${removed > 0 ? `（含 ${removed} 封邮件）` : ""}`);
      await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
    },
    [activeFolderId, refreshShellAndAccounts, refreshMessages],
  );

  const handleMarkFolderAllRead = useCallback(
    async (folderId: string) => {
      try {
        const count = await api.markFolderAllRead(folderId);
        toast.success(count > 0 ? `已将 ${count} 封未读邮件标为已读` : "该文件夹暂无未读邮件");
        await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
      } catch (err) {
        toast.error(`全部标为已读失败：${String(err)}`);
      }
    },
    [refreshShellAndAccounts, refreshMessages],
  );

  const handleEmptyTrashFolder = useCallback(
    async (folderId: string) => {
      const count = await api.emptyTrashFolder(folderId);
      toast.success(`已清空废纸篓（永久删除 ${count} 封）`);
      await Promise.all([refreshShellAndAccounts(), refreshMessages()]);
    },
    [refreshShellAndAccounts, refreshMessages],
  );

  const handleDeletePermanently = useCallback(
    async (ids: string[]) => {
      if (ids.length === 0) return;
      try {
        await api.deleteMessagesPermanently(ids);
        setCheckedIds((prev) => {
          const next = new Set(prev);
          for (const id of ids) next.delete(id);
          return next;
        });
        toast.success(`已永久删除（${ids.length} 封）`);
        await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
      } catch (err) {
        toast.error(`彻底删除失败：${String(err)}`);
      }
    },
    [refreshMessages, refreshShellAndAccounts],
  );

  const handleTrustSender = useCallback(async (addr: string) => {
    try {
      const next = await api.trustRemoteSender(addr);
      setTrustedSenders(next);
      toast.success(`已信任发件人 ${addr}`);
    } catch (err) {
      toast.error(`添加信任发件人失败：${String(err)}`);
    }
  }, []);

  const handleUntrustSender = useCallback(async (addr: string) => {
    try {
      const next = await api.untrustRemoteSender(addr);
      setTrustedSenders(next);
      toast.success(`已移除信任发件人 ${addr}`);
    } catch (err) {
      toast.error(`移除信任发件人失败：${String(err)}`);
    }
  }, []);

  const handleQuickSend = useCallback(
    async (msg: RenderedMessage, text: string) => {
      const imapAcct =
        accounts.find((a) => a.id === msg.header.account_id && a.kind === "imap") ??
        accounts.find((a) => a.kind === "imap");
      if (!imapAcct) {
        toast.error("请先添加有效的 IMAP/SMTP 发件账户");
        throw new Error("no imap account");
      }
      const references = Array.from(
        new Set([
          ...(msg.header.references ?? []),
          ...(msg.header.rfc_message_id ? [msg.header.rfc_message_id] : []),
        ]),
      );
      const res = await api.sendEmail({
        account_id: imapAcct.id,
        to: [msg.reply_to?.trim() || msg.header.from_addr],
        subject: buildReplySubject(msg.header.subject, "reply"),
        text_body: text,
        in_reply_to: msg.header.rfc_message_id,
        references,
        draft_id: `qr_${msg.header.id}`,
      });
      toast.success(res.mode === "demo" ? "演示模式：快速回复已模拟发送" : "快速回复已发送");
      if (res.warning) {
        toast.warning(res.warning);
      }
      await refreshMessages();
    },
    [accounts, refreshMessages],
  );

  const handleSyncActive = useCallback(async () => {
    const targetId = activeAccountId ?? accounts.find((a) => a.kind === "imap")?.id ?? null;
    if (!targetId) {
      toast.info("尚未配置在线 IMAP 账户");
      return;
    }
    setSyncing(true);
    try {
      const res = await api.syncAccount(targetId);
      const filterNote = res.filters_matched > 0 ? `，规则命中 ${res.filters_matched} 封` : "";
      toast.success(`同步完成：扫描 ${res.folders_synced} 个文件夹，拉取 ${res.messages_fetched} 封${filterNote}`);
      await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
    } catch (err) {
      toast.error(`同步失败：${String(err)}`);
    } finally {
      setSyncing(false);
    }
  }, [activeAccountId, accounts, refreshMessages, refreshShellAndAccounts]);

  const handleDeleteDraft = useCallback(
    async (draftId: string) => {
      try {
        await api.deleteDraft(draftId);
        toast.success("已删除草稿");
        await refreshMessages();
      } catch (err) {
        toast.error(`删除草稿失败：${String(err)}`);
      }
    },
    [refreshMessages],
  );

  const handleRebuildIndex = useCallback(async () => {
    try {
      const st = await api.rebuildIndex();
      toast.success(`已重建邮件索引（共 ${st.imported} 封）`);
      await Promise.all([refreshMessages(), refreshShellAndAccounts()]);
    } catch (err) {
      toast.error(`重建索引失败：${String(err)}`);
    }
  }, [refreshMessages, refreshShellAndAccounts]);

  const toggleCheck = useCallback((id: string) => {
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const refreshSignatures = useCallback(async () => {
    try {
      const list = await api.listSignatures();
      setSignatures(list);
    } catch {
      // ignore transient errors
    }
  }, []);

  return {
    status,
    accounts,
    foldersByAccount,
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
    setSearchInput,
    toggleOperatorChip,
    isDraftsView,
    messages,
    threads,
    totalMessages,
    hasMoreMessages,
    loadingMessages,
    messagesError,
    loadingMore,
    drafts,
    labelsByMsg,
    trustedSenders,
    signaturesByAccount,
    signatures,
    refreshSignatures,
    selectedId,
    setSelectedId,
    checkedIds,
    setCheckedIds,
    toggleCheck,
    detail,
    loadingDetail,
    detailError,
    tabDetails,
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
    handleSyncActive,
    handleDeleteDraft,
    handleRebuildIndex,
  };
}

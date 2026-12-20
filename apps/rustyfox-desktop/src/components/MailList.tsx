import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  ChevronDown,
  ChevronRight,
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
import { formatShortDate } from "../utils/mail";

interface MailListProps {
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
  onRetryMessages: () => Promise<void>;
}

type DisplayRow =
  | { kind: "group"; id: string; label: string }
  | { kind: "draft"; id: string; draft: Draft }
  | { kind: "thread"; id: string; thread: ThreadSummary; itemIndex: number }
  | { kind: "thread_child"; id: string; msg: MessageHeader; threadId: string }
  | { kind: "message"; id: string; msg: MessageHeader; itemIndex: number };

function dateGroupLabel(ts: number): string {
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfYesterday = startOfToday - 86_400_000;
  const dayOfWeek = (now.getDay() + 6) % 7; // Monday = 0
  const startOfWeek = startOfToday - dayOfWeek * 86_400_000;
  const ms = ts * 1000;
  if (ms >= startOfToday) return "今天";
  if (ms >= startOfYesterday) return "昨天";
  if (ms >= startOfWeek) return "本周";
  return "更早";
}

export function MailList({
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
  onRetryMessages,
}: MailListProps) {
  const listScrollRef = useRef<HTMLDivElement | null>(null);
  const lastAnchorIndexRef = useRef<number | null>(null);
  const [expandedThreads, setExpandedThreads] = useState<Record<string, MessageHeader[]>>({});
  const [loadingThreadId, setLoadingThreadId] = useState<string | null>(null);

  // Reset expanded thread sub-lists when switching folder/mode/sort
  useEffect(() => {
    setExpandedThreads({});
    lastAnchorIndexRef.current = null;
  }, [activeFolderLabel, conversationMode, mailSort, isDraftsView]);

  const showDateGroups = !isDraftsView && (mailSort === "date_desc" || mailSort === "date_asc");

  const displayRows: DisplayRow[] = useMemo(() => {
    if (isDraftsView) {
      return drafts.map((d) => ({ kind: "draft", id: d.id, draft: d }));
    }
    const rows: DisplayRow[] = [];
    let lastGroup = "";
    if (conversationMode) {
      threads.forEach((t, idx) => {
        if (showDateGroups) {
          const grp = dateGroupLabel(t.latest_message.date_ts);
          if (grp !== lastGroup) {
            lastGroup = grp;
            rows.push({ kind: "group", id: `grp_${grp}_${idx}`, label: grp });
          }
        }
        rows.push({ kind: "thread", id: `thr_${t.thread_id}`, thread: t, itemIndex: idx });
        const children = expandedThreads[t.thread_id];
        if (children && children.length > 0) {
          for (const child of children) {
            rows.push({
              kind: "thread_child",
              id: `ch_${t.thread_id}_${child.id}`,
              msg: child,
              threadId: t.thread_id,
            });
          }
        }
      });
      return rows;
    }

    messages.forEach((m, idx) => {
      if (showDateGroups) {
        const grp = dateGroupLabel(m.date_ts);
        if (grp !== lastGroup) {
          lastGroup = grp;
          rows.push({ kind: "group", id: `grp_${grp}_${idx}`, label: grp });
        }
      }
      rows.push({ kind: "message", id: m.id, msg: m, itemIndex: idx });
    });
    return rows;
  }, [isDraftsView, drafts, conversationMode, threads, messages, showDateGroups, expandedThreads]);

  const rowEstimate = density === "compact" ? 46 : 74;

  const virtualizer = useVirtualizer({
    count: displayRows.length,
    getScrollElement: () => listScrollRef.current,
    estimateSize: (index) => {
      const row = displayRows[index];
      if (!row) return rowEstimate;
      if (row.kind === "group") return 26;
      if (row.kind === "thread_child") return density === "compact" ? 38 : 48;
      return rowEstimate;
    },
    overscan: 8,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [density, displayRows.length, virtualizer]);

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
      lastVirtualIndex >= 0 &&
      lastVirtualIndex >= displayRows.length - 15
    ) {
      void onLoadMore();
    }
  }, [isDraftsView, hasMoreMessages, loadingMore, lastVirtualIndex, displayRows.length, onLoadMore]);

  const handleToggleThreadExpand = useCallback(async (threadId: string) => {
    if (expandedThreads[threadId]) {
      setExpandedThreads((prev) => {
        const next = { ...prev };
        delete next[threadId];
        return next;
      });
      return;
    }
    setLoadingThreadId(threadId);
    try {
      const children = await api.listThreadHeaders(threadId);
      setExpandedThreads((prev) => ({ ...prev, [threadId]: children }));
    } catch (err) {
      toast.error(`展开会话子邮件失败：${String(err)}`);
    } finally {
      setLoadingThreadId((cur) => (cur === threadId ? null : cur));
    }
  }, [expandedThreads]);

  const handleCheckboxRangeClick = useCallback(
    (itemIndex: number, idsForRow: string[], shiftKey: boolean) => {
      if (shiftKey && lastAnchorIndexRef.current !== null) {
        const start = Math.min(lastAnchorIndexRef.current, itemIndex);
        const end = Math.max(lastAnchorIndexRef.current, itemIndex);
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
    [checkedIds, conversationMode, threads, messages, onSetCheckedIds, onToggleCheck],
  );

  const handleSelectAllInList = useCallback(() => {
    if (isDraftsView) return;
    const allIds = conversationMode
      ? threads.flatMap((t) => t.message_ids)
      : messages.map((m) => m.id);
    if (allIds.length === 0) return;
    onSetCheckedIds(new Set(allIds));
    toast.success(`已全选当前列表 ${allIds.length} 封邮件`);
  }, [isDraftsView, conversationMode, threads, messages, onSetCheckedIds]);

  const rawItemCount = isDraftsView ? drafts.length : conversationMode ? threads.length : messages.length;

  return (
    <section
      className="rf-list-pane"
      aria-label="邮件列表"
      onKeyDown={(e) => {
        const t = e.target as HTMLElement | null;
        if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable)) {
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
              ? `${drafts.length} 份`
              : rawItemCount < totalMessages
                ? `${rawItemCount}/${totalMessages}`
                : conversationMode
                  ? `${totalMessages} 会话`
                  : `${totalMessages} 封`}
          </span>
        </div>

        {!isDraftsView && (
          <div style={{ display: "flex", alignItems: "center", gap: 4, flexShrink: 0 }}>
            <button
              type="button"
              className={`rf-chip${conversationMode ? " active" : ""}`}
              aria-pressed={conversationMode}
              onClick={onToggleConversationMode}
              title={conversationMode ? "当前为会话聚合模式，点击切回单封列表" : "切换为会话聚合模式"}
              style={{ display: "inline-flex", alignItems: "center", gap: 3, height: 22 }}
            >
              <MessagesSquare size={11} />
              <span>{conversationMode ? "会话" : "单封"}</span>
            </button>
            <select
              className="rf-list-sort-select"
              value={mailSort}
              onChange={(e) => onSetMailSort(e.target.value as MailSortBy)}
              aria-label="邮件列表排序"
              title="排序方式"
            >
              <option value="date_desc">最新优先</option>
              <option value="date_asc">最早优先</option>
              <option value="from_asc">按发件人</option>
              <option value="subject_asc">按主题</option>
              <option value="size_desc">按大小</option>
            </select>
          </div>
        )}
      </div>

      {!isDraftsView && (
        <div className="rf-filter-chips">
          <button
            type="button"
            className={`rf-chip${searchInput.includes("is:unread") ? " active" : ""}`}
            aria-pressed={searchInput.includes("is:unread")}
            onClick={() => onToggleOperatorChip("is:unread")}
          >
            未读
          </button>
          <button
            type="button"
            className={`rf-chip${searchInput.includes("has:attachment") ? " active" : ""}`}
            aria-pressed={searchInput.includes("has:attachment")}
            onClick={() => onToggleOperatorChip("has:attachment")}
          >
            含附件
          </button>
          <button
            type="button"
            className={`rf-chip${searchInput.includes("is:starred") ? " active" : ""}`}
            aria-pressed={searchInput.includes("is:starred")}
            onClick={() => onToggleOperatorChip("is:starred")}
          >
            星标
          </button>
        </div>
      )}

      {checkedIds.size > 0 && !isDraftsView && (
        <div className="rf-bulk-bar" style={{ flexWrap: "wrap", gap: 4 }}>
          <span className="tabular" style={{ fontSize: 11.5 }}>
            已选 {checkedIds.size} 封
          </span>
          <div style={{ display: "flex", gap: 4, position: "relative", flexWrap: "wrap" }}>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title="批量标为已读"
              onClick={() => void onBulkSetFlags(Array.from(checkedIds), true, undefined)}
            >
              <MailOpen size={11} />
              <span>已读</span>
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title="批量标为未读"
              onClick={() => void onBulkSetFlags(Array.from(checkedIds), false, undefined)}
            >
              <Mail size={11} />
              <span>未读</span>
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title="批量加星标"
              onClick={() => void onBulkSetFlags(Array.from(checkedIds), undefined, true)}
            >
              <Star size={11} />
              <span>星标</span>
            </button>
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
              <span>贴标</span>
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
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              onClick={() => void onMoveRole(Array.from(checkedIds), "archive")}
            >
              归档
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              title="移至垃圾邮件"
              onClick={() => void onMoveRole(Array.from(checkedIds), "junk")}
            >
              <ShieldAlert size={11} />
              <span>垃圾</span>
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              onClick={() => void onMoveRole(Array.from(checkedIds), "trash")}
            >
              删除
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 22, padding: "0 6px", fontSize: 11 }}
              onClick={onClearChecked}
            >
              取消
            </button>
          </div>
        </div>
      )}

      {loadingMessages && rawItemCount === 0 ? (
        <div className="rf-empty-state" role="status" aria-live="polite">
          <div>正在加载邮件列表...</div>
        </div>
      ) : messagesError && rawItemCount === 0 ? (
        <div className="rf-empty-state" role="alert">
          <div style={{ color: "var(--status-danger)" }}>加载邮件列表失败：{messagesError}</div>
          <button type="button" className="rf-btn-secondary" onClick={() => void onRetryMessages()}>
            重试
          </button>
        </div>
      ) : rawItemCount === 0 ? (
        <div className="rf-empty-state">
          <div>{isDraftsView ? "草稿箱为空" : "当前视图暂无邮件"}</div>
          <div style={{ display: "flex", gap: 8 }}>
            <button
              type="button"
              className="rf-btn-primary"
              onClick={() => (isDraftsView ? onOpenCompose() : onOpenSingletonTab("accounts_archive", "accounts"))}
            >
              {isDraftsView ? "新建邮件" : "添加邮箱账户"}
            </button>
            {!isDraftsView && (
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => onOpenSingletonTab("accounts_archive", "archive")}
              >
                导入邮件归档
              </button>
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
                    htmlBody: d.html_body || `<p>${d.text_body}</p>`,
                    textBody: d.text_body,
                    inReplyTo: d.in_reply_to,
                    title: d.subject || "未命名草稿",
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
                      <span className="rf-mail-sender">[草稿] {d.to_addrs || "(未填收件人)"}</span>
                      <div className="rf-mail-time">
                        <span className="rf-mail-time-text tabular mono">{formatShortDate(d.updated_at)}</span>
                        <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onDeleteDraft(d.id)}
                            aria-label="删除草稿"
                            title="删除草稿"
                          >
                            <Trash2 size={12} />
                          </button>
                        </span>
                      </div>
                    </div>
                    <div className="rf-mail-subject">{d.subject || "(无主题)"}</div>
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
                    onContextMenu={(e) => {
                      e.preventDefault();
                      onOpenMailContextMenu(m, e.clientX, e.clientY);
                    }}
                  >
                    <div className="rf-mail-top">
                      <div className="rf-mail-sender-wrap">
                        {!m.is_read && <span className="rf-unread-dot" aria-label="未读" />}
                        <span className="rf-mail-sender" style={{ fontSize: 12 }}>
                          {m.from_name || m.from_addr}
                        </span>
                      </div>
                      <span className="rf-mail-time-text tabular mono">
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
                const t = row.thread;
                const m = t.latest_message;
                const isSelected = t.message_ids.includes(selectedId ?? "");
                const isChecked = t.message_ids.every((id) => checkedIds.has(id));
                const msgLabels = labelsByMsg[m.id] ?? [];
                const isExpanded = Boolean(expandedThreads[t.thread_id]);
                const participantsText =
                  t.participants.length > 0 ? t.participants.join(", ") : m.from_name || m.from_addr;

                return (
                  <div
                    key={row.id}
                    role="option"
                    aria-selected={isSelected}
                    tabIndex={0}
                    draggable
                    className={`rf-mail-row${isSelected ? " selected" : ""}${t.unread_count > 0 ? " unread" : ""}`}
                    style={{ height: `${vRow.size}px`, transform: `translateY(${vRow.start}px)` }}
                    onDragStart={(e) => {
                      const ids =
                        isChecked && checkedIds.size > 0
                          ? Array.from(checkedIds)
                          : t.message_ids;
                      e.dataTransfer.effectAllowed = "move";
                      e.dataTransfer.setData("text/plain", ids.join(","));
                      onDragStartMessages?.({
                        accountId: m.account_id,
                        folderId: m.folder_id,
                        ids,
                      });
                    }}
                    onDragEnd={() => onDragEndMessages?.()}
                    onClick={(e) => {
                      if (e.shiftKey) {
                        e.preventDefault();
                        handleCheckboxRangeClick(row.itemIndex, t.message_ids, true);
                        return;
                      }
                      lastAnchorIndexRef.current = row.itemIndex;
                      onSelectMessage(m);
                    }}
                    onDoubleClick={() => onOpenMessageTab(m.id, m.subject)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      onOpenMailContextMenu(m, e.clientX, e.clientY, t.message_ids);
                    }}
                  >
                    <div className="rf-mail-top">
                      <div className="rf-mail-sender-wrap">
                        <input
                          type="checkbox"
                          checked={isChecked}
                          onClick={(e) => {
                            e.stopPropagation();
                            handleCheckboxRangeClick(row.itemIndex, t.message_ids, e.shiftKey);
                          }}
                          onChange={() => {}}
                          aria-label={`选择会话 ${m.subject}`}
                        />
                        {t.thread_count > 1 && (
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 16, height: 16 }}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleToggleThreadExpand(t.thread_id);
                            }}
                            title={isExpanded ? "收起会话子邮件" : "展开会话子邮件"}
                            aria-label={isExpanded ? "收起会话子邮件" : "展开会话子邮件"}
                          >
                            {isExpanded ? <ChevronDown size={11} /> : <ChevronRight size={11} />}
                          </button>
                        )}
                        {t.unread_count > 0 && <span className="rf-unread-dot" aria-label="未读" />}
                        <span className="rf-mail-sender">{participantsText}</span>
                        {t.thread_count > 1 && (
                          <span className="rf-thread-count-badge mono tabular" title={`共 ${t.thread_count} 封邮件`}>
                            {loadingThreadId === t.thread_id ? "…" : t.thread_count}
                          </span>
                        )}
                      </div>

                      <div className="rf-mail-time">
                        <span className="rf-mail-time-text tabular mono">
                          {t.has_attachment && <Paperclip size={11} style={{ marginRight: 3 }} />}
                          {t.any_starred && <Star size={11} fill="#d97706" color="#d97706" style={{ marginRight: 3 }} />}
                          {formatShortDate(m.date_ts)}
                        </span>
                        <span className="rf-row-actions" onClick={(e) => e.stopPropagation()}>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onBulkSetFlags(t.message_ids, undefined, !t.any_starred)}
                            aria-label={t.any_starred ? "取消星标" : "加星标"}
                            title="整串星标"
                          >
                            <Star size={12} fill={t.any_starred ? "#d97706" : "none"} />
                          </button>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onMoveRole(t.message_ids, "archive")}
                            aria-label="归档整个会话"
                            title="归档整个会话 (E)"
                          >
                            <Archive size={12} />
                          </button>
                          <button
                            type="button"
                            className="rf-icon-btn"
                            style={{ width: 22, height: 22 }}
                            onClick={() => void onMoveRole(t.message_ids, "trash")}
                            aria-label="删除整个会话"
                            title="删除整个会话 (Del)"
                          >
                            <Trash2 size={12} />
                          </button>
                        </span>
                      </div>
                    </div>

                    <div className="rf-mail-subject-line">
                      <span className="rf-mail-subject">{m.subject}</span>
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
                    const ids =
                      checkedIds.has(m.id) && checkedIds.size > 0
                        ? messages
                            .filter((item) => checkedIds.has(item.id) && item.account_id === m.account_id)
                            .map((item) => item.id)
                        : [m.id];
                    const dragIds = ids.length > 0 ? ids : [m.id];
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/plain", dragIds.join(","));
                    onDragStartMessages?.({
                      accountId: m.account_id,
                      folderId: m.folder_id,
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
                        aria-label={`选择 ${m.subject}`}
                      />
                      {!m.is_read && <span className="rf-unread-dot" aria-label="未读" />}
                      <span className="rf-mail-sender">{m.from_name || m.from_addr}</span>
                    </div>

                    <div className="rf-mail-time">
                      <span className="rf-mail-time-text tabular mono">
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
                          aria-label={m.is_starred ? "取消星标" : "加星标"}
                          title="星标 (S)"
                        >
                          <Star size={12} fill={m.is_starred ? "#d97706" : "none"} />
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          style={{ width: 22, height: 22 }}
                          onClick={() => void onMoveRole([m.id], "archive")}
                          aria-label="归档"
                          title="归档 (E)"
                        >
                          <Archive size={12} />
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          style={{ width: 22, height: 22 }}
                          onClick={() => void onMoveRole([m.id], "trash")}
                          aria-label="删除"
                          title="删除 (Del)"
                        >
                          <Trash2 size={12} />
                        </button>
                      </span>
                    </div>
                  </div>

                  <div className="rf-mail-subject-line">
                    <span className="rf-mail-subject">{m.subject}</span>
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
                {loadingMore ? "加载中..." : `加载更多（已显示 ${rawItemCount} / ${totalMessages}）`}
              </button>
            </div>
          )}
        </div>
      )}
    </section>
  );
}

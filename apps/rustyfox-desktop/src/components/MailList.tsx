import { useEffect, useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Archive, Paperclip, Star, Tag, Trash2 } from "lucide-react";
import type {
  ComposeData,
  DensityMode,
  Draft,
  DragMessagesPayload,
  Label,
  LabelWithCounts,
  MessageHeader,
} from "../types";
import { formatShortDate } from "../utils/mail";

interface MailListProps {
  activeFolderLabel: string;
  isDraftsView: boolean;
  density: DensityMode;
  searchInput: string;
  messages: MessageHeader[];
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
  onToggleOperatorChip: (chip: string) => void;
  onToggleBulkLabelMenu: () => void;
  onCloseBulkLabelMenu: () => void;
  onToggleLabel: (messageIds: string[], labelName: string, attach: boolean) => Promise<void>;
  onMoveRole: (ids: string[], role: "archive" | "trash") => Promise<void>;
  onClearChecked: () => void;
  onToggleCheck: (id: string) => void;
  onSelectMessage: (msg: MessageHeader) => void;
  onOpenMessageTab: (messageId: string, subject: string) => void;
  onOpenMailContextMenu: (msg: MessageHeader, x: number, y: number) => void;
  onToggleStar: (id: string, starred: boolean) => Promise<void>;
  onOpenCompose: (init?: Partial<ComposeData> & { title?: string }) => void;
  onOpenDraft?: (draft: Draft) => void;
  onOpenSingletonTab: (
    kind: "filters_labels" | "mcp" | "accounts_archive" | "contacts",
    section?: "accounts" | "archive",
  ) => void;
  onDeleteDraft: (draftId: string) => Promise<void>;
  onDragStartMessages?: (payload: DragMessagesPayload) => void;
  onDragEndMessages?: () => void;
  onLoadMore: () => Promise<void>;
  onRetryMessages: () => Promise<void>;
}

export function MailList({
  activeFolderLabel,
  isDraftsView,
  density,
  searchInput,
  messages,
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
  onToggleOperatorChip,
  onToggleBulkLabelMenu,
  onCloseBulkLabelMenu,
  onToggleLabel,
  onMoveRole,
  onClearChecked,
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
  const listCount = isDraftsView ? drafts.length : messages.length;
  const rowEstimate = density === "compact" ? 46 : 74;

  const virtualizer = useVirtualizer({
    count: listCount,
    getScrollElement: () => listScrollRef.current,
    estimateSize: () => rowEstimate,
    overscan: 8,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [density, listCount, virtualizer]);

  useEffect(() => {
    scrollToIndexRef.current = (idx: number) => {
      if (idx >= 0 && idx < listCount) {
        virtualizer.scrollToIndex(idx, { align: "auto" });
      }
    };
    return () => {
      scrollToIndexRef.current = null;
    };
  }, [scrollToIndexRef, virtualizer, listCount]);

  const virtualItems = virtualizer.getVirtualItems();
  const lastVirtualIndex = virtualItems[virtualItems.length - 1]?.index ?? -1;

  useEffect(() => {
    if (
      !isDraftsView &&
      hasMoreMessages &&
      !loadingMore &&
      lastVirtualIndex >= 0 &&
      lastVirtualIndex >= messages.length - 15
    ) {
      void onLoadMore();
    }
  }, [isDraftsView, hasMoreMessages, loadingMore, lastVirtualIndex, messages.length, onLoadMore]);

  return (
    <section className="rf-list-pane" aria-label="邮件列表">
      <div className="rf-list-toolbar">
        <strong style={{ fontSize: 13 }}>{activeFolderLabel}</strong>
        <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
          {isDraftsView
            ? `${drafts.length} 份草稿`
            : messages.length < totalMessages
              ? `${messages.length} / ${totalMessages} 封`
              : `${totalMessages} 封`}
        </span>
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
        <div className="rf-bulk-bar">
          <span className="tabular">已选 {checkedIds.size} 封</span>
          <div style={{ display: "flex", gap: 4, position: "relative" }}>
            <button
              type="button"
              className="rf-btn-secondary"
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
                style={{ position: "absolute", top: 30, left: 0 }}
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
              onClick={() => void onMoveRole(Array.from(checkedIds), "archive")}
            >
              归档
            </button>
            <button
              type="button"
              className="rf-btn-secondary"
              onClick={() => void onMoveRole(Array.from(checkedIds), "trash")}
            >
              删除
            </button>
            <button type="button" className="rf-btn-secondary" onClick={onClearChecked}>
              取消
            </button>
          </div>
        </div>
      )}

      {loadingMessages && listCount === 0 ? (
        <div className="rf-empty-state" role="status" aria-live="polite">
          <div>正在加载邮件列表...</div>
        </div>
      ) : messagesError && listCount === 0 ? (
        <div className="rf-empty-state" role="alert">
          <div style={{ color: "var(--status-danger)" }}>加载邮件列表失败：{messagesError}</div>
          <button type="button" className="rf-btn-secondary" onClick={() => void onRetryMessages()}>
            重试
          </button>
        </div>
      ) : listCount === 0 ? (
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
              if (isDraftsView) {
                const d = drafts[vRow.index];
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

              const m = messages[vRow.index];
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
                  onClick={() => onSelectMessage(m)}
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
                        onClick={(e) => e.stopPropagation()}
                        onChange={() => onToggleCheck(m.id)}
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
                {loadingMore ? "加载中..." : `加载更多（已显示 ${messages.length} / ${totalMessages}）`}
              </button>
            </div>
          )}
        </div>
      )}
    </section>
  );
}

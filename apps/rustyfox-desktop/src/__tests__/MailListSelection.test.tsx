import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MailList } from "../components/MailList";
import { ReadingPane } from "../components/ReadingPane";
import {
  clearMultiSelection,
  createSelectionState,
  extendRangeByDelta,
  extendRangeSelection,
  moveActiveByDelta,
  moveActiveToEdge,
  selectAllLoaded,
  selectAllMatching,
  selectSingleRow,
  toggleRowSelection,
  type ListItemEntry,
} from "../hooks/listSelection";
import { useShortcuts } from "../hooks/useShortcuts";
import { I18nProvider } from "../i18n";
import type { MessageHeader, RenderedMessage, WorkspaceTab } from "../types";

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count, estimateSize }: { count: number; estimateSize: (i: number) => number }) => {
    let start = 0;
    const items = Array.from({ length: count }, (_, index) => {
      const size = estimateSize(index);
      const item = { key: index, index, start, size, end: start + size, lane: 0 };
      start += size;
      return item;
    });
    return {
      getVirtualItems: () => items,
      getTotalSize: () => start,
      scrollToIndex: vi.fn(),
      measure: vi.fn(),
    };
  },
}));

function makeMsg(idx: number): MessageHeader {
  return {
    id: `m${idx}`,
    account_id: "acc1",
    folder_id: "fld_inbox",
    imap_uid: idx,
    rfc_message_id: `<m${idx}@example.com>`,
    in_reply_to: null,
    references: [],
    thread_id: `thr_${idx}`,
    subject: `Subject ${idx}`,
    from_name: `Sender ${idx}`,
    from_addr: `sender${idx}@example.com`,
    to_addrs: "me@example.com",
    cc_addrs: "",
    date_ts: Math.floor(Date.now() / 1000) - idx * 60,
    snippet: `Snippet ${idx}`,
    is_read: true,
    is_starred: false,
    has_attachment: false,
    size_bytes: 512,
    eml_rel_path: `Mail/acc1/INBOX/2026-12/m${idx}.eml`,
    content_sha256: `sha_${idx}`,
    sync_state: "full",
    sender_auth: "unverifiable",
  };
}

function makeDetail(msg: MessageHeader): RenderedMessage {
  return {
    header: msg,
    text_body: `Body for ${msg.subject}`,
    sanitized_html: `<p>Body for ${msg.subject}</p>`,
    attachments: [],
    labels: [],
    thread: [],
    reply_to: null,
    one_click_unsubscribe_url: null,
    auth_info: null,
    warnings: [],
  };
}

const MESSAGES = [1, 2, 3, 4, 5].map(makeMsg);
const ITEMS: ListItemEntry[] = MESSAGES.map((m) => ({ key: m.id, ids: [m.id] }));

interface HarnessProps {
  totalMessages?: number;
  onOpenMessageTab: (id: string, subject: string) => void;
  onMoveRole: (ids: string[], role: "archive" | "trash" | "junk") => Promise<void>;
  onBulkQueryAction: (action: string, labelName?: string) => Promise<void>;
}

function SelectionHarness({
  totalMessages = MESSAGES.length,
  onOpenMessageTab,
  onMoveRole,
  onBulkQueryAction,
}: HarnessProps) {
  const [sel, setSel] = useState(() => createSelectionState("m1"));
  const scrollRef = useRef<((idx: number) => void) | null>(null);
  const activeMsg = MESSAGES.find((m) => m.id === sel.activeId) ?? MESSAGES[0];
  const activeDetail = activeMsg ? makeDetail(activeMsg) : null;
  const mailTab: WorkspaceTab = { id: "mail", kind: "mail", title: "邮件", closable: false };

  const handleMoveDelta = (delta: number, extend = false) => {
    setSel((prev) => (extend ? extendRangeByDelta(prev, ITEMS, delta) : moveActiveByDelta(prev, ITEMS, delta)));
  };
  const handleMoveEdge = (edge: "start" | "end", extend = false) => {
    setSel((prev) =>
      extend
        ? extendRangeSelection(prev, ITEMS, edge === "start" ? 0 : ITEMS.length - 1)
        : moveActiveToEdge(prev, ITEMS, edge),
    );
  };

  useShortcuts({
    activeTab: mailTab,
    activeTabId: "mail",
    tabs: [mailTab],
    shortcutScheme: "default",
    conversationMode: false,
    messages: MESSAGES,
    threads: [],
    listItems: ITEMS,
    selectedId: sel.activeId,
    checkedIds: sel.selectedIds,
    allMatchingSelected: sel.allMatchingSelected,
    labels: [],
    detail: activeDetail,
    tabDetails: {},
    hasModalOpen: false,
    onSelectTab: vi.fn(),
    onRequestCloseTab: vi.fn(),
    onOpenCompose: vi.fn(),
    onOpenMessageTab,
    onOpenSingletonTab: vi.fn(),
    onOpenSettings: vi.fn(),
    onToggleCmdk: vi.fn(),
    onDismissOverlays: vi.fn(),
    onToggleLayout: vi.fn(),
    onZoomFont: vi.fn(),
    onSyncActive: vi.fn(),
    onFocusSearch: vi.fn(),
    onSelectMessage: (id) => {
      const idx = ITEMS.findIndex((i) => i.key === id);
      if (idx >= 0) setSel((prev) => selectSingleRow(prev, ITEMS, idx));
    },
    onMoveActiveByDelta: handleMoveDelta,
    onMoveActiveToEdge: handleMoveEdge,
    onSelectAllLoaded: () => setSel((prev) => selectAllLoaded(prev, ITEMS)),
    onClearSelection: () => setSel((prev) => clearMultiSelection(prev)),
    onBulkQueryAction,
    onScrollToIndex: vi.fn(),
    onReplyAction: vi.fn(),
    onMoveRole: (ids, role) => onMoveRole(ids, role),
    onRequestPermanentDelete: vi.fn(),
    onToggleStar: vi.fn(),
    onToggleRead: vi.fn(),
    onSetCheckedIds: (next) => setSel((prev) => ({ ...prev, selectedIds: next, allMatchingSelected: false })),
    onToggleBulkLabelMenu: vi.fn(),
    onOpenSingleLabelMenu: vi.fn(),
    onOpenRawSource: vi.fn(),
  });

  return (
    <I18nProvider locale="zh-CN">
      <div style={{ display: "flex" }}>
        <MailList
          activeFolderLabel="收件箱"
          isDraftsView={false}
          density="comfortable"
          conversationMode={false}
          mailSort="date_desc"
          searchInput=""
          messages={MESSAGES}
          threads={[]}
          totalMessages={totalMessages}
          hasMoreMessages={totalMessages > MESSAGES.length}
          loadingMessages={false}
          messagesError={null}
          loadingMore={false}
          drafts={[]}
          labels={[]}
          labelsByMsg={{}}
          selectedId={sel.activeId}
          checkedIds={sel.selectedIds}
          allMatchingSelected={sel.allMatchingSelected}
          listItems={ITEMS}
          bulkLabelMenuOpen={false}
          scrollToIndexRef={scrollRef}
          onToggleConversationMode={vi.fn()}
          onSetMailSort={vi.fn()}
          onToggleOperatorChip={vi.fn()}
          onToggleBulkLabelMenu={vi.fn()}
          onCloseBulkLabelMenu={vi.fn()}
          onToggleLabel={vi.fn()}
          onMoveRole={onMoveRole}
          onBulkSetFlags={vi.fn()}
          onBulkQueryAction={onBulkQueryAction}
          onClearChecked={() => setSel((prev) => clearMultiSelection(prev))}
          onSetCheckedIds={(next) => setSel((prev) => ({ ...prev, selectedIds: next, allMatchingSelected: false }))}
          onToggleCheck={vi.fn()}
          onSelectRow={(idx) => setSel((prev) => selectSingleRow(prev, ITEMS, idx))}
          onToggleRowSelection={(idx) => setSel((prev) => toggleRowSelection(prev, ITEMS, idx))}
          onRangeSelectRow={(idx) => setSel((prev) => extendRangeSelection(prev, ITEMS, idx))}
          onMoveActiveByDelta={handleMoveDelta}
          onMoveActiveToEdge={handleMoveEdge}
          onSelectAllLoaded={() => setSel((prev) => selectAllLoaded(prev, ITEMS))}
          onSelectAllMatching={() => setSel((prev) => selectAllMatching(prev, ITEMS))}
          onSelectMessage={vi.fn()}
          onOpenMessageTab={onOpenMessageTab}
          onOpenMailContextMenu={vi.fn()}
          onToggleStar={vi.fn()}
          onOpenCompose={vi.fn()}
          onOpenSingletonTab={vi.fn()}
          onDeleteDraft={vi.fn()}
          onLoadMore={vi.fn()}
          onRetryMessages={vi.fn()}
        />
        <ReadingPane
          detail={activeDetail}
          allLabels={[]}
          trustedSenders={[]}
          resolvedTheme="light"
          fontSize={14}
          onZoom={vi.fn()}
          onSelectMessage={vi.fn()}
          onReply={vi.fn()}
          onMailto={vi.fn()}
          onQuickSend={vi.fn()}
          onTrustSender={vi.fn()}
          onToggleStar={vi.fn()}
          onToggleRead={vi.fn()}
          onToggleLabel={vi.fn()}
          onClickLabelFilter={vi.fn()}
          onMoveRole={vi.fn()}
          multiSelectCount={sel.selectedIds.size}
          allMatchingSelected={sel.allMatchingSelected}
          totalMatchingCount={totalMessages}
          loadedSelectCount={MESSAGES.length}
          onSelectAllMatching={() => setSel((prev) => selectAllMatching(prev, ITEMS))}
          onClearMultiSelection={() => setSel((prev) => clearMultiSelection(prev))}
          onBulkMoveRole={(role) => {
            if (sel.allMatchingSelected) {
              void onBulkQueryAction(role);
            } else {
              void onMoveRole(Array.from(sel.selectedIds), role);
            }
          }}
        />
      </div>
    </I18nProvider>
  );
}

afterEach(() => {
  cleanup();
});

describe("B1 + B2 MailList Selection Model & In-Place Bulk Bar", () => {
  it("keeps DOM focus synced with activeId (single Tab stop) so Enter after ArrowDown opens row 5, never stale row 3", () => {
    const onOpenMessageTab = vi.fn();
    const { container } = render(
      <SelectionHarness
        onOpenMessageTab={onOpenMessageTab}
        onMoveRole={vi.fn().mockResolvedValue(undefined)}
        onBulkQueryAction={vi.fn().mockResolvedValue(undefined)}
      />,
    );

    // Only a single row in the entire listbox has tabIndex=0.
    const tabbableRows = () =>
      Array.from(container.querySelectorAll<HTMLElement>('.rf-list-scroll [role="option"][tabindex="0"]'));
    expect(tabbableRows().map((el) => el.dataset.rowKey)).toEqual(["m1"]);

    // Click row 3 (m3)
    const row3 = container.querySelector<HTMLElement>('[data-row-key="m3"]')!;
    fireEvent.click(row3);
    expect(document.activeElement).toBe(row3);
    expect(tabbableRows().map((el) => el.dataset.rowKey)).toEqual(["m3"]);

    // Press ArrowDown twice -> active and DOM focus both move to row 5 (m5)
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    const row5 = container.querySelector<HTMLElement>('[data-row-key="m5"]')!;
    expect(document.activeElement).toBe(row5);
    expect(tabbableRows().map((el) => el.dataset.rowKey)).toEqual(["m5"]);

    // Press Enter -> opens row 5 (m5), never stale row 3!
    fireEvent.keyDown(document.activeElement!, { key: "Enter" });
    expect(onOpenMessageTab).toHaveBeenCalledTimes(1);
    expect(onOpenMessageTab).toHaveBeenCalledWith("m5", "Subject 5");
  });

  it("replaces filter bar in-place with fixed-height bulk bar and shows multi-select summary in ReadingPane", () => {
    const { container } = render(
      <SelectionHarness
        onOpenMessageTab={vi.fn()}
        onMoveRole={vi.fn().mockResolvedValue(undefined)}
        onBulkQueryAction={vi.fn().mockResolvedValue(undefined)}
      />,
    );

    // Initially filter chips are mounted inside .rf-list-subbar and no bulk bar exists.
    expect(container.querySelectorAll(".rf-list-subbar")).toHaveLength(1);
    expect(container.querySelector(".rf-filter-chips")).not.toBeNull();
    expect(container.querySelector(".rf-bulk-bar")).toBeNull();

    // Check row 1 checkbox -> bulk bar replaces filter bar in-place (still exactly 1 .rf-list-subbar!)
    const cb1 = screen.getByLabelText("选择 Subject 1");
    fireEvent.click(cb1);
    expect(container.querySelectorAll(".rf-list-subbar")).toHaveLength(1);
    expect(container.querySelector(".rf-filter-chips")).toBeNull();
    expect(container.querySelector(".rf-bulk-bar")).not.toBeNull();

    // Reading pane switches to multi-select summary instead of displaying an unrelated email.
    expect(screen.getByText("已选 1 封邮件")).toBeTruthy();

    // Esc clears selection and restores filter chips in-place.
    fireEvent.keyDown(window, { key: "Escape" });
    expect(container.querySelector(".rf-filter-chips")).not.toBeNull();
    expect(container.querySelector(".rf-bulk-bar")).toBeNull();
  });

  it("clears checked row A on plain-clicking row B so Delete targets ONLY row B", () => {
    const onMoveRole = vi.fn().mockResolvedValue(undefined);
    const { container } = render(
      <SelectionHarness
        onOpenMessageTab={vi.fn()}
        onMoveRole={onMoveRole}
        onBulkQueryAction={vi.fn().mockResolvedValue(undefined)}
      />,
    );

    // Check A (m1)
    fireEvent.click(screen.getByLabelText("选择 Subject 1"));
    expect(screen.getByText("已选 1 封邮件")).toBeTruthy();

    // Plain-click B (m2) -> clears multi-selection and activates B
    const row2 = container.querySelector<HTMLElement>('[data-row-key="m2"]')!;
    fireEvent.click(row2);
    expect(container.querySelector(".rf-bulk-bar")).toBeNull();

    // Press Delete -> deletes ONLY B (m2), NOT A (m1)!
    fireEvent.keyDown(row2, { key: "Delete" });
    expect(onMoveRole).toHaveBeenCalledTimes(1);
    expect(onMoveRole).toHaveBeenCalledWith(["m2"], "trash");
  });

  it("supports Ctrl+A -> Select all N matching messages executed via backend bulk query", () => {
    const onBulkQueryAction = vi.fn().mockResolvedValue(undefined);
    const { container } = render(
      <SelectionHarness
        totalMessages={3240}
        onOpenMessageTab={vi.fn()}
        onMoveRole={vi.fn().mockResolvedValue(undefined)}
        onBulkQueryAction={onBulkQueryAction}
      />,
    );

    const row1 = container.querySelector<HTMLElement>('[data-row-key="m1"]')!;
    fireEvent.click(row1);
    fireEvent.keyDown(row1, { key: "a", ctrlKey: true });

    // Offers "Select all 3240" in bulk bar and ReadingPane
    const expandBtn = screen.getByText("全选 3240 封");
    fireEvent.click(expandBtn);
    expect(screen.getByText("已选全部 3240 封匹配邮件")).toBeTruthy();

    // Press Delete -> calls backend bulkActionByQuery("trash") without shipping 3240 IDs
    fireEvent.keyDown(window, { key: "Delete" });
    expect(onBulkQueryAction).toHaveBeenCalledWith("trash");
  });
});

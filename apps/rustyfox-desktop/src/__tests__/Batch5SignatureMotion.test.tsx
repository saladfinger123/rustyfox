import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MailList } from "../components/MailList";
import { I18nProvider } from "../i18n";
import {
  animateEnvelopeUnfold,
  animateFolderAbsorb,
  attachStackedDragImage,
  launchSendEnvelopeFlight,
} from "../motion/signatureMotion";
import type { MessageHeader } from "../types";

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

function makeMsg(id: string): MessageHeader {
  return {
    id,
    account_id: "acc-1",
    folder_id: "fld-inbox",
    imap_uid: 1,
    rfc_message_id: `<${id}@example.com>`,
    in_reply_to: null,
    references: [],
    thread_id: `thr-${id}`,
    from_name: "Alice",
    from_addr: "alice@example.com",
    to_addrs: "me@example.com",
    cc_addrs: "",
    subject: "Last Inbox Mail",
    snippet: "Body preview",
    date_ts: Math.floor(Date.UTC(2026, 4, 1, 10, 0) / 1000),
    is_read: true,
    is_starred: false,
    has_attachment: false,
    size_bytes: 512,
    eml_rel_path: `Mail/acc-1/INBOX/2026-05/${id}.eml`,
    content_sha256: `sha-${id}`,
    sync_state: "full",
    sender_auth: "unverifiable",
  };
}

function makeBaseMailListProps(messages: MessageHeader[]) {
  return {
    activeFolderLabel: "收件箱",
    isInboxView: true,
    isDraftsView: false,
    density: "comfortable" as const,
    conversationMode: false,
    mailSort: "date_desc" as const,
    searchInput: "",
    messages,
    threads: [],
    totalMessages: messages.length,
    hasMoreMessages: false,
    loadingMessages: false,
    messagesError: null,
    loadingMore: false,
    drafts: [],
    labels: [],
    labelsByMsg: {},
    selectedId: messages[0]?.id ?? null,
    checkedIds: new Set<string>(),
    allMatchingSelected: false,
    listItems: messages.map((m) => ({ key: m.id, ids: [m.id] })),
    bulkLabelMenuOpen: false,
    scrollToIndexRef: { current: null },
    onToggleConversationMode: vi.fn(),
    onSetMailSort: vi.fn(),
    onToggleOperatorChip: vi.fn(),
    onToggleBulkLabelMenu: vi.fn(),
    onCloseBulkLabelMenu: vi.fn(),
    onToggleLabel: vi.fn(),
    onMoveRole: vi.fn(),
    onBulkSetFlags: vi.fn(),
    onBulkQueryAction: vi.fn(),
    onClearChecked: vi.fn(),
    onSetCheckedIds: vi.fn(),
    onToggleCheck: vi.fn(),
    onSelectRow: vi.fn(),
    onToggleRowSelection: vi.fn(),
    onRangeSelectRow: vi.fn(),
    onMoveActiveByDelta: vi.fn(),
    onMoveActiveToEdge: vi.fn(),
    onSelectAllLoaded: vi.fn(),
    onSelectAllMatching: vi.fn(),
    onSelectMessage: vi.fn(),
    onOpenMessageTab: vi.fn(),
    onOpenMailContextMenu: vi.fn(),
    onToggleStar: vi.fn(),
    onOpenCompose: vi.fn(),
    onOpenSingletonTab: vi.fn(),
    onDeleteDraft: vi.fn(),
    onLoadMore: vi.fn(),
    onRetryMessages: vi.fn(),
  };
}

describe("Batch 5 — C5 Signature Motion", () => {
  beforeEach(() => {
    document.documentElement.setAttribute("data-motion", "full");
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    document.querySelectorAll(".rf-send-flight, .rf-drag-stack-ghost").forEach((n) => n.remove());
  });

  it("C5: launchSendEnvelopeFlight flies folded envelope to Sent folder, cleans up, and respects reduced/off", async () => {
    const sentBtn = document.createElement("button");
    sentBtn.setAttribute("data-folder-role", "sent");
    sentBtn.setAttribute("data-account-id", "acc-1");
    document.body.appendChild(sentBtn);
    vi.spyOn(sentBtn, "getBoundingClientRect").mockReturnValue({
      left: 20,
      top: 180,
      width: 160,
      height: 28,
      right: 180,
      bottom: 208,
      x: 20,
      y: 180,
      toJSON: () => ({}),
    });

    const resolvers: Array<() => void> = [];
    const mockAnimate = vi.fn().mockImplementation(() => {
      let resolveFinish!: () => void;
      const finished = new Promise<void>((resolve) => {
        resolveFinish = resolve;
      });
      resolvers.push(resolveFinish);
      return { finished, cancel: vi.fn() };
    });
    Object.defineProperty(HTMLElement.prototype, "animate", {
      configurable: true,
      writable: true,
      value: mockAnimate,
    });

    const launched = launchSendEnvelopeFlight({ accountId: "acc-1", motionMode: "full" });
    expect(launched).toBe(true);
    expect(document.querySelector(".rf-send-flight")).not.toBeNull();

    // Finish flight -> overlay removed and Sent folder receives absorb settle animation
    resolvers.splice(0).forEach((r) => r());
    await waitFor(() => {
      expect(document.querySelector(".rf-send-flight")).toBeNull();
    });
    expect(mockAnimate).toHaveBeenCalledTimes(2); // 1 flight + 1 folder absorb

    // Reduced mode skips flight overlay but still does subtle folder absorb
    const launchedReduced = launchSendEnvelopeFlight({ accountId: "acc-1", motionMode: "reduced" });
    expect(launchedReduced).toBe(false);
    expect(document.querySelector(".rf-send-flight")).toBeNull();
    expect(mockAnimate).toHaveBeenCalledTimes(3);

    // Off mode does nothing
    const launchedOff = launchSendEnvelopeFlight({ accountId: "acc-1", motionMode: "off" });
    expect(launchedOff).toBe(false);
    expect(mockAnimate).toHaveBeenCalledTimes(3);

    sentBtn.remove();
  });

  it("C5: animateEnvelopeUnfold and animateFolderAbsorb respect off mode", () => {
    const el = document.createElement("div");
    const mockAnimate = vi.fn().mockReturnValue({ finished: Promise.resolve(), cancel: vi.fn() });
    el.animate = mockAnimate;

    animateEnvelopeUnfold(el, "full");
    animateFolderAbsorb(el, "full");
    expect(mockAnimate).toHaveBeenCalledTimes(2);

    animateEnvelopeUnfold(el, "off");
    animateFolderAbsorb(el, "off");
    expect(mockAnimate).toHaveBeenCalledTimes(2);
  });

  it("C5: InboxZeroFoxMark triggers ONLY on explicit user clear in loaded Inbox view, never on folder switch or F5 refresh", () => {
    // 1. Repro Finding 1: Start on non-empty custom folder (1 row), switch viewKey to Inbox
    // while stale rows still linger (loadedViewKey !== viewKey), then empty Inbox finishes loading.
    const { rerender, container } = render(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([makeMsg("m-contract")])}
          viewKey="acc-1:contracts"
          loadedViewKey="acc-1:contracts"
          isInboxView={false}
          motionMode="full"
        />
      </I18nProvider>,
    );
    expect(container.querySelector('[data-inbox-zero="true"]')).toBeNull();

    // viewKey switches to Inbox before rows are replaced (loadedViewKey still old)
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([makeMsg("m-contract")])}
          viewKey="acc-1:inbox"
          loadedViewKey="acc-1:contracts"
          isInboxView={true}
          motionMode="full"
        />
      </I18nProvider>,
    );
    // Empty Inbox finishes loading (no explicit clear intent)
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([])}
          viewKey="acc-1:inbox"
          loadedViewKey="acc-1:inbox"
          isInboxView={true}
          listMotionIntent={null}
          motionMode="full"
        />
      </I18nProvider>,
    );
    expect(container.querySelector('[data-inbox-zero="true"]')).toBeNull();

    // 2. Repro Finding 1 (F5 refresh): Inbox has 1 message, external API moves it, F5 refreshes to 0 with no clear intent
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([makeMsg("m-1")])}
          viewKey="acc-1:inbox"
          loadedViewKey="acc-1:inbox"
          isInboxView={true}
          listMotionIntent={null}
          motionMode="full"
        />
      </I18nProvider>,
    );
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([])}
          viewKey="acc-1:inbox"
          loadedViewKey="acc-1:inbox"
          isInboxView={true}
          listMotionIntent={null}
          motionMode="full"
        />
      </I18nProvider>,
    );
    expect(container.querySelector('[data-inbox-zero="true"]')).toBeNull();

    // 3. Explicit user clear in Inbox (same loadedViewKey === viewKey, 1 -> 0, totalMessages === 0, archive intent) -> triggers!
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([makeMsg("m-1")])}
          viewKey="acc-1:inbox"
          loadedViewKey="acc-1:inbox"
          isInboxView={true}
          listMotionIntent={null}
          motionMode="full"
        />
      </I18nProvider>,
    );
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([])}
          viewKey="acc-1:inbox"
          loadedViewKey="acc-1:inbox"
          isInboxView={true}
          listMotionIntent={{ seq: 42, kind: "archive", ids: ["m-1"] }}
          motionMode="full"
        />
      </I18nProvider>,
    );
    const iz = container.querySelector('[data-inbox-zero="true"]');
    expect(iz).not.toBeNull();
    expect(iz?.querySelector(".rf-inbox-zero-svg.is-animated")).not.toBeNull();

    // 4. Switching to another empty folder clears Inbox Zero mark
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([])}
          viewKey="acc-1:archive"
          loadedViewKey="acc-1:archive"
          isInboxView={false}
          motionMode="full"
        />
      </I18nProvider>,
    );
    expect(container.querySelector('[data-inbox-zero="true"]')).toBeNull();

    // 5. Explicit clear in a non-Inbox folder (1 -> 0) does NOT trigger Inbox Zero fox mark
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([makeMsg("m-2")])}
          viewKey="acc-1:archive"
          loadedViewKey="acc-1:archive"
          isInboxView={false}
          motionMode="full"
        />
      </I18nProvider>,
    );
    rerender(
      <I18nProvider locale="zh-CN">
        <MailList
          {...makeBaseMailListProps([])}
          viewKey="acc-1:archive"
          loadedViewKey="acc-1:archive"
          isInboxView={false}
          listMotionIntent={{ seq: 43, kind: "delete", ids: ["m-2"] }}
          motionMode="full"
        />
      </I18nProvider>,
    );
    expect(container.querySelector('[data-inbox-zero="true"]')).toBeNull();
  });

  it("C5: attachStackedDragImage builds stacked layers + count pill for multi-drag and cleans up", async () => {
    const setDragImage = vi.fn();
    const dt = { setDragImage } as unknown as DataTransfer;

    attachStackedDragImage(dt, { count: 4, label: "Quarterly Report", motionMode: "full" });
    expect(setDragImage).toHaveBeenCalledTimes(1);
    const ghostEl = setDragImage.mock.calls[0][0] as HTMLElement;
    expect(ghostEl.classList.contains("rf-drag-stack-ghost")).toBe(true);
    expect(ghostEl.querySelectorAll(".rf-drag-stack-layer").length).toBe(2);
    expect(ghostEl.querySelector(".rf-drag-stack-count")?.textContent).toBe("4");

    await waitFor(() => {
      expect(document.querySelector(".rf-drag-stack-ghost")).toBeNull();
    });

    // Off mode skips custom drag ghost
    attachStackedDragImage(dt, { count: 2, label: "Test", motionMode: "off" });
    expect(setDragImage).toHaveBeenCalledTimes(1);
  });
});

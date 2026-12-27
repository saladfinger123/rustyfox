import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  RollingNumber,
  triggerStarBurst,
  UndoCountdownRing,
} from "../motion/microInteractions";
import {
  animateDirectionalPanel,
  notifyReadingIframeThemeReady,
  runMessageTitleTransition,
  runThemeReveal,
} from "../motion/spatialTransitions";
import { MailList } from "../components/MailList";
import { I18nProvider } from "../i18n";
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

function makeMsg(id: string, subject: string, starred = false): MessageHeader {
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
    subject,
    snippet: "Sample preview body text",
    date_ts: Math.floor(Date.UTC(2026, 4, 1, 10, 0) / 1000),
    is_read: true,
    is_starred: starred,
    has_attachment: false,
    size_bytes: 1024,
    eml_rel_path: `Mail/acc-1/INBOX/2026-05/${id}.eml`,
    content_sha256: `sha-${id}`,
    sync_state: "full",
    sender_auth: "unverifiable",
  };
}

describe("Batch 4 — C3 Micro-Interactions & C4 Spatial Transitions", () => {
  beforeEach(() => {
    document.documentElement.setAttribute("data-motion", "full");
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
    document.querySelectorAll(".rf-star-burst").forEach((n) => n.remove());
    delete (document as unknown as { startViewTransition?: unknown }).startViewTransition;
  });

  it("C3: triggerStarBurst spawns 8 radial dots in full mode, cleans up on finish, and skips dots in reduced/off", async () => {
    const btn = document.createElement("button");
    btn.innerHTML = "<svg></svg>";
    document.body.appendChild(btn);
    vi.spyOn(btn, "getBoundingClientRect").mockReturnValue({
      left: 100,
      top: 50,
      width: 24,
      height: 24,
      right: 124,
      bottom: 74,
      x: 100,
      y: 50,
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
    Object.defineProperty(SVGElement.prototype, "animate", {
      configurable: true,
      writable: true,
      value: mockAnimate,
    });

    triggerStarBurst(btn, "full");
    const host = document.querySelector(".rf-star-burst");
    expect(host).not.toBeNull();
    expect(host?.querySelectorAll(".rf-star-burst-dot").length).toBe(8);

    resolvers.forEach((r) => r());
    await waitFor(() => {
      expect(document.querySelector(".rf-star-burst")).toBeNull();
    });

    // Reduced mode should NOT spawn burst dots
    triggerStarBurst(btn, "reduced");
    expect(document.querySelector(".rf-star-burst")).toBeNull();

    // Off mode should NOT spawn burst dots or call animate
    const beforeCalls = mockAnimate.mock.calls.length;
    triggerStarBurst(btn, "off");
    expect(document.querySelector(".rf-star-burst")).toBeNull();
    expect(mockAnimate.mock.calls.length).toBe(beforeCalls);

    btn.remove();
  });

  it("C3: RollingNumber animates upward on increment, downward on decrement, and stays idle on off", () => {
    const mockAnimate = vi.fn().mockReturnValue({ finished: Promise.resolve(), cancel: vi.fn() });
    Object.defineProperty(HTMLElement.prototype, "animate", {
      configurable: true,
      writable: true,
      value: mockAnimate,
    });

    const { rerender } = render(<RollingNumber value={3} />);
    expect(mockAnimate).not.toHaveBeenCalled();

    rerender(<RollingNumber value={4} />);
    expect(mockAnimate).toHaveBeenCalledTimes(1);
    const upFrames = mockAnimate.mock.calls[0][0] as Array<{ translate: string }>;
    expect(upFrames[0].translate).toBe("0px 9px");

    rerender(<RollingNumber value={2} />);
    expect(mockAnimate).toHaveBeenCalledTimes(2);
    const downFrames = mockAnimate.mock.calls[1][0] as Array<{ translate: string }>;
    expect(downFrames[0].translate).toBe("0px -9px");

    document.documentElement.setAttribute("data-motion", "off");
    rerender(<RollingNumber value={1} />);
    expect(mockAnimate).toHaveBeenCalledTimes(2);
  });

  it("C3: UndoCountdownRing renders SVG ring with custom duration CSS var", () => {
    const { container } = render(<UndoCountdownRing durationMs={8000} />);
    const svg = container.querySelector("svg.rf-undo-ring-svg") as SVGSVGElement | null;
    expect(svg).not.toBeNull();
    expect(svg?.style.getPropertyValue("--rf-ring-dur")).toBe("8000ms");
    expect(container.querySelectorAll("circle").length).toBe(2);
  });

  it("C4: runThemeReveal waits for visible iframe ready event and skips transition if >150ms timeout", async () => {
    const iframe = document.createElement("iframe");
    iframe.className = "rf-iframe-paper";
    document.body.appendChild(iframe);
    vi.spyOn(iframe, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      width: 600,
      height: 500,
      right: 600,
      bottom: 500,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    const skipTransition = vi.fn();
    const docAnimate = vi.fn();
    Object.defineProperty(document.documentElement, "animate", {
      configurable: true,
      writable: true,
      value: docAnimate,
    });

    (document as unknown as { startViewTransition: unknown }).startViewTransition = (
      cb: () => Promise<void>,
    ) => {
      const done = Promise.resolve().then(() => cb());
      return {
        ready: done,
        finished: done,
        skipTransition,
      };
    };

    // Case 1: iframe signals ready before timeout -> circular reveal runs
    const apply1 = vi.fn(() => {
      setTimeout(() => notifyReadingIframeThemeReady(), 5);
    });
    const res1 = await runThemeReveal({
      origin: { x: 800, y: 20 },
      motionMode: "full",
      applyTheme: apply1,
      timeoutMs: 150,
    });
    expect(apply1).toHaveBeenCalledTimes(1);
    expect(res1).toEqual({ usedReveal: true, timedOut: false });
    expect(skipTransition).not.toHaveBeenCalled();
    expect(docAnimate).toHaveBeenCalledTimes(1);

    // Case 2: iframe never signals ready -> exceeds timeout -> skipTransition fallback
    const apply2 = vi.fn();
    const res2 = await runThemeReveal({
      origin: { x: 800, y: 20 },
      motionMode: "full",
      applyTheme: apply2,
      timeoutMs: 30,
    });
    expect(apply2).toHaveBeenCalledTimes(1);
    expect(res2).toEqual({ usedReveal: false, timedOut: true });
    expect(skipTransition).toHaveBeenCalledTimes(1);

    // Case 3: reduced/off mode applies theme directly without view transition
    const apply3 = vi.fn();
    const res3 = await runThemeReveal({
      origin: { x: 800, y: 20 },
      motionMode: "reduced",
      applyTheme: apply3,
    });
    expect(apply3).toHaveBeenCalledTimes(1);
    expect(res3).toEqual({ usedReveal: false, timedOut: false });

    iframe.remove();
  });

  it("C4: runMessageTitleTransition assigns and clears viewTransitionName cleanly", async () => {
    const src = document.createElement("span");
    src.setAttribute("data-vt-msg-id", "m-42");
    document.body.appendChild(src);

    const dst = document.createElement("span");
    dst.setAttribute("data-vt-tab-msg-id", "m-42");
    vi.spyOn(dst, "getBoundingClientRect").mockReturnValue({
      left: 100,
      top: 6,
      width: 120,
      height: 20,
      right: 220,
      bottom: 26,
      x: 100,
      y: 6,
      toJSON: () => ({}),
    });

    let sawSrcName = "";
    let sawDstNameDuringTransition = "";
    let resolveFinished!: () => void;
    const finished = new Promise<void>((r) => {
      resolveFinished = r;
    });

    (document as unknown as { startViewTransition: unknown }).startViewTransition = (
      cb: () => void,
    ) => {
      sawSrcName = src.style.viewTransitionName;
      cb();
      sawDstNameDuringTransition = dst.style.viewTransitionName;
      return { finished };
    };

    const update = vi.fn(() => {
      document.body.appendChild(dst);
    });

    runMessageTitleTransition({
      messageId: "m-42",
      direction: "open",
      motionMode: "full",
      update,
    });

    expect(update).toHaveBeenCalledTimes(1);
    expect(sawSrcName).toBe("rf-msg-title");
    expect(sawDstNameDuringTransition).toBe("rf-msg-title");

    resolveFinished();
    await waitFor(() => {
      expect(src.style.viewTransitionName).toBe("");
      expect(dst.style.viewTransitionName).toBe("");
    });

    src.remove();
    dst.remove();
  });

  it("C4: animateDirectionalPanel respects axis, direction, and off mode", () => {
    const el = document.createElement("div");
    const mockAnimate = vi.fn().mockReturnValue({ finished: Promise.resolve(), cancel: vi.fn() });
    el.animate = mockAnimate;

    animateDirectionalPanel(el, "x", 1, "full");
    expect(mockAnimate).toHaveBeenCalledTimes(1);
    expect((mockAnimate.mock.calls[0][0] as Array<{ translate: string }>)[0].translate).toBe(
      "18px 0px",
    );

    animateDirectionalPanel(el, "y", -1, "full");
    expect(mockAnimate).toHaveBeenCalledTimes(2);
    expect((mockAnimate.mock.calls[1][0] as Array<{ translate: string }>)[0].translate).toBe(
      "0px -14px",
    );

    animateDirectionalPanel(el, "x", 1, "off");
    expect(mockAnimate).toHaveBeenCalledTimes(2);
  });

  it("C3: MailList subbar swaps in-place between filter and bulk bar without layout shift", () => {
    const messages = [makeMsg("m-1", "Budget Q3"), makeMsg("m-2", "Release Notes")];
    const listItems = messages.map((m) => ({ key: m.id, ids: [m.id] }));
    const onToggleStar = vi.fn();
    const scrollRef = { current: null };

    const baseProps = {
      activeFolderLabel: "收件箱",
      isDraftsView: false,
      density: "comfortable" as const,
      conversationMode: false,
      mailSort: "date_desc" as const,
      searchInput: "",
      messages,
      threads: [],
      totalMessages: 2,
      hasMoreMessages: false,
      loadingMessages: false,
      messagesError: null,
      loadingMore: false,
      drafts: [],
      labels: [],
      labelsByMsg: {},
      selectedId: "m-1",
      allMatchingSelected: false,
      listItems,
      bulkLabelMenuOpen: false,
      scrollToIndexRef: scrollRef,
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
      onToggleStar,
      onOpenCompose: vi.fn(),
      onOpenSingletonTab: vi.fn(),
      onDeleteDraft: vi.fn(),
      onLoadMore: vi.fn(),
      onRetryMessages: vi.fn(),
    };

    const { rerender, container } = render(
      <I18nProvider locale="zh-CN">
        <MailList {...baseProps} checkedIds={new Set()} />
      </I18nProvider>,
    );

    expect(container.querySelector(".rf-list-subbar.rf-filter-chips")).not.toBeNull();
    expect(container.querySelector(".rf-list-subbar.rf-bulk-bar")).toBeNull();

    rerender(
      <I18nProvider locale="zh-CN">
        <MailList {...baseProps} checkedIds={new Set(["m-1"])} />
      </I18nProvider>,
    );

    expect(container.querySelector(".rf-list-subbar.rf-bulk-bar")).not.toBeNull();
    expect(container.querySelector(".rf-list-subbar.rf-filter-chips")).toBeNull();
    expect(container.querySelector(".rf-list-subbar-inner.rf-bulk-bar-inner")).not.toBeNull();
    expect(screen.getByText("已选 1 封")).toBeTruthy();

    // Clicking star button inside MailList should call onToggleStar
    const starBtns = container.querySelectorAll<HTMLButtonElement>('button[aria-label="加星标"]');
    expect(starBtns.length).toBeGreaterThan(0);
    fireEvent.click(starBtns[0]);
    expect(onToggleStar).toHaveBeenCalledTimes(1);
  });
});

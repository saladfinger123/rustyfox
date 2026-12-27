import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MailList } from "../components/MailList";
import { SettingsTab } from "../components/SettingsTab";
import { I18nProvider } from "../i18n";
import { safeAnimate } from "../motion/animate";
import { resolveMotionMode } from "../motion/tokens";
import type { ListMotionIntent } from "../motion/useListMotion";
import { runViewTransition } from "../motion/viewTransition";
import type { MessageHeader, MotionPreference, ResolvedMotion } from "../types";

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

interface MockAnimationRecord {
  el: Element;
  keyframes: Keyframe[] | PropertyIndexedKeyframes | null;
  options: KeyframeAnimationOptions | number | undefined;
  cancelled: boolean;
  finished: boolean;
  resolve: () => void;
  reject: (err: unknown) => void;
  anim: Animation;
}

function installMockWaapi() {
  const records: MockAnimationRecord[] = [];
  const origAnimate = Element.prototype.animate;

  Element.prototype.animate = function mockAnimate(
    keyframes: Keyframe[] | PropertyIndexedKeyframes | null,
    options?: number | KeyframeAnimationOptions,
  ): Animation {
    let resolve!: () => void;
    let reject!: (err: unknown) => void;
    const finishedPromise = new Promise<Animation>((res, rej) => {
      resolve = () => res(anim);
      reject = rej;
    });
    // Prevent unhandled rejection noise when tests cancel animations
    finishedPromise.catch(() => undefined);

    const record: MockAnimationRecord = {
      el: this,
      keyframes,
      options,
      cancelled: false,
      finished: false,
      resolve: () => {
        if (record.finished || record.cancelled) return;
        record.finished = true;
        resolve();
      },
      reject: (err) => {
        if (record.finished || record.cancelled) return;
        record.cancelled = true;
        reject(err);
      },
      anim: null as unknown as Animation,
    };

    const anim = {
      finished: finishedPromise,
      cancel: () => {
        if (record.cancelled || record.finished) return;
        record.cancelled = true;
        const err = new Error("Animation aborted");
        err.name = "AbortError";
        reject(err);
      },
      finish: () => {
        record.resolve();
      },
      effect: {
        getComputedTiming: () => ({ progress: 0.5 }),
      },
    } as unknown as Animation;

    record.anim = anim;
    records.push(record);
    return anim;
  };

  return {
    records,
    finishAll: async () => {
      for (const r of records) r.resolve();
      await Promise.resolve();
      await Promise.resolve();
    },
    restore: () => {
      Element.prototype.animate = origAnimate;
    },
  };
}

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

function TestListWrapper({
  viewKey = "acc1|fld_inbox||0|date_desc|0",
  motionMode = "full",
  messages,
  intent = null,
}: {
  viewKey?: string;
  motionMode?: ResolvedMotion;
  messages: MessageHeader[];
  intent?: ListMotionIntent | null;
}) {
  const scrollToIndexRef = useRef<((idx: number) => void) | null>(null);
  return (
    <I18nProvider locale="zh-CN">
      <MailList
        viewKey={viewKey}
        motionMode={motionMode}
        listMotionIntent={intent}
        activeFolderLabel="收件箱"
        isDraftsView={false}
        density="comfortable"
        conversationMode={false}
        mailSort="date_desc"
        searchInput=""
        messages={messages}
        threads={[]}
        totalMessages={messages.length}
        hasMoreMessages={false}
        loadingMessages={false}
        messagesError={null}
        loadingMore={false}
        drafts={[]}
        labels={[]}
        labelsByMsg={{}}
        selectedId={messages[0]?.id ?? null}
        checkedIds={new Set()}
        bulkLabelMenuOpen={false}
        scrollToIndexRef={scrollToIndexRef}
        onToggleConversationMode={() => {}}
        onSetMailSort={() => {}}
        onToggleOperatorChip={() => {}}
        onToggleBulkLabelMenu={() => {}}
        onCloseBulkLabelMenu={() => {}}
        onToggleLabel={async () => {}}
        onMoveRole={async () => {}}
        onBulkSetFlags={async () => {}}
        onClearChecked={() => {}}
        onSetCheckedIds={() => {}}
        onToggleCheck={() => {}}
        onSelectMessage={() => {}}
        onOpenMessageTab={() => {}}
        onOpenMailContextMenu={() => {}}
        onToggleStar={async () => {}}
        onOpenCompose={() => {}}
        onOpenSingletonTab={() => {}}
        onDeleteDraft={async () => {}}
        onLoadMore={async () => {}}
        onRetryMessages={async () => {}}
      />
    </I18nProvider>
  );
}

describe("C1 Motion Foundation", () => {
  afterEach(() => {
    cleanup();
    document.documentElement.removeAttribute("data-motion");
  });

  it("resolves 4-level motion preference with explicit user override over OS reduced motion", () => {
    expect(resolveMotionMode("system", false)).toBe("full");
    expect(resolveMotionMode("system", true)).toBe("reduced");
    expect(resolveMotionMode("full", true)).toBe("full");
    expect(resolveMotionMode("reduced", false)).toBe("reduced");
    expect(resolveMotionMode("off", false)).toBe("off");
  });

  it("safeAnimate gracefully no-ops without WAAPI or in off mode, and falls back to opacity in reduced mode", async () => {
    const mock = installMockWaapi();
    try {
      const div = document.createElement("div");

      const offHandle = safeAnimate(
        div,
        [
          { translate: "0px 20px", opacity: 0 },
          { translate: "0px 0px", opacity: 1 },
        ],
        { motionMode: "off" },
      );
      expect(offHandle.animation).toBeNull();
      expect(mock.records.length).toBe(0);

      const reducedHandle = safeAnimate(
        div,
        [
          { translate: "0px 20px", opacity: 0 },
          { translate: "0px 0px", opacity: 1 },
        ],
        { motionMode: "reduced" },
      );
      expect(reducedHandle.animation).not.toBeNull();
      expect(mock.records[0].keyframes).toEqual([{ opacity: 0 }, { opacity: 1 }]);
      expect((mock.records[0].options as KeyframeAnimationOptions).duration).toBe(110);

      // Cancelling an in-flight animation must resolve cleanly without throwing
      reducedHandle.cancel();
      await expect(reducedHandle.finished).resolves.toBeUndefined();
    } finally {
      mock.restore();
    }
  });

  it("runViewTransition falls back directly to update when unsupported or motionMode is off", async () => {
    let ran = 0;
    const res = await runViewTransition({
      motionMode: "off",
      update: () => {
        ran += 1;
      },
    });
    expect(res).toBeNull();
    expect(ran).toBe(1);
  });

  it("renders 4-level Motion preference in SettingsTab and dispatches changes", () => {
    const onSetMotionPref = vi.fn<(v: MotionPreference) => void>();
    render(
      <I18nProvider locale="zh-CN">
        <SettingsTab
          section="general"
          status={null}
          accounts={[]}
          signatures={[]}
          labels={[]}
          trustedSenders={[]}
          strokeW={1.65}
          themePref="system"
          motionPref="system"
          accent="blue"
          density="comfortable"
          layout="right"
          shortcutScheme="default"
          fontSize={14}
          collapseQuotesDefault={true}
          markReadDelayMs={0}
          confirmShortcutSend={false}
          composeAutoSaveSecs={30}
          undoSendSecs={5}
          closeToTray={true}
          desktopNotifications={true}
          autoCheckUpdates={true}
          defaultSendAccountId={null}
          onChangeSection={() => {}}
          onSetThemePref={() => {}}
          onSetMotionPref={onSetMotionPref}
          onSetAccent={() => {}}
          onSetDensity={() => {}}
          onSetLayout={() => {}}
          onSetShortcutScheme={() => {}}
          onSetFontSize={() => {}}
          onSetCollapseQuotesDefault={() => {}}
          onSetMarkReadDelayMs={() => {}}
          onSetConfirmShortcutSend={() => {}}
          onSetComposeAutoSaveSecs={() => {}}
          onSetUndoSendSecs={() => {}}
          onSetCloseToTray={() => {}}
          onSetDesktopNotifications={() => {}}
          onSetAutoCheckUpdates={() => {}}
          onSetDefaultSendAccountId={() => {}}
          onResetPreferences={() => {}}
          onRefreshSignatures={async () => {}}
          onTrustSender={async () => {}}
          onUntrustSender={async () => {}}
          onRebuildIndex={async () => {}}
          onJumpToWorkspaceTab={() => {}}
        />
      </I18nProvider>,
    );

    const group = screen.getByRole("radiogroup", { name: "界面动效强度" });
    expect(group).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: "精简" }));
    expect(onSetMotionPref).toHaveBeenCalledWith("reduced");
    fireEvent.click(screen.getByRole("radio", { name: "关闭" }));
    expect(onSetMotionPref).toHaveBeenCalledWith("off");
  });
});

describe("C2 List Motion", () => {
  let waapi: ReturnType<typeof installMockWaapi>;

  beforeEach(() => {
    waapi = installMockWaapi();
  });

  afterEach(() => {
    cleanup();
    waapi.restore();
  });

  it("slides archived row right with inert aria-hidden ghost, shifts remaining rows on translate only, and cleans up", async () => {
    const initial = [1, 2, 3, 4].map(makeMsg);
    const { container, rerender } = render(<TestListWrapper messages={initial} />);

    // Archive m1 -> m1 departs, m2..m4 shift up
    const afterArchive = initial.filter((m) => m.id !== "m1");
    rerender(
      <TestListWrapper
        messages={afterArchive}
        intent={{ kind: "archive", ids: ["m1"], seq: 1 }}
      />,
    );

    const ghostLayer = container.querySelector(".rf-list-ghost-layer")!;
    const ghost = ghostLayer.querySelector('[data-rf-ghost="archive"]') as HTMLElement | null;
    expect(ghost).not.toBeNull();
    expect(ghost?.getAttribute("aria-hidden")).toBe("true");
    expect(ghost?.getAttribute("role")).toBeNull();
    expect(ghost?.getAttribute("data-row-key")).toBeNull();
    expect(ghost?.classList.contains("rf-mail-row-ghost")).toBe(true);

    // Ghost slides right (+72%); live shifted rows animate `translate` only (never `transform`)
    const ghostAnim = waapi.records.find((r) => r.el === ghost);
    expect(ghostAnim?.keyframes).toEqual([
      { translate: "0px 0px", opacity: 1 },
      { translate: "72% 0px", opacity: 0 },
    ]);

    const row2 = container.querySelector('[data-row-key="m2"]')!;
    const row2Anim = waapi.records.find((r) => r.el === row2);
    expect(row2Anim).toBeTruthy();
    const row2Kfs = row2Anim!.keyframes as Keyframe[];
    expect(row2Kfs[0].translate).toBe("0px 74px");
    expect(row2Kfs[1].translate).toBe("0px 0px");
    expect(row2Kfs[0].transform).toBeUndefined();

    // Finish animations -> ghost removed, zero leaked clones
    await act(async () => {
      await waapi.finishAll();
    });
    expect(ghostLayer.children.length).toBe(0);
  });

  it("slides deleted rows left, survives 20 consecutive deletes, and leaves 0 ghosts after completion", async () => {
    let msgs = Array.from({ length: 24 }, (_, i) => makeMsg(i + 1));
    const { container, rerender } = render(<TestListWrapper messages={msgs} />);

    for (let i = 1; i <= 20; i += 1) {
      const removedId = `m${i}`;
      msgs = msgs.filter((m) => m.id !== removedId);
      rerender(
        <TestListWrapper
          messages={msgs}
          intent={{ kind: "delete", ids: [removedId], seq: i }}
        />,
      );
    }

    const ghostLayer = container.querySelector(".rf-list-ghost-layer")!;
    const firstDeleteGhost = ghostLayer.querySelector('[data-rf-ghost="delete"]');
    expect(firstDeleteGhost).not.toBeNull();
    const deleteAnim = waapi.records.find((r) => r.el === firstDeleteGhost);
    expect(deleteAnim?.keyframes).toEqual([
      { translate: "0px 0px", opacity: 1 },
      { translate: "-72% 0px", opacity: 0 },
    ]);

    await act(async () => {
      await waapi.finishAll();
    });
    expect(ghostLayer.children.length).toBe(0);
  });

  it("animates undo restore back from the original exit side and cancels ghosts immediately on view switch", () => {
    const initial = [1, 2, 3].map(makeMsg);
    const { container, rerender } = render(<TestListWrapper messages={initial} />);

    // Delete m1
    rerender(
      <TestListWrapper
        messages={initial.slice(1)}
        intent={{ kind: "delete", ids: ["m1"], seq: 1 }}
      />,
    );
    const ghostLayer = container.querySelector(".rf-list-ghost-layer")!;
    expect(ghostLayer.children.length).toBe(1);

    // Undo restore m1 while delete ghost is still in-flight
    rerender(
      <TestListWrapper
        messages={initial}
        intent={{ kind: "undo_restore", ids: ["m1"], sourceKind: "delete", seq: 2 }}
      />,
    );
    const restoredRow = container.querySelector('[data-row-key="m1"]')!;
    const undoAnim = waapi.records.find((r) => r.el === restoredRow);
    expect(undoAnim?.keyframes).toEqual([
      { translate: "-56% 0px", opacity: 0 },
      { translate: "0px 0px", opacity: 1 },
    ]);

    // Switching folders mid-flight immediately removes all active ghosts
    rerender(
      <TestListWrapper
        viewKey="acc1|fld_archive||0|date_desc|0"
        messages={initial}
        intent={null}
      />,
    );
    expect(ghostLayer.children.length).toBe(0);
  });

  it("skips animations for repeat=true, >30 rows, and motionMode=off", () => {
    const forty = Array.from({ length: 40 }, (_, i) => makeMsg(i + 1));
    const { container, rerender } = render(<TestListWrapper messages={forty} />);

    // repeat=true skips animation
    rerender(
      <TestListWrapper
        messages={forty.slice(1)}
        intent={{ kind: "delete", ids: ["m1"], repeat: true, seq: 1 }}
      />,
    );
    expect(waapi.records.length).toBe(0);

    // >30 rows skips animation
    const bulkIds = forty.slice(1, 33).map((m) => m.id);
    rerender(
      <TestListWrapper
        messages={forty.slice(33)}
        intent={{ kind: "delete", ids: bulkIds, seq: 2 }}
      />,
    );
    expect(waapi.records.length).toBe(0);

    // motionMode="off" skips animation
    rerender(
      <TestListWrapper
        motionMode="off"
        messages={forty.slice(34)}
        intent={{ kind: "delete", ids: ["m34"], seq: 3 }}
      />,
    );
    expect(waapi.records.length).toBe(0);
    expect(container.querySelector(".rf-list-ghost-layer")?.children.length).toBe(0);
  });

  it("slides new arrivals in at top with copper accent, or shows banner without jumping when scrolled down", () => {
    const initial = [2, 3, 4].map(makeMsg);
    const { container, rerender } = render(<TestListWrapper messages={initial} />);
    const scrollEl = container.querySelector(".rf-list-scroll") as HTMLDivElement;

    // 1. At top (scrollTop = 0): slide in from top + copper accent attribute
    scrollEl.scrollTop = 0;
    const withNewTop = [makeMsg(1), ...initial];
    rerender(
      <TestListWrapper
        messages={withNewTop}
        intent={{ kind: "new_arrival", ids: ["m1"], seq: 1 }}
      />,
    );
    const newRow = container.querySelector('[data-row-key="m1"]')!;
    expect(newRow.getAttribute("data-new-arrival")).toBe("true");
    const arrivalAnim = waapi.records.find((r) => r.el === newRow);
    expect(arrivalAnim?.keyframes).toEqual([
      { translate: "0px -24px", opacity: 0 },
      { translate: "0px 0px", opacity: 1 },
    ]);

    // 2. Scrolled down (scrollTop = 200): preserve position + show banner
    scrollEl.scrollTop = 200;
    scrollEl.scrollTo = vi.fn(({ top }: ScrollToOptions = {}) => {
      if (typeof top === "number") scrollEl.scrollTop = top;
    }) as typeof scrollEl.scrollTo;
    const withTwoMore = [makeMsg(101), makeMsg(102), ...withNewTop];
    rerender(
      <TestListWrapper
        messages={withTwoMore}
        intent={{ kind: "new_arrival", ids: ["m101", "m102"], seq: 2 }}
      />,
    );
    // Viewport compensated by 2 * 74px so reading position does not jump
    expect(scrollEl.scrollTop).toBe(200 + 2 * 74);
    const banner = screen.getByRole("button", { name: /跳转到顶部查看 2 封新邮件/ });
    expect(banner.textContent).toContain("2 封新邮件");

    // Clicking banner scrolls to top and clears banner
    fireEvent.click(banner);
    expect(scrollEl.scrollTop).toBe(0);
    expect(screen.queryByRole("button", { name: /新邮件/ })).toBeNull();
  });
});

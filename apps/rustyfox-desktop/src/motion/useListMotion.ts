import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ResolvedMotion } from "../types";
import { getVisualTranslateY, safeAnimate, supportsWebAnimations, type MotionHandle } from "./animate";
import { MOTION_DURATIONS, MOTION_EASINGS, MOTION_LIMITS, resolveSpringEasing } from "./tokens";

export type ListExitKind = "archive" | "delete" | "move";

export type ListMotionIntent =
  | { kind: ListExitKind; ids: string[]; repeat?: boolean; seq: number }
  | { kind: "undo_restore"; ids: string[]; sourceKind: ListExitKind; seq: number }
  | { kind: "new_arrival"; ids: string[]; seq: number };

export interface ListMotionRowDescriptor {
  rowId: string;
  matchIds: string[];
  top: number;
  height: number;
}

interface UseListMotionParams {
  viewKey: string;
  motionMode: ResolvedMotion;
  mountedRows: ListMotionRowDescriptor[];
  rowElsRef: React.MutableRefObject<Map<string, HTMLDivElement>>;
  ghostLayerRef: React.MutableRefObject<HTMLDivElement | null>;
  listScrollRef: React.MutableRefObject<HTMLDivElement | null>;
  intent: ListMotionIntent | null;
  /** Estimated height of a single newly inserted row when compensating scrolled viewport. */
  rowEstimate: number;
}

interface PrevRowSnapshot {
  top: number;
  height: number;
  matchIds: string[];
  el: HTMLDivElement | null;
}

interface ActiveRowAnim {
  handle: MotionHandle;
  startDeltaY: number;
}

interface ActiveGhost {
  el: HTMLElement;
  handle: MotionHandle;
}

function estimateDetachedTranslateY(active: ActiveRowAnim | undefined): number {
  if (!active) return 0;
  try {
    const progress = active.handle.animation?.effect?.getComputedTiming?.().progress;
    if (typeof progress === "number" && Number.isFinite(progress)) {
      return active.startDeltaY * (1 - progress);
    }
  } catch {
    // Ignore unsupported timing APIs
  }
  return 0;
}

const STRIP_CLONE_ATTRS = [
  "id",
  "role",
  "tabindex",
  "aria-selected",
  "data-row-key",
  "data-active",
  "data-checked",
  "draggable",
] as const;

function sanitizeGhostClone(source: HTMLElement, top: number, height: number, kind: ListExitKind): HTMLElement {
  const clone = source.cloneNode(true) as HTMLElement;
  for (const attr of STRIP_CLONE_ATTRS) {
    clone.removeAttribute(attr);
  }
  // Remove interactive semantics from cloned descendants so keyboard/AT/tests never hit ghosts
  const descendants = clone.querySelectorAll("[id], [tabindex], [role], input, button");
  descendants.forEach((node) => {
    node.removeAttribute("id");
    node.removeAttribute("role");
    node.setAttribute("tabindex", "-1");
    if (node instanceof HTMLInputElement || node instanceof HTMLButtonElement) {
      node.disabled = true;
    }
  });

  clone.setAttribute("aria-hidden", "true");
  try {
    (clone as HTMLElement & { inert: boolean }).inert = true;
  } catch {
    clone.setAttribute("inert", "");
  }
  clone.dataset.rfGhost = kind;
  clone.classList.add("rf-mail-row-ghost");
  clone.style.transform = `translateY(${top}px)`;
  clone.style.height = `${height}px`;
  clone.style.translate = "0px 0px";
  clone.style.opacity = "1";
  return clone;
}

function exitOffsetForKind(kind: ListExitKind): string {
  switch (kind) {
    case "archive":
      return "72% 0px";
    case "delete":
      return "-72% 0px";
    case "move":
      return "52% 0px";
  }
}

function undoStartOffsetForKind(kind: ListExitKind): string {
  switch (kind) {
    case "archive":
      return "56% 0px";
    case "delete":
      return "-56% 0px";
    case "move":
      return "40% 0px";
  }
}

/**
 * Explicit intent-driven list motion for virtualized MailList.
 *
 * Key invariants:
 * - Never mutates `style.transform` on live virtualized rows (owned by @tanstack/react-virtual).
 * - Animates only independent `translate` and `opacity` properties via WAAPI.
 * - Spawns opaque, `inert`, `aria-hidden` clones under live rows (`z-index: 0`) for departing items.
 * - Immediately cancels & cleans up all animations/ghosts on view switch, unmount, or motionMode="off".
 * - Skips animation when `repeat === true` or changed row count exceeds 30.
 */
export function useListMotion({
  viewKey,
  motionMode,
  mountedRows,
  rowElsRef,
  ghostLayerRef,
  listScrollRef,
  intent,
  rowEstimate,
}: UseListMotionParams) {
  const prevViewKeyRef = useRef<string>(viewKey);
  const prevSnapshotRef = useRef<Map<string, PrevRowSnapshot>>(new Map());
  const activeRowAnimsRef = useRef<Map<string, ActiveRowAnim>>(new Map());
  const activeGhostsRef = useRef<Map<string, ActiveGhost>>(new Map());
  const ghostSeqRef = useRef(0);
  const lastConsumedSeqRef = useRef<number>(-1);
  const arrivalTimersRef = useRef<Map<string, number>>(new Map());

  const [newArrivalBannerIds, setNewArrivalBannerIds] = useState<string[]>([]);
  const [freshArrivalIds, setFreshArrivalIds] = useState<Set<string>>(() => new Set());

  const clearAllMotion = useCallback(() => {
    for (const active of activeRowAnimsRef.current.values()) {
      active.handle.cancel();
    }
    activeRowAnimsRef.current.clear();

    for (const ghost of activeGhostsRef.current.values()) {
      ghost.handle.cancel();
      ghost.el.remove();
    }
    activeGhostsRef.current.clear();

    if (ghostLayerRef.current) {
      ghostLayerRef.current.replaceChildren();
    }
  }, [ghostLayerRef]);

  const markFreshArrivals = useCallback((ids: string[]) => {
    if (ids.length === 0) return;
    setFreshArrivalIds((prev) => {
      const next = new Set(prev);
      for (const id of ids) next.add(id);
      return next;
    });
    for (const id of ids) {
      const existing = arrivalTimersRef.current.get(id);
      if (existing !== undefined) window.clearTimeout(existing);
      const timer = window.setTimeout(() => {
        arrivalTimersRef.current.delete(id);
        setFreshArrivalIds((prev) => {
          if (!prev.has(id)) return prev;
          const next = new Set(prev);
          next.delete(id);
          return next;
        });
      }, MOTION_DURATIONS.arrivalAccent);
      arrivalTimersRef.current.set(id, timer);
    }
  }, []);

  const jumpToNewArrivals = useCallback(() => {
    const ids = newArrivalBannerIds;
    setNewArrivalBannerIds([]);
    if (listScrollRef.current) {
      listScrollRef.current.scrollTo({
        top: 0,
        behavior: motionMode === "full" ? "smooth" : "auto",
      });
    }
    if (ids.length > 0 && motionMode !== "off") {
      markFreshArrivals(ids.slice(0, MOTION_LIMITS.maxAnimatedDeltaRows));
    }
  }, [newArrivalBannerIds, listScrollRef, motionMode, markFreshArrivals]);

  const dismissNewArrivalBanner = useCallback(() => {
    setNewArrivalBannerIds((prev) => (prev.length === 0 ? prev : []));
  }, []);

  // Cleanup everything on unmount
  useEffect(() => {
    return () => {
      clearAllMotion();
      for (const timer of arrivalTimersRef.current.values()) {
        window.clearTimeout(timer);
      }
      arrivalTimersRef.current.clear();
    };
  }, [clearAllMotion]);

  // Clear banner automatically when user scrolls back to the top
  useEffect(() => {
    const scrollEl = listScrollRef.current;
    if (!scrollEl || newArrivalBannerIds.length === 0) return;
    const onScroll = () => {
      if (scrollEl.scrollTop <= 12) {
        setNewArrivalBannerIds([]);
      }
    };
    scrollEl.addEventListener("scroll", onScroll, { passive: true });
    return () => scrollEl.removeEventListener("scroll", onScroll);
  }, [listScrollRef, newArrivalBannerIds.length]);

  useLayoutEffect(() => {
    const buildCurrentSnapshot = (): Map<string, PrevRowSnapshot> => {
      const map = new Map<string, PrevRowSnapshot>();
      for (const row of mountedRows) {
        map.set(row.rowId, {
          top: row.top,
          height: row.height,
          matchIds: row.matchIds,
          el: rowElsRef.current.get(row.rowId) ?? null,
        });
      }
      return map;
    };

    // Context switch (folder, account, search, sort, conversation mode, drafts) -> abort & reset
    if (prevViewKeyRef.current !== viewKey) {
      prevViewKeyRef.current = viewKey;
      clearAllMotion();
      setNewArrivalBannerIds([]);
      setFreshArrivalIds(new Set());
      if (intent) {
        lastConsumedSeqRef.current = intent.seq;
      }
      prevSnapshotRef.current = buildCurrentSnapshot();
      return;
    }

    const prevSnapshot = prevSnapshotRef.current;
    const currentSnapshot = buildCurrentSnapshot();

    // No new intent to process -> simply keep latest snapshot fresh
    if (!intent || intent.seq === lastConsumedSeqRef.current) {
      prevSnapshotRef.current = currentSnapshot;
      return;
    }

    const currentRowIds = new Set(mountedRows.map((r) => r.rowId));
    const intentIdSet = new Set(intent.ids);
    const springEasing = resolveSpringEasing("spring");

    const startRowShiftAnimations = () => {
      if (motionMode !== "full") return;
      let staggerIdx = 0;
      for (const row of mountedRows) {
        const prev = prevSnapshot.get(row.rowId);
        if (!prev) continue;
        const el = rowElsRef.current.get(row.rowId);
        if (!el) continue;

        const running = activeRowAnimsRef.current.get(row.rowId);
        const currentVisualY = running ? getVisualTranslateY(el) : 0;
        const visualDeltaY = prev.top + currentVisualY - row.top;
        if (Math.abs(visualDeltaY) < 0.5) continue;

        if (running) {
          running.handle.cancel();
          activeRowAnimsRef.current.delete(row.rowId);
        }

        const delay =
          Math.min(staggerIdx, MOTION_LIMITS.maxStaggerRows - 1) * MOTION_LIMITS.staggerStepMs;
        staggerIdx += 1;

        const handle = safeAnimate(
          el,
          [{ translate: `0px ${visualDeltaY}px` }, { translate: "0px 0px" }],
          {
            duration: MOTION_DURATIONS.move,
            easing: springEasing,
            delay,
            motionMode,
            reducedKeyframes: null,
          },
        );
        if (handle.animation) {
          const entry: ActiveRowAnim = { handle, startDeltaY: visualDeltaY };
          activeRowAnimsRef.current.set(row.rowId, entry);
          void handle.finished.then(() => {
            if (activeRowAnimsRef.current.get(row.rowId) === entry) {
              activeRowAnimsRef.current.delete(row.rowId);
            }
          });
        }
      }
    };

    if (intent.kind === "archive" || intent.kind === "delete" || intent.kind === "move") {
      // Consume immediately so intents for off-screen or non-departing rows never linger into later scrolls.
      lastConsumedSeqRef.current = intent.seq;

      const departed: Array<{ rowId: string; prev: PrevRowSnapshot }> = [];
      for (const [rowId, prev] of prevSnapshot.entries()) {
        if (currentRowIds.has(rowId)) continue;
        if (prev.matchIds.some((id) => intentIdSet.has(id))) {
          departed.push({ rowId, prev });
        }
      }

      const skipMotion =
        motionMode === "off" ||
        Boolean(intent.repeat) ||
        intent.ids.length > MOTION_LIMITS.maxAnimatedDeltaRows ||
        departed.length > MOTION_LIMITS.maxAnimatedDeltaRows;

      if (!skipMotion) {
        const host = ghostLayerRef.current;
        if (host && departed.length > 0 && supportsWebAnimations(host)) {
          const exitOffset = exitOffsetForKind(intent.kind);
          departed.forEach(({ rowId, prev }, idx) => {
            const sourceEl = prev.el;
            if (!sourceEl) return;

            const running = activeRowAnimsRef.current.get(rowId);
            const visualY = running
              ? sourceEl.isConnected
                ? getVisualTranslateY(sourceEl)
                : estimateDetachedTranslateY(running)
              : 0;
            if (running) {
              running.handle.cancel();
              activeRowAnimsRef.current.delete(rowId);
            }

            const clone = sanitizeGhostClone(
              sourceEl,
              prev.top + visualY,
              prev.height,
              intent.kind,
            );
            host.appendChild(clone);

            const ghostId = `g_${++ghostSeqRef.current}`;
            const delay =
              Math.min(idx, MOTION_LIMITS.maxStaggerRows - 1) * MOTION_LIMITS.staggerStepMs;
            const handle = safeAnimate(
              clone,
              [
                { translate: "0px 0px", opacity: 1 },
                { translate: exitOffset, opacity: 0 },
              ],
              {
                duration: MOTION_DURATIONS.fast,
                easing: MOTION_EASINGS.out,
                delay,
                fill: "forwards",
                motionMode,
                reducedKeyframes: [{ opacity: 1 }, { opacity: 0 }],
                reducedDuration: MOTION_DURATIONS.reducedFade,
              },
            );

            if (!handle.animation) {
              clone.remove();
              return;
            }

            activeGhostsRef.current.set(ghostId, { el: clone, handle });
            void handle.finished.then(() => {
              const entry = activeGhostsRef.current.get(ghostId);
              if (entry) {
                activeGhostsRef.current.delete(ghostId);
                entry.el.remove();
              }
            });
          });
        }

        startRowShiftAnimations();
      }

      prevSnapshotRef.current = currentSnapshot;
      return;
    }

    if (intent.kind === "undo_restore") {
      lastConsumedSeqRef.current = intent.seq;

      const returned = mountedRows.filter(
        (row) => !prevSnapshot.has(row.rowId) && row.matchIds.some((id) => intentIdSet.has(id)),
      );

      const skipMotion =
        motionMode === "off" ||
        intent.ids.length > MOTION_LIMITS.maxAnimatedDeltaRows ||
        returned.length > MOTION_LIMITS.maxAnimatedDeltaRows;

      if (!skipMotion) {
        const startOffset = undoStartOffsetForKind(intent.sourceKind);
        returned.forEach((row, idx) => {
          const el = rowElsRef.current.get(row.rowId);
          if (!el) return;
          const delay =
            Math.min(idx, MOTION_LIMITS.maxStaggerRows - 1) * MOTION_LIMITS.staggerStepMs;
          const handle = safeAnimate(
            el,
            [
              { translate: startOffset, opacity: 0 },
              { translate: "0px 0px", opacity: 1 },
            ],
            {
              duration: MOTION_DURATIONS.move,
              easing: springEasing,
              delay,
              motionMode,
              reducedKeyframes: [{ opacity: 0 }, { opacity: 1 }],
              reducedDuration: MOTION_DURATIONS.reducedFade,
            },
          );
          if (handle.animation) {
            const entry: ActiveRowAnim = { handle, startDeltaY: 0 };
            activeRowAnimsRef.current.set(row.rowId, entry);
            void handle.finished.then(() => {
              if (activeRowAnimsRef.current.get(row.rowId) === entry) {
                activeRowAnimsRef.current.delete(row.rowId);
              }
            });
          }
        });

        startRowShiftAnimations();
      }

      prevSnapshotRef.current = currentSnapshot;
      return;
    }

    if (intent.kind === "new_arrival") {
      lastConsumedSeqRef.current = intent.seq;
      const scrollEl = listScrollRef.current;
      const scrollTop = scrollEl?.scrollTop ?? 0;
      const isAtTop = scrollTop <= 12;

      if (!isAtTop) {
        // Preserve the user's current reading position in the list and show "N new messages" pill
        if (scrollEl && intent.ids.length > 0) {
          scrollEl.scrollTop = scrollTop + intent.ids.length * rowEstimate;
        }
        setNewArrivalBannerIds((prev) => {
          const merged = new Set(prev);
          for (const id of intent.ids) merged.add(id);
          return Array.from(merged);
        });
        prevSnapshotRef.current = currentSnapshot;
        return;
      }

      const arrived = mountedRows.filter(
        (row) => !prevSnapshot.has(row.rowId) && row.matchIds.some((id) => intentIdSet.has(id)),
      );
      const skipMotion =
        motionMode === "off" ||
        intent.ids.length > MOTION_LIMITS.maxAnimatedDeltaRows ||
        arrived.length > MOTION_LIMITS.maxAnimatedDeltaRows;

      if (!skipMotion && arrived.length > 0) {
        markFreshArrivals(arrived.flatMap((r) => r.matchIds));
        arrived.forEach((row, idx) => {
          const el = rowElsRef.current.get(row.rowId);
          if (!el) return;
          const delay =
            Math.min(idx, MOTION_LIMITS.maxStaggerRows - 1) * MOTION_LIMITS.staggerStepMs;
          const handle = safeAnimate(
            el,
            [
              { translate: "0px -24px", opacity: 0 },
              { translate: "0px 0px", opacity: 1 },
            ],
            {
              duration: MOTION_DURATIONS.move,
              easing: springEasing,
              delay,
              motionMode,
              reducedKeyframes: [{ opacity: 0 }, { opacity: 1 }],
              reducedDuration: MOTION_DURATIONS.reducedFade,
            },
          );
          if (handle.animation) {
            const entry: ActiveRowAnim = { handle, startDeltaY: -24 };
            activeRowAnimsRef.current.set(row.rowId, entry);
            void handle.finished.then(() => {
              if (activeRowAnimsRef.current.get(row.rowId) === entry) {
                activeRowAnimsRef.current.delete(row.rowId);
              }
            });
          }
        });
        startRowShiftAnimations();
      }

      prevSnapshotRef.current = currentSnapshot;
    }
  }, [
    viewKey,
    motionMode,
    mountedRows,
    rowElsRef,
    ghostLayerRef,
    listScrollRef,
    intent,
    rowEstimate,
    clearAllMotion,
    markFreshArrivals,
  ]);

  return {
    newArrivalCount: newArrivalBannerIds.length,
    freshArrivalIds,
    jumpToNewArrivals,
    dismissNewArrivalBanner,
    clearAllMotion,
  };
}

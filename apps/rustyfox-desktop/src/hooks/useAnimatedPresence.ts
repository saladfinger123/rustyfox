import { useCallback, useEffect, useRef, useState } from "react";
import type React from "react";

export type PresenceState = "closed" | "entering" | "open" | "exiting";

let scrollLockCount = 0;
let savedOverflow = "";

/** Ref-counted scroll lock so overlapping modals restore `overflow` safely out of LIFO order. */
export function acquireScrollLock(): () => void {
  if (scrollLockCount === 0) {
    savedOverflow = document.documentElement.style.overflow;
    document.documentElement.style.overflow = "hidden";
  }
  scrollLockCount += 1;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    scrollLockCount = Math.max(0, scrollLockCount - 1);
    if (scrollLockCount === 0) {
      document.documentElement.style.overflow = savedOverflow;
    }
  };
}

/**
 * Interruptible enter/exit lifecycle for CSS-driven modals and backdrops.
 * Ensures exit transitions finish before unmount, reverses cleanly on rapid re-open,
 * and falls back safely in headless/test environments without transitionend events.
 */
export function useAnimatedPresence(open: boolean, fallbackMs = 240) {
  const [state, setState] = useState<PresenceState>(open ? "entering" : "closed");
  const stateRef = useRef<PresenceState>(state);
  stateRef.current = state;
  const rafRef = useRef<number | null>(null);
  const raf2Ref = useRef<number | null>(null);
  const timerRef = useRef<number | null>(null);

  const clearTimers = useCallback(() => {
    if (rafRef.current !== null) {
      window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    if (raf2Ref.current !== null) {
      window.cancelAnimationFrame(raf2Ref.current);
      raf2Ref.current = null;
    }
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  useEffect(() => {
    clearTimers();
    if (open) {
      setState((prev) => (prev === "open" ? "open" : prev === "exiting" ? "exiting" : "entering"));
      rafRef.current = window.requestAnimationFrame(() => {
        raf2Ref.current = window.requestAnimationFrame(() => {
          setState("open");
        });
      });
    } else if (stateRef.current !== "closed") {
      setState("exiting");
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        setState("closed");
      }, fallbackMs);
    }
    return clearTimers;
  }, [open, fallbackMs, clearTimers]);

  const onTransitionEnd = useCallback(
    (e: React.TransitionEvent<HTMLElement>) => {
      if (e.target !== e.currentTarget) return;
      if (e.propertyName !== "opacity" && e.propertyName !== "transform") return;
      setState((prev) => {
        if (prev !== "exiting") return prev;
        if (timerRef.current !== null) {
          window.clearTimeout(timerRef.current);
          timerRef.current = null;
        }
        return "closed";
      });
    },
    [],
  );

  return {
    mounted: state !== "closed",
    state,
    onTransitionEnd,
  };
}

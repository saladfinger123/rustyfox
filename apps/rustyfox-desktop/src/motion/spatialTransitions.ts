import { flushSync } from "react-dom";
import type { ResolvedMotion } from "../types";
import { safeAnimate } from "./animate";
import { getDocumentMotionMode, MOTION_DURATIONS, MOTION_EASINGS, MOTION_LIMITS } from "./tokens";

function supportsDocumentViewTransition(): boolean {
  return (
    typeof document !== "undefined" &&
    typeof (document as Document & { startViewTransition?: unknown }).startViewTransition ===
      "function"
  );
}

export interface PointOrigin {
  x: number;
  y: number;
}

export const IFRAME_THEME_READY_EVENT = "rf-iframe-theme-ready";

export function notifyReadingIframeThemeReady(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(IFRAME_THEME_READY_EVENT));
  }
}

function hasVisibleReadingIframe(): boolean {
  if (typeof document === "undefined") return false;
  const frames = document.querySelectorAll<HTMLIFrameElement>(
    "iframe.rf-iframe-paper, iframe.rf-conv-iframe",
  );
  for (const frame of frames) {
    if (frame.closest('[data-dark-safe-paper="1"]')) continue;
    const rect = frame.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) return true;
  }
  return false;
}

function waitForIframeThemeReady(timeoutMs: number): Promise<boolean> {
  if (!hasVisibleReadingIframe()) {
    return Promise.resolve(true);
  }
  return new Promise((resolve) => {
    let settled = false;
    const done = (ready: boolean) => {
      if (settled) return;
      settled = true;
      window.removeEventListener(IFRAME_THEME_READY_EVENT, onReady);
      window.clearTimeout(timer);
      resolve(ready);
    };
    const onReady = () => done(true);
    const timer = window.setTimeout(() => done(false), timeoutMs);
    window.addEventListener(IFRAME_THEME_READY_EVENT, onReady, { once: true });
  });
}

/**
 * C4: Circular theme reveal radiating from the clicked button coordinates.
 * Waits up to 150ms for any visible reading-pane iframe to apply the new theme;
 * if readiness exceeds 150ms, skips the transition and falls back to an instant switch.
 */
export async function runThemeReveal({
  origin,
  motionMode,
  applyTheme,
  timeoutMs = MOTION_LIMITS.viewTransitionTimeoutMs,
}: {
  origin?: PointOrigin | null;
  motionMode?: ResolvedMotion;
  applyTheme: () => void;
  timeoutMs?: number;
}): Promise<{ usedReveal: boolean; timedOut: boolean }> {
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode !== "full" || !supportsDocumentViewTransition() || typeof window === "undefined") {
    applyTheme();
    return { usedReveal: false, timedOut: false };
  }

  const x = origin ? origin.x : window.innerWidth - 150;
  const y = origin ? origin.y : 19;
  const maxRadius = Math.hypot(
    Math.max(x, window.innerWidth - x),
    Math.max(y, window.innerHeight - y),
  );

  type DocWithVT = Document & {
    startViewTransition: (cb: () => void | Promise<void>) => {
      ready: Promise<void>;
      finished: Promise<void>;
      skipTransition?: () => void;
    };
  };

  let timedOut = false;
  let transition: ReturnType<DocWithVT["startViewTransition"]>;
  try {
    transition = (document as DocWithVT).startViewTransition(async () => {
      flushSync(() => {
        applyTheme();
      });
      const ready = await waitForIframeThemeReady(timeoutMs);
      if (!ready) {
        timedOut = true;
        transition?.skipTransition?.();
      }
    });
  } catch {
    applyTheme();
    return { usedReveal: false, timedOut: false };
  }

  try {
    await transition.ready;
    if (!timedOut && typeof document.documentElement.animate === "function") {
      document.documentElement.animate(
        {
          clipPath: [
            `circle(0px at ${x.toFixed(1)}px ${y.toFixed(1)}px)`,
            `circle(${maxRadius.toFixed(1)}px at ${x.toFixed(1)}px ${y.toFixed(1)}px)`,
          ],
        },
        {
          duration: 540,
          easing: MOTION_EASINGS.out,
          pseudoElement: "::view-transition-new(root)",
        },
      );
    }
  } catch {
    // Transition skipped or interrupted — final state is already applied
  }
  transition.finished.catch(() => undefined);
  return { usedReveal: !timedOut, timedOut };
}

function escapeAttrValue(val: string): string {
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
    return CSS.escape(val);
  }
  return val.replace(/["\\]/g, "\\$&");
}

/**
 * C4: Shared-element title morph when opening a message from MailList into a tab,
 * or returning the closing tab title back into a still-visible MailList row.
 */
export function runMessageTitleTransition({
  messageId,
  direction,
  motionMode,
  update,
}: {
  messageId: string;
  direction: "open" | "close";
  motionMode?: ResolvedMotion;
  update: () => void;
}): void {
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode !== "full" || !supportsDocumentViewTransition() || typeof document === "undefined") {
    update();
    return;
  }

  const escaped = escapeAttrValue(messageId);
  const srcSelector =
    direction === "open"
      ? `[data-vt-msg-id="${escaped}"]`
      : `[data-vt-tab-msg-id="${escaped}"]`;
  const dstSelector =
    direction === "open"
      ? `[data-vt-tab-msg-id="${escaped}"]`
      : `[data-vt-msg-id="${escaped}"]`;

  const sourceEl = document.querySelector<HTMLElement>(srcSelector);
  if (!sourceEl) {
    update();
    return;
  }

  const VT_NAME = "rf-msg-title";
  sourceEl.style.viewTransitionName = VT_NAME;
  let targetEl: HTMLElement | null = null;

  type DocWithVT = Document & {
    startViewTransition: (cb: () => void) => { finished: Promise<void> };
  };

  try {
    const transition = (document as DocWithVT).startViewTransition(() => {
      sourceEl.style.viewTransitionName = "";
      flushSync(() => {
        update();
      });
      const candidate = document.querySelector<HTMLElement>(dstSelector);
      if (candidate) {
        const rect = candidate.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          targetEl = candidate;
          targetEl.style.viewTransitionName = VT_NAME;
        }
      }
    });
    void transition.finished.catch(() => undefined).finally(() => {
      sourceEl.style.viewTransitionName = "";
      if (targetEl) targetEl.style.viewTransitionName = "";
    });
  } catch {
    sourceEl.style.viewTransitionName = "";
    update();
  }
}

/**
 * C4: Directional panel entrance for workspace tabs (horizontal) and settings sections (vertical).
 * Keeps mounted DOM intact (preserving Compose TipTap editors and Mail scroll position).
 */
export function animateDirectionalPanel(
  el: HTMLElement | null | undefined,
  axis: "x" | "y",
  direction: 1 | -1,
  motionMode?: ResolvedMotion,
): void {
  if (!el) return;
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") return;
  const offset = axis === "x" ? `${direction * 18}px 0px` : `0px ${direction * 14}px`;
  safeAnimate(
    el,
    [
      { translate: offset, opacity: 0.55 },
      { translate: "0px 0px", opacity: 1 },
    ],
    {
      duration: MOTION_DURATIONS.fast,
      easing: MOTION_EASINGS.out,
      motionMode: mode,
      reducedKeyframes: [{ opacity: 0.6 }, { opacity: 1 }],
      reducedDuration: MOTION_DURATIONS.reducedFade,
    },
  );
}

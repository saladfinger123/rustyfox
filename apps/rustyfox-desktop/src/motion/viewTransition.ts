import type { ResolvedMotion } from "../types";
import { getDocumentMotionMode, MOTION_LIMITS } from "./tokens";

interface ViewTransitionLike {
  ready: Promise<void>;
  finished: Promise<void>;
  updateCallbackDone: Promise<void>;
  skipTransition?: () => void;
}

type StartViewTransitionFn = (
  arg:
    | (() => void | Promise<void>)
    | { update: () => void | Promise<void>; types?: string[] },
) => ViewTransitionLike;

export interface RunViewTransitionOptions {
  update: () => void | Promise<void>;
  motionMode?: ResolvedMotion;
  /** Optional element scope for Chromium 147+ element-scoped view transitions. */
  scope?: HTMLElement | null;
  /** Optional View Transition types (e.g. ["tab-forward"], ["theme-reveal"]). */
  types?: string[];
  /** Optional readiness timeout before falling back to an immediate update. */
  timeoutMs?: number;
}

export function supportsDocumentViewTransition(): boolean {
  return (
    typeof document !== "undefined" &&
    typeof (document as Document & { startViewTransition?: unknown }).startViewTransition ===
      "function"
  );
}

export function supportsElementViewTransition(el: HTMLElement | null | undefined): boolean {
  return Boolean(
    el &&
      typeof (el as HTMLElement & { startViewTransition?: unknown }).startViewTransition ===
        "function",
  );
}

/**
 * Capability-checked View Transition wrapper supporting both document-level
 * and Chromium 147+ element-scoped transitions. Falls back cleanly to a direct
 * state update whenever unsupported, disabled, or timed out.
 */
export async function runViewTransition({
  update,
  motionMode,
  scope = null,
  types,
  timeoutMs = MOTION_LIMITS.viewTransitionTimeoutMs,
}: RunViewTransitionOptions): Promise<ViewTransitionLike | null> {
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") {
    await update();
    return null;
  }

  let startFn: StartViewTransitionFn | null = null;
  if (scope && supportsElementViewTransition(scope)) {
    const fn = (scope as HTMLElement & { startViewTransition: StartViewTransitionFn })
      .startViewTransition;
    startFn = fn.bind(scope);
  } else if (!scope && supportsDocumentViewTransition()) {
    const fn = (document as Document & { startViewTransition: StartViewTransitionFn })
      .startViewTransition;
    startFn = fn.bind(document);
  }

  if (!startFn) {
    await update();
    return null;
  }

  let transition: ViewTransitionLike;
  try {
    if (types && types.length > 0) {
      try {
        transition = startFn({ update, types });
      } catch {
        transition = startFn(update);
      }
    } else {
      transition = startFn(update);
    }
  } catch {
    await update();
    return null;
  }

  if (timeoutMs > 0) {
    let timer: number | null = null;
    try {
      await Promise.race([
        transition.ready.catch(() => undefined),
        new Promise<void>((resolve) => {
          timer = window.setTimeout(() => {
            timer = null;
            try {
              transition.skipTransition?.();
            } catch {
              // ignore
            }
            resolve();
          }, timeoutMs);
        }),
      ]);
    } finally {
      if (timer !== null) {
        window.clearTimeout(timer);
      }
    }
  }

  transition.finished.catch(() => undefined);
  return transition;
}

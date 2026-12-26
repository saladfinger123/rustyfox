import type { ResolvedMotion } from "../types";
import { getDocumentMotionMode, MOTION_DURATIONS, MOTION_EASINGS } from "./tokens";

export interface MotionHandle {
  animation: Animation | null;
  finished: Promise<void>;
  cancel: () => void;
  finish: () => void;
}

export interface SafeAnimateOptions extends KeyframeAnimationOptions {
  motionMode?: ResolvedMotion;
  /**
   * Optional keyframes used when motionMode === "reduced".
   * Pass `null` to skip animation completely in reduced mode.
   * Omit to fall back to a short opacity-only fade if opacity is present, otherwise skip.
   */
  reducedKeyframes?: Keyframe[] | PropertyIndexedKeyframes | null;
  reducedDuration?: number;
}

const NOOP_HANDLE: MotionHandle = {
  animation: null,
  finished: Promise.resolve(),
  cancel: () => {},
  finish: () => {},
};

export function supportsWebAnimations(el: Element | null | undefined): el is Element {
  return Boolean(el && typeof (el as HTMLElement).animate === "function");
}

function deriveReducedKeyframes(
  keyframes: Keyframe[] | PropertyIndexedKeyframes,
): Keyframe[] | null {
  if (Array.isArray(keyframes)) {
    const opacities = keyframes
      .map((kf) => kf.opacity)
      .filter((v): v is string | number => v !== undefined);
    if (opacities.length >= 2) {
      return [{ opacity: opacities[0] }, { opacity: opacities[opacities.length - 1] }];
    }
    return null;
  }
  const op = keyframes.opacity;
  if (Array.isArray(op) && op.length >= 2) {
    return [{ opacity: op[0] }, { opacity: op[op.length - 1] }];
  }
  return null;
}

/**
 * Capability-checked, interruptible WAAPI wrapper.
 * Never throws in environments without WAAPI (e.g. jsdom) or on animation cancellation.
 */
export function safeAnimate(
  el: Element | null | undefined,
  keyframes: Keyframe[] | PropertyIndexedKeyframes,
  options: SafeAnimateOptions = {},
): MotionHandle {
  if (!supportsWebAnimations(el)) {
    return NOOP_HANDLE;
  }
  const mode = options.motionMode ?? getDocumentMotionMode();
  if (mode === "off") {
    return NOOP_HANDLE;
  }

  let effectiveKeyframes: Keyframe[] | PropertyIndexedKeyframes = keyframes;
  let effectiveDuration = options.duration ?? MOTION_DURATIONS.fast;
  let effectiveEasing = options.easing ?? MOTION_EASINGS.out;
  let effectiveDelay = options.delay ?? 0;

  if (mode === "reduced") {
    if (options.reducedKeyframes === null) {
      return NOOP_HANDLE;
    }
    const reduced =
      options.reducedKeyframes !== undefined
        ? options.reducedKeyframes
        : deriveReducedKeyframes(keyframes);
    if (!reduced) {
      return NOOP_HANDLE;
    }
    effectiveKeyframes = reduced;
    effectiveDuration = options.reducedDuration ?? MOTION_DURATIONS.reducedFade;
    effectiveEasing = MOTION_EASINGS.out;
    effectiveDelay = 0;
  }

  let anim: Animation;
  try {
    anim = el.animate(effectiveKeyframes, {
      duration: effectiveDuration,
      easing: effectiveEasing,
      delay: effectiveDelay,
      fill: options.fill ?? "none",
      composite: options.composite,
      id: options.id,
    });
  } catch {
    return NOOP_HANDLE;
  }

  const finished = Promise.resolve(anim.finished)
    .then(() => undefined)
    .catch(() => undefined);

  return {
    animation: anim,
    finished,
    cancel: () => {
      try {
        anim.cancel();
      } catch {
        // Ignore already-cancelled animations
      }
    },
    finish: () => {
      try {
        anim.finish();
      } catch {
        // Ignore finished/cancelled animations
      }
    },
  };
}

/**
 * Parse current interpolated Y offset (in px) of the independent CSS `translate` property.
 * Used when interrupting an in-flight row shift so the new spring continues seamlessly
 * from the row's current visual position.
 */
export function getVisualTranslateY(el: HTMLElement | null | undefined): number {
  if (!el || typeof window === "undefined" || typeof window.getComputedStyle !== "function") {
    return 0;
  }
  try {
    const raw = window.getComputedStyle(el).translate;
    if (!raw || raw === "none") return 0;
    const parts = raw.trim().split(/\s+/);
    if (parts.length < 2) return 0;
    const parsed = Number.parseFloat(parts[1]);
    return Number.isFinite(parsed) ? parsed : 0;
  } catch {
    return 0;
  }
}

export function cancelElementAnimations(el: Element | null | undefined): void {
  if (!el || typeof el.getAnimations !== "function") return;
  try {
    for (const anim of el.getAnimations()) {
      anim.cancel();
    }
  } catch {
    // Ignore unsupported or detached elements
  }
}

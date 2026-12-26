import type { MotionPreference, ResolvedMotion } from "../types";

export const MOTION_DURATIONS = {
  micro: 100,
  fast: 210,
  move: 380,
  hero: 640,
  reducedFade: 110,
  arrivalAccent: 1400,
} as const;

export const MOTION_EASINGS = {
  out: "cubic-bezier(0.22, 1, 0.36, 1)",
  in: "cubic-bezier(0.4, 0, 1, 1)",
  press: "cubic-bezier(0.2, 0, 0, 1)",
  // Underdamped spring curve (~3.4% peak overshoot, strictly <= 5%)
  spring:
    "linear(0, 0.014, 0.052, 0.111, 0.186, 0.273, 0.368, 0.465, 0.562, 0.654, 0.739, 0.815, 0.88, 0.933, 0.974, 1.003, 1.022, 1.032, 1.034, 1.031, 1.025, 1.018, 1.011, 1.005, 1.001, 0.999, 0.998, 0.999, 1)",
  // Snappier spring (~2.8% peak overshoot) for short shifts and interactive settles
  springSnappy:
    "linear(0, 0.025, 0.09, 0.184, 0.298, 0.422, 0.548, 0.668, 0.775, 0.865, 0.935, 0.985, 1.016, 1.028, 1.027, 1.02, 1.011, 1.004, 1, 0.999, 1)",
} as const;

export const MOTION_LIMITS = {
  staggerStepMs: 14,
  maxStaggerRows: 6,
  maxAnimatedDeltaRows: 30,
  viewTransitionTimeoutMs: 150,
} as const;

/**
 * Resolve effective motion level from user preference and OS prefers-reduced-motion.
 * When preference is "system", OS reduced-motion maps to "reduced" (short fades only)
 * and standard OS motion maps to "full". Explicit user choices always win.
 */
export function resolveMotionMode(
  pref: MotionPreference,
  systemReduced: boolean,
): ResolvedMotion {
  if (pref === "system") {
    return systemReduced ? "reduced" : "full";
  }
  return pref;
}

export function getDocumentMotionMode(): ResolvedMotion {
  if (typeof document !== "undefined") {
    const attr = document.documentElement.getAttribute("data-motion");
    if (attr === "full" || attr === "reduced" || attr === "off") {
      return attr;
    }
  }
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "reduced" : "full";
  }
  return "full";
}

export function supportsCssLinearEasing(): boolean {
  if (typeof CSS === "undefined" || typeof CSS.supports !== "function") {
    return false;
  }
  try {
    return CSS.supports("animation-timing-function", "linear(0, 1)");
  } catch {
    return false;
  }
}

export function resolveSpringEasing(kind: "spring" | "springSnappy" = "spring"): string {
  return supportsCssLinearEasing() ? MOTION_EASINGS[kind] : MOTION_EASINGS.out;
}

import { useEffect, useLayoutEffect, useRef } from "react";
import type { ResolvedMotion } from "../types";
import { safeAnimate, supportsWebAnimations } from "./animate";
import { getDocumentMotionMode, MOTION_DURATIONS, MOTION_EASINGS, resolveSpringEasing } from "./tokens";

const BURST_ANGLES_DEG = [0, 45, 90, 135, 180, 225, 270, 315] as const;

/**
 * C3: Star icon spring bounce + 8 radial micro-dots burst.
 * Uses pure compositor properties (`translate`, `scale`, `opacity`), zero gradients/glow,
 * `pointer-events: none`, and guarantees DOM cleanup on completion or cancellation.
 */
export function triggerStarBurst(
  anchorEl: HTMLElement | null | undefined,
  motionMode?: ResolvedMotion,
): void {
  if (!anchorEl) return;
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") return;

  const iconEl = anchorEl.querySelector("svg") ?? anchorEl;
  safeAnimate(
    iconEl,
    [
      { scale: "1" },
      { scale: "1.32", offset: 0.42 },
      { scale: "0.94", offset: 0.74 },
      { scale: "1" },
    ],
    {
      duration: 280,
      easing: resolveSpringEasing("springSnappy"),
      motionMode: mode,
      reducedKeyframes: [{ opacity: 0.55 }, { opacity: 1 }],
      reducedDuration: MOTION_DURATIONS.reducedFade,
    },
  );

  if (mode !== "full" || typeof document === "undefined" || !supportsWebAnimations(anchorEl)) {
    return;
  }

  const rect = anchorEl.getBoundingClientRect();
  if (rect.width <= 0 && rect.height <= 0) return;

  const cx = rect.left + rect.width / 2;
  const cy = rect.top + rect.height / 2;
  const host = document.createElement("div");
  host.className = "rf-star-burst";
  host.setAttribute("aria-hidden", "true");
  host.style.left = `${cx}px`;
  host.style.top = `${cy}px`;

  const finishes: Promise<void>[] = [];
  for (let i = 0; i < BURST_ANGLES_DEG.length; i += 1) {
    const dot = document.createElement("span");
    dot.className = "rf-star-burst-dot";
    const rad = (BURST_ANGLES_DEG[i] * Math.PI) / 180;
    const dist = i % 2 === 0 ? 15 : 11;
    const dx = Math.cos(rad) * dist;
    const dy = Math.sin(rad) * dist;
    host.appendChild(dot);

    const handle = safeAnimate(
      dot,
      [
        { translate: "0px 0px", scale: "0.4", opacity: 1 },
        { translate: `${dx.toFixed(1)}px ${dy.toFixed(1)}px`, scale: "1", opacity: 1, offset: 0.55 },
        { translate: `${(dx * 1.18).toFixed(1)}px ${(dy * 1.18).toFixed(1)}px`, scale: "0.2", opacity: 0 },
      ],
      {
        duration: 320,
        easing: MOTION_EASINGS.out,
        fill: "forwards",
        motionMode: mode,
        reducedKeyframes: null,
      },
    );
    finishes.push(handle.finished);
  }

  document.body.appendChild(host);
  void Promise.all(finishes).finally(() => {
    host.remove();
  });
}

/**
 * C3: Rolling numeric counter for unread badges and message counts.
 * Rolls upward on increment and downward on decrement; skips initial mount and non-full modes.
 */
export function RollingNumber({
  value,
  className,
}: {
  value: number;
  className?: string;
}) {
  const prevRef = useRef<number>(value);
  const spanRef = useRef<HTMLSpanElement | null>(null);

  useLayoutEffect(() => {
    const prev = prevRef.current;
    prevRef.current = value;
    if (prev === value) return;
    const el = spanRef.current;
    if (!el) return;
    const mode = getDocumentMotionMode();
    if (mode === "off") return;
    const deltaY = value > prev ? 9 : -9;
    safeAnimate(
      el,
      [
        { translate: `0px ${deltaY}px`, opacity: 0.25 },
        { translate: "0px 0px", opacity: 1 },
      ],
      {
        duration: MOTION_DURATIONS.fast,
        easing: resolveSpringEasing("springSnappy"),
        motionMode: mode,
        reducedKeyframes: [{ opacity: 0.45 }, { opacity: 1 }],
        reducedDuration: MOTION_DURATIONS.reducedFade,
      },
    );
  }, [value]);

  return (
    <span className={`rf-rolling-num-clip${className ? ` ${className}` : ""}`}>
      <span ref={spanRef} className="rf-rolling-num-inner tabular">
        {value}
      </span>
    </span>
  );
}

/**
 * C3: Undo toast countdown SVG ring (finite 1-shot animation, pauses on toast hover).
 */
export function UndoCountdownRing({ durationMs = 8000 }: { durationMs?: number }) {
  const radius = 6;
  const circumference = 2 * Math.PI * radius;
  return (
    <svg
      className="rf-undo-ring-svg"
      width="16"
      height="16"
      viewBox="0 0 16 16"
      aria-hidden="true"
      style={{ ["--rf-ring-dur" as string]: `${durationMs}ms` }}
    >
      <circle
        className="rf-undo-ring-track"
        cx="8"
        cy="8"
        r={radius}
        fill="none"
        strokeWidth="1.75"
      />
      <circle
        className="rf-undo-ring-progress"
        cx="8"
        cy="8"
        r={radius}
        fill="none"
        strokeWidth="1.75"
        strokeDasharray={circumference}
        strokeDashoffset={0}
        transform="rotate(-90 8 8)"
      />
    </svg>
  );
}

/**
 * C3: Smooth horizontal sliding highlight pill inside `.rf-segmented` radio groups.
 * Measures the active `[role="radio"][aria-checked="true"]` button and glides on change.
 */
export function useSegmentedThumbGlide(
  containerRef: React.RefObject<HTMLElement | null>,
  depsKey: string,
): void {
  const prevRectsRef = useRef<Map<HTMLElement, { left: number; width: number }>>(new Map());

  useEffect(() => {
    const root = containerRef.current;
    if (!root) return;
    const mode = getDocumentMotionMode();
    const groups = root.querySelectorAll<HTMLElement>(".rf-segmented");
    groups.forEach((group) => {
      const activeBtn = group.querySelector<HTMLElement>('[role="radio"][aria-checked="true"]');
      if (!activeBtn) return;
      const nextLeft = activeBtn.offsetLeft;
      const nextWidth = activeBtn.offsetWidth;
      if (nextWidth <= 0) return;

      const prev = prevRectsRef.current.get(group);
      prevRectsRef.current.set(group, { left: nextLeft, width: nextWidth });
      if (!prev || (prev.left === nextLeft && prev.width === nextWidth)) return;
      if (mode !== "full") return;

      const dx = prev.left - nextLeft;
      const sx = prev.width / Math.max(1, nextWidth);
      safeAnimate(
        activeBtn,
        [
          { translate: `${dx}px 0px`, scale: `${sx.toFixed(3)} 1` },
          { translate: "0px 0px", scale: "1 1" },
        ],
        {
          duration: 240,
          easing: resolveSpringEasing("springSnappy"),
          motionMode: mode,
          reducedKeyframes: null,
        },
      );
    });
  }, [containerRef, depsKey]);
}

/**
 * C3: Vertical sliding highlight glide for sidebar nav items or command palette rows.
 * Animates a dedicated `pointer-events: none` glide overlay from previous active row to new active row.
 */
export function useVerticalRowGlide(
  containerRef: React.RefObject<HTMLElement | null>,
  glideElRef: React.RefObject<HTMLElement | null>,
  activeSelector: string,
  activeKey: string | number | null,
  enabled = true,
): void {
  const prevRectRef = useRef<{ top: number; height: number; left: number; width: number } | null>(null);
  const prevKeyRef = useRef<string | number | null>(activeKey);

  useLayoutEffect(() => {
    const container = containerRef.current;
    const glide = glideElRef.current;
    if (!container || !glide || !enabled) {
      prevRectRef.current = null;
      prevKeyRef.current = activeKey;
      return;
    }

    const activeEl = container.querySelector<HTMLElement>(activeSelector);
    if (!activeEl) {
      prevRectRef.current = null;
      prevKeyRef.current = activeKey;
      return;
    }

    const cRect = container.getBoundingClientRect();
    const aRect = activeEl.getBoundingClientRect();
    const nextTop = aRect.top - cRect.top + container.scrollTop;
    const nextLeft = aRect.left - cRect.left + container.scrollLeft;
    const nextHeight = aRect.height;
    const nextWidth = aRect.width;

    const prev = prevRectRef.current;
    const keyChanged = prevKeyRef.current !== activeKey;
    prevKeyRef.current = activeKey;
    prevRectRef.current = { top: nextTop, height: nextHeight, left: nextLeft, width: nextWidth };

    const mode = getDocumentMotionMode();
    if (!prev || !keyChanged || mode !== "full" || nextHeight <= 0 || nextWidth <= 0) {
      return;
    }

    const dy = prev.top - nextTop;
    if (Math.abs(dy) < 1) return;

    glide.style.top = `${nextTop}px`;
    glide.style.left = `${nextLeft}px`;
    glide.style.width = `${nextWidth}px`;
    glide.style.height = `${nextHeight}px`;

    const handle = safeAnimate(
      glide,
      [
        { translate: `0px ${dy}px`, opacity: 0.9 },
        { translate: "0px 0px", opacity: 0.9, offset: 0.78 },
        { translate: "0px 0px", opacity: 0 },
      ],
      {
        duration: 240,
        easing: resolveSpringEasing("springSnappy"),
        fill: "none",
        motionMode: mode,
        reducedKeyframes: null,
      },
    );
    return () => {
      handle.cancel();
    };
  }, [containerRef, glideElRef, activeSelector, activeKey, enabled]);
}

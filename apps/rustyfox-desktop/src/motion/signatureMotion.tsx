import type { ResolvedMotion } from "../types";
import { safeAnimate, supportsWebAnimations } from "./animate";
import { getDocumentMotionMode, MOTION_DURATIONS, MOTION_EASINGS, resolveSpringEasing } from "./tokens";

/**
 * C5: Flat geometric folded .eml envelope with Rust-Fox Copper ear corner.
 * Matches BrandMark.tsx polygon geometry with zero gradients or shadows.
 */
export function FoldedEnvelopeIcon({ size = 22, className }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      className={className}
      aria-hidden="true"
    >
      <polygon
        points="12,10 24.5,21 52,21 52,27 32,40 12,27"
        fill="var(--brand-sheet-top, #161616)"
      />
      <polygon
        points="39.5,18.5 52,9 52,18.5"
        fill="var(--brand-ear, #c2410c)"
      />
      <polygon
        points="12,30.5 32,43.5 52,30.5 52,54 12,54"
        fill="var(--brand-sheet-base, #161616)"
      />
    </svg>
  );
}

/**
 * C5: Inbox Zero stroke-drawn fox-ear fold emblem.
 * Rendered ONLY when the user actively clears the last remaining message in Inbox.
 */
export function InboxZeroFoxMark({ animate }: { animate: boolean }) {
  return (
    <svg
      className={`rf-inbox-zero-svg${animate ? " is-animated" : ""}`}
      width="56"
      height="56"
      viewBox="0 0 64 64"
      fill="none"
      aria-hidden="true"
    >
      <polygon
        className="rf-iz-stroke rf-iz-sheet"
        points="12,10 24.5,21 52,21 52,27 32,40 12,27"
        pathLength={100}
      />
      <polygon
        className="rf-iz-stroke rf-iz-body"
        points="12,30.5 32,43.5 52,30.5 52,54 12,54"
        pathLength={100}
      />
      <polygon
        className="rf-iz-stroke rf-iz-ear"
        points="39.5,18.5 52,9 52,18.5"
        pathLength={100}
      />
    </svg>
  );
}

function escapeAttr(val: string): string {
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
    return CSS.escape(val);
  }
  return val.replace(/["\\]/g, "\\$&");
}

function findSentFolderTarget(accountId?: string | null): HTMLElement | null {
  if (typeof document === "undefined") return null;
  if (accountId) {
    const exact = document.querySelector<HTMLElement>(
      `[data-folder-role="sent"][data-account-id="${escapeAttr(accountId)}"]`,
    );
    if (exact) {
      const r = exact.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) return exact;
    }
  }
  const fallback = document.querySelector<HTMLElement>('[data-folder-role="sent"]');
  if (fallback) {
    const r = fallback.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) return fallback;
  }
  return null;
}

/**
 * C5: Brief folder absorb settle when a sent envelope lands or dragged mail is dropped.
 */
export function animateFolderAbsorb(
  folderEl: HTMLElement | null | undefined,
  motionMode?: ResolvedMotion,
): void {
  if (!folderEl) return;
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") return;
  safeAnimate(
    folderEl,
    [
      { scale: "1" },
      { scale: "1.035", offset: 0.42 },
      { scale: "0.99", offset: 0.76 },
      { scale: "1" },
    ],
    {
      duration: 240,
      easing: resolveSpringEasing("springSnappy"),
      motionMode: mode,
      reducedKeyframes: [{ opacity: 0.65 }, { opacity: 1 }],
      reducedDuration: MOTION_DURATIONS.reducedFade,
    },
  );
}

/**
 * C5: Unfold animation back into ComposeTab when SMTP rejects a scheduled send (`failed`).
 */
export function animateEnvelopeUnfold(
  composeEl: HTMLElement | null | undefined,
  motionMode?: ResolvedMotion,
): void {
  if (!composeEl) return;
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") return;
  safeAnimate(
    composeEl,
    [
      { scale: "0.985", translate: "0px -6px", opacity: 0.8 },
      { scale: "1", translate: "0px 0px", opacity: 1 },
    ],
    {
      duration: 240,
      easing: resolveSpringEasing("springSnappy"),
      motionMode: mode,
      reducedKeyframes: [{ opacity: 0.75 }, { opacity: 1 }],
      reducedDuration: MOTION_DURATIONS.reducedFade,
    },
  );
}

/**
 * C5: Launch folded copper-ear envelope along a quadratic Bezier arc into Sidebar "Sent".
 * MUST be invoked only after SMTP acceptance (`sent` / `sent_copy_saved`), never on `unknown`.
 */
export function launchSendEnvelopeFlight({
  sourceEl,
  accountId,
  motionMode,
}: {
  sourceEl?: HTMLElement | null;
  accountId?: string | null;
  motionMode?: ResolvedMotion;
}): boolean {
  if (typeof document === "undefined" || typeof window === "undefined") return false;
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") return false;

  const targetEl = findSentFolderTarget(accountId);
  if (mode === "reduced") {
    if (targetEl) animateFolderAbsorb(targetEl, mode);
    return false;
  }

  const srcRect = sourceEl?.getBoundingClientRect();
  const startX =
    srcRect && srcRect.width > 0
      ? srcRect.left + Math.min(srcRect.width * 0.35, 140)
      : window.innerWidth * 0.5;
  const startY =
    srcRect && srcRect.height > 0 ? srcRect.top + 28 : 96;

  const dstRect = targetEl?.getBoundingClientRect();
  const endX = dstRect ? dstRect.left + dstRect.width * 0.45 : 88;
  const endY = dstRect ? dstRect.top + dstRect.height * 0.5 : 180;

  const host = document.createElement("div");
  host.className = "rf-send-flight";
  host.setAttribute("aria-hidden", "true");
  host.style.left = `${startX - 18}px`;
  host.style.top = `${startY - 14}px`;
  host.innerHTML =
    '<svg width="36" height="36" viewBox="0 0 64 64" aria-hidden="true">' +
    '<polygon points="12,10 24.5,21 52,21 52,27 32,40 12,27" fill="var(--brand-sheet-top,#161616)"/>' +
    '<polygon points="39.5,18.5 52,9 52,18.5" fill="var(--brand-ear,#c2410c)"/>' +
    '<polygon points="12,30.5 32,43.5 52,30.5 52,54 12,54" fill="var(--brand-sheet-base,#161616)"/>' +
    "</svg>";
  document.body.appendChild(host);

  if (!supportsWebAnimations(host)) {
    (host as HTMLElement).remove();
    if (targetEl) animateFolderAbsorb(targetEl, mode);
    return false;
  }

  const dx = endX - startX;
  const dy = endY - startY;
  // Control point lifts upward along the flight path for a crisp parabolic arc
  const ctrlX = dx * 0.45;
  const ctrlY = Math.min(0, dy) - Math.min(110, Math.max(48, Math.hypot(dx, dy) * 0.22));

  const steps = 8;
  const keyframes: Keyframe[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const t = i / steps;
    const inv = 1 - t;
    const px = inv * inv * 0 + 2 * inv * t * ctrlX + t * t * dx;
    const py = inv * inv * 0 + 2 * inv * t * ctrlY + t * t * dy;
    const rot = -8 + t * -14;
    const sc = 1.06 - t * 0.54;
    const op = t > 0.82 ? Math.max(0, 1 - (t - 0.82) / 0.18) : 1;
    keyframes.push({
      translate: `${px.toFixed(1)}px ${py.toFixed(1)}px`,
      rotate: `${rot.toFixed(1)}deg`,
      scale: sc.toFixed(3),
      opacity: Number(op.toFixed(2)),
    });
  }

  const handle = safeAnimate(host, keyframes, {
    duration: 460,
    easing: MOTION_EASINGS.out,
    fill: "forwards",
    motionMode: mode,
    reducedKeyframes: null,
  });

  void handle.finished.finally(() => {
    host.remove();
    if (targetEl) animateFolderAbsorb(targetEl, mode);
  });
  return true;
}

/**
 * C5: Attach a crisp flat stacked-card drag image showing subject & count badge.
 * Immediately cleans up its temporary off-screen host on the next frame.
 */
export function attachStackedDragImage(
  dataTransfer: DataTransfer,
  {
    count,
    label,
    motionMode,
  }: {
    count: number;
    label: string;
    motionMode?: ResolvedMotion;
  },
): void {
  if (typeof document === "undefined" || typeof dataTransfer.setDragImage !== "function") {
    return;
  }
  const mode = motionMode ?? getDocumentMotionMode();
  if (mode === "off") return;

  const host = document.createElement("div");
  host.className = "rf-drag-stack-ghost";
  host.setAttribute("aria-hidden", "true");

  if (count > 2) {
    const back2 = document.createElement("div");
    back2.className = "rf-drag-stack-layer layer-2";
    host.appendChild(back2);
  }
  if (count > 1) {
    const back1 = document.createElement("div");
    back1.className = "rf-drag-stack-layer layer-1";
    host.appendChild(back1);
  }

  const top = document.createElement("div");
  top.className = "rf-drag-stack-top";
  const text = document.createElement("span");
  text.className = "rf-drag-stack-label";
  text.textContent = label.trim() || "(No subject)";
  top.appendChild(text);

  if (count > 1) {
    const badge = document.createElement("span");
    badge.className = "rf-drag-stack-count tabular";
    badge.textContent = String(count);
    top.appendChild(badge);
  }
  host.appendChild(top);
  document.body.appendChild(host);

  try {
    dataTransfer.setDragImage(host, 18, 16);
  } catch {
    host.remove();
    return;
  }

  const cleanup = () => host.remove();
  if (typeof requestAnimationFrame === "function") {
    requestAnimationFrame(() => requestAnimationFrame(cleanup));
  } else {
    window.setTimeout(cleanup, 32);
  }
}

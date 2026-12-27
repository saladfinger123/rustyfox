import { useEffect, useId, useRef } from "react";
import type React from "react";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { MODAL_FOCUSABLE_SELECTOR, useModalKeyTrap } from "../hooks/useModalKeyTrap";
import { useI18n } from "../i18n";

interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description: string;
  cancelLabel?: string;
  secondaryLabel?: string;
  secondaryDanger?: boolean;
  confirmLabel: string;
  confirmDanger?: boolean;
  /** Explicitly choose which button receives initial focus ("cancel" defaults to first/cancel button). */
  initialFocus?: "confirm" | "cancel";
  busy?: boolean;
  onCancel: () => void;
  onSecondary?: () => void;
  onConfirm: () => void;
}

const FOCUSABLE_SELECTOR = MODAL_FOCUSABLE_SELECTOR;

export function ConfirmDialog({
  open,
  title,
  description,
  cancelLabel,
  secondaryLabel,
  secondaryDanger = false,
  confirmLabel,
  confirmDanger = false,
  initialFocus,
  busy = false,
  onCancel,
  onSecondary,
  onConfirm,
}: ConfirmDialogProps) {
  const { t } = useI18n();
  const resolvedCancelLabel = cancelLabel ?? t("common.cancel");
  const titleId = useId();
  const descId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const snapshotRef = useRef({ title, description, resolvedCancelLabel, secondaryLabel, confirmLabel });
  if (open) {
    snapshotRef.current = { title, description, resolvedCancelLabel, secondaryLabel, confirmLabel };
  }
  const snap = open ? { title, description, resolvedCancelLabel, secondaryLabel, confirmLabel } : snapshotRef.current;

  const { mounted, state, onTransitionEnd } = useAnimatedPresence(open);

  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    return () => {
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || dialogRef.current?.contains(active)) {
        previousFocusRef.current?.focus();
      }
    };
  }, [open]);

  // Run focus after `mounted` is true so `dialogRef.current` is guaranteed to exist in DOM.
  useEffect(() => {
    if (!open || !mounted) return;
    const focusDialog = () => {
      const box = dialogRef.current;
      if (!box) return;
      const focusables = box.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
      const preferCancel = initialFocus === "cancel" || (initialFocus !== "confirm" && confirmDanger);
      const initial = preferCancel
        ? focusables[0]
        : (focusables[focusables.length - 1] ?? focusables[0]);
      if (initial) {
        initial.focus();
      } else {
        box.focus();
      }
    };
    focusDialog();
    const rafId = window.requestAnimationFrame(() => {
      const box = dialogRef.current;
      if (box && !box.contains(document.activeElement)) {
        focusDialog();
      }
    });
    return () => window.cancelAnimationFrame(rafId);
  }, [open, mounted, confirmDanger, initialFocus]);

  useModalKeyTrap({
    active: open && mounted,
    containerRef: dialogRef,
    onEscape: () => {
      if (!busy) onCancel();
    },
  });

  if (!mounted) return null;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape" || e.key === "Tab") {
      return;
    }
    e.stopPropagation();
  };

  return (
    <div
      className="rf-modal-backdrop"
      data-state={state}
      onTransitionEnd={onTransitionEnd}
      onClick={() => !busy && onCancel()}
    >
      <div
        ref={dialogRef}
        className="rf-modal-box"
        tabIndex={-1}
        data-state={state}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        <strong id={titleId} style={{ fontSize: 14 }}>
          {snap.title}
        </strong>
        <div id={descId} style={{ fontSize: 12.5, color: "var(--ink-secondary)", whiteSpace: "pre-line" }}>
          {snap.description}
        </div>
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={busy}
            onClick={onCancel}
          >
            {snap.resolvedCancelLabel}
          </button>
          {snap.secondaryLabel && onSecondary && (
            <button
              type="button"
              className={secondaryDanger ? "rf-btn-danger" : "rf-btn-secondary"}
              disabled={busy}
              onClick={onSecondary}
            >
              {snap.secondaryLabel}
            </button>
          )}
          <button
            type="button"
            className={confirmDanger ? "rf-btn-danger" : "rf-btn-primary"}
            disabled={busy}
            onClick={onConfirm}
          >
            {snap.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

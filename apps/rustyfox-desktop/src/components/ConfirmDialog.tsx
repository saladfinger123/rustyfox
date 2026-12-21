import { useEffect, useId, useRef } from "react";
import type React from "react";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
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
  busy?: boolean;
  onCancel: () => void;
  onSecondary?: () => void;
  onConfirm: () => void;
}

const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function ConfirmDialog({
  open,
  title,
  description,
  cancelLabel,
  secondaryLabel,
  secondaryDanger = false,
  confirmLabel,
  confirmDanger = false,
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
    const focusTimer = window.setTimeout(() => {
      const box = dialogRef.current;
      if (!box) return;
      const focusables = box.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
      const initial = confirmDanger
        ? focusables[0]
        : (focusables[focusables.length - 1] ?? focusables[0]);
      if (initial) {
        initial.focus();
      } else {
        box.focus();
      }
    }, 0);
    return () => {
      window.clearTimeout(focusTimer);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || dialogRef.current?.contains(active)) {
        previousFocusRef.current?.focus();
      }
    };
  }, [open, confirmDanger]);

  // Capture Escape at window level while open so disabled buttons during `busy`
  // cannot leak Escape to global shortcut handlers and dismiss the modal mid-flight.
  useEffect(() => {
    if (!open) return;
    const onWinKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!busy) onCancel();
      }
    };
    window.addEventListener("keydown", onWinKeyDown, true);
    return () => window.removeEventListener("keydown", onWinKeyDown, true);
  }, [open, busy, onCancel]);

  if (!mounted) return null;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      if (!busy) onCancel();
      return;
    }
    if (e.key !== "Tab") {
      e.stopPropagation();
      return;
    }
    const box = dialogRef.current;
    if (!box) return;
    const focusables = Array.from(box.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
    if (focusables.length === 0) {
      e.preventDefault();
      return;
    }
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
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
        <div id={descId} style={{ fontSize: 12.5, color: "var(--ink-secondary)" }}>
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

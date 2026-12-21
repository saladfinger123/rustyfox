import { useEffect, useId, useRef } from "react";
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

  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    const focusTimer = window.setTimeout(() => {
      const box = dialogRef.current;
      if (!box) return;
      const focusables = box.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
      const first = focusables[focusables.length - 1] ?? focusables[0];
      first?.focus();
    }, 0);
    return () => {
      window.clearTimeout(focusTimer);
      previousFocusRef.current?.focus();
    };
  }, [open]);

  if (!open) return null;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      if (!busy) onCancel();
      return;
    }
    if (e.key !== "Tab") return;
    const box = dialogRef.current;
    if (!box) return;
    const focusables = Array.from(box.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
    if (focusables.length === 0) return;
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
    <div className="rf-modal-backdrop" onClick={() => !busy && onCancel()}>
      <div
        ref={dialogRef}
        className="rf-modal-box"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        <strong id={titleId} style={{ fontSize: 14 }}>
          {title}
        </strong>
        <div id={descId} style={{ fontSize: 12.5, color: "var(--ink-secondary)" }}>
          {description}
        </div>
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={busy}
            onClick={onCancel}
          >
            {resolvedCancelLabel}
          </button>
          {secondaryLabel && onSecondary && (
            <button
              type="button"
              className={secondaryDanger ? "rf-btn-danger" : "rf-btn-secondary"}
              disabled={busy}
              onClick={onSecondary}
            >
              {secondaryLabel}
            </button>
          )}
          <button
            type="button"
            className={confirmDanger ? "rf-btn-danger" : "rf-btn-primary"}
            disabled={busy}
            onClick={onConfirm}
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}

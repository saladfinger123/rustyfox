import { useEffect, useId, useRef, useState } from "react";
import type React from "react";
import { Check, Copy, X } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { useI18n } from "../i18n";

interface RawSourceModalProps {
  open: boolean;
  messageId: string | null;
  subject: string;
  onClose: () => void;
}

const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function RawSourceModal({ open, messageId, subject, onClose }: RawSourceModalProps) {
  const { t } = useI18n();
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const [source, setSource] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [reloadNonce, setReloadNonce] = useState(0);
  const lastSubjectRef = useRef(subject);
  if (open && messageId) {
    lastSubjectRef.current = subject;
  }
  const displaySubject = open && messageId ? subject : lastSubjectRef.current;

  const isOpen = open && Boolean(messageId);
  const { mounted, state, onTransitionEnd } = useAnimatedPresence(isOpen);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!isOpen) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const timer = window.setTimeout(() => {
      const closeBtn = dialogRef.current?.querySelector<HTMLElement>("button:not([disabled])");
      if (closeBtn) {
        closeBtn.focus();
      } else {
        dialogRef.current?.focus();
      }
    }, 0);
    const onWinKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onWinKeyDown, true);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("keydown", onWinKeyDown, true);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || dialogRef.current?.contains(active)) {
        previousFocusRef.current?.focus();
      }
    };
  }, [isOpen, onClose]);

  useEffect(() => {
    if (!open || !messageId) return;
    let cancelled = false;
    setLoading(true);
    setError(null);
    setSource("");
    setCopied(false);

    void api
      .getMessageRawSource(messageId)
      .then((text) => {
        if (!cancelled) setSource(text);
      })
      .catch((err) => {
        if (!cancelled) setError(String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open, messageId, reloadNonce]);

  if (!mounted) return null;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key !== "Tab") {
      e.stopPropagation();
      return;
    }
    const box = dialogRef.current;
    if (!box) return;
    const focusables = Array.from(box.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
    if (!focusables.length) {
      e.preventDefault();
      return;
    }
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    if (e.shiftKey && (document.activeElement === first || document.activeElement === box)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  const handleCopy = () => {
    if (!source) return;
    if (!navigator.clipboard?.writeText) {
      toast.error(t("raw.copyFailed", { err: "clipboard unavailable" }));
      return;
    }
    void navigator.clipboard
      .writeText(source)
      .then(() => {
        setCopied(true);
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => setCopied(false), 1500);
        toast.success(t("raw.copied"));
      })
      .catch((err) => toast.error(t("raw.copyFailed", { err: String(err) })));
  };

  return (
    <div
      className="rf-modal-backdrop"
      data-state={state}
      onTransitionEnd={onTransitionEnd}
      onClick={onClose}
    >
      <div
        ref={dialogRef}
        className="rf-modal-box"
        tabIndex={-1}
        data-state={state}
        style={{ width: "min(820px, 92vw)", maxHeight: "82vh" }}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
          <strong id={titleId} style={{ fontSize: 13.5, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {t("raw.titlePrefix", { subject: displaySubject || t("common.noSubject") })}
          </strong>
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={!source || loading}
              onClick={handleCopy}
            >
              {copied ? <Check size={12} /> : <Copy size={12} />}
              <span>{t("raw.copyBtn")}</span>
            </button>
            <button
              type="button"
              className="rf-icon-btn"
              onClick={onClose}
              aria-label={t("raw.closeAria")}
              title={t("raw.closeTitle")}
            >
              <X size={14} />
            </button>
          </div>
        </div>

        {loading ? (
          <div style={{ padding: 20, fontSize: 12.5, color: "var(--ink-secondary)" }}>
            {t("raw.loading")}
          </div>
        ) : error ? (
          <div style={{ padding: 14, fontSize: 12.5, color: "var(--status-danger)", display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
            <span>{t("raw.loadFailed", { err: error })}</span>
            <button type="button" className="rf-btn-secondary" onClick={() => setReloadNonce((n) => n + 1)}>
              {t("reading.retryLoad")}
            </button>
          </div>
        ) : (
          <pre
            className="rf-code-block"
            tabIndex={0}
            style={{ maxHeight: "62vh", overflowY: "auto", whiteSpace: "pre-wrap", wordBreak: "break-all" }}
          >
            {source}
          </pre>
        )}
      </div>
    </div>
  );
}

import { useEffect, useId, useRef, useState } from "react";
import { Check, Copy, X } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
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
  const [source, setSource] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!open || !messageId) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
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

    const timer = window.setTimeout(() => {
      const closeBtn = dialogRef.current?.querySelector<HTMLElement>("button");
      closeBtn?.focus();
    }, 0);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      previousFocusRef.current?.focus();
    };
  }, [open, messageId]);

  if (!open || !messageId) return null;

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      onClose();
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

  const handleCopy = () => {
    if (!source) return;
    void navigator.clipboard
      .writeText(source)
      .then(() => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1500);
        toast.success(t("raw.copied"));
      })
      .catch((err) => toast.error(t("raw.copyFailed", { err: String(err) })));
  };

  return (
    <div className="rf-modal-backdrop" onClick={onClose}>
      <div
        ref={dialogRef}
        className="rf-modal-box"
        style={{ width: "min(820px, 92vw)", maxHeight: "82vh" }}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
          <strong id={titleId} style={{ fontSize: 13.5, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {t("raw.titlePrefix", { subject: subject || t("common.noSubject") })}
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
          <div style={{ padding: 14, fontSize: 12.5, color: "var(--status-danger)" }}>
            {t("raw.loadFailed", { err: error })}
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

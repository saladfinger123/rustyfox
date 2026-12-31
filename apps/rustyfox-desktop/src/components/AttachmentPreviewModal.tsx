import { useEffect, useRef, useState } from "react";
import type React from "react";
import { AlertCircle, Download, ExternalLink, FileText, Image as ImageIcon, Loader2, RotateCcw, X, ZoomIn, ZoomOut } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import { useI18n } from "../i18n";
import type { AttachmentPreviewPayload } from "../types";
import { formatSize } from "../utils/mail";

interface AttachmentPreviewModalProps {
  open: boolean;
  messageId: string | null;
  partIndex: number | null;
  tnefIndex?: number | null;
  filename: string;
  onClose: () => void;
}

export function AttachmentPreviewModal({
  open,
  messageId,
  partIndex,
  tnefIndex = null,
  filename,
  onClose,
}: AttachmentPreviewModalProps) {
  const { t } = useI18n();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [payload, setPayload] = useState<AttachmentPreviewPayload | null>(null);
  const [zoom, setZoom] = useState(100);
  const [retrySeq, setRetrySeq] = useState(0);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const modalRef = useRef<HTMLDivElement | null>(null);
  const objectUrlRef = useRef<string | null>(null);
  const lastFilenameRef = useRef<string>(filename);
  if (open && filename) {
    lastFilenameRef.current = filename;
  }
  const displayFilename = open && filename ? filename : lastFilenameRef.current;

  const isOpen = open && Boolean(messageId) && partIndex !== null;
  const { mounted, state, onTransitionEnd } = useAnimatedPresence(isOpen);

  useEffect(() => {
    if (!isOpen) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const timer = window.setTimeout(() => {
      const btn = modalRef.current?.querySelector<HTMLElement>("button:not([disabled])");
      if (btn) btn.focus();
      else modalRef.current?.focus();
    }, 0);
    return () => {
      window.clearTimeout(timer);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || modalRef.current?.contains(active)) {
        previousFocusRef.current?.focus();
      }
    };
  }, [isOpen]);

  // Revoke blob: URL only after exit transition unmounts (or on component unmount), never mid-fade.
  useEffect(() => {
    if (!mounted && objectUrlRef.current) {
      URL.revokeObjectURL(objectUrlRef.current);
      objectUrlRef.current = null;
    }
  }, [mounted]);

  useEffect(() => {
    return () => {
      if (objectUrlRef.current) {
        URL.revokeObjectURL(objectUrlRef.current);
        objectUrlRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!open || !messageId || partIndex === null) return;
    let cancelled = false;
    setLoading(true);
    setError(null);
    setPayload(null);
    setZoom(100);
    if (objectUrlRef.current) {
      URL.revokeObjectURL(objectUrlRef.current);
      objectUrlRef.current = null;
    }

    void (
      tnefIndex !== null
        ? api.readTnefAttachmentPreview(messageId, partIndex, tnefIndex)
        : api.readAttachmentPreview(messageId, partIndex)
    )
      .then((res) => {
        if (cancelled) {
          if (res.data_uri?.startsWith("blob:")) {
            URL.revokeObjectURL(res.data_uri);
          }
          return;
        }
        if (res.data_uri?.startsWith("blob:")) {
          objectUrlRef.current = res.data_uri;
        }
        setPayload(res);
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
  }, [open, messageId, partIndex, tnefIndex, retrySeq]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onClose();
        return;
      }
      if (payload?.kind === "image" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (e.key === "+" || e.key === "=") {
          e.preventDefault();
          setZoom((z) => Math.min(300, z + 25));
        } else if (e.key === "-") {
          e.preventDefault();
          setZoom((z) => Math.max(25, z - 25));
        } else if (e.key === "0") {
          e.preventDefault();
          setZoom(100);
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [isOpen, onClose, payload?.kind]);

  if (!mounted) return null;

  const handleModalKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key === "Tab") {
      const box = modalRef.current;
      if (!box) return;
      const focusables = Array.from(
        box.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [href], input:not([disabled]), [tabindex]:not([tabindex="-1"])',
        ),
      );
      if (focusables.length === 0) return;
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (e.shiftKey && (document.activeElement === first || document.activeElement === box)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
      return;
    }
    e.stopPropagation();
  };

  const handleSaveAs = async () => {
    if (!messageId || partIndex === null) return;
    try {
      const dest = await api.pickSaveAttachmentPath(payload?.filename || displayFilename);
      if (!dest) return;
      const saved =
        tnefIndex !== null
          ? await api.extractTnefAttachmentToPath(messageId, partIndex, tnefIndex, dest)
          : await api.extractAttachmentToPath(messageId, partIndex, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("preview.saveFailed", { err: String(err) }));
    }
  };

  const handleOpenSystem = async () => {
    if (!messageId || partIndex === null) return;
    try {
      if (tnefIndex !== null) {
        await api.openTnefAttachmentWithSystemApp(messageId, partIndex, tnefIndex);
      } else {
        await api.openAttachmentWithSystemApp(messageId, partIndex, payload?.filename || displayFilename);
      }
    } catch (err) {
      toast.error(t("reading.openAttachmentFailed", { err: String(err) }));
    }
  };

  return (
    <div
      className="rf-modal-backdrop"
      data-state={state}
      onTransitionEnd={onTransitionEnd}
      onClick={onClose}
    >
      <div
        ref={modalRef}
        className="rf-preview-modal"
        tabIndex={-1}
        data-state={state}
        role="dialog"
        aria-modal="true"
        aria-label={t("preview.ariaLabel", { filename: displayFilename })}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleModalKeyDown}
      >
        <div className="rf-preview-modal-head">
          <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
            {payload?.kind === "image" ? <ImageIcon size={15} /> : <FileText size={15} />}
            <strong
              style={{
                fontSize: 13,
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
              }}
              title={payload?.filename || displayFilename}
            >
              {payload?.filename || displayFilename}
            </strong>
            {payload && (
              <span className="tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", flexShrink: 0 }}>
                {formatSize(payload.size_bytes)} · {payload.content_type}
              </span>
            )}
          </div>
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
            {payload?.kind === "image" && (
              <>
                <button
                  type="button"
                  className="rf-icon-btn"
                  title={t("preview.zoomOut")}
                  onClick={() => setZoom((z) => Math.max(25, z - 25))}
                >
                  <ZoomOut size={13} />
                </button>
                <button
                  type="button"
                  className="rf-icon-btn"
                  style={{ width: "auto", padding: "0 6px", fontSize: 11 }}
                  title="100% (0)"
                  onClick={() => setZoom(100)}
                >
                  <span className="tabular">{zoom}%</span>
                </button>
                <button
                  type="button"
                  className="rf-icon-btn"
                  title={t("preview.zoomIn")}
                  onClick={() => setZoom((z) => Math.min(300, z + 25))}
                >
                  <ZoomIn size={13} />
                </button>
              </>
            )}
            <button type="button" className="rf-btn-secondary" onClick={() => void handleOpenSystem()}>
              <ExternalLink size={12} />
              <span>{t("attachModal.openSystemBtn")}</span>
            </button>
            <button type="button" className="rf-btn-secondary" onClick={() => void handleSaveAs()}>
              <Download size={12} />
              <span>{t("preview.saveAsEllipsis")}</span>
            </button>
            <button type="button" className="rf-icon-btn" onClick={onClose} aria-label={t("preview.closeAria")} title={t("preview.closeTitle")}>
              <X size={14} />
            </button>
          </div>
        </div>

        <div className="rf-preview-modal-body">
          {loading ? (
            <div className="rf-empty-state rf-preview-status-state" role="status" aria-live="polite">
              <Loader2 size={18} className="spin" aria-hidden="true" />
              <span>{t("preview.decoding")}</span>
            </div>
          ) : error ? (
            <div className="rf-empty-state rf-preview-status-state" role="alert">
              <AlertCircle size={20} style={{ color: "var(--status-danger)" }} aria-hidden="true" />
              <div className="rf-preview-error-msg">{t("preview.failed", { err: error })}</div>
              <button
                type="button"
                className="rf-btn-secondary"
                onClick={() => setRetrySeq((n) => n + 1)}
              >
                <RotateCcw size={13} aria-hidden="true" />
                <span>{t("preview.retryBtn")}</span>
              </button>
            </div>
          ) : !payload ? null : payload.kind === "image" && payload.data_uri ? (
            <div className="rf-preview-image-stage">
              <img
                src={payload.data_uri}
                alt={payload.filename}
                style={{ width: `${zoom}%`, maxWidth: zoom <= 100 ? "100%" : "none", height: "auto", margin: "auto" }}
              />
            </div>
          ) : payload.kind === "pdf" && payload.data_uri ? (
            <iframe
              title={t("preview.pdfTitle", { filename: payload.filename })}
              src={payload.data_uri}
              className="rf-preview-pdf-frame"
            />
          ) : payload.kind === "text" ? (
            <div style={{ display: "flex", flexDirection: "column", height: "100%" }}>
              {payload.message && (
                <div
                  style={{
                    padding: "6px 12px",
                    fontSize: 11.5,
                    color: "var(--ink-secondary)",
                    background: "var(--surface-1)",
                    borderBottom: "1px solid var(--edge)",
                  }}
                >
                  {payload.message}
                </div>
              )}
              <pre className="rf-preview-text-stage mono">{payload.text_content ?? ""}</pre>
            </div>
          ) : (
            <div className="rf-empty-state">
              <div>{payload.message || t("preview.unsupported")}</div>
              <button type="button" className="rf-btn-primary" onClick={() => void handleSaveAs()}>
                <Download size={13} />
                <span>{t("preview.saveLocalBtn")}</span>
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

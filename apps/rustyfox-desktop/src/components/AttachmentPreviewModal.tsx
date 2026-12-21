import { useEffect, useState } from "react";
import { Download, FileText, Image as ImageIcon, X, ZoomIn, ZoomOut } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { AttachmentPreviewPayload } from "../types";
import { formatSize } from "../utils/mail";

interface AttachmentPreviewModalProps {
  open: boolean;
  messageId: string | null;
  partIndex: number | null;
  filename: string;
  onClose: () => void;
}

export function AttachmentPreviewModal({
  open,
  messageId,
  partIndex,
  filename,
  onClose,
}: AttachmentPreviewModalProps) {
  const { t } = useI18n();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [payload, setPayload] = useState<AttachmentPreviewPayload | null>(null);
  const [zoom, setZoom] = useState(100);

  useEffect(() => {
    if (!open || !messageId || partIndex === null) return;
    let cancelled = false;
    setLoading(true);
    setError(null);
    setPayload(null);
    setZoom(100);

    let objectUrlToRevoke: string | null = null;
    void api
      .readAttachmentPreview(messageId, partIndex)
      .then((res) => {
        if (res.data_uri?.startsWith("blob:")) {
          objectUrlToRevoke = res.data_uri;
        }
        if (cancelled) {
          if (objectUrlToRevoke) URL.revokeObjectURL(objectUrlToRevoke);
          return;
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
      if (objectUrlToRevoke) URL.revokeObjectURL(objectUrlToRevoke);
    };
  }, [open, messageId, partIndex]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open || !messageId || partIndex === null) return null;

  const handleSaveAs = async () => {
    try {
      const dest = await api.pickSaveAttachmentPath(payload?.filename || filename);
      if (!dest) return;
      const saved = await api.extractAttachmentToPath(messageId, partIndex, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("preview.saveFailed", { err: String(err) }));
    }
  };

  return (
    <div className="rf-cmdk-backdrop" onClick={onClose}>
      <div
        className="rf-preview-modal"
        role="dialog"
        aria-modal="true"
        aria-label={t("preview.ariaLabel", { filename })}
        onClick={(e) => e.stopPropagation()}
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
              title={payload?.filename || filename}
            >
              {payload?.filename || filename}
            </strong>
            {payload && (
              <span className="mono tabular" style={{ fontSize: 11, color: "var(--ink-tertiary)", flexShrink: 0 }}>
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
                <span className="mono tabular" style={{ fontSize: 11, minWidth: 34, textAlign: "center" }}>
                  {zoom}%
                </span>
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
            <div className="rf-empty-state">{t("preview.decoding")}</div>
          ) : error ? (
            <div className="rf-empty-state" style={{ color: "var(--status-danger)" }}>
              {t("preview.failed", { err: error })}
            </div>
          ) : !payload ? null : payload.kind === "image" && payload.data_uri ? (
            <div className="rf-preview-image-stage">
              <img
                src={payload.data_uri}
                alt={payload.filename}
                style={{ width: `${zoom}%`, maxWidth: zoom <= 100 ? "100%" : "none", height: "auto" }}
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

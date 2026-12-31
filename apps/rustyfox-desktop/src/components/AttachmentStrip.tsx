import { useEffect, useMemo, useRef, useState } from "react";
import {
  Cloud,
  Download,
  Eye,
  FileArchive,
  FileCode,
  FileDown,
  FileImage,
  FileSpreadsheet,
  FileText,
  FolderDown,
  Paperclip,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { AttachmentMeta, TnefAttachmentInfo, TnefListing } from "../types";
import { filterVisibleAttachments, isTnefAttachmentMeta } from "../utils/emailHtml";
import { formatSize } from "../utils/mail";

function getAttachmentFileMeta(filename: string, contentType?: string): {
  kind: "pdf" | "sheet" | "image" | "archive" | "doc" | "code" | "other";
  extLabel: string;
} {
  const lower = filename.toLowerCase();
  const dotIdx = lower.lastIndexOf(".");
  const ext = dotIdx > 0 && dotIdx < lower.length - 1 ? lower.slice(dotIdx + 1) : "";
  const ct = (contentType ?? "").toLowerCase();
  if (ext === "pdf" || ct.includes("pdf")) return { kind: "pdf", extLabel: "PDF" };
  if (["csv", "xls", "xlsx", "ods"].includes(ext) || ct.includes("spreadsheet") || ct.includes("csv")) {
    return { kind: "sheet", extLabel: ext ? ext.toUpperCase() : "CSV" };
  }
  if (["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"].includes(ext) || ct.startsWith("image/")) {
    return { kind: "image", extLabel: ext ? ext.toUpperCase() : "IMG" };
  }
  if (["zip", "rar", "7z", "tar", "gz", "tgz"].includes(ext) || ct.includes("zip") || ct.includes("archive")) {
    return { kind: "archive", extLabel: ext ? ext.toUpperCase() : "ZIP" };
  }
  if (["doc", "docx", "rtf", "txt", "md", "ppt", "pptx"].includes(ext) || ct.includes("word") || ct.includes("text/plain")) {
    return { kind: "doc", extLabel: ext ? ext.toUpperCase() : "DOC" };
  }
  if (["json", "xml", "yml", "yaml", "html", "ts", "js", "rs", "py", "sql"].includes(ext)) {
    return { kind: "code", extLabel: ext.toUpperCase() };
  }
  return { kind: "other", extLabel: ext ? ext.toUpperCase().slice(0, 5) : "FILE" };
}

function renderFileTypeIcon(kind: ReturnType<typeof getAttachmentFileMeta>["kind"], strokeW: number) {
  switch (kind) {
    case "pdf":
    case "doc":
      return <FileText size={15} strokeWidth={strokeW} />;
    case "sheet":
      return <FileSpreadsheet size={15} strokeWidth={strokeW} />;
    case "image":
      return <FileImage size={15} strokeWidth={strokeW} />;
    case "archive":
      return <FileArchive size={15} strokeWidth={strokeW} />;
    case "code":
      return <FileCode size={15} strokeWidth={strokeW} />;
    default:
      return <Paperclip size={15} strokeWidth={strokeW} />;
  }
}

export interface AttachmentStripProps {
  messageId: string;
  attachments: AttachmentMeta[];
  htmlBody?: string | null;
  strokeW: number;
  onPreview: (messageId: string, att: AttachmentMeta, tnefInner?: TnefAttachmentInfo) => void;
}

export function AttachmentStrip({ messageId, attachments, htmlBody, strokeW, onPreview }: AttachmentStripProps) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const [singleRowLimit, setSingleRowLimit] = useState<number | null>(null);
  const [tnefState, setTnefState] = useState<
    Record<string, { open: boolean; loading: boolean; listing?: TnefListing; error?: string }>
  >({});
  const containerRef = useRef<HTMLDivElement | null>(null);
  const clickTimerRef = useRef<number | null>(null);
  const currentMessageIdRef = useRef(messageId);
  currentMessageIdRef.current = messageId;
  useEffect(() => {
    setExpanded(false);
    setSingleRowLimit(null);
    setTnefState({});
  }, [messageId]);
  useEffect(() => {
    return () => {
      if (clickTimerRef.current !== null) {
        window.clearTimeout(clickTimerRef.current);
      }
    };
  }, []);
  const visibleAttachments = useMemo(
    () => filterVisibleAttachments(attachments, htmlBody),
    [attachments, htmlBody],
  );

  useEffect(() => {
    const el = containerRef.current;
    if (!el || visibleAttachments.length <= 1) {
      setSingleRowLimit(null);
      return;
    }
    const recompute = () => {
      const w = el.clientWidth;
      if (w <= 0) {
        setSingleRowLimit(null);
        return;
      }
      // Reserve space for "+N more" + "Save all" controls so collapsed strip stays strictly on 1 row
      const reservePx = visibleAttachments.length > 1 ? 150 : 0;
      const budget = Math.max(180, w - reservePx);
      const estimatedChipPx = 210;
      const fit = Math.max(1, Math.floor(budget / estimatedChipPx));
      setSingleRowLimit(fit < visibleAttachments.length ? fit : null);
    };
    recompute();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(recompute);
    ro.observe(el);
    return () => ro.disconnect();
  }, [visibleAttachments.length]);

  if (visibleAttachments.length === 0) return null;
  const fallbackThreshold = 4;
  const effectiveThreshold = singleRowLimit ?? fallbackThreshold;
  const hiddenCount =
    !expanded && visibleAttachments.length > effectiveThreshold
      ? visibleAttachments.length - effectiveThreshold
      : 0;
  const displayedAttachments =
    hiddenCount > 0 ? visibleAttachments.slice(0, effectiveThreshold) : visibleAttachments;

  const handleOpenSystemApp = (att: AttachmentMeta) => {
    void api
      .openAttachmentWithSystemApp(messageId, att.part_index, att.filename)
      .catch((err) => toast.error(t("reading.openAttachmentFailed", { err: String(err) })));
  };

  const handleSaveAs = async (att: AttachmentMeta) => {
    try {
      const dest = await api.pickSaveAttachmentPath(att.filename);
      if (!dest) return;
      const saved = await api.extractAttachmentToPath(messageId, att.part_index, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("reading.saveAttachFailed", { err: String(err) }));
    }
  };

  const handleSaveAll = async () => {
    try {
      const dir = await api.pickDirectory(t("reading.pickSaveAllDir"));
      if (!dir) return;
      const paths = await api.extractAllAttachmentsToDir(messageId, dir);
      toast.success(t("reading.savedAllAttach", { count: paths.length, dir }));
    } catch (err) {
      toast.error(t("reading.saveAllFailed", { err: String(err) }));
    }
  };

  const handleToggleTnef = (att: AttachmentMeta) => {
    const reqMessageId = messageId;
    const idx = att.part_index;
    const key = `${reqMessageId}:${idx}`;
    const cur = tnefState[key];
    if (cur?.open) {
      setTnefState((prev) => ({ ...prev, [key]: { ...prev[key], open: false } }));
      return;
    }
    if (cur?.listing) {
      setTnefState((prev) => ({ ...prev, [key]: { ...prev[key], open: true } }));
      return;
    }
    setTnefState((prev) => ({ ...prev, [key]: { open: true, loading: true } }));
    void api
      .listTnefAttachments(reqMessageId, idx)
      .then((listing) => {
        if (currentMessageIdRef.current !== reqMessageId) return;
        setTnefState((prev) => ({ ...prev, [key]: { open: true, loading: false, listing } }));
      })
      .catch((err) => {
        if (currentMessageIdRef.current !== reqMessageId) return;
        setTnefState((prev) => ({
          ...prev,
          [key]: { open: true, loading: false, error: String(err) },
        }));
      });
  };

  const handleSaveTnefAs = async (att: AttachmentMeta, inner: TnefAttachmentInfo) => {
    try {
      const dest = await api.pickSaveAttachmentPath(inner.filename);
      if (!dest) return;
      const saved = await api.extractTnefAttachmentToPath(messageId, att.part_index, inner.index, dest);
      toast.success(t("preview.savedTo", { path: saved }));
    } catch (err) {
      toast.error(t("reading.saveAttachFailed", { err: String(err) }));
    }
  };

  const handleOpenTnefSystem = (att: AttachmentMeta, inner: TnefAttachmentInfo) => {
    void api
      .openTnefAttachmentWithSystemApp(messageId, att.part_index, inner.index)
      .catch((err) => toast.error(t("reading.openAttachmentFailed", { err: String(err) })));
  };

  const openTnefEntries = visibleAttachments.filter(
    (att) => isTnefAttachmentMeta(att) && tnefState[`${messageId}:${att.part_index}`]?.open,
  );

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
      <div
        ref={containerRef}
        className={`rf-attachments${!expanded && hiddenCount > 0 ? " rf-attachments-collapsed" : ""}`}
      >
        {displayedAttachments.map((att) => {
          const isTnef = isTnefAttachmentMeta(att);
          const tState = tnefState[`${messageId}:${att.part_index}`];
          const fileMeta = getAttachmentFileMeta(att.filename, att.content_type);
          return (
            <div key={att.id} className="rf-attach-chip-group rf-attach-card" data-file-kind={fileMeta.kind}>
              <button
                type="button"
                className="rf-attach-chip-main rf-attach-card-main"
                aria-expanded={isTnef ? Boolean(tState?.open) : undefined}
                onClick={() => {
                  if (isTnef) {
                    handleToggleTnef(att);
                    return;
                  }
                  if (clickTimerRef.current !== null) {
                    window.clearTimeout(clickTimerRef.current);
                  }
                  clickTimerRef.current = window.setTimeout(() => {
                    clickTimerRef.current = null;
                    onPreview(messageId, att);
                  }, 220);
                }}
                onDoubleClick={(e) => {
                  if (isTnef) return;
                  e.preventDefault();
                  if (clickTimerRef.current !== null) {
                    window.clearTimeout(clickTimerRef.current);
                    clickTimerRef.current = null;
                  }
                  handleOpenSystemApp(att);
                }}
                title={
                  att.is_cached === false
                    ? `${t("reading.uncachedAttachmentTip")} · ${t("reading.openAttachmentSystemTip")}`
                    : t("reading.openAttachmentSystemTip")
                }
              >
                <span className="rf-attach-card-icon" data-file-kind={fileMeta.kind} aria-hidden="true">
                  {renderFileTypeIcon(fileMeta.kind, strokeW)}
                </span>
                <span className="rf-attach-card-meta">
                  <span className="rf-attach-card-name">{att.filename}</span>
                  <span className="rf-attach-card-sub tabular">
                    {att.is_cached === false && (
                      <span title={t("reading.uncachedAttachmentTip")} style={{ display: "inline-flex", verticalAlign: "middle", marginRight: 3 }}>
                        <Cloud size={10} />
                      </span>
                    )}
                    <span>{fileMeta.extLabel}</span>
                    <span aria-hidden="true">·</span>
                    <span>{formatSize(att.size_bytes)}</span>
                  </span>
                </span>
              </button>
              <span className="rf-attach-card-actions">
                {isTnef ? (
                  <button
                    type="button"
                    className="rf-attach-chip-act"
                    style={{ width: "auto", padding: "0 6px", fontSize: 11, whiteSpace: "nowrap" }}
                    aria-expanded={Boolean(tState?.open)}
                    onClick={() => handleToggleTnef(att)}
                    title={tState?.open ? t("reading.tnefCollapse") : t("reading.tnefExpand")}
                  >
                    {tState?.open ? t("reading.tnefCollapse") : t("reading.tnefExpand")}
                  </button>
                ) : (
                  <button
                    type="button"
                    className="rf-attach-chip-act"
                    onClick={() => onPreview(messageId, att)}
                    title={t("attach.previewBtn")}
                    aria-label={t("reading.previewAria", { filename: att.filename })}
                  >
                    <Eye size={12} />
                  </button>
                )}
                <button
                  type="button"
                  className="rf-attach-chip-act"
                  onClick={() => {
                    void api
                      .extractAttachment(messageId, att.part_index, att.filename)
                      .then((dest) => toast.success(t("reading.downloadedTo", { path: dest })))
                      .catch((err) => toast.error(t("reading.downloadFailed", { err: String(err) })));
                  }}
                  title={t("reading.quickDownloadTip")}
                  aria-label={t("reading.downloadAria", { filename: att.filename })}
                >
                  <Download size={12} />
                </button>
                <button
                  type="button"
                  className="rf-attach-chip-act"
                  onClick={() => void handleSaveAs(att)}
                  title={t("preview.saveAsEllipsis")}
                  aria-label={t("reading.saveAsAria", { filename: att.filename })}
                >
                  <FileDown size={12} />
                </button>
              </span>
            </div>
          );
        })}
        {hiddenCount > 0 && (
          <button
            type="button"
            className="rf-btn-ghost"
            style={{ height: 28, fontSize: 11.5 }}
            onClick={() => setExpanded(true)}
          >
            <span>{t("reading.showMoreAttach", { count: hiddenCount })}</span>
          </button>
        )}
        {expanded && visibleAttachments.length > effectiveThreshold && (
          <button
            type="button"
            className="rf-btn-ghost"
            style={{ height: 28, fontSize: 11.5 }}
            onClick={() => setExpanded(false)}
          >
            <span>{t("reading.collapseAttach")}</span>
          </button>
        )}
        {visibleAttachments.length > 1 && (
          <button type="button" className="rf-btn-ghost" style={{ height: 28, fontSize: 11.5 }} onClick={() => void handleSaveAll()}>
            <FolderDown size={12} />
            <span>{t("reading.saveAllBtn", { count: visibleAttachments.length })}</span>
          </button>
        )}
      </div>
      {openTnefEntries.map((att) => {
        const st = tnefState[`${messageId}:${att.part_index}`];
        if (!st) return null;
        return (
          <div
            key={`tnef_${att.id}`}
            style={{
              borderLeft: "2px solid var(--edge)",
              paddingLeft: 10,
              display: "flex",
              flexDirection: "column",
              gap: 6,
            }}
          >
            {st.loading ? (
              <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                {t("reading.tnefLoading")}
              </div>
            ) : st.error ? (
              <div style={{ fontSize: 11.5, color: "var(--status-danger)" }}>
                {t("reading.tnefLoadFailed", { err: st.error })}
              </div>
            ) : st.listing ? (
              <>
                {st.listing.files.length > 0 ? (
                  <div className="rf-attachments">
                    {st.listing.files.map((inner) => (
                      <div key={`tnef_${att.part_index}_${inner.index}`} className="rf-attach-chip-group">
                        <button
                          type="button"
                          className="rf-attach-chip-main"
                          onClick={() => {
                            if (clickTimerRef.current !== null) {
                              window.clearTimeout(clickTimerRef.current);
                            }
                            clickTimerRef.current = window.setTimeout(() => {
                              clickTimerRef.current = null;
                              onPreview(messageId, att, inner);
                            }, 220);
                          }}
                          onDoubleClick={(e) => {
                            e.preventDefault();
                            if (clickTimerRef.current !== null) {
                              window.clearTimeout(clickTimerRef.current);
                              clickTimerRef.current = null;
                            }
                            handleOpenTnefSystem(att, inner);
                          }}
                          title={t("reading.openAttachmentSystemTip")}
                        >
                          <Paperclip size={11} strokeWidth={strokeW} style={{ flexShrink: 0 }} />
                          <span style={{ maxWidth: 180, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                            {inner.filename}
                          </span>
                          <span className="tabular" style={{ color: "var(--ink-tertiary)", whiteSpace: "nowrap", flexShrink: 0 }}>
                            {formatSize(inner.size_bytes)}
                          </span>
                        </button>
                        <button
                          type="button"
                          className="rf-attach-chip-act"
                          onClick={() => onPreview(messageId, att, inner)}
                          title={t("attach.previewBtn")}
                          aria-label={t("reading.previewAria", { filename: inner.filename })}
                        >
                          <Eye size={11} />
                        </button>
                        <button
                          type="button"
                          className="rf-attach-chip-act"
                          onClick={() => {
                            void api
                              .extractTnefAttachment(messageId, att.part_index, inner.index)
                              .then((dest) => toast.success(t("reading.downloadedTo", { path: dest })))
                              .catch((err) => toast.error(t("reading.downloadFailed", { err: String(err) })));
                          }}
                          title={t("reading.quickDownloadTip")}
                          aria-label={t("reading.downloadAria", { filename: inner.filename })}
                        >
                          <Download size={11} />
                        </button>
                        <button
                          type="button"
                          className="rf-attach-chip-act"
                          onClick={() => void handleSaveTnefAs(att, inner)}
                          title={t("preview.saveAsEllipsis")}
                          aria-label={t("reading.saveAsAria", { filename: inner.filename })}
                        >
                          <FileDown size={11} />
                        </button>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                    {t("reading.tnefEmpty")}
                  </div>
                )}
                {st.listing.partial_warning && (
                  <div style={{ fontSize: 11.5, color: "var(--status-warn)" }}>
                    {t("reading.tnefPartialWarn")}
                  </div>
                )}
                {st.listing.unexpandable_items.length > 0 && (
                  <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                    {t("reading.tnefUnexpandable", {
                      items: st.listing.unexpandable_items.join(", "),
                    })}
                  </div>
                )}
              </>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}


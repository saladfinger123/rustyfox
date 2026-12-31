import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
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
  Loader2,
  Paperclip,
  RotateCcw,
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
  const [actionState, setActionState] = useState<
    Record<string, { status: "busy" | "error"; action: "download" | "open"; error?: string }>
  >({});
  const [tnefState, setTnefState] = useState<
    Record<string, { open: boolean; loading: boolean; listing?: TnefListing; error?: string }>
  >({});
  const containerRef = useRef<HTMLDivElement | null>(null);
  const clickTimerRef = useRef<number | null>(null);
  const currentMessageIdRef = useRef(messageId);
  currentMessageIdRef.current = messageId;
  useEffect(() => {
    if (clickTimerRef.current !== null) {
      window.clearTimeout(clickTimerRef.current);
      clickTimerRef.current = null;
    }
    setExpanded(false);
    setSingleRowLimit(null);
    setActionState({});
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
  const totalSizeBytes = useMemo(
    () => visibleAttachments.reduce((sum, att) => sum + Math.max(0, att.size_bytes || 0), 0),
    [visibleAttachments],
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
      const estimatedChipPx = 200;
      const fit = Math.max(1, Math.floor(w / estimatedChipPx));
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

  const clearActionKey = (key: string) => {
    setActionState((prev) => {
      if (!(key in prev)) return prev;
      const next = { ...prev };
      delete next[key];
      return next;
    });
  };

  const handleDownloadAttachment = async (att: AttachmentMeta) => {
    const reqMessageId = messageId;
    const key = `${reqMessageId}:${att.part_index}`;
    if (actionState[key]?.status === "busy") return;
    setActionState((prev) => ({ ...prev, [key]: { status: "busy", action: "download" } }));
    try {
      const dest = await api.extractAttachment(reqMessageId, att.part_index, att.filename);
      if (currentMessageIdRef.current !== reqMessageId) return;
      clearActionKey(key);
      toast.success(t("reading.downloadedTo", { path: dest }));
    } catch (err) {
      if (currentMessageIdRef.current !== reqMessageId) return;
      const errMsg = String(err);
      setActionState((prev) => ({
        ...prev,
        [key]: { status: "error", action: "download", error: errMsg },
      }));
      toast.error(t("reading.downloadFailed", { err: errMsg }));
    }
  };

  const handleOpenSystemApp = (att: AttachmentMeta) => {
    const reqMessageId = messageId;
    const key = `${reqMessageId}:${att.part_index}`;
    if (actionState[key]?.status === "busy") return;
    setActionState((prev) => ({ ...prev, [key]: { status: "busy", action: "open" } }));
    void api
      .openAttachmentWithSystemApp(reqMessageId, att.part_index, att.filename)
      .then(() => {
        if (currentMessageIdRef.current === reqMessageId) {
          clearActionKey(key);
        }
      })
      .catch((err) => {
        const errMsg = String(err);
        if (currentMessageIdRef.current === reqMessageId) {
          setActionState((prev) => ({
            ...prev,
            [key]: { status: "error", action: "open", error: errMsg },
          }));
        }
        toast.error(t("reading.openAttachmentFailed", { err: errMsg }));
      });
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

  const summaryText =
    visibleAttachments.length === 1
      ? t("reading.attachBarSummarySingle", { size: formatSize(totalSizeBytes) })
      : t("reading.attachBarSummary", {
          count: visibleAttachments.length,
          size: formatSize(totalSizeBytes),
        });

  return (
    <div className={`rf-attach-strip${visibleAttachments.length === 1 ? " is-single" : ""}`}>
      <div className="rf-attach-bar-head">
        <span className="rf-attach-bar-summary tabular">
          <Paperclip size={12} strokeWidth={strokeW} aria-hidden="true" />
          <span>{summaryText}</span>
        </span>
        <span className="rf-attach-bar-actions">
          {hiddenCount > 0 && (
            <button
              type="button"
              className="rf-btn-ghost rf-attach-bar-btn"
              onClick={() => setExpanded(true)}
            >
              <span>{t("reading.showMoreAttach", { count: hiddenCount })}</span>
            </button>
          )}
          {expanded && visibleAttachments.length > effectiveThreshold && (
            <button
              type="button"
              className="rf-btn-ghost rf-attach-bar-btn"
              onClick={() => setExpanded(false)}
            >
              <span>{t("reading.collapseAttach")}</span>
            </button>
          )}
          <button
            type="button"
            className="rf-btn-ghost rf-attach-bar-btn"
            onClick={() => void handleSaveAll()}
          >
            <FolderDown size={12} strokeWidth={strokeW} aria-hidden="true" />
            <span>{t("reading.saveAllBtn")}</span>
          </button>
        </span>
      </div>

      <div
        ref={containerRef}
        className={`rf-attachments${!expanded && hiddenCount > 0 ? " rf-attachments-collapsed" : ""}`}
      >
        {displayedAttachments.map((att) => {
          const isTnef = isTnefAttachmentMeta(att);
          const key = `${messageId}:${att.part_index}`;
          const tState = tnefState[key];
          const actState = actionState[key];
          const isBusy = actState?.status === "busy";
          const isError = actState?.status === "error";
          const isUncached = att.is_cached === false;
          const fileMeta = getAttachmentFileMeta(att.filename, att.content_type);
          const cardTitle = isBusy
            ? `${att.filename}\n${actState.action === "open" ? t("reading.attachOpening") : t("reading.attachDownloading")}`
            : isUncached
              ? `${att.filename}\n${t("reading.uncachedAttachmentTip")}`
              : `${att.filename}\n${t("reading.openAttachmentSystemTip")}`;
          return (
            <div
              key={att.id}
              className={`rf-attach-chip-group rf-attach-card${isBusy ? " is-downloading" : ""}${isError ? " is-error" : ""}`}
              data-file-kind={fileMeta.kind}
              data-cached={isUncached ? "false" : "true"}
            >
              <button
                type="button"
                className="rf-attach-chip-main rf-attach-card-main"
                aria-expanded={isTnef ? Boolean(tState?.open) : undefined}
                aria-busy={isBusy || undefined}
                disabled={isBusy}
                onClick={() => {
                  if (isBusy) return;
                  if (isTnef) {
                    handleToggleTnef(att);
                    return;
                  }
                  const reqMessageId = messageId;
                  if (clickTimerRef.current !== null) {
                    window.clearTimeout(clickTimerRef.current);
                  }
                  clickTimerRef.current = window.setTimeout(() => {
                    clickTimerRef.current = null;
                    if (currentMessageIdRef.current !== reqMessageId) return;
                    onPreview(reqMessageId, att);
                  }, 220);
                }}
                onDoubleClick={(e) => {
                  if (isTnef || isBusy) return;
                  e.preventDefault();
                  if (clickTimerRef.current !== null) {
                    window.clearTimeout(clickTimerRef.current);
                    clickTimerRef.current = null;
                  }
                  handleOpenSystemApp(att);
                }}
                title={cardTitle}
              >
                <span className="rf-attach-card-icon" data-file-kind={fileMeta.kind} aria-hidden="true">
                  {renderFileTypeIcon(fileMeta.kind, strokeW)}
                </span>
                <span className="rf-attach-card-meta">
                  <span className="rf-attach-card-name">{att.filename}</span>
                  <span className="rf-attach-card-sub tabular">
                    {isBusy ? (
                      <>
                        <Loader2 size={10} className="spin rf-attach-status-icon" aria-hidden="true" />
                        <span>
                          {actState.action === "open"
                            ? t("reading.attachOpening")
                            : t("reading.attachDownloading")}
                        </span>
                      </>
                    ) : isError ? (
                      <>
                        <AlertCircle size={10} className="rf-attach-status-icon" aria-hidden="true" />
                        <span className="rf-attach-error-text">
                          {actState.action === "open"
                            ? t("reading.attachOpenFailedShort")
                            : t("reading.attachDownloadFailedShort")}
                        </span>
                      </>
                    ) : (
                      <>
                        {isUncached && (
                          <span
                            className="rf-attach-cloud-icon"
                            title={t("reading.uncachedAttachmentTip")}
                            aria-label={t("reading.uncachedAttachmentTip")}
                          >
                            <Cloud size={11} strokeWidth={strokeW} />
                          </span>
                        )}
                        <span>{fileMeta.extLabel}</span>
                        <span aria-hidden="true">·</span>
                        <span>{formatSize(att.size_bytes)}</span>
                      </>
                    )}
                  </span>
                </span>
              </button>
              {isError && actState && (
                <button
                  type="button"
                  className="rf-attach-retry-btn"
                  onClick={(e) => {
                    e.stopPropagation();
                    if (actState.action === "open") {
                      handleOpenSystemApp(att);
                    } else {
                      void handleDownloadAttachment(att);
                    }
                  }}
                  title={
                    actState.action === "open"
                      ? t("reading.attachRetryOpenTip", { err: actState.error ?? "" })
                      : t("reading.attachRetryDownloadTip", { err: actState.error ?? "" })
                  }
                >
                  <RotateCcw size={11} strokeWidth={strokeW} aria-hidden="true" />
                  <span>{t("reading.attachRetryBtn")}</span>
                </button>
              )}
              {!isBusy && !isError && (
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
                    onClick={() => void handleDownloadAttachment(att)}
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
              )}
            </div>
          );
        })}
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


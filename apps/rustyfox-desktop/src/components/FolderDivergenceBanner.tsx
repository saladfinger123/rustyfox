import { useEffect, useState } from "react";
import { AlertTriangle, Archive, CloudOff, Loader2, Upload } from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type {
  DivergenceMergePreview,
  DivergenceResolutionAction,
  DivergenceResolutionReport,
  FolderSyncDivergence,
} from "../types";

const QUARANTINE_RETENTION_DAYS = 30;

function formatBytesHuman(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

interface FolderDivergenceBannerProps {
  divergence: FolderSyncDivergence;
  onResolved: () => void;
  initialMergeConfirmOpen?: boolean;
}

export function FolderDivergenceBanner({
  divergence,
  onResolved,
  initialMergeConfirmOpen = false,
}: FolderDivergenceBannerProps) {
  const { t } = useI18n();
  const [busyAction, setBusyAction] = useState<DivergenceResolutionAction | null>(null);
  const [mergePreview, setMergePreview] = useState<DivergenceMergePreview | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [stoppedReport, setStoppedReport] = useState<DivergenceResolutionReport | null>(null);

  useEffect(() => {
    setMergePreview(null);
    setStoppedReport(null);
    setBusyAction(null);
  }, [divergence.folder_id]);

  useEffect(() => {
    if (!initialMergeConfirmOpen) return;
    let cancelled = false;
    setLoadingPreview(true);
    void api
      .previewDivergenceMerge(divergence.folder_id)
      .then((prev) => {
        if (!cancelled) setMergePreview(prev);
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setLoadingPreview(false);
      });
    return () => {
      cancelled = true;
    };
  }, [divergence.folder_id, initialMergeConfirmOpen]);

  const titleText =
    divergence.kind === "folder_vanished"
      ? t("divergence.titleVanished", { count: divergence.missing_count })
      : t("divergence.titleMissing", { count: divergence.missing_count });

  const handleOpenMergePreview = async () => {
    if (busyAction || loadingPreview) return;
    setLoadingPreview(true);
    setStoppedReport(null);
    try {
      const preview = await api.previewDivergenceMerge(divergence.folder_id);
      setMergePreview(preview);
    } catch (err) {
      toast.error(t("divergence.resolveFailedToast", { err: String(err) }));
    } finally {
      setLoadingPreview(false);
    }
  };

  const handleExecute = async (action: DivergenceResolutionAction) => {
    if (busyAction) return;
    setBusyAction(action);
    setStoppedReport(null);
    try {
      const rep = await api.resolveFolderSyncDivergence(divergence.folder_id, action);
      if (action === "accept_server") {
        toast.success(
          t("divergence.acceptDoneToast", {
            count: rep.processed_count,
            days: rep.quarantine_retention_days || QUARANTINE_RETENTION_DAYS,
          }),
          {
            duration: 10_000,
            action: {
              label: t("divergence.openQuarantineBtn"),
              onClick: () => {
                void api.openQuarantineDir().catch((err) => {
                  toast.error(String(err));
                });
              },
            },
          },
        );
      } else if (action === "keep_local_archive") {
        toast.success(t("divergence.keepLocalDoneToast", { count: rep.processed_count }));
      } else if (rep.resolved) {
        if (rep.deduplicated_count > 0 || rep.skipped_headers_only_count > 0) {
          toast.success(
            t("divergence.mergeDoneDetailToast", {
              uploaded: rep.processed_count,
              dedup: rep.deduplicated_count,
              skipped: rep.skipped_headers_only_count,
            }),
          );
        } else {
          toast.success(t("divergence.mergeDoneToast", { uploaded: rep.processed_count }));
        }
        setMergePreview(null);
      } else {
        setStoppedReport(rep);
        setMergePreview(null);
        toast.warning(
          t("divergence.mergeStoppedNotice", {
            uploaded: rep.processed_count,
            remaining: rep.remaining_count,
            reason: rep.stopped_reason || "interrupted",
          }),
        );
      }
      onResolved();
    } catch (err) {
      toast.error(t("divergence.resolveFailedToast", { err: String(err) }));
    } finally {
      setBusyAction(null);
    }
  };

  const isBusy = busyAction !== null || loadingPreview;

  return (
    <section
      className="rf-divergence-banner"
      data-testid="folder-divergence-banner"
      role="region"
      aria-label={titleText}
    >
      <div className="rf-divergence-head">
        <AlertTriangle size={14} className="rf-divergence-icon" aria-hidden="true" />
        <div className="rf-divergence-copy">
          <div className="rf-divergence-title">{titleText}</div>
          <div className="rf-divergence-sub">{t("divergence.subtitle")}</div>
          {(divergence.headers_only_count ?? 0) > 0 && (
            <div className="rf-divergence-headers-warn" data-testid="divergence-headers-only-warn">
              {t("divergence.headersOnlyNotice", { count: divergence.headers_only_count ?? 0 })}
            </div>
          )}
        </div>
      </div>

      <div className="rf-divergence-options">
        <div className="rf-divergence-opt-row">
          <button
            type="button"
            className="rf-btn-secondary rf-divergence-btn"
            disabled={isBusy}
            onClick={() => void handleExecute("accept_server")}
          >
            {busyAction === "accept_server" ? (
              <Loader2 size={12} className="spin" />
            ) : (
              <CloudOff size={12} />
            )}
            <span>
              {busyAction === "accept_server"
                ? t("divergence.working")
                : t("divergence.optAcceptServer")}
            </span>
          </button>
          <span className="rf-divergence-opt-desc">
            {t("divergence.optAcceptServerDesc", { days: QUARANTINE_RETENTION_DAYS })}
          </span>
        </div>

        <div className="rf-divergence-opt-row">
          <button
            type="button"
            className="rf-btn-secondary rf-divergence-btn"
            disabled={isBusy}
            onClick={() => void handleExecute("keep_local_archive")}
          >
            {busyAction === "keep_local_archive" ? (
              <Loader2 size={12} className="spin" />
            ) : (
              <Archive size={12} />
            )}
            <span>
              {busyAction === "keep_local_archive"
                ? t("divergence.working")
                : t("divergence.optKeepLocal")}
            </span>
          </button>
          <span className="rf-divergence-opt-desc">{t("divergence.optKeepLocalDesc")}</span>
        </div>

        <div className="rf-divergence-opt-row">
          <button
            type="button"
            className="rf-btn-secondary rf-divergence-btn"
            disabled={isBusy}
            onClick={() => void handleOpenMergePreview()}
          >
            {loadingPreview || busyAction === "merge_upload" ? (
              <Loader2 size={12} className="spin" />
            ) : (
              <Upload size={12} />
            )}
            <span>
              {busyAction === "merge_upload"
                ? t("divergence.mergeUploading")
                : t("divergence.optMerge")}
            </span>
          </button>
          <span className="rf-divergence-opt-desc">{t("divergence.optMergeDesc")}</span>
        </div>
      </div>

      {mergePreview && (
        <div
          className="rf-divergence-confirm"
          data-testid="divergence-merge-confirm"
          role="status"
          aria-live="polite"
        >
          <div className="rf-divergence-confirm-text">
            {mergePreview.uploadable_count > 0 ? (
              <div>
                {t("divergence.mergeConfirmSummary", {
                  count: mergePreview.uploadable_count,
                  size: formatBytesHuman(mergePreview.uploadable_bytes),
                })}
              </div>
            ) : (
              <div>
                {t("divergence.mergeConfirmNoneUploadable", {
                  count: mergePreview.headers_only_count,
                })}
              </div>
            )}
            {mergePreview.uploadable_count > 0 && mergePreview.headers_only_count > 0 && (
              <div className="rf-divergence-confirm-note">
                {t("divergence.mergeConfirmHeadersOnly", {
                  count: mergePreview.headers_only_count,
                })}
              </div>
            )}
          </div>
          <div className="rf-divergence-confirm-actions">
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={busyAction !== null}
              onClick={() => setMergePreview(null)}
            >
              {t("common.cancel")}
            </button>
            <button
              type="button"
              className="rf-btn-primary"
              disabled={busyAction !== null}
              onClick={() => void handleExecute("merge_upload")}
            >
              {busyAction === "merge_upload" ? (
                <>
                  <Loader2 size={12} className="spin" />
                  <span>{t("divergence.mergeUploading")}</span>
                </>
              ) : (
                <span>{t("divergence.mergeConfirmBtn")}</span>
              )}
            </button>
          </div>
        </div>
      )}

      {stoppedReport && !stoppedReport.resolved && (
        <div className="rf-divergence-stopped" role="alert">
          {t("divergence.mergeStoppedNotice", {
            uploaded: stoppedReport.processed_count,
            remaining: stoppedReport.remaining_count,
            reason: stoppedReport.stopped_reason || "interrupted",
          })}
        </div>
      )}
    </section>
  );
}

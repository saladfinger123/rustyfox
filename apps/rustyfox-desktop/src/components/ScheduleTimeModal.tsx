import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Bell, CalendarClock, Info } from "lucide-react";
import { useI18n } from "../i18n";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";
import {
  formatLocalDateTimeWithWeekday,
  formatLocalTimezoneOffset,
  parseLocalDateTimeInput,
  toLocalDateInputValue,
  toLocalTimeInputValue,
} from "../utils/scheduleTime";

export interface ScheduleTimeModalProps {
  open: boolean;
  mode: "schedule_send" | "reschedule_send" | "followup";
  /** Initial UTC epoch seconds to prefill; defaults to tomorrow 09:00 (or +3 days for follow-up). */
  initialTimestampSec?: number | null;
  /** Minimum allowed UTC epoch seconds (exclusive); defaults to current time. */
  minTimestampSec?: number | null;
  busy?: boolean;
  onCancel: () => void;
  onConfirm: (timestampSec: number) => void;
}

function defaultDateForMode(mode: ScheduleTimeModalProps["mode"], minTs?: number | null): Date {
  const baseMs = Math.max(Date.now(), (minTs ?? 0) * 1000);
  const base = new Date(baseMs);
  if (mode === "followup") {
    return new Date(base.getFullYear(), base.getMonth(), base.getDate() + 3, 9, 0, 0, 0);
  }
  const tomorrow = new Date(base.getFullYear(), base.getMonth(), base.getDate() + 1, 9, 0, 0, 0);
  if (tomorrow.getTime() > baseMs + 60_000) return tomorrow;
  return new Date(baseMs + 3600_000);
}

export function ScheduleTimeModal({
  open,
  mode,
  initialTimestampSec,
  minTimestampSec,
  busy = false,
  onCancel,
  onConfirm,
}: ScheduleTimeModalProps) {
  const { t, lang } = useI18n();
  const titleId = useId();
  const dateInputId = useId();
  const timeInputId = useId();
  const presence = useAnimatedPresence(open);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const dateInputRef = useRef<HTMLInputElement | null>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);

  const [dateStr, setDateStr] = useState("");
  const [timeStr, setTimeStr] = useState("");

  useEffect(() => {
    if (!open) return;
    const initDate =
      initialTimestampSec && initialTimestampSec > 0
        ? new Date(initialTimestampSec * 1000)
        : defaultDateForMode(mode, minTimestampSec);
    setDateStr(toLocalDateInputValue(initDate));
    setTimeStr(toLocalTimeInputValue(initDate));
  }, [open, mode, initialTimestampSec, minTimestampSec]);

  useEffect(() => {
    if (!open) return;
    prevFocusRef.current = document.activeElement as HTMLElement | null;
    const releaseScroll = acquireScrollLock();
    const timer = window.setTimeout(() => {
      dateInputRef.current?.focus();
    }, 0);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        e.stopImmediatePropagation();
        onCancel();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("keydown", onKeyDown, true);
      releaseScroll();
      const active = document.activeElement;
      if (!active || active === document.body || dialogRef.current?.contains(active)) {
        prevFocusRef.current?.focus();
      }
    };
  }, [open, busy, onCancel]);

  const parsedTs = useMemo(() => parseLocalDateTimeInput(dateStr, timeStr), [dateStr, timeStr]);
  const effectiveMinTs = useMemo(() => {
    const nowSec = Math.floor(Date.now() / 1000);
    return minTimestampSec && minTimestampSec > nowSec ? minTimestampSec : nowSec;
  }, [minTimestampSec, dateStr, timeStr, open]);

  const isPastOrInvalid = parsedTs === null || parsedTs <= effectiveMinTs;
  const previewText = useMemo(() => {
    if (parsedTs === null) return "";
    const d = new Date(parsedTs * 1000);
    return `${formatLocalDateTimeWithWeekday(parsedTs, lang)} (${formatLocalTimezoneOffset(d)})`;
  }, [parsedTs, lang]);

  const minDateAttr = useMemo(
    () => toLocalDateInputValue(new Date(effectiveMinTs * 1000)),
    [effectiveMinTs],
  );

  if (!presence.mounted) return null;

  const isFollowup = mode === "followup";
  const heading =
    mode === "reschedule_send"
      ? t("schedule.rescheduleTitle")
      : isFollowup
        ? t("followup.customTitle")
        : t("schedule.customTitle");
  const confirmText =
    mode === "reschedule_send"
      ? t("schedule.rescheduleConfirm")
      : isFollowup
        ? t("followup.customConfirm")
        : t("schedule.customConfirm");

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (busy || parsedTs === null || parsedTs <= effectiveMinTs) return;
    onConfirm(parsedTs);
  };

  return (
    <div
      className="rf-modal-backdrop"
      data-state={presence.state}
      onClick={() => {
        if (!busy) onCancel();
      }}
    >
      <div
        ref={dialogRef}
        className="rf-modal-box rf-schedule-modal"
        data-state={presence.state}
        data-testid="schedule-time-modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onClick={(e) => e.stopPropagation()}
      >
        <form onSubmit={handleSubmit}>
          <div className="rf-schedule-modal-head">
            {isFollowup ? (
              <Bell size={16} strokeWidth={1.75} aria-hidden="true" />
            ) : (
              <CalendarClock size={16} strokeWidth={1.75} aria-hidden="true" />
            )}
            <h3 id={titleId} className="rf-schedule-modal-title">
              {heading}
            </h3>
          </div>

          <div className="rf-schedule-picker-grid">
            <label className="rf-schedule-field" htmlFor={dateInputId}>
              <span>{t("schedule.dateLabel")}</span>
              <input
                ref={dateInputRef}
                id={dateInputId}
                type="date"
                className="rf-input tabular"
                min={minDateAttr}
                value={dateStr}
                disabled={busy}
                onChange={(e) => setDateStr(e.target.value)}
                data-testid="schedule-date-input"
              />
            </label>
            <label className="rf-schedule-field" htmlFor={timeInputId}>
              <span>{t("schedule.timeLabel")}</span>
              <input
                id={timeInputId}
                type="time"
                className="rf-input tabular"
                value={timeStr}
                disabled={busy}
                onChange={(e) => setTimeStr(e.target.value)}
                data-testid="schedule-time-input"
              />
            </label>
          </div>

          <div className="rf-schedule-preview-row" aria-live="polite">
            {parsedTs !== null && !isPastOrInvalid ? (
              <span className="rf-schedule-preview-ok tabular">
                {isFollowup
                  ? t("followup.previewAt", { time: previewText })
                  : t("schedule.previewAt", { time: previewText })}
              </span>
            ) : (
              <span className="rf-schedule-preview-err" role="alert">
                {minTimestampSec && parsedTs !== null && parsedTs <= minTimestampSec && isFollowup
                  ? t("followup.errorAfterSchedule")
                  : t("schedule.errorPastTime")}
              </span>
            )}
          </div>

          {!isFollowup && (
            <div className="rf-schedule-disclosure">
              <Info size={13} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("schedule.localRuntimeNotice")}</span>
            </div>
          )}

          <div className="rf-schedule-modal-actions">
            <button
              type="button"
              className="rf-btn-secondary"
              disabled={busy}
              onClick={onCancel}
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              className="rf-btn-primary"
              disabled={busy || isPastOrInvalid}
              data-testid="schedule-modal-confirm"
            >
              {confirmText}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

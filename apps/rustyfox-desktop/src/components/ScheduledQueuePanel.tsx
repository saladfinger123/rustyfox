import { useState } from "react";
import {
  AlertTriangle,
  Bell,
  CalendarClock,
  Clock,
  FileEdit,
  Info,
  Loader2,
  RotateCw,
  Send,
  X,
} from "lucide-react";
import { useI18n } from "../i18n";
import type { Account, OutboxMessage } from "../types";
import { ConfirmDialog } from "./ConfirmDialog";
import { ScheduleTimeModal } from "./ScheduleTimeModal";
import {
  formatLocalDateTimeWithWeekday,
  formatRecipientListPreview,
} from "../utils/scheduleTime";

export interface ScheduledQueuePanelProps {
  items: OutboxMessage[];
  accounts: Account[];
  onSendNow: (outboxId: string) => Promise<void>;
  onReschedule: (outboxId: string, newSendAtTs: number) => Promise<void>;
  onMoveToDraft: (outboxId: string, openInCompose: boolean) => Promise<void>;
  onDiscard: (outboxId: string) => Promise<void>;
  onRetryFailed: (outboxId: string) => Promise<void>;
}

export function ScheduledQueuePanel({
  items,
  accounts,
  onSendNow,
  onReschedule,
  onMoveToDraft,
  onDiscard,
  onRetryFailed,
}: ScheduledQueuePanelProps) {
  const { t, lang } = useI18n();
  const [busyId, setBusyId] = useState<string | null>(null);
  const [rescheduleTarget, setRescheduleTarget] = useState<OutboxMessage | null>(null);
  const [cancelTarget, setCancelTarget] = useState<OutboxMessage | null>(null);

  const accountById = new Map(accounts.map((a) => [a.id, a]));
  const sorted = [...items].sort((a, b) => a.not_before - b.not_before);

  const formatFollowupHint = (item: OutboxMessage): string | null => {
    if (item.followup_delay_secs && item.followup_delay_secs > 0) {
      const days = Math.round(item.followup_delay_secs / 86400);
      if (days === 7) return t("schedule.followupTag1w");
      if (days >= 1) return t("schedule.followupTagDays", { days });
      return t("schedule.followupTagEnabled");
    }
    if (item.followup_remind_at && item.followup_remind_at > 0) {
      return t("schedule.followupTagAt", {
        time: formatLocalDateTimeWithWeekday(item.followup_remind_at, lang),
      });
    }
    return null;
  };

  return (
    <section
      className="rf-queue-panel"
      aria-label={t("schedule.panelTitle")}
      data-testid="scheduled-queue-panel"
    >
      <div className="rf-queue-scroll">
        <div className="rf-queue-measure">
          <header className="rf-queue-header">
            <div className="rf-queue-title-row">
              <Clock size={18} strokeWidth={1.75} aria-hidden="true" />
              <h1 className="rf-queue-title">{t("schedule.panelTitle")}</h1>
              <span className="rf-queue-count tabular">{sorted.length}</span>
            </div>
            <p className="rf-queue-notice">
              <Info size={13} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("schedule.localRuntimeNotice")}</span>
            </p>
          </header>

          {sorted.length === 0 ? (
            <div className="rf-queue-empty" data-testid="scheduled-queue-empty">
              <Clock size={24} strokeWidth={1.5} aria-hidden="true" />
              <div className="rf-queue-empty-title">{t("schedule.emptyTitle")}</div>
              <div className="rf-queue-empty-desc">{t("schedule.emptyDesc")}</div>
            </div>
          ) : (
            <div className="rf-queue-list" role="list">
              {sorted.map((item) => {
                const acct = accountById.get(item.account_id);
                const toText = formatRecipientListPreview(item.to_addrs);
                const timeText = formatLocalDateTimeWithWeekday(item.not_before, lang);
                const followupTag = formatFollowupHint(item);
                const isBusy = busyId === item.id;
                const isFailed = item.status === "failed";
                const isUnknown = item.status === "unknown";

                return (
                  <article
                    key={item.id}
                    className={`rf-queue-row${isFailed || isUnknown ? " is-error" : ""}`}
                    role="listitem"
                    data-testid="scheduled-queue-item"
                    data-outbox-id={item.id}
                  >
                    <div className="rf-queue-row-main">
                      <div className="rf-queue-row-top">
                        <span className="rf-queue-subject">
                          {item.subject.trim() || t("common.noSubject")}
                        </span>
                        <span className="rf-queue-time-chip tabular">
                          <CalendarClock size={12} strokeWidth={1.75} aria-hidden="true" />
                          <span>{timeText}</span>
                        </span>
                      </div>

                      <div className="rf-queue-meta-line">
                        <span>{t("schedule.toPrefix", { to: toText || t("list.noRecipients") })}</span>
                        {acct && <span className="rf-queue-dot">·</span>}
                        {acct && <span className="mono">{acct.email}</span>}
                        {followupTag && (
                          <>
                            <span className="rf-queue-dot">·</span>
                            <span className="rf-queue-followup-chip">
                              <Bell size={11} strokeWidth={1.75} aria-hidden="true" />
                              <span>{followupTag}</span>
                            </span>
                          </>
                        )}
                      </div>

                      {(isFailed || isUnknown) && (
                        <div className="rf-queue-error-note" role="alert">
                          <AlertTriangle size={12} strokeWidth={1.8} aria-hidden="true" />
                          <span>
                            {isUnknown
                              ? t("schedule.statusUnknownNote", { err: item.last_error })
                              : t("schedule.statusFailedNote", { err: item.last_error })}
                          </span>
                        </div>
                      )}
                    </div>

                    <div className="rf-queue-actions">
                      {isFailed ? (
                        <button
                          type="button"
                          className="rf-btn-primary rf-queue-btn"
                          disabled={busyId !== null}
                          onClick={() => {
                            setBusyId(item.id);
                            void onRetryFailed(item.id).finally(() => setBusyId(null));
                          }}
                        >
                          {isBusy ? (
                            <Loader2 size={12} className="spin" aria-hidden="true" />
                          ) : (
                            <RotateCw size={12} aria-hidden="true" />
                          )}
                          <span>{t("compose.retrySendBtn")}</span>
                        </button>
                      ) : !isUnknown ? (
                        <>
                          <button
                            type="button"
                            className="rf-btn-secondary rf-queue-btn"
                            disabled={busyId !== null}
                            data-testid="scheduled-send-now-btn"
                            onClick={() => {
                              setBusyId(item.id);
                              void onSendNow(item.id).finally(() => setBusyId(null));
                            }}
                          >
                            {isBusy ? (
                              <Loader2 size={12} className="spin" aria-hidden="true" />
                            ) : (
                              <Send size={12} aria-hidden="true" />
                            )}
                            <span>{t("reading.sendNow")}</span>
                          </button>
                          <button
                            type="button"
                            className="rf-btn-ghost rf-queue-btn"
                            disabled={busyId !== null}
                            data-testid="scheduled-reschedule-btn"
                            onClick={() => setRescheduleTarget(item)}
                          >
                            <CalendarClock size={12} aria-hidden="true" />
                            <span>{t("schedule.rescheduleBtn")}</span>
                          </button>
                        </>
                      ) : null}

                      <button
                        type="button"
                        className="rf-btn-ghost rf-queue-btn"
                        disabled={busyId !== null}
                        data-testid="scheduled-to-draft-btn"
                        onClick={() => {
                          setBusyId(item.id);
                          void onMoveToDraft(item.id, true).finally(() => setBusyId(null));
                        }}
                      >
                        <FileEdit size={12} aria-hidden="true" />
                        <span>{t("schedule.editAsDraftBtn")}</span>
                      </button>

                      <button
                        type="button"
                        className="rf-btn-ghost rf-queue-btn"
                        disabled={busyId !== null}
                        data-testid="scheduled-cancel-btn"
                        onClick={() => setCancelTarget(item)}
                      >
                        <X size={12} aria-hidden="true" />
                        <span>{t("schedule.cancelBtn")}</span>
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </div>
      </div>

      <ScheduleTimeModal
        open={Boolean(rescheduleTarget)}
        mode="reschedule_send"
        initialTimestampSec={rescheduleTarget?.not_before ?? null}
        busy={busyId !== null}
        onCancel={() => setRescheduleTarget(null)}
        onConfirm={(ts) => {
          if (!rescheduleTarget) return;
          const id = rescheduleTarget.id;
          setBusyId(id);
          void onReschedule(id, ts)
            .then(() => setRescheduleTarget(null))
            .finally(() => setBusyId(null));
        }}
      />

      <ConfirmDialog
        open={Boolean(cancelTarget)}
        title={t("schedule.cancelConfirmTitle")}
        description={t("schedule.cancelConfirmDesc", {
          subject: cancelTarget?.subject.trim() || t("common.noSubject"),
        })}
        cancelLabel={t("schedule.keepScheduledBtn")}
        secondaryLabel={t("schedule.discardCompletelyBtn")}
        secondaryDanger
        confirmLabel={t("schedule.cancelAndKeepDraftBtn")}
        busy={busyId !== null}
        onCancel={() => setCancelTarget(null)}
        onSecondary={() => {
          if (!cancelTarget) return;
          const id = cancelTarget.id;
          setBusyId(id);
          void onDiscard(id)
            .then(() => setCancelTarget(null))
            .finally(() => setBusyId(null));
        }}
        onConfirm={() => {
          if (!cancelTarget) return;
          const id = cancelTarget.id;
          setBusyId(id);
          void onMoveToDraft(id, false)
            .then(() => setCancelTarget(null))
            .finally(() => setBusyId(null));
        }}
      />
    </section>
  );
}

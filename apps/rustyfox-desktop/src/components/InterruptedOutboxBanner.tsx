import { useState } from "react";
import { AlertTriangle, CalendarClock, FileEdit, Loader2, Send } from "lucide-react";
import { useI18n } from "../i18n";
import type { Account, OutboxMessage } from "../types";
import { formatLocalDateTimeWithWeekday } from "../utils/scheduleTime";

export interface InterruptedOutboxBannerProps {
  items: OutboxMessage[];
  accounts: Account[];
  onSendNow: (outboxId: string) => Promise<void>;
  onMoveToDraft: (outboxId: string) => Promise<void>;
}

function formatRecipientSummary(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  try {
    const parsed = JSON.parse(trimmed);
    if (Array.isArray(parsed)) {
      return parsed
        .map((v) => String(v).trim())
        .filter(Boolean)
        .join(", ");
    }
  } catch {
    // Plain comma-separated string fallback
  }
  return trimmed;
}

function formatOutboxTimestamp(tsSec: number, lang: string): string {
  if (!Number.isFinite(tsSec) || tsSec <= 0) return "";
  return new Date(tsSec * 1000).toLocaleString(lang, {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function InterruptedOutboxBanner({
  items,
  accounts,
  onSendNow,
  onMoveToDraft,
}: InterruptedOutboxBannerProps) {
  const { t, lang } = useI18n();
  const [busyKey, setBusyKey] = useState<string | null>(null);

  if (items.length === 0) return null;

  const accountById = new Map(accounts.map((a) => [a.id, a]));
  const missedCount = items.filter(
    (i) => i.interrupted_reason === "missed_schedule" || i.schedule_kind === "user_scheduled",
  ).length;
  const allMissed = missedCount === items.length;
  const bannerTitle = allMissed
    ? t("outbox.missedScheduleTitle", { count: items.length })
    : t("outbox.interruptedTitle", { count: items.length });
  const bannerDesc = allMissed
    ? t("outbox.missedScheduleDesc")
    : t("outbox.interruptedDesc");

  return (
    <section
      className="rf-interrupted-outbox-banner"
      role="region"
      aria-label={bannerTitle}
      data-testid="interrupted-outbox-banner"
    >
      <div className="rf-interrupted-outbox-head">
        <div className="rf-interrupted-outbox-title">
          <AlertTriangle size={15} strokeWidth={1.85} aria-hidden="true" />
          <strong>{bannerTitle}</strong>
        </div>
        <span className="rf-interrupted-outbox-desc">{bannerDesc}</span>
      </div>

      <div className="rf-interrupted-outbox-list">
        {items.map((item) => {
          const acct = accountById.get(item.account_id);
          const toLabel = formatRecipientSummary(item.to_addrs);
          const isMissedSchedule =
            item.interrupted_reason === "missed_schedule" ||
            item.schedule_kind === "user_scheduled";
          const timeLabel = isMissedSchedule
            ? t("outbox.missedPlannedAt", {
                time: formatLocalDateTimeWithWeekday(item.not_before, lang),
              })
            : formatOutboxTimestamp(item.created_at, lang);
          const isItemBusy = busyKey === `send_${item.id}` || busyKey === `draft_${item.id}`;
          const isSending = busyKey === `send_${item.id}`;
          const isDrafting = busyKey === `draft_${item.id}`;
          const metaParts = [
            toLabel ? t("outbox.interruptedTo", { to: toLabel }) : "",
            acct?.email || item.account_id,
            timeLabel,
          ].filter(Boolean);

          return (
            <div
              key={item.id}
              className="rf-interrupted-outbox-row"
              data-testid="interrupted-outbox-item"
              data-outbox-id={item.id}
            >
              <div className="rf-interrupted-outbox-meta">
                <div className="rf-interrupted-outbox-subj-row">
                  <span className="rf-interrupted-outbox-subject" title={item.subject}>
                    {item.subject.trim() || t("common.noSubject")}
                  </span>
                  {isMissedSchedule && (
                    <span className="rf-interrupted-missed-pill tabular">
                      <CalendarClock size={11} strokeWidth={1.75} aria-hidden="true" />
                      <span>{t("outbox.missedScheduleBadge")}</span>
                    </span>
                  )}
                </div>
                <span className="rf-interrupted-outbox-sub tabular" title={metaParts.join(" · ")}>
                  {metaParts.join(" · ")}
                </span>
              </div>
              <div className="rf-interrupted-outbox-actions">
                <button
                  type="button"
                  className="rf-btn-primary rf-interrupted-outbox-btn"
                  data-testid="interrupted-outbox-send-now"
                  disabled={busyKey !== null}
                  onClick={() => {
                    if (isItemBusy) return;
                    setBusyKey(`send_${item.id}`);
                    void onSendNow(item.id).finally(() => setBusyKey(null));
                  }}
                >
                  {isSending ? (
                    <Loader2 size={12} className="spin" aria-hidden="true" />
                  ) : (
                    <Send size={12} aria-hidden="true" />
                  )}
                  <span>{t("outbox.interruptedSendNow")}</span>
                </button>
                <button
                  type="button"
                  className="rf-btn-secondary rf-interrupted-outbox-btn"
                  data-testid="interrupted-outbox-to-draft"
                  disabled={busyKey !== null}
                  onClick={() => {
                    if (isItemBusy) return;
                    setBusyKey(`draft_${item.id}`);
                    void onMoveToDraft(item.id).finally(() => setBusyKey(null));
                  }}
                >
                  {isDrafting ? (
                    <Loader2 size={12} className="spin" aria-hidden="true" />
                  ) : (
                    <FileEdit size={12} aria-hidden="true" />
                  )}
                  <span>{t("outbox.interruptedMoveToDraft")}</span>
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

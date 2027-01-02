import { useState } from "react";
import {
  AlertTriangle,
  Bell,
  CalendarClock,
  Check,
  Clock,
  Loader2,
  MailOpen,
  RefreshCw,
  Reply,
  X,
} from "lucide-react";
import { useI18n } from "../i18n";
import type { Account, FollowupReminderView } from "../types";
import { ScheduleTimeModal } from "./ScheduleTimeModal";
import { formatLocalDateTimeWithWeekday } from "../utils/scheduleTime";

export interface FollowupsQueuePanelProps {
  items: FollowupReminderView[];
  accounts: Account[];
  onOpenOriginal: (item: FollowupReminderView) => Promise<void>;
  onComposeFollowup: (item: FollowupReminderView) => void;
  onSnooze: (id: string, newRemindAtTs: number) => Promise<void>;
  onMarkDone: (id: string) => Promise<void>;
  onCancel: (id: string) => Promise<void>;
  onSyncAccount: (accountId: string) => Promise<void>;
  onCheckNow: () => Promise<void>;
}

export function FollowupsQueuePanel({
  items,
  accounts,
  onOpenOriginal,
  onComposeFollowup,
  onSnooze,
  onMarkDone,
  onCancel,
  onSyncAccount,
  onCheckNow,
}: FollowupsQueuePanelProps) {
  const { t, lang } = useI18n();
  const [busyId, setBusyId] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [snoozeMenuId, setSnoozeMenuId] = useState<string | null>(null);
  const [customTarget, setCustomTarget] = useState<FollowupReminderView | null>(null);

  const accountById = new Map(accounts.map((a) => [a.id, a]));
  const dueItems = items.filter((i) => i.status === "due");
  const pendingItems = items.filter((i) => i.status === "pending");

  const runSnoozeDays = (item: FollowupReminderView, days: number) => {
    setSnoozeMenuId(null);
    const nextTs = Math.floor(Date.now() / 1000) + days * 86400;
    setBusyId(item.id);
    void onSnooze(item.id, nextTs).finally(() => setBusyId(null));
  };

  const renderRow = (item: FollowupReminderView, isDue: boolean) => {
    const acct = accountById.get(item.account_id);
    const isBusy = busyId === item.id;
    const sentLabel = formatLocalDateTimeWithWeekday(item.sent_at, lang);
    const remindLabel = formatLocalDateTimeWithWeekday(item.remind_at, lang);

    return (
      <article
        key={item.id}
        className={`rf-queue-row${isDue ? " is-due" : ""}`}
        role="listitem"
        data-testid={isDue ? "followup-due-item" : "followup-pending-item"}
        data-followup-id={item.id}
      >
        <div className="rf-queue-row-main">
          <div className="rf-queue-row-top">
            <span className="rf-queue-subject">
              {item.subject.trim() || t("common.noSubject")}
            </span>
            <span className={`rf-queue-time-chip tabular${isDue ? " is-due" : ""}`}>
              <Bell size={12} strokeWidth={1.75} aria-hidden="true" />
              <span>
                {isDue
                  ? t("followup.dueAtBadge", { time: remindLabel })
                  : t("followup.remindAtBadge", { time: remindLabel })}
              </span>
            </span>
          </div>

          <div className="rf-queue-recipient-line">
            {t("schedule.toPrefix", { to: item.to_addrs || t("list.noRecipients") })}
          </div>

          <div className="rf-queue-context-line">
            {acct && <span className="rf-queue-account-tag">{acct.email}</span>}
            <span className="rf-queue-sent-time tabular">
              <Clock size={11} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("followup.sentAtMeta", { time: sentLabel })}</span>
            </span>
          </div>

          {isDue && item.sync_stale && (
            <div className="rf-queue-stale-note" role="status" data-testid="followup-sync-stale-note">
              <AlertTriangle size={12} strokeWidth={1.8} aria-hidden="true" />
              <span>{t("followup.syncStaleHint")}</span>
              <button
                type="button"
                className="rf-queue-inline-link"
                disabled={busyId !== null}
                onClick={() => {
                  setBusyId(item.id);
                  void onSyncAccount(item.account_id).finally(() => setBusyId(null));
                }}
              >
                {t("followup.syncNowLink")}
              </button>
            </div>
          )}
        </div>

        <div className="rf-queue-actions">
          <button
            type="button"
            className="rf-btn-ghost rf-queue-btn"
            disabled={busyId !== null}
            data-testid="followup-open-original-btn"
            onClick={() => {
              setBusyId(item.id);
              void onOpenOriginal(item).finally(() => setBusyId(null));
            }}
          >
            <MailOpen size={12} aria-hidden="true" />
            <span>{t("followup.openOriginalBtn")}</span>
          </button>

          {isDue && (
            <button
              type="button"
              className="rf-btn-secondary rf-queue-btn"
              disabled={busyId !== null}
              data-testid="followup-compose-btn"
              onClick={() => onComposeFollowup(item)}
            >
              <Reply size={12} aria-hidden="true" />
              <span>{t("followup.writeFollowupBtn")}</span>
            </button>
          )}

          <div className="rf-queue-snooze-wrap">
            <button
              type="button"
              className="rf-btn-secondary rf-queue-btn"
              disabled={busyId !== null}
              aria-haspopup="menu"
              aria-expanded={snoozeMenuId === item.id}
              data-testid="followup-snooze-btn"
              onClick={() => setSnoozeMenuId((cur) => (cur === item.id ? null : item.id))}
            >
              <Clock size={12} aria-hidden="true" />
              <span>{isDue ? t("followup.waitMoreBtn") : t("schedule.rescheduleBtn")}</span>
            </button>
            {snoozeMenuId === item.id && (
              <div className="rf-popover-menu rf-queue-snooze-menu" role="menu">
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => runSnoozeDays(item, 1)}
                >
                  <span>{t("followup.snooze1d")}</span>
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => runSnoozeDays(item, 3)}
                >
                  <span>{t("followup.snooze3d")}</span>
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => runSnoozeDays(item, 7)}
                >
                  <span>{t("followup.snooze7d")}</span>
                </button>
                <div className="rf-menu-sep" />
                <button
                  type="button"
                  role="menuitem"
                  className="rf-popover-item"
                  onClick={() => {
                    setSnoozeMenuId(null);
                    setCustomTarget(item);
                  }}
                >
                  <CalendarClock size={12} aria-hidden="true" />
                  <span>{t("schedule.customOption")}</span>
                </button>
              </div>
            )}
          </div>

          <button
            type="button"
            className="rf-btn-ghost rf-queue-btn"
            disabled={busyId !== null}
            data-testid="followup-done-btn"
            onClick={() => {
              setBusyId(item.id);
              void onMarkDone(item.id).finally(() => setBusyId(null));
            }}
          >
            {isBusy ? (
              <Loader2 size={12} className="spin" aria-hidden="true" />
            ) : (
              <Check size={12} aria-hidden="true" />
            )}
            <span>{t("followup.markDoneBtn")}</span>
          </button>

          {!isDue && (
            <button
              type="button"
              className="rf-btn-ghost rf-queue-btn"
              disabled={busyId !== null}
              aria-label={t("followup.cancelReminderBtn")}
              title={t("followup.cancelReminderBtn")}
              data-testid="followup-cancel-btn"
              onClick={() => {
                setBusyId(item.id);
                void onCancel(item.id).finally(() => setBusyId(null));
              }}
            >
              <X size={12} aria-hidden="true" />
            </button>
          )}
        </div>
      </article>
    );
  };

  return (
    <section
      className="rf-queue-panel"
      aria-label={t("followup.panelTitle")}
      data-testid="followups-queue-panel"
      onClick={() => {
        if (snoozeMenuId) setSnoozeMenuId(null);
      }}
    >
      <div className="rf-queue-scroll">
        <div className="rf-queue-measure">
          <header className="rf-queue-header">
            <div className="rf-queue-header-bar">
              <div className="rf-queue-title-row">
                <Bell size={18} strokeWidth={1.75} aria-hidden="true" />
                <h1 className="rf-queue-title">{t("followup.panelTitle")}</h1>
                <span className="rf-queue-count tabular">{items.length}</span>
              </div>
              <button
                type="button"
                className="rf-btn-ghost rf-queue-btn"
                disabled={checking}
                onClick={(e) => {
                  e.stopPropagation();
                  setChecking(true);
                  void onCheckNow().finally(() => setChecking(false));
                }}
              >
                <RefreshCw size={12} className={checking ? "spin" : undefined} aria-hidden="true" />
                <span>{t("followup.checkNowBtn")}</span>
              </button>
            </div>
            <p className="rf-queue-notice">
              <span>{t("followup.panelSubtitle")}</span>
            </p>
          </header>

          {items.length === 0 ? (
            <div className="rf-queue-empty" data-testid="followups-queue-empty">
              <Bell size={24} strokeWidth={1.5} aria-hidden="true" />
              <div className="rf-queue-empty-title">{t("followup.emptyTitle")}</div>
              <div className="rf-queue-empty-desc">{t("followup.emptyDesc")}</div>
            </div>
          ) : (
            <div className="rf-queue-sections" onClick={(e) => e.stopPropagation()}>
              {dueItems.length > 0 && (
                <div className="rf-queue-section">
                  <div className="rf-queue-section-heading">
                    <span>{t("followup.dueSectionTitle")}</span>
                    <span className="rf-queue-section-count tabular">{dueItems.length}</span>
                  </div>
                  <div className="rf-queue-list" role="list">
                    {dueItems.map((item) => renderRow(item, true))}
                  </div>
                </div>
              )}

              {pendingItems.length > 0 && (
                <div className="rf-queue-section">
                  <div className="rf-queue-section-heading">
                    <span>{t("followup.pendingSectionTitle")}</span>
                    <span className="rf-queue-section-count tabular">{pendingItems.length}</span>
                  </div>
                  <div className="rf-queue-list" role="list">
                    {pendingItems.map((item) => renderRow(item, false))}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      <ScheduleTimeModal
        open={Boolean(customTarget)}
        mode="followup"
        initialTimestampSec={customTarget?.remind_at ?? null}
        busy={busyId !== null}
        onCancel={() => setCustomTarget(null)}
        onConfirm={(ts) => {
          if (!customTarget) return;
          const id = customTarget.id;
          setBusyId(id);
          void onSnooze(id, ts)
            .then(() => setCustomTarget(null))
            .finally(() => setBusyId(null));
        }}
      />
    </section>
  );
}

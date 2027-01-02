import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  Calendar,
  Clock,
  ExternalLink,
  Link2,
  Loader2,
  MapPin,
  Repeat,
  RotateCcw,
  ShieldAlert,
  User,
  Users,
  Video,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import { useI18n } from "../i18n";
import type { CalendarEvent, CalendarInviteCardState } from "../types";
import {
  formatCalendarTimeSummary,
  formatPersonDisplay,
  formatPersonTooltip,
  formatRecurrenceSummary,
  formatReplySummary,
} from "../utils/calendarFormat";

export interface MeetingInviteCardProps {
  messageId: string;
  senderDisplay?: string;
  inviteState: CalendarInviteCardState | null | undefined;
  strokeW?: number;
  compact?: boolean;
  now?: Date;
  onSelectMessage?: (messageId: string) => void;
}

const DEFAULT_VISIBLE_ATTENDEES = 4;

export function MeetingInviteCard({
  messageId,
  senderDisplay = "",
  inviteState,
  strokeW = 1.6,
  compact = false,
  now,
  onSelectMessage,
}: MeetingInviteCardProps) {
  const { t, lang } = useI18n();
  const [fetchedState, setFetchedState] = useState<CalendarInviteCardState | null>(null);
  const [fetchResolvedNone, setFetchResolvedNone] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [fetchError, setFetchError] = useState<string | null>(null);
  const [retrySeq, setRetrySeq] = useState(0);
  const [openingSystem, setOpeningSystem] = useState(false);
  const [showAllAttendees, setShowAllAttendees] = useState(false);
  const activeMessageRef = useRef(messageId);
  activeMessageRef.current = messageId;

  useEffect(() => {
    setFetchedState(null);
    setFetchResolvedNone(false);
    setFetching(false);
    setFetchError(null);
    setOpeningSystem(false);
    setShowAllAttendees(false);
  }, [messageId]);

  const pendingPartIndex =
    inviteState && inviteState.state === "pending_fetch" ? inviteState.part_index : null;

  useEffect(() => {
    if (pendingPartIndex === null) return;
    let cancelled = false;
    const reqMsgId = messageId;
    setFetching(true);
    setFetchError(null);
    setFetchResolvedNone(false);

    void api
      .fetchMessageCalendarInvite(reqMsgId, pendingPartIndex)
      .then((res) => {
        if (cancelled || activeMessageRef.current !== reqMsgId) return;
        if (res && res.state === "ready") {
          setFetchedState(res);
        } else {
          setFetchResolvedNone(true);
        }
      })
      .catch((err) => {
        if (cancelled || activeMessageRef.current !== reqMsgId) return;
        setFetchError(String(err));
      })
      .finally(() => {
        if (!cancelled && activeMessageRef.current === reqMsgId) {
          setFetching(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [messageId, pendingPartIndex, retrySeq]);

  const effectiveReady = useMemo(() => {
    if (inviteState && inviteState.state === "ready") return inviteState;
    if (fetchedState && fetchedState.state === "ready") return fetchedState;
    return null;
  }, [inviteState, fetchedState]);

  if (!inviteState) return null;

  // Pending fetch state for body_only messages with uncached calendar parts
  if (!effectiveReady) {
    if (fetchResolvedNone) return null;
    if (fetchError) {
      return (
        <div
          className={`rf-meeting-card rf-meeting-card-status${compact ? " is-compact" : ""}`}
          role="region"
          aria-label={t("cal.cardAria")}
        >
          <span className="rf-meeting-status-line is-error">
            <AlertCircle size={13} strokeWidth={strokeW} aria-hidden="true" />
            <span>{t("cal.fetchFailed")}</span>
          </span>
          <button
            type="button"
            className="rf-btn-secondary rf-meeting-action-btn"
            onClick={() => setRetrySeq((n) => n + 1)}
          >
            <RotateCcw size={12} strokeWidth={strokeW} aria-hidden="true" />
            <span>{t("cal.retryFetchBtn")}</span>
          </button>
        </div>
      );
    }
    if (fetching || pendingPartIndex !== null) {
      return (
        <div
          className={`rf-meeting-card rf-meeting-card-status${compact ? " is-compact" : ""}`}
          role="status"
          aria-live="polite"
        >
          <span className="rf-meeting-status-line">
            <Loader2 size={13} strokeWidth={strokeW} className="spin" aria-hidden="true" />
            <span>{t("cal.loading")}</span>
          </span>
        </div>
      );
    }
    return null;
  }

  return (
    <ReadyMeetingInviteCard
      messageId={messageId}
      senderDisplay={senderDisplay}
      event={effectiveReady.event}
      blockedAuthFailed={effectiveReady.blocked_auth_failed}
      blockedJunkFolder={effectiveReady.blocked_junk_folder}
      strokeW={strokeW}
      compact={compact}
      now={now}
      openingSystem={openingSystem}
      showAllAttendees={showAllAttendees}
      onToggleAttendees={() => setShowAllAttendees((v) => !v)}
      onOpenSystem={() => {
        if (openingSystem) return;
        setOpeningSystem(true);
        void api
          .openCalendarInviteWithSystemApp(messageId)
          .catch((err) => {
            toast.error(t("cal.openSystemFailed", { err: String(err) }));
          })
          .finally(() => {
            if (activeMessageRef.current === messageId) {
              setOpeningSystem(false);
            }
          });
      }}
      onSelectMessage={onSelectMessage}
    />
  );
}

interface ReadyCardProps {
  messageId: string;
  senderDisplay: string;
  event: CalendarEvent;
  blockedAuthFailed: boolean;
  blockedJunkFolder: boolean;
  strokeW: number;
  compact: boolean;
  now?: Date;
  openingSystem: boolean;
  showAllAttendees: boolean;
  onToggleAttendees: () => void;
  onOpenSystem: () => void;
  onSelectMessage?: (messageId: string) => void;
}

function ReadyMeetingInviteCard({
  senderDisplay,
  event,
  blockedAuthFailed,
  blockedJunkFolder,
  strokeW,
  compact,
  now,
  openingSystem,
  showAllAttendees,
  onToggleAttendees,
  onOpenSystem,
  onSelectMessage,
}: ReadyCardProps) {
  const { t, lang } = useI18n();
  const isCancelled = event.method === "cancel" || event.status === "cancelled";
  const isReply = event.method === "reply";
  const actionsBlocked = blockedAuthFailed || blockedJunkFolder;

  const timeInfo = useMemo(
    () => formatCalendarTimeSummary(event, lang, now),
    [event, lang, now],
  );
  const isPast = !isCancelled && timeInfo.isPast;

  const recurrenceText = useMemo(
    () => (event.recurrence ? formatRecurrenceSummary(event.recurrence, lang) : null),
    [event.recurrence, lang],
  );

  const replyInfo = useMemo(
    () => (isReply ? formatReplySummary(event, senderDisplay, lang) : null),
    [isReply, event, senderDisplay, lang],
  );

  const methodBadge = isCancelled
    ? t("cal.badgeCancelled")
    : isReply
      ? t("cal.badgeReply")
      : event.method === "publish"
        ? t("cal.badgePublish")
        : t("cal.badgeInvite");

  const displaySummary = event.summary.trim() || t("cal.untitledEvent");
  const joinLink = event.join_link ?? null;
  const showLocation =
    Boolean(event.location) && (!joinLink || event.location!.trim() !== joinLink.url.trim());
  const organizerText = event.organizer ? formatPersonDisplay(event.organizer) : "";

  const totalAttendees = Math.max(event.total_attendees || 0, event.attendees.length);
  const visibleAttendees = showAllAttendees
    ? event.attendees
    : event.attendees.slice(0, DEFAULT_VISIBLE_ATTENDEES);
  const hiddenAttendeeCount = Math.max(0, totalAttendees - visibleAttendees.length);

  const blockedReasonText =
    blockedAuthFailed && blockedJunkFolder
      ? t("cal.blockedAuthAndJunk")
      : blockedAuthFailed
        ? t("cal.blockedAuthFailed")
        : t("cal.blockedJunkFolder");

  const handleOpenExternal = (url: string) => {
    void api.openExternalUrl(url).catch((err) => {
      toast.error(t("modal.opFailed", { err: String(err) }));
    });
  };

  const cardClasses = [
    "rf-meeting-card",
    compact ? "is-compact" : "",
    isCancelled ? "is-cancelled" : "",
    isPast ? "is-past" : "",
    isReply ? "is-reply" : "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <section className={cardClasses} aria-label={t("cal.cardAria")}>
      {event.superseded_by && (
        <div
          className={`rf-meeting-superseded${event.superseded_by.kind === "cancelled" ? " is-cancelled" : ""}`}
          role="status"
        >
          <span className="rf-meeting-superseded-text">
            <AlertCircle size={13} strokeWidth={strokeW} aria-hidden="true" />
            <span>
              {event.superseded_by.kind === "cancelled"
                ? t("cal.supersededCancelled")
                : t("cal.supersededUpdated")}
            </span>
          </span>
          {onSelectMessage && (
            <button
              type="button"
              className="rf-meeting-link-btn"
              onClick={() => onSelectMessage(event.superseded_by!.message_id)}
            >
              {t("cal.viewNewerMessage")}
            </button>
          )}
        </div>
      )}

      <div className="rf-meeting-main">
        <div className="rf-meeting-header-row">
          <div className="rf-meeting-eyebrow">
            <Calendar size={13} strokeWidth={strokeW} className="rf-meeting-icon" aria-hidden="true" />
            <span
              className={`rf-meeting-badge${isCancelled ? " is-cancelled" : isPast ? " is-past" : ""}`}
            >
              {methodBadge}
            </span>
            {event.recurrence_id && (
              <span className="rf-meeting-chip">
                {isCancelled ? t("cal.singleOccurrenceCancelled") : t("cal.singleOccurrence")}
              </span>
            )}
            {isPast && <span className="rf-meeting-chip">{t("cal.badgePast")}</span>}
            {(event.override_occurrences_count ?? 0) > 0 && (
              <span className="rf-meeting-chip tabular">
                {event.override_occurrences_count === 1
                  ? t("cal.overrideOccurrencesSingle")
                  : t("cal.overrideOccurrences", { count: event.override_occurrences_count })}
              </span>
            )}
            {event.additional_events_count > 0 && (
              <span className="rf-meeting-chip tabular">
                {t("cal.additionalEvents", { count: event.additional_events_count })}
              </span>
            )}
          </div>

          {!actionsBlocked && (
            <div className="rf-meeting-actions">
              {!isCancelled && !isReply && joinLink && joinLink.is_known_provider && (
                <button
                  type="button"
                  className={
                    isPast
                      ? "rf-btn-secondary rf-meeting-action-btn"
                      : "rf-btn-primary rf-meeting-action-btn"
                  }
                  title={joinLink.domain}
                  onClick={() => handleOpenExternal(joinLink.url)}
                >
                  <Video size={13} strokeWidth={strokeW} aria-hidden="true" />
                  <span>{t("cal.joinMeetingBtn")}</span>
                </button>
              )}
              <button
                type="button"
                className="rf-btn-secondary rf-meeting-action-btn"
                disabled={openingSystem}
                onClick={onOpenSystem}
              >
                {openingSystem ? (
                  <Loader2 size={12} strokeWidth={strokeW} className="spin" aria-hidden="true" />
                ) : (
                  <ExternalLink size={12} strokeWidth={strokeW} aria-hidden="true" />
                )}
                <span>{t("cal.openInCalendarBtn")}</span>
              </button>
            </div>
          )}
        </div>

        {isReply && replyInfo ? (
          <div className="rf-meeting-reply-summary">
            <div className="rf-meeting-title">{replyInfo.statusText}</div>
            <div className="rf-meeting-reply-event-line">
              <span>{displaySummary}</span>
              <span aria-hidden="true">·</span>
              <span className="tabular">{timeInfo.primary}</span>
            </div>
          </div>
        ) : (
          <>
            <div className="rf-meeting-title">{displaySummary}</div>

            <div className="rf-meeting-time-block">
              <div className="rf-meeting-time-primary tabular">
                <Clock size={13} strokeWidth={strokeW} className="rf-meeting-row-icon" aria-hidden="true" />
                <span>{timeInfo.primary}</span>
                {timeInfo.timezoneUnrecognized && (
                  <span
                    className="rf-meeting-tz-warn"
                    title={timeInfo.unrecognizedTzid ?? undefined}
                  >
                    {timeInfo.unrecognizedTzid
                      ? t("cal.tzUnrecognizedWithId", { tzid: timeInfo.unrecognizedTzid })
                      : t("cal.tzUnrecognized")}
                  </span>
                )}
              </div>
              {timeInfo.organizerNote && (
                <div className="rf-meeting-time-sub tabular">{timeInfo.organizerNote}</div>
              )}
              {recurrenceText && (
                <div className="rf-meeting-meta-line">
                  <Repeat size={12} strokeWidth={strokeW} className="rf-meeting-row-icon" aria-hidden="true" />
                  <span>{recurrenceText}</span>
                </div>
              )}
            </div>

            {(showLocation || (joinLink && !joinLink.is_known_provider) || organizerText || totalAttendees > 0) && (
              <div className="rf-meeting-details">
                {showLocation && (
                  <div className="rf-meeting-detail-row">
                    <MapPin size={12} strokeWidth={strokeW} className="rf-meeting-row-icon" aria-hidden="true" />
                    <span className="rf-meeting-detail-label">{t("cal.locationLabel")}</span>
                    <span className="rf-meeting-detail-val">{event.location}</span>
                  </div>
                )}

                {joinLink && !joinLink.is_known_provider && (
                  <div className="rf-meeting-detail-row">
                    <Link2 size={12} strokeWidth={strokeW} className="rf-meeting-row-icon" aria-hidden="true" />
                    <span className="rf-meeting-detail-label">{t("cal.linkLabel")}</span>
                    {actionsBlocked ? (
                      <span className="rf-meeting-detail-val mono">{joinLink.domain}</span>
                    ) : (
                      <button
                        type="button"
                        className="rf-meeting-plain-link"
                        title={joinLink.url}
                        onClick={() => handleOpenExternal(joinLink.url)}
                      >
                        <span className="mono">{joinLink.domain}</span>
                        <ExternalLink size={11} strokeWidth={strokeW} aria-hidden="true" />
                      </button>
                    )}
                  </div>
                )}

                {organizerText && (
                  <div className="rf-meeting-detail-row">
                    <User size={12} strokeWidth={strokeW} className="rf-meeting-row-icon" aria-hidden="true" />
                    <span className="rf-meeting-detail-label">{t("cal.organizerLabel")}</span>
                    <span
                      className="rf-meeting-detail-val"
                      title={event.organizer ? formatPersonTooltip(event.organizer) : undefined}
                    >
                      {organizerText}
                    </span>
                  </div>
                )}

                {totalAttendees > 0 && (
                  <div className="rf-meeting-detail-row">
                    <Users size={12} strokeWidth={strokeW} className="rf-meeting-row-icon" aria-hidden="true" />
                    <span className="rf-meeting-detail-label">
                      {t("cal.attendeesLabel", { count: totalAttendees })}
                    </span>
                    <span className="rf-meeting-detail-val">
                      {visibleAttendees
                        .map((a) => formatPersonDisplay(a))
                        .filter(Boolean)
                        .join(lang === "zh-CN" ? "、" : ", ")}
                      {hiddenAttendeeCount > 0 && (
                        <>
                          {" "}
                          <button
                            type="button"
                            className="rf-meeting-link-btn"
                            onClick={onToggleAttendees}
                          >
                            {t("cal.moreAttendees", { count: hiddenAttendeeCount })}
                          </button>
                        </>
                      )}
                      {showAllAttendees && totalAttendees > DEFAULT_VISIBLE_ATTENDEES && (
                        <>
                          {" "}
                          <button
                            type="button"
                            className="rf-meeting-link-btn"
                            onClick={onToggleAttendees}
                          >
                            {t("cal.collapseAttendees")}
                          </button>
                        </>
                      )}
                    </span>
                  </div>
                )}
              </div>
            )}
          </>
        )}

        {actionsBlocked && (
          <div className="rf-meeting-blocked-note" role="note">
            <ShieldAlert size={13} strokeWidth={strokeW} aria-hidden="true" />
            <span>{blockedReasonText}</span>
          </div>
        )}
      </div>
    </section>
  );
}

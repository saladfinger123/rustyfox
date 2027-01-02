import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mockIPC, clearMocks } from "@tauri-apps/api/mocks";
import { I18nProvider } from "../i18n";
import { MeetingInviteCard } from "../components/MeetingInviteCard";
import {
  formatCalendarTimeSummary,
  formatRecurrenceSummary,
} from "../utils/calendarFormat";
import type { CalendarEvent, CalendarInviteCardState } from "../types";

afterEach(() => {
  cleanup();
  clearMocks();
});

function sampleEvent(overrides: Partial<CalendarEvent> = {}): CalendarEvent {
  return {
    uid: "test-uid-1@example.org",
    method: "request",
    status: "confirmed",
    sequence: 0,
    dtstamp_ts: 1_767_600_000,
    summary: "季度架构评审会",
    start: {
      wall: "2027-01-12T14:00:00",
      is_date: false,
      is_floating: false,
      is_utc: false,
      tzid: "Asia/Shanghai",
      resolved_iana: "Asia/Shanghai",
      utc_offset_secs: 8 * 3600,
      utc_ts: 1_799_733_600,
      timezone_unrecognized: false,
    },
    end: {
      wall: "2027-01-12T15:00:00",
      is_date: false,
      is_floating: false,
      is_utc: false,
      tzid: "Asia/Shanghai",
      resolved_iana: "Asia/Shanghai",
      utc_offset_secs: 8 * 3600,
      utc_ts: 1_799_737_200,
      timezone_unrecognized: false,
    },
    location: "Teams 线上房间",
    join_link: {
      url: "https://teams.microsoft.com/l/meetup-join/demo",
      domain: "teams.microsoft.com",
      is_known_provider: true,
      provider: "teams",
    },
    organizer: { name: "林薇", email: "lin.wei@example.org" },
    attendees: [
      { name: "陈工", email: "chen@example.org", role: "required", partstat: "accepted" },
      { name: "赵明", email: "zhao@example.org", role: "required", partstat: "needs_action" },
      { name: "王敏", email: "wang@example.org", role: "optional", partstat: "tentative" },
      { name: "李强", email: "li@example.org", role: "optional", partstat: "needs_action" },
      { name: "周洁", email: "zhou@example.org", role: "optional", partstat: "accepted" },
    ],
    total_attendees: 5,
    override_occurrences_count: 0,
    additional_events_count: 0,
    open_filename: "invite.ics",
    ...overrides,
  };
}

describe("calendarFormat helpers", () => {
  it("formats Chinese and English dates, all-day inclusive ranges, unrecognized TZ, and organizer TZ diffs", () => {
    const fixedNow = new Date(2026, 0, 1, 10, 0, 0);

    // Floating event on 2026-01-06 (Tuesday) 14:00-15:00 matches exact ZH format
    const floatingEv = sampleEvent({
      start: {
        wall: "2026-01-06T14:00:00",
        is_date: false,
        is_floating: true,
        is_utc: false,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-01-06T15:00:00",
        is_date: false,
        is_floating: true,
        is_utc: false,
        timezone_unrecognized: false,
      },
    });
    const zhFloat = formatCalendarTimeSummary(floatingEv, "zh-CN", fixedNow);
    expect(zhFloat.primary).toBe("1月6日 周二 14:00–15:00");
    expect(zhFloat.isPast).toBe(false);

    // All-day 3-day inclusive display
    const allDayEv = sampleEvent({
      start: {
        wall: "2026-01-06",
        is_date: true,
        is_floating: false,
        is_utc: false,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-01-09",
        is_date: true,
        is_floating: false,
        is_utc: false,
        timezone_unrecognized: false,
      },
      all_day_inclusive_end_date: "2026-01-08",
    });
    const zhAllDay = formatCalendarTimeSummary(allDayEv, "zh-CN", fixedNow);
    expect(zhAllDay.primary).toBe("1月6日 周二 – 1月8日 周四 · 全天");
    const enAllDay = formatCalendarTimeSummary(allDayEv, "en-US", fixedNow);
    expect(enAllDay.primary).toContain("All day");

    // Unrecognized TZID never guesses
    const unkEv = sampleEvent({
      start: {
        wall: "2026-01-06T09:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "Mars/Base",
        timezone_unrecognized: true,
      },
      end: undefined,
    });
    const unkFmt = formatCalendarTimeSummary(unkEv, "zh-CN", fixedNow);
    expect(unkFmt.timezoneUnrecognized).toBe(true);
    expect(unkFmt.unrecognizedTzid).toBe("Mars/Base");
    expect(unkFmt.primary).toBe("1月6日 周二 09:00");

    // Organizer timezone note appears when offset differs from local machine offset
    const localOffSecs = -new Date(1_799_733_600 * 1000).getTimezoneOffset() * 60;
    const diffOffSecs = localOffSecs === 0 ? 5 * 3600 + 1800 : 0;
    const diffTzEv = sampleEvent({
      start: {
        wall: "2027-01-12T10:00:00",
        is_date: false,
        is_floating: false,
        is_utc: diffOffSecs === 0,
        tzid: diffOffSecs === 0 ? undefined : "Asia/Kolkata",
        resolved_iana: diffOffSecs === 0 ? "UTC" : "Asia/Kolkata",
        utc_offset_secs: diffOffSecs,
        utc_ts: 1_799_733_600,
        timezone_unrecognized: false,
      },
    });
    const diffFmt = formatCalendarTimeSummary(diffTzEv, "zh-CN", fixedNow);
    expect(diffFmt.organizerNote).toBeTruthy();
  });

  it("formats RRULE summaries and falls back cleanly on complex rules", () => {
    expect(
      formatRecurrenceSummary(
        {
          freq: "weekly",
          interval: 1,
          by_day: ["TU", "TH"],
          by_month_day: [],
          by_month: [],
          count: 8,
          is_complex: false,
        },
        "zh-CN",
      ),
    ).toBe("每周二、四，共 8 次");

    expect(
      formatRecurrenceSummary(
        {
          freq: "monthly",
          interval: 1,
          by_day: ["2TU"],
          by_month_day: [],
          by_month: [],
          is_complex: false,
        },
        "en-US",
      ),
    ).toBe("Monthly on the 2nd Tue");

    expect(
      formatRecurrenceSummary(
        {
          freq: "monthly",
          interval: 1,
          by_day: [],
          by_month_day: [],
          by_month: [],
          is_complex: true,
        },
        "zh-CN",
      ),
    ).toBe("重复会议");
  });
});

describe("MeetingInviteCard component", () => {
  it("renders invite with Join & Open actions, truncates attendees, and never renders RSVP buttons", async () => {
    const openedUrls: string[] = [];
    const openedCalendarMsgs: string[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "open_external_url") {
        openedUrls.push((args as { url: string }).url);
        return null;
      }
      if (cmd === "open_calendar_invite_with_system_app") {
        openedCalendarMsgs.push((args as { messageId: string }).messageId);
        return "C:\\cache\\invite.ics";
      }
      return null;
    });

    const state: CalendarInviteCardState = {
      state: "ready",
      event: sampleEvent(),
      blocked_auth_failed: false,
      blocked_junk_folder: false,
    };

    render(
      <I18nProvider locale="zh-CN">
        <MeetingInviteCard
          messageId="m_1"
          inviteState={state}
          now={new Date(2027, 0, 2, 12, 0, 0)}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("季度架构评审会")).toBeTruthy();
    expect(screen.getByText("林薇")).toBeTruthy();
    expect(screen.getByText("等 1 人")).toBeTruthy();

    // Must NEVER render Accept/Tentative/Decline RSVP buttons
    expect(screen.queryByRole("button", { name: /接受|暂定|谢绝|Accept|Decline|Tentative/i })).toBeNull();

    // Expand attendees
    fireEvent.click(screen.getByRole("button", { name: "等 1 人" }));
    expect(screen.getByText(/周洁/)).toBeTruthy();

    // Join meeting -> open_external_url
    fireEvent.click(screen.getByRole("button", { name: "加入会议" }));
    await waitFor(() => expect(openedUrls).toEqual(["https://teams.microsoft.com/l/meetup-join/demo"]));

    // Open in system calendar -> open_calendar_invite_with_system_app
    fireEvent.click(screen.getByRole("button", { name: "在系统日历中打开" }));
    await waitFor(() => expect(openedCalendarMsgs).toEqual(["m_1"]));
  });

  it("hides Join and Open buttons with clear reason when auth fails or message is in Junk", () => {
    const state: CalendarInviteCardState = {
      state: "ready",
      event: sampleEvent({
        join_link: {
          url: "https://conference.example.org/room/1",
          domain: "conference.example.org",
          is_known_provider: false,
        },
      }),
      blocked_auth_failed: true,
      blocked_junk_folder: false,
    };

    render(
      <I18nProvider locale="zh-CN">
        <MeetingInviteCard messageId="m_fail" inviteState={state} />
      </I18nProvider>,
    );

    expect(screen.getByText("季度架构评审会")).toBeTruthy();
    expect(screen.getByText(/发件人认证失败/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "加入会议" })).toBeNull();
    expect(screen.queryByRole("button", { name: "在系统日历中打开" })).toBeNull();
    // Non-known domain must also not be clickable when blocked
    expect(screen.queryByRole("button", { name: /conference\.example\.org/ })).toBeNull();
    expect(screen.getByText("conference.example.org")).toBeTruthy();
  });

  it("renders superseded banner with jump link, cancelled state, reply summary, and plain domain link", () => {
    const jumped: string[] = [];
    const state: CalendarInviteCardState = {
      state: "ready",
      event: sampleEvent({
        method: "cancel",
        status: "cancelled",
        recurrence_id: "utc:1799733600",
        additional_events_count: 2,
        join_link: {
          url: "https://meet.custom.example.org/123",
          domain: "meet.custom.example.org",
          is_known_provider: false,
        },
        superseded_by: {
          message_id: "m_newer",
          kind: "updated",
          subject: "Updated invite",
          date_ts: 1_799_000_000,
        },
      }),
      blocked_auth_failed: false,
      blocked_junk_folder: false,
    };

    render(
      <I18nProvider locale="zh-CN">
        <MeetingInviteCard
          messageId="m_old"
          inviteState={state}
          onSelectMessage={(id) => jumped.push(id)}
        />
      </I18nProvider>,
    );

    expect(screen.getByText("此邀请已有更新")).toBeTruthy();
    expect(screen.getByText("会议已取消")).toBeTruthy();
    expect(screen.getByText("仅取消此场次")).toBeTruthy();
    expect(screen.getByText("另有 2 项日程")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "加入会议" })).toBeNull();
    expect(screen.getByRole("button", { name: "在系统日历中打开" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /meet\.custom\.example\.org/ })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "查看新邮件" }));
    expect(jumped).toEqual(["m_newer"]);

    cleanup();
    // REPLY mode
    const replyState: CalendarInviteCardState = {
      state: "ready",
      event: sampleEvent({
        method: "reply",
        attendees: [
          { name: "陈工", email: "chen@example.org", role: "required", partstat: "declined" },
        ],
        total_attendees: 1,
      }),
      blocked_auth_failed: false,
      blocked_junk_folder: false,
    };
    render(
      <I18nProvider locale="zh-CN">
        <MeetingInviteCard messageId="m_reply" inviteState={replyState} />
      </I18nProvider>,
    );
    expect(screen.getByText("陈工 已谢绝此邀请")).toBeTruthy();
  });

  it("fetches body_only pending calendar invite on demand and supports retry on failure", async () => {
    let attempts = 0;
    mockIPC((cmd) => {
      if (cmd === "fetch_message_calendar_invite") {
        attempts += 1;
        if (attempts === 1) {
          return Promise.reject(new Error("IMAP timeout"));
        }
        return {
          state: "ready",
          event: sampleEvent({ summary: "按需取回的线上会议" }),
          blocked_auth_failed: false,
          blocked_junk_folder: false,
        };
      }
      return null;
    });

    const pendingState: CalendarInviteCardState = {
      state: "pending_fetch",
      part_index: 1,
      filename: "invite.ics",
    };

    render(
      <I18nProvider locale="zh-CN">
        <MeetingInviteCard messageId="m_bo" inviteState={pendingState} />
      </I18nProvider>,
    );

    expect(await screen.findByText("无法加载会议邀请")).toBeTruthy();
    expect(attempts).toBe(1);

    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("按需取回的线上会议")).toBeTruthy();
    expect(attempts).toBe(2);
  });

  it("evaluates recurring isPast accurately across ongoing, UNTIL, COUNT, complex, and RECURRENCE-ID cases", () => {
    const now = new Date(2027, 0, 2, 12, 0, 0); // 2027-01-02 12:00 local
    // Weekly Tuesday meeting started last month: 2026-12-08 14:00-15:00 +08:00 (UTC 06:00-07:00)
    const oldWeeklyStart = {
      wall: "2026-12-08T14:00:00",
      is_date: false,
      is_floating: false,
      is_utc: false,
      tzid: "Asia/Shanghai",
      resolved_iana: "Asia/Shanghai",
      utc_offset_secs: 8 * 3600,
      utc_ts: 1_796_709_600,
      timezone_unrecognized: false,
    };
    const oldWeeklyEnd = {
      wall: "2026-12-08T15:00:00",
      is_date: false,
      is_floating: false,
      is_utc: false,
      tzid: "Asia/Shanghai",
      resolved_iana: "Asia/Shanghai",
      utc_offset_secs: 8 * 3600,
      utc_ts: 1_796_713_200,
      timezone_unrecognized: false,
    };

    // 1. No COUNT / UNTIL -> ongoing, NOT past, prefixed with "首次 " / "Starts "
    const noBound = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: ["TU"],
        by_month_day: [],
        by_month: [],
        is_complex: false,
      },
    });
    const noBoundZh = formatCalendarTimeSummary(noBound, "zh-CN", now);
    expect(noBoundZh.isPast).toBe(false);
    expect(noBoundZh.primary.startsWith("首次 ")).toBe(true);
    const noBoundEn = formatCalendarTimeSummary(noBound, "en-US", now);
    expect(noBoundEn.isPast).toBe(false);
    expect(noBoundEn.primary.startsWith("Starts ")).toBe(true);

    // 2. UNTIL not yet reached (2027-03-31) -> NOT past
    const untilFuture = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: ["TU"],
        by_month_day: [],
        by_month: [],
        until_date: "2027-03-31",
        until_utc_ts: 1_806_537_599,
        is_complex: false,
      },
    });
    expect(formatCalendarTimeSummary(untilFuture, "zh-CN", now).isPast).toBe(false);

    // 3. UNTIL already passed (2026-12-29) -> past
    const untilPast = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: ["TU"],
        by_month_day: [],
        by_month: [],
        until_date: "2026-12-29",
        until_utc_ts: 1_798_588_799,
        is_complex: false,
      },
    });
    expect(formatCalendarTimeSummary(untilPast, "zh-CN", now).isPast).toBe(true);

    // 4. COUNT exhausted (3 Tuesdays: Dec 8, 15, 22 -> ended Dec 22 < Jan 2) -> past
    const countExhausted = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: ["TU"],
        by_month_day: [],
        by_month: [],
        count: 3,
        is_complex: false,
      },
    });
    expect(formatCalendarTimeSummary(countExhausted, "zh-CN", now).isPast).toBe(true);

    // 5. COUNT not exhausted (10 Tuesdays from Dec 8 -> runs to Feb 9, 2027) -> NOT past
    const countOngoing = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: ["TU"],
        by_month_day: [],
        by_month: [],
        count: 10,
        is_complex: false,
      },
    });
    expect(formatCalendarTimeSummary(countOngoing, "zh-CN", now).isPast).toBe(false);

    // 6. Complex rule or uncomputable COUNT -> conservatively NOT past
    const complexRec = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence: {
        freq: "monthly",
        interval: 1,
        by_day: ["2TU"],
        by_month_day: [],
        by_month: [],
        count: 2,
        is_complex: false,
      },
    });
    expect(formatCalendarTimeSummary(complexRec, "zh-CN", now).isPast).toBe(false);

    // 7. Single-occurrence RECURRENCE-ID override -> judged strictly by that occurrence, no "首次" prefix
    const pastOverride = sampleEvent({
      start: oldWeeklyStart,
      end: oldWeeklyEnd,
      recurrence_id: "utc:1796709600",
    });
    const pastOvFmt = formatCalendarTimeSummary(pastOverride, "zh-CN", now);
    expect(pastOvFmt.isPast).toBe(true);
    expect(pastOvFmt.primary.startsWith("首次 ")).toBe(false);

    // 8. UI rendering: ongoing old weekly meeting is NOT muted / NOT "已结束", and separates same-UID overrides from different-UID events
    const ongoingState: CalendarInviteCardState = {
      state: "ready",
      event: {
        ...noBound,
        override_occurrences_count: 2,
        additional_events_count: 1,
      },
      blocked_auth_failed: false,
      blocked_junk_folder: false,
    };
    const { container } = render(
      <I18nProvider locale="zh-CN">
        <MeetingInviteCard messageId="m_ongoing" inviteState={ongoingState} now={now} />
      </I18nProvider>,
    );
    expect(container.querySelector(".rf-meeting-card.is-past")).toBeNull();
    expect(screen.queryByText("已结束")).toBeNull();
    expect(screen.getByText(/^首次 /)).toBeTruthy();
    expect(screen.getByText("含 2 次单独调整")).toBeTruthy();
    expect(screen.getByText("另有 1 项日程")).toBeTruthy();
    expect(screen.getByRole("button", { name: "加入会议" }).className).toContain("rf-btn-primary");
  });

  it("never marks recurring meetings past early across WKST, DST fall-back, and UNTIL duration/TZ boundaries", () => {
    // 1a. WKST=SU, INTERVAL=2, BYDAY=SU,SA, COUNT=2: DTSTART 2026-12-12T10:00Z-11:00Z -> last is Dec 20
    const wkstSuSa = sampleEvent({
      start: {
        wall: "2026-12-12T10:00:00",
        is_date: false,
        is_floating: false,
        is_utc: true,
        utc_offset_secs: 0,
        utc_ts: Date.UTC(2026, 11, 12, 10, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-12-12T11:00:00",
        is_date: false,
        is_floating: false,
        is_utc: true,
        utc_offset_secs: 0,
        utc_ts: Date.UTC(2026, 11, 12, 11, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      recurrence: {
        freq: "weekly",
        interval: 2,
        by_day: ["SU", "SA"],
        by_month_day: [],
        by_month: [],
        count: 2,
        wkst: "SU",
        is_complex: false,
      },
    });
    expect(
      formatCalendarTimeSummary(wkstSuSa, "zh-CN", new Date("2026-12-15T12:00:00Z")).isPast,
    ).toBe(false);

    // 1b. WKST=SU, INTERVAL=2, BYDAY=MO,SU, COUNT=2: DTSTART 2026-12-07T10:00Z-11:00Z -> last is Dec 20
    const wkstMoSu = sampleEvent({
      start: {
        wall: "2026-12-07T10:00:00",
        is_date: false,
        is_floating: false,
        is_utc: true,
        utc_offset_secs: 0,
        utc_ts: Date.UTC(2026, 11, 7, 10, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-12-07T11:00:00",
        is_date: false,
        is_floating: false,
        is_utc: true,
        utc_offset_secs: 0,
        utc_ts: Date.UTC(2026, 11, 7, 11, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      recurrence: {
        freq: "weekly",
        interval: 2,
        by_day: ["MO", "SU"],
        by_month_day: [],
        by_month: [],
        count: 2,
        wkst: "SU",
        is_complex: false,
      },
    });
    expect(
      formatCalendarTimeSummary(wkstMoSu, "zh-CN", new Date("2026-12-15T12:00:00Z")).isPast,
    ).toBe(false);

    // 2a. COUNT across US DST fall-back: America/New_York 2026-10-25 10:00-11:00 (EDT -04:00),
    //     FREQ=WEEKLY;COUNT=2 -> 2nd occurrence is 2026-11-01 10:00-11:00 EST (15:00-16:00Z).
    const nyDst = sampleEvent({
      start: {
        wall: "2026-10-25T10:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "America/New_York",
        resolved_iana: "America/New_York",
        utc_offset_secs: -4 * 3600,
        utc_ts: Date.UTC(2026, 9, 25, 14, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-10-25T11:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "America/New_York",
        resolved_iana: "America/New_York",
        utc_offset_secs: -4 * 3600,
        utc_ts: Date.UTC(2026, 9, 25, 15, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: [],
        by_month_day: [],
        by_month: [],
        count: 2,
        is_complex: false,
      },
    });
    expect(
      formatCalendarTimeSummary(nyDst, "en-US", new Date("2026-11-01T15:30:00Z")).isPast,
    ).toBe(false);
    // Long-ended COUNT is still marked past
    expect(
      formatCalendarTimeSummary(nyDst, "en-US", new Date("2026-11-10T12:00:00Z")).isPast,
    ).toBe(true);

    // 2b. COUNT across EU DST fall-back: Europe/Berlin 2026-10-18 10:00-11:00 (CEST +02:00),
    //     FREQ=WEEKLY;COUNT=2 -> 2nd occurrence is 2026-10-25 10:00-11:00 CET (09:00-10:00Z).
    const berlinDst = sampleEvent({
      start: {
        wall: "2026-10-18T10:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "Europe/Berlin",
        resolved_iana: "Europe/Berlin",
        utc_offset_secs: 2 * 3600,
        utc_ts: Date.UTC(2026, 9, 18, 8, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-10-18T11:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "Europe/Berlin",
        resolved_iana: "Europe/Berlin",
        utc_offset_secs: 2 * 3600,
        utc_ts: Date.UTC(2026, 9, 18, 9, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      recurrence: {
        freq: "weekly",
        interval: 1,
        by_day: [],
        by_month_day: [],
        by_month: [],
        count: 2,
        is_complex: false,
      },
    });
    expect(
      formatCalendarTimeSummary(berlinDst, "en-US", new Date("2026-10-25T09:30:00Z")).isPast,
    ).toBe(false);
    // Long-ended COUNT is still marked past
    expect(
      formatCalendarTimeSummary(berlinDst, "en-US", new Date("2026-11-05T12:00:00Z")).isPast,
    ).toBe(true);

    // 3a. Floating cross-midnight 2026-12-30 22:00 - 2026-12-31 02:00, FREQ=DAILY;UNTIL=20270101T220000
    //     At local 2027-01-02 01:00 (still in progress until 02:00) -> NOT past in any host timezone.
    const floatingUntil = sampleEvent({
      start: {
        wall: "2026-12-30T22:00:00",
        is_date: false,
        is_floating: true,
        is_utc: false,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-12-31T02:00:00",
        is_date: false,
        is_floating: true,
        is_utc: false,
        timezone_unrecognized: false,
      },
      recurrence: {
        freq: "daily",
        interval: 1,
        by_day: [],
        by_month_day: [],
        by_month: [],
        until_date: "2027-01-01",
        is_complex: false,
      },
    });
    expect(
      formatCalendarTimeSummary(floatingUntil, "zh-CN", new Date(2027, 0, 2, 1, 0, 0)).isPast,
    ).toBe(false);
    // Long-ended floating UNTIL is still marked past
    expect(
      formatCalendarTimeSummary(floatingUntil, "zh-CN", new Date("2027-01-10T12:00:00Z")).isPast,
    ).toBe(true);

    // 3b. America/Los_Angeles 2026-12-29 22:00-23:00 (PST -08:00), FREQ=DAILY;UNTIL=20270101
    //     At UTC+3 local 2027-01-02 01:00 (2027-01-01T22:00:00Z) -> NOT past.
    const laUntil = sampleEvent({
      start: {
        wall: "2026-12-29T22:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "America/Los_Angeles",
        resolved_iana: "America/Los_Angeles",
        utc_offset_secs: -8 * 3600,
        utc_ts: Date.UTC(2026, 11, 30, 6, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      end: {
        wall: "2026-12-29T23:00:00",
        is_date: false,
        is_floating: false,
        is_utc: false,
        tzid: "America/Los_Angeles",
        resolved_iana: "America/Los_Angeles",
        utc_offset_secs: -8 * 3600,
        utc_ts: Date.UTC(2026, 11, 30, 7, 0, 0) / 1000,
        timezone_unrecognized: false,
      },
      recurrence: {
        freq: "daily",
        interval: 1,
        by_day: [],
        by_month_day: [],
        by_month: [],
        until_date: "2027-01-01",
        is_complex: false,
      },
    });
    expect(
      formatCalendarTimeSummary(laUntil, "zh-CN", new Date("2027-01-01T22:00:00Z")).isPast,
    ).toBe(false);
    // Long-ended date-only UNTIL is still marked past
    expect(
      formatCalendarTimeSummary(laUntil, "zh-CN", new Date("2027-01-10T12:00:00Z")).isPast,
    ).toBe(true);
  });
});

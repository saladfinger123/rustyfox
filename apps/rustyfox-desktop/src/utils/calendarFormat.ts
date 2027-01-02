import type {
  CalendarDateTimeValue,
  CalendarEvent,
  CalendarPerson,
  CalendarRecurrence,
  ResolvedLanguage as Lang,
} from "../types";

const ZH_WEEKDAYS = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"] as const;
const EN_WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;
const EN_MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
] as const;

const BYDAY_ZH: Record<string, string> = {
  MO: "周一",
  TU: "周二",
  WE: "周三",
  TH: "周四",
  FR: "周五",
  SA: "周六",
  SU: "周日",
};

const BYDAY_EN: Record<string, string> = {
  MO: "Mon",
  TU: "Tue",
  WE: "Wed",
  TH: "Thu",
  FR: "Fri",
  SA: "Sat",
  SU: "Sun",
};

interface WallParts {
  year: number;
  month: number; // 1..=12
  day: number; // 1..=31
  hour: number;
  minute: number;
  weekday: number; // 0=Sun..6=Sat
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

function parseWallDate(wall: string): WallParts | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2})(?::\d{2})?)?$/.exec(wall.trim());
  if (!m) return null;
  const year = Number(m[1]);
  const month = Number(m[2]);
  const day = Number(m[3]);
  const hour = m[4] !== undefined ? Number(m[4]) : 0;
  const minute = m[5] !== undefined ? Number(m[5]) : 0;
  // Compute weekday deterministically from Y-M-D using UTC calendar date.
  const weekday = new Date(Date.UTC(year, month - 1, day)).getUTCDay();
  return { year, month, day, hour, minute, weekday };
}

function localPartsFromUtcTs(utcTs: number): WallParts {
  const d = new Date(utcTs * 1000);
  return {
    year: d.getFullYear(),
    month: d.getMonth() + 1,
    day: d.getDate(),
    hour: d.getHours(),
    minute: d.getMinutes(),
    weekday: d.getDay(),
  };
}

function sameCalendarDay(a: WallParts, b: WallParts): boolean {
  return a.year === b.year && a.month === b.month && a.day === b.day;
}

function formatDateHeading(p: WallParts, lang: Lang, refYear: number): string {
  if (lang === "zh-CN") {
    const wd = ZH_WEEKDAYS[p.weekday];
    return p.year === refYear
      ? `${p.month}月${p.day}日 ${wd}`
      : `${p.year}年${p.month}月${p.day}日 ${wd}`;
  }
  const wd = EN_WEEKDAYS[p.weekday];
  const mon = EN_MONTHS[p.month - 1];
  return p.year === refYear
    ? `${wd}, ${mon} ${p.day}`
    : `${wd}, ${mon} ${p.day}, ${p.year}`;
}

function formatShortDateOnly(p: WallParts, lang: Lang, refYear: number): string {
  if (lang === "zh-CN") {
    return p.year === refYear ? `${p.month}月${p.day}日` : `${p.year}年${p.month}月${p.day}日`;
  }
  const mon = EN_MONTHS[p.month - 1];
  return p.year === refYear ? `${mon} ${p.day}` : `${mon} ${p.day}, ${p.year}`;
}

function formatTimeHM(p: WallParts): string {
  return `${pad2(p.hour)}:${pad2(p.minute)}`;
}

function formatTimedRange(
  start: WallParts,
  end: WallParts | null,
  lang: Lang,
  refYear: number,
): string {
  const startDate = formatDateHeading(start, lang, refYear);
  const startTime = formatTimeHM(start);
  if (!end) {
    return lang === "zh-CN" ? `${startDate} ${startTime}` : `${startDate} · ${startTime}`;
  }
  const endTime = formatTimeHM(end);
  if (sameCalendarDay(start, end)) {
    return lang === "zh-CN"
      ? `${startDate} ${startTime}–${endTime}`
      : `${startDate} · ${startTime}–${endTime}`;
  }
  const endDate = formatDateHeading(end, lang, refYear);
  return `${startDate} ${startTime} – ${endDate} ${endTime}`;
}

export function formatUtcOffsetLabel(offsetSecs: number): string {
  const sign = offsetSecs >= 0 ? "+" : "-";
  const abs = Math.abs(offsetSecs);
  const hh = Math.floor(abs / 3600);
  const mm = Math.floor((abs % 3600) / 60);
  return `UTC${sign}${pad2(hh)}:${pad2(mm)}`;
}

function formatLocalYmd(now: Date): string {
  return `${now.getFullYear()}-${pad2(now.getMonth() + 1)}-${pad2(now.getDate())}`;
}

function formatLocalIso(now: Date): string {
  return `${formatLocalYmd(now)}T${pad2(now.getHours())}:${pad2(now.getMinutes())}:${pad2(now.getSeconds())}`;
}

function tzDisplayLabel(dt: CalendarDateTimeValue): string {
  if (dt.is_utc) return "UTC";
  const name = dt.resolved_iana || dt.tzid;
  if (name && dt.utc_offset_secs !== null && dt.utc_offset_secs !== undefined) {
    const off = formatUtcOffsetLabel(dt.utc_offset_secs);
    return name === "UTC" || name === "Etc/UTC" ? "UTC" : `${name} (${off})`;
  }
  if (name) return name;
  if (dt.utc_offset_secs !== null && dt.utc_offset_secs !== undefined) {
    return formatUtcOffsetLabel(dt.utc_offset_secs);
  }
  return "UTC";
}

export interface FormattedCalendarTime {
  primary: string;
  organizerNote: string | null;
  timezoneUnrecognized: boolean;
  unrecognizedTzid: string | null;
  isPast: boolean;
}

const BYDAY_TO_JS_DOW: Record<string, number> = {
  SU: 0,
  MO: 1,
  TU: 2,
  WE: 3,
  TH: 4,
  FR: 5,
  SA: 6,
};

function utcDayNumber(y: number, m: number, d: number): number {
  return Math.floor(Date.UTC(y, m - 1, d) / 86_400_000);
}

function fromUtcDayNumber(dayNum: number): { year: number; month: number; day: number; weekday: number } {
  const dt = new Date(dayNum * 86_400_000);
  return {
    year: dt.getUTCFullYear(),
    month: dt.getUTCMonth() + 1,
    day: dt.getUTCDate(),
    weekday: dt.getUTCDay(),
  };
}

// Conservative 48-hour safety margin on recurring-series end times so timezone offsets
// (UTC-12..UTC+14) and DST fall-back transitions never cause a recurring meeting to be
// marked past prematurely.
const RECURRING_PAST_SAFETY_SECS = 48 * 3600;

/**
 * Compute the exact calendar date of the N-th (`COUNT`) occurrence when the RRULE can be
 * evaluated reliably without guesswork. Returns `null` for complex/unbounded rules so callers
 * conservatively avoid marking active recurring meetings as past.
 */
function computeLastCountStartDayNum(
  start: WallParts,
  rec: CalendarRecurrence,
): number | null {
  const count = rec.count;
  if (count === null || count === undefined || count < 1) return null;
  const startDay = utcDayNumber(start.year, start.month, start.day);
  if (count === 1) return startDay;

  const interval = Math.max(1, rec.interval || 1);
  const byDay = rec.by_day ?? [];
  const byMonthDay = rec.by_month_day ?? [];
  const byMonth = rec.by_month ?? [];

  if (byMonth.length > 0) return null;

  switch (rec.freq) {
    case "daily": {
      if (byDay.length > 0 || byMonthDay.length > 0 || count > 10_000) return null;
      return startDay + (count - 1) * interval;
    }
    case "weekly": {
      if (byMonthDay.length > 0 || count > 2_000) return null;
      if (byDay.length === 0) {
        return startDay + (count - 1) * interval * 7;
      }
      // Non-Monday WKST changes week grouping whenever INTERVAL > 1; conservatively do not mark past.
      const wkst = rec.wkst ? rec.wkst.toUpperCase() : "MO";
      if (wkst !== "MO" && interval > 1) {
        return null;
      }
      // Only plain weekday tokens (MO..SU) without ordinal prefixes are valid for WEEKLY.
      const allowedDows = new Set<number>();
      for (const tok of byDay) {
        const dow = BYDAY_TO_JS_DOW[tok.toUpperCase()];
        if (dow === undefined) return null;
        allowedDows.add(dow);
      }
      if (allowedDows.size === 0) return null;

      // RFC 5545 defaults WKST to Monday: anchor week 0 at the Monday of DTSTART's week.
      const startDow = fromUtcDayNumber(startDay).weekday; // 0=Sun..6=Sat
      const mondayOffset = (startDow + 6) % 7;
      const startWeekMonday = startDay - mondayOffset;

      let seen = 1; // DTSTART is always occurrence #1
      let cursor = startDay;
      const maxSteps = count * interval * 7 + 14;
      for (let step = 0; step < maxSteps && seen < count; step += 1) {
        cursor += 1;
        const weekIdx = Math.floor((cursor - startWeekMonday) / 7);
        if (weekIdx % interval !== 0) continue;
        const dow = fromUtcDayNumber(cursor).weekday;
        if (allowedDows.has(dow)) {
          seen += 1;
        }
      }
      return seen === count ? cursor : null;
    }
    case "monthly": {
      if (byDay.length > 0 || byMonthDay.length > 1 || count > 500) return null;
      const targetDay = byMonthDay.length === 1 ? byMonthDay[0] : start.day;
      // Days 29-31 skip shorter months in RFC 5545; only compute directly for 1..=28.
      if (targetDay < 1 || targetDay > 28) return null;
      const totalMonths = start.year * 12 + (start.month - 1) + (count - 1) * interval;
      const year = Math.floor(totalMonths / 12);
      const month = (totalMonths % 12) + 1;
      return utcDayNumber(year, month, targetDay);
    }
    case "yearly": {
      if (byDay.length > 0 || byMonthDay.length > 0 || count > 200) return null;
      if (start.month === 2 && start.day === 29) return null;
      return utcDayNumber(start.year + (count - 1) * interval, start.month, start.day);
    }
    default:
      return null;
  }
}

function evaluateIsPast(
  event: CalendarEvent,
  firstIsPast: boolean,
  now: Date,
): boolean {
  // Single-occurrence override (`RECURRENCE-ID`) is judged strictly by that occurrence itself.
  if (event.recurrence_id) {
    return firstIsPast;
  }
  const rec = event.recurrence;
  if (!rec) {
    return firstIsPast;
  }
  // Complex or unrecognized recurrence rules are never marked past.
  if (rec.is_complex || rec.freq === "other") {
    return false;
  }

  const nowSec = Math.floor(now.getTime() / 1000);
  const start = event.start;
  const end = event.end ?? null;

  // Duration of one occurrence (in seconds for timed, or extra days for multi-day all-day).
  const startWall = parseWallDate(start.wall);
  let durationSecs = 0;
  let allDayExtraDays = 0;
  if (start.is_date) {
    const inclEnd = parseWallDate(event.all_day_inclusive_end_date ?? start.wall);
    if (startWall && inclEnd) {
      allDayExtraDays = Math.max(
        0,
        utcDayNumber(inclEnd.year, inclEnd.month, inclEnd.day) -
          utcDayNumber(startWall.year, startWall.month, startWall.day),
      );
    }
  } else if (
    start.utc_ts !== null &&
    start.utc_ts !== undefined &&
    end?.utc_ts !== null &&
    end?.utc_ts !== undefined
  ) {
    durationSecs = Math.max(0, end.utc_ts - start.utc_ts);
  } else if (startWall && end) {
    const endWall = parseWallDate(end.wall);
    if (endWall) {
      const sMs = Date.UTC(
        startWall.year,
        startWall.month - 1,
        startWall.day,
        startWall.hour,
        startWall.minute,
      );
      const eMs = Date.UTC(
        endWall.year,
        endWall.month - 1,
        endWall.day,
        endWall.hour,
        endWall.minute,
      );
      durationSecs = Math.max(0, Math.floor((eMs - sMs) / 1000));
    }
  }

  // 1. UNTIL present: past only after UNTIL + single-event duration + 48h TZ/DST safety margin.
  if (rec.until_utc_ts !== null && rec.until_utc_ts !== undefined) {
    return rec.until_utc_ts + durationSecs + RECURRING_PAST_SAFETY_SECS < nowSec;
  }
  if (rec.until_date) {
    const untilParts = parseWallDate(rec.until_date);
    if (!untilParts) return false;
    // Date-only or floating UNTIL can apply in any timezone (up to UTC-12) and run for the full
    // single-occurrence duration; add end-of-day UTC + duration + 48h safety margin.
    const untilDayEndUtcSec =
      (utcDayNumber(untilParts.year, untilParts.month, untilParts.day) + 1 + allDayExtraDays) *
      86_400;
    return untilDayEndUtcSec + durationSecs + RECURRING_PAST_SAFETY_SECS < nowSec;
  }

  // 2. COUNT present: only mark past when the final occurrence can be computed reliably
  //    and has cleared the 48h TZ/DST safety margin.
  if (rec.count !== null && rec.count !== undefined && rec.count >= 1) {
    if (!startWall) return false;
    const lastStartDay = computeLastCountStartDayNum(startWall, rec);
    if (lastStartDay === null) return false;

    if (start.is_date) {
      const lastEndUtcSec =
        (lastStartDay + allDayExtraDays + 1) * 86_400 + RECURRING_PAST_SAFETY_SECS;
      return lastEndUtcSec < nowSec;
    }

    const startDay = utcDayNumber(startWall.year, startWall.month, startWall.day);
    const elapsedDays = lastStartDay - startDay;

    if (start.utc_ts !== null && start.utc_ts !== undefined) {
      return (
        start.utc_ts + elapsedDays * 86_400 + durationSecs + RECURRING_PAST_SAFETY_SECS < nowSec
      );
    }

    // Floating time: compare last occurrence end wall time (+ 48h margin) against local now.
    const lastEndMs =
      Date.UTC(
        startWall.year,
        startWall.month - 1,
        startWall.day,
        startWall.hour,
        startWall.minute,
      ) +
      elapsedDays * 86_400_000 +
      (durationSecs + RECURRING_PAST_SAFETY_SECS) * 1000;
    const ld = new Date(lastEndMs);
    const lastEndIso = `${ld.getUTCFullYear()}-${pad2(ld.getUTCMonth() + 1)}-${pad2(ld.getUTCDate())}T${pad2(ld.getUTCHours())}:${pad2(ld.getUTCMinutes())}:${pad2(ld.getUTCSeconds())}`;
    return lastEndIso < formatLocalIso(now);
  }

  // 3. No UNTIL and no COUNT -> infinite ongoing series, never past.
  return false;
}

function prefixRecurringStart(primary: string, event: CalendarEvent, lang: Lang): string {
  if (!event.recurrence || event.recurrence_id) return primary;
  return lang === "zh-CN" ? `首次 ${primary}` : `Starts ${primary}`;
}

export function formatCalendarTimeSummary(
  event: CalendarEvent,
  lang: Lang,
  now: Date = new Date(),
): FormattedCalendarTime {
  const refYear = now.getFullYear();
  const start = event.start;
  const end = event.end ?? null;

  // 1. All-day events (VALUE=DATE)
  if (start.is_date) {
    const sp = parseWallDate(start.wall);
    const inclEndWall = event.all_day_inclusive_end_date ?? start.wall;
    const ep = parseWallDate(inclEndWall);
    const allDayLabel = lang === "zh-CN" ? "全天" : "All day";
    let primary: string;
    if (sp && ep && !sameCalendarDay(sp, ep)) {
      primary = `${formatDateHeading(sp, lang, refYear)} – ${formatDateHeading(ep, lang, refYear)} · ${allDayLabel}`;
    } else if (sp) {
      primary = `${formatDateHeading(sp, lang, refYear)} · ${allDayLabel}`;
    } else {
      primary = `${start.wall} · ${allDayLabel}`;
    }
    const firstIsPast = inclEndWall < formatLocalYmd(now);
    return {
      primary: prefixRecurringStart(primary, event, lang),
      organizerNote: null,
      timezoneUnrecognized: false,
      unrecognizedTzid: null,
      isPast: evaluateIsPast(event, firstIsPast, now),
    };
  }

  // 2. Unrecognized TZID: never guess — display original wall-clock verbatim + warning flag.
  if (start.timezone_unrecognized) {
    const sp = parseWallDate(start.wall);
    const ep = end ? parseWallDate(end.wall) : null;
    const primary = sp ? formatTimedRange(sp, ep, lang, refYear) : start.wall;
    return {
      primary: prefixRecurringStart(primary, event, lang),
      organizerNote: null,
      timezoneUnrecognized: true,
      unrecognizedTzid: start.tzid ?? null,
      isPast: false,
    };
  }

  // 3. Timed event with resolved UTC timestamp -> convert to local machine timezone.
  if (start.utc_ts !== null && start.utc_ts !== undefined) {
    const localStart = localPartsFromUtcTs(start.utc_ts);
    const localEnd =
      end && end.utc_ts !== null && end.utc_ts !== undefined
        ? localPartsFromUtcTs(end.utc_ts)
        : null;
    const primary = formatTimedRange(localStart, localEnd, lang, refYear);

    // Compare organizer timezone offset at event start against local machine offset at event start.
    let organizerNote: string | null = null;
    if (start.utc_offset_secs !== null && start.utc_offset_secs !== undefined) {
      const localOffsetSecs = -new Date(start.utc_ts * 1000).getTimezoneOffset() * 60;
      if (localOffsetSecs !== start.utc_offset_secs) {
        const origStart = parseWallDate(start.wall);
        const origEnd = end ? parseWallDate(end.wall) : null;
        if (origStart) {
          const origStr = formatTimedRange(origStart, origEnd, lang, refYear);
          const tzLabel = tzDisplayLabel(start);
          organizerNote =
            lang === "zh-CN"
              ? `原时区：${origStr} · ${tzLabel}`
              : `Original time: ${origStr} · ${tzLabel}`;
        }
      }
    }

    const endCheckTs = end?.utc_ts ?? start.utc_ts;
    const firstIsPast = endCheckTs < Math.floor(now.getTime() / 1000);
    return {
      primary: prefixRecurringStart(primary, event, lang),
      organizerNote,
      timezoneUnrecognized: false,
      unrecognizedTzid: null,
      isPast: evaluateIsPast(event, firstIsPast, now),
    };
  }

  // 4. Floating local time (no Z, no TZID).
  const sp = parseWallDate(start.wall);
  const ep = end ? parseWallDate(end.wall) : null;
  const primary = sp ? formatTimedRange(sp, ep, lang, refYear) : start.wall;
  const firstIsPast = (end?.wall ?? start.wall) < formatLocalIso(now);
  return {
    primary: prefixRecurringStart(primary, event, lang),
    organizerNote: null,
    timezoneUnrecognized: false,
    unrecognizedTzid: null,
    isPast: evaluateIsPast(event, firstIsPast, now),
  };
}

function formatByDayOrdinal(tok: string, lang: Lang): string | null {
  const m = /^([+-]?\d)?(MO|TU|WE|TH|FR|SA|SU)$/.exec(tok.toUpperCase());
  if (!m) return null;
  const ord = m[1] ? Number(m[1]) : 0;
  const wd = m[2];
  const dayName = lang === "zh-CN" ? BYDAY_ZH[wd] : BYDAY_EN[wd];
  if (!ord) return dayName;
  if (lang === "zh-CN") {
    if (ord === -1) return `最后一个${dayName}`;
    if (ord > 0) return `第 ${ord} 个${dayName}`;
    return `倒数第 ${Math.abs(ord)} 个${dayName}`;
  }
  if (ord === -1) return `the last ${dayName}`;
  const suffixes = ["th", "st", "nd", "rd"];
  const abs = Math.abs(ord);
  const suf = abs <= 3 ? suffixes[abs] : "th";
  return ord > 0 ? `the ${ord}${suf} ${dayName}` : `${abs}${suf} to last ${dayName}`;
}

export function formatRecurrenceSummary(rec: CalendarRecurrence, lang: Lang): string {
  const fallback = lang === "zh-CN" ? "重复会议" : "Recurring event";
  if (rec.is_complex || rec.freq === "other") {
    return fallback;
  }

  const interval = Math.max(1, rec.interval || 1);
  let base = "";

  switch (rec.freq) {
    case "daily":
      base =
        lang === "zh-CN"
          ? interval === 1
            ? "每天"
            : `每 ${interval} 天`
          : interval === 1
            ? "Daily"
            : `Every ${interval} days`;
      break;
    case "weekly": {
      const days = rec.by_day
        .map((d) => (lang === "zh-CN" ? BYDAY_ZH[d] : BYDAY_EN[d]))
        .filter(Boolean);
      if (days.length > 0 && days.length === rec.by_day.length) {
        if (lang === "zh-CN") {
          const shortDays = days.map((d) => d.replace(/^周/, ""));
          base =
            interval === 1
              ? `每周${shortDays.join("、")}`
              : `每 ${interval} 周 · 周${shortDays.join("、")}`;
        } else {
          base =
            interval === 1
              ? `Weekly on ${days.join(", ")}`
              : `Every ${interval} weeks on ${days.join(", ")}`;
        }
      } else if (rec.by_day.length > 0) {
        return fallback;
      } else {
        base =
          lang === "zh-CN"
            ? interval === 1
              ? "每周"
              : `每 ${interval} 周`
            : interval === 1
              ? "Weekly"
              : `Every ${interval} weeks`;
      }
      break;
    }
    case "monthly": {
      let detail = "";
      if (rec.by_month_day.length === 1) {
        const d = rec.by_month_day[0];
        if (d === -1) {
          detail = lang === "zh-CN" ? "最后一天" : "on the last day";
        } else if (d > 0) {
          detail = lang === "zh-CN" ? `${d}日` : `on day ${d}`;
        } else {
          return fallback;
        }
      } else if (rec.by_day.length === 1) {
        const formatted = formatByDayOrdinal(rec.by_day[0], lang);
        if (!formatted) return fallback;
        detail = lang === "zh-CN" ? formatted : `on ${formatted}`;
      }
      if (lang === "zh-CN") {
        const head = interval === 1 ? "每月" : `每 ${interval} 个月`;
        base = detail ? `${head}${detail}` : head;
      } else {
        const head = interval === 1 ? "Monthly" : `Every ${interval} months`;
        base = detail ? `${head} ${detail}` : head;
      }
      break;
    }
    case "yearly":
      base =
        lang === "zh-CN"
          ? interval === 1
            ? "每年"
            : `每 ${interval} 年`
          : interval === 1
            ? "Yearly"
            : `Every ${interval} years`;
      break;
    default:
      return fallback;
  }

  let limit = "";
  if (rec.count && rec.count > 0) {
    limit =
      lang === "zh-CN"
        ? `，共 ${rec.count} 次`
        : `, ${rec.count} ${rec.count === 1 ? "time" : "times"}`;
  } else if (rec.until_date) {
    const up = parseWallDate(rec.until_date);
    if (up) {
      const refYear = new Date().getFullYear();
      const dStr = formatShortDateOnly(up, lang, refYear);
      limit = lang === "zh-CN" ? `，截至 ${dStr}` : `, until ${dStr}`;
    }
  }
  return `${base}${limit}`;
}

export function formatPersonDisplay(person: CalendarPerson): string {
  if (person.name && person.name.trim()) return person.name.trim();
  if (person.email && person.email.trim()) return person.email.trim();
  return "";
}

export function formatPersonTooltip(person: CalendarPerson): string {
  if (person.name && person.email) return `${person.name} <${person.email}>`;
  return person.name || person.email || "";
}

export function formatReplySummary(
  event: CalendarEvent,
  senderFallback: string,
  lang: Lang,
): { actor: string; statusText: string; partstat: string } {
  const responder =
    event.attendees.find(
      (a) => a.partstat && a.partstat !== "needs_action" && a.partstat !== "unknown",
    ) ?? event.attendees[0];
  const actor =
    (responder ? formatPersonDisplay(responder) : "") ||
    senderFallback ||
    (lang === "zh-CN" ? "参会人" : "Attendee");
  const ps = responder?.partstat ?? "unknown";
  let statusText: string;
  if (lang === "zh-CN") {
    switch (ps) {
      case "accepted":
        statusText = `${actor} 已接受此邀请`;
        break;
      case "declined":
        statusText = `${actor} 已谢绝此邀请`;
        break;
      case "tentative":
        statusText = `${actor} 暂定参加此邀请`;
        break;
      default:
        statusText = `${actor} 已回复此邀请`;
        break;
    }
  } else {
    switch (ps) {
      case "accepted":
        statusText = `${actor} accepted this invitation`;
        break;
      case "declined":
        statusText = `${actor} declined this invitation`;
        break;
      case "tentative":
        statusText = `${actor} tentatively accepted`;
        break;
      default:
        statusText = `${actor} replied to this invitation`;
        break;
    }
  }
  return { actor, statusText, partstat: ps };
}

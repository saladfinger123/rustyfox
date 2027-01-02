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
    const isPast = inclEndWall < formatLocalYmd(now);
    return {
      primary,
      organizerNote: null,
      timezoneUnrecognized: false,
      unrecognizedTzid: null,
      isPast,
    };
  }

  // 2. Unrecognized TZID: never guess — display original wall-clock verbatim + warning flag.
  if (start.timezone_unrecognized) {
    const sp = parseWallDate(start.wall);
    const ep = end ? parseWallDate(end.wall) : null;
    const primary = sp ? formatTimedRange(sp, ep, lang, refYear) : start.wall;
    return {
      primary,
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
    const isPast = endCheckTs < Math.floor(now.getTime() / 1000);
    return {
      primary,
      organizerNote,
      timezoneUnrecognized: false,
      unrecognizedTzid: null,
      isPast,
    };
  }

  // 4. Floating local time (no Z, no TZID).
  const sp = parseWallDate(start.wall);
  const ep = end ? parseWallDate(end.wall) : null;
  const primary = sp ? formatTimedRange(sp, ep, lang, refYear) : start.wall;
  const isPast = (end?.wall ?? start.wall) < formatLocalIso(now);
  return {
    primary,
    organizerNote: null,
    timezoneUnrecognized: false,
    unrecognizedTzid: null,
    isPast,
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

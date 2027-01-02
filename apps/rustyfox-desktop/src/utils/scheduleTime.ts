import type { ResolvedLanguage } from "../types";

export interface SchedulePreset {
  id: "today_later" | "tomorrow_morning" | "next_monday_morning";
  labelKey: "schedule.presetTodayLater" | "schedule.presetTomorrowMorning" | "schedule.presetNextMonday";
  timestampSec: number;
  detailLabel: string;
}

export interface FollowupPreset {
  id: "3d" | "7d";
  delaySecs: number;
  labelKey: "followup.preset3d" | "followup.preset7d";
}

export const FOLLOWUP_PRESETS: FollowupPreset[] = [
  { id: "3d", delaySecs: 3 * 86400, labelKey: "followup.preset3d" },
  { id: "7d", delaySecs: 7 * 86400, labelKey: "followup.preset7d" },
];

export function formatLocalDateTimeWithWeekday(tsSec: number, lang: ResolvedLanguage): string {
  if (!Number.isFinite(tsSec) || tsSec <= 0) return "";
  const d = new Date(tsSec * 1000);
  if (lang === "zh-CN") {
    const weekdays = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    const m = d.getMonth() + 1;
    const day = d.getDate();
    const wd = weekdays[d.getDay()];
    const hh = String(d.getHours()).padStart(2, "0");
    const mm = String(d.getMinutes()).padStart(2, "0");
    const nowYear = new Date().getFullYear();
    const yearPrefix = d.getFullYear() !== nowYear ? `${d.getFullYear()}年` : "";
    return `${yearPrefix}${m}月${day}日 ${wd} ${hh}:${mm}`;
  }
  return d.toLocaleString("en-US", {
    weekday: "short",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function formatLocalTimezoneOffset(date: Date = new Date()): string {
  const offsetMins = -date.getTimezoneOffset();
  const sign = offsetMins >= 0 ? "+" : "-";
  const abs = Math.abs(offsetMins);
  const hh = String(Math.floor(abs / 60)).padStart(2, "0");
  const mm = String(abs % 60).padStart(2, "0");
  return `UTC${sign}${hh}:${mm}`;
}

export function toLocalDateInputValue(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function toLocalTimeInputValue(date: Date): string {
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  return `${hh}:${mm}`;
}

export function parseLocalDateTimeInput(dateStr: string, timeStr: string): number | null {
  const dm = /^(\d{4})-(\d{2})-(\d{2})$/.exec(dateStr.trim());
  const tm = /^(\d{2}):(\d{2})$/.exec(timeStr.trim());
  if (!dm || !tm) return null;
  const year = Number(dm[1]);
  const month = Number(dm[2]);
  const day = Number(dm[3]);
  const hour = Number(tm[1]);
  const minute = Number(tm[2]);
  if (month < 1 || month > 12 || day < 1 || day > 31 || hour > 23 || minute > 59) {
    return null;
  }
  const d = new Date(year, month - 1, day, hour, minute, 0, 0);
  if (
    Number.isNaN(d.getTime()) ||
    d.getFullYear() !== year ||
    d.getMonth() !== month - 1 ||
    d.getDate() !== day
  ) {
    return null;
  }
  return Math.floor(d.getTime() / 1000);
}

/**
 * Compute localized smart presets for Scheduled Send relative to `now`.
 * - "Today later": 18:00 if before 16:00, or next round hour + 2h (up to 21:00); omitted once past 19:00 so no past time appears.
 * - "Tomorrow morning": tomorrow at 09:00 local time.
 * - "Next Monday morning": next Monday at 09:00 local time (rolls +7 days if tomorrow is already Monday to avoid duplicating "Tomorrow morning").
 */
export function buildScheduledSendPresets(now: Date, lang: ResolvedLanguage): SchedulePreset[] {
  const presets: SchedulePreset[] = [];
  const nowSec = Math.floor(now.getTime() / 1000);

  // 1. Today later (only when at least 1 hour before 21:00 and strictly in future)
  const curHour = now.getHours();
  let todayTargetHour: number | null = null;
  if (curHour < 16) {
    todayTargetHour = 18;
  } else if (curHour < 19) {
    todayTargetHour = Math.min(21, curHour + 2);
  }
  if (todayTargetHour !== null) {
    const todayLater = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate(),
      todayTargetHour,
      0,
      0,
      0,
    );
    const ts = Math.floor(todayLater.getTime() / 1000);
    if (ts > nowSec + 60) {
      presets.push({
        id: "today_later",
        labelKey: "schedule.presetTodayLater",
        timestampSec: ts,
        detailLabel: formatLocalDateTimeWithWeekday(ts, lang),
      });
    }
  }

  // 2. Tomorrow morning 09:00
  const tomorrow = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 9, 0, 0, 0);
  const tomorrowTs = Math.floor(tomorrow.getTime() / 1000);
  presets.push({
    id: "tomorrow_morning",
    labelKey: "schedule.presetTomorrowMorning",
    timestampSec: tomorrowTs,
    detailLabel: formatLocalDateTimeWithWeekday(tomorrowTs, lang),
  });

  // 3. Next Monday morning 09:00 (always distinct from Tomorrow morning)
  const dow = now.getDay(); // 0=Sun, 1=Mon...
  let daysToMon = (1 - dow + 7) % 7;
  if (daysToMon === 0 || daysToMon === 1) {
    daysToMon += 7;
  }
  const nextMon = new Date(now.getFullYear(), now.getMonth(), now.getDate() + daysToMon, 9, 0, 0, 0);
  const nextMonTs = Math.floor(nextMon.getTime() / 1000);
  presets.push({
    id: "next_monday_morning",
    labelKey: "schedule.presetNextMonday",
    timestampSec: nextMonTs,
    detailLabel: formatLocalDateTimeWithWeekday(nextMonTs, lang),
  });

  return presets;
}

export function formatRecipientListPreview(raw: string): string {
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
    // plain comma-separated fallback
  }
  return trimmed;
}

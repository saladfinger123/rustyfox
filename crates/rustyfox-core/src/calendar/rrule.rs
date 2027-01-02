use chrono::{NaiveDate, NaiveDateTime};

use super::{CalendarRecurrence, CalendarRecurrenceFreq};

/// Parse an RFC 5545 `RRULE` value into a structured `CalendarRecurrence`.
/// Never panics; marks `is_complex = true` when encountering unsupported or unrecognized clauses
/// so the UI gracefully falls back to a generic "重复会议" / "Recurring event" label.
pub(crate) fn parse_rrule(raw: &str) -> Option<CalendarRecurrence> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut freq: Option<CalendarRecurrenceFreq> = None;
    let mut interval: u32 = 1;
    let mut by_day: Vec<String> = Vec::new();
    let mut by_month_day: Vec<i32> = Vec::new();
    let mut by_month: Vec<u32> = Vec::new();
    let mut count: Option<u32> = None;
    let mut until_date: Option<String> = None;
    let mut until_utc_ts: Option<i64> = None;
    let mut wkst: Option<String> = None;
    let mut is_complex = false;

    for part in trimmed.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((k, v)) = part.split_once('=') else {
            is_complex = true;
            continue;
        };
        let key = k.trim().to_ascii_uppercase();
        let val = v.trim();
        if val.is_empty() {
            is_complex = true;
            continue;
        }

        match key.as_str() {
            "FREQ" => {
                freq = Some(match val.to_ascii_uppercase().as_str() {
                    "DAILY" => CalendarRecurrenceFreq::Daily,
                    "WEEKLY" => CalendarRecurrenceFreq::Weekly,
                    "MONTHLY" => CalendarRecurrenceFreq::Monthly,
                    "YEARLY" => CalendarRecurrenceFreq::Yearly,
                    _ => {
                        is_complex = true;
                        CalendarRecurrenceFreq::Other
                    }
                });
            }
            "INTERVAL" => match val.parse::<u32>() {
                Ok(n) if (1..=999).contains(&n) => interval = n,
                _ => is_complex = true,
            },
            "COUNT" => match val.parse::<u32>() {
                Ok(n) if n >= 1 => count = Some(n),
                _ => is_complex = true,
            },
            "UNTIL" => {
                if let Some((iso_date, utc_ts)) = parse_rrule_until(val) {
                    until_date = Some(iso_date);
                    until_utc_ts = utc_ts;
                } else {
                    is_complex = true;
                }
            }
            "BYDAY" => {
                for tok in val.split(',').take(14) {
                    let norm = tok.trim().to_ascii_uppercase();
                    if is_valid_byday_token(&norm) {
                        if !by_day.contains(&norm) {
                            by_day.push(norm);
                        }
                    } else {
                        is_complex = true;
                    }
                }
            }
            "BYMONTHDAY" => {
                for tok in val.split(',').take(31) {
                    if let Ok(d) = tok.trim().parse::<i32>()
                        && (-31..=31).contains(&d)
                        && d != 0
                    {
                        if !by_month_day.contains(&d) {
                            by_month_day.push(d);
                        }
                    } else {
                        is_complex = true;
                    }
                }
            }
            "BYMONTH" => {
                for tok in val.split(',').take(12) {
                    if let Ok(m) = tok.trim().parse::<u32>()
                        && (1..=12).contains(&m)
                    {
                        if !by_month.contains(&m) {
                            by_month.push(m);
                        }
                    } else {
                        is_complex = true;
                    }
                }
            }
            "WKST" => {
                let norm = val.to_ascii_uppercase();
                if matches!(
                    norm.as_str(),
                    "MO" | "TU" | "WE" | "TH" | "FR" | "SA" | "SU"
                ) {
                    wkst = Some(norm);
                } else {
                    is_complex = true;
                }
            }
            // Complex recurrence rules we intentionally summarize generically in v1.
            "BYSETPOS" | "BYYEARDAY" | "BYWEEKNO" | "BYHOUR" | "BYMINUTE" | "BYSECOND" => {
                is_complex = true;
            }
            _ => {
                is_complex = true;
            }
        }
    }

    let freq = freq?;
    if freq == CalendarRecurrenceFreq::Other {
        is_complex = true;
    }
    // Complex multi-selector combinations that don't have a clean short summary.
    if by_month_day.len() > 1 || by_month.len() > 1 {
        is_complex = true;
    }
    if freq == CalendarRecurrenceFreq::Monthly && by_day.len() > 1 {
        is_complex = true;
    }

    Some(CalendarRecurrence {
        freq,
        interval,
        by_day,
        by_month_day,
        by_month,
        count,
        until_date,
        until_utc_ts,
        wkst,
        is_complex,
    })
}

fn is_valid_byday_token(tok: &str) -> bool {
    if tok.len() < 2 || tok.len() > 5 {
        return false;
    }
    let wd = &tok[tok.len() - 2..];
    if !matches!(wd, "MO" | "TU" | "WE" | "TH" | "FR" | "SA" | "SU") {
        return false;
    }
    let prefix = &tok[..tok.len() - 2];
    if prefix.is_empty() {
        return true;
    }
    prefix
        .parse::<i32>()
        .is_ok_and(|n| (-5..=5).contains(&n) && n != 0)
}

fn parse_rrule_until(raw: &str) -> Option<(String, Option<i64>)> {
    let s = raw.trim();
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        let d = NaiveDate::parse_from_str(s, "%Y%m%d").ok()?;
        return Some((d.format("%Y-%m-%d").to_string(), None));
    }
    let is_utc = s.ends_with('Z') || s.ends_with('z');
    let core = s.trim_end_matches(['Z', 'z']);
    if core.len() == 15 {
        let dt = NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M%S").ok()?;
        let date_str = dt.date().format("%Y-%m-%d").to_string();
        let ts = is_utc.then(|| dt.and_utc().timestamp());
        return Some((date_str, ts));
    }
    None
}

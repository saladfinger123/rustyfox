use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use jiff::{Timestamp as JiffTimestamp, civil::DateTime as JiffDateTime, tz::TimeZone as JiffTz};

/// One `STANDARD` or `DAYLIGHT` sub-component inside a `VTIMEZONE`.
#[derive(Debug, Clone)]
pub(crate) struct VtzObservance {
    pub dtstart: NaiveDateTime,
    pub offset_from: i32,
    pub offset_to: i32,
    pub rrule: Option<VtzRrule>,
    pub rdates: Vec<NaiveDateTime>,
}

/// Subset of RFC 5545 `RRULE` used in `VTIMEZONE` transitions (currently `FREQ=YEARLY`).
#[derive(Debug, Clone)]
pub(crate) struct VtzRrule {
    pub interval: u32,
    pub by_month: Option<u32>,
    /// `(ordinal, weekday)` e.g. `(2, Sun)` for `2SU`, `(-1, Sun)` for `-1SU`, `(0, Sun)` for `SU`.
    pub by_day: Option<(i32, Weekday)>,
    pub by_month_day: Option<i32>,
    pub until_utc: Option<i64>,
    pub count: Option<u32>,
}

#[derive(Debug, Clone)]
pub(crate) struct VTimezoneDef {
    pub tzid: String,
    pub observances: Vec<VtzObservance>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedInstant {
    pub utc_ts: i64,
    pub utc_offset_secs: i32,
    pub resolved_iana: Option<String>,
}

/// Parse an RFC 5545 UTC offset string (`+HHMM`, `-HHMM`, `+HHMMSS`, `-HHMMSS`) into seconds.
pub(crate) fn parse_utc_offset_secs(raw: &str) -> Option<i32> {
    let s = raw.trim();
    let bytes = s.as_bytes();
    if bytes.len() != 5 && bytes.len() != 7 {
        return None;
    }
    let sign: i32 = match bytes[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hh: i32 = s.get(1..3)?.parse().ok()?;
    let mm: i32 = s.get(3..5)?.parse().ok()?;
    let ss: i32 = if bytes.len() == 7 {
        s.get(5..7)?.parse().ok()?
    } else {
        0
    };
    if hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    Some(sign * (hh * 3600 + mm * 60 + ss))
}

/// Resolve a `VTIMEZONE` `RRULE` value string into a `VtzRrule`.
pub(crate) fn parse_vtz_rrule(raw: &str) -> Option<VtzRrule> {
    let mut freq_yearly = false;
    let mut interval = 1u32;
    let mut by_month = None;
    let mut by_day = None;
    let mut by_month_day = None;
    let mut until_utc = None;
    let mut count = None;

    for part in raw.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_uppercase();
        let val = v.trim();
        match key.as_str() {
            "FREQ" => {
                if val.eq_ignore_ascii_case("YEARLY") {
                    freq_yearly = true;
                } else {
                    return None;
                }
            }
            "INTERVAL" => {
                if let Ok(n) = val.parse::<u32>()
                    && (1..=100).contains(&n)
                {
                    interval = n;
                }
            }
            "BYMONTH" => {
                if let Ok(m) = val.split(',').next().unwrap_or("").trim().parse::<u32>()
                    && (1..=12).contains(&m)
                {
                    by_month = Some(m);
                }
            }
            "BYDAY" => {
                if let Some(tok) = val.split(',').next() {
                    by_day = parse_byday_token(tok.trim());
                }
            }
            "BYMONTHDAY" => {
                if let Ok(d) = val.split(',').next().unwrap_or("").trim().parse::<i32>()
                    && (-31..=31).contains(&d)
                    && d != 0
                {
                    by_month_day = Some(d);
                }
            }
            "COUNT" => {
                if let Ok(c) = val.parse::<u32>() {
                    count = Some(c);
                }
            }
            "UNTIL" => {
                until_utc = parse_basic_datetime_utc_ts(val);
            }
            _ => {}
        }
    }

    if !freq_yearly {
        return None;
    }

    Some(VtzRrule {
        interval,
        by_month,
        by_day,
        by_month_day,
        until_utc,
        count,
    })
}

fn parse_byday_token(tok: &str) -> Option<(i32, Weekday)> {
    let upper = tok.to_ascii_uppercase();
    if upper.len() < 2 {
        return None;
    }
    let split_at = upper.len() - 2;
    let wd = match &upper[split_at..] {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    };
    let ord_str = &upper[..split_at];
    let ord = if ord_str.is_empty() {
        0
    } else {
        ord_str.parse::<i32>().ok()?
    };
    if !(-5..=5).contains(&ord) {
        return None;
    }
    Some((ord, wd))
}

fn parse_basic_datetime_utc_ts(raw: &str) -> Option<i64> {
    let s = raw.trim().trim_end_matches(['Z', 'z']);
    if s.len() == 8 {
        let d = NaiveDate::parse_from_str(s, "%Y%m%d").ok()?;
        let dt = d.and_time(NaiveTime::from_hms_opt(23, 59, 59)?);
        return Some(dt.and_utc().timestamp());
    }
    if s.len() == 15 {
        let dt = NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S").ok()?;
        return Some(dt.and_utc().timestamp());
    }
    None
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(28)
}

fn nth_weekday_of_month(year: i32, month: u32, ordinal: i32, wd: Weekday) -> Option<NaiveDate> {
    let total_days = days_in_month(year, month);
    if ordinal > 0 {
        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
        let first_wd = first.weekday().num_days_from_monday() as i32;
        let target_wd = wd.num_days_from_monday() as i32;
        let delta = (target_wd - first_wd).rem_euclid(7) as u32;
        let day = 1 + delta + ((ordinal as u32 - 1) * 7);
        if day <= total_days {
            NaiveDate::from_ymd_opt(year, month, day)
        } else {
            None
        }
    } else if ordinal < 0 {
        let last = NaiveDate::from_ymd_opt(year, month, total_days)?;
        let last_wd = last.weekday().num_days_from_monday() as i32;
        let target_wd = wd.num_days_from_monday() as i32;
        let back = (last_wd - target_wd).rem_euclid(7) as u32;
        let offset = back + (((-ordinal) as u32 - 1) * 7);
        if offset < total_days {
            NaiveDate::from_ymd_opt(year, month, total_days - offset)
        } else {
            None
        }
    } else {
        // ordinal == 0: fallback to first occurrence in month
        nth_weekday_of_month(year, month, 1, wd)
    }
}

fn observance_transition_in_year(obs: &VtzObservance, rrule: &VtzRrule, year: i32) -> Option<NaiveDateTime> {
    if year < obs.dtstart.year() {
        return None;
    }
    let year_diff = (year - obs.dtstart.year()) as u32;
    if rrule.interval > 1 && !year_diff.is_multiple_of(rrule.interval) {
        return None;
    }
    if let Some(cnt) = rrule.count {
        let occurrence_idx = year_diff / rrule.interval.max(1);
        if occurrence_idx >= cnt {
            return None;
        }
    }
    let month = rrule.by_month.unwrap_or_else(|| obs.dtstart.month());
    let date = if let Some((ord, wd)) = rrule.by_day {
        if let Some(md) = rrule.by_month_day {
            // Rare combined BYMONTHDAY + BYDAY: resolve day if matching weekday.
            let total = days_in_month(year, month) as i32;
            let day = if md > 0 { md } else { total + 1 + md };
            let candidate = NaiveDate::from_ymd_opt(year, month, day.clamp(1, total) as u32)?;
            if candidate.weekday() == wd {
                candidate
            } else {
                nth_weekday_of_month(year, month, ord, wd)?
            }
        } else {
            nth_weekday_of_month(year, month, ord, wd)?
        }
    } else if let Some(md) = rrule.by_month_day {
        let total = days_in_month(year, month) as i32;
        let day = if md > 0 { md } else { total + 1 + md };
        if day < 1 || day > total {
            return None;
        }
        NaiveDate::from_ymd_opt(year, month, day as u32)?
    } else {
        let day = obs.dtstart.day().min(days_in_month(year, month));
        NaiveDate::from_ymd_opt(year, month, day)?
    };
    let dt = date.and_time(obs.dtstart.time());
    if dt < obs.dtstart {
        return None;
    }
    if let Some(until) = rrule.until_utc {
        let trans_utc = dt.and_utc().timestamp() - i64::from(obs.offset_from);
        if trans_utc > until {
            return None;
        }
    }
    Some(dt)
}

#[derive(Debug, Clone, Copy)]
struct TzTransition {
    utc_ts: i64,
    offset_from: i32,
    offset_to: i32,
}

/// Evaluate a local `NaiveDateTime` against an in-file `VTIMEZONE` definition.
/// Implements RFC 5545 §3.3.5 semantics for DST gaps (shift forward using pre-transition offset)
/// and DST folds (pick earliest occurrence).
pub(crate) fn resolve_with_vtimezone(
    vtz: &VTimezoneDef,
    local_dt: NaiveDateTime,
) -> Option<ResolvedInstant> {
    if vtz.observances.is_empty() {
        return None;
    }

    // Fast path: single static observance with no recurrence and no extra RDATEs.
    if vtz.observances.len() == 1
        && vtz.observances[0].rrule.is_none()
        && vtz.observances[0].rdates.is_empty()
    {
        let obs = &vtz.observances[0];
        let utc_ts = local_dt.and_utc().timestamp() - i64::from(obs.offset_to);
        return Some(ResolvedInstant {
            utc_ts,
            utc_offset_secs: obs.offset_to,
            resolved_iana: lookup_iana_or_windows_name(&vtz.tzid)
                .and_then(|t| t.iana_name().map(str::to_string)),
        });
    }

    let target_year = local_dt.year();
    let mut transitions: Vec<TzTransition> = Vec::new();
    for obs in &vtz.observances {
        let start_utc = obs.dtstart.and_utc().timestamp() - i64::from(obs.offset_from);
        transitions.push(TzTransition {
            utc_ts: start_utc,
            offset_from: obs.offset_from,
            offset_to: obs.offset_to,
        });
        for &rdate in &obs.rdates {
            let utc_ts = rdate.and_utc().timestamp() - i64::from(obs.offset_from);
            transitions.push(TzTransition {
                utc_ts,
                offset_from: obs.offset_from,
                offset_to: obs.offset_to,
            });
        }
        if let Some(ref rr) = obs.rrule {
            // Check [target_year - 1, target_year, target_year + 1] plus the year of dtstart.
            for y in [target_year - 1, target_year, target_year + 1] {
                if let Some(dt) = observance_transition_in_year(obs, rr, y) {
                    let utc_ts = dt.and_utc().timestamp() - i64::from(obs.offset_from);
                    transitions.push(TzTransition {
                        utc_ts,
                        offset_from: obs.offset_from,
                        offset_to: obs.offset_to,
                    });
                }
            }
        }
    }

    transitions.sort_by_key(|t| t.utc_ts);
    transitions.dedup_by_key(|t| t.utc_ts);

    let local_as_utc = local_dt.and_utc().timestamp();
    let iana_hint =
        lookup_iana_or_windows_name(&vtz.tzid).and_then(|t| t.iana_name().map(str::to_string));

    // Check intervals [t_i.utc_ts, t_{i+1}.utc_ts) in chronological order.
    // Checking earliest first naturally resolves DST fall-back folds to the earliest instant.
    for i in 0..transitions.len() {
        let cur = transitions[i];
        let candidate_utc = local_as_utc - i64::from(cur.offset_to);
        let after_start = candidate_utc >= cur.utc_ts;
        let before_next = transitions
            .get(i + 1)
            .is_none_or(|next| candidate_utc < next.utc_ts);
        if after_start && before_next {
            return Some(ResolvedInstant {
                utc_ts: candidate_utc,
                utc_offset_secs: cur.offset_to,
                resolved_iana: iana_hint,
            });
        }
    }

    // Check if `local_dt` falls inside a spring-forward gap at some transition `t`.
    // At transition `t`, local clocks jump from `(t.utc_ts + t.offset_from)` to `(t.utc_ts + t.offset_to)`.
    for t in &transitions {
        if t.offset_to > t.offset_from {
            let gap_start = t.utc_ts + i64::from(t.offset_from);
            let gap_end = t.utc_ts + i64::from(t.offset_to);
            if local_as_utc >= gap_start && local_as_utc < gap_end {
                // Per RFC 5545 §3.3.5: interpret with pre-transition offset (shifts forward by gap),
                // and resulting instant lives in the post-transition offset.
                let shifted_utc = local_as_utc - i64::from(t.offset_from);
                return Some(ResolvedInstant {
                    utc_ts: shifted_utc,
                    utc_offset_secs: t.offset_to,
                    resolved_iana: iana_hint,
                });
            }
        }
    }

    // Before the earliest recorded transition: use earliest transition's `offset_from`.
    let first = transitions[0];
    let utc_ts = local_as_utc - i64::from(first.offset_from);
    Some(ResolvedInstant {
        utc_ts,
        utc_offset_secs: first.offset_from,
        resolved_iana: iana_hint,
    })
}

/// Resolve a `NaiveDateTime` using a `jiff::tz::TimeZone`, honoring RFC 5545 §3.3.5 for DST gaps & folds
/// (`compatible()` shifts spring-forward gaps forward by the gap and selects the earliest instant on folds).
pub(crate) fn resolve_with_jiff_tz(tz: &JiffTz, local_dt: NaiveDateTime) -> Option<ResolvedInstant> {
    let year = i16::try_from(local_dt.year()).ok()?;
    let civil = JiffDateTime::new(
        year,
        local_dt.month() as i8,
        local_dt.day() as i8,
        local_dt.hour() as i8,
        local_dt.minute() as i8,
        local_dt.second() as i8,
        0,
    )
    .ok()?;
    let ts = tz.to_ambiguous_timestamp(civil).compatible().ok()?;
    let off = tz.to_offset(ts);
    Some(ResolvedInstant {
        utc_ts: ts.as_second(),
        utc_offset_secs: off.seconds(),
        resolved_iana: tz.iana_name().map(str::to_string),
    })
}

/// Convert a UTC timestamp into `(wall_iso, utc_offset_secs, iana_name)` in `tz`.
pub(crate) fn utc_to_tz_wall_and_offset(
    tz: &JiffTz,
    utc_ts: i64,
) -> Option<(String, i32, Option<String>)> {
    let ts = JiffTimestamp::from_second(utc_ts).ok()?;
    let dt = tz.to_datetime(ts);
    let off = tz.to_offset(ts);
    let wall = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    );
    Some((
        wall,
        off.seconds(),
        tz.iana_name().map(str::to_string),
    ))
}

/// Resolve a local `NaiveDateTime` with `tzid` in strict priority order:
/// 1. In-file `VTIMEZONE`
/// 2. IANA name (including standard libical/Mozilla `/prefix/Area/Location` suffix)
/// 3. Windows CLDR timezone name (`China Standard Time`, `Arab Standard Time`, etc.)
/// 4. Returns `None` if unrecognized (caller MUST NOT guess).
pub(crate) fn resolve_tzid_datetime(
    tzid: &str,
    local_dt: NaiveDateTime,
    vtimezones: &[VTimezoneDef],
) -> Option<ResolvedInstant> {
    let cleaned = tzid.trim().trim_matches('"').trim();
    if cleaned.is_empty() {
        return None;
    }

    // 1. Prefer in-file VTIMEZONE (exact then case-insensitive).
    if let Some(vtz) = vtimezones
        .iter()
        .find(|v| v.tzid == cleaned)
        .or_else(|| vtimezones.iter().find(|v| v.tzid.eq_ignore_ascii_case(cleaned)))
        && let Some(resolved) = resolve_with_vtimezone(vtz, local_dt)
    {
        return Some(resolved);
    }

    // 2 & 3. IANA or Windows timezone name.
    if let Some(tz) = lookup_iana_or_windows_name(cleaned) {
        return resolve_with_jiff_tz(&tz, local_dt);
    }

    // 4. Unrecognized — never guess.
    None
}

fn parse_iana_insensitive(name: &str) -> Option<JiffTz> {
    jiff::tz::db().get(name).ok()
}

/// Look up an IANA `jiff::tz::TimeZone` by IANA name, libical prefixed IANA path, or Windows timezone name.
pub(crate) fn lookup_iana_or_windows_name(raw_tzid: &str) -> Option<JiffTz> {
    let cleaned = raw_tzid.trim().trim_matches('"').trim();
    if cleaned.is_empty() {
        return None;
    }

    // Direct IANA lookup (jiff's tzdb::get is case-insensitive by default).
    if let Some(tz) = parse_iana_insensitive(cleaned) {
        return Some(tz);
    }

    // Strip known libical / Mozilla / Apple TZID prefixes like
    // `/mozilla.org/20050126_1/America/New_York` or `/freeassociation.sourceforge.net/Asia/Shanghai`.
    if cleaned.starts_with('/') {
        let segments: Vec<&str> = cleaned.split('/').filter(|s| !s.is_empty()).collect();
        if segments.len() >= 2 {
            // Try last 3 segments (e.g. America/Argentina/Buenos_Aires) then last 2 segments.
            if segments.len() >= 3 {
                let tail3 = format!(
                    "{}/{}/{}",
                    segments[segments.len() - 3],
                    segments[segments.len() - 2],
                    segments[segments.len() - 1]
                );
                if let Some(tz) = parse_iana_insensitive(&tail3) {
                    return Some(tz);
                }
            }
            let tail2 = format!(
                "{}/{}",
                segments[segments.len() - 2],
                segments[segments.len() - 1]
            );
            if let Some(tz) = parse_iana_insensitive(&tail2) {
                return Some(tz);
            }
        }
    }

    // Windows CLDR timezone names (case-insensitive).
    if let Some(iana) = windows_tz_to_iana(cleaned)
        && let Some(tz) = parse_iana_insensitive(iana)
    {
        return Some(tz);
    }

    None
}

/// Complete CLDR `windowsZones.xml` mapping from Windows TZID names to canonical IANA names.
fn windows_tz_to_iana(name: &str) -> Option<&'static str> {
    // Strip optional "(UTC+08:00) " display prefix if some mailer emitted a UI label.
    let trimmed = name.trim();
    let lookup = if trimmed.starts_with("(UTC") || trimmed.starts_with("(GMT") {
        trimmed
            .find(')')
            .map(|idx| trimmed[idx + 1..].trim())
            .unwrap_or(trimmed)
    } else {
        trimmed
    };

    for &(win, iana) in WINDOWS_TO_IANA {
        if win.eq_ignore_ascii_case(lookup) {
            return Some(iana);
        }
    }
    None
}

const WINDOWS_TO_IANA: &[(&str, &str)] = &[
    ("Dateline Standard Time", "Etc/GMT+12"),
    ("UTC-11", "Etc/GMT+11"),
    ("Aleutian Standard Time", "America/Adak"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Marquesas Standard Time", "Pacific/Marquesas"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("UTC-09", "Etc/GMT+9"),
    ("Pacific Standard Time (Mexico)", "America/Tijuana"),
    ("UTC-08", "Etc/GMT+8"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time (Mexico)", "America/Mazatlan"),
    ("Mountain Standard Time", "America/Denver"),
    ("Yukon Standard Time", "America/Whitehorse"),
    ("Central America Standard Time", "America/Guatemala"),
    ("Central Standard Time", "America/Chicago"),
    ("Easter Island Standard Time", "Pacific/Easter"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("Canada Central Standard Time", "America/Regina"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Eastern Standard Time (Mexico)", "America/Cancun"),
    ("Eastern Standard Time", "America/New_York"),
    ("Haiti Standard Time", "America/Port-au-Prince"),
    ("Cuba Standard Time", "America/Havana"),
    ("US Eastern Standard Time", "America/Indianapolis"),
    ("Turks And Caicos Standard Time", "America/Grand_Turk"),
    ("Paraguay Standard Time", "America/Asuncion"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Venezuela Standard Time", "America/Caracas"),
    ("Central Brazilian Standard Time", "America/Cuiaba"),
    ("SA Western Standard Time", "America/La_Paz"),
    ("Pacific SA Standard Time", "America/Santiago"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("Tocantins Standard Time", "America/Araguaina"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("SA Eastern Standard Time", "America/Cayenne"),
    ("Argentina Standard Time", "America/Buenos_Aires"),
    ("Greenland Standard Time", "America/Godthab"),
    ("Montevideo Standard Time", "America/Montevideo"),
    ("Magallanes Standard Time", "America/Punta_Arenas"),
    ("Saint Pierre Standard Time", "America/Miquelon"),
    ("Bahia Standard Time", "America/Bahia"),
    ("UTC-02", "Etc/GMT+2"),
    ("Azores Standard Time", "Atlantic/Azores"),
    ("Cape Verde Standard Time", "Atlantic/Cape_Verde"),
    ("UTC", "Etc/UTC"),
    ("Coordinated Universal Time", "Etc/UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("Sao Tome Standard Time", "Africa/Sao_Tome"),
    ("Morocco Standard Time", "Africa/Casablanca"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("Jordan Standard Time", "Asia/Amman"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Middle East Standard Time", "Asia/Beirut"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("Syria Standard Time", "Asia/Damascus"),
    ("West Bank Standard Time", "Asia/Hebron"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("FLE Standard Time", "Europe/Kiev"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("South Sudan Standard Time", "Africa/Juba"),
    ("Kaliningrad Standard Time", "Europe/Kaliningrad"),
    ("Sudan Standard Time", "Africa/Khartoum"),
    ("Libya Standard Time", "Africa/Tripoli"),
    ("Namibia Standard Time", "Africa/Windhoek"),
    ("Arabic Standard Time", "Asia/Baghdad"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Belarus Standard Time", "Europe/Minsk"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("E. Africa Standard Time", "Africa/Nairobi"),
    ("Volgograd Standard Time", "Europe/Volgograd"),
    ("Iran Standard Time", "Asia/Tehran"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Astrakhan Standard Time", "Europe/Astrakhan"),
    ("Azerbaijan Standard Time", "Asia/Baku"),
    ("Russia Time Zone 3", "Europe/Samara"),
    ("Mauritius Standard Time", "Indian/Mauritius"),
    ("Saratov Standard Time", "Europe/Saratov"),
    ("Georgian Standard Time", "Asia/Tbilisi"),
    ("Caucasus Standard Time", "Asia/Yerevan"),
    ("Afghanistan Standard Time", "Asia/Kabul"),
    ("West Asia Standard Time", "Asia/Tashkent"),
    ("Ekaterinburg Standard Time", "Asia/Yekaterinburg"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("Qyzylorda Standard Time", "Asia/Qyzylorda"),
    ("India Standard Time", "Asia/Kolkata"),
    ("Sri Lanka Standard Time", "Asia/Colombo"),
    ("Nepal Standard Time", "Asia/Katmandu"),
    ("Central Asia Standard Time", "Asia/Almaty"),
    ("Bangladesh Standard Time", "Asia/Dhaka"),
    ("Omsk Standard Time", "Asia/Omsk"),
    ("Myanmar Standard Time", "Asia/Rangoon"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("Altai Standard Time", "Asia/Barnaul"),
    ("W. Mongolia Standard Time", "Asia/Hovd"),
    ("North Asia Standard Time", "Asia/Krasnoyarsk"),
    ("N. Central Asia Standard Time", "Asia/Novosibirsk"),
    ("Tomsk Standard Time", "Asia/Tomsk"),
    ("China Standard Time", "Asia/Shanghai"),
    ("North Asia East Standard Time", "Asia/Irkutsk"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("Ulaanbaatar Standard Time", "Asia/Ulaanbaatar"),
    ("Aus Central W. Standard Time", "Australia/Eucla"),
    ("Transbaikal Standard Time", "Asia/Chita"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("North Korea Standard Time", "Asia/Pyongyang"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("Yakutsk Standard Time", "Asia/Yakutsk"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("AUS Central Standard Time", "Australia/Darwin"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("West Pacific Standard Time", "Pacific/Port_Moresby"),
    ("Tasmania Standard Time", "Australia/Hobart"),
    ("Vladivostok Standard Time", "Asia/Vladivostok"),
    ("Lord Howe Standard Time", "Australia/Lord_Howe"),
    ("Bougainville Standard Time", "Pacific/Bougainville"),
    ("Russia Time Zone 10", "Asia/Srednekolymsk"),
    ("Magadan Standard Time", "Asia/Magadan"),
    ("Norfolk Standard Time", "Pacific/Norfolk"),
    ("Sakhalin Standard Time", "Asia/Sakhalin"),
    ("Central Pacific Standard Time", "Pacific/Guadalcanal"),
    ("Russia Time Zone 11", "Asia/Kamchatka"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("UTC+12", "Etc/GMT-12"),
    ("Fiji Standard Time", "Pacific/Fiji"),
    ("Chatham Islands Standard Time", "Pacific/Chatham"),
    ("UTC+13", "Etc/GMT-13"),
    ("Tonga Standard Time", "Pacific/Tongatapu"),
    ("Samoa Standard Time", "Pacific/Apia"),
    ("Line Islands Standard Time", "Pacific/Kiritimati"),
    // Common short/legacy Windows aliases
    ("Beijing", "Asia/Shanghai"),
    ("Shanghai", "Asia/Shanghai"),
    ("Hong Kong Standard Time", "Asia/Hong_Kong"),
    ("Malay Peninsula Standard Time", "Asia/Singapore"),
    ("Mid-Atlantic Standard Time", "Etc/GMT+2"),
    ("Kamchatka Standard Time", "Asia/Kamchatka"),
    ("Mexico Standard Time", "America/Mexico_City"),
    ("Mexico Standard Time 2", "America/Chihuahua"),
];

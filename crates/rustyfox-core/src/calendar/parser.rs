use std::collections::HashSet;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};

use crate::mime::decode_bytes_with_charset;

use super::{
    CalendarAttendeeRole, CalendarDateTimeValue, CalendarEvent, CalendarMethod, CalendarPartStat,
    CalendarPerson, CalendarRecurrence, CalendarStatus, MAX_ICS_BYTES, is_bidi_or_control_char,
    links::extract_best_join_link,
    rrule::parse_rrule,
    sanitize_multiline_text, sanitize_single_line_text,
    tz::{
        VTimezoneDef, VtzObservance, lookup_iana_or_windows_name, parse_utc_offset_secs,
        parse_vtz_rrule, resolve_tzid_datetime, utc_to_tz_wall_and_offset,
    },
};

const MAX_ICS_LINES: usize = 16_384;
const MAX_VTIMEZONES: usize = 64;
const MAX_VEVENTS: usize = 200;
const MAX_STORED_ATTENDEES: usize = 50;
const MAX_COUNTED_ATTENDEES: u32 = 10_000;
const MAX_DURATION_SECS: i64 = 10 * 366 * 86_400; // 10 years safety cap

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComponentKind {
    VCalendar,
    VEvent,
    VTimezone,
    Standard,
    Daylight,
    VAlarm,
    Other,
}

#[derive(Debug, Default)]
struct RawDateTimeField {
    value: String,
    tzid: Option<String>,
    value_type: Option<String>,
}

#[derive(Debug, Default)]
struct RawVEvent {
    uid: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    location: Option<String>,
    status: Option<String>,
    sequence: Option<i64>,
    dtstamp: Option<String>,
    dtstart: Option<RawDateTimeField>,
    dtend: Option<RawDateTimeField>,
    duration: Option<String>,
    recurrence_id: Option<RawDateTimeField>,
    rrule: Option<String>,
    organizer: Option<CalendarPerson>,
    attendees: Vec<CalendarPerson>,
    total_attendees: u32,
    teams_urls: Vec<String>,
    google_confs: Vec<String>,
    conferences: Vec<String>,
    urls: Vec<String>,
}

#[derive(Debug, Default)]
struct RawObservance {
    dtstart: Option<String>,
    offset_from: Option<String>,
    offset_to: Option<String>,
    rrule: Option<String>,
    rdates: Vec<String>,
}

#[derive(Debug, Default)]
struct RawVTimezone {
    tzid: Option<String>,
    observances: Vec<VtzObservance>,
}

/// Unfold RFC 5545 folded lines (`CRLF SP/HTAB` or `LF SP/HTAB`) on raw bytes BEFORE charset
/// decoding so multi-byte UTF-8 or GB18030 characters split across a 75-octet fold reassemble
/// without replacement characters.
pub(crate) fn unfold_and_decode_ics(raw_bytes: &[u8], charset_hint: Option<&str>) -> Option<String> {
    if raw_bytes.is_empty() || raw_bytes.len() > MAX_ICS_BYTES {
        return None;
    }

    // Handle UTF-16 BOM by decoding to UTF-8 bytes first, then unfolding.
    let owned_utf8: Vec<u8>;
    let (work_bytes, effective_charset): (&[u8], &str) =
        if raw_bytes.starts_with(&[0xFF, 0xFE]) {
            let (cow, _, _) = encoding_rs::UTF_16LE.decode(&raw_bytes[2..]);
            owned_utf8 = cow.into_owned().into_bytes();
            (&owned_utf8, "utf-8")
        } else if raw_bytes.starts_with(&[0xFE, 0xFF]) {
            let (cow, _, _) = encoding_rs::UTF_16BE.decode(&raw_bytes[2..]);
            owned_utf8 = cow.into_owned().into_bytes();
            (&owned_utf8, "utf-8")
        } else if raw_bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            (&raw_bytes[3..], charset_hint.unwrap_or("utf-8"))
        } else {
            (raw_bytes, charset_hint.unwrap_or("utf-8"))
        };

    // Single linear O(N) byte pass: unfold CRLF/LF + single SP/HTAB, normalize line breaks to LF.
    let mut unfolded = Vec::with_capacity(work_bytes.len());
    let mut i = 0usize;
    let len = work_bytes.len();
    while i < len {
        match work_bytes[i] {
            b'\r' => {
                if i + 1 < len && work_bytes[i + 1] == b'\n' {
                    if i + 2 < len && matches!(work_bytes[i + 2], b' ' | b'\t') {
                        i += 3;
                        continue;
                    }
                    unfolded.push(b'\n');
                    i += 2;
                } else {
                    if i + 1 < len && matches!(work_bytes[i + 1], b' ' | b'\t') {
                        i += 2;
                        continue;
                    }
                    unfolded.push(b'\n');
                    i += 1;
                }
            }
            b'\n' => {
                if i + 1 < len && matches!(work_bytes[i + 1], b' ' | b'\t') {
                    i += 2;
                    continue;
                }
                unfolded.push(b'\n');
                i += 1;
            }
            b => {
                unfolded.push(b);
                i += 1;
            }
        }
    }

    let decoded = decode_bytes_with_charset(&unfolded, effective_charset);
    Some(decoded)
}

struct ContentLine<'a> {
    name: String,
    params: Vec<(String, String)>,
    value: &'a str,
}

impl<'a> ContentLine<'a> {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

/// Parse one unfolded RFC 5545 content line (`NAME *(";" PARAM) ":" VALUE`) without panicking.
fn parse_content_line(line: &str) -> Option<ContentLine<'_>> {
    // Find first `:` outside double quotes.
    let mut in_quotes = false;
    let mut colon_idx: Option<usize> = None;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon_idx = Some(idx);
                break;
            }
            _ => {}
        }
    }
    let colon = colon_idx?;
    let head = &line[..colon];
    let value = &line[colon + 1..];

    // Split `head` on `;` outside double quotes.
    let mut segments: Vec<&str> = Vec::new();
    let mut seg_start = 0usize;
    in_quotes = false;
    for (idx, ch) in head.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => {
                segments.push(&head[seg_start..idx]);
                seg_start = idx + 1;
            }
            _ => {}
        }
    }
    segments.push(&head[seg_start..]);

    let raw_name = segments.first()?.trim();
    if raw_name.is_empty() {
        return None;
    }
    let name = raw_name.to_ascii_uppercase();

    let mut params = Vec::new();
    for seg in segments.into_iter().skip(1) {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        if let Some((pk, pv)) = seg.split_once('=') {
            let key = pk.trim().to_ascii_uppercase();
            if key.is_empty() {
                continue;
            }
            let val = unquote_and_unescape_param(pv.trim());
            params.push((key, val));
        }
    }

    Some(ContentLine {
        name,
        params,
        value,
    })
}

/// Strip surrounding double quotes from a parameter value and decode RFC 6868 `^n`/`^'`/`^^`.
fn unquote_and_unescape_param(raw: &str) -> String {
    let inner = if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        &raw[1..raw.len() - 1]
    } else {
        raw
    };
    if !inner.contains('^') {
        return inner.to_string();
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '^' {
            match chars.next() {
                Some('n') => out.push(' '),
                Some('\'') => out.push('"'),
                Some('^') => out.push('^'),
                Some(other) => {
                    out.push('^');
                    out.push(other);
                }
                None => out.push('^'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Unescape RFC 5545 TEXT escapes (`\\`, `\n`, `\N`, `\,`, `\;`).
pub(crate) fn unescape_ics_text(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_calendar_method(raw: &str) -> CalendarMethod {
    match raw.trim().to_ascii_uppercase().as_str() {
        "REQUEST" => CalendarMethod::Request,
        "CANCEL" => CalendarMethod::Cancel,
        "REPLY" => CalendarMethod::Reply,
        "PUBLISH" => CalendarMethod::Publish,
        _ => CalendarMethod::Other,
    }
}

fn parse_calendar_status(raw: &str) -> Option<CalendarStatus> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "CONFIRMED" => Some(CalendarStatus::Confirmed),
        "TENTATIVE" => Some(CalendarStatus::Tentative),
        "CANCELLED" => Some(CalendarStatus::Cancelled),
        _ => None,
    }
}

fn parse_partstat(raw: &str) -> CalendarPartStat {
    match raw.trim().to_ascii_uppercase().as_str() {
        "ACCEPTED" => CalendarPartStat::Accepted,
        "DECLINED" => CalendarPartStat::Declined,
        "TENTATIVE" => CalendarPartStat::Tentative,
        "NEEDS-ACTION" => CalendarPartStat::NeedsAction,
        "DELEGATED" => CalendarPartStat::Delegated,
        _ => CalendarPartStat::Unknown,
    }
}

fn parse_attendee_role(raw: &str) -> Option<CalendarAttendeeRole> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "CHAIR" => Some(CalendarAttendeeRole::Chair),
        "REQ-PARTICIPANT" => Some(CalendarAttendeeRole::Required),
        "OPT-PARTICIPANT" => Some(CalendarAttendeeRole::Optional),
        "NON-PARTICIPANT" => Some(CalendarAttendeeRole::NonParticipant),
        _ => None,
    }
}

fn extract_cal_address_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches(['"', '\'', '<', '>']).trim();
    let stripped = if trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"mailto:"))
    {
        &trimmed[7..]
    } else {
        trimmed
    };
    let clean = sanitize_single_line_text(stripped, 254);
    let clean = clean.trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

fn parse_person(line: &ContentLine<'_>, is_attendee: bool) -> Option<CalendarPerson> {
    let email = extract_cal_address_email(line.value);
    let cn_raw = line.param("CN").map(unescape_ics_text);
    let name = cn_raw
        .as_deref()
        .map(|s| sanitize_single_line_text(s, 120))
        .filter(|s| !s.is_empty())
        // Avoid duplicating email as name when CN == email.
        .filter(|n| email.as_deref().is_none_or(|e| !n.eq_ignore_ascii_case(e)));
    if name.is_none() && email.is_none() {
        return None;
    }
    let role = if is_attendee {
        line.param("ROLE").and_then(parse_attendee_role)
    } else {
        None
    };
    let partstat = if is_attendee {
        line.param("PARTSTAT").map(parse_partstat)
    } else {
        None
    };
    Some(CalendarPerson {
        name,
        email,
        role,
        partstat,
    })
}

fn parse_naive_date(raw: &str) -> Option<NaiveDate> {
    let s = raw.trim();
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        return NaiveDate::parse_from_str(s, "%Y%m%d").ok();
    }
    if s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
        return NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    }
    None
}

fn parse_naive_datetime(raw: &str) -> Option<(NaiveDateTime, bool)> {
    let s = raw.trim();
    let is_utc = s.ends_with('Z') || s.ends_with('z');
    let core = s.trim_end_matches(['Z', 'z']);
    if core.len() == 15 && core.as_bytes()[8] == b'T' {
        let dt = NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M%S").ok()?;
        return Some((dt, is_utc));
    }
    if core.len() == 13 && core.as_bytes()[8] == b'T' {
        let dt = NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M").ok()?;
        return Some((dt, is_utc));
    }
    if core.len() == 19 && core.as_bytes()[4] == b'-' && core.as_bytes()[10] == b'T' {
        let dt = NaiveDateTime::parse_from_str(core, "%Y-%m-%dT%H:%M:%S").ok()?;
        return Some((dt, is_utc));
    }
    None
}

fn parse_dtstamp_utc_ts(raw: &str) -> Option<i64> {
    if let Some((dt, _)) = parse_naive_datetime(raw) {
        return Some(dt.and_utc().timestamp());
    }
    if let Some(d) = parse_naive_date(raw) {
        return Some(
            d.and_time(NaiveTime::from_hms_opt(0, 0, 0)?)
                .and_utc()
                .timestamp(),
        );
    }
    None
}

fn resolve_dt_field(
    field: &RawDateTimeField,
    vtimezones: &[VTimezoneDef],
) -> Option<CalendarDateTimeValue> {
    let raw_val = field.value.trim();
    if raw_val.is_empty() {
        return None;
    }
    let force_date = field
        .value_type
        .as_deref()
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"));

    if force_date || (raw_val.len() == 8 && raw_val.bytes().all(|b| b.is_ascii_digit())) {
        let date = parse_naive_date(raw_val)?;
        return Some(CalendarDateTimeValue {
            wall: date.format("%Y-%m-%d").to_string(),
            is_date: true,
            is_floating: false,
            is_utc: false,
            tzid: None,
            resolved_iana: None,
            utc_offset_secs: None,
            utc_ts: None,
            timezone_unrecognized: false,
        });
    }

    let (naive_dt, is_utc) = parse_naive_datetime(raw_val)?;
    let wall = naive_dt.format("%Y-%m-%dT%H:%M:%S").to_string();

    if is_utc {
        return Some(CalendarDateTimeValue {
            wall,
            is_date: false,
            is_floating: false,
            is_utc: true,
            tzid: None,
            resolved_iana: Some("UTC".to_string()),
            utc_offset_secs: Some(0),
            utc_ts: Some(naive_dt.and_utc().timestamp()),
            timezone_unrecognized: false,
        });
    }

    if let Some(ref raw_tzid) = field.tzid {
        let clean_tzid = sanitize_single_line_text(raw_tzid, 120);
        if clean_tzid.is_empty() {
            return Some(CalendarDateTimeValue {
                wall,
                is_date: false,
                is_floating: true,
                is_utc: false,
                tzid: None,
                resolved_iana: None,
                utc_offset_secs: None,
                utc_ts: None,
                timezone_unrecognized: false,
            });
        }
        if let Some(resolved) = resolve_tzid_datetime(&clean_tzid, naive_dt, vtimezones) {
            return Some(CalendarDateTimeValue {
                wall,
                is_date: false,
                is_floating: false,
                is_utc: false,
                tzid: Some(clean_tzid),
                resolved_iana: resolved.resolved_iana,
                utc_offset_secs: Some(resolved.utc_offset_secs),
                utc_ts: Some(resolved.utc_ts),
                timezone_unrecognized: false,
            });
        }
        // Unrecognized TZID: never guess!
        return Some(CalendarDateTimeValue {
            wall,
            is_date: false,
            is_floating: false,
            is_utc: false,
            tzid: Some(clean_tzid),
            resolved_iana: None,
            utc_offset_secs: None,
            utc_ts: None,
            timezone_unrecognized: true,
        });
    }

    // Floating local time (no Z, no TZID).
    Some(CalendarDateTimeValue {
        wall,
        is_date: false,
        is_floating: true,
        is_utc: false,
        tzid: None,
        resolved_iana: None,
        utc_offset_secs: None,
        utc_ts: None,
        timezone_unrecognized: false,
    })
}

#[derive(Debug, Clone, Copy)]
struct ParsedDuration {
    days: i64,
    time_secs: i64,
}

impl ParsedDuration {
    fn total_secs(self) -> Option<i64> {
        let d = self.days.checked_mul(86_400)?;
        let total = d.checked_add(self.time_secs)?;
        (0..=MAX_DURATION_SECS).contains(&total).then_some(total)
    }
}

/// Parse positive RFC 5545 `DURATION` (`[+]P[nW]` or `[+]P[nD][T[nH][nM][nS]]`).
fn parse_ics_duration(raw: &str) -> Option<ParsedDuration> {
    let s = raw.trim().to_ascii_uppercase();
    if s.is_empty() || s.starts_with('-') {
        return None;
    }
    let s = s.strip_prefix('+').unwrap_or(&s);
    let rest = s.strip_prefix('P')?;
    if rest.is_empty() {
        return None;
    }

    let mut days: i64 = 0;
    let mut time_secs: i64 = 0;
    let mut in_time = false;
    let mut num_buf = String::new();
    let mut any_unit = false;

    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            if num_buf.len() >= 10 {
                return None;
            }
            num_buf.push(ch);
            continue;
        }
        if ch == 'T' {
            if in_time || !num_buf.is_empty() {
                return None;
            }
            in_time = true;
            continue;
        }
        let val: i64 = num_buf.parse().ok()?;
        num_buf.clear();
        any_unit = true;
        match (in_time, ch) {
            (false, 'W') => {
                days = days.checked_add(val.checked_mul(7)?)?;
            }
            (false, 'D') => {
                days = days.checked_add(val)?;
            }
            (true, 'H') => {
                time_secs = time_secs.checked_add(val.checked_mul(3600)?)?;
            }
            (true, 'M') => {
                time_secs = time_secs.checked_add(val.checked_mul(60)?)?;
            }
            (true, 'S') => {
                time_secs = time_secs.checked_add(val)?;
            }
            _ => return None,
        }
    }

    if !num_buf.is_empty() || !any_unit {
        return None;
    }

    let dur = ParsedDuration { days, time_secs };
    dur.total_secs()?;
    Some(dur)
}

fn compute_end_from_duration(
    start: &CalendarDateTimeValue,
    dur: ParsedDuration,
    vtimezones: &[VTimezoneDef],
) -> Option<CalendarDateTimeValue> {
    if start.is_date {
        let start_d = parse_naive_date(&start.wall)?;
        let add_days = dur.days + i64::from(dur.time_secs > 0 && dur.days == 0);
        if add_days <= 0 {
            return None;
        }
        let end_d = start_d.checked_add_signed(Duration::days(add_days))?;
        return Some(CalendarDateTimeValue {
            wall: end_d.format("%Y-%m-%d").to_string(),
            is_date: true,
            is_floating: false,
            is_utc: false,
            tzid: None,
            resolved_iana: None,
            utc_offset_secs: None,
            utc_ts: None,
            timezone_unrecognized: false,
        });
    }

    let (start_naive, _) = parse_naive_datetime(&start.wall)?;
    let total_secs = dur.total_secs()?;

    if start.is_utc {
        let end_ts = start.utc_ts?.checked_add(total_secs)?;
        let end_dt = Utc.timestamp_opt(end_ts, 0).single()?.naive_utc();
        return Some(CalendarDateTimeValue {
            wall: end_dt.format("%Y-%m-%dT%H:%M:%S").to_string(),
            is_date: false,
            is_floating: false,
            is_utc: true,
            tzid: None,
            resolved_iana: Some("UTC".to_string()),
            utc_offset_secs: Some(0),
            utc_ts: Some(end_ts),
            timezone_unrecognized: false,
        });
    }

    if let Some(ref tzid) = start.tzid {
        if start.timezone_unrecognized {
            let end_naive = start_naive.checked_add_signed(Duration::seconds(total_secs))?;
            return Some(CalendarDateTimeValue {
                wall: end_naive.format("%Y-%m-%dT%H:%M:%S").to_string(),
                is_date: false,
                is_floating: false,
                is_utc: false,
                tzid: Some(tzid.clone()),
                resolved_iana: None,
                utc_offset_secs: None,
                utc_ts: None,
                timezone_unrecognized: true,
            });
        }

        // Per RFC 5545 §3.3.6: nominal day/week duration preserves wall-clock time across DST,
        // while hour/minute/second duration adds exact elapsed seconds.
        let base_utc = if dur.days > 0 {
            let shifted_naive = start_naive.checked_add_signed(Duration::days(dur.days))?;
            resolve_tzid_datetime(tzid, shifted_naive, vtimezones)?.utc_ts
        } else {
            start.utc_ts?
        };
        let end_utc = base_utc.checked_add(dur.time_secs)?;

        // Compute end wall-clock and end offset in the organizer's timezone.
        if let Some(iana_tz) = start
            .resolved_iana
            .as_deref()
            .and_then(lookup_iana_or_windows_name)
            && let Some((wall, offset, iana_name)) = utc_to_tz_wall_and_offset(&iana_tz, end_utc)
        {
            return Some(CalendarDateTimeValue {
                wall,
                is_date: false,
                is_floating: false,
                is_utc: false,
                tzid: Some(tzid.clone()),
                resolved_iana: iana_name,
                utc_offset_secs: Some(offset),
                utc_ts: Some(end_utc),
                timezone_unrecognized: false,
            });
        }

        // VTIMEZONE-only fallback (no matching IANA name): resolve wall-clock approximately
        // using start offset or re-evaluating in VTIMEZONE.
        let approx_naive = start_naive.checked_add_signed(Duration::seconds(total_secs))?;
        let re_resolved = resolve_tzid_datetime(tzid, approx_naive, vtimezones);
        let offset = re_resolved
            .as_ref()
            .map(|r| r.utc_offset_secs)
            .or(start.utc_offset_secs)?;
        let end_local = Utc
            .timestamp_opt(end_utc + i64::from(offset), 0)
            .single()?
            .naive_utc();
        return Some(CalendarDateTimeValue {
            wall: end_local.format("%Y-%m-%dT%H:%M:%S").to_string(),
            is_date: false,
            is_floating: false,
            is_utc: false,
            tzid: Some(tzid.clone()),
            resolved_iana: start.resolved_iana.clone(),
            utc_offset_secs: Some(offset),
            utc_ts: Some(end_utc),
            timezone_unrecognized: false,
        });
    }

    // Floating time
    let end_naive = start_naive.checked_add_signed(Duration::seconds(total_secs))?;
    Some(CalendarDateTimeValue {
        wall: end_naive.format("%Y-%m-%dT%H:%M:%S").to_string(),
        is_date: false,
        is_floating: true,
        is_utc: false,
        tzid: None,
        resolved_iana: None,
        utc_offset_secs: None,
        utc_ts: None,
        timezone_unrecognized: false,
    })
}

fn finalize_observance(raw: RawObservance) -> Option<VtzObservance> {
    let dtstart_str = raw.dtstart.as_deref()?;
    let (dtstart, _) = parse_naive_datetime(dtstart_str)?;
    let offset_from = parse_utc_offset_secs(raw.offset_from.as_deref()?)?;
    let offset_to = parse_utc_offset_secs(raw.offset_to.as_deref()?)?;
    let rrule = raw.rrule.as_deref().and_then(parse_vtz_rrule);
    let mut rdates = Vec::new();
    for rd in &raw.rdates {
        for tok in rd.split(',').take(32) {
            if let Some((dt, _)) = parse_naive_datetime(tok.trim()) {
                rdates.push(dt);
            }
        }
    }
    Some(VtzObservance {
        dtstart,
        offset_from,
        offset_to,
        rrule,
        rdates,
    })
}

fn build_event(
    raw: RawVEvent,
    method: CalendarMethod,
    vtimezones: &[VTimezoneDef],
    open_filename: String,
    attachment_part_index: Option<usize>,
    mime_part_index: Option<usize>,
) -> Option<CalendarEvent> {
    // Mandatory DTSTART check: missing or invalid DTSTART silently discards the VEVENT.
    let start = resolve_dt_field(raw.dtstart.as_ref()?, vtimezones)?;

    // Resolve DTEND or DURATION.
    let mut end = if let Some(ref dtend_field) = raw.dtend {
        resolve_dt_field(dtend_field, vtimezones)
    } else if let Some(ref dur_str) = raw.duration {
        parse_ics_duration(dur_str)
            .and_then(|dur| compute_end_from_duration(&start, dur, vtimezones))
    } else {
        None
    };

    // Guard against DTEND < DTSTART.
    if let Some(ref e) = end {
        if let (Some(st), Some(et)) = (start.utc_ts, e.utc_ts) {
            if et < st {
                end = None;
            }
        } else if start.is_date && e.is_date {
            if let (Some(sd), Some(ed)) = (parse_naive_date(&start.wall), parse_naive_date(&e.wall))
                && ed < sd
            {
                end = None;
            }
        } else if e.wall < start.wall && start.tzid == e.tzid && start.is_utc == e.is_utc {
            end = None;
        }
    }

    // Compute inclusive end date for all-day events (RFC 5545 DTEND is exclusive).
    let all_day_inclusive_end_date = if start.is_date {
        let start_d = parse_naive_date(&start.wall)?;
        let incl = match end.as_ref().and_then(|e| parse_naive_date(&e.wall)) {
            Some(end_d) if end_d > start_d => end_d.pred_opt().unwrap_or(start_d),
            _ => start_d,
        };
        Some(incl.format("%Y-%m-%d").to_string())
    } else {
        None
    };

    // Unescape and sanitize text fields.
    let summary_unescaped = raw
        .summary
        .as_deref()
        .map(unescape_ics_text)
        .unwrap_or_default();
    let summary = sanitize_single_line_text(&summary_unescaped, 200);

    let location_unescaped = raw.location.as_deref().map(unescape_ics_text);
    let location = location_unescaped
        .as_deref()
        .map(|s| sanitize_single_line_text(s, 240))
        .filter(|s| !s.is_empty());

    let description_unescaped = raw.description.as_deref().map(unescape_ics_text);
    // Keep description sanitized for URL scanning (max 16 KiB scanned for links).
    let description_for_links = description_unescaped
        .as_deref()
        .map(|s| sanitize_multiline_text(s, 16_384));

    let join_link = extract_best_join_link(
        &raw.teams_urls,
        &raw.google_confs,
        &raw.conferences,
        &raw.urls,
        location.as_deref(),
        description_for_links.as_deref(),
    );

    let uid = raw
        .uid
        .as_deref()
        .map(|s| sanitize_single_line_text(s, 256))
        .filter(|s| !s.is_empty());

    let status = raw.status.as_deref().and_then(parse_calendar_status);
    let sequence = raw.sequence.unwrap_or(0).max(0);
    let dtstamp_ts = raw.dtstamp.as_deref().and_then(parse_dtstamp_utc_ts);
    let recurrence: Option<CalendarRecurrence> = raw.rrule.as_deref().and_then(parse_rrule);

    let recurrence_id = raw.recurrence_id.as_ref().and_then(|rid| {
        resolve_dt_field(rid, vtimezones).map(|dt| {
            if let Some(ts) = dt.utc_ts {
                format!("utc:{ts}")
            } else {
                dt.wall
            }
        })
    });

    Some(CalendarEvent {
        uid,
        method,
        status,
        sequence,
        dtstamp_ts,
        summary,
        start,
        end,
        all_day_inclusive_end_date,
        location,
        join_link,
        organizer: raw.organizer,
        attendees: raw.attendees,
        total_attendees: raw.total_attendees,
        recurrence,
        recurrence_id,
        override_occurrences_count: 0,
        additional_events_count: 0,
        open_filename,
        attachment_part_index,
        mime_part_index,
        superseded_by: None,
    })
}

/// Parse raw `.ics` bytes into all valid `CalendarEvent`s found inside the `VCALENDAR`.
/// Strictly bounded at 256 KiB and O(N) time; returns empty Vec on oversized, malformed,
/// or DTSTART-less input.
pub(crate) fn parse_ics_all_events(
    raw_bytes: &[u8],
    charset_hint: Option<&str>,
    mime_method_hint: Option<&str>,
    open_filename: &str,
    attachment_part_index: Option<usize>,
    mime_part_index: Option<usize>,
) -> Vec<CalendarEvent> {
    let Some(text) = unfold_and_decode_ics(raw_bytes, charset_hint) else {
        return Vec::new();
    };

    let mut stack: Vec<ComponentKind> = Vec::with_capacity(8);
    let mut saw_vcalendar = false;
    let mut cal_method: Option<CalendarMethod> = None;
    let mut vtimezones: Vec<VTimezoneDef> = Vec::new();
    let mut raw_events: Vec<RawVEvent> = Vec::new();

    let mut cur_event: Option<RawVEvent> = None;
    let mut cur_vtz: Option<RawVTimezone> = None;
    let mut cur_obs: Option<RawObservance> = None;

    for (line_idx, raw_line) in text.split('\n').enumerate() {
        if line_idx >= MAX_ICS_LINES {
            break;
        }
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let Some(cl) = parse_content_line(line) else {
            continue;
        };

        if cl.name == "BEGIN" {
            let kind = match cl.value.trim().to_ascii_uppercase().as_str() {
                "VCALENDAR" => {
                    saw_vcalendar = true;
                    ComponentKind::VCalendar
                }
                "VEVENT" => ComponentKind::VEvent,
                "VTIMEZONE" => ComponentKind::VTimezone,
                "STANDARD" => ComponentKind::Standard,
                "DAYLIGHT" => ComponentKind::Daylight,
                "VALARM" => ComponentKind::VAlarm,
                _ => ComponentKind::Other,
            };
            if stack.len() < 16 {
                stack.push(kind);
            } else {
                continue;
            }
            match kind {
                ComponentKind::VEvent if raw_events.len() < MAX_VEVENTS => {
                    if stack.len() == 2 && stack[0] == ComponentKind::VCalendar {
                        cur_event = Some(RawVEvent::default());
                    }
                }
                ComponentKind::VTimezone if vtimezones.len() < MAX_VTIMEZONES => {
                    if stack.len() == 2 && stack[0] == ComponentKind::VCalendar {
                        cur_vtz = Some(RawVTimezone::default());
                    }
                }
                ComponentKind::Standard | ComponentKind::Daylight
                    if cur_vtz.is_some() && stack.len() == 3 =>
                {
                    cur_obs = Some(RawObservance::default());
                }
                _ => {}
            }
            continue;
        }

        if cl.name == "END" {
            let end_kind = match cl.value.trim().to_ascii_uppercase().as_str() {
                "VCALENDAR" => ComponentKind::VCalendar,
                "VEVENT" => ComponentKind::VEvent,
                "VTIMEZONE" => ComponentKind::VTimezone,
                "STANDARD" => ComponentKind::Standard,
                "DAYLIGHT" => ComponentKind::Daylight,
                "VALARM" => ComponentKind::VAlarm,
                _ => ComponentKind::Other,
            };
            if stack.last().copied() == Some(end_kind) {
                stack.pop();
            } else if let Some(pos) = stack.iter().rposition(|&k| k == end_kind) {
                stack.truncate(pos);
            }
            match end_kind {
                ComponentKind::VEvent => {
                    if let Some(ev) = cur_event.take() {
                        raw_events.push(ev);
                    }
                }
                ComponentKind::Standard | ComponentKind::Daylight => {
                    if let Some(obs) = cur_obs.take().and_then(finalize_observance)
                        && let Some(ref mut vtz) = cur_vtz
                        && vtz.observances.len() < 32
                    {
                        vtz.observances.push(obs);
                    }
                }
                ComponentKind::VTimezone => {
                    if let Some(vtz) = cur_vtz.take()
                        && let Some(tzid) = vtz.tzid
                        && !tzid.is_empty()
                        && !vtz.observances.is_empty()
                    {
                        vtimezones.push(VTimezoneDef {
                            tzid,
                            observances: vtz.observances,
                        });
                    }
                }
                _ => {}
            }
            continue;
        }

        let current = stack.last().copied();
        match current {
            Some(ComponentKind::VCalendar) => {
                if cl.name == "METHOD" && cal_method.is_none() {
                    cal_method = Some(parse_calendar_method(cl.value));
                }
            }
            Some(ComponentKind::VTimezone) => {
                if let Some(ref mut vtz) = cur_vtz
                    && cl.name == "TZID"
                    && vtz.tzid.is_none()
                {
                    let cleaned = sanitize_single_line_text(cl.value, 120);
                    if !cleaned.is_empty() {
                        vtz.tzid = Some(cleaned);
                    }
                }
            }
            Some(ComponentKind::Standard | ComponentKind::Daylight) => {
                if let Some(ref mut obs) = cur_obs {
                    match cl.name.as_str() {
                        "DTSTART" if obs.dtstart.is_none() => {
                            obs.dtstart = Some(cl.value.trim().to_string());
                        }
                        "TZOFFSETFROM" if obs.offset_from.is_none() => {
                            obs.offset_from = Some(cl.value.trim().to_string());
                        }
                        "TZOFFSETTO" if obs.offset_to.is_none() => {
                            obs.offset_to = Some(cl.value.trim().to_string());
                        }
                        "RRULE" if obs.rrule.is_none() => {
                            obs.rrule = Some(cl.value.trim().to_string());
                        }
                        "RDATE" if obs.rdates.len() < 32 => {
                            obs.rdates.push(cl.value.trim().to_string());
                        }
                        _ => {}
                    }
                }
            }
            Some(ComponentKind::VEvent) => {
                // Strictly ignore anything inside nested components like VALARM.
                if let Some(ref mut ev) = cur_event {
                    match cl.name.as_str() {
                        "UID" if ev.uid.is_none() => ev.uid = Some(cl.value.trim().to_string()),
                        "SUMMARY" if ev.summary.is_none() => {
                            ev.summary = Some(cl.value.to_string());
                        }
                        "DESCRIPTION" if ev.description.is_none() => {
                            ev.description = Some(cl.value.to_string());
                        }
                        "LOCATION" if ev.location.is_none() => {
                            ev.location = Some(cl.value.to_string());
                        }
                        "STATUS" if ev.status.is_none() => {
                            ev.status = Some(cl.value.trim().to_string());
                        }
                        "SEQUENCE" if ev.sequence.is_none() => {
                            if let Ok(seq) = cl.value.trim().parse::<i64>() {
                                ev.sequence = Some(seq);
                            }
                        }
                        "DTSTAMP" if ev.dtstamp.is_none() => {
                            ev.dtstamp = Some(cl.value.trim().to_string());
                        }
                        "DTSTART" if ev.dtstart.is_none() => {
                            ev.dtstart = Some(RawDateTimeField {
                                value: cl.value.trim().to_string(),
                                tzid: cl.param("TZID").map(str::to_string),
                                value_type: cl.param("VALUE").map(str::to_string),
                            });
                        }
                        "DTEND" if ev.dtend.is_none() => {
                            ev.dtend = Some(RawDateTimeField {
                                value: cl.value.trim().to_string(),
                                tzid: cl.param("TZID").map(str::to_string),
                                value_type: cl.param("VALUE").map(str::to_string),
                            });
                        }
                        "DURATION" if ev.duration.is_none() => {
                            ev.duration = Some(cl.value.trim().to_string());
                        }
                        "RECURRENCE-ID" if ev.recurrence_id.is_none() => {
                            ev.recurrence_id = Some(RawDateTimeField {
                                value: cl.value.trim().to_string(),
                                tzid: cl.param("TZID").map(str::to_string),
                                value_type: cl.param("VALUE").map(str::to_string),
                            });
                        }
                        "RRULE" if ev.rrule.is_none() => {
                            ev.rrule = Some(cl.value.trim().to_string());
                        }
                        "ORGANIZER" if ev.organizer.is_none() => {
                            ev.organizer = parse_person(&cl, false);
                        }
                        "ATTENDEE" => {
                            if let Some(person) = parse_person(&cl, true) {
                                if ev.total_attendees < MAX_COUNTED_ATTENDEES {
                                    ev.total_attendees += 1;
                                }
                                if ev.attendees.len() < MAX_STORED_ATTENDEES {
                                    ev.attendees.push(person);
                                }
                            }
                        }
                        "X-MICROSOFT-SKYPETEAMSMEETINGURL" if ev.teams_urls.len() < 4 => {
                            ev.teams_urls.push(cl.value.trim().to_string());
                        }
                        "X-GOOGLE-CONFERENCE" if ev.google_confs.len() < 4 => {
                            ev.google_confs.push(cl.value.trim().to_string());
                        }
                        "CONFERENCE" if ev.conferences.len() < 4 => {
                            ev.conferences.push(cl.value.trim().to_string());
                        }
                        "URL" if ev.urls.len() < 4 => {
                            ev.urls.push(cl.value.trim().to_string());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    // Ignore unclosed VEVENT if VCALENDAR was never seen.
    if !saw_vcalendar {
        return Vec::new();
    }

    let effective_method = cal_method
        .or_else(|| mime_method_hint.map(parse_calendar_method))
        .unwrap_or(CalendarMethod::Publish);

    // Deduplicate identical VEVENTs inside the same file by identity key.
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for raw_ev in raw_events {
        if let Some(ev) = build_event(
            raw_ev,
            effective_method,
            &vtimezones,
            open_filename.to_string(),
            attachment_part_index,
            mime_part_index,
        ) {
            let key = event_dedup_key(&ev);
            if seen_keys.insert(key) {
                out.push(ev);
            }
        }
    }
    let _ = is_bidi_or_control_char;
    out
}

pub(crate) fn event_dedup_key(ev: &CalendarEvent) -> String {
    format!(
        "{}|{}|{:?}|{:?}|{}|{}|{}",
        ev.uid.as_deref().unwrap_or("").to_ascii_lowercase(),
        ev.recurrence_id.as_deref().unwrap_or(""),
        ev.method,
        ev.status,
        ev.sequence,
        ev.start.utc_ts.map(|t| t.to_string()).unwrap_or_else(|| ev.start.wall.clone()),
        ev.summary
    )
}

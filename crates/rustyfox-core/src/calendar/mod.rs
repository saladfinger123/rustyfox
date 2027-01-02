//! Bounded, pure-Rust RFC 5545 (iCalendar) parser and `.eml` meeting-invite extractor.
//!
//! Supports both standard `.ics` attachments and unnamed `text/calendar` parts inside
//! `multipart/alternative` (Outlook / Teams / Google Calendar / Tencent Meeting / Feishu),
//! deduplicating identical payloads, resolving `VTIMEZONE` / IANA / Windows timezones,
//! extracting strict `https://` meeting join links, and enforcing a 256 KiB per-file limit.

mod links;
mod parser;
mod rrule;
mod tz;

use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use mail_parser::{Encoding, Message, MessageParser, MessagePart, MimeHeaders, PartType};
use serde::{Deserialize, Serialize};

use crate::{
    mime::{decode_rfc2047_header, sanitize_windows_filename},
    model::AttachmentMeta,
};

/// Hard per-file size limit for `.ics` / `text/calendar` parsing (256 KiB).
pub const MAX_ICS_BYTES: usize = 256 * 1024;

/// Default safe filename used when opening an unnamed `text/calendar` MIME part.
pub const DEFAULT_CALENDAR_FILENAME: &str = "invite.ics";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CalendarMethod {
    Request,
    Cancel,
    Reply,
    Publish,
    Other,
}

impl CalendarMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Cancel => "cancel",
            Self::Reply => "reply",
            Self::Publish => "publish",
            Self::Other => "other",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CalendarStatus {
    Confirmed,
    Tentative,
    Cancelled,
}

impl CalendarStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Tentative => "tentative",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CalendarPartStat {
    Accepted,
    Declined,
    Tentative,
    NeedsAction,
    Delegated,
    Unknown,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CalendarAttendeeRole {
    Chair,
    Required,
    Optional,
    NonParticipant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct CalendarPerson {
    pub name: Option<String>,
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<CalendarAttendeeRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partstat: Option<CalendarPartStat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct CalendarDateTimeValue {
    /// Original wall-clock value (`"YYYY-MM-DD"` when `is_date`, else `"YYYY-MM-DDTHH:MM:SS"`).
    pub wall: String,
    pub is_date: bool,
    pub is_floating: bool,
    pub is_utc: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tzid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_iana: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_secs: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ts: Option<i64>,
    pub timezone_unrecognized: bool,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CalendarRecurrenceFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct CalendarRecurrence {
    pub freq: CalendarRecurrenceFreq,
    pub interval: u32,
    #[serde(default)]
    pub by_day: Vec<String>,
    #[serde(default)]
    pub by_month_day: Vec<i32>,
    #[serde(default)]
    pub by_month: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_utc_ts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wkst: Option<String>,
    pub is_complex: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct CalendarJoinLink {
    pub url: String,
    pub domain: String,
    pub is_known_provider: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSupersedingKind {
    Updated,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct CalendarSupersedingInfo {
    pub message_id: String,
    pub kind: CalendarSupersedingKind,
    pub subject: String,
    pub date_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema)]
pub struct CalendarEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub method: CalendarMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<CalendarStatus>,
    pub sequence: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dtstamp_ts: Option<i64>,
    pub summary: String,
    pub start: CalendarDateTimeValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<CalendarDateTimeValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_day_inclusive_end_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_link: Option<CalendarJoinLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer: Option<CalendarPerson>,
    #[serde(default)]
    pub attendees: Vec<CalendarPerson>,
    pub total_attendees: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence: Option<CalendarRecurrence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence_id: Option<String>,
    /// Number of same-UID `RECURRENCE-ID` single-occurrence overrides accompanying the master event.
    #[serde(default)]
    pub override_occurrences_count: u32,
    /// Number of additional unrelated (different-UID) `VEVENT`s in the same message.
    pub additional_events_count: u32,
    pub open_filename: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment_part_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_part_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<CalendarSupersedingInfo>,
}

impl CalendarEvent {
    pub fn is_cancelled(&self) -> bool {
        self.method == CalendarMethod::Cancel || self.status == Some(CalendarStatus::Cancelled)
    }
}

/// Returns `true` when `ch` is a Unicode bidirectional override/isolate control character or
/// unsafe non-printing control character (excluding `\n` and `\t`).
pub(crate) fn is_bidi_or_control_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{0000}'..='\u{0008}'
            | '\u{000B}'..='\u{001F}'
            | '\u{007F}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Strip bidi & control characters, collapse whitespace into single spaces, and truncate
/// safely on Unicode `char` boundaries.
pub(crate) fn sanitize_single_line_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars.saturating_mul(3)));
    let mut char_count = 0usize;
    let mut prev_space = true;

    for ch in raw.chars() {
        if is_bidi_or_control_char(ch) {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && char_count < max_chars {
                out.push(' ');
                char_count += 1;
                prev_space = true;
            }
            continue;
        }
        if char_count >= max_chars {
            break;
        }
        out.push(ch);
        char_count += 1;
        prev_space = false;
    }

    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Strip bidi & control characters while preserving newlines, truncating safely on `char` boundaries.
pub(crate) fn sanitize_multiline_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars.saturating_mul(3)));
    let mut char_count = 0usize;
    for ch in raw.chars() {
        if ch == '\r' || is_bidi_or_control_char(ch) {
            continue;
        }
        if char_count >= max_chars {
            break;
        }
        out.push(ch);
        char_count += 1;
    }
    out
}

/// Returns `true` when an `AttachmentMeta` represents a calendar invite (`.ics` / `text/calendar` / `application/ics`).
pub fn is_calendar_attachment_meta(att: &AttachmentMeta) -> bool {
    is_calendar_part_type(&att.content_type, Some(&att.filename))
}

fn is_calendar_part_type(content_type: &str, filename: Option<&str>) -> bool {
    let media = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if media == "text/calendar" || media == "application/ics" {
        return true;
    }
    if let Some(name) = filename {
        let lower = name.trim().to_ascii_lowercase();
        if lower.ends_with(".ics") {
            return true;
        }
    }
    false
}

/// Normalize a safe `.ics` filename for opening in the system calendar app.
pub fn normalize_calendar_open_filename(raw_name: Option<&str>) -> String {
    let Some(name) = raw_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT_CALENDAR_FILENAME.to_string();
    };
    let lower = name.to_ascii_lowercase();
    // Auto-generated placeholder names from BODYSTRUCTURE (`attachment_0.calendar`) -> `invite.ics`.
    if lower.starts_with("attachment_") && (lower.ends_with(".calendar") || !lower.ends_with(".ics")) {
        return DEFAULT_CALENDAR_FILENAME.to_string();
    }
    let safe = sanitize_windows_filename(name);
    if safe.is_empty() || safe == "attachment" {
        return DEFAULT_CALENDAR_FILENAME.to_string();
    }
    if safe.to_ascii_lowercase().ends_with(".ics") {
        safe
    } else if let Some(stem) = safe.strip_suffix(".calendar") {
        sanitize_windows_filename(&format!("{stem}.ics"))
    } else {
        sanitize_windows_filename(&format!("{safe}.ics"))
    }
}

/// Decode raw transfer-encoded bytes for a MIME part directly from `raw_eml` without running
/// `mail-parser`'s premature UTF-8 charset conversion (so mid-character folds and GB18030
/// remain intact for `unfold_and_decode_ics`).
fn extract_raw_part_bytes(raw_eml: &[u8], part: &MessagePart<'_>) -> Option<Vec<u8>> {
    let start = part.offset_body as usize;
    let end = part.offset_end as usize;
    if start < end && end <= raw_eml.len() {
        let raw_slice = &raw_eml[start..end];
        match part.encoding {
            Encoding::Base64 => {
                // Reject blatantly oversized base64 before allocating full decode buffer.
                if raw_slice.len() > MAX_ICS_BYTES * 2 {
                    return None;
                }
                let compact: Vec<u8> = raw_slice
                    .iter()
                    .copied()
                    .filter(|b| !b.is_ascii_whitespace())
                    .collect();
                if let Ok(decoded) = STANDARD.decode(&compact) {
                    return (decoded.len() <= MAX_ICS_BYTES).then_some(decoded);
                }
                if let Ok(decoded) = base64::engine::general_purpose::STANDARD_NO_PAD
                    .decode(compact.trim_ascii_end())
                {
                    return (decoded.len() <= MAX_ICS_BYTES).then_some(decoded);
                }
            }
            Encoding::QuotedPrintable => {
                if raw_slice.len() > MAX_ICS_BYTES * 4 {
                    return None;
                }
                let decoded = decode_quoted_printable(raw_slice);
                return (decoded.len() <= MAX_ICS_BYTES).then_some(decoded);
            }
            Encoding::None => {
                return (raw_slice.len() <= MAX_ICS_BYTES).then(|| raw_slice.to_vec());
            }
        }
    }

    // Fallback to mail-parser's decoded payload (e.g. Binary parts).
    let bytes = match &part.body {
        PartType::Binary(cow) | PartType::InlineBinary(cow) => cow.as_ref(),
        PartType::Text(cow) | PartType::Html(cow) => cow.as_bytes(),
        _ => return None,
    };
    (bytes.len() <= MAX_ICS_BYTES).then(|| bytes.to_vec())
}

fn decode_quoted_printable(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len().min(MAX_ICS_BYTES + 1));
    let mut i = 0usize;
    while i < input.len() {
        if out.len() > MAX_ICS_BYTES {
            return out;
        }
        if input[i] == b'=' {
            if i + 2 < input.len() && input[i + 1] == b'\r' && input[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 1 < input.len() && input[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < input.len()
                && let (Some(h), Some(l)) = (
                    (input[i + 1] as char).to_digit(16),
                    (input[i + 2] as char).to_digit(16),
                )
            {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn select_primary_and_count_related(
    candidates: Vec<(CalendarEvent, bool)>,
) -> Option<CalendarEvent> {
    if candidates.is_empty() {
        return None;
    }

    // Deduplicate identical events across parts/files while preserving encounter order
    // and upgrading duplicates that carry an explicit `.ics` filename or richer metadata.
    let mut deduped: Vec<(String, CalendarEvent, bool)> = Vec::new();
    let mut key_to_idx: HashMap<String, usize> = HashMap::new();
    for (ev, has_explicit_name) in candidates {
        let key = parser::event_dedup_key(&ev);
        if let Some(&existing_idx) = key_to_idx.get(&key) {
            let (_, cur, cur_named) = &mut deduped[existing_idx];
            let richer = (!*cur_named && has_explicit_name)
                || (ev.attendees.len() > cur.attendees.len())
                || (cur.join_link.is_none() && ev.join_link.is_some());
            if richer {
                *cur = ev;
                *cur_named = has_explicit_name;
            }
        } else {
            let idx = deduped.len();
            key_to_idx.insert(key.clone(), idx);
            deduped.push((key, ev, has_explicit_name));
        }
    }

    if deduped.is_empty() {
        return None;
    }

    // If the first event is a `RECURRENCE-ID` override and a master event (`recurrence_id: None`)
    // sharing the same non-empty `UID` is present, display the master event as primary.
    let mut primary_idx = 0usize;
    if deduped[0].1.recurrence_id.is_some()
        && let Some(first_uid) = deduped[0].1.uid.as_deref().filter(|s| !s.is_empty())
        && let Some(master_idx) = deduped.iter().position(|(_, e, _)| {
            e.recurrence_id.is_none() && e.uid.as_deref() == Some(first_uid)
        })
    {
        primary_idx = master_idx;
    }

    let primary_uid = deduped[primary_idx]
        .1
        .uid
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut override_occurrences_count = 0u32;
    let mut additional_events_count = 0u32;
    for (idx, (_, ev, _)) in deduped.iter().enumerate() {
        if idx == primary_idx {
            continue;
        }
        let same_uid = primary_uid.as_deref().is_some()
            && ev.uid.as_deref().filter(|s| !s.is_empty()) == primary_uid.as_deref();
        if same_uid {
            if ev.recurrence_id.is_some() {
                override_occurrences_count += 1;
            }
        } else {
            additional_events_count += 1;
        }
    }

    let mut primary = deduped.swap_remove(primary_idx).1;
    primary.override_occurrences_count = override_occurrences_count;
    primary.additional_events_count = additional_events_count;
    Some(primary)
}

/// Parse standalone `.ics` bytes (e.g. fetched on-demand for a `body_only` message) into
/// a single primary `CalendarEvent` (distinguishing same-UID `RECURRENCE-ID` overrides from
/// unrelated different-UID `VEVENT`s). Returns `None` on oversized (>256 KiB), malformed, or
/// DTSTART-less input.
pub fn parse_ics_bytes(
    raw_ics: &[u8],
    charset_hint: Option<&str>,
    mime_method_hint: Option<&str>,
    filename_hint: Option<&str>,
    attachment_part_index: Option<usize>,
) -> Option<CalendarEvent> {
    let open_filename = normalize_calendar_open_filename(filename_hint);
    let has_explicit_name = filename_hint
        .is_some_and(|n| n.trim().to_ascii_lowercase().ends_with(".ics"));
    let events = parser::parse_ics_all_events(
        raw_ics,
        charset_hint,
        mime_method_hint,
        &open_filename,
        attachment_part_index,
        None,
    );
    select_primary_and_count_related(
        events
            .into_iter()
            .map(|ev| (ev, has_explicit_name))
            .collect(),
    )
}

struct CandidateCalendarPart {
    mime_part_index: usize,
    attachment_part_index: Option<usize>,
    filename: Option<String>,
    open_filename: String,
    charset: Option<String>,
    method_hint: Option<String>,
    raw_bytes: Vec<u8>,
}

fn collect_calendar_parts(raw_eml: &[u8], msg: &Message<'_>) -> Vec<CandidateCalendarPart> {
    let mut out = Vec::new();
    for (part_idx, part) in msg.parts.iter().enumerate() {
        if matches!(part.body, PartType::Multipart(_) | PartType::Message(_)) {
            continue;
        }
        let content_type = part
            .content_type()
            .map(|ct| match ct.subtype() {
                Some(sub) => format!("{}/{sub}", ct.ctype()),
                None => ct.ctype().to_string(),
            })
            .unwrap_or_default();
        let filename = part.attachment_name().map(decode_rfc2047_header);
        if !is_calendar_part_type(&content_type, filename.as_deref()) {
            continue;
        }
        let Some(raw_bytes) = extract_raw_part_bytes(raw_eml, part) else {
            continue;
        };
        if raw_bytes.is_empty() || raw_bytes.len() > MAX_ICS_BYTES {
            continue;
        }
        let charset = part
            .content_type()
            .and_then(|ct| ct.attribute("charset"))
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty());
        let method_hint = part
            .content_type()
            .and_then(|ct| ct.attribute("method"))
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty());
        let attachment_part_index = msg
            .attachments
            .iter()
            .position(|&att_part_id| att_part_id as usize == part_idx);
        let open_filename = normalize_calendar_open_filename(filename.as_deref());
        out.push(CandidateCalendarPart {
            mime_part_index: part_idx,
            attachment_part_index,
            filename,
            open_filename,
            charset,
            method_hint,
            raw_bytes,
        });
    }
    out
}

/// Fast pre-check before parsing raw `.eml` bytes during bulk ingest.
/// Returns `true` if `raw_eml` plausibly contains an iCalendar MIME part or `.ics` attachment.
pub fn raw_eml_may_contain_calendar(raw_eml: &[u8]) -> bool {
    contains_ascii_icase(raw_eml, b"text/calendar")
        || contains_ascii_icase(raw_eml, b"application/ics")
        || contains_ascii_icase(raw_eml, b".ics")
        || contains_ascii_icase(raw_eml, b"BEGIN:VCALENDAR")
}

fn contains_ascii_icase(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let first_lo = needle[0].to_ascii_lowercase();
    let first_hi = needle[0].to_ascii_uppercase();
    let limit = haystack.len() - needle.len();
    let mut i = 0usize;
    while i <= limit {
        let b = haystack[i];
        if (b == first_lo || b == first_hi)
            && haystack[i..i + needle.len()].eq_ignore_ascii_case(needle)
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Extract the primary deduplicated `CalendarEvent` from a raw RFC 5322 `.eml` message.
///
/// Inspects both explicit `.ics` attachments and unnamed `text/calendar` parts inside
/// `multipart/alternative`. When both carry the same event, deduplicates into one card
/// (preferring a named `.ics` attachment if otherwise equal). When multiple unrelated
/// `VEVENT`s exist, returns the first and populates `additional_events_count`.
pub fn extract_calendar_from_eml(raw_eml: &[u8]) -> Option<CalendarEvent> {
    if !raw_eml_may_contain_calendar(raw_eml) {
        return None;
    }
    let msg = MessageParser::default().parse(raw_eml)?;
    let parts = collect_calendar_parts(raw_eml, &msg);
    if parts.is_empty() {
        return None;
    }

    let mut candidates: Vec<(CalendarEvent, bool)> = Vec::new();
    for part in parts {
        let has_explicit_name = part
            .filename
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics"));
        let events = parser::parse_ics_all_events(
            &part.raw_bytes,
            part.charset.as_deref(),
            part.method_hint.as_deref(),
            &part.open_filename,
            part.attachment_part_index,
            Some(part.mime_part_index),
        );
        for ev in events {
            candidates.push((ev, has_explicit_name));
        }
    }

    select_primary_and_count_related(candidates)
}

/// Extract the raw `.ics` bytes and safe `.ics` filename for opening a message's calendar invite
/// in the system default calendar application. Works for both `.ics` attachments and unnamed
/// `multipart/alternative` `text/calendar` parts.
pub fn extract_calendar_part_bytes_from_eml(raw_eml: &[u8]) -> Option<(String, Vec<u8>)> {
    if !raw_eml_may_contain_calendar(raw_eml) {
        return None;
    }
    let msg = MessageParser::default().parse(raw_eml)?;
    let parts = collect_calendar_parts(raw_eml, &msg);
    if parts.is_empty() {
        return None;
    }

    // Match the same selection logic as `extract_calendar_from_eml` so we open the exact
    // valid calendar part shown on the card.
    let mut best: Option<(String, Vec<u8>, bool)> = None;
    for part in parts {
        let has_explicit_name = part
            .filename
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics"));
        let events = parser::parse_ics_all_events(
            &part.raw_bytes,
            part.charset.as_deref(),
            part.method_hint.as_deref(),
            &part.open_filename,
            part.attachment_part_index,
            Some(part.mime_part_index),
        );
        if events.is_empty() {
            continue;
        }
        match best {
            None => best = Some((part.open_filename, part.raw_bytes, has_explicit_name)),
            Some((_, _, false)) if has_explicit_name => {
                best = Some((part.open_filename, part.raw_bytes, true));
            }
            _ => {}
        }
    }

    best.map(|(name, bytes, _)| (name, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn parses_outlook_teams_multipart_alternative_without_filename() {
        let raw_eml = concat!(
            "From: Alice Chen <alice@corp.example.org>\r\n",
            "To: Bob Li <bob@corp.example.org>\r\n",
            "Subject: Weekly Architecture Sync\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/alternative; boundary=\"B_OUTLOOK\"\r\n\r\n",
            "--B_OUTLOOK\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "Please join our weekly sync.\r\n",
            "--B_OUTLOOK\r\n",
            "Content-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n",
            "BEGIN:VCALENDAR\r\n",
            "PRODID:-//Example Corp//Mail 1.0//EN\r\n",
            "VERSION:2.0\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:outlook-sync-001@corp.example.org\r\n",
            "SEQUENCE:0\r\n",
            "DTSTAMP:20260105T080000Z\r\n",
            "DTSTART;TZID=\"China Standard Time\":20260106T140000\r\n",
            "DTEND;TZID=\"China Standard Time\":20260106T150000\r\n",
            "SUMMARY:Weekly Architecture Sync\r\n",
            "LOCATION:Microsoft Teams Meeting\r\n",
            "X-MICROSOFT-SKYPETEAMSMEETINGURL:https://teams.microsoft.com/l/meetup-join/19%3ameeting_demo/0\r\n",
            "ORGANIZER;CN=\"Alice Chen\":mailto:alice@corp.example.org\r\n",
            "ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;CN=\"Bob Li\":mailto:bob@corp.example.org\r\n",
            "ATTENDEE;ROLE=OPT-PARTICIPANT;PARTSTAT=ACCEPTED;CN=\"Carol Wu\":mailto:carol@corp.example.org\r\n",
            "STATUS:CONFIRMED\r\n",
            "BEGIN:VALARM\r\n",
            "ACTION:DISPLAY\r\n",
            "DESCRIPTION:Reminder\r\n",
            "SUMMARY:Alarm Summary Should Not Overwrite Event\r\n",
            "TRIGGER:-PT15M\r\n",
            "END:VALARM\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
            "--B_OUTLOOK--\r\n"
        )
        .as_bytes();

        let ev = extract_calendar_from_eml(raw_eml).expect("outlook invite");
        assert_eq!(ev.method, CalendarMethod::Request);
        assert_eq!(ev.summary, "Weekly Architecture Sync");
        assert_eq!(ev.uid.as_deref(), Some("outlook-sync-001@corp.example.org"));
        assert_eq!(ev.start.resolved_iana.as_deref(), Some("Asia/Shanghai"));
        assert_eq!(ev.start.utc_offset_secs, Some(8 * 3600));
        // 2026-01-06 14:00:00 +08:00 == 2026-01-06 06:00:00 UTC
        assert_eq!(ev.start.utc_ts, Some(1_767_679_200));
        assert_eq!(ev.end.as_ref().and_then(|e| e.utc_ts), Some(1_767_682_800));
        assert_eq!(ev.open_filename, "invite.ics");
        assert_eq!(ev.total_attendees, 2);
        let link = ev.join_link.expect("teams join link");
        assert!(link.is_known_provider);
        assert_eq!(link.provider.as_deref(), Some("teams"));
        assert_eq!(link.domain, "teams.microsoft.com");

        let (open_name, bytes) =
            extract_calendar_part_bytes_from_eml(raw_eml).expect("raw part bytes");
        assert_eq!(open_name, "invite.ics");
        assert!(String::from_utf8_lossy(&bytes).contains("BEGIN:VCALENDAR"));
    }

    #[test]
    fn deduplicates_identical_inline_and_attachment_ics() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:google-dup-001@calendar.example.org\r\n",
            "DTSTAMP:20260105T090000Z\r\n",
            "DTSTART:20260108T090000Z\r\n",
            "DTEND:20260108T100000Z\r\n",
            "SUMMARY:Design Review\r\n",
            "X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\n",
            "ORGANIZER;CN=Dana:mailto:dana@example.org\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let raw_eml = format!(
            "From: calendar-notification@example.org\r\n\
             To: user@example.org\r\n\
             Subject: Invitation: Design Review\r\n\
             MIME-Version: 1.0\r\n\
             Content-Type: multipart/mixed; boundary=\"MIX\"\r\n\r\n\
             --MIX\r\n\
             Content-Type: multipart/alternative; boundary=\"ALT\"\r\n\r\n\
             --ALT\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n\
             Google Calendar invite.\r\n\
             --ALT\r\n\
             Content-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n\
             {ics}\
             --ALT--\r\n\
             --MIX\r\n\
             Content-Type: application/ics; name=\"invite.ics\"\r\n\
             Content-Disposition: attachment; filename=\"invite.ics\"\r\n\r\n\
             {ics}\
             --MIX--\r\n"
        );

        let ev = extract_calendar_from_eml(raw_eml.as_bytes()).expect("google invite");
        assert_eq!(ev.additional_events_count, 0);
        assert_eq!(ev.open_filename, "invite.ics");
        assert_eq!(ev.join_link.as_ref().and_then(|l| l.provider.as_deref()), Some("meet"));
    }

    #[test]
    fn parses_tencent_meeting_and_feishu_styles() {
        let tencent_ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:tm-9001@example.org\r\n",
            "DTSTAMP:20260201T020000Z\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260210T100000\r\n",
            "DURATION:PT45M\r\n",
            "SUMMARY:季度项目进度同步\\, 第一阶段\r\n",
            "LOCATION:腾讯会议线上房间\r\n",
            "DESCRIPTION:点击链接入会：https://meeting.tencent.com/dm/demoRoom123\\n会议号：000-000-000\r\n",
            "ORGANIZER;CN=王五:mailto:wangwu@example.org\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let tm = parse_ics_bytes(tencent_ics.as_bytes(), None, None, Some("meeting.ics"), Some(0))
            .expect("tencent invite");
        assert_eq!(tm.summary, "季度项目进度同步, 第一阶段");
        assert_eq!(tm.start.resolved_iana.as_deref(), Some("Asia/Shanghai"));
        let dur_diff = tm.end.as_ref().unwrap().utc_ts.unwrap() - tm.start.utc_ts.unwrap();
        assert_eq!(dur_diff, 45 * 60);
        let link = tm.join_link.expect("tencent link");
        assert!(link.is_known_provider);
        assert_eq!(link.provider.as_deref(), Some("tencent"));
        assert_eq!(link.url, "https://meeting.tencent.com/dm/demoRoom123");

        let feishu_ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:fs-888@example.org\r\n",
            "DTSTAMP:20260201T030000Z\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260212T153000\r\n",
            "DTEND;TZID=Asia/Shanghai:20260212T163000\r\n",
            "SUMMARY:产品评审会\r\n",
            "CONFERENCE;VALUE=URI;FEATURE=VIDEO:https://vc.feishu.cn/j/123456789\r\n",
            "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=TU,TH;COUNT=10\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let fs = parse_ics_bytes(feishu_ics.as_bytes(), None, None, None, None).expect("feishu");
        let fs_link = fs.join_link.expect("feishu link");
        assert!(fs_link.is_known_provider);
        assert_eq!(fs_link.provider.as_deref(), Some("feishu"));
        let rr = fs.recurrence.expect("rrule");
        assert_eq!(rr.freq, CalendarRecurrenceFreq::Weekly);
        assert_eq!(rr.by_day, vec!["TU", "TH"]);
        assert_eq!(rr.count, Some(10));
        assert!(!rr.is_complex);
    }

    #[test]
    fn handles_time_matrix_utc_iana_windows_vtimezone_floating_allday_crossday_dst_and_unknown() {
        // 1. All-day exclusive end (3-day event: Jan 6..Jan 9 -> inclusive Jan 6..Jan 8)
        let allday = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n",
            "UID:allday-1\r\nDTSTART;VALUE=DATE:20260106\r\nDTEND;VALUE=DATE:20260109\r\n",
            "SUMMARY:Annual Summit\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(allday.as_bytes(), None, None, None, None).unwrap();
        assert!(ev.start.is_date);
        assert_eq!(ev.start.wall, "2026-01-06");
        assert_eq!(ev.all_day_inclusive_end_date.as_deref(), Some("2026-01-08"));

        // 2. Single-day all-day (Jan 6..Jan 7 -> inclusive Jan 6)
        let oneday = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n",
            "UID:allday-2\r\nDTSTART;VALUE=DATE:20260106\r\nDTEND;VALUE=DATE:20260107\r\n",
            "SUMMARY:Holiday\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(oneday.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev.all_day_inclusive_end_date.as_deref(), Some("2026-01-06"));

        // 3. Floating time
        let floating = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n",
            "UID:float-1\r\nDTSTART:20260501T093000\r\nDURATION:PT1H30M\r\n",
            "SUMMARY:Local Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(floating.as_bytes(), None, None, None, None).unwrap();
        assert!(ev.start.is_floating);
        assert!(!ev.start.timezone_unrecognized);
        assert_eq!(ev.start.utc_ts, None);
        assert_eq!(ev.end.as_ref().unwrap().wall, "2026-05-01T11:00:00");

        // 4. Windows TZIDs: Arab Standard Time (+03:00), W. Europe Standard Time (winter +01:00 / summer +02:00)
        let win_tz = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n",
            "UID:win-arab\r\nDTSTART;TZID=Arab Standard Time:20260106T100000\r\n",
            "DTEND;TZID=Arab Standard Time:20260106T110000\r\n",
            "SUMMARY:Riyadh Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(win_tz.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev.start.resolved_iana.as_deref(), Some("Asia/Riyadh"));
        assert_eq!(ev.start.utc_offset_secs, Some(3 * 3600));
        assert!(!ev.start.timezone_unrecognized);

        // 5. DST transition in W. Europe Standard Time (2026-03-29 clocks spring forward +01:00 -> +02:00)
        let dst_eu_winter = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n",
            "UID:eu-win\r\nDTSTART;TZID=W. Europe Standard Time:20260328T230000\r\n",
            "DTEND;TZID=W. Europe Standard Time:20260329T040000\r\n",
            "SUMMARY:Cross-Day DST Shift\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(dst_eu_winter.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev.start.utc_offset_secs, Some(3600)); // CET +01:00
        assert_eq!(ev.end.as_ref().unwrap().utc_offset_secs, Some(7200)); // CEST +02:00
        // 23:00 CET -> 04:00 CEST is 4 elapsed hours (not 5!)
        assert_eq!(
            ev.end.as_ref().unwrap().utc_ts.unwrap() - ev.start.utc_ts.unwrap(),
            4 * 3600
        );

        // 6. Custom VTIMEZONE takes priority (with custom DST rule!)
        let custom_vtz = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n",
            "BEGIN:VTIMEZONE\r\n",
            "TZID:Custom/ExampleZone\r\n",
            "BEGIN:STANDARD\r\n",
            "DTSTART:19701101T020000\r\n",
            "RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\n",
            "TZOFFSETFROM:-0400\r\n",
            "TZOFFSETTO:-0500\r\n",
            "END:STANDARD\r\n",
            "BEGIN:DAYLIGHT\r\n",
            "DTSTART:19700308T020000\r\n",
            "RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\r\n",
            "TZOFFSETFROM:-0500\r\n",
            "TZOFFSETTO:-0400\r\n",
            "END:DAYLIGHT\r\n",
            "END:VTIMEZONE\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:vtz-1\r\n",
            "DTSTART;TZID=Custom/ExampleZone:20260715T100000\r\n",
            "DURATION:PT1H\r\n",
            "SUMMARY:Summer Custom TZ\r\n",
            "END:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(custom_vtz.as_bytes(), None, None, None, None).unwrap();
        assert!(!ev.start.timezone_unrecognized);
        assert_eq!(ev.start.utc_offset_secs, Some(-4 * 3600));
        // 2026-07-15 10:00 -04:00 == 14:00 UTC
        assert_eq!(
            ev.start.utc_ts,
            Some(
                chrono::NaiveDate::from_ymd_opt(2026, 7, 15)
                    .unwrap()
                    .and_hms_opt(14, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            )
        );

        // 7. Unrecognized TZID without VTIMEZONE -> NEVER guess!
        let unknown_tz = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n",
            "UID:unk-1\r\nDTSTART;TZID=Mars/Olympus_Mons:20260601T120000\r\n",
            "SUMMARY:Mystery TZ\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(unknown_tz.as_bytes(), None, None, None, None).unwrap();
        assert!(ev.start.timezone_unrecognized);
        assert_eq!(ev.start.utc_ts, None);
        assert_eq!(ev.start.wall, "2026-06-01T12:00:00");
        assert_eq!(ev.start.tzid.as_deref(), Some("Mars/Olympus_Mons"));
    }

    #[test]
    fn unfolds_chinese_split_mid_multibyte_utf8_and_decodes_gb18030() {
        // Construct a raw UTF-8 ICS where CRLF+SPACE splits the 3-byte UTF-8 char '会' (E4 BC 9A)
        // right between E4 and BC 9A!
        let mut mid_utf8 = Vec::new();
        mid_utf8.extend_from_slice(b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n");
        mid_utf8.extend_from_slice(b"UID:fold-utf8-1\r\nDTSTART:20260301T080000Z\r\n");
        mid_utf8.extend_from_slice(b"SUMMARY:");
        mid_utf8.extend_from_slice("技术评审".as_bytes());
        let hui = "会".as_bytes(); // [0xE4, 0xBC, 0x9A]
        assert_eq!(hui.len(), 3);
        mid_utf8.push(hui[0]);
        mid_utf8.extend_from_slice(b"\r\n "); // RFC 5545 fold right inside UTF-8 scalar!
        mid_utf8.extend_from_slice(&hui[1..]);
        mid_utf8.extend_from_slice("议通知\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".as_bytes());

        let ev = parse_ics_bytes(&mid_utf8, Some("utf-8"), None, None, None).expect("mid-utf8");
        assert_eq!(ev.summary, "技术评审会议通知");

        // Also verify inside a full .eml (PartType::Text must NOT corrupt split bytes before unfolding!).
        let mut eml = Vec::new();
        eml.extend_from_slice(
            b"From: a@example.org\r\nTo: b@example.org\r\nSubject: Fold\r\nMIME-Version: 1.0\r\nContent-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n",
        );
        eml.extend_from_slice(&mid_utf8);
        let ev_eml = extract_calendar_from_eml(&eml).expect("mid-utf8 via eml");
        assert_eq!(ev_eml.summary, "技术评审会议通知");

        // GB18030 encoded ICS with BOM-less Chinese text & mid-character fold
        let gb_summary_raw = "项目启动会议";
        let (gb_bytes, _, _) = encoding_rs::GB18030.encode(gb_summary_raw);
        let mut gb_ics = Vec::new();
        gb_ics.extend_from_slice(b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n");
        gb_ics.extend_from_slice(b"UID:gb-1\r\nDTSTART:20260401T010000Z\r\nSUMMARY:");
        // Split right in the middle of a 2-byte GB18030 character!
        gb_ics.extend_from_slice(&gb_bytes[..3]);
        gb_ics.extend_from_slice(b"\r\n\t");
        gb_ics.extend_from_slice(&gb_bytes[3..]);
        gb_ics.extend_from_slice(b"\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");

        let ev_gb = parse_ics_bytes(&gb_ics, Some("gb18030"), None, None, None).expect("gb18030");
        assert_eq!(ev_gb.summary, gb_summary_raw);
    }

    #[test]
    fn enforces_strict_https_and_boundary_matching_for_join_links() {
        let cases = [
            // Malicious suffix / prefix spoofing must NOT be recognized as known providers
            ("https://zoom.us.evil.example/j/123", false, Some("zoom.us.evil.example")),
            ("https://evilzoom.us/j/123", false, Some("evilzoom.us")),
            ("https://teams.microsoft.com.attacker.example/l/1", false, Some("teams.microsoft.com.attacker.example")),
            ("https://fake-meet.google.com.evil.org/abc", false, Some("fake-meet.google.com.evil.org")),
            // Legitimate exact & subdomain matches
            ("https://us02web.zoom.us/j/123456789", true, Some("us02web.zoom.us")),
            ("https://corp.webex.com/meet/room", true, Some("corp.webex.com")),
            ("https://meeting.dingtalk.com/j/abc", true, Some("meeting.dingtalk.com")),
            // Non-https schemes must be rejected completely
            ("http://zoom.us/j/123", false, None),
            ("javascript:alert(1)", false, None),
            ("https://user:pass@zoom.us/j/123", false, None),
        ];

        for (url, expect_known, expect_domain) in cases {
            let ics = format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\n\
                 UID:link-test\r\nDTSTART:20260501T100000Z\r\nSUMMARY:Link Check\r\n\
                 LOCATION:{url}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            );
            let ev = parse_ics_bytes(ics.as_bytes(), None, None, None, None).unwrap();
            match expect_domain {
                None => assert!(ev.join_link.is_none(), "expected rejected URL: {url}"),
                Some(dom) => {
                    let link = ev.join_link.expect("expected generic or known https link");
                    assert_eq!(link.domain, dom, "for url {url}");
                    assert_eq!(link.is_known_provider, expect_known, "for url {url}");
                }
            }
        }
    }

    #[test]
    fn handles_single_occurrence_recurrence_id_multiple_vevents_and_bidi_sanitization() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:series-42@example.org\r\n",
            "RECURRENCE-ID;TZID=Asia/Shanghai:20260512T100000\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260512T110000\r\n",
            "DTEND;TZID=Asia/Shanghai:20260512T120000\r\n",
            "SUMMARY:周会改期 \u{202E}evil\u{202C} 正常\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:other-99@example.org\r\n",
            "DTSTART:20260513T090000Z\r\n",
            "SUMMARY:Second Event\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(ics.as_bytes(), None, None, None, None).unwrap();
        assert!(ev.recurrence_id.is_some());
        assert_eq!(ev.additional_events_count, 1);
        assert!(!ev.summary.contains('\u{202E}'));
        assert!(!ev.summary.contains('\u{202C}'));
        assert_eq!(ev.summary, "周会改期 evil 正常");
    }

    #[test]
    fn rejects_oversized_missing_dtstart_and_handles_256kib_worst_case_fast() {
        // Missing DTSTART -> None
        let no_dtstart = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:x\r\nSUMMARY:No start\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        assert!(parse_ics_bytes(no_dtstart, None, None, None, None).is_none());

        // Oversized (>256 KiB) -> None
        let mut over = vec![b'A'; MAX_ICS_BYTES + 1];
        over[..15].copy_from_slice(b"BEGIN:VCALENDAR");
        assert!(parse_ics_bytes(&over, None, None, None, None).is_none());

        // Malformed / binary garbage -> None, no panic
        let garbage: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        assert!(parse_ics_bytes(&garbage, None, None, None, None).is_none());

        // Worst-case 256 KiB valid ICS with thousands of attendees & folded description
        let mut worst = String::with_capacity(MAX_ICS_BYTES);
        worst.push_str(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\n\
             UID:worst-256k@example.org\r\nDTSTART:20260601T090000Z\r\nDTEND:20260601T100000Z\r\n\
             SUMMARY:Stress Test\r\n",
        );
        let mut idx = 0usize;
        while worst.len() + 90 < MAX_ICS_BYTES - 64 {
            worst.push_str(&format!(
                "ATTENDEE;CN=\"User {idx}\";PARTSTAT=ACCEPTED:mailto:u{idx}@example.org\r\n"
            ));
            idx += 1;
        }
        worst.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
        assert!(worst.len() <= MAX_ICS_BYTES);

        let t0 = Instant::now();
        let ev = parse_ics_bytes(worst.as_bytes(), None, None, None, None).expect("256k valid");
        let elapsed = t0.elapsed();
        assert_eq!(ev.attendees.len(), 50);
        assert!(ev.total_attendees > 3000);
        // Must stay strictly linear and fast (well under 200ms even in unoptimized debug builds).
        assert!(
            elapsed.as_millis() < 200,
            "256 KiB worst-case ICS parse took {}ms",
            elapsed.as_millis()
        );
    }

    #[test]
    fn covers_vtimezone_priority_dst_gap_fold_bom_quoted_params_and_reply() {
        // 1. In-file VTIMEZONE takes priority even over a known Windows/IANA name
        let vtz_override = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n",
            "BEGIN:VTIMEZONE\r\nTZID:Asia/Shanghai\r\n",
            "BEGIN:STANDARD\r\nDTSTART:19700101T000000\r\n",
            "TZOFFSETFROM:+0930\r\nTZOFFSETTO:+0930\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n",
            "BEGIN:VEVENT\r\nUID:vtz-prio\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260601T100000\r\nDURATION:P1D\r\n",
            "SUMMARY:VTIMEZONE Priority\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(vtz_override.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev.start.utc_offset_secs, Some(9 * 3600 + 1800));

        // 2. DST spring-forward gap & fall-back fold in America/New_York (2026-03-08 & 2026-11-01)
        // Spring forward gap: 2026-03-08 02:30 does not exist; per RFC 5545 §3.3.5 uses pre-transition -05:00 -> 07:30 UTC (03:30 EDT)
        let dst_gap = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:dst-gap\r\n",
            "DTSTART;TZID=America/New_York:20260308T023000\r\n",
            "SUMMARY:Spring Forward Gap\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_gap = parse_ics_bytes(dst_gap.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(
            ev_gap.start.utc_ts,
            Some(
                chrono::NaiveDate::from_ymd_opt(2026, 3, 8)
                    .unwrap()
                    .and_hms_opt(7, 30, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            )
        );
        // Fall-back fold: 2026-11-01 01:30 occurs twice; per RFC 5545 §3.3.5 picks earliest (-04:00 -> 05:30 UTC)
        let dst_fold = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:dst-fold\r\n",
            "DTSTART;TZID=America/New_York:20261101T013000\r\n",
            "SUMMARY:Fall Back Fold\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_fold = parse_ics_bytes(dst_fold.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev_fold.start.utc_offset_secs, Some(-4 * 3600));
        assert_eq!(
            ev_fold.start.utc_ts,
            Some(
                chrono::NaiveDate::from_ymd_opt(2026, 11, 1)
                    .unwrap()
                    .and_hms_opt(5, 30, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            )
        );

        // 3. UTF-8 BOM + LF-only folding + quoted params containing ':' and ';' + METHOD:REPLY + all-day DURATION:P2D
        let mut bom_reply = vec![0xEF, 0xBB, 0xBF];
        bom_reply.extend_from_slice(
            concat!(
                "BEGIN:VCALENDAR\nVERSION:2.0\nMETHOD:REPLY\nBEGIN:VEVENT\n",
                "UID:reply-bom-1\nDTSTART;VALUE=DATE:20260710\nDURATION:P2D\n",
                "SUMMARY:Quoted\\; Escaped\\, Line\\nBreak\n",
                "ATTENDEE;CN=\"Doe, Jane: Lead; R&D\";PARTSTAT=TENTATIVE:mailto:jane@example.org\n",
                "END:VEVENT\nEND:VCALENDAR\n"
            )
            .as_bytes(),
        );
        let ev_rep = parse_ics_bytes(&bom_reply, Some("utf-8"), None, None, None).unwrap();
        assert_eq!(ev_rep.method, CalendarMethod::Reply);
        assert_eq!(ev_rep.all_day_inclusive_end_date.as_deref(), Some("2026-07-11"));
        assert_eq!(ev_rep.summary, "Quoted; Escaped, Line Break");
        assert_eq!(ev_rep.attendees[0].name.as_deref(), Some("Doe, Jane: Lead; R&D"));
        assert_eq!(ev_rep.attendees[0].partstat, Some(CalendarPartStat::Tentative));

        // 4. IANA Asia/Riyadh direct check
        let riyadh = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:riyadh-iana\r\n",
            "DTSTART;TZID=Asia/Riyadh:20260106T090000\r\nDURATION:PT1H\r\n",
            "SUMMARY:Riyadh IANA\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_ryd = parse_ics_bytes(riyadh.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev_ryd.start.resolved_iana.as_deref(), Some("Asia/Riyadh"));
        assert_eq!(ev_ryd.start.utc_offset_secs, Some(3 * 3600));
    }

    #[test]
    fn distinguishes_same_uid_recurrence_overrides_from_different_uid_events() {
        // Master + 2 same-UID RECURRENCE-ID overrides + 1 unrelated UID event
        let mixed = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:series-master@example.org\r\n",
            "RECURRENCE-ID:20270119T090000Z\r\n",
            "DTSTART:20270119T100000Z\r\nDTEND:20270119T110000Z\r\n",
            "SUMMARY:Weekly Sync (Moved)\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:series-master@example.org\r\n",
            "DTSTART:20270112T090000Z\r\nDTEND:20270112T100000Z\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=TU\r\n",
            "SUMMARY:Weekly Sync\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:series-master@example.org\r\n",
            "RECURRENCE-ID:20270126T090000Z\r\n",
            "DTSTART:20270126T090000Z\r\nSTATUS:CANCELLED\r\n",
            "SUMMARY:Weekly Sync (Skipped)\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:separate-meeting@example.org\r\n",
            "DTSTART:20270120T140000Z\r\nDTEND:20270120T150000Z\r\n",
            "SUMMARY:Separate Meeting\r\nEND:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let ev = parse_ics_bytes(mixed.as_bytes(), None, None, None, None).expect("mixed");
        // Master event is promoted even when override appeared first in the file
        assert_eq!(ev.summary, "Weekly Sync");
        assert!(ev.recurrence_id.is_none());
        assert_eq!(ev.override_occurrences_count, 2);
        assert_eq!(ev.additional_events_count, 1);

        // Same-UID master + 1 override ONLY -> additional_events_count MUST be 0!
        let same_uid_only = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\nUID:only-one@example.org\r\n",
            "DTSTART:20270112T090000Z\r\nRRULE:FREQ=WEEKLY\r\n",
            "SUMMARY:Team Standup\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nUID:only-one@example.org\r\n",
            "RECURRENCE-ID:20270119T090000Z\r\nDTSTART:20270119T110000Z\r\n",
            "SUMMARY:Team Standup (Moved)\r\nEND:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let ev2 = parse_ics_bytes(same_uid_only.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev2.override_occurrences_count, 1);
        assert_eq!(ev2.additional_events_count, 0);

        // Same-UID duplicate VEVENT WITHOUT RECURRENCE-ID must NOT be counted as an override
        // or as an unrelated additional event.
        let same_uid_dup_no_rid = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\nUID:dup-no-rid@example.org\r\nSEQUENCE:0\r\n",
            "DTSTART:20270112T090000Z\r\nDTEND:20270112T100000Z\r\n",
            "SUMMARY:Design Sync v1\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nUID:dup-no-rid@example.org\r\nSEQUENCE:1\r\n",
            "DTSTART:20270112T090000Z\r\nDTEND:20270112T100000Z\r\n",
            "SUMMARY:Design Sync v2\r\nEND:VEVENT\r\n",
            "END:VCALENDAR\r\n"
        );
        let ev3 =
            parse_ics_bytes(same_uid_dup_no_rid.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev3.override_occurrences_count, 0);
        assert_eq!(ev3.additional_events_count, 0);
    }

    #[test]
    fn parses_wkst_dst_and_until_cases_for_recurring_past_safety() {
        // 1a. WKST=SU with INTERVAL=2, BYDAY=SU,SA, COUNT=2
        let wkst_a = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:wkst-a@example.org\r\n",
            "DTSTART:20261212T100000Z\r\nDTEND:20261212T110000Z\r\n",
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=SU,SA;COUNT=2;WKST=SU\r\n",
            "SUMMARY:Biweekly Weekend Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_a = parse_ics_bytes(wkst_a.as_bytes(), None, None, None, None).unwrap();
        let rec_a = ev_a.recurrence.as_ref().unwrap();
        assert_eq!(rec_a.wkst.as_deref(), Some("SU"));
        assert_eq!(rec_a.interval, 2);
        assert_eq!(rec_a.count, Some(2));
        assert!(!rec_a.is_complex);

        // 1b. WKST=SU with BYDAY=MO,SU
        let wkst_b = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:wkst-b@example.org\r\n",
            "DTSTART:20261207T100000Z\r\nDTEND:20261207T110000Z\r\n",
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,SU;COUNT=2;WKST=SU\r\n",
            "SUMMARY:Biweekly Mon-Sun Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_b = parse_ics_bytes(wkst_b.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev_b.recurrence.as_ref().unwrap().wkst.as_deref(), Some("SU"));

        // Invalid WKST marks is_complex = true
        let wkst_bad = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:wkst-bad@example.org\r\n",
            "DTSTART:20261207T100000Z\r\n",
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,SU;COUNT=2;WKST=XX\r\n",
            "SUMMARY:Bad WKST\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_bad = parse_ics_bytes(wkst_bad.as_bytes(), None, None, None, None).unwrap();
        let rec_bad = ev_bad.recurrence.as_ref().unwrap();
        assert!(rec_bad.wkst.is_none());
        assert!(rec_bad.is_complex);

        // 2. DST fall-back COUNT cases (America/New_York & Europe/Berlin)
        let ny_dst = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:ny-dst@example.org\r\n",
            "DTSTART;TZID=America/New_York:20261025T100000\r\n",
            "DTEND;TZID=America/New_York:20261025T110000\r\n",
            "RRULE:FREQ=WEEKLY;COUNT=2\r\n",
            "SUMMARY:NY Fall-Back\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_ny = parse_ics_bytes(ny_dst.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev_ny.start.utc_offset_secs, Some(-4 * 3600));
        assert_eq!(ev_ny.start.utc_ts, Some(1_792_936_800));
        assert_eq!(ev_ny.end.as_ref().unwrap().utc_ts, Some(1_792_940_400));

        let berlin_dst = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:berlin-dst@example.org\r\n",
            "DTSTART;TZID=Europe/Berlin:20261018T100000\r\n",
            "DTEND;TZID=Europe/Berlin:20261018T110000\r\n",
            "RRULE:FREQ=WEEKLY;COUNT=2\r\n",
            "SUMMARY:Berlin Fall-Back\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_de = parse_ics_bytes(berlin_dst.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev_de.start.utc_offset_secs, Some(2 * 3600));
        assert_eq!(ev_de.start.utc_ts, Some(1_792_310_400));
        assert_eq!(ev_de.end.as_ref().unwrap().utc_ts, Some(1_792_314_000));

        // 3. Floating UNTIL + cross-midnight & LA date-only UNTIL
        let flt_until = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:flt-until@example.org\r\n",
            "DTSTART:20261230T220000\r\nDTEND:20261231T020000\r\n",
            "RRULE:FREQ=DAILY;UNTIL=20270101T220000\r\n",
            "SUMMARY:Night Shift\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_flt = parse_ics_bytes(flt_until.as_bytes(), None, None, None, None).unwrap();
        assert!(ev_flt.start.is_floating);
        assert_eq!(ev_flt.recurrence.as_ref().unwrap().until_date.as_deref(), Some("2027-01-01"));
        assert_eq!(ev_flt.recurrence.as_ref().unwrap().until_utc_ts, None);

        let la_until = concat!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:la-until@example.org\r\n",
            "DTSTART;TZID=America/Los_Angeles:20261229T220000\r\n",
            "DTEND;TZID=America/Los_Angeles:20261229T230000\r\n",
            "RRULE:FREQ=DAILY;UNTIL=20270101\r\n",
            "SUMMARY:LA Late Sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let ev_la = parse_ics_bytes(la_until.as_bytes(), None, None, None, None).unwrap();
        assert_eq!(ev_la.start.utc_offset_secs, Some(-8 * 3600));
        assert_eq!(ev_la.recurrence.as_ref().unwrap().until_date.as_deref(), Some("2027-01-01"));
        assert_eq!(ev_la.recurrence.as_ref().unwrap().until_utc_ts, None);
    }

    #[test]
    fn trims_many_trailing_parens_in_linear_time() {
        let mut desc = String::from("Join here: (https://meet.google.com/abc-defg-hij");
        desc.extend(std::iter::repeat_n(')', 250_000));
        let t0 = Instant::now();
        let link = links::extract_best_join_link(&[], &[], &[], &[], None, Some(&desc))
            .expect("should recover valid meet url");
        let elapsed = t0.elapsed();
        assert_eq!(link.url, "https://meet.google.com/abc-defg-hij");
        assert!(link.is_known_provider);
        assert!(
            elapsed.as_millis() < 50,
            "250k trailing parens took {}ms (should be linear)",
            elapsed.as_millis()
        );
    }
}

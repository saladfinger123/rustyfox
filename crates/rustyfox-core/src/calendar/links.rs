use super::CalendarJoinLink;

const MAX_URL_LEN: usize = 2048;

/// Known video-conferencing domains matched by exact host or `.suffix` boundary.
/// Prevents subdomain-spoofing attacks such as `zoom.us.evil.example` or `evilzoom.us`.
const KNOWN_MEETING_PROVIDERS: &[(&str, &str)] = &[
    // Microsoft Teams
    ("teams.microsoft.com", "teams"),
    ("teams.live.com", "teams"),
    ("teams.microsoft.us", "teams"),
    ("gov.teams.microsoft.us", "teams"),
    // Tencent Meeting / VooV Meeting
    ("meeting.tencent.com", "tencent"),
    ("voovmeeting.com", "tencent"),
    // Feishu / Lark
    ("vc.feishu.cn", "feishu"),
    ("meetings.feishu.cn", "feishu"),
    ("vc.larksuite.com", "feishu"),
    ("meetings.larksuite.com", "feishu"),
    // Zoom
    ("zoom.us", "zoom"),
    ("zoom.com", "zoom"),
    ("zoomgov.com", "zoom"),
    // Google Meet
    ("meet.google.com", "meet"),
    // Cisco Webex
    ("webex.com", "webex"),
    // DingTalk
    ("meeting.dingtalk.com", "dingtalk"),
    ("n.dingtalk.com", "dingtalk"),
];

/// Validate a candidate URL strictly as `https://` with a well-formed host, no credentials,
/// no whitespace/control characters, and no backslashes. Returns `(cleaned_url, lowercase_host)`.
pub(crate) fn validate_https_url(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL_LEN {
        return None;
    }
    if trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    // Reject non-ASCII control / bidi characters inside URLs.
    if trimmed.chars().any(super::is_bidi_or_control_char) {
        return None;
    }

    let prefix = trimmed.as_bytes().get(..8)?;
    if !prefix.eq_ignore_ascii_case(b"https://") {
        return None;
    }
    let rest = &trimmed[8..];
    let without_frag = rest.split('#').next().unwrap_or(rest);
    let authority = without_frag.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.contains('%')
    {
        return None;
    }

    // Disallow bracketed IPv6 or malformed ports; validate hostname syntax strictly.
    if authority.starts_with('[') || authority.contains(']') {
        return None;
    }
    let host_part = if let Some((h, port_str)) = authority.rsplit_once(':') {
        if port_str.is_empty() || port_str.parse::<u16>().is_err() {
            return None;
        }
        h
    } else {
        authority
    };

    if host_part.is_empty()
        || host_part.starts_with('.')
        || host_part.ends_with('.')
        || host_part.contains("..")
        || !host_part.contains('.')
    {
        return None;
    }

    // Host labels must be valid ASCII DNS hostname characters.
    for label in host_part.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
    }

    let host_lower = host_part.to_ascii_lowercase();
    let normalized = format!("https://{}", &trimmed[8..]);
    Some((normalized, host_lower))
}

/// Match `host_lower` against a known provider suffix using exact or `.suffix` label boundary.
pub(crate) fn classify_meeting_provider(host_lower: &str) -> Option<&'static str> {
    for &(suffix, provider) in KNOWN_MEETING_PROVIDERS {
        if host_lower == suffix {
            return Some(provider);
        }
        if host_lower.len() > suffix.len()
            && host_lower.ends_with(suffix)
            && host_lower.as_bytes()[host_lower.len() - suffix.len() - 1] == b'.'
        {
            return Some(provider);
        }
    }
    None
}

/// Build a `CalendarJoinLink` from a single direct URL field (such as `X-GOOGLE-CONFERENCE` or `URL`).
fn parse_direct_url_field(raw: &str) -> Option<CalendarJoinLink> {
    // Strip surrounding angle brackets `<https://...>` sometimes seen in ICS fields.
    let trimmed = raw.trim().trim_start_matches('<').trim_end_matches('>');
    let (url, domain) = validate_https_url(trimmed)?;
    let provider = classify_meeting_provider(&domain).map(str::to_string);
    Some(CalendarJoinLink {
        url,
        domain,
        is_known_provider: provider.is_some(),
        provider,
    })
}

/// Scan free-form text (`LOCATION` or `DESCRIPTION`) for valid `https://` URLs.
/// Stops scanning after a bounded number of candidates to guarantee O(N) performance.
fn scan_https_urls_in_text(text: &str) -> Vec<CalendarJoinLink> {
    const MAX_CANDIDATES: usize = 24;
    let mut results = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i + 8 <= bytes.len() && results.len() < MAX_CANDIDATES {
        if bytes[i..i + 8].eq_ignore_ascii_case(b"https://") {
            // Ensure `https://` is not glued directly onto an alphanumeric identifier prefix.
            if i > 0 {
                let prev = bytes[i - 1];
                if prev.is_ascii_alphanumeric() {
                    i += 8;
                    continue;
                }
            }
            // Scan forward until whitespace, quote, angle bracket, or CJK/fullwidth delimiter.
            let start = i;
            let mut end = i + 8;
            for (rel_idx, ch) in text[i + 8..].char_indices() {
                if ch.is_whitespace()
                    || matches!(
                        ch,
                        '<' | '>'
                            | '"'
                            | '\''
                            | '`'
                            | '{'
                            | '}'
                            | '|'
                            | '\\'
                            | '^'
                            | '，'
                            | '。'
                            | '；'
                            | '：'
                            | '！'
                            | '？'
                            | '（'
                            | '）'
                            | '【'
                            | '】'
                            | '《'
                            | '》'
                            | '、'
                    )
                    || ch as u32 >= 0x3000
                {
                    break;
                }
                end = i + 8 + rel_idx + ch.len_utf8();
            }

            let raw_token = trim_trailing_url_punctuation(&text[start..end]);
            if let Some((url, domain)) = validate_https_url(raw_token) {
                let provider = classify_meeting_provider(&domain).map(str::to_string);
                results.push(CalendarJoinLink {
                    url,
                    domain,
                    is_known_provider: provider.is_some(),
                    provider,
                });
            }
            i = end;
        } else {
            i += 1;
        }
    }
    results
}

fn trim_trailing_url_punctuation(mut s: &str) -> &str {
    // Count parentheses and brackets ONCE in O(N) so stripping many trailing `)` / `]`
    // stays strictly linear instead of quadratic.
    let mut open_paren = 0usize;
    let mut close_paren = 0usize;
    let mut open_bracket = 0usize;
    let mut close_bracket = 0usize;
    for &b in s.as_bytes() {
        match b {
            b'(' => open_paren += 1,
            b')' => close_paren += 1,
            b'[' => open_bracket += 1,
            b']' => close_bracket += 1,
            _ => {}
        }
    }

    while let Some(last) = s.chars().last() {
        let should_strip = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' => true,
            ')' if close_paren > open_paren => {
                close_paren -= 1;
                true
            }
            ']' if close_bracket > open_bracket => {
                close_bracket -= 1;
                true
            }
            _ => false,
        };
        if should_strip {
            s = &s[..s.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    s
}

/// Extract the best meeting link from the 6 RFC/vendor fields in priority order:
/// 1. `X-MICROSOFT-SKYPETEAMSMEETINGURL`
/// 2. `X-GOOGLE-CONFERENCE`
/// 3. `CONFERENCE`
/// 4. `URL`
/// 5. `LOCATION`
/// 6. `DESCRIPTION`
///
/// Prefers the highest-priority known conferencing provider URL if any exists across these
/// fields; otherwise falls back to the first valid `https://` URL in field priority order.
pub(crate) fn extract_best_join_link(
    teams_urls: &[String],
    google_confs: &[String],
    conferences: &[String],
    urls: &[String],
    location: Option<&str>,
    description: Option<&str>,
) -> Option<CalendarJoinLink> {
    let mut first_generic: Option<CalendarJoinLink> = None;

    let mut consider = |link: CalendarJoinLink| -> Option<CalendarJoinLink> {
        if link.is_known_provider {
            return Some(link);
        }
        if first_generic.is_none() {
            first_generic = Some(link);
        }
        None
    };

    for field_list in [teams_urls, google_confs, conferences, urls] {
        for raw in field_list {
            if let Some(link) = parse_direct_url_field(raw)
                && let Some(found) = consider(link)
            {
                return Some(found);
            }
        }
    }

    if let Some(loc) = location {
        for link in scan_https_urls_in_text(loc) {
            if let Some(found) = consider(link) {
                return Some(found);
            }
        }
    }

    if let Some(desc) = description {
        for link in scan_https_urls_in_text(desc) {
            if let Some(found) = consider(link) {
                return Some(found);
            }
        }
    }

    first_generic
}

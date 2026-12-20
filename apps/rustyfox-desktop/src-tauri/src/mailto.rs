use crate::state::MailtoPayload;

pub(crate) fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn strip_header_controls(s: &str) -> String {
    s.chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '\0') && (c as u32) >= 0x20)
        .collect::<String>()
        .trim()
        .to_string()
}

pub(crate) fn parse_mailto_uri(raw: &str) -> Option<MailtoPayload> {
    let trimmed = raw.trim();
    if !trimmed
        .as_bytes()
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"mailto:"))
    {
        return None;
    }
    let rest = &trimmed[7..];
    let (path_part, query_part) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };

    let mut to_parts: Vec<String> = Vec::new();
    let base_to = strip_header_controls(&percent_decode_utf8(path_part));
    if !base_to.is_empty() {
        to_parts.push(base_to);
    }

    let mut cc_parts: Vec<String> = Vec::new();
    let mut bcc_parts: Vec<String> = Vec::new();
    let mut subject = String::new();
    let mut body = String::new();

    if let Some(query) = query_part {
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k_raw, v_raw) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            let key = percent_decode_utf8(k_raw).trim().to_ascii_lowercase();
            let decoded_val = percent_decode_utf8(v_raw);
            match key.as_str() {
                "to" => {
                    let clean = strip_header_controls(&decoded_val);
                    if !clean.is_empty() {
                        to_parts.push(clean);
                    }
                }
                "cc" => {
                    let clean = strip_header_controls(&decoded_val);
                    if !clean.is_empty() {
                        cc_parts.push(clean);
                    }
                }
                "bcc" => {
                    let clean = strip_header_controls(&decoded_val);
                    if !clean.is_empty() {
                        bcc_parts.push(clean);
                    }
                }
                "subject" if subject.is_empty() => {
                    subject = strip_header_controls(&decoded_val);
                }
                "body" if body.is_empty() => {
                    body = decoded_val
                        .chars()
                        .filter(|&c| c != '\0')
                        .take(65_536)
                        .collect();
                }
                _ => {}
            }
        }
    }

    Some(MailtoPayload {
        to: to_parts.join(", "),
        cc: cc_parts.join(", "),
        bcc: bcc_parts.join(", "),
        subject,
        body,
    })
}

pub(crate) fn extract_mailto_from_args(args: &[String]) -> Option<MailtoPayload> {
    args.iter().find_map(|arg| parse_mailto_uri(arg))
}


use std::collections::HashSet;

use mail_parser::{Address, Encoding, HeaderValue, Message, MessageParser, MessagePart, MimeHeaders, PartType};

use crate::{
    auth_results::evaluate_sender_auth,
    html::html_references_cid,
    mime::{decode_bytes_with_charset, decode_rfc2047_header, sanitize_windows_filename},
    model::{
        AttachmentMeta, MessageDetail, MessageHeader, MessageSyncState, is_image_attachment,
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MozillaStatus {
    pub is_read: bool,
    pub is_starred: bool,
    pub is_expunged: bool,
}

/// Parse Thunderbird's `X-Mozilla-Status` hex bitmask from raw RFC 5322 headers.
/// - `0x0001`: MSG_FLAG_READ
/// - `0x0004`: MSG_FLAG_MARKED (starred)
/// - `0x0008`: MSG_FLAG_EXPUNGED (deleted but uncompacted in mbox)
pub fn parse_x_mozilla_status(raw_eml: &[u8]) -> Option<MozillaStatus> {
    let header_end = find_header_end(raw_eml);
    let header_bytes = &raw_eml[..header_end];
    let header_text = String::from_utf8_lossy(header_bytes);
    for line in header_text.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("X-Mozilla-Status")
        {
            let hex_str = v.trim().trim_start_matches("0x").trim_start_matches("0X");
            if let Ok(bits) = u32::from_str_radix(hex_str, 16) {
                return Some(MozillaStatus {
                    is_read: (bits & 0x0001) != 0,
                    is_starred: (bits & 0x0004) != 0,
                    is_expunged: (bits & 0x0008) != 0,
                });
            }
        }
    }
    None
}

fn find_header_end(raw: &[u8]) -> usize {
    let limit = raw.len().min(64 * 1024);
    let slice = &raw[..limit];
    for i in 0..slice.len().saturating_sub(1) {
        if slice[i] == b'\n' && slice[i + 1] == b'\n' {
            return i + 1;
        }
        if i + 3 < slice.len()
            && slice[i] == b'\r'
            && slice[i + 1] == b'\n'
            && slice[i + 2] == b'\r'
            && slice[i + 3] == b'\n'
        {
            return i + 2;
        }
    }
    limit
}

fn format_addresses<'a>(addrs: impl Iterator<Item = &'a Address<'a>>) -> String {
    let mut parts = Vec::new();
    for addr in addrs {
        for item in addr.iter() {
            let email = item.address().unwrap_or("").trim();
            let name = item.name().map(decode_rfc2047_header).unwrap_or_default();
            let trimmed_name = name.trim();
            if !trimmed_name.is_empty() && !email.is_empty() && !trimmed_name.eq_ignore_ascii_case(email) {
                parts.push(format!("{trimmed_name} <{email}>"));
            } else if !email.is_empty() {
                parts.push(email.to_string());
            } else if !trimmed_name.is_empty() {
                parts.push(trimmed_name.to_string());
            }
        }
    }
    parts.join(", ")
}

fn format_address_list(addr: Option<&Address<'_>>) -> String {
    format_addresses(addr.into_iter())
}

fn extract_html_meta_charset(raw: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&raw[..raw.len().min(4096)]);
    let lower = head.to_ascii_lowercase();
    let idx = lower.find("charset=")?;
    let rest = &head[idx + 8..].trim_start();
    let token = if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().unwrap_or("")
    } else if let Some(stripped) = rest.strip_prefix('\'') {
        stripped.split('\'').next().unwrap_or("")
    } else {
        rest.split(|c: char| c.is_ascii_whitespace() || c == ';' || c == '>' || c == '"')
            .next()
            .unwrap_or("")
    };
    let clean = token.trim();
    (!clean.is_empty()).then(|| clean.to_string())
}

fn recover_part_text(raw_eml: &[u8], part: &MessagePart<'_>, decoded: &str, is_html: bool) -> String {
    if !decoded.contains('\u{FFFD}') || part.encoding != Encoding::None {
        return decoded.to_string();
    }
    let start = part.offset_body as usize;
    let end = part.offset_end as usize;
    if let Some(raw_slice) = raw_eml.get(start..end) {
        let charset = if is_html {
            extract_html_meta_charset(raw_slice)
        } else {
            None
        };
        return decode_bytes_with_charset(raw_slice, charset.as_deref().unwrap_or("utf-8"));
    }
    decoded.to_string()
}

fn collect_multipart_related_part_ids(msg: &Message<'_>) -> HashSet<u32> {
    let mut related_ids = HashSet::new();
    if msg.parts.is_empty() {
        return related_ids;
    }
    let mut stack: Vec<(u32, bool)> = vec![(0, false)];
    let mut visited = HashSet::new();
    while let Some((part_id, parent_related)) = stack.pop() {
        if !visited.insert(part_id) {
            continue;
        }
        let Some(part) = msg.parts.get(part_id as usize) else {
            continue;
        };
        let is_related = parent_related
            || part.content_type().is_some_and(|ct| {
                ct.ctype().eq_ignore_ascii_case("multipart")
                    && ct
                        .subtype()
                        .is_some_and(|sub| sub.eq_ignore_ascii_case("related"))
            });
        if parent_related {
            related_ids.insert(part_id);
        }
        if let PartType::Multipart(children) = &part.body {
            for &child_id in children {
                stack.push((child_id, is_related));
            }
        }
    }
    related_ids
}

fn is_inline_image_part(
    att_part: &MessagePart<'_>,
    content_type: &str,
    filename: &str,
    content_id: Option<&str>,
    in_related: bool,
    html_body: Option<&str>,
) -> bool {
    if !is_image_attachment(content_type, filename) {
        return false;
    }
    let disp_ty = att_part
        .content_disposition()
        .map(|d| d.ctype().to_ascii_lowercase())
        .unwrap_or_default();
    let disp_is_inline = disp_ty == "inline";
    let disp_is_attachment = disp_ty == "attachment";
    let has_cid = content_id.is_some_and(|c| !c.trim().is_empty());
    let has_content_loc = att_part
        .content_location()
        .is_some_and(|s| !s.trim().is_empty());
    let cid_in_html = content_id
        .zip(html_body)
        .is_some_and(|(cid, html)| html_references_cid(html, cid));

    cid_in_html
        || (in_related && (!disp_is_attachment || has_cid || has_content_loc))
        || (has_cid && !disp_is_attachment)
        || (disp_is_inline
            && (has_cid || has_content_loc || matches!(att_part.body, PartType::InlineBinary(_))))
}

fn extract_first_sender(addr: Option<&Address<'_>>) -> (Option<String>, String) {
    let Some(first) = addr.and_then(|a| a.first()) else {
        return (None, String::new());
    };
    let name = first
        .name()
        .map(decode_rfc2047_header)
        .filter(|s| !s.trim().is_empty());
    let email = first.address().unwrap_or("").trim().to_string();
    (name, email)
}

fn normalize_msg_id_token(raw: &str) -> Option<String> {
    let clean = raw.trim().trim_matches(['<', '>']).trim();
    if clean.is_empty() {
        None
    } else {
        Some(format!("<{clean}>"))
    }
}

/// Normalize an RFC 5322 Message-ID into a canonical comparison key (stripped angle brackets,
/// trimmed, ASCII-lowercased) so `<id@host>` and `id@host` compare identically.
pub fn canonical_message_id_key(raw: &str) -> Option<String> {
    let clean = raw.trim().trim_matches(['<', '>']).trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_lowercase())
    }
}

/// Extract all canonical Message-ID keys from a header value such as `In-Reply-To` or
/// `References` (handles both angle-bracketed `<a@x> <b@y>` lists and bare `a@x` values).
pub fn extract_canonical_message_ids_from_header(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return out;
    }
    if trimmed.contains('<') {
        let mut cursor = trimmed;
        while let Some(open) = cursor.find('<') {
            let after = &cursor[open + 1..];
            let Some(close) = after.find('>') else {
                break;
            };
            if let Some(key) = canonical_message_id_key(&after[..close])
                && !out.contains(&key)
            {
                out.push(key);
            }
            cursor = &after[close + 1..];
        }
    }
    if out.is_empty() {
        for token in trimmed.split_whitespace() {
            if let Some(key) = canonical_message_id_key(token)
                && !out.contains(&key)
            {
                out.push(key);
            }
        }
    }
    out
}

/// Extract a normalized lowercase bare email address from an address string such as
/// `"Alice <Alice@Example.COM>"` or `"alice@example.com"`.
pub fn extract_bare_email_lower(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.rfind('<')
        && let Some(end_rel) = trimmed[start + 1..].find('>')
    {
        return trimmed[start + 1..start + 1 + end_rel]
            .trim()
            .trim_matches('"')
            .to_lowercase();
    }
    trimmed
        .trim_matches(['<', '>', '"', '\''])
        .trim()
        .to_lowercase()
}

/// Returns `true` when the sender address is an unambiguous automated bounce / mailer-daemon.
pub fn is_bounce_sender_addr(from_addr: &str) -> bool {
    let email = extract_bare_email_lower(from_addr);
    let Some((local, _domain)) = email.split_once('@') else {
        return false;
    };
    matches!(
        local,
        "mailer-daemon" | "mail-delivery-subsystem" | "postmaster-bounce" | "bounce" | "bounces"
    ) || local.starts_with("mailer-daemon+")
        || local.starts_with("mailer-daemon-")
}

/// Returns `true` when a `postmaster@` message also carries typical bounce/DSN subject phrasing.
pub fn is_postmaster_bounce(from_addr: &str, subject: &str) -> bool {
    let email = extract_bare_email_lower(from_addr);
    let Some((local, _)) = email.split_once('@') else {
        return false;
    };
    if local != "postmaster" {
        return false;
    }
    let subj = subject.to_lowercase();
    [
        "undeliverable",
        "delivery status",
        "delivery failure",
        "returned mail",
        "failure notice",
        "mail delivery",
        "退信",
        "投递失败",
        "无法送达",
    ]
    .iter()
    .any(|kw| subj.contains(kw))
}

/// Inspect raw RFC 5322 headers to detect auto-replies (RFC 3834 `Auto-Submitted` != `no`,
/// `X-Autoreply: yes`, `X-Autorespond`) and delivery status notifications / bounces
/// (`Return-Path: <>`, `multipart/report`, `message/delivery-status`, mailer-daemon).
pub fn is_auto_reply_or_bounce_headers(raw_eml: &[u8]) -> bool {
    let headers = unfold_headers(raw_eml);
    let mut from_val = String::new();
    let mut subj_val = String::new();
    for (name, val) in &headers {
        match name.as_str() {
            "auto-submitted" => {
                let primary = val.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
                if !primary.is_empty() && primary != "no" {
                    return true;
                }
            }
            "x-autoreply" => {
                let v = val.trim().to_ascii_lowercase();
                if v == "yes" || v == "true" || v == "1" {
                    return true;
                }
            }
            "x-autorespond" => {
                if !val.trim().is_empty() {
                    return true;
                }
            }
            "return-path" => {
                let v = val.trim();
                if v == "<>" || v == "< >" {
                    return true;
                }
            }
            "content-type" => {
                let lower = val.to_ascii_lowercase();
                let media = lower.split(';').next().unwrap_or("").trim();
                if media == "multipart/report"
                    || media == "message/delivery-status"
                    || lower.contains("report-type=delivery-status")
                    || lower.contains("report-type=\"delivery-status\"")
                    || lower.contains("report-type=disposition-notification")
                    || lower.contains("report-type=\"disposition-notification\"")
                {
                    return true;
                }
            }
            "from" if from_val.is_empty() => {
                from_val = val.clone();
            }
            "subject" if subj_val.is_empty() => {
                subj_val = decode_rfc2047_header(val);
            }
            _ => {}
        }
    }
    if !from_val.is_empty()
        && (is_bounce_sender_addr(&from_val) || is_postmaster_bounce(&from_val, &subj_val))
    {
        return true;
    }
    false
}

fn extract_references(val: &HeaderValue<'_>) -> Vec<String> {
    match val {
        HeaderValue::Text(s) => s
            .split_whitespace()
            .filter_map(normalize_msg_id_token)
            .collect(),
        HeaderValue::TextList(list) => list
            .iter()
            .flat_map(|s| s.split_whitespace())
            .filter_map(normalize_msg_id_token)
            .collect(),
        _ => Vec::new(),
    }
}

fn build_snippet(text: &str) -> String {
    let compact: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    compact.chars().take(140).collect()
}

pub struct ParseEmlParams<'a> {
    pub id: String,
    pub account_id: &'a str,
    pub folder_id: &'a str,
    pub imap_uid: Option<u32>,
    pub eml_rel_path: String,
    pub content_sha256: String,
    pub is_read: bool,
    pub is_starred: bool,
}

/// Parse raw RFC 5322 `.eml` bytes into a normalized `MessageDetail` using `mail-parser`
/// plus RustyFox's GB18030 / RFC 2047 / Windows filename sanitization logic.
/// Local imports pass `imap_host = None` (yielding `SenderAuthStatus::Unverifiable`).
pub fn parse_eml_bytes(raw_eml: &[u8], params: ParseEmlParams<'_>) -> MessageDetail {
    parse_eml_bytes_with_imap_host(raw_eml, params, None)
}

/// Parse raw RFC 5322 `.eml` bytes and evaluate `Authentication-Results` against `imap_host`.
pub fn parse_eml_bytes_with_imap_host(
    raw_eml: &[u8],
    params: ParseEmlParams<'_>,
    imap_host: Option<&str>,
) -> MessageDetail {
    let sender_auth = evaluate_sender_auth(raw_eml, imap_host);
    let parser = MessageParser::default();
    let parsed = parser.parse(raw_eml);

    if let Some(msg) = parsed {
        let subject = msg
            .subject()
            .map(decode_rfc2047_header)
            .unwrap_or_default();
        let (from_name, from_addr) = extract_first_sender(msg.from());
        let to_addrs = format_addresses(msg.all_to());
        let cc_addrs = format_addresses(msg.all_cc());
        let date_ts = msg.date().map(|d| d.to_timestamp()).unwrap_or(0);
        let rfc_message_id = msg.message_id().and_then(normalize_msg_id_token);
        let in_reply_to = match msg.in_reply_to() {
            HeaderValue::Text(s) => normalize_msg_id_token(s),
            HeaderValue::TextList(l) => l.iter().find_map(|s| normalize_msg_id_token(s)),
            _ => None,
        };
        let references = extract_references(msg.references());

        let html_parts: Vec<String> = msg
            .html_bodies()
            .filter_map(|part| match &part.body {
                PartType::Html(cow) => Some(recover_part_text(raw_eml, part, cow.as_ref(), true)),
                _ => None,
            })
            .collect();
        let html_body = (!html_parts.is_empty()).then(|| html_parts.join("\n"));

        let text_parts: Vec<String> = msg
            .text_bodies()
            .filter_map(|part| match &part.body {
                PartType::Text(cow) => Some(recover_part_text(raw_eml, part, cow.as_ref(), false)),
                _ => None,
            })
            .collect();
        let text_body = if !text_parts.is_empty() {
            text_parts.join("\n")
        } else {
            html_body
                .as_deref()
                .map(strip_html_tags_for_text)
                .unwrap_or_default()
        };
        let snippet = build_snippet(&text_body);

        let related_part_ids = collect_multipart_related_part_ids(&msg);
        let mut attachments = Vec::new();
        let mut has_regular_attachment = false;
        for (idx, &part_id) in msg.attachments.iter().enumerate() {
            let Some(att) = msg.parts.get(part_id as usize) else {
                continue;
            };
            let raw_name = att
                .attachment_name()
                .map(decode_rfc2047_header)
                .unwrap_or_else(|| match &att.body {
                    PartType::Message(nested) => nested
                        .subject()
                        .map(decode_rfc2047_header)
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| format!("{s}.eml"))
                        .unwrap_or_else(|| format!("message_{idx}.eml")),
                    _ => format!("attachment_{idx}"),
                });
            let filename = sanitize_windows_filename(&raw_name);
            let content_type = att
                .content_type()
                .map(|ct| match ct.subtype() {
                    Some(sub) => format!("{}/{sub}", ct.ctype()),
                    None => ct.ctype().to_string(),
                })
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let content_id = att
                .content_id()
                .map(|s| s.trim().trim_matches(['<', '>']).trim().to_string())
                .filter(|s| !s.is_empty());
            let is_inline = is_inline_image_part(
                att,
                &content_type,
                &filename,
                content_id.as_deref(),
                related_part_ids.contains(&part_id),
                html_body.as_deref(),
            );
            if !is_inline {
                has_regular_attachment = true;
            }
            attachments.push(AttachmentMeta {
                id: format!("{}_att_{idx}", params.id),
                message_id: params.id.clone(),
                filename,
                content_type,
                size_bytes: att.contents().len() as u64,
                content_id,
                part_index: idx,
                imap_section: None,
                is_cached: true,
                is_inline,
            });
        }

        let thread_id = references
            .first()
            .map(String::as_str)
            .or(in_reply_to.as_deref())
            .or(rfc_message_id.as_deref())
            .map(|m| format!("thr_{m}"))
            .unwrap_or_else(|| format!("thr_{}", params.id));

        let header = MessageHeader {
            id: params.id,
            account_id: params.account_id.to_string(),
            folder_id: params.folder_id.to_string(),
            imap_uid: params.imap_uid,
            rfc_message_id,
            in_reply_to,
            references,
            thread_id,
            subject,
            from_name,
            from_addr,
            to_addrs,
            cc_addrs,
            date_ts,
            snippet,
            is_read: params.is_read,
            is_starred: params.is_starred,
            has_attachment: has_regular_attachment,
            size_bytes: raw_eml.len() as u64,
            eml_rel_path: params.eml_rel_path,
            content_sha256: params.content_sha256,
            sync_state: MessageSyncState::Full,
            sender_auth,
        };

        return MessageDetail {
            header,
            text_body,
            html_body,
            attachments,
        };
    }

    // Fallback for severely malformed emails: preserve raw GB18030/UTF-8 text
    let fallback_text = decode_bytes_with_charset(raw_eml, "utf-8");
    let snippet = build_snippet(&fallback_text);
    MessageDetail {
        header: MessageHeader {
            id: params.id.clone(),
            account_id: params.account_id.to_string(),
            folder_id: params.folder_id.to_string(),
            imap_uid: params.imap_uid,
            rfc_message_id: None,
            in_reply_to: None,
            references: vec![],
            thread_id: format!("thr_{}", params.id),
            subject: "(未解析主题)".to_string(),
            from_name: None,
            from_addr: String::new(),
            to_addrs: String::new(),
            cc_addrs: String::new(),
            date_ts: 0,
            snippet,
            is_read: params.is_read,
            is_starred: params.is_starred,
            has_attachment: false,
            size_bytes: raw_eml.len() as u64,
            eml_rel_path: params.eml_rel_path,
            content_sha256: params.content_sha256,
            sync_state: MessageSyncState::Full,
            sender_auth,
        },
        text_body: fallback_text,
        html_body: None,
        attachments: vec![],
    }
}

/// Parse RFC 5322 header bytes (e.g. IMAP `BODY.PEEK[HEADER]`) into a lightweight `MessageDetail`
/// with `sync_state = MessageSyncState::HeadersOnly` and externally supplied `BODYSTRUCTURE` attachments.
pub fn parse_header_only_bytes(
    raw_header: &[u8],
    params: ParseEmlParams<'_>,
    size_bytes: u64,
    attachments: Vec<AttachmentMeta>,
) -> MessageDetail {
    parse_header_only_bytes_with_imap_host(raw_header, params, size_bytes, attachments, None)
}

/// Parse RFC 5322 header bytes and evaluate `Authentication-Results` against `imap_host`.
pub fn parse_header_only_bytes_with_imap_host(
    raw_header: &[u8],
    params: ParseEmlParams<'_>,
    size_bytes: u64,
    attachments: Vec<AttachmentMeta>,
    imap_host: Option<&str>,
) -> MessageDetail {
    let sender_auth = evaluate_sender_auth(raw_header, imap_host);
    let mut header_only_eml = Vec::with_capacity(raw_header.len() + 4);
    header_only_eml.extend_from_slice(raw_header);
    if !raw_header.ends_with(b"\r\n\r\n") && !raw_header.ends_with(b"\n\n") {
        header_only_eml.extend_from_slice(b"\r\n\r\n");
    }

    let parser = MessageParser::default();
    if let Some(msg) = parser.parse(&header_only_eml) {
        let subject = msg
            .subject()
            .map(decode_rfc2047_header)
            .unwrap_or_default();
        let (from_name, from_addr) = extract_first_sender(msg.from());
        let to_addrs = format_addresses(msg.all_to());
        let cc_addrs = format_addresses(msg.all_cc());
        let date_ts = msg.date().map(|d| d.to_timestamp()).unwrap_or(0);
        let rfc_message_id = msg.message_id().and_then(normalize_msg_id_token);
        let in_reply_to = match msg.in_reply_to() {
            HeaderValue::Text(s) => normalize_msg_id_token(s),
            HeaderValue::TextList(l) => l.iter().find_map(|s| normalize_msg_id_token(s)),
            _ => None,
        };
        let references = extract_references(msg.references());
        let has_regular_attachment = attachments
            .iter()
            .any(|a| !a.is_hidden_inline(None, MessageSyncState::HeadersOnly));
        let thread_id = references
            .first()
            .map(String::as_str)
            .or(in_reply_to.as_deref())
            .or(rfc_message_id.as_deref())
            .map(|m| format!("thr_{m}"))
            .unwrap_or_else(|| format!("thr_{}", params.id));

        return MessageDetail {
            header: MessageHeader {
                id: params.id,
                account_id: params.account_id.to_string(),
                folder_id: params.folder_id.to_string(),
                imap_uid: params.imap_uid,
                rfc_message_id,
                in_reply_to,
                references,
                thread_id,
                subject,
                from_name,
                from_addr,
                to_addrs,
                cc_addrs,
                date_ts,
                snippet: String::new(),
                is_read: params.is_read,
                is_starred: params.is_starred,
                has_attachment: has_regular_attachment,
                size_bytes,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::HeadersOnly,
                sender_auth,
            },
            text_body: String::new(),
            html_body: None,
            attachments,
        };
    }

    let has_regular_attachment = attachments
        .iter()
        .any(|a| !a.is_hidden_inline(None, MessageSyncState::HeadersOnly));
    MessageDetail {
        header: MessageHeader {
            id: params.id.clone(),
            account_id: params.account_id.to_string(),
            folder_id: params.folder_id.to_string(),
            imap_uid: params.imap_uid,
            rfc_message_id: None,
            in_reply_to: None,
            references: vec![],
            thread_id: format!("thr_{}", params.id),
            subject: "(未解析主题)".to_string(),
            from_name: None,
            from_addr: String::new(),
            to_addrs: String::new(),
            cc_addrs: String::new(),
            date_ts: 0,
            snippet: String::new(),
            is_read: params.is_read,
            is_starred: params.is_starred,
            has_attachment: has_regular_attachment,
            size_bytes,
            eml_rel_path: String::new(),
            content_sha256: String::new(),
            sync_state: MessageSyncState::HeadersOnly,
            sender_auth,
        },
        text_body: String::new(),
        html_body: None,
        attachments,
    }
}

/// Extract attachment bytes on-demand from a raw `.eml` payload by `part_index`.
pub fn extract_attachment_bytes(raw_eml: &[u8], part_index: usize) -> Option<(String, Vec<u8>)> {
    let msg = MessageParser::default().parse(raw_eml)?;
    let att = msg.attachments().nth(part_index)?;
    let name = att
        .attachment_name()
        .map(decode_rfc2047_header)
        .unwrap_or_else(|| format!("attachment_{part_index}"));
    Some((sanitize_windows_filename(&name), att.contents().to_vec()))
}

/// Extract multiple attachments by `part_index` in a single `MessageParser::parse` pass.
pub fn extract_attachments_by_indices(
    raw_eml: &[u8],
    indices: &[usize],
) -> std::collections::HashMap<usize, Vec<u8>> {
    let mut out = std::collections::HashMap::new();
    if indices.is_empty() {
        return out;
    }
    let Some(msg) = MessageParser::default().parse(raw_eml) else {
        return out;
    };
    let wanted: std::collections::HashSet<usize> = indices.iter().copied().collect();
    for (idx, att) in msg.attachments().enumerate() {
        if wanted.contains(&idx) {
            out.insert(idx, att.contents().to_vec());
        }
    }
    out
}

/// Extract the formatted `Reply-To` address list from raw `.eml` headers, if present.
pub fn extract_reply_to(raw_eml: &[u8]) -> Option<String> {
    let msg = MessageParser::default().parse(raw_eml)?;
    let formatted = format_address_list(msg.reply_to());
    if formatted.trim().is_empty() {
        None
    } else {
        Some(formatted)
    }
}

fn unfold_headers(raw_eml: &[u8]) -> Vec<(String, String)> {
    let header_end = find_header_end(raw_eml);
    let header_text = String::from_utf8_lossy(&raw_eml[..header_end]);
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in header_text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some((_, val)) = headers.last_mut() {
                if !val.is_empty() {
                    val.push(' ');
                }
                val.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    headers
}

fn is_valid_https_header_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return false;
    }
    let Some(rest) = trimmed
        .as_bytes()
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case(b"https://"))
        .map(|_| &trimmed[8..])
    else {
        return false;
    };
    let rest = rest.split('#').next().unwrap_or(rest);
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return false;
    }
    let host = if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            return false;
        };
        &authority[1..end]
    } else if let Some((h, port_str)) = authority.rsplit_once(':') {
        if port_str.parse::<u16>().is_err() {
            return false;
        }
        h
    } else {
        authority
    };
    !host.is_empty() && (host.contains('.') || host.contains(':'))
}

/// Extract an RFC 8058 One-Click Unsubscribe `https://` URL strictly from RFC 5322 headers.
/// Returns `Some(url)` only when `List-Unsubscribe-Post` declares `List-Unsubscribe=One-Click`
/// and `List-Unsubscribe` contains a valid `https://` URI. Never inspects the message body.
pub fn extract_one_click_unsubscribe_url(raw_eml: &[u8]) -> Option<String> {
    let headers = unfold_headers(raw_eml);
    let has_one_click_post = headers.iter().any(|(k, v)| {
        k == "list-unsubscribe-post"
            && v.split(';').any(|part| {
                if let Some((pk, pv)) = part.split_once('=') {
                    pk.trim().eq_ignore_ascii_case("list-unsubscribe")
                        && pv.trim().eq_ignore_ascii_case("one-click")
                } else {
                    false
                }
            })
    });
    if !has_one_click_post {
        return None;
    }
    for (k, v) in headers {
        if k != "list-unsubscribe" {
            continue;
        }
        let mut cursor = v.as_str();
        while let Some(open) = cursor.find('<') {
            let after = &cursor[open + 1..];
            let Some(close) = after.find('>') else {
                break;
            };
            let candidate = after[..close].trim();
            if is_valid_https_header_url(candidate) {
                return Some(candidate.to_string());
            }
            cursor = &after[close + 1..];
        }
    }
    None
}

pub fn strip_html_tags_for_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut cleaned = String::with_capacity(html.len());
    let mut cursor = 0usize;
    let mut next_style = lower.find("<style");
    let mut next_script = lower.find("<script");
    while cursor < html.len() {
        if let Some(pos) = next_style
            && pos < cursor
        {
            next_style = lower[cursor..].find("<style").map(|i| cursor + i);
        }
        if let Some(pos) = next_script
            && pos < cursor
        {
            next_script = lower[cursor..].find("<script").map(|i| cursor + i);
        }
        let skip_start = match (next_style, next_script) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(start) = skip_start else {
            cleaned.push_str(&html[cursor..]);
            break;
        };
        cleaned.push_str(&html[cursor..start]);
        let end_tag = if next_style == Some(start) {
            "</style>"
        } else {
            "</script>"
        };
        if let Some(rel_end) = lower[start..].find(end_tag) {
            cursor = start + rel_end + end_tag.len();
        } else {
            break;
        }
    }

    let mut out = String::with_capacity(cleaned.len());
    let mut in_tag = false;
    for ch in cleaned.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_x_mozilla_status_flags() {
        let raw = b"From: a@b.com\r\nX-Mozilla-Status: 0005\r\nSubject: Hi\r\n\r\nBody";
        let st = parse_x_mozilla_status(raw).expect("status");
        assert!(st.is_read);
        assert!(st.is_starred);
        assert!(!st.is_expunged);

        let exp = b"X-Mozilla-Status: 0009\r\nSubject: Deleted\r\n\r\nBody";
        let st2 = parse_x_mozilla_status(exp).expect("expunged");
        assert!(st2.is_expunged);
    }

    #[test]
    fn parses_gb18030_eml_and_extracts_attachment_on_demand() {
        let raw = concat!(
            "From: =?UTF-8?B?5byg5LiJ?= <zhang@qq.com>\r\n",
            "To: alice@163.com\r\n",
            "Message-ID: <inv-2026@qq.com>\r\n",
            "Date: Fri, 20 Dec 2026 08:00:00 +0800\r\n",
            "Subject: =?UTF-8?B?MjAyNuW5tOWPkeelqA==?=\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"B1\"\r\n\r\n",
            "--B1\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "请查收发票附件。\r\n",
            "--B1\r\n",
            "Content-Type: application/pdf; name=\"invoice.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"invoice.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "JVBERi0xLjQK\r\n",
            "--B1--\r\n"
        )
        .as_bytes();

        let detail = parse_eml_bytes(
            raw,
            ParseEmlParams {
                id: "m1".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/Inbox/2026-12/1797724800_m1.eml".into(),
                content_sha256: "abc".into(),
                is_read: true,
                is_starred: false,
            },
        );
        assert_eq!(detail.header.subject, "2026年发票");
        assert_eq!(detail.header.from_name.as_deref(), Some("张三"));
        assert_eq!(detail.header.rfc_message_id.as_deref(), Some("<inv-2026@qq.com>"));
        assert_eq!(detail.attachments.len(), 1);
        assert_eq!(detail.attachments[0].filename, "invoice.pdf");

        let (fname, bytes) = extract_attachment_bytes(raw, 0).expect("att bytes");
        assert_eq!(fname, "invoice.pdf");
        assert_eq!(bytes, b"%PDF-1.4\n");
    }

    #[test]
    fn resolves_reply_thread_from_references_and_extracts_reply_to() {
        let raw = concat!(
            "From: sender@qq.com\r\n",
            "Reply-To: Support Team <support@qq.com>\r\n",
            "To: user@163.com, \"dup@corp.com\" <dup@corp.com>\r\n",
            "Message-ID: <reply-2@qq.com>\r\n",
            "In-Reply-To: <reply-1@qq.com>\r\n",
            "References: <root@qq.com> <reply-1@qq.com>\r\n",
            "Subject: Re: Invoice\r\n\r\n",
            "Body\r\n"
        )
        .as_bytes();
        let detail = parse_eml_bytes(
            raw,
            ParseEmlParams {
                id: "m2".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/INBOX/2026-12/1_m2.eml".into(),
                content_sha256: "sha".into(),
                is_read: false,
                is_starred: false,
            },
        );
        assert_eq!(detail.header.thread_id, "thr_<root@qq.com>");
        assert_eq!(detail.header.to_addrs, "user@163.com, dup@corp.com");
        assert_eq!(
            detail.header.references,
            vec!["<root@qq.com>".to_string(), "<reply-1@qq.com>".to_string()]
        );
        assert_eq!(
            extract_reply_to(raw).as_deref(),
            Some("Support Team <support@qq.com>")
        );
    }

    #[test]
    fn keeps_plaintext_html_body_none_ignores_style_text_and_handles_empty_msgid() {
        let raw_plain = concat!(
            "From: a@x.com\r\n",
            "Message-ID: <>\r\n",
            "Subject: Plain & Test\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "Check 1 < 2 & keep &lt;code&gt;\r\n"
        )
        .as_bytes();
        let detail = parse_eml_bytes(
            raw_plain,
            ParseEmlParams {
                id: "m_plain".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/INBOX/2026-12/1_m_plain.eml".into(),
                content_sha256: "sha".into(),
                is_read: false,
                is_starred: false,
            },
        );
        assert!(detail.html_body.is_none());
        assert!(detail.header.rfc_message_id.is_none());
        assert!(detail.text_body.contains("&lt;code&gt;"));

        let stripped = strip_html_tags_for_text(
            "<style>.hidden{color:red;}</style><p>Hello &amp; World</p><script>bad()</script>",
        );
        assert_eq!(stripped, "Hello & World");
    }

    #[test]
    fn parses_header_only_bytes_with_external_attachments() {
        let raw_hdr = b"From: =?UTF-8?B?5ZGo5piO?= <fin@partner.cn>\r\nTo: me@example.com\r\nSubject: =?UTF-8?B?5Y+R56Wo5qC45a+5?=\r\nDate: Mon, 21 Dec 2026 10:00:00 +0800\r\nMessage-ID: <h1@partner.cn>\r\n";
        let atts = vec![AttachmentMeta {
            id: "a1".into(),
            message_id: "m_hdr".into(),
            filename: "report.pdf".into(),
            content_type: "application/pdf".into(),
            size_bytes: 2048,
            content_id: None,
            part_index: 0,
            imap_section: Some("2".into()),
            is_cached: false,
            is_inline: false,
        }];
        let detail = parse_header_only_bytes(
            raw_hdr,
            ParseEmlParams {
                id: "m_hdr".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: Some(42),
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: false,
                is_starred: false,
            },
            10_240,
            atts,
        );
        assert_eq!(detail.header.sync_state, MessageSyncState::HeadersOnly);
        assert_eq!(detail.header.from_name.as_deref(), Some("周明"));
        assert_eq!(detail.header.subject, "发票核对");
        assert_eq!(detail.header.size_bytes, 10_240);
        assert!(detail.header.has_attachment);
        assert!(detail.text_body.is_empty());
        assert_eq!(detail.attachments[0].imap_section.as_deref(), Some("2"));
        assert!(!detail.attachments[0].is_cached);
    }

    #[test]
    fn classifies_body_and_signature_images_as_inline_and_keeps_regular_attachments() {
        let raw = concat!(
            "From: sender@corp.com\r\n",
            "To: me@corp.com\r\n",
            "Subject: Re: PO Update\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"MIX\"\r\n\r\n",
            "--MIX\r\n",
            "Content-Type: multipart/related; boundary=\"REL\"\r\n\r\n",
            "--REL\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>See logo <img src=\"cid:image001.png@01DC\"/></p><!--[if gte vml 1]><v:imagedata src=\"cid:vml%40corp.com\"/></v:shape><![endif]-->\r\n",
            "--REL\r\n",
            "Content-Type: image/png; name=\"image001.png\"\r\n",
            "Content-Disposition: inline; filename=\"image001.png\"\r\n",
            "Content-ID: <image001.png@01DC>\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--REL\r\n",
            "Content-Type: image/png; name=\"image002.png\"\r\n",
            "Content-Disposition: attachment; filename=\"image002.png\"\r\n",
            "Content-ID: <image002.png@01DC>\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--REL\r\n",
            "Content-Type: image/png; name=\"image.png\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--REL--\r\n",
            "--MIX\r\n",
            "Content-Type: image/png; name=\"vml_sig.png\"\r\n",
            "Content-Disposition: attachment; filename=\"vml_sig.png\"\r\n",
            "Content-ID: <vml@corp.com>\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--MIX\r\n",
            "Content-Type: image/png; name=\"site_photo.png\"\r\n",
            "Content-Disposition: attachment; filename=\"site_photo.png\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--MIX\r\n",
            "Content-Type: application/pdf; name=\"drawing.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"drawing.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "JVBERi0xLjQK\r\n",
            "--MIX--\r\n"
        )
        .as_bytes();

        let detail = parse_eml_bytes(
            raw,
            ParseEmlParams {
                id: "m_sig".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/INBOX/2026-12/1_m_sig.eml".into(),
                content_sha256: "sha".into(),
                is_read: false,
                is_starred: false,
            },
        );
        assert!(detail.header.has_attachment);
        let inline_names: Vec<&str> = detail
            .attachments
            .iter()
            .filter(|a| a.is_inline)
            .map(|a| a.filename.as_str())
            .collect();
        let regular_names: Vec<&str> = detail
            .attachments
            .iter()
            .filter(|a| !a.is_inline)
            .map(|a| a.filename.as_str())
            .collect();
        assert_eq!(
            inline_names,
            vec!["image001.png", "image002.png", "image.png", "vml_sig.png"]
        );
        assert_eq!(regular_names, vec!["site_photo.png", "drawing.pdf"]);

        // Signature-only message (no regular attachments) must have has_attachment == false.
        let sig_only = concat!(
            "From: sender@corp.com\r\n",
            "To: me@corp.com\r\n",
            "Subject: Thanks\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/related; boundary=\"R1\"\r\n\r\n",
            "--R1\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>Thanks</p><img src=\"cid:sig@corp.com\"/>\r\n",
            "--R1\r\n",
            "Content-Type: image/png; name=\"image001.png\"\r\n",
            "Content-Disposition: inline; filename=\"image001.png\"\r\n",
            "Content-ID: <sig@corp.com>\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--R1--\r\n"
        )
        .as_bytes();
        let sig_detail = parse_eml_bytes(
            sig_only,
            ParseEmlParams {
                id: "m_sig_only".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: None,
                eml_rel_path: "Mail/acc1/INBOX/2026-12/1_m_sig_only.eml".into(),
                content_sha256: "sha".into(),
                is_read: false,
                is_starred: false,
            },
        );
        assert!(!sig_detail.header.has_attachment);
        assert_eq!(sig_detail.attachments.len(), 1);
        assert!(sig_detail.attachments[0].is_inline);
    }

    #[test]
    fn extracts_rfc8058_one_click_unsubscribe_strictly_from_headers() {
        let valid = concat!(
            "From: news@example.com\r\n",
            "List-Unsubscribe: <mailto:unsub@example.com>,\r\n",
            " <https://unsubscribe.example.com/oneclick?id=abc>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            "Subject: Weekly Update\r\n\r\n",
            "Body\r\n"
        )
        .as_bytes();
        assert_eq!(
            extract_one_click_unsubscribe_url(valid).as_deref(),
            Some("https://unsubscribe.example.com/oneclick?id=abc")
        );

        let missing_post = concat!(
            "From: news@example.com\r\n",
            "List-Unsubscribe: <https://unsubscribe.example.com/oneclick>\r\n",
            "Subject: Weekly\r\n\r\nBody"
        )
        .as_bytes();
        assert!(extract_one_click_unsubscribe_url(missing_post).is_none());

        let wrong_post = concat!(
            "From: news@example.com\r\n",
            "List-Unsubscribe: <https://unsubscribe.example.com/oneclick>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=Manual\r\n",
            "Subject: Weekly\r\n\r\nBody"
        )
        .as_bytes();
        assert!(extract_one_click_unsubscribe_url(wrong_post).is_none());

        let http_only = concat!(
            "From: news@example.com\r\n",
            "List-Unsubscribe: <http://unsubscribe.example.com/oneclick>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            "Subject: Weekly\r\n\r\nBody"
        )
        .as_bytes();
        assert!(extract_one_click_unsubscribe_url(http_only).is_none());

        let mailto_only = concat!(
            "From: news@example.com\r\n",
            "List-Unsubscribe: <mailto:unsub@example.com>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            "Subject: Weekly\r\n\r\nBody"
        )
        .as_bytes();
        assert!(extract_one_click_unsubscribe_url(mailto_only).is_none());

        let userinfo_url = concat!(
            "From: news@example.com\r\n",
            "List-Unsubscribe: <https://good.com@127.0.0.1/unsub>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
            "Subject: Weekly\r\n\r\nBody"
        )
        .as_bytes();
        assert!(extract_one_click_unsubscribe_url(userinfo_url).is_none());

        let body_spoof = concat!(
            "From: news@example.com\r\n",
            "Subject: Weekly\r\n\r\n",
            "List-Unsubscribe: <https://evil.example.com/unsub>\r\n",
            "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"
        )
        .as_bytes();
        assert!(extract_one_click_unsubscribe_url(body_spoof).is_none());
    }

    proptest::proptest! {
        #[test]
        fn prop_eml_parsers_never_panic_on_arbitrary_bytes(
            raw in proptest::collection::vec(proptest::arbitrary::any::<u8>(), 0..512),
            part_index in 0usize..4,
        ) {
            let _ = parse_x_mozilla_status(&raw);
            let _ = extract_reply_to(&raw);
            let _ = extract_one_click_unsubscribe_url(&raw);
            let _ = extract_attachment_bytes(&raw, part_index);
            let detail = parse_eml_bytes(
                &raw,
                ParseEmlParams {
                    id: "fuzz_id".into(),
                    account_id: "acc",
                    folder_id: "fld",
                    imap_uid: None,
                    eml_rel_path: "Mail/acc/INBOX/1970-01/0_fuzz.eml".into(),
                    content_sha256: "sha".into(),
                    is_read: false,
                    is_starred: false,
                },
            );
            proptest::prop_assert_eq!(detail.header.id, "fuzz_id");
        }
    }

    #[test]
    fn canonical_message_id_and_auto_reply_bounce_detection() {
        assert_eq!(
            canonical_message_id_key(" <Msg-123@Example.COM> "),
            Some("msg-123@example.com".into())
        );
        assert_eq!(
            canonical_message_id_key("msg-123@example.com"),
            Some("msg-123@example.com".into())
        );
        assert_eq!(canonical_message_id_key(" <> "), None);
        assert_eq!(
            extract_bare_email_lower("张明 <Zhang.Ming@Example.ORG>"),
            "zhang.ming@example.org"
        );

        let ooo = b"From: partner@example.com\r\nAuto-Submitted: auto-replied\r\nSubject: Out of Office\r\n\r\nOOO";
        assert!(is_auto_reply_or_bounce_headers(ooo));

        let auto_gen = b"From: bot@example.com\r\nAuto-Submitted: auto-generated; owner=example\r\nSubject: Auto\r\n\r\nHi";
        assert!(is_auto_reply_or_bounce_headers(auto_gen));

        let explicit_no = b"From: human@example.com\r\nAuto-Submitted: no\r\nSubject: Re: Budget\r\n\r\nSounds good";
        assert!(!is_auto_reply_or_bounce_headers(explicit_no));

        let x_autoreply = b"From: human@example.com\r\nX-Autoreply: yes\r\nSubject: Vacation\r\n\r\nAway";
        assert!(is_auto_reply_or_bounce_headers(x_autoreply));

        let bounce_rp = b"Return-Path: <>\r\nFrom: mail@example.com\r\nSubject: Notice\r\n\r\nFailed";
        assert!(is_auto_reply_or_bounce_headers(bounce_rp));

        let bounce_dsn = b"From: postmaster@example.com\r\nContent-Type: multipart/report; report-type=delivery-status; boundary=b\r\nSubject: Delivery Status Notification\r\n\r\n--b--";
        assert!(is_auto_reply_or_bounce_headers(bounce_dsn));

        let bounce_daemon = b"From: Mail Delivery Subsystem <MAILER-DAEMON@example.com>\r\nSubject: Returned mail\r\n\r\nUser unknown";
        assert!(is_auto_reply_or_bounce_headers(bounce_daemon));

        let normal_outlook = b"From: colleague@example.com\r\nX-Auto-Response-Suppress: DR, OOF, AutoReply\r\nSubject: Re: Plan\r\n\r\nApproved";
        assert!(!is_auto_reply_or_bounce_headers(normal_outlook));
    }
}

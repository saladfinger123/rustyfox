use mail_parser::{Address, HeaderValue, MessageParser, MimeHeaders};

use crate::{
    mime::{decode_bytes_with_charset, decode_rfc2047_header, sanitize_windows_filename},
    model::{AttachmentMeta, MessageDetail, MessageHeader},
    threading::normalize_subject,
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
    for i in 0..raw.len().saturating_sub(1) {
        if raw[i] == b'\n' && raw[i + 1] == b'\n' {
            return i + 1;
        }
        if i + 3 < raw.len()
            && raw[i] == b'\r'
            && raw[i + 1] == b'\n'
            && raw[i + 2] == b'\r'
            && raw[i + 3] == b'\n'
        {
            return i + 2;
        }
    }
    raw.len().min(64 * 1024)
}

fn format_address_list(addr: Option<&Address<'_>>) -> String {
    let Some(addr) = addr else {
        return String::new();
    };
    let mut parts = Vec::new();
    for item in addr.iter() {
        let email = item.address().unwrap_or("").trim();
        let name = item.name().map(decode_rfc2047_header).unwrap_or_default();
        if !name.is_empty() && !email.is_empty() {
            parts.push(format!("{name} <{email}>"));
        } else if !email.is_empty() {
            parts.push(email.to_string());
        } else if !name.is_empty() {
            parts.push(name);
        }
    }
    parts.join(", ")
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
pub fn parse_eml_bytes(raw_eml: &[u8], params: ParseEmlParams<'_>) -> MessageDetail {
    let parser = MessageParser::default();
    let parsed = parser.parse(raw_eml);

    if let Some(msg) = parsed {
        let subject = msg
            .subject()
            .map(decode_rfc2047_header)
            .unwrap_or_default();
        let (from_name, from_addr) = extract_first_sender(msg.from());
        let to_addrs = format_address_list(msg.to());
        let cc_addrs = format_address_list(msg.cc());
        let date_ts = msg.date().map(|d| d.to_timestamp()).unwrap_or(0);
        let rfc_message_id = msg.message_id().map(|s| format!("<{}>", s.trim_matches(['<', '>'])));
        let in_reply_to = match msg.in_reply_to() {
            HeaderValue::Text(s) => Some(format!("<{}>", s.trim().trim_matches(['<', '>']))),
            HeaderValue::TextList(l) => l
                .first()
                .map(|s| format!("<{}>", s.trim().trim_matches(['<', '>']))),
            _ => None,
        };
        let references = extract_references(msg.references());

        let html_body = msg.body_html(0).map(|cow| cow.into_owned());
        let text_body = msg
            .body_text(0)
            .map(|cow| cow.into_owned())
            .or_else(|| html_body.as_deref().map(strip_html_tags_for_text))
            .unwrap_or_default();
        let snippet = build_snippet(&text_body);

        let mut attachments = Vec::new();
        for (idx, att) in msg.attachments().enumerate() {
            let raw_name = att
                .attachment_name()
                .map(decode_rfc2047_header)
                .unwrap_or_else(|| format!("attachment_{idx}"));
            let filename = sanitize_windows_filename(&raw_name);
            let content_type = att
                .content_type()
                .map(|ct| match ct.subtype() {
                    Some(sub) => format!("{}/{sub}", ct.ctype()),
                    None => ct.ctype().to_string(),
                })
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let content_id = att.content_id().map(|s| s.trim_matches(['<', '>']).to_string());
            attachments.push(AttachmentMeta {
                id: format!("{}_att_{idx}", params.id),
                message_id: params.id.clone(),
                filename,
                content_type,
                size_bytes: att.contents().len() as u64,
                content_id,
                part_index: idx,
            });
        }

        let norm_subj = normalize_subject(&subject);
        let thread_id = references
            .first()
            .map(String::as_str)
            .or(in_reply_to.as_deref())
            .or(rfc_message_id.as_deref())
            .map(|m| format!("thr_{m}"))
            .unwrap_or_else(|| {
                if norm_subj.is_empty() {
                    format!("thr_{}", params.id)
                } else {
                    format!("thr_subj_{}", norm_subj.to_lowercase())
                }
            });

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
            has_attachment: !attachments.is_empty(),
            size_bytes: raw_eml.len() as u64,
            eml_rel_path: params.eml_rel_path,
            content_sha256: params.content_sha256,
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
        },
        text_body: fallback_text,
        html_body: None,
        attachments: vec![],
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

fn strip_html_tags_for_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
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
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
            "To: user@163.com\r\n",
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
        assert_eq!(
            detail.header.references,
            vec!["<root@qq.com>".to_string(), "<reply-1@qq.com>".to_string()]
        );
        assert_eq!(
            extract_reply_to(raw).as_deref(),
            Some("Support Team <support@qq.com>")
        );
    }

    proptest::proptest! {
        #[test]
        fn prop_eml_parsers_never_panic_on_arbitrary_bytes(
            raw in proptest::collection::vec(proptest::arbitrary::any::<u8>(), 0..512),
            part_index in 0usize..4,
        ) {
            let _ = parse_x_mozilla_status(&raw);
            let _ = extract_reply_to(&raw);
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
}

use encoding_rs::{Encoding, GB18030, UTF_8};

use crate::model::Contact;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedVcardContact {
    pub display_name: String,
    pub email: String,
    pub group_name: String,
    pub notes: String,
}

fn decode_bytes_with_charset(bytes: &[u8], charset: Option<&str>) -> String {
    if let Some(cs) = charset.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = cs.to_ascii_lowercase();
        if matches!(lower.as_str(), "gb2312" | "gbk" | "gb18030" | "gb_2312-80") {
            let (cow, _, _) = GB18030.decode(bytes);
            return cow.into_owned();
        }
        if let Some(enc) = Encoding::for_label(lower.as_bytes()) {
            let (cow, _, _) = enc.decode(bytes);
            return cow.into_owned();
        }
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let (cow, _, _) = GB18030.decode(bytes);
    cow.into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_quoted_printable(raw: &str, charset: Option<&str>) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 2 < bytes.len()
                && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
            {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' {
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    decode_bytes_with_charset(&out, charset)
}

fn unescape_vcard_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn escape_vcard_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {}
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

/// Unfold RFC 2425/6350 folded lines and vCard 2.1 Quoted-Printable soft line breaks.
fn unfold_vcard_lines(text: &str) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = Vec::new();
    let mut pending_qp_soft = false;

    for raw_line in normalized.split('\n') {
        if pending_qp_soft && let Some(last) = lines.last_mut() {
            last.push_str(raw_line);
            pending_qp_soft = last.ends_with('=');
            if pending_qp_soft {
                last.pop();
            }
            continue;
        }
        if (raw_line.starts_with(' ') || raw_line.starts_with('\t'))
            && let Some(last) = lines.last_mut()
        {
            last.push_str(&raw_line[1..]);
            continue;
        }
        let mut line = raw_line.to_string();
        let is_qp_line = line
            .split_once(':')
            .is_some_and(|(lhs, _)| lhs.to_ascii_uppercase().contains("QUOTED-PRINTABLE"));
        if is_qp_line && line.ends_with('=') {
            line.pop();
            pending_qp_soft = true;
        } else {
            pending_qp_soft = false;
        }
        lines.push(line);
    }
    lines
}

fn decode_vcard_value(params: &str, raw_val: &str) -> String {
    let mut is_qp = false;
    let mut charset: Option<String> = None;
    for seg in params.split(';') {
        let seg = seg.trim();
        let upper = seg.to_ascii_uppercase();
        if upper == "QUOTED-PRINTABLE" || upper == "ENCODING=QUOTED-PRINTABLE" {
            is_qp = true;
        } else if let Some(rest) = upper.strip_prefix("CHARSET=") {
            charset = Some(rest.trim_matches('"').to_string());
        }
    }
    if is_qp {
        decode_quoted_printable(raw_val, charset.as_deref())
    } else {
        unescape_vcard_text(raw_val)
    }
}

fn format_n_fallback(raw: &str) -> String {
    let parts: Vec<&str> = raw.split(';').map(str::trim).collect();
    let family = parts.first().copied().unwrap_or("");
    let given = parts.get(1).copied().unwrap_or("");
    if family.is_empty() && given.is_empty() {
        return String::new();
    }
    let has_cjk = family.chars().chain(given.chars()).any(|c| c as u32 >= 0x4E00);
    if has_cjk {
        format!("{family}{given}").trim().to_string()
    } else {
        format!("{given} {family}").trim().to_string()
    }
}

/// Parse standard vCard 2.1 / 3.0 / 4.0 bytes (including Foxmail UTF-8 / GB18030 / QP exports).
pub fn parse_vcard(raw: &[u8]) -> Vec<ParsedVcardContact> {
    let text = match std::str::from_utf8(raw) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        Err(_) => {
            let (cow, _, had_err) = UTF_8.decode(raw);
            if !had_err {
                cow.trim_start_matches('\u{feff}').to_string()
            } else {
                let (gb, _, _) = GB18030.decode(raw);
                gb.trim_start_matches('\u{feff}').to_string()
            }
        }
    };

    let mut out: Vec<ParsedVcardContact> = Vec::new();
    let mut in_card = false;
    let mut fn_name = String::new();
    let mut n_name = String::new();
    let mut nick_name = String::new();
    let mut emails: Vec<String> = Vec::new();
    let mut group_name = String::new();
    let mut org_name = String::new();
    let mut title = String::new();
    let mut phones: Vec<String> = Vec::new();
    let mut notes = String::new();

    for line in unfold_vcard_lines(&text) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper == "BEGIN:VCARD" {
            in_card = true;
            fn_name.clear();
            n_name.clear();
            nick_name.clear();
            emails.clear();
            group_name.clear();
            org_name.clear();
            title.clear();
            phones.clear();
            notes.clear();
            continue;
        }
        if upper == "END:VCARD" {
            if in_card {
                let display = if !fn_name.trim().is_empty() {
                    fn_name.trim().to_string()
                } else if !n_name.trim().is_empty() {
                    n_name.trim().to_string()
                } else {
                    nick_name.trim().to_string()
                };
                let grp = if !group_name.trim().is_empty() {
                    group_name.trim().to_string()
                } else {
                    org_name.trim().to_string()
                };
                let mut extra_notes: Vec<String> = Vec::new();
                if !title.trim().is_empty() {
                    extra_notes.push(format!("Title: {}", title.trim()));
                }
                for ph in phones.drain(..) {
                    if !ph.is_empty() {
                        extra_notes.push(format!("Phone: {ph}"));
                    }
                }
                if !notes.trim().is_empty() {
                    extra_notes.push(notes.trim().to_string());
                }
                let combined_notes = if extra_notes.len() == 1 && !notes.trim().is_empty() {
                    notes.trim().to_string()
                } else {
                    extra_notes.join(" | ")
                };

                let mut seen_emails = std::collections::HashSet::new();
                for email in emails.drain(..) {
                    let clean_email = email
                        .trim()
                        .strip_prefix("mailto:")
                        .or_else(|| email.trim().strip_prefix("MAILTO:"))
                        .unwrap_or(email.trim())
                        .trim_matches(['<', '>'])
                        .to_lowercase();
                    if clean_email.contains('@')
                        && !clean_email.contains(char::is_whitespace)
                        && seen_emails.insert(clean_email.clone())
                    {
                        out.push(ParsedVcardContact {
                            display_name: if display.is_empty() {
                                clean_email
                                    .split('@')
                                    .next()
                                    .unwrap_or(&clean_email)
                                    .to_string()
                            } else {
                                display.clone()
                            },
                            email: clean_email,
                            group_name: grp.clone(),
                            notes: combined_notes.clone(),
                        });
                    }
                }
            }
            in_card = false;
            continue;
        }
        if !in_card {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once(':') else {
            continue;
        };
        let (prop_raw, params) = match lhs.split_once(';') {
            Some((p, rest)) => (p, rest),
            None => (lhs, ""),
        };
        // Strip optional vCard item prefix like "item1.EMAIL"
        let prop = prop_raw
            .rsplit_once('.')
            .map(|(_, p)| p)
            .unwrap_or(prop_raw)
            .trim()
            .to_ascii_uppercase();

        match prop.as_str() {
            "FN" => {
                let decoded = decode_vcard_value(params, rhs);
                if !decoded.trim().is_empty() {
                    fn_name = decoded;
                }
            }
            "N" => {
                let decoded = decode_vcard_value(params, rhs);
                let formatted = format_n_fallback(&decoded);
                if !formatted.is_empty() {
                    n_name = formatted;
                }
            }
            "NICKNAME" => {
                let decoded = decode_vcard_value(params, rhs);
                if !decoded.trim().is_empty() && nick_name.is_empty() {
                    nick_name = decoded;
                }
            }
            "TITLE" | "ROLE" => {
                let decoded = decode_vcard_value(params, rhs);
                if !decoded.trim().is_empty() && title.is_empty() {
                    title = decoded;
                }
            }
            "TEL" => {
                let decoded = decode_vcard_value(params, rhs);
                let clean_tel = decoded
                    .trim()
                    .strip_prefix("tel:")
                    .or_else(|| decoded.trim().strip_prefix("TEL:"))
                    .unwrap_or(decoded.trim())
                    .trim()
                    .to_string();
                if !clean_tel.is_empty() && !phones.contains(&clean_tel) {
                    phones.push(clean_tel);
                }
            }
            "EMAIL" => {
                let decoded = decode_vcard_value(params, rhs);
                for part in decoded.split([',', ';']) {
                    let e = part.trim().trim_matches(['<', '>']);
                    if e.contains('@') {
                        emails.push(e.to_string());
                    }
                }
            }
            "CATEGORIES" | "X-GROUP" => {
                let decoded = decode_vcard_value(params, rhs);
                if let Some(first) = decoded.split(',').map(str::trim).find(|s| !s.is_empty()) {
                    group_name = first.to_string();
                }
            }
            "ORG" => {
                let decoded = decode_vcard_value(params, rhs);
                if let Some(first) = decoded.split(';').map(str::trim).find(|s| !s.is_empty())
                    && org_name.is_empty()
                {
                    org_name = first.to_string();
                }
            }
            "NOTE" => {
                let decoded = decode_vcard_value(params, rhs);
                if !decoded.trim().is_empty() {
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(decoded.trim());
                }
            }
            _ => {}
        }
    }

    out
}

/// Export contacts to standard UTF-8 vCard 3.0 text.
pub fn export_vcard(contacts: &[Contact]) -> String {
    let mut out = String::new();
    for c in contacts {
        out.push_str("BEGIN:VCARD\r\n");
        out.push_str("VERSION:3.0\r\n");
        let name = if c.display_name.trim().is_empty() {
            c.email.split('@').next().unwrap_or(&c.email)
        } else {
            c.display_name.trim()
        };
        out.push_str(&format!("FN:{}\r\n", escape_vcard_text(name)));
        let clean_email: String = c.email.trim().chars().filter(|ch| !ch.is_control()).collect();
        out.push_str(&format!("EMAIL;TYPE=INTERNET:{clean_email}\r\n"));
        if !c.group_name.trim().is_empty() {
            out.push_str(&format!(
                "CATEGORIES:{}\r\n",
                escape_vcard_text(c.group_name.trim())
            ));
        }
        if !c.notes.trim().is_empty() {
            out.push_str(&format!("NOTE:{}\r\n", escape_vcard_text(c.notes.trim())));
        }
        out.push_str("END:VCARD\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_foxmail_qp_and_utf8_vcards_and_roundtrips_export() {
        let sample = concat!(
            "BEGIN:VCARD\r\n",
            "VERSION:2.1\r\n",
            "FN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=E5=BC=A0=E4=B8=89\r\n",
            "EMAIL;PREF;INTERNET:ZhangSan@QQ.com\r\n",
            "CATEGORIES:合作伙伴\r\n",
            "NOTE:第一行\\n第二行\r\n",
            "END:VCARD\r\n",
            "BEGIN:VCARD\r\n",
            "VERSION:3.0\r\n",
            "N:李;四;;;\r\n",
            "item1.EMAIL:lisi@163.com\r\n",
            "ORG:财务部\r\n",
            "END:VCARD\r\n"
        );
        let parsed = parse_vcard(sample.as_bytes());
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].display_name, "张三");
        assert_eq!(parsed[0].email, "zhangsan@qq.com");
        assert_eq!(parsed[0].group_name, "合作伙伴");
        assert_eq!(parsed[0].notes, "第一行\n第二行");

        assert_eq!(parsed[1].display_name, "李四");
        assert_eq!(parsed[1].email, "lisi@163.com");
        assert_eq!(parsed[1].group_name, "财务部");

        let contacts: Vec<Contact> = parsed
            .iter()
            .enumerate()
            .map(|(i, p)| Contact {
                id: format!("c_{i}"),
                display_name: p.display_name.clone(),
                email: p.email.clone(),
                group_name: p.group_name.clone(),
                notes: "Line 1\nLine 2".into(),
                frequency: 3,
                last_used_at: 100,
                created_at: 100,
            })
            .collect();
        let exported = export_vcard(&contacts);
        let reparsed = parse_vcard(exported.as_bytes());
        assert_eq!(reparsed.len(), 2);
        assert_eq!(reparsed[0].display_name, "张三");
        assert_eq!(reparsed[0].email, "zhangsan@qq.com");
        assert_eq!(reparsed[0].notes, "Line 1\nLine 2");
    }
}

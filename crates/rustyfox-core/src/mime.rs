use std::collections::HashMap;

use crate::model::FolderRole;

const RESERVED_WIN_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_js_ws(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'..='\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn trim_js(s: &str) -> &str {
    s.trim_matches(is_js_ws)
}

fn is_rfc_lws_only(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
}

fn is_rfc_lws_or_empty(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
}

fn normalize_charset(raw: &str) -> String {
    let c = trim_js(raw).to_ascii_lowercase().replace('_', "-");
    match c.as_str() {
        "gb2312" | "gbk" | "gb-2312" | "cp936" | "x-gbk" | "gb18030" => "gb18030".to_string(),
        "utf8" | "utf-8" => "utf-8".to_string(),
        "latin1" | "iso-8859-1" | "us-ascii" | "ascii" | "cp1252" | "windows-1252" => {
            "windows-1252".to_string()
        }
        "big5" | "cp950" => "big5".to_string(),
        "shift-jis" | "sjis" | "cp932" => "shift_jis".to_string(),
        _ => c,
    }
}

pub fn decode_bytes_with_charset(bytes: &[u8], charset: &str) -> String {
    let norm = normalize_charset(charset);
    if let Some(enc) = encoding_rs::Encoding::for_label(norm.as_bytes()) {
        let (cow, _, _) = enc.decode(bytes);
        return cow.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.strip_prefix('\u{FEFF}').unwrap_or(s).to_string();
    }
    let (cow, _, _) = encoding_rs::GB18030.decode(bytes);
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

fn decode_q_payload(payload: &str) -> Vec<u8> {
    let chars: Vec<char> = payload.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '_' {
            out.push(0x20);
        } else if ch == '=' && i + 2 < chars.len() {
            let c1 = chars[i + 1];
            let c2 = chars[i + 2];
            if c1.is_ascii()
                && c2.is_ascii()
                && let (Some(h), Some(l)) = (hex_val(c1 as u8), hex_val(c2 as u8))
            {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
            out.push(b'=');
        } else {
            out.push((ch as u32 & 0xff) as u8);
        }
        i += 1;
    }
    out
}

fn decode_b_payload(payload: &str) -> Vec<u8> {
    let mut vals: Vec<u8> = Vec::with_capacity(payload.len());
    for b in payload.bytes() {
        if b == b'=' {
            break;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i + 4 <= vals.len() {
        let n = (u32::from(vals[i]) << 18)
            | (u32::from(vals[i + 1]) << 12)
            | (u32::from(vals[i + 2]) << 6)
            | u32::from(vals[i + 3]);
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
        out.push((n & 0xff) as u8);
        i += 4;
    }
    let rem = vals.len() - i;
    if rem == 2 {
        let n = (u32::from(vals[i]) << 18) | (u32::from(vals[i + 1]) << 12);
        out.push(((n >> 16) & 0xff) as u8);
    } else if rem == 3 {
        let n = (u32::from(vals[i]) << 18)
            | (u32::from(vals[i + 1]) << 12)
            | (u32::from(vals[i + 2]) << 6);
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
    }
    out
}

struct EncodedWordMatch {
    start: usize,
    end: usize,
    charset: String,
    bytes: Vec<u8>,
}

fn find_rfc2047_matches(raw: &str) -> Vec<EncodedWordMatch> {
    let mut matches = Vec::new();
    let bytes = raw.as_bytes();
    let mut pos = 0;
    while pos + 2 <= bytes.len() {
        let Some(rel) = raw[pos..].find("=?") else {
            break;
        };
        let start = pos + rel;
        let rest = &raw[start + 2..];

        let mut charset_end = None;
        let mut ok = true;
        let mut q1 = None;
        for (off, ch) in rest.char_indices() {
            if ch == '?' {
                q1 = Some(off);
                if charset_end.is_none() {
                    charset_end = Some(off);
                }
                break;
            }
            if is_js_ws(ch) {
                ok = false;
                break;
            }
            if ch == '*' && charset_end.is_none() {
                charset_end = Some(off);
            }
        }
        let (Some(q1_off), Some(cs_end)) = (q1, charset_end) else {
            pos = start + 2;
            continue;
        };
        if !ok || cs_end == 0 {
            pos = start + 2;
            continue;
        }
        let after_q1 = &rest[q1_off + 1..];
        let mut a_chars = after_q1.chars();
        let Some(enc_ch) = a_chars.next() else {
            pos = start + 2;
            continue;
        };
        if !matches!(enc_ch, 'B' | 'b' | 'Q' | 'q') || a_chars.next() != Some('?') {
            pos = start + 2;
            continue;
        }
        let payload_part = &after_q1[2..];
        let mut payload_end = None;
        for (off, ch) in payload_part.char_indices() {
            if ch == '?' {
                if payload_part[off..].starts_with("?=") {
                    payload_end = Some(off);
                }
                break;
            }
            if is_js_ws(ch) {
                break;
            }
        }
        let Some(p_end) = payload_end else {
            pos = start + 2;
            continue;
        };
        let charset = normalize_charset(&rest[..cs_end]);
        let payload = &payload_part[..p_end];
        let decoded_bytes = if matches!(enc_ch, 'B' | 'b') {
            decode_b_payload(payload)
        } else {
            decode_q_payload(payload)
        };
        let end = start + 2 + q1_off + 1 + 2 + p_end + 2;
        matches.push(EncodedWordMatch {
            start,
            end,
            charset,
            bytes: decoded_bytes,
        });
        pos = end;
    }
    matches
}

pub fn decode_rfc2047_header(raw: &str) -> String {
    let matches = find_rfc2047_matches(raw);
    if matches.is_empty() {
        return raw.to_string();
    }

    let mut out = String::with_capacity(raw.len());
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i < matches.len() {
        let cur = &matches[i];
        if cur.start > cursor {
            let between = &raw[cursor..cur.start];
            if !(i > 0 && is_rfc_lws_only(between)) {
                out.push_str(between);
            }
        }

        let mut merged = cur.bytes.clone();
        let mut last_end = cur.end;
        let mut j = i + 1;
        while j < matches.len() {
            let gap = &raw[last_end..matches[j].start];
            if is_rfc_lws_or_empty(gap) && matches[j].charset == cur.charset {
                merged.extend_from_slice(&matches[j].bytes);
                last_end = matches[j].end;
                j += 1;
            } else {
                break;
            }
        }

        out.push_str(&decode_bytes_with_charset(&merged, &cur.charset));
        cursor = last_end;
        i = j;
    }

    if cursor < raw.len() {
        out.push_str(&raw[cursor..]);
    }
    out
}

fn percent_decode_to_bytes(input: &str) -> Vec<u8> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%'
            && i + 2 < chars.len()
            && chars[i + 1].is_ascii()
            && chars[i + 2].is_ascii()
            && let (Some(h), Some(l)) = (hex_val(chars[i + 1] as u8), hex_val(chars[i + 2] as u8))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        let mut buf = [0u8; 4];
        let encoded = chars[i].encode_utf8(&mut buf);
        out.extend_from_slice(encoded.as_bytes());
        i += 1;
    }
    out
}

pub fn sanitize_windows_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        let code = ch as u32;
        if code < 0x20 || code == 0x7f || "<>:\"/\\|?*".contains(ch) {
            cleaned.push('_');
        } else {
            cleaned.push(ch);
        }
    }

    let mut collapsed = String::with_capacity(cleaned.len());
    let mut dots = 0usize;
    for ch in cleaned.chars() {
        if ch == '.' {
            dots += 1;
        } else {
            if dots == 1 {
                collapsed.push('.');
            } else if dots >= 2 {
                collapsed.push('_');
            }
            dots = 0;
            collapsed.push(ch);
        }
    }
    if dots == 1 {
        collapsed.push('.');
    } else if dots >= 2 {
        collapsed.push('_');
    }

    let trimmed = trim_js(&collapsed).trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return "attachment".to_string();
    }
    let stem = match trimmed.find('.') {
        Some(idx) => &trimmed[..idx],
        None => trimmed,
    };
    let stem_upper = stem.to_uppercase();
    if RESERVED_WIN_NAMES.contains(&stem_upper.as_str()) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn parse_header_params(header_value: &str) -> HashMap<String, String> {
    let mut params = HashMap::new();
    let Some(first_semi) = header_value.find(';') else {
        return params;
    };
    let chars: Vec<char> = header_value[first_semi + 1..].chars().collect();
    let n = chars.len();
    let mut i = 0;
    while i < n {
        while i < n && (is_js_ws(chars[i]) || chars[i] == ';') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let key_start = i;
        while i < n && chars[i] != '=' && chars[i] != ';' {
            i += 1;
        }
        let key_raw: String = chars[key_start..i].iter().collect();
        let key = trim_js(&key_raw).to_lowercase();
        if i >= n || chars[i] != '=' {
            continue;
        }
        i += 1;
        while i < n && is_js_ws(chars[i]) {
            i += 1;
        }
        let mut val = String::new();
        if i < n && chars[i] == '"' {
            i += 1;
            while i < n && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < n {
                    i += 1;
                    val.push(chars[i]);
                } else {
                    val.push(chars[i]);
                }
                i += 1;
            }
            if i < n && chars[i] == '"' {
                i += 1;
            }
        } else {
            let val_start = i;
            while i < n && chars[i] != ';' {
                i += 1;
            }
            let raw_val: String = chars[val_start..i].iter().collect();
            val = trim_js(&raw_val).to_string();
        }
        if !key.is_empty() {
            params.entry(key).or_insert(val);
        }
    }
    params
}

fn extract_param_value(params: &HashMap<String, String>, base_name: &str) -> Option<String> {
    let ext_key = format!("{base_name}*");
    if let Some(raw) = params.get(&ext_key) {
        if let Some(q1) = raw.find('\'')
            && let Some(rel_q2) = raw[q1 + 1..].find('\'')
        {
            let q2 = q1 + 1 + rel_q2;
            let cs = if q1 == 0 { "utf-8" } else { &raw[..q1] };
            let encoded = &raw[q2 + 1..];
            return Some(decode_bytes_with_charset(
                &percent_decode_to_bytes(encoded),
                cs,
            ));
        }
        return Some(decode_rfc2047_header(raw));
    }

    let prefix = format!("{base_name}*");
    let mut sections: Vec<(usize, bool, &str)> = Vec::new();
    for (k, v) in params {
        if let Some(rest) = k.strip_prefix(&prefix) {
            let (digits, extended) = match rest.strip_suffix('*') {
                Some(d) => (d, true),
                None => (rest, false),
            };
            if !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && let Ok(idx) = digits.parse::<usize>()
            {
                sections.push((idx, extended, v.as_str()));
            }
        }
    }
    if !sections.is_empty() {
        sections.sort_by_key(|(idx, _, _)| *idx);
        let mut charset = "utf-8".to_string();
        let mut merged = Vec::new();
        for (pos, (_, extended, value)) in sections.into_iter().enumerate() {
            let mut text = value;
            if pos == 0
                && extended
                && let Some(q1) = text.find('\'')
                && let Some(rel_q2) = text[q1 + 1..].find('\'')
            {
                let q2 = q1 + 1 + rel_q2;
                if q1 > 0 {
                    charset = text[..q1].to_string();
                }
                text = &text[q2 + 1..];
            }
            if extended {
                merged.extend_from_slice(&percent_decode_to_bytes(text));
            } else {
                merged.extend_from_slice(text.as_bytes());
            }
        }
        return Some(decode_bytes_with_charset(&merged, &charset));
    }

    params.get(base_name).map(|p| decode_rfc2047_header(p))
}

pub fn decode_rfc2231_filename(header_value: &str) -> String {
    let params = parse_header_params(header_value);
    let raw = extract_param_value(&params, "filename")
        .or_else(|| extract_param_value(&params, "name"))
        .unwrap_or_default();
    sanitize_windows_filename(&raw)
}

fn mutf7_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some(u32::from(b - b'A')),
        b'a'..=b'z' => Some(u32::from(b - b'a' + 26)),
        b'0'..=b'9' => Some(u32::from(b - b'0' + 52)),
        b'+' => Some(62),
        b',' => Some(63),
        _ => None,
    }
}

fn decode_mutf7_chunk(chunk: &str) -> String {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut bytes: Vec<u8> = Vec::new();
    for ch in chunk.chars() {
        if !ch.is_ascii() {
            return format!("&{chunk}-");
        }
        let Some(val) = mutf7_val(ch as u8) else {
            return format!("&{chunk}-");
        };
        bits = (bits << 6) | val;
        bit_count += 6;
        if bit_count >= 8 {
            bit_count -= 8;
            bytes.push(((bits >> bit_count) & 0xff) as u8);
        }
    }
    if !bytes.len().is_multiple_of(2) {
        bytes.pop();
    }
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        units.push(u16::from_be_bytes(*pair));
    }
    String::from_utf16_lossy(&units)
}

pub fn decode_mutf7_folder(encoded: &str) -> String {
    let mut out = String::with_capacity(encoded.len());
    let mut i = 0usize;
    let bytes = encoded.as_bytes();
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let ch = encoded[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(rel_dash) = encoded[i + 1..].find('-') else {
            out.push_str(&encoded[i..]);
            break;
        };
        let dash = i + 1 + rel_dash;
        if dash == i + 1 {
            out.push('&');
            i = dash + 1;
            continue;
        }
        let chunk = &encoded[i + 1..dash];
        out.push_str(&decode_mutf7_chunk(chunk));
        i = dash + 1;
    }
    out
}

const MUTF7_ALPHA: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

fn encode_mutf7_chunk(utf16_units: &[u16], out: &mut String) {
    out.push('&');
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    for &unit in utf16_units {
        for b in unit.to_be_bytes() {
            bits = (bits << 8) | u32::from(b);
            bit_count += 8;
            while bit_count >= 6 {
                bit_count -= 6;
                let idx = ((bits >> bit_count) & 0x3f) as usize;
                out.push(MUTF7_ALPHA[idx] as char);
            }
        }
    }
    if bit_count > 0 {
        let idx = ((bits << (6 - bit_count)) & 0x3f) as usize;
        out.push(MUTF7_ALPHA[idx] as char);
    }
    out.push('-');
}

/// Encode a folder name to IMAP Modified UTF-7 (RFC 3501 Section 5.1.3).
pub fn encode_mutf7_folder(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut non_ascii: Vec<u16> = Vec::new();
    for ch in name.chars() {
        let code = ch as u32;
        if (0x20..=0x7e).contains(&code) {
            if !non_ascii.is_empty() {
                encode_mutf7_chunk(&non_ascii, &mut out);
                non_ascii.clear();
            }
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut buf = [0u16; 2];
            non_ascii.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    if !non_ascii.is_empty() {
        encode_mutf7_chunk(&non_ascii, &mut out);
    }
    out
}

/// Infer folder role from IMAP SPECIAL-USE attributes first, falling back to
/// English & Chinese display-name aliases common on QQ/163/Gmail/Outlook.
pub fn infer_folder_role(display_name: &str, special_use_attrs: &[&str]) -> FolderRole {
    for attr in special_use_attrs {
        match attr.to_ascii_lowercase().as_str() {
            "\\sent" => return FolderRole::Sent,
            "\\drafts" => return FolderRole::Drafts,
            "\\trash" => return FolderRole::Trash,
            "\\junk" => return FolderRole::Junk,
            "\\archive" => return FolderRole::Archive,
            _ => {}
        }
    }
    let leaf = display_name.rsplit(['/', '.']).next().unwrap_or(display_name);
    match leaf.to_ascii_lowercase().as_str() {
        "inbox" | "收件箱" => FolderRole::Inbox,
        "sent" | "sent messages" | "sent mail" | "已发送" | "已发邮件" => FolderRole::Sent,
        "drafts" | "draft" | "草稿箱" | "草稿" => FolderRole::Drafts,
        "trash" | "deleted" | "deleted messages" | "deleted items" | "已删除" | "废纸篓" => {
            FolderRole::Trash
        }
        "junk" | "spam" | "junk e-mail" | "垃圾邮件" => FolderRole::Junk,
        "archive" | "all mail" | "归档" | "所有邮件" => FolderRole::Archive,
        _ => FolderRole::Custom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_mutf7_folders_roundtrip() {
        assert_eq!(encode_mutf7_folder("INBOX"), "INBOX");
        assert_eq!(encode_mutf7_folder("已发送"), "&XfJT0ZAB-");
        assert_eq!(encode_mutf7_folder("草稿箱"), "&g0l6P3ux-");
        assert_eq!(encode_mutf7_folder("已删除"), "&XfJSIJZk-");

        for sample in ["INBOX", "已发送", "R&D/财务&法务", "项目_2026/重要-归档"] {
            let encoded = encode_mutf7_folder(sample);
            assert_eq!(decode_mutf7_folder(&encoded), sample);
        }
    }

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn prop_mutf7_roundtrips_arbitrary_unicode_and_is_printable_ascii(
            name in "[^\\x00-\\x1f\\x7f]{0,64}",
        ) {
            let encoded = encode_mutf7_folder(&name);
            prop_assert!(
                encoded.bytes().all(|b| (0x20..=0x7e).contains(&b)),
                "non-printable byte in MUTF-7 output: {encoded:?}"
            );
            prop_assert_eq!(decode_mutf7_folder(&encoded), name);
        }

        #[test]
        fn prop_mime_decoders_never_panic(
            raw in ".{0,160}",
            bytes in prop::collection::vec(any::<u8>(), 0..160),
            charset in prop_oneof![
                Just("utf-8"),
                Just("gb18030"),
                Just("gbk"),
                Just("big5"),
                Just("shift_jis"),
                Just("latin1"),
                Just("unknown-cs"),
            ],
        ) {
            let _ = decode_rfc2047_header(&raw);
            let _ = decode_rfc2231_filename(&raw);
            let _ = decode_mutf7_folder(&raw);
            let _ = decode_bytes_with_charset(&bytes, charset);
        }

        #[test]
        fn prop_sanitize_windows_filename_enforces_ntfs_safety(
            raw in prop_oneof![
                ".{0,120}",
                "(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(\\.[a-z]{1,4})?",
                "[.:/\\\\<>|?*\" ]{1,30}",
            ],
        ) {
            let cleaned = sanitize_windows_filename(&raw);
            let has_forbidden = cleaned.chars().any(|c| {
                matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20
            });
            prop_assert!(!has_forbidden, "forbidden char in {cleaned:?}");
            prop_assert!(!cleaned.ends_with('.'));
            prop_assert!(!cleaned.ends_with(' '));
            prop_assert_ne!(cleaned.as_str(), ".");
            prop_assert_ne!(cleaned.as_str(), "..");
            let stem = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
            prop_assert!(
                !RESERVED_WIN_NAMES.contains(&stem.as_str()),
                "reserved Windows device name leaked: {cleaned:?} from {raw:?}"
            );
        }
    }
}

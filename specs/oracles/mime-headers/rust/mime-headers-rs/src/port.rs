//! The Rust port of `src/mime_headers.ts`.
//! Clean-room RFC 2047, RFC 2231, GB18030, and IMAP Modified UTF-7 decoders
//! verified via `rust-anything` behavioral gating.

#![forbid(unsafe_code)]

use std::collections::HashMap;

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

fn decode_bytes_with_charset(bytes: &[u8], charset: &str) -> String {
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

/// Permissive Base64 decoder matching Node.js `Buffer.from(s, "base64")`.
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

        // Parse charset: [^?*\s]+ optionally followed by *[^?\s]*
        let mut idx = 0;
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
            idx = off + ch.len_utf8();
        }
        let _ = idx;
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

/// Port of `decodeRfc2047Header` (`src/mime_headers.ts:68`).
pub fn decode_rfc2047_header(raw: String) -> Result<String, String> {
    let matches = find_rfc2047_matches(&raw);
    if matches.is_empty() {
        return Ok(raw);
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
    Ok(out)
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

fn sanitize_windows_filename(name: &str) -> String {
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

    // Collapse runs of 2+ dots into a single '_'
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
        return decode_rfc2047_header(raw.clone()).ok();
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

    if let Some(plain) = params.get(base_name) {
        return decode_rfc2047_header(plain.clone()).ok();
    }
    None
}

/// Port of `decodeRfc2231Filename` (`src/mime_headers.ts:281`).
pub fn decode_rfc2231_filename(header_value: String) -> Result<String, String> {
    let params = parse_header_params(&header_value);
    let raw = extract_param_value(&params, "filename")
        .or_else(|| extract_param_value(&params, "name"))
        .unwrap_or_default();
    Ok(sanitize_windows_filename(&raw))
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

/// Port of `decodeMutf7Folder` (`src/mime_headers.ts:315`).
pub fn decode_mutf7_folder(encoded: String) -> Result<String, String> {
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_gb18030_and_split_utf8_rfc2047() {
        assert_eq!(
            decode_rfc2047_header("=?GB2312?B?PFNhdmVkIEJ5IEZveG1haWw+?= ".into()),
            Ok("<Saved By Foxmail> ".into())
        );
        assert_eq!(
            decode_rfc2047_header("=?UTF-8?Q?=E4=B8?= =?UTF-8?Q?=AD=E6=96=87?=".into()),
            Ok("中文".into())
        );
        assert_eq!(
            decode_rfc2047_header("Re:=?UTF-8?B?5Y+R56Wo5a6h5qC4?= 2026".into()),
            Ok("Re:发票审核 2026".into())
        );
    }

    #[test]
    fn decodes_rfc2231_and_sanitizes_windows_names() {
        assert_eq!(
            decode_rfc2231_filename(
                "attachment; filename*0*=UTF-8''%E5%90%88%E5%90%8C; filename*1*=%E6%B8%85%E5%8D%95.pdf"
                    .into()
            ),
            Ok("合同清单.pdf".into())
        );
        assert_eq!(
            decode_rfc2231_filename("attachment; filename=\"CON.txt\"".into()),
            Ok("_CON.txt".into())
        );
        assert_eq!(
            decode_rfc2231_filename("attachment; filename=\"../../etc/passwd\"".into()),
            Ok("passwd".into())
        );
    }

    #[test]
    fn decodes_chinese_mutf7_folders() {
        assert_eq!(
            decode_mutf7_folder("&XfJT0ZAB-".into()),
            Ok("已发送".into())
        );
        assert_eq!(
            decode_mutf7_folder("&g0l6P3ux-".into()),
            Ok("草稿箱".into())
        );
        assert_eq!(
            decode_mutf7_folder("INBOX/R&-D/&XfJT0ZAB-".into()),
            Ok("INBOX/R&D/已发送".into())
        );
    }
}

use crate::model::FolderRole;

const RESERVED_WIN_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$",
    "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "COM\u{00B9}", "COM\u{00B2}", "COM\u{00B3}",
    "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    "LPT\u{00B9}", "LPT\u{00B2}", "LPT\u{00B3}",
];

/// Returns `true` when `filename` matches a Windows reserved DOS/console device name
/// (case-insensitive, stripping everything from the first `.` onward and any trailing ASCII
/// spaces before that dot, e.g. `CON .txt`, `CONIN$`, `COM¹.pdf`).
pub fn is_reserved_windows_device_name(filename: &str) -> bool {
    let stem = match filename.find('.') {
        Some(idx) => &filename[..idx],
        None => filename,
    };
    let stem_upper = stem.trim_end_matches(' ').to_ascii_uppercase();
    RESERVED_WIN_NAMES.contains(&stem_upper.as_str())
}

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
    if (norm.is_empty() || norm == "utf-8")
        && let Ok(s) = std::str::from_utf8(bytes)
    {
        return s.strip_prefix('\u{FEFF}').unwrap_or(s).to_string();
    }
    if norm != "utf-8"
        && let Some(enc) = encoding_rs::Encoding::for_label(norm.as_bytes())
    {
        let (cow, _, _) = enc.decode(bytes);
        return cow.into_owned();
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
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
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

/// Returns `true` for Unicode bidirectional directional-formatting control characters
/// (`ALM`, `LRM`, `RLM`, `LRE`..`RLO`, `LRI`..`PDI`). Intentionally excludes `ZWNJ` (`U+200C`),
/// `ZWJ` (`U+200D`), and emoji variation selectors so legitimate Persian/Arabic half-spaces
/// and compound emoji filenames remain intact.
pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

pub fn sanitize_windows_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if is_bidi_control(ch) {
            continue;
        }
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

    // Cap length so `<Downloads>/<file>:Zone.Identifier` stays safely under Win32 MAX_PATH
    // and `DraftStaging/<draft>/<att>_<file>` stays under NTFS 255-char component limits.
    const MAX_SAFE_FILENAME_CHARS: usize = 160;
    let bounded_owned: String;
    let bounded = if trimmed.chars().count() > MAX_SAFE_FILENAME_CHARS {
        let (stem_raw, ext_raw) = match trimmed.rfind('.') {
            Some(idx) if idx > 0 => (&trimmed[..idx], &trimmed[idx..]),
            _ => (trimmed, ""),
        };
        let ext_chars = ext_raw.chars().count();
        let ext_kept = if ext_chars <= 24 { ext_raw } else { "" };
        let stem_budget = MAX_SAFE_FILENAME_CHARS.saturating_sub(ext_kept.chars().count());
        let mut stem_part: String = stem_raw.chars().take(stem_budget).collect();
        stem_part = stem_part.trim_end_matches(['.', ' ']).to_string();
        if stem_part.is_empty() {
            stem_part.push_str("attachment");
        }
        bounded_owned = format!("{stem_part}{ext_kept}");
        bounded_owned.as_str()
    } else {
        trimmed
    };

    if is_reserved_windows_device_name(bounded) {
        format!("_{bounded}")
    } else {
        bounded.to_string()
    }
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

/// Detailed result of inferring an IMAP folder's role from SPECIAL-USE attributes and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InferredFolderRole {
    pub role: FolderRole,
    /// True when the role came directly from an RFC 6154 SPECIAL-USE attribute.
    pub from_special_use: bool,
    /// True when the folder represents an `\All` / "All Mail" container (e.g. `[Gmail]/All Mail`).
    pub is_all_mail: bool,
}

/// Infer folder role from IMAP SPECIAL-USE attributes first, falling back to
/// English & Chinese display-name aliases common on QQ/163/Gmail/Outlook.
///
/// When `allow_all_as_archive` is `true` (i.e. the server does not advertise any `\Archive`
/// folder), `\All` / "All Mail" maps to `FolderRole::Archive` with `is_all_mail = true`.
/// When `allow_all_as_archive` is `false`, `\All` stays `FolderRole::Custom`.
pub fn infer_folder_role_detailed(
    display_name: &str,
    special_use_attrs: &[&str],
    allow_all_as_archive: bool,
) -> InferredFolderRole {
    let mut saw_all_attr = false;
    for attr in special_use_attrs {
        match attr.to_ascii_lowercase().as_str() {
            "\\sent" => {
                return InferredFolderRole {
                    role: FolderRole::Sent,
                    from_special_use: true,
                    is_all_mail: false,
                };
            }
            "\\drafts" => {
                return InferredFolderRole {
                    role: FolderRole::Drafts,
                    from_special_use: true,
                    is_all_mail: false,
                };
            }
            "\\trash" => {
                return InferredFolderRole {
                    role: FolderRole::Trash,
                    from_special_use: true,
                    is_all_mail: false,
                };
            }
            "\\junk" | "\\spam" => {
                return InferredFolderRole {
                    role: FolderRole::Junk,
                    from_special_use: true,
                    is_all_mail: false,
                };
            }
            "\\archive" => {
                return InferredFolderRole {
                    role: FolderRole::Archive,
                    from_special_use: true,
                    is_all_mail: false,
                };
            }
            "\\all" => {
                saw_all_attr = true;
            }
            _ => {}
        }
    }
    if saw_all_attr {
        return InferredFolderRole {
            role: if allow_all_as_archive {
                FolderRole::Archive
            } else {
                FolderRole::Custom
            },
            from_special_use: allow_all_as_archive,
            is_all_mail: true,
        };
    }

    let leaf = display_name
        .rsplit(['/', '.', '\\'])
        .next()
        .unwrap_or(display_name)
        .trim();
    match leaf.to_ascii_lowercase().as_str() {
        "inbox" | "收件箱" => InferredFolderRole {
            role: FolderRole::Inbox,
            from_special_use: false,
            is_all_mail: false,
        },
        "sent" | "sent items" | "sent messages" | "sent mail" | "sentbox" | "已发送"
        | "已发邮件" => InferredFolderRole {
            role: FolderRole::Sent,
            from_special_use: false,
            is_all_mail: false,
        },
        "drafts" | "draft" | "draft messages" | "草稿箱" | "草稿" => InferredFolderRole {
            role: FolderRole::Drafts,
            from_special_use: false,
            is_all_mail: false,
        },
        "trash" | "deleted" | "deleted messages" | "deleted items" | "bin" | "rubbish"
        | "wastebasket" | "已删除" | "已删除邮件" | "废纸篓" | "回收站" => {
            InferredFolderRole {
                role: FolderRole::Trash,
                from_special_use: false,
                is_all_mail: false,
            }
        }
        "junk" | "junk email" | "junk e-mail" | "junk mail" | "spam" | "bulk" | "bulk mail"
        | "unsolicited" | "垃圾邮件" | "垃圾箱" => InferredFolderRole {
            role: FolderRole::Junk,
            from_special_use: false,
            is_all_mail: false,
        },
        "archive" | "archives" | "archived" | "归档" | "归档邮件" => InferredFolderRole {
            role: FolderRole::Archive,
            from_special_use: false,
            is_all_mail: false,
        },
        "all mail" | "所有邮件" | "全部邮件" => InferredFolderRole {
            role: if allow_all_as_archive {
                FolderRole::Archive
            } else {
                FolderRole::Custom
            },
            from_special_use: false,
            is_all_mail: true,
        },
        _ => InferredFolderRole {
            role: FolderRole::Custom,
            from_special_use: false,
            is_all_mail: false,
        },
    }
}

/// Infer folder role from IMAP SPECIAL-USE attributes first, falling back to
/// English & Chinese display-name aliases common on QQ/163/Gmail/Outlook.
pub fn infer_folder_role(display_name: &str, special_use_attrs: &[&str]) -> FolderRole {
    infer_folder_role_detailed(display_name, special_use_attrs, true).role
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infer_folder_role_handles_all_vs_archive_and_gmail() {
        // Without explicit \Archive on server, \All maps to Archive with is_all_mail=true
        let gmail_all = infer_folder_role_detailed("[Gmail]/All Mail", &["\\All"], true);
        assert_eq!(gmail_all.role, FolderRole::Archive);
        assert!(gmail_all.from_special_use);
        assert!(gmail_all.is_all_mail);

        // Localized Gmail \All (e.g. non-English name) also maps to Archive when no \Archive exists
        let gmail_it = infer_folder_role_detailed("[Gmail]/Tutti i messaggi", &["\\All"], true);
        assert_eq!(gmail_it.role, FolderRole::Archive);
        assert!(gmail_it.from_special_use);
        assert!(gmail_it.is_all_mail);

        // When server HAS an explicit \Archive folder, \All stays Custom (never collides with Archive)
        let all_with_archive = infer_folder_role_detailed("[Gmail]/All Mail", &["\\All"], false);
        assert_eq!(all_with_archive.role, FolderRole::Custom);
        assert!(!all_with_archive.from_special_use);
        assert!(all_with_archive.is_all_mail);

        let explicit_archive = infer_folder_role_detailed("Archive", &["\\Archive"], false);
        assert_eq!(explicit_archive.role, FolderRole::Archive);
        assert!(explicit_archive.from_special_use);
        assert!(!explicit_archive.is_all_mail);
    }

    #[test]
    fn a4_expanded_folder_names_spam_attr_and_special_use_priority() {
        // SPECIAL-USE \Spam maps to Junk with from_special_use=true.
        let spam_attr = infer_folder_role_detailed("UnrelatedName", &["\\Spam"], true);
        assert_eq!(spam_attr.role, FolderRole::Junk);
        assert!(spam_attr.from_special_use);

        // SPECIAL-USE strictly overrides misleading display names.
        let override_sent = infer_folder_role_detailed("Trash", &["\\Sent"], true);
        assert_eq!(override_sent.role, FolderRole::Sent);
        assert!(override_sent.from_special_use);

        // Common English & Chinese display-name aliases (including nested paths).
        assert_eq!(infer_folder_role("Sent Items", &[]), FolderRole::Sent);
        assert_eq!(infer_folder_role("INBOX.Sent Items", &[]), FolderRole::Sent);
        assert_eq!(infer_folder_role("Junk Email", &[]), FolderRole::Junk);
        assert_eq!(infer_folder_role("Bulk Mail", &[]), FolderRole::Junk);
        assert_eq!(infer_folder_role("垃圾箱", &[]), FolderRole::Junk);
        assert_eq!(infer_folder_role("Deleted Items", &[]), FolderRole::Trash);
        assert_eq!(infer_folder_role("Bin", &[]), FolderRole::Trash);
        assert_eq!(infer_folder_role("Rubbish", &[]), FolderRole::Trash);
        assert_eq!(infer_folder_role("回收站", &[]), FolderRole::Trash);
        assert_eq!(infer_folder_role("Archives", &[]), FolderRole::Archive);
    }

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
            prop_assert!(
                !is_reserved_windows_device_name(&cleaned),
                "reserved Windows device name leaked: {cleaned:?} from {raw:?}"
            );
        }
    }

    #[test]
    fn sanitize_windows_filename_caps_long_names_preserving_extension() {
        let long_exe = format!("{}.exe", "A".repeat(240));
        let cleaned = sanitize_windows_filename(&long_exe);
        assert!(cleaned.chars().count() <= 160);
        assert!(cleaned.ends_with(".exe"));

        let long_cjk = format!("{}发票明细.pdf", "中".repeat(200));
        let cleaned_cjk = sanitize_windows_filename(&long_cjk);
        assert!(cleaned_cjk.chars().count() <= 160);
        assert!(cleaned_cjk.ends_with(".pdf"));
    }

    #[test]
    fn decode_bytes_falls_back_to_gb18030_when_utf8_fails_and_preserves_q_utf8() {
        let (gb_bytes, _, _) = encoding_rs::GB18030.encode("发票通知2026");
        assert_eq!(decode_bytes_with_charset(&gb_bytes, "utf-8"), "发票通知2026");
        assert_eq!(decode_bytes_with_charset("\u{FEFF}你好".as_bytes(), "utf-8"), "你好");
        let q_bytes = decode_q_payload("hello_=E4=B8=AD_中");
        assert_eq!(std::str::from_utf8(&q_bytes).unwrap(), "hello 中 中");
    }

    #[test]
    fn sanitize_windows_filename_prefixes_extended_reserved_device_names() {
        for raw in [
            "CON .txt",
            "NUL  .pdf",
            "CONIN$",
            "conin$.txt",
            "CONOUT$ .log",
            "COM¹.txt",
            "com².pdf",
            "LPT³ .csv",
            "COM0.txt",
            "LPT0.bin",
            "CLOCK$.txt",
        ] {
            let cleaned = sanitize_windows_filename(raw);
            assert!(
                cleaned.starts_with('_'),
                "reserved Windows device name `{raw}` must be prefixed, got `{cleaned}`"
            );
        }
        assert_eq!(sanitize_windows_filename("console.txt"), "console.txt");
        assert_eq!(sanitize_windows_filename("COM10.txt"), "COM10.txt");
    }

    #[test]
    fn sanitize_windows_filename_strips_bidi_controls_but_preserves_emoji_and_persian_arabic() {
        let with_rlo = "invoice\u{202E}fdp.txt";
        assert_eq!(sanitize_windows_filename(with_rlo), "invoicefdp.txt");

        let all_bidi = "a\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}b.pdf";
        assert_eq!(sanitize_windows_filename(all_bidi), "ab.pdf");

        // Compound ZWJ emoji (U+200D + U+FE0F) must remain intact.
        let emoji_name = "team_\u{1F469}\u{200D}\u{1F4BB}_\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}.png";
        assert_eq!(sanitize_windows_filename(emoji_name), emoji_name);

        // Persian half-space (ZWNJ U+200C) and Arabic filenames must remain intact.
        let persian = "گزارش_می\u{200C}خواهم.pdf";
        assert_eq!(sanitize_windows_filename(persian), persian);
        let arabic = "فاتورة_المشروع.pdf";
        assert_eq!(sanitize_windows_filename(arabic), arabic);
    }
}

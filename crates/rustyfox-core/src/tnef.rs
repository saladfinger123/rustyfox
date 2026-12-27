//! Read-only, bounded MS-OXTNEF (`winmail.dat`) attachment extractor.
//!
//! Parses Transport Neutral Encapsulation Format (TNEF) streams on demand to
//! expose attached files without altering `.eml` storage or duplicating bytes
//! on disk. Embedded messages, OLE objects, and RTF bodies are not expanded
//! (recursion depth = 0) and are surfaced as non-expandable notes.

use serde::{Deserialize, Serialize};

use crate::mime::{decode_bytes_with_charset, sanitize_windows_filename};

/// Little-endian TNEF stream signature (`0x223E9F78`).
pub const TNEF_SIGNATURE: u32 = 0x223E_9F78;

/// Hard security bounds (validated before any allocation).
pub const MAX_TNEF_INPUT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_TNEF_FILES: usize = 256;
pub const MAX_TNEF_ATTRIBUTES: usize = 8_192;
pub const MAX_TNEF_FILENAME_BYTES: usize = 1_024;
pub const MAX_MAPI_PROPS: usize = 4_096;

const LVL_MESSAGE: u8 = 0x01;
const LVL_ATTACHMENT: u8 = 0x02;

// TNEF Attribute IDs (full 32-bit `id | (type << 16)` in MS-OXTNEF).
const ATT_OEM_CODEPAGE: u32 = 0x0006_0007;
const ATT_MAPI_PROPS: u32 = 0x0006_9003;
const ATT_ATTACH_RENDDATA: u32 = 0x0006_9002;
const ATT_ATTACH_TITLE: u32 = 0x0001_8010;
const ATT_ATTACH_DATA: u32 = 0x0006_800F;
const ATT_ATTACH_METAFILE: u32 = 0x0006_8011;
const ATT_ATTACHMENT: u32 = 0x0006_9005;

// MAPI property tags used inside `attAttachment` / `attMAPIProps`.
const PR_DISPLAY_NAME: u16 = 0x3001;
const PR_ATTACH_DATA_BIN: u16 = 0x3701;
const PR_ATTACH_FILENAME: u16 = 0x3704;
const PR_ATTACH_METHOD: u16 = 0x3705;
const PR_ATTACH_LONG_FILENAME: u16 = 0x3707;
const PR_ATTACH_MIME_TAG: u16 = 0x370E;
const PR_RTF_COMPRESSED: u16 = 0x1009;

// PR_ATTACH_METHOD values (MS-OXCMSG).
const ATTACH_EMBEDDED_MSG: u32 = 5;
const ATTACH_OLE: u32 = 6;

// MAPI property types.
const PT_I2: u16 = 0x0002;
const PT_LONG: u16 = 0x0003;
const PT_R4: u16 = 0x0004;
const PT_DOUBLE: u16 = 0x0005;
const PT_CURRENCY: u16 = 0x0006;
const PT_APPTIME: u16 = 0x0007;
const PT_ERROR: u16 = 0x000A;
const PT_BOOLEAN: u16 = 0x000B;
const PT_OBJECT: u16 = 0x000D;
const PT_I8: u16 = 0x0014;
const PT_STRING8: u16 = 0x001E;
const PT_UNICODE: u16 = 0x001F;
const PT_SYSTIME: u16 = 0x0040;
const PT_CLSID: u16 = 0x0048;
const PT_BINARY: u16 = 0x0102;
const MV_FLAG: u16 = 0x1000;

/// Metadata for a single file extracted from a TNEF container (safe for IPC).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TnefAttachmentInfo {
    pub index: usize,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: u64,
}

/// Extracted inner attachment including payload bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TnefExtractedFile {
    pub info: TnefAttachmentInfo,
    pub bytes: Vec<u8>,
}

/// Summary returned to UI when expanding a `winmail.dat` container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TnefListing {
    pub files: Vec<TnefAttachmentInfo>,
    pub unexpandable_items: Vec<String>,
    pub partial_warning: bool,
}

/// Full extraction result including payload bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TnefParseResult {
    pub files: Vec<TnefExtractedFile>,
    pub unexpandable_items: Vec<String>,
    pub partial_warning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TnefError {
    InputTooLarge { size: usize, limit: usize },
    InvalidSignature,
}

impl std::fmt::Display for TnefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InputTooLarge { size, limit } => {
                write!(f, "TNEF attachment too large ({size} bytes; limit {limit} bytes)")
            }
            Self::InvalidSignature => write!(f, "Invalid TNEF signature (not a winmail.dat stream)"),
        }
    }
}

impl std::error::Error for TnefError {}

/// Returns true when the top-level MIME type or filename identifies a TNEF container.
pub fn is_tnef_attachment(filename: &str, content_type: &str) -> bool {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if ct == "application/ms-tnef" || ct == "application/vnd.ms-tnef" {
        return true;
    }
    let clean = filename.trim();
    clean.eq_ignore_ascii_case("winmail.dat")
}

/// Returns true if `bytes` begins with the 4-byte MS-OXTNEF signature (`0x223E9F78` LE).
pub fn has_tnef_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 6 && read_u32_le(bytes, 0) == Some(TNEF_SIGNATURE)
}

/// Parse a TNEF stream and return only metadata (without keeping inner file payloads).
pub fn list_tnef_attachments(bytes: &[u8]) -> Result<TnefListing, TnefError> {
    let parsed = parse_tnef_bytes(bytes)?;
    Ok(TnefListing {
        files: parsed.files.into_iter().map(|f| f.info).collect(),
        unexpandable_items: parsed.unexpandable_items,
        partial_warning: parsed.partial_warning,
    })
}

/// Parse a TNEF stream and extract a single inner attachment by 0-based `index`.
pub fn extract_tnef_file_by_index(
    bytes: &[u8],
    index: usize,
) -> Result<Option<TnefExtractedFile>, TnefError> {
    let parsed = parse_tnef_bytes(bytes)?;
    Ok(parsed.files.into_iter().nth(index))
}

#[derive(Default)]
struct PendingAttachment {
    short_title: Option<String>,
    long_filename: Option<String>,
    mapi_filename: Option<String>,
    display_name: Option<String>,
    mime_tag: Option<String>,
    data: Option<Vec<u8>>,
    attach_method: Option<u32>,
    has_metafile: bool,
}

/// Parse an MS-OXTNEF byte stream into verified file attachments and non-expandable notes.
///
/// Enforces all security caps before allocating:
/// - Input <= 64 MiB
/// - At most 256 extracted files
/// - Total extracted file bytes <= input length
/// - At most 8,192 TLV attributes
/// - Zero recursion into nested containers
pub fn parse_tnef_bytes(bytes: &[u8]) -> Result<TnefParseResult, TnefError> {
    if bytes.len() > MAX_TNEF_INPUT_BYTES {
        return Err(TnefError::InputTooLarge {
            size: bytes.len(),
            limit: MAX_TNEF_INPUT_BYTES,
        });
    }
    if !has_tnef_signature(bytes) {
        return Err(TnefError::InvalidSignature);
    }

    let mut pos: usize = 6; // 4-byte signature + 2-byte legacy key
    let mut codepage: u32 = 65001; // default UTF-8 fallback if no attOemCodepage
    let mut partial_warning = false;
    let mut attr_count: usize = 0;

    let mut files: Vec<TnefExtractedFile> = Vec::new();
    let mut unexpandable_items: Vec<String> = Vec::new();
    let mut total_extracted_bytes: usize = 0;
    let mut used_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut current: Option<PendingAttachment> = None;
    let mut saw_rtf_body = false;

    let flush_current = |cur_opt: &mut Option<PendingAttachment>,
                             files: &mut Vec<TnefExtractedFile>,
                             unexpandable: &mut Vec<String>,
                             total_bytes: &mut usize,
                             used: &mut std::collections::HashSet<String>,
                             partial: &mut bool| {
        let Some(att) = cur_opt.take() else {
            return;
        };
        let raw_name = att
            .long_filename
            .or(att.mapi_filename)
            .or(att.short_title)
            .or(att.display_name)
            .unwrap_or_default();
        let label = if raw_name.trim().is_empty() {
            format!("attachment_{}", files.len() + unexpandable.len() + 1)
        } else {
            sanitize_windows_filename(&raw_name)
        };

        if matches!(att.attach_method, Some(ATTACH_EMBEDDED_MSG)) {
            push_unique_note(unexpandable, format!("{label} (embedded message)"));
            return;
        }
        if matches!(att.attach_method, Some(ATTACH_OLE)) {
            push_unique_note(unexpandable, format!("{label} (OLE object)"));
            return;
        }

        let Some(data) = att.data else {
            if att.has_metafile {
                push_unique_note(unexpandable, format!("{label} (OLE object)"));
            }
            return;
        };

        if files.len() >= MAX_TNEF_FILES {
            *partial = true;
            return;
        }
        let Some(next_total) = total_bytes.checked_add(data.len()) else {
            *partial = true;
            return;
        };
        if next_total > bytes.len() {
            *partial = true;
            return;
        }
        *total_bytes = next_total;

        let filename = deduplicate_filename(&label, used);
        let content_type = att
            .mime_tag
            .filter(|s| !s.trim().is_empty() && s.len() <= 128)
            .unwrap_or_else(|| infer_content_type_from_filename(&filename).to_string());
        let index = files.len();
        let size_bytes = data.len() as u64;
        files.push(TnefExtractedFile {
            info: TnefAttachmentInfo {
                index,
                filename,
                content_type,
                size_bytes,
            },
            bytes: data,
        });
    };

    while pos < bytes.len() {
        if attr_count >= MAX_TNEF_ATTRIBUTES {
            partial_warning = true;
            break;
        }
        attr_count += 1;

        // Minimum TLV header: 1 (level) + 4 (attr_id) + 4 (length) + 2 (checksum) = 11 bytes.
        let Some(header_end) = pos.checked_add(9) else {
            partial_warning = true;
            break;
        };
        if header_end > bytes.len() {
            partial_warning = true;
            break;
        }

        let level = bytes[pos];
        let Some(attr_id) = read_u32_le(bytes, pos + 1) else {
            partial_warning = true;
            break;
        };
        let Some(len_u32) = read_u32_le(bytes, pos + 5) else {
            partial_warning = true;
            break;
        };
        let data_len = len_u32 as usize;

        let Some(data_end) = header_end.checked_add(data_len) else {
            partial_warning = true;
            break;
        };
        let Some(next_pos) = data_end.checked_add(2) else {
            partial_warning = true;
            break;
        };
        if next_pos > bytes.len() {
            partial_warning = true;
            break;
        }

        let data = &bytes[header_end..data_end];
        let Some(expected_cksum) = read_u16_le(bytes, data_end) else {
            partial_warning = true;
            break;
        };
        if compute_tnef_checksum(data) != expected_cksum {
            // Checksum mismatch: stop immediately without committing the corrupted/in-progress attachment.
            current = None;
            partial_warning = true;
            break;
        }
        pos = next_pos;

        match level {
            LVL_MESSAGE => {
                // Flush any open attachment if a message-level attribute appears later.
                flush_current(
                    &mut current,
                    &mut files,
                    &mut unexpandable_items,
                    &mut total_extracted_bytes,
                    &mut used_names,
                    &mut partial_warning,
                );
                match attr_id {
                    ATT_OEM_CODEPAGE => {
                        if let Some(cp) = read_u32_le(data, 0) {
                            codepage = cp;
                        }
                    }
                    ATT_MAPI_PROPS if message_mapi_has_rtf(data) => {
                        saw_rtf_body = true;
                    }
                    _ => {}
                }
            }
            LVL_ATTACHMENT => {
                if attr_id == ATT_ATTACH_RENDDATA {
                    flush_current(
                        &mut current,
                        &mut files,
                        &mut unexpandable_items,
                        &mut total_extracted_bytes,
                        &mut used_names,
                        &mut partial_warning,
                    );
                    current = Some(PendingAttachment::default());
                    continue;
                }
                let att = current.get_or_insert_with(PendingAttachment::default);
                match attr_id {
                    ATT_ATTACH_TITLE => {
                        if let Some(name) = decode_tnef_string(data, codepage) {
                            att.short_title = Some(name);
                        }
                    }
                    ATT_ATTACH_DATA => {
                        // Bounded by `bytes.len()` and checked again at flush against cumulative budget.
                        if total_extracted_bytes.saturating_add(data.len()) <= bytes.len() {
                            att.data = Some(data.to_vec());
                        } else {
                            partial_warning = true;
                        }
                    }
                    ATT_ATTACH_METAFILE => {
                        att.has_metafile = true;
                    }
                    ATT_ATTACHMENT => {
                        parse_attachment_mapi_props(
                            data,
                            codepage,
                            bytes.len().saturating_sub(total_extracted_bytes),
                            att,
                        );
                    }
                    _ => {}
                }
            }
            _ => {
                // Unknown level indicates corrupted or unsupported stream framing.
                current = None;
                partial_warning = true;
                break;
            }
        }
    }

    flush_current(
        &mut current,
        &mut files,
        &mut unexpandable_items,
        &mut total_extracted_bytes,
        &mut used_names,
        &mut partial_warning,
    );

    if saw_rtf_body && files.is_empty() && unexpandable_items.is_empty() {
        push_unique_note(&mut unexpandable_items, "RTF rich-text body".to_string());
    }

    Ok(TnefParseResult {
        files,
        unexpandable_items,
        partial_warning,
    })
}

fn push_unique_note(notes: &mut Vec<String>, note: String) {
    if notes.len() < 64 && !notes.contains(&note) {
        notes.push(note);
    }
}

fn deduplicate_filename(
    clean_name: &str,
    used: &mut std::collections::HashSet<String>,
) -> String {
    let key = clean_name.to_ascii_lowercase();
    if used.insert(key) {
        return clean_name.to_string();
    }
    let (stem, ext) = match clean_name.rfind('.') {
        Some(idx) if idx > 0 => (&clean_name[..idx], &clean_name[idx..]),
        _ => (clean_name, ""),
    };
    for idx in 1..=MAX_TNEF_FILES + 4 {
        let candidate = format!("{stem} ({idx}){ext}");
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    clean_name.to_string()
}

fn compute_tnef_checksum(data: &[u8]) -> u16 {
    let mut sum: u16 = 0;
    for &b in data {
        sum = sum.wrapping_add(u16::from(b));
    }
    sum
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn pad4(len: usize) -> Option<usize> {
    let rem = len % 4;
    if rem == 0 {
        Some(len)
    } else {
        len.checked_add(4 - rem)
    }
}

fn codepage_to_charset(cp: u32) -> &'static str {
    match cp {
        936 | 54936 => "gb18030",
        950 => "big5",
        932 => "shift_jis",
        949 => "euc-kr",
        1252 => "windows-1252",
        1250 => "windows-1250",
        1251 => "windows-1251",
        65001 => "utf-8",
        _ => "gb18030",
    }
}

fn decode_tnef_string(raw: &[u8], codepage: u32) -> Option<String> {
    let trimmed = raw
        .split(|&b| b == 0)
        .next()
        .unwrap_or(raw);
    if trimmed.is_empty() {
        return None;
    }
    let bounded = &trimmed[..trimmed.len().min(MAX_TNEF_FILENAME_BYTES)];
    let decoded = match std::str::from_utf8(bounded) {
        Ok(s) => s.to_string(),
        Err(_) => decode_bytes_with_charset(bounded, codepage_to_charset(codepage)),
    };
    let s = decoded.trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn decode_utf16le_string(raw: &[u8]) -> Option<String> {
    let capped = &raw[..raw.len().min(MAX_TNEF_FILENAME_BYTES * 2)];
    let mut units: Vec<u16> = Vec::with_capacity(capped.len() / 2);
    for chunk in capped.as_chunks::<2>().0 {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    if units.is_empty() {
        return None;
    }
    let s = String::from_utf16_lossy(&units).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn skip_named_prop_id(data: &[u8], pos: &mut usize) -> bool {
    // 16-byte GUID + 4-byte kind
    let Some(kind_pos) = pos.checked_add(16) else {
        return false;
    };
    let Some(kind) = read_u32_le(data, kind_pos) else {
        return false;
    };
    let Some(after_kind) = kind_pos.checked_add(4) else {
        return false;
    };
    *pos = after_kind;
    match kind {
        0 => {
            let Some(next) = pos.checked_add(4) else {
                return false;
            };
            if next > data.len() {
                return false;
            }
            *pos = next;
            true
        }
        1 => {
            let Some(str_len) = read_u32_le(data, *pos).map(|n| n as usize) else {
                return false;
            };
            let Some(after_len) = pos.checked_add(4) else {
                return false;
            };
            let Some(padded) = pad4(str_len) else {
                return false;
            };
            let Some(next) = after_len.checked_add(padded) else {
                return false;
            };
            if next > data.len() {
                return false;
            }
            *pos = next;
            true
        }
        _ => false,
    }
}

fn read_counted_var_values<'a>(data: &'a [u8], pos: &mut usize) -> Option<Vec<&'a [u8]>> {
    let count = read_u32_le(data, *pos)? as usize;
    *pos = pos.checked_add(4)?;
    if count == 0 || count > 256 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u32_le(data, *pos)? as usize;
        *pos = pos.checked_add(4)?;
        let end = pos.checked_add(len)?;
        if end > data.len() {
            return None;
        }
        out.push(&data[*pos..end]);
        let padded = pad4(len)?;
        let next = pos.checked_add(padded)?;
        if next > data.len() {
            return None;
        }
        *pos = next;
    }
    Some(out)
}

fn skip_fixed_or_mv(data: &[u8], pos: &mut usize, prop_type: u16) -> bool {
    let is_mv = (prop_type & MV_FLAG) != 0;
    let base = prop_type & !MV_FLAG;
    let elem_size: usize = match base {
        PT_I2 | PT_LONG | PT_R4 | PT_ERROR | PT_BOOLEAN => 4,
        PT_DOUBLE | PT_CURRENCY | PT_APPTIME | PT_I8 | PT_SYSTIME => 8,
        PT_CLSID => 16,
        PT_STRING8 | PT_UNICODE | PT_BINARY | PT_OBJECT => {
            return read_counted_var_values(data, pos).is_some();
        }
        _ => return false,
    };
    let count: usize = if is_mv {
        let Some(c) = read_u32_le(data, *pos).map(|n| n as usize) else {
            return false;
        };
        let Some(after) = pos.checked_add(4) else {
            return false;
        };
        *pos = after;
        if c > 1024 {
            return false;
        }
        c
    } else {
        1
    };
    let Some(total) = elem_size.checked_mul(count) else {
        return false;
    };
    let Some(next) = pos.checked_add(total) else {
        return false;
    };
    if next > data.len() {
        return false;
    }
    *pos = next;
    true
}

fn message_mapi_has_rtf(data: &[u8]) -> bool {
    let Some(count) = read_u32_le(data, 0).map(|n| n as usize) else {
        return false;
    };
    if count > MAX_MAPI_PROPS {
        return false;
    }
    let mut pos = 4usize;
    for _ in 0..count {
        let Some(prop_type) = read_u16_le(data, pos) else {
            break;
        };
        let Some(prop_id) = read_u16_le(data, pos + 2) else {
            break;
        };
        let Some(after_tag) = pos.checked_add(4) else {
            break;
        };
        pos = after_tag;
        if prop_id >= 0x8000 && !skip_named_prop_id(data, &mut pos) {
            break;
        }
        if prop_id == PR_RTF_COMPRESSED {
            return true;
        }
        if !skip_fixed_or_mv(data, &mut pos, prop_type) {
            break;
        }
    }
    false
}

fn parse_attachment_mapi_props(
    data: &[u8],
    codepage: u32,
    remaining_byte_budget: usize,
    att: &mut PendingAttachment,
) {
    let Some(count) = read_u32_le(data, 0).map(|n| n as usize) else {
        return;
    };
    if count > MAX_MAPI_PROPS {
        return;
    }
    let mut pos = 4usize;
    for _ in 0..count {
        let Some(prop_type) = read_u16_le(data, pos) else {
            break;
        };
        let Some(prop_id) = read_u16_le(data, pos + 2) else {
            break;
        };
        let Some(after_tag) = pos.checked_add(4) else {
            break;
        };
        pos = after_tag;
        if prop_id >= 0x8000 && !skip_named_prop_id(data, &mut pos) {
            break;
        }

        match (prop_id, prop_type) {
            (PR_ATTACH_METHOD, PT_LONG) => {
                let Some(val) = read_u32_le(data, pos) else {
                    break;
                };
                let Some(next) = pos.checked_add(4) else {
                    break;
                };
                pos = next;
                att.attach_method = Some(val);
            }
            (PR_ATTACH_LONG_FILENAME, PT_UNICODE) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_utf16le_string(first)
                {
                    att.long_filename = Some(s);
                }
            }
            (PR_ATTACH_LONG_FILENAME, PT_STRING8) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_tnef_string(first, codepage)
                {
                    att.long_filename = Some(s);
                }
            }
            (PR_ATTACH_FILENAME, PT_UNICODE) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_utf16le_string(first)
                {
                    att.mapi_filename = Some(s);
                }
            }
            (PR_ATTACH_FILENAME, PT_STRING8) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_tnef_string(first, codepage)
                {
                    att.mapi_filename = Some(s);
                }
            }
            (PR_DISPLAY_NAME, PT_UNICODE) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_utf16le_string(first)
                {
                    att.display_name = Some(s);
                }
            }
            (PR_DISPLAY_NAME, PT_STRING8) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_tnef_string(first, codepage)
                {
                    att.display_name = Some(s);
                }
            }
            (PR_ATTACH_MIME_TAG, PT_UNICODE) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_utf16le_string(first)
                {
                    att.mime_tag = Some(s);
                }
            }
            (PR_ATTACH_MIME_TAG, PT_STRING8) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if let Some(first) = vals.first()
                    && let Some(s) = decode_tnef_string(first, codepage)
                {
                    att.mime_tag = Some(s);
                }
            }
            (PR_ATTACH_DATA_BIN, PT_BINARY) => {
                let Some(vals) = read_counted_var_values(data, &mut pos) else {
                    break;
                };
                if att.data.is_none()
                    && let Some(first) = vals.first()
                    && first.len() <= remaining_byte_budget
                {
                    att.data = Some(first.to_vec());
                }
            }
            (PR_ATTACH_DATA_BIN, PT_OBJECT) => {
                // Embedded message or OLE object stored as PT_OBJECT.
                if read_counted_var_values(data, &mut pos).is_none() {
                    break;
                }
                if att.attach_method.is_none() {
                    att.attach_method = Some(ATTACH_EMBEDDED_MSG);
                }
            }
            _ => {
                if !skip_fixed_or_mv(data, &mut pos, prop_type) {
                    break;
                }
            }
        }
    }
}

fn infer_content_type_from_filename(filename: &str) -> &'static str {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "doc" => "application/msword",
        "xls" => "application/vnd.ms-excel",
        "ppt" => "application/vnd.ms-powerpoint",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn push_tlv(buf: &mut Vec<u8>, level: u8, attr_id: u32, data: &[u8]) {
        buf.push(level);
        buf.extend_from_slice(&attr_id.to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(data);
        let ck = compute_tnef_checksum(data);
        buf.extend_from_slice(&ck.to_le_bytes());
    }

    fn build_tnef_header() -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&TNEF_SIGNATURE.to_le_bytes());
        buf.extend_from_slice(&0x0001u16.to_le_bytes()); // legacy key
        buf
    }

    fn encode_utf16le_nul(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn push_mapi_var_prop(buf: &mut Vec<u8>, prop_type: u16, prop_id: u16, val: &[u8]) {
        buf.extend_from_slice(&prop_type.to_le_bytes());
        buf.extend_from_slice(&prop_id.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes()); // value count
        buf.extend_from_slice(&(val.len() as u32).to_le_bytes());
        buf.extend_from_slice(val);
        let pad = (4 - (val.len() % 4)) % 4;
        buf.extend(std::iter::repeat_n(0u8, pad));
    }

    fn push_mapi_long_prop(buf: &mut Vec<u8>, prop_id: u16, val: u32) {
        buf.extend_from_slice(&PT_LONG.to_le_bytes());
        buf.extend_from_slice(&prop_id.to_le_bytes());
        buf.extend_from_slice(&val.to_le_bytes());
    }

    #[test]
    fn recognizes_tnef_by_mime_or_filename_and_signature() {
        assert!(is_tnef_attachment("winmail.dat", "application/octet-stream"));
        assert!(is_tnef_attachment("WINMAIL.DAT", "application/octet-stream"));
        assert!(is_tnef_attachment("other.bin", "application/ms-tnef; name=winmail.dat"));
        assert!(is_tnef_attachment("other.bin", "application/vnd.ms-tnef"));
        assert!(!is_tnef_attachment("report.pdf", "application/pdf"));

        let hdr = build_tnef_header();
        assert!(has_tnef_signature(&hdr));
        assert!(!has_tnef_signature(b"not tnef data"));
        assert_eq!(parse_tnef_bytes(b"not tnef"), Err(TnefError::InvalidSignature));
    }

    #[test]
    fn extracts_single_multi_cjk_duplicate_and_double_ext_attachments() {
        let mut buf = build_tnef_header();

        // Attachment 1: CJK long filename via UTF-16LE MAPI prop + short fallback title
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"SHORT~1.PDF\0");
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_DATA, b"%PDF-1.7-budget");
        let mut mapi1 = Vec::new();
        mapi1.extend_from_slice(&2u32.to_le_bytes());
        push_mapi_var_prop(
            &mut mapi1,
            PT_UNICODE,
            PR_ATTACH_LONG_FILENAME,
            &encode_utf16le_nul("2026年财务预算.pdf"),
        );
        push_mapi_var_prop(
            &mut mapi1,
            PT_STRING8,
            PR_ATTACH_MIME_TAG,
            b"application/pdf\0",
        );
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACHMENT, &mapi1);

        // Attachment 2: Duplicate name collision -> must deduplicate cleanly
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"notes.txt\0");
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_DATA, b"first note");

        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"notes.txt\0");
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_DATA, b"second note");

        // Attachment 3: Disguised executable `.pdf.exe` preserves `.exe` so desktop blocks opening
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"invoice.pdf.exe\0");
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_DATA, b"MZfake");

        // Attachment 4: Embedded message -> NOT expanded, listed in unexpandable_items
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"forwarded.msg\0");
        let mut mapi_emb = Vec::new();
        mapi_emb.extend_from_slice(&1u32.to_le_bytes());
        push_mapi_long_prop(&mut mapi_emb, PR_ATTACH_METHOD, ATTACH_EMBEDDED_MSG);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACHMENT, &mapi_emb);

        let res = parse_tnef_bytes(&buf).expect("valid tnef");
        assert!(!res.partial_warning);
        assert_eq!(res.files.len(), 4);
        assert_eq!(res.files[0].info.filename, "2026年财务预算.pdf");
        assert_eq!(res.files[0].info.content_type, "application/pdf");
        assert_eq!(res.files[0].bytes, b"%PDF-1.7-budget");
        assert_eq!(res.files[1].info.filename, "notes.txt");
        assert_eq!(res.files[2].info.filename, "notes (1).txt");
        assert_eq!(res.files[3].info.filename, "invoice.pdf.exe");
        assert_eq!(res.unexpandable_items, vec!["forwarded.msg (embedded message)"]);
    }

    #[test]
    fn bad_checksum_truncation_and_oversized_length_keep_verified_files_with_partial_warning() {
        let mut buf = build_tnef_header();
        // Valid first attachment
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"ok.txt\0");
        push_tlv(&mut buf, LVL_ATTACHMENT, ATT_ATTACH_DATA, b"verified");

        // Second attachment with corrupted checksum
        let mut with_bad_ck = buf.clone();
        push_tlv(&mut with_bad_ck, LVL_ATTACHMENT, ATT_ATTACH_RENDDATA, &[0u8; 14]);
        push_tlv(&mut with_bad_ck, LVL_ATTACHMENT, ATT_ATTACH_TITLE, b"bad.txt\0");
        let bad_data = b"corrupted";
        with_bad_ck.push(LVL_ATTACHMENT);
        with_bad_ck.extend_from_slice(&ATT_ATTACH_DATA.to_le_bytes());
        with_bad_ck.extend_from_slice(&(bad_data.len() as u32).to_le_bytes());
        with_bad_ck.extend_from_slice(bad_data);
        let wrong_ck = compute_tnef_checksum(bad_data).wrapping_add(1);
        with_bad_ck.extend_from_slice(&wrong_ck.to_le_bytes());

        let r_ck = parse_tnef_bytes(&with_bad_ck).expect("partial ok");
        assert!(r_ck.partial_warning);
        assert_eq!(r_ck.files.len(), 1);
        assert_eq!(r_ck.files[0].info.filename, "ok.txt");

        // Second attachment claiming 0xFFFF_FFFF bytes -> rejected before allocation
        let mut with_huge_len = buf.clone();
        with_huge_len.push(LVL_ATTACHMENT);
        with_huge_len.extend_from_slice(&ATT_ATTACH_DATA.to_le_bytes());
        with_huge_len.extend_from_slice(&u32::MAX.to_le_bytes());
        with_huge_len.extend_from_slice(b"short");

        let r_huge = parse_tnef_bytes(&with_huge_len).expect("partial ok");
        assert!(r_huge.partial_warning);
        assert_eq!(r_huge.files.len(), 1);
        assert_eq!(r_huge.files[0].info.filename, "ok.txt");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn prop_parse_tnef_never_panics_and_bounds_output(tail in prop::collection::vec(any::<u8>(), 0..512)) {
            let mut input = build_tnef_header();
            input.extend_from_slice(&tail);
            if let Ok(parsed) = parse_tnef_bytes(&input) {
                prop_assert!(parsed.files.len() <= MAX_TNEF_FILES);
                let total: usize = parsed.files.iter().map(|f| f.bytes.len()).sum();
                prop_assert!(total <= input.len());
            }
        }
    }
}

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use base64::Engine;
use serde::{Deserialize, Serialize};

/// Maximum size of a raw HTML signature file imported from disk (1 MiB).
pub const MAX_SIGNATURE_HTML_FILE_BYTES: usize = 1024 * 1024;
/// Maximum total length of signature HTML processed by the sanitizer (4 MiB).
pub const MAX_SIGNATURE_HTML_TOTAL_BYTES: usize = 4 * 1024 * 1024;
/// Maximum decoded byte size for a single embedded raster image (2 MiB).
pub const MAX_SIGNATURE_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum width or height (in pixels) for an embedded signature image.
pub const MAX_SIGNATURE_IMAGE_DIMENSION: u32 = 4096;
/// Maximum total pixels (`width * height`) for an embedded signature image.
pub const MAX_SIGNATURE_IMAGE_PIXELS: u64 = 16_777_216;
/// Maximum number of embedded images allowed in a single signature.
pub const MAX_SIGNATURE_IMAGES: usize = 20;
/// Maximum total CSS bytes read from `<style>` blocks during rule inlining (64 KiB).
pub const MAX_SIGNATURE_STYLE_CSS_BYTES: usize = 64 * 1024;
/// Maximum number of simple CSS rules parsed from `<style>` blocks.
pub const MAX_SIGNATURE_STYLE_RULES: usize = 256;

/// UTF-8 safe ASCII case-insensitive prefix check (never panics on multibyte boundaries).
#[inline]
pub fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|b| b.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// UTF-8 safe ASCII case-insensitive prefix strip.
/// Safe because matching ASCII bytes guarantees `prefix.len()` is a UTF-8 char boundary.
#[inline]
pub fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if starts_with_ascii_ci(s, prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedRasterImage {
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
    pub bytes_len: usize,
    pub data_uri: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageValidationError {
    TooLarge,
    UnsupportedFormat,
    InvalidDimensions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalImageResolve {
    Bytes(Vec<u8>),
    Missing,
    BlockedPath,
    TooLarge,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SanitizedSignatureResult {
    pub html_body: String,
    pub text_body: String,
    pub missing_image_count: u32,
    pub warnings: Vec<String>,
}

/// Validate a `tel:` URI for business signature links.
/// Allows only digits, `+ - ( ) . space ; = ,`, and ASCII letters in RFC 3966 `;param=value`
/// extensions (blocking `:` or scripts after `tel:`).
pub fn is_safe_tel_href(raw: &str) -> bool {
    let trimmed = raw.trim();
    let Some(rest) = strip_prefix_ascii_ci(trimmed, "tel:") else {
        return false;
    };
    let rest = rest.trim();
    if rest.is_empty() || rest.len() > 128 {
        return false;
    }
    let (number_part, params_part) = match rest.split_once(';') {
        Some((n, p)) => (n, Some(p)),
        None => (rest, None),
    };
    if !number_part.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    if !number_part.bytes().all(|b| {
        b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'(' | b')' | b'.' | b' ' | b',')
    }) {
        return false;
    }
    if let Some(params) = params_part
        && !params.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'+' | b'-' | b'(' | b')' | b'.' | b' ' | b';' | b'=' | b',')
        })
    {
        return false;
    }
    true
}

/// Inspect raw image bytes by magic header, verify raster format (PNG/JPEG/GIF/WebP/BMP),
/// reject SVG/XML/HTML or malformed payloads, and check byte size & pixel bounds.
pub fn validate_raster_image_bytes(bytes: &[u8]) -> Result<ValidatedRasterImage, ImageValidationError> {
    if bytes.is_empty() {
        return Err(ImageValidationError::UnsupportedFormat);
    }
    if bytes.len() > MAX_SIGNATURE_IMAGE_BYTES {
        return Err(ImageValidationError::TooLarge);
    }

    let prefix_trim = bytes
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(32)
        .collect::<Vec<_>>();
    let prefix_lower = String::from_utf8_lossy(&prefix_trim).to_ascii_lowercase();
    if prefix_lower.starts_with("<svg")
        || prefix_lower.starts_with("<?xml")
        || prefix_lower.starts_with("<!doctype")
        || prefix_lower.starts_with("<html")
        || prefix_lower.starts_with("<script")
    {
        return Err(ImageValidationError::UnsupportedFormat);
    }

    let (mime, width, height) = detect_raster_format_and_dimensions(bytes)
        .ok_or(ImageValidationError::UnsupportedFormat)?;

    if width == 0
        || height == 0
        || width > MAX_SIGNATURE_IMAGE_DIMENSION
        || height > MAX_SIGNATURE_IMAGE_DIMENSION
        || (u64::from(width) * u64::from(height)) > MAX_SIGNATURE_IMAGE_PIXELS
    {
        return Err(ImageValidationError::InvalidDimensions);
    }

    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(ValidatedRasterImage {
        mime,
        width,
        height,
        bytes_len: bytes.len(),
        data_uri: format!("data:{mime};base64,{b64}"),
    })
}

fn detect_raster_format_and_dimensions(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some(("image/png", w, h));
    }

    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return Some(("image/gif", w, h));
    }

    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        if let Some((w, h)) = parse_jpeg_dimensions(bytes) {
            return Some(("image/jpeg", w, h));
        }
        return None;
    }

    if bytes.len() >= 16 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        if let Some((w, h)) = parse_webp_dimensions(bytes) {
            return Some(("image/webp", w, h));
        }
        return None;
    }

    if bytes.len() >= 26 && &bytes[0..2] == b"BM" {
        let dib_size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
        if dib_size >= 40 {
            let w_raw = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
            let h_raw = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
            if w_raw > 0 && h_raw != 0 {
                return Some(("image/bmp", w_raw as u32, h_raw.unsigned_abs()));
            }
        } else if dib_size == 12 && bytes.len() >= 22 {
            let w = u32::from(u16::from_le_bytes([bytes[18], bytes[19]]));
            let h = u32::from(u16::from_le_bytes([bytes[20], bytes[21]]));
            return Some(("image/bmp", w, h));
        }
        return None;
    }

    None
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0 | 0xC1
                | 0xC2
                | 0xC3
                | 0xC5
                | 0xC6
                | 0xC7
                | 0xC9
                | 0xCA
                | 0xCB
                | 0xCD
                | 0xCE
                | 0xCF
        );
        if is_sof && seg_len >= 7 {
            let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            return Some((w, h));
        }
        i += seg_len;
    }
    None
}

fn parse_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let chunk = &bytes[12..16];
    if chunk == b"VP8 " && bytes.len() >= 30 {
        if bytes[23] == 0x9D && bytes[24] == 0x01 && bytes[25] == 0x2A {
            let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            return Some((w, h));
        }
    } else if chunk == b"VP8L" && bytes.len() >= 25 {
        if bytes[20] == 0x2F {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            return Some((w, h));
        }
    } else if chunk == b"VP8X" && bytes.len() >= 30 {
        let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
        let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
        return Some((w, h));
    }
    None
}

/// Validate a `data:image/...;base64,...` URI by decoding its base64 payload and verifying
/// its actual binary header, dimensions, and byte size.
pub fn validate_raster_data_uri(uri: &str) -> Result<ValidatedRasterImage, ImageValidationError> {
    let trimmed = uri.trim();
    let Some(rest) = strip_prefix_ascii_ci(trimmed, "data:") else {
        return Err(ImageValidationError::UnsupportedFormat);
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return Err(ImageValidationError::UnsupportedFormat);
    };
    let meta_lower = meta.to_ascii_lowercase();
    if meta_lower.contains("svg") || !meta_lower.contains(";base64") {
        return Err(ImageValidationError::UnsupportedFormat);
    }
    let mime_decl = meta_lower.split(';').next().unwrap_or("").trim();
    if !matches!(
        mime_decl,
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/bmp"
    ) {
        return Err(ImageValidationError::UnsupportedFormat);
    }
    let compact: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.len() > (MAX_SIGNATURE_IMAGE_BYTES * 4) / 3 + 16 {
        return Err(ImageValidationError::TooLarge);
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .map_err(|_| ImageValidationError::UnsupportedFormat)?;
    validate_raster_image_bytes(&decoded)
}

static ALLOWED_SIGNATURE_STYLE_PROPS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "color",
        "background",
        "background-color",
        "font",
        "font-family",
        "font-size",
        "font-weight",
        "font-style",
        "font-variant",
        "line-height",
        "letter-spacing",
        "word-spacing",
        "text-align",
        "text-decoration",
        "text-decoration-color",
        "text-decoration-line",
        "text-decoration-style",
        "text-indent",
        "text-transform",
        "vertical-align",
        "white-space",
        "word-break",
        "word-wrap",
        "overflow-wrap",
        "direction",
        "margin",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "margin-left",
        "padding",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "border",
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
        "border-color",
        "border-top-color",
        "border-right-color",
        "border-bottom-color",
        "border-left-color",
        "border-width",
        "border-top-width",
        "border-right-width",
        "border-bottom-width",
        "border-left-width",
        "border-style",
        "border-top-style",
        "border-right-style",
        "border-bottom-style",
        "border-left-style",
        "border-radius",
        "border-collapse",
        "border-spacing",
        "width",
        "min-width",
        "max-width",
        "height",
        "min-height",
        "max-height",
        "display",
        "list-style",
        "list-style-type",
        "table-layout",
        "box-sizing",
        "opacity",
        "float",
        "clear",
    ])
});

/// Check a single CSS declaration (raw `prop: value`) for any unsafe construct.
/// Rejects backslashes (CSS escape sequences like `\75rl(`), CSS comments (`u/**/rl(`),
/// `url(`, `expression(`, `javascript:`, `vbscript:`, `file:`, `data:`, `-moz-binding`,
/// `behavior:`, `image-set(`, and `@import`.
fn is_safe_single_css_declaration(decl: &str) -> bool {
    let trimmed = decl.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Reject any CSS backslash escape, inline comment, or bracket/brace block tokens before
    // cssparser can unescape or drop unmatched delimiters.
    if trimmed.contains('\\')
        || trimmed.contains("/*")
        || trimmed.contains("*/")
        || trimmed.bytes().any(|b| matches!(b, b'[' | b']' | b'{' | b'}'))
    {
        return false;
    }
    // Reject unbalanced or empty parentheses (prevents malformed CSS parser non-idempotency
    // and function-token smuggling while keeping valid `rgb(...)` / `rgba(...)`).
    let mut paren_depth: i32 = 0;
    for b in trimmed.bytes() {
        match b {
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    if paren_depth != 0 {
        return false;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if compact.contains("()")
        || compact.contains("url(")
        || compact.contains("expression(")
        || compact.contains("javascript:")
        || compact.contains("vbscript:")
        || compact.contains("file:")
        || compact.contains("data:")
        || compact.contains("-moz-binding")
        || compact.contains("behavior:")
        || compact.contains("image-set(")
        || compact.contains("@import")
    {
        return false;
    }
    true
}

fn is_safe_signature_style_value(raw_style: &str) -> String {
    let mut kept = Vec::new();
    for decl in raw_style.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !is_safe_single_css_declaration(trimmed) {
            continue;
        }
        kept.push(trimmed);
    }
    kept.join(";")
}

fn is_allowed_signature_data_uri_prefix(src: &str) -> bool {
    let trimmed = src.trim();
    starts_with_ascii_ci(trimmed, "data:image/png;base64,")
        || starts_with_ascii_ci(trimmed, "data:image/jpeg;base64,")
        || starts_with_ascii_ci(trimmed, "data:image/gif;base64,")
        || starts_with_ascii_ci(trimmed, "data:image/webp;base64,")
        || starts_with_ascii_ci(trimmed, "data:image/bmp;base64,")
}

fn is_allowed_missing_reason(val: &str) -> bool {
    matches!(val, "remote" | "local" | "cid" | "too_large")
}

static SIGNATURE_HTML_SANITIZER: LazyLock<ammonia::Builder<'static>> = LazyLock::new(|| {
    let mut builder = ammonia::Builder::default();
    let mut url_schemes = HashSet::new();
    url_schemes.insert("http");
    url_schemes.insert("https");
    url_schemes.insert("mailto");
    url_schemes.insert("tel");
    url_schemes.insert("data");
    builder.url_schemes(url_schemes);

    builder.clean_content_tags(HashSet::from([
        "script", "style", "iframe", "object", "embed", "form", "svg", "math", "noscript",
        "template", "head", "title", "textarea", "select", "option", "button",
    ]));
    builder.rm_tags([
        "script", "style", "iframe", "object", "embed", "form", "input", "button", "textarea",
        "select", "option", "svg", "math", "meta", "link", "base", "title", "head", "noscript",
        "template", "audio", "video", "source", "canvas", "applet", "frame", "frameset", "marquee",
        "map", "area",
    ]);

    builder.add_tags([
        "table", "thead", "tbody", "tfoot", "tr", "td", "th", "colgroup", "col", "caption", "div",
        "span", "p", "br", "hr", "b", "strong", "i", "em", "u", "s", "strike", "del", "sub", "sup",
        "small", "big", "font", "center", "blockquote", "pre", "code", "h1", "h2", "h3", "h4",
        "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd", "abbr", "cite", "mark", "a", "img",
    ]);

    builder.add_generic_attributes(["style", "align", "valign", "width", "height", "dir", "lang", "title"]);
    builder.add_tag_attributes("font", ["color", "size", "face"]);
    builder.add_tag_attributes(
        "table",
        ["bgcolor", "cellpadding", "cellspacing", "border", "role", "frame", "rules", "summary"],
    );
    builder.add_tag_attributes("tr", ["bgcolor"]);
    builder.add_tag_attributes("td", ["bgcolor", "colspan", "rowspan", "nowrap", "border"]);
    builder.add_tag_attributes("th", ["bgcolor", "colspan", "rowspan", "nowrap", "border"]);
    builder.add_tag_attributes("col", ["span"]);
    builder.add_tag_attributes("colgroup", ["span"]);
    builder.add_tag_attributes(
        "img",
        [
            "src",
            "alt",
            "border",
            "hspace",
            "vspace",
            "data-rf-missing-img",
            "data-rf-missing-reason",
        ],
    );
    builder.add_tag_attributes("hr", ["size", "noshade", "color"]);
    builder.add_tag_attributes("ul", ["type"]);
    builder.add_tag_attributes("ol", ["type", "start"]);
    builder.add_tag_attributes("li", ["type", "value"]);

    builder.filter_style_properties(ALLOWED_SIGNATURE_STYLE_PROPS.clone());

    builder.attribute_filter(|element, attribute, value| {
        if attribute == "style" {
            let cleaned = is_safe_signature_style_value(value);
            return if cleaned.is_empty() {
                None
            } else {
                Some(Cow::Owned(cleaned))
            };
        }
        if element == "img" {
            if attribute == "src" {
                if is_allowed_signature_data_uri_prefix(value) {
                    return Some(Cow::Borrowed(value));
                }
                return None;
            }
            if attribute == "data-rf-missing-img" {
                return (value == "1").then_some(Cow::Borrowed("1"));
            }
            if attribute == "data-rf-missing-reason" {
                return is_allowed_missing_reason(value).then_some(Cow::Borrowed(value));
            }
        }
        if element == "a" && attribute == "href" {
            let trimmed = value.trim();
            if starts_with_ascii_ci(trimmed, "http://")
                || starts_with_ascii_ci(trimmed, "https://")
                || starts_with_ascii_ci(trimmed, "mailto:")
                || is_safe_tel_href(trimmed)
            {
                return Some(Cow::Borrowed(trimmed));
            }
            return None;
        }
        let trimmed = value.trim();
        if starts_with_ascii_ci(trimmed, "javascript:")
            || starts_with_ascii_ci(trimmed, "vbscript:")
            || starts_with_ascii_ci(trimmed, "file:")
            || trimmed.starts_with("\\\\")
        {
            return None;
        }
        Some(Cow::Borrowed(value))
    });
    builder.link_rel(Some("noopener noreferrer"));
    builder
});

fn push_unique_warning(warnings: &mut Vec<String>, code: &str) {
    if !warnings.iter().any(|w| w == code) {
        warnings.push(code.to_string());
    }
}

/// Extract inner HTML of `<body>...</body>` when given a full HTML document.
pub fn extract_html_body_fragment(raw_html: &str) -> &str {
    let lower = raw_html.to_ascii_lowercase();
    let Some(body_open) = lower.find("<body") else {
        return raw_html;
    };
    let Some(open_gt_rel) = lower.get(body_open..).and_then(|s| s.find('>')) else {
        return raw_html;
    };
    let start = body_open + open_gt_rel + 1;
    let end = lower
        .get(start..)
        .and_then(|s| s.rfind("</body>"))
        .map(|rel| start + rel)
        .unwrap_or(raw_html.len());
    raw_html.get(start..end).unwrap_or(raw_html)
}

/// Decode raw HTML file bytes (supporting UTF-8 BOM, UTF-16LE/BE BOM, meta charset GB18030/GBK/Windows-1252, and UTF-8 fallback).
pub fn decode_signature_html_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (decoded, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return decoded.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (decoded, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return decoded.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    if let Some(pos) = head.find("charset=")
        && let Some(after) = head.get(pos + 8..)
    {
        let trimmed = after.trim_start_matches(['"', '\'', ' ']);
        let label: String = trimmed
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect();
        if let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes()) {
            let (decoded, _, _) = enc.decode(bytes);
            return decoded.into_owned();
        }
    }
    let (decoded, _, _) = encoding_rs::GB18030.decode(bytes);
    decoded.into_owned()
}

fn unescape_html_attr(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn escape_html_attr(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Parse HTML tag attributes from the slice inside `<tag ...>`.
fn parse_tag_attributes(inner: &str) -> Vec<(String, Option<String>)> {
    let bytes = inner.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let Some(raw_name) = inner.get(name_start..i) else {
            break;
        };
        let name = raw_name.to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= bytes.len() {
                attrs.push((name, Some(String::new())));
                break;
            }
            let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let slice = inner.get(val_start..i).unwrap_or("");
                if i < bytes.len() && bytes[i] == quote {
                    i += 1;
                }
                unescape_html_attr(slice)
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                unescape_html_attr(inner.get(val_start..i).unwrap_or(""))
            };
            attrs.push((name, Some(val)));
        } else {
            attrs.push((name, None));
        }
    }
    attrs
}

/// Find the closing `>` of an HTML tag starting at `tag_start` (respecting quoted attribute values).
fn find_tag_end(html: &str, tag_start: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut i = tag_start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------
// Simple `<style>` Rule Inlining for Word / Outlook Signatures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum SimpleSelector {
    Tag(String),
    Class(String),
    TagClass(String, String),
}

impl SimpleSelector {
    fn specificity(&self) -> u8 {
        match self {
            SimpleSelector::Tag(_) => 1,
            SimpleSelector::Class(_) => 2,
            SimpleSelector::TagClass(_, _) => 3,
        }
    }

    fn matches(&self, tag: &str, classes: &[&str]) -> bool {
        match self {
            SimpleSelector::Tag(t) => t == tag,
            SimpleSelector::Class(c) => classes.iter().any(|cls| cls == c),
            SimpleSelector::TagClass(t, c) => t == tag && classes.iter().any(|cls| cls == c),
        }
    }
}

#[derive(Debug, Clone)]
struct SimpleCssRule {
    selector: SimpleSelector,
    order: usize,
    decls: Vec<(String, String)>,
}

fn is_valid_css_tag_ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_valid_css_class_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn parse_simple_selector(raw: &str) -> Option<SimpleSelector> {
    let s = raw.trim();
    if s.is_empty()
        || s.bytes()
            .any(|b| b.is_ascii_whitespace() || matches!(b, b':' | b'[' | b']' | b'>' | b'+' | b'~' | b'#' | b'*'))
    {
        return None;
    }
    if let Some(cls) = s.strip_prefix('.') {
        if is_valid_css_class_ident(cls) {
            return Some(SimpleSelector::Class(cls.to_string()));
        }
        return None;
    }
    if let Some((tag, cls)) = s.split_once('.') {
        if is_valid_css_tag_ident(tag) && is_valid_css_class_ident(cls) {
            return Some(SimpleSelector::TagClass(
                tag.to_ascii_lowercase(),
                cls.to_string(),
            ));
        }
        return None;
    }
    if is_valid_css_tag_ident(s) {
        return Some(SimpleSelector::Tag(s.to_ascii_lowercase()));
    }
    None
}

fn strip_css_comments_and_html_comment_wrappers(raw_css: &str) -> String {
    // Strip Word/Outlook HTML comment wrappers `<!--` and `-->` inside `<style>`
    let unwrapped = raw_css.replace("<!--", " ").replace("-->", " ");
    let mut out = String::with_capacity(unwrapped.len());
    let mut rest = unwrapped.as_str();
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("*/") {
            rest = &after[end + 2..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn strip_at_rules_for_signature(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            while i < bytes.len() && bytes[i] != b'{' && bytes[i] != b';' {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b';' {
                i += 1;
                continue;
            }
            if i < bytes.len() && bytes[i] == b'{' {
                let mut depth = 1usize;
                i += 1;
                while i < bytes.len() && depth > 0 {
                    if bytes[i] == b'{' {
                        depth += 1;
                    } else if bytes[i] == b'}' {
                        depth -= 1;
                    }
                    i += 1;
                }
                continue;
            }
            break;
        }
        let ch = css[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn parse_safe_css_declarations(raw_body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for decl in raw_body.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() || !is_safe_single_css_declaration(trimmed) {
            continue;
        }
        let Some((raw_prop, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let prop = raw_prop.trim().to_ascii_lowercase();
        if !ALLOWED_SIGNATURE_STYLE_PROPS.contains(prop.as_str()) {
            continue;
        }
        let mut val = raw_val.trim();
        // Strip optional trailing `!important` so ammonia/cssparser retains the declaration cleanly.
        if val.len() >= 10 {
            let tail_start = val.len() - 10;
            if val
                .as_bytes()
                .get(tail_start..)
                .is_some_and(|b| b.eq_ignore_ascii_case(b"!important"))
            {
                val = val[..tail_start].trim_end();
            }
        }
        if val.is_empty() {
            continue;
        }
        if let Some(existing) = out.iter_mut().find(|(p, _): &&mut (String, String)| p == &prop) {
            existing.1 = val.to_string();
        } else {
            out.push((prop, val.to_string()));
        }
    }
    out
}

fn extract_style_rules_from_document(raw_html: &str) -> Vec<SimpleCssRule> {
    let lower = raw_html.to_ascii_lowercase();
    if !lower.contains("<style") {
        return Vec::new();
    }
    let mut rules = Vec::new();
    let mut total_css_bytes = 0usize;
    let mut cursor = 0usize;
    let mut order = 0usize;

    while let Some(rel_start) = lower.get(cursor..).and_then(|s| s.find("<style")) {
        let start = cursor + rel_start;
        // Verify tag boundary (`<style>` or `<style ...>`)
        let after_style = raw_html.as_bytes().get(start + 6).copied();
        if !matches!(after_style, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            cursor = start + 6;
            continue;
        }
        let Some(gt) = find_tag_end(raw_html, start) else {
            break;
        };
        let body_start = gt + 1;
        let Some(rel_end) = lower.get(body_start..).and_then(|s| s.find("</style>")) else {
            break;
        };
        let body_end = body_start + rel_end;
        cursor = body_end + "</style>".len();

        let css_slice = raw_html.get(body_start..body_end).unwrap_or("");
        if total_css_bytes >= MAX_SIGNATURE_STYLE_CSS_BYTES {
            break;
        }
        let remaining = MAX_SIGNATURE_STYLE_CSS_BYTES - total_css_bytes;
        let bounded_css = if css_slice.len() > remaining {
            let mut cut = remaining;
            while cut > 0 && !css_slice.is_char_boundary(cut) {
                cut -= 1;
            }
            &css_slice[..cut]
        } else {
            css_slice
        };
        total_css_bytes += bounded_css.len();

        let cleaned = strip_at_rules_for_signature(&strip_css_comments_and_html_comment_wrappers(
            bounded_css,
        ));
        for block in cleaned.split('}') {
            let Some((sel_list, decl_body)) = block.split_once('{') else {
                continue;
            };
            let decls = parse_safe_css_declarations(decl_body);
            if decls.is_empty() {
                continue;
            }
            for raw_sel in sel_list.split(',') {
                if rules.len() >= MAX_SIGNATURE_STYLE_RULES {
                    return rules;
                }
                if let Some(selector) = parse_simple_selector(raw_sel) {
                    rules.push(SimpleCssRule {
                        selector,
                        order,
                        decls: decls.clone(),
                    });
                    order += 1;
                }
            }
        }
    }
    rules
}

fn inline_simple_style_rules<'a>(body_html: &'a str, rules: &[SimpleCssRule]) -> Cow<'a, str> {
    if rules.is_empty() || body_html.is_empty() {
        return Cow::Borrowed(body_html);
    }
    let bytes = body_html.as_bytes();
    let mut out = String::with_capacity(body_html.len() + 256);
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let Some(rel_lt) = body_html.get(cursor..).and_then(|s| s.find('<')) else {
            out.push_str(body_html.get(cursor..).unwrap_or(""));
            break;
        };
        let lt = cursor + rel_lt;
        out.push_str(body_html.get(cursor..lt).unwrap_or(""));

        if body_html.get(lt..).is_some_and(|s| s.starts_with("<!--")) {
            if let Some(rel_end) = body_html.get(lt + 4..).and_then(|s| s.find("-->")) {
                let end = lt + 4 + rel_end + 3;
                out.push_str(body_html.get(lt..end).unwrap_or(""));
                cursor = end;
                continue;
            } else {
                out.push_str(body_html.get(lt..).unwrap_or(""));
                break;
            }
        }

        let Some(gt) = find_tag_end(body_html, lt) else {
            out.push_str(body_html.get(lt..).unwrap_or(""));
            break;
        };

        // Skip closing tags `</...>`, declarations `<!...>`, and processing instructions `<?...>`
        let first_after = bytes.get(lt + 1).copied();
        if !first_after.is_some_and(|b| b.is_ascii_alphabetic()) {
            out.push_str(body_html.get(lt..=gt).unwrap_or(""));
            cursor = gt + 1;
            continue;
        }

        let mut name_end = lt + 1;
        while name_end < gt && (bytes[name_end].is_ascii_alphanumeric() || bytes[name_end] == b':') {
            name_end += 1;
        }
        let raw_tag_name = body_html.get(lt + 1..name_end).unwrap_or("");
        let tag_lower = raw_tag_name.to_ascii_lowercase();
        if tag_lower == "style" || tag_lower == "script" {
            out.push_str(body_html.get(lt..=gt).unwrap_or(""));
            cursor = gt + 1;
            continue;
        }

        let attr_slice = body_html.get(name_end..gt).unwrap_or("");
        let attrs = parse_tag_attributes(attr_slice);
        let class_str = attrs
            .iter()
            .find(|(k, _)| k == "class")
            .and_then(|(_, v)| v.as_deref())
            .unwrap_or("");
        let classes: Vec<&str> = class_str.split_ascii_whitespace().collect();

        let mut matched: Vec<&SimpleCssRule> = rules
            .iter()
            .filter(|r| r.selector.matches(&tag_lower, &classes))
            .collect();

        if matched.is_empty() {
            out.push_str(body_html.get(lt..=gt).unwrap_or(""));
            cursor = gt + 1;
            continue;
        }

        matched.sort_by_key(|r| (r.selector.specificity(), r.order));

        // Merge matched `<style>` declarations by specificity & source order,
        // then overlay element's own inline `style="..."` LAST so inline always wins.
        let mut merged: Vec<(String, String)> = Vec::new();
        for r in matched {
            for (prop, val) in &r.decls {
                if let Some(slot) = merged.iter_mut().find(|(p, _)| p == prop) {
                    slot.1 = val.clone();
                } else {
                    merged.push((prop.clone(), val.clone()));
                }
            }
        }
        if let Some(existing_style) = attrs
            .iter()
            .find(|(k, _)| k == "style")
            .and_then(|(_, v)| v.as_deref())
        {
            for (prop, val) in parse_safe_css_declarations(existing_style) {
                if let Some(slot) = merged.iter_mut().find(|(p, _)| p == &prop) {
                    slot.1 = val;
                } else {
                    merged.push((prop, val));
                }
            }
        }

        let merged_style = merged
            .iter()
            .map(|(p, v)| format!("{p}: {v}"))
            .collect::<Vec<_>>()
            .join("; ");

        let self_closing = body_html
            .get(name_end..gt)
            .is_some_and(|s| s.trim_end().ends_with('/'));

        out.push('<');
        out.push_str(raw_tag_name);
        for (k, v) in &attrs {
            if k == "style" {
                continue;
            }
            out.push(' ');
            out.push_str(k);
            if let Some(val) = v {
                out.push_str("=\"");
                out.push_str(&escape_html_attr(val));
                out.push('"');
            }
        }
        if !merged_style.is_empty() {
            out.push_str(" style=\"");
            out.push_str(&escape_html_attr(&merged_style));
            out.push('"');
        }
        if self_closing {
            out.push_str(" /");
        }
        out.push('>');
        cursor = gt + 1;
    }

    Cow::Owned(out)
}

/// Post-ammonia defense-in-depth scrub on cleaned HTML:
/// 1. Guarantees that even if a CSS parser unescaped a value during sanitization, no `url(`,
///    backslash, comment, `expression(`, or dangerous scheme can remain in any `style="..."`.
/// 2. Strips any orphan `<img>` tags lacking both `src` and `data-rf-missing-img="1"` (for example
///    after odd-quote malformed `<img ...>` recovery by html5ever), ensuring strict idempotency.
fn scrub_output_styles(clean_html: &str) -> String {
    if !clean_html.contains("style=") && !clean_html.contains("<img") {
        return clean_html.to_string();
    }
    let bytes = clean_html.as_bytes();
    let mut out = String::with_capacity(clean_html.len());
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let Some(rel_lt) = clean_html.get(cursor..).and_then(|s| s.find('<')) else {
            out.push_str(clean_html.get(cursor..).unwrap_or(""));
            break;
        };
        let lt = cursor + rel_lt;
        out.push_str(clean_html.get(cursor..lt).unwrap_or(""));

        let Some(gt) = find_tag_end(clean_html, lt) else {
            out.push_str(clean_html.get(lt..).unwrap_or(""));
            break;
        };
        let tag_slice = clean_html.get(lt..=gt).unwrap_or("");
        let is_img_tag = bytes
            .get(lt + 1..lt + 4)
            .is_some_and(|b| b.eq_ignore_ascii_case(b"img"))
            && bytes
                .get(lt + 4)
                .is_none_or(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'));
        if !is_img_tag && !tag_slice.contains("style=") {
            out.push_str(tag_slice);
            cursor = gt + 1;
            continue;
        }

        // Rebuild tag if it's an orphan `<img>` or its `style` value fails our strict post-ammonia check.
        let mut name_end = lt + 1;
        while name_end < gt && bytes[name_end].is_ascii_alphanumeric() {
            name_end += 1;
        }
        let tag_name = clean_html.get(lt + 1..name_end).unwrap_or("");
        let attrs = parse_tag_attributes(clean_html.get(name_end..gt).unwrap_or(""));
        if is_img_tag {
            let has_src = attrs
                .iter()
                .any(|(k, v)| k == "src" && v.as_deref().is_some_and(|s| !s.trim().is_empty()));
            let has_missing = attrs
                .iter()
                .any(|(k, v)| k == "data-rf-missing-img" && v.as_deref() == Some("1"));
            if !has_src && !has_missing {
                cursor = gt + 1;
                continue;
            }
        }
        let needs_scrub = attrs
            .iter()
            .find(|(k, _)| k == "style")
            .and_then(|(_, v)| v.as_deref())
            .is_some_and(|st| st.split(';').any(|d| !d.trim().is_empty() && !is_safe_single_css_declaration(d)));

        if !needs_scrub {
            out.push_str(tag_slice);
            cursor = gt + 1;
            continue;
        }

        out.push('<');
        out.push_str(tag_name);
        for (k, v) in &attrs {
            if k == "style" {
                if let Some(raw_st) = v {
                    let scrubbed = is_safe_signature_style_value(raw_st);
                    if !scrubbed.is_empty() {
                        out.push_str(" style=\"");
                        out.push_str(&escape_html_attr(&scrubbed));
                        out.push('"');
                    }
                }
                continue;
            }
            out.push(' ');
            out.push_str(k);
            if let Some(val) = v {
                out.push_str("=\"");
                out.push_str(&escape_html_attr(val));
                out.push('"');
            }
        }
        out.push('>');
        cursor = gt + 1;
    }

    out
}

fn preprocess_signature_images<F>(
    raw_html: &str,
    mut resolver: Option<&mut F>,
    warnings: &mut Vec<String>,
) -> String
where
    F: FnMut(&str) -> LocalImageResolve,
{
    let mut out = String::with_capacity(raw_html.len());
    let mut cursor = 0usize;
    let mut image_count = 0usize;
    let mut resolved_cache: HashMap<String, Option<String>> = HashMap::new();
    let bytes = raw_html.as_bytes();

    while cursor < bytes.len() {
        let Some(rel_lt) = raw_html.get(cursor..).and_then(|s| s.find('<')) else {
            out.push_str(raw_html.get(cursor..).unwrap_or(""));
            break;
        };
        let lt = cursor + rel_lt;
        out.push_str(raw_html.get(cursor..lt).unwrap_or(""));

        if raw_html.get(lt..).is_some_and(|s| s.starts_with("<!--")) {
            if let Some(rel_end) = raw_html.get(lt + 4..).and_then(|s| s.find("-->")) {
                let end = lt + 4 + rel_end + 3;
                out.push_str(raw_html.get(lt..end).unwrap_or(""));
                cursor = end;
                continue;
            } else {
                out.push_str(raw_html.get(lt..).unwrap_or(""));
                break;
            }
        }

        // UTF-8 safe byte-slice check for `<img` followed by whitespace, `/`, or `>`.
        let is_img = bytes
            .get(lt + 1..lt + 4)
            .is_some_and(|b| b.eq_ignore_ascii_case(b"img"))
            && bytes
                .get(lt + 4)
                .is_none_or(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'));

        if !is_img {
            out.push('<');
            cursor = lt + 1;
            continue;
        }

        let Some(gt) = find_tag_end(raw_html, lt) else {
            out.push_str(raw_html.get(lt..).unwrap_or(""));
            break;
        };

        let attr_slice = raw_html.get(lt + 4..gt).unwrap_or("");
        let attrs = parse_tag_attributes(attr_slice);
        let src_val = attrs
            .iter()
            .find(|(k, _)| k == "src")
            .and_then(|(_, v)| v.as_deref())
            .map(str::trim);
        let existing_missing = attrs
            .iter()
            .find(|(k, _)| k == "data-rf-missing-img")
            .and_then(|(_, v)| v.as_deref())
            == Some("1");
        let existing_reason = attrs
            .iter()
            .find(|(k, _)| k == "data-rf-missing-reason")
            .and_then(|(_, v)| v.as_deref())
            .filter(|r| is_allowed_missing_reason(r))
            .unwrap_or("local");

        enum ImgAction {
            Drop,
            KeepDataUri(String),
            Placeholder(&'static str),
        }

        let action = match src_val {
            None | Some("") => {
                if existing_missing {
                    let reason_static = match existing_reason {
                        "remote" => "remote",
                        "cid" => "cid",
                        "too_large" => "too_large",
                        _ => "local",
                    };
                    ImgAction::Placeholder(reason_static)
                } else {
                    ImgAction::Drop
                }
            }
            Some(src) => {
                if starts_with_ascii_ci(src, "javascript:")
                    || starts_with_ascii_ci(src, "vbscript:")
                {
                    push_unique_warning(warnings, "blocked_unsafe_image");
                    ImgAction::Drop
                } else if starts_with_ascii_ci(src, "data:") {
                    if starts_with_ascii_ci(src, "data:image/svg")
                        || starts_with_ascii_ci(src, "data:text/")
                        || starts_with_ascii_ci(src, "data:application/")
                    {
                        push_unique_warning(warnings, "blocked_unsafe_image");
                        ImgAction::Drop
                    } else if image_count >= MAX_SIGNATURE_IMAGES {
                        push_unique_warning(warnings, "too_many_images");
                        ImgAction::Placeholder("too_large")
                    } else {
                        match validate_raster_data_uri(src) {
                            Ok(valid) => {
                                image_count += 1;
                                ImgAction::KeepDataUri(valid.data_uri)
                            }
                            Err(ImageValidationError::TooLarge) => {
                                push_unique_warning(warnings, "image_too_large");
                                ImgAction::Placeholder("too_large")
                            }
                            Err(ImageValidationError::InvalidDimensions) => {
                                push_unique_warning(warnings, "image_dimensions_exceeded");
                                ImgAction::Placeholder("too_large")
                            }
                            Err(ImageValidationError::UnsupportedFormat) => {
                                push_unique_warning(warnings, "blocked_invalid_image");
                                ImgAction::Drop
                            }
                        }
                    }
                } else if starts_with_ascii_ci(src, "http://")
                    || starts_with_ascii_ci(src, "https://")
                    || src.starts_with("//")
                {
                    push_unique_warning(warnings, "remote_image_placeholder");
                    ImgAction::Placeholder("remote")
                } else if starts_with_ascii_ci(src, "cid:") {
                    push_unique_warning(warnings, "cid_image_placeholder");
                    ImgAction::Placeholder("cid")
                } else if let Some(ref mut resolve_fn) = resolver {
                    if let Some(cached) = resolved_cache.get(src) {
                        match cached {
                            Some(uri) => ImgAction::KeepDataUri(uri.clone()),
                            None => ImgAction::Placeholder("local"),
                        }
                    } else if image_count >= MAX_SIGNATURE_IMAGES {
                        push_unique_warning(warnings, "too_many_images");
                        ImgAction::Placeholder("too_large")
                    } else {
                        match resolve_fn(src) {
                            LocalImageResolve::Bytes(img_bytes) => {
                                match validate_raster_image_bytes(&img_bytes) {
                                    Ok(valid) => {
                                        image_count += 1;
                                        resolved_cache
                                            .insert(src.to_string(), Some(valid.data_uri.clone()));
                                        ImgAction::KeepDataUri(valid.data_uri)
                                    }
                                    Err(ImageValidationError::TooLarge) => {
                                        push_unique_warning(warnings, "image_too_large");
                                        ImgAction::Placeholder("too_large")
                                    }
                                    Err(ImageValidationError::InvalidDimensions) => {
                                        push_unique_warning(warnings, "image_dimensions_exceeded");
                                        ImgAction::Placeholder("too_large")
                                    }
                                    Err(ImageValidationError::UnsupportedFormat) => {
                                        push_unique_warning(warnings, "blocked_invalid_image");
                                        ImgAction::Drop
                                    }
                                }
                            }
                            LocalImageResolve::BlockedPath => {
                                push_unique_warning(warnings, "blocked_unsafe_image_path");
                                resolved_cache.insert(src.to_string(), None);
                                ImgAction::Placeholder("local")
                            }
                            LocalImageResolve::TooLarge => {
                                push_unique_warning(warnings, "image_too_large");
                                ImgAction::Placeholder("too_large")
                            }
                            LocalImageResolve::Missing => {
                                push_unique_warning(warnings, "missing_local_image");
                                resolved_cache.insert(src.to_string(), None);
                                ImgAction::Placeholder("local")
                            }
                        }
                    }
                } else {
                    push_unique_warning(warnings, "local_image_placeholder");
                    ImgAction::Placeholder("local")
                }
            }
        };

        match action {
            ImgAction::Drop => {}
            ImgAction::KeepDataUri(uri) => {
                out.push_str("<img src=\"");
                out.push_str(&escape_html_attr(&uri));
                out.push('"');
                for (k, v) in &attrs {
                    if k == "src" || k == "data-rf-missing-img" || k == "data-rf-missing-reason" {
                        continue;
                    }
                    if let Some(val) = v {
                        out.push(' ');
                        out.push_str(k);
                        out.push_str("=\"");
                        out.push_str(&escape_html_attr(val));
                        out.push('"');
                    }
                }
                out.push('>');
            }
            ImgAction::Placeholder(reason) => {
                out.push_str("<img data-rf-missing-img=\"1\" data-rf-missing-reason=\"");
                out.push_str(reason);
                out.push('"');
                for (k, v) in &attrs {
                    if k == "src" || k == "data-rf-missing-img" || k == "data-rf-missing-reason" {
                        continue;
                    }
                    if let Some(val) = v {
                        out.push(' ');
                        out.push_str(k);
                        out.push_str("=\"");
                        out.push_str(&escape_html_attr(val));
                        out.push('"');
                    }
                }
                out.push('>');
            }
        }

        cursor = gt + 1;
    }

    out
}

/// Count how many missing-image placeholders (`data-rf-missing-img="1"`) appear in sanitized HTML.
pub fn count_missing_signature_images(html: &str) -> u32 {
    html.matches("data-rf-missing-img=\"1\"").count() as u32
}

/// Sanitize untrusted HTML for a RustyFox signature without resolving external files.
/// Preserves business signature tables, Word/Outlook simple `<style>` rules (inlined safely),
/// inline styles, fonts/colors, `http(s)`/`mailto:`/`tel:` links, and validated raster `data:` images;
/// converts remote/local/cid images into placeholders without fetching them.
/// Strictly idempotent: `sanitize_signature_html(sanitize_signature_html(x)) == sanitize_signature_html(x)`.
pub fn sanitize_signature_html(raw_html: &str) -> String {
    sanitize_signature_html_detailed(raw_html).html_body
}

/// Detailed version returning sanitized HTML, readable plaintext, missing-image count, and warnings.
pub fn sanitize_signature_html_detailed(raw_html: &str) -> SanitizedSignatureResult {
    sanitize_signature_html_internal(raw_html, None::<&mut fn(&str) -> LocalImageResolve>)
        .unwrap_or_default()
}

/// Sanitize and import an external HTML signature while resolving allowed local images through `resolver`.
pub fn import_signature_html_with_resolver<F>(
    raw_html: &str,
    mut resolver: F,
) -> SanitizedSignatureResult
where
    F: FnMut(&str) -> LocalImageResolve,
{
    sanitize_signature_html_internal(raw_html, Some(&mut resolver))
        .unwrap_or_default()
}

fn sanitize_signature_html_internal<F>(
    raw_html: &str,
    resolver: Option<&mut F>,
) -> Result<SanitizedSignatureResult, ()>
where
    F: FnMut(&str) -> LocalImageResolve,
{
    let mut warnings = Vec::new();
    let bounded = if raw_html.len() > MAX_SIGNATURE_HTML_TOTAL_BYTES {
        push_unique_warning(&mut warnings, "signature_html_truncated");
        let mut cut = MAX_SIGNATURE_HTML_TOTAL_BYTES;
        while cut > 0 && !raw_html.is_char_boundary(cut) {
            cut -= 1;
        }
        &raw_html[..cut]
    } else {
        raw_html
    };

    // Extract simple `<style>` rules from the full document (including `<head>`) BEFORE
    // extracting `<body>`, so Word/Outlook `<head><style>p.MsoNormal{...}</style></head>` works.
    let style_rules = extract_style_rules_from_document(bounded);
    let fragment = extract_html_body_fragment(bounded);
    let inlined = inline_simple_style_rules(fragment, &style_rules);
    let preprocessed = preprocess_signature_images(inlined.as_ref(), resolver, &mut warnings);
    let cleaned_ammonia = SIGNATURE_HTML_SANITIZER
        .clean(&preprocessed)
        .to_string()
        .trim()
        .to_string();
    let clean_html = scrub_output_styles(&cleaned_ammonia).trim().to_string();
    let missing_image_count = count_missing_signature_images(&clean_html);
    let text_body = signature_html_to_text(&clean_html);

    Ok(SanitizedSignatureResult {
        html_body: clean_html,
        text_body,
        missing_image_count,
        warnings,
    })
}

/// Convert signature HTML into clean, readable plain text:
/// - Preserves line breaks on `<br>`, `</p>`, `</div>`, `</tr>`, `</li>`, `</h1..6>`, `<hr>`.
/// - Separates non-empty sibling table cells (`<td>`/`<th>`) with ` | ` without gluing text
///   or leaving dangling separators after image-only cells.
/// - Decodes standard named and numeric HTML entities.
pub fn signature_html_to_text(html: &str) -> String {
    if html.trim().is_empty() {
        return String::new();
    }

    let mut lines: Vec<String> = Vec::new();
    let mut cur_line = String::new();
    let mut pending_cell_sep = false;

    let flush_line = |lines: &mut Vec<String>, cur_line: &mut String, pending_sep: &mut bool| {
        let trimmed = cur_line
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        cur_line.clear();
        *pending_sep = false;
        if trimmed.is_empty() {
            if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
                lines.push(String::new());
            }
        } else {
            lines.push(trimmed);
        }
    };

    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut skip_until_close: Option<&'static str> = None;

    while i < bytes.len() {
        if let Some(end_tag) = skip_until_close {
            let lower_rem = html.get(i..).unwrap_or("").to_ascii_lowercase();
            if let Some(rel) = lower_rem.find(end_tag) {
                i += rel + end_tag.len();
            } else {
                break;
            }
            skip_until_close = None;
            continue;
        }

        if bytes[i] == b'<' {
            if html.get(i..).is_some_and(|s| s.starts_with("<!--")) {
                if let Some(rel_end) = html.get(i + 4..).and_then(|s| s.find("-->")) {
                    i = i + 4 + rel_end + 3;
                    continue;
                } else {
                    break;
                }
            }
            let Some(gt) = find_tag_end(html, i) else {
                break;
            };
            let tag_inner = html.get(i + 1..gt).unwrap_or("").trim();
            let tag_name: String = tag_inner
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/')
                .to_ascii_lowercase();

            match tag_name.as_str() {
                "script" => skip_until_close = Some("</script>"),
                "style" => skip_until_close = Some("</style>"),
                "br" => {
                    flush_line(&mut lines, &mut cur_line, &mut pending_cell_sep);
                }
                "hr" => {
                    flush_line(&mut lines, &mut cur_line, &mut pending_cell_sep);
                    lines.push("--------------".to_string());
                }
                "/p" | "/div" | "/tr" | "/li" | "/blockquote" | "/pre" | "/h1" | "/h2" | "/h3"
                | "/h4" | "/h5" | "/h6" | "tr" => {
                    if !cur_line.trim().is_empty() {
                        flush_line(&mut lines, &mut cur_line, &mut pending_cell_sep);
                    } else {
                        pending_cell_sep = false;
                    }
                }
                "/td" | "/th" if !cur_line.trim().is_empty() => {
                    pending_cell_sep = true;
                }
                "p" | "div" | "li" | "table" if !cur_line.trim().is_empty() => {
                    flush_line(&mut lines, &mut cur_line, &mut pending_cell_sep);
                }
                _ => {}
            }
            i = gt + 1;
            continue;
        }

        let next_lt = html
            .get(i..)
            .and_then(|s| s.find('<'))
            .map(|rel| i + rel)
            .unwrap_or(html.len());
        let raw_text = html.get(i..next_lt).unwrap_or("");
        let decoded = decode_html_entities(raw_text);
        let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            if pending_cell_sep && !cur_line.trim().is_empty() {
                cur_line.push_str(" | ");
                pending_cell_sep = false;
            } else if !cur_line.is_empty()
                && !cur_line.ends_with(' ')
                && (raw_text.starts_with(char::is_whitespace) || raw_text.starts_with("&nbsp;"))
            {
                cur_line.push(' ');
            }
            cur_line.push_str(&collapsed);
            if raw_text.ends_with(char::is_whitespace) || raw_text.ends_with("&nbsp;") {
                cur_line.push(' ');
            }
        }
        i = next_lt;
    }

    if !cur_line.trim().is_empty() {
        flush_line(&mut lines, &mut cur_line, &mut pending_cell_sep);
    }

    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }

    lines.join("\n")
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(offset) = bytes[i + 1..(i + 13).min(bytes.len())]
                .iter()
                .position(|&b| b == b';')
            && let Some(entity) = input.get(i + 1..i + 1 + offset)
        {
            let rel_semi = offset + 1;
            let replacement: Option<Cow<'static, str>> = match entity {
                "nbsp" | "ensp" | "emsp" => Some(Cow::Borrowed(" ")),
                "amp" => Some(Cow::Borrowed("&")),
                "lt" => Some(Cow::Borrowed("<")),
                "gt" => Some(Cow::Borrowed(">")),
                "quot" => Some(Cow::Borrowed("\"")),
                "apos" | "#39" | "#x27" => Some(Cow::Borrowed("'")),
                "middot" => Some(Cow::Borrowed("·")),
                "bull" => Some(Cow::Borrowed("•")),
                "ndash" => Some(Cow::Borrowed("–")),
                "mdash" => Some(Cow::Borrowed("—")),
                "copy" => Some(Cow::Borrowed("©")),
                _ if starts_with_ascii_ci(entity, "#x") => entity
                    .get(2..)
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .and_then(char::from_u32)
                    .map(|c| Cow::Owned(c.to_string())),
                _ if entity.starts_with('#') => entity
                    .get(1..)
                    .and_then(|dec| dec.parse::<u32>().ok())
                    .and_then(char::from_u32)
                    .map(|c| Cow::Owned(c.to_string())),
                _ => None,
            };
            if let Some(rep) = replacement {
                out.push_str(&rep);
                i += rel_semi + 1;
                continue;
            }
        }
        let Some(ch) = input.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Parse a `file:///...` URI into a local filesystem path string on Windows/Unix.
/// Rejects remote/UNC hosts (`file://server/share/...`) and empty paths.
/// UTF-8 safe for arbitrary CJK / non-ASCII input.
pub fn parse_local_file_uri_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let after_scheme = strip_prefix_ascii_ci(trimmed, "file://")?;
    let path_part = if let Some(rest) = after_scheme.strip_prefix('/') {
        rest
    } else {
        strip_prefix_ascii_ci(after_scheme, "localhost/")?
    };
    let without_query = path_part.split(['?', '#']).next().unwrap_or("");
    let decoded = crate::html::percent_decode_cid(without_query);
    let clean = decoded.trim();
    if clean.is_empty() || clean.starts_with("\\\\") || clean.starts_with("//") {
        return None;
    }
    let normalized = clean
        .strip_prefix('/')
        .filter(|s| {
            let b = s.as_bytes();
            b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
        })
        .unwrap_or(clean);
    Some(normalized.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_valid_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, 2, 0, 0, 0]);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(b"IEND");
        out.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
        out
    }

    fn make_business_signature_fixture(logo_data_uri: &str) -> String {
        format!(
            r##"<table cellpadding="0" cellspacing="0" border="0" width="520" bgcolor="#ffffff" style="border-collapse: collapse; font-family: Arial, 'Microsoft YaHei', sans-serif; color: #222222;">
  <tr>
    <td width="136" valign="top" align="left" style="padding: 4px 14px 4px 0; border-right: 2px solid #b43a0a;">
      <img src="{logo_data_uri}" width="120" height="40" alt="Northstar Engineering" style="display: block; border: 0;" />
    </td>
    <td valign="top" style="padding-left: 14px;">
      <table cellpadding="0" cellspacing="0" border="0" width="100%">
        <tr>
          <td style="font-size: 15px; font-weight: bold; color: #111827; padding-bottom: 2px;">Lin Chen</td>
        </tr>
        <tr>
          <td style="font-size: 12px; color: #4b5563; padding-bottom: 6px;"><font face="Arial" size="2" color="#4b5563">Principal Systems Engineer · Northstar Process Ltd.</font></td>
        </tr>
        <tr>
          <td style="font-size: 12px; color: #374151;">
            <span>Tel: <a href="tel:+1-555-0142;ext=108">+1 555-0142</a></span>
          </td>
          <td style="font-size: 12px; color: #374151;">
            <a href="https://northstar.example.com" style="color: #0b63a8; text-decoration: none;">northstar.example.com</a>
          </td>
        </tr>
      </table>
    </td>
  </tr>
</table>"##
        )
    }

    #[test]
    fn preserves_business_nested_table_logo_styles_and_is_idempotent() {
        let png = make_valid_png(120, 40);
        let validated = validate_raster_image_bytes(&png).expect("valid png");
        assert_eq!(validated.mime, "image/png");
        assert_eq!((validated.width, validated.height), (120, 40));

        let raw = make_business_signature_fixture(&validated.data_uri);
        let res1 = sanitize_signature_html_detailed(&raw);
        assert_eq!(res1.missing_image_count, 0);
        assert!(res1.warnings.is_empty(), "unexpected warnings: {:?}", res1.warnings);

        assert!(res1.html_body.contains(r#"cellpadding="0""#));
        assert!(res1.html_body.contains(r#"cellspacing="0""#));
        assert!(res1.html_body.contains(r#"border="0""#));
        assert!(res1.html_body.contains(r##"bgcolor="#ffffff""##));
        assert!(res1.html_body.contains(r#"valign="top""#));
        assert!(res1.html_body.contains(r#"align="left""#));
        assert!(res1.html_body.contains(r#"width="120""#));
        assert!(res1.html_body.contains(r#"height="40""#));
        assert!(res1.html_body.contains("padding-left:14px") || res1.html_body.contains("padding-left: 14px"));
        assert!(res1.html_body.contains("border-right:2px solid #b43a0a") || res1.html_body.contains("border-right: 2px solid #b43a0a"));
        assert!(res1.html_body.contains(&validated.data_uri));
        assert!(res1.html_body.contains("https://northstar.example.com"));
        assert!(res1.html_body.contains(r#"href="tel:+1-555-0142;ext=108""#));

        assert!(res1.text_body.contains("Lin Chen\n"));
        assert!(res1.text_body.contains("Tel: +1 555-0142 | northstar.example.com"));
        assert!(!res1.text_body.contains("Tel: +1 555-0142northstar.example.com"));

        let res2 = sanitize_signature_html_detailed(&res1.html_body);
        assert_eq!(res1.html_body, res2.html_body);
        assert_eq!(res1.text_body, res2.text_body);
    }

    #[test]
    fn utf8_cjk_single_letter_tags_and_chinese_paths_never_panic() {
        assert_eq!(sanitize_signature_html("<b>张三</b>"), "<b>张三</b>");
        assert_eq!(sanitize_signature_html("<p>张三</p>"), "<p>张三</p>");
        assert_eq!(sanitize_signature_html("<i>测试🎉</i>"), "<i>测试🎉</i>");
        assert_eq!(parse_local_file_uri_path("签名图.png"), None);
        assert_eq!(parse_local_file_uri_path("签名.files/图片1.png"), None);
        assert_eq!(
            parse_local_file_uri_path("file:///C:/Users/demo/%E7%AD%BE%E5%90%8D/logo.png").as_deref(),
            Some("C:/Users/demo/签名/logo.png")
        );
        assert_eq!(
            validate_raster_data_uri("签名数据"),
            Err(ImageValidationError::UnsupportedFormat)
        );
        let png = make_valid_png(48, 24);
        let res = import_signature_html_with_resolver(
            r#"<p>林晨</p><img src="签名.files/图片1.png" width="48" height="24" alt="中文标志">"#,
            |src| {
                if src == "签名.files/图片1.png" {
                    LocalImageResolve::Bytes(png.clone())
                } else {
                    LocalImageResolve::Missing
                }
            },
        );
        assert!(res.html_body.contains("林晨"));
        assert!(res.html_body.contains("data:image/png;base64,"));
        assert_eq!(res.missing_image_count, 0);
    }

    #[test]
    fn blocks_css_escape_comment_and_case_bypass_variants() {
        let payloads = [
            r#"<p style="background: \75rl(https://t.example.com/x); color: #112233;">A</p>"#,
            r#"<p style="background: \000075\000072\00006c(https://t.example.com/x); color: #112233;">B</p>"#,
            r#"<p style="background: u/**/rl(https://t.example.com/x); color: #112233;">C</p>"#,
            r#"<p style="background: U\52 L(https://t.example.com/x); color: #112233;">D</p>"#,
            r#"<p style="background-image: URL( https://t.example.com/x ); color: #112233;">E</p>"#,
            r#"<p style="background: url(data:image/png;base64,AAA); color: #112233;">F</p>"#,
            r#"<style>p.evil { background: \75rl(https://t.example.com/from-style); color: #112233; }</style><p class="evil">G</p>"#,
            r#"<style>p.evil2 { background: u/**/rl(https://t.example.com/from-style2); font-size: 12px; }</style><p class="evil2">H</p>"#,
        ];
        for raw in payloads {
            let clean = sanitize_signature_html(raw);
            let lower = clean.to_ascii_lowercase();
            assert!(!lower.contains("url("), "url( leaked for {raw} -> {clean}");
            assert!(!lower.contains("t.example.com"), "host leaked for {raw} -> {clean}");
            assert!(
                lower.contains("color") || lower.contains("font-size"),
                "safe sibling property should remain: {clean}"
            );
            assert_eq!(clean, sanitize_signature_html(&clean));
        }
    }

    #[test]
    fn inlines_word_and_outlook_head_style_rules_with_precedence_and_security() {
        // 1. Minimal MsoNormal reproduction from review
        let minimal = "<style>p.MsoNormal{margin:0cm;font-size:10pt}</style><p class=MsoNormal>Lin</p>";
        let clean_min = sanitize_signature_html(minimal);
        assert!(clean_min.contains("margin:0cm") || clean_min.contains("margin: 0cm"), "got {clean_min}");
        assert!(clean_min.contains("font-size:10pt") || clean_min.contains("font-size: 10pt"), "got {clean_min}");
        assert!(!clean_min.contains("MsoNormal"), "class should be stripped: {clean_min}");
        assert_eq!(clean_min, sanitize_signature_html(&clean_min));

        // 2. Full Word/Outlook HTML with <head><style><!-- ... --></style></head>, @font-face, inline override, and malicious CSS
        let word_doc = r##"<html><head><style>
<!--
@font-face { font-family: "Calibri"; }
@media (max-width: 600px) { .MsoNormal { color: #ff0000; } }
p { color: #666666; line-height: 1.4; }
.MsoNormal { margin: 0cm; font-size: 10.5pt; font-family: Calibri, Arial, sans-serif; mso-pagination: widow-orphan; }
p.MsoNormal, div.MsoNormal { color: #1f4e79; background: \75rl(https://evil.example.com/px.gif); }
p.MsoNormal:hover { color: #00ff00; }
table td.complex > p { color: #990000; }
-->
</style></head>
<body>
<p class="MsoNormal">Lin Chen<o:p></o:p></p>
<p class="MsoNormal" style="font-size: 14pt; color: #b43a0a;">Principal Systems Engineer</p>
</body></html>"##;
        let clean_word = sanitize_signature_html(word_doc);
        assert!(!clean_word.contains("<style"));
        assert!(!clean_word.contains("evil.example.com"));
        assert!(!clean_word.contains("mso-pagination"));
        assert!(!clean_word.contains("#00ff00"), "pseudo-class must be ignored");
        assert!(!clean_word.contains("#ff0000"), "@media rule must be ignored");
        assert!(clean_word.contains("margin:0cm") || clean_word.contains("margin: 0cm"), "got {clean_word}");
        assert!(clean_word.contains("font-size:10.5pt") || clean_word.contains("font-size: 10.5pt"), "got {clean_word}");
        assert!(clean_word.contains("#1f4e79"), "tag.class overrides tag rule: {clean_word}");
        assert!(clean_word.contains("font-size:14pt") || clean_word.contains("font-size: 14pt"), "inline style must win: {clean_word}");
        assert!(clean_word.contains("#b43a0a"), "inline color must win: {clean_word}");
        assert_eq!(clean_word, sanitize_signature_html(&clean_word));
    }

    #[test]
    fn allows_safe_tel_links_and_blocks_unsafe_tel_payloads() {
        assert!(is_safe_tel_href("tel:+15550142"));
        assert!(is_safe_tel_href("TEL:+86 (10) 5555-0100;ext=808"));
        assert!(is_safe_tel_href("tel:+1-555-0142,102"));
        assert!(!is_safe_tel_href("tel:"));
        assert!(!is_safe_tel_href("tel:---"));
        assert!(!is_safe_tel_href("tel:javascript:alert(1)"));
        assert!(!is_safe_tel_href("tel:+1555<script>"));

        let html = r#"<a href="tel:+15550142">Call</a><a href="tel:javascript:alert(1)">Bad</a>"#;
        let clean = sanitize_signature_html(html);
        assert!(clean.contains(r#"href="tel:+15550142""#), "tel href must survive: {clean}");
        assert!(!clean.contains("javascript:"), "bad tel must be stripped: {clean}");
    }

    #[test]
    fn cleans_outlook_word_and_thunderbird_signature_fixtures() {
        let png = make_valid_png(96, 32);
        let logo = validate_raster_image_bytes(&png).unwrap().data_uri;

        let outlook_html = format!(
            r##"<html><head><style>.MsoNormal {{ mso-style-name: Normal; margin: 0cm; font-size: 10pt; }}</style></head>
<body>
<!--[if gte mso 9]><xml><o:OfficeDocumentSettings></o:OfficeDocumentSettings></xml><![endif]-->
<table class="MsoTableGrid" cellpadding="0" cellspacing="0" border="0" style="mso-table-lspace:0pt; border-collapse:collapse;">
  <tr>
    <td style="padding: 6px; mso-padding-alt: 0cm 5.4pt;">
      <p class="MsoNormal" style="font-family:Calibri, sans-serif; color:#1f4e79;"><b>Alex Rivera</b><o:p></o:p></p>
      <p class="MsoNormal" style="font-size:11px; color:#595959;">Operations Lead · Beacon Energy<o:p></o:p></p>
      <img src="{logo}" width="96" height="32" alt="Beacon">
    </td>
  </tr>
</table>
</body></html>"##
        );
        let out_res = sanitize_signature_html_detailed(&outlook_html);
        assert!(!out_res.html_body.contains("MsoNormal"));
        assert!(!out_res.html_body.contains("MsoTableGrid"));
        assert!(!out_res.html_body.contains("<o:p"));
        assert!(!out_res.html_body.contains("mso-table-lspace"));
        assert!(!out_res.html_body.contains("OfficeDocumentSettings"));
        assert!(out_res.html_body.contains("margin:0cm") || out_res.html_body.contains("margin: 0cm"));
        assert!(out_res.html_body.contains("Alex Rivera"));
        assert!(out_res.html_body.contains("color:#1f4e79") || out_res.html_body.contains("color: #1f4e79"));
        assert!(out_res.html_body.contains(&logo));
        assert_eq!(out_res.html_body, sanitize_signature_html(&out_res.html_body));

        let tb_html = format!(
            r##"<div class="moz-signature" id="tb-sig">-- <br><table cellpadding="2" cellspacing="0"><tr><td><img src="{logo}" width="96" height="32"></td><td style="padding-left:8px; color:#2b2b2b;"><b>Morgan Patel</b><br><a href="mailto:morgan@beacon.example.com">morgan@beacon.example.com</a></td></tr></table></div>"##
        );
        let tb_res = sanitize_signature_html_detailed(&tb_html);
        assert!(!tb_res.html_body.contains("moz-signature"));
        assert!(!tb_res.html_body.contains("id=\"tb-sig\""));
        assert!(tb_res.html_body.contains("Morgan Patel"));
        assert!(tb_res.html_body.contains("mailto:morgan@beacon.example.com"));
        assert!(tb_res.html_body.contains(&logo));
        assert_eq!(tb_res.html_body, sanitize_signature_html(&tb_res.html_body));
    }

    #[test]
    fn converts_unreadable_images_to_placeholders_and_blocks_malicious_payloads() {
        let hostile = r##"
<div onclick="alert(1)" style="background: url(https://tracker.example.com/bg.png); color: #123456; padding-left: 8px;">
  <script>alert('xss')</script>
  <iframe src="https://evil.example.com"></iframe>
  <object data="x.swf"></object>
  <form action="https://phish.example.com"><input type="password"></form>
  <svg onload="alert(2)"><circle r="10"/></svg>
  <a href="javascript:alert(3)">BadLink</a>
  <a href="file:///C:/Windows/win.ini">FileLink</a>
  <a href="https://safe.example.com">SafeLink</a>
  <img src="https://cdn.example.com/logo.png" width="140" height="44" alt="Remote Logo" style="display:block;">
  <img src="file:///C:/Users/demo/logo.png" width="80" height="30" alt="Local Logo">
  <img src="cid:missing@old.example.com" width="60" height="20" alt="CID Logo">
  <img src="data:image/svg+xml;base64,PHN2ZyBvbmxvYWQ9ImFsZXJ0KDEpIi8+" width="50" height="50">
  <img src="data:image/png;base64,PHN2Zz48L3N2Zz4=" width="50" height="50">
  <img src="javascript:alert(4)">
</div>
"##;
        let res = sanitize_signature_html_detailed(hostile);
        let lower = res.html_body.to_ascii_lowercase();
        assert!(!lower.contains("<script"));
        assert!(!lower.contains("<iframe"));
        assert!(!lower.contains("<object"));
        assert!(!lower.contains("<form"));
        assert!(!lower.contains("<svg"));
        assert!(!lower.contains("onclick"));
        assert!(!lower.contains("javascript:"));
        assert!(!lower.contains("file:///"));
        assert!(!lower.contains("tracker.example.com"));
        assert!(!lower.contains("cdn.example.com"));
        assert!(!lower.contains("image/svg+xml"));
        assert!(!lower.contains("phsn2zz4"));

        assert!(res.html_body.contains("https://safe.example.com"));
        assert!(res.html_body.contains("color:#123456") || res.html_body.contains("color: #123456"));
        assert!(res.html_body.contains("padding-left:8px") || res.html_body.contains("padding-left: 8px"));

        assert_eq!(res.missing_image_count, 3);
        assert!(res.html_body.contains(r#"data-rf-missing-reason="remote""#));
        assert!(res.html_body.contains(r#"data-rf-missing-reason="local""#));
        assert!(res.html_body.contains(r#"data-rf-missing-reason="cid""#));
        assert!(res.html_body.contains(r#"width="140""#));
        assert!(res.html_body.contains(r#"height="44""#));
        assert_eq!(res.html_body, sanitize_signature_html(&res.html_body));
    }

    #[test]
    fn rejects_oversized_and_bad_dimension_images() {
        let too_big = vec![0u8; MAX_SIGNATURE_IMAGE_BYTES + 1];
        assert_eq!(validate_raster_image_bytes(&too_big), Err(ImageValidationError::TooLarge));

        let huge_dim = make_valid_png(5000, 100);
        assert_eq!(
            validate_raster_image_bytes(&huge_dim),
            Err(ImageValidationError::InvalidDimensions)
        );

        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        assert_eq!(
            validate_raster_image_bytes(svg),
            Err(ImageValidationError::UnsupportedFormat)
        );
    }

    #[test]
    fn import_with_resolver_inlines_allowed_and_marks_blocked_or_missing() {
        let png = make_valid_png(64, 24);
        let html = r#"<table><tr><td><img src="logo.png" width="64" height="24"></td><td><img src="../secret.png" width="32" height="32"></td></tr></table>"#;
        let res = import_signature_html_with_resolver(html, |src| match src {
            "logo.png" => LocalImageResolve::Bytes(png.clone()),
            "../secret.png" => LocalImageResolve::BlockedPath,
            _ => LocalImageResolve::Missing,
        });
        assert!(res.html_body.contains("data:image/png;base64,"));
        assert_eq!(res.missing_image_count, 1);
        assert!(res.warnings.iter().any(|w| w == "blocked_unsafe_image_path"));
    }

    proptest::proptest! {
        #[test]
        fn prop_signature_sanitizer_and_helpers_never_panic_and_are_idempotent(
            s1 in "[\\x00-\\x7f\\u{4e00}-\\u{4e30}\\u{1f600}-\\u{1f610}]{0,48}",
            s2 in "[a-zA-Z0-9<>\"'=/;:., \\\\\\u{4e00}-\\u{4e20}\\u{1f4e7}]{0,48}",
            tag in proptest::sample::select(vec!["b", "p", "i", "a", "td", "div", "img", "style", "span"]),
        ) {
            let mixed = format!(
                "<style>{tag}.c{{margin:0cm;color:#123456;background:{s1}}}</style><{tag} class=\"c\" style=\"color:#222;{s2}\">{s1}</{tag}><img src=\"{s2}\">{s2}"
            );
            let r1 = sanitize_signature_html_detailed(&mixed);
            let r2 = sanitize_signature_html_detailed(&r1.html_body);
            proptest::prop_assert_eq!(&r1.html_body, &r2.html_body);
            let lower = r1.html_body.to_ascii_lowercase();
            proptest::prop_assert!(!lower.contains("<script"));
            proptest::prop_assert!(!lower.contains("url("));

            let _ = signature_html_to_text(&mixed);
            let _ = extract_html_body_fragment(&mixed);
            let _ = validate_raster_data_uri(&s1);
            if let Some(local) = parse_local_file_uri_path(&s2) {
                proptest::prop_assert!(!local.starts_with("\\\\"));
            }
        }
    }

    #[test]
    fn decode_html_entities_scales_linearly_on_unterminated_ampersands() {
        // Verify entity boundary behavior first (max 12 bytes from `&` to `;` inclusive).
        assert_eq!(decode_html_entities("&amp;&nbsp;&#x4e2d;&copy;"), "& \u{4e2d}©");
        assert_eq!(decode_html_entities("a&b;c&12345678901;d&123456789012;e"), "a&b;c&12345678901;d&123456789012;e");
        // UTF-8 multi-byte characters right after `&` must never split a codepoint boundary.
        assert_eq!(decode_html_entities("&中文测试内容;"), "&中文测试内容;");
        assert_eq!(decode_html_entities("&😀😀😀😀"), "&😀😀😀😀");

        // Multi-scale timing check: scaling input 6x must remain linear and well bounded.
        let sizes = [20_000usize, 60_000, 120_000];
        let mut durations = Vec::with_capacity(sizes.len());
        for &n in &sizes {
            let input = "&".repeat(n);
            let start = std::time::Instant::now();
            let out = decode_html_entities(&input);
            let elapsed = start.elapsed();
            assert_eq!(out.len(), n);
            durations.push(elapsed);
        }
        // Floor denominator at 5ms to avoid scheduler jitter when O(N) runs in <1ms;
        // quadratic scanning on 120k `&` exceeds both the ratio and the 250ms budget.
        let t_small = durations[0].as_secs_f64().max(0.005);
        let t_large = durations[2].as_secs_f64();
        assert!(
            durations[2] < std::time::Duration::from_millis(250) && (t_large / t_small) < 10.0,
            "decode_html_entities scaling exceeded linear bound: sizes={sizes:?}, durations={durations:?}"
        );
    }
}

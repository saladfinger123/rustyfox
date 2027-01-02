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

/// Inspect raw image bytes by magic header, verify raster format (PNG/JPEG/GIF/WebP/BMP),
/// reject SVG/XML/HTML or malformed payloads, and check byte size & pixel bounds.
pub fn validate_raster_image_bytes(bytes: &[u8]) -> Result<ValidatedRasterImage, ImageValidationError> {
    if bytes.is_empty() {
        return Err(ImageValidationError::UnsupportedFormat);
    }
    if bytes.len() > MAX_SIGNATURE_IMAGE_BYTES {
        return Err(ImageValidationError::TooLarge);
    }

    // Explicitly reject text/XML/SVG/HTML disguises up front.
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
    // PNG: 8-byte signature + IHDR chunk
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some(("image/png", w, h));
    }

    // GIF87a / GIF89a
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return Some(("image/gif", w, h));
    }

    // JPEG: SOI (FF D8) followed by marker segments until SOF*
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        if let Some((w, h)) = parse_jpeg_dimensions(bytes) {
            return Some(("image/jpeg", w, h));
        }
        return None;
    }

    // WebP: RIFF .... WEBP (VP8 / VP8L / VP8X)
    if bytes.len() >= 16 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        if let Some((w, h)) = parse_webp_dimensions(bytes) {
            return Some(("image/webp", w, h));
        }
        return None;
    }

    // BMP: "BM" + DIB header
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
        // Standalone markers without length field
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        // EOI or Start of Scan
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
    let Some(rest) = trimmed
        .strip_prefix("data:")
        .or_else(|| {
            if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("data:") {
                Some(&trimmed[5..])
            } else {
                None
            }
        })
    else {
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
    // Bound encoded length before decoding to avoid memory spikes (~4/3 ratio + whitespace).
    let compact: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.len() > (MAX_SIGNATURE_IMAGE_BYTES * 4) / 3 + 16 {
        return Err(ImageValidationError::TooLarge);
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .map_err(|_| ImageValidationError::UnsupportedFormat)?;
    validate_raster_image_bytes(&decoded)
}

fn is_safe_signature_style_value(raw_style: &str) -> String {
    let mut kept = Vec::new();
    for decl in raw_style.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        // Block ALL CSS url(), expression(), javascript:, vbscript:, file:, UNC paths,
        // -moz-binding, behavior, image-set, and @import in signature inline styles.
        if lower.contains("url(")
            || lower.contains("expression(")
            || lower.contains("javascript:")
            || lower.contains("vbscript:")
            || lower.contains("file:")
            || lower.contains("-moz-binding")
            || lower.contains("behavior:")
            || lower.contains("image-set(")
            || lower.contains("@import")
            || lower.contains("\\\\")
        {
            continue;
        }
        kept.push(trimmed);
    }
    kept.join("; ")
}

fn is_allowed_signature_data_uri_prefix(src: &str) -> bool {
    let lower = src.trim().to_ascii_lowercase();
    lower.starts_with("data:image/png;base64,")
        || lower.starts_with("data:image/jpeg;base64,")
        || lower.starts_with("data:image/gif;base64,")
        || lower.starts_with("data:image/webp;base64,")
        || lower.starts_with("data:image/bmp;base64,")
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
    url_schemes.insert("data");
    builder.url_schemes(url_schemes);

    // Strip dangerous/non-signature tags (including their inner content for active/style tags).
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

    // Explicitly omit `class` and `id` so client-specific classes (`moz-signature`, `MsoNormal`)
    // and app-internal IDs never leak into stored or sent signatures.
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

    builder.filter_style_properties(HashSet::from([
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
    ]));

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
            let lower = value.trim().to_ascii_lowercase();
            if lower.starts_with("http://")
                || lower.starts_with("https://")
                || lower.starts_with("mailto:")
            {
                return Some(Cow::Borrowed(value.trim()));
            }
            return None;
        }
        let lower_val = value.trim().to_ascii_lowercase();
        if lower_val.starts_with("javascript:")
            || lower_val.starts_with("vbscript:")
            || lower_val.starts_with("file:")
            || lower_val.starts_with("\\\\")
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
    let Some(open_gt_rel) = lower[body_open..].find('>') else {
        return raw_html;
    };
    let start = body_open + open_gt_rel + 1;
    let end = lower[start..]
        .rfind("</body>")
        .map(|rel| start + rel)
        .unwrap_or(raw_html.len());
    &raw_html[start..end]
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
    // Inspect ASCII head for `<meta ... charset=...>`
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    if let Some(pos) = head.find("charset=") {
        let after = &head[pos + 8..];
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
    // Fallback to GB18030 (common for Chinese Windows Word/Outlook HTML exports)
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

/// Parse HTML tag attributes from the slice inside `<img ...>`.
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
        let name = inner[name_start..i].to_ascii_lowercase();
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
                let slice = &inner[val_start..i];
                if i < bytes.len() && bytes[i] == quote {
                    i += 1;
                }
                unescape_html_attr(slice)
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                unescape_html_attr(&inner[val_start..i])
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
        let Some(rel_lt) = raw_html[cursor..].find('<') else {
            out.push_str(&raw_html[cursor..]);
            break;
        };
        let lt = cursor + rel_lt;
        out.push_str(&raw_html[cursor..lt]);

        // Skip HTML comments verbatim (ammonia strips them safely).
        if raw_html[lt..].starts_with("<!--") {
            if let Some(rel_end) = raw_html[lt + 4..].find("-->") {
                let end = lt + 4 + rel_end + 3;
                out.push_str(&raw_html[lt..end]);
                cursor = end;
                continue;
            } else {
                out.push_str(&raw_html[lt..]);
                break;
            }
        }

        // Check if this tag is `<img` followed by whitespace, `/`, or `>`.
        let is_img = lt + 4 <= bytes.len()
            && raw_html[lt + 1..lt + 4].eq_ignore_ascii_case("img")
            && (lt + 4 == bytes.len()
                || matches!(bytes[lt + 4], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'));

        if !is_img {
            out.push('<');
            cursor = lt + 1;
            continue;
        }

        let Some(gt) = find_tag_end(raw_html, lt) else {
            out.push_str(&raw_html[lt..]);
            break;
        };

        let attr_slice = &raw_html[lt + 4..gt];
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
                let lower = src.to_ascii_lowercase();
                if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
                    push_unique_warning(warnings, "blocked_unsafe_image");
                    ImgAction::Drop
                } else if lower.starts_with("data:") {
                    if lower.starts_with("data:image/svg")
                        || lower.starts_with("data:text/")
                        || lower.starts_with("data:application/")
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
                } else if lower.starts_with("http://")
                    || lower.starts_with("https://")
                    || lower.starts_with("//")
                {
                    push_unique_warning(warnings, "remote_image_placeholder");
                    ImgAction::Placeholder("remote")
                } else if lower.starts_with("cid:") {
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
/// Preserves business signature tables, inline styles, fonts/colors, links, and validated raster
/// `data:` images; converts remote/local/cid images into placeholders without fetching them.
/// Strictly idempotent: `sanitize_signature_html(sanitize_signature_html(x)) == sanitize_signature_html(x)`.
pub fn sanitize_signature_html(raw_html: &str) -> String {
    sanitize_signature_html_detailed(raw_html).html_body
}

/// Detailed version returning sanitized HTML, readable plaintext, missing-image count, and warnings.
pub fn sanitize_signature_html_detailed(raw_html: &str) -> SanitizedSignatureResult {
    let mut dummy = |_: &str| LocalImageResolve::Missing;
    sanitize_signature_html_internal(raw_html, None::<&mut fn(&str) -> LocalImageResolve>)
        .unwrap_or_else(|_| {
            let _ = &mut dummy;
            SanitizedSignatureResult::default()
        })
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

    let fragment = extract_html_body_fragment(bounded);
    let preprocessed = preprocess_signature_images(fragment, resolver, &mut warnings);
    let clean_html = SIGNATURE_HTML_SANITIZER
        .clean(&preprocessed)
        .to_string()
        .trim()
        .to_string();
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
            let lower_rem = html[i..].to_ascii_lowercase();
            if let Some(rel) = lower_rem.find(end_tag) {
                i += rel + end_tag.len();
            } else {
                break;
            }
            skip_until_close = None;
            continue;
        }

        if bytes[i] == b'<' {
            if html[i..].starts_with("<!--") {
                if let Some(rel_end) = html[i + 4..].find("-->") {
                    i = i + 4 + rel_end + 3;
                    continue;
                } else {
                    break;
                }
            }
            let Some(gt) = find_tag_end(html, i) else {
                break;
            };
            let tag_inner = html[i + 1..gt].trim();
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
                "/td" | "/th" => {
                    if !cur_line.trim().is_empty() {
                        pending_cell_sep = true;
                    }
                }
                "p" | "div" | "li" | "table" => {
                    if !cur_line.trim().is_empty() {
                        flush_line(&mut lines, &mut cur_line, &mut pending_cell_sep);
                    }
                }
                _ => {}
            }
            i = gt + 1;
            continue;
        }

        // Accumulate text until next `<`
        let next_lt = html[i..].find('<').map(|rel| i + rel).unwrap_or(html.len());
        let raw_text = &html[i..next_lt];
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

    // Trim leading/trailing empty lines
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
            && let Some(rel_semi) = input[i..].find(';')
            && rel_semi <= 12
        {
            let entity = &input[i + 1..i + rel_semi];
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
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| Cow::Owned(c.to_string()))
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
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
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Parse a `file:///...` URI into a local filesystem path string on Windows/Unix.
/// Rejects remote/UNC hosts (`file://server/share/...`) and empty paths.
pub fn parse_local_file_uri_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("file://") {
        return None;
    }
    let after_scheme = &trimmed[7..];
    // Reject UNC / non-localhost hostnames (`file://host/share`).
    let path_part = if let Some(rest) = after_scheme.strip_prefix('/') {
        rest
    } else if after_scheme.len() >= 10
        && after_scheme[..10].eq_ignore_ascii_case("localhost/")
    {
        &after_scheme[10..]
    } else {
        return None;
    };
    let without_query = path_part.split(['?', '#']).next().unwrap_or("");
    let decoded = crate::html::percent_decode_cid(without_query);
    let clean = decoded.trim();
    if clean.is_empty() || clean.starts_with("\\\\") || clean.starts_with("//") {
        return None;
    }
    // Windows drive form: `/C:/dir/logo.png` or `C:/dir/logo.png`
    let normalized = clean.strip_prefix('/').filter(|s| {
        let b = s.as_bytes();
        b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
    }).unwrap_or(clean);
    Some(normalized.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid PNG of `(width, height)` for deterministic testing (no external assets).
    fn make_valid_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        // IHDR chunk (length 13)
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
        out.extend_from_slice(&[0, 0, 0, 0]); // dummy CRC (header parser checks signature + IHDR)
        // IEND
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
            <span>Tel: +1 555-0142</span>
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

        // Layout table & Outlook attributes preserved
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

        // Plaintext conversion separates cells and preserves lines cleanly
        assert!(res1.text_body.contains("Lin Chen\n"));
        assert!(res1.text_body.contains("Tel: +1 555-0142 | northstar.example.com"));
        assert!(!res1.text_body.contains("Tel: +1 555-0142northstar.example.com"));

        // Strict idempotency: re-sanitizing produces exact byte-identical output
        let res2 = sanitize_signature_html_detailed(&res1.html_body);
        assert_eq!(res1.html_body, res2.html_body);
        assert_eq!(res1.text_body, res2.text_body);
    }

    #[test]
    fn cleans_outlook_word_and_thunderbird_signature_fixtures() {
        let png = make_valid_png(96, 32);
        let logo = validate_raster_image_bytes(&png).unwrap().data_uri;

        // Outlook/Word fixture with mso- styles, <o:p>, conditional comments
        let outlook_html = format!(
            r##"<html><head><style>.MsoNormal {{ mso-style-name: Normal; }}</style></head>
<body>
<!--[if gte mso 9]><xml><o:OfficeDocumentSettings></o:OfficeDocumentSettings></xml><![endif]-->
<table class="MsoTableGrid" cellpadding="0" cellspacing="0" border="0" style="mso-table-lspace:0pt; border-collapse:collapse;">
  <tr>
    <td style="padding: 6px; mso-padding-alt: 0cm 5.4pt;">
      <p class="MsoNormal" style="margin:0; font-family:Calibri, sans-serif; color:#1f4e79;"><b>Alex Rivera</b><o:p></o:p></p>
      <p class="MsoNormal" style="margin:0; font-size:11px; color:#595959;">Operations Lead · Beacon Energy<o:p></o:p></p>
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
        assert!(out_res.html_body.contains("Alex Rivera"));
        assert!(out_res.html_body.contains("color:#1f4e79") || out_res.html_body.contains("color: #1f4e79"));
        assert!(out_res.html_body.contains(&logo));
        assert_eq!(out_res.html_body, sanitize_signature_html(&out_res.html_body));

        // Thunderbird fixture with moz-signature class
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

        // Safe link & styles remain
        assert!(res.html_body.contains("https://safe.example.com"));
        assert!(res.html_body.contains("color:#123456") || res.html_body.contains("color: #123456"));
        assert!(res.html_body.contains("padding-left:8px") || res.html_body.contains("padding-left: 8px"));

        // Exactly 3 missing-image placeholders (remote + local + cid), preserving dimensions
        assert_eq!(res.missing_image_count, 3);
        assert!(res.html_body.contains(r#"data-rf-missing-reason="remote""#));
        assert!(res.html_body.contains(r#"data-rf-missing-reason="local""#));
        assert!(res.html_body.contains(r#"data-rf-missing-reason="cid""#));
        assert!(res.html_body.contains(r#"width="140""#));
        assert!(res.html_body.contains(r#"height="44""#));

        // Idempotent even with placeholders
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
}

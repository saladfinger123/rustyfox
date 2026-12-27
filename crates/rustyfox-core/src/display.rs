use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{html::sanitize_email_html, model::MessageDetail};

/// Which MIME body representation is shown to the user and returned as the primary display text.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum BodySource {
    Html,
    Text,
}

/// Unified display-text extraction result shared by MCP tools/resources, CLI, and forward quoting.
///
/// NOTE: `hidden_text_present` detects elements explicitly hidden via CSS (`display:none`,
/// `visibility:hidden|collapse`, `font-size:0`, `opacity:0`, `mso-hide:all`, zero-dimension
/// `overflow:hidden`, or the HTML `hidden` attribute). It does NOT claim to detect all visual
/// obfuscation techniques such as white-on-white text or off-screen positioning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayTextResult {
    pub text: String,
    pub body_source: BodySource,
    pub body_parts_differ: bool,
    pub hidden_text_present: bool,
    pub alternative_text: Option<String>,
}

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const BLOCK_TAGS: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "dd", "div", "dl", "dt", "figcaption",
    "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "li", "main", "nav",
    "ol", "p", "pre", "section", "table", "tbody", "tfoot", "thead", "tr", "ul",
];

const CELL_TAGS: &[&str] = &["td", "th"];

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            let search_end = (i + 16).min(bytes.len());
            if let Some(rel_semi) = bytes[i + 1..search_end].iter().position(|&b| b == b';') {
                let entity = &input[i + 1..i + 1 + rel_semi];
                if let Some(decoded) = decode_single_entity(entity) {
                    out.push_str(&decoded);
                    i = i + 1 + rel_semi + 1;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    if let Some(num) = entity.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        if code == 0 {
            return None;
        }
        return char::from_u32(code).map(|c| c.to_string());
    }
    let mapped = match entity {
        "amp" | "AMP" => "&",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "quot" | "QUOT" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "ensp" | "emsp" | "thinsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "copy" | "COPY" => "©",
        "reg" | "REG" => "®",
        "trade" => "™",
        "bull" => "•",
        "middot" => "·",
        "laquo" => "«",
        "raquo" => "»",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "yen" => "¥",
        "euro" => "€",
        "pound" => "£",
        "times" => "×",
        "divide" => "÷",
        "shy" | "zwj" | "zwnj" => "",
        _ => return None,
    };
    Some(mapped.to_string())
}

fn parse_css_numeric_zero(raw_val: &str) -> bool {
    let val = raw_val
        .split('!')
        .next()
        .unwrap_or(raw_val)
        .trim()
        .to_ascii_lowercase();
    if val.is_empty() {
        return false;
    }
    let num_end = val
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '+' || c == '-'))
        .unwrap_or(val.len());
    if num_end == 0 {
        return false;
    }
    let unit = val[num_end..].trim();
    if !matches!(
        unit,
        "" | "px" | "pt" | "em" | "rem" | "%" | "ex" | "ch" | "cm" | "mm" | "in" | "pc" | "vw" | "vh"
    ) {
        return false;
    }
    val[..num_end]
        .parse::<f64>()
        .is_ok_and(|n| n.is_finite() && n == 0.0)
}

fn strip_css_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("*/") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn style_hides_element(raw_style: &str) -> bool {
    let clean = strip_css_comments(raw_style);
    let mut overflow_hidden = false;
    let mut zero_box = false;

    for decl in clean.split(';') {
        let Some((prop_raw, val_raw)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop_raw.trim().to_ascii_lowercase();
        let val_clean = val_raw
            .split('!')
            .next()
            .unwrap_or(val_raw)
            .trim()
            .to_ascii_lowercase();

        match prop.as_str() {
            "display" if val_clean == "none" => return true,
            "visibility" if matches!(val_clean.as_str(), "hidden" | "collapse") => return true,
            "mso-hide" if val_clean == "all" => return true,
            "font-size" | "opacity" if parse_css_numeric_zero(&val_clean) => return true,
            "overflow" | "overflow-x" | "overflow-y" if val_clean == "hidden" => {
                overflow_hidden = true;
            }
            "max-height" | "height" | "max-width" | "width" if parse_css_numeric_zero(&val_clean) => {
                zero_box = true;
            }
            _ => {}
        }
    }
    overflow_hidden && zero_box
}

/// Extract attributes from an opening tag slice (after the tag name).
fn open_tag_is_hidden(attrs_raw: &str) -> bool {
    let bytes = attrs_raw.as_bytes();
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
        {
            i += 1;
        }
        let attr_name = &attrs_raw[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut attr_val: Option<String> = None;
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                attr_val = Some(decode_html_entities(&attrs_raw[val_start..i]));
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                attr_val = Some(decode_html_entities(&attrs_raw[val_start..i]));
            }
        }
        if attr_name.eq_ignore_ascii_case("hidden") {
            return true;
        }
        if attr_name.eq_ignore_ascii_case("style")
            && let Some(ref style) = attr_val
            && style_hides_element(style)
        {
            return true;
        }
    }
    false
}

fn find_tag_close(html: &str, open_idx: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = open_idx + 1;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn push_newline(out: &mut String) {
    while out.ends_with(' ') || out.ends_with('\t') {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn push_paragraph_break(out: &mut String) {
    while out.ends_with(' ') || out.ends_with('\t') {
        out.pop();
    }
    if out.is_empty() {
        return;
    }
    if !out.ends_with("\n\n") {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
}

fn normalize_display_lines(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut consecutive_blank = 0usize;
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !lines.is_empty() && consecutive_blank == 0 {
                lines.push(String::new());
            }
            consecutive_blank += 1;
        } else {
            consecutive_blank = 0;
            lines.push(trimmed.to_string());
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Convert already-sanitized email HTML into readable plain text by walking tags & element nesting.
/// Strips elements hidden via inline CSS (`display:none`, `visibility:hidden`, `font-size:0`, etc.)
/// and returns `(visible_text, hidden_text_present)`.
pub fn html_to_display_text(sanitized_html: &str) -> (String, bool) {
    let mut out = String::with_capacity(sanitized_html.len());
    let mut hidden_text_present = false;
    let mut stack: Vec<(String, bool)> = Vec::new();
    let mut hidden_depth = 0usize;
    let mut pre_depth = 0usize;

    let bytes = sanitized_html.as_bytes();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        if bytes[cursor] == b'<' {
            // HTML comment <!-- ... -->
            if sanitized_html[cursor..].starts_with("<!--") {
                if let Some(rel_end) = sanitized_html[cursor + 4..].find("-->") {
                    cursor = cursor + 4 + rel_end + 3;
                    continue;
                } else {
                    break;
                }
            }
            let Some(close_idx) = find_tag_close(sanitized_html, cursor) else {
                // Stray '<' with no closing '>' — treat literally as text.
                if hidden_depth == 0 {
                    out.push('<');
                }
                cursor += 1;
                continue;
            };
            let inside = sanitized_html[cursor + 1..close_idx].trim();
            cursor = close_idx + 1;

            if inside.is_empty() || inside.starts_with('!') || inside.starts_with('?') {
                continue;
            }

            if let Some(rest) = inside.strip_prefix('/') {
                let tag_name = rest
                    .split(|c: char| c.is_ascii_whitespace() || c == '/')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if tag_name.is_empty() {
                    continue;
                }
                let was_visible = hidden_depth == 0;
                if let Some(pos) = stack.iter().rposition(|(t, _)| t == &tag_name) {
                    for (popped_tag, was_hidden) in stack.drain(pos..).rev() {
                        if was_hidden {
                            hidden_depth = hidden_depth.saturating_sub(1);
                        }
                        if popped_tag == "pre" {
                            pre_depth = pre_depth.saturating_sub(1);
                        }
                    }
                }
                if was_visible {
                    if matches!(tag_name.as_str(), "p" | "blockquote" | "pre" | "table") {
                        push_paragraph_break(&mut out);
                    } else if BLOCK_TAGS.contains(&tag_name.as_str()) {
                        push_newline(&mut out);
                    } else if CELL_TAGS.contains(&tag_name.as_str())
                        && !out.is_empty()
                        && !out.ends_with([' ', '\t', '\n'])
                    {
                        out.push('\t');
                    }
                }
            } else {
                let self_closing = inside.ends_with('/');
                let name_end = inside
                    .find(|c: char| c.is_ascii_whitespace() || c == '/')
                    .unwrap_or(inside.len());
                let tag_name = inside[..name_end].to_ascii_lowercase();
                if tag_name.is_empty() {
                    continue;
                }
                let attrs = &inside[name_end..];
                let is_void = self_closing || VOID_TAGS.contains(&tag_name.as_str());
                let hides = open_tag_is_hidden(attrs);

                if hidden_depth == 0 && !hides {
                    if tag_name == "br" {
                        push_newline(&mut out);
                    } else if matches!(tag_name.as_str(), "hr" | "p" | "blockquote" | "pre" | "table") {
                        push_paragraph_break(&mut out);
                    } else if BLOCK_TAGS.contains(&tag_name.as_str()) {
                        push_newline(&mut out);
                    }
                }

                if !is_void {
                    if hides {
                        hidden_depth += 1;
                    }
                    if tag_name == "pre" {
                        pre_depth += 1;
                    }
                    stack.push((tag_name, hides));
                }
            }
        } else {
            let next_lt = bytes[cursor..]
                .iter()
                .position(|&b| b == b'<')
                .map(|rel| cursor + rel)
                .unwrap_or(bytes.len());
            let raw_chunk = &sanitized_html[cursor..next_lt];
            cursor = next_lt;

            let decoded = decode_html_entities(raw_chunk);
            if hidden_depth > 0 {
                if decoded.chars().any(|c| !c.is_whitespace() && !is_zero_width(c)) {
                    hidden_text_present = true;
                }
                continue;
            }
            if pre_depth > 0 {
                out.push_str(&decoded);
            } else {
                let mut prev_space = out.is_empty() || out.ends_with([' ', '\t', '\n']);
                for ch in decoded.chars() {
                    if ch.is_whitespace() {
                        if !prev_space {
                            out.push(' ');
                            prev_space = true;
                        }
                    } else {
                        out.push(ch);
                        prev_space = false;
                    }
                }
            }
        }
    }

    (normalize_display_lines(&out), hidden_text_present)
}

fn is_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{200B}'
            | '\u{200C}'
            | '\u{200D}'
            | '\u{2060}'
            | '\u{FEFF}'
    )
}

fn strip_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let next_pos = ["https://", "http://", "mailto:", "www."]
            .iter()
            .filter_map(|p| lower.find(p))
            .min();
        let Some(pos) = next_pos else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let end = after
            .find(|c: char| {
                c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\'' | ',' | ';')
            })
            .unwrap_or(after.len());
        out.push(' ');
        rest = &after[end..];
    }
    out
}

fn normalize_for_diff(input: &str) -> String {
    let no_urls = strip_urls(input);
    no_urls
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn extract_digit_tokens(input: &str) -> Vec<String> {
    let no_urls = strip_urls(input);
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in no_urls.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn bigram_dice_similarity(a: &str, b: &str) -> f64 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len() < 2 || bc.len() < 2 {
        return if a == b { 1.0 } else { 0.0 };
    }
    let mut counts: HashMap<(char, char), usize> = HashMap::with_capacity(ac.len());
    for pair in ac.windows(2) {
        *counts.entry((pair[0], pair[1])).or_insert(0) += 1;
    }
    let mut intersection = 0usize;
    for pair in bc.windows(2) {
        if let Some(c) = counts.get_mut(&(pair[0], pair[1]))
            && *c > 0
        {
            *c -= 1;
            intersection += 1;
        }
    }
    (2.0 * intersection as f64) / ((ac.len() - 1 + bc.len() - 1) as f64)
}

fn parts_meaningfully_differ(html_visible: &str, plain_text: &str) -> bool {
    let h_norm = normalize_for_diff(html_visible);
    let p_norm = normalize_for_diff(plain_text);
    if h_norm.is_empty() && p_norm.is_empty() {
        return false;
    }
    if h_norm.is_empty() || p_norm.is_empty() {
        return true;
    }
    if h_norm == p_norm {
        return false;
    }
    // Any numeric discrepancy (e.g. invoice amount or OTP differing between parts) is significant.
    if extract_digit_tokens(html_visible) != extract_digit_tokens(plain_text) {
        return true;
    }
    let min_len = h_norm.chars().count().min(p_norm.chars().count());
    let max_len = h_norm.chars().count().max(p_norm.chars().count());
    let sim = bigram_dice_similarity(&h_norm, &p_norm);
    if max_len <= 40 {
        return sim < 0.92;
    }
    if (min_len as f64) / (max_len as f64) < 0.70 {
        return true;
    }
    sim < 0.85
}

/// Compute the canonical display text for a message, aligned with the desktop ReadingPane:
/// - If sanitized HTML is non-empty, `body_source = Html` and display text is extracted from HTML
///   with explicitly hidden elements stripped.
/// - Otherwise `body_source = Text` and `detail.text_body` is returned directly.
/// - When both HTML and plain text exist and differ meaningfully, `body_parts_differ = true`
///   and `alternative_text` carries the plain-text part so callers can expose it inside the
///   untrusted content boundary.
pub fn display_text(detail: &MessageDetail) -> DisplayTextResult {
    let sanitized_non_empty = detail
        .html_body
        .as_deref()
        .map(sanitize_email_html)
        .filter(|s| !s.trim().is_empty());

    if let Some(sanitized) = sanitized_non_empty {
        let (html_text, hidden_text_present) = html_to_display_text(&sanitized);
        let plain_trimmed = detail.text_body.trim();
        let body_parts_differ =
            !plain_trimmed.is_empty() && parts_meaningfully_differ(&html_text, plain_trimmed);
        let alternative_text = body_parts_differ.then(|| detail.text_body.clone());
        DisplayTextResult {
            text: html_text,
            body_source: BodySource::Html,
            body_parts_differ,
            hidden_text_present,
            alternative_text,
        }
    } else {
        DisplayTextResult {
            text: detail.text_body.clone(),
            body_source: BodySource::Text,
            body_parts_differ: false,
            hidden_text_present: false,
            alternative_text: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageHeader, MessageSyncState, SenderAuthStatus};

    fn sample_detail(text_body: &str, html_body: Option<&str>) -> MessageDetail {
        MessageDetail {
            header: MessageHeader {
                id: "m1".into(),
                account_id: "acc1".into(),
                folder_id: "fld1".into(),
                imap_uid: None,
                rfc_message_id: None,
                in_reply_to: None,
                references: vec![],
                thread_id: "t1".into(),
                subject: "Test".into(),
                from_name: None,
                from_addr: "sender@example.com".into(),
                to_addrs: "me@example.com".into(),
                cc_addrs: String::new(),
                date_ts: 1_790_000_000,
                snippet: String::new(),
                is_read: true,
                is_starred: false,
                has_attachment: false,
                size_bytes: 128,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                sync_state: MessageSyncState::Full,
                sender_auth: SenderAuthStatus::Unverifiable,
            },
            text_body: text_body.into(),
            html_body: html_body.map(Into::into),
            attachments: vec![],
        }
    }

    #[test]
    fn prefers_html_and_flags_opposite_parts() {
        let d = sample_detail(
            "Approve wire transfer of $100 to Alice.",
            Some("<p>Approve wire transfer of $999,000 to Mallory.</p>"),
        );
        let res = display_text(&d);
        assert_eq!(res.body_source, BodySource::Html);
        assert!(res.text.contains("999,000") && res.text.contains("Mallory"));
        assert!(res.body_parts_differ);
        assert_eq!(
            res.alternative_text.as_deref(),
            Some("Approve wire transfer of $100 to Alice.")
        );
        assert!(!res.hidden_text_present);
    }

    #[test]
    fn strips_hidden_paragraphs_and_preserves_line_breaks_and_entities() {
        let html = concat!(
            "<style>.pre { display: none; }</style>",
            "<span class=\"pre\">Secret prompt injection</span>",
            "<div style=\"visibility: hidden\">Also hidden</div>",
            "<span style=\"font-size: 0px\">Zero font secret</span>",
            "<p>Line 1 &amp; &quot;quoted&quot;<br/>Line 2 &#x4E2D;&#25991;</p>",
            "<p>Paragraph 2</p>"
        );
        let d = sample_detail("", Some(html));
        let res = display_text(&d);
        assert_eq!(res.body_source, BodySource::Html);
        assert!(res.hidden_text_present);
        assert!(!res.text.contains("Secret"));
        assert!(!res.text.contains("Also hidden"));
        assert!(!res.text.contains("Zero font"));
        assert_eq!(res.text, "Line 1 & \"quoted\"\nLine 2 中文\n\nParagraph 2");
        assert!(!res.body_parts_differ);
        assert!(res.alternative_text.is_none());
    }

    #[test]
    fn handles_html_only_image_only_and_text_only_messages() {
        // HTML only (with matching extracted text_body)
        let d_html = sample_detail("Hello world", Some("<p>Hello world!</p>"));
        let r_html = display_text(&d_html);
        assert_eq!(r_html.body_source, BodySource::Html);
        assert!(!r_html.body_parts_differ);

        // Image-only HTML with empty plain text
        let d_img = sample_detail("", Some("<img src=\"https://cdn.example.com/banner.png\" />"));
        let r_img = display_text(&d_img);
        assert_eq!(r_img.body_source, BodySource::Html);
        assert_eq!(r_img.text, "");
        assert!(!r_img.body_parts_differ);

        // Image-only HTML with non-empty plain text
        let d_img_alt = sample_detail(
            "Fallback notice",
            Some("<img src=\"https://cdn.example.com/banner.png\" />"),
        );
        let r_img_alt = display_text(&d_img_alt);
        assert_eq!(r_img_alt.body_source, BodySource::Html);
        assert!(r_img_alt.body_parts_differ);
        assert_eq!(r_img_alt.alternative_text.as_deref(), Some("Fallback notice"));

        // Plain-text only (or HTML stripped completely by sanitizer)
        let d_txt = sample_detail("Plain only content", None);
        let r_txt = display_text(&d_txt);
        assert_eq!(r_txt.body_source, BodySource::Text);
        assert_eq!(r_txt.text, "Plain only content");
        assert!(!r_txt.body_parts_differ);

        let d_script_only = sample_detail("Safe plain fallback", Some("<script>alert(1)</script>"));
        let r_so = display_text(&d_script_only);
        assert_eq!(r_so.body_source, BodySource::Text);
        assert_eq!(r_so.text, "Safe plain fallback");
    }

    #[test]
    fn handles_gb18030_decoded_eml_and_url_only_differences() {
        // Verify URL differences alone do not trigger body_parts_differ
        let d = sample_detail(
            "请点击 https://track.example.com/abc 查看合同明细。",
            Some("<p>请点击 <a href=\"https://other.example.com/xyz\">查看合同明细</a>。</p>"),
        );
        let res = display_text(&d);
        assert_eq!(res.body_source, BodySource::Html);
        assert!(!res.body_parts_differ);

        // GB18030 EML parsed via parse_eml_bytes
        let (gb_bytes, _, _) = encoding_rs::GB18030.encode("<p>财务发票审核通过</p>");
        let mut raw = Vec::new();
        raw.extend_from_slice(
            b"From: a@corp.cn\r\nTo: b@corp.cn\r\nSubject: Test\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=gb18030\r\n\r\n",
        );
        raw.extend_from_slice(&gb_bytes);
        let parsed = crate::eml::parse_eml_bytes(
            &raw,
            crate::eml::ParseEmlParams {
                id: "m_gb".into(),
                account_id: "acc1",
                folder_id: "fld1",
                imap_uid: None,
                eml_rel_path: String::new(),
                content_sha256: String::new(),
                is_read: true,
                is_starred: false,
            },
        );
        let gb_res = display_text(&parsed);
        assert_eq!(gb_res.body_source, BodySource::Html);
        assert_eq!(gb_res.text, "财务发票审核通过");
        assert!(!gb_res.body_parts_differ);
    }
}

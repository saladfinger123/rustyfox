use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

fn sanitize_style_declaration_list(raw_style: &str) -> String {
    let mut kept = Vec::new();
    for decl in raw_style.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Reject CSS backslash escapes, inline comments, and control characters before
        // `cssparser` can unescape tokens like `\75 rl(...)` or `u/*x*/rl(...)`.
        if trimmed.contains('\\')
            || trimmed.contains("/*")
            || trimmed.contains("*/")
            || trimmed
                .bytes()
                .any(|b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r'))
        {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let compact: String = lower
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if compact.contains("expression(")
            || compact.contains("javascript:")
            || compact.contains("vbscript:")
            || compact.contains("-moz-binding")
            || compact.contains("behavior:")
            || compact.contains("image-set(")
            || compact.contains("@import")
            || compact.contains("src(")
        {
            continue;
        }
        // Inspect EVERY `url(...)` occurrence (a declaration may chain `url(cid:a), url(https://...)`).
        let mut bad_url = false;
        let mut scan = 0usize;
        while let Some(rel) = lower[scan..].find("url(") {
            let after_open = scan + rel + 4;
            let rest = lower[after_open..].trim_start();
            let unquoted = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\'')).unwrap_or(rest);
            if !unquoted.starts_with("cid:") {
                bad_url = true;
                break;
            }
            scan = after_open;
        }
        if bad_url {
            continue;
        }
        kept.push(trimmed);
    }
    kept.join("; ")
}

fn is_safe_img_data_uri(src: &str) -> bool {
    let lower = src.trim().to_ascii_lowercase();
    lower.starts_with("data:image/png;")
        || lower.starts_with("data:image/jpeg;")
        || lower.starts_with("data:image/jpg;")
        || lower.starts_with("data:image/gif;")
        || lower.starts_with("data:image/webp;")
        || lower.starts_with("data:image/bmp;")
}

/// Strip nested `@media` / `@supports` / `@container` / `@keyframes` blocks so responsive
/// mobile-only rules like `@media (max-width: 600px) { .desktop-only { display: none; } }`
/// are never misinterpreted as unconditionally hidden preheader classes.
fn strip_nested_at_rule_blocks(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            // Find the next `{` or `;`
            let start = i;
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
            // Unclosed at-rule: drop remainder conservatively
            let _ = start;
            break;
        }
        let ch = css[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

const MAX_PREHEADER_INPUT_BYTES: usize = 2 * 1024 * 1024;
const MAX_PREHEADER_STYLE_BYTES: usize = 64 * 1024;
const MAX_PREHEADER_CSS_RULES: usize = 512;
const MAX_PREHEADER_HIDDEN_CLASSES: usize = 64;
const MAX_PREHEADER_INLINE_MATCHES: usize = 256;
const MAX_PREHEADER_OUTPUT_EXTRA_BYTES: usize = 16 * 1024;

fn inline_hidden_preheader_classes(raw_html: &str) -> Cow<'_, str> {
    if raw_html.len() > MAX_PREHEADER_INPUT_BYTES {
        return Cow::Borrowed(raw_html);
    }
    let lower = raw_html.to_ascii_lowercase();
    if !lower.contains("<style") || !lower.contains("display") {
        return Cow::Borrowed(raw_html);
    }
    let mut hidden_classes: HashSet<String> = HashSet::new();
    let mut max_cls_len = 0usize;
    let mut style_bytes_scanned = 0usize;
    let mut rules_scanned = 0usize;
    let mut cursor = 0usize;
    while let Some(rel_start) = lower[cursor..].find("<style") {
        if style_bytes_scanned >= MAX_PREHEADER_STYLE_BYTES
            || rules_scanned >= MAX_PREHEADER_CSS_RULES
            || hidden_classes.len() >= MAX_PREHEADER_HIDDEN_CLASSES
        {
            break;
        }
        let start = cursor + rel_start;
        let Some(rel_gt) = lower[start..].find('>') else {
            break;
        };
        let body_start = start + rel_gt + 1;
        let Some(rel_end) = lower[body_start..].find("</style>") else {
            break;
        };
        let remaining_bytes = MAX_PREHEADER_STYLE_BYTES - style_bytes_scanned;
        let mut slice_len = rel_end.min(remaining_bytes);
        while slice_len > 0 && !raw_html.is_char_boundary(body_start + slice_len) {
            slice_len -= 1;
        }
        style_bytes_scanned += slice_len;
        let css_block = strip_nested_at_rule_blocks(&raw_html[body_start..body_start + slice_len]);
        for rule in css_block.split('}') {
            if rules_scanned >= MAX_PREHEADER_CSS_RULES
                || hidden_classes.len() >= MAX_PREHEADER_HIDDEN_CLASSES
            {
                break;
            }
            rules_scanned += 1;
            let Some((sel, body)) = rule.split_once('{') else {
                continue;
            };
            let body_lower = body.to_ascii_lowercase().replace(' ', "");
            if !body_lower.contains("display:none") {
                continue;
            }
            for part in sel.split(',') {
                if hidden_classes.len() >= MAX_PREHEADER_HIDDEN_CLASSES {
                    break;
                }
                let s = part.trim();
                if let Some(cls) = s.strip_prefix('.')
                    && !cls.is_empty()
                    && cls.len() <= 128
                    && cls.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    max_cls_len = max_cls_len.max(cls.len());
                    hidden_classes.insert(cls.to_string());
                }
            }
        }
        cursor = body_start + rel_end + "</style>".len();
    }
    if hidden_classes.is_empty() {
        return Cow::Borrowed(raw_html);
    }

    const INJECT: &str = " style=\"display:none\"";
    let bytes = raw_html.as_bytes();
    let mut out = String::with_capacity(raw_html.len());
    let mut pos_cursor = 0usize;
    let mut matches = 0usize;
    let mut extra_bytes = 0usize;

    while let Some(rel) = raw_html[pos_cursor..].find("class=") {
        if matches >= MAX_PREHEADER_INLINE_MATCHES
            || extra_bytes + INJECT.len() > MAX_PREHEADER_OUTPUT_EXTRA_BYTES
        {
            break;
        }
        let pos = pos_cursor + rel;
        let after_eq = pos + "class=".len();
        let Some(&quote) = bytes.get(after_eq).filter(|&&b| b == b'"' || b == b'\'') else {
            out.push_str(&raw_html[pos_cursor..after_eq]);
            pos_cursor = after_eq;
            continue;
        };
        let val_start = after_eq + 1;
        let max_end = (val_start + max_cls_len + 1).min(bytes.len());
        if let Some(close_rel) = bytes[val_start..max_end].iter().position(|&b| b == quote) {
            let val_end = val_start + close_rel;
            let cls_name = &raw_html[val_start..val_end];
            if hidden_classes.contains(cls_name) {
                let attr_end = val_end + 1;
                out.push_str(&raw_html[pos_cursor..attr_end]);
                out.push_str(INJECT);
                pos_cursor = attr_end;
                matches += 1;
                extra_bytes += INJECT.len();
                continue;
            }
        }
        out.push_str(&raw_html[pos_cursor..after_eq]);
        pos_cursor = after_eq;
    }

    if matches == 0 {
        return Cow::Borrowed(raw_html);
    }
    out.push_str(&raw_html[pos_cursor..]);
    Cow::Owned(out)
}

static EMAIL_HTML_SANITIZER: LazyLock<ammonia::Builder<'static>> = LazyLock::new(|| {
    let mut builder = ammonia::Builder::default();
    let mut url_schemes = HashSet::new();
    url_schemes.insert("http");
    url_schemes.insert("https");
    url_schemes.insert("mailto");
    url_schemes.insert("cid");
    url_schemes.insert("data");
    builder.url_schemes(url_schemes);
    builder.add_generic_attributes([
        "style", "class", "align", "valign", "width", "height", "dir", "lang", "id",
    ]);
    builder.add_tags([
        "font",
        "center",
        "section",
        "main",
        "header",
        "footer",
        "article",
        "aside",
        "figure",
        "figcaption",
        "area",
        "map",
    ]);
    builder.add_tag_attributes("font", ["color", "size", "face"]);
    builder.add_tag_attributes("tr", ["bgcolor"]);
    builder.add_tag_attributes("td", ["bgcolor", "colspan", "rowspan", "nowrap", "border"]);
    builder.add_tag_attributes("th", ["bgcolor", "colspan", "rowspan", "nowrap", "border"]);
    builder.add_tag_attributes(
        "table",
        ["bgcolor", "cellpadding", "cellspacing", "border", "role", "frame", "rules"],
    );
    builder.add_tag_attributes("img", ["border", "hspace", "vspace", "usemap"]);
    builder.add_tag_attributes("ul", ["type"]);
    builder.add_tag_attributes("ol", ["type", "start"]);
    builder.add_tag_attributes("li", ["type", "value"]);
    builder.add_tag_attributes("area", ["href", "shape", "coords", "alt"]);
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
        "text-align",
        "text-decoration",
        "text-indent",
        "text-transform",
        "vertical-align",
        "white-space",
        "word-break",
        "word-wrap",
        "overflow-wrap",
        "direction",
        "unicode-bidi",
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
        "border-width",
        "border-style",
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
        "overflow",
        "overflow-x",
        "overflow-y",
        "visibility",
        "mso-hide",
        "float",
        "clear",
    ]));
    builder.attribute_filter(|element, attribute, value| {
        if attribute == "style" {
            let cleaned = sanitize_style_declaration_list(value);
            return if cleaned.is_empty() {
                None
            } else {
                Some(Cow::Owned(cleaned))
            };
        }
        if value.trim().to_ascii_lowercase().starts_with("data:")
            && !(element == "img" && attribute == "src" && is_safe_img_data_uri(value))
        {
            return None;
        }
        Some(Cow::Borrowed(value))
    });
    builder.link_rel(Some("noopener noreferrer"));
    builder
});

/// Sanitize untrusted HTML email bodies on the Rust side before handing them to
/// the sandboxed WebView2 reading iframe. Strips scripts, event handlers, forms,
/// and unsafe protocols while preserving email layout tables, inline styles, and `cid:` images.
pub fn sanitize_email_html(raw_html: &str) -> String {
    let pre = inline_hidden_preheader_classes(raw_html);
    EMAIL_HTML_SANITIZER.clean(pre.as_ref()).to_string()
}

/// Strictly sanitize untrusted external HTML signatures imported from other email clients:
/// strips scripts, event handlers, forms, SVG, CSS `url(...)`, and active content while
/// preserving email-safe tables, inline styles, validated raster `data:` images, and converting
/// external/local/cid image references into safe placeholders (never fetching remote URLs).
pub fn sanitize_imported_signature_html(raw_html: &str) -> String {
    crate::signature::sanitize_signature_html(raw_html)
}

const MAX_CID_RESOLVED_HTML_BYTES: usize = 32 * 1024 * 1024;

pub fn percent_decode_cid(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Returns `true` if `html` references `cid:<raw_cid>` (case-insensitive, handling `<cid>`,
/// RFC 2392 `%xx` decoding, and `%40` encoding of `@`) on a token boundary.
pub fn html_references_cid(html: &str, raw_cid: &str) -> bool {
    let clean = raw_cid
        .trim()
        .trim_matches(['<', '>'])
        .trim()
        .to_ascii_lowercase();
    if clean.is_empty() {
        return false;
    }
    let decoded = percent_decode_cid(&clean);
    let encoded_at = clean.replace('@', "%40");
    let html_lower = html.to_ascii_lowercase();
    for token in [&clean, &decoded, &encoded_at] {
        if token.is_empty() {
            continue;
        }
        let needle = format!("cid:{token}");
        let mut cursor = 0usize;
        while let Some(rel) = html_lower[cursor..].find(&needle) {
            let end = cursor + rel + needle.len();
            let boundary_ok = html_lower[end..].bytes().next().is_none_or(|b| {
                matches!(
                    b,
                    b'"' | b'\''
                        | b')'
                        | b'>'
                        | b' '
                        | b'\t'
                        | b'\r'
                        | b'\n'
                        | b'/'
                        | b'?'
                        | b'#'
                        | b'&'
                )
            });
            if boundary_ok {
                return true;
            }
            cursor = end;
        }
    }
    false
}

/// Replace `src="cid:<id>"` references with resolved `data:` URIs for inline images.
/// Skips empty CIDs, matches case-insensitively and handles RFC 2392 `%xx` encodings
/// on token boundaries while bounding total expansion to prevent memory amplification DoS.
pub fn resolve_cid_images(html: &str, cid_map: &HashMap<String, String>) -> String {
    let mut entries: Vec<(String, &str)> = Vec::new();
    for (cid, data_uri) in cid_map {
        let clean = cid.trim().trim_matches(['<', '>']).trim();
        if clean.is_empty() {
            continue;
        }
        entries.push((clean.to_string(), data_uri.as_str()));
        let decoded = percent_decode_cid(clean);
        if decoded != clean {
            entries.push((decoded, data_uri.as_str()));
        }
        if clean.contains('@') {
            entries.push((clean.replace('@', "%40"), data_uri.as_str()));
        }
    }
    if entries.is_empty() {
        return html.to_string();
    }
    entries.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));

    let mut out = html.to_string();
    for (clean_cid, data_uri) in entries {
        let needle_lower = format!("cid:{}", clean_cid.to_ascii_lowercase());
        let mut out_lower = out.to_ascii_lowercase();
        if !out_lower.contains(&needle_lower) {
            continue;
        }
        let mut next = String::with_capacity(out.len().min(MAX_CID_RESOLVED_HTML_BYTES));
        let mut cursor = 0usize;
        while let Some(rel_idx) = out_lower[cursor..].find(&needle_lower) {
            let match_start = cursor + rel_idx;
            let match_end = match_start + needle_lower.len();
            let boundary_ok = out[match_end..]
                .bytes()
                .next()
                .is_none_or(|b| matches!(b, b'"' | b'\'' | b')' | b'>' | b' ' | b'\t' | b'\r' | b'\n'));
            if !boundary_ok {
                next.push_str(&out[cursor..match_end]);
                cursor = match_end;
                continue;
            }
            let added = (match_start - cursor) + data_uri.len();
            if next.len().saturating_add(added) > MAX_CID_RESOLVED_HTML_BYTES {
                break;
            }
            next.push_str(&out[cursor..match_start]);
            next.push_str(data_uri);
            cursor = match_end;
        }
        if cursor < out.len() {
            next.push_str(&out[cursor..]);
        }
        out = next;
        out_lower = out.to_ascii_lowercase();
        let _ = out_lower;
    }
    out
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Build a structured reply quote block (`------------------ 原始邮件 ------------------`)
/// wrapped in a collapsible `<blockquote class="rf-quote">` container.
pub fn build_reply_quote(
    chinese_locale: bool,
    from: &str,
    date_display: &str,
    to: &str,
    subject: &str,
    original_sanitized_html: &str,
) -> String {
    let divider = if chinese_locale {
        "------------------ 原始邮件 ------------------"
    } else {
        "------------------ Original ------------------"
    };
    let (l_from, l_date, l_to, l_subj) = if chinese_locale {
        ("发件人", "发送时间", "收件人", "主题")
    } else {
        ("From", "Date", "To", "Subject")
    };
    format!(
        "<br/><div class=\"rf-quote-wrap\">\
         <div class=\"rf-quote-divider\">{divider}</div>\
         <blockquote class=\"rf-quote\" style=\"margin:8px 0 0 0;padding-left:10px;border-left:2px solid #d6d3cd;\">\
         <div class=\"rf-quote-meta\" style=\"font-size:12px;margin-bottom:8px;\">\
         <div><b>{l_from}:</b> {from}</div>\
         <div><b>{l_date}:</b> {date}</div>\
         <div><b>{l_to}:</b> {to}</div>\
         <div><b>{l_subj}:</b> {subj}</div>\
         </div>{body}</blockquote></div>",
        from = escape_html(from),
        date = escape_html(date_display),
        to = escape_html(to),
        subj = escape_html(subject),
        body = original_sanitized_html,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_and_preserves_cid_and_tables() {
        let dirty = r#"<p onclick="alert(1)">Hello</p><script>evil()</script><img src="cid:logo@rf" /><a href="javascript:alert(2)">bad</a><a href="https://example.com">ok</a>"#;
        let clean = sanitize_email_html(dirty);
        assert!(!clean.contains("<script"));
        assert!(!clean.contains("onclick"));
        assert!(!clean.contains("javascript:"));
        assert!(clean.contains("cid:logo@rf"));
        assert!(clean.contains("https://example.com"));
    }

    #[test]
    fn builds_reply_quote_and_escapes_headers() {
        let q = build_reply_quote(
            true,
            "张三 <zhang@qq.com>",
            "2026-12-20 08:00",
            "李四 & \"团队\" <li@163.com>",
            "发票 <重要>",
            "<p>正文内容</p>",
        );
        assert!(q.contains("------------------ 原始邮件 ------------------"));
        assert!(q.contains("&lt;zhang@qq.com&gt;"));
        assert!(q.contains("&amp; &quot;团队&quot;"));
        assert!(q.contains("&lt;重要&gt;"));
        assert!(q.contains("<blockquote class=\"rf-quote\""));

        let q_en = build_reply_quote(
            false,
            "Alice <a@example.com>",
            "2026-12-20",
            "Bob <b@example.com>",
            "Report",
            "<p>Body</p>",
        );
        assert!(q_en.contains("------------------ Original ------------------"));
        assert!(q_en.contains("<b>From:</b>"));
        assert!(q_en.contains("<b>Subject:</b>"));
    }

    #[test]
    fn resolves_cid_images_with_and_without_angle_brackets() {
        let mut map = HashMap::new();
        map.insert("<logo@rf>".to_string(), "data:image/png;base64,AAA".to_string());
        map.insert("sig@rf".to_string(), "data:image/jpeg;base64,BBB".to_string());
        let html = r#"<img src="cid:logo@rf" /><p>hi</p><img src="cid:sig@rf" />"#;
        let resolved = resolve_cid_images(html, &map);
        assert!(resolved.contains("data:image/png;base64,AAA"));
        assert!(resolved.contains("data:image/jpeg;base64,BBB"));
        assert!(!resolved.contains("cid:logo@rf"));
        assert!(!resolved.contains("cid:sig@rf"));
        assert!(resolved.contains("<p>hi</p>"));
    }

    #[test]
    fn resolve_cid_images_skips_empty_respects_boundaries_and_caps_amplification() {
        let mut map = HashMap::new();
        map.insert("<>".to_string(), "data:image/png;base64,EMPTY".to_string());
        map.insert("img1".to_string(), "data:image/png;base64,SHORT".to_string());
        map.insert("img10".to_string(), "data:image/png;base64,LONG".to_string());
        let html = r#"<p>cid:literal</p><img src="cid:img1"><img src="cid:img10">"#;
        let resolved = resolve_cid_images(html, &map);
        assert!(resolved.contains("<p>cid:literal</p>"));
        assert!(resolved.contains(r#"<img src="data:image/png;base64,SHORT">"#));
        assert!(resolved.contains(r#"<img src="data:image/png;base64,LONG">"#));

        let mut big_map = HashMap::new();
        big_map.insert("x".to_string(), format!("data:image/png;base64,{}", "A".repeat(1_000_000)));
        let repeated = "<img src=\"cid:x\">".repeat(200);
        let bounded = resolve_cid_images(&repeated, &big_map);
        assert!(bounded.len() <= MAX_CID_RESOLVED_HTML_BYTES + repeated.len());
    }

    #[test]
    fn preserves_layout_table_attrs_and_adds_link_rel() {
        let html = r##"<table bgcolor="#fff" cellpadding="4"><tr><th colspan="2">H</th></tr><tr><td bgcolor="#eee" rowspan="1"><font color="red" size="3">X</font></td></tr></table><a href="https://example.com">go</a><iframe src="https://evil.com"></iframe><form action="/steal"></form>"##;
        let clean = sanitize_email_html(html);
        assert!(clean.contains("bgcolor=\"#fff\""));
        assert!(clean.contains("colspan=\"2\""));
        assert!(clean.contains("rel=\"noopener noreferrer\""));
        assert!(!clean.contains("<iframe"));
        assert!(!clean.contains("<form"));
    }

    #[test]
    fn filters_dangerous_styles_and_svg_data_uris_while_inlining_preheader_and_case_insensitive_cid() {
        let html = r#"<style>.preheader { display: none; }</style><span class="preheader">Hidden summary</span><p style="position:fixed; inset:0; color: #112233; padding: 8px; background-image: url(https://evil.test/x.png);">Body</p><img src="data:image/svg+xml;base64,PHN2Zz4="><img src="CID:Logo@RF"><a href="data:text/html,hi">bad</a>"#;
        let clean = sanitize_email_html(html);
        assert!(!clean.contains("position"));
        assert!(!clean.contains("evil.test"));
        assert!(clean.contains("color:#112233") || clean.contains("color: #112233"));
        assert!(clean.contains("padding:8px") || clean.contains("padding: 8px"));
        assert!(clean.contains("display:none"));
        assert!(!clean.contains("image/svg+xml"));
        assert!(!clean.contains("data:text/html"));

        let mut map = HashMap::new();
        map.insert(" <logo@rf> ".to_string(), "data:image/png;base64,XYZ".to_string());
        let resolved = resolve_cid_images(&clean, &map);
        assert!(resolved.contains("data:image/png;base64,XYZ"));

        // P1-10: %40-encoded CID references (Outlook / Apple Mail) must resolve too
        let pct_html = r#"<img src="cid:logo%40rf">"#;
        let resolved_pct = resolve_cid_images(pct_html, &map);
        assert!(resolved_pct.contains("data:image/png;base64,XYZ"));

        // P2-3: @media responsive display:none must NOT hide desktop body content, and
        // chained url(cid:...) + url(https://...) or image-set(...) must be stripped.
        let media_html = r#"<style>@media (max-width: 600px) { .desktop-body { display: none; } } .real-preheader { display: none; }</style><div class="desktop-body">Keep me visible</div><span class="real-preheader">Hide me</span><p style="background: url(cid:ok), url(https://tracker.evil/p.png); color: #222;">X</p><p style="background: image-set(url(https://tracker.evil/2.png) 1x); padding: 4px;">Y</p>"#;
        let clean_media = sanitize_email_html(media_html);
        assert!(
            !clean_media.contains(r#"class="desktop-body" style="display:none""#),
            "@media display:none must not hide desktop-body: {clean_media}"
        );
        assert!(clean_media.contains(r#"class="real-preheader" style="display:none""#));
        assert!(!clean_media.contains("tracker.evil"));
        assert!(!clean_media.contains("image-set"));
        assert!(clean_media.contains("color:#222") || clean_media.contains("color: #222"));
    }

    #[test]
    fn deeply_nested_css_style_does_not_panic_rustsec_2026_0756() {
        // Regression guard for RUSTSEC-2026-0756 (ammonia < 4.2.9 panic on >75 nested CSS blocks
        // when filter_style_properties is enabled).
        let open_parens = "(".repeat(120);
        let close_parens = ")".repeat(120);
        let open_braces = "{".repeat(120);
        let close_braces = "}".repeat(120);
        let open_is = ":is(".repeat(120);

        let html = format!(
            concat!(
                r#"<p style="color: #112233; width: calc{op}1px{cp};">A</p>"#,
                r#"<div style="{ob}color: red{cb}">B</div>"#,
                r#"<span style="{ois}a{cp}; position: fixed; color: #445566;">C</span>"#,
                r#"<p style="color: #223344; padding: 6px;">Keep</p><script>evil()</script>"#,
            ),
            op = open_parens,
            cp = close_parens,
            ob = open_braces,
            cb = close_braces,
            ois = open_is,
        );

        let clean = sanitize_email_html(&html);
        assert!(clean.contains(">A</p>"));
        assert!(clean.contains(">B</div>"));
        assert!(clean.contains(">C</span>"));
        assert!(clean.contains(">Keep</p>"));
        assert!(clean.contains("color:#223344") || clean.contains("color: #223344"));
        assert!(clean.contains("padding:6px") || clean.contains("padding: 6px"));
        assert!(!clean.contains("position"));
        assert!(!clean.contains("<script"));
    }

    #[test]
    fn preheader_inlining_scales_linearly_and_degrades_safely_on_many_rules_and_elements() {
        // Part A: repeated rules must be deduplicated and never multiply `style="display:none"`.
        let repeated_rules = ".ph{display:none;}".repeat(200);
        let repeated_elems = r#"<span class="ph">x</span>"#.repeat(200);
        let dup_html = format!(
            "<style>{repeated_rules}</style>{repeated_elems}<p>Readable body</p><script>removed()</script>"
        );
        let dup_pre = inline_hidden_preheader_classes(&dup_html);
        assert!(
            dup_pre.len() <= dup_html.len() + MAX_PREHEADER_OUTPUT_EXTRA_BYTES,
            "preheader pass amplified intermediate HTML: input={} pre={}",
            dup_html.len(),
            dup_pre.len()
        );
        let dup_clean = sanitize_email_html(&dup_html);
        assert!(dup_clean.contains("Readable body"));
        assert!(!dup_clean.to_ascii_lowercase().contains("<script"));
        assert!(
            dup_clean.len() <= dup_html.len() + 32 * 1024,
            "duplicate hidden rules amplified output: input={} output={}",
            dup_html.len(),
            dup_clean.len()
        );

        // Part B: scaling both distinct rule count and matching element count must avoid
        // R * M quadratic blowup while preserving readability and sanitization on degradation.
        let scales = [100usize, 300, 900];
        let mut durations = Vec::with_capacity(scales.len());
        for &n in &scales {
            let mut css = String::with_capacity(n * 24);
            let mut body = String::with_capacity(n * 32);
            for i in 0..n {
                css.push_str(&format!(".h{i}{{display:none;}}"));
                body.push_str(&format!(r#"<span class="h{i}">p</span>"#));
            }
            let html = format!(
                "<style>{css}</style>{body}<p>Keep visible {n}</p><script>removed()</script>"
            );
            let start = std::time::Instant::now();
            let clean = sanitize_email_html(&html);
            let elapsed = start.elapsed();
            assert!(clean.contains(&format!("Keep visible {n}")));
            assert!(!clean.to_ascii_lowercase().contains("<script"));
            assert!(
                clean.len() <= html.len() + 32 * 1024,
                "output exceeded bounded growth at scale {n}: input={} output={}",
                html.len(),
                clean.len()
            );
            durations.push(elapsed);
        }
        let t_small = durations[0].as_secs_f64().max(0.01);
        let t_large = durations[2].as_secs_f64();
        assert!(
            durations[2] < std::time::Duration::from_millis(500) && (t_large / t_small) < 15.0,
            "preheader inlining scaling exceeded linear bound: scales={scales:?}, durations={durations:?}"
        );
    }

    #[test]
    fn style_sanitizer_blocks_css_escape_and_comment_obfuscated_urls() {
        let cases = [
            r#"<p style="background: \75 rl('https://remote.example/a.png'); color: #112233;">A</p>"#,
            r#"<p style="background: u\72 l('https://remote.example/b.png'); color: #112233;">B</p>"#,
            r#"<p style="background: \000075rl(https://remote.example/c.png); color: #112233;">C</p>"#,
            r#"<p style="background: u/*split*/rl('https://remote.example/d.png'); color: #112233;">D</p>"#,
            r#"<p style="background: \69 mage-set('https://remote.example/e.png' 1x); color: #112233;">E</p>"#,
        ];
        for raw in cases {
            let clean = sanitize_email_html(raw);
            let lower = clean.to_ascii_lowercase();
            assert!(
                !lower.contains("remote.example") && !lower.contains("url("),
                "obfuscated CSS url leaked: raw={raw} -> clean={clean}"
            );
            assert!(
                lower.contains("color:#112233") || lower.contains("color: #112233"),
                "safe sibling declaration should remain: raw={raw} -> clean={clean}"
            );
        }

        // Legitimate inline `cid:` background URLs must still pass.
        let valid_cid = r#"<div style="background: url(cid:banner@rf); color: #223344;">OK</div>"#;
        let clean_cid = sanitize_email_html(valid_cid);
        assert!(clean_cid.contains("cid:banner@rf"));
        assert!(clean_cid.contains("color:#223344") || clean_cid.contains("color: #223344"));
    }

    proptest::proptest! {
        #[test]
        fn prop_sanitize_email_html_blocks_active_content(
            prefix in "[\\x00-\\x7f\\u{4e00}-\\u{4e40}]{0,40}",
            payload in "[a-zA-Z0-9_ ()'\"<>/:;=-]{0,40}",
        ) {
            let hostile = format!(
                "{prefix}<script>{payload}</script><img src=x onerror=\"alert(1)\"><a href=\"javascript:alert(1)\">{payload}</a><iframe src=\"https://evil.test\"></iframe><object data=\"x\"></object><embed src=\"x\">"
            );
            let clean = sanitize_email_html(&hostile);
            let lower = clean.to_ascii_lowercase();
            proptest::prop_assert!(!lower.contains("<script"));
            proptest::prop_assert!(!lower.contains("<iframe"));
            proptest::prop_assert!(!lower.contains("<object"));
            proptest::prop_assert!(!lower.contains("<embed"));
            proptest::prop_assert!(!lower.contains("javascript:"));
            proptest::prop_assert!(!lower.contains("onerror="));
        }
    }
}

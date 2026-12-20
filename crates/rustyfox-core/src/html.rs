use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static EMAIL_HTML_SANITIZER: LazyLock<ammonia::Builder<'static>> = LazyLock::new(|| {
    let mut builder = ammonia::Builder::default();
    let mut url_schemes = HashSet::new();
    url_schemes.insert("http");
    url_schemes.insert("https");
    url_schemes.insert("mailto");
    url_schemes.insert("cid");
    url_schemes.insert("data");
    builder.url_schemes(url_schemes);
    builder.add_generic_attributes(["style", "class", "align", "valign", "width", "height"]);
    builder.add_tags(["font", "center"]);
    builder.add_tag_attributes("font", ["color", "size", "face"]);
    builder.add_tag_attributes("td", ["bgcolor", "colspan", "rowspan"]);
    builder.add_tag_attributes("th", ["bgcolor", "colspan", "rowspan"]);
    builder.add_tag_attributes("table", ["bgcolor", "cellpadding", "cellspacing", "border"]);
    builder.link_rel(Some("noopener noreferrer"));
    builder
});

/// Sanitize untrusted HTML email bodies on the Rust side before handing them to
/// the sandboxed WebView2 reading iframe. Strips scripts, event handlers, forms,
/// and unsafe protocols while preserving email layout tables, inline styles, and `cid:` images.
pub fn sanitize_email_html(raw_html: &str) -> String {
    EMAIL_HTML_SANITIZER.clean(raw_html).to_string()
}

/// Replace `src="cid:<id>"` references with resolved `data:` URIs for inline images.
pub fn resolve_cid_images(html: &str, cid_map: &HashMap<String, String>) -> String {
    let mut out = html.to_string();
    for (cid, data_uri) in cid_map {
        let clean_cid = cid.trim_matches(['<', '>']);
        out = out.replace(&format!("cid:{clean_cid}"), data_uri);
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
        "<br/><div class=\"rf-quote-divider\">{divider}</div>\
         <blockquote class=\"rf-quote\" style=\"margin:8px 0 0 0;padding-left:10px;border-left:2px solid #d6d3cd;\">\
         <div class=\"rf-quote-meta\" style=\"font-size:12px;color:#57534e;margin-bottom:8px;\">\
         <div><b>{l_from}:</b> {from}</div>\
         <div><b>{l_date}:</b> {date}</div>\
         <div><b>{l_to}:</b> {to}</div>\
         <div><b>{l_subj}:</b> {subj}</div>\
         </div>{body}</blockquote>",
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
    fn preserves_layout_table_attrs_and_adds_link_rel() {
        let html = r##"<table bgcolor="#fff" cellpadding="4"><tr><th colspan="2">H</th></tr><tr><td bgcolor="#eee" rowspan="1"><font color="red" size="3">X</font></td></tr></table><a href="https://example.com">go</a><iframe src="https://evil.com"></iframe><form action="/steal"></form>"##;
        let clean = sanitize_email_html(html);
        assert!(clean.contains("bgcolor=\"#fff\""));
        assert!(clean.contains("colspan=\"2\""));
        assert!(clean.contains("rel=\"noopener noreferrer\""));
        assert!(!clean.contains("<iframe"));
        assert!(!clean.contains("<form"));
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

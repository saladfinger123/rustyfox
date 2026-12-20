use std::collections::{HashMap, HashSet};

/// Sanitize untrusted HTML email bodies on the Rust side before handing them to
/// the sandboxed WebView2 reading iframe. Strips scripts, event handlers, forms,
/// and unsafe protocols while preserving email layout tables, inline styles, and `cid:` images.
pub fn sanitize_email_html(raw_html: &str) -> String {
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
    builder.clean(raw_html).to_string()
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
            "李四 <li@163.com>",
            "发票 <重要>",
            "<p>正文内容</p>",
        );
        assert!(q.contains("------------------ 原始邮件 ------------------"));
        assert!(q.contains("&lt;zhang@qq.com&gt;"));
        assert!(q.contains("&lt;重要&gt;"));
        assert!(q.contains("<blockquote class=\"rf-quote\""));
    }
}

use serde::{Deserialize, Serialize};

use crate::eml::strip_html_tags_for_text;

/// Rolling lookback window (30 days) during which verification code, login link,
/// and password-reset emails are hidden from MCP clients when `hide_auth_messages` is enabled.
pub const AUTH_MESSAGE_HIDE_WINDOW_SECS: i64 = 30 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DetectedMagicLink {
    pub url: String,
    pub domain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DetectedAuthInfo {
    pub otp_code: Option<String>,
    pub magic_link: Option<DetectedMagicLink>,
}

const ZH_OTP_KEYWORDS: &[&str] = &[
    "验证码",
    "动态码",
    "校验码",
    "授权码",
    "登录码",
    "确认码",
    "一次性密码",
    "安全码",
    "动态口令",
];

const EN_OTP_KEYWORDS: &[&str] = &[
    "verification code",
    "security code",
    "sign-in code",
    "signin code",
    "login code",
    "one-time password",
    "one-time code",
    "one time code",
    "authentication code",
    "auth code",
    "confirmation code",
    "passcode",
    "2fa code",
    "verify code",
    "your code is",
    "use code",
    "otp",
];

const NEGATIVE_BEFORE_LABELS: &[&str] = &[
    "订单",
    "单号",
    "运单",
    "快递",
    "物流",
    "发票",
    "发票号",
    "发票代码",
    "会议号",
    "会议室",
    "会议id",
    "会议",
    "工单",
    "工单号",
    "合同号",
    "房间号",
    "座位号",
    "航班号",
    "车次",
    "卡号",
    "号码",
    "编号",
    "邮编",
    "电话",
    "手机",
    "金额",
    "总计",
    "合计",
    "付款",
    "order",
    "order no",
    "order no.",
    "order number",
    "invoice",
    "invoice no",
    "invoice no.",
    "invoice number",
    "receipt",
    "tracking",
    "tracking no",
    "tracking no.",
    "tracking number",
    "waybill",
    "shipment",
    "parcel",
    "express",
    "meeting",
    "meeting id",
    "conference",
    "room",
    "case",
    "tel",
    "phone",
    "mobile",
    "zip",
    "postal",
    "po#",
    "po ",
    "ref",
    "ticket",
    "total",
    "amount",
    "price",
    "usd",
    "cny",
    "sar",
    "eur",
    "gbp",
    "id#",
];

const STRONG_MAGIC_URL_SIGNALS: &[&str] = &[
    "magic",
    "one-time",
    "onetime",
    "otp",
    "login/magic",
    "signin/magic",
    "auth/callback",
    "oauth/callback",
    "reset-password",
    "reset_password",
    "password-reset",
    "password_reset",
    "password/reset",
    "resetpassword",
    "forgot-password",
    "forgot_password",
    "recover-password",
    "account/recovery",
    "verify-email",
    "verify_email",
    "email/verify",
    "confirm-email",
    "confirm_email",
];

const GENERIC_AUTH_URL_SIGNALS: &[&str] = &[
    "login",
    "signin",
    "sign-in",
    "log-in",
    "verify",
    "auth",
    "token=",
    "activate",
    "sso",
];

const SOFT_AUTH_URL_SIGNALS: &[&str] = &["callback", "confirm", "validate"];

const AUTH_QUERY_PARAM_MARKERS: &[&str] = &[
    "token=",
    "code=",
    "key=",
    "sig=",
    "signature=",
    "hash=",
    "nonce=",
    "jwt=",
    "secret=",
    "ticket=",
    "otp=",
    "auth=",
    "reset=",
    "verify=",
];

const NON_AUTH_COMMERCE_URL_PARTS: &[&str] = &[
    "/order",
    "order=",
    "order_id",
    "orderid",
    "/invoice",
    "invoice=",
    "/shipment",
    "/shipping",
    "/tracking",
    "/delivery",
    "/waybill",
    "/booking",
    "/receipt",
    "/payment",
    "/checkout",
    "/meeting",
    "/calendar",
    "/event",
    "/rsvp",
];

const MAGIC_CONTEXT_SIGNALS: &[&str] = &[
    "登录链接",
    "一键登录",
    "魔法链接",
    "验证邮箱",
    "确认登录",
    "激活账号",
    "点击登录",
    "重置密码",
    "找回密码",
    "重设密码",
    "设置新密码",
    "magic link",
    "sign in",
    "sign-in",
    "log in",
    "verify your email",
    "verify email",
    "confirm your email",
    "confirm email",
    "activate your account",
    "click to login",
    "click here to sign in",
    "reset password",
    "reset your password",
    "password reset",
    "forgot password",
    "recover your account",
];

const REJECTED_URL_PARTS: &[&str] = &[
    "unsubscribe",
    "optout",
    "opt-out",
    "privacy",
    "terms",
    "preferences",
    "support",
    "help",
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".svg",
    ".webp",
    ".css",
    ".js",
    ".pdf",
];

fn is_word_boundary_char(c: char) -> bool {
    !c.is_ascii_alphanumeric() && c != '_'
}

fn find_all_keyword_spans(text_lower: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for kw in ZH_OTP_KEYWORDS {
        let mut start = 0;
        while let Some(rel) = text_lower[start..].find(kw) {
            let pos = start + rel;
            spans.push((pos, pos + kw.len()));
            start = pos + kw.len();
        }
    }
    for kw in EN_OTP_KEYWORDS {
        let mut start = 0;
        while let Some(rel) = text_lower[start..].find(kw) {
            let pos = start + rel;
            let end = pos + kw.len();
            let before_ok = text_lower[..pos]
                .chars()
                .next_back()
                .is_none_or(is_word_boundary_char);
            let after_ok = text_lower[end..]
                .chars()
                .next()
                .is_none_or(is_word_boundary_char);
            if before_ok && after_ok {
                spans.push((pos, end));
            }
            start = end;
        }
    }
    spans.sort_unstable();
    spans
}

fn char_len_between(s: &str, a: usize, b: usize) -> usize {
    if a >= b {
        return 0;
    }
    s.get(a..b).map_or(usize::MAX, |sub| sub.chars().count())
}

fn nearest_preceding_negative(text_lower: &str, tok_start: usize) -> bool {
    let prefix_chars: Vec<(usize, char)> = text_lower[..tok_start]
        .char_indices()
        .collect();
    let window_start = prefix_chars
        .len()
        .saturating_sub(24)
        .min(prefix_chars.len());
    let byte_start = prefix_chars.get(window_start).map_or(0, |(idx, _)| *idx);
    let raw_before = text_lower[byte_start..tok_start].trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ':' | '：' | '#' | '-' | '—' | '是' | '为')
    });
    if raw_before.is_empty() {
        return false;
    }
    for lbl in NEGATIVE_BEFORE_LABELS {
        if let Some(rest) = raw_before.strip_suffix(lbl) {
            if lbl.is_ascii() {
                if rest.chars().next_back().is_none_or(is_word_boundary_char) {
                    return true;
                }
            } else {
                return true;
            }
        }
    }
    false
}

fn is_currency_or_unit_adjacent(text: &str, tok_start: usize, tok_end: usize) -> bool {
    let before_non_ws = text[..tok_start]
        .chars()
        .rev()
        .find(|c| !c.is_whitespace());
    if matches!(
        before_non_ws,
        Some('$' | '¥' | '￥' | '€' | '£' | '+' | '#' | '@' | '.' | '/')
    ) {
        return true;
    }
    let after_slice = text[tok_end..].trim_start();
    after_slice.starts_with('%')
        || after_slice.starts_with("元")
        || after_slice.starts_with("块")
        || after_slice.starts_with("USD")
        || after_slice.starts_with("usd")
        || after_slice.starts_with("CNY")
        || after_slice.starts_with("cny")
        || after_slice.starts_with("SAR")
        || after_slice.starts_with("sar")
        || after_slice.starts_with("EUR")
        || after_slice.starts_with("eur")
        || after_slice.starts_with("GBP")
        || after_slice.starts_with("gbp")
}

fn is_part_of_phone_or_date(text: &str, tok_start: usize, tok_end: usize) -> bool {
    let prev = text[..tok_start].chars().next_back();
    let next = text[tok_end..].chars().next();
    if matches!(prev, Some('-')) {
        let before_hyphen = text[..tok_start - 1].chars().next_back();
        if before_hyphen.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if matches!(next, Some('-')) {
        let after_hyphen = text[tok_end + 1..].chars().next();
        if after_hyphen.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if matches!(prev, Some('.')) || matches!(next, Some('.')) {
        let adj_prev = text[..tok_start]
            .strip_suffix('.')
            .and_then(|s| s.chars().next_back());
        let adj_next = text[tok_end..]
            .strip_prefix('.')
            .and_then(|s| s.chars().next());
        if adj_prev.is_some_and(|c| c.is_ascii_digit())
            || adj_next.is_some_and(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    if matches!(next, Some(',')) {
        let after_comma = text[tok_end + 1..].chars().next();
        if after_comma.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if matches!(prev, Some(',')) {
        let before_comma = text[..tok_start - 1].chars().next_back();
        if before_comma.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn is_likely_year(tok: &str) -> bool {
    tok.len() == 4
        && tok.bytes().all(|b| b.is_ascii_digit())
        && tok
            .parse::<u16>()
            .is_ok_and(|y| (1900..=2099).contains(&y))
}

fn is_valid_otp_token(tok: &str) -> bool {
    let len = tok.len();
    if !(4..=8).contains(&len) || !tok.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return false;
    }
    let digits = tok.bytes().filter(u8::is_ascii_digit).count();
    let has_upper = tok.bytes().any(|b| b.is_ascii_uppercase());
    let has_lower = tok.bytes().any(|b| b.is_ascii_lowercase());
    if digits == len {
        return true;
    }
    // Alphanumeric OTP: at least 5 chars, contains a digit, and not mixed-case prose words like "step1" or "v2"
    len >= 5 && digits >= 1 && (has_upper || !has_lower) && !(has_lower && !has_upper && len > 6)
}

fn extract_otp_from_text(text: &str, base_bonus: i32) -> Option<(String, i32)> {
    // Use ASCII-only lowercasing so UTF-8 byte indices stay 1:1 with `text` even for
    // Unicode characters whose full case folding changes byte length (e.g. `İ` U+0130, `K` U+212A).
    let lower = text.to_ascii_lowercase();
    let kw_spans = find_all_keyword_spans(&lower);
    if kw_spans.is_empty() {
        return None;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut best: Option<(String, i32)> = None;
    let mut i = 0;

    while i < chars.len() {
        if !chars[i].1.is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start_idx = i;
        while i < chars.len() && chars[i].1.is_ascii_alphanumeric() {
            i += 1;
        }
        let byte_start = chars[start_idx].0;
        let byte_end = if i < chars.len() {
            chars[i].0
        } else {
            text.len()
        };
        let tok = &text[byte_start..byte_end];
        if !is_valid_otp_token(tok) {
            continue;
        }
        // Reject tokens embedded inside URLs, emails, paths, or hyphenated phones/dates.
        if is_currency_or_unit_adjacent(text, byte_start, byte_end)
            || is_part_of_phone_or_date(text, byte_start, byte_end)
        {
            continue;
        }
        if nearest_preceding_negative(&lower, byte_start) {
            continue;
        }

        // Compute best proximity to an OTP keyword.
        let mut kw_score = i32::MIN;
        let mut very_close_after_kw = false;
        for &(ks, ke) in &kw_spans {
            if ke <= byte_start {
                let dist = char_len_between(text, ke, byte_start);
                if dist <= 64 {
                    let s = 120 - (dist as i32);
                    if s > kw_score {
                        kw_score = s;
                        very_close_after_kw = dist <= 12;
                    }
                }
            } else if byte_end <= ks {
                let dist = char_len_between(text, byte_end, ks);
                if dist <= 28 {
                    let s = 80 - (dist as i32);
                    if s > kw_score {
                        kw_score = s;
                    }
                }
            }
        }
        if kw_score == i32::MIN {
            continue;
        }
        if is_likely_year(tok) && !very_close_after_kw {
            continue;
        }
        let digits = tok.bytes().filter(u8::is_ascii_digit).count();
        let all_digit_bonus = if digits == tok.len() {
            if tok.len() == 6 {
                35
            } else if tok.len() == 4 {
                10
            } else {
                20
            }
        } else {
            15
        };
        let score = base_bonus + kw_score + all_digit_bonus;
        if best.as_ref().is_none_or(|(_, prev)| score > *prev) {
            best = Some((tok.to_string(), score));
        }
    }

    best
}

fn trim_url_trailing(raw: &str) -> &str {
    raw.trim_end_matches(|c: char| {
        matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '>' | '"' | '\'' | '。' | '，' | '；' | '）'
        )
    })
}

fn validate_magic_url_domain(raw_url: &str) -> Option<(String, String)> {
    let url = trim_url_trailing(raw_url.trim());
    if url.len() < 12 || url.len() > 2048 || url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    let rest = url
        .as_bytes()
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case(b"https://"))
        .map(|_| &url[8..])?;
    let rest_no_frag = rest.split('#').next().unwrap_or(rest);
    let authority = rest_no_frag.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !host.contains('.')
        || host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return None;
    }
    let lower_url = url.to_ascii_lowercase();
    if REJECTED_URL_PARTS.iter().any(|bad| lower_url.contains(bad)) {
        return None;
    }
    Some((url.to_string(), host))
}

fn url_carries_auth_credential(url: &str) -> bool {
    let rest = url
        .as_bytes()
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case(b"https://"))
        .map(|_| &url[8..])
        .unwrap_or(url);
    let no_frag = rest.split('#').next().unwrap_or(rest);
    let Some(slash_or_q) = no_frag.find(['/', '?']) else {
        return false;
    };
    let path_and_query = &no_frag[slash_or_q..];
    if let Some((_, query)) = path_and_query.split_once('?') {
        let q = query.trim();
        if q.len() >= 4 && (q.contains('=') || q.len() >= 8) {
            return true;
        }
    }
    let path = path_and_query.split('?').next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return false;
    }
    // Accept multi-segment paths containing a token-like segment (length >= 8 with a digit or >= 16)
    // or a strong auth path pattern (e.g. /reset-password/<id>, /login/magic, /verify-email/<id>).
    segments[1..].iter().any(|seg| {
        (seg.len() >= 8 && seg.bytes().any(|b| b.is_ascii_digit()))
            || seg.len() >= 16
            || seg.eq_ignore_ascii_case("magic")
            || seg.eq_ignore_ascii_case("callback")
    })
}

fn url_or_context_looks_like_magic_link(url: &str, context: &str) -> bool {
    if !url_carries_auth_credential(url) {
        return false;
    }
    let lower_url = url.to_ascii_lowercase();
    if STRONG_MAGIC_URL_SIGNALS
        .iter()
        .any(|sig| lower_url.contains(sig))
    {
        return true;
    }
    if NON_AUTH_COMMERCE_URL_PARTS
        .iter()
        .any(|part| lower_url.contains(part))
    {
        return false;
    }
    let lower_ctx = context.to_lowercase();
    let has_auth_context = MAGIC_CONTEXT_SIGNALS
        .iter()
        .any(|sig| lower_ctx.contains(sig));
    if has_auth_context {
        return true;
    }
    if GENERIC_AUTH_URL_SIGNALS
        .iter()
        .any(|sig| lower_url.contains(sig))
    {
        return true;
    }
    if SOFT_AUTH_URL_SIGNALS
        .iter()
        .any(|sig| lower_url.contains(sig))
        && AUTH_QUERY_PARAM_MARKERS
            .iter()
            .any(|marker| lower_url.contains(marker))
    {
        return true;
    }
    false
}

fn extract_html_anchors(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel_open) = lower[cursor..].find("<a ") {
        let open = cursor + rel_open;
        let Some(rel_tag_end) = lower[open..].find('>') else {
            break;
        };
        let tag_end = open + rel_tag_end;
        let attrs = &html[open + 3..tag_end];
        let attrs_lower = &lower[open + 3..tag_end];
        let href = attrs_lower.find("href=").and_then(|hp| {
            let after = attrs[hp + 5..].trim_start();
            let first = after.as_bytes().first().copied()?;
            if first == b'"' || first == b'\'' {
                let q = first as char;
                let inner = &after[1..];
                let end = inner.find(q)?;
                Some(inner[..end].replace("&amp;", "&"))
            } else {
                let end = after
                    .find(|c: char| c.is_ascii_whitespace() || c == '>')
                    .unwrap_or(after.len());
                Some(after[..end].replace("&amp;", "&"))
            }
        });
        let close_pos = lower[tag_end + 1..]
            .find("</a>")
            .map(|p| tag_end + 1 + p)
            .unwrap_or_else(|| html.floor_char_boundary((tag_end + 1 + 120).min(html.len())));
        let inner_text = strip_html_tags_for_text(&html[tag_end + 1..close_pos]);
        if let Some(h) = href {
            out.push((h, inner_text));
        }
        cursor = close_pos.min(html.len());
    }
    out
}

fn extract_magic_link(text: &str, html: Option<&str>) -> Option<DetectedMagicLink> {
    if let Some(raw_html) = html {
        for (href, anchor_text) in extract_html_anchors(raw_html) {
            if let Some((url, domain)) = validate_magic_url_domain(&href)
                && url_or_context_looks_like_magic_link(&url, &anchor_text)
            {
                return Some(DetectedMagicLink { url, domain });
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find("https://") {
        let start = cursor + rel;
        let end = text[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .map(|p| start + p)
            .unwrap_or(text.len());
        let raw_url = &text[start..end];
        let ctx_start = text[..start]
            .char_indices()
            .rev()
            .nth(48)
            .map_or(0, |(idx, _)| idx);
        let ctx_end = text[end..]
            .char_indices()
            .nth(24)
            .map_or(text.len(), |(idx, _)| end + idx);
        let context = &text[ctx_start..ctx_end];
        if let Some((url, domain)) = validate_magic_url_domain(raw_url)
            && url_or_context_looks_like_magic_link(&url, context)
        {
            return Some(DetectedMagicLink { url, domain });
        }
        cursor = end;
    }
    None
}

/// Pure deterministic OTP & Magic Link detector. Performs zero network I/O.
pub fn detect_auth_info(
    subject: &str,
    text_body: &str,
    html_body: Option<&str>,
) -> DetectedAuthInfo {
    let owned_plain;
    let body_text = if !text_body.trim().is_empty() {
        text_body
    } else if let Some(html) = html_body {
        owned_plain = strip_html_tags_for_text(html);
        owned_plain.as_str()
    } else {
        ""
    };

    let subj_otp = extract_otp_from_text(subject, 40);
    let body_otp = extract_otp_from_text(body_text, 0);
    let otp_code = match (subj_otp, body_otp) {
        (Some((c1, s1)), Some((c2, s2))) => Some(if s1 >= s2 { c1 } else { c2 }),
        (Some((c, _)), None) | (None, Some((c, _))) => Some(c),
        (None, None) => None,
    };

    let magic_link = extract_magic_link(body_text, html_body)
        .or_else(|| extract_magic_link(subject, None));

    DetectedAuthInfo {
        otp_code,
        magic_link,
    }
}

/// Returns `true` when the message contains a detected OTP code or authentication/password-reset link.
pub fn is_auth_message(subject: &str, text_body: &str, html_body: Option<&str>) -> bool {
    let info = detect_auth_info(subject, text_body, html_body);
    info.otp_code.is_some() || info.magic_link.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_chinese_and_english_otp_codes() {
        let zh = detect_auth_info(
            "【Acme】登录验证码",
            "您的登录验证码是：482910，5分钟内有效。请勿泄露给他人。",
            None,
        );
        assert_eq!(zh.otp_code.as_deref(), Some("482910"));

        let zh_subj = detect_auth_info("639204 是您的动态码", "请尽快完成验证", None);
        assert_eq!(zh_subj.otp_code.as_deref(), Some("639204"));

        let en = detect_auth_info(
            "GitHub verification code",
            "Your verification code is 719402. This code expires in 10 minutes.",
            None,
        );
        assert_eq!(en.otp_code.as_deref(), Some("719402"));

        let alnum = detect_auth_info(
            "Sign-in code",
            "Use passcode AB12CD to complete login.",
            None,
        );
        assert_eq!(alnum.otp_code.as_deref(), Some("AB12CD"));

        let html_only = detect_auth_info(
            "安全校验码",
            "",
            Some("<p>您的校验码为 <strong>904512</strong></p>"),
        );
        assert_eq!(html_only.otp_code.as_deref(), Some("904512"));
    }

    #[test]
    fn rejects_years_amounts_orders_phones_and_zip_false_positives() {
        let year_mail = detect_auth_info(
            "2026 年度验证码规范总结",
            "请查阅 2026 年的短信安全策略更新说明。",
            None,
        );
        assert_eq!(year_mail.otp_code, None);

        let money_mail = detect_auth_info(
            "验证码计费账单",
            "本月验证码短信费用总计 ¥1299，合计 USD 5000。",
            None,
        );
        assert_eq!(money_mail.otp_code, None);

        let order_mail = detect_auth_info(
            "订单通知",
            "您的订单 #123456 已发货，客服电话 138-0013-8000，邮编 12211。",
            None,
        );
        assert_eq!(order_mail.otp_code, None);

        let mixed_order_and_otp = detect_auth_info(
            "账户安全验证",
            "订单号 #889900 需要核实，您的验证码为 314159。",
            None,
        );
        assert_eq!(mixed_order_and_otp.otp_code.as_deref(), Some("314159"));
    }

    #[test]
    fn extracts_https_magic_links_and_rejects_http_or_unsubscribe() {
        let html_magic = detect_auth_info(
            "Sign in to Linear",
            "Open the button to sign in.",
            Some(
                r#"<p><a href="https://linear.app/login/magic?token=abc123">Sign in to Linear</a></p>
                   <p><a href="https://linear.app/unsubscribe?u=1">Unsubscribe</a></p>"#,
            ),
        );
        let ml = html_magic.magic_link.expect("magic link");
        assert_eq!(ml.domain, "linear.app");
        assert_eq!(ml.url, "https://linear.app/login/magic?token=abc123");

        let plain_magic = detect_auth_info(
            "一键登录",
            "点击以下登录链接继续：https://id.example.org/auth/callback?code=xyz。",
            None,
        );
        assert_eq!(
            plain_magic.magic_link.as_ref().map(|m| m.domain.as_str()),
            Some("id.example.org")
        );
        assert_eq!(
            plain_magic.magic_link.as_ref().map(|m| m.url.as_str()),
            Some("https://id.example.org/auth/callback?code=xyz")
        );

        let http_only = detect_auth_info(
            "Sign in link",
            "Sign in here: http://example.org/login?token=abc",
            None,
        );
        assert!(http_only.magic_link.is_none());

        let unsub_only = detect_auth_info(
            "Weekly digest",
            "Manage preferences: https://news.example.org/unsubscribe?token=abc",
            None,
        );
        assert!(unsub_only.magic_link.is_none());
    }

    #[test]
    fn handles_utf8_case_expanding_chars_and_unclosed_cjk_anchors_without_panic() {
        // Turkish capital dotted I (`İ` U+0130 -> 3 bytes in to_lowercase vs 2 bytes original)
        // and Kelvin sign (`K` U+212A -> 1 byte 'k' vs 3 bytes original).
        let turkish = detect_auth_info("İXXX otp 123456", "İİstanbul verification code: 123456", None);
        assert_eq!(turkish.otp_code.as_deref(), Some("123456"));

        let kelvin = detect_auth_info("K验证码 654321", "KKK您的验证码为 654321", None);
        assert_eq!(kelvin.otp_code.as_deref(), Some("654321"));

        // Unclosed anchor whose +120 byte window lands inside a 3-byte CJK character.
        let unclosed_cjk = format!(
            r#"<a href="https://id.example.org/login/verify?token=ok">{}"#,
            "点击验证登录".repeat(25)
        );
        let res = detect_auth_info("验证登录", "", Some(&unclosed_cjk));
        assert_eq!(
            res.magic_link.as_ref().map(|m| m.domain.as_str()),
            Some("id.example.org")
        );
    }

    #[test]
    fn detects_password_reset_links_in_chinese_and_english() {
        let zh_reset = detect_auth_info(
            "重置密码请求",
            "请点击以下链接重置密码：https://accounts.example.org/reset-password?token=rst987654",
            None,
        );
        assert!(zh_reset.magic_link.is_some());
        assert!(is_auth_message(
            "重置密码请求",
            "请点击以下链接重置密码：https://accounts.example.org/reset-password?token=rst987654",
            None,
        ));

        let en_reset = detect_auth_info(
            "Reset your password",
            "",
            Some(
                r#"<p>Follow this link to reset your password: <a href="https://id.example.org/password/reset/a1b2c3d4e5f6">Reset password</a></p>"#,
            ),
        );
        assert_eq!(
            en_reset.magic_link.as_ref().map(|m| m.domain.as_str()),
            Some("id.example.org")
        );
    }

    #[test]
    fn avoids_false_positives_on_orders_shipping_invoices_meetings_and_ordinary_links() {
        // Chinese negative cases
        let zh_cases = [
            (
                "订单确认通知",
                "您的订单号：884210 已支付，点击查看详情：https://shop.example.org/order/confirm?order_id=884210",
                Some(r#"<a href="https://shop.example.org/order/confirm?order_id=884210">点击查看</a>"#),
            ),
            (
                "快递发货通知",
                "您的快递单号 672901 已发出，点击查看物流：https://track.example.org/tracking/detail?id=672901",
                None,
            ),
            (
                "电子发票已开具",
                "发票号码：903412，发票代码 044001，查看发票：https://billing.example.org/invoice/verify?no=903412",
                None,
            ),
            (
                "周会日程邀请",
                "会议号：459821，请准时入会：https://meet.example.org/meeting/join?room=459821",
                None,
            ),
            (
                "安全登录说明（无验证码）",
                "如您忘记密码可访问官网登录页 https://portal.example.org/login 查看帮助，会议号 459821 与发票号码 903412 仅供测试。",
                Some(r#"<a href="https://portal.example.org/login">点击查看</a>"#),
            ),
        ];
        for (subj, text, html) in zh_cases {
            assert!(
                !is_auth_message(subj, text, html),
                "unexpected auth positive for ZH case: {subj}"
            );
        }

        // English negative cases
        let en_cases = [
            (
                "Order confirmation #554321",
                "Your order number: 554321 is confirmed. View order: https://shop.example.org/order/confirm?id=554321",
                Some(r#"<a href="https://shop.example.org/order/confirm?id=554321">Click to view</a>"#),
            ),
            (
                "Your shipment is on the way",
                "Tracking number 784512 has left the warehouse. Track here: https://ship.example.org/tracking?code=784512",
                None,
            ),
            (
                "Invoice ready",
                "Invoice no.: 339012 is ready. View invoice: https://billing.example.org/invoice/view?id=339012",
                None,
            ),
            (
                "Weekly sync invite",
                "Meeting ID: 992841. Join at https://meet.example.org/meeting/992841",
                None,
            ),
            (
                "Monthly newsletter",
                "Visit https://app.example.org/login anytime to manage your preferences. Meeting ID 992841 (no verification code needed).",
                Some(r#"<a href="https://app.example.org/login">Sign in</a>"#),
            ),
        ];
        for (subj, text, html) in en_cases {
            assert!(
                !is_auth_message(subj, text, html),
                "unexpected auth positive for EN case: {subj}"
            );
        }
    }
}

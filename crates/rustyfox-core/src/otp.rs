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

/// Simplified & Traditional Chinese OTP keywords.
const ZH_OTP_KEYWORDS: &[&str] = &[
    // Simplified
    "验证码",
    "验证代码",
    "动态码",
    "动态密码",
    "校验码",
    "授权码",
    "登录码",
    "确认码",
    "一次性密码",
    "安全码",
    "动态口令",
    "完成验证",
    "进行验证",
    "身份验证",
    "安全验证",
    "双重验证",
    "两步验证",
    "二次验证",
    "登录验证",
    // Traditional
    "驗證碼",
    "驗證代碼",
    "動態碼",
    "動態密碼",
    "校驗碼",
    "授權碼",
    "登入碼",
    "確認碼",
    "一次性密碼",
    "安全碼",
    "動態口令",
    "完成驗證",
    "進行驗證",
    "身份驗證",
    "安全驗證",
    "雙重驗證",
    "兩步驗證",
    "二次驗證",
    "登入驗證",
];

const EN_OTP_KEYWORDS: &[&str] = &[
    "verification code",
    "security code",
    "sign-in code",
    "sign in code",
    "signin code",
    "login code",
    "log-in code",
    "log in code",
    "steam guard code",
    "guard code",
    "one-time password",
    "one-time passcode",
    "one-time code",
    "one time code",
    "authentication code",
    "auth code",
    "confirmation code",
    "two-factor code",
    "2fa code",
    "mfa code",
    "verify code",
    "passcode",
    "your code is",
    "is your code",
    "is your sign-in code",
    "is your login code",
    "is your passcode",
    "is your pin",
    "your sign-in code",
    "your login code",
    "use code",
    "enter this code",
    "enter the code",
    "code to sign in",
    "code to log in",
    "code to login",
    "code to verify",
    "code you need to login",
    "code you need to log in",
    "code you need to sign in",
    "code below",
    "following code",
    "verification pin",
    "otp",
];

/// App-password / client authorization code keywords (strictly scoped for 16-char letter or 4x4 grouped codes).
const APP_PASSWORD_KEYWORDS: &[&str] = &[
    "授权码",
    "授權碼",
    "授权密码",
    "授權密碼",
    "应用专用密码",
    "應用專用密碼",
    "客户端专用密码",
    "客戶端專用密碼",
    "客户端授权密码",
    "客戶端授權密碼",
    "app password",
    "app-specific password",
    "application-specific password",
    "application password",
];

/// Temporary / initial password keywords (strictly paired with a high-entropy password token;
/// policy-only notices without an actual password value are never flagged).
const TEMP_PASSWORD_KEYWORDS: &[&str] = &[
    "临时密码",
    "臨時密碼",
    "初始密码",
    "初始密碼",
    "默认密码",
    "默認密碼",
    "重置后的密码",
    "temporary password",
    "temp password",
    "initial password",
    "default password",
    "provisional password",
];

/// Tight, immediately-preceding labels that disqualify an adjacent token as an OTP.
/// Broad standalone nouns ("号码", "会议", "case", "room", "express", etc.) are intentionally
/// omitted so real prompts like "请输入以下号码完成验证：482910" are never suppressed.
const NEGATIVE_BEFORE_LABELS: &[&str] = &[
    // Chinese (Simplified)
    "订单号",
    "订单编号",
    "运单号",
    "快递单号",
    "物流单号",
    "发货单号",
    "发票号",
    "发票号码",
    "发票代码",
    "税号",
    "会议号",
    "会议室号",
    "会议id",
    "会议密码",
    "入会密码",
    "工单号",
    "工单编号",
    "合同号",
    "合同编号",
    "采购单号",
    "采购订单号",
    "图纸编号",
    "图号",
    "报告编号",
    "报告号",
    "位号",
    "房间号",
    "座位号",
    "航班号",
    "车次",
    "银行卡号",
    "卡号",
    "尾号",
    "邮编",
    "邮政编码",
    "电话",
    "联系电话",
    "客服电话",
    "手机号",
    "手机号码",
    "金额",
    "总计",
    "合计",
    "付款",
    "提取码",
    "取件码",
    "提货码",
    "取货码",
    "取餐码",
    "核销码",
    "兑换码",
    "优惠码",
    "邀请码",
    "推荐码",
    // Chinese (Traditional)
    "訂單號",
    "訂單編號",
    "運單號",
    "快遞單號",
    "發票號",
    "發票號碼",
    "發票代碼",
    "會議號",
    "會議密碼",
    "入會密碼",
    "提取碼",
    "取件碼",
    // English
    "order no",
    "order no.",
    "order number",
    "order id",
    "order #",
    "invoice no",
    "invoice no.",
    "invoice number",
    "invoice id",
    "invoice #",
    "receipt no",
    "receipt number",
    "tracking no",
    "tracking no.",
    "tracking number",
    "tracking id",
    "waybill no",
    "waybill number",
    "shipment no",
    "shipment id",
    "parcel id",
    "meeting id",
    "meeting number",
    "meeting passcode",
    "conference id",
    "room no",
    "room number",
    "case no",
    "case number",
    "case id",
    "ticket no",
    "ticket number",
    "ticket id",
    "po no",
    "po no.",
    "po number",
    "po#",
    "contract no",
    "drawing no",
    "tel",
    "phone",
    "phone no",
    "mobile",
    "zip",
    "zip code",
    "postal code",
    "pickup code",
    "pick-up code",
    "delivery code",
    "extract code",
    "extraction code",
    "share code",
    "promo code",
    "coupon code",
    "referral code",
    "invite code",
    "redeem code",
    "total",
    "amount",
    "price",
    "usd",
    "cny",
    "rmb",
    "sar",
    "eur",
    "gbp",
];

/// Chinese unit/date/counter suffixes immediately following a number that disqualify it as an OTP.
const ZH_UNIT_SUFFIXES: &[&str] = &[
    "年", "月", "日", "号", "號", "时", "時", "分", "秒", "小时", "小時", "分钟", "分鐘", "天",
    "周", "週", "人", "位", "名", "元", "块", "塊", "万", "萬", "亿", "億", "千", "百", "件",
    "份", "套", "台", "个", "個", "条", "條", "封", "次", "页", "頁", "米", "厘米", "毫米",
    "公里", "克", "千克", "公斤", "吨", "噸", "平方米", "℃", "度", "%", "％",
];

/// English currency/unit suffixes (matched with word boundary after the suffix).
const EN_UNIT_SUFFIXES: &[&str] = &[
    "usd", "cny", "rmb", "sar", "eur", "gbp", "jpy", "hkd", "km", "kg", "mg", "ml", "mb", "gb",
    "tb", "px", "em", "rem", "pt", "kpa", "mpa", "bar", "psi", "kw", "mw", "kva", "hz", "mm",
    "cm", "rpm", "kn", "nm", "vac", "vdc", "people", "users", "items", "pcs", "units", "days",
    "hours", "mins", "minutes", "seconds", "years",
];

/// Explicit authentication / password-reset / magic-link context phrases (ZH Simpl/Trad + EN).
/// Deliberately excludes ordinary workflow phrases like "请登录系统审批" or bare "Sign in" on
/// non-credentialed newsletter links.
const STRONG_AUTH_CONTEXT_SIGNALS: &[&str] = &[
    // Password reset / setup (Simplified)
    "重置密码",
    "重设密码",
    "找回密码",
    "修改密码",
    "设置新密码",
    "设置密码",
    "设定密码",
    "创建密码",
    "初始化密码",
    "忘记密码",
    "密码重置",
    // Password reset / setup (Traditional)
    "重設密碼",
    "重置密碼",
    "找回密碼",
    "修改密碼",
    "設定新密碼",
    "設定密碼",
    "建立密碼",
    "忘記密碼",
    "密碼重設",
    // Magic login / verification / onboarding (Simplified)
    "登录链接",
    "一键登录",
    "魔法链接",
    "免密登录",
    "快捷登录",
    "确认登录",
    "完成登录",
    "点击登录",
    "验证邮箱",
    "验证您的邮箱",
    "确认邮箱",
    "激活账号",
    "激活账户",
    "启用账号",
    "完成注册",
    "接受邀请",
    // Magic login / verification / onboarding (Traditional)
    "登入連結",
    "登入鏈接",
    "一鍵登入",
    "魔法連結",
    "免密登入",
    "確認登入",
    "完成登入",
    "點擊登入",
    "驗證郵箱",
    "驗證電子郵件",
    "確認郵箱",
    "啟用帳號",
    "啟用帳戶",
    "完成註冊",
    "接受邀請",
    // English
    "reset password",
    "reset your password",
    "password reset",
    "set password",
    "set your password",
    "set up password",
    "set up your password",
    "setup password",
    "create password",
    "create your password",
    "choose a password",
    "forgot password",
    "forgot your password",
    "change your password",
    "set a new password",
    "recover your account",
    "account recovery",
    "magic link",
    "sign-in link",
    "sign in link",
    "login link",
    "log-in link",
    "one-time link",
    "one time link",
    "click here to sign in",
    "click here to log in",
    "click to sign in",
    "click to login",
    "click to log in",
    "complete your sign-in",
    "finish signing in",
    "finish logging in",
    "verify your email",
    "verify email",
    "confirm your email",
    "confirm email",
    "activate your account",
    "complete registration",
    "complete your registration",
    "accept invite",
    "accept invitation",
    "accept your invitation",
];

/// Path words denoting account invitation / onboarding flows where an explicit `*_token`/`*_code`/`*_key`
/// paired with activate/join/set-password context grants account access.
const INVITE_ONBOARD_PATH_WORDS: &[&str] = &[
    "invite",
    "invitation",
    "accept",
    "join",
    "onboard",
    "register",
    "signup",
    "setup",
];

const INVITE_ONBOARD_CONTEXT_SIGNALS: &[&str] = &[
    "设置密码",
    "設定密碼",
    "激活",
    "啟用",
    "加入",
    "接受邀请",
    "接受邀請",
    "set password",
    "create password",
    "activate",
    "join",
    "accept invite",
    "accept invitation",
];

/// Broader UI-only magic-link context phrases (used when paired with a credentialed HTTPS URL).
const UI_MAGIC_CONTEXT_SIGNALS: &[&str] = &["sign in", "sign-in", "log in", "log-in"];

/// Static file extensions that are never authentication links.
const STATIC_ASSET_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".ico", ".css", ".js", ".woff", ".woff2",
    ".pdf", ".zip", ".gz", ".tar", ".mp4", ".mp3",
];

/// Path segments that explicitly indicate non-authentication destinations (unsubscribe, commerce,
/// meetings, source-control PR/issue/commit links). Notably does NOT contain `help` or `support`.
const NON_AUTH_PATH_SEGMENTS: &[&str] = &[
    "unsubscribe",
    "unsubscribe-all",
    "optout",
    "opt-out",
    "opt_out",
    "privacy",
    "privacy-policy",
    "terms",
    "terms-of-service",
    "preferences",
    "email-preferences",
    "manage-preferences",
    "order",
    "orders",
    "invoice",
    "invoices",
    "shipment",
    "shipping",
    "tracking",
    "delivery",
    "waybill",
    "booking",
    "receipt",
    "payment",
    "checkout",
    "meeting",
    "meetings",
    "calendar",
    "event",
    "events",
    "rsvp",
    "pull",
    "pulls",
    "issues",
    "commit",
    "commits",
    "merge_requests",
    "blob",
    "tree",
    "compare",
    "actions",
    "runs",
    "releases",
    "tags",
    "wiki",
    "discussions",
];

/// Query parameter keys that are explicitly navigation/analytics/business parameters, NEVER auth credentials.
const NON_CREDENTIAL_QUERY_KEYS: &[&str] = &[
    "redirect",
    "redirect_uri",
    "redirect_url",
    "next",
    "return",
    "return_url",
    "return_to",
    "returnto",
    "continue",
    "goto",
    "target",
    "dest",
    "destination",
    "callback_url",
    "ref",
    "source",
    "src",
    "campaign",
    "medium",
    "content",
    "term",
    "lang",
    "locale",
    "hl",
    "tab",
    "page",
    "p",
    "id",
    "order_id",
    "orderid",
    "invoice_id",
    "requestid",
    "request_id",
    "ticketno",
    "ticket_no",
    "ticket_id",
    "ticketid",
    "taskid",
    "task_id",
    "course_id",
    "courseid",
    "e",
    "usp",
    "room",
    "meeting_id",
    "email",
    "user",
    "username",
    "account",
];

/// Explicit query/fragment parameter keys that carry authentication / reset credentials.
const EXPLICIT_CREDENTIAL_QUERY_KEYS: &[&str] = &[
    "token",
    "access_token",
    "auth_token",
    "login_token",
    "reset_token",
    "verify_token",
    "session_token",
    "id_token",
    "magic_token",
    "magic",
    "code",
    "auth_code",
    "verify_code",
    "reset_code",
    "oobcode",
    "otp",
    "key",
    "auth_key",
    "reset_key",
    "sig",
    "signature",
    "hash",
    "nonce",
    "jwt",
    "secret",
    "ticket",
    "st",
    "auth",
    "reset",
    "verify",
    "passkey",
    "challenge",
    "credential",
];

/// Short 1-letter query keys accepted ONLY when paired with a strongly random-looking value.
const SHORT_CREDENTIAL_QUERY_KEYS: &[&str] = &["t", "k", "c", "v"];

const COMMON_NON_CREDENTIAL_VALUES: &[&str] = &[
    "true",
    "false",
    "yes",
    "no",
    "on",
    "off",
    "login",
    "signin",
    "home",
    "index",
    "default",
    "newsletter",
    "email",
    "web",
    "mobile",
    "desktop",
    "en",
    "zh",
    "cn",
    "us",
];

/// Strong single-word auth path tokens (exact word match inside path segments).
const STRONG_AUTH_SINGLE_WORDS: &[&str] = &[
    "magic",
    "magiclink",
    "onetime",
    "otp",
    "passwordless",
    "resetpassword",
    "passwordreset",
    "forgotpassword",
    "recoverpassword",
];

/// Strong consecutive word pairs inside a path (within a segment or across adjacent segments).
const STRONG_AUTH_WORD_PAIRS: &[(&str, &str)] = &[
    ("reset", "password"),
    ("password", "reset"),
    ("forgot", "password"),
    ("recover", "password"),
    ("password", "recover"),
    ("password", "recovery"),
    ("account", "recovery"),
    ("account", "reset"),
    ("reset", "pwd"),
    ("reset", "passwd"),
    ("magic", "link"),
    ("login", "magic"),
    ("signin", "magic"),
    ("auth", "magic"),
    ("one", "time"),
    ("verify", "email"),
    ("email", "verify"),
    ("confirm", "email"),
    ("email", "confirm"),
    ("activate", "account"),
    ("account", "activate"),
    ("verify", "account"),
    ("account", "verify"),
    ("auth", "callback"),
    ("oauth", "callback"),
    ("sso", "callback"),
    ("login", "callback"),
    ("signin", "callback"),
    ("login", "verify"),
    ("signin", "verify"),
    ("login", "otp"),
    ("signin", "otp"),
];

/// Generic auth path words (exact word match inside path segments).
const GENERIC_AUTH_WORDS: &[&str] = &[
    "login",
    "signin",
    "verify",
    "activate",
    "recover",
    "recovery",
    "reset",
    "auth",
    "sso",
    "oauth",
    "2fa",
    "mfa",
    "confirm",
    "validate",
    "callback",
];

const GENERIC_AUTH_WORD_PAIRS: &[(&str, &str)] = &[("sign", "in"), ("log", "in")];

#[derive(Debug, Clone, Copy)]
struct OtpScanOptions {
    allow_grouped: bool,
    allow_alpha_grouped: bool,
    reject_years_always: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UrlCredentialKind {
    None,
    QueryParam,
    PathToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UrlPathAuthStrength {
    None,
    Generic,
    Strong,
}

#[derive(Debug)]
struct ParsedUrl {
    normalized_url: String,
    host: String,
    is_https: bool,
    path_segments: Vec<String>,
    query_pairs: Vec<(String, String)>,
}

fn is_word_boundary_char(c: char) -> bool {
    !c.is_ascii_alphanumeric() && c != '_'
}

/// Normalizes fullwidth ASCII digits/letters, typographic hyphens, and NBSP/ideographic spaces
/// into plain ASCII so OTP scanning handles `４８２９１０`, `482–910`, and `482\u{00A0}910`
/// uniformly while keeping UTF-8 byte offsets aligned with `to_ascii_lowercase()`.
fn normalize_for_otp(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{FF10}'..='\u{FF19}' => {
                out.push((b'0' + (ch as u32 - 0xFF10) as u8) as char);
            }
            '\u{FF21}'..='\u{FF3A}' => {
                out.push((b'A' + (ch as u32 - 0xFF21) as u8) as char);
            }
            '\u{FF41}'..='\u{FF5A}' => {
                out.push((b'a' + (ch as u32 - 0xFF41) as u8) as char);
            }
            '\u{FF0D}' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' => out.push('-'),
            '\u{00A0}' | '\u{2002}'..='\u{2009}' | '\u{3000}' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn is_meeting_passcode_context(text_lower: &str, kw_start: usize, subject_lower: &str) -> bool {
    let win_start = text_lower.ceil_char_boundary(kw_start.saturating_sub(180));
    let before = &text_lower[win_start..kw_start];
    let meeting_markers = [
        "meeting id",
        "zoom meeting",
        "join zoom",
        "teams meeting",
        "join meeting",
        "webex",
        "conference id",
        "calendar invite",
        "会议号",
        "腾讯会议",
        "飞书会议",
    ];
    if meeting_markers.iter().any(|m| before.contains(m)) {
        return true;
    }
    if (subject_lower.contains("meeting")
        || subject_lower.contains("zoom")
        || subject_lower.contains("teams")
        || subject_lower.contains("webex")
        || subject_lower.contains("会议"))
        && !(subject_lower.contains("sign in")
            || subject_lower.contains("sign-in")
            || subject_lower.contains("login")
            || subject_lower.contains("verify")
            || subject_lower.contains("account")
            || subject_lower.contains("登录")
            || subject_lower.contains("验证"))
    {
        return true;
    }
    false
}

fn is_invoice_checksum_context(text_lower: &str, kw_start: usize, subject_lower: &str) -> bool {
    let win_start = text_lower.ceil_char_boundary(kw_start.saturating_sub(180));
    let win_end = text_lower.floor_char_boundary((kw_start + 120).min(text_lower.len()));
    let around = &text_lower[win_start..win_end];
    let markers = [
        "发票代码",
        "发票号码",
        "發票代碼",
        "發票號碼",
        "增值税",
        "增值稅",
        "电子发票",
        "電子發票",
        "税务平台",
        "税务局",
        "发票真伪",
        "發票真偽",
        "税号",
    ];
    markers
        .iter()
        .any(|m| around.contains(m) || subject_lower.contains(m))
}

fn find_all_keyword_spans(text_lower: &str, subject_lower: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for kw in ZH_OTP_KEYWORDS {
        let mut start = 0;
        while let Some(rel) = text_lower[start..].find(kw) {
            let pos = start + rel;
            if (*kw == "校验码" || *kw == "校驗碼")
                && is_invoice_checksum_context(text_lower, pos, subject_lower)
            {
                start = pos + kw.len();
                continue;
            }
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
                if *kw == "passcode" && is_meeting_passcode_context(text_lower, pos, subject_lower) {
                    start = end;
                    continue;
                }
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

/// Checks whether a disqualifying label immediately precedes `tok_start`.
/// Bounded to at most 96 bytes before `tok_start` so cost is strictly O(1) per token.
fn nearest_preceding_negative(text_lower: &str, tok_start: usize) -> bool {
    let byte_start = text_lower.ceil_char_boundary(tok_start.saturating_sub(96));
    let raw_before = text_lower[byte_start..tok_start].trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ':' | '：' | '#' | '-' | '—' | '是' | '为' | '為')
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
    let before_win = text.ceil_char_boundary(tok_start.saturating_sub(16));
    let before_non_ws = text[before_win..tok_start]
        .chars()
        .rev()
        .find(|c| !c.is_whitespace());
    if matches!(
        before_non_ws,
        Some('$' | '¥' | '￥' | '€' | '£' | '+' | '#' | '@' | '.' | '/')
    ) {
        return true;
    }
    // Check immediately following unit on the same line (allow spaces/tabs, never newline).
    let after_same_line = text[tok_end..].trim_start_matches([' ', '\t']);
    if ZH_UNIT_SUFFIXES
        .iter()
        .any(|u| after_same_line.starts_with(u))
    {
        return true;
    }
    let after_win_end = text.floor_char_boundary((tok_end + 24).min(text.len()));
    let after_lower = text[tok_end..after_win_end]
        .trim_start_matches([' ', '\t'])
        .to_ascii_lowercase();
    for unit in EN_UNIT_SUFFIXES {
        if let Some(rest) = after_lower.strip_prefix(unit)
            && rest.chars().next().is_none_or(is_word_boundary_char)
        {
            return true;
        }
    }
    false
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

/// Finds the best proximity score to any OTP keyword in O(log K) via binary search.
fn best_keyword_proximity(
    text: &str,
    kw_spans: &[(usize, usize)],
    byte_start: usize,
    byte_end: usize,
    max_after_dist: usize,
) -> Option<(i32, bool, bool)> {
    // First keyword span with ks >= byte_start (actually partition by ke <= byte_start).
    let idx = kw_spans.partition_point(|&(_, ke)| ke <= byte_start);
    let mut best_score = i32::MIN;
    let mut very_close_after = false;
    let mut is_after_kw = false;

    // Nearest preceding keyword (idx - 1), and check idx - 2 if overlapping spans exist.
    for back in 1..=2usize {
        if let Some(prev_i) = idx.checked_sub(back) {
            let &(_, ke) = &kw_spans[prev_i];
            if ke <= byte_start {
                let dist = char_len_between(text, ke, byte_start);
                if dist <= max_after_dist {
                    let s = 120 - (dist as i32);
                    if s > best_score {
                        best_score = s;
                        very_close_after = dist <= 12;
                        is_after_kw = true;
                    }
                }
            }
        }
    }

    // Nearest following keyword starting at or after byte_end.
    let fwd_idx = kw_spans.partition_point(|&(ks, _)| ks < byte_end);
    if let Some(&(ks, _)) = kw_spans.get(fwd_idx) {
        let dist = char_len_between(text, byte_end, ks);
        if dist <= 32 {
            let s = 80 - (dist as i32);
            if s > best_score {
                best_score = s;
                very_close_after = false;
                is_after_kw = false;
            }
        }
    }

    if best_score == i32::MIN {
        None
    } else {
        Some((best_score, very_close_after, is_after_kw))
    }
}

fn collect_alnum_runs(text: &str) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        runs.push((start, i));
    }
    runs
}

fn extract_otp_from_normalized(
    norm: &str,
    subject_lower: &str,
    base_bonus: i32,
    opts: OtpScanOptions,
    max_after_dist: usize,
) -> Option<(String, i32)> {
    // ASCII-only lowercasing keeps byte indices 1:1 with `norm` even for Unicode characters
    // whose full case folding changes byte length (e.g. `İ` U+0130, `K` U+212A).
    let lower = norm.to_ascii_lowercase();
    let kw_spans = find_all_keyword_spans(&lower, subject_lower);
    if kw_spans.is_empty() {
        return None;
    }

    let runs = collect_alnum_runs(norm);
    let mut best: Option<(String, i32)> = None;

    // 1. Check grouped OTP candidates when enabled (e.g. `482 910`, `482-910`, `4829-1034`, `ABCD-EFGH`).
    if opts.allow_grouped {
        for i in 0..runs.len() {
            // 2-group hyphenated or space-separated (`3+3` or `4+4`).
            if i + 1 < runs.len() {
                let (s0, e0) = runs[i];
                let (s1, e1) = runs[i + 1];
                let sep = &norm[e0..s1];
                let t0 = &norm[s0..e0];
                let t1 = &norm[s1..e1];
                let same_group_len = (t0.len() == 3 && t1.len() == 3)
                    || (t0.len() == 4 && t1.len() == 4);
                let prev_is_hyphen = i > 0 && &norm[runs[i - 1].1..s0] == "-";
                let next_is_hyphen = i + 2 < runs.len() && &norm[e1..runs[i + 2].0] == "-";

                if same_group_len && !prev_is_hyphen && !next_is_hyphen {
                    let both_digits = t0.bytes().all(|b| b.is_ascii_digit())
                        && t1.bytes().all(|b| b.is_ascii_digit());
                    let both_upper_alnum = t0
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                        && t1
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
                    let has_any_digit = t0.bytes().any(|b| b.is_ascii_digit())
                        || t1.bytes().any(|b| b.is_ascii_digit());

                    let valid_group = if sep == "-" {
                        both_digits || (opts.allow_alpha_grouped && both_upper_alnum)
                    } else if sep == " " && both_digits {
                        let prev_space_digits = i > 0
                            && &norm[runs[i - 1].1..s0] == " "
                            && norm[runs[i - 1].0..runs[i - 1].1]
                                .bytes()
                                .all(|b| b.is_ascii_digit());
                        let next_space_digits = i + 2 < runs.len()
                            && &norm[e1..runs[i + 2].0] == " "
                            && norm[runs[i + 2].0..runs[i + 2].1]
                                .bytes()
                                .all(|b| b.is_ascii_digit());
                        !prev_space_digits && !next_space_digits
                    } else {
                        false
                    };

                    if valid_group
                        && !is_currency_or_unit_adjacent(norm, s0, e1)
                        && !is_part_of_phone_or_date(norm, s0, e1)
                        && !nearest_preceding_negative(&lower, s0)
                        && let Some((kw_score, _, is_after_kw)) =
                            best_keyword_proximity(norm, &kw_spans, s0, e1, max_after_dist)
                    {
                        // All-letter hyphenated codes (e.g. `ABCD-EFGH`) must follow an OTP keyword.
                        if has_any_digit || is_after_kw {
                            let combined = format!("{t0}{t1}");
                            let score = base_bonus + kw_score + if both_digits { 30 } else { 18 };
                            if best.as_ref().is_none_or(|(_, prev)| score > *prev) {
                                best = Some((combined, score));
                            }
                        }
                    }
                }
            }

            // 3-group space-separated `2+2+2` digits (e.g. `48 29 10`).
            if i + 2 < runs.len() {
                let (s0, e0) = runs[i];
                let (s1, e1) = runs[i + 1];
                let (s2, e2) = runs[i + 2];
                let t0 = &norm[s0..e0];
                let t1 = &norm[s1..e1];
                let t2 = &norm[s2..e2];
                if t0.len() == 2
                    && t1.len() == 2
                    && t2.len() == 2
                    && &norm[e0..s1] == " "
                    && &norm[e1..s2] == " "
                    && t0.bytes().all(|b| b.is_ascii_digit())
                    && t1.bytes().all(|b| b.is_ascii_digit())
                    && t2.bytes().all(|b| b.is_ascii_digit())
                {
                    let prev_space_digits = i > 0
                        && &norm[runs[i - 1].1..s0] == " "
                        && norm[runs[i - 1].0..runs[i - 1].1]
                            .bytes()
                            .all(|b| b.is_ascii_digit());
                    let next_space_digits = i + 3 < runs.len()
                        && &norm[e2..runs[i + 3].0] == " "
                        && norm[runs[i + 3].0..runs[i + 3].1]
                            .bytes()
                            .all(|b| b.is_ascii_digit());
                    if !prev_space_digits
                        && !next_space_digits
                        && !is_currency_or_unit_adjacent(norm, s0, e2)
                        && !is_part_of_phone_or_date(norm, s0, e2)
                        && !nearest_preceding_negative(&lower, s0)
                        && let Some((kw_score, _, _)) =
                            best_keyword_proximity(norm, &kw_spans, s0, e2, max_after_dist)
                    {
                        let combined = format!("{t0}{t1}{t2}");
                        let score = base_bonus + kw_score + 26;
                        if best.as_ref().is_none_or(|(_, prev)| score > *prev) {
                            best = Some((combined, score));
                        }
                    }
                }
            }

            // Per-character spaced/table-cell codes (`4 8 2 9 1 0`, `<td>4</td><td>8</td>...`, `K 7 M 2 Q`).
            let (s0, e0) = runs[i];
            if e0 - s0 == 1 && i + 3 < runs.len() {
                let first_sep = &norm[e0..runs[i + 1].0];
                if first_sep == " " || first_sep == "-" {
                    let prev_same = i > 0
                        && (runs[i - 1].1 - runs[i - 1].0) == 1
                        && &norm[runs[i - 1].1..s0] == first_sep;
                    if !prev_same {
                        let mut end_i = i;
                        while end_i + 1 < runs.len()
                            && (runs[end_i + 1].1 - runs[end_i + 1].0) == 1
                            && &norm[runs[end_i].1..runs[end_i + 1].0] == first_sep
                        {
                            end_i += 1;
                            if end_i - i + 1 > 9 {
                                break;
                            }
                        }
                        let seq_len = end_i - i + 1;
                        if (4..=8).contains(&seq_len) {
                            let mut combined = String::with_capacity(seq_len);
                            let mut all_digits = true;
                            let mut all_upper_alnum = true;
                            let mut any_digit = false;
                            for &(rs, re) in &runs[i..=end_i] {
                                let b = norm.as_bytes()[rs];
                                combined.push(b as char);
                                if b.is_ascii_digit() {
                                    any_digit = true;
                                } else {
                                    all_digits = false;
                                }
                                if !(b.is_ascii_digit() || b.is_ascii_uppercase()) {
                                    all_upper_alnum = false;
                                }
                                let _ = re;
                            }
                            let span_end = runs[end_i].1;
                            let valid_seq = all_digits || (seq_len >= 5 && all_upper_alnum && any_digit);
                            if valid_seq
                                && !is_currency_or_unit_adjacent(norm, s0, span_end)
                                && !is_part_of_phone_or_date(norm, s0, span_end)
                                && !nearest_preceding_negative(&lower, s0)
                                && let Some((kw_score, very_close_after_kw, _)) =
                                    best_keyword_proximity(norm, &kw_spans, s0, span_end, max_after_dist)
                                && !(is_likely_year(&combined)
                                    && (opts.reject_years_always || !very_close_after_kw))
                            {
                                let score = base_bonus + kw_score + if all_digits { 28 } else { 18 };
                                if best.as_ref().is_none_or(|(_, prev)| score > *prev) {
                                    best = Some((combined, score));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Check single ungrouped tokens (`482910`, `AB12CD`, `G-482910`, etc.).
    for &(byte_start, byte_end) in &runs {
        let tok = &norm[byte_start..byte_end];
        if !is_valid_otp_token(tok) {
            continue;
        }
        if is_currency_or_unit_adjacent(norm, byte_start, byte_end)
            || is_part_of_phone_or_date(norm, byte_start, byte_end)
        {
            continue;
        }
        if nearest_preceding_negative(&lower, byte_start) {
            continue;
        }
        let Some((kw_score, very_close_after_kw, _)) =
            best_keyword_proximity(norm, &kw_spans, byte_start, byte_end, max_after_dist)
        else {
            continue;
        };
        if is_likely_year(tok) && (opts.reject_years_always || !very_close_after_kw) {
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

fn find_phrase_spans(text_lower: &str, phrases: &[&str]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for kw in phrases {
        let mut start = 0;
        while let Some(rel) = text_lower[start..].find(kw) {
            let pos = start + rel;
            let end = pos + kw.len();
            if kw.is_ascii() {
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
            } else {
                spans.push((pos, end));
            }
            start = end;
        }
    }
    spans.sort_unstable();
    spans
}

/// Detects 16-char pure-letter/alnum email authorization codes & app passwords
/// (contiguous `abcdwxyzabcdwxyz` or 4x4 grouped `abcd wxyz abcd wxyz`) strictly
/// within app-password / auth-code contexts.
fn has_app_password_in_text(text: &str) -> bool {
    let norm = normalize_for_otp(text);
    let lower = norm.to_ascii_lowercase();
    let kw_spans = find_phrase_spans(&lower, APP_PASSWORD_KEYWORDS);
    if kw_spans.is_empty() {
        return false;
    }
    let runs = collect_alnum_runs(&norm);

    // 1. 4x4 grouped (`abcd wxyz abcd wxyz` or `abcd-wxyz-abcd-wxyz`).
    for i in 0..runs.len() {
        if i + 3 < runs.len() {
            let (s0, e0) = runs[i];
            let (s1, e1) = runs[i + 1];
            let (s2, e2) = runs[i + 2];
            let (s3, e3) = runs[i + 3];
            let sep = &norm[e0..s1];
            if (e0 - s0) == 4
                && (e1 - s1) == 4
                && (e2 - s2) == 4
                && (e3 - s3) == 4
                && (sep == " " || sep == "-")
                && &norm[e1..s2] == sep
                && &norm[e2..s3] == sep
                && !nearest_preceding_negative(&lower, s0)
                && !is_currency_or_unit_adjacent(&norm, s0, e3)
                && best_keyword_proximity(&norm, &kw_spans, s0, e3, 48).is_some()
            {
                return true;
            }
        }
    }

    // 2. Contiguous 16-char pure letters (e.g. `abcdwxyzabcdwxyz`) or 12..=24 char mixed/digit secret.
    for &(bs, be) in &runs {
        let tok = &norm[bs..be];
        let len = tok.len();
        let has_digit = tok.bytes().any(|b| b.is_ascii_digit());
        let has_upper = tok.bytes().any(|b| b.is_ascii_uppercase());
        let has_lower = tok.bytes().any(|b| b.is_ascii_lowercase());
        let valid_secret = (len == 16 && tok.bytes().all(|b| b.is_ascii_alphabetic()))
            || ((12..=24).contains(&len) && has_digit && (has_upper || has_lower))
            || ((14..=24).contains(&len) && has_upper && has_lower);
        if !valid_secret {
            continue;
        }
        // Reject tokens inside URLs or email addresses.
        let prev = norm[..bs].chars().next_back();
        let next = norm[be..].chars().next();
        if matches!(prev, Some('/' | '@' | '=' | '.' | '-')) || matches!(next, Some('/' | '@' | '.')) {
            continue;
        }
        if nearest_preceding_negative(&lower, bs) || is_currency_or_unit_adjacent(&norm, bs, be) {
            continue;
        }
        if best_keyword_proximity(&norm, &kw_spans, bs, be, 48).is_some() {
            return true;
        }
    }
    false
}

fn is_policy_modal_connector(conn_lower: &str) -> bool {
    const POLICY_WORDS: &[&str] = &[
        "must", "should", "shall", "policy", "rule", "rules", "guideline", "within",
        "at least", "characters", "须", "必须", "规则", "规定", "政策", "要求", "至少", "不少于", "建议",
    ];
    POLICY_WORDS.iter().any(|w| conn_lower.contains(w))
}

fn looks_like_email_or_version_or_std(tok: &str) -> bool {
    if let Some((_, domain)) = tok.split_once('@')
        && domain.contains('.')
        && domain
            .split('.')
            .next_back()
            .is_some_and(|tld| (2..=6).contains(&tld.len()) && tld.bytes().all(|b| b.is_ascii_alphabetic()))
    {
        return true;
    }
    // ISO date `YYYY-MM-DD`
    if tok.len() == 10
        && tok.as_bytes()[4] == b'-'
        && tok.as_bytes()[7] == b'-'
        && tok.bytes().enumerate().all(|(i, b)| matches!(i, 4 | 7) || b.is_ascii_digit())
    {
        return true;
    }
    // Standard/doc code like `ISO-27001`, `ASME-2023`, `WPQ-2026`
    if let Some((pfx, num)) = tok.split_once('-')
        && (2..=6).contains(&pfx.len())
        && pfx.bytes().all(|b| b.is_ascii_uppercase())
        && (3..=6).contains(&num.len())
        && num.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    // Version string like `v2.1.0`
    if (tok.starts_with('v') || tok.starts_with('V'))
        && tok.contains('.')
        && tok[1..].bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        return true;
    }
    false
}

/// Detects temporary/initial passwords (`Xy7#kp29`, `Xy7kp29Q`, etc., allowing symbols)
/// strictly following an explicit temporary/initial password assignment while leaving
/// policy-only notices untouched.
fn has_temp_password_in_text(text: &str) -> bool {
    let norm = normalize_for_otp(text);
    let lower = norm.to_ascii_lowercase();
    let kw_spans = find_phrase_spans(&lower, TEMP_PASSWORD_KEYWORDS);
    if kw_spans.is_empty() {
        return false;
    }

    for &(_, ke) in &kw_spans {
        let search_end = norm.floor_char_boundary((ke + 72).min(norm.len()));
        let window = &norm[ke..search_end];
        let mut cursor = 0usize;
        while cursor < window.len() {
            let wb = window.as_bytes();
            if !(0x21..=0x7E).contains(&wb[cursor]) {
                cursor += 1;
                continue;
            }
            let start = cursor;
            while cursor < window.len() && (0x21..=0x7E).contains(&wb[cursor]) {
                cursor += 1;
            }
            let raw = &window[start..cursor];
            let trimmed = raw.trim_matches(|c: char| {
                matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>')
            });
            if !(6..=32).contains(&trimmed.len()) {
                continue;
            }
            let trimmed_lower = trimmed.to_ascii_lowercase();
            if trimmed_lower.starts_with("http://")
                || trimmed_lower.starts_with("https://")
                || looks_like_email_or_version_or_std(trimmed)
                || looks_like_prose_slug(trimmed)
            {
                continue;
            }

            let tok_offset_in_window = start + raw.find(trimmed).unwrap_or(0);
            let conn = &window[..tok_offset_in_window];
            if conn.chars().count() > 24
                || conn.contains('。')
                || conn.contains(". ")
                || conn.contains('；')
                || conn.contains("; ")
                || is_policy_modal_connector(&conn.to_ascii_lowercase())
            {
                continue;
            }

            let abs_start = ke + tok_offset_in_window;
            let abs_end = abs_start + trimmed.len();
            if is_currency_or_unit_adjacent(&norm, abs_start, abs_end)
                || nearest_preceding_negative(&lower, abs_start)
            {
                continue;
            }

            let digits = trimmed.bytes().filter(u8::is_ascii_digit).count();
            let upper = trimmed.bytes().filter(u8::is_ascii_uppercase).count();
            let lower_cnt = trimmed.bytes().filter(u8::is_ascii_lowercase).count();
            let letters = upper + lower_cnt;
            let symbols = trimmed
                .bytes()
                .filter(|b| matches!(b, b'!' | b'@' | b'#' | b'$' | b'%' | b'^' | b'&' | b'*' | b'+' | b'=' | b'?' | b'~' | b'_'))
                .count();

            // Require real password entropy: (letters + digits), (letters + password symbol),
            // or (6..=8 pure digits right after temporary/initial password).
            let looks_like_password = (letters > 0 && digits > 0)
                || (letters > 0 && symbols > 0)
                || (digits == trimmed.len() && (6..=8).contains(&trimmed.len()));
            if looks_like_password {
                return true;
            }
        }
    }
    false
}

fn extract_otp_from_text(
    text: &str,
    subject_lower: &str,
    base_bonus: i32,
    opts: OtpScanOptions,
) -> Option<(String, i32)> {
    let norm = normalize_for_otp(text);
    extract_otp_from_normalized(&norm, subject_lower, base_bonus, opts, 64)
}

fn trim_url_trailing(raw: &str) -> &str {
    raw.trim_end_matches(|c: char| {
        matches!(
            c,
            '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '>' | '"' | '\'' | '。' | '，' | '；' | '）'
        )
    })
}

fn parse_url(raw_url: &str, allow_http: bool, allow_local_or_ip: bool) -> Option<ParsedUrl> {
    let url = trim_url_trailing(raw_url.trim());
    if url.len() < 11 || url.len() > 2048 || url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    let (is_https, rest) = if url
        .as_bytes()
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"https://"))
    {
        (true, &url[8..])
    } else if allow_http
        && url
            .as_bytes()
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"http://"))
    {
        (false, &url[7..])
    } else {
        return None;
    };

    let (before_frag, frag_opt) = match rest.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let (authority, path_and_query) = match before_frag.find(['/', '?']) {
        Some(idx) => (&before_frag[..idx], &before_frag[idx..]),
        None => (before_frag, ""),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    if !allow_local_or_ip
        && (!host.contains('.')
            || host == "localhost"
            || host.parse::<std::net::IpAddr>().is_ok())
    {
        return None;
    }
    let (path, query_opt) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_and_query, None),
    };
    let path_segments: Vec<String> = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    if let Some(last_seg) = path_segments.last() {
        let last_lower = last_seg.to_ascii_lowercase();
        if STATIC_ASSET_EXTENSIONS
            .iter()
            .any(|ext| last_lower.ends_with(ext))
        {
            return None;
        }
    }

    let mut query_pairs = Vec::new();
    for source in [query_opt, frag_opt.filter(|f| f.contains('='))]
        .into_iter()
        .flatten()
    {
        for part in source.split('&') {
            if let Some((k, v)) = part.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().to_string();
                if !key.is_empty() && !val.is_empty() {
                    query_pairs.push((key, val));
                }
            }
        }
    }

    Some(ParsedUrl {
        normalized_url: url.to_string(),
        host,
        is_https,
        path_segments,
        query_pairs,
    })
}

fn has_non_auth_path_segment(segments: &[String]) -> bool {
    segments.iter().any(|seg| {
        let lower = seg.to_ascii_lowercase();
        NON_AUTH_PATH_SEGMENTS.contains(&lower.as_str())
    })
}

fn tokenize_path_words(segments: &[String]) -> Vec<String> {
    let mut words = Vec::new();
    for seg in segments {
        for part in seg.split(['-', '_', '.']) {
            if !part.is_empty() {
                words.push(part.to_ascii_lowercase());
            }
        }
    }
    words
}

fn classify_url_path_auth(segments: &[String]) -> UrlPathAuthStrength {
    let words = tokenize_path_words(segments);
    if words.is_empty() {
        return UrlPathAuthStrength::None;
    }
    for w in &words {
        if STRONG_AUTH_SINGLE_WORDS.contains(&w.as_str()) {
            return UrlPathAuthStrength::Strong;
        }
    }
    for pair in words.windows(2) {
        let a = pair[0].as_str();
        let b = pair[1].as_str();
        if STRONG_AUTH_WORD_PAIRS.contains(&(a, b)) {
            return UrlPathAuthStrength::Strong;
        }
    }
    for w in &words {
        if GENERIC_AUTH_WORDS.contains(&w.as_str()) {
            return UrlPathAuthStrength::Generic;
        }
    }
    for pair in words.windows(2) {
        let a = pair[0].as_str();
        let b = pair[1].as_str();
        if GENERIC_AUTH_WORD_PAIRS.contains(&(a, b)) {
            return UrlPathAuthStrength::Generic;
        }
    }
    UrlPathAuthStrength::None
}

fn is_uuid_like(s: &str) -> bool {
    if s.len() != 36 {
        return false;
    }
    let b = s.as_bytes();
    b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b.iter()
            .enumerate()
            .all(|(idx, &ch)| matches!(idx, 8 | 13 | 18 | 23) || ch.is_ascii_hexdigit())
}

fn is_jwt_like(s: &str) -> bool {
    if s.len() < 24 {
        return false;
    }
    let mut parts = s.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(p1), Some(p2), Some(p3), None) => {
            p1.len() >= 6
                && p2.len() >= 6
                && p3.len() >= 6
                && [p1, p2, p3].iter().all(|p| {
                    p.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
                })
        }
        _ => false,
    }
}

/// Returns `true` for human-readable hyphen/underscore slugs such as
/// `john-smith-2024`, `authority-approves-plan-2026`, `2026-planning-guide`, `sso-rollout-plan-2026`.
fn looks_like_prose_slug(s: &str) -> bool {
    for sep in ['-', '_'] {
        if s.contains(sep) {
            let parts: Vec<&str> = s.split(sep).filter(|p| !p.is_empty()).collect();
            if parts.len() >= 2 {
                let lowercase_word_parts = parts
                    .iter()
                    .filter(|p| p.len() >= 2 && p.bytes().all(|b| b.is_ascii_lowercase()))
                    .count();
                if lowercase_word_parts >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// Rejects sequential business/date identifiers like `task482910`, `report2026`, `plan2026`, `order123456`.
fn looks_like_word_plus_digits(s: &str) -> bool {
    let bytes = s.as_bytes();
    let first_digit = bytes.iter().position(u8::is_ascii_digit);
    let Some(idx) = first_digit else {
        return false;
    };
    if !(2..=14).contains(&idx) {
        return false;
    }
    let digit_len = bytes.len() - idx;
    if !(1..=8).contains(&digit_len) {
        return false;
    }
    bytes[..idx].iter().all(u8::is_ascii_lowercase)
        && bytes[idx..].iter().all(u8::is_ascii_digit)
}

fn looks_like_credential_value(val: &str, strict_short_key: bool, ui_lenient: bool) -> bool {
    if val.is_empty() || val.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return false;
    }
    let lower = val.to_ascii_lowercase();
    if COMMON_NON_CREDENTIAL_VALUES.contains(&lower.as_str()) {
        return false;
    }
    if is_uuid_like(val) || is_jwt_like(val) {
        return true;
    }
    if looks_like_prose_slug(val) {
        return false;
    }
    let digits = val.bytes().filter(u8::is_ascii_digit).count();
    let upper = val.bytes().filter(u8::is_ascii_uppercase).count();
    let lower_cnt = val.bytes().filter(u8::is_ascii_lowercase).count();
    let letters = upper + lower_cnt;

    if strict_short_key {
        return val.len() >= 14
            && ((digits > 0 && letters > 0) || (upper > 0 && lower_cnt > 0));
    }
    if ui_lenient && val.len() >= 2 {
        return true;
    }
    if val.len() >= 12 {
        return true;
    }
    if val.len() >= 6 && digits > 0 && letters > 0 {
        return true;
    }
    if val.len() >= 8 && val.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    if (6..=8).contains(&val.len()) && digits == val.len() {
        return true;
    }
    if val.len() >= 6 && upper > 0 && lower_cnt > 0 {
        return true;
    }
    if val.len() >= 8 && val.bytes().any(|b| matches!(b, b'_' | b'+' | b'/' | b'.')) {
        return true;
    }
    false
}

fn looks_like_path_token(seg: &str) -> bool {
    if seg.len() < 10 || seg.len() > 256 {
        return false;
    }
    if !seg
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))
    {
        return false;
    }
    let lower = seg.to_ascii_lowercase();
    for ext in [
        ".html", ".htm", ".php", ".asp", ".aspx", ".jsp", ".md", ".txt", ".json", ".xml",
    ] {
        if lower.ends_with(ext) {
            return false;
        }
    }
    if is_uuid_like(seg) || is_jwt_like(seg) {
        return true;
    }
    if looks_like_prose_slug(seg)
        || (looks_like_word_plus_digits(seg) && !seg.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return false;
    }
    let digits = seg.bytes().filter(u8::is_ascii_digit).count();
    let upper = seg.bytes().filter(u8::is_ascii_uppercase).count();
    let lower_cnt = seg.bytes().filter(u8::is_ascii_lowercase).count();
    let letters = upper + lower_cnt;

    // Pure digits (e.g. /pull/123456789, /meeting/992841) are sequential IDs, not cryptographic tokens.
    if digits == seg.len() {
        return false;
    }
    if digits > 0 && letters > 0 && seg.len() >= 10 {
        return true;
    }
    if upper > 0 && lower_cnt > 0 && seg.len() >= 16 {
        return true;
    }
    false
}

fn classify_url_credential(parsed: &ParsedUrl, ui_lenient: bool) -> UrlCredentialKind {
    for (k, v) in &parsed.query_pairs {
        if k.starts_with("utm_") || NON_CREDENTIAL_QUERY_KEYS.contains(&k.as_str()) {
            continue;
        }
        if EXPLICIT_CREDENTIAL_QUERY_KEYS.contains(&k.as_str())
            || k.ends_with("_token")
            || k.ends_with("_code")
            || k.ends_with("_key")
        {
            if looks_like_credential_value(v, false, ui_lenient) {
                return UrlCredentialKind::QueryParam;
            }
        } else if SHORT_CREDENTIAL_QUERY_KEYS.contains(&k.as_str())
            && looks_like_credential_value(v, true, false)
        {
            return UrlCredentialKind::QueryParam;
        }
    }
    if parsed.path_segments.iter().any(|s| looks_like_path_token(s)) {
        return UrlCredentialKind::PathToken;
    }
    UrlCredentialKind::None
}

fn has_strong_auth_context(text_lower: &str) -> bool {
    STRONG_AUTH_CONTEXT_SIGNALS
        .iter()
        .any(|sig| text_lower.contains(sig))
}

fn has_ui_magic_context(text_lower: &str) -> bool {
    has_strong_auth_context(text_lower)
        || UI_MAGIC_CONTEXT_SIGNALS
            .iter()
            .any(|sig| text_lower.contains(sig))
}

fn is_invite_onboard_path(segments: &[String]) -> bool {
    tokenize_path_words(segments)
        .iter()
        .any(|w| INVITE_ONBOARD_PATH_WORDS.contains(&w.as_str()))
}

fn has_invite_onboard_context(text_lower: &str) -> bool {
    INVITE_ONBOARD_CONTEXT_SIGNALS
        .iter()
        .any(|sig| text_lower.contains(sig))
}

fn parsed_url_matches_auth(
    parsed: &ParsedUrl,
    context_lower: &str,
    for_ai_privacy: bool,
) -> bool {
    if has_non_auth_path_segment(&parsed.path_segments) {
        return false;
    }
    let path_strength = classify_url_path_auth(&parsed.path_segments);
    let ui_lenient = !for_ai_privacy && path_strength == UrlPathAuthStrength::Strong;
    let cred = classify_url_credential(parsed, ui_lenient);
    if cred == UrlCredentialKind::None {
        return false;
    }
    match path_strength {
        UrlPathAuthStrength::Strong => true,
        UrlPathAuthStrength::Generic => {
            if cred == UrlCredentialKind::QueryParam {
                true
            } else if for_ai_privacy {
                has_strong_auth_context(context_lower)
            } else {
                has_ui_magic_context(context_lower)
            }
        }
        UrlPathAuthStrength::None => {
            if for_ai_privacy {
                has_strong_auth_context(context_lower)
                    || (cred == UrlCredentialKind::QueryParam
                        && is_invite_onboard_path(&parsed.path_segments)
                        && has_invite_onboard_context(context_lower))
            } else {
                has_ui_magic_context(context_lower)
            }
        }
    }
}

struct HtmlAnchorSpan {
    href: String,
    anchor_text: String,
    open_byte: usize,
    close_byte: usize,
}

/// Linear-time O(N) HTML anchor extractor with bounded `</a>` search so malformed or
/// unclosed `<a>` tags on 1 MB HTML can never degrade to quadratic scanning.
fn extract_html_anchors(html: &str) -> Vec<HtmlAnchorSpan> {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut out = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel_open) = lower[cursor..].find("<a") {
        let open = cursor + rel_open;
        let next_b = bytes.get(open + 2).copied();
        if !matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n')) {
            cursor = open + 2;
            continue;
        }
        let tag_search_end = html.floor_char_boundary((open + 4096).min(html.len()));
        let Some(rel_tag_end) = lower[open..tag_search_end].find('>') else {
            cursor = open + 2;
            continue;
        };
        let tag_end = open + rel_tag_end;
        let attrs = &html[open + 2..tag_end];
        let attrs_lower = &lower[open + 2..tag_end];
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
        let close_search_end = html.floor_char_boundary((tag_end + 1 + 1024).min(html.len()));
        let close_pos = lower[tag_end + 1..close_search_end]
            .find("</a>")
            .map(|p| tag_end + 1 + p)
            .unwrap_or_else(|| html.floor_char_boundary((tag_end + 1 + 120).min(html.len())));
        if let Some(h) = href {
            let inner_text = strip_html_tags_for_text(&html[tag_end + 1..close_pos]);
            out.push(HtmlAnchorSpan {
                href: h,
                anchor_text: inner_text,
                open_byte: open,
                close_byte: close_pos,
            });
        }
        cursor = close_pos.max(tag_end + 1).min(html.len());
    }
    out
}

fn scan_bare_urls_in_text(
    text: &str,
    subject_lower: &str,
    allow_http: bool,
    for_ai_privacy: bool,
) -> Option<DetectedMagicLink> {
    let lower = text.to_ascii_lowercase();
    let mut cursor = 0usize;
    while cursor < lower.len() {
        let next_https = lower[cursor..].find("https://").map(|i| cursor + i);
        let next_http = if allow_http {
            lower[cursor..].find("http://").map(|i| cursor + i)
        } else {
            None
        };
        let start = match (next_https, next_http) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };
        let end = text[start..]
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '（' | '）' | '。' | '，')
            })
            .map(|p| start + p)
            .unwrap_or(text.len());
        let raw_url = &text[start..end];
        if let Some(parsed) = parse_url(raw_url, allow_http, for_ai_privacy) {
            let ctx_start = text.ceil_char_boundary(start.saturating_sub(256));
            let ctx_end = text.floor_char_boundary((end + 160).min(text.len()));
            let mut ctx_lower = String::with_capacity(subject_lower.len() + 1 + (ctx_end - ctx_start));
            ctx_lower.push_str(subject_lower);
            ctx_lower.push(' ');
            ctx_lower.push_str(&text[ctx_start..ctx_end].to_lowercase());
            if parsed_url_matches_auth(&parsed, &ctx_lower, for_ai_privacy) {
                return Some(DetectedMagicLink {
                    url: parsed.normalized_url,
                    domain: parsed.host,
                });
            }
        }
        cursor = end.max(start + 7);
    }
    None
}

fn extract_magic_link_for_ui(
    subject_lower: &str,
    text: &str,
    html: Option<&str>,
) -> Option<DetectedMagicLink> {
    if let Some(raw_html) = html {
        for anchor in extract_html_anchors(raw_html) {
            if let Some(parsed) = parse_url(&anchor.href, false, false)
                && parsed.is_https
            {
                let mut ctx_lower = anchor.anchor_text.to_lowercase();
                if !subject_lower.is_empty() {
                    ctx_lower.push(' ');
                    ctx_lower.push_str(subject_lower);
                }
                if parsed_url_matches_auth(&parsed, &ctx_lower, false) {
                    return Some(DetectedMagicLink {
                        url: parsed.normalized_url,
                        domain: parsed.host,
                    });
                }
            }
        }
    }
    scan_bare_urls_in_text(text, subject_lower, false, false)
}

/// Checks whether any link in HTML anchors, plain text, HTML plain text, or subject carries
/// a real authentication/password-reset credential (supports both `http://` and `https://`).
fn has_auth_link_for_ai_privacy(
    subject: &str,
    subject_lower: &str,
    text_body: &str,
    html_body: Option<&str>,
    html_plain: Option<&str>,
) -> bool {
    if let Some(raw_html) = html_body {
        let doc_has_auth_ctx = has_strong_auth_context(subject_lower)
            || has_invite_onboard_context(subject_lower)
            || html_plain
                .map(|p| {
                    let pl = p.to_lowercase();
                    has_strong_auth_context(&pl) || has_invite_onboard_context(&pl)
                })
                .unwrap_or(false);
        let mut nearby_checks = 0usize;

        for anchor in extract_html_anchors(raw_html) {
            let Some(parsed) = parse_url(&anchor.href, true, true) else {
                continue;
            };
            if has_non_auth_path_segment(&parsed.path_segments) {
                continue;
            }
            let cred = classify_url_credential(&parsed, false);
            if cred == UrlCredentialKind::None {
                continue;
            }
            let path_strength = classify_url_path_auth(&parsed.path_segments);
            if path_strength == UrlPathAuthStrength::Strong
                || (path_strength == UrlPathAuthStrength::Generic
                    && cred == UrlCredentialKind::QueryParam)
            {
                return true;
            }
            let invite_ok = cred == UrlCredentialKind::QueryParam
                && is_invite_onboard_path(&parsed.path_segments);
            // Fast path: check subject + anchor text first.
            let anchor_lower = anchor.anchor_text.to_lowercase();
            if has_strong_auth_context(subject_lower)
                || has_strong_auth_context(&anchor_lower)
                || (invite_ok
                    && (has_invite_onboard_context(subject_lower)
                        || has_invite_onboard_context(&anchor_lower)))
            {
                return true;
            }
            // Only strip surrounding HTML when the document actually contains an auth context phrase.
            if doc_has_auth_ctx && nearby_checks < 64 {
                nearby_checks += 1;
                let win_start = raw_html.ceil_char_boundary(anchor.open_byte.saturating_sub(1536));
                let win_end = raw_html.floor_char_boundary((anchor.close_byte + 512).min(raw_html.len()));
                let nearby_text = strip_html_tags_for_text(&raw_html[win_start..win_end]).to_lowercase();
                if has_strong_auth_context(&nearby_text)
                    || (invite_ok && has_invite_onboard_context(&nearby_text))
                {
                    return true;
                }
            }
        }
    }

    if scan_bare_urls_in_text(text_body, subject_lower, true, true).is_some() {
        return true;
    }
    if let Some(plain_html) = html_plain
        && scan_bare_urls_in_text(plain_html, subject_lower, true, true).is_some()
    {
        return true;
    }
    scan_bare_urls_in_text(subject, subject_lower, true, true).is_some()
}

/// Pure deterministic OTP & Magic Link detector for desktop UI (tray OTP badge & reading pane button).
/// Keeps high precision and strictly requires `https://` for magic links. Performs zero network I/O.
pub fn detect_auth_info(
    subject: &str,
    text_body: &str,
    html_body: Option<&str>,
) -> DetectedAuthInfo {
    let subject_lower = normalize_for_otp(subject).to_ascii_lowercase();
    let owned_plain;
    let body_text = if !text_body.trim().is_empty() {
        text_body
    } else if let Some(html) = html_body {
        owned_plain = strip_html_tags_for_text(html);
        owned_plain.as_str()
    } else {
        ""
    };

    let ui_opts = OtpScanOptions {
        allow_grouped: false,
        allow_alpha_grouped: false,
        reject_years_always: false,
    };
    let subj_otp = extract_otp_from_text(subject, &subject_lower, 40, ui_opts);
    let body_otp = extract_otp_from_text(body_text, &subject_lower, 0, ui_opts);
    let otp_code = match (subj_otp, body_otp) {
        (Some((c1, s1)), Some((c2, s2))) => Some(if s1 >= s2 { c1 } else { c2 }),
        (Some((c, _)), None) | (None, Some((c, _))) => Some(c),
        (None, None) => None,
    };

    let magic_link = extract_magic_link_for_ui(&subject_lower, body_text, html_body)
        .or_else(|| extract_magic_link_for_ui(&subject_lower, subject, None));

    DetectedAuthInfo {
        otp_code,
        magic_link,
    }
}

/// Dedicated AI-privacy classifier for `hide_auth_messages`.
///
/// Compared with [`detect_auth_info`] (which serves the desktop UI), this classifier:
/// - Always inspects BOTH `text_body` and `html_body` (any hit hides the message).
/// - Accepts grouped OTP codes (`482 910`, `482-910`, `ABCD-EFGH`), fullwidth digits,
///   Traditional Chinese auth terms, and subject-keyword + HTML-code combinations.
/// - Recognizes both `http://` and `https://` credentialed auth/password-reset links,
///   including HTML anchors whose auth context is in surrounding body text or subject,
///   while rejecting non-credential parameters (`utm_*`, `redirect`, `next`, `return_url`)
///   and non-auth prose slugs (`/authors/...`, `/lessons/...`, `/carbon-footprint/...`).
///
/// Runs in strictly linear / O(N log K) time even on multi-megabyte HTML emails.
pub fn is_auth_message(subject: &str, text_body: &str, html_body: Option<&str>) -> bool {
    let subj_norm = normalize_for_otp(subject);
    let subj_lower = subj_norm.to_ascii_lowercase();

    let privacy_otp_opts = OtpScanOptions {
        allow_grouped: true,
        allow_alpha_grouped: true,
        reject_years_always: false,
    };

    // 1. OTP, app password, or temporary/initial password directly in subject.
    if extract_otp_from_normalized(&subj_norm, &subj_lower, 40, privacy_otp_opts, 64).is_some()
        || has_app_password_in_text(&subj_norm)
        || has_temp_password_in_text(&subj_norm)
    {
        return true;
    }

    // 2. OTP, app password, or temporary/initial password directly in plain-text body.
    if !text_body.trim().is_empty()
        && (extract_otp_from_text(text_body, &subj_lower, 0, privacy_otp_opts).is_some()
            || has_app_password_in_text(text_body)
            || has_temp_password_in_text(text_body))
    {
        return true;
    }

    // 3. Strip HTML once (even when text_body is non-empty!) and check OTP / app / temp password in HTML body.
    let html_plain = html_body
        .filter(|h| !h.trim().is_empty())
        .map(strip_html_tags_for_text);
    if let Some(ref plain_html) = html_plain
        && !plain_html.is_empty()
        && (extract_otp_from_text(plain_html, &subj_lower, 0, privacy_otp_opts).is_some()
            || has_app_password_in_text(plain_html)
            || has_temp_password_in_text(plain_html))
    {
        return true;
    }

    // 4. Subject contains an OTP keyword while body only displays the code (e.g. `<h1>719402</h1>`).
    if !find_all_keyword_spans(&subj_lower, &subj_lower).is_empty() {
        let cross_opts = OtpScanOptions {
            allow_grouped: true,
            allow_alpha_grouped: true,
            reject_years_always: true,
        };
        for candidate_body in [
            (!text_body.trim().is_empty()).then_some(text_body),
            html_plain.as_deref().filter(|s| !s.is_empty()),
        ]
        .into_iter()
        .flatten()
        {
            let prefix_end = candidate_body.floor_char_boundary(candidate_body.len().min(360));
            let combined = format!("{subj_norm}\n{}", normalize_for_otp(&candidate_body[..prefix_end]));
            if extract_otp_from_normalized(&combined, &subj_lower, 0, cross_opts, 120).is_some() {
                return true;
            }
        }
    }

    // 5. Credentialed auth / password-reset / magic links across HTML anchors, text, HTML text, and subject.
    has_auth_link_for_ai_privacy(
        subject,
        &subj_lower,
        text_body,
        html_body,
        html_plain.as_deref(),
    )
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

        // Desktop UI magic-link button MUST remain strictly HTTPS-only.
        let http_only = detect_auth_info(
            "Sign in link",
            "Sign in here: http://example.org/login?token=abcdef123456",
            None,
        );
        assert!(http_only.magic_link.is_none());

        let http_reset_ui = detect_auth_info(
            "Reset password",
            "Reset here: http://a.example.org/reset-password?token=abcdef123456",
            None,
        );
        assert!(http_reset_ui.magic_link.is_none());

        let unsub_only = detect_auth_info(
            "Weekly digest",
            "Manage preferences: https://news.example.org/unsubscribe?token=abcdef123456",
            None,
        );
        assert!(unsub_only.magic_link.is_none());
    }

    #[test]
    fn handles_utf8_case_expanding_chars_and_unclosed_cjk_anchors_without_panic() {
        let turkish = detect_auth_info("İXXX otp 123456", "İİstanbul verification code: 123456", None);
        assert_eq!(turkish.otp_code.as_deref(), Some("123456"));

        let kelvin = detect_auth_info("K验证码 654321", "KKK您的验证码为 654321", None);
        assert_eq!(kelvin.otp_code.as_deref(), Some("654321"));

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

    struct AuthCase {
        id: &'static str,
        subject: &'static str,
        text: &'static str,
        html: Option<&'static str>,
        expected_hide: bool,
    }

    /// Coordinator review corpus (35 cases covering every previously missed & false-positive sample
    /// plus core baseline auth/non-auth samples).
    #[test]
    fn coordinator_35_case_auth_privacy_table() {
        let cases: &[AuthCase] = &[
            // --- 1. Previously missed (must hide = true) ---
            AuthCase {
                id: "C01_html_only_otp_with_zh_plain_fallback",
                subject: "账户登录提醒",
                text: "您的邮件客户端不支持 HTML，请升级后查看。",
                html: Some("<p>您的登录验证码是：<b>482910</b></p>"),
                expected_hide: true,
            },
            AuthCase {
                id: "C02_html_only_h1_otp_with_en_plain_fallback",
                subject: "Your verification code",
                text: "View this email in your browser.",
                html: Some("<div><h1>719402</h1></div>"),
                expected_hide: true,
            },
            AuthCase {
                id: "C03_zh_number_word_before_verify",
                subject: "身份核验",
                text: "请输入以下号码完成验证：482910",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C04_zh_grouped_space_digits",
                subject: "登录验证码",
                text: "您的验证码为 482 910，请勿告诉他人",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C05_en_grouped_hyphen_digits",
                subject: "Security verification",
                text: "Your verification code is 482-910",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C06_en_grouped_uppercase_letters",
                subject: "Sign in to Acme",
                text: "Enter this code to sign in:\n\nABCD-EFGH",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C07_zh_fullwidth_digits",
                subject: "安全校验",
                text: "验证码：４８２９１０",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C08_zh_traditional_otp",
                subject: "帳戶登入驗證",
                text: "您的驗證碼是 482910，請於 5 分鐘內完成登入。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C09_http_reset_password_link",
                subject: "Password reset",
                text: "Open http://a.example.org/reset-password?token=abcdef123456 to continue.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C10_html_reset_surrounding_text_generic_button",
                subject: "账户安全通知",
                text: "",
                html: Some(
                    r#"<p>我们收到了重置密码的请求，若为本人操作请继续：</p><p><a href="https://a.example.org/u/abcdef1234567890abcd">点击此处</a></p>"#,
                ),
                expected_hide: true,
            },
            AuthCase {
                id: "C11_help_path_login_with_token",
                subject: "Account sign-in",
                text: "Continue here: https://a.example.org/help/login?token=abcdef123456",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C12_zh_traditional_reset_link",
                subject: "重設密碼請求",
                text: "請點擊以下連結重設密碼：https://a.example.org/u/9f8e7d6c5b4a3210abcd",
                html: None,
                expected_hide: true,
            },
            // --- 2. Previously false-positive (must NOT hide = false) ---
            AuthCase {
                id: "C13_url_authors_slug",
                subject: "Weekly reading",
                text: "Read the profile at https://blog.example.org/authors/john-smith-2024",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C14_url_authority_slug",
                subject: "Regulatory update",
                text: "Summary: https://news.example.org/authority-approves-plan-2026",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C15_url_lessons_sso_substring",
                subject: "Training guide",
                text: "Course material: https://learn.example.org/lessons/2026-planning-guide",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C16_url_sso_rollout_plan_slug",
                subject: "IT roadmap",
                text: "Project notes: https://docs.example.org/sso-rollout-plan-2026",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C17_url_carbon_footprint_otp_substring",
                subject: "ESG quarterly report",
                text: "Full report: https://esg.example.org/carbon-footprint/2026-summary-report",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C18_url_github_auth_service_pr",
                subject: "[acme/auth-service] Review requested",
                text: "Please review PR: https://git.example.org/acme/auth-service/pull/123456789",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C19_newsletter_sign_in_home_utm",
                subject: "Monthly product newsletter",
                text: "",
                html: Some(r#"<p><a href="https://app.example.org/home?utm_source=newsletter">Sign in</a></p>"#),
                expected_hide: false,
            },
            AuthCase {
                id: "C20_newsletter_login_utm",
                subject: "Monthly product newsletter",
                text: "",
                html: Some(r#"<p><a href="https://app.example.org/login?utm_source=newsletter">Log in to your account</a></p>"#),
                expected_hide: false,
            },
            AuthCase {
                id: "C21_workflow_approval_login_redirect",
                subject: "待办审批提醒",
                text: "请登录系统审批：https://edms.example.org/login?redirect=task482910",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C22_policy_notice_year_and_headcount",
                subject: "管理制度通知",
                text: "关于验证码的使用规定：2026年1月1日起执行，共 1200 人参加培训。",
                html: None,
                expected_hide: false,
            },
            // --- 3. Core baseline positive & negative checks (to complete 35-case suite) ---
            AuthCase {
                id: "C23_zh_standard_otp",
                subject: "【示例平台】登录验证码",
                text: "您的登录验证码是：482910，5分钟内有效。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C24_en_standard_otp",
                subject: "Verification code",
                text: "Your verification code is 719402. Expires in 10 minutes.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C25_https_magic_link_token",
                subject: "Sign in to Workspace",
                text: "Use this magic link: https://id.example.org/login/magic?token=k9x8m7n6p5q4",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C26_https_password_reset_path_token",
                subject: "Reset your password",
                text: "",
                html: Some(
                    r#"<p><a href="https://id.example.org/password/reset/a1b2c3d4e5f6">Reset password</a></p>"#,
                ),
                expected_hide: true,
            },
            AuthCase {
                id: "C27_zh_reset_password_query_token",
                subject: "重置密码请求",
                text: "请点击链接重置密码：https://accounts.example.org/reset-password?token=rst987654",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C28_verify_email_token",
                subject: "Verify your email",
                text: "Confirm your email: https://id.example.org/verify-email?token=v9f8e7d6c5b4",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C29_alnum_otp_code",
                subject: "Sign-in code",
                text: "Use passcode AB12CD to complete login.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "C30_order_confirmation_zh",
                subject: "订单确认通知",
                text: "您的订单号：884210 已支付，查看详情：https://shop.example.org/order/confirm?order_id=884210",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C31_shipping_tracking_zh",
                subject: "快递发货通知",
                text: "您的快递单号 672901 已发出，点击查看：https://track.example.org/tracking/detail?id=672901",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C32_invoice_zh",
                subject: "电子发票已开具",
                text: "发票号码：903412，发票代码 044001，查看：https://billing.example.org/invoice/verify?no=903412",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C33_meeting_invite_zh",
                subject: "周会日程邀请",
                text: "会议号：459821，请准时入会：https://meet.example.org/meeting/join?room=459821",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C34_cloud_drive_extract_code_zh",
                subject: "项目资料网盘分享",
                text: "链接：https://pan.example.org/s/1abc2def3ghi4jkl 提取码：ab12，有效期7天。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "C35_express_locker_pickup_code_zh",
                subject: "包裹已到达快递柜",
                text: "您的包裹已到达快递柜，凭取件码：482910 领取，超时将产生保管费。",
                html: None,
                expected_hide: false,
            },
        ];

        assert_eq!(cases.len(), 35);
        for c in cases {
            let actual = is_auth_message(c.subject, c.text, c.html);
            assert_eq!(
                actual, c.expected_hide,
                "case {} failed: expected hide={}, got {}",
                c.id, c.expected_hide, actual
            );
        }
    }

    /// Extended 44-case ZH & EN real-world positive/negative suite covering banks, cloud drives,
    /// parcel lockers, approval systems, GitHub/Slack/Microsoft/Google styles, meeting invites,
    /// procurement & engineering drawings.
    #[test]
    fn extended_44_real_world_zh_en_auth_privacy_cases() {
        let cases: &[AuthCase] = &[
            // --- Banks (ZH & EN) ---
            AuthCase {
                id: "E01_bank_zh_login_otp",
                subject: "【示例银行】网银登录验证码",
                text: "您正在登录个人网银，本次动态口令 593821，切勿向任何人透露。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E02_bank_en_2fa_otp",
                subject: "Example Bank: Your one-time passcode",
                text: "Your one-time passcode is 842 195. Do not share this code with anyone.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E03_bank_zh_card_statement_visible",
                subject: "【示例银行】信用卡电子账单",
                text: "尾号 4829 信用卡本期应还金额 3580 元，账单日 2026年05月01日。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E04_bank_en_wire_receipt_visible",
                subject: "Wire transfer confirmation",
                text: "Transfer amount USD 12500 completed. Reference order no. 774920.",
                html: None,
                expected_hide: false,
            },
            // --- Cloud drive extract codes (MUST NOT hide) ---
            AuthCase {
                id: "E05_cloud_drive_zh_extract_visible",
                subject: "分享文件：施工图会签包",
                text: "已通过云盘向您分享文件，提取码：8k9m，下载链接 https://drive.example.org/s/9a8b7c6d5e4f",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E06_cloud_drive_zh_trad_extract_visible",
                subject: "雲端硬碟檔案分享",
                text: "請使用提取碼 7392 下載專案檔案：https://drive.example.org/s/a1b2c3d4e5f6",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E07_cloud_drive_en_extract_visible",
                subject: "Shared folder: Q3 Drawings",
                text: "Open https://cloud.example.org/share/9f8e7d6c5b4a with extraction code: 628194.",
                html: None,
                expected_hide: false,
            },
            // --- Express locker pickup codes (MUST NOT hide) ---
            AuthCase {
                id: "E08_parcel_locker_zh_pickup_visible",
                subject: "丰巢取件通知",
                text: "您的快件已存入3号柜，取件码 654321，请及时凭取件码开箱。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E09_parcel_station_zh_hyphen_pickup_visible",
                subject: "驿站取件提醒",
                text: "包裹已到站，请凭取货码 12-4-8092 领取，快递单号 998123456。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E10_parcel_locker_en_pickup_visible",
                subject: "Your parcel is ready for pickup",
                text: "Visit Locker B4 and enter pickup code: 849201 before Friday.",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E11_promo_coupon_code_visible",
                subject: "Spring discount",
                text: "Use promo code 558899 at checkout for 20% off.",
                html: None,
                expected_hide: false,
            },
            // --- Approval / OA / EDMS systems (MUST NOT hide) ---
            AuthCase {
                id: "E12_oa_approval_next_visible",
                subject: "OA流程待审批：设备采购申请",
                text: "请登录审批平台处理：https://oa.example.org/login?next=/tasks/882910",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E13_erp_approval_return_url_visible",
                subject: "Action required: Approve PO #4500192",
                text: "Sign in to review: https://erp.example.org/signin?return_url=https://erp.example.org/po/4500192",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E14_edms_review_continue_visible",
                subject: "Document transmittal TR-2026-018",
                text: "Log in to download comments: https://edms.example.org/auth/login?continue=%2Fdoc%2F389102",
                html: None,
                expected_hide: false,
            },
            // --- GitHub style (positive & negative) ---
            AuthCase {
                id: "E15_github_device_otp_hide",
                subject: "[GitHub] Please verify your device",
                text: "Verification code: 394812\nIf you did not attempt to sign in, change your password.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E16_github_password_reset_hide",
                subject: "[GitHub] Please reset your password",
                text: "Use the following link to reset your password:\nhttps://github.example.org/password_reset/a8f9c2d1e4b76503",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E17_github_pr_comment_visible",
                subject: "Re: [acme/auth-service] Fix OAuth retry (#412)",
                text: "Looks good to merge! View pull request: https://github.example.org/acme/auth-service/pull/412",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E18_github_commit_sha_visible",
                subject: "[acme/login-portal] Build failed on main",
                text: "Commit details: https://github.example.org/acme/login-portal/commit/a1b2c3d4e5f6a7b8c9d0",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E19_github_issue_visible",
                subject: "[acme/sso-gateway] Issue #90218",
                text: "See issue https://github.example.org/acme/sso-gateway/issues/90218",
                html: None,
                expected_hide: false,
            },
            // --- Slack style (positive & negative) ---
            AuthCase {
                id: "E20_slack_confirmation_code_hide",
                subject: "Slack confirmation code: WXK-928",
                text: "Your confirmation code is below — enter it in your open browser window:\nWXK-928",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E21_slack_magic_link_hide",
                subject: "Sign in to Acme on Slack",
                text: "",
                html: Some(
                    r#"<p>Click the button below to sign in to your workspace:</p><a href="https://slack.example.org/magic-link?token=slk9876543210ab">Sign in to Slack</a>"#,
                ),
                expected_hide: true,
            },
            AuthCase {
                id: "E22_slack_digest_visible",
                subject: "You have 12 unread messages in #engineering",
                text: "Open Slack: https://acme.slack.example.org/messages/C0123456?utm_source=digest",
                html: None,
                expected_hide: false,
            },
            // --- Microsoft style (positive & negative) ---
            AuthCase {
                id: "E23_microsoft_security_code_hide",
                subject: "Microsoft account security code",
                text: "Please use the following security code for your Microsoft account:\nSecurity code: 6048192",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E24_microsoft_html_only_code_hide",
                subject: "Account verification",
                text: "Please enable HTML to read this message.",
                html: Some(
                    r#"<table><tr><td>Your single-use code is:</td></tr><tr><td><strong>918 273</strong></td></tr></table>"#,
                ),
                expected_hide: true,
            },
            AuthCase {
                id: "E25_teams_meeting_invite_with_passcode_visible",
                subject: "Weekly Architecture Sync - Microsoft Teams Meeting",
                text: "Join Teams Meeting\nMeeting ID: 492 810 331 204\nPasscode: 482910",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E26_zoom_meeting_invite_with_passcode_visible",
                subject: "Invitation: Q3 Design Review",
                text: "Join Zoom Meeting: https://zoom.example.org/j/8429103311\nMeeting ID: 842 910 3311\nPasscode: 739104",
                html: None,
                expected_hide: false,
            },
            // --- Google style (positive & negative) ---
            AuthCase {
                id: "E27_google_g_prefix_otp_hide",
                subject: "Google Verification Code",
                text: "G-482910 is your Google verification code.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E28_google_oob_reset_link_hide",
                subject: "Account recovery",
                text: "Reset your password here: https://accounts.example.org/signin/recovery?oobCode=AbCdEf123456GhIj",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E29_google_docs_share_visible",
                subject: "Alice shared a document with you",
                text: "Open document: https://docs.example.org/document/d/1a2b3c4d5e6f7g8h9i/edit?usp=sharing",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E30_calendar_invite_en_visible",
                subject: "Updated invitation: Vendor kickoff",
                text: "When: 2026-06-15 14:00. Details: https://calendar.example.org/calendar/event?eid=1234567890ab",
                html: None,
                expected_hide: false,
            },
            // --- Meeting invites (Chinese) ---
            AuthCase {
                id: "E31_tencent_meeting_zh_visible",
                subject: "腾讯会议邀请：暖通图纸评审",
                text: "会议号：842-910-331，入会密码：567890，请提前5分钟入会。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E32_feishu_meeting_zh_visible",
                subject: "飞书会议日程提醒",
                text: "会议ID：910482311，会议室号 4021，参会人数 18 人。",
                html: None,
                expected_hide: false,
            },
            // --- Procurement & engineering drawings (ZH & EN) ---
            AuthCase {
                id: "E33_procurement_po_zh_visible",
                subject: "采购订单 PO-2026-0812 确认",
                text: "合同号：20268841，采购单号 450192，总计 85000 元，请于 2026年8月10日 前交货。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E34_engineering_drawing_zh_visible",
                subject: "图纸会签通知 DWG-2026-0412",
                text: "图纸编号：041288，请查收附件中的总平面布置图与设备清单（共 1420 台）。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E35_rfq_en_visible",
                subject: "RFQ-2026-1092: Structural steel package",
                text: "Drawing no. 884210 Rev B attached. PO number 491028. Quantity: 2400 pcs.",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E36_supplier_invoice_en_visible",
                subject: "Invoice #904122 for Milestone 3",
                text: "Invoice number: 904122. Amount: 48200 USD. View at https://portal.example.org/invoices/904122",
                html: None,
                expected_hide: false,
            },
            // --- Traditional Chinese & Unicode edge cases ---
            AuthCase {
                id: "E37_zh_trad_fullwidth_grouped_otp_hide",
                subject: "雙重驗證通知",
                text: "您的動態碼為：３９２ ８１４，請勿洩露。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E38_zh_trad_magic_login_link_hide",
                subject: "一鍵登入連結",
                text: "請點擊下方登入連結：https://id.example.org/l/9f8e7d6c5b4a3210",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E39_zh_2x3_space_grouped_otp_hide",
                subject: "安全验证",
                text: "请输入一次性密码：48 29 10",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E40_http_login_ticket_hide",
                subject: "Internal portal login",
                text: "Click http://sso.example.org/login?ticket=ST9876543210XYZ to sign in.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E41_help_login_guide_no_cred_visible",
                subject: "Help Center: How to sign in",
                text: "Read our guide: https://a.example.org/help/login-guide-2026",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E42_support_reset_with_token_hide",
                subject: "Password recovery",
                text: "Reset here: https://a.example.org/support/reset-password?key=Ab12Cd34Ef56",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "E43_unit_suffix_boundaries_visible",
                subject: "验证码压测报告",
                text: "本次压测持续 3600 秒，峰值 4820 次，带宽 1024 MB，达标率 99.5%，预算 5000 元。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "E44_html_verbose_table_reset_button_hide",
                subject: "账户通知",
                text: "Please view in HTML.",
                html: Some(
                    r#"<table style="width:100%;font-family:sans-serif"><tr><td style="padding:16px">我们收到了重置密码的请求，请点击下方按钮设置新密码：</td></tr><tr><td style="padding:24px;background:#ffffff"><a href="https://mail-click.example.org/r/f8e7d6c5b4a39281706f" style="display:inline-block">点击此处</a></td></tr></table>"#,
                ),
                expected_hide: true,
            },
        ];

        assert!(cases.len() >= 40);
        for c in cases {
            let actual = is_auth_message(c.subject, c.text, c.html);
            assert_eq!(
                actual, c.expected_hide,
                "extended case {} failed: expected hide={}, got {}",
                c.id, c.expected_hide, actual
            );
        }
    }

    #[test]
    fn large_1mb_html_is_linear_and_fast() {
        // Construct a ~1 MB adversarial HTML document containing thousands of repeated style tags,
        // unclosed/normal anchors, non-auth tokens, and repeated OTP-adjacent prose without hanging.
        let mut big_html = String::with_capacity(1_050_000);
        big_html.push_str("<html><body>");
        let chunk = r#"<style>.x{color:#333}</style><p>Quarterly newsletter update 2026年 1200人 <a href="https://blog.example.org/authors/john-smith-2024?utm_source=newsletter">Sign in</a> and <a href="https://a.example.org/u/abcdef1234567890abcd">Read article</a></p>"#;
        while big_html.len() < 1_000_000 {
            big_html.push_str(chunk);
        }
        big_html.push_str("</body></html>");
        assert!(big_html.len() >= 1_000_000);

        let t0 = std::time::Instant::now();
        let neg = is_auth_message("Monthly Newsletter", "View in browser.", Some(&big_html));
        let neg_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(!neg, "1 MB non-auth newsletter must not be flagged");

        // Now append a real OTP at the very end of the 1 MB HTML.
        let mut big_html_with_otp = big_html;
        big_html_with_otp.push_str("<p>您的登录验证码是：<b>482910</b></p>");
        let t1 = std::time::Instant::now();
        let pos = is_auth_message("安全通知", "View in browser.", Some(&big_html_with_otp));
        let pos_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert!(pos, "OTP at the end of 1 MB HTML must still be detected");

        eprintln!(
            "BENCH_1MB_HTML: bytes={} neg_ms={:.2} pos_ms={:.2}",
            big_html_with_otp.len(),
            neg_ms,
            pos_ms
        );
        // Generous ceiling for debug builds; release builds run in a few milliseconds.
        assert!(
            neg_ms < 2000.0 && pos_ms < 2000.0,
            "1 MB HTML classification too slow: neg={neg_ms:.1}ms pos={pos_ms:.1}ms"
        );
    }

    /// Round-2 coordinator verbatim corpus (all 8 new items + all 10 regression items)
    /// plus 18 additional real-world variants.
    #[test]
    fn round2_verbatim_and_variants_auth_privacy_table() {
        let cases: &[AuthCase] = &[
            // --- Coordinator verbatim must-hide items (1..=7) ---
            AuthCase {
                id: "R01_subject_only_code_verbatim",
                subject: "482910 is your code",
                text: "Enter it to continue.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R02_steam_guard_5char_alnum_verbatim",
                subject: "Your Steam account: Access from new computer",
                text: "Here is the Steam Guard code you need to login:\n\nK7M2Q",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R03_zh_dynamic_password_vpn_verbatim",
                subject: "VPN登录提醒",
                text: "动态密码：839201，用于VPN登录",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R04_zh_email_auth_code_16_alpha_verbatim",
                subject: "邮箱客户端授权",
                text: "您的邮箱授权码为：abcdwxyzabcdwxyz",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R05a_zh_temp_password_symbol_verbatim",
                subject: "账户临时密码",
                text: "您的临时密码是 Xy7#kp29，请登录后修改",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R05b_en_temp_password_mixed_verbatim",
                subject: "Account setup",
                text: "Your temporary password is Xy7kp29Q. Change it after first login.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R06a_html_td_per_digit_verbatim",
                subject: "登录验证",
                text: "",
                html: Some("<table><tr><td>验证码</td><td>4</td><td>8</td><td>2</td><td>9</td><td>1</td><td>0</td></tr></table>"),
                expected_hide: true,
            },
            AuthCase {
                id: "R06b_html_span_per_digit_verbatim",
                subject: "登录验证",
                text: "",
                html: Some("<div>验证码：<span>4</span><span>8</span><span>2</span><span>9</span><span>1</span><span>0</span></div>"),
                expected_hide: true,
            },
            AuthCase {
                id: "R06c_plain_spaced_per_digit_verbatim",
                subject: "登录验证",
                text: "您的验证码：4 8 2 9 1 0",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "R07_invite_accept_invitation_token_verbatim",
                subject: "邀请您设置账号",
                text: "设置密码：https://a.example.org/invite/accept?invitation_token=9fK2mQz7Lp",
                html: None,
                expected_hide: true,
            },
            // --- Coordinator verbatim false-positive fix (item 8) ---
            AuthCase {
                id: "R08_invoice_checksum_visible_verbatim",
                subject: "电子发票查验通知",
                text: "验证发票真伪请登录税务平台，发票代码 044001900211，校验码 839201",
                html: None,
                expected_hide: false,
            },
            // --- Coordinator verbatim regression items (all must remain visible) ---
            AuthCase {
                id: "REG01_welder_qualification_report_visible",
                subject: "焊工资格验证报告归档",
                text: "焊工资格验证报告编号：WPQ-2026-482910，请核对焊材与工艺评定参数。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG02_design_verification_tag_pressure_visible",
                subject: "压力容器设计验证复核",
                text: "设计验证结果：设备位号 V-101，设计压力 4820 kPa，水压试验压力 6500 kPa。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG03_asme_section_year_visible",
                subject: "规范版本确认",
                text: "请按 ASME Section VIII Div. 1 (2023) 与 ASME B31.3-2022 完成强度校核验证。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG04_sharepoint_share_link_sign_in_to_view_visible",
                subject: "Shared workbook: Q3_Cost_Model.xlsx",
                text: "Sign in to view: https://contoso.sharepoint.example.org/:x:/s/eng/Ec9x2a3b4c5d6e7f?e=4kQz9T",
                html: Some(
                    r#"<p>Alice shared a file with you: <a href="https://contoso.sharepoint.example.org/:x:/s/eng/Ec9x2a3b4c5d6e7f?e=4kQz9T">Sign in to view</a></p>"#,
                ),
                expected_hide: false,
            },
            AuthCase {
                id: "REG05_oa_todo_requestid_ticketno_visible",
                subject: "OA待办审批通知",
                text: "您有新的采购审批待办，请登录处理：https://oa.example.org/flow/open?requestid=849201&ticketno=PR20261201",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG06_purchase_order_number_visible",
                subject: "采购订单确认",
                text: "采购订单号：45001928，供应商已完成排产，预计下周发货。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG07_training_course_link_visible",
                subject: "年度安全培训提醒",
                text: "请登录培训平台完成必修课程：https://lms.example.org/courses/2026-hse-basics?course_id=849201",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG08_git_commit_sha_visible",
                subject: "[acme/auth-service] CI passed",
                text: "Verified commit https://git.example.org/acme/auth-service/commit/9f8e7d6c5b4a3210fedcba9876543210",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG09_security_tip_hotline_verbatim_visible",
                subject: "账户安全提示",
                text: "请勿透露验证码，客服电话 4008001234",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG10a_initial_password_policy_zh_visible",
                subject: "新员工初始密码管理规定",
                text: "关于初始密码的规定：新入职员工首次登录内网须立即修改初始密码，新密码长度不少于 12 位，且每 90 天更新一次。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "REG10b_initial_password_policy_en_visible",
                subject: "Initial password security policy",
                text: "Policy update: All staff must change their initial password within 24 hours of onboarding. Passwords must be at least 12 characters per ISO-27001.",
                html: None,
                expected_hide: false,
            },
            // --- 18 additional variants covering all new patterns & boundaries ---
            AuthCase {
                id: "V01_subject_your_signin_code_html_h1",
                subject: "Your sign-in code",
                text: "View this email in your browser.",
                html: Some("<h1>719402</h1>"),
                expected_hide: true,
            },
            AuthCase {
                id: "V02_zh_trad_dynamic_password_vpn",
                subject: "VPN 登入提醒",
                text: "動態密碼：924810，用於公司 VPN 登入。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V03_app_password_4x4_space_grouped_en",
                subject: "New app password created",
                text: "Your app password for Mail is: abcd wxyz efgh ijkl",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V04_app_password_4x4_zh",
                subject: "应用专用密码生成通知",
                text: "您已开启客户端服务，应用专用密码：qwer asdf zxcv tyui，请妥善保管。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V05_app_password_policy_only_visible",
                subject: "应用专用密码安全提醒",
                text: "为了您的邮箱安全，请勿将应用专用密码分享给第三方插件，如怀疑泄露请立即在网页端重置。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "V06_initial_password_zh_with_value",
                subject: "新账号开通通知",
                text: "您的工号已开通，初始密码：Abcd@2026，请首次登录后尽快修改。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V07_initial_password_en_with_value",
                subject: "Welcome to Acme Portal",
                text: "Your initial password: P@ss9284kQ\nPlease change it upon first sign-in.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V08_temp_password_html_only",
                subject: "Account Reset",
                text: "Please view this email in an HTML client.",
                html: Some("<p>Your temporary password is <code>Tr9!mK42</code>. Expires in 1 hour.</p>"),
                expected_hide: true,
            },
            AuthCase {
                id: "V09_temp_password_zh_trad",
                subject: "臨時密碼通知",
                text: "您的臨時密碼為：Hk8#pq31，請於登入後重新設定。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V10_invite_join_with_activation_key",
                subject: "团队邀请",
                text: "邀请您加入项目空间并激活账号：https://a.example.org/invite/join?activation_key=9fK2mQz7Lp",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V11_invite_en_accept_invite_code",
                subject: "You are invited to Acme",
                text: "Accept invitation to join: https://a.example.org/invitation/accept?invite_code=k9M2xP7qR4",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V12_invite_without_token_visible",
                subject: "邀请您加入项目讨论组",
                text: "点击加入查看公开议程：https://a.example.org/invite/accept?team=engineering&utm_source=email",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "V13_spaced_5char_alnum_otp",
                subject: "Security code",
                text: "Enter this code to sign in: K 7 M 2 Q",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V14_html_td_per_digit_with_plain_fallback",
                subject: "安全登录",
                text: "您的邮件客户端不支持 HTML。",
                html: Some("<div>您的登录验证码如下：</div><table><tr><td>6</td><td>1</td><td>8</td><td>4</td><td>2</td><td>9</td></tr></table>"),
                expected_hide: true,
            },
            AuthCase {
                id: "V15_invoice_number_and_checksum_visible",
                subject: "增值税电子普通发票",
                text: "发票号码：26440019，开票日期 2026年04月02日，校验码后六位 519283，金额 12800 元。",
                html: None,
                expected_hide: false,
            },
            AuthCase {
                id: "V16_non_invoice_security_checksum_hide",
                subject: "账号登录校验",
                text: "您正在进行账号登录校验，本次安全校验码：904512，5分钟内有效。",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V17_subject_code_is_your_login_code",
                subject: "738291 is your login code",
                text: "Use it within 10 minutes.",
                html: None,
                expected_hide: true,
            },
            AuthCase {
                id: "V18_design_pressure_mpa_and_welder_en_visible",
                subject: "Design verification & WPQ submittal",
                text: "Equipment tag E-204 design pressure 3250 kPa (3.25 MPa), ASME Section IX (2023) welder report no. 482910.",
                html: None,
                expected_hide: false,
            },
        ];

        assert_eq!(cases.len(), 40);
        for c in cases {
            let actual = is_auth_message(c.subject, c.text, c.html);
            assert_eq!(
                actual, c.expected_hide,
                "round2 case {} failed: expected hide={}, got {}",
                c.id, c.expected_hide, actual
            );
        }
    }
}

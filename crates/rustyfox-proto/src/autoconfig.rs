use std::{cmp::Reverse, future::Future, time::Duration};

use futures_util::future::join_all;
use rustls::pki_types::ServerName;
use rustyfox_core::{
    model::TlsMode,
    presets::{PROVIDER_PRESETS, lookup_preset_by_email},
};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::TlsConnector;

use crate::{imap::perform_starttls_on_stream, tls::build_client_config};

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverySource {
    Preset,
    AutoconfigDomain,
    Ispdb,
    DnsSrv,
    DnsMx,
    HostProbe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DiscoveredMailConfig {
    pub email: String,
    pub domain: String,
    pub source: DiscoverySource,
    pub provider_label: Option<String>,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub send_imap_id: bool,
    pub auto_append_sent: bool,
    #[serde(default)]
    pub requires_oauth: bool,
    #[serde(default)]
    pub requires_host_confirmation: bool,
    pub auth_hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeProtocol {
    Imap,
    Smtp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MxProviderMatch {
    pub provider_label: &'static str,
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub send_imap_id: bool,
    pub auto_append_sent: bool,
    pub requires_oauth: bool,
    pub auth_hint: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServerEndpoint {
    host: String,
    port: u16,
    tls: TlsMode,
}

pub fn extract_email_domain(email: &str) -> Result<String, String> {
    let trimmed = email.trim();
    let Some((local, raw_domain)) = trimmed.rsplit_once('@') else {
        return Err("Invalid email address: missing '@'".to_string());
    };
    if local.is_empty() || local.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err("Invalid email address: invalid local part".to_string());
    }
    let domain = raw_domain.trim().to_ascii_lowercase();
    if !is_valid_mail_hostname(&domain) {
        return Err("Invalid email address: invalid domain".to_string());
    }
    Ok(domain)
}

pub fn is_valid_mail_hostname(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.len() > 253
        || !trimmed.contains('.')
        || trimmed.contains("..")
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
    {
        return false;
    }
    trimmed.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

pub fn apply_provider_heuristics(imap_host: &str) -> (bool, bool) {
    let lower = imap_host.trim().to_ascii_lowercase();
    let send_imap_id = lower.ends_with(".163.com")
        || lower.ends_with(".126.com")
        || lower.ends_with(".yeah.net")
        || lower.ends_with(".netease.com")
        || lower == "imap.qiye.163.com"
        || lower == "imaphz.qiye.163.com";
    let auto_append_sent = !(lower.ends_with(".gmail.com") || lower.ends_with(".googlemail.com"));
    (send_imap_id, auto_append_sent)
}

const KNOWN_HOSTED_PROVIDER_HOSTS: &[&str] = &[
    "imap.gmail.com",
    "smtp.gmail.com",
    "outlook.office365.com",
    "smtp.office365.com",
    "imap.qiye.aliyun.com",
    "smtp.qiye.aliyun.com",
    "imap.qiye.163.com",
    "smtp.qiye.163.com",
    "imaphz.qiye.163.com",
    "smtphz.qiye.163.com",
    "imap.zoho.com",
    "smtp.zoho.com",
    "imap.zoho.eu",
    "smtp.zoho.eu",
    "imap.zoho.com.cn",
    "smtp.zoho.com.cn",
    "imap.fastmail.com",
    "smtp.fastmail.com",
    "imap.feishu.cn",
    "smtp.feishu.cn",
    "imap.larksuite.com",
    "smtp.larksuite.com",
    "imap.mail.me.com",
    "smtp.mail.me.com",
    "imap.yandex.com",
    "smtp.yandex.com",
    "imap.mail.yahoo.com",
    "smtp.mail.yahoo.com",
];

/// Returns `true` if `host` belongs to a built-in provider preset or a known hosted mail provider
/// mapped by RustyFox (never matching Tencent Exmail).
pub fn is_known_mail_provider_host(host: &str) -> bool {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty() || is_excluded_exmail_mx(&lower) {
        return false;
    }
    if KNOWN_HOSTED_PROVIDER_HOSTS.contains(&lower.as_str()) {
        return true;
    }
    PROVIDER_PRESETS.iter().any(|p| {
        p.imap_host.eq_ignore_ascii_case(&lower) || p.smtp_host.eq_ignore_ascii_case(&lower)
    })
}

/// Returns `true` when either `imap_host` or (if provided and non-empty) `smtp_host` is on a
/// different registrable domain than `email` AND is not a built-in preset or known hosted provider.
///
/// Any path about to send credentials to such a server must display the exact hostnames and
/// require explicit user confirmation first.
pub fn hosts_require_cross_domain_confirmation(
    email: &str,
    imap_host: &str,
    smtp_host: Option<&str>,
) -> bool {
    let Ok(email_domain) = extract_email_domain(email) else {
        return true;
    };
    let email_reg = extract_registrable_base_domain(&email_domain);
    let preset = lookup_preset_by_email(email);

    let host_is_trusted = |raw_host: &str| -> bool {
        let lower = raw_host.trim().trim_end_matches('.').to_ascii_lowercase();
        if lower.is_empty() {
            return true;
        }
        if is_known_mail_provider_host(&lower) {
            return true;
        }
        if let Some(p) = preset
            && (p.imap_host.eq_ignore_ascii_case(&lower)
                || p.smtp_host.eq_ignore_ascii_case(&lower))
        {
            return true;
        }
        if let (Some(e_reg), Some(h_reg)) = (&email_reg, extract_registrable_base_domain(&lower))
            && e_reg == &h_reg
        {
            return true;
        }
        false
    };

    if imap_host.trim().is_empty() || !host_is_trusted(imap_host) {
        return true;
    }
    if let Some(smtp) = smtp_host
        && !smtp.trim().is_empty()
        && !host_is_trusted(smtp)
    {
        return true;
    }
    false
}

fn unescape_xml_text(raw: &str) -> String {
    raw.trim()
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Find the byte index in `haystack[from..]` where `needle` (ASCII) matches case-insensitively.
fn find_ascii_ci(haystack: &str, from: usize, needle: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let pat = needle.as_bytes();
    if pat.is_empty() || from >= bytes.len() || bytes.len() - from < pat.len() {
        return None;
    }
    for idx in from..=bytes.len() - pat.len() {
        if bytes[idx..idx + pat.len()].eq_ignore_ascii_case(pat) {
            return Some(idx);
        }
    }
    None
}

fn find_tag_end(xml: &str, open_idx: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    let mut quote: Option<u8> = None;
    let mut i = open_idx;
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

fn extract_attr_value<'a>(open_tag: &'a str, attr_name: &str) -> Option<&'a str> {
    let bytes = open_tag.as_bytes();
    let pat = attr_name.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.len().saturating_sub(j) >= pat.len()
                && bytes[j..j + pat.len()].eq_ignore_ascii_case(pat)
            {
                let mut k = j + pat.len();
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'=' {
                    k += 1;
                    while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if k < bytes.len() && (bytes[k] == b'"' || bytes[k] == b'\'') {
                        let q = bytes[k];
                        let val_start = k + 1;
                        if let Some(rel_end) = bytes[val_start..].iter().position(|&b| b == q) {
                            return open_tag.get(val_start..val_start + rel_end);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_tag_text(fragment: &str, tag: &str) -> Option<String> {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut cursor = 0usize;
    while let Some(start) = find_ascii_ci(fragment, cursor, &open_pat) {
        let after = start + open_pat.len();
        let next_b = fragment.as_bytes().get(after).copied();
        if !matches!(next_b, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            cursor = after;
            continue;
        }
        let open_end = find_tag_end(fragment, start)?;
        if open_end > start && fragment.as_bytes()[open_end - 1] == b'/' {
            cursor = open_end + 1;
            continue;
        }
        let close_start = find_ascii_ci(fragment, open_end + 1, &close_pat)?;
        let inner = fragment.get(open_end + 1..close_start)?;
        return Some(unescape_xml_text(inner));
    }
    None
}

fn collect_server_blocks<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(start) = find_ascii_ci(xml, cursor, &open_pat) {
        let after = start + open_pat.len();
        let next_b = xml.as_bytes().get(after).copied();
        if !matches!(next_b, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            cursor = after;
            continue;
        }
        let Some(open_end) = find_tag_end(xml, start) else {
            break;
        };
        if open_end > start && xml.as_bytes()[open_end - 1] == b'/' {
            cursor = open_end + 1;
            continue;
        }
        let Some(close_start) = find_ascii_ci(xml, open_end + 1, &close_pat) else {
            break;
        };
        if let (Some(open_tag), Some(body)) = (xml.get(start..=open_end), xml.get(open_end + 1..close_start))
        {
            out.push((open_tag, body));
        }
        cursor = close_start + close_pat.len();
    }
    out
}

fn parse_socket_type(raw: &str) -> Option<TlsMode> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("SSL") {
        Some(TlsMode::ImplicitTls)
    } else if t.eq_ignore_ascii_case("STARTTLS") {
        Some(TlsMode::StartTls)
    } else {
        None
    }
}

fn parse_server_endpoint(body: &str) -> Option<ServerEndpoint> {
    let host = extract_tag_text(body, "hostname")?;
    let host = host.trim().to_ascii_lowercase();
    if !is_valid_mail_hostname(&host) {
        return None;
    }
    let port_raw = extract_tag_text(body, "port")?;
    let port = port_raw.trim().parse::<u16>().ok().filter(|&p| p > 0)?;
    let socket_raw = extract_tag_text(body, "socketType")?;
    let tls = parse_socket_type(&socket_raw)?;
    Some(ServerEndpoint { host, port, tls })
}

fn pick_preferred_endpoint(
    current: Option<ServerEndpoint>,
    candidate: ServerEndpoint,
) -> Option<ServerEndpoint> {
    match current {
        None => Some(candidate),
        Some(prev) => {
            if prev.tls != TlsMode::ImplicitTls && candidate.tls == TlsMode::ImplicitTls {
                Some(candidate)
            } else {
                Some(prev)
            }
        }
    }
}

pub fn parse_autoconfig_xml(
    xml: &str,
    email: &str,
    domain: &str,
    source: DiscoverySource,
) -> Option<DiscoveredMailConfig> {
    let mut imap: Option<ServerEndpoint> = None;
    for (open_tag, body) in collect_server_blocks(xml, "incomingServer") {
        let Some(kind) = extract_attr_value(open_tag, "type") else {
            continue;
        };
        if !kind.trim().eq_ignore_ascii_case("imap") {
            continue;
        }
        if let Some(ep) = parse_server_endpoint(body) {
            imap = pick_preferred_endpoint(imap, ep);
        }
    }

    let mut smtp: Option<ServerEndpoint> = None;
    for (open_tag, body) in collect_server_blocks(xml, "outgoingServer") {
        let Some(kind) = extract_attr_value(open_tag, "type") else {
            continue;
        };
        if !kind.trim().eq_ignore_ascii_case("smtp") {
            continue;
        }
        if let Some(ep) = parse_server_endpoint(body) {
            smtp = pick_preferred_endpoint(smtp, ep);
        }
    }

    let imap = imap?;
    let smtp = smtp?;
    let provider_label = extract_tag_text(xml, "displayName")
        .filter(|s| !s.is_empty())
        .or_else(|| extract_tag_text(xml, "displayShortName").filter(|s| !s.is_empty()));
    let (send_imap_id, auto_append_sent) = apply_provider_heuristics(&imap.host);
    let requires_oauth = imap.host.eq_ignore_ascii_case("outlook.office365.com");

    let requires_host_confirmation =
        hosts_require_cross_domain_confirmation(email, &imap.host, Some(&smtp.host));

    Some(DiscoveredMailConfig {
        email: email.trim().to_string(),
        domain: domain.to_string(),
        source,
        provider_label,
        imap_host: imap.host,
        imap_port: imap.port,
        imap_tls: imap.tls,
        smtp_host: smtp.host,
        smtp_port: smtp.port,
        smtp_tls: smtp.tls,
        send_imap_id,
        auto_append_sent,
        requires_oauth,
        requires_host_confirmation,
        auth_hint: None,
    })
}

pub fn parse_doh_srv_records(json_body: &str) -> Vec<(u16, u16, u16, String)> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_body) else {
        return Vec::new();
    };
    let Some(answers) = val.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for ans in answers {
        if ans.get("type").and_then(|t| t.as_u64()) != Some(33) {
            continue;
        }
        let Some(data) = ans.get("data").and_then(|d| d.as_str()) else {
            continue;
        };
        let parts: Vec<&str> = data.split_whitespace().collect();
        if parts.len() != 4 {
            continue;
        }
        let Ok(priority) = parts[0].parse::<u16>() else {
            continue;
        };
        let Ok(weight) = parts[1].parse::<u16>() else {
            continue;
        };
        let Ok(port) = parts[2].parse::<u16>() else {
            continue;
        };
        if port == 0 {
            continue;
        }
        let target = parts[3].trim_end_matches('.').to_ascii_lowercase();
        if target.is_empty() || !is_valid_mail_hostname(&target) {
            continue;
        }
        records.push((priority, weight, port, target));
    }
    records.sort_by_key(|r| (r.0, Reverse(r.1)));
    records
}

pub fn parse_doh_mx_records(json_body: &str) -> Vec<(u16, String)> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_body) else {
        return Vec::new();
    };
    let Some(answers) = val.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for ans in answers {
        if ans.get("type").and_then(|t| t.as_u64()) != Some(15) {
            continue;
        }
        let Some(data) = ans.get("data").and_then(|d| d.as_str()) else {
            continue;
        };
        let parts: Vec<&str> = data.split_whitespace().collect();
        if parts.len() != 2 {
            continue;
        }
        let Ok(priority) = parts[0].parse::<u16>() else {
            continue;
        };
        let host = parts[1].trim_end_matches('.').to_ascii_lowercase();
        if !is_valid_mail_hostname(&host) {
            continue;
        }
        records.push((priority, host));
    }
    records.sort_by_key(|r| r.0);
    records
}

fn host_matches_suffix(host: &str, suffix: &str) -> bool {
    let clean = suffix.trim_start_matches('.');
    host == clean || host.ends_with(&format!(".{clean}"))
}

fn is_excluded_exmail_mx(mx_host: &str) -> bool {
    let lower = mx_host.trim().trim_end_matches('.').to_ascii_lowercase();
    host_matches_suffix(&lower, "exmail.qq.com")
        || (lower.starts_with("mxbiz") && host_matches_suffix(&lower, "qq.com"))
}

pub fn lookup_provider_by_mx_host(mx_host: &str) -> Option<MxProviderMatch> {
    let lower = mx_host.trim().trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    // Never match Tencent Exmail (exmail.qq.com / mxbiz*.qq.com).
    if is_excluded_exmail_mx(&lower) {
        return None;
    }

    if host_matches_suffix(&lower, "google.com")
        || host_matches_suffix(&lower, "googlemail.com")
        || host_matches_suffix(&lower, "smtp.google.com")
    {
        return Some(MxProviderMatch {
            provider_label: "Google Workspace",
            imap_host: "imap.gmail.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.gmail.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: false,
            requires_oauth: false,
            auth_hint: Some(
                "检测到 Google Workspace 企业邮箱，请使用 Google 应用专用密码（App Password）；Gmail 会自动写入已发送。",
            ),
        });
    }

    if host_matches_suffix(&lower, "mail.protection.outlook.com")
        || host_matches_suffix(&lower, "olc.protection.outlook.com")
    {
        return Some(MxProviderMatch {
            provider_label: "Microsoft 365",
            imap_host: "outlook.office365.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.office365.com",
            smtp_port: 587,
            smtp_tls: TlsMode::StartTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: true,
            auth_hint: Some(
                "检测到 Microsoft 365 托管邮箱。当前版本不支持 Microsoft 登录（OAuth2），Outlook.com / Hotmail 通常无法添加；自定义域名需视租户是否允许基本认证而定。",
            ),
        });
    }

    if host_matches_suffix(&lower, "mxhichina.com") || host_matches_suffix(&lower, "qiye.aliyun.com")
    {
        return Some(MxProviderMatch {
            provider_label: "阿里云企业邮箱",
            imap_host: "imap.qiye.aliyun.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qiye.aliyun.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到阿里云企业邮箱，请使用邮箱密码或客户端专用密码登录。"),
        });
    }

    if host_matches_suffix(&lower, "qiye.163.com")
        || host_matches_suffix(&lower, "ym.163.com")
        || host_matches_suffix(&lower, "icoremail.net")
    {
        return Some(MxProviderMatch {
            provider_label: "网易企业邮箱",
            imap_host: "imap.qiye.163.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.qiye.163.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: true,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到网易企业邮箱（已自动启用 RFC 2971 IMAP ID 握手）。"),
        });
    }

    if host_matches_suffix(&lower, "zoho.com.cn") {
        return Some(MxProviderMatch {
            provider_label: "Zoho Mail CN",
            imap_host: "imap.zoho.com.cn",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.zoho.com.cn",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到 Zoho Mail 中国区托管邮箱，如开启两步验证请使用应用专用密码。"),
        });
    }

    if host_matches_suffix(&lower, "zoho.eu") {
        return Some(MxProviderMatch {
            provider_label: "Zoho Mail EU",
            imap_host: "imap.zoho.eu",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.zoho.eu",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: None,
        });
    }

    if host_matches_suffix(&lower, "zoho.com") || host_matches_suffix(&lower, "zohomail.com") {
        return Some(MxProviderMatch {
            provider_label: "Zoho Mail",
            imap_host: "imap.zoho.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.zoho.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到 Zoho Mail 托管邮箱，如开启两步验证请使用应用专用密码。"),
        });
    }

    if host_matches_suffix(&lower, "messagingengine.com") {
        return Some(MxProviderMatch {
            provider_label: "Fastmail",
            imap_host: "imap.fastmail.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.fastmail.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到 Fastmail 托管邮箱，请使用 Fastmail App Password。"),
        });
    }

    if host_matches_suffix(&lower, "feishu.cn") {
        return Some(MxProviderMatch {
            provider_label: "飞书邮箱",
            imap_host: "imap.feishu.cn",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.feishu.cn",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到飞书企业邮箱，请在飞书邮箱安全设置中生成客户端专用密码。"),
        });
    }

    if host_matches_suffix(&lower, "larksuite.com") {
        return Some(MxProviderMatch {
            provider_label: "Lark Mail",
            imap_host: "imap.larksuite.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.larksuite.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到 Lark 托管邮箱，请使用客户端专用密码登录。"),
        });
    }

    if host_matches_suffix(&lower, "mail.icloud.com") || host_matches_suffix(&lower, "icloud.com") {
        return Some(MxProviderMatch {
            provider_label: "iCloud+",
            imap_host: "imap.mail.me.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.mail.me.com",
            smtp_port: 587,
            smtp_tls: TlsMode::StartTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到 iCloud+ 自定义域名邮箱，请在 appleid.apple.com 生成 App 专用密码。"),
        });
    }

    if host_matches_suffix(&lower, "yandex.net") || host_matches_suffix(&lower, "yandex.ru") {
        return Some(MxProviderMatch {
            provider_label: "Yandex Mail",
            imap_host: "imap.yandex.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.yandex.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: None,
        });
    }

    if host_matches_suffix(&lower, "yahoodns.net") {
        return Some(MxProviderMatch {
            provider_label: "Yahoo Mail",
            imap_host: "imap.mail.yahoo.com",
            imap_port: 993,
            imap_tls: TlsMode::ImplicitTls,
            smtp_host: "smtp.mail.yahoo.com",
            smtp_port: 465,
            smtp_tls: TlsMode::ImplicitTls,
            send_imap_id: false,
            auto_append_sent: true,
            requires_oauth: false,
            auth_hint: Some("检测到 Yahoo 托管邮箱，请使用 App Password 登录。"),
        });
    }

    None
}

pub fn extract_registrable_base_domain(host: &str) -> Option<String> {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if !is_valid_mail_hostname(&clean) {
        return None;
    }
    let reg = rustyfox_core::sender_warnings::registrable_domain(&clean);
    if reg.contains('.') {
        Some(reg)
    } else {
        None
    }
}

async fn read_line_crlf<S>(reader: &mut BufReader<S>) -> Result<String, ()>
where
    S: AsyncRead + Unpin,
{
    let mut raw = Vec::new();
    let n = reader.take(4096).read_until(b'\n', &mut raw).await.map_err(|_| ())?;
    if n == 0 {
        return Err(());
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

async fn probe_smtp_starttls_stream(tcp: TcpStream, server_name: ServerName<'static>) -> Result<(), ()> {
    let mut reader = BufReader::new(tcp);
    // Read 220 banner (possibly multi-line 220-...)
    for _ in 0..32 {
        let line = read_line_crlf(&mut reader).await?;
        if !line.starts_with("220") {
            return Err(());
        }
        if line.as_bytes().get(3) != Some(&b'-') {
            break;
        }
    }
    reader
        .get_mut()
        .write_all(b"EHLO rustyfox.local\r\n")
        .await
        .map_err(|_| ())?;
    reader.get_mut().flush().await.map_err(|_| ())?;
    for _ in 0..32 {
        let line = read_line_crlf(&mut reader).await?;
        if !line.starts_with("250") {
            return Err(());
        }
        if line.as_bytes().get(3) != Some(&b'-') {
            break;
        }
    }
    reader
        .get_mut()
        .write_all(b"STARTTLS\r\n")
        .await
        .map_err(|_| ())?;
    reader.get_mut().flush().await.map_err(|_| ())?;
    let resp = read_line_crlf(&mut reader).await?;
    if !resp.starts_with("220") || !reader.buffer().is_empty() {
        return Err(());
    }
    let tls_cfg = build_client_config().map_err(|_| ())?;
    let _tls = TlsConnector::from(tls_cfg)
        .connect(server_name, reader.into_inner())
        .await
        .map_err(|_| ())?;
    Ok(())
}

/// Probe a live IMAP or SMTP endpoint over pure-Rust `rustls` (no login attempt).
pub async fn probe_mail_endpoint(
    proto: ProbeProtocol,
    host: String,
    port: u16,
    tls: TlsMode,
) -> bool {
    if !is_valid_mail_hostname(&host) || port == 0 {
        return false;
    }
    let host_owned = host.trim().to_string();
    let Ok(server_name) = ServerName::try_from(host_owned.clone()) else {
        return false;
    };
    let Ok(tls_cfg) = build_client_config() else {
        return false;
    };

    timeout(PROBE_TIMEOUT, async move {
        let Ok(tcp) = TcpStream::connect((host_owned.as_str(), port)).await else {
            return false;
        };
        match (proto, tls) {
            (ProbeProtocol::Imap, TlsMode::ImplicitTls) => {
                let Ok(tls_stream) = TlsConnector::from(tls_cfg).connect(server_name, tcp).await else {
                    return false;
                };
                let mut reader = BufReader::new(tls_stream);
                let Ok(line) = read_line_crlf(&mut reader).await else {
                    return false;
                };
                let upper = line.trim_start().to_ascii_uppercase();
                upper.starts_with("* OK") || upper.starts_with("* PREAUTH")
            }
            (ProbeProtocol::Imap, TlsMode::StartTls) => {
                let Ok(upgraded) = perform_starttls_on_stream(tcp).await else {
                    return false;
                };
                TlsConnector::from(tls_cfg)
                    .connect(server_name, upgraded)
                    .await
                    .is_ok()
            }
            (ProbeProtocol::Smtp, TlsMode::ImplicitTls) => {
                let Ok(tls_stream) = TlsConnector::from(tls_cfg).connect(server_name, tcp).await else {
                    return false;
                };
                let mut reader = BufReader::new(tls_stream);
                let Ok(line) = read_line_crlf(&mut reader).await else {
                    return false;
                };
                line.trim_start().starts_with("220")
            }
            (ProbeProtocol::Smtp, TlsMode::StartTls) => {
                probe_smtp_starttls_stream(tcp, server_name).await.is_ok()
            }
        }
    })
    .await
    .unwrap_or(false)
}

async fn query_doh_json<FFetch, FetchFut>(
    fetch_https: &FFetch,
    name: &str,
    rrtype: &str,
) -> Option<String>
where
    FFetch: Fn(String) -> FetchFut,
    FetchFut: Future<Output = Option<String>>,
{
    let alidns_url = format!("https://dns.alidns.com/resolve?name={name}&type={rrtype}");
    if let Some(body) = fetch_https(alidns_url).await
        && !body.trim().is_empty()
    {
        return Some(body);
    }
    let cf_url = format!("https://cloudflare-dns.com/dns-query?name={name}&type={rrtype}");
    fetch_https(cf_url).await.filter(|b| !b.trim().is_empty())
}

pub async fn discover_mail_config<FFetch, FetchFut>(
    email: &str,
    fetch_https: FFetch,
) -> Result<DiscoveredMailConfig, String>
where
    FFetch: Fn(String) -> FetchFut + Copy,
    FetchFut: Future<Output = Option<String>>,
{
    discover_mail_config_with(email, fetch_https, probe_mail_endpoint).await
}

pub async fn discover_mail_config_with<FFetch, FetchFut, FProbe, ProbeFut>(
    email: &str,
    fetch_https: FFetch,
    probe_endpoint: FProbe,
) -> Result<DiscoveredMailConfig, String>
where
    FFetch: Fn(String) -> FetchFut,
    FetchFut: Future<Output = Option<String>>,
    FProbe: Fn(ProbeProtocol, String, u16, TlsMode) -> ProbeFut,
    ProbeFut: Future<Output = bool>,
{
    let clean_email = email.trim();
    let domain = extract_email_domain(clean_email)?;

    // Tier 1: Built-in preset table
    if let Some(preset) = lookup_preset_by_email(clean_email) {
        return Ok(DiscoveredMailConfig {
            email: clean_email.to_string(),
            domain,
            source: DiscoverySource::Preset,
            provider_label: Some(preset.label.to_string()),
            imap_host: preset.imap_host.to_string(),
            imap_port: preset.imap_port,
            imap_tls: preset.imap_tls,
            smtp_host: preset.smtp_host.to_string(),
            smtp_port: preset.smtp_port,
            smtp_tls: preset.smtp_tls,
            send_imap_id: preset.send_imap_id,
            auto_append_sent: preset.auto_append_sent,
            requires_oauth: preset.requires_oauth,
            requires_host_confirmation: false,
            auth_hint: Some(preset.auth_hint.to_string()),
        });
    }

    // Tier 2: Domain Autoconfig XML + Mozilla ISPDB (no email local-part leaked in URLs)
    let url_well_known = format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml");
    let url_autoconfig_sub = format!("https://autoconfig.{domain}/mail/config-v1.1.xml");
    let url_ispdb = format!("https://autoconfig.thunderbird.net/v1.1/{domain}");
    let (res_wk, res_sub, res_ispdb) = tokio::join!(
        fetch_https(url_well_known),
        fetch_https(url_autoconfig_sub),
        fetch_https(url_ispdb),
    );
    for (body_opt, src) in [
        (res_wk, DiscoverySource::AutoconfigDomain),
        (res_sub, DiscoverySource::AutoconfigDomain),
        (res_ispdb, DiscoverySource::Ispdb),
    ] {
        if let Some(xml) = body_opt
            && let Some(cfg) = parse_autoconfig_xml(&xml, clean_email, &domain, src)
        {
            return Ok(cfg);
        }
    }

    // Tier 3: DNS SRV (RFC 6186) + MX via DoH JSON
    let imaps_name = format!("_imaps._tcp.{domain}");
    let imap_name = format!("_imap._tcp.{domain}");
    let submissions_name = format!("_submissions._tcp.{domain}");
    let submission_name = format!("_submission._tcp.{domain}");

    let (imaps_json, imap_json, submissions_json, submission_json, mx_json) = tokio::join!(
        query_doh_json(&fetch_https, &imaps_name, "SRV"),
        query_doh_json(&fetch_https, &imap_name, "SRV"),
        query_doh_json(&fetch_https, &submissions_name, "SRV"),
        query_doh_json(&fetch_https, &submission_name, "SRV"),
        query_doh_json(&fetch_https, &domain, "MX"),
    );

    let srv_imap = imaps_json
        .as_deref()
        .map(parse_doh_srv_records)
        .unwrap_or_default()
        .into_iter()
        .next()
        .map(|(_, _, port, host)| ServerEndpoint {
            host,
            port,
            tls: TlsMode::ImplicitTls,
        })
        .or_else(|| {
            imap_json
                .as_deref()
                .map(parse_doh_srv_records)
                .unwrap_or_default()
                .into_iter()
                .next()
                .map(|(_, _, port, host)| ServerEndpoint {
                    host,
                    port,
                    tls: TlsMode::StartTls,
                })
        });

    let srv_smtp = submissions_json
        .as_deref()
        .map(parse_doh_srv_records)
        .unwrap_or_default()
        .into_iter()
        .next()
        .map(|(_, _, port, host)| ServerEndpoint {
            host,
            port,
            tls: TlsMode::ImplicitTls,
        })
        .or_else(|| {
            submission_json
                .as_deref()
                .map(parse_doh_srv_records)
                .unwrap_or_default()
                .into_iter()
                .next()
                .map(|(_, _, port, host)| ServerEndpoint {
                    host,
                    port,
                    tls: TlsMode::StartTls,
                })
        });

    if let (Some(imap), Some(smtp)) = (srv_imap, srv_smtp) {
        let (send_imap_id, auto_append_sent) = apply_provider_heuristics(&imap.host);
        let requires_oauth = imap.host.eq_ignore_ascii_case("outlook.office365.com");
        let requires_host_confirmation =
            hosts_require_cross_domain_confirmation(clean_email, &imap.host, Some(&smtp.host));
        return Ok(DiscoveredMailConfig {
            email: clean_email.to_string(),
            domain,
            source: DiscoverySource::DnsSrv,
            provider_label: None,
            imap_host: imap.host,
            imap_port: imap.port,
            imap_tls: imap.tls,
            smtp_host: smtp.host,
            smtp_port: smtp.port,
            smtp_tls: smtp.tls,
            send_imap_id,
            auto_append_sent,
            requires_oauth,
            requires_host_confirmation,
            auth_hint: None,
        });
    }

    let mx_records = mx_json
        .as_deref()
        .map(parse_doh_mx_records)
        .unwrap_or_default();
    for (_, mx_host) in &mx_records {
        if let Some(matched) = lookup_provider_by_mx_host(mx_host) {
            return Ok(DiscoveredMailConfig {
                email: clean_email.to_string(),
                domain,
                source: DiscoverySource::DnsMx,
                provider_label: Some(matched.provider_label.to_string()),
                imap_host: matched.imap_host.to_string(),
                imap_port: matched.imap_port,
                imap_tls: matched.imap_tls,
                smtp_host: matched.smtp_host.to_string(),
                smtp_port: matched.smtp_port,
                smtp_tls: matched.smtp_tls,
                send_imap_id: matched.send_imap_id,
                auto_append_sent: matched.auto_append_sent,
                requires_oauth: matched.requires_oauth,
                requires_host_confirmation: false,
                auth_hint: matched.auth_hint.map(str::to_string),
            });
        }
    }

    if let Some((_, primary_mx)) = mx_records.first()
        && !mx_records.iter().any(|(_, h)| is_excluded_exmail_mx(h))
        && let Some(mx_base) = extract_registrable_base_domain(primary_mx)
        && mx_base != domain
    {
        let mx_ispdb_url = format!("https://autoconfig.thunderbird.net/v1.1/{mx_base}");
        if let Some(xml) = fetch_https(mx_ispdb_url).await
            && let Some(cfg) = parse_autoconfig_xml(&xml, clean_email, &domain, DiscoverySource::DnsMx)
        {
            return Ok(cfg);
        }
    }

    // Tier 4: Concurrent host + TLS port probe
    let imap_host_pref = format!("imap.{domain}");
    let mail_host_pref = format!("mail.{domain}");
    let smtp_host_pref = format!("smtp.{domain}");

    let imap_candidates = [
        (imap_host_pref.as_str(), 993u16, TlsMode::ImplicitTls),
        (imap_host_pref.as_str(), 143u16, TlsMode::StartTls),
        (mail_host_pref.as_str(), 993u16, TlsMode::ImplicitTls),
        (mail_host_pref.as_str(), 143u16, TlsMode::StartTls),
        (domain.as_str(), 993u16, TlsMode::ImplicitTls),
    ];
    let smtp_candidates = [
        (smtp_host_pref.as_str(), 465u16, TlsMode::ImplicitTls),
        (smtp_host_pref.as_str(), 587u16, TlsMode::StartTls),
        (mail_host_pref.as_str(), 465u16, TlsMode::ImplicitTls),
        (mail_host_pref.as_str(), 587u16, TlsMode::StartTls),
        (domain.as_str(), 465u16, TlsMode::ImplicitTls),
        (domain.as_str(), 587u16, TlsMode::StartTls),
    ];

    let (imap_results, smtp_results) = tokio::join!(
        join_all(
            imap_candidates
                .iter()
                .map(|&(h, p, t)| probe_endpoint(ProbeProtocol::Imap, h.to_string(), p, t))
        ),
        join_all(
            smtp_candidates
                .iter()
                .map(|&(h, p, t)| probe_endpoint(ProbeProtocol::Smtp, h.to_string(), p, t))
        ),
    );

    let probed_imap = imap_candidates
        .iter()
        .zip(imap_results)
        .find_map(|(&(h, p, t), ok)| {
            ok.then(|| ServerEndpoint {
                host: h.to_string(),
                port: p,
                tls: t,
            })
        });
    let probed_smtp = smtp_candidates
        .iter()
        .zip(smtp_results)
        .find_map(|(&(h, p, t), ok)| {
            ok.then(|| ServerEndpoint {
                host: h.to_string(),
                port: p,
                tls: t,
            })
        });

    if let (Some(imap), Some(smtp)) = (probed_imap, probed_smtp) {
        let (send_imap_id, auto_append_sent) = apply_provider_heuristics(&imap.host);
        return Ok(DiscoveredMailConfig {
            email: clean_email.to_string(),
            domain,
            source: DiscoverySource::HostProbe,
            provider_label: None,
            imap_host: imap.host,
            imap_port: imap.port,
            imap_tls: imap.tls,
            smtp_host: smtp.host,
            smtp_port: smtp.port,
            smtp_tls: smtp.tls,
            send_imap_id,
            auto_append_sent,
            requires_oauth: false,
            requires_host_confirmation: false,
            auth_hint: None,
        });
    }

    Err(format!("No IMAP/SMTP auto-configuration found for {domain}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[test]
    fn parses_autoconfig_xml_ignores_pop3_and_plain_and_handles_utf8() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<clientConfig version="1.1">
  <emailProvider id="example.org">
    <displayName>Example &amp; Co Mail · 企业邮箱</displayName>
    <incomingServer type="pop3">
      <hostname>pop.example.org</hostname>
      <port>995</port>
      <socketType>SSL</socketType>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>imap-plain.example.org</hostname>
      <port>143</port>
      <socketType>plain</socketType>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>imap-starttls.example.org</hostname>
      <port>143</port>
      <socketType>STARTTLS</socketType>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>imap.example.org</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.example.org</hostname>
      <port>587</port>
      <socketType>STARTTLS</socketType>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#;

        let cfg = parse_autoconfig_xml(
            xml,
            "alice@example.org",
            "example.org",
            DiscoverySource::AutoconfigDomain,
        )
        .expect("should parse valid imap+smtp autoconfig");
        assert_eq!(cfg.provider_label.as_deref(), Some("Example & Co Mail · 企业邮箱"));
        assert_eq!(cfg.imap_host, "imap.example.org");
        assert_eq!(cfg.imap_port, 993);
        assert_eq!(cfg.imap_tls, TlsMode::ImplicitTls);
        assert_eq!(cfg.smtp_host, "smtp.example.org");
        assert_eq!(cfg.smtp_port, 587);
        assert_eq!(cfg.smtp_tls, TlsMode::StartTls);
        assert!(!cfg.send_imap_id);
        assert!(cfg.auto_append_sent);

        // POP3-only or plain-only XML must be rejected
        let pop3_only = r#"<clientConfig><emailProvider><incomingServer type="pop3"><hostname>pop.a.com</hostname><port>995</port><socketType>SSL</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp.a.com</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>"#;
        assert!(parse_autoconfig_xml(pop3_only, "a@a.com", "a.com", DiscoverySource::Ispdb).is_none());

        let plain_only = r#"<clientConfig><emailProvider><incomingServer type="imap"><hostname>imap.a.com</hostname><port>143</port><socketType>plain</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp.a.com</hostname><port>25</port><socketType>plain</socketType></outgoingServer></emailProvider></clientConfig>"#;
        assert!(parse_autoconfig_xml(plain_only, "a@a.com", "a.com", DiscoverySource::Ispdb).is_none());

        // Malformed UTF-8/unclosed tags must never panic
        assert!(parse_autoconfig_xml("中文<incomingServer type=\"imap\">", "a@a.com", "a.com", DiscoverySource::Ispdb).is_none());
    }

    #[test]
    fn parses_doh_srv_and_mx_records_with_priority_sorting() {
        let srv_json = r#"{
            "Status": 0,
            "Answer": [
                { "name": "_imaps._tcp.acme.com.", "type": 33, "data": "10 5 993 imap2.acme.com." },
                { "name": "_imaps._tcp.acme.com.", "type": 33, "data": "5 10 993 imap1.acme.com." },
                { "name": "_imaps._tcp.acme.com.", "type": 33, "data": "5 20 993 imap0.acme.com." },
                { "name": "_imaps._tcp.acme.com.", "type": 33, "data": "0 0 0 ." }
            ]
        }"#;
        let srv = parse_doh_srv_records(srv_json);
        assert_eq!(srv.len(), 3);
        assert_eq!(srv[0], (5, 20, 993, "imap0.acme.com".to_string()));
        assert_eq!(srv[1], (5, 10, 993, "imap1.acme.com".to_string()));
        assert_eq!(srv[2], (10, 5, 993, "imap2.acme.com".to_string()));

        let mx_json = r#"{
            "Status": 0,
            "Answer": [
                { "name": "corp.cn.", "type": 15, "data": "20 alt2.aspmx.l.google.com." },
                { "name": "corp.cn.", "type": 15, "data": "10 ASPMX.L.GOOGLE.COM." }
            ]
        }"#;
        let mx = parse_doh_mx_records(mx_json);
        assert_eq!(mx[0], (10, "aspmx.l.google.com".to_string()));
        assert_eq!(mx[1], (20, "alt2.aspmx.l.google.com".to_string()));
    }

    #[test]
    fn maps_mx_hosts_and_excludes_tencent_exmail() {
        let gw = lookup_provider_by_mx_host("aspmx.l.google.com.").expect("google workspace");
        assert_eq!(gw.imap_host, "imap.gmail.com");
        assert!(!gw.auto_append_sent);

        let m365 = lookup_provider_by_mx_host("acme-com.mail.protection.outlook.com").expect("m365");
        assert_eq!(m365.imap_host, "outlook.office365.com");
        assert_eq!(m365.smtp_port, 587);
        assert_eq!(m365.smtp_tls, TlsMode::StartTls);
        assert!(m365.requires_oauth);
        assert!(m365.auth_hint.is_some_and(|h| h.contains("OAuth2") && !h.contains("应用")));
        assert!(!gw.requires_oauth);

        let ali = lookup_provider_by_mx_host("mxn.mxhichina.com").expect("aliyun qiye");
        assert_eq!(ali.imap_host, "imap.qiye.aliyun.com");

        let ne = lookup_provider_by_mx_host("qiye163mx01.qiye.163.com").expect("netease qiye");
        assert!(ne.send_imap_id);

        assert!(lookup_provider_by_mx_host("mxbiz1.qq.com").is_none());
        assert!(lookup_provider_by_mx_host("mxbiz2.qq.com").is_none());
        assert!(lookup_provider_by_mx_host("exmail.qq.com").is_none());

        assert_eq!(
            extract_registrable_base_domain("mx1.hosting.com.cn").as_deref(),
            Some("hosting.com.cn")
        );
        assert_eq!(
            extract_registrable_base_domain("mx1.mailhost.org").as_deref(),
            Some("mailhost.org")
        );
    }

    #[tokio::test]
    async fn discovers_all_four_tiers_and_respects_priority() {
        // Tier 1: Preset hit avoids network calls
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let calls_c = calls.clone();
        let res1 = discover_mail_config_with(
            "alice@163.com",
            move |url| {
                let c = calls_c.clone();
                async move {
                    c.lock().unwrap().push(url);
                    None
                }
            },
            |_, _, _, _| async { false },
        )
        .await
        .expect("preset should match");
        assert_eq!(res1.source, DiscoverySource::Preset);
        assert!(calls.lock().unwrap().is_empty());

        // Tier 2: Domain autoconfig wins over ISPDB, never leaks local-part
        let seen_urls = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_c = seen_urls.clone();
        let res2 = discover_mail_config_with(
            "secretuser@custom-corp.com",
            move |url| {
                let s = seen_c.clone();
                async move {
                    s.lock().unwrap().push(url.clone());
                    if url == "https://custom-corp.com/.well-known/autoconfig/mail/config-v1.1.xml" {
                        Some(r#"<clientConfig><emailProvider><displayName>Custom Corp</displayName><incomingServer type="imap"><hostname>imap.custom-corp.com</hostname><port>993</port><socketType>SSL</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp.custom-corp.com</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>"#.into())
                    } else if url == "https://autoconfig.thunderbird.net/v1.1/custom-corp.com" {
                        Some(r#"<clientConfig><emailProvider><incomingServer type="imap"><hostname>ispdb.custom-corp.com</hostname><port>993</port><socketType>SSL</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp-ispdb.custom-corp.com</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>"#.into())
                    } else {
                        None
                    }
                }
            },
            |_, _, _, _| async { false },
        )
        .await
        .expect("autoconfig domain should match");
        assert_eq!(res2.source, DiscoverySource::AutoconfigDomain);
        assert_eq!(res2.imap_host, "imap.custom-corp.com");
        assert!(seen_urls.lock().unwrap().iter().all(|u| !u.contains("secretuser")));

        // Tier 3a: DNS SRV
        let mut doh_map = HashMap::<String, String>::new();
        doh_map.insert(
            "https://dns.alidns.com/resolve?name=_imaps._tcp.srv-mail.org&type=SRV".into(),
            r#"{"Answer":[{"type":33,"data":"0 1 993 mail-in.srv-mail.org."}]}"#.into(),
        );
        doh_map.insert(
            "https://dns.alidns.com/resolve?name=_submission._tcp.srv-mail.org&type=SRV".into(),
            r#"{"Answer":[{"type":33,"data":"0 1 587 mail-out.srv-mail.org."}]}"#.into(),
        );
        let doh_arc = Arc::new(doh_map);
        let res3a = discover_mail_config_with(
            "u@srv-mail.org",
            move |url| {
                let m = doh_arc.clone();
                async move { m.get(&url).cloned() }
            },
            |_, _, _, _| async { false },
        )
        .await
        .expect("SRV discovery");
        assert_eq!(res3a.source, DiscoverySource::DnsSrv);
        assert_eq!(res3a.imap_host, "mail-in.srv-mail.org");
        assert_eq!(res3a.imap_tls, TlsMode::ImplicitTls);
        assert_eq!(res3a.smtp_host, "mail-out.srv-mail.org");
        assert_eq!(res3a.smtp_port, 587);
        assert_eq!(res3a.smtp_tls, TlsMode::StartTls);

        // Tier 3b: DoH AliDNS fails -> Cloudflare fallback returns MX -> MX-domain ISPDB fallback
        let res3b = discover_mail_config_with(
            "u@biz-client.org",
            |url| async move {
                if url == "https://cloudflare-dns.com/dns-query?name=biz-client.org&type=MX" {
                    Some(r#"{"Answer":[{"type":15,"data":"10 mx1.migadu.com."}]}"#.into())
                } else if url == "https://autoconfig.thunderbird.net/v1.1/migadu.com" {
                    Some(r#"<clientConfig><emailProvider><displayName>Migadu</displayName><incomingServer type="imap"><hostname>imap.migadu.com</hostname><port>993</port><socketType>SSL</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp.migadu.com</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>"#.into())
                } else {
                    None
                }
            },
            |_, _, _, _| async { false },
        )
        .await
        .expect("MX -> ISPDB fallback");
        assert_eq!(res3b.source, DiscoverySource::DnsMx);
        assert_eq!(res3b.imap_host, "imap.migadu.com");
        assert_eq!(res3b.provider_label.as_deref(), Some("Migadu"));

        // Tier 4: HostProbe picks highest priority IMAP (mail.x:993 > x:993) and SMTP (smtp.x:587 > mail.x:465)
        let res4 = discover_mail_config_with(
            "u@probe-co.io",
            |_| async { None },
            |proto, host, port, tls| {
                async move {
                    matches!(
                        (proto, host.as_str(), port, tls),
                        (ProbeProtocol::Imap, "mail.probe-co.io", 993, TlsMode::ImplicitTls)
                            | (ProbeProtocol::Imap, "probe-co.io", 993, TlsMode::ImplicitTls)
                            | (ProbeProtocol::Smtp, "smtp.probe-co.io", 587, TlsMode::StartTls)
                            | (ProbeProtocol::Smtp, "mail.probe-co.io", 465, TlsMode::ImplicitTls)
                    )
                }
            },
        )
        .await
        .expect("host probe discovery");
        assert_eq!(res4.source, DiscoverySource::HostProbe);
        assert_eq!(res4.imap_host, "mail.probe-co.io");
        assert_eq!(res4.imap_port, 993);
        assert_eq!(res4.smtp_host, "smtp.probe-co.io");
        assert_eq!(res4.smtp_port, 587);
        assert_eq!(res4.smtp_tls, TlsMode::StartTls);

        // Exmail MX (mxbiz*.qq.com / exmail.qq.com) must NOT fall through to qq.com ISPDB.
        let fetched_urls = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let fetched_cb = fetched_urls.clone();
        let exmail_res = discover_mail_config_with(
            "u@corp-exmail.example",
            move |url| {
                let urls = fetched_cb.clone();
                async move {
                    urls.lock().unwrap().push(url.clone());
                    if url.contains("type=MX") {
                        Some(r#"{"Answer":[{"type":15,"data":"10 mxbiz1.qq.com."}]}"#.into())
                    } else {
                        None
                    }
                }
            },
            |_, _, _, _| async { false },
        )
        .await;
        assert!(exmail_res.is_err());
        assert!(
            !fetched_urls
                .lock()
                .unwrap()
                .iter()
                .any(|u| u.contains("thunderbird.net/v1.1/qq.com"))
        );

        assert_eq!(
            extract_registrable_base_domain("mx.host.com.tw").as_deref(),
            Some("host.com.tw")
        );
        assert_eq!(
            extract_registrable_base_domain("mail.aramco.com.sa").as_deref(),
            Some("aramco.com.sa")
        );
    }

    #[tokio::test]
    async fn cross_domain_confirmation_policy_flags_unknown_external_hosts_only() {
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@qq.com",
            "imap.qq.com",
            Some("smtp.qq.com")
        ));
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@sub.acme.co.uk",
            "imap.acme.co.uk",
            Some("smtp.acme.co.uk")
        ));
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.gmail.com",
            Some("smtp.gmail.com")
        ));
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.qiye.aliyun.com",
            Some("smtp.qiye.aliyun.com")
        ));
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.qiye.163.com",
            Some("smtp.qiye.163.com")
        ));
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.fastmail.com",
            Some("smtp.fastmail.com")
        ));

        assert!(hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.other-relay.example",
            Some("smtp.corp.example")
        ));
        assert!(hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.corp.example",
            Some("smtp.other-relay.example")
        ));
        assert!(hosts_require_cross_domain_confirmation(
            "alice@qq.com",
            "imap.other-relay.example",
            Some("smtp.qq.com")
        ));
        // 263.net is not in built-in presets or MX providers -> must require confirmation.
        assert!(hosts_require_cross_domain_confirmation(
            "alice@corp.example",
            "imap.263.net",
            Some("smtp.263.net")
        ));
        // Multi-level public suffixes (Saudi gov.sa/edu.sa/org.sa/net.sa, Turkey com.tr, etc.)
        // must never treat different organizations as same-domain.
        assert!(hosts_require_cross_domain_confirmation(
            "alice@ministry.gov.sa",
            "mail.other.gov.sa",
            Some("smtp.other.gov.sa")
        ));
        assert!(hosts_require_cross_domain_confirmation(
            "alice@dept.edu.sa",
            "mail.other.edu.sa",
            None
        ));
        assert!(hosts_require_cross_domain_confirmation(
            "alice@org1.org.sa",
            "mail.org2.org.sa",
            None
        ));
        assert!(hosts_require_cross_domain_confirmation(
            "alice@isp1.net.sa",
            "mail.isp2.net.sa",
            None
        ));
        assert!(hosts_require_cross_domain_confirmation(
            "alice@x.com.tr",
            "mail.y.com.tr",
            None
        ));
        // Subdomain of the SAME organization under a two-level public suffix stays same-domain.
        assert!(!hosts_require_cross_domain_confirmation(
            "alice@sub.ministry.gov.sa",
            "imap.ministry.gov.sa",
            Some("smtp.ministry.gov.sa")
        ));

        let cross_cfg = discover_mail_config_with(
            "alice@corp.example",
            |url| async move {
                if url == "https://corp.example/.well-known/autoconfig/mail/config-v1.1.xml" {
                    Some(
                        r#"<clientConfig><emailProvider><displayName>External</displayName><incomingServer type="imap"><hostname>imap.other-relay.example</hostname><port>993</port><socketType>SSL</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp.other-relay.example</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>"#
                            .into(),
                    )
                } else {
                    None
                }
            },
            |_, _, _, _| async { false },
        )
        .await
        .expect("cross-domain autoconfig");
        assert!(cross_cfg.requires_host_confirmation);

        let same_cfg = discover_mail_config_with(
            "alice@corp.example",
            |url| async move {
                if url == "https://corp.example/.well-known/autoconfig/mail/config-v1.1.xml" {
                    Some(
                        r#"<clientConfig><emailProvider><displayName>Corp</displayName><incomingServer type="imap"><hostname>imap.corp.example</hostname><port>993</port><socketType>SSL</socketType></incomingServer><outgoingServer type="smtp"><hostname>smtp.corp.example</hostname><port>465</port><socketType>SSL</socketType></outgoingServer></emailProvider></clientConfig>"#
                            .into(),
                    )
                } else {
                    None
                }
            },
            |_, _, _, _| async { false },
        )
        .await
        .expect("same-domain autoconfig");
        assert!(!same_cfg.requires_host_confirmation);
    }
}

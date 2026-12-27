use crate::model::TlsMode;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ProviderPreset {
    pub label: &'static str,
    pub domains: &'static [&'static str],
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub send_imap_id: bool,
    pub auto_append_sent: bool,
    pub requires_oauth: bool,
    pub auth_hint: &'static str,
}

/// Mainstream IMAP + SMTP provider presets updated to modern TLS endpoints.
/// Tencent Exmail and POP3 are excluded.
pub const PROVIDER_PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        label: "QQ 邮箱",
        domains: &["qq.com", "foxmail.com", "vip.qq.com"],
        imap_host: "imap.qq.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.qq.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 QQ 邮箱设置 -> 账户 -> POP3/IMAP 服务中开启 IMAP 并使用 16 位授权码登录。",
    },
    ProviderPreset {
        label: "NetEase 163",
        domains: &["163.com"],
        imap_host: "imap.163.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.163.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: true,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "163 邮箱需开启 IMAP 服务并使用客户端授权密码（RustyFox 会自动发送 RFC 2971 ID 握手）。",
    },
    ProviderPreset {
        label: "NetEase 126",
        domains: &["126.com"],
        imap_host: "imap.126.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.126.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: true,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "126 邮箱需开启 IMAP 服务并使用客户端授权密码。",
    },
    ProviderPreset {
        label: "NetEase VIP 163",
        domains: &["vip.163.com"],
        imap_host: "imap.vip.163.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.vip.163.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: true,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "VIP 163 邮箱需开启 IMAP 服务并使用客户端授权密码。",
    },
    ProviderPreset {
        label: "NetEase Yeah",
        domains: &["yeah.net"],
        imap_host: "imap.yeah.net",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.yeah.net",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: true,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "yeah.net 邮箱需开启 IMAP 服务并使用客户端授权密码。",
    },
    ProviderPreset {
        label: "China Mobile 139",
        domains: &["139.com"],
        imap_host: "imap.139.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.139.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 139 邮箱设置中启用 IMAP 并获取授权码。",
    },
    ProviderPreset {
        label: "China Telecom 189",
        domains: &["189.cn"],
        imap_host: "imap.189.cn",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.189.cn",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 189 邮箱设置中启用 IMAP 客户端授权码。",
    },
    ProviderPreset {
        label: "Aliyun Mail",
        domains: &["aliyun.com"],
        imap_host: "imap.aliyun.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.aliyun.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请使用阿里云邮箱密码或三方客户端专用密码。",
    },
    ProviderPreset {
        label: "Sina Mail",
        domains: &["sina.com", "sina.cn", "vip.sina.com"],
        imap_host: "imap.sina.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.sina.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在新浪邮箱设置中开启 IMAP/SMTP 服务并使用授权码。",
    },
    ProviderPreset {
        label: "Gmail",
        domains: &["gmail.com", "googlemail.com"],
        imap_host: "imap.gmail.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.gmail.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: false,
        requires_oauth: false,
        auth_hint: "请使用 Google 账号应用专用密码（App Password）；Gmail 会自动写入已发送，无需客户端重复追加。",
    },
    ProviderPreset {
        label: "iCloud Mail",
        domains: &["icloud.com", "me.com", "mac.com"],
        imap_host: "imap.mail.me.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.mail.me.com",
        smtp_port: 587,
        smtp_tls: TlsMode::StartTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 appleid.apple.com 生成 App 专用密码。",
    },
    ProviderPreset {
        label: "Yahoo Mail",
        domains: &["yahoo.com", "ymail.com", "rocketmail.com"],
        imap_host: "imap.mail.yahoo.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.mail.yahoo.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 Yahoo 账号安全设置中生成 App Password（应用专用密码）登录。",
    },
    ProviderPreset {
        label: "Fastmail",
        domains: &["fastmail.com", "fastmail.fm"],
        imap_host: "imap.fastmail.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.fastmail.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 Fastmail Settings -> Privacy & Security -> App Passwords 生成客户端专用密码。",
    },
    ProviderPreset {
        label: "Zoho Mail",
        domains: &["zoho.com", "zohomail.com"],
        imap_host: "imap.zoho.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.zoho.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 Zoho Mail 设置中启用 IMAP 访问；如开启两步验证请使用应用专用密码。",
    },
    ProviderPreset {
        label: "Zoho Mail CN",
        domains: &["zoho.com.cn"],
        imap_host: "imap.zoho.com.cn",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.zoho.com.cn",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在 Zoho Mail 中国区设置中启用 IMAP；如开启两步验证请使用应用专用密码。",
    },
    ProviderPreset {
        label: "Sohu Mail",
        domains: &["sohu.com"],
        imap_host: "imap.sohu.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.sohu.com",
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: false,
        auth_hint: "请在搜狐邮箱设置中开启 IMAP/SMTP 服务并使用授权码或客户端密码。",
    },
    ProviderPreset {
        label: "Outlook / Hotmail",
        domains: &["outlook.com", "hotmail.com", "live.com", "live.cn"],
        imap_host: "outlook.office365.com",
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp-mail.outlook.com",
        smtp_port: 587,
        smtp_tls: TlsMode::StartTls,
        send_imap_id: false,
        auto_append_sent: true,
        requires_oauth: true,
        auth_hint: "当前版本不支持 Microsoft 登录（OAuth2），Outlook.com / Hotmail 通常无法添加。",
    },
];

pub fn lookup_preset_by_email(email: &str) -> Option<&'static ProviderPreset> {
    let domain = email.trim().rsplit_once('@')?.1.to_ascii_lowercase();
    PROVIDER_PRESETS
        .iter()
        .find(|p| p.domains.iter().any(|d| *d == domain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_mainstream_providers_and_excludes_exmail() {
        let qq = lookup_preset_by_email("alice@foxmail.com").expect("qq preset");
        assert_eq!(qq.imap_host, "imap.qq.com");
        assert_eq!(qq.imap_port, 993);

        let netease = lookup_preset_by_email("bob@163.com").expect("163 preset");
        assert!(netease.send_imap_id);

        let gmail = lookup_preset_by_email("carol@gmail.com").expect("gmail preset");
        assert!(!gmail.auto_append_sent);

        let yahoo = lookup_preset_by_email("dave@yahoo.com").expect("yahoo preset");
        assert_eq!(yahoo.imap_host, "imap.mail.yahoo.com");
        assert_eq!(yahoo.smtp_port, 465);

        let fastmail = lookup_preset_by_email("erin@fastmail.com").expect("fastmail preset");
        assert_eq!(fastmail.imap_host, "imap.fastmail.com");

        let zoho = lookup_preset_by_email("frank@zoho.com").expect("zoho preset");
        assert_eq!(zoho.imap_host, "imap.zoho.com");

        let zoho_cn = lookup_preset_by_email("grace@zoho.com.cn").expect("zoho cn preset");
        assert_eq!(zoho_cn.imap_host, "imap.zoho.com.cn");

        let sohu = lookup_preset_by_email("henry@sohu.com").expect("sohu preset");
        assert_eq!(sohu.imap_host, "imap.sohu.com");
        assert!(!sohu.requires_oauth);

        let outlook = lookup_preset_by_email("iris@outlook.com").expect("outlook preset");
        assert!(outlook.requires_oauth);
        assert!(!outlook.auth_hint.contains("应用密码"));
        assert!(outlook.auth_hint.contains("OAuth2"));
        assert_eq!(
            PROVIDER_PRESETS.last().map(|p| p.imap_host),
            Some("outlook.office365.com"),
            "Outlook preset should be placed at the end of PROVIDER_PRESETS"
        );
        assert!(
            PROVIDER_PRESETS
                .iter()
                .filter(|p| p.imap_host != "outlook.office365.com")
                .all(|p| !p.requires_oauth)
        );

        assert!(lookup_preset_by_email("user@exmail.qq.com").is_none());
    }
}

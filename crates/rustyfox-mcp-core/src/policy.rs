use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

pub const DEFAULT_APPROVAL_TIMEOUT_SECS: u32 = 55;
pub const MIN_APPROVAL_TIMEOUT_SECS: u32 = 15;
pub const MAX_APPROVAL_TIMEOUT_SECS: u32 = 300;

/// Tri-state permission for high-risk MCP write switches (`allow_send`, `allow_delete`,
/// `allow_permanent_delete`).
///
/// Serializes strictly as TOML/JSON `false` (`Deny`), `"ask"` (`Ask`), or `true` (`Allow`).
/// Any unknown string or type fails deserialization so callers fall back to `McpPolicy::fail_closed()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WritePermission {
    #[default]
    Deny,
    Ask,
    Allow,
}

#[derive(Serialize, Deserialize, specta::Type)]
#[serde(untagged)]
#[allow(dead_code)]
enum WritePermissionTs {
    Bool(bool),
    Ask(WritePermissionAskTag),
}

#[derive(Serialize, Deserialize, specta::Type)]
#[allow(dead_code)]
enum WritePermissionAskTag {
    #[serde(rename = "ask")]
    Ask,
}

impl WritePermission {
    pub const fn is_denied(self) -> bool {
        matches!(self, Self::Deny)
    }

    pub const fn is_ask(self) -> bool {
        matches!(self, Self::Ask)
    }

    pub const fn is_allowed(self) -> bool {
        matches!(self, Self::Allow)
    }

    pub const fn is_enabled(self) -> bool {
        !self.is_denied()
    }
}

impl From<bool> for WritePermission {
    fn from(v: bool) -> Self {
        if v { Self::Allow } else { Self::Deny }
    }
}

impl Serialize for WritePermission {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Deny => serializer.serialize_bool(false),
            Self::Ask => serializer.serialize_str("ask"),
            Self::Allow => serializer.serialize_bool(true),
        }
    }
}

impl<'de> Deserialize<'de> for WritePermission {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct WritePermissionVisitor;
        impl<'de> de::Visitor<'de> for WritePermissionVisitor {
            type Value = WritePermission;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("false, true, or \"ask\"")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(WritePermission::from(v))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v == "ask" {
                    Ok(WritePermission::Ask)
                } else {
                    Err(E::invalid_value(de::Unexpected::Str(v), &self))
                }
            }
        }
        deserializer.deserialize_any(WritePermissionVisitor)
    }
}

#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml parse error: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("toml serialize error: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("policy validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct McpServerConfig {
    pub http_enabled: bool,
    pub http_bind: String,
    pub require_bearer_token: bool,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            http_enabled: true,
            http_bind: "127.0.0.1:47291".to_string(),
            require_bearer_token: true,
        }
    }
}

/// Write capabilities default to `false` until explicitly enabled by the user
/// in the desktop UI or `mcp_policy.toml`. MCP itself exposes ZERO tools to modify this file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct McpPermissions {
    pub allow_read: bool,
    /// Hide verification code, login link, and password-reset messages from the last 30 days.
    /// Defaults to `true` (including for legacy `mcp_policy.toml` files that omit this field).
    pub hide_auth_messages: bool,
    pub allow_draft: bool,
    pub allow_attachment_write: bool,
    pub allow_mark_read_flag: bool,
    pub allow_move_archive_label: bool,
    #[specta(type = WritePermissionTs)]
    pub allow_delete: WritePermission,
    #[specta(type = WritePermissionTs)]
    pub allow_permanent_delete: WritePermission,
    #[specta(type = WritePermissionTs)]
    pub allow_send: WritePermission,
}

impl Default for McpPermissions {
    fn default() -> Self {
        Self {
            allow_read: true,
            hide_auth_messages: true,
            allow_draft: false,
            allow_attachment_write: false,
            allow_mark_read_flag: false,
            allow_move_archive_label: false,
            allow_delete: WritePermission::Deny,
            allow_permanent_delete: WritePermission::Deny,
            allow_send: WritePermission::Deny,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct McpLimits {
    pub max_sends_per_hour: u32,
    pub max_attachment_read_mb: u32,
    pub max_recipients_per_send: u32,
    /// Timeout (in seconds) for interactive `ask` desktop approval prompts (valid range: 15..=300).
    pub approval_timeout_secs: u32,
    /// Empty = all configured accounts allowed.
    pub allowed_accounts: Vec<String>,
    /// Empty = any recipient domain allowed when sending via MCP.
    pub allowed_recipient_domains: Vec<String>,
}

impl Default for McpLimits {
    fn default() -> Self {
        Self {
            max_sends_per_hour: 20,
            max_attachment_read_mb: 10,
            max_recipients_per_send: 20,
            approval_timeout_secs: DEFAULT_APPROVAL_TIMEOUT_SECS,
            allowed_accounts: Vec::new(),
            allowed_recipient_domains: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct McpPolicy {
    pub server: McpServerConfig,
    pub permissions: McpPermissions,
    pub limits: McpLimits,
}

impl McpPolicy {
    /// Fail-closed policy returned when an existing `mcp_policy.toml` cannot be read or parsed.
    pub fn fail_closed() -> Self {
        Self {
            server: McpServerConfig {
                http_enabled: false,
                ..McpServerConfig::default()
            },
            permissions: McpPermissions {
                allow_read: false,
                hide_auth_messages: true,
                allow_draft: false,
                allow_attachment_write: false,
                allow_mark_read_flag: false,
                allow_move_archive_label: false,
                allow_delete: WritePermission::Deny,
                allow_permanent_delete: WritePermission::Deny,
                allow_send: WritePermission::Deny,
            },
            limits: McpLimits::default(),
        }
    }

    pub fn is_account_allowed(&self, account_id: &str) -> bool {
        self.limits.allowed_accounts.is_empty()
            || self
                .limits
                .allowed_accounts
                .iter()
                .any(|a| a.eq_ignore_ascii_case(account_id))
    }

    pub fn mode_badge(&self) -> &'static str {
        if self.permissions.allow_draft
            || self.permissions.allow_attachment_write
            || self.permissions.allow_send.is_enabled()
            || self.permissions.allow_delete.is_enabled()
            || self.permissions.allow_permanent_delete.is_enabled()
            || self.permissions.allow_move_archive_label
            || self.permissions.allow_mark_read_flag
        {
            "RW"
        } else {
            "RO"
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let addr: std::net::SocketAddr = self
            .server
            .http_bind
            .trim()
            .parse()
            .map_err(|e| format!("Invalid http_bind address '{}': {e}", self.server.http_bind))?;
        if !addr.ip().is_loopback() {
            return Err(format!(
                "http_bind must be a loopback address (127.0.0.1 or ::1), got {}",
                addr.ip()
            ));
        }
        if self.limits.max_sends_per_hour == 0 || self.limits.max_sends_per_hour > 500 {
            return Err("max_sends_per_hour must be between 1 and 500".to_string());
        }
        if self.limits.max_attachment_read_mb == 0 || self.limits.max_attachment_read_mb > 100 {
            return Err("max_attachment_read_mb must be between 1 and 100".to_string());
        }
        if self.limits.max_recipients_per_send == 0 || self.limits.max_recipients_per_send > 100 {
            return Err("max_recipients_per_send must be between 1 and 100".to_string());
        }
        if self.limits.approval_timeout_secs < MIN_APPROVAL_TIMEOUT_SECS
            || self.limits.approval_timeout_secs > MAX_APPROVAL_TIMEOUT_SECS
        {
            return Err(format!(
                "approval_timeout_secs must be between {MIN_APPROVAL_TIMEOUT_SECS} and {MAX_APPROVAL_TIMEOUT_SECS}"
            ));
        }
        for raw in &self.limits.allowed_recipient_domains {
            let d = raw.trim();
            if d.is_empty()
                || d.contains('@')
                || d.chars().any(char::is_whitespace)
                || d.starts_with('.')
                || d.ends_with('.')
                || !d.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            {
                return Err(format!("Invalid allowed_recipient_domains entry: '{raw}'"));
            }
        }
        Ok(())
    }

    pub fn is_domain_allowed(&self, domain: &str) -> bool {
        if self.limits.allowed_recipient_domains.is_empty() {
            return true;
        }
        self.limits
            .allowed_recipient_domains
            .iter()
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(domain))
    }

    pub fn is_recipient_domain_allowed(&self, raw_addr: &str) -> Result<bool, String> {
        let trimmed = raw_addr.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
            return Err("Recipient address is empty or contains control characters".to_string());
        }
        let domain = rustyfox_proto::smtp::extract_mailbox_domain(trimmed)
            .map_err(|e| format!("Invalid recipient email address: '{raw_addr}' ({e})"))?;
        if domain.is_empty()
            || domain.chars().any(char::is_whitespace)
            || domain.starts_with('.')
            || domain.ends_with('.')
        {
            return Err(format!("Invalid recipient domain: '{domain}'"));
        }
        Ok(self.is_domain_allowed(&domain))
    }
}

pub fn default_policy_path() -> PathBuf {
    if let Ok(custom) = std::env::var("RUSTYFOX_MCP_POLICY")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("RustyFox").join("mcp_policy.toml");
    }
    PathBuf::from("mcp_policy.toml")
}

pub fn load_or_default_policy(path: &Path) -> Result<McpPolicy, PolicyError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(McpPolicy::default()),
        Err(e) => return Err(PolicyError::Io(e)),
    };
    if text.trim().is_empty() {
        return Err(PolicyError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "mcp_policy.toml is empty",
        )));
    }
    let policy: McpPolicy = toml::from_str(&text)?;
    policy.validate().map_err(PolicyError::Validation)?;
    Ok(policy)
}

pub fn save_policy(path: &Path, policy: &McpPolicy) -> Result<(), PolicyError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(policy)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp_path = parent.join(format!(".mcp_policy.{}.tmp", uuid::Uuid::new_v4().simple()));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp_path)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    // Rust's `std::fs::rename` replaces existing targets atomically on Unix and Windows
    // (`ReplaceIfExists = TRUE`). Retry transient locks instead of ever deleting `path` first,
    // because removing `mcp_policy.toml` before rename could leave the file missing and trigger
    // `McpPolicy::default()` fail-open on reload.
    let mut last_err = None;
    for attempt in 0..5 {
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(10u64 << attempt));
                }
            }
        }
    }
    if let Some(rename_err) = last_err {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(PolicyError::Io(rename_err));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_is_read_only_loopback_with_auth() {
        let p = McpPolicy::default();
        assert!(p.server.http_enabled);
        assert_eq!(p.server.http_bind, "127.0.0.1:47291");
        assert!(p.server.require_bearer_token);
        assert!(p.permissions.allow_read);
        assert!(p.permissions.hide_auth_messages);
        assert!(!p.permissions.allow_draft);
        assert!(!p.permissions.allow_attachment_write);
        assert!(!p.permissions.allow_mark_read_flag);
        assert!(!p.permissions.allow_move_archive_label);
        assert!(p.permissions.allow_delete.is_denied());
        assert!(p.permissions.allow_permanent_delete.is_denied());
        assert!(p.permissions.allow_send.is_denied());
        assert_eq!(p.limits.approval_timeout_secs, DEFAULT_APPROVAL_TIMEOUT_SECS);
        assert_eq!(p.mode_badge(), "RO");
        assert!(p.validate().is_ok());
    }

    #[test]
    fn mode_badge_flips_to_rw_for_each_individual_write_switch() {
        let switches: [fn(&mut McpPermissions); 10] = [
            |perm| perm.allow_draft = true,
            |perm| perm.allow_attachment_write = true,
            |perm| perm.allow_mark_read_flag = true,
            |perm| perm.allow_move_archive_label = true,
            |perm| perm.allow_delete = WritePermission::Allow,
            |perm| perm.allow_delete = WritePermission::Ask,
            |perm| perm.allow_permanent_delete = WritePermission::Allow,
            |perm| perm.allow_permanent_delete = WritePermission::Ask,
            |perm| perm.allow_send = WritePermission::Allow,
            |perm| perm.allow_send = WritePermission::Ask,
        ];
        for enable in switches {
            let mut p = McpPolicy::default();
            enable(&mut p.permissions);
            assert_eq!(p.mode_badge(), "RW");
        }
    }

    #[test]
    fn parses_write_permission_tri_state_and_rejects_unknown_values_and_bad_timeouts() {
        let parsed: McpPolicy = toml::from_str(
            "[permissions]\nallow_send = \"ask\"\nallow_delete = true\nallow_permanent_delete = false\n[limits]\napproval_timeout_secs = 120\n",
        )
        .expect("valid tri-state toml");
        assert_eq!(parsed.permissions.allow_send, WritePermission::Ask);
        assert_eq!(parsed.permissions.allow_delete, WritePermission::Allow);
        assert_eq!(parsed.permissions.allow_permanent_delete, WritePermission::Deny);
        assert_eq!(parsed.limits.approval_timeout_secs, 120);
        assert!(parsed.validate().is_ok());

        let roundtrip = toml::to_string_pretty(&parsed).unwrap();
        assert!(roundtrip.contains("allow_send = \"ask\""));
        assert!(roundtrip.contains("allow_delete = true"));
        assert!(roundtrip.contains("allow_permanent_delete = false"));
        assert_eq!(toml::from_str::<McpPolicy>(&roundtrip).unwrap(), parsed);

        // Unknown string MUST fail parse (so callers fail closed)
        for bad in [
            "[permissions]\nallow_send = \"yes\"\n",
            "[permissions]\nallow_send = \"ASK\"\n",
            "[permissions]\nallow_delete = \"maybe\"\n",
            "[permissions]\nallow_permanent_delete = 1\n",
        ] {
            assert!(toml::from_str::<McpPolicy>(bad).is_err(), "expected parse failure for {bad}");
        }

        // Timeout boundaries: 14 fail, 15 ok, 300 ok, 301 fail
        for (secs, ok) in [(0, false), (14, false), (15, true), (55, true), (300, true), (301, false)] {
            let mut pol = McpPolicy::default();
            pol.limits.approval_timeout_secs = secs;
            assert_eq!(pol.validate().is_ok(), ok, "timeout {secs}");
        }
    }

    #[test]
    fn validate_enforces_loopback_limits_and_domain_format() {
        let mut p = McpPolicy::default();
        p.server.http_bind = "[::1]:47291".to_string();
        assert!(p.validate().is_ok());

        for bad_bind in ["0.0.0.0:47291", "192.168.1.10:47291", "not-a-socket"] {
            let mut bad = McpPolicy::default();
            bad.server.http_bind = bad_bind.to_string();
            assert!(bad.validate().is_err(), "expected error for bind {bad_bind}");
        }

        // Exact boundary checks for limits
        for (sends, ok) in [(0, false), (1, true), (500, true), (501, false)] {
            let mut pol = McpPolicy::default();
            pol.limits.max_sends_per_hour = sends;
            assert_eq!(pol.validate().is_ok(), ok);
        }
        for (mb, ok) in [(0, false), (1, true), (100, true), (101, false)] {
            let mut pol = McpPolicy::default();
            pol.limits.max_attachment_read_mb = mb;
            assert_eq!(pol.validate().is_ok(), ok);
        }
        for (rcpt, ok) in [(0, false), (1, true), (100, true), (101, false)] {
            let mut pol = McpPolicy::default();
            pol.limits.max_recipients_per_send = rcpt;
            assert_eq!(pol.validate().is_ok(), ok);
        }

        for bad_dom in ["", "   ", "user@example.com", "ex ample.com", ".example.com", "example.com.", "bad/dom"] {
            let mut pol = McpPolicy::default();
            pol.limits.allowed_recipient_domains = vec![bad_dom.to_string()];
            assert!(pol.validate().is_err(), "expected invalid domain {bad_dom:?}");
        }
        let mut good_dom = McpPolicy::default();
        good_dom.limits.allowed_recipient_domains = vec!["sub-1.example.com".to_string()];
        assert!(good_dom.validate().is_ok());
    }

    #[test]
    fn checks_account_and_recipient_domain_allowlists_and_persists_policy() {
        let mut p = McpPolicy::default();
        assert!(p.is_account_allowed("any_acc"));
        p.limits.allowed_accounts = vec!["Acc_One".to_string()];
        assert!(p.is_account_allowed("acc_one"));
        assert!(!p.is_account_allowed("acc_two"));

        assert_eq!(p.is_recipient_domain_allowed("Alice <alice@example.com>"), Ok(true));
        assert!(p.is_recipient_domain_allowed("").is_err());
        assert!(p.is_recipient_domain_allowed("a@b.com\r\nBcc: evil@x.com").is_err());
        assert!(p.is_recipient_domain_allowed("missing-at-sign").is_err());
        assert!(p.is_recipient_domain_allowed("@example.com").is_err());
        assert!(p.is_recipient_domain_allowed("alice@").is_err());
        assert!(p.is_recipient_domain_allowed("a@b@c.com").is_err());
        assert!(p.is_recipient_domain_allowed("alice@.example.com").is_err());
        assert!(p.is_recipient_domain_allowed("alice@example.com.").is_err());
        assert!(p.is_recipient_domain_allowed("alice@ex ample.com").is_err());

        p.limits.allowed_recipient_domains = vec!["Example.COM".to_string()];
        assert_eq!(p.is_recipient_domain_allowed("Alice <alice@example.com>"), Ok(true));
        assert_eq!(p.is_recipient_domain_allowed("bob@other.org"), Ok(false));
        // Regression: quoted local-part containing allowed domain must NOT bypass allowlist
        assert_eq!(
            p.is_recipient_domain_allowed("\"<a@example.com>\"@evil.com"),
            Ok(false)
        );

        let dir = std::env::temp_dir().join(format!("rustyfox_pol_{}", uuid::Uuid::new_v4()));
        let path = dir.join("nested").join("mcp_policy.toml");
        assert_eq!(load_or_default_policy(&path).unwrap(), McpPolicy::default());
        p.permissions.allow_draft = true;
        save_policy(&path, &p).unwrap();
        assert_eq!(load_or_default_policy(&path).unwrap(), p);

        // Regression: empty or malformed existing policy file must error (so callers fail closed)
        std::fs::write(&path, "").unwrap();
        assert!(load_or_default_policy(&path).is_err());
        std::fs::write(&path, "[permissions\nbroken").unwrap();
        assert!(load_or_default_policy(&path).is_err());
        let fc = McpPolicy::fail_closed();
        assert!(!fc.server.http_enabled);
        assert!(!fc.permissions.allow_read);
        assert!(fc.permissions.hide_auth_messages);

        // Legacy policy file omitting `hide_auth_messages` must default to `true`.
        let legacy: McpPolicy = toml::from_str(
            "[permissions]\nallow_read = true\nallow_draft = true\n",
        )
        .expect("legacy policy parses");
        assert!(legacy.permissions.hide_auth_messages);
        let explicit_off: McpPolicy = toml::from_str(
            "[permissions]\nallow_read = true\nhide_auth_messages = false\n",
        )
        .expect("explicit false parses");
        assert!(!explicit_off.permissions.hide_auth_messages);

        // Regression: out-of-range limits must be rejected by load_or_default_policy
        std::fs::write(
            &path,
            "[server]\nhttp_enabled = true\nhttp_bind = \"127.0.0.1:47291\"\nrequire_bearer_token = true\n\
             [permissions]\nallow_read = true\n\
             [limits]\nmax_sends_per_hour = 999\nmax_attachment_read_mb = 10\nmax_recipients_per_send = 5\n",
        )
        .unwrap();
        assert!(load_or_default_policy(&path).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

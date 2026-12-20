use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml parse error: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("toml serialize error: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpPermissions {
    pub allow_read: bool,
    pub allow_draft: bool,
    pub allow_attachment_write: bool,
    pub allow_mark_read_flag: bool,
    pub allow_move_archive_label: bool,
    pub allow_delete: bool,
    pub allow_permanent_delete: bool,
    pub allow_send: bool,
}

impl Default for McpPermissions {
    fn default() -> Self {
        Self {
            allow_read: true,
            allow_draft: false,
            allow_attachment_write: false,
            allow_mark_read_flag: false,
            allow_move_archive_label: false,
            allow_delete: false,
            allow_permanent_delete: false,
            allow_send: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpLimits {
    pub max_sends_per_hour: u32,
    pub max_attachment_read_mb: u32,
    pub max_recipients_per_send: u32,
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
            allowed_accounts: Vec::new(),
            allowed_recipient_domains: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpPolicy {
    pub server: McpServerConfig,
    pub permissions: McpPermissions,
    pub limits: McpLimits,
}

impl McpPolicy {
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
            || self.permissions.allow_send
            || self.permissions.allow_delete
            || self.permissions.allow_permanent_delete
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

    pub fn is_recipient_domain_allowed(&self, raw_addr: &str) -> Result<bool, String> {
        let trimmed = raw_addr.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
            return Err("Recipient address is empty or contains control characters".to_string());
        }
        let email = if let Some(lt) = trimmed.rfind('<')
            && let Some(rel_gt) = trimmed[lt + 1..].find('>')
        {
            trimmed[lt + 1..lt + 1 + rel_gt].trim()
        } else {
            trimmed
        };
        let parts: Vec<&str> = email.split('@').collect();
        if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
            return Err(format!("Invalid recipient email address: '{raw_addr}'"));
        }
        let domain = parts[1];
        if domain.chars().any(char::is_whitespace) || domain.starts_with('.') || domain.ends_with('.') {
            return Err(format!("Invalid recipient domain: '{domain}'"));
        }
        if self.limits.allowed_recipient_domains.is_empty() {
            return Ok(true);
        }
        Ok(self
            .limits
            .allowed_recipient_domains
            .iter()
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(domain)))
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
    if !path.exists() {
        return Ok(McpPolicy::default());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(toml::from_str(&text)?)
}

pub fn save_policy(path: &Path, policy: &McpPolicy) -> Result<(), PolicyError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(policy)?;
    std::fs::write(path, text)?;
    Ok(())
}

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
            allow_draft: true,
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
    /// Empty = all configured accounts allowed.
    pub allowed_accounts: Vec<String>,
}

impl Default for McpLimits {
    fn default() -> Self {
        Self {
            max_sends_per_hour: 20,
            max_attachment_read_mb: 10,
            allowed_accounts: Vec::new(),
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
        if self.permissions.allow_send
            || self.permissions.allow_delete
            || self.permissions.allow_move_archive_label
            || self.permissions.allow_mark_read_flag
        {
            "RW"
        } else {
            "RO"
        }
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

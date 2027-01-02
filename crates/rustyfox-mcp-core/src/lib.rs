#![forbid(unsafe_code)]

pub mod approval;
pub mod events;
pub mod http;
pub mod policy;
pub mod router;
pub mod skill;
pub mod skill_install;

pub use approval::{
    ApprovalBrokerEvent, ApprovalDecision, ApprovalKind, ApprovalRequestPayload,
    MAX_PENDING_APPROVALS, McpApprovalBroker, compute_delete_approval_hash,
    compute_divergence_approval_hash, compute_send_approval_hash,
};
pub use events::{MailboxChangeEvent, McpEventBus};
pub use http::{
    HttpServerHandle, MIN_MCP_BEARER_TOKEN_BYTES, compute_health_hmac, generate_health_nonce,
    spawn_embedded_http_server, validate_bearer_token, verify_health_hmac,
};
pub use policy::{
    DEFAULT_APPROVAL_TIMEOUT_SECS, MAX_APPROVAL_TIMEOUT_SECS, MIN_APPROVAL_TIMEOUT_SECS,
    McpLimits, McpPermissions, McpPolicy, McpServerConfig, WritePermission,
    load_or_default_policy, save_policy,
};
pub use router::{
    McpContext, RustyFoxMcpServer, handle_jsonrpc_line, handle_jsonrpc_value,
    handle_jsonrpc_value_compat, tool_definitions,
};
pub use skill::{
    MAX_INSTRUCTIONS_CHARS, MCP_SERVER_INSTRUCTIONS, RUSTYFOX_SKILL_NAME, RUSTYFOX_SKILL_URI,
    SKILL_MD_CONTENT, bundled_sep2640_skill, bundled_skill_resource,
    bundled_skill_resource_contents, bundled_skill_sha256_hex,
};
pub use skill_install::{
    AGENT_CATALOG, AGENT_DOCS_VERIFIED_DATE, AgentCatalogEntry, DetectionEnv,
    McpClientConfigSnippet, SKILL_TARGETS, SkillInstallOutcome, SkillInstallState,
    SkillTargetSpec, SkillTargetStatus, auto_update_installed_skills,
    build_mcp_client_config_snippets, export_skill_to_folder, install_skill_targets,
    list_skill_targets, uninstall_skill_target,
};

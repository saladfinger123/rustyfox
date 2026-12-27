#![forbid(unsafe_code)]

pub mod approval;
pub mod events;
pub mod http;
pub mod policy;
pub mod router;

pub use approval::{
    ApprovalBrokerEvent, ApprovalDecision, ApprovalKind, ApprovalRequestPayload,
    MAX_PENDING_APPROVALS, McpApprovalBroker, compute_delete_approval_hash,
    compute_send_approval_hash,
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
    handle_jsonrpc_value_compat,
};

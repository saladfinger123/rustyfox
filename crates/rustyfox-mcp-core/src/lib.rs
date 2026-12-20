#![forbid(unsafe_code)]

pub mod http;
pub mod policy;
pub mod router;

pub use http::{
    HttpServerHandle, MIN_MCP_BEARER_TOKEN_BYTES, compute_health_hmac, generate_health_nonce,
    spawn_embedded_http_server, validate_bearer_token, verify_health_hmac,
};
pub use policy::{McpLimits, McpPermissions, McpPolicy, McpServerConfig, load_or_default_policy, save_policy};
pub use router::{McpContext, handle_jsonrpc_line, handle_jsonrpc_value};

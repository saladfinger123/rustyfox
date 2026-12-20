#![forbid(unsafe_code)]

pub mod http;
pub mod policy;
pub mod router;

pub use http::{HttpServerHandle, spawn_embedded_http_server};
pub use policy::{McpLimits, McpPermissions, McpPolicy, McpServerConfig, load_or_default_policy, save_policy};
pub use router::{McpContext, handle_jsonrpc_line, handle_jsonrpc_value};

//! Pure policy, configuration, and provider calls. No UI and no MCP types.

mod b64;
mod config;
mod model;
mod safety;

pub use b64::{decode as decode_base64, encode as encode_base64};
pub use config::{load_config, Config, McpServerConfig, ModelProfile, Mode};
pub use model::{
    allows_image, complete, complete_with, credential_state, parse_chat_body, parse_responses_body, ModelError,
};
pub use safety::{assess, looks_like_secret, Action, Risk};

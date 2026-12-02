//! Parameter structs for the MCP tools, plus the serde default functions
//! they reference. Kept out of the tool router so `server/mod.rs` stays
//! under the file-size limit.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::tools;

/// Parameters for tools that only take an app name.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppParams {
    /// Dokku app name
    pub app: String,
}

/// Parameters for `app_config`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppConfigParams {
    /// Dokku app name
    pub app: String,
    /// Reveal secret values instead of masking them as ***
    #[serde(default)]
    pub reveal_secrets: bool,
}

/// Parameters for `app_logs`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppLogsParams {
    /// Dokku app name
    pub app: String,
    /// Number of log lines to fetch (default 50, hard max 500)
    #[serde(default = "default_log_lines")]
    pub lines: u32,
}

/// Parameters for `app_url`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppUrlParams {
    /// Dokku app name
    pub app: String,
    /// URL scheme used for derived domains (default "https")
    #[serde(default = "default_scheme")]
    pub scheme: String,
}

/// Parameters for `create_app`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateAppParams {
    /// New app name: lowercase letters, digits, hyphens
    pub name: String,
}

/// Parameters for `set_config`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetConfigParams {
    /// Dokku app name
    pub app: String,
    /// KEY=value pairs to set; values are never echoed back
    pub pairs: BTreeMap<String, String>,
    /// Must be true to proceed
    #[serde(default)]
    pub confirm: bool,
    /// Do not restart the app after setting the config
    #[serde(default)]
    pub no_restart: bool,
}

/// Parameters for `restart_app`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RestartAppParams {
    /// Dokku app name
    pub app: String,
    /// Must be true to proceed
    #[serde(default)]
    pub confirm: bool,
}

/// Parameters for `scale_app`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScaleAppParams {
    /// Dokku app name
    pub app: String,
    /// Process types to scale, e.g. {"web": 2, "worker": 1}
    pub scale: BTreeMap<String, u32>,
    /// Must be true to proceed
    #[serde(default)]
    pub confirm: bool,
}

/// Parameters for `set_ports`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetPortsParams {
    /// Dokku app name
    pub app: String,
    /// Port mappings to set, e.g. ["http:80:5000"]; replaces the whole map
    pub mappings: Vec<String>,
    /// Must be true to proceed
    #[serde(default)]
    pub confirm: bool,
}

/// Parameters for `deploy_app`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeployAppParams {
    /// Dokku app name
    pub app: String,
    /// Path to a local git clone of the app, on the machine running this server
    pub repo: String,
    /// Git ref to push (branch/tag name or HEAD); defaults to HEAD
    #[serde(default = "default_ref", rename = "ref")]
    pub git_ref: String,
    /// Must be true to proceed
    #[serde(default)]
    pub confirm: bool,
}

fn default_log_lines() -> u32 {
    tools::DEFAULT_LOG_LINES
}

fn default_scheme() -> String {
    "https".to_string()
}

fn default_ref() -> String {
    "HEAD".to_string()
}

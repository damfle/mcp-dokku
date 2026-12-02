//! Dokku tool implementations: one async function per MCP tool, grouped by
//! Dokku concern.
//!
//! Read-only tools: [`list_apps`], [`app_report`], [`app_config`],
//! [`app_logs`], [`app_domains`], [`app_url`], [`app_ports`],
//! [`app_builds`], [`app_proxy`], [`app_network`], [`app_checks`].
//! Mutating tools (read-write mode plus an explicit `confirm`):
//! [`create_app`], [`set_config`], [`restart_app`], [`scale_app`],
//! [`set_ports`], [`deploy_app`]. There is intentionally no free-form exec
//! tool and no `destroy_app`.

mod apps;
mod config_vars;
mod deploy;
mod domains;
mod logs;
mod ports;
mod ps;
mod reports;

pub use apps::{create_app, list_apps};
pub use config_vars::{app_config, set_config};
pub use deploy::{MAX_DEPLOY_OUTPUT_LINES, deploy_app, tail_lines};
pub use domains::{app_domains, app_url};
pub use logs::app_logs;
pub use ports::{app_ports, set_ports};
pub use ps::{app_report, restart_app, scale_app};
pub use reports::{app_builds, app_checks, app_network, app_proxy};

use thiserror::Error;

use crate::config::GuardError;
use crate::deploy::DeployError;
use crate::parsers::ParseError;
use crate::ssh::SshError;

/// Default number of log lines returned by [`app_logs`].
pub const DEFAULT_LOG_LINES: u32 = 50;

/// Hard maximum number of log lines returned by [`app_logs`].
pub const MAX_LOG_LINES: u32 = 500;

/// Errors produced by the tool layer. All of them are surfaced to the MCP
/// caller as tool-level errors (visible in the chat), never as protocol
/// errors.
#[derive(Debug, Error)]
pub enum ToolError {
    /// A guardrail check failed (mode, allowlist/denylist)
    #[error(transparent)]
    Guard(#[from] GuardError),

    /// The app name failed validation
    #[error(
        "invalid app name '{name}': use lowercase letters, digits, and hyphens \
         (must start and end with a letter or digit)"
    )]
    InvalidAppName {
        /// The offending name
        name: String,
    },

    /// A config key failed validation
    #[error("invalid config key '{key}': expected [A-Za-z_][A-Za-z0-9_]*")]
    InvalidConfigKey {
        /// The offending key
        key: String,
    },

    /// A mutating tool was called without `confirm = true`
    #[error("{tool} requires confirm=true to proceed — pass confirm=true explicitly{extra}")]
    ConfirmRequired {
        /// The tool that requires confirmation
        tool: &'static str,
        /// Extra context, e.g. the keys about to be set
        extra: String,
    },

    /// `pairs` was empty
    #[error("pairs must include at least one KEY=value entry")]
    EmptyPairs,

    /// `scale` was empty
    #[error("scale must include at least one process type (e.g. web=1)")]
    EmptyScale,

    /// A scale spec was malformed
    #[error("invalid scale spec '{spec}': expected process-name=non-negative-integer")]
    InvalidScale {
        /// The offending spec
        spec: String,
    },

    /// `mappings` was empty
    #[error(
        "mappings must include at least one scheme:host-port:container-port entry (e.g. http:80:5000)"
    )]
    EmptyPortMappings,

    /// A port mapping was malformed
    #[error(
        "invalid port mapping '{spec}': expected scheme:host-port:container-port (e.g. http:80:5000) with ports in 1-65535"
    )]
    InvalidPortMapping {
        /// The offending mapping
        spec: String,
    },

    /// `repo` was empty
    #[error(
        "repo must be a non-empty path to a local git clone on the machine running this server"
    )]
    EmptyRepo,

    /// A git ref was malformed
    #[error("invalid git ref '{git_ref}': use a branch/tag name like main, v1.2.3, or HEAD")]
    InvalidGitRef {
        /// The offending ref
        git_ref: String,
    },

    /// The SSH layer failed
    #[error(transparent)]
    Ssh(#[from] SshError),

    /// The deploy (git push) layer failed
    #[error(transparent)]
    Deploy(#[from] DeployError),

    /// Dokku output could not be parsed
    #[error("failed to parse dokku output: {0}")]
    Parse(#[from] ParseError),
}

/// Returns true when `name` is a valid Dokku app name: lowercase alphanumeric
/// with optional hyphens, starting and ending with a letter or digit.
///
/// # Examples
///
/// ```
/// use mcp_dokku::tools::is_valid_app_name;
///
/// assert!(is_valid_app_name("api"));
/// assert!(is_valid_app_name("my-awesome-app2"));
/// assert!(!is_valid_app_name("-api"));
/// assert!(!is_valid_app_name("api-"));
/// assert!(!is_valid_app_name("My_App"));
/// assert!(!is_valid_app_name(""));
/// ```
pub fn is_valid_app_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let edge_ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if !edge_ok(bytes[0]) || !edge_ok(bytes[bytes.len() - 1]) {
        return false;
    }
    bytes.iter().all(|&b| edge_ok(b) || b == b'-')
}

/// Returns true when `key` is a valid environment variable name.
///
/// # Examples
///
/// ```
/// use mcp_dokku::tools::is_valid_config_key;
///
/// assert!(is_valid_config_key("DATABASE_URL"));
/// assert!(is_valid_config_key("_PRIVATE"));
/// assert!(!is_valid_config_key("1ST"));
/// assert!(!is_valid_config_key("HAS-DASH"));
/// ```
pub fn is_valid_config_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Returns true when `spec` is a valid Dokku port mapping
/// (`scheme:host-port:container-port`, e.g. `http:80:5000`), with a
/// lowercase scheme and both ports in 1-65535.
///
/// # Examples
///
/// ```
/// use mcp_dokku::tools::is_valid_port_mapping;
///
/// assert!(is_valid_port_mapping("http:80:5000"));
/// assert!(is_valid_port_mapping("https:443:8443"));
/// assert!(is_valid_port_mapping("tcp:2222:22"));
/// assert!(!is_valid_port_mapping("http:80"));
/// assert!(!is_valid_port_mapping("http:0:5000"));
/// assert!(!is_valid_port_mapping("http:70000:5000"));
/// assert!(!is_valid_port_mapping("HTTP:80:5000"));
/// assert!(!is_valid_port_mapping("http:80:5000:extra"));
/// assert!(!is_valid_port_mapping(""));
/// ```
pub fn is_valid_port_mapping(spec: &str) -> bool {
    let mut parts = spec.split(':');
    let (Some(scheme), Some(host), Some(container), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let scheme_ok = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase())
        && scheme
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    scheme_ok && valid_port(host) && valid_port(container)
}

/// A port is 1-65535 written in decimal digits only.
fn valid_port(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 5
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u16>().is_ok_and(|p| p > 0)
}

/// Returns true when `git_ref` is safe to pass as a git push refspec:
/// branch/tag-like (`HEAD`, `main`, `v1.2.3`, `feature/x`), never
/// starting with `-`, containing no `..` or whitespace.
///
/// # Examples
///
/// ```
/// use mcp_dokku::tools::is_valid_git_ref;
///
/// assert!(is_valid_git_ref("HEAD"));
/// assert!(is_valid_git_ref("main"));
/// assert!(is_valid_git_ref("v1.2.3"));
/// assert!(is_valid_git_ref("feature/x-y_z"));
/// assert!(!is_valid_git_ref("-x"));
/// assert!(!is_valid_git_ref("a..b"));
/// assert!(!is_valid_git_ref("a b"));
/// assert!(!is_valid_git_ref(""));
/// ```
pub fn is_valid_git_ref(git_ref: &str) -> bool {
    !git_ref.is_empty()
        && !git_ref.starts_with('-')
        && !git_ref.starts_with('/')
        && !git_ref.ends_with('/')
        && !git_ref.ends_with('.')
        && !git_ref.contains("..")
        && git_ref
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_actions;

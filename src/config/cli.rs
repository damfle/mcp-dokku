//! The CLI and TOML file layers of configuration: every option exists in
//! both sources with the same name (`--dokku-host` / `dokku_host`), and an
//! explicit CLI arg beats the env var, the env var beats the file, and a
//! missing source falls through to the built-in default applied in
//! `Config::load`.

use std::path::{Path, PathBuf};

use clap::Parser;
use serde::Deserialize;

use super::ConfigError;

/// Command-line arguments. Each field is optional here so that values not
/// given on the command line or in the environment can fall through to the
/// TOML file before built-in defaults are applied.
#[derive(Debug, Parser)]
#[command(
    name = "mcp-dokku",
    version,
    about = "MCP server that inspects and manages a Dokku host over SSH",
    long_about = None
)]
pub struct Cli {
    /// Path to the TOML config file
    #[arg(long, env = "DOKKU_MCP_CONFIG")]
    pub config: Option<PathBuf>,

    /// Dokku SSH hostname or IP
    #[arg(long, env = "DOKKU_HOST")]
    pub dokku_host: Option<String>,

    /// SSH user: `dokku` for the forced-command user, or a regular user with
    /// `--dokku-command-prefix "sudo -n dokku"`
    #[arg(long, env = "DOKKU_SSH_USER")]
    pub dokku_ssh_user: Option<String>,

    /// Path to the SSH private key (passed to `ssh -i`); omit to use the
    /// ssh agent or `~/.ssh/config`
    #[arg(long, env = "DOKKU_SSH_KEY_PATH")]
    pub dokku_ssh_key_path: Option<PathBuf>,

    /// SSH port
    #[arg(long, env = "DOKKU_SSH_PORT")]
    pub dokku_ssh_port: Option<u16>,

    /// Prefix prepended to every remote dokku invocation, e.g.
    /// `sudo -n dokku`; empty for the dokku forced-command user
    #[arg(long, env = "DOKKU_COMMAND_PREFIX")]
    pub dokku_command_prefix: Option<String>,

    /// Server mode: `read-only` or `read-write`
    #[arg(long, env = "DOKKU_MCP_MODE")]
    pub dokku_mcp_mode: Option<String>,

    /// Comma-separated app allowlist; empty means all apps are allowed
    #[arg(long, env = "DOKKU_APP_ALLOWLIST")]
    pub dokku_app_allowlist: Option<String>,

    /// Comma-separated app denylist; always wins over the allowlist
    #[arg(long, env = "DOKKU_APP_DENYLIST")]
    pub dokku_app_denylist: Option<String>,

    /// Per-command SSH timeout in seconds
    #[arg(long, env = "DOKKU_COMMAND_TIMEOUT_SECONDS")]
    pub command_timeout_seconds: Option<u64>,

    /// SSH user for git-push deploys (`deploy_app`). Must be Dokku's
    /// forced-command user when `dokku_ssh_user` is a sudo user, because
    /// only the `dokku` user can receive git pushes
    #[arg(long, env = "DOKKU_GIT_USER")]
    pub dokku_git_user: Option<String>,

    /// Timeout in seconds for one `deploy_app` git push (builds can take
    /// minutes)
    #[arg(long, env = "DOKKU_DEPLOY_TIMEOUT_SECONDS")]
    pub dokku_deploy_timeout_seconds: Option<u64>,

    /// Optional `host:port` for the Prometheus /metrics and health
    /// (/healthz, /readyz, /startupz) endpoint; disabled when unset
    #[arg(long, env = "DOKKU_MCP_METRICS_ADDR")]
    pub metrics_addr: Option<String>,
}

/// The TOML file layer. All fields optional; anything unset falls through to
/// built-in defaults.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct FileConfig {
    /// Dokku SSH hostname or IP
    pub dokku_host: Option<String>,
    /// SSH user
    pub dokku_ssh_user: Option<String>,
    /// Path to the SSH private key
    pub dokku_ssh_key_path: Option<PathBuf>,
    /// SSH port
    pub dokku_ssh_port: Option<u16>,
    /// Prefix prepended to every remote dokku invocation
    pub dokku_command_prefix: Option<String>,
    /// Server mode: `read-only` or `read-write`
    pub dokku_mcp_mode: Option<String>,
    /// Comma-separated app allowlist
    pub dokku_app_allowlist: Option<String>,
    /// Comma-separated app denylist
    pub dokku_app_denylist: Option<String>,
    /// Per-command SSH timeout in seconds
    pub command_timeout_seconds: Option<u64>,
    /// SSH user for git-push deploys
    pub dokku_git_user: Option<String>,
    /// Timeout for one deploy git push, in seconds
    pub dokku_deploy_timeout_seconds: Option<u64>,
    /// Optional metrics/health listen address
    pub metrics_addr: Option<String>,
}

/// Choose the first set value, else the default: CLI > file > built-in.
pub(crate) fn pick<T: Clone>(cli: &Option<T>, file: &Option<T>, default: T) -> T {
    cli.clone().or_else(|| file.clone()).unwrap_or(default)
}

/// Read and parse a TOML config file.
pub(crate) fn read_file(path: &Path) -> Result<FileConfig, ConfigError> {
    if !path.exists() {
        return Err(ConfigError::MissingConfigFile {
            path: path.to_path_buf(),
        });
    }
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::ReadConfigFile {
        path: path.to_path_buf(),
        source,
    })?;
    toml::from_str(&text).map_err(|source| ConfigError::ParseConfigFile {
        path: path.to_path_buf(),
        source,
    })
}

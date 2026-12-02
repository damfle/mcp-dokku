//! Configuration loading with CLI > environment > TOML file precedence.
//!
//! Every option exists in all three sources with the same name:
//! `--dokku-host` (CLI), `DOKKU_HOST` (env), `dokku_host` (TOML).
//! An explicit CLI arg beats the env var, the env var beats the file,
//! and a missing source falls through to the built-in default.
//!
//! The CLI and file layers live in the `cli` submodule; this module holds
//! the resolved [`Config`], the [`Mode`] guard, and the guardrail checks.

mod cli;

use std::collections::HashSet;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use thiserror::Error;

use crate::ssh::shell_quote;

pub use cli::{Cli, FileConfig};
use cli::{pick, read_file};

/// Default name of the TOML config file, loaded when it exists and no
/// `--config` path is given.
pub const DEFAULT_CONFIG_FILE: &str = "config.toml";

/// Server mode guarding mutating tools.
///
/// # Examples
///
/// ```
/// use std::str::FromStr;
/// use mcp_dokku::config::Mode;
///
/// assert_eq!(Mode::from_str("read-only"), Ok(Mode::ReadOnly));
/// assert_eq!(Mode::from_str("READ_WRITE"), Ok(Mode::ReadWrite));
/// assert!(Mode::from_str("admin").is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Only read-only tools may run
    ReadOnly,
    /// Mutating tools may run (still gated by `confirm`)
    ReadWrite,
}

impl Mode {
    /// Canonical string form (`read-only` / `read-write`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::ReadOnly => "read-only",
            Mode::ReadWrite => "read-write",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mode {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_lowercase().replace('_', "-").as_str() {
            "read-only" => Ok(Mode::ReadOnly),
            "read-write" => Ok(Mode::ReadWrite),
            _ => Err(()),
        }
    }
}

/// Errors raised while loading configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `dokku_host` was not provided by any source
    #[error(
        "DOKKU_HOST is required — pass --dokku-host, set the DOKKU_HOST env var, \
         or copy config.toml.example to config.toml and fill in dokku_host"
    )]
    MissingHost,

    /// `dokku_mcp_mode` was not a known mode
    #[error("invalid DOKKU_MCP_MODE '{value}': expected 'read-only' or 'read-write'")]
    InvalidMode {
        /// The offending value
        value: String,
    },

    /// An explicitly passed `--config` path does not exist
    #[error(
        "config file '{path}' does not exist — copy config.toml.example to '{path}' and fill in the values"
    )]
    MissingConfigFile {
        /// The missing path
        path: PathBuf,
    },

    /// The config file could not be read
    #[error("failed to read config file '{path}': {source}")]
    ReadConfigFile {
        /// The file path
        path: PathBuf,
        /// The underlying IO error
        source: std::io::Error,
    },

    /// The config file is not valid TOML
    #[error("failed to parse config file '{path}': {source}")]
    ParseConfigFile {
        /// The file path
        path: PathBuf,
        /// The underlying parse error
        source: toml::de::Error,
    },

    /// `metrics_addr` was not a valid `host:port`
    #[error("invalid DOKKU_MCP_METRICS_ADDR '{value}': expected host:port, e.g. 127.0.0.1:8080")]
    InvalidMetricsAddr {
        /// The offending value
        value: String,
    },
}

/// Errors raised by the guardrail checks in [`Config`].
#[derive(Debug, Error)]
pub enum GuardError {
    /// The app is blocked by the allowlist/denylist
    #[error("app '{app}' is blocked by DOKKU_APP_ALLOWLIST/DOKKU_APP_DENYLIST")]
    AppBlocked {
        /// The blocked app name
        app: String,
    },

    /// A mutating tool was called in read-only mode
    #[error("this action requires DOKKU_MCP_MODE=read-write (current mode: {mode})")]
    WriteModeRequired {
        /// The current mode
        mode: Mode,
    },
}

/// Fully resolved configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Dokku SSH hostname or IP
    pub dokku_host: String,
    /// SSH user
    pub dokku_ssh_user: String,
    /// Path to the SSH private key, if any
    pub dokku_ssh_key_path: Option<PathBuf>,
    /// SSH port
    pub dokku_ssh_port: u16,
    /// Prefix prepended to every remote dokku invocation
    pub dokku_command_prefix: String,
    /// Server mode
    pub dokku_mcp_mode: Mode,
    /// App allowlist; empty means all apps allowed
    pub dokku_app_allowlist: HashSet<String>,
    /// App denylist; always wins
    pub dokku_app_denylist: HashSet<String>,
    /// Per-command SSH timeout in seconds
    pub command_timeout_seconds: u64,
    /// SSH user for git-push deploys (`deploy_app`)
    pub dokku_git_user: String,
    /// Timeout for one deploy git push, in seconds
    pub dokku_deploy_timeout_seconds: u64,
    /// Optional metrics/health listen address (parsed from `metrics_addr`)
    pub metrics_addr: Option<SocketAddr>,
}

impl Config {
    /// Load configuration from CLI args, environment, and the TOML file.
    ///
    /// Precedence is CLI > env > file > built-in default. The file is
    /// `config.toml` in the current directory unless `--config` says
    /// otherwise; an explicitly passed path must exist.
    ///
    /// # Errors
    ///
    /// Returns an error when `dokku_host` is missing, the mode string is
    /// unknown, or an explicitly requested config file cannot be read or
    /// parsed.
    ///
    /// # Examples
    ///
    /// ```
    /// use clap::Parser;
    /// use mcp_dokku::config::{Cli, Config, Mode};
    ///
    /// let cli = Cli::try_parse_from(["mcp-dokku", "--dokku-host", "dokku.example.com"]).unwrap();
    /// let config = Config::load(&cli).unwrap();
    /// assert_eq!(config.dokku_host, "dokku.example.com");
    /// assert_eq!(config.dokku_mcp_mode, Mode::ReadOnly);
    /// ```
    pub fn load(cli: &Cli) -> Result<Self, ConfigError> {
        let file = match &cli.config {
            Some(path) => Some(read_file(path)?),
            None => {
                let default = Path::new(DEFAULT_CONFIG_FILE);
                if default.exists() {
                    Some(read_file(default)?)
                } else {
                    None
                }
            }
        };
        let file = file.unwrap_or_default();

        let dokku_host = pick(&cli.dokku_host, &file.dokku_host, String::new());
        if dokku_host.trim().is_empty() {
            return Err(ConfigError::MissingHost);
        }
        let mode_raw = pick(
            &cli.dokku_mcp_mode,
            &file.dokku_mcp_mode,
            "read-only".to_string(),
        );
        let dokku_mcp_mode = Mode::from_str(&mode_raw).map_err(|()| ConfigError::InvalidMode {
            value: mode_raw.clone(),
        })?;

        Ok(Config {
            dokku_host: dokku_host.trim().to_string(),
            dokku_ssh_user: pick(
                &cli.dokku_ssh_user,
                &file.dokku_ssh_user,
                "dokku".to_string(),
            ),
            dokku_ssh_key_path: cli
                .dokku_ssh_key_path
                .clone()
                .or_else(|| file.dokku_ssh_key_path.clone()),
            dokku_ssh_port: pick(&cli.dokku_ssh_port, &file.dokku_ssh_port, 22),
            dokku_command_prefix: pick(
                &cli.dokku_command_prefix,
                &file.dokku_command_prefix,
                String::new(),
            ),
            dokku_mcp_mode,
            dokku_app_allowlist: split_csv(&pick(
                &cli.dokku_app_allowlist,
                &file.dokku_app_allowlist,
                String::new(),
            )),
            dokku_app_denylist: split_csv(&pick(
                &cli.dokku_app_denylist,
                &file.dokku_app_denylist,
                String::new(),
            )),
            command_timeout_seconds: pick(
                &cli.command_timeout_seconds,
                &file.command_timeout_seconds,
                30,
            ),
            dokku_git_user: pick(
                &cli.dokku_git_user,
                &file.dokku_git_user,
                "dokku".to_string(),
            ),
            dokku_deploy_timeout_seconds: pick(
                &cli.dokku_deploy_timeout_seconds,
                &file.dokku_deploy_timeout_seconds,
                600,
            ),
            metrics_addr: match pick(&cli.metrics_addr, &file.metrics_addr, String::new()) {
                raw if raw.trim().is_empty() => None,
                raw => Some(
                    raw.trim()
                        .parse::<SocketAddr>()
                        .map_err(|_| ConfigError::InvalidMetricsAddr { value: raw.clone() })?,
                ),
            },
        })
    }

    /// The `user@host` target passed to ssh.
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::testing::stub_config;
    ///
    /// assert_eq!(stub_config(Mode::ReadOnly).ssh_target(), "dokku@dokku.example.test");
    /// ```
    pub fn ssh_target(&self) -> String {
        format!("{}@{}", self.dokku_ssh_user, self.dokku_host)
    }

    /// The git remote URL used by `deploy_app` for `app`: an `ssh://` URL
    /// with the git user, host, and port, and the bare app name as path
    /// (Dokku's forced-command user maps it to `/home/dokku/<app>.git`;
    /// the `.git` suffix must NOT be appended).
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::testing::stub_config;
    ///
    /// let config = stub_config(Mode::ReadOnly);
    /// assert_eq!(
    ///     config.git_remote("api"),
    ///     "ssh://dokku@dokku.example.test:22/api"
    /// );
    /// ```
    pub fn git_remote(&self, app: &str) -> String {
        format!(
            "ssh://{}@{}:{}/{}",
            self.dokku_git_user, self.dokku_host, self.dokku_ssh_port, app
        )
    }

    /// The `GIT_SSH_COMMAND` value used for git-push deploys: `ssh` with the
    /// configured key and port plus non-interactive options, so `git push`
    /// authenticates the same way as the management connection.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::PathBuf;
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::testing::stub_config;
    ///
    /// let mut config = stub_config(Mode::ReadOnly);
    /// config.dokku_ssh_key_path = Some(PathBuf::from("/home/you/.ssh/id_ed25519"));
    /// assert_eq!(
    ///     config.git_ssh_command(),
    ///     "ssh -i /home/you/.ssh/id_ed25519 -p 22 -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=accept-new"
    /// );
    /// ```
    pub fn git_ssh_command(&self) -> String {
        let mut parts: Vec<String> = vec!["ssh".to_string()];
        if let Some(key) = &self.dokku_ssh_key_path {
            parts.push("-i".to_string());
            parts.push(shell_quote(&key.to_string_lossy()));
        }
        parts.push("-p".to_string());
        parts.push(self.dokku_ssh_port.to_string());
        for option in [
            "BatchMode=yes",
            "ConnectTimeout=10",
            "StrictHostKeyChecking=accept-new",
        ] {
            parts.push("-o".to_string());
            parts.push(option.to_string());
        }
        parts.join(" ")
    }

    /// Whether `app` passes the allowlist/denylist checks.
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::testing::stub_config_lists;
    ///
    /// let config = stub_config_lists(Mode::ReadOnly, "api", "db");
    /// assert!(config.is_app_allowed("api"));
    /// assert!(!config.is_app_allowed("db"));
    /// assert!(!config.is_app_allowed("other"));
    /// ```
    pub fn is_app_allowed(&self, app: &str) -> bool {
        if self.dokku_app_denylist.contains(app) {
            return false;
        }
        if !self.dokku_app_allowlist.is_empty() && !self.dokku_app_allowlist.contains(app) {
            return false;
        }
        true
    }

    /// Error unless `app` passes the allowlist/denylist checks.
    ///
    /// # Errors
    ///
    /// Returns [`GuardError::AppBlocked`] when the app is denied.
    pub fn require_app_allowed(&self, app: &str) -> Result<(), GuardError> {
        if self.is_app_allowed(app) {
            Ok(())
        } else {
            Err(GuardError::AppBlocked {
                app: app.to_string(),
            })
        }
    }

    /// Error unless the server runs in read-write mode.
    ///
    /// # Errors
    ///
    /// Returns [`GuardError::WriteModeRequired`] in read-only mode.
    pub fn require_write_mode(&self) -> Result<(), GuardError> {
        if self.dokku_mcp_mode == Mode::ReadWrite {
            Ok(())
        } else {
            Err(GuardError::WriteModeRequired {
                mode: self.dokku_mcp_mode,
            })
        }
    }
}

/// Split a comma-separated list into a set of trimmed, non-empty entries.
///
/// # Examples
///
/// ```
/// use mcp_dokku::config::split_csv;
///
/// let set = split_csv(" api , web ,, ");
/// assert!(set.contains("api") && set.contains("web") && set.len() == 2);
/// ```
pub fn split_csv(value: &str) -> HashSet<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests;

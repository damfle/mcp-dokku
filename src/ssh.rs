//! Running Dokku plugin commands on the remote host over SSH.
//!
//! The server shells out to the system `ssh` client, so authentication uses
//! the user's normal ssh setup (agent, `~/.ssh/config`, or an explicit
//! `ssh -i` key). Dokku's forced-command SSH user expects the plugin
//! invocation as the remote command (e.g. `apps:list`); when connecting as a
//! regular user, the configured command prefix (e.g. `sudo -n dokku`) is
//! prepended.
//!
//! The [`DokkuRunner`] trait is the boundary used by tests: unit and
//! integration tests substitute an in-memory fake instead of a real host.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use thiserror::Error;

use crate::config::Config;

/// Errors raised when running a Dokku command over SSH.
#[derive(Debug, Error)]
pub enum SshError {
    /// The `ssh` process could not be spawned or awaited
    #[error("failed to run ssh: {0}")]
    Spawn(#[from] std::io::Error),

    /// The command did not finish within the configured timeout
    #[error("ssh command timed out after {timeout:?}")]
    Timeout {
        /// The timeout that was exceeded
        timeout: Duration,
    },

    /// The remote command exited with a non-zero status
    #[error("dokku command failed ({command}): {message}")]
    Command {
        /// The remote command that was run
        command: String,
        /// The exit status (or -1 when the process was killed by a signal)
        exit_status: i32,
        /// Captured stderr
        stderr: String,
        /// Captured stdout
        stdout: String,
        /// Human-readable message (stderr, else stdout, else the status)
        message: String,
    },
}

impl SshError {
    /// Build a [`SshError::Command`] from raw command output.
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::ssh::SshError;
    ///
    /// let err = SshError::command_failed("apps:list".into(), 1, "boom\n".into(), String::new());
    /// assert!(err.to_string().contains("boom"));
    /// ```
    pub fn command_failed(
        command: String,
        exit_status: i32,
        stderr: String,
        stdout: String,
    ) -> Self {
        let message = {
            let stderr = stderr.trim();
            let stdout = stdout.trim();
            if !stderr.is_empty() {
                stderr.to_string()
            } else if !stdout.is_empty() {
                stdout.to_string()
            } else {
                format!("exit status {exit_status}")
            }
        };
        SshError::Command {
            command,
            exit_status,
            stderr,
            stdout,
            message,
        }
    }
}

/// Boundary for running Dokku plugin invocations on the remote host.
///
/// # Examples
///
/// ```
/// use mcp_dokku::ssh::DokkuRunner;
/// use mcp_dokku::testing::StubRunner;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let runner = StubRunner::scripted(&[("apps:list", Ok("api\n"))]);
/// assert_eq!(runner.run(&["apps:list"]).await.unwrap(), "api\n");
/// # }
/// ```
#[async_trait]
pub trait DokkuRunner: Send + Sync {
    /// Run one Dokku plugin invocation (e.g. `["apps:list", "--format",
    /// "json"]`) and return its stdout.
    ///
    /// # Errors
    ///
    /// Returns an [`SshError`] when the command cannot be run or exits
    /// non-zero.
    async fn run(&self, args: &[&str]) -> Result<String, SshError>;
}

/// A [`DokkuRunner`] backed by the system `ssh` client.
pub struct SystemSsh {
    target: String,
    port: u16,
    key_path: Option<PathBuf>,
    command_prefix: String,
    timeout: Duration,
}

impl SystemSsh {
    /// Build a runner from the resolved configuration.
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::ssh::SystemSsh;
    /// use mcp_dokku::testing::stub_config;
    ///
    /// let ssh = SystemSsh::new(&stub_config(Mode::ReadOnly));
    /// assert_eq!(ssh.remote_command(&["apps:list"]), "apps:list");
    /// ```
    pub fn new(config: &Config) -> Self {
        SystemSsh {
            target: config.ssh_target(),
            port: config.dokku_ssh_port,
            key_path: config.dokku_ssh_key_path.clone(),
            command_prefix: config.dokku_command_prefix.trim().to_string(),
            timeout: Duration::from_secs(config.command_timeout_seconds),
        }
    }

    /// The remote command line for a Dokku plugin invocation: the optional
    /// command prefix followed by the shell-quoted arguments.
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::ssh::SystemSsh;
    /// use mcp_dokku::testing::stub_config;
    ///
    /// let mut config = stub_config(Mode::ReadOnly);
    /// config.dokku_command_prefix = "sudo -n dokku".to_string();
    /// let ssh = SystemSsh::new(&config);
    /// assert_eq!(
    ///     ssh.remote_command(&["config:set", "web", "MSG=hello world"]),
    ///     "sudo -n dokku config:set web 'MSG=hello world'"
    /// );
    /// ```
    pub fn remote_command(&self, args: &[&str]) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(args.len() + 1);
        if !self.command_prefix.is_empty() {
            parts.push(self.command_prefix.clone());
        }
        parts.extend(args.iter().map(|arg| shell_quote(arg)));
        parts.join(" ")
    }
}

#[async_trait]
impl DokkuRunner for SystemSsh {
    async fn run(&self, args: &[&str]) -> Result<String, SshError> {
        if args.is_empty() {
            return Err(SshError::command_failed(
                String::new(),
                -1,
                "DokkuRunner::run requires at least one argument".to_string(),
                String::new(),
            ));
        }
        let remote = self.remote_command(args);
        let mut cmd = tokio::process::Command::new("ssh");
        cmd.arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("ConnectTimeout=10")
            .arg("-o")
            .arg("StrictHostKeyChecking=accept-new")
            .arg("-p")
            .arg(self.port.to_string());
        if let Some(key) = &self.key_path {
            cmd.arg("-i").arg(key);
        }
        cmd.arg(&self.target)
            .arg(&remote)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // On timeout the future is dropped, which kills the ssh child.
            .kill_on_drop(true);
        tracing::debug!(%remote, "running remote dokku command");
        let child = cmd.spawn()?;
        let output = match tokio::time::timeout(self.timeout, child.wait_with_output()).await {
            Ok(result) => result?,
            Err(_) => {
                return Err(SshError::Timeout {
                    timeout: self.timeout,
                });
            }
        };
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if output.status.success() {
            Ok(stdout)
        } else {
            Err(SshError::command_failed(
                remote,
                output.status.code().unwrap_or(-1),
                stderr,
                stdout,
            ))
        }
    }
}

/// Minimal POSIX shell quoting for a single argument.
///
/// Values made only of safe characters pass through unchanged; anything
/// else is wrapped in single quotes with embedded quotes escaped.
///
/// # Examples
///
/// ```
/// use mcp_dokku::ssh::shell_quote;
///
/// assert_eq!(shell_quote("apps:list"), "apps:list");
/// assert_eq!(shell_quote("my-app.dokku.example.com"), "my-app.dokku.example.com");
/// assert_eq!(shell_quote("a b"), "'a b'");
/// assert_eq!(shell_quote("it's"), "'it'\"'\"'s'");
/// assert_eq!(shell_quote(""), "''");
/// ```
pub fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .chars()
        .all(|c| c.is_alphanumeric() || "._:=+/-@".contains(c))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Mode};

    fn test_config() -> Config {
        Config {
            dokku_host: "dokku.example.com".into(),
            dokku_ssh_user: "debian".into(),
            dokku_ssh_key_path: Some(PathBuf::from("/home/you/.ssh/id_ed25519")),
            dokku_ssh_port: 2222,
            dokku_command_prefix: "sudo -n dokku".into(),
            dokku_mcp_mode: Mode::ReadOnly,
            dokku_app_allowlist: Default::default(),
            dokku_app_denylist: Default::default(),
            command_timeout_seconds: 30,
            dokku_git_user: "dokku".into(),
            dokku_deploy_timeout_seconds: 600,
            metrics_addr: None,
        }
    }

    #[test]
    fn remote_command_includes_prefix_and_quotes_args() {
        let ssh = SystemSsh::new(&test_config());
        assert_eq!(
            ssh.remote_command(&["apps:create", "my-app", "--quiet"]),
            "sudo -n dokku apps:create my-app --quiet"
        );
        assert_eq!(
            ssh.remote_command(&["config:set", "web", "MSG=hello world"]),
            "sudo -n dokku config:set web 'MSG=hello world'"
        );
    }

    #[test]
    fn remote_command_without_prefix_sends_bare_invocation() {
        let mut config = test_config();
        config.dokku_command_prefix = String::new();
        config.dokku_ssh_user = "dokku".into();
        let ssh = SystemSsh::new(&config);
        assert_eq!(ssh.remote_command(&["apps:list"]), "apps:list");
        assert_eq!(ssh.target, "dokku@dokku.example.com");
        assert_eq!(ssh.port, 2222);
    }

    #[test]
    fn command_failed_prefers_stderr_then_stdout_then_status() {
        let err = SshError::command_failed("c".into(), 1, "boom\n".into(), String::new());
        assert!(err.to_string().contains("boom"));
        let err = SshError::command_failed("c".into(), 2, String::new(), "out".into());
        assert!(err.to_string().contains("out"));
        let err = SshError::command_failed("c".into(), 42, String::new(), String::new());
        assert!(err.to_string().contains("exit status 42"));
    }
}

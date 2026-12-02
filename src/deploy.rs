//! Deploying apps by pushing a local git clone to the Dokku host.
//!
//! Dokku deploys on `git push`, and a push must go to Dokku's
//! forced-command SSH user (usually `dokku@host`), which a sudo-based
//! management user cannot receive. The server therefore runs `git push`
//! locally — the MCP server runs on the same machine as the MCP client,
//! where the app's clone lives — with `GIT_SSH_COMMAND` pointed at the
//! configured key, port, and `dokku_git_user`, so the agent never needs
//! the SSH key itself.
//!
//! The [`Deployer`] trait is the boundary used by tests: unit and
//! integration tests substitute an in-memory fake instead of a real
//! git/ssh invocation.

use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use thiserror::Error;

use crate::config::Config;

/// Errors raised when running a deploy (`git push`).
#[derive(Debug, Error)]
pub enum DeployError {
    /// The `git` process could not be spawned or awaited
    #[error("failed to run git: {0}")]
    Spawn(#[from] std::io::Error),

    /// The push did not finish within the configured deploy timeout
    #[error("deploy timed out after {timeout:?}")]
    Timeout {
        /// The timeout that was exceeded
        timeout: Duration,
    },

    /// The push exited with a non-zero status
    #[error("deploy failed ({command}): {message}")]
    Command {
        /// The command that was run
        command: String,
        /// The exit status (or -1 when the process was killed by a signal)
        exit_status: i32,
        /// Human-readable message (combined output, else the status)
        message: String,
    },
}

impl DeployError {
    /// Build a [`DeployError::Command`] from a finished process.
    fn command_failed(command: String, exit_status: i32, stdout: String, stderr: String) -> Self {
        let mut combined = stdout.trim().to_string();
        let stderr = stderr.trim();
        if !stderr.is_empty() {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(stderr);
        }
        let message = if combined.is_empty() {
            format!("exit status {exit_status}")
        } else {
            combined
        };
        DeployError::Command {
            command,
            exit_status,
            message,
        }
    }
}

/// Boundary for pushing a local git clone to a Dokku app.
///
/// # Examples
///
/// ```
/// use mcp_dokku::deploy::Deployer;
/// use mcp_dokku::testing::StubDeployer;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let deployer = StubDeployer::scripted(&[(
///     "/repo ssh://dokku@dokku.example.test:22/api HEAD",
///     Ok("-----> Deployed\n"),
/// )]);
/// let out = deployer
///     .push("/repo", "ssh://dokku@dokku.example.test:22/api", "HEAD")
///     .await
///     .unwrap();
/// assert_eq!(out, "-----> Deployed\n");
/// # }
/// ```
#[async_trait]
pub trait Deployer: Send + Sync {
    /// Push `refspec` from the local clone at `repo` to `remote` (a git
    /// URL) and return the combined git/Dokku output.
    ///
    /// # Errors
    ///
    /// Returns a [`DeployError`] when git cannot run, times out, or the
    /// push (and therefore the deploy) fails.
    async fn push(&self, repo: &str, remote: &str, refspec: &str) -> Result<String, DeployError>;
}

/// A [`Deployer`] that runs the system `git` client, using
/// `GIT_SSH_COMMAND` so the push authenticates like the management SSH
/// connection.
pub struct SystemGit {
    git_ssh_command: String,
    timeout: Duration,
}

impl SystemGit {
    /// Build a deployer from the resolved configuration.
    ///
    /// # Examples
    ///
    /// ```
    /// use mcp_dokku::config::Mode;
    /// use mcp_dokku::deploy::SystemGit;
    /// use mcp_dokku::testing::stub_config;
    ///
    /// let git = SystemGit::new(&stub_config(Mode::ReadOnly));
    /// assert_eq!(
    ///     git.git_ssh_command(),
    ///     "ssh -p 22 -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=accept-new"
    /// );
    /// ```
    pub fn new(config: &Config) -> Self {
        SystemGit {
            git_ssh_command: config.git_ssh_command(),
            timeout: Duration::from_secs(config.dokku_deploy_timeout_seconds),
        }
    }

    /// The `GIT_SSH_COMMAND` passed to `git push`.
    pub fn git_ssh_command(&self) -> &str {
        &self.git_ssh_command
    }
}

#[async_trait]
impl Deployer for SystemGit {
    async fn push(&self, repo: &str, remote: &str, refspec: &str) -> Result<String, DeployError> {
        let command = format!("git -C {repo:?} push -- {remote} {refspec}");
        let mut cmd = tokio::process::Command::new("git");
        cmd.arg("-C")
            .arg(repo)
            .arg("push")
            .arg("--")
            .arg(remote)
            .arg(refspec)
            .env("GIT_SSH_COMMAND", &self.git_ssh_command)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // On timeout the future is dropped, which kills the git child.
            .kill_on_drop(true);
        tracing::debug!(%command, "running git push");
        let child = cmd.spawn()?;
        let output = match tokio::time::timeout(self.timeout, child.wait_with_output()).await {
            Ok(result) => result?,
            Err(_) => {
                return Err(DeployError::Timeout {
                    timeout: self.timeout,
                });
            }
        };
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if output.status.success() {
            let mut combined = stdout;
            if !stderr.trim().is_empty() {
                combined.push_str(&stderr);
            }
            Ok(combined)
        } else {
            Err(DeployError::command_failed(
                command,
                output.status.code().unwrap_or(-1),
                stdout,
                stderr,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;
    use crate::testing::stub_config;

    #[test]
    fn git_ssh_command_includes_key_and_port() {
        let mut config = stub_config(Mode::ReadOnly);
        config.dokku_ssh_key_path = Some("/home/you/.ssh/my key".into());
        config.dokku_ssh_port = 2222;
        let git = SystemGit::new(&config);
        assert_eq!(
            git.git_ssh_command(),
            "ssh -i '/home/you/.ssh/my key' -p 2222 -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=accept-new"
        );
    }

    #[test]
    fn command_failed_combines_output_and_falls_back_to_status() {
        let err = DeployError::command_failed("c".into(), 1, "out\n".into(), "boom\n".into());
        assert!(err.to_string().contains("out"));
        assert!(err.to_string().contains("boom"));
        let err = DeployError::command_failed("c".into(), 42, String::new(), String::new());
        assert!(err.to_string().contains("exit status 42"));
    }
}

//! In-memory fakes for the SSH boundary, used by unit tests, integration
//! tests, and doctests so the test suite stays hermetic (no Dokku host
//! needed).

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::config::{Config, Mode, split_csv};
use crate::deploy::{DeployError, Deployer};
use crate::ssh::{DokkuRunner, SshError};

/// A scripted in-memory [`DokkuRunner`]: responses are keyed by the joined
/// argument string (e.g. `"apps:list --format json"`), and every invocation
/// is recorded.
///
/// # Examples
///
/// ```
/// use mcp_dokku::ssh::DokkuRunner;
/// use mcp_dokku::testing::StubRunner;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let runner = StubRunner::scripted(&[("apps:list", Ok("api\nweb\n"))]);
/// let out = runner.run(&["apps:list"]).await.unwrap();
/// assert_eq!(out, "api\nweb\n");
/// assert_eq!(runner.calls(), vec!["apps:list"]);
/// # }
/// ```
pub struct StubRunner {
    calls: Mutex<Vec<String>>,
    responses: HashMap<String, Result<String, String>>,
}

impl Default for StubRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl StubRunner {
    /// An empty runner; every call fails with "no scripted response".
    pub fn new() -> Self {
        StubRunner {
            calls: Mutex::new(Vec::new()),
            responses: HashMap::new(),
        }
    }

    /// A runner with scripted responses: `(joined args, Ok(stdout) | Err(stderr))`.
    pub fn scripted(entries: &[(&str, Result<&str, &str>)]) -> Self {
        let mut runner = Self::new();
        for (args, response) in entries {
            runner = runner.with_response(args, *response);
        }
        runner
    }

    /// Add one scripted response.
    pub fn with_response(mut self, args: &str, response: Result<&str, &str>) -> Self {
        self.responses.insert(
            args.to_string(),
            match response {
                Ok(out) => Ok(out.to_string()),
                Err(e) => Err(e.to_string()),
            },
        );
        self
    }

    /// Every invocation so far, as joined argument strings.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl DokkuRunner for StubRunner {
    async fn run(&self, args: &[&str]) -> Result<String, SshError> {
        let key = args.join(" ");
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(key.clone());
        }
        match self.responses.get(&key) {
            Some(Ok(out)) => Ok(out.clone()),
            Some(Err(e)) => Err(SshError::command_failed(key, 1, e.clone(), String::new())),
            None => Err(SshError::command_failed(
                key,
                127,
                "no scripted response".to_string(),
                String::new(),
            )),
        }
    }
}

/// A scripted in-memory [`Deployer`]: responses are keyed by the joined
/// `"{repo} {remote} {refspec}"` string, and every push is recorded.
///
/// # Examples
///
/// ```
/// use mcp_dokku::deploy::Deployer;
/// use mcp_dokku::testing::StubDeployer;
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// let deployer = StubDeployer::scripted(&[("/r ssh://dokku@h:22/api HEAD", Ok("ok\n"))]);
/// let out = deployer.push("/r", "ssh://dokku@h:22/api", "HEAD").await.unwrap();
/// assert_eq!(out, "ok\n");
/// assert_eq!(deployer.calls(), vec!["/r ssh://dokku@h:22/api HEAD"]);
/// # }
/// ```
pub struct StubDeployer {
    calls: Mutex<Vec<String>>,
    responses: HashMap<String, Result<String, String>>,
}

impl Default for StubDeployer {
    fn default() -> Self {
        Self::new()
    }
}

impl StubDeployer {
    /// An empty deployer; every push fails with "no scripted response".
    pub fn new() -> Self {
        StubDeployer {
            calls: Mutex::new(Vec::new()),
            responses: HashMap::new(),
        }
    }

    /// A deployer with scripted responses: `(joined "repo remote refspec",
    /// Ok(output) | Err(message))`.
    pub fn scripted(entries: &[(&str, Result<&str, &str>)]) -> Self {
        let mut deployer = Self::new();
        for (args, response) in entries {
            deployer = deployer.with_response(args, *response);
        }
        deployer
    }

    /// Add one scripted response.
    pub fn with_response(mut self, args: &str, response: Result<&str, &str>) -> Self {
        self.responses.insert(
            args.to_string(),
            match response {
                Ok(out) => Ok(out.to_string()),
                Err(e) => Err(e.to_string()),
            },
        );
        self
    }

    /// Every push so far, as joined `"repo remote refspec"` strings.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl Deployer for StubDeployer {
    async fn push(&self, repo: &str, remote: &str, refspec: &str) -> Result<String, DeployError> {
        let key = format!("{repo} {remote} {refspec}");
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(key.clone());
        }
        match self.responses.get(&key) {
            Some(Ok(out)) => Ok(out.clone()),
            Some(Err(e)) => Err(DeployError::Command {
                command: format!("git -C {repo} push -- {remote} {refspec}"),
                exit_status: 1,
                message: e.clone(),
            }),
            None => Err(DeployError::Command {
                command: format!("git -C {repo} push -- {remote} {refspec}"),
                exit_status: 127,
                message: "no scripted response".to_string(),
            }),
        }
    }
}

/// A [`Config`] pointing at a fake host, for tests and doctests.
///
/// # Examples
///
/// ```
/// use mcp_dokku::config::Mode;
/// use mcp_dokku::testing::stub_config;
///
/// let config = stub_config(Mode::ReadWrite);
/// assert_eq!(config.dokku_host, "dokku.example.test");
/// assert!(config.require_write_mode().is_ok());
/// ```
pub fn stub_config(mode: Mode) -> Config {
    stub_config_lists(mode, "", "")
}

/// Like [`stub_config`], with app allow/deny lists set.
pub fn stub_config_lists(mode: Mode, allowlist: &str, denylist: &str) -> Config {
    Config {
        dokku_host: "dokku.example.test".to_string(),
        dokku_ssh_user: "dokku".to_string(),
        dokku_ssh_key_path: None,
        dokku_ssh_port: 22,
        dokku_command_prefix: String::new(),
        dokku_mcp_mode: mode,
        dokku_app_allowlist: split_csv(allowlist),
        dokku_app_denylist: split_csv(denylist),
        command_timeout_seconds: 30,
        dokku_git_user: "dokku".to_string(),
        dokku_deploy_timeout_seconds: 600,
        metrics_addr: None,
    }
}

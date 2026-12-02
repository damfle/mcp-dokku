//! Deploy tool: push a local git clone to a Dokku app.
//!
//! The push runs on the machine hosting this MCP server (where the app's
//! clone lives) and authenticates with the configured SSH key/user via
//! `GIT_SSH_COMMAND`, so the MCP client never handles the key itself.

use serde_json::{Value, json};

use crate::config::Config;
use crate::deploy::Deployer;
use crate::parsers::parse_config_export;
use crate::ssh::DokkuRunner;
use crate::tools::{ToolError, is_valid_app_name, is_valid_git_ref};

/// Maximum number of deploy output lines returned to the caller; the tail
/// of a long build log is what matters.
pub const MAX_DEPLOY_OUTPUT_LINES: usize = 200;

/// Deploy an app by pushing `git_ref` (default `HEAD`) from the local
/// clone at `repo` to the app's git remote (`git push`). Requires
/// read-write mode and `confirm = true`.
///
/// `repo` is a path on the machine running this server, e.g.
/// `/home/you/Projects/my-app`. The push goes to
/// `ssh://<dokku_git_user>@<host>:<port>/<app>` — the forced-command
/// `dokku` user receives it; a sudo management user cannot. On success
/// the result includes the deployed `git_rev` (the app's `GIT_REV`
/// config var, read back over the management connection) and the tail of
/// the build output.
///
/// # Errors
///
/// Write-mode guard, app-name or allowlist guard, empty `repo`, invalid
/// `git_ref`, missing `confirm`, or deploy/SSH errors.
///
/// # Examples
///
/// ```
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// use mcp_dokku::config::Mode;
/// use mcp_dokku::testing::{StubDeployer, StubRunner, stub_config};
/// use mcp_dokku::tools;
///
/// let runner = StubRunner::scripted(&[(
///     "config:export web",
///     Ok("export GIT_REV='abc123'\n"),
/// )]);
/// let deployer = StubDeployer::scripted(&[(
///     "/repo ssh://dokku@dokku.example.test:22/web HEAD",
///     Ok("-----> Deployed\n"),
/// )]);
/// let cfg = stub_config(Mode::ReadWrite);
/// // Missing confirm is rejected before any push:
/// let err = tools::deploy_app(&cfg, &runner, &deployer, "web", "/repo", "HEAD", false)
///     .await
///     .unwrap_err();
/// assert!(err.to_string().contains("confirm=true"));
/// let out = tools::deploy_app(&cfg, &runner, &deployer, "web", "/repo", "HEAD", true)
///     .await
///     .unwrap();
/// assert_eq!(out["status"], "deployed");
/// assert_eq!(out["git_rev"], "abc123");
/// assert_eq!(deployer.calls(), vec!["/repo ssh://dokku@dokku.example.test:22/web HEAD"]);
/// # }
/// ```
pub async fn deploy_app(
    config: &Config,
    runner: &dyn DokkuRunner,
    deployer: &dyn Deployer,
    app: &str,
    repo: &str,
    git_ref: &str,
    confirm: bool,
) -> Result<Value, ToolError> {
    config.require_write_mode()?;
    if !is_valid_app_name(app) {
        return Err(ToolError::InvalidAppName {
            name: app.to_string(),
        });
    }
    config.require_app_allowed(app)?;
    if repo.trim().is_empty() {
        return Err(ToolError::EmptyRepo);
    }
    if !is_valid_git_ref(git_ref) {
        return Err(ToolError::InvalidGitRef {
            git_ref: git_ref.to_string(),
        });
    }
    if !confirm {
        return Err(ToolError::ConfirmRequired {
            tool: "deploy_app",
            extra: format!("; repo={repo} ref={git_ref}"),
        });
    }
    let remote = config.git_remote(app);
    let output = deployer.push(repo, &remote, git_ref).await?;
    // Best-effort read-back of the deployed revision; the deploy itself
    // already succeeded, so a failure here must not fail the tool.
    let git_rev = runner
        .run(&["config:export", app])
        .await
        .ok()
        .and_then(|raw| parse_config_export(&raw).get("GIT_REV").cloned());
    Ok(json!({
        "app": app,
        "status": "deployed",
        "repo": repo,
        "ref": git_ref,
        "remote": remote,
        "git_rev": git_rev,
        "output": tail_lines(&output, MAX_DEPLOY_OUTPUT_LINES),
    }))
}

/// Keep the last `max` lines of `output`, trimmed.
///
/// # Examples
///
/// ```
/// use mcp_dokku::tools::tail_lines;
///
/// assert_eq!(tail_lines("a\nb\nc\n", 2), "b\nc");
/// assert_eq!(tail_lines("a\nb\n", 5), "a\nb");
/// ```
pub fn tail_lines(output: &str, max: usize) -> String {
    let trimmed = output.trim();
    let lines: Vec<&str> = trimmed.lines().collect();
    let start = lines.len().saturating_sub(max);
    lines[start..].join("\n")
}

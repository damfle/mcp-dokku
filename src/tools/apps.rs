//! App listing and creation tools.

use serde_json::{Value, json};

use crate::config::Config;
use crate::parsers::parse_apps_list;
use crate::ssh::DokkuRunner;
use crate::tools::{ToolError, is_valid_app_name};

/// List Dokku apps on the host, filtered by the allow/deny lists.
///
/// Runs `apps:list --format json`, falling back to `--quiet apps:list` on
/// older Dokku versions.
///
/// # Errors
///
/// Propagates SSH failures and output parse errors.
///
/// # Examples
///
/// ```
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// use mcp_dokku::config::Mode;
/// use mcp_dokku::testing::{StubRunner, stub_config};
/// use mcp_dokku::tools;
///
/// let runner = StubRunner::scripted(&[("apps:list --format json", Ok(r#"["api","web"]"#))]);
/// let apps = tools::list_apps(&stub_config(Mode::ReadOnly), &runner).await.unwrap();
/// assert_eq!(apps, serde_json::json!(["api", "web"]));
/// assert_eq!(runner.calls(), vec!["apps:list --format json"]);
/// # }
/// ```
pub async fn list_apps(config: &Config, runner: &dyn DokkuRunner) -> Result<Value, ToolError> {
    let raw = match runner.run(&["apps:list", "--format", "json"]).await {
        Ok(out) => out,
        Err(_) => runner.run(&["--quiet", "apps:list"]).await?,
    };
    let apps = parse_apps_list(&raw)?;
    Ok(Value::Array(
        apps.iter()
            .filter(|app| config.is_app_allowed(app))
            .cloned()
            .map(Value::String)
            .collect(),
    ))
}

/// Create a new Dokku app. Requires read-write mode.
///
/// # Errors
///
/// Write-mode guard, app-name validation, allowlist guard, or SSH errors.
///
/// # Examples
///
/// ```
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// use mcp_dokku::config::Mode;
/// use mcp_dokku::testing::{StubRunner, stub_config};
/// use mcp_dokku::tools;
///
/// let runner = StubRunner::scripted(&[("apps:create api", Ok("-----> Creating api...\n"))]);
/// let out = tools::create_app(&stub_config(Mode::ReadWrite), &runner, "api").await.unwrap();
/// assert_eq!(out["status"], "created");
/// // Read-only mode rejects it before any SSH call:
/// let err = tools::create_app(&stub_config(Mode::ReadOnly), &runner, "api").await.unwrap_err();
/// assert!(err.to_string().contains("read-write"));
/// # }
/// ```
pub async fn create_app(
    config: &Config,
    runner: &dyn DokkuRunner,
    name: &str,
) -> Result<Value, ToolError> {
    config.require_write_mode()?;
    if !is_valid_app_name(name) {
        return Err(ToolError::InvalidAppName {
            name: name.to_string(),
        });
    }
    config.require_app_allowed(name)?;
    let output = runner.run(&["apps:create", name]).await?;
    Ok(json!({ "app": name, "status": "created", "output": output.trim() }))
}

//! Process status, restart, and scale tools.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::config::Config;
use crate::parsers::parse_json_or_report;
use crate::ssh::DokkuRunner;
use crate::tools::ToolError;

/// Get the `ps:report` for an app (running state, scale, restart policy).
///
/// # Errors
///
/// Guard, SSH, or parse errors.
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
/// let runner =
///     StubRunner::scripted(&[("ps:report api --format json", Ok(r#"{"running":"true"}"#))]);
/// let report = tools::app_report(&stub_config(Mode::ReadOnly), &runner, "api").await.unwrap();
/// assert_eq!(report["running"], "true");
/// # }
/// ```
pub async fn app_report(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let raw = match runner.run(&["ps:report", app, "--format", "json"]).await {
        Ok(out) => out,
        Err(_) => runner.run(&["ps:report", app]).await?,
    };
    Ok(parse_json_or_report(&raw)?)
}

/// Restart all processes of an app (`ps:restart`). Requires read-write mode
/// and `confirm = true`.
///
/// # Errors
///
/// Write-mode guard, allowlist guard, missing `confirm`, or SSH errors.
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
/// let runner = StubRunner::scripted(&[("ps:restart web", Ok("Restarting web...\n"))]);
/// let cfg = stub_config(Mode::ReadWrite);
/// // Missing confirm is rejected:
/// let err = tools::restart_app(&cfg, &runner, "web", false).await.unwrap_err();
/// assert!(err.to_string().contains("confirm=true"));
/// // With confirm it runs:
/// let out = tools::restart_app(&cfg, &runner, "web", true).await.unwrap();
/// assert_eq!(out["status"], "restarted");
/// # }
/// ```
pub async fn restart_app(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    confirm: bool,
) -> Result<Value, ToolError> {
    config.require_write_mode()?;
    config.require_app_allowed(app)?;
    if !confirm {
        return Err(ToolError::ConfirmRequired {
            tool: "restart_app",
            extra: String::new(),
        });
    }
    let output = runner.run(&["ps:restart", app]).await?;
    Ok(json!({ "app": app, "status": "restarted", "output": output.trim() }))
}

/// Scale process types of an app (`ps:scale web=2 worker=1`). Requires
/// read-write mode and `confirm = true`.
///
/// # Errors
///
/// Write-mode guard, allowlist guard, missing `confirm`, empty or invalid
/// `scale`, or SSH errors.
///
/// # Examples
///
/// ```
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() {
/// use std::collections::BTreeMap;
/// use mcp_dokku::config::Mode;
/// use mcp_dokku::testing::{StubRunner, stub_config};
/// use mcp_dokku::tools;
///
/// let runner = StubRunner::scripted(&[("ps:scale web web=2", Ok("Scaling...\n"))]);
/// let cfg = stub_config(Mode::ReadWrite);
/// let scale: BTreeMap<String, u32> = [("web".to_string(), 2u32)].into_iter().collect();
/// let out = tools::scale_app(&cfg, &runner, "web", &scale, true).await.unwrap();
/// assert_eq!(out["scale"], "web=2");
/// assert_eq!(runner.calls(), vec!["ps:scale web web=2"]);
/// # }
/// ```
pub async fn scale_app(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    scale: &BTreeMap<String, u32>,
    confirm: bool,
) -> Result<Value, ToolError> {
    config.require_write_mode()?;
    config.require_app_allowed(app)?;
    if !confirm {
        return Err(ToolError::ConfirmRequired {
            tool: "scale_app",
            extra: String::new(),
        });
    }
    if scale.is_empty() {
        return Err(ToolError::EmptyScale);
    }
    let specs: Vec<String> = scale
        .iter()
        .map(|(proc, count)| {
            let spec = format!("{proc}={count}");
            if proc.is_empty() {
                return Err(ToolError::InvalidScale { spec });
            }
            Ok(spec)
        })
        .collect::<Result<Vec<_>, ToolError>>()?;
    let mut args: Vec<&str> = vec!["ps:scale", app];
    args.extend(specs.iter().map(String::as_str));
    let output = runner.run(&args).await?;
    Ok(json!({
        "app": app,
        "status": "scaled",
        "scale": specs.join(" "),
        "output": output.trim(),
    }))
}

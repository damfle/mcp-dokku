//! Read-only report tools for debugging an app: build history (`builds`),
//! proxy (`proxy:report`), network (`network:report`), and zero-downtime
//! checks (`checks:report`). All Dokku 0.38 commands; each prefers
//! `--format json` and falls back to the report text.

use serde_json::{Value, json};

use crate::config::Config;
use crate::parsers::{parse_builds_list, parse_json_or_report};
use crate::ssh::DokkuRunner;
use crate::tools::ToolError;

/// Run a `<command> <app>` report, preferring `--format json`, and add the
/// app name to the parsed result.
async fn report_tool(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    command: &str,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let raw = match runner.run(&[command, app, "--format", "json"]).await {
        Ok(out) => out,
        Err(_) => runner.run(&[command, app]).await?,
    };
    let mut value = parse_json_or_report(&raw)?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("app".to_string(), json!(app));
    }
    Ok(value)
}

/// List the build history of an app (`builds:list`): one entry per build
/// with id, status, exit code, duration, source, and log path — the first
/// place to look when a deploy failed.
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
/// let runner = StubRunner::scripted(&[(
///     "builds:list web --format json",
///     Ok(r#"[{"id":"abc","status":"failed","exit_code":1}]"#),
/// )]);
/// let builds = tools::app_builds(&stub_config(Mode::ReadOnly), &runner, "web").await.unwrap();
/// assert_eq!(builds[0]["status"], "failed");
/// # }
/// ```
pub async fn app_builds(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let raw = match runner.run(&["builds:list", app, "--format", "json"]).await {
        Ok(out) => out,
        Err(_) => runner.run(&["builds:list", app]).await?,
    };
    Ok(parse_builds_list(&raw)?)
}

/// Get the `proxy:report` of an app (read-only): proxy type (nginx), the
/// ports it listens on, and whether it is enabled — the reachability
/// counterpart of `app_ports`.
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
/// let runner = StubRunner::scripted(&[(
///     "proxy:report web --format json",
///     Ok(r#"{"computed-type":"nginx","computed-proxy-port":"80"}"#),
/// )]);
/// let report = tools::app_proxy(&stub_config(Mode::ReadOnly), &runner, "web").await.unwrap();
/// assert_eq!(report["computed-proxy-port"], "80");
/// assert_eq!(report["app"], "web");
/// # }
/// ```
pub async fn app_proxy(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    report_tool(config, runner, app, "proxy:report").await
}

/// Get the `network:report` of an app (read-only): web listeners (the
/// container IPs/ports Dokku detected, e.g. `172.17.0.2:5000`) and network
/// settings.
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
/// let runner = StubRunner::scripted(&[(
///     "network:report web --format json",
///     Ok(r#"{"web-listeners":"172.17.0.2:5000"}"#),
/// )]);
/// let report = tools::app_network(&stub_config(Mode::ReadOnly), &runner, "web").await.unwrap();
/// assert_eq!(report["web-listeners"], "172.17.0.2:5000");
/// # }
/// ```
pub async fn app_network(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    report_tool(config, runner, app, "network:report").await
}

/// Get the `checks:report` of an app (read-only): zero-downtime deploy
/// settings (wait-to-retire, disabled/skipped checks).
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
/// let runner = StubRunner::scripted(&[(
///     "checks:report web --format json",
///     Ok(r#"{"computed-wait-to-retire":"60"}"#),
/// )]);
/// let report = tools::app_checks(&stub_config(Mode::ReadOnly), &runner, "web").await.unwrap();
/// assert_eq!(report["computed-wait-to-retire"], "60");
/// # }
/// ```
pub async fn app_checks(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    report_tool(config, runner, app, "checks:report").await
}

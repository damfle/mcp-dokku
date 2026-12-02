//! Port mapping tools: inspect (`ports:report`) and set (`ports:set` +
//! `proxy:build-config`) the host-to-container port mappings of an app.
//!
//! On Dokku >= 0.36 port mappings live in the `ports` plugin; the old
//! `proxy:ports:*` commands no longer exist. When Dokku auto-detects the
//! container port (e.g. `http:5000:5000`), the vhost listens on that host
//! port instead of 80 — fix it with `set_ports(app, ["http:80:5000"])`.

use serde_json::{Value, json};

use crate::config::Config;
use crate::parsers::parse_json_or_report;
use crate::ssh::DokkuRunner;
use crate::tools::{ToolError, is_valid_app_name, is_valid_port_mapping};

/// Get the `ports:report` of an app (read-only): the configured port map
/// (`map`, e.g. `http:80:5000`) and the auto-detected one (`map-detected`,
/// e.g. `http:5000:5000`), each also as a JSON array of
/// `{scheme, host_port, container_port}`.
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
///     "ports:report web --format json",
///     Ok(r#"{"map":"http:80:5000","map-detected":"http:5000:5000"}"#),
/// )]);
/// let report = tools::app_ports(&stub_config(Mode::ReadOnly), &runner, "web").await.unwrap();
/// assert_eq!(report["map"], "http:80:5000");
/// assert_eq!(report["app"], "web");
/// # }
/// ```
pub async fn app_ports(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let raw = match runner.run(&["ports:report", app, "--format", "json"]).await {
        Ok(out) => out,
        Err(_) => runner.run(&["ports:report", app]).await?,
    };
    let mut value = parse_json_or_report(&raw)?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("app".to_string(), json!(app));
    }
    Ok(value)
}

/// Replace the port mappings of an app (`ports:set`) and rebuild the proxy
/// config so the change takes effect (`proxy:build-config`). Requires
/// read-write mode and `confirm = true`.
///
/// Use `http:80:<container-port>` to expose the app on the standard web
/// port when Dokku auto-detected something else, e.g.
/// `set_ports("web", ["http:80:5000"], confirm=true)`.
///
/// # Errors
///
/// Write-mode guard, app-name or allowlist guard, empty or invalid
/// `mappings`, missing `confirm`, or SSH errors.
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
/// let runner = StubRunner::scripted(&[
///     ("ports:set web http:80:5000", Ok("-----> Setting ports\n")),
///     ("proxy:build-config web", Ok("-----> Building proxy config\n")),
/// ]);
/// let cfg = stub_config(Mode::ReadWrite);
/// let mappings = vec!["http:80:5000".to_string()];
/// // Missing confirm is rejected:
/// let err = tools::set_ports(&cfg, &runner, "web", &mappings, false).await.unwrap_err();
/// assert!(err.to_string().contains("confirm=true"));
/// let out = tools::set_ports(&cfg, &runner, "web", &mappings, true).await.unwrap();
/// assert_eq!(out["status"], "updated");
/// assert_eq!(runner.calls(), vec!["ports:set web http:80:5000", "proxy:build-config web"]);
/// # }
/// ```
pub async fn set_ports(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    mappings: &[String],
    confirm: bool,
) -> Result<Value, ToolError> {
    config.require_write_mode()?;
    if !is_valid_app_name(app) {
        return Err(ToolError::InvalidAppName {
            name: app.to_string(),
        });
    }
    config.require_app_allowed(app)?;
    if mappings.is_empty() {
        return Err(ToolError::EmptyPortMappings);
    }
    if !confirm {
        return Err(ToolError::ConfirmRequired {
            tool: "set_ports",
            extra: format!("; mappings to set: {mappings:?}"),
        });
    }
    for mapping in mappings {
        if !is_valid_port_mapping(mapping) {
            return Err(ToolError::InvalidPortMapping {
                spec: mapping.clone(),
            });
        }
    }
    let mut args: Vec<&str> = vec!["ports:set", app];
    args.extend(mappings.iter().map(String::as_str));
    let set_output = runner.run(&args).await?;
    let proxy_output = runner.run(&["proxy:build-config", app]).await?;
    Ok(json!({
        "app": app,
        "status": "updated",
        "ports": mappings,
        "output": format!("{}\n{}", set_output.trim(), proxy_output.trim()).trim(),
    }))
}

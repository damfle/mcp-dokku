//! Domain and URL tools.

use serde_json::{Value, json};

use crate::config::Config;
use crate::parsers::{derive_app_urls, parse_json_or_report};
use crate::ssh::DokkuRunner;
use crate::tools::ToolError;

/// Get the `domains:report` (VHOSTs) of an app.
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
///     "domains:report web --format json",
///     Ok(r#"{"app-vhosts":"web.dokku.example.com"}"#),
/// )]);
/// let report = tools::app_domains(&stub_config(Mode::ReadOnly), &runner, "web").await.unwrap();
/// assert_eq!(report["app-vhosts"], "web.dokku.example.com");
/// # }
/// ```
pub async fn app_domains(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let raw = match runner
        .run(&["domains:report", app, "--format", "json"])
        .await
    {
        Ok(out) => out,
        Err(_) => runner.run(&["domains:report", app]).await?,
    };
    Ok(parse_json_or_report(&raw)?)
}

/// Derive the public URLs of an app from its domains report.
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
///     "domains:report web --format json",
///     Ok(r#"{"app-vhosts":"web.dokku.example.com"}"#),
/// )]);
/// let out = tools::app_url(&stub_config(Mode::ReadOnly), &runner, "web", "https").await.unwrap();
/// assert_eq!(out["primary"], "https://web.dokku.example.com");
/// # }
/// ```
pub async fn app_url(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    scheme: &str,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let report = app_domains(config, runner, app).await?;
    let urls = derive_app_urls(&report, scheme);
    Ok(json!({ "app": app, "urls": urls, "primary": urls.first() }))
}

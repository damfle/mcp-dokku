//! Log tools.

use serde_json::Value;

use crate::config::Config;
use crate::parsers::parse_logs;
use crate::ssh::DokkuRunner;
use crate::tools::{MAX_LOG_LINES, ToolError};

/// Fetch the most recent log lines of an app. `lines` is clamped to
/// `1..=MAX_LOG_LINES`.
///
/// # Errors
///
/// Guard or SSH errors.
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
/// let runner = StubRunner::scripted(&[("logs web -n 500", Ok("line\n"))]);
/// let cfg = stub_config(Mode::ReadOnly);
/// // lines is clamped to the hard max of 500:
/// let out = tools::app_logs(&cfg, &runner, "web", 100_000).await.unwrap();
/// assert_eq!(out, serde_json::json!("line\n"));
/// assert_eq!(runner.calls(), vec!["logs web -n 500"]);
/// # }
/// ```
pub async fn app_logs(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    lines: u32,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let n = lines.clamp(1, MAX_LOG_LINES);
    let n_str = n.to_string();
    let raw = runner.run(&["logs", app, "-n", &n_str]).await?;
    Ok(Value::String(parse_logs(&raw)))
}

//! Config var read/write tools with secret masking.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::config::Config;
use crate::parsers::{mask_secrets, parse_config_export, parse_config_show};
use crate::ssh::DokkuRunner;
use crate::tools::{ToolError, is_valid_config_key};

/// Get the environment config vars of an app. Secret-looking keys are masked
/// as `***` unless `reveal_secrets` is true.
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
///     "config:export web",
///     Ok("export API_TOKEN='abc'\nexport FOO='bar'\n"),
/// )]);
/// let cfg = stub_config(Mode::ReadOnly);
/// let masked = tools::app_config(&cfg, &runner, "web", false).await.unwrap();
/// assert_eq!(masked, serde_json::json!({"API_TOKEN": "***", "FOO": "bar"}));
/// let revealed = tools::app_config(&cfg, &runner, "web", true).await.unwrap();
/// assert_eq!(revealed["API_TOKEN"], "abc");
/// # }
/// ```
pub async fn app_config(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    reveal_secrets: bool,
) -> Result<Value, ToolError> {
    config.require_app_allowed(app)?;
    let raw = match runner.run(&["config:export", app]).await {
        Ok(out) => out,
        Err(_) => runner.run(&["config:show", app]).await?,
    };
    let mut parsed = parse_config_export(&raw);
    if parsed.is_empty() && !raw.trim().is_empty() {
        parsed = parse_config_show(&raw);
    }
    let masked = mask_secrets(&parsed, reveal_secrets);
    Ok(Value::Object(
        masked
            .into_iter()
            .map(|(k, v)| (k, Value::String(v)))
            .collect(),
    ))
}

/// Set one or more config vars on an app (`config:set`). Requires read-write
/// mode and `confirm = true`. Values are never echoed back — only the keys.
///
/// # Errors
///
/// Write-mode guard, allowlist guard, empty `pairs`, missing `confirm`,
/// invalid config keys, or SSH errors.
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
/// let runner = StubRunner::scripted(&[("config:set web FOO=bar", Ok("-----> Setting config vars\n"))]);
/// let cfg = stub_config(Mode::ReadWrite);
/// let pairs: BTreeMap<String, String> = [("FOO".to_string(), "bar".to_string())].into_iter().collect();
/// let out = tools::set_config(&cfg, &runner, "web", &pairs, true, false).await.unwrap();
/// assert_eq!(out["keys_set"], serde_json::json!(["FOO"]));
/// assert!(!out.to_string().contains("\"bar\""), "values must not be echoed");
/// # }
/// ```
pub async fn set_config(
    config: &Config,
    runner: &dyn DokkuRunner,
    app: &str,
    pairs: &BTreeMap<String, String>,
    confirm: bool,
    no_restart: bool,
) -> Result<Value, ToolError> {
    config.require_write_mode()?;
    config.require_app_allowed(app)?;
    if pairs.is_empty() {
        return Err(ToolError::EmptyPairs);
    }
    if !confirm {
        let keys: Vec<&str> = pairs.keys().map(String::as_str).collect();
        return Err(ToolError::ConfirmRequired {
            tool: "set_config",
            extra: format!("; keys to set: {keys:?}"),
        });
    }
    for key in pairs.keys() {
        if !is_valid_config_key(key) {
            return Err(ToolError::InvalidConfigKey { key: key.clone() });
        }
    }
    let assignments: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut args: Vec<&str> = vec!["config:set"];
    if no_restart {
        args.push("--no-restart");
    }
    args.push(app);
    args.extend(assignments.iter().map(String::as_str));
    let output = runner.run(&args).await?;
    let keys_set: Vec<&str> = pairs.keys().map(String::as_str).collect();
    Ok(json!({
        "app": app,
        "status": "updated",
        "keys_set": keys_set,
        "restarted": !no_restart,
        "output": output.trim(),
    }))
}

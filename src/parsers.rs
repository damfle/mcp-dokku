//! Parsers that turn Dokku CLI output into structured data.
//!
//! Each parser prefers the `--format json` shape when the output is JSON and
//! falls back to Dokku's human-readable report text, so the server works
//! across Dokku versions.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};
use thiserror::Error;

/// Error returned when Dokku CLI output cannot be parsed.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct ParseError(pub String);

impl ParseError {
    fn new(message: impl Into<String>) -> Self {
        ParseError(message.into())
    }
}

mod shell;

pub use shell::{split_shell_assignments, unquote};

/// Pattern matching config keys whose values are treated as secrets.
const SECRET_KEY_PATTERN: &str = r"(?i)(PASSWORD|SECRET|TOKEN|API[_-]?KEY|PRIVATE[_-]?KEY|ACCESS[_-]?KEY|AUTH|CREDENTIAL|DATABASE_URL|REDIS_URL|MONGO_URL|CONN(?:ECTION)?[_-]?STRING|AWS_SECRET|JWT|BEARER)";

/// Pattern matching one `export KEY=value` (or `KEY=value`) assignment.
const EXPORT_LINE_PATTERN: &str = r"^(?:export\s+)?(?P<key>[A-Za-z_][A-Za-z0-9_]*)=(?P<value>.*)$";

fn secret_key_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(SECRET_KEY_PATTERN).ok())
        .as_ref()
}

fn export_line_re() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(EXPORT_LINE_PATTERN).ok())
        .as_ref()
}

/// Returns true when `key` looks like a secret (PASSWORD, TOKEN,
/// DATABASE_URL, ...) and its value should be masked.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::is_secret_key;
///
/// assert!(is_secret_key("API_TOKEN"));
/// assert!(is_secret_key("DATABASE_URL"));
/// assert!(!is_secret_key("PORT"));
/// ```
pub fn is_secret_key(key: &str) -> bool {
    secret_key_re().is_some_and(|re| re.is_match(key))
}

/// Mask values of secret-looking keys with `***`, unless `reveal_secrets`.
///
/// # Examples
///
/// ```
/// use std::collections::BTreeMap;
/// use mcp_dokku::parsers::mask_secrets;
///
/// let config: BTreeMap<String, String> =
///     [("API_TOKEN", "abc"), ("PORT", "8080")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
/// let masked = mask_secrets(&config, false);
/// assert_eq!(masked["API_TOKEN"], "***");
/// assert_eq!(masked["PORT"], "8080");
/// assert_eq!(mask_secrets(&config, true)["API_TOKEN"], "abc");
/// ```
pub fn mask_secrets(
    config: &BTreeMap<String, String>,
    reveal_secrets: bool,
) -> BTreeMap<String, String> {
    if reveal_secrets {
        return config.clone();
    }
    config
        .iter()
        .map(|(key, value)| {
            let value = if is_secret_key(key) {
                "***".to_string()
            } else {
                value.clone()
            };
            (key.clone(), value)
        })
        .collect()
}

/// Parse `apps:list` output: a JSON array (`--format json`) or the
/// quiet/plain text listing.
///
/// Header lines (`=====> My Apps`) and warning lines (` !     ...`) are
/// skipped in text mode.
///
/// # Errors
///
/// Returns an error when the output starts like JSON but is not a JSON
/// array.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_apps_list;
///
/// assert_eq!(parse_apps_list(r#"["api","web"]"#).unwrap(), vec!["api", "web"]);
/// assert_eq!(parse_apps_list("").unwrap(), Vec::<String>::new());
/// let text = "=====> My Apps\napi\nweb\n";
/// assert_eq!(parse_apps_list(text).unwrap(), vec!["api", "web"]);
/// let empty = "=====> My Apps\n !     You haven't deployed any applications yet\n";
/// assert_eq!(parse_apps_list(empty).unwrap(), Vec::<String>::new());
/// ```
pub fn parse_apps_list(raw: &str) -> Result<Vec<String>, ParseError> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.starts_with('[') || text.starts_with('{') {
        let data: Value = serde_json::from_str(text)
            .map_err(|e| ParseError::new(format!("apps:list output was not valid JSON: {e}")))?;
        return match data {
            Value::Array(items) => Ok(items
                .into_iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| item.to_string())
                })
                .collect()),
            other => Err(ParseError::new(format!(
                "apps:list JSON was not a list: {other}"
            ))),
        };
    }
    let mut apps = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with("=====")
            || line.starts_with('!')
            || line.eq_ignore_ascii_case("my apps")
        {
            continue;
        }
        apps.push(line.to_string());
    }
    Ok(apps)
}

/// Parse a `ps:report` / `domains:report` style output into a JSON object:
/// the parsed JSON when the output is JSON, otherwise a report-text map with
/// both the original (`Domains app vhosts`) and slugified (`domains-app-vhosts`)
/// keys.
///
/// # Errors
///
/// Returns an error when the output starts like JSON but cannot be parsed.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_json_or_report;
///
/// let json = parse_json_or_report(r#"{"running":"false","processes":"0"}"#).unwrap();
/// assert_eq!(json["running"], "false");
/// let text = parse_json_or_report("=====> web ps information\n       Running:  true\n").unwrap();
/// assert_eq!(text["Running"], "true");
/// assert_eq!(text["running"], "true");
/// ```
pub fn parse_json_or_report(raw: &str) -> Result<Value, ParseError> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    if text.starts_with('{') || text.starts_with('[') {
        let data: Value = serde_json::from_str(text)
            .map_err(|e| ParseError::new(format!("report output was not valid JSON: {e}")))?;
        return Ok(match data {
            Value::Array(mut items) => items.drain(..).next().unwrap_or(Value::Object(Map::new())),
            other => other,
        });
    }
    Ok(Value::Object(parse_report_text(text)))
}

/// Parse Dokku report blocks (`Key: value` lines, `=====` headers) into a
/// JSON object with both original and slugified keys.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_report_text;
///
/// let map = parse_report_text("=====> web domains information\n       Domains app vhosts:  web.example.com\n");
/// assert_eq!(map["Domains app vhosts"], "web.example.com");
/// assert_eq!(map["domains-app-vhosts"], "web.example.com");
/// ```
pub fn parse_report_text(text: &str) -> Map<String, Value> {
    let mut result = Map::new();
    for line in text.lines() {
        let stripped = line.trim();
        if stripped.is_empty() || stripped.starts_with("=====") || !stripped.contains(':') {
            continue;
        }
        if let Some((key, value)) = stripped.split_once(':') {
            let key = key.trim();
            let value = value.trim();
            if key.is_empty() {
                continue;
            }
            result.insert(key.to_string(), Value::String(value.to_string()));
            let slug = slugify(key);
            if !slug.is_empty() {
                result.insert(slug, Value::String(value.to_string()));
            }
        }
    }
    result
}

/// Turn a report key into a slug: lowercase, non-alphanumeric runs become
/// `-`, leading/trailing dashes trimmed.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::slugify;
///
/// assert_eq!(slugify("Domains app vhosts"), "domains-app-vhosts");
/// assert_eq!(slugify("Ps computed restart policy"), "ps-computed-restart-policy");
/// ```
pub fn slugify(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut pending_dash = false;
    for c in key.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(c);
        } else {
            pending_dash = true;
        }
    }
    out
}

/// Parse `config:export` output (`export KEY='value'` lines, possibly several
/// assignments per line) into a map.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_config_export;
///
/// let raw = "export API_TOKEN='s3cr3t'\nexport FOO=\"bar\"\nA='1' B='two words'\n";
/// let config = parse_config_export(raw);
/// assert_eq!(config["API_TOKEN"], "s3cr3t");
/// assert_eq!(config["FOO"], "bar");
/// assert_eq!(config["A"], "1");
/// assert_eq!(config["B"], "two words");
/// ```
pub fn parse_config_export(raw: &str) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for part in split_shell_assignments(line) {
            let part = part.trim();
            let Some(re) = export_line_re() else { continue };
            let Some(caps) = re.captures(part) else {
                continue;
            };
            let (Some(key), Some(value)) = (caps.name("key"), caps.name("value")) else {
                continue;
            };
            result.insert(key.as_str().to_string(), unquote(value.as_str().trim()));
        }
    }
    result
}

/// Parse `config:show` output (`KEY: value` lines under a `=====` header).
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_config_show;
///
/// let raw = "=====> web env vars\nAPI_TOKEN:     s3cr3t\nFOO:           bar\n";
/// let config = parse_config_show(raw);
/// assert_eq!(config["API_TOKEN"], "s3cr3t");
/// assert_eq!(config["FOO"], "bar");
/// ```
pub fn parse_config_show(raw: &str) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for line in raw.lines() {
        let stripped = line.trim();
        if stripped.is_empty()
            || stripped.starts_with("=====")
            || stripped.starts_with('!')
            || !stripped.contains(':')
        {
            continue;
        }
        if let Some((key, value)) = stripped.split_once(':') {
            let key = key.trim();
            if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_') {
                result.insert(key.to_string(), value.trim().to_string());
            }
        }
    }
    result
}

/// Parse `builds:list` output: a JSON array of build objects
/// (`--format json`) or the plain text table (header line skipped, one
/// string per remaining line).
///
/// # Errors
///
/// Returns an error when the output starts like JSON but is not a JSON
/// array.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_builds_list;
///
/// let json = parse_builds_list(r#"[{"id":"abc","status":"succeeded","exit_code":0}]"#).unwrap();
/// assert_eq!(json[0]["status"], "succeeded");
/// let text = parse_builds_list("Build ID  Kind  Status\nabc  build  succeeded\n").unwrap();
/// assert_eq!(text, serde_json::json!(["abc  build  succeeded"]));
/// assert_eq!(parse_builds_list("").unwrap(), serde_json::json!([]));
/// ```
pub fn parse_builds_list(raw: &str) -> Result<Value, ParseError> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    if text.starts_with('[') || text.starts_with('{') {
        let data: Value = serde_json::from_str(text)
            .map_err(|e| ParseError::new(format!("builds:list output was not valid JSON: {e}")))?;
        return match data {
            Value::Array(items) => Ok(Value::Array(items)),
            other => Err(ParseError::new(format!(
                "builds:list JSON was not a list: {other}"
            ))),
        };
    }
    Ok(Value::Array(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("Build ID"))
            .map(|line| Value::String(line.to_string()))
            .collect(),
    ))
}

/// Normalize log output: strip trailing whitespace, keep a single trailing
/// newline when the input had one.
///
/// # Examples
///
/// ```
/// use mcp_dokku::parsers::parse_logs;
///
/// assert_eq!(parse_logs("line1\nline2\n\n"), "line1\nline2\n");
/// assert_eq!(parse_logs("line1\nline2"), "line1\nline2");
/// ```
pub fn parse_logs(raw: &str) -> String {
    let trimmed = raw.trim_end();
    if raw.ends_with('\n') {
        format!("{trimmed}\n")
    } else {
        trimmed.to_string()
    }
}

/// Derive public URLs for an app from a `domains:report` map (JSON or
/// parsed text), prefixing bare hosts with `scheme`.
///
/// # Examples
///
/// ```
/// use serde_json::json;
/// use mcp_dokku::parsers::derive_app_urls;
///
/// let report = json!({"app-vhosts": "web.dokku.example.com", "global-vhosts": "dokku.example.com"});
/// assert_eq!(derive_app_urls(&report, "https"), vec!["https://web.dokku.example.com"]);
/// let text_report = json!({"domains-app-vhosts": "a.example.com b.example.com"});
/// assert_eq!(
///     derive_app_urls(&text_report, "http"),
///     vec!["http://a.example.com", "http://b.example.com"]
/// );
/// ```
pub fn derive_app_urls(report: &Value, scheme: &str) -> Vec<String> {
    extract_vhosts(report)
        .iter()
        .filter_map(|host| {
            let host = host.trim().trim_end_matches('/');
            if host.is_empty() {
                None
            } else if host.starts_with("http://") || host.starts_with("https://") {
                Some(host.to_string())
            } else {
                Some(format!("{scheme}://{host}"))
            }
        })
        .collect()
}

/// Extract the app vhost list from a domains report, trying the common key
/// shapes before falling back to any non-global key containing "vhost".
fn extract_vhosts(report: &Value) -> Vec<String> {
    let Some(obj) = report.as_object() else {
        return Vec::new();
    };
    for key in [
        "domains-app-vhosts",
        "app-vhosts",
        "Domains app vhosts",
        "domains_app_vhosts",
    ] {
        if let Some(value) = obj.get(key)
            && let Some(vhosts) = split_vhost_value(value)
        {
            return vhosts;
        }
    }
    for (key, value) in obj {
        let lowered = key.to_lowercase();
        if lowered.contains("vhost")
            && !lowered.contains("global")
            && let Some(vhosts) = split_vhost_value(value)
        {
            return vhosts;
        }
    }
    Vec::new()
}

/// Split a vhost value (string or array) into hosts, rejecting placeholder
/// values like `none`, `null`, `-`, `true`, `false`.
fn split_vhost_value(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::Array(items) => {
            let hosts: Vec<String> = items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .filter(|host| !host.trim().is_empty())
                .collect();
            if hosts.is_empty() { None } else { Some(hosts) }
        }
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty()
                || matches!(
                    trimmed.to_lowercase().as_str(),
                    "none" | "null" | "-" | "true" | "false"
                )
            {
                None
            } else {
                Some(
                    trimmed
                        .split(|c: char| c.is_whitespace() || c == ',')
                        .filter(|part| !part.is_empty())
                        .map(str::to_string)
                        .collect(),
                )
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;

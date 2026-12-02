//! End-to-end MCP protocol tests: a real rmcp client talks to the server
//! over an in-memory duplex stream, with the SSH/deploy layers faked.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{call_tool, payload, spawn_pair, text_of};
use mcp_dokku::config::Mode;
use mcp_dokku::testing::{StubRunner, stub_config, stub_config_lists};
use serde_json::{Value, json};

#[tokio::test]
async fn lists_all_seventeen_tools() {
    let runner = Arc::new(StubRunner::new());
    let (client, _runner, handle) = spawn_pair(stub_config(Mode::ReadOnly), runner).await;

    let tools = client.list_tools(None).await.expect("list_tools");
    let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "app_builds",
            "app_checks",
            "app_config",
            "app_domains",
            "app_logs",
            "app_network",
            "app_ports",
            "app_proxy",
            "app_report",
            "app_url",
            "create_app",
            "deploy_app",
            "list_apps",
            "restart_app",
            "scale_app",
            "set_config",
            "set_ports"
        ]
    );
    // Every tool carries a description and an input schema.
    for tool in &tools.tools {
        assert!(
            tool.description.as_ref().is_some_and(|d| !d.is_empty()),
            "{}",
            tool.name
        );
        assert!(!tool.input_schema.is_empty(), "{}", tool.name);
    }

    handle.abort();
}

#[tokio::test]
async fn read_only_tools_return_structured_results() {
    let runner = Arc::new(StubRunner::scripted(&[
        ("apps:list --format json", Ok(r#"["api","db","web"]"#)),
        (
            "ps:report api --format json",
            Ok(r#"{"running":"true","processes":"2"}"#),
        ),
        (
            "config:export web",
            Ok("export API_TOKEN='abc'\nexport FOO='bar'\n"),
        ),
        (
            "logs web -n 50",
            Ok("2026-01-01T00:00:00Z app web.1 log line\n"),
        ),
        (
            "domains:report web --format json",
            Ok(r#"{"app-vhosts":"web.dokku.example.com","global-vhosts":"dokku.example.com"}"#),
        ),
    ]));
    // denylist removes "db" from the listing.
    let (client, runner, handle) =
        spawn_pair(stub_config_lists(Mode::ReadOnly, "", "db"), runner).await;

    let result = call_tool(&client, "list_apps", json!({})).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(payload(&result), json!(["api", "web"]));

    let result = call_tool(&client, "app_report", json!({"app": "api"})).await;
    assert_eq!(
        payload(&result),
        json!({"running": "true", "processes": "2"})
    );

    // Secrets masked by default...
    let result = call_tool(&client, "app_config", json!({"app": "web"})).await;
    assert_eq!(payload(&result), json!({"API_TOKEN": "***", "FOO": "bar"}));
    // ...revealed on explicit request.
    let result = call_tool(
        &client,
        "app_config",
        json!({"app": "web", "reveal_secrets": true}),
    )
    .await;
    assert_eq!(payload(&result), json!({"API_TOKEN": "abc", "FOO": "bar"}));

    let result = call_tool(&client, "app_logs", json!({"app": "web"})).await;
    assert_eq!(
        payload(&result),
        Value::String("2026-01-01T00:00:00Z app web.1 log line\n".to_string())
    );

    let result = call_tool(&client, "app_url", json!({"app": "web"})).await;
    assert_eq!(
        payload(&result),
        json!({
            "app": "web",
            "urls": ["https://web.dokku.example.com"],
            "primary": "https://web.dokku.example.com"
        })
    );

    // Denied app is rejected before any SSH call.
    let before = runner.calls().len();
    let result = call_tool(&client, "app_report", json!({"app": "db"})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("blocked"));
    assert_eq!(runner.calls().len(), before);

    handle.abort();
}

#[tokio::test]
async fn logs_lines_are_clamped_to_500() {
    let runner = Arc::new(StubRunner::scripted(&[("logs web -n 500", Ok("x\n"))]));
    let (client, runner, handle) = spawn_pair(stub_config(Mode::ReadOnly), runner.clone()).await;
    let result = call_tool(&client, "app_logs", json!({"app": "web", "lines": 100000})).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(runner.calls(), vec!["logs web -n 500"]);
    handle.abort();
}

#[tokio::test]
async fn mutating_tools_are_blocked_in_read_only_mode() {
    let runner = Arc::new(StubRunner::new());
    let (client, runner, handle) = spawn_pair(stub_config(Mode::ReadOnly), runner.clone()).await;

    for (tool, args) in [
        ("create_app", json!({"name": "api"})),
        (
            "set_config",
            json!({"app": "api", "pairs": {"FOO": "bar"}, "confirm": true}),
        ),
        ("restart_app", json!({"app": "api", "confirm": true})),
        (
            "scale_app",
            json!({"app": "api", "scale": {"web": 2}, "confirm": true}),
        ),
        (
            "set_ports",
            json!({"app": "api", "mappings": ["http:80:5000"], "confirm": true}),
        ),
        (
            "deploy_app",
            json!({"app": "api", "repo": "/repo", "confirm": true}),
        ),
    ] {
        let result = call_tool(&client, tool, args).await;
        assert_eq!(
            result.is_error,
            Some(true),
            "{tool} should fail in read-only mode"
        );
        assert!(
            text_of(&result).contains("read-write"),
            "{tool}: {}",
            text_of(&result)
        );
    }
    assert!(runner.calls().is_empty(), "no SSH call should have run");
    handle.abort();
}

#[tokio::test]
async fn mutating_tools_require_explicit_confirm() {
    let runner = Arc::new(StubRunner::scripted(&[
        ("apps:create api", Ok("-----> Creating api...\n")),
        (
            "config:set --no-restart web FOO=bar",
            Ok("-----> Setting config vars\n"),
        ),
        ("ps:restart web", Ok("Restarting web...\n")),
        ("ps:scale web web=2 worker=1", Ok("Scaling...\n")),
    ]));
    let (client, runner, handle) = spawn_pair(stub_config(Mode::ReadWrite), runner.clone()).await;

    // Without confirm: tool error, nothing runs.
    let result = call_tool(&client, "restart_app", json!({"app": "web"})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("confirm=true"));
    let result = call_tool(
        &client,
        "scale_app",
        json!({"app": "web", "scale": {"web": 2, "worker": 1}}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    let result = call_tool(
        &client,
        "set_config",
        json!({"app": "web", "pairs": {"FOO": "bar"}}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(runner.calls().is_empty());

    // With confirm: they run and produce structured results.
    let result = call_tool(&client, "create_app", json!({"name": "api"})).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        payload(&result),
        json!({"app": "api", "status": "created", "output": "-----> Creating api..."})
    );

    let result = call_tool(
        &client,
        "set_config",
        json!({"app": "web", "pairs": {"FOO": "bar"}, "confirm": true, "no_restart": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["keys_set"], json!(["FOO"]));
    assert_eq!(structured["restarted"], json!(false));
    assert!(
        !structured.to_string().contains("\"bar\""),
        "values must not be echoed"
    );

    let result = call_tool(
        &client,
        "restart_app",
        json!({"app": "web", "confirm": true}),
    )
    .await;
    assert_eq!(
        payload(&result),
        json!({"app": "web", "status": "restarted", "output": "Restarting web..."})
    );

    let result = call_tool(
        &client,
        "scale_app",
        json!({"app": "web", "scale": {"web": 2, "worker": 1}, "confirm": true}),
    )
    .await;
    assert_eq!(
        payload(&result),
        json!({"app": "web", "status": "scaled", "scale": "web=2 worker=1", "output": "Scaling..."})
    );

    assert_eq!(
        runner.calls(),
        vec![
            "apps:create api",
            "config:set --no-restart web FOO=bar",
            "ps:restart web",
            "ps:scale web web=2 worker=1"
        ]
    );
    handle.abort();
}

#[tokio::test]
async fn create_app_validates_name() {
    let runner = Arc::new(StubRunner::new());
    let (client, runner, handle) = spawn_pair(stub_config(Mode::ReadWrite), runner.clone()).await;
    let result = call_tool(&client, "create_app", json!({"name": "Bad_Name"})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("invalid app name"));
    assert!(runner.calls().is_empty());
    handle.abort();
}

#[tokio::test]
async fn ssh_failure_is_a_visible_tool_error() {
    let runner = Arc::new(StubRunner::scripted(&[
        ("apps:list --format json", Err("connection refused")),
        ("--quiet apps:list", Err("connection refused")),
    ]));
    let (client, _runner, handle) = spawn_pair(stub_config(Mode::ReadOnly), runner).await;
    let result = call_tool(&client, "list_apps", json!({})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("connection refused"));
    handle.abort();
}

#[tokio::test]
async fn allowlist_limits_listing_and_access() {
    let runner = Arc::new(StubRunner::scripted(&[
        ("apps:list --format json", Ok(r#"["api","internal"]"#)),
        ("ps:report api --format json", Ok(r#"{"running":"true"}"#)),
    ]));
    let (client, _runner, handle) =
        spawn_pair(stub_config_lists(Mode::ReadOnly, "api", ""), runner).await;

    let result = call_tool(&client, "list_apps", json!({})).await;
    assert_eq!(payload(&result), json!(["api"]));

    let result = call_tool(&client, "app_report", json!({"app": "internal"})).await;
    assert_eq!(result.is_error, Some(true));

    let result = call_tool(&client, "app_report", json!({"app": "api"})).await;
    assert_eq!(result.is_error, Some(false));
    handle.abort();
}

#[tokio::test]
async fn text_fallback_reports_are_parsed() {
    // Older Dokku without --format json: ps:report and domains:report text.
    let runner = Arc::new(StubRunner::scripted(&[
        ("ps:report web --format json", Err("unknown flag")),
        (
            "ps:report web",
            Ok("=====> web ps information\n       Running:  true\n       Processes:  1\n"),
        ),
        ("domains:report web --format json", Err("unknown flag")),
        (
            "domains:report web",
            Ok("=====> web domains information\n       Domains app vhosts:  web.example.com\n"),
        ),
    ]));
    let (client, _runner, handle) = spawn_pair(stub_config(Mode::ReadOnly), runner).await;

    let result = call_tool(&client, "app_report", json!({"app": "web"})).await;
    let structured = payload(&result);
    assert_eq!(structured["Running"], json!("true"));
    assert_eq!(structured["running"], json!("true"));

    let result = call_tool(&client, "app_url", json!({"app": "web", "scheme": "http"})).await;
    assert_eq!(
        payload(&result),
        json!({"app": "web", "urls": ["http://web.example.com"], "primary": "http://web.example.com"})
    );
    handle.abort();
}

#[tokio::test]
async fn scale_map_is_serialized_sorted() {
    let runner = Arc::new(StubRunner::scripted(&[(
        "ps:scale web web=3 worker=1",
        Ok("ok\n"),
    )]));
    let (client, runner, handle) = spawn_pair(stub_config(Mode::ReadWrite), runner.clone()).await;
    let mut scale = BTreeMap::new();
    scale.insert("web".to_string(), 3u32);
    scale.insert("worker".to_string(), 1u32);
    let result = call_tool(
        &client,
        "scale_app",
        json!({"app": "web", "scale": {"web": 3, "worker": 1}, "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(false));
    // BTreeMap iteration order is sorted: web=3 worker=1.
    assert_eq!(runner.calls(), vec!["ps:scale web web=3 worker=1"]);
    handle.abort();
}

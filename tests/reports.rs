//! End-to-end MCP tests for the read-only report (debug) tools, using the
//! shared in-memory fakes (no Dokku host needed).

mod common;

use std::sync::Arc;

use common::{call_tool, payload, spawn_pair, text_of};
use mcp_dokku::config::Mode;
use mcp_dokku::testing::{StubRunner, stub_config, stub_config_lists};
use serde_json::json;

#[tokio::test]
async fn report_tools_prefer_json_and_fall_back_to_text() {
    let runner = Arc::new(StubRunner::scripted(&[
        (
            "proxy:report web --format json",
            Ok(r#"{"computed-type":"nginx","computed-proxy-port":"80"}"#),
        ),
        ("network:report web --format json", Err("unknown flag")),
        (
            "network:report web",
            Ok("=====> web network information\n       Network web listeners:  172.17.0.2:5000\n"),
        ),
        (
            "checks:report web --format json",
            Ok(r#"{"computed-wait-to-retire":"60"}"#),
        ),
        (
            "builds:list web --format json",
            Ok(
                r#"[{"id":"abc","status":"failed","exit_code":1,"log_path":"/var/lib/dokku/data/builds/web/abc.log"}]"#,
            ),
        ),
    ]));
    let (client, runner, handle) = spawn_pair(stub_config(Mode::ReadOnly), runner.clone()).await;

    let result = call_tool(&client, "app_proxy", json!({"app": "web"})).await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["computed-proxy-port"], "80");
    assert_eq!(structured["app"], "web");

    let result = call_tool(&client, "app_network", json!({"app": "web"})).await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["network-web-listeners"], "172.17.0.2:5000");

    let result = call_tool(&client, "app_checks", json!({"app": "web"})).await;
    assert_eq!(payload(&result)["computed-wait-to-retire"], "60");

    let result = call_tool(&client, "app_builds", json!({"app": "web"})).await;
    assert_eq!(result.is_error, Some(false));
    let builds = payload(&result);
    assert_eq!(builds[0]["status"], "failed");
    assert_eq!(builds[0]["exit_code"], 1);

    assert_eq!(
        runner.calls(),
        vec![
            "proxy:report web --format json",
            "network:report web --format json",
            "network:report web",
            "checks:report web --format json",
            "builds:list web --format json",
        ]
    );
    handle.abort();
}

#[tokio::test]
async fn report_tools_block_denied_apps_before_ssh() {
    let runner = Arc::new(StubRunner::new());
    let (client, runner, handle) = spawn_pair(
        stub_config_lists(Mode::ReadOnly, "", "secret"),
        runner.clone(),
    )
    .await;

    for tool in ["app_builds", "app_proxy", "app_network", "app_checks"] {
        let result = call_tool(&client, tool, json!({"app": "secret"})).await;
        assert_eq!(result.is_error, Some(true), "{tool}");
        assert!(text_of(&result).contains("blocked"), "{tool}");
    }
    assert!(runner.calls().is_empty(), "no SSH call should have run");
    handle.abort();
}

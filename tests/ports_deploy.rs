//! End-to-end MCP tests for the ports and deploy tools, using the shared
//! in-memory fakes (no Dokku host, no git/ssh needed).

mod common;

use std::sync::Arc;

use common::{call_tool, payload, spawn_pair_full, text_of};
use mcp_dokku::config::Mode;
use mcp_dokku::testing::{StubDeployer, StubRunner, stub_config};
use serde_json::json;

#[tokio::test]
async fn app_ports_returns_the_port_report() {
    let runner = Arc::new(StubRunner::scripted(&[(
        "ports:report web --format json",
        Ok(r#"{"map":"http:80:5000","map-detected":"http:5000:5000"}"#),
    )]));
    let (client, runner, _deployer, handle) = spawn_pair_full(
        stub_config(Mode::ReadOnly),
        runner.clone(),
        Arc::new(StubDeployer::new()),
    )
    .await;

    let result = call_tool(&client, "app_ports", json!({"app": "web"})).await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["app"], "web");
    assert_eq!(structured["map"], "http:80:5000");
    assert_eq!(structured["map-detected"], "http:5000:5000");
    assert_eq!(runner.calls(), vec!["ports:report web --format json"]);
    handle.abort();
}

#[tokio::test]
async fn app_ports_falls_back_to_text_report() {
    let runner = Arc::new(StubRunner::scripted(&[
        ("ports:report web --format json", Err("unknown flag")),
        (
            "ports:report web",
            Ok(
                "=====> web ports information\n       Ports map:  http:80:5000\n       Ports map detected:  http:5000:5000\n",
            ),
        ),
    ]));
    let (client, _runner, _deployer, handle) = spawn_pair_full(
        stub_config(Mode::ReadOnly),
        runner,
        Arc::new(StubDeployer::new()),
    )
    .await;

    let result = call_tool(&client, "app_ports", json!({"app": "web"})).await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["ports-map"], "http:80:5000");
    assert_eq!(structured["Ports map detected"], "http:5000:5000");
    handle.abort();
}

#[tokio::test]
async fn set_ports_validates_and_then_sets_and_rebuilds_proxy() {
    let runner = Arc::new(StubRunner::scripted(&[
        ("ports:set web http:80:5000", Ok("-----> Setting ports\n")),
        (
            "proxy:build-config web",
            Ok("-----> nginx config rebuilt\n"),
        ),
    ]));
    let (client, runner, _deployer, handle) = spawn_pair_full(
        stub_config(Mode::ReadWrite),
        runner.clone(),
        Arc::new(StubDeployer::new()),
    )
    .await;

    // Missing confirm: rejected before any SSH call.
    let result = call_tool(
        &client,
        "set_ports",
        json!({"app": "web", "mappings": ["http:80:5000"]}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("confirm=true"));
    assert!(runner.calls().is_empty());

    // Invalid mapping: rejected.
    let result = call_tool(
        &client,
        "set_ports",
        json!({"app": "web", "mappings": ["80:5000"], "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("invalid port mapping"));
    assert!(runner.calls().is_empty());

    // Empty mappings: rejected.
    let result = call_tool(
        &client,
        "set_ports",
        json!({"app": "web", "mappings": [], "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(runner.calls().is_empty());

    // With confirm: ports:set then proxy:build-config.
    let result = call_tool(
        &client,
        "set_ports",
        json!({"app": "web", "mappings": ["http:80:5000"], "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["status"], "updated");
    assert_eq!(structured["ports"], json!(["http:80:5000"]));
    assert_eq!(
        runner.calls(),
        vec!["ports:set web http:80:5000", "proxy:build-config web"]
    );
    handle.abort();
}

#[tokio::test]
async fn deploy_app_pushes_the_local_clone_and_reports_the_rev() {
    let runner = Arc::new(StubRunner::scripted(&[(
        "config:export web",
        Ok("export GIT_REV='d2938c9baed0c77ec36000bac0d4b7e9fe8d129d'\n"),
    )]));
    let deployer = Arc::new(StubDeployer::scripted(&[(
        "/repo ssh://dokku@dokku.example.test:22/web HEAD",
        Ok("-----> Building web...\n-----> Deployed\n"),
    )]));
    let (client, _runner, deployer, handle) =
        spawn_pair_full(stub_config(Mode::ReadWrite), runner, deployer.clone()).await;

    // Missing confirm: rejected before any push.
    let result = call_tool(
        &client,
        "deploy_app",
        json!({"app": "web", "repo": "/repo"}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("confirm=true"));
    assert!(deployer.calls().is_empty());

    // Invalid ref: rejected.
    let result = call_tool(
        &client,
        "deploy_app",
        json!({"app": "web", "repo": "/repo", "ref": "-oProxy=yes", "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("invalid git ref"));
    assert!(deployer.calls().is_empty());

    // With confirm and an explicit ref: the push runs, ref defaults to HEAD otherwise.
    let result = call_tool(
        &client,
        "deploy_app",
        json!({"app": "web", "repo": "/repo", "ref": "HEAD", "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(false));
    let structured = payload(&result);
    assert_eq!(structured["status"], "deployed");
    assert_eq!(
        structured["remote"],
        "ssh://dokku@dokku.example.test:22/web"
    );
    assert_eq!(
        structured["git_rev"],
        "d2938c9baed0c77ec36000bac0d4b7e9fe8d129d"
    );
    assert!(structured["output"].as_str().unwrap().contains("Deployed"));
    assert_eq!(
        deployer.calls(),
        vec!["/repo ssh://dokku@dokku.example.test:22/web HEAD"]
    );

    // Default ref is HEAD when omitted.
    let result = call_tool(
        &client,
        "deploy_app",
        json!({"app": "web", "repo": "/repo", "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(deployer.calls().len(), 2);
    handle.abort();
}

#[tokio::test]
async fn deploy_app_surfaces_push_failures_as_tool_errors() {
    let runner = Arc::new(StubRunner::new());
    let deployer = Arc::new(StubDeployer::scripted(&[(
        "/repo ssh://dokku@dokku.example.test:22/web HEAD",
        Err("remote: build failed: docker build exited 1"),
    )]));
    let (client, _runner, _deployer, handle) =
        spawn_pair_full(stub_config(Mode::ReadWrite), runner, deployer).await;

    let result = call_tool(
        &client,
        "deploy_app",
        json!({"app": "web", "repo": "/repo", "confirm": true}),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("build failed"));
    handle.abort();
}

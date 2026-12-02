//! Tests for the mutating tools that change ports or deploy (set_ports,
//! deploy_app), using the in-memory StubRunner/StubDeployer.

use super::*;
use crate::config::{GuardError, Mode};
use crate::testing::{StubDeployer, StubRunner, stub_config};
use serde_json::{Value, json};

#[tokio::test]
async fn set_ports_guards_then_sets_and_rebuilds_proxy() {
    let runner = StubRunner::scripted(&[
        ("ports:set web http:80:5000 https:443:8443", Ok("set\n")),
        ("proxy:build-config web", Ok("rebuilt\n")),
    ]);
    let mappings = vec!["http:80:5000".to_string(), "https:443:8443".to_string()];

    // Read-only mode rejects before any SSH call.
    let ro = stub_config(Mode::ReadOnly);
    let err = set_ports(&ro, &runner, "web", &mappings, true)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ToolError::Guard(GuardError::WriteModeRequired { .. })
    ));
    assert!(runner.calls().is_empty());

    let rw = stub_config(Mode::ReadWrite);
    // Invalid app name.
    let err = set_ports(&rw, &runner, "Bad Name", &mappings, true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::InvalidAppName { .. }));
    // Empty mappings.
    let err = set_ports(&rw, &runner, "web", &[], true).await.unwrap_err();
    assert!(matches!(err, ToolError::EmptyPortMappings));
    // Missing confirm.
    let err = set_ports(&rw, &runner, "web", &mappings, false)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ToolError::ConfirmRequired {
            tool: "set_ports",
            ..
        }
    ));
    // Invalid mapping.
    let bad = vec!["80:5000".to_string()];
    let err = set_ports(&rw, &runner, "web", &bad, true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::InvalidPortMapping { .. }));
    assert!(runner.calls().is_empty());

    let value = set_ports(&rw, &runner, "web", &mappings, true)
        .await
        .expect("set_ports");
    assert_eq!(value["status"], "updated");
    assert_eq!(value["ports"], json!(["http:80:5000", "https:443:8443"]));
    assert_eq!(
        runner.calls(),
        vec![
            "ports:set web http:80:5000 https:443:8443",
            "proxy:build-config web"
        ]
    );
}

#[tokio::test]
async fn deploy_app_guards_then_pushes_and_reads_back_rev() {
    let runner = StubRunner::scripted(&[("config:export web", Ok("export GIT_REV='abc123'\n"))]);
    let deployer = StubDeployer::scripted(&[
        (
            "/repo ssh://dokku@dokku.example.test:22/web HEAD",
            Ok("-----> Deployed\n"),
        ),
        (
            "/repo ssh://dokku@dokku.example.test:22/web main",
            Ok("-----> Deployed\n"),
        ),
    ]);

    // Read-only mode rejects before any push.
    let ro = stub_config(Mode::ReadOnly);
    let err = deploy_app(&ro, &runner, &deployer, "web", "/repo", "HEAD", true)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ToolError::Guard(GuardError::WriteModeRequired { .. })
    ));
    assert!(deployer.calls().is_empty());

    let rw = stub_config(Mode::ReadWrite);
    // Invalid app name, empty repo, invalid ref, missing confirm.
    let err = deploy_app(&rw, &runner, &deployer, "Bad Name", "/repo", "HEAD", true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::InvalidAppName { .. }));
    let err = deploy_app(&rw, &runner, &deployer, "web", "  ", "HEAD", true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::EmptyRepo));
    let err = deploy_app(&rw, &runner, &deployer, "web", "/repo", "a..b", true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::InvalidGitRef { .. }));
    let err = deploy_app(&rw, &runner, &deployer, "web", "/repo", "HEAD", false)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ToolError::ConfirmRequired {
            tool: "deploy_app",
            ..
        }
    ));
    assert!(deployer.calls().is_empty());

    let value = deploy_app(&rw, &runner, &deployer, "web", "/repo", "HEAD", true)
        .await
        .expect("deploy_app");
    assert_eq!(value["status"], "deployed");
    assert_eq!(value["remote"], "ssh://dokku@dokku.example.test:22/web");
    assert_eq!(value["git_rev"], "abc123");
    assert_eq!(
        deployer.calls(),
        vec!["/repo ssh://dokku@dokku.example.test:22/web HEAD"]
    );

    // When the rev read-back fails, the deploy still succeeds without it.
    let empty_runner = StubRunner::new();
    let value = deploy_app(&rw, &empty_runner, &deployer, "web", "/repo", "main", true)
        .await
        .expect("deploy_app");
    assert_eq!(value["git_rev"], Value::Null);
    assert_eq!(value["ref"], "main");

    // A failed push surfaces as a tool error.
    let failing = StubDeployer::scripted(&[(
        "/repo ssh://dokku@dokku.example.test:22/web main",
        Err("remote: build failed"),
    )]);
    let err = deploy_app(&rw, &empty_runner, &failing, "web", "/repo", "main", true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::Deploy(_)));
    assert!(err.to_string().contains("build failed"));
}

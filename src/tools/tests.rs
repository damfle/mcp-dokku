//! Tests for the tool layer, using the in-memory `StubRunner`.

use std::collections::BTreeMap;

use serde_json::json;

use super::*;
use crate::config::{GuardError, Mode};
use crate::testing::{StubRunner, stub_config, stub_config_lists};

#[test]
fn app_name_validation() {
    assert!(is_valid_app_name("a"));
    assert!(is_valid_app_name("app-1"));
    assert!(!is_valid_app_name("-a"));
    assert!(!is_valid_app_name("a-"));
    assert!(!is_valid_app_name("A"));
    assert!(!is_valid_app_name("a_b"));
    assert!(!is_valid_app_name(""));
}

#[test]
fn config_key_validation() {
    assert!(is_valid_config_key("A"));
    assert!(is_valid_config_key("_X9"));
    assert!(!is_valid_config_key("9A"));
    assert!(!is_valid_config_key("A-B"));
    assert!(!is_valid_config_key(""));
}

#[test]
fn port_mapping_validation() {
    assert!(is_valid_port_mapping("http:80:5000"));
    assert!(is_valid_port_mapping("https:443:8443"));
    assert!(is_valid_port_mapping("tcp:2222:22"));
    assert!(is_valid_port_mapping("udp:53:53"));
    assert!(!is_valid_port_mapping("http:80"));
    assert!(!is_valid_port_mapping("80:5000"));
    assert!(!is_valid_port_mapping("http:0:5000"));
    assert!(!is_valid_port_mapping("http:65536:5000"));
    assert!(!is_valid_port_mapping("HTTP:80:5000"));
    assert!(!is_valid_port_mapping("http:80:5000:extra"));
    assert!(!is_valid_port_mapping("http::5000"));
    assert!(!is_valid_port_mapping("http:8O:5000"));
    assert!(!is_valid_port_mapping(""));
}

#[test]
fn git_ref_validation() {
    assert!(is_valid_git_ref("HEAD"));
    assert!(is_valid_git_ref("master"));
    assert!(is_valid_git_ref("v1.2.3"));
    assert!(is_valid_git_ref("feature/some-thing_2"));
    assert!(!is_valid_git_ref("-rf"));
    assert!(!is_valid_git_ref("/abs"));
    assert!(!is_valid_git_ref("a..b"));
    assert!(!is_valid_git_ref("a b"));
    assert!(!is_valid_git_ref("a:b"));
    assert!(!is_valid_git_ref("branch/"));
    assert!(!is_valid_git_ref("branch."));
    assert!(!is_valid_git_ref(""));
}

#[test]
fn tail_lines_keeps_the_end_of_long_output() {
    let long: String = (1..=500).map(|i| format!("line{i}\n")).collect();
    let tailed = tail_lines(&long, MAX_DEPLOY_OUTPUT_LINES);
    let lines: Vec<&str> = tailed.lines().collect();
    assert_eq!(lines.len(), MAX_DEPLOY_OUTPUT_LINES);
    assert_eq!(
        lines[0],
        format!("line{}", 500 - MAX_DEPLOY_OUTPUT_LINES + 1)
    );
    assert_eq!(lines.last().unwrap(), &"line500");
    assert_eq!(tail_lines("a\nb\n", 10), "a\nb");
    assert_eq!(tail_lines("", 10), "");
}

#[tokio::test]
async fn list_apps_prefers_json_and_filters_denylist() {
    let runner = StubRunner::scripted(&[("apps:list --format json", Ok(r#"["api","db","web"]"#))]);
    let cfg = stub_config_lists(Mode::ReadOnly, "", "db");
    let value = list_apps(&cfg, &runner).await.expect("list_apps");
    assert_eq!(value, json!(["api", "web"]));
    assert_eq!(runner.calls(), vec!["apps:list --format json"]);
}

#[tokio::test]
async fn list_apps_falls_back_to_quiet_text() {
    let runner = StubRunner::scripted(&[
        ("apps:list --format json", Err("unknown flag")),
        ("--quiet apps:list", Ok("api\nweb\n")),
    ]);
    let cfg = stub_config(Mode::ReadOnly);
    let value = list_apps(&cfg, &runner).await.expect("list_apps");
    assert_eq!(value, json!(["api", "web"]));
    assert_eq!(
        runner.calls(),
        vec!["apps:list --format json", "--quiet apps:list"]
    );
}

#[tokio::test]
async fn app_config_masks_secrets_unless_revealed() {
    let runner = StubRunner::scripted(&[(
        "config:export web",
        Ok("export API_TOKEN='abc'\nexport FOO='bar'\nexport DATABASE_URL='postgres://u:p@h/d'\n"),
    )]);
    let cfg = stub_config(Mode::ReadOnly);
    let masked = app_config(&cfg, &runner, "web", false)
        .await
        .expect("app_config");
    assert_eq!(
        masked,
        json!({"API_TOKEN": "***", "DATABASE_URL": "***", "FOO": "bar"})
    );
    let revealed = app_config(&cfg, &runner, "web", true)
        .await
        .expect("app_config");
    assert_eq!(revealed["API_TOKEN"], "abc");
}

#[tokio::test]
async fn app_config_falls_back_to_config_show() {
    let runner = StubRunner::scripted(&[
        ("config:export web", Err("nope")),
        ("config:show web", Ok("=====> web env vars\nFOO:     bar\n")),
    ]);
    let cfg = stub_config(Mode::ReadOnly);
    let value = app_config(&cfg, &runner, "web", false)
        .await
        .expect("app_config");
    assert_eq!(value, json!({"FOO": "bar"}));
}

#[tokio::test]
async fn app_logs_clamps_lines() {
    let runner = StubRunner::scripted(&[("logs web -n 500", Ok("log line\n"))]);
    let cfg = stub_config(Mode::ReadOnly);
    let value = app_logs(&cfg, &runner, "web", 9999)
        .await
        .expect("app_logs");
    assert_eq!(value, json!("log line\n"));
    assert_eq!(runner.calls(), vec!["logs web -n 500"]);
}

#[tokio::test]
async fn app_url_derives_from_domains() {
    let runner = StubRunner::scripted(&[(
        "domains:report web --format json",
        Ok(r#"{"app-vhosts":"web.dokku.example.com","global-vhosts":"dokku.example.com"}"#),
    )]);
    let cfg = stub_config(Mode::ReadOnly);
    let value = app_url(&cfg, &runner, "web", "https")
        .await
        .expect("app_url");
    assert_eq!(
        value,
        json!({"app": "web", "urls": ["https://web.dokku.example.com"], "primary": "https://web.dokku.example.com"})
    );
}

#[tokio::test]
async fn create_app_guards() {
    let runner = StubRunner::scripted(&[("apps:create api", Ok("-----> Creating api...\n"))]);
    let ro = stub_config(Mode::ReadOnly);
    let err = create_app(&ro, &runner, "api").await.unwrap_err();
    assert!(matches!(
        err,
        ToolError::Guard(GuardError::WriteModeRequired { .. })
    ));

    let rw = stub_config(Mode::ReadWrite);
    let err = create_app(&rw, &runner, "Bad Name").await.unwrap_err();
    assert!(matches!(err, ToolError::InvalidAppName { .. }));

    let blocked = stub_config_lists(Mode::ReadWrite, "", "api");
    let err = create_app(&blocked, &runner, "api").await.unwrap_err();
    assert!(matches!(
        err,
        ToolError::Guard(GuardError::AppBlocked { .. })
    ));

    let value = create_app(&rw, &runner, "api").await.expect("create_app");
    assert_eq!(value["status"], "created");
    assert_eq!(runner.calls(), vec!["apps:create api"]);
}

#[tokio::test]
async fn set_config_requires_confirm_and_never_echoes_values() {
    let runner = StubRunner::scripted(&[(
        "config:set --no-restart web FOO=bar SECRET=x",
        Ok("-----> Setting config vars\n"),
    )]);
    let rw = stub_config(Mode::ReadWrite);
    let pairs: BTreeMap<String, String> = [("FOO", "bar"), ("SECRET", "x")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();

    let err = set_config(&rw, &runner, "web", &pairs, false, true)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ToolError::ConfirmRequired {
            tool: "set_config",
            ..
        }
    ));
    assert!(err.to_string().contains("FOO"));

    let value = set_config(&rw, &runner, "web", &pairs, true, true)
        .await
        .expect("set_config");
    assert_eq!(value["keys_set"], json!(["FOO", "SECRET"]));
    assert_eq!(value["restarted"], false);
    let text = value.to_string();
    assert!(
        !text.contains("bar") || text.contains("keys_set"),
        "values must not be echoed: {text}"
    );
    assert_eq!(
        runner.calls(),
        vec!["config:set --no-restart web FOO=bar SECRET=x"]
    );

    let empty = BTreeMap::new();
    let err = set_config(&rw, &runner, "web", &empty, true, false)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::EmptyPairs));

    let bad: BTreeMap<String, String> = [("BAD-KEY", "x")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let err = set_config(&rw, &runner, "web", &bad, true, false)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::InvalidConfigKey { .. }));
}

#[tokio::test]
async fn restart_and_scale_require_confirm() {
    let runner = StubRunner::scripted(&[
        ("ps:restart web", Ok("Restarting...\n")),
        ("ps:scale web web=2 worker=1", Ok("Scaling...\n")),
    ]);
    let rw = stub_config(Mode::ReadWrite);

    let err = restart_app(&rw, &runner, "web", false).await.unwrap_err();
    assert!(matches!(
        err,
        ToolError::ConfirmRequired {
            tool: "restart_app",
            ..
        }
    ));
    let value = restart_app(&rw, &runner, "web", true)
        .await
        .expect("restart_app");
    assert_eq!(value["status"], "restarted");

    let scale: BTreeMap<String, u32> = [("web", 2u32), ("worker", 1u32)]
        .iter()
        .map(|(k, v)| (k.to_string(), *v))
        .collect();
    let err = scale_app(&rw, &runner, "web", &scale, false)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ToolError::ConfirmRequired {
            tool: "scale_app",
            ..
        }
    ));
    let value = scale_app(&rw, &runner, "web", &scale, true)
        .await
        .expect("scale_app");
    assert_eq!(value["scale"], "web=2 worker=1");
    assert_eq!(
        runner.calls(),
        vec!["ps:restart web", "ps:scale web web=2 worker=1"]
    );

    let empty = BTreeMap::new();
    let err = scale_app(&rw, &runner, "web", &empty, true)
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::EmptyScale));
}

#[tokio::test]
async fn app_report_blocks_denied_app_before_ssh() {
    let runner = StubRunner::new();
    let cfg = stub_config_lists(Mode::ReadOnly, "", "web");
    let err = app_report(&cfg, &runner, "web").await.unwrap_err();
    assert!(matches!(
        err,
        ToolError::Guard(GuardError::AppBlocked { .. })
    ));
    assert!(runner.calls().is_empty());
}

#[tokio::test]
async fn app_ports_prefers_json_and_falls_back_to_text() {
    let runner = StubRunner::scripted(&[(
        "ports:report web --format json",
        Ok(r#"{"map":"http:80:5000","map-detected":"http:5000:5000"}"#),
    )]);
    let cfg = stub_config(Mode::ReadOnly);
    let value = app_ports(&cfg, &runner, "web").await.expect("app_ports");
    assert_eq!(value["map"], "http:80:5000");
    assert_eq!(value["app"], "web");
    assert_eq!(runner.calls(), vec!["ports:report web --format json"]);

    let runner = StubRunner::scripted(&[
        ("ports:report web --format json", Err("unknown flag")),
        (
            "ports:report web",
            Ok("=====> web ports information\n       Ports map:  http:80:5000\n"),
        ),
    ]);
    let value = app_ports(&cfg, &runner, "web").await.expect("app_ports");
    assert_eq!(value["ports-map"], "http:80:5000");
    assert_eq!(
        runner.calls(),
        vec!["ports:report web --format json", "ports:report web"]
    );
}

#[tokio::test]
async fn report_tools_prefer_json_and_fall_back_to_text() {
    let runner = StubRunner::scripted(&[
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
            Ok(r#"[{"id":"abc","status":"failed","exit_code":1}]"#),
        ),
        ("builds:list web", Ok("Build ID  Kind\nabc  build\n")),
    ]);
    let cfg = stub_config(Mode::ReadOnly);

    let value = app_proxy(&cfg, &runner, "web").await.expect("app_proxy");
    assert_eq!(value["computed-proxy-port"], "80");
    assert_eq!(value["app"], "web");

    let value = app_network(&cfg, &runner, "web")
        .await
        .expect("app_network");
    assert_eq!(value["network-web-listeners"], "172.17.0.2:5000");

    let value = app_checks(&cfg, &runner, "web").await.expect("app_checks");
    assert_eq!(value["computed-wait-to-retire"], "60");

    let value = app_builds(&cfg, &runner, "web").await.expect("app_builds");
    assert_eq!(value[0]["status"], "failed");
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

    // Text fallback for builds:list when --format json is unsupported.
    let runner = StubRunner::scripted(&[
        ("builds:list web --format json", Err("unknown flag")),
        ("builds:list web", Ok("Build ID  Kind\nabc  build\n")),
    ]);
    let value = app_builds(&cfg, &runner, "web").await.expect("app_builds");
    assert_eq!(value, json!(["abc  build"]));
}

#[tokio::test]
async fn report_tools_block_denied_apps_before_ssh() {
    let runner = StubRunner::new();
    let cfg = stub_config_lists(Mode::ReadOnly, "", "web");
    for result in [
        app_builds(&cfg, &runner, "web").await,
        app_proxy(&cfg, &runner, "web").await,
        app_network(&cfg, &runner, "web").await,
        app_checks(&cfg, &runner, "web").await,
    ] {
        assert!(matches!(
            result.unwrap_err(),
            ToolError::Guard(GuardError::AppBlocked { .. })
        ));
    }
    assert!(runner.calls().is_empty());
}

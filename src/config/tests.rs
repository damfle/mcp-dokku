use super::*;
use clap::Parser;
use std::sync::Mutex;

/// Serializes tests that parse `Cli`, because clap reads DOKKU_* env
/// vars at parse time and one test mutates them.
static CLI_ENV_LOCK: Mutex<()> = Mutex::new(());

fn cli_lock() -> std::sync::MutexGuard<'static, ()> {
    CLI_ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn cli(args: &[&str]) -> Cli {
    Cli::try_parse_from(args).expect("cli should parse")
}

#[test]
fn mode_parsing_normalizes_separators_and_case() {
    assert_eq!(Mode::from_str("read-only"), Ok(Mode::ReadOnly));
    assert_eq!(Mode::from_str("READ_WRITE"), Ok(Mode::ReadWrite));
    assert_eq!(Mode::from_str(" Read-Write "), Ok(Mode::ReadWrite));
    assert!(Mode::from_str("admin").is_err());
}

#[test]
fn load_requires_host() {
    let _guard = cli_lock();
    let err = Config::load(&cli(&["mcp-dokku"])).unwrap_err();
    assert!(matches!(err, ConfigError::MissingHost));
    assert!(err.to_string().contains("config.toml.example"));
}

#[test]
fn cli_beats_file_beats_default() {
    let _guard = cli_lock();
    let dir = std::env::temp_dir().join(format!("mcp-dokku-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let file_path = dir.join("custom.toml");
    std::fs::write(
            &file_path,
            "dokku_host = \"file.example.com\"\ndokku_ssh_port = 2222\ndokku_mcp_mode = \"read-write\"\n",
        )
        .expect("write config");

    // File only: file values win over defaults.
    let loaded = Config::load(&cli(&[
        "mcp-dokku",
        "--config",
        file_path.to_str().expect("utf8 path"),
    ]))
    .expect("load from file");
    assert_eq!(loaded.dokku_host, "file.example.com");
    assert_eq!(loaded.dokku_ssh_port, 2222);
    assert_eq!(loaded.dokku_mcp_mode, Mode::ReadWrite);
    assert_eq!(loaded.dokku_ssh_user, "dokku");
    assert_eq!(loaded.command_timeout_seconds, 30);

    // CLI beats file.
    let loaded = Config::load(&cli(&[
        "mcp-dokku",
        "--config",
        file_path.to_str().expect("utf8 path"),
        "--dokku-host",
        "cli.example.com",
    ]))
    .expect("load with cli override");
    assert_eq!(loaded.dokku_host, "cli.example.com");
    assert_eq!(loaded.dokku_ssh_port, 2222);

    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn env_vars_are_used_when_no_cli_arg() {
    let _guard = cli_lock();
    // All env mutations live in this single test to avoid races with
    // other tests that parse Cli.
    // SAFETY: the CLI_ENV_LOCK mutex serializes every test that parses Cli,
    // so no other thread reads these vars while they are set, and they are
    // removed before the lock is released.
    unsafe {
        std::env::set_var("DOKKU_HOST", "env.example.com");
        std::env::set_var("DOKKU_APP_DENYLIST", "db,legacy");
    }
    let loaded = Config::load(&cli(&["mcp-dokku"])).expect("load from env");
    assert_eq!(loaded.dokku_host, "env.example.com");
    assert!(loaded.dokku_app_denylist.contains("db"));
    assert!(!loaded.is_app_allowed("db"));
    assert!(loaded.is_app_allowed("api"));
    // SAFETY: same as above; vars are removed while the lock is still held.
    unsafe {
        std::env::remove_var("DOKKU_HOST");
        std::env::remove_var("DOKKU_APP_DENYLIST");
    }
}

#[test]
fn missing_explicit_config_file_points_to_example() {
    let _guard = cli_lock();
    let err =
        Config::load(&cli(&["mcp-dokku", "--config", "/nonexistent/config.toml"])).unwrap_err();
    assert!(matches!(err, ConfigError::MissingConfigFile { .. }));
    assert!(err.to_string().contains("config.toml.example"));
}

#[test]
fn invalid_mode_is_rejected() {
    let _guard = cli_lock();
    let err = Config::load(&cli(&[
        "mcp-dokku",
        "--dokku-host",
        "h",
        "--dokku-mcp-mode",
        "nope",
    ]))
    .unwrap_err();
    assert!(matches!(err, ConfigError::InvalidMode { .. }));
}

#[test]
fn allowlist_restricts_and_denylist_wins() {
    let mut config = Config {
        dokku_host: "h".into(),
        dokku_ssh_user: "dokku".into(),
        dokku_ssh_key_path: None,
        dokku_ssh_port: 22,
        dokku_command_prefix: String::new(),
        dokku_mcp_mode: Mode::ReadOnly,
        dokku_app_allowlist: split_csv("api,web"),
        dokku_app_denylist: split_csv("web"),
        command_timeout_seconds: 30,
        dokku_git_user: "dokku".into(),
        dokku_deploy_timeout_seconds: 600,
        metrics_addr: None,
    };
    assert!(config.is_app_allowed("api"));
    assert!(!config.is_app_allowed("web"));
    assert!(!config.is_app_allowed("other"));
    assert!(matches!(
        config.require_app_allowed("web"),
        Err(GuardError::AppBlocked { .. })
    ));
    assert!(matches!(
        config.require_write_mode(),
        Err(GuardError::WriteModeRequired {
            mode: Mode::ReadOnly
        })
    ));
    config.dokku_mcp_mode = Mode::ReadWrite;
    assert!(config.require_write_mode().is_ok());
}

#[test]
fn example_config_file_is_loadable() {
    let _guard = cli_lock();
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/config.toml.example");
    let cli = cli(&["mcp-dokku", "--config", example]);
    let config = Config::load(&cli).expect("config.toml.example must load");
    assert_eq!(config.dokku_host, "dokku.example.com");
    assert_eq!(config.dokku_ssh_user, "dokku");
    assert_eq!(config.dokku_ssh_port, 22);
    assert_eq!(config.dokku_mcp_mode, Mode::ReadOnly);
    assert_eq!(config.command_timeout_seconds, 30);
}

#[test]
fn metrics_addr_is_parsed_and_validated() {
    let _guard = cli_lock();
    let loaded = Config::load(&cli(&[
        "mcp-dokku",
        "--dokku-host",
        "h",
        "--metrics-addr",
        "127.0.0.1:8080",
    ]))
    .expect("valid metrics addr");
    assert_eq!(
        loaded.metrics_addr,
        Some("127.0.0.1:8080".parse().expect("addr"))
    );

    let err = Config::load(&cli(&[
        "mcp-dokku",
        "--dokku-host",
        "h",
        "--metrics-addr",
        "nope",
    ]))
    .unwrap_err();
    assert!(matches!(err, ConfigError::InvalidMetricsAddr { .. }));

    let loaded =
        Config::load(&cli(&["mcp-dokku", "--dokku-host", "h"])).expect("unset metrics addr");
    assert_eq!(loaded.metrics_addr, None);
}

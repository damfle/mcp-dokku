use super::*;
use serde_json::json;

#[test]
fn secret_key_detection() {
    for key in [
        "PASSWORD",
        "DB_PASSWORD",
        "API_TOKEN",
        "api_key",
        "AWS_SECRET_ACCESS_KEY",
        "DATABASE_URL",
        "JWT",
        "client_secret",
        "MY_AUTH_HEADER",
    ] {
        assert!(is_secret_key(key), "{key} should be secret");
    }
    for key in ["PORT", "FOO", "DOKKU_ROOT", "WEB_CONCURRENCY"] {
        assert!(!is_secret_key(key), "{key} should not be secret");
    }
}

#[test]
fn apps_list_json_and_text_shapes() {
    assert_eq!(parse_apps_list(r#"["a","b"]"#).unwrap(), vec!["a", "b"]);
    assert_eq!(parse_apps_list("[]").unwrap(), Vec::<String>::new());
    assert_eq!(parse_apps_list("a\nb\n").unwrap(), vec!["a", "b"]);
    assert_eq!(
        parse_apps_list("=====> My Apps\na\n !     warning\n").unwrap(),
        vec!["a"]
    );
    assert!(parse_apps_list(r#"{"not":"a list"}"#).is_err());
    assert!(parse_apps_list("[broken").is_err());
}

#[test]
fn report_json_array_takes_first_element() {
    let value = parse_json_or_report(r#"[{"running":"true"}, {"x":"y"}]"#).unwrap();
    assert_eq!(value["running"], "true");
    assert_eq!(parse_json_or_report("[]").unwrap(), json!({}));
    assert_eq!(parse_json_or_report("").unwrap(), json!({}));
}

#[test]
fn config_export_handles_quotes_and_multiple_assignments() {
    // One `export KEY='value'` per line is the real config:export shape;
    // a bare line may carry several assignments.
    let raw = "export DATABASE_URL='postgres://u:p@h/db'\nA=\"x\\ny\" B='two words'\n# comment\n";
    let config = parse_config_export(raw);
    assert_eq!(config["DATABASE_URL"], "postgres://u:p@h/db");
    assert_eq!(config["A"], "x\ny");
    assert_eq!(config["B"], "two words");
    assert_eq!(config.len(), 3);
}

#[test]
fn config_show_skips_headers() {
    let raw = "=====> web env vars\nFOO:     bar\n !     warning: nope\nBAD KEY: x\n";
    let config = parse_config_show(raw);
    assert_eq!(config.len(), 1);
    assert_eq!(config["FOO"], "bar");
}

#[test]
fn urls_from_json_and_text_reports() {
    let json_report = json!({"app-enabled": "true", "app-vhosts": "web.dokku.example.com", "global-vhosts": "dokku.example.com"});
    assert_eq!(
        derive_app_urls(&json_report, "https"),
        vec!["https://web.dokku.example.com"]
    );
    let text_report = parse_json_or_report(
            "=====> web domains information\n       Domains app vhosts:  web.example.com  \n       Domains global vhosts:  example.com\n",
        )
        .unwrap();
    assert_eq!(
        derive_app_urls(&text_report, "http"),
        vec!["http://web.example.com"]
    );
    let none_report = json!({"app-vhosts": "none"});
    assert!(derive_app_urls(&none_report, "https").is_empty());
    let already_schemed = json!({"app-vhosts": "https://a.example.com/"});
    assert_eq!(
        derive_app_urls(&already_schemed, "http"),
        vec!["https://a.example.com"]
    );
}

#[test]
fn shell_split_and_unquote_edge_cases() {
    assert_eq!(split_shell_assignments("A=1"), vec!["A=1"]);
    assert_eq!(split_shell_assignments(""), vec![""]);
    assert_eq!(unquote("'it''s'"), "it''s");
    assert_eq!(unquote("x"), "x");
    assert_eq!(unquote("'"), "'");
}

#[test]
fn logs_normalization() {
    assert_eq!(parse_logs("a\nb\n"), "a\nb\n");
    assert_eq!(parse_logs("a\nb   \n\n"), "a\nb\n");
    assert_eq!(parse_logs(""), "");
}

#[test]
fn builds_list_parsing() {
    let json = parse_builds_list(
        r#"[{"id":"abc","status":"succeeded","exit_code":0},{"id":"def","status":"failed","exit_code":1}]"#,
    )
    .expect("json list");
    assert_eq!(json.as_array().expect("array").len(), 2);
    assert_eq!(json[1]["status"], "failed");

    let text = parse_builds_list(
        "Build ID        Kind   Status     PID\nabc  build  succeeded  123\ndef  build  failed  124\n",
    )
    .expect("text list");
    assert_eq!(
        text,
        json!(["abc  build  succeeded  123", "def  build  failed  124"])
    );

    assert_eq!(parse_builds_list("").expect("empty"), json!([]));
    assert!(parse_builds_list("{\"not\":\"a list\"}").is_err());
    assert!(parse_builds_list("[not json").is_err());
}

mod proptests {
    use super::*;
    use crate::ssh::shell_quote;
    use proptest::prelude::*;

    // Values without quotes round-trip through shell_quote + unquote.
    proptest! {
        #[test]
        fn shell_quote_unquote_roundtrip(value in "[^'\"\\\\]{0,64}") {
            prop_assert_eq!(unquote(&shell_quote(&value)), value);
        }

        #[test]
        fn parse_config_export_never_panics_and_keys_are_identifiers(raw in ".{0,200}") {
            let config = parse_config_export(&raw);
            for key in config.keys() {
                prop_assert!(key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_'));
                prop_assert!(key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
            }
        }

        #[test]
        fn parse_apps_list_json_array_of_strings_roundtrip(apps in proptest::collection::vec("[a-z0-9-]{1,16}", 0..8)) {
            let raw = serde_json::to_string(&apps).expect("serialize");
            prop_assert_eq!(parse_apps_list(&raw).expect("parse"), apps);
        }

        #[test]
        fn slugify_is_lowercase_slug(key in "[A-Za-z0-9 _-]{1,40}") {
            let slug = slugify(&key);
            prop_assert!(slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
            prop_assert!(!slug.starts_with('-') && !slug.ends_with('-'));
            prop_assert_eq!(slugify(&slug), slug);
        }

        #[test]
        fn report_text_lines_keep_key_value(raw in "[ -~]{0,300}") {
            let map = parse_report_text(&raw);
            for (key, value) in &map {
                if let Value::String(v) = value {
                    prop_assert!(!key.is_empty());
                    prop_assert!(raw.contains(key.as_str()) || slugify(key) == *key);
                    let _ = v;
                }
            }
        }
    }
}

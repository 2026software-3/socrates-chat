use std::{env, fs, path::PathBuf};

use super::{keys::gather_keys, *};

#[test]
fn exploration_mode_accepts_the_name_used_before_the_rename() {
    for (value, expected) in [
        (None, ExplorationMode::Legacy),
        (Some("legacy"), ExplorationMode::Legacy),
        (Some("shadow"), ExplorationMode::Shadow),
        (
            Some("dynamic-experiment"),
            ExplorationMode::DynamicExperiment,
        ),
        (Some("local-active"), ExplorationMode::DynamicExperiment),
    ] {
        assert_eq!(exploration_mode(value).unwrap(), expected, "{value:?}");
    }
    for unknown in ["", "dynamic", "local_active"] {
        assert!(exploration_mode(Some(unknown)).is_err(), "{unknown}");
    }
}

#[test]
fn staging_unlock_lets_the_dynamic_experiment_run_on_a_public_host() {
    let (listen, origin) = ("0.0.0.0:3000", "https://staging.example.test");
    assert!(validate_local_exploration(true, false, listen, origin).is_err());
    assert!(validate_local_exploration(true, true, listen, origin).is_ok());
    assert!(
        validate_local_exploration(false, false, listen, origin).is_ok(),
        "legacy needs no unlock"
    );
}

#[test]
fn research_parameters_only_reach_autonomous_conversations() {
    assert!(
        research_parameters_allowed(true, false, false),
        "dynamic-experiment"
    );
    assert!(
        research_parameters_allowed(false, false, true),
        "staging dynamic classrooms"
    );
    assert!(!research_parameters_allowed(false, false, false), "legacy");
    assert!(!research_parameters_allowed(false, true, false), "shadow");
    assert!(
        !research_parameters_allowed(false, true, true),
        "shadow conversations in other classrooms would get them too"
    );
}

#[test]
fn dynamic_all_cannot_run_with_shadow_mode() {
    assert!(validate_dynamic_all(true, false).is_ok());
    assert!(validate_dynamic_all(false, true).is_ok());
    assert!(validate_dynamic_all(false, false).is_ok());
    assert!(validate_dynamic_all(true, true).is_err());
}

#[test]
fn api_limits_come_from_the_environment_and_reject_zero() {
    const CHILD: &str = "SOCRATES_API_LIMITS_TEST_CHILD";
    const NAMES: [&str; 5] = [
        "API_RATE_IP_BURST",
        "API_RATE_IP_PER_SECOND",
        "API_RATE_USER_BURST",
        "API_RATE_USER_PER_SECOND",
        "API_MAX_CONCURRENT",
    ];
    match env::var(CHILD).as_deref() {
        Ok("values") => {
            let limits = api_limits().unwrap();
            assert_eq!(
                limits,
                crate::api_limit::ApiLimits {
                    ip_burst: 1,
                    ip_per_second: 2,
                    user_burst: 3,
                    user_per_second: 4,
                    max_concurrent: 5,
                }
            );
            return;
        }
        Ok("zero") => {
            assert!(api_limits().is_err());
            return;
        }
        _ => {}
    }
    let run = |mode: &str, vars: Vec<(&str, String)>| {
        let status = std::process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "config::tests::api_limits_come_from_the_environment_and_reject_zero",
            ])
            .env_clear()
            .env(CHILD, mode)
            .envs(vars)
            .status()
            .unwrap();
        assert!(status.success(), "{mode}");
    };
    let numbered = NAMES.iter().zip(1..).map(|(n, v)| (*n, v.to_string()));
    run("values", numbered.collect());
    for name in NAMES {
        run("zero", vec![(name, "0".into())]);
    }
}

#[test]
fn brave_is_optional_even_when_requested() {
    const CHILD: &str = "SOCRATES_BRAVE_CONFIG_TEST_CHILD";
    if env::var_os(CHILD).is_some() {
        let config = Config::from_env().expect("optional Brave key must not fail startup");
        assert_eq!(
            config.brave_book_search_key,
            env::var("EXPECTED_BRAVE_KEY").ok()
        );
        return;
    }
    for (enabled, key, expected) in [
        ("true", None, None),
        ("true", Some(""), None),
        ("true", Some(" \t "), None),
        ("false", Some("synthetic-key"), None),
        ("true", Some(" synthetic-key "), Some("synthetic-key")),
    ] {
        let mut command = std::process::Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "config::tests::brave_is_optional_even_when_requested",
                "--nocapture",
            ])
            .env_clear()
            .env(CHILD, "1")
            .env("APP_BASE_URL", "http://localhost:5173")
            .env(
                "DATABASE_URL",
                "postgres://synthetic:synthetic@localhost/synthetic",
            )
            .env("GOOGLE_CLIENT_ID", "synthetic-client")
            .env("GOOGLE_CLIENT_SECRET", "synthetic-secret")
            .env("OPENAI_MODEL", "synthetic-model")
            .env("BOOK_RECOMMENDATION_WEB_VERIFICATION", enabled);
        if let Some(key) = key {
            command.env("BRAVE_SEARCH_API_KEY", key);
        }
        if let Some(expected) = expected {
            command.env("EXPECTED_BRAVE_KEY", expected);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "isolated configuration check failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn temp_file(name: &str, content: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("socrates-keys-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(".apikeylist");
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn keys_merge_env_and_file_without_duplicates() {
    let f = temp_file("merge", "# keys\nk2\nk3\n");
    let keys = gather_keys("k1, k2 ,", &[f], false).unwrap();
    assert_eq!(keys, ["k1", "k2", "k3"]);
}

#[test]
fn missing_default_file_is_fine_but_explicit_one_is_required() {
    let missing = PathBuf::from("/nonexistent/.apikeylist");
    assert_eq!(
        gather_keys("k1", std::slice::from_ref(&missing), false).unwrap(),
        ["k1"]
    );
    assert!(gather_keys("k1", &[missing], true).is_err());
}

#[test]
fn first_existing_candidate_wins() {
    let f = temp_file("first", "from-file\n");
    let keys = gather_keys("", &[PathBuf::from("/nonexistent/x"), f], false).unwrap();
    assert_eq!(keys, ["from-file"]);
}

#[test]
fn unreadable_key_file_error_does_not_leak_contents() {
    let err = gather_keys("", &[env::temp_dir()], true).unwrap_err();
    assert!(err.to_string().contains("cannot read"));
}

#[test]
fn retired_key_variables_are_reported_when_set() {
    let set = |name: &str| matches!(name, "OPENAI_API_KEY" | "OPENAI_API_KEYS_FILE");
    assert_eq!(
        retired_key_variables(set),
        ["OPENAI_API_KEY", "OPENAI_API_KEYS_FILE"]
    );
    assert!(retired_key_variables(|_| false).is_empty());
}

#[test]
fn unreadable_key_file_error_explains_permissions() {
    let err = gather_keys("", &[env::temp_dir()], true)
        .unwrap_err()
        .to_string();
    assert!(err.contains("chmod 644"), "{err}");
}

#[test]
fn turn_settings_are_validated() {
    assert!(validate_turns(15, 20).is_ok());
    assert!(validate_turns(1, 1).is_ok());
    assert!(validate_turns(20, 20).is_ok());
    for (wrap, max) in [(0, 20), (21, 20), (15, 0), (5, 1001), (5, u32::MAX)] {
        assert!(validate_turns(wrap, max).is_err(), "{wrap}/{max}");
    }
}

#[test]
fn google_redirect_url_must_be_on_the_app_host() {
    for (app, redirect) in [
        (
            "https://app.test",
            "https://app.test/api/auth/google/callback",
        ),
        (
            "https://App.Test",
            "https://app.test/prefix/api/auth/google/callback",
        ),
        (
            "http://localhost:5173",
            "http://localhost:3000/api/auth/google/callback",
        ),
    ] {
        assert!(
            validate_google_redirect_url(app, redirect).is_ok(),
            "{app} {redirect}"
        );
    }
    for (app, redirect) in [
        (
            "https://app.test",
            "https://api.app.test/api/auth/google/callback",
        ),
        (
            "http://localhost:3000",
            "http://127.0.0.1:3000/api/auth/google/callback",
        ),
        ("https://app.test", "/api/auth/google/callback"),
    ] {
        assert!(
            validate_google_redirect_url(app, redirect).is_err(),
            "{app} {redirect}"
        );
    }
}

#[test]
fn model_list_is_split_on_commas_trimmed_and_cleaned() {
    assert_eq!(parse_model_list(""), Vec::<String>::new());
    assert_eq!(parse_model_list("  , ,"), Vec::<String>::new());
    assert_eq!(parse_model_list("a"), ["a"]);
    assert_eq!(
        parse_model_list(" google/gemma:free , nvidia/x:free,,a "),
        ["google/gemma:free", "nvidia/x:free", "a"]
    );
}

#[test]
fn database_max_connections_defaults_when_unset_or_blank() {
    for raw in [None, Some(""), Some("  \n")] {
        assert_eq!(
            parse_database_max_connections(raw).unwrap(),
            DEFAULT_DATABASE_MAX_CONNECTIONS
        );
    }
}

#[test]
fn database_max_connections_accepts_the_whole_1_to_100_range() {
    assert_eq!(parse_database_max_connections(Some("1")).unwrap(), 1);
    assert_eq!(parse_database_max_connections(Some(" 25 ")).unwrap(), 25);
    assert_eq!(parse_database_max_connections(Some("100")).unwrap(), 100);
}

#[test]
fn database_max_connections_outside_the_range_or_not_a_whole_number_fails_startup() {
    for raw in ["0", "101", "100000", "-5", "10.5", "10x", "abc"] {
        let error = parse_database_max_connections(Some(raw))
            .unwrap_err()
            .to_string();
        assert!(error.contains("DATABASE_MAX_CONNECTIONS"), "{raw}: {error}");
        assert!(
            error.contains('1') && error.contains("100"),
            "{raw}: {error}"
        );
    }
}

#[test]
fn database_max_connections_uses_the_callers_default_when_unset_or_blank() {
    for raw in [None, Some(""), Some("  ")] {
        assert_eq!(parse_database_max_connections_or(raw, 3).unwrap(), 3);
    }
}

#[test]
fn database_max_connections_explicit_value_beats_the_callers_default() {
    assert_eq!(
        parse_database_max_connections_or(Some("25"), 3).unwrap(),
        25
    );
}

#[test]
fn database_max_connections_invalid_value_fails_even_with_a_custom_default() {
    for raw in ["0", "101", "abc"] {
        assert!(parse_database_max_connections_or(Some(raw), 3).is_err());
    }
}

#[test]
fn primary_admin_is_the_first_entry_in_admin_emails() {
    let emails = parse_admin_emails(" First@Example.com , second@example.com ");
    assert_eq!(
        emails.first().map(String::as_str),
        Some("first@example.com")
    );
    assert!(
        emails
            .first()
            .is_some_and(|p| p.eq_ignore_ascii_case("FIRST@example.com"))
    );
    assert!(
        !emails
            .first()
            .is_some_and(|p| p.eq_ignore_ascii_case("second@example.com"))
    );
    assert!(parse_admin_emails(" , ").is_empty());
}

#[test]
fn google_api_key_resolves_specific_override_or_shared_fallback() {
    for (specific, shared) in [
        (None, None),
        (Some(""), Some("")),
        (Some("  "), Some("\t\n")),
    ] {
        assert_eq!(resolve_google_api_key(specific, shared), None);
    }
    assert_eq!(
        resolve_google_api_key(None, Some("  shared-key  ")).as_deref(),
        Some("shared-key")
    );
    assert_eq!(
        resolve_google_api_key(Some(" specific-key "), None).as_deref(),
        Some("specific-key")
    );
    assert_eq!(
        resolve_google_api_key(Some("specific-key"), Some("shared-key")).as_deref(),
        Some("specific-key")
    );
    assert_eq!(
        resolve_google_api_key(Some("  "), Some("shared-key")).as_deref(),
        Some("shared-key")
    );
}

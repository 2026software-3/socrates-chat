use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use socrates_chat_backend::{
    api_limit::ApiLimits,
    config::{
        Config, DEFAULT_DATABASE_MAX_CONNECTIONS, ExplorationMode, api_limits, exploration_mode,
        gather_keys, parse_admin_emails, parse_database_max_connections,
        parse_database_max_connections_or, parse_model_list, research_parameters_allowed,
        resolve_google_api_key, retired_key_variables, validate_dynamic_all,
        validate_google_redirect_url, validate_local_exploration, validate_turns,
    },
    mail::{Security, SmtpConfig},
    observability::{
        logging::{LogFormat, parse_span_events},
        service_monitor::{MonitoredService, parse_probe_interval},
        trace_spans::CaptureConfig,
    },
    off_topic::Settings as OffTopicSettings,
};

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
                ApiLimits {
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
                "api_limits_come_from_the_environment_and_reject_zero",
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
                "brave_is_optional_even_when_requested",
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

#[test]
fn probe_interval_defaults_to_30_seconds_when_unset_or_blank() {
    for raw in [None, Some(""), Some("  \n")] {
        assert_eq!(parse_probe_interval(raw).unwrap(), Duration::from_secs(30));
    }
}

#[test]
fn probe_interval_accepts_the_whole_10_to_300_second_range() {
    assert_eq!(
        parse_probe_interval(Some("10")).unwrap(),
        Duration::from_secs(10)
    );
    assert_eq!(
        parse_probe_interval(Some(" 60 ")).unwrap(),
        Duration::from_secs(60)
    );
    assert_eq!(
        parse_probe_interval(Some("300")).unwrap(),
        Duration::from_secs(300)
    );
}

#[test]
fn probe_interval_outside_the_range_or_not_a_whole_number_fails_startup() {
    for raw in ["0", "9", "301", "3600", "-30", "30.5", "30s", "abc"] {
        let error = parse_probe_interval(Some(raw)).unwrap_err().to_string();
        assert!(
            error.contains("SERVICE_PROBE_INTERVAL_SECS"),
            "{raw}: {error}"
        );
        assert!(
            error.contains("10") && error.contains("300"),
            "{raw}: {error}"
        );
    }
}

#[test]
fn blank_monitored_services_means_no_services() {
    assert!(MonitoredService::parse("").unwrap().is_empty());
    assert!(MonitoredService::parse("  \n").unwrap().is_empty());
    assert!(MonitoredService::parse("{}").is_err());
}

#[test]
fn smtp_valid_config_passes_and_bad_ones_are_rejected() {
    let base = || SmtpConfig {
        host: "smtp.example.test".to_string(),
        port: 587,
        username: Some("mailer-user".to_string()),
        password: Some("p4ssw0rd-secret".to_string()),
        security: Security::StartTls,
        from: "Socrates <noreply@example.test>".to_string(),
        to: vec!["ops@example.test".to_string()],
    };
    assert!(base().validate().is_ok());

    let mut c = base();
    c.to = vec![];
    assert!(c.validate().is_err(), "沒有收件信箱");

    let mut c = base();
    c.to = vec!["not an address".to_string()];
    let err = c.validate().unwrap_err().to_string();
    assert!(!err.contains("not an address"), "錯誤訊息不帶位址：{err}");

    let mut c = base();
    c.from = "nope".to_string();
    assert!(c.validate().is_err(), "寄件人格式錯誤");

    let mut c = base();
    c.password = None;
    assert!(c.validate().is_err(), "帳號與密碼要一起設定");
}

#[test]
fn log_format_and_span_events_parse_valid_and_reject_invalid_values() {
    assert_eq!(LogFormat::parse(None).unwrap(), LogFormat::Json);
    assert_eq!(LogFormat::parse(Some("")).unwrap(), LogFormat::Json);
    assert_eq!(LogFormat::parse(Some(" JSON ")).unwrap(), LogFormat::Json);
    assert_eq!(
        LogFormat::parse(Some("compact")).unwrap(),
        LogFormat::Compact
    );
    assert_eq!(LogFormat::parse(Some("PRETTY")).unwrap(), LogFormat::Pretty);
    assert!(LogFormat::parse(Some("xml")).is_err());

    for valid in [
        None,
        Some(""),
        Some("none"),
        Some("new"),
        Some("CLOSE"),
        Some("active"),
        Some("full"),
    ] {
        assert!(parse_span_events(valid).is_ok(), "{valid:?}");
    }
    assert!(parse_span_events(Some("invalid")).is_err());
}

#[test]
fn capture_config_parses_and_rejects_bad_values() {
    let default = CaptureConfig::parse(None, Some("  ")).unwrap();
    assert_eq!(default, CaptureConfig::default());
    let custom = CaptureConfig::parse(Some("0"), Some("100")).unwrap();
    assert_eq!(custom.slow_threshold, Duration::ZERO);
    assert_eq!(custom.sample_percent, 100);
    for bad in ["-1", "1.5", "abc", "3600001"] {
        assert!(CaptureConfig::parse(Some(bad), None).is_err(), "{bad}");
    }
    for bad in ["101", "-1", "x"] {
        assert!(CaptureConfig::parse(None, Some(bad)).is_err(), "{bad}");
    }
}

#[test]
fn off_topic_settings_outside_the_allowed_range_are_rejected() {
    let settings = |threshold, ms| OffTopicSettings {
        threshold,
        timeout: Duration::from_millis(ms),
        gemini_decisions_model: None,
        openai_decisions_model: None,
    };
    assert!(settings(0.5, 3000).validate().is_ok());
    assert!(settings(1.0, 10_000).validate().is_ok());
    for (threshold, ms) in [
        (0.0, 3000),
        (1.1, 3000),
        (f64::NAN, 3000),
        (0.5, 0),
        (0.5, 10_001),
    ] {
        assert!(settings(threshold, ms).validate().is_err());
    }
}

#[test]
fn core_config_env_vars_are_documented_in_env_example() {
    let env_example = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env.example"))
        .expect(".env.example is readable");
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let env_call_re = regex::Regex::new(
        r#"(?:env::var|required|trimmed_env|utf8_env|non_empty_env|optional_env|parse_or)\s*(?:::<[^>]+>)?\s*\(\s*"([A-Z][A-Z0-9_]+)""#,
    )
    .unwrap();

    // Internal, test-only, or direct-voice-orchestrator variables intentionally omitted from .env.example.
    let internal_or_optional: HashSet<&str> = [
        "EXPLORATION_STRATEGY_MAX_CANDIDATES",
        "EXPLORATION_STRATEGY_TEST_LANGUAGE",
        "EXPLORATION_STRUCTURED_OUTPUT",
        "GOOGLE_REDIRECT_URL",
        "LISTEN_ADDR",
        "OPENAI_TTS_FALLBACK_MODEL",
        "ORT_DYLIB_PATH",
        "RUST_LOG",
        "VOICE_ASR_MODEL",
        "VOICE_ASR_URL",
        "VOICE_MAX_SESSIONS",
        "VOICE_TTS_MODEL",
        "VOICE_TTS_URL",
        "VOICE_TTS_VOICE",
        "VOICE_TURN_MODEL",
        "VOICE_VAD_MODEL",
    ]
    .into_iter()
    .collect();

    let mut missing = Vec::new();
    for rel in [
        "config.rs",
        "config/exploration.rs",
        "config/keys.rs",
        "mail.rs",
        "observability/logging.rs",
        "observability/trace_spans/capture.rs",
    ] {
        let src = fs::read_to_string(src_dir.join(rel)).unwrap();
        for cap in env_call_re.captures_iter(&src) {
            let var = &cap[1];
            if internal_or_optional.contains(var) {
                continue;
            }
            if !env_example.contains(var) {
                missing.push(format!("{var} (referenced in src/{rel})"));
            }
        }
    }
    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "Config env vars missing from .env.example:\n{}",
        missing.join("\n")
    );
}

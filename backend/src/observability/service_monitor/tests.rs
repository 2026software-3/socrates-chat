use std::{
    collections::BTreeMap,
    convert::Infallible,
    future::pending,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Response, StatusCode, header},
    routing::get,
};
use chrono::{TimeDelta, Utc};
use futures_util::stream;
use serde_json::Value;
use sqlx::PgPool;

use crate::{
    AppState, READY_DB_TIMEOUT,
    ai::{AiError, AiProvider, AiRequest, AiStream, key_pool::KeyPool},
    auth::identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
    config::Config,
    mutex::lock,
    observability::logging::Captured,
};

use super::{
    MonitoredService,
    config::DATABASE,
    monitor::{
        EventStatus, Monitor, ProbeResult, ProbeState, ServiceFailure, Status, StatusEvent,
        Trigger, availability, load_history, record_event, run_scheduled_cycle, voice_service_name,
    },
    parse_probe_interval,
};

#[sqlx::test]
async fn probes_record_only_transitions_and_keep_the_running_state_if_storage_fails(pool: PgPool) {
    let calls = Arc::new(AtomicUsize::new(0));
    let handler = {
        let calls = calls.clone();
        move || async move {
            match calls.fetch_add(1, Ordering::Relaxed) {
                1 | 2 => pending().await,
                3 => Response::builder()
                    .status(StatusCode::TEMPORARY_REDIRECT)
                    .header(header::LOCATION, "/must-not-follow")
                    .header(header::CONTENT_LENGTH, "100000000")
                    .body(Body::from_stream(stream::pending::<
                        Result<String, Infallible>,
                    >()))
                    .unwrap(),
                _ => Response::new(Body::empty()),
            }
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let redirects = Arc::new(AtomicUsize::new(0));
    let redirected = redirects.clone();
    let server = tokio::spawn(async move {
        let app = Router::new().route("/health", get(handler)).route(
            "/must-not-follow",
            get(move || {
                redirected.fetch_add(1, Ordering::Relaxed);
                async { StatusCode::OK }
            }),
        );
        axum::serve(listener, app).await.unwrap();
    });
    let config = MonitoredService::parse(&format!(
        r#"[{{"name":"asr","label":"ASR","impact":"Voice","url":"http://{endpoint}/health"}}]"#
    ))
    .unwrap();
    let monitor = Monitor::new(&config);
    let service = &monitor.services[1];
    let results = [
        (Status::Healthy, None, 1),
        (Status::Healthy, None, 1),
        (Status::Unhealthy, Some(ServiceFailure::Timeout), 2),
        (Status::Unhealthy, Some(ServiceFailure::Non2xx), 2),
        (Status::Healthy, None, 3),
        (Status::Healthy, None, 3),
    ];
    for (index, (status, failure, expected_count)) in results.into_iter().enumerate() {
        let start = Instant::now();
        monitor.check(service, &pool, Trigger::Scheduled).await;
        let current = service.view().current;
        assert_eq!((current.status, current.failure), (status, failure));
        let events: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM service_status_events WHERE service_name = 'asr'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(events, expected_count);
        if index == 1 || index == 2 {
            // flaky-ok: 只檢查下限：探測必須等滿逾時才判定失敗；機器慢只會讓耗時更長，不會提早結束
            assert!(start.elapsed() >= READY_DB_TIMEOUT);
        }
    }
    let other_monitor = Monitor::new(&config);
    other_monitor
        .check(&other_monitor.services[1], &pool, Trigger::Scheduled)
        .await;
    let history = load_history(&pool, &["asr"], Utc::now()).await.unwrap();
    assert_eq!(history["asr"].len(), 3);
    assert_eq!(history["asr"][1].failure, Some(ServiceFailure::Timeout));
    let closed = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://127.0.0.1:1/unused")
        .unwrap();
    closed.close().await;
    monitor.check(service, &closed, Trigger::Scheduled).await;
    let rows = monitor.service_rows(&closed, 30).await;
    assert!(!rows.history_available);
    assert_eq!(rows.views[1].current.status, Status::Healthy);
    assert_eq!(calls.load(Ordering::Relaxed), 8);
    assert_eq!(redirects.load(Ordering::Relaxed), 0);
    server.abort();
}

#[sqlx::test]
async fn concurrent_writers_for_the_same_service_insert_one_event(pool: PgPool) {
    let event = StatusEvent {
        service_name: "asr".to_string(),
        status: EventStatus::Healthy,
        occurred_at: Utc::now(),
        failure: None,
    };
    tokio::try_join!(
        record_event(&pool, event.clone()),
        record_event(&pool, event)
    )
    .unwrap();
    let rows = load_history(&pool, &["asr"], Utc::now()).await.unwrap();
    assert_eq!(rows["asr"].len(), 1);
}

#[test]
fn availability_counts_only_the_known_part_of_the_window() {
    let now = Utc::now();
    let event = |status, hours| StatusEvent {
        service_name: "asr".to_string(),
        status,
        occurred_at: now - TimeDelta::hours(hours),
        failure: None,
    };
    let events = [
        event(EventStatus::Healthy, 3),
        event(EventStatus::Unhealthy, 1),
    ];
    assert_eq!(
        availability(&events, now - TimeDelta::hours(4), now),
        Some(2.0 / 3.0)
    );
    assert_eq!(
        availability(&events, now - TimeDelta::hours(2), now),
        Some(0.5)
    );
    assert_eq!(availability(&[], now - TimeDelta::hours(4), now), None);
}

fn failed() -> ProbeResult {
    ProbeResult {
        failure: Some(ServiceFailure::Timeout),
        response_time_ms: None,
    }
}

#[test]
fn unhealthy_state_starts_at_the_first_failed_probe() {
    let t0 = Utc::now();
    let mut state = ProbeState::default();
    state.observe(failed(), t0, Trigger::Scheduled);
    state.observe(failed(), t0 + TimeDelta::seconds(30), Trigger::Scheduled);
    assert_eq!(state.current.status, Status::Unhealthy);
    assert_eq!(state.current.status_since, Some(t0));
    assert_eq!(state.event("asr").unwrap().occurred_at, t0);
}

#[test]
fn manual_failures_do_not_count_toward_the_consecutive_failure_rule() {
    let t0 = Utc::now();
    let mut state = ProbeState::default();
    state.observe(failed(), t0, Trigger::Scheduled);
    state.observe(failed(), t0 + TimeDelta::seconds(10), Trigger::Manual);
    state.observe(failed(), t0 + TimeDelta::seconds(20), Trigger::Manual);
    assert_eq!(state.current.status, Status::NoData);
    state.observe(failed(), t0 + TimeDelta::seconds(30), Trigger::Scheduled);
    assert_eq!(state.current.status, Status::Unhealthy);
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

#[sqlx::test]
async fn database_outage_is_recorded_once_the_database_returns(pool: PgPool) {
    let monitor = Monitor::new(&[]);
    let service = &monitor.services[0];
    monitor.check(service, &pool, Trigger::Scheduled).await;
    let down = sqlx::postgres::PgPoolOptions::new()
        // flaky-ok: 連到 127.0.0.1:1 會立即被拒絕，逾時只是上限，機器快慢不改變結果
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://x:x@127.0.0.1:1/x")
        .unwrap();
    for _ in 0..2 {
        monitor.check(service, &down, Trigger::Scheduled).await;
    }
    assert_eq!(service.view().current.status, Status::Unhealthy);
    monitor.check(service, &pool, Trigger::Scheduled).await;
    monitor.check(service, &pool, Trigger::Scheduled).await;
    let statuses: Vec<String> = sqlx::query_scalar(
        "SELECT status FROM service_status_events WHERE service_name = 'database' ORDER BY occurred_at, id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(statuses, ["healthy", "unhealthy", "healthy"]);
    assert!(lock(&service.outbox).is_empty());
}

#[tokio::test]
async fn scheduled_cycle_shares_trace_across_probes_and_records_background_job_metrics() {
    struct DummyId;
    #[async_trait::async_trait]
    impl IdentityProvider for DummyId {
        async fn start(&self) -> Result<AuthRequest, IdentityError> {
            Ok(AuthRequest {
                url: String::new(),
                state: String::new(),
                nonce: String::new(),
                pkce_verifier: String::new(),
            })
        }
        async fn finish(&self, _: &str, _: &str, _: &str) -> Result<Identity, IdentityError> {
            Err(IdentityError)
        }
    }

    struct DummyAi;
    #[async_trait::async_trait]
    impl AiProvider for DummyAi {
        async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
            Err(AiError::unclassified())
        }
    }

    let captured = Captured::default();
    let subscriber = crate::observability::logging::json_subscriber()
        .with_env_filter(crate::observability::logging::env_filter(Some("info")))
        .with_writer(captured.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let received = Arc::new(StdMutex::new(BTreeMap::<String, String>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = {
        let received = Arc::clone(&received);
        tokio::spawn(async move {
            let record = |name: &'static str, received: Arc<StdMutex<BTreeMap<String, String>>>| {
                move |headers: HeaderMap| async move {
                    if let Some(tp) = headers
                        .get(crate::observability::telemetry::TRACEPARENT_HEADER)
                        .and_then(|v| v.to_str().ok())
                    {
                        received
                            .lock()
                            .unwrap()
                            .insert(name.to_string(), tp.to_string());
                    }
                    StatusCode::OK
                }
            };
            let app = Router::new()
                .route("/a", get(record("svc-a", Arc::clone(&received))))
                .route("/b", get(record("svc-b", received)));
            axum::serve(listener, app).await.unwrap();
        })
    };

    let monitored_services = MonitoredService::parse(&format!(
        r#"[
            {{"name":"svc-a","label":"A","impact":"Voice","url":"http://{endpoint}/a"}},
            {{"name":"svc-b","label":"B","impact":"Voice","url":"http://{endpoint}/b"}}
        ]"#
    ))
    .unwrap();

    let closed_pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://unused@127.0.0.1:1/unused")
        .unwrap();
    closed_pool.close().await;

    let config = Config {
        exploration_shadow: false,
        exploration_dynamic_experiment: false,
        exploration_view_enabled: false,
        exploration_parameters: Default::default(),
        exploration_strategy: None,
        exploration_strategy_ab: None,
        exploration_active_classrooms: Vec::new(),
        exploration_dynamic_all: false,
        exploration_ledger_model: None,
        database_url: String::new(),
        app_base_url: "https://app.test".into(),
        google_client_id: "c".into(),
        google_client_secret: "s".into(),
        google_redirect_url: "https://app.test/cb".into(),
        google_translation_api_key: None,
        summary_translation_retry_secs: None,
        google_books_api_key: None,
        brave_book_search_key: None,
        book_embeddings: None,
        book_digests: None,
        book_search_fallback: Default::default(),
        book_recommendation_diagnostics_dir: None,
        book_proposal_mode: Default::default(),
        book_lookup_mode: Default::default(),
        book_verification_cache_ttl: None,
        admin_emails: vec![],
        admin_initial_password: None,
        cookie_secure: true,
        listen_addr: "127.0.0.1:0".into(),
        trusted_proxies: vec![],
        login_rate_burst: 10,
        login_rate_replenish: Duration::from_secs(1),
        ai_usage_max: 10,
        api_limits: crate::api_limit::ApiLimits::default(),
        ai_usage_window: Duration::from_secs(60),
        frontend_dir: None,
        openai_keys: Arc::new(KeyPool::empty()),
        openai_model: "m".into(),
        openai_fallback_models: vec![],
        openai_reasoning_effort: None,
        openai_base_url: "http://127.0.0.1:1".into(),
        openai_stt_base_url: None,
        openai_tts_base_url: None,
        openai_stt_model: None,
        openai_tts_model: None,
        openai_tts_voice: "alloy".into(),
        openai_tts_fallback_model: None,
        voice_direct: crate::voice::orchestrator::DirectVoiceConfig::default(),
        cascade_realtime_url: None,
        cascade_llm_token: None,
        cascade_max_sessions: None,
        internal_listen_addr: None,
        wrap_up_turn: 3,
        max_turns: 5,
        off_topic: None,
        language_guard: crate::ai::lang_check::GuardSettings::default(),
        ai_first_token_timeout: Duration::from_secs(1),
        ai_total_timeout: Duration::from_secs(3),
        argument_tree_timeout: Duration::from_secs(1),
        request_timeout: Duration::from_secs(5),
        demo_mode: false,
        smtp: None,
        teacher_key_cipher: None,
        classroom_ai_routing: false,
        monitored_services,
        service_probe_interval: Duration::from_secs(30),
        database_max_connections: 1,
        metrics_token: None,
        trace_capture: crate::observability::trace_spans::CaptureConfig::default(),
    };
    let state = AppState::new(closed_pool, config, Arc::new(DummyId), Arc::new(DummyAi));

    run_scheduled_cycle(&state).await;

    let cycle_trace_id = {
        let headers = received.lock().unwrap();
        let tp_a: Vec<&str> = headers["svc-a"].split('-').collect();
        let tp_b: Vec<&str> = headers["svc-b"].split('-').collect();
        assert_eq!(tp_a.len(), 4);
        assert_eq!(tp_b.len(), 4);
        assert_eq!(
            tp_a[1], tp_b[1],
            "probes in the same scheduled cycle must share one trace_id"
        );
        assert_ne!(
            tp_a[2], tp_b[2],
            "each service probe must have its own child span_id"
        );
        tp_a[1].to_owned()
    };

    let out = captured.text();
    let warn_entry: Value = out
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|e| e["fields"]["message"] == "service status event write failed")
        .expect("expected DB write warning inside cycle");
    assert_eq!(warn_entry["span"]["component"], "background_job");
    assert_eq!(warn_entry["span"]["operation"], "service_monitor_cycle");
    assert_eq!(warn_entry["span"]["trace_id"], cycle_trace_id);
    assert!(warn_entry["fields"]["service"].is_string());

    let mut ok_monitor =
        Monitor::with_metrics(&state.config.monitored_services, state.metrics.clone());
    ok_monitor.services.retain(|s| s.name != DATABASE);
    let mut ok_state = state.clone();
    ok_state.service_monitor = Arc::new(ok_monitor);
    run_scheduled_cycle(&ok_state).await;
    server.abort();

    let headers_after = received.lock().unwrap();
    let tp_a_2: Vec<&str> = headers_after["svc-a"].split('-').collect();
    assert_ne!(
        tp_a_2[1], cycle_trace_id,
        "each scheduled cycle must start a fresh trace_id"
    );

    let prom = state.metrics.render(&state);
    assert!(prom.contains(
        "socrates_background_jobs_total{job=\"service_monitor\",outcome=\"degraded\"} 1"
    ));
    assert!(
        prom.contains("socrates_background_jobs_total{job=\"service_monitor\",outcome=\"ok\"} 1")
    );
    assert!(prom.contains("socrates_background_jobs_in_flight{job=\"service_monitor\"} 0"));
    assert!(
        prom.contains("socrates_background_job_duration_seconds_count{job=\"service_monitor\"} 2")
    );
    assert!(prom.contains("socrates_service_probes_total{service=\"svc-a\",outcome=\"ok\"} 2"));
    assert!(prom.contains("socrates_service_probes_total{service=\"svc-b\",outcome=\"ok\"} 2"));
    assert!(prom.contains(
        "socrates_service_probes_total{service=\"database\",outcome=\"connection_failed\"} 1"
    ));
}

#[test]
fn summary_includes_voice_nodes_and_deduplicates_matching_targets() {
    let config = MonitoredService::parse(
        r#"[{"name":"asr","label":"ASR","impact":"Voice","url":"http://100.64.0.1:8101/openapi.json"}]"#,
    )
    .unwrap();
    let monitor = Monitor::new(&config);
    let now = Utc::now();
    let node_id = uuid::Uuid::new_v4();
    let service_id = uuid::Uuid::new_v4();
    monitor.sync_voice(
        &[crate::voice::nodes::Node {
            id: crate::voice::nodes::NodeId::Db(node_id),
            name: "Voice A".into(),
            realtime_url: "ws://100.64.0.2:8110/v1/realtime".into(),
            max_sessions: Some(4),
            status: crate::voice::nodes::NodeStatus::Active,
        }],
        &[crate::voice::service_nodes::ServiceNode {
            id: crate::voice::nodes::NodeId::Db(service_id),
            kind: crate::voice::service_nodes::Kind::Asr,
            name: "ASR 1".into(),
            url: "http://100.64.0.1:8101/v1".into(),
            status: crate::voice::nodes::NodeStatus::Active,
            token: None,
        }],
        false,
    );
    // 兩個語音節點都在檢查中；原本設定的 asr 與 voice-service 同目標，應被去重。
    let initial = monitor.summary();
    assert_eq!(initial.total, 2);
    assert_eq!(initial.unknown, 2);
    assert_eq!(initial.unhealthy, 0);

    // 讓 voice-node 連續失敗 2 次 -> unhealthy
    let voice = monitor.voice_services();
    let voice_node = voice
        .iter()
        .find(|s| s.name == voice_service_name(crate::voice::nodes::NodeId::Db(node_id)))
        .unwrap();
    lock(&voice_node.state).observe(failed(), now, Trigger::Scheduled);
    lock(&voice_node.state).observe(failed(), now + TimeDelta::seconds(10), Trigger::Scheduled);

    let after = monitor.summary();
    assert_eq!(after.total, 2);
    assert_eq!(after.unhealthy, 1);
    assert_eq!(after.unknown, 1);
}

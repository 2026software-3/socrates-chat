use crate::common;

use axum::{Router, http::StatusCode, routing::get as route_get};
use common::*;
use serde_json::json;
use socrates_chat_backend::{
    observability::diagnostics, observability::service_monitor::MonitoredService,
};
use sqlx::PgPool;

const LIST: &str = "/api/admin/services";
const CHECK: &str = "/api/admin/services/check";

#[sqlx::test]
async fn only_admins_can_list_or_check_and_default_is_database(pool: PgPool) {
    let app = test_app(pool);
    let actors = seed_actors(&app).await;
    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(actors.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.student.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(send(&app, get(LIST, cookie)).await.status(), expected);
        assert_eq!(
            send(
                &app,
                json_req("POST", CHECK, cookie, Some(json!({"name": "database"})))
            )
            .await
            .status(),
            expected
        );
    }
    let response = send(&app, get(LIST, Some(&actors.admin))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["services"].as_array().unwrap().len(), 1);
    assert_eq!(body["services"][0]["name"], "database");
    assert_eq!(body["history_available"], true);
}

#[sqlx::test]
async fn manual_check_hides_credentials_and_rate_limits_and_history_can_fail(pool: PgPool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let fake = Router::new().route(
            "/health",
            route_get(|headers: axum::http::HeaderMap| async move {
                assert!(headers.get("authorization").is_none());
                assert!(headers.get("cookie").is_none());
                StatusCode::NO_CONTENT
            }),
        );
        axum::serve(listener, fake).await.unwrap();
    });
    let mut config = test_config();
    config.monitored_services = MonitoredService::parse(
        &json!([{
            "name": "tts", "label": "TTS", "impact": "Voice",
            "url": format!("http://probe-user:probe-secret@{addr}/health?token=probe-token")
        }])
        .to_string(),
    )
    .unwrap();
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let actors = seed_actors(&app).await;
    let check = || {
        json_req(
            "POST",
            CHECK,
            Some(&actors.admin),
            Some(json!({"name": "tts"})),
        )
    };
    let response = send(&app, check()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let row = json_body(response).await;
    assert_eq!(row["status"], "healthy");
    assert_eq!(row["target"], format!("{addr}/health"));
    assert!(row["response_time_ms"].is_number());
    assert_eq!(
        send(&app, check()).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );

    sqlx::query("INSERT INTO service_status_events (service_name, status, occurred_at, failure) VALUES ('tts', 'unhealthy', now() - interval '31 days', 'timeout')")
        .execute(&pool).await.unwrap();
    let body = json_body(send(&app, get(LIST, Some(&actors.admin))).await).await;
    let tts = body["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "tts")
        .unwrap();
    assert_eq!(tts["recent_events"].as_array().unwrap().len(), 1);
    assert!(tts["availability"].is_number());
    diagnostics::purge_expired(&pool).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM service_status_events")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );

    sqlx::query("DROP TABLE service_status_events")
        .execute(&pool)
        .await
        .unwrap();
    let body = json_body(send(&app, get(LIST, Some(&actors.admin))).await).await;
    assert_eq!(body["history_available"], false);
    assert!(
        body["services"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "tts" && row["status"] == "healthy")
    );
    server.abort();
}

#[test]
fn config_errors_point_to_the_item_without_echoing_url_credentials() {
    let duplicated = json!([
        {"name": "asr", "label": "ASR", "impact": "Voice", "url": "http://asr/health"},
        {"name": "asr", "label": "ASR", "impact": "Voice", "url": "http://user:secret@asr/health"}
    ]);
    let malformed = json!([
        {"name": "asr", "label": "ASR", "impact": "Voice", "url": "ftp://user:secret@asr/health"}
    ]);
    for (input, index) in [(duplicated, 1), (malformed, 0)] {
        let error = MonitoredService::parse(&input.to_string())
            .unwrap_err()
            .to_string();
        assert!(error.contains(&format!("MONITORED_SERVICES[{index}]")));
        assert!(!error.contains("secret"));
    }
}

#[sqlx::test]
async fn probes_record_only_transitions_and_keep_the_running_state_if_storage_fails(pool: PgPool) {
    use std::{
        convert::Infallible,
        future::pending,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Instant,
    };

    use axum::{
        body::Body,
        http::{Response, header},
    };
    use chrono::Utc;
    use futures_util::stream;
    use socrates_chat_backend::observability::service_monitor::{
        Monitor, PROBE_TIMEOUT, ServiceFailure, Status, Trigger, load_history,
    };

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
        let app = Router::new().route("/health", route_get(handler)).route(
            "/must-not-follow",
            route_get(move || {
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
        monitor.check_at(1, &pool, Trigger::Scheduled).await;
        let current = monitor.service_current_at(1);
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
            assert!(start.elapsed() >= PROBE_TIMEOUT);
        }
    }
    let other_monitor = Monitor::new(&config);
    other_monitor.check_at(1, &pool, Trigger::Scheduled).await;
    let history = load_history(&pool, &["asr"], Utc::now()).await.unwrap();
    assert_eq!(history["asr"].len(), 3);
    assert_eq!(history["asr"][1].failure, Some(ServiceFailure::Timeout));
    let closed = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://127.0.0.1:1/unused")
        .unwrap();
    closed.close().await;
    monitor.check_at(1, &closed, Trigger::Scheduled).await;
    let (history_available, statuses) = monitor.service_rows_status(&closed, 30).await;
    assert!(!history_available);
    assert_eq!(statuses[1], Status::Healthy);
    assert_eq!(calls.load(Ordering::Relaxed), 8);
    assert_eq!(redirects.load(Ordering::Relaxed), 0);
    server.abort();
}

#[sqlx::test]
async fn concurrent_writers_for_the_same_service_insert_one_event(pool: PgPool) {
    use chrono::Utc;
    use socrates_chat_backend::observability::service_monitor::{
        EventStatus, StatusEvent, load_history, record_event,
    };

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
    use chrono::{TimeDelta, Utc};
    use socrates_chat_backend::observability::service_monitor::{
        EventStatus, StatusEvent, availability,
    };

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

fn failed_probe_result() -> socrates_chat_backend::observability::service_monitor::ProbeResult {
    socrates_chat_backend::observability::service_monitor::ProbeResult {
        failure: Some(
            socrates_chat_backend::observability::service_monitor::ServiceFailure::Timeout,
        ),
        response_time_ms: None,
    }
}

#[test]
fn unhealthy_state_starts_at_the_first_failed_probe() {
    use chrono::{TimeDelta, Utc};
    use socrates_chat_backend::observability::service_monitor::{ProbeState, Status, Trigger};

    let t0 = Utc::now();
    let mut state = ProbeState::default();
    state.observe(failed_probe_result(), t0, Trigger::Scheduled);
    state.observe(
        failed_probe_result(),
        t0 + TimeDelta::seconds(30),
        Trigger::Scheduled,
    );
    assert_eq!(state.current.status, Status::Unhealthy);
    assert_eq!(state.current.status_since, Some(t0));
    assert_eq!(state.event("asr").unwrap().occurred_at, t0);
}

#[test]
fn manual_failures_do_not_count_toward_the_consecutive_failure_rule() {
    use chrono::{TimeDelta, Utc};
    use socrates_chat_backend::observability::service_monitor::{ProbeState, Status, Trigger};

    let t0 = Utc::now();
    let mut state = ProbeState::default();
    state.observe(failed_probe_result(), t0, Trigger::Scheduled);
    state.observe(
        failed_probe_result(),
        t0 + TimeDelta::seconds(10),
        Trigger::Manual,
    );
    state.observe(
        failed_probe_result(),
        t0 + TimeDelta::seconds(20),
        Trigger::Manual,
    );
    assert_eq!(state.current.status, Status::NoData);
    state.observe(
        failed_probe_result(),
        t0 + TimeDelta::seconds(30),
        Trigger::Scheduled,
    );
    assert_eq!(state.current.status, Status::Unhealthy);
}

#[sqlx::test]
async fn database_outage_is_recorded_once_the_database_returns(pool: PgPool) {
    use std::time::Duration;

    use socrates_chat_backend::observability::service_monitor::{Monitor, Status, Trigger};

    let monitor = Monitor::new(&[]);
    monitor.check_at(0, &pool, Trigger::Scheduled).await;
    let down = sqlx::postgres::PgPoolOptions::new()
        // flaky-ok: 連到 127.0.0.1:1 會立即被拒絕，逾時只是上限，機器快慢不改變結果
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://x:x@127.0.0.1:1/x")
        .unwrap();
    for _ in 0..2 {
        monitor.check_at(0, &down, Trigger::Scheduled).await;
    }
    assert_eq!(monitor.service_current_at(0).status, Status::Unhealthy);
    monitor.check_at(0, &pool, Trigger::Scheduled).await;
    monitor.check_at(0, &pool, Trigger::Scheduled).await;
    let statuses: Vec<String> = sqlx::query_scalar(
        "SELECT status FROM service_status_events WHERE service_name = 'database' ORDER BY occurred_at, id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(statuses, ["healthy", "unhealthy", "healthy"]);
    assert!(monitor.service_outbox_empty_at(0));
}

#[tokio::test]
async fn scheduled_cycle_shares_trace_across_probes_and_records_background_job_metrics() {
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex as StdMutex},
    };

    use axum::http::HeaderMap;
    use serde_json::Value;
    use socrates_chat_backend::{
        AppState,
        observability::{
            logging,
            service_monitor::{Monitor, run_scheduled_cycle},
            telemetry,
        },
    };

    let (captured, _guard) = crate::logs::capture(|writer| {
        logging::json_subscriber()
            .with_env_filter(logging::env_filter(Some("info")))
            .with_writer(writer)
            .finish()
    });

    let received = Arc::new(StdMutex::new(BTreeMap::<String, String>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = {
        let received = Arc::clone(&received);
        tokio::spawn(async move {
            let record = |name: &'static str, received: Arc<StdMutex<BTreeMap<String, String>>>| {
                move |headers: HeaderMap| async move {
                    if let Some(tp) = headers
                        .get(telemetry::TRACEPARENT_HEADER)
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
                .route("/a", route_get(record("svc-a", Arc::clone(&received))))
                .route("/b", route_get(record("svc-b", received)));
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

    let mut config = test_config();
    config.monitored_services = monitored_services;
    let state = AppState::new(
        closed_pool,
        config,
        Arc::new(FakeIdentity),
        FakeAi::with(vec![]),
    );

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
        Monitor::with_metrics(&state.config.monitored_services, state.metrics_arc());
    ok_monitor.retain_non_database();
    let ok_state = state.clone().with_service_monitor(Arc::new(ok_monitor));
    run_scheduled_cycle(&ok_state).await;
    server.abort();

    let headers_after = received.lock().unwrap();
    let tp_a_2: Vec<&str> = headers_after["svc-a"].split('-').collect();
    assert_ne!(
        tp_a_2[1], cycle_trace_id,
        "each scheduled cycle must start a fresh trace_id"
    );

    let prom = state.metrics().render(&state);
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
    use chrono::{TimeDelta, Utc};
    use socrates_chat_backend::observability::service_monitor::{
        Monitor, Trigger, voice_service_name,
    };

    let config = MonitoredService::parse(
        r#"[{"name":"asr","label":"ASR","impact":"Voice","url":"http://100.64.0.1:8101/openapi.json"}]"#,
    )
    .unwrap();
    let monitor = Monitor::new(&config);
    let now = Utc::now();
    let node_id = uuid::Uuid::new_v4();
    let service_id = uuid::Uuid::new_v4();
    monitor.sync_voice(
        &[socrates_chat_backend::voice::nodes::Node {
            id: socrates_chat_backend::voice::nodes::NodeId::Db(node_id),
            name: "Voice A".into(),
            realtime_url: "ws://100.64.0.2:8110/v1/realtime".into(),
            max_sessions: Some(4),
            status: socrates_chat_backend::voice::nodes::NodeStatus::Active,
        }],
        &[socrates_chat_backend::voice::service_nodes::ServiceNode {
            id: socrates_chat_backend::voice::nodes::NodeId::Db(service_id),
            kind: socrates_chat_backend::voice::service_nodes::Kind::Asr,
            name: "ASR 1".into(),
            url: "http://100.64.0.1:8101/v1".into(),
            status: socrates_chat_backend::voice::nodes::NodeStatus::Active,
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
    let target = voice_service_name(socrates_chat_backend::voice::nodes::NodeId::Db(node_id));
    monitor.observe_voice_service(&target, failed_probe_result(), now, Trigger::Scheduled);
    monitor.observe_voice_service(
        &target,
        failed_probe_result(),
        now + TimeDelta::seconds(10),
        Trigger::Scheduled,
    );

    let after = monitor.summary();
    assert_eq!(after.total, 2);
    assert_eq!(after.unhealthy, 1);
    assert_eq!(after.unknown, 1);
}

use crate::{common, logs};

use std::time::Duration;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::*;
use serde_json::Value;
use socrates_chat_backend::{config::Config, observability::logging, observability::telemetry};
use sqlx::postgres::PgPoolOptions;

const METRICS_SECRET: &str = "synthetic-metrics-bearer-token-9876543210";
const UNTRUSTED_ORIGIN: &str = "https://evil-secret-origin-12345.example";

#[tokio::test]
async fn structured_logs_record_trace_tree_levels_and_never_leak_secrets() {
    let (logs, _guard) = logs::capture(|writer| {
        logging::json_subscriber()
            .with_writer(writer)
            .with_env_filter(logging::env_filter(Some("info")))
    });

    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://unused@127.0.0.1:1/unused")
        .unwrap();
    let config = Config {
        metrics_token: Some(METRICS_SECRET.into()),
        request_timeout: Duration::from_secs(10),
        ..test_config()
    };
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config);

    let upstream_trace = "abcdef0123456789abcdef0123456789";
    let upstream_parent = "1122334455667788";

    let ok_res = send(
        &app,
        Request::get("/health")
            .header(
                telemetry::TRACEPARENT_HEADER,
                format!("00-{upstream_trace}-{upstream_parent}-01"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(ok_res.status(), StatusCode::OK);

    let missing_res = send(
        &app,
        Request::get("/api/nonexistent/alice@example.com")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(missing_res.status(), StatusCode::NOT_FOUND);

    let csrf_res = send(
        &app,
        Request::post("/api/conversations")
            .header(header::ORIGIN, UNTRUSTED_ORIGIN)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(csrf_res.status(), StatusCode::FORBIDDEN);
    assert!(
        csrf_res
            .headers()
            .contains_key(telemetry::TRACEPARENT_HEADER)
    );

    let metrics_res = send(
        &app,
        Request::get("/api/admin/metrics")
            .header(header::AUTHORIZATION, format!("Bearer {METRICS_SECRET}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(metrics_res.status(), StatusCode::OK);

    let ready_res = send(
        &app,
        Request::get("/ready")
            .header(
                telemetry::TRACEPARENT_HEADER,
                format!("00-{upstream_trace}-{upstream_parent}-01"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(ready_res.status(), StatusCode::SERVICE_UNAVAILABLE);

    let output = logs.text();
    assert!(!output.contains("alice@example.com"));
    assert!(!output.contains(UNTRUSTED_ORIGIN));
    assert!(!output.contains(METRICS_SECRET));

    let entries: Vec<Value> = output
        .lines()
        .map(|l| serde_json::from_str(l).expect("every line must be valid JSON"))
        .collect();

    let health_log = entries
        .iter()
        .find(|e| {
            e["fields"]["message"] == "request completed" && e["fields"]["route"] == "/health"
        })
        .expect("health request log");
    assert_eq!(health_log["level"], "INFO");
    assert_eq!(health_log["fields"]["trace_id"], upstream_trace);
    assert_eq!(health_log["span"]["trace_id"], upstream_trace);
    assert_eq!(health_log["span"]["parent_span_id"], upstream_parent);
    assert!(health_log["fields"]["span_id"].is_string());

    let missing_log = entries
        .iter()
        .find(|e| e["fields"]["message"] == "request completed" && e["fields"]["status"] == 404)
        .expect("404 request log");
    assert_eq!(missing_log["level"], "WARN");
    assert_eq!(missing_log["fields"]["route"], "<fallback>");
    assert_eq!(missing_log["fields"]["error_code"], "not_found");

    let csrf_warn = entries
        .iter()
        .find(|e| e["fields"]["message"] == "csrf origin rejected")
        .expect("csrf warning log");
    assert_eq!(csrf_warn["level"], "WARN");

    let ready_log = entries
        .iter()
        .find(|e| e["fields"]["message"] == "request completed" && e["fields"]["route"] == "/ready")
        .expect("ready 503 request log");
    assert_eq!(ready_log["level"], "ERROR");
    assert_eq!(ready_log["fields"]["status"], 503);
    assert_eq!(ready_log["fields"]["error_code"], "database_unavailable");
    assert_eq!(ready_log["fields"]["trace_id"], upstream_trace);

    const PANIC_SECRET: &str = "TOP-SECRET-PANIC-PAYLOAD-987654321";
    logging::install_panic_hook();
    logging::install_panic_hook();
    let panicked = std::panic::catch_unwind(|| {
        panic!("{PANIC_SECRET}");
    });
    assert!(panicked.is_err());

    let output_after_panic = logs.text();
    assert!(!output_after_panic.contains(PANIC_SECRET));
    let panic_entries: Vec<Value> = output_after_panic
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("valid JSON"))
        .filter(|e| e["fields"]["message"] == "panic occurred")
        .collect();
    assert_eq!(
        panic_entries.len(),
        1,
        "install_panic_hook must be idempotent"
    );
    assert_eq!(panic_entries[0]["level"], "ERROR");
    assert!(panic_entries[0]["fields"]["file"].is_string());
    assert!(panic_entries[0]["fields"]["line"].is_u64());
    assert!(panic_entries[0]["fields"]["column"].is_u64());
    assert!(panic_entries[0]["fields"]["thread"].is_string());
}

#[test]
fn successful_ready_probes_are_not_logged() {
    use socrates_chat_backend::observability::access_log::is_quiet_probe;

    assert!(is_quiet_probe("/ready", 200));
    assert!(!is_quiet_probe("/ready", 503));
    assert!(!is_quiet_probe("/health", 200));
    assert!(!is_quiet_probe("/api/conversations/{id}", 200));
}

#[test]
fn record_uses_severity_matching_outcome_and_includes_trace_fields() {
    use axum::http::Method;
    use socrates_chat_backend::observability::access_log::{RequestLogEntry, record};

    let (captured, _guard) = logs::capture(|writer| {
        logging::json_subscriber()
            .with_env_filter(logging::env_filter(Some("info")))
            .with_writer(writer)
            .finish()
    });
    let span = tracing::info_span!("http_request");

    for (status, error_code) in [
        (200, None),
        (404, Some("not_found")),
        (500, Some("internal")),
        (200, Some("ai_unavailable")),
    ] {
        record(
            &span,
            &RequestLogEntry {
                request_id: "req-1".into(),
                trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".into(),
                span_id: "00f067aa0ba902b7".into(),
                method: Method::GET,
                route: "/api/test".into(),
                status,
                duration_ms: 12,
                error_code,
                dynamic_error_code: None,
            },
        );
    }

    let out = captured.text();
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["level"], "INFO");
    assert_eq!(lines[1]["level"], "WARN");
    assert_eq!(lines[2]["level"], "ERROR");
    assert_eq!(lines[3]["level"], "WARN");
    for line in &lines {
        assert_eq!(
            line["fields"]["trace_id"],
            "4bf92f3577b34da6a3ce929d0e0e4736"
        );
        assert_eq!(line["fields"]["span_id"], "00f067aa0ba902b7");
    }
}

#[test]
fn request_guard_records_abort_only_when_dropped_without_disarm() {
    use std::{sync::Arc, time::Instant};

    use axum::http::Method;
    use socrates_chat_backend::observability::{
        access_log::{RequestGuard, RequestLogEntry},
        metrics::Metrics,
    };

    let (captured, _guard) = logs::capture(|writer| {
        logging::json_subscriber()
            .with_env_filter(logging::env_filter(Some("info")))
            .with_writer(writer)
            .finish()
    });

    let metrics = Arc::new(Metrics::new());
    let span = tracing::info_span!("http_request");
    let make_entry = |route: &'static str| RequestLogEntry {
        request_id: "req-guard".into(),
        trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".into(),
        span_id: "00f067aa0ba902b7".into(),
        method: Method::POST,
        route: route.into(),
        status: 0,
        duration_ms: 0,
        error_code: None,
        dynamic_error_code: None,
    };

    let g_ok = RequestGuard::new(
        span.clone(),
        Instant::now(),
        make_entry("/api/ok"),
        &metrics,
    );
    let (in_flight, entry) = g_ok.disarm();
    assert_eq!(entry.route.as_str(), "/api/ok");
    drop(in_flight);

    {
        let _g_aborted = RequestGuard::new(
            span.clone(),
            Instant::now(),
            make_entry("/api/aborted"),
            &metrics,
        );
    }

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _g_panicked =
            RequestGuard::new(span, Instant::now(), make_entry("/api/panicked"), &metrics);
        panic!("SECRET-GUARD-PANIC-PAYLOAD");
    }));
    assert!(panicked.is_err());

    let out = captured.text();
    assert!(!out.contains("SECRET-GUARD-PANIC-PAYLOAD"));
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["level"], "WARN");
    assert_eq!(lines[0]["fields"]["message"], "request aborted");
    assert_eq!(lines[0]["fields"]["reason"], "client_disconnected");
    assert_eq!(lines[0]["fields"]["route"], "/api/aborted");
    assert_eq!(lines[0]["fields"]["method"], "POST");
    assert_eq!(
        lines[0]["fields"]["trace_id"],
        "4bf92f3577b34da6a3ce929d0e0e4736"
    );
    assert_eq!(lines[0]["fields"]["span_id"], "00f067aa0ba902b7");
    assert!(lines[0]["fields"]["duration_ms"].is_u64());

    assert_eq!(lines[1]["level"], "ERROR");
    assert_eq!(lines[1]["fields"]["message"], "request aborted");
    assert_eq!(lines[1]["fields"]["reason"], "panic");
    assert_eq!(lines[1]["fields"]["route"], "/api/panicked");

    let prom = metrics.render_recorded();
    assert!(prom.contains("socrates_http_requests_in_flight 0"));
    assert!(prom.contains(
        "socrates_http_requests_aborted_total{method=\"POST\",route=\"/api/aborted\"} 1"
    ));
    assert!(prom.contains(
        "socrates_http_requests_aborted_total{method=\"POST\",route=\"/api/panicked\"} 1"
    ));
    assert!(!prom.contains("route=\"/api/ok\""));
}

#[test]
fn span_close_events_emit_busy_and_idle_timing_for_bottleneck_analysis() {
    let (captured, _guard) = logs::capture(|writer| {
        logging::json_subscriber()
            .with_span_events(logging::parse_span_events(Some("close")).unwrap())
            .with_env_filter(logging::env_filter(Some("info")))
            .with_writer(writer)
            .finish()
    });
    {
        let span = tracing::info_span!("component", component = "ai", operation = "chat_reply");
        let _enter = span.enter();
    }
    let out = captured.text();
    let entry: Value = serde_json::from_str(out.lines().next().expect("span close log")).unwrap();
    assert_eq!(entry["fields"]["message"], "close");
    assert!(entry["fields"]["time.busy"].is_string());
    assert!(entry["fields"]["time.idle"].is_string());
    assert_eq!(entry["span"]["component"], "ai");
    assert_eq!(entry["span"]["operation"], "chat_reply");
}

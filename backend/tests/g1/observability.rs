use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::*;
use socrates_chat_backend::{
    config::Config, observability::metrics::PROMETHEUS_CONTENT_TYPE, observability::telemetry,
    openapi,
};
use sqlx::postgres::PgPoolOptions;

const METRICS_SECRET: &str = "synthetic-metrics-bearer-token-9876543210";
const UNTRUSTED_ORIGIN: &str = "https://evil-secret-origin-12345.example";

fn lazy_app(metrics_token: Option<&str>) -> axum::Router {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://unused@127.0.0.1:1/unused")
        .unwrap();
    let config = Config {
        metrics_token: metrics_token.map(str::to_owned),
        ..test_config()
    };
    test_app_with_config(pool, FakeAi::with(vec![]), config)
}

#[tokio::test]
async fn traceparent_is_generated_propagated_and_validated_on_responses() {
    let app = lazy_app(None);

    let res = send(&app, Request::get("/health").body(Body::empty()).unwrap()).await;
    assert_eq!(res.status(), StatusCode::OK);
    let rid = res.headers()[telemetry::REQUEST_ID_HEADER]
        .to_str()
        .unwrap();
    assert!(uuid::Uuid::parse_str(rid).is_ok());
    let tp = res.headers()[telemetry::TRACEPARENT_HEADER]
        .to_str()
        .unwrap();
    let parts: Vec<&str> = tp.split('-').collect();
    assert_eq!(parts.len(), 4);
    assert_eq!(parts[0], "00");
    assert_eq!(parts[1].len(), 32);
    assert_eq!(parts[2].len(), 16);
    assert_eq!(parts[3], "01");

    let upstream_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
    let upstream_parent = "00f067aa0ba902b7";
    let incoming = format!("00-{upstream_trace}-{upstream_parent}-00");
    let res = send(
        &app,
        Request::get("/health")
            .header(telemetry::TRACEPARENT_HEADER, &incoming)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let echoed = res.headers()[telemetry::TRACEPARENT_HEADER]
        .to_str()
        .unwrap();
    let parts: Vec<&str> = echoed.split('-').collect();
    assert_eq!(parts[0], "00");
    assert_eq!(parts[1], upstream_trace);
    assert_ne!(parts[2], upstream_parent);
    assert_eq!(parts[3], "00");

    for bad in [
        "invalid",
        "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
        "ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
        "00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01",
    ] {
        let res = send(
            &app,
            Request::get("/health")
                .header(telemetry::TRACEPARENT_HEADER, bad)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        let generated = res.headers()[telemetry::TRACEPARENT_HEADER]
            .to_str()
            .unwrap();
        assert_ne!(generated, bad);
        assert!(generated.starts_with("00-"));
    }
}

#[tokio::test]
async fn metrics_endpoint_enforces_auth_and_exposes_prometheus_metrics() {
    let no_token_app = lazy_app(None);
    let res = send(
        &no_token_app,
        Request::get("/api/admin/metrics")
            .header(header::AUTHORIZATION, format!("Bearer {METRICS_SECRET}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_json_error(res, StatusCode::UNAUTHORIZED, "unauthorized").await;

    let app = lazy_app(Some(METRICS_SECRET));

    let unauth = send(&app, get("/api/admin/metrics", None)).await;
    assert_json_error(unauth, StatusCode::UNAUTHORIZED, "unauthorized").await;

    let wrong = send(
        &app,
        Request::get("/api/admin/metrics")
            .header(header::AUTHORIZATION, "Bearer wrong-secret")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_json_error(wrong, StatusCode::UNAUTHORIZED, "unauthorized").await;

    for _ in 0..3 {
        assert_eq!(
            send(&app, get("/health", None)).await.status(),
            StatusCode::OK
        );
    }
    assert_eq!(
        send(&app, get("/api/secret-path/bob@example.com", None))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            Request::post("/api/conversations")
                .header(header::ORIGIN, UNTRUSTED_ORIGIN)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );

    let lowercase_bearer = send(
        &app,
        Request::get("/api/admin/metrics")
            .header(header::AUTHORIZATION, format!("bearer {METRICS_SECRET}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(lowercase_bearer.status(), StatusCode::OK);

    let res = send(
        &app,
        Request::get("/api/admin/metrics")
            .header(header::AUTHORIZATION, format!("Bearer {METRICS_SECRET}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], PROMETHEUS_CONTENT_TYPE);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");

    let body = text_body(res).await;
    assert!(!body.contains(METRICS_SECRET));
    assert!(!body.contains("bob@example.com"));
    assert!(!body.contains(UNTRUSTED_ORIGIN));

    assert!(body.contains("# TYPE socrates_http_requests_total counter"));
    assert!(body.contains("# TYPE socrates_http_requests_aborted_total counter"));
    assert!(body.contains("# TYPE socrates_translations_total counter"));
    assert!(body.contains("# TYPE socrates_translation_duration_seconds histogram"));
    assert!(body.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/health\",status_class=\"2xx\"} 3"
    ));
    assert!(body.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"<fallback>\",status_class=\"4xx\"} 1"
    ));
    assert!(body.contains(
        "socrates_http_request_errors_total{route=\"<fallback>\",error_code=\"not_found\"} 1"
    ));
    assert!(body.contains("error_code=\"csrf\"} 1"));

    assert!(body.contains("# TYPE socrates_http_request_duration_seconds histogram"));
    assert!(body.contains(
        "socrates_http_request_duration_seconds_bucket{method=\"GET\",route=\"/health\",le=\"+Inf\"} 3"
    ));
    assert!(body.contains(
        "socrates_http_request_duration_seconds_count{method=\"GET\",route=\"/health\"} 3"
    ));
    assert!(
        body.contains(
            "socrates_http_request_duration_seconds_sum{method=\"GET\",route=\"/health\"} "
        )
    );

    assert!(body.contains("# TYPE socrates_http_requests_in_flight gauge"));
    assert!(body.contains("socrates_http_requests_in_flight 1"));
    assert!(body.contains("# TYPE socrates_db_pool_connections gauge"));
    assert!(body.contains("socrates_db_pool_connections{state=\"max\"} "));
    assert!(body.contains("# TYPE socrates_service_up gauge"));
    assert!(body.contains("socrates_service_up{service=\"database\"} "));
    assert!(body.contains("# TYPE socrates_process_uptime_seconds gauge"));
    assert!(body.contains("# TYPE socrates_build_info gauge"));
    assert!(body.contains("# TYPE socrates_live_replies_active gauge"));
    assert!(body.contains("# TYPE socrates_voice_sessions_active gauge"));
    assert!(body.contains("# TYPE socrates_maintenance_mode gauge"));
}

#[test]
fn metrics_endpoint_is_documented_in_openapi() {
    let doc = serde_json::to_value(openapi::document()).unwrap();
    let op = &doc["paths"]["/api/admin/metrics"]["get"];
    assert!(op.is_object(), "missing GET /api/admin/metrics in OpenAPI");
    assert!(op["responses"]["200"].is_object());
    assert!(op["responses"]["401"].is_object());
    assert!(op["responses"]["403"].is_object());
}

fn lazy_state(request_timeout: std::time::Duration) -> socrates_chat_backend::AppState {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://unused@127.0.0.1:1/unused")
        .unwrap();
    let config = Config {
        request_timeout,
        ..test_config()
    };
    socrates_chat_backend::AppState::new(
        pool,
        config,
        std::sync::Arc::new(FakeIdentity),
        FakeAi::with(vec![]),
    )
}

#[tokio::test]
async fn sse_stream_tracks_in_flight_errors_and_client_disconnects() {
    use std::{convert::Infallible, sync::Arc, time::Duration};

    use axum::{
        Router,
        response::sse::{Event, Sse},
        routing::get as route_get,
    };
    use tokio::sync::mpsc;
    use tokio_stream::wrappers::ReceiverStream;
    use tower::ServiceExt;

    let state = lazy_state(Duration::from_secs(5));

    let (tx_ok, rx_ok) = mpsc::channel::<Result<Event, Infallible>>(4);
    let rx_ok = Arc::new(tokio::sync::Mutex::new(Some(rx_ok)));

    let (tx_err, rx_err) = mpsc::channel::<Result<Event, Infallible>>(4);
    let rx_err = Arc::new(tokio::sync::Mutex::new(Some(rx_err)));

    let (_tx_drop, rx_drop) = mpsc::channel::<Result<Event, Infallible>>(4);
    let rx_drop = Arc::new(tokio::sync::Mutex::new(Some(rx_drop)));

    let router = state.clone().wrap_router(
        Router::new()
            .route(
                "/api/sse-ok",
                route_get({
                    let rx_ok = Arc::clone(&rx_ok);
                    move || async move {
                        let rx = rx_ok.lock().await.take().unwrap();
                        Sse::new(ReceiverStream::new(rx))
                    }
                }),
            )
            .route(
                "/api/sse-err",
                route_get({
                    let rx_err = Arc::clone(&rx_err);
                    move || async move {
                        let rx = rx_err.lock().await.take().unwrap();
                        Sse::new(ReceiverStream::new(rx))
                    }
                }),
            )
            .route(
                "/api/sse-drop",
                route_get({
                    let rx_drop = Arc::clone(&rx_drop);
                    move || async move {
                        let rx = rx_drop.lock().await.take().unwrap();
                        Sse::new(ReceiverStream::new(rx))
                    }
                }),
            ),
    );

    let res = router
        .clone()
        .oneshot(Request::get("/api/sse-ok").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().contains_key(telemetry::TRACEPARENT_HEADER));
    assert!(
        state
            .metrics()
            .render(&state)
            .contains("socrates_http_requests_in_flight 1")
    );
    tx_ok
        .send(Ok(Event::default().event("done").data("{}")))
        .await
        .unwrap();
    drop(tx_ok);
    let _ = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let prom = state.metrics().render(&state);
    assert!(prom.contains("socrates_http_requests_in_flight 0"));
    assert!(prom.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/api/sse-ok\",status_class=\"2xx\"} 1"
    ));

    let res = router
        .clone()
        .oneshot(Request::get("/api/sse-err").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(
        state
            .metrics()
            .render(&state)
            .contains("socrates_http_requests_in_flight 1")
    );
    tx_err
        .send(Ok(Event::default()
            .event("error")
            .data(r#"{"code":"ai_unavailable"}"#)))
        .await
        .unwrap();
    drop(tx_err);
    let _ = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let prom = state.metrics().render(&state);
    assert!(prom.contains("socrates_http_requests_in_flight 0"));
    assert!(prom.contains(
        "socrates_http_request_errors_total{route=\"/api/sse-err\",error_code=\"ai_unavailable\"} 1"
    ));

    let res = router
        .oneshot(Request::get("/api/sse-drop").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(
        state
            .metrics()
            .render(&state)
            .contains("socrates_http_requests_in_flight 1")
    );
    drop(res);
    let prom = state.metrics().render(&state);
    assert!(prom.contains("socrates_http_requests_in_flight 0"));
    assert!(prom.contains(
        "socrates_http_requests_total{method=\"GET\",route=\"/api/sse-drop\",status_class=\"2xx\"} 1"
    ));
    assert!(
        !prom.contains("socrates_http_requests_aborted_total{"),
        "SSE handoff must disarm RequestGuard and never record pre-response aborts: {prom}"
    );
}

#[tokio::test]
async fn aborted_non_sse_request_logs_warning_and_increments_aborted_metric() {
    use std::{sync::Arc, time::Duration};

    use axum::{Router, routing::get as route_get};
    use socrates_chat_backend::observability::logging;
    use tower::ServiceExt;

    let (captured, _guard) = crate::logs::capture(|writer| {
        logging::json_subscriber()
            .with_env_filter(logging::env_filter(Some("info")))
            .with_writer(writer)
            .finish()
    });

    let state = lazy_state(Duration::from_secs(30));
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let entered_tx = Arc::new(tokio::sync::Mutex::new(Some(entered_tx)));
    let router = state.clone().wrap_router(Router::new().route(
        "/api/slow-non-sse",
        route_get({
            let entered_tx = Arc::clone(&entered_tx);
            move || async move {
                if let Some(tx) = entered_tx.lock().await.take() {
                    let _ = tx.send(());
                }
                std::future::pending::<StatusCode>().await
            }
        }),
    ));

    let upstream_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
    let req = Request::get("/api/slow-non-sse")
        .header(
            telemetry::TRACEPARENT_HEADER,
            format!("00-{upstream_trace}-00f067aa0ba902b7-01"),
        )
        .body(Body::empty())
        .unwrap();

    let mut fut = Box::pin(router.oneshot(req));
    tokio::select! {
        _ = &mut fut => panic!("pending handler should not complete"),
        res = entered_rx => res.unwrap(),
    }
    assert!(
        state
            .metrics()
            .render(&state)
            .contains("socrates_http_requests_in_flight 1")
    );

    drop(fut);

    let prom = state.metrics().render(&state);
    assert!(prom.contains("socrates_http_requests_in_flight 0"));
    assert!(prom.contains(
        "socrates_http_requests_aborted_total{method=\"GET\",route=\"/api/slow-non-sse\"} 1"
    ));
    assert!(
        !prom.contains("socrates_http_requests_total{method=\"GET\",route=\"/api/slow-non-sse\"")
    );

    let out = captured.text();
    let entry: serde_json::Value = serde_json::from_str(
        out.lines()
            .find(|l| l.contains("request aborted"))
            .expect("request aborted log line"),
    )
    .unwrap();
    assert_eq!(entry["level"], "WARN");
    assert_eq!(entry["fields"]["message"], "request aborted");
    assert_eq!(entry["fields"]["reason"], "client_disconnected");
    assert_eq!(entry["fields"]["method"], "GET");
    assert_eq!(entry["fields"]["route"], "/api/slow-non-sse");
    assert_eq!(entry["fields"]["trace_id"], upstream_trace);
    assert!(entry["fields"]["span_id"].is_string());
    assert!(entry["fields"]["request_id"].is_string());
    assert!(entry["fields"]["duration_ms"].is_u64());
    assert_eq!(entry["span"]["name"], "http_request");
    assert_eq!(entry["span"]["trace_id"], upstream_trace);
    assert_eq!(entry["span"]["parent_span_id"], "00f067aa0ba902b7");
}

#[tokio::test]
async fn panicking_handler_logs_error_abort_without_leaking_payload_and_releases_in_flight() {
    use std::{panic::AssertUnwindSafe, time::Duration};

    use axum::{Router, routing::get as route_get};
    use futures_util::FutureExt;
    use socrates_chat_backend::observability::logging;
    use tower::ServiceExt;

    const PANIC_SECRET: &str = "SENSITIVE-HANDLER-PANIC-PAYLOAD-42";

    async fn boom() -> StatusCode {
        panic!("{PANIC_SECRET}");
    }

    let (captured, _guard) = crate::logs::capture(|writer| {
        logging::json_subscriber()
            .with_env_filter(logging::env_filter(Some("info")))
            .with_writer(writer)
            .finish()
    });

    let state = lazy_state(Duration::from_secs(30));
    let router = state
        .clone()
        .wrap_router(Router::new().route("/api/boom", route_get(boom)));

    let upstream_trace = "abcdef0123456789abcdef0123456789";
    let req = Request::get("/api/boom")
        .header(
            telemetry::TRACEPARENT_HEADER,
            format!("00-{upstream_trace}-1122334455667788-01"),
        )
        .body(Body::empty())
        .unwrap();

    let panicked = AssertUnwindSafe(router.oneshot(req)).catch_unwind().await;
    assert!(panicked.is_err());

    let prom = state.metrics().render(&state);
    assert!(prom.contains("socrates_http_requests_in_flight 0"));
    assert!(
        prom.contains("socrates_http_requests_aborted_total{method=\"GET\",route=\"/api/boom\"} 1")
    );

    let out = captured.text();
    assert!(!out.contains(PANIC_SECRET));
    let entry: serde_json::Value = serde_json::from_str(
        out.lines()
            .find(|l| l.contains("request aborted"))
            .expect("panic request aborted log line"),
    )
    .unwrap();
    assert_eq!(entry["level"], "ERROR");
    assert_eq!(entry["fields"]["message"], "request aborted");
    assert_eq!(entry["fields"]["reason"], "panic");
    assert_eq!(entry["fields"]["route"], "/api/boom");
    assert_eq!(entry["fields"]["trace_id"], upstream_trace);
    assert_eq!(entry["span"]["name"], "http_request");
    assert_eq!(entry["span"]["trace_id"], upstream_trace);
    assert_eq!(entry["span"]["parent_span_id"], "1122334455667788");
}

#[tokio::test]
async fn ai_translation_fallback_records_translation_metrics() {
    use std::{sync::Arc, time::Duration};

    use futures_util::StreamExt;
    use socrates_chat_backend::ai::{AiChunk, AiError, AiProvider, AiRequest, AiStream};

    struct StubAi(Result<String, AiError>);
    #[async_trait::async_trait]
    impl AiProvider for StubAi {
        async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
            let res = self.0.clone().map(AiChunk::Text);
            Ok(futures_util::stream::once(async move { res }).boxed())
        }
    }

    let mut state = lazy_state(Duration::from_secs(5));
    state.ai = Arc::new(StubAi(Ok(
        r#"{"stance":"Keep rule","reasons":"Fairness"}"#.into()
    )));
    let translated = state
        .translate_summary_via_ai("en", ["守規則", "公平"])
        .await
        .expect("ok AI summary translation");
    assert_eq!(translated.stance, "Keep rule");

    state.ai = Arc::new(StubAi(Err(AiError::unclassified())));
    assert!(
        state
            .translate_summary_via_ai("en", ["守規則", "公平"])
            .await
            .is_err()
    );

    let prom = state.metrics().render(&state);
    assert!(prom.contains("socrates_translations_total{provider=\"ai\",outcome=\"ok\"} 1"));
    assert!(prom.contains("socrates_translations_total{provider=\"ai\",outcome=\"error\"} 1"));
    assert!(prom.contains("socrates_translation_duration_seconds_count{provider=\"ai\"} 2"));
}

#[test]
fn in_flight_and_background_job_guards_clean_up_on_drop_and_panic() {
    use std::sync::Arc;

    use socrates_chat_backend::observability::metrics::Metrics;

    let m = Arc::new(Metrics::new());
    {
        let _g1 = m.track_http_in_flight();
        let _g2 = m.track_http_in_flight();
        assert_eq!(m.http_requests_in_flight_count(), 2);
    }
    assert_eq!(m.http_requests_in_flight_count(), 0);

    let job = m.track_background_job("summary");
    job.finish("ok");

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _job = m.track_background_job("reply");
        panic!("boom");
    }));

    let recorded = m.render_recorded();
    assert!(recorded.contains("socrates_background_jobs_in_flight{job=\"summary\"} 0"));
    assert!(recorded.contains("socrates_background_jobs_in_flight{job=\"reply\"} 0"));
    assert!(recorded.contains("socrates_background_jobs_total{job=\"summary\",outcome=\"ok\"} 1"));
    assert!(
        recorded.contains("socrates_background_jobs_total{job=\"reply\",outcome=\"aborted\"} 1")
    );
}

#[test]
fn sharded_gauge_clamps_cross_shard_transient_negative_sum_to_zero() {
    use std::sync::atomic::Ordering;

    use socrates_chat_backend::observability::metrics::ShardedGauge;

    let gauge = ShardedGauge::new();
    // 模擬執行緒 A 在分片 0 加 1、任務移至執行緒 B 在分片 1 減 1，而讀取端先看到分片 1 減 1
    gauge.fetch_add_at(1, -1, Ordering::Relaxed);
    assert_eq!(gauge.load(Ordering::Relaxed), 0);
    gauge.fetch_add_at(0, 1, Ordering::Relaxed);
    assert_eq!(gauge.load(Ordering::Relaxed), 0);
    gauge.fetch_add_at(0, 2, Ordering::Relaxed);
    assert_eq!(gauge.load(Ordering::Relaxed), 2);
}

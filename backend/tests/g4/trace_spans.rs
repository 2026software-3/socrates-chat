use crate::common;

use std::time::Duration;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{config::Config, observability::trace_spans::CaptureConfig};
use sqlx::PgPool;

const UPSTREAM_PARENT: &str = "00f067aa0ba902b7";

fn with_traceparent(mut request: Request<Body>, trace_id: &str) -> Request<Body> {
    request.headers_mut().insert(
        "traceparent",
        format!("00-{trace_id}-{UPSTREAM_PARENT}-01")
            .parse()
            .unwrap(),
    );
    request
}

fn app_keeping_every_request(pool: PgPool) -> axum::Router {
    let config = Config {
        trace_capture: CaptureConfig {
            slow_threshold: Duration::ZERO,
            sample_percent: 0,
        },
        ..test_config()
    };
    test_app_with_config(pool, FakeAi::with(vec![]), config)
}

async fn admin_get(app: &axum::Router, cookie: &str, path: &str) -> (StatusCode, Value) {
    socrates_chat_backend::observability::diagnostics::flush().await;
    socrates_chat_backend::observability::trace_spans::flush().await;
    let response = send(app, get(path, Some(cookie))).await;
    (response.status(), json_body(response).await)
}

async fn failed_login(app: &axum::Router, trace_id: &str) {
    let request = with_traceparent(
        json_req(
            "POST",
            "/api/auth/login",
            None,
            Some(json!({"account": "missing-trace@example.com", "password": "synthetic-secret"})),
        ),
        trace_id,
    );
    assert_eq!(send(app, request).await.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn failed_requests_are_stored_and_fast_successes_are_not(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let failed = "4bf92f3577b34da6a3ce929d0e0e4736";
    let fine = "0af7651916cd43dd8448eb211c80319c";
    failed_login(&app, failed).await;
    let ok = send(
        &app,
        with_traceparent(get("/api/announcements", None), fine),
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);

    let (status, detail) =
        admin_get(&app, &actors.admin, &format!("/api/admin/traces/{failed}")).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let spans = detail["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 1, "{detail}");
    let root = &spans[0];
    assert_eq!(root["kind"], "request");
    assert_eq!(root["route"], "/api/auth/login");
    assert_eq!(root["http_status"], 401);
    assert_eq!(
        root["status"], "error",
        "失敗的診斷事件讓這條 trace 標成錯誤"
    );
    assert_eq!(root["parent_span_id"], UPSTREAM_PARENT);

    let (status, _) = admin_get(&app, &actors.admin, &format!("/api/admin/traces/{fine}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "快又成功的請求不保存");

    let (_, listed) = admin_get(&app, &actors.admin, "/api/admin/traces").await;
    let items = listed["items"].as_array().unwrap();
    let item = items
        .iter()
        .find(|item| item["trace_id"] == failed)
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(item["route"], "/api/auth/login");
    assert_eq!(item["span_count"], 1);
    assert_eq!(item["truncated"], false);

    for (query, expect) in [
        ("status=error", true),
        ("status=ok", false),
        ("route=/api/auth/login", true),
        ("route=/api/nowhere", false),
        ("min_duration_ms=0", true),
        ("min_duration_ms=99999999", false),
    ] {
        let (status, body) =
            admin_get(&app, &actors.admin, &format!("/api/admin/traces?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        let found = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["trace_id"] == failed);
        assert_eq!(found, expect, "{query}: {body}");
    }

    let stored: String = sqlx::query_scalar(
        "SELECT coalesce(string_agg(concat_ws(' ', trace_id, span_id, parent_span_id, kind, name,
            component, operation, target, route, status, failure_class), ' '), '') FROM trace_spans",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    for (index, secret) in ["missing-trace", "synthetic-secret", "@"]
        .into_iter()
        .enumerate()
    {
        assert!(
            !stored.contains(secret),
            "span 資料不得含第 {index} 組禁止字串"
        );
    }
}

#[sqlx::test]
async fn slow_requests_keep_their_component_spans_and_list_slowest_first(pool: PgPool) {
    let app = app_keeping_every_request(pool);
    let actors = seed_actors(&app).await;
    let trace = "1bf92f3577b34da6a3ce929d0e0e4737";
    let check = with_traceparent(
        json_req(
            "POST",
            "/api/admin/services/check",
            Some(&actors.admin),
            Some(json!({"name": "database"})),
        ),
        trace,
    );
    assert_eq!(send(&app, check).await.status(), StatusCode::OK);

    let (status, detail) =
        admin_get(&app, &actors.admin, &format!("/api/admin/traces/{trace}")).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let spans = detail["spans"].as_array().unwrap();
    let root = spans.iter().find(|s| s["kind"] == "request").unwrap();
    let probe = spans
        .iter()
        .find(|s| s["kind"] == "component")
        .unwrap_or_else(|| panic!("{detail}"));
    assert_eq!(root["route"], "/api/admin/services/check");
    assert_eq!(probe["component"], "service_probe");
    assert_eq!(probe["operation"], "health_check");
    assert_eq!(probe["target"], "database");
    assert_eq!(
        probe["parent_span_id"], root["span_id"],
        "子 span 掛在請求根 span 底下"
    );
    assert_eq!(probe["status"], "ok");
    assert!(
        probe["duration_ms"].as_i64().unwrap() <= root["duration_ms"].as_i64().unwrap(),
        "{detail}"
    );

    let (_, first) = admin_get(&app, &actors.admin, "/api/admin/traces?limit=1").await;
    let cursor = first["next_cursor"]
        .as_str()
        .expect("還有下一頁")
        .to_owned();
    let (status, second) = admin_get(
        &app,
        &actors.admin,
        &format!("/api/admin/traces?limit=1&cursor={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    let (a, b) = (&first["items"][0], &second["items"][0]);
    assert_ne!(a["trace_id"], b["trace_id"]);
    assert!(a["duration_ms"].as_i64().unwrap() >= b["duration_ms"].as_i64().unwrap());

    let (_, all) = admin_get(&app, &actors.admin, "/api/admin/traces?limit=200").await;
    let durations: Vec<i64> = all["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["duration_ms"].as_i64().unwrap())
        .collect();
    assert!(
        durations.windows(2).all(|pair| pair[0] >= pair[1]),
        "{durations:?}"
    );

    let (status, _) = admin_get(
        &app,
        &actors.admin,
        &format!("/api/admin/traces?limit=1&cursor={cursor}&status=ok"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "游標不能套用在不同的篩選上"
    );
}

#[sqlx::test]
async fn trace_endpoints_require_admin_and_validate_input(pool: PgPool) {
    let app = test_app(pool);
    let actors = seed_actors(&app).await;
    let any_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(actors.student.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        for path in [
            "/api/admin/traces".to_owned(),
            format!("/api/admin/traces/{any_trace}"),
        ] {
            assert_eq!(
                send(&app, get(&path, cookie)).await.status(),
                status,
                "{path}"
            );
        }
    }
    let (status, _) = admin_get(
        &app,
        &actors.admin,
        &format!("/api/admin/traces/{any_trace}"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for bad in [
        "not-a-trace",
        "00000000000000000000000000000000",
        "4BF92F3577B34DA6A3CE929D0E0E4736",
    ] {
        let (status, _) = admin_get(&app, &actors.admin, &format!("/api/admin/traces/{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    for bad in [
        "status=maybe",
        "min_duration_ms=-1",
        "min_duration_ms=fast",
        "limit=0",
    ] {
        let (status, _) = admin_get(&app, &actors.admin, &format!("/api/admin/traces?{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[sqlx::test]
async fn spans_older_than_30_days_are_hidden_and_purged(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let old = "5bf92f3577b34da6a3ce929d0e0e4738";
    sqlx::query(
        "INSERT INTO trace_spans
            (trace_id, span_id, kind, name, route, http_status, status, started_at, duration_ms, span_count)
         VALUES ($1, '00f067aa0ba902b8', 'request', 'http_request', '/api/old', 200, 'ok',
                 now() - interval '31 days', 10, 1)",
    )
    .bind(old)
    .execute(&pool)
    .await
    .unwrap();

    let (status, _) = admin_get(&app, &actors.admin, &format!("/api/admin/traces/{old}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, listed) = admin_get(&app, &actors.admin, "/api/admin/traces").await;
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["trace_id"] != old)
    );

    let deleted = socrates_chat_backend::observability::diagnostics::purge_expired(&pool)
        .await
        .unwrap();
    assert!(deleted >= 1);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM trace_spans WHERE trace_id = $1")
        .bind(old)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test]
async fn sort_newest_orders_most_recent_traces_first_and_paginates(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let older = "6bf92f3577b34da6a3ce929d0e0e4739";
    let newer = "7bf92f3577b34da6a3ce929d0e0e4740";
    for (trace_id, mins_ago, duration_ms) in [(older, 10, 5000), (newer, 1, 100)] {
        sqlx::query(
            "INSERT INTO trace_spans
                (trace_id, span_id, kind, name, route, http_status, status, started_at, duration_ms, span_count)
             VALUES ($1, '00f067aa0ba902b9', 'request', 'http_request', '/api/sort-test', 500, 'error',
                     now() - make_interval(mins => $2), $3, 1)",
        )
        .bind(trace_id)
        .bind(mins_ago)
        .bind(duration_ms)
        .execute(&pool)
        .await
        .unwrap();
    }

    let (status, first) =
        admin_get(&app, &actors.admin, "/api/admin/traces?sort=newest&limit=1").await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["items"][0]["trace_id"], newer);
    let cursor = first["next_cursor"].as_str().unwrap();
    let (status, second) = admin_get(
        &app,
        &actors.admin,
        &format!("/api/admin/traces?sort=newest&limit=1&cursor={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["items"][0]["trace_id"], older);
}

#[sqlx::test]
async fn sse_stream_error_and_background_ai_task_keep_trace_spans(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Fail, Script::Fail, Script::Fail]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conv = start_conversation(&app, &actors).await;
    wait_until_background_idle().await;

    let sse_trace = "8bf92f3577b34da6a3ce929d0e0e4741";
    let res = send(
        &app,
        with_traceparent(
            json_req(
                "POST",
                &format!("/api/conversations/{conv}/messages"),
                Some(&actors.student),
                Some(json!({"content": "Hello Socrates"})),
            ),
            sse_trace,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = text_body(res).await;
    assert!(body.contains("event: error"), "{body}");
    wait_until_background_idle().await;

    let (status, detail) = admin_get(
        &app,
        &actors.admin,
        &format!("/api/admin/traces/{sse_trace}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let spans = detail["spans"].as_array().unwrap();
    let root = spans.iter().find(|s| s["kind"] == "request").unwrap();
    assert_eq!(root["status"], "error");
    assert!(
        spans.iter().any(|s| s["kind"] == "component"),
        "SSE 內的背景 AI 工作應附上 component span：{detail}"
    );
}

#[test]
fn collector_keeps_at_most_the_limit_including_the_request_root() {
    use chrono::Utc;
    use socrates_chat_backend::observability::{
        telemetry::TraceContext,
        trace_spans::{Collector, MAX_SPANS_PER_TRACE, SpanRecord, rows_for},
    };

    let collector = Collector::default();
    for n in 0..150 {
        collector.push(SpanRecord {
            span_id: format!("{n:016x}"),
            parent_span_id: None,
            component: "ai",
            operation: "reply",
            target: None,
            started_at: Utc::now(),
            duration_ms: 1,
            failure: None,
        });
    }
    assert_eq!(collector.spans_len(), MAX_SPANS_PER_TRACE - 1);
    assert!(collector.is_truncated());
    let trace = TraceContext::new_root();
    let rows = rows_for(
        &collector,
        &trace,
        "/api/x",
        200,
        false,
        Duration::from_millis(5),
        Utc::now(),
    );
    assert_eq!(rows.len(), MAX_SPANS_PER_TRACE);
    assert!(rows[0].truncated);
    assert_eq!(rows[0].span_count, Some(MAX_SPANS_PER_TRACE as i32));
}

#[test]
fn keep_rules_match_the_spec() {
    use socrates_chat_backend::observability::trace_spans::should_keep;

    let config = CaptureConfig {
        slow_threshold: Duration::from_millis(2000),
        sample_percent: 1,
    };
    let fast = Duration::from_millis(30);
    assert!(!should_keep(&config, 200, false, fast, 50));
    assert!(should_keep(&config, 500, false, fast, 50), "5xx");
    assert!(should_keep(&config, 200, true, fast, 50), "診斷失敗事件");
    assert!(
        should_keep(&config, 200, false, Duration::from_millis(2000), 50),
        "慢請求"
    );
    assert!(!should_keep(
        &config,
        200,
        false,
        Duration::from_millis(1999),
        50
    ));
    assert!(should_keep(&config, 200, false, fast, 0), "隨機 1%");
    assert!(!should_keep(&config, 200, false, fast, 1));
}

#[test]
fn hourly_cap_resets_each_hour() {
    use socrates_chat_backend::observability::trace_spans::HourlyCap;

    let cap = HourlyCap::new();
    assert!((0..3).all(|_| cap.take(10, 3)));
    assert!(!cap.take(10, 3));
    assert!(cap.take(11, 3));
}

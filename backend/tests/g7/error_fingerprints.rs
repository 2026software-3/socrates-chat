use crate::common;

use std::sync::Arc;

use axum::http::StatusCode;
use common::*;
use serde_json::Value;
use socrates_chat_backend::{
    observability::error_fingerprints::{ErrorFingerprints, FingerprintLayer},
    observability::telemetry::{self, TraceContext},
};
use sqlx::PgPool;
use tracing_subscriber::layer::SubscriberExt;

/// 整合測試的事件預設 target 是測試 crate 名稱，不會被收錄；顯式指定成本專案的 target。
const APP: &str = "socrates_chat_backend::fixture";

fn capture<T>(fingerprints: &Arc<ErrorFingerprints>, run: impl FnOnce() -> T) -> T {
    let subscriber =
        tracing_subscriber::registry().with(FingerprintLayer::new(fingerprints.clone()));
    tracing::subscriber::with_default(subscriber, run)
}

async fn admin_json(app: &axum::Router, cookie: &str, path: &str) -> (StatusCode, Value) {
    let response = send(app, get(path, Some(cookie))).await;
    (response.status(), json_body(response).await)
}

#[sqlx::test]
async fn events_are_aggregated_listed_and_never_store_message_text(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let fingerprints = Arc::new(ErrorFingerprints::default());
    capture(&fingerprints, || {
        for _ in 0..1000 {
            tracing::error!(
                target: APP,
                class = "timeout",
                error_code = "ai_unavailable",
                user = "student@example.com",
                "failed for student@example.com with secret-token"
            );
        }
        tracing::warn!(target: APP, class = "rate_limited", "other");
        tracing::info!(target: APP, "不是 WARN 或 ERROR");
        tracing::warn!(target: "hyper::proto", "第三方套件不收");
    });
    assert!(fingerprints.flush(&pool).await);

    let (status, list) = admin_json(&app, &actors.admin, "/api/admin/error-fingerprints").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["period"], "24h");
    assert_eq!(list["bucket"], "hour");
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{list}");
    let top = &items[0];
    assert_eq!(top["total"], 1000, "一個位置的 1000 次只增加計數：{list}");
    assert_eq!(top["level"], "error");
    assert_eq!(top["class"], "timeout");
    assert_eq!(top["error_code"], "ai_unavailable");
    assert_eq!(top["target"], APP);
    assert!(
        top["location"]
            .as_str()
            .unwrap()
            .contains("error_fingerprints.rs:")
    );
    assert!(top["last_trace_id"].is_null());
    let trend_points = top["trend"].as_array().unwrap();
    assert!(trend_points.len() >= 24, "24h trend should be zero-filled");
    let trend_total: i64 = trend_points
        .iter()
        .map(|point| point["count"].as_i64().unwrap())
        .sum();
    assert_eq!(trend_total, 1000);
    assert_eq!(items[1]["level"], "warn");
    assert_eq!(items[1]["total"], 1);

    let (_, only_errors) = admin_json(
        &app,
        &actors.admin,
        "/api/admin/error-fingerprints?level=error",
    )
    .await;
    let error_items = only_errors["items"].as_array().unwrap();
    assert_eq!(error_items.len(), 1);
    assert_eq!(error_items[0]["level"], "error");

    let (_, only_warns) = admin_json(
        &app,
        &actors.admin,
        "/api/admin/error-fingerprints?level=warn",
    )
    .await;
    let warn_items = only_warns["items"].as_array().unwrap();
    assert_eq!(warn_items.len(), 1);
    assert_eq!(warn_items[0]["level"], "warn");

    let (_, monthly) = admin_json(
        &app,
        &actors.admin,
        "/api/admin/error-fingerprints?period=30d",
    )
    .await;
    assert_eq!(monthly["bucket"], "day");
    assert_eq!(monthly["items"][0]["total"], 1000);

    let stored: String = sqlx::query_scalar(
        "SELECT coalesce((SELECT string_agg(concat_ws(' ', fingerprint, level, target, location, class, error_code), ' ')
                          FROM error_fingerprints), '')
                || coalesce((SELECT string_agg(concat_ws(' ', fingerprint, last_trace_id), ' ')
                             FROM error_fingerprint_hourly), '')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    for (index, secret) in ["student@example.com", "secret-token", "failed for", "hyper"]
        .into_iter()
        .enumerate()
    {
        assert!(
            !stored.contains(secret),
            "指紋資料不得含第 {index} 組禁止字串"
        );
    }
    assert!(!list.to_string().contains("secret-token"));
}

#[sqlx::test]
async fn the_trace_of_the_request_is_kept_as_the_latest_example(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let fingerprints = Arc::new(ErrorFingerprints::default());
    let context = TraceContext::new_root();
    let trace_id = context.trace_id.clone();
    telemetry::scope_trace(context, async {
        capture(&fingerprints, || {
            tracing::warn!(target: APP, class = "timeout", "slow dependency");
        });
    })
    .await;
    assert!(fingerprints.flush(&pool).await);

    let (_, list) = admin_json(&app, &actors.admin, "/api/admin/error-fingerprints").await;
    assert_eq!(list["items"][0]["last_trace_id"], trace_id, "{list}");
}

#[sqlx::test]
async fn failed_writes_are_retried_without_double_counting(pool: PgPool) {
    let fingerprints = Arc::new(ErrorFingerprints::default());
    capture(&fingerprints, || {
        for _ in 0..3 {
            tracing::error!(target: APP, "boom");
        }
    });
    sqlx::query("ALTER TABLE error_fingerprint_hourly RENAME TO error_fingerprint_hourly_off")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        !fingerprints.flush(&pool).await,
        "表不在時寫入失敗，計數留在記憶體"
    );
    sqlx::query("ALTER TABLE error_fingerprint_hourly_off RENAME TO error_fingerprint_hourly")
        .execute(&pool)
        .await
        .unwrap();
    assert!(fingerprints.flush(&pool).await);
    assert!(fingerprints.flush(&pool).await, "已寫入的不會再寫一次");

    let total: i64 =
        sqlx::query_scalar("SELECT coalesce(sum(count), 0)::bigint FROM error_fingerprint_hourly")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(total, 3);
}

#[sqlx::test]
async fn error_fingerprints_require_admin_and_validate_the_period(pool: PgPool) {
    let app = test_app(pool);
    let actors = seed_actors(&app).await;
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(actors.student.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            send(&app, get("/api/admin/error-fingerprints", cookie))
                .await
                .status(),
            status
        );
    }
    let (status, _) = admin_json(
        &app,
        &actors.admin,
        "/api/admin/error-fingerprints?period=1y",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, empty) = admin_json(&app, &actors.admin, "/api/admin/error-fingerprints").await;
    assert_eq!(status, StatusCode::OK);
    assert!(empty["items"].as_array().unwrap().is_empty());
}

#[sqlx::test]
async fn data_older_than_30_days_is_hidden_and_purged(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let now = chrono::Utc::now();
    let expired = now - chrono::Duration::days(31);
    for (fingerprint, last_seen) in [("aaaaaaaaaaaaaaaa", expired), ("bbbbbbbbbbbbbbbb", now)] {
        sqlx::query(
            "INSERT INTO error_fingerprints
                (fingerprint, level, target, location, first_seen, last_seen)
             VALUES ($1, 'error', 'socrates_chat_backend::x', 'src/x.rs:1',
                     now() - interval '40 days', $2)",
        )
        .bind(fingerprint)
        .bind(last_seen)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (fingerprint, hour) in [
        ("aaaaaaaaaaaaaaaa", expired),
        ("bbbbbbbbbbbbbbbb", expired),
        ("bbbbbbbbbbbbbbbb", now),
    ] {
        sqlx::query(
            "INSERT INTO error_fingerprint_hourly (fingerprint, hour, count)
             VALUES ($1, date_trunc('hour', $2::timestamptz), 5)",
        )
        .bind(fingerprint)
        .bind(hour)
        .execute(&pool)
        .await
        .unwrap();
    }

    let (_, list) = admin_json(
        &app,
        &actors.admin,
        "/api/admin/error-fingerprints?period=30d",
    )
    .await;
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{list}");
    assert_eq!(items[0]["fingerprint"], "bbbbbbbbbbbbbbbb");
    assert_eq!(items[0]["total"], 5, "超過 30 天的小時不計入");

    let deleted = socrates_chat_backend::observability::diagnostics::purge_expired(&pool)
        .await
        .unwrap();
    assert!(deleted >= 2);
    let left: Vec<(String, i64)> = sqlx::query_as(
        "SELECT fingerprint, count(*) FROM error_fingerprint_hourly GROUP BY fingerprint",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(left, vec![("bbbbbbbbbbbbbbbb".to_owned(), 1)]);
    let fingerprints: i64 = sqlx::query_scalar("SELECT count(*) FROM error_fingerprints")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(fingerprints, 1);
}

#[test]
fn free_text_never_becomes_a_label() {
    let fingerprints = Arc::new(ErrorFingerprints::default());
    let (_logs, _guard) = crate::logs::capture(|_| {
        tracing_subscriber::registry().with(FingerprintLayer::new(fingerprints.clone()))
    });
    tracing::warn!(
        target: APP,
        class = "student@example.com",
        error_code = "has space",
        "x"
    );
    tracing::warn!(target: APP, class = %"timeout", "y");

    let mut rows = fingerprints.pending_snapshot();
    rows.sort_by_key(|row| row.1);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].3, None, "含 @ 的值不是識別字");
    assert_eq!(rows[0].4, None, "含空白的值不是識別字");
    assert_eq!(
        rows[1].3.as_deref(),
        Some("timeout"),
        "Display 寫法也要認得"
    );
}

#[tokio::test]
async fn an_event_inside_a_request_marks_the_trace_for_keeping() {
    let fingerprints = Arc::new(ErrorFingerprints::default());
    let collector =
        Arc::new(socrates_chat_backend::observability::trace_spans::Collector::default());
    let seen = collector.clone();
    socrates_chat_backend::observability::trace_spans::scope(collector, async {
        let (_logs, _guard) = crate::logs::capture(|_| {
            tracing_subscriber::registry().with(FingerprintLayer::new(fingerprints.clone()))
        });
        tracing::warn!(target: APP, "slow dependency");
    })
    .await;
    assert!(seen.failure_seen());
}

#[test]
fn zero_fill_trend_produces_dense_hourly_and_daily_buckets() {
    use chrono::{DateTime, TimeDelta, Utc};
    use socrates_chat_backend::observability::error_fingerprints::zero_fill_trend_for_test;

    let now = DateTime::parse_from_rfc3339("2026-12-06T12:30:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let from_24h = now - TimeDelta::hours(24);
    let bucket = DateTime::parse_from_rfc3339("2026-12-05T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let sparse = [("fp", bucket, 5)];
    let hourly = zero_fill_trend_for_test(&sparse, from_24h, now, false);
    assert_eq!(hourly.len(), 25);
    assert_eq!(hourly[0].1, 5);
    assert!(hourly[1..].iter().all(|(_, count)| *count == 0));

    let from_30d = now - TimeDelta::hours(720);
    let daily = zero_fill_trend_for_test(&sparse, from_30d, now, true);
    assert_eq!(daily.len(), 31);
    assert_eq!(daily.iter().map(|(_, count)| *count).sum::<i64>(), 5);
}

//! PostgreSQL 的 timestamptz 最早只到西元前 4714 年 11 月 24 日（格里曆）。更早的時間要在進資料庫前回 400，不能變成 500 或 503。

use crate::common;

use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;

const TOO_EARLY: &str = "-4713-11-23T23:59:59Z";
const EARLIEST: &str = "-4713-11-24T00:00:00Z";
const LATEST_PARSEABLE: &str = "%2B262142-12-31T23:59:59Z";

fn cursor(value: &Value) -> String {
    URL_SAFE_NO_PAD.encode(value.to_string())
}

#[sqlx::test]
async fn admin_time_filters_reject_dates_before_the_database_range(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    for path in [
        "/api/admin/audit-logs",
        "/api/admin/diagnostics",
        "/api/admin/traces",
    ] {
        for name in ["from", "to"] {
            let url = format!("{path}?{name}={TOO_EARLY}");
            let res = send(&app, get(&url, Some(&a.admin))).await;
            assert_json_error(res, StatusCode::BAD_REQUEST, "invalid_filter").await;
        }
        let url = format!("{path}?from={EARLIEST}&to={LATEST_PARSEABLE}");
        let res = send(&app, get(&url, Some(&a.admin))).await;
        assert_eq!(res.status(), StatusCode::OK, "{url}");
    }
}

#[sqlx::test]
async fn list_cursors_reject_dates_before_the_database_range(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let id = uuid::Uuid::nil();
    for (path, resource, cookie) in [
        ("/api/activities", "activities", &a.teacher),
        ("/api/conversations", "conversations", &a.student),
    ] {
        for (time, expected) in [
            (TOO_EARLY, StatusCode::BAD_REQUEST),
            (EARLIEST, StatusCode::OK),
        ] {
            let url = format!(
                "{path}?cursor={}",
                cursor(&json!([1, resource, [time, id]]))
            );
            let res = send(&app, get(&url, Some(cookie))).await;
            assert_eq!(res.status(), expected, "{url}");
            if expected == StatusCode::BAD_REQUEST {
                assert_json_error(res, expected, "invalid_cursor").await;
            }
        }
    }
}

/// 稽核紀錄的游標帶有篩選條件的雜湊，所以從真的下一頁游標改掉時間。
#[sqlx::test]
async fn an_audit_cursor_with_an_out_of_range_date_is_invalid(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let first = send(&app, get("/api/admin/audit-logs?limit=1", Some(&a.admin))).await;
    let next = json_body(first).await["next_cursor"]
        .as_str()
        .expect("seeding writes more than one audit row")
        .to_owned();
    let mut decoded: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(next).unwrap()).unwrap();
    decoded[2]["created_at"] = json!(TOO_EARLY);
    let url = format!("/api/admin/audit-logs?limit=1&cursor={}", cursor(&decoded));
    let res = send(&app, get(&url, Some(&a.admin))).await;
    assert_json_error(res, StatusCode::BAD_REQUEST, "invalid_cursor").await;
}

#[sqlx::test]
async fn announcements_reject_start_dates_before_the_database_range(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let body = json!({"kind": "general", "text_zh_tw": "公告", "starts_at": TOO_EARLY});
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/announcements",
            Some(&a.admin),
            Some(body),
        ),
    )
    .await;
    assert_json_error(res, StatusCode::BAD_REQUEST, "invalid_period").await;
}

//! 直接存取資料庫的稽核登記（S-09.3：每次存取都留紀錄；合成資料）。
use crate::common;

use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use common::*;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

async fn record(
    pool: &PgPool,
    email: &str,
    reason: &str,
    accessed_at: Option<&str>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("SELECT record_database_access($1, $2, 'socrates-db', $3::timestamptz)")
        .bind(email)
        .bind(reason)
        .bind(accessed_at)
        .fetch_one(pool)
        .await
}

async fn listed(app: &axum::Router, admin: &str) -> Vec<Value> {
    let res = send(
        app,
        json_req(
            "GET",
            "/api/admin/audit-logs?action=database_accessed",
            Some(admin),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await["items"].as_array().unwrap().clone()
}

#[sqlx::test]
async fn recorded_access_is_listed_for_admins(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;

    record(&pool, " Admin@Example.com ", "  核對合成回饋  ", None)
        .await
        .unwrap();

    let items = listed(&app, &a.admin).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["actor_email"], "admin@example.com");
    assert_eq!(items[0]["target"], "socrates-db");
    assert_eq!(items[0]["reason"], "核對合成回饋");
}

#[sqlx::test]
async fn backfill_keeps_the_access_time_and_says_so(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;

    record(
        &pool,
        "admin@example.com",
        "核對合成回饋",
        Some("2026-01-02T03:04:05Z"),
    )
    .await
    .unwrap();

    let items = listed(&app, &a.admin).await;
    let created: DateTime<Utc> = items[0]["created_at"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        created,
        "2026-01-02T03:04:05Z".parse::<DateTime<Utc>>().unwrap()
    );
    let reason = items[0]["reason"].as_str().unwrap();
    assert!(reason.contains("補登"), "{reason}");
    assert!(reason.ends_with("核對合成回饋"), "{reason}");
}

#[sqlx::test]
async fn only_an_active_admin_with_a_reason_and_a_past_time_is_recorded(pool: PgPool) {
    let app = test_app(pool.clone());
    seed_actors(&app).await;
    let rejected = |result: Result<Uuid, sqlx::Error>, expected: &str| {
        let error = result.unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    };

    rejected(
        record(&pool, "student@example.com", "理由", None).await,
        "system administrator",
    );
    rejected(
        record(&pool, "nobody@example.com", "理由", None).await,
        "system administrator",
    );
    rejected(
        record(&pool, "admin@example.com", " \n ", None).await,
        "reason is required",
    );
    rejected(
        record(
            &pool,
            "admin@example.com",
            "理由",
            Some("2999-01-01T00:00:00Z"),
        )
        .await,
        "in the future",
    );
    sqlx::query("UPDATE users SET disabled_at = now() WHERE email = 'admin@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    rejected(
        record(&pool, "admin@example.com", "理由", None).await,
        "system administrator",
    );

    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE action = 'database_accessed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
}

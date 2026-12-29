use super::common::*;
use axum::{Router, http::StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn setup(pool: &PgPool) -> (Router, Actors, Uuid) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let student = sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
        .fetch_one(pool)
        .await
        .unwrap();
    (app, actors, student)
}

fn body(request_id: Uuid) -> Value {
    json!({"request_id": request_id, "points": 50, "reason": "合成測試獎勵"})
}

async fn grant(app: &Router, cookie: Option<&str>, student: Uuid, body: Value) -> StatusCode {
    send(
        app,
        json_req(
            "POST",
            &format!("/api/admin/students/{student}/points"),
            cookie,
            Some(body),
        ),
    )
    .await
    .status()
}

#[sqlx::test]
async fn grant_is_atomic_audited_and_idempotent(pool: PgPool) {
    let (app, a, student) = setup(&pool).await;
    let request_id = Uuid::new_v4();
    let (one, two) = tokio::join!(
        grant(&app, Some(&a.admin), student, body(request_id)),
        grant(&app, Some(&a.admin), student, body(request_id)),
    );
    assert_eq!((one, two), (StatusCode::NO_CONTENT, StatusCode::NO_CONTENT));
    let rows: (i64, i64) =
        sqlx::query_as("SELECT count(*), sum(delta)::bigint FROM point_ledger WHERE user_id = $1")
            .bind(student)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rows, (1, 50));
    let audit: Vec<(Uuid, String, Option<String>, Value)> = sqlx::query_as(
        "SELECT actor_id, target_email, reason, new_value FROM audit_logs WHERE action = 'points_granted'"
    ).fetch_all(&pool).await.unwrap();
    assert_eq!(audit.len(), 1);
    let actor: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = 'admin@example.com'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(audit[0].0, actor);
    assert_eq!(audit[0].1, student.to_string());
    assert_eq!(audit[0].2.as_deref(), Some("合成測試獎勵"));
    assert_eq!(audit[0].3["delta"], 50);
    let response = send(&app, get("/api/points", Some(&a.student))).await;
    assert_eq!(json_body(response).await["balance"], 50);
    let response = send(&app, get("/api/dashboard/me", Some(&a.student))).await;
    assert_eq!(json_body(response).await["points_earned"], 0);
    let mut changed = body(request_id);
    changed["points"] = json!(51);
    assert_eq!(
        grant(&app, Some(&a.admin), student, changed).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        grant(&app, Some(&a.admin), student, body(Uuid::new_v4())).await,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test]
async fn only_admin_can_grant_and_bad_input_never_changes_ledger(pool: PgPool) {
    let (app, a, student) = setup(&pool).await;
    assert_eq!(
        grant(&app, None, student, body(Uuid::new_v4())).await,
        StatusCode::UNAUTHORIZED
    );
    for cookie in [&a.student, &a.teacher, &a.outsider] {
        assert_eq!(
            grant(&app, Some(cookie), student, body(Uuid::new_v4())).await,
            StatusCode::FORBIDDEN
        );
    }
    for patch in [
        json!({"points": 0}),
        json!({"points": -1}),
        json!({"points": 1.5}),
        json!({"points": 2147483648_i64}),
        json!({"reason": "  "}),
        json!({"reason": "x".repeat(501)}),
        json!({"reason": "a\u{0000}b"}),
        json!({"request_id": "bad"}),
        json!({"extra": true}),
    ] {
        let mut payload = body(Uuid::new_v4());
        for (key, value) in patch.as_object().unwrap() {
            payload[key] = value.clone();
        }
        assert_eq!(
            grant(&app, Some(&a.admin), student, payload).await,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        grant(&app, Some(&a.admin), Uuid::new_v4(), body(Uuid::new_v4())).await,
        StatusCode::NOT_FOUND
    );
    for email in [
        "admin@example.com",
        "teacher@example.com",
        "outsider@example.com",
    ] {
        let id = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind(email)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            grant(&app, Some(&a.admin), id, body(Uuid::new_v4())).await,
            StatusCode::CONFLICT
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM point_ledger")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test]
async fn failed_audit_rolls_back_the_points(pool: PgPool) {
    let (app, a, student) = setup(&pool).await;
    sqlx::query("ALTER TABLE audit_logs ADD CONSTRAINT reject_test_grants CHECK (action <> 'points_granted')").execute(&pool).await.unwrap();
    assert_eq!(
        grant(&app, Some(&a.admin), student, body(Uuid::new_v4())).await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM point_ledger")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

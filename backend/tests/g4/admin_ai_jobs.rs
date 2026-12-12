use crate::common;

use axum::http::StatusCode;
use common::*;
use sqlx::PgPool;
use uuid::Uuid;

const ADMIN_AI_JOBS: &str = "/api/admin/ai-jobs";

#[sqlx::test]
async fn admin_ai_jobs_requires_admin_and_masks_sensitive_content(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(actors.student.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            send(&app, get(ADMIN_AI_JOBS, cookie)).await.status(),
            expected
        );
    }

    let conv = start_conversation(&app, &actors).await;
    let conv_id: Uuid = conv.parse().unwrap();

    // Seed a pending summary (stale > 5 minutes) with sensitive text that MUST NEVER leak
    sqlx::query(
        "INSERT INTO summaries (conversation_id, status, attempt, stance, reasons, claim, started_at)
         VALUES ($1, 'pending', 1, 'SECRET-STANCE-TEXT', 'SECRET-REASON-TEXT', 'SECRET-CLAIM-TEXT', now() - interval '10 minutes')",
    )
    .bind(conv_id)
    .execute(&pool)
    .await
    .unwrap();

    let res = send(&app, get(ADMIN_AI_JOBS, Some(&actors.admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["summary"]["pending"], 1);
    assert_eq!(body["summary"]["stale"], 1);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "summary");
    assert_eq!(items[0]["status"], "pending");
    assert_eq!(items[0]["stale"], true);
    assert_eq!(items[0]["conversation_id"], conv);
    let raw = body.to_string();
    assert!(!raw.contains("SECRET-STANCE-TEXT"));
    assert!(!raw.contains("SECRET-REASON-TEXT"));
    assert!(!raw.contains("SECRET-CLAIM-TEXT"));

    let res = send(
        &app,
        get(
            &format!("{ADMIN_AI_JOBS}?status=pending&kind=summary"),
            Some(&actors.admin),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["items"].as_array().unwrap().len(), 1);

    let res = send(
        &app,
        get(
            &format!("{ADMIN_AI_JOBS}?status=bogus"),
            Some(&actors.admin),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

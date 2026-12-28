use crate::common;

use axum::http::StatusCode;
use common::*;
use serde_json::json;
use sqlx::PgPool;

const AUDIT: &str = "/api/admin/audit-logs";

#[sqlx::test]
async fn audit_logs_require_admin_and_support_filters_and_pagination(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(actors.student.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(actors.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(send(&app, get(AUDIT, cookie)).await.status(), expected);
    }

    // Seed two distinct audit actions via API (add teacher + toggle maintenance)
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&actors.admin),
            Some(json!({ "email": "audit-teacher@example.com" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let res = send(
        &app,
        json_req(
            "PUT",
            "/api/admin/maintenance",
            Some(&actors.admin),
            Some(json!({ "enabled": true })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let res = send(&app, get(AUDIT, Some(&actors.admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let items = body["items"].as_array().unwrap();
    assert!(items.len() >= 2, "{body}");

    let res = send(
        &app,
        get(
            &format!("{AUDIT}?action=teacher_added&target=audit-teacher"),
            Some(&actors.admin),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let filtered = json_body(res).await;
    assert_eq!(filtered["items"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["items"][0]["action"], "teacher_added");
    assert_eq!(filtered["items"][0]["target"], "audit-teacher@example.com");

    // Pagination
    let res = send(&app, get(&format!("{AUDIT}?limit=1"), Some(&actors.admin))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let p1 = json_body(res).await;
    let cursor = p1["next_cursor"].as_str().expect("next_cursor");
    let res = send(
        &app,
        get(
            &format!("{AUDIT}?limit=1&cursor={cursor}"),
            Some(&actors.admin),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let p2 = json_body(res).await;
    assert_ne!(p1["items"][0]["id"], p2["items"][0]["id"]);
}

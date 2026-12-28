use crate::common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::json;
use sqlx::PgPool;

async fn roles_of(app: &Router, cookie: &str) -> serde_json::Value {
    json_body(send(app, get("/api/me", Some(cookie))).await).await["roles"].clone()
}

async fn admin_cookie(app: &Router) -> String {
    login_as(app, "sub-admin", "admin@example.com").await
}

#[sqlx::test]
async fn plain_user_has_no_roles(pool: PgPool) {
    let app = test_app(pool);
    let c = login_as(&app, "sub-1", "nobody@example.com").await;
    let roles = roles_of(&app, &c).await;
    assert_eq!(
        roles,
        json!({"admin": false, "teacher": false, "student": false})
    );
}

#[sqlx::test]
async fn admin_adds_teacher_before_and_after_first_login(pool: PgPool) {
    let app = test_app(pool);
    let admin = admin_cookie(&app).await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&admin),
            Some(json!({"email": " Teach@Example.com "})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let t = login_as(&app, "sub-t", "teach@example.com").await;
    assert_eq!(roles_of(&app, &t).await["teacher"], true);

    let other = login_as(&app, "sub-o", "other@example.com").await;
    assert_eq!(roles_of(&app, &other).await["teacher"], false);
    send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&admin),
            Some(json!({"email": "other@example.com"})),
        ),
    )
    .await;
    assert_eq!(roles_of(&app, &other).await["teacher"], true);

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&admin),
            Some(json!({"email": "other@example.com"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = send(
        &app,
        json_req(
            "DELETE",
            "/api/admin/teachers/other@example.com",
            Some(&admin),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(roles_of(&app, &other).await["teacher"], false);

    let list = json_body(send(&app, get("/api/admin/teachers", Some(&admin))).await).await;
    assert_eq!(list["emails"], json!(["teach@example.com"]));
}

#[sqlx::test]
async fn teacher_management_is_admin_only(pool: PgPool) {
    let app = test_app(pool);
    let admin = admin_cookie(&app).await;
    send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&admin),
            Some(json!({"email": "t@example.com"})),
        ),
    )
    .await;
    let teacher = login_as(&app, "sub-t", "t@example.com").await;
    let student = login_as(&app, "sub-s", "s@example.com").await;

    for cookie in [Some(teacher.as_str()), Some(student.as_str()), None] {
        let expected = if cookie.is_some() {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNAUTHORIZED
        };
        let res = send(&app, get("/api/admin/teachers", cookie)).await;
        assert_eq!(res.status(), expected);
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/admin/teachers",
                cookie,
                Some(json!({"email": "x@example.com"})),
            ),
        )
        .await;
        assert_eq!(res.status(), expected);
    }
}

#[sqlx::test]
async fn invalid_teacher_email_is_rejected(pool: PgPool) {
    let app = test_app(pool);
    let admin = admin_cookie(&app).await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&admin),
            Some(json!({"email": "not-an-email"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_email");
}

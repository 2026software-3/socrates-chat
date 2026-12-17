use crate::common;

use axum::http::StatusCode;
use common::*;
use serde_json::json;
use sqlx::PgPool;

#[derive(Clone, Copy)]
enum As {
    Admin,
    Teacher,
    Student,
}

struct Removed {
    method: &'static str,
    path: &'static str,
    as_: As,
    body: Option<&'static str>,
    statuses: &'static [StatusCode],
    not_in_openapi: Option<(&'static str, &'static str)>,
}

const NOT_FOUND: &[StatusCode] = &[StatusCode::NOT_FOUND];

const REMOVED: &[Removed] = &[
    Removed {
        method: "GET",
        path: "/api/admin/topics",
        as_: As::Admin,
        body: Some(r#"{"title":"T"}"#),
        statuses: NOT_FOUND,
        not_in_openapi: Some(("/api/admin/topics", "get")),
    },
    Removed {
        method: "POST",
        path: "/api/admin/topics",
        as_: As::Admin,
        body: Some(r#"{"title":"T"}"#),
        statuses: NOT_FOUND,
        not_in_openapi: Some(("/api/admin/topics", "post")),
    },
    Removed {
        method: "PATCH",
        path: "/api/admin/topics/{topic}",
        as_: As::Admin,
        body: Some(r#"{"title":"T"}"#),
        statuses: NOT_FOUND,
        not_in_openapi: Some(("/api/admin/topics/{id}", "patch")),
    },
    Removed {
        method: "GET",
        path: "/api/available",
        as_: As::Student,
        body: None,
        statuses: NOT_FOUND,
        not_in_openapi: None,
    },
    Removed {
        method: "GET",
        path: "/api/teacher/summaries",
        as_: As::Teacher,
        body: None,
        statuses: NOT_FOUND,
        not_in_openapi: None,
    },
    Removed {
        method: "POST",
        path: "/api/students/student@example.com/delete",
        as_: As::Teacher,
        body: Some(r#"{"confirm_email":"student@example.com"}"#),
        statuses: &[StatusCode::NOT_FOUND, StatusCode::METHOD_NOT_ALLOWED],
        not_in_openapi: None,
    },
];

#[sqlx::test]
async fn removed_routes_stay_removed(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = json_body(
        send(
            &app,
            json_req(
                "POST",
                "/api/topics",
                Some(&a.admin),
                Some(json!({"title":"Before"})),
            ),
        )
        .await,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let openapi = json_body(send(&app, get("/api/openapi.json", None)).await).await;

    for r in REMOVED {
        let cookie = match r.as_ {
            As::Admin => &a.admin,
            As::Teacher => &a.teacher,
            As::Student => &a.student,
        };
        let path = r.path.replace("{topic}", &topic);
        let body = r.body.map(|b| serde_json::from_str(b).unwrap());
        let res = send(&app, json_req(r.method, &path, Some(cookie), body)).await;
        assert!(
            r.statuses.contains(&res.status()),
            "{} {} should be gone, got {}",
            r.method,
            r.path,
            res.status()
        );
        if let Some((doc_path, doc_method)) = r.not_in_openapi {
            assert!(
                openapi["paths"][doc_path][doc_method].is_null(),
                "OpenAPI still documents {doc_method} {doc_path}"
            );
        }
    }

    let students: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE email = 'student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(students, 1);
    let audits: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE action = 'student_deleted'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audits, 0);
}

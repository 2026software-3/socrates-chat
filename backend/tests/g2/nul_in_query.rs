//! PostgreSQL 的 text 存不了空字元（U+0000）。查詢字串帶 `%00` 時要在進資料庫前回 400，不能變成 500。

use crate::common;

use axum::http::StatusCode;
use common::*;
use sqlx::PgPool;

#[sqlx::test]
async fn text_query_parameters_reject_nul_before_reaching_the_database(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let students = format!("/api/classrooms/{}/students?q=%00", a.classroom);

    for (path, cookie) in [
        ("/api/books?q=%00", &a.teacher),
        ("/api/books?q=ethics%00", &a.teacher),
        ("/api/books/search?q=%00", &a.teacher),
        ("/api/book-works?q=%00", &a.teacher),
        ("/api/book-works?q=a%00b", &a.teacher),
        ("/api/summaries?q=%00", &a.teacher),
        ("/api/summaries?topic=%00", &a.teacher),
        (students.as_str(), &a.teacher),
        ("/api/admin/audit-logs?action=%00", &a.admin),
        ("/api/admin/audit-logs?target=%00", &a.admin),
        ("/api/admin/ai-jobs?kind=%00", &a.admin),
        ("/api/admin/traces?route=%00", &a.admin),
    ] {
        let res = send(&app, get(path, Some(cookie))).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(
            json_body(res).await["error"]["code"],
            "invalid_filter",
            "{path}"
        );
    }
}

#[sqlx::test]
async fn an_escaped_percent_sign_is_ordinary_search_text(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;

    // `%2500` 解碼後是文字「%00」，不是空字元
    for path in ["/api/books?q=%2500", "/api/book-works?q=%2500"] {
        let res = send(&app, get(path, Some(&a.teacher))).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
    }
}

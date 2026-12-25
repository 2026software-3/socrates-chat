//! PostgreSQL 的 text 與 jsonb 存不了空字元（U+0000）。JSON 內容帶空字元是請求內容的問題，要回 400，不能變成 500。

use crate::common;

use axum::{http::StatusCode, response::IntoResponse};
use common::*;
use serde_json::json;
use socrates_chat_backend::error::ApiError;
use sqlx::PgPool;

const NUL_TEXT: &str = "合成\u{0}內容";

#[sqlx::test]
async fn json_text_with_nul_is_a_bad_request(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "題目").await;
    let activity = create_activity(&app, &a, "活動", &topic).await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&a.teacher),
            Some(json!({"title": "書名"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let book = json_body(res).await["id"].as_str().unwrap().to_string();

    let classroom_path = format!("/api/classrooms/{}", a.classroom);
    let topic_path = format!("/api/topics/{topic}");
    let activity_path = format!("/api/activities/{activity}");
    let book_path = format!("/api/books/{book}");
    for (method, path, body) in [
        ("POST", "/api/classrooms", json!({"name": NUL_TEXT})),
        ("PATCH", &classroom_path, json!({"name": NUL_TEXT})),
        ("POST", "/api/topics", json!({"title": NUL_TEXT})),
        (
            "POST",
            "/api/topics",
            json!({"title": "題目", "guiding_questions": [NUL_TEXT]}),
        ),
        ("PATCH", &topic_path, json!({"title": NUL_TEXT})),
        ("PATCH", &topic_path, json!({"description": NUL_TEXT})),
        (
            "POST",
            "/api/activities",
            json!({"title": NUL_TEXT, "topic_ids": [topic], "classroom_id": a.classroom}),
        ),
        ("PATCH", &activity_path, json!({"title": NUL_TEXT})),
        ("POST", "/api/books", json!({"title": NUL_TEXT})),
        (
            "PUT",
            &book_path,
            json!({"title": "書名", "description": NUL_TEXT}),
        ),
    ] {
        let res = send(
            &app,
            json_req(method, path, Some(&a.teacher), Some(body.clone())),
        )
        .await;
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "{method} {path} {body}"
        );
        assert_eq!(
            json_body(res).await["error"]["code"],
            "bad_request",
            "{method} {path} {body}"
        );
    }
}

#[sqlx::test]
async fn jsonb_with_nul_is_a_bad_request(pool: PgPool) {
    let error = sqlx::query("SELECT $1::text::jsonb")
        .bind(json!({"text": NUL_TEXT}).to_string())
        .execute(&pool)
        .await
        .unwrap_err();
    let res = ApiError::from(error).into_response();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

use crate::common;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test]
async fn create_activity_with_multiple_topics_preserves_order(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let t1 = create_topic(&app, &a, "電車難題").await;
    let t2 = create_topic(&app, &a, "說謊可以嗎").await;
    let t3 = create_topic(&app, &a, "自由意志存在嗎").await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "倫理學討論",
                "classroom_id": a.classroom,
                "topic_ids": [&t2, &t1, &t3]
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let body = json_body(res).await;
    let id = body["id"].as_str().unwrap();

    let expected_order = json!([&t2, &t1, &t3]);
    assert_eq!(body["topic_ids"], expected_order);

    let res = send(
        &app,
        get(&format!("/api/activities/{id}"), Some(&a.teacher)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let got = json_body(res).await;
    assert_eq!(got["topic_ids"], expected_order);

    let res = send(&app, get("/api/activities", Some(&a.teacher))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = json_body(res).await;
    let act = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id)
        .unwrap();
    assert_eq!(act["topic_ids"], expected_order);
}

#[sqlx::test]
async fn create_activity_validates_topic_ids(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let t1 = create_topic(&app, &a, "電車難題").await;
    let t2 = create_topic(&app, &a, "說謊可以嗎").await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "無題目活動",
                "classroom_id": a.classroom,
                "topic_ids": []
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "缺少題目活動",
                "classroom_id": a.classroom
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "重複題目活動",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &t2, &t1]
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let ghost = Uuid::new_v4().to_string();
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "幽靈題目活動",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &ghost]
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let t3 = create_topic(&app, &a, "自由意志存在嗎").await;
    let t4 = create_topic(&app, &a, "道德相對主義").await;
    let t5 = create_topic(&app, &a, "心靈與身體").await;
    let t6 = create_topic(&app, &a, "認識論難題").await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "超過五題活動",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &t2, &t3, &t4, &t5, &t6]
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");
}

#[sqlx::test]
async fn patch_activity_topics_before_conversations(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let t1 = create_topic(&app, &a, "電車難題").await;
    let t2 = create_topic(&app, &a, "說謊可以嗎").await;
    let t3 = create_topic(&app, &a, "自由意志存在嗎").await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "活動",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &t2]
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    let path = format!("/api/activities/{id}");

    let patch = |body: Value| {
        let app = app.clone();
        let path = path.clone();
        let cookie = a.teacher.clone();
        async move { send(&app, json_req("PATCH", &path, Some(&cookie), Some(body))).await }
    };

    let res = patch(json!({"topic_ids": [&t2, &t1]})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["topic_ids"], json!([&t2, &t1]));

    let res = patch(json!({"topic_ids": [&t2, &t3]})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["topic_ids"], json!([&t2, &t3]));

    let res = patch(json!({"topic_ids": [&t3]})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["topic_ids"], json!([&t3]));

    let res = patch(json!({"topic_ids": []})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let res = patch(json!({"topic_ids": null})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let res = patch(json!({"topic_ids": [&t3, &t3]})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");

    let t4 = create_topic(&app, &a, "道德相對主義").await;
    let t5 = create_topic(&app, &a, "心靈與身體").await;
    let t6 = create_topic(&app, &a, "認識論難題").await;
    let res = patch(json!({"topic_ids": [&t1, &t2, &t3, &t4, &t5, &t6]})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_topic");
}

#[sqlx::test]
async fn patch_activity_topics_locked_after_conversations(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let t1 = create_topic(&app, &a, "電車難題").await;
    let t2 = create_topic(&app, &a, "說謊可以嗎").await;
    let t3 = create_topic(&app, &a, "自由意志存在嗎").await;
    let t4 = create_topic(&app, &a, "道德相對主義").await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "第一週討論",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &t2]
            })),
        ),
    )
    .await;
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/activities/{id}/publish"),
            Some(&a.teacher),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let path = format!("/api/activities/{id}");
    let patch = |body: Value| {
        let app = app.clone();
        let path = path.clone();
        let cookie = a.teacher.clone();
        async move { send(&app, json_req("PATCH", &path, Some(&cookie), Some(body))).await }
    };

    let conv = start_from_activity(&app, &a.student, &id).await;

    let res = patch(json!({"topic_ids": [&t2, &t3]})).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "activity_topic_locked"
    );

    let res = patch(json!({"topic_ids": [&t3, &t2]})).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "activity_topic_locked"
    );

    let res = patch(json!({"topic_ids": [&t2, &t1]})).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "activity_topic_locked"
    );

    let res = patch(json!({"topic_ids": [&t1, &t2, &t3]})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["topic_ids"], json!([&t1, &t2, &t3]));

    let res = patch(json!({"topic_ids": [&t1, &t2, &t3, &t4]})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        json_body(res).await["topic_ids"],
        json!([&t1, &t2, &t3, &t4])
    );

    let res = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/conversations/{conv}"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let res = patch(json!({"topic_ids": [&t4, &t3]})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["topic_ids"], json!([&t4, &t3]));
}

#[sqlx::test]
async fn legacy_topic_id_only_replaces_the_first_topic(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let t1 = create_topic(&app, &a, "電車難題").await;
    let t2 = create_topic(&app, &a, "說謊可以嗎").await;
    let t3 = create_topic(&app, &a, "自由意志存在嗎").await;
    let t4 = create_topic(&app, &a, "道德相對主義").await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "舊欄位相容",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &t2, &t3]
            })),
        ),
    )
    .await;
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    let path = format!("/api/activities/{id}");
    let patch = |body: Value| {
        let app = app.clone();
        let path = path.clone();
        let cookie = a.teacher.clone();
        async move { send(&app, json_req("PATCH", &path, Some(&cookie), Some(body))).await }
    };

    let res = patch(json!({"topic_id": &t1})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["topic_ids"], json!([&t1, &t2, &t3]));

    let res = patch(json!({"topic_id": &t4})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["topic_ids"], json!([&t4, &t2, &t3]));
    assert_eq!(body["topic_id"], json!(&t4));

    let res = patch(json!({"topic_id": Uuid::new_v4()})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn first_topic_and_null_topic_conversations_stay_locked(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let t1 = create_topic(&app, &a, "電車難題").await;
    let t2 = create_topic(&app, &a, "說謊可以嗎").await;
    let t3 = create_topic(&app, &a, "自由意志存在嗎").await;

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(json!({
                "title": "鎖定",
                "classroom_id": a.classroom,
                "topic_ids": [&t1, &t2]
            })),
        ),
    )
    .await;
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    send(
        &app,
        json_req(
            "POST",
            &format!("/api/activities/{id}/publish"),
            Some(&a.teacher),
            None,
        ),
    )
    .await;
    start_from_activity(&app, &a.student, &id).await;

    let path = format!("/api/activities/{id}");
    let patch = |body: Value| {
        let app = app.clone();
        let path = path.clone();
        let cookie = a.teacher.clone();
        async move { send(&app, json_req("PATCH", &path, Some(&cookie), Some(body))).await }
    };

    let res = patch(json!({"topic_ids": [&t3, &t1, &t2]})).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "activity_topic_locked"
    );

    sqlx::query("UPDATE conversations SET topic_id = NULL")
        .execute(&pool)
        .await
        .unwrap();
    let res = patch(json!({"topic_ids": [&t3]})).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "activity_topic_locked"
    );
}

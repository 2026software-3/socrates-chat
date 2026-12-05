mod common;

use axum::http::StatusCode;
use common::{
    Actors, get, import_roster_linking_emails, json_body, json_req, login_as, seed_actors, send,
    test_app,
};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

async fn setup_activity(app: &axum::Router, actors: &Actors) -> (String, String, String) {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/topics",
            Some(&actors.admin),
            Some(json!({ "title": "蘇格拉底對話" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let t1 = json_body(res).await["id"].as_str().unwrap().to_owned();

    let res = send(
        app,
        json_req(
            "POST",
            "/api/topics",
            Some(&actors.admin),
            Some(json!({ "title": "倫理學入門" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let t2 = json_body(res).await["id"].as_str().unwrap().to_owned();

    let res = send(
        app,
        json_req(
            "POST",
            "/api/activities",
            Some(&actors.teacher),
            Some(json!({
                "title": "思想與制度",
                "classroom_id": actors.classroom,
                "topic_ids": [t1, t2]
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let activity = json_body(res).await["id"].as_str().unwrap().to_owned();
    (activity, t1, t2)
}

async fn publish(app: &axum::Router, teacher: &str, activity: &str) {
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/activities/{activity}/publish"),
            Some(teacher),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test(migrations = "./migrations")]
async fn catalog_includes_publisher_name_and_null_when_deleted(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let (activity, _, _) = setup_activity(&app, &actors).await;
    publish(&app, &actors.teacher, &activity).await;

    let res = send(&app, get("/api/catalog", Some(&actors.student))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let item = body["activities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == activity)
        .unwrap();
    assert!(item["publisher_name"].is_string());
    assert!(!item["publisher_name"].as_str().unwrap().is_empty());
    assert!(item.get("created_by").is_none());

    // 模擬發布人帳號已刪除（created_by 變為 NULL）
    let act_uuid = Uuid::parse_str(&activity).unwrap();
    sqlx::query("UPDATE activities SET created_by = NULL WHERE id = $1")
        .bind(act_uuid)
        .execute(&pool)
        .await
        .unwrap();

    let res = send(&app, get("/api/catalog", Some(&actors.student))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let item = body["activities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == activity)
        .unwrap();
    assert!(item["publisher_name"].is_null());
}

#[sqlx::test(migrations = "./migrations")]
async fn student_reads_active_activity_topic_books_with_scoped_fields(pool: PgPool) {
    let app = test_app(pool);
    let actors = seed_actors(&app).await;
    let (activity, t1, t2) = setup_activity(&app, &actors).await;

    // 建立兩本書目，指派到 t1 的書單，稍後將第二本停用
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(json!({
                "title": "理想國",
                "authors": "柏拉圖",
                "isbn": "9789570841527",
                "source_url": "https://example.test/republic",
                "description": "探討正義與城邦制度的經典對話錄。",
                "recommendation_note": "建議先讀第一卷角色對正義的辯論。"
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b1 = json_body(res).await;
    let w1 = b1["work_id"].as_str().unwrap().to_owned();

    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(json!({
                "title": "已停用參考書",
                "authors": "佚名"
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b2 = json_body(res).await;
    let b2_id = b2["id"].as_str().unwrap().to_owned();
    let w2 = b2["work_id"].as_str().unwrap().to_owned();

    let res = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/activities/{activity}/topics/{t1}/books"),
            Some(&actors.teacher),
            Some(json!({ "work_ids": [w1, w2] })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    // 停用第二本書的書目狀態
    let res = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/books/{b2_id}/status"),
            Some(&actors.admin),
            Some(json!({ "is_active": false })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    publish(&app, &actors.teacher, &activity).await;

    // t1 只回傳啟用中的第一本書，且欄位限定為學生端所需
    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&actors.student),
        ),
    )
    .await;
    let status = res.status();
    let body = json_body(res).await;
    assert_eq!(status, StatusCode::OK, "unexpected response: {body}");
    let books = body.as_array().unwrap();
    assert_eq!(books.len(), 1);
    let book = &books[0];
    assert_eq!(book["title"], "理想國");
    assert_eq!(book["authors"], "柏拉圖");
    assert_eq!(book["isbn"], "9789570841527");
    assert_eq!(book["source_url"], "https://example.test/republic");
    assert_eq!(book["description"], "探討正義與城邦制度的經典對話錄。");
    assert_eq!(
        book["recommendation_note"],
        "建議先讀第一卷角色對正義的辯論。"
    );
    assert!(book.get("is_active").is_none());
    assert!(book.get("created_by").is_none());
    assert!(book.get("updated_at").is_none());

    // t2 未指定推薦書單，回傳空陣列
    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t2}/books"),
            Some(&actors.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await.as_array().unwrap().len(), 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn activity_books_enforce_auth_and_catalog_visibility(pool: PgPool) {
    let app = test_app(pool);
    let actors = seed_actors(&app).await;
    let (activity, t1, _) = setup_activity(&app, &actors).await;

    // 未登入回傳 401
    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 活動尚未發布前，同班學生查詢回傳 404
    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&actors.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    publish(&app, &actors.teacher, &activity).await;

    // 非學生身分（outsider）回傳 403
    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&actors.outsider),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // 其他班級的學生查詢回傳 404
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/classrooms",
            Some(&actors.teacher),
            Some(json!({ "name": "其他班級" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let other_room = json_body(res).await["id"].as_str().unwrap().to_owned();
    let res = import_roster_linking_emails(
        &app,
        &actors.teacher,
        &other_room,
        "別班學生,20000000A,other@example.test",
    )
    .await;
    assert!(res.status().is_success());
    let other_class_student = login_as(&app, "sub-other", "other@example.test").await;

    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&other_class_student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    // 不屬於該活動的 topic_id 回傳 404
    let fake_topic = Uuid::new_v4();
    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{fake_topic}/books"),
            Some(&actors.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

mod common;

use axum::http::StatusCode;
use common::{
    Actors, add_student, get, import_roster_linking_emails, json_body, json_req, login_as,
    seed_actors, send, test_app,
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
async fn catalog_includes_publisher_name_imported_fallback_and_null_when_deleted(pool: PgPool) {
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

    // 發布人 display_name 為 NULL、僅有 imported_name 時，應透過 display_name_sql! 回傳 imported_name
    let act_uuid = Uuid::parse_str(&activity).unwrap();
    sqlx::query(
        "UPDATE users
         SET display_name = NULL, imported_name = '王老師'
         WHERE id = (SELECT created_by FROM activities WHERE id = $1)",
    )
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
    assert_eq!(item["publisher_name"], "王老師");

    // 模擬發布人帳號已刪除（created_by 變為 NULL）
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
async fn student_reads_active_activity_topic_books_by_language_and_work_status(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let (activity, t1, t2) = setup_activity(&app, &actors).await;

    // 作品 1：先建立英文版，再建立簡體與繁體版本，並將作品名稱單獨改為「理想國（作品）」
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(json!({
                "title": "The Republic",
                "authors": "Plato",
                "language": "en",
                "isbn": "9780140455113",
                "source_url": "https://example.test/republic-en",
                "description": "Plato's dialogue on justice.",
                "recommendation_note": "Start with Book I."
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let b_en = json_body(res).await;
    let w1 = b_en["work_id"].as_str().unwrap().to_owned();
    let w1_uuid = Uuid::parse_str(&w1).unwrap();

    // 插入同作品下的簡體中文版（zh-Hans）與繁體中文版（zh-TW）
    sqlx::query(
        "INSERT INTO books (work_id, title, authors, language, isbn, is_active)
         VALUES ($1, '理想国（简体）', '柏拉图', 'zh-Hans', '9787100000001', true)",
    )
    .bind(w1_uuid)
    .execute(&pool)
    .await
    .unwrap();

    let zh_tw_edition_id: Uuid = sqlx::query_scalar(
        "INSERT INTO books (work_id, title, authors, language, isbn, source_url, description, recommendation_note, is_active)
         VALUES ($1, '理想國', '柏拉圖', 'zh-TW', '9789570841527', 'https://example.test/republic', '探討正義與城邦制度的經典對話錄。', '建議先讀第一卷角色對正義的辯論。', true)
         RETURNING id",
    )
    .bind(w1_uuid)
    .fetch_one(&pool)
    .await
    .unwrap();

    // 單獨修改作品名稱，驗證不會與版本書名混用
    sqlx::query("UPDATE book_works SET title = '理想國（作品）' WHERE id = $1")
        .bind(w1_uuid)
        .execute(&pool)
        .await
        .unwrap();

    // 作品 2：僅標示泛中文 `zh` 的版本（zh-TW 學生可讀）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(json!({
                "title": "倫理學導論",
                "authors": "亞里斯多德",
                "language": "zh"
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let w2 = json_body(res).await["work_id"].as_str().unwrap().to_owned();

    // 作品 3：僅有簡體版 `zh-Hans`，zh-TW 學生應略過此作品
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(json!({
                "title": "仅简体版著作",
                "authors": "测试作者",
                "language": "zh-Hans"
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let w3 = json_body(res).await["work_id"].as_str().unwrap().to_owned();

    // 作品 4：整部作品將被停用（book_works.is_active = false），即使版本仍啟用也須排除
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(json!({
                "title": "已停用作品之啟用版本",
                "authors": "佚名",
                "language": "zh-TW"
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let w4 = json_body(res).await["work_id"].as_str().unwrap().to_owned();
    let w4_uuid = Uuid::parse_str(&w4).unwrap();

    let res = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/activities/{activity}/topics/{t1}/books"),
            Some(&actors.teacher),
            Some(json!({ "work_ids": [w1, w2, w3, w4] })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    // 停用作品 4（整部作品停用，版本維持 is_active = true）
    sqlx::query("UPDATE book_works SET is_active = false WHERE id = $1")
        .bind(w4_uuid)
        .execute(&pool)
        .await
        .unwrap();

    publish(&app, &actors.teacher, &activity).await;

    // 1) zh-TW 學生：取得作品 1 的繁體版（不混用作品標題「理想國（作品）」，也不選英文/簡體版）與作品 2 的泛中文版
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
    assert_eq!(books.len(), 2);

    let republic = books.iter().find(|b| b["id"] == w1).unwrap();
    assert_eq!(republic["title"], "理想國");
    assert_eq!(republic["authors"], "柏拉圖");
    assert_eq!(republic["isbn"], "9789570841527");
    assert_eq!(republic["source_url"], "https://example.test/republic");
    assert_eq!(republic["description"], "探討正義與城邦制度的經典對話錄。");
    assert_eq!(
        republic["recommendation_note"],
        "建議先讀第一卷角色對正義的辯論。"
    );
    assert!(republic.get("is_active").is_none());
    assert!(republic.get("created_by").is_none());
    assert!(republic.get("updated_at").is_none());

    let ethics = books.iter().find(|b| b["id"] == w2).unwrap();
    assert_eq!(ethics["title"], "倫理學導論");

    // 2) 將同一班的英文介面學生加入名單，驗證其取得作品 1 的英文版且略過無英文版的作品 2~4
    let res = import_roster_linking_emails(
        &app,
        &actors.teacher,
        &actors.classroom,
        "英文學生,20000001A,en-student@example.test",
    )
    .await;
    assert!(res.status().is_success());
    let en_student = login_as(&app, "sub-en-student", "en-student@example.test").await;
    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&en_student),
            Some(json!({ "language": "en" })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&en_student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let en_books = json_body(res).await;
    let en_books = en_books.as_array().unwrap();
    assert_eq!(en_books.len(), 1);
    assert_eq!(en_books[0]["id"], w1);
    assert_eq!(en_books[0]["title"], "The Republic");
    assert_eq!(en_books[0]["authors"], "Plato");
    assert_eq!(en_books[0]["isbn"], "9780140455113");

    // 3) 停用作品 1 的繁體版本（英文版本仍啟用）：zh-TW 學生不再看到作品 1，en 學生仍可看到
    let res = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/books/{zh_tw_edition_id}/status"),
            Some(&actors.admin),
            Some(json!({ "is_active": false })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&actors.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let books_after = json_body(res).await;
    let books_after = books_after.as_array().unwrap();
    assert_eq!(books_after.len(), 1);
    assert_eq!(books_after[0]["id"], w2);

    let res = send(
        &app,
        get(
            &format!("/api/catalog/activities/{activity}/topics/{t1}/books"),
            Some(&en_student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await.as_array().unwrap().len(), 1);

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

/// 個人練習題目列的兩個數字（#858）。
async fn topic_counts(app: &axum::Router, cookie: &str, topic: &str) -> (i64, i64) {
    let res = send(app, get("/api/catalog", Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let item = body["topics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == topic)
        .unwrap();
    (
        item["book_count"].as_i64().unwrap(),
        item["practice_count"].as_i64().unwrap(),
    )
}

#[sqlx::test(migrations = "./migrations")]
async fn catalog_topics_count_active_books_and_own_practice(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let (activity, t1, t2) = setup_activity(&app, &actors).await;
    publish(&app, &actors.teacher, &activity).await;
    let other = add_student(&app, &actors, "other-sub", "other@example.com").await;
    assert_eq!(topic_counts(&app, &actors.student, &t1).await, (0, 0));

    // 四部作品：兩部可用（其中一部有兩個版本）、一部停用、一部的版本全部停用
    let mut works = Vec::new();
    for title in ["可用一", "可用二", "作品停用", "版本停用"] {
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/books",
                Some(&actors.teacher),
                Some(json!({ "title": title, "authors": "合成作者", "language": "zh-TW" })),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED);
        works.push(Uuid::parse_str(json_body(res).await["work_id"].as_str().unwrap()).unwrap());
    }
    let topic = Uuid::parse_str(&t1).unwrap();
    for work in &works {
        sqlx::query("INSERT INTO topic_books (topic_id, book_id) VALUES ($1, $2)")
            .bind(topic)
            .bind(work)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO books (work_id, title, authors, language) VALUES ($1, 'Second edition', '合成作者', 'en')")
        .bind(works[0])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE book_works SET is_active = false WHERE id = $1")
        .bind(works[2])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE books SET is_active = false WHERE work_id = $1")
        .bind(works[3])
        .execute(&pool)
        .await
        .unwrap();

    // 本人練習兩場（一場封存仍計入）、活動對話一場、別人練習一場
    let mut mine = Vec::new();
    for (cookie, body) in [
        (&actors.student, json!({ "topic_id": t1 })),
        (&actors.student, json!({ "topic_id": t1 })),
        (
            &actors.student,
            json!({ "activity_id": activity, "topic_id": t1 }),
        ),
        (&other, json!({ "topic_id": t1 })),
    ] {
        let res = send(
            &app,
            json_req("POST", "/api/conversations", Some(cookie), Some(body)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED);
        mine.push(Uuid::parse_str(json_body(res).await["id"].as_str().unwrap()).unwrap());
    }
    sqlx::query("UPDATE conversations SET archived_at = now() WHERE id = $1")
        .bind(mine[0])
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(topic_counts(&app, &actors.student, &t1).await, (2, 2));
    assert_eq!(topic_counts(&app, &actors.student, &t2).await, (0, 0));
    assert_eq!(topic_counts(&app, &other, &t1).await, (2, 1));

    // 刪除的對話不算
    let res = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/conversations/{}", mine[1]),
            Some(&actors.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(topic_counts(&app, &actors.student, &t1).await, (2, 1));

    // 教師題目庫的回傳不受影響
    let res = send(&app, get("/api/topics", Some(&actors.teacher))).await;
    let listed = json_body(res).await;
    assert!(listed[0].get("book_count").is_none());
    assert!(listed[0].get("practice_count").is_none());
}

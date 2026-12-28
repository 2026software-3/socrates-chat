//! 輸入上限（S-22）：剛好上限可存、超過就拒絕，而且舊資料超過新上限時仍能修改其他欄位。
use crate::common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::catalog::topic_translations::fill_missing;
use sqlx::PgPool;
use uuid::Uuid;

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Value,
) -> (StatusCode, Value) {
    let res = send(app, json_req(method, path, Some(cookie), Some(body))).await;
    let status = res.status();
    let text = text_body(res).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn rejected((status, body): (StatusCode, Value), code: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], code);
}

/// 看不見的字、換行與改變文字方向的字元都不能當標題。
const BAD_TITLES: [&str; 4] = ["\u{200b}", "一\n二", "一\u{202e}二", "  "];

#[sqlx::test]
async fn topic_title_and_description_are_limited(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let post = |body| call(&app, "POST", "/api/topics", &a.teacher, body);

    let title = "題".repeat(100);
    let (status, body) = post(json!({"title": format!(" {title} ")})).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["title"], title);
    let path = format!("/api/topics/{}", body["id"].as_str().unwrap());

    for bad in BAD_TITLES.into_iter().chain([&*"題".repeat(101)]) {
        rejected(post(json!({"title": bad})).await, "invalid_title");
        rejected(
            call(&app, "PATCH", &path, &a.teacher, json!({"title": bad})).await,
            "invalid_title",
        );
    }
    rejected(
        post(json!({"title": "題目", "description": "字".repeat(2001)})).await,
        "invalid_activity_description",
    );
    rejected(
        post(json!({"title": "題目", "guiding_questions": ["\u{200b}"]})).await,
        "invalid_guiding_questions",
    );
}

#[sqlx::test]
async fn topic_translations_are_limited_to_twice_the_source(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let post = |title: usize, question: usize| {
        let translations =
            json!({"en": {"title": "t".repeat(title), "q:為什麼？": "q".repeat(question)}});
        let body = json!({"title": "題目", "guiding_questions": ["為什麼？"], "translations": translations});
        call(&app, "POST", "/api/topics", &a.teacher, body)
    };
    let (status, body) = post(200, 400).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["translations"]["en"]["title"], "t".repeat(200));
    rejected(post(201, 400).await, "invalid_translation");
    rejected(post(200, 401).await, "invalid_translation");
}

#[sqlx::test]
async fn overlong_machine_translations_are_not_saved(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "題目").await;
    sqlx::query("UPDATE topics SET translations = '{}'")
        .execute(&pool)
        .await
        .unwrap();
    let overlong = Box::leak(format!("\"{}\"", "x".repeat(201)).into_boxed_str());
    let ai = FakeAi::with(vec![]);
    ai.topic_translation_scripts
        .lock()
        .unwrap()
        .extend((0..2).map(|_| Script::Reply(vec![overlong])));
    let state = socrates_chat_backend::AppState::new(
        pool.clone(),
        test_config(),
        std::sync::Arc::new(FakeIdentity),
        ai,
    );
    fill_missing(&state).await.unwrap();
    let saved: Value = sqlx::query_scalar("SELECT translations FROM topics WHERE id = $1")
        .bind(Uuid::parse_str(&topic).unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, json!({}));
}

#[sqlx::test]
async fn activity_title_and_description_are_limited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "題目").await;
    let post = |title: &str, description: &str| {
        let body = json!({"title": title, "description": description,
            "classroom_id": a.classroom, "topic_ids": [topic]});
        call(&app, "POST", "/api/activities", &a.teacher, body)
    };
    let (status, body) = post(&"活".repeat(100), &"說\n".repeat(1000)).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = body["id"].as_str().unwrap();
    let path = format!("/api/activities/{id}");
    let patch = |body| call(&app, "PATCH", &path, &a.teacher, body);

    for bad in BAD_TITLES.into_iter().chain([&*"活".repeat(101)]) {
        rejected(post(bad, "").await, "invalid_title");
        rejected(patch(json!({"title": bad})).await, "invalid_title");
    }
    let long = "說".repeat(2001);
    rejected(post("活動", &long).await, "invalid_activity_description");
    rejected(
        patch(json!({"description": long})).await,
        "invalid_activity_description",
    );

    // 上限訂定之前的長內容：表單會把沒改的欄位一起送出，仍要能只改截止時間
    let old_title = "舊".repeat(300);
    sqlx::query("UPDATE activities SET title = $2, description = $3 WHERE id = $1")
        .bind(Uuid::parse_str(id).unwrap())
        .bind(&old_title)
        .bind(&long)
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = patch(json!({"title": old_title, "description": long,
        "closes_at": "2099-01-01T00:00:00Z"}))
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["title"], old_title);
    rejected(
        patch(json!({"title": format!("{old_title}改")})).await,
        "invalid_title",
    );
}

#[sqlx::test]
async fn topics_older_than_the_limit_can_still_be_edited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "題目").await;
    let old_title = "舊".repeat(300);
    sqlx::query("UPDATE topics SET title = $1")
        .bind(&old_title)
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/api/topics/{topic}"),
        &a.teacher,
        json!({"title": old_title, "guiding_questions": ["為什麼？"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["guiding_questions"], json!(["為什麼？"]));
}

#[sqlx::test]
async fn classrooms_older_than_the_limit_can_still_be_edited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let (old_name, old_label) = ("舊".repeat(255), "年".repeat(100));
    sqlx::query("UPDATE classrooms SET name = $1, year_label = $2")
        .bind(&old_name)
        .bind(&old_label)
        .execute(&pool)
        .await
        .unwrap();
    let path = format!("/api/classrooms/{}", a.classroom);
    let patch = |body| call(&app, "PATCH", &path, &a.teacher, body);
    let (status, body) =
        patch(json!({"name": old_name, "year_label": old_label, "description": "新說明"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["description"], "新說明");
    for bad in BAD_TITLES {
        rejected(patch(json!({"name": bad})).await, "invalid_classroom_name");
    }
    rejected(
        patch(json!({"year_label": "年".repeat(31)})).await,
        "invalid_classroom_year_label",
    );
}

#[sqlx::test]
async fn announcements_older_than_the_limit_can_still_be_edited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let old = "舊".repeat(1000);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO announcements (kind, text_zh_tw, text_en, text_es, pending_languages, starts_at, enabled)
         VALUES ('general', $1, 'a', 'b', '{}', now(), true) RETURNING id",
    )
    .bind(&old)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, body) = call(
        &app,
        "PATCH",
        &format!("/api/admin/announcements/{id}"),
        &a.admin,
        json!({"text_zh_tw": old, "enabled": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], false);
}

#[sqlx::test]
async fn staff_emails_are_limited(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let email = |length: usize| format!("{}@example.com", "a".repeat(length - 12));
    for path in ["/api/admin/teachers", "/api/admin/admins"] {
        let (status, _) = call(&app, "POST", path, &a.admin, json!({"email": email(254)})).await;
        assert!(status.is_success());
        rejected(
            call(&app, "POST", path, &a.admin, json!({"email": email(255)})).await,
            "invalid_email",
        );
    }
}

#[sqlx::test]
async fn roster_import_is_limited_and_lists_only_the_first_errors(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let path = format!("/api/classrooms/{}/roster/import", a.classroom);
    let import = |text: String| call(&app, "POST", &path, &a.teacher, json!({"text": text}));
    let students = "SELECT count(*) FROM users WHERE student_id LIKE '9%'";

    let too_many = format!("王小明,90000000A\n{}", "錯誤的一行\n".repeat(500));
    rejected(import(too_many).await, "roster_too_large");
    let created: i64 = sqlx::query_scalar(students).fetch_one(&pool).await.unwrap();
    assert_eq!(created, 0);

    // 空白行不算人數；其餘 499 行錯誤只列前 20 筆
    let full = format!("王小明,90000000A\n{}\n\n", "錯誤的一行\n".repeat(499));
    let (status, body) = import(full).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added"], 1);
    assert!(body["errors"].as_u64().unwrap() >= 499);
    let listed = body["invalid"].as_array().unwrap();
    assert_eq!(listed.len(), 20);
    assert_eq!(listed[0]["line"], 2);
}

#[sqlx::test]
async fn long_foreign_names_are_imported_but_garbled_ones_are_not(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let name = "Maximiliano Fernández de Córdoba";
    let text = format!(
        "{name},90000001A\n\u{fffd}\u{fffd}\u{fffd},90000002A\n\u{200b},90000003A\n王\u{202e}明,90000004A"
    );
    let (status, body) = call(
        &app,
        "POST",
        &format!("/api/classrooms/{}/roster/import", a.classroom),
        &a.teacher,
        json!({"text": text}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added"], 1);
    assert_eq!(body["errors"], 3);
    let saved: Vec<String> =
        sqlx::query_scalar("SELECT imported_name FROM users WHERE student_id LIKE '9%'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(saved, [name]);
}

#[sqlx::test]
async fn overlong_google_names_are_cut_instead_of_blocking_login(pool: PgPool) {
    let user = socrates_chat_backend::auth::store::upsert_user(
        &pool,
        "sub-long",
        "long@example.com",
        Some(&"名".repeat(80)),
        false,
    )
    .await
    .unwrap();
    assert_eq!(user.display_name, Some("名".repeat(50)));
}

#[sqlx::test]
async fn task_and_part_points_are_limited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let (counted, days): (String, String) = (
        sqlx::query_scalar("SELECT id FROM tasks WHERE condition <> 'active_days' LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
        sqlx::query_scalar("SELECT id FROM tasks WHERE condition = 'active_days' LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
    );
    let task = |id: &str, goal: i64, reward: i64| {
        let path = format!("/api/admin/tasks/{id}");
        let (app, admin) = (app.clone(), a.admin.clone());
        async move {
            let body = json!({"goal": goal, "reward": reward});
            call(&app, "PATCH", &path, &admin, body).await
        }
    };
    assert_eq!(task(&counted, 100, 10_000).await.0, StatusCode::OK);
    assert_eq!(task(&days, 7, 1).await.0, StatusCode::OK);
    for goal in [0, 101] {
        rejected(task(&counted, goal, 1).await, "invalid_task_goal");
    }
    rejected(task(&days, 8, 1).await, "invalid_task_goal");
    for reward in [0, 10_001] {
        rejected(task(&counted, 1, reward).await, "invalid_task_reward");
    }

    let part: String = sqlx::query_scalar("SELECT id FROM store_parts LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let path = format!("/api/admin/parts/{part}");
    let price = |price: i64| {
        let body = json!({"price": price, "enabled": true});
        call(&app, "PATCH", &path, &a.admin, body)
    };
    assert_eq!(price(10_000).await.0, StatusCode::OK);
    for bad in [-1, 10_001] {
        rejected(price(bad).await, "invalid_part_price");
    }
    // 上限訂定之前的高價仍能只切換啟用狀態
    sqlx::query("UPDATE store_parts SET price = 50000 WHERE id = $1")
        .bind(&part)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(price(50_000).await.0, StatusCode::OK);
}

#[sqlx::test]
async fn an_achievement_has_at_most_ten_levels(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let text = json!({"zh_tw": "合成", "en": "Synthetic", "es": "Sintético"});
    let create = |id: &str, count: i64| {
        let levels: Vec<Value> = (1..=count).map(|n| json!({"threshold": n})).collect();
        let body = json!({"id": id, "condition_type": "completed_conversations",
            "levels": levels, "name": text, "description": text});
        call(&app, "POST", "/api/admin/achievements", &a.admin, body)
    };
    let (status, body) = create("ten_levels", 10).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    rejected(create("eleven_levels", 11).await, "too_many_levels");
}

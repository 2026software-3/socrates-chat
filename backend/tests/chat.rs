mod common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::chat::MAX_MESSAGE_CHARS;
use sqlx::PgPool;

pub async fn published_activity(app: &Router, teacher: &str, classroom: &str) -> String {
    let topic = json_body(
        send(
            app,
            json_req(
                "POST",
                "/api/topics",
                Some(teacher),
                Some(json!({"title": "電車難題"})),
            ),
        )
        .await,
    )
    .await["id"]
        .clone();
    let res = send(
        app,
        json_req(
            "POST",
            "/api/activities",
            Some(teacher),
            Some(json!({
                "title": "電車難題",
                "description": "如果你是駕駛，你會怎麼做？",
                "topic_id": topic,
                "classroom_id": classroom,
            })),
        ),
    )
    .await;
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    send(
        app,
        json_req(
            "POST",
            &format!("/api/activities/{id}/publish"),
            Some(teacher),
            None,
        ),
    )
    .await;
    id
}

async fn start(app: &Router, cookie: &str, activity_id: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/conversations",
            Some(cookie),
            Some(json!({"activity_id": activity_id})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

async fn say(app: &Router, cookie: &str, conv: &str, text: &str) -> StatusCode {
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(cookie),
            Some(json!({"content": text})),
        ),
    )
    .await;
    let status = res.status();
    text_body(res).await;
    status
}

#[sqlx::test]
async fn student_starts_conversation_from_published_activity(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"activity_id": act})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let c = json_body(res).await;
    assert_eq!(c["title"], "電車難題");
    assert_eq!(c["status"], "active");
    assert_eq!(c["stage"], 1);
    assert_eq!(c["turn_count"], 0);
}

#[sqlx::test]
async fn student_starts_conversation_from_active_topic(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let topic = json_body(
        send(
            &app,
            json_req(
                "POST",
                "/api/topics",
                Some(&a.admin),
                Some(json!({"title": "自由意志"})),
            ),
        )
        .await,
    )
    .await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic["id"]})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(json_body(res).await["title"], "自由意志");

    let id = topic["id"].as_str().unwrap();
    send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/topics/{id}"),
            Some(&a.admin),
            Some(json!({"is_active": false})),
        ),
    )
    .await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": id})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "invalid_conversation_source"
    );
}

#[sqlx::test]
async fn conversation_snapshots_the_account_language_when_it_starts(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let first_topic = create_topic(&app, &a, "First topic").await;
    let second_topic = create_topic(&app, &a, "Segundo tema").await;

    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.student),
            Some(json!({"language": "en"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let first = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": first_topic})),
        ),
    )
    .await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let first = json_body(first).await;
    assert_eq!(first["language"], "en");

    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.student),
            Some(json!({"language": "es"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let old = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{}", first["id"].as_str().unwrap()),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(old["language"], "en");

    let second = json_body(
        send(
            &app,
            json_req(
                "POST",
                "/api/conversations",
                Some(&a.student),
                Some(json!({"topic_id": second_topic})),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(second["language"], "es");
}

#[sqlx::test]
async fn unavailable_sources_are_rejected(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "草稿題目").await;
    let draft = create_activity(&app, &a, "草稿", &topic).await;
    for body in [
        json!({"activity_id": draft}),
        json!({}),
        json!({"activity_id": uuid::Uuid::new_v4()}),
    ] {
        let res = send(
            &app,
            json_req("POST", "/api/conversations", Some(&a.student), Some(body)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            json_body(res).await["error"]["code"],
            "invalid_conversation_source"
        );
    }
}

#[sqlx::test]
async fn messages_are_saved_in_order_and_count_turns(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;

    assert_eq!(
        say(&app, &a.student, &conv, "我會轉向。").await,
        StatusCode::OK
    );
    assert_eq!(
        say(&app, &a.student, &conv, "因為五個人比一個人重要。").await,
        StatusCode::OK
    );

    let d = json_body(
        send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(&a.student)),
        )
        .await,
    )
    .await;
    assert_eq!(d["turn_count"], 2);
    let msgs = d["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["content"], "我會轉向。");
    assert_eq!(msgs[1]["content"], "因為五個人比一個人重要。");
    assert_eq!(msgs[0]["role"], "student");
    assert_eq!(msgs[0]["source"], "text");

    let list = json_body(send(&app, get("/api/conversations", Some(&a.student))).await).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert!(list["items"][0].get("messages").is_none());
}

#[sqlx::test]
async fn message_validation(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;

    assert_eq!(
        say(&app, &a.student, &conv, "   ").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        say(&app, &a.student, &conv, &"字".repeat(MAX_MESSAGE_CHARS + 1)).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        say(&app, &a.student, &conv, &"字".repeat(MAX_MESSAGE_CHARS)).await,
        StatusCode::OK
    );
    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(&a.student),
            Some(json!({"content": "你好", "source": "speech-browser"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let events = parse_sse(&text_body(res).await);
    assert_eq!(events[0].0, "message");
    assert_eq!(events[0].1["source"], "speech-browser");
    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(&a.student),
            Some(json!({"content": "你好", "source": "carrier-pigeon"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "invalid_source");
}

#[sqlx::test]
async fn ended_conversation_rejects_new_messages(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;
    sqlx::query("UPDATE conversations SET status = 'ended'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        say(&app, &a.student, &conv, "還能說嗎").await,
        StatusCode::CONFLICT
    );
}

#[sqlx::test]
async fn conversation_content_is_owner_only(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    import_roster_linking_emails(
        &app,
        &a.admin,
        &a.classroom,
        "學生,12000007A,other@example.com",
    )
    .await;
    let other = login_as(&app, "sub-other", "other@example.com").await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;
    say(&app, &a.student, &conv, "這是我的私人想法").await;

    for cookie in [&other] {
        let res = send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(cookie)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            say(&app, cookie, &conv, "偷說話").await,
            StatusCode::NOT_FOUND
        );
        let res = send(
            &app,
            json_req(
                "DELETE",
                &format!("/api/conversations/{conv}"),
                Some(cookie),
                None,
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let list: Value =
            json_body(send(&app, get("/api/conversations", Some(cookie))).await).await;
        assert!(!list.to_string().contains("私人想法"));
    }

    for cookie in [&a.teacher, &a.admin] {
        let res = send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(cookie)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(json_body(res).await["error"]["code"], "forbidden");
        assert_eq!(
            say(&app, cookie, &conv, "偷說話").await,
            StatusCode::FORBIDDEN
        );
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/conversations",
                Some(cookie),
                Some(json!({"activity_id": act})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    let res = send(
        &app,
        get(&format!("/api/conversations/{conv}"), Some(&a.outsider)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(res).await["error"]["code"], "not_enrolled");
    let res = send(&app, get(&format!("/api/conversations/{conv}"), None)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        say(&app, &a.outsider, &conv, "x").await,
        StatusCode::FORBIDDEN
    );
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.outsider),
            Some(json!({"activity_id": act})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = send(
        &app,
        get(&format!("/api/conversations/{conv}"), Some(&a.student)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test]
async fn owner_deletes_conversation_with_messages(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;
    say(&app, &a.student, &conv, "hello").await;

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
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    let res = send(
        &app,
        get(&format!("/api/conversations/{conv}"), Some(&a.student)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn conversation_keeps_snapshot_when_activity_changes(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;
    send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/activities/{act}"),
            Some(&a.teacher),
            Some(json!({"title": "改名了"})),
        ),
    )
    .await;
    let d = json_body(
        send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(&a.student)),
        )
        .await,
    )
    .await;
    assert_eq!(d["title"], "電車難題");
}

async fn assert_already_started(app: &Router, cookie: &str, activity_id: &str) {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/conversations",
            Some(cookie),
            Some(json!({"activity_id": activity_id})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "activity_already_started"
    );
}

#[sqlx::test]
async fn one_conversation_per_activity_until_it_is_deleted(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;

    assert_already_started(&app, &a.student, &act).await;

    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_already_started(&app, &a.student, &act).await;

    let other = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    start(&app, &other, &act).await;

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
    let again = start(&app, &a.student, &act).await;
    assert_ne!(again, conv);
}

#[sqlx::test]
async fn practice_from_the_topic_bank_is_not_limited(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "自由意志").await;
    for _ in 0..2 {
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/conversations",
                Some(&a.student),
                Some(json!({"topic_id": topic})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED);
    }
}

#[sqlx::test]
async fn concurrent_starts_for_the_same_activity_create_one_conversation(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let post = || {
        send(
            &app,
            json_req(
                "POST",
                "/api/conversations",
                Some(&a.student),
                Some(json!({"activity_id": act})),
            ),
        )
    };
    let (r1, r2) = tokio::join!(post(), post());
    let mut statuses = [r1.status(), r2.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM conversations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

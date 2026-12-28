use crate::common;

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
    assert_eq!(c["turn_count"], 0);
}

#[sqlx::test]
async fn conversation_responses_omit_the_internal_stage(pool: PgPool) {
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
    let created = json_body(res).await;
    let id = created["id"].as_str().unwrap();
    let detail_path = format!("/api/conversations/{id}");
    let detail = json_body(send(&app, get(&detail_path, Some(&a.student))).await).await;
    let list = json_body(send(&app, get("/api/conversations", Some(&a.student))).await).await;
    for conversation in [&created, &detail, &list["items"][0]] {
        assert_eq!(conversation["id"], id);
        assert!(conversation.get("stage").is_none(), "{conversation}");
    }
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

/// 學生訊息存下送出當時（AI 回覆前）的對話狀態，回退到這則時恢復成這些值（S-02.5、F-43.1）。
type RewindState = (
    String,
    Option<i16>,
    Option<bool>,
    Option<Vec<String>>,
    Option<i32>,
);

async fn rewind_states(pool: &PgPool, conv: &str) -> Vec<RewindState> {
    let id: uuid::Uuid = conv.parse().unwrap();
    sqlx::query_as(
        "SELECT role, rewind_stage, rewind_converge_ready, rewind_covered_dimensions, rewind_turn_count
         FROM messages WHERE conversation_id = $1 ORDER BY seq",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn student_messages_keep_the_state_they_were_sent_in(pool: PgPool) {
    let reply = || {
        Script::Reply(vec![
            "你為什麼這樣認為？<<<META>>>{\"question_type\":\"clarify\"}",
        ])
    };
    let app = test_app_with_ai(pool.clone(), FakeAi::with(vec![reply(), reply()]));
    let a = seed_actors(&app).await;
    // 題目直接建在資料庫：經 API 建立會先用 AI 產生雷達維度，用掉準備好的回覆
    let conv = start_conversation(&app, &a).await;

    assert_eq!(
        say(&app, &a.student, &conv, "我會轉向。").await,
        StatusCode::OK
    );
    // 模擬之後的回覆讓對話晉級、收斂並覆蓋了兩個維度
    let id: uuid::Uuid = conv.parse().unwrap();
    sqlx::query(
        "UPDATE conversations SET stage = 2, converge_ready = true, covered_dimensions = '{d1,d4}'
         WHERE id = $1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        say(&app, &a.student, &conv, "因為五個人比一個人重要。").await,
        StatusCode::OK
    );

    let student = |stage, ready, covered: &[&str], turn| {
        (
            "student".to_string(),
            Some(stage),
            Some(ready),
            Some(covered.iter().map(|d| d.to_string()).collect()),
            Some(turn),
        )
    };
    let ai = ("ai".to_string(), None, None, None, None);
    assert_eq!(
        rewind_states(&pool, &conv).await,
        [
            student(1, false, &[], 1),
            ai.clone(),
            student(2, true, &["d1", "d4"], 2),
            ai,
        ]
    );
}

#[sqlx::test]
async fn stored_rewind_state_is_complete_and_only_on_student_messages(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity(&app, &a.teacher, &a.classroom).await;
    let conv = start(&app, &a.student, &act).await;
    let id: uuid::Uuid = conv.parse().unwrap();
    let insert = |role: &'static str, state: RewindState| {
        let pool = pool.clone();
        async move {
            let (_, stage, ready, covered, turn) = state;
            sqlx::query(
                "INSERT INTO messages (conversation_id, role, content, rewind_stage,
                     rewind_converge_ready, rewind_covered_dimensions, rewind_turn_count)
                 VALUES ($1, $2, '合成內容', $3, $4, $5, $6)",
            )
            .bind(id)
            .bind(role)
            .bind(stage)
            .bind(ready)
            .bind(covered)
            .bind(turn)
            .execute(&pool)
            .await
        }
    };
    let state =
        |stage, ready: Option<bool>, turn| (String::new(), stage, ready, Some(Vec::new()), turn);
    let none = (String::new(), None, None, None, None);

    // 功能上線前的學生訊息與 AI 訊息沒有狀態
    assert!(insert("student", none.clone()).await.is_ok());
    assert!(insert("ai", none).await.is_ok());
    assert!(
        insert("student", state(Some(1), Some(false), Some(1)))
            .await
            .is_ok()
    );
    // 只存一部分、AI 訊息帶狀態、階段或回合數超出範圍都拒絕
    assert!(
        insert("student", state(Some(1), None, Some(1)))
            .await
            .is_err()
    );
    assert!(
        insert("ai", state(Some(1), Some(false), Some(1)))
            .await
            .is_err()
    );
    assert!(
        insert("student", state(Some(4), Some(false), Some(1)))
            .await
            .is_err()
    );
    assert!(
        insert("student", state(Some(1), Some(false), Some(0)))
            .await
            .is_err()
    );
}

/// 新規則對話照實際流程：每則學生訊息存的是上一則 AI 回覆帶來的晉級與覆蓋之後、自己的回覆之前的狀態。
#[sqlx::test]
async fn dimension_rule_messages_keep_the_state_before_their_reply(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec![
            r#"你怎麼看？<<<META>>>{"question_type":"reason","advance":true,"question_dimensions":["d1"]}"#,
        ]),
        Script::Reply(vec![
            r#"那另一個情境呢？<<<META>>>{"question_type":"reason","advance":true,"answered_dimensions":["d1"],"question_dimensions":["d2"],"response_kind":"answered"}"#,
        ]),
        Script::Reply(vec![
            r#"再說說理由？<<<META>>>{"question_type":"reason","advance":true,"answered_dimensions":["d2"],"question_dimensions":["d3"],"response_kind":"answered"}"#,
        ]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let id: uuid::Uuid = conv.parse().unwrap();
    let dimensions: Vec<Value> = (1..=6)
        .map(|n| {
            json!({
                "id": format!("d{n}"),
                "name": {"zh_tw": format!("立場{n}"), "en": format!("Position {n}"), "es": format!("Postura {n}")},
                "description": {"zh_tw": "贊成或反對", "en": "Agree or disagree", "es": "Acuerdo o desacuerdo"},
                "rubric": ["強烈反對", "稍微反對", "無感", "稍微贊成", "強烈贊成"]
            })
        })
        .collect();
    sqlx::query(
        "UPDATE topics SET radar_scale = 'stance', dimensions = $2,
             dimensions_prompt_version = 'topic-stance-dimensions-v1', dimensions_language = 'zh-TW'
         WHERE id = (SELECT topic_id FROM conversations WHERE id = $1)",
    )
    .bind(id)
    .bind(sqlx::types::Json(dimensions))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE conversations SET dimension_rules = true WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

    for text in [
        "我會轉向。",
        "因為五個人比一個人重要。",
        "數量本身就有道德分量。",
    ] {
        assert_eq!(say(&app, &a.student, &conv, text).await, StatusCode::OK);
    }

    let student = |stage, covered: &[&str], turn| {
        (
            "student".to_string(),
            Some(stage),
            Some(false),
            Some(covered.iter().map(|d| d.to_string()).collect()),
            Some(turn),
        )
    };
    let ai = ("ai".to_string(), None, None, None, None);
    assert_eq!(
        rewind_states(&pool, &conv).await,
        [
            student(1, &[], 1),
            ai.clone(),
            student(2, &[], 2),
            ai.clone(),
            student(3, &["d1"], 3),
            ai,
        ]
    );
}

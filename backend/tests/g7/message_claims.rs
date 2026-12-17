use crate::common;

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const GOOD_SUMMARY: &str = "{\"stance\":\"會拉桿\",\"reasons\":\"救五人優先\"}";

struct Row {
    status: String,
    stage: i16,
    turn_count: i32,
    generating: bool,
    ended: bool,
}

async fn row(pool: &PgPool, conv: &str) -> Row {
    let id: Uuid = conv.parse().unwrap();
    let (status, stage, turn_count, generating, ended): (String, i16, i32, bool, bool) =
        sqlx::query_as(
            "SELECT status, stage, turn_count, generating_since IS NOT NULL,
                    ended_at IS NOT NULL
             FROM conversations WHERE id = $1",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
    Row {
        status,
        stage,
        turn_count,
        generating,
        ended,
    }
}

async fn messages_of(pool: &PgPool, conv: &str, role: &str) -> i64 {
    let id: Uuid = conv.parse().unwrap();
    let (n,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM messages WHERE conversation_id = $1 AND role = $2")
            .bind(id)
            .bind(role)
            .fetch_one(pool)
            .await
            .unwrap();
    n
}

async fn summaries(pool: &PgPool, conv: &str) -> i64 {
    let id: Uuid = conv.parse().unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM summaries WHERE conversation_id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
    n
}

async fn post(app: &Router, cookie: &str, conv: &str, text: &str) -> (StatusCode, Value) {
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
    if status == StatusCode::OK {
        let events = parse_sse(&text_body(res).await);
        (status, json!(events))
    } else {
        (status, json_body(res).await)
    }
}

async fn wait_for_claim(pool: &PgPool, conv: &str) {
    for _ in 0..200 {
        if row(pool, conv).await.generating {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the conversation was never claimed");
}

#[sqlx::test]
async fn two_simultaneous_messages_save_only_one(pool: PgPool) {
    let ai = FakeAi::with(vec![Hang, Hang]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let (r1, r2) = tokio::join!(
        post(&app, &a.student, &conv, "甲"),
        post(&app, &a.student, &conv, "乙"),
    );
    let mut statuses = [r1.0, r2.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let refused = if r1.0 == StatusCode::CONFLICT {
        &r1.1
    } else {
        &r2.1
    };
    assert_eq!(refused["error"]["code"], "reply_in_progress");

    assert_eq!(messages_of(&pool, &conv, "student").await, 1);
    let r = row(&pool, &conv).await;
    assert_eq!(r.turn_count, 1);
    assert_eq!(r.status, "active");
    assert!(!r.generating);
    assert_eq!(ai.request_count(), 2);
}

#[sqlx::test]
async fn a_saved_reply_releases_the_claim_and_records_the_stage(pool: PgPool) {
    let adv = || {
        Reply(vec![
            "為什麼？<<<META>>>{\"question_type\":\"reason\",\"advance\":true}",
        ])
    };
    let ai = FakeAi::with(vec![adv(), adv()]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let (st, events) = post(&app, &a.student, &conv, "一").await;
    assert_eq!(st, StatusCode::OK);
    let last = events.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last[0], "done");
    assert_eq!(last[1]["stage"], 2);

    let r = row(&pool, &conv).await;
    assert!(!r.generating);
    assert_eq!(r.stage, 2);
    assert_eq!(r.turn_count, 1);
    assert_eq!(messages_of(&pool, &conv, "ai").await, 1);

    let (st, events) = post(&app, &a.student, &conv, "二").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(events.as_array().unwrap().last().unwrap()[0], "done");
    let r = row(&pool, &conv).await;
    assert!(!r.generating);
    assert_eq!(r.stage, 3);
    assert_eq!(r.turn_count, 2);
}

#[sqlx::test]
async fn the_last_turn_ends_the_conversation_and_creates_its_summary(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD_SUMMARY])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "前面").await;
    sqlx::query("UPDATE conversations SET turn_count = 4 WHERE id = $1")
        .bind(conv.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();

    let (st, events) = post(&app, &a.student, &conv, "最後").await;
    assert_eq!(st, StatusCode::OK);
    let events = events.as_array().unwrap().clone();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0][0], "message");
    assert_eq!(events[0][1]["content"], "最後");
    assert_eq!(events[0][1]["auto_ended"], true);

    let r = row(&pool, &conv).await;
    assert_eq!(r.status, "ended");
    assert!(r.ended);
    assert!(!r.generating);
    assert_eq!(r.turn_count, 5);
    assert_eq!(messages_of(&pool, &conv, "student").await, 2);
    assert_eq!(messages_of(&pool, &conv, "ai").await, 0);
    assert_eq!(summaries(&pool, &conv).await, 1);
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );
    assert_eq!(ai.request_count(), 1);

    let (st, body) = post(&app, &a.student, &conv, "再一則").await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "conversation_ended");
}

#[sqlx::test]
async fn two_simultaneous_last_turn_messages_end_the_conversation_once(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD_SUMMARY])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    sqlx::query("UPDATE conversations SET turn_count = 4 WHERE id = $1")
        .bind(conv.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();

    let (r1, r2) = tokio::join!(
        post(&app, &a.student, &conv, "甲"),
        post(&app, &a.student, &conv, "乙"),
    );
    let mut statuses = [r1.0, r2.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let (ok, refused) = if r1.0 == StatusCode::OK {
        (&r1.1, &r2.1)
    } else {
        (&r2.1, &r1.1)
    };
    assert_eq!(ok[0][1]["auto_ended"], true);
    let code = refused["error"]["code"].as_str().unwrap();
    assert!(
        code == "reply_in_progress" || code == "conversation_ended",
        "{code}"
    );

    let r = row(&pool, &conv).await;
    assert_eq!(r.status, "ended");
    assert_eq!(r.turn_count, 5);
    assert_eq!(messages_of(&pool, &conv, "student").await, 1);
    assert_eq!(summaries(&pool, &conv).await, 1);
}

#[sqlx::test]
async fn a_reply_overtaken_by_another_is_not_saved_and_releases_the_claim(pool: PgPool) {
    let pace = std::time::Duration::from_millis(150);
    let ai = FakeAi::with(vec![Paced(
        vec![
            "你說",
            "的是？<<<META>>>{\"question_type\":\"clarify\",\"advance\":true}",
        ],
        pace,
    )]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let (app2, cookie, conv2) = (app.clone(), a.student.clone(), conv.clone());
    let pending = tokio::spawn(async move { post(&app2, &cookie, &conv2, "嗨").await });
    wait_for_claim(&pool, &conv).await;
    sqlx::query(
        "INSERT INTO messages (conversation_id, role, content) VALUES ($1, 'ai', '別處的回覆')",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .execute(&pool)
    .await
    .unwrap();

    let (st, events) = pending.await.unwrap();
    assert_eq!(st, StatusCode::OK);
    let last = events.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last[0], "error");
    assert_eq!(last[1]["code"], "conflict");

    assert_eq!(messages_of(&pool, &conv, "ai").await, 1);
    let r = row(&pool, &conv).await;
    assert_eq!(r.stage, 1);
    assert!(!r.generating);
    assert_eq!(r.status, "active");
}

#[sqlx::test]
async fn a_failed_reply_releases_the_claim_and_keeps_the_message(pool: PgPool) {
    let ai = FakeAi::with(vec![Fail, Fail, Reply(vec!["然後呢？"])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let (st, events) = post(&app, &a.student, &conv, "嗨").await;
    assert_eq!(st, StatusCode::OK);
    let last = events.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last[1]["code"], "ai_unavailable");

    let r = row(&pool, &conv).await;
    assert!(!r.generating);
    assert_eq!(r.turn_count, 1);
    assert_eq!(messages_of(&pool, &conv, "student").await, 1);
    assert_eq!(messages_of(&pool, &conv, "ai").await, 0);

    let (st, events) = post(&app, &a.student, &conv, "再試").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(events.as_array().unwrap().last().unwrap()[0], "done");
    assert!(!row(&pool, &conv).await.generating);
}
struct FixedOffTopicProvider {
    probability: Option<f64>,
}

#[async_trait::async_trait]
impl socrates_chat_backend::off_topic::provider::OffTopicProvider for FixedOffTopicProvider {
    async fn detect(
        &self,
        _input: &socrates_chat_backend::off_topic::provider::OffTopicInput,
    ) -> Result<
        socrates_chat_backend::off_topic::detector::DetectionResult,
        socrates_chat_backend::off_topic::error::DetectorError,
    > {
        let probability = self
            .probability
            .ok_or(socrates_chat_backend::off_topic::error::DetectorError::Timeout)?;

        Ok(
            socrates_chat_backend::off_topic::detector::DetectionResult {
                probability,
                threshold: 0.50,
                is_off_topic: probability >= 0.50,
                latency_ms: 0.0,
            },
        )
    }
}
async fn detection_status(pool: &PgPool, conv: &str, turn: i32) -> String {
    sqlx::query_scalar(
        "SELECT status
         FROM off_topic_detections
         WHERE conversation_id = $1
           AND turn_number = $2",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .bind(turn)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn warning_count(pool: &PgPool, conv: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*)
         FROM messages
         WHERE conversation_id = $1
           AND role = 'ai'
           AND rules_version = 'off-topic-guard-v1'",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}
#[sqlx::test]
async fn off_topic_threshold_blocks_teaching_llm(pool: PgPool) {
    let ai = FakeAi::with(vec![]);

    let app = test_app_with_off_topic(
        pool.clone(),
        ai.clone(),
        std::sync::Arc::new(FixedOffTopicProvider {
            probability: Some(0.50),
        }),
    );

    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let before = ai.request_count();

    let (status, events) = post(&app, &a.student, &conv, "Synthetic off-topic answer").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        events.as_array().unwrap().last().unwrap()[0],
        "done",
        "Unexpected SSE events: {events:#}"
    );

    assert_eq!(ai.request_count(), before);
    assert_eq!(detection_status(&pool, &conv, 1).await, "off_topic");
    assert_eq!(warning_count(&pool, &conv).await, 1);

    let r = row(&pool, &conv).await;

    assert_eq!(r.status, "active");
    assert_eq!(r.stage, 1);
    assert!(!r.generating);
    assert!(!r.ended);
}
#[sqlx::test]
async fn off_topic_below_threshold_allows_teaching(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        "請說明你的理由。<<<META>>>{\"question_type\":\"reason\",\"advance\":false}",
    ])]);

    let app = test_app_with_off_topic(
        pool.clone(),
        ai.clone(),
        std::sync::Arc::new(FixedOffTopicProvider {
            probability: Some(0.49),
        }),
    );

    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let before = ai.request_count();

    let (status, events) = post(&app, &a.student, &conv, "Synthetic relevant answer").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        events.as_array().unwrap().last().unwrap()[0],
        "done",
        "Unexpected SSE events: {events:#}"
    );

    assert_eq!(ai.request_count(), before + 1);
    assert_eq!(detection_status(&pool, &conv, 1).await, "on_topic");
    assert_eq!(warning_count(&pool, &conv).await, 0);
    assert!(!row(&pool, &conv).await.generating);
}
#[sqlx::test]
async fn off_topic_provider_failure_allows_teaching(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        "請繼續說明。<<<META>>>{\"question_type\":\"reason\",\"advance\":false}",
    ])]);

    let app = test_app_with_off_topic(
        pool.clone(),
        ai.clone(),
        std::sync::Arc::new(FixedOffTopicProvider { probability: None }),
    );

    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let before = ai.request_count();

    let (status, events) = post(&app, &a.student, &conv, "Synthetic answer").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        events.as_array().unwrap().last().unwrap()[0],
        "done",
        "Unexpected SSE events: {events:#}"
    );

    assert_eq!(ai.request_count(), before + 1);
    assert_eq!(detection_status(&pool, &conv, 1).await, "unavailable");
    assert_eq!(warning_count(&pool, &conv).await, 0);
    assert!(!row(&pool, &conv).await.generating);
}
#[sqlx::test]
async fn off_topic_repeated_answers_do_not_end_conversation(pool: PgPool) {
    let ai = FakeAi::with(vec![]);

    let app = test_app_with_off_topic(
        pool.clone(),
        ai.clone(),
        std::sync::Arc::new(FixedOffTopicProvider {
            probability: Some(0.90),
        }),
    );

    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let before = ai.request_count();

    for turn in 1..=7 {
        let (status, events) = post(&app, &a.student, &conv, "Synthetic unrelated answer").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            events.as_array().unwrap().last().unwrap()[0],
            "done",
            "Unexpected SSE events: {events:#}"
        );

        assert_eq!(detection_status(&pool, &conv, turn).await, "off_topic");

        let r = row(&pool, &conv).await;

        assert_eq!(r.status, "active");
        assert_eq!(r.stage, 1);
        assert_eq!(r.turn_count, turn);
        assert!(!r.ended);
        assert!(!r.generating);
    }

    assert_eq!(ai.request_count(), before);
    assert_eq!(warning_count(&pool, &conv).await, 7);
    assert_eq!(summaries(&pool, &conv).await, 0);
}
struct AnswerBasedOffTopicProvider;

#[async_trait::async_trait]
impl socrates_chat_backend::off_topic::provider::OffTopicProvider for AnswerBasedOffTopicProvider {
    async fn detect(
        &self,
        input: &socrates_chat_backend::off_topic::provider::OffTopicInput,
    ) -> Result<
        socrates_chat_backend::off_topic::detector::DetectionResult,
        socrates_chat_backend::off_topic::error::DetectorError,
    > {
        let probability = if input.answer.contains("BLOCK_ME") {
            0.90
        } else {
            0.10
        };

        Ok(
            socrates_chat_backend::off_topic::detector::DetectionResult {
                probability,
                threshold: 0.50,
                is_off_topic: probability >= 0.50,
                latency_ms: 0.0,
            },
        )
    }
}

#[sqlx::test]
async fn off_topic_then_relevant_answer_resumes_teaching(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        "請進一步解釋。<<<META>>>{\"question_type\":\"reason\",\"advance\":false}",
    ])]);

    let app = test_app_with_off_topic(
        pool.clone(),
        ai.clone(),
        std::sync::Arc::new(AnswerBasedOffTopicProvider),
    );

    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;

    let before = ai.request_count();

    sqlx::query(
        "UPDATE conversations
         SET turn_count = 3
         WHERE id = $1",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .execute(&pool)
    .await
    .unwrap();

    let (status, _) = post(&app, &a.student, &conv, "BLOCK_ME").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(ai.request_count(), before);
    assert_eq!(detection_status(&pool, &conv, 4).await, "off_topic");

    let (status, _) = post(&app, &a.student, &conv, "BLOCK_ME again").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(ai.request_count(), before);
    assert_eq!(detection_status(&pool, &conv, 5).await, "off_topic");

    let (status, events) = post(&app, &a.student, &conv, "Relevant answer").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        events.as_array().unwrap().last().unwrap()[0],
        "done",
        "Unexpected SSE events: {events:#}"
    );

    assert_eq!(ai.request_count(), before + 1);
    assert_eq!(detection_status(&pool, &conv, 6).await, "on_topic");
    {
        let requests = ai.requests.lock().unwrap();
        let request = &requests[before];
        assert!(
            request
                .messages
                .iter()
                .any(|m| m.content.contains("Relevant answer"))
        );
        assert!(!request.system.contains("BLOCK_ME"));
        assert!(
            request
                .messages
                .iter()
                .all(|m| !m.content.contains("BLOCK_ME")
                    && !m.content.contains("你的回答似乎偏離了目前的討論主題"))
        );
    }

    assert_eq!(warning_count(&pool, &conv).await, 2);

    let r = row(&pool, &conv).await;

    assert_eq!(r.turn_count, 6);
    assert_eq!(r.status, "active");
    assert!(!r.ended);
    assert!(!r.generating);
    assert_eq!(summaries(&pool, &conv).await, 0);
}

//! 編輯先前的學生訊息並串流新的 AI 回覆（回退＝編輯，S-02.5、F-43.2）。
mod common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const REPLY: &str = "你為什麼這樣認為？<<<META>>>{\"question_type\":\"clarify\"}";

fn replies(n: usize) -> Vec<Script> {
    (0..n).map(|_| Script::Reply(vec![REPLY])).collect()
}

/// 訊息 ID、角色、內容、來源，依訊息順序（含畫面上不顯示的列）。
type Row = (Uuid, String, String, String);

async fn rows(pool: &PgPool, conv: &str) -> Vec<Row> {
    sqlx::query_as(
        "SELECT id, role, content, source FROM messages WHERE conversation_id = $1 ORDER BY seq",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .fetch_all(pool)
    .await
    .unwrap()
}

/// 回合數、追問階段、收斂旗標、六維覆蓋、狀態、是否有進行中的回覆。
type ConversationState = (i32, i16, bool, Vec<String>, String, bool);

async fn conversation_state(pool: &PgPool, conv: &str) -> ConversationState {
    sqlx::query_as(
        "SELECT turn_count, stage, converge_ready, covered_dimensions, status,
                generating_since IS NOT NULL
         FROM conversations WHERE id = $1",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn set(pool: &PgPool, sql: &'static str, id: Uuid) {
    sqlx::query(sql).bind(id).execute(pool).await.unwrap();
}

async fn says(app: &Router, a: &Actors, conv: &str, text: &str) {
    let (status, _) = student_says(app, a, conv, text).await;
    assert_eq!(status, StatusCode::OK);
}

type Sent = (StatusCode, Result<Vec<(String, Value)>, Value>);

async fn edit(
    app: &Router,
    cookie: &str,
    conv: &str,
    message: Uuid,
    content: &str,
    last: Uuid,
) -> Sent {
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages/{message}/edit"),
            Some(cookie),
            Some(json!({"content": content, "last_message_id": last})),
        ),
    )
    .await;
    let status = res.status();
    if status == StatusCode::OK {
        (status, Ok(parse_sse(&text_body(res).await)))
    } else {
        (status, Err(json_body(res).await))
    }
}

fn event<'a>(events: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    events.iter().find(|(n, _)| n == name).map(|(_, d)| d)
}

fn last_id(rows: &[Row]) -> Uuid {
    rows.last().unwrap().0
}

#[sqlx::test]
async fn editing_an_earlier_message_deletes_what_follows_and_streams_a_new_reply(pool: PgPool) {
    let ai = FakeAi::with(replies(5));
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    for text in ["我會轉向。", "因為五個人比一個人重要。", "數量就是理由。"]
    {
        says(&app, &a, &conv, text).await;
    }
    let before = rows(&pool, &conv).await;
    assert_eq!(before.len(), 6);
    let selected = before[2].0;
    let sent_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT created_at FROM messages WHERE id = $1")
            .bind(selected)
            .fetch_one(&pool)
            .await
            .unwrap();

    let (status, events) = edit(
        &app,
        &a.student,
        &conv,
        selected,
        "我改變主意了。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    // 第一個事件是改寫好的學生訊息，接著是新的回覆
    assert_eq!(events[0].0, "message");
    assert_eq!(events[0].1["id"], selected.to_string());
    assert_eq!(events[0].1["content"], "我改變主意了。");
    assert_eq!(events[0].1["auto_ended"], false);
    assert!(event(&events, "done").is_some(), "{events:?}");
    assert!(event(&events, "error").is_none(), "{events:?}");

    let after = rows(&pool, &conv).await;
    assert_eq!(after.len(), 4, "{after:?}");
    assert_eq!(after[..2], before[..2]);
    assert_eq!(after[2].0, selected);
    assert_eq!(after[2].2, "我改變主意了。");
    assert_eq!(after[3].1, "ai");
    assert!(before.iter().all(|r| r.0 != after[3].0));
    // 修改後的訊息就是第 2 回合，不再加 1
    assert_eq!(conversation_state(&pool, &conv).await.0, 2);
    let edited_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT created_at FROM messages WHERE id = $1")
            .bind(selected)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(edited_at > sent_at);

    // 送往 AI 的只有保留的訊息與修改後的回答
    let request = ai.requests.lock().unwrap().last().unwrap().clone();
    assert_eq!(request.messages.len(), 3);
    assert!(request.messages[0].content.starts_with("我會轉向。"));
    assert!(request.messages[2].content.starts_with("我改變主意了。"));

    // 之後送出新訊息才加 1
    says(&app, &a, &conv, "再補充一點。").await;
    assert_eq!(conversation_state(&pool, &conv).await.0, 3);
}

#[sqlx::test]
async fn editing_restores_the_state_the_message_was_sent_in(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(4)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let id: Uuid = conv.parse().unwrap();
    says(&app, &a, &conv, "我會轉向。").await;
    // 模擬第 1 則的回覆讓對話晉級並覆蓋 d1，第 2 則的回覆再晉級、收斂並覆蓋 d4
    set(
        &pool,
        "UPDATE conversations SET stage = 2, covered_dimensions = '{d1}' WHERE id = $1",
        id,
    )
    .await;
    says(&app, &a, &conv, "因為五個人比一個人重要。").await;
    set(
        &pool,
        "UPDATE conversations SET stage = 3, converge_ready = true, covered_dimensions = '{d1,d4}'
         WHERE id = $1",
        id,
    )
    .await;
    says(&app, &a, &conv, "數量就是理由。").await;
    let before = rows(&pool, &conv).await;

    let (status, _) = edit(
        &app,
        &a.student,
        &conv,
        before[2].0,
        "我改變主意了。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // 被刪除的回覆帶來的晉級、收斂與覆蓋都不再算數
    assert_eq!(
        conversation_state(&pool, &conv).await,
        (
            2,
            2,
            false,
            vec!["d1".to_string()],
            "active".to_string(),
            false
        )
    );
}

#[sqlx::test]
async fn editing_the_first_message_leaves_only_it_and_a_new_reply(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(3)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    says(&app, &a, &conv, "我會轉向。").await;
    says(&app, &a, &conv, "因為五個人比一個人重要。").await;
    let before = rows(&pool, &conv).await;

    let (status, _) = edit(
        &app,
        &a.student,
        &conv,
        before[0].0,
        "我不會轉向。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let after = rows(&pool, &conv).await;
    assert_eq!(after.len(), 2, "{after:?}");
    assert_eq!(
        (after[0].0, after[0].2.as_str()),
        (before[0].0, "我不會轉向。")
    );
    assert_eq!(after[1].1, "ai");
    assert_eq!(conversation_state(&pool, &conv).await.0, 1);
}

#[sqlx::test]
async fn the_latest_unanswered_message_can_be_edited(pool: PgPool) {
    // 自動重試也失敗：第 1 則沒有回覆
    let mut scripts = vec![Script::Fail, Script::Fail];
    scripts.extend(replies(1));
    let app = test_app_with_ai(pool.clone(), FakeAi::with(scripts));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    says(&app, &a, &conv, "我會轉向。").await;
    let before = rows(&pool, &conv).await;
    assert_eq!(before.len(), 1);

    let (status, _) = edit(
        &app,
        &a.student,
        &conv,
        before[0].0,
        "我不會轉向。",
        before[0].0,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let after = rows(&pool, &conv).await;
    assert_eq!(after.len(), 2, "{after:?}");
    assert_eq!(after[0].2, "我不會轉向。");
    assert_eq!(conversation_state(&pool, &conv).await.0, 1);
}

#[sqlx::test]
async fn a_failed_reply_after_editing_keeps_the_rewind_and_can_be_retried(pool: PgPool) {
    let mut scripts = replies(2);
    scripts.extend([Script::Fail, Script::Fail]);
    scripts.extend(replies(1));
    let app = test_app_with_ai(pool.clone(), FakeAi::with(scripts));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    says(&app, &a, &conv, "我會轉向。").await;
    says(&app, &a, &conv, "因為五個人比一個人重要。").await;
    let before = rows(&pool, &conv).await;

    let (status, events) = edit(
        &app,
        &a.student,
        &conv,
        before[2].0,
        "我改變主意了。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(event(&events, "error").unwrap()["code"], "ai_unavailable");
    // 回退已經完成：之後的訊息已刪除，修改後的學生訊息保留
    let after = rows(&pool, &conv).await;
    assert_eq!(after.len(), 3, "{after:?}");
    assert_eq!(after[2].2, "我改變主意了。");
    assert!(!conversation_state(&pool, &conv).await.5);

    // 沿用既有的重試
    let res = send(
        &app,
        get(
            &format!("/api/conversations/{conv}/stream"),
            Some(&a.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let events = parse_sse(&text_body(res).await);
    assert!(event(&events, "done").is_some(), "{events:?}");
    assert_eq!(rows(&pool, &conv).await.len(), 4);
}

#[sqlx::test]
async fn rows_hidden_from_the_student_are_deleted_too(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(3)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    says(&app, &a, &conv, "我會轉向。").await;
    says(&app, &a, &conv, "因為五個人比一個人重要。").await;
    let before = rows(&pool, &conv).await;
    // 學生一個字都沒聽到的語音回覆：畫面上不顯示，前端看到的最後一則是第 2 則學生訊息
    set(
        &pool,
        "UPDATE messages SET heard_chars = 0 WHERE id = $1",
        before[3].0,
    )
    .await;

    let (status, _) = edit(
        &app,
        &a.student,
        &conv,
        before[2].0,
        "我改變主意了。",
        before[2].0,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let after = rows(&pool, &conv).await;
    assert_eq!(after.len(), 4, "{after:?}");
    assert!(after.iter().all(|r| r.0 != before[3].0));
}

#[sqlx::test]
async fn an_edited_voice_transcript_becomes_text(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(&a.student),
            Some(json!({"content": "我會轉向。", "source": "speech-browser"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    text_body(res).await;
    let before = rows(&pool, &conv).await;
    assert_eq!(before[0].3, "speech-browser");

    let (status, _) = edit(
        &app,
        &a.student,
        &conv,
        before[0].0,
        "我不會轉向。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows(&pool, &conv).await[0].3, "text");
}

/// 語音回覆沒被聽到時接著說的話與上一則同一回合，回合數取自訊息上存下的值，不數學生訊息。
#[sqlx::test]
async fn the_turn_count_comes_from_the_stored_value(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(3)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    says(&app, &a, &conv, "我會轉向。").await;
    says(&app, &a, &conv, "因為五個人比一個人重要。").await;
    let before = rows(&pool, &conv).await;
    set(
        &pool,
        "UPDATE messages SET rewind_turn_count = 1 WHERE id = $1",
        before[2].0,
    )
    .await;

    let (status, _) = edit(
        &app,
        &a.student,
        &conv,
        before[2].0,
        "我改變主意了。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(conversation_state(&pool, &conv).await.0, 1);
}

/// 舊規則對話的強制結束（測試設定為第 5 回合）不因編輯觸發：編輯第 4 回合的訊息後仍是第 4 回合。
#[sqlx::test]
async fn editing_does_not_trigger_the_old_rules_turn_limit(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    says(&app, &a, &conv, "我會轉向。").await;
    let before = rows(&pool, &conv).await;
    set(
        &pool,
        "UPDATE messages SET rewind_turn_count = 4 WHERE id = $1",
        before[0].0,
    )
    .await;
    set(
        &pool,
        "UPDATE conversations SET turn_count = 4 WHERE id = $1",
        conv.parse().unwrap(),
    )
    .await;

    let (status, events) = edit(
        &app,
        &a.student,
        &conv,
        before[0].0,
        "我不會轉向。",
        last_id(&before),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(events[0].1["auto_ended"], false);
    assert!(event(&events, "done").is_some(), "{events:?}");
    let state = conversation_state(&pool, &conv).await;
    assert_eq!((state.0, state.4.as_str()), (4, "active"));
}

#[sqlx::test]
async fn rejected_edits_delete_nothing(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let id: Uuid = conv.parse().unwrap();
    says(&app, &a, &conv, "我會轉向。").await;
    says(&app, &a, &conv, "因為五個人比一個人重要。").await;
    let before = rows(&pool, &conv).await;
    let (first, ai_message, selected, last) =
        (before[0].0, before[1].0, before[2].0, last_id(&before));
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before.clone(),
    };

    // 內容限制與一般送出相同
    let sent = edit(&app, &a.student, &conv, selected, "   ", last).await;
    check
        .rejected(sent, StatusCode::BAD_REQUEST, "invalid_message")
        .await;
    let too_long = "字".repeat(socrates_chat_backend::chat::MAX_MESSAGE_CHARS + 1);
    let sent = edit(&app, &a.student, &conv, selected, &too_long, last).await;
    check
        .rejected(sent, StatusCode::BAD_REQUEST, "invalid_message")
        .await;

    // AI 訊息、不存在的訊息、別場對話的訊息
    let sent = edit(&app, &a.student, &conv, ai_message, "改寫", last).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "message_not_editable")
        .await;
    let sent = edit(&app, &a.student, &conv, Uuid::new_v4(), "改寫", last).await;
    check
        .rejected(sent, StatusCode::NOT_FOUND, "not_found")
        .await;
    let other = start_conversation(&app, &a).await;
    seed_student_message(&pool, &other, "別場對話的訊息").await;
    let elsewhere = rows(&pool, &other).await[0].0;
    let sent = edit(&app, &a.student, &conv, elsewhere, "改寫", last).await;
    check
        .rejected(sent, StatusCode::NOT_FOUND, "not_found")
        .await;

    // 前端看到的最後一則與資料庫不同（另一個分頁已經送出）
    let sent = edit(&app, &a.student, &conv, selected, "改寫", ai_message).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "conversation_changed")
        .await;

    // AI 正在串流回覆
    set(
        &pool,
        "UPDATE conversations SET generating_since = now() WHERE id = $1",
        id,
    )
    .await;
    let sent = edit(&app, &a.student, &conv, selected, "改寫", last).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "reply_in_progress")
        .await;
    set(
        &pool,
        "UPDATE conversations SET generating_since = NULL WHERE id = $1",
        id,
    )
    .await;

    // 功能上線前送出的訊息沒有存下狀態，無法恢復
    set(
        &pool,
        "UPDATE messages SET rewind_stage = NULL, rewind_converge_ready = NULL,
             rewind_covered_dimensions = NULL, rewind_turn_count = NULL WHERE id = $1",
        first,
    )
    .await;
    let sent = edit(&app, &a.student, &conv, first, "改寫", last).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "message_not_editable")
        .await;

    // 封存教室
    let archive = |archived: bool| {
        sqlx::query("UPDATE classrooms SET is_archived = $1")
            .bind(archived)
            .execute(&pool)
    };
    archive(true).await.unwrap();
    let sent = edit(&app, &a.student, &conv, selected, "改寫", last).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "classroom_archived")
        .await;
    archive(false).await.unwrap();

    // 已結束的對話
    set(
        &pool,
        "UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1",
        id,
    )
    .await;
    let sent = edit(&app, &a.student, &conv, selected, "改寫", last).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "conversation_ended")
        .await;
}

/// 被拒絕的編輯不刪除、不改寫任何訊息。
struct Unchanged<'a> {
    pool: &'a PgPool,
    conv: &'a str,
    rows: Vec<Row>,
}

impl Unchanged<'_> {
    async fn rejected(&self, (status, body): Sent, expected: StatusCode, code: &str) {
        let body = body.expect_err("the edit should be rejected");
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (expected, Some(code))
        );
        assert_eq!(rows(self.pool, self.conv).await, self.rows);
    }
}

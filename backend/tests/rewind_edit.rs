//! 編輯先前的學生訊息並串流新的 AI 回覆（回退＝編輯，S-02.5、F-43.2）。
mod common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::config::Config;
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
    edit_as(app, Some(cookie), conv, message, content, last).await
}

/// 同 [`edit`]，`cookie` 為 `None` 時以未登入身分送出。
async fn edit_as(
    app: &Router,
    cookie: Option<&str>,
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
            cookie,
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
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/stream"),
            Some(&a.student),
            None,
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

// ── AI 使用額度：先扣到額度才刪除 ──

/// 每人只有 `max` 次 AI 呼叫的服務。
fn limited_app(pool: &PgPool, ai: std::sync::Arc<FakeAi>, max: usize) -> Router {
    let config = Config {
        ai_usage_max: max,
        ..test_config()
    };
    test_app_with_config(pool.clone(), ai, config)
}

async fn used(app: &Router, a: &Actors) -> u64 {
    let res = send(app, get("/api/me/usage", Some(&a.student))).await;
    json_body(res).await["used"].as_u64().unwrap()
}

#[sqlx::test]
async fn editing_without_ai_quota_left_deletes_nothing(pool: PgPool) {
    let ai = FakeAi::with(replies(3));
    let app = limited_app(&pool, ai.clone(), 2);
    let a = seed_actors(&app).await;
    // 兩輪對話剛好用完額度
    let (conv, _, last, before) = two_rounds(&pool, &app, &a).await;
    let state = conversation_state(&pool, &conv).await;
    let asked = ai.request_count();
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before.clone(),
    };

    let sent = edit(&app, &a.student, &conv, before[0].0, "我不會轉向。", last).await;
    check
        .rejected(sent, StatusCode::TOO_MANY_REQUESTS, "ai_usage_exceeded")
        .await;
    // 回合數與階段也不變，而且沒有佔住「正在回覆」
    assert_eq!(conversation_state(&pool, &conv).await, state);
    assert_eq!(ai.request_count(), asked);
    assert_eq!(used(&app, &a).await, 2);
}

#[sqlx::test]
async fn an_edit_is_charged_once_and_may_use_the_last_of_the_quota(pool: PgPool) {
    let app = limited_app(&pool, FakeAi::with(replies(3)), 3);
    let a = seed_actors(&app).await;
    let (conv, selected, last, _) = two_rounds(&pool, &app, &a).await;

    let (status, events) = edit(&app, &a.student, &conv, selected, "我改變主意了。", last).await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert!(event(&events, "done").is_some(), "{events:?}");
    assert_eq!(used(&app, &a).await, 3);
}

#[sqlx::test]
async fn an_edit_that_gets_no_reply_is_not_charged(pool: PgPool) {
    let mut scripts = replies(2);
    scripts.extend([Script::Fail, Script::Fail]);
    let app = limited_app(&pool, FakeAi::with(scripts), 3);
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;

    // 被拒絕的編輯
    let stale = before[1].0;
    let (status, _) = edit(&app, &a.student, &conv, selected, "我改變主意了。", stale).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(used(&app, &a).await, 2);

    // 編輯成功，但 AI 沒有回覆
    let (status, events) = edit(&app, &a.student, &conv, selected, "我改變主意了。", last).await;
    assert_eq!(status, StatusCode::OK);
    let events = events.unwrap();
    assert_eq!(event(&events, "error").unwrap()["code"], "ai_unavailable");
    assert_eq!(used(&app, &a).await, 2);
}

// ── 授權（F-43.3）：每個被擋下的情境都不能刪到任何一則訊息 ──

/// 建立一場有兩輪的對話，回傳（對話、要編輯的第二則學生訊息、最後一則、目前的列）。
async fn two_rounds(pool: &PgPool, app: &Router, a: &Actors) -> (String, Uuid, Uuid, Vec<Row>) {
    let conv = start_conversation(app, a).await;
    says(app, a, &conv, "我會轉向。").await;
    says(app, a, &conv, "因為五個人比一個人重要。").await;
    let before = rows(pool, &conv).await;
    (conv, before[2].0, last_id(&before), before)
}

#[sqlx::test]
async fn editing_requires_signing_in(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before,
    };

    let sent = edit_as(&app, None, &conv, selected, "我改變主意了。", last).await;
    check
        .rejected(sent, StatusCode::UNAUTHORIZED, "unauthorized")
        .await;
}

#[sqlx::test]
async fn teachers_and_admins_cannot_edit_a_students_message(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before,
    };

    for cookie in [&a.teacher, &a.admin] {
        let sent = edit(&app, cookie, &conv, selected, "我改變主意了。", last).await;
        check
            .rejected(sent, StatusCode::FORBIDDEN, "forbidden")
            .await;
    }
}

#[sqlx::test]
async fn another_student_cannot_see_or_edit_the_conversation(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before,
    };
    let other = add_student(&app, &a, "sub-other", "other@example.com").await;

    // 回 404 而不是 403：不透露這場對話存在
    let sent = edit(&app, &other, &conv, selected, "我改變主意了。", last).await;
    check
        .rejected(sent, StatusCode::NOT_FOUND, "not_found")
        .await;
}

async fn set_archived(app: &Router, a: &Actors, archived: bool) {
    let res = send(
        app,
        json_req(
            "PATCH",
            &format!("/api/classrooms/{}", a.classroom),
            Some(&a.teacher),
            Some(json!({"is_archived": archived})),
        ),
    )
    .await;
    assert!(res.status().is_success(), "{}", res.status());
}

#[sqlx::test]
async fn an_archived_classroom_is_read_only_until_restored(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(3)));
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before,
    };

    set_archived(&app, &a, true).await;
    let sent = edit(&app, &a.student, &conv, selected, "我改變主意了。", last).await;
    check
        .rejected(sent, StatusCode::CONFLICT, "classroom_archived")
        .await;

    // 復原後同一個請求就能成功
    set_archived(&app, &a, false).await;
    let (status, _) = edit(&app, &a.student, &conv, selected, "我改變主意了。", last).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows(&pool, &conv).await.len(), 4);
}

async fn remove_from_roster(app: &Router, a: &Actors, classroom: &str) {
    let res = send(
        app,
        json_req(
            "DELETE",
            &format!("/api/classrooms/{classroom}/roster/student@example.com"),
            Some(&a.admin),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test]
async fn a_student_removed_from_the_roster_cannot_edit(pool: PgPool) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before,
    };

    remove_from_roster(&app, &a, &a.classroom).await;
    let sent = edit(&app, &a.student, &conv, selected, "我改變主意了。", last).await;
    check
        .rejected(sent, StatusCode::FORBIDDEN, "not_enrolled")
        .await;
}

#[sqlx::test]
async fn removal_from_the_conversations_classroom_blocks_writing_even_if_enrolled_elsewhere(
    pool: PgPool,
) {
    let app = test_app_with_ai(pool.clone(), FakeAi::with(replies(2)));
    let a = seed_actors(&app).await;
    let (conv, selected, last, before) = two_rounds(&pool, &app, &a).await;
    let check = Unchanged {
        pool: &pool,
        conv: &conv,
        rows: before,
    };
    let elsewhere = create_classroom(&app, &a.teacher, "另一班").await;
    let res =
        import_roster_linking_emails(&app, &a.teacher, &elsewhere, "student@example.com").await;
    assert!(res.status().is_success());

    remove_from_roster(&app, &a, &a.classroom).await;
    // 還在別班名單內，所以能通過「是學生」的檢查；但已失去這間教室的權限（S-01.4），
    // 比照從不在名單內的教室開始對話，回 404
    let sent = edit(&app, &a.student, &conv, selected, "我改變主意了。", last).await;
    check
        .rejected(sent, StatusCode::NOT_FOUND, "not_found")
        .await;
    // 共用同一個檢查的一般送出也一樣被擋下
    let (status, body) = student_says(&app, &a, &conv, "我改變主意了。").await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("not_found"))
    );
    assert_eq!(rows(&pool, &conv).await, check.rows);
}

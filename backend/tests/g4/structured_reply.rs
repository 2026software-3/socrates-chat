//! 結構化輸出（維度對話）與語言守門的互動：中途換語言時，接續請求要求再回一個 JSON 物件，
//! `reply` 只放剩下的部分；使用者看到的文字不含 JSON。

use crate::common;

use axum::http::StatusCode;
use common::{Script::Reply, *};
use serde_json::{Value, json};
use socrates_chat_backend::ai::{
    ChatRole, continuation_instruction, continuation_instruction_structured,
};
use sqlx::PgPool;

async fn say(
    app: &axum::Router,
    actors: &Actors,
    conversation: &str,
    text: &str,
    language: Option<&str>,
) -> Vec<(String, Value)> {
    let mut body = json!({ "content": text });
    if let Some(language) = language {
        body["language"] = json!(language);
    }
    let response = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/messages"),
            Some(&actors.student),
            Some(body),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    parse_sse(&text_body(response).await)
}

fn deltas(events: &[(String, Value)]) -> String {
    events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap())
        .collect()
}

#[sqlx::test]
async fn a_structured_reply_that_switches_language_continues_in_the_json_format(pool: PgPool) {
    const FIRST: &str = r#"{"reply":"你說的「正義」是什麼意思？可以再多說一點你心裡的標準嗎？","question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":[],"response_kind":"answered"}"#;
    const SWITCHED: [&str; 2] = [
        r#"{"reply":"You said justice matters most here, and that is an important point. 但是你有沒有想過，"#,
        r#"如果那五個人是罪犯呢？這樣還公平嗎？","question_type":"counterexample","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":[],"response_kind":"answered"}"#,
    ];
    const CONTINUATION: &str = r#"{"reply":"But have you considered whether it would still be fair if those five people were criminals?","question_type":"counterexample","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":[],"response_kind":"answered"}"#;

    let ai = FakeAi::structured(vec![
        Reply(vec![FIRST]),
        Reply(SWITCHED.to_vec()),
        Reply(vec![CONTINUATION]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    sqlx::query("UPDATE conversations SET dimension_rules=true WHERE id=$1")
        .bind(conversation.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();

    say(&app, &actors, &conversation, "我認為應該拉桿。", None).await;
    let events = say(
        &app,
        &actors,
        &conversation,
        "Because five is more than one.",
        Some("en"),
    )
    .await;

    let text = deltas(&events);
    assert_eq!(
        text.trim_end(),
        "You said justice matters most here, and that is an important point. But have you considered whether it would still be fair if those five people were criminals?"
    );
    assert!(!text.contains('{') && !text.contains("question_type"));
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(events.last().unwrap().1["question_type"], "counterexample");

    {
        let requests = ai.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        let n = requests[2].messages.len();
        assert_eq!(requests[2].messages[n - 2].role, ChatRole::Assistant);
        assert_eq!(
            requests[2].messages[n - 2].content,
            "You said justice matters most here, and that is an important point. "
        );
        assert_eq!(
            requests[2].messages[n - 1].content,
            continuation_instruction_structured("en")
        );
        assert_ne!(
            continuation_instruction_structured("en"),
            continuation_instruction("en")
        );
        assert_eq!(ai.schemas.lock().unwrap().len(), 3);
    }

    let (content, question_type): (String, Option<String>) = sqlx::query_as(
        "SELECT content, question_type FROM messages WHERE conversation_id = $1 AND role = 'ai' ORDER BY seq DESC LIMIT 1",
    )
    .bind(conversation.parse::<uuid::Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(content, text.trim_end());
    assert_eq!(question_type.as_deref(), Some("counterexample"));
}

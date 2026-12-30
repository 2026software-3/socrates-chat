//! 模型把換行寫成 HTML 代碼時，串流與保存的 AI 回覆都是真正的換行；其他代碼與學生訊息原樣保留。

use crate::common;

use axum::http::StatusCode;
use common::{Script::Reply, *};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const STUDENT: &str = "我打的是 &amp;、&#10; 和 &#9999999;";

async fn check(pool: PgPool, structured: bool, chunks: Vec<&'static str>, expected: &str) {
    let scripts = vec![Reply(chunks)];
    let ai = if structured {
        FakeAi::structured(scripts)
    } else {
        FakeAi::with(scripts)
    };
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    let id = conversation.parse::<Uuid>().unwrap();
    sqlx::query("UPDATE conversations SET dimension_rules=$2 WHERE id=$1")
        .bind(id)
        .bind(structured)
        .execute(&pool)
        .await
        .unwrap();

    let response = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/messages"),
            Some(&actors.student),
            Some(json!({ "content": STUDENT })),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let events: Vec<(String, Value)> = parse_sse(&text_body(response).await);
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");
    let streamed: String = events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap())
        .collect();
    assert_eq!(streamed, expected);

    let saved: Vec<(String, String)> =
        sqlx::query_as("SELECT role, content FROM messages WHERE conversation_id=$1 ORDER BY seq")
            .bind(id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        saved,
        [("student", STUDENT), ("ai", expected)].map(|(role, text)| (role.into(), text.into()))
    );
}

#[sqlx::test]
async fn a_delimited_reply_turns_split_newline_entities_into_newlines(pool: PgPool) {
    check(
        pool,
        false,
        vec![
            "小華在換衣服。&#1",
            "0;&#x0",
            "A;這樣算侵犯隱私嗎？你覺得老師可以在什麼情況下打開它？&#9999999; &lt;<<<META>>>{\"question_type\":\"clarify\"}",
        ],
        "小華在換衣服。\n\n這樣算侵犯隱私嗎？你覺得老師可以在什麼情況下打開它？&#9999999; &lt;",
    )
    .await;
}

#[sqlx::test]
async fn a_structured_reply_turns_split_newline_entities_into_newlines(pool: PgPool) {
    check(
        pool,
        true,
        vec![
            r#"{"reply":"小華在換衣服。&#13;&"#,
            r##"#10;&#10;這樣算侵犯隱私嗎？&lt;b&gt;","question_type":"clarify","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":[],"response_kind":"answered"}"##,
        ],
        "小華在換衣服。\n\n這樣算侵犯隱私嗎？&lt;b&gt;",
    )
    .await;
}

#[sqlx::test]
async fn an_unfinished_entity_at_the_end_is_kept_as_written(pool: PgPool) {
    check(pool, false, vec!["你怎麼想？&#1"], "你怎麼想？&#1").await;
}

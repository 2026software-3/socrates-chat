use crate::common;

use axum::http::StatusCode;
use common::{Script::Reply, *};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const META_ASKING_D3: &str = r#"<<<META>>>{"question_type":"counterexample","advance":false,"reason":"r","answered_dimensions":[],"question_dimensions":["d3"],"response_kind":"answered"}"#;

async fn set_dimension_rules(pool: &PgPool, conversation: &str, on: bool) {
    let id = conversation.parse::<Uuid>().unwrap();
    if on {
        let dimensions: Vec<_> = (1..=6)
            .map(|n| {
                json!({
                    "id": format!("d{n}"),
                    "name": {"zh_tw": format!("立場{n}"), "en": format!("Position {n}"), "es": format!("Postura {n}")},
                    "description": {"zh_tw":"贊成或反對", "en":"Agree or disagree", "es":"Acuerdo o desacuerdo"},
                    "rubric": ["強烈反對", "稍微反對", "無感", "稍微贊成", "強烈贊成"]
                })
            })
            .collect();
        sqlx::query("UPDATE topics SET radar_scale='stance', dimensions=$2, dimensions_prompt_version='topic-stance-dimensions-v1', dimensions_language='zh-TW' WHERE id=(SELECT topic_id FROM conversations WHERE id=$1)")
            .bind(id)
            .bind(sqlx::types::Json(dimensions))
            .execute(pool)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE conversations SET dimension_rules=$2 WHERE id=$1")
        .bind(id)
        .bind(on)
        .execute(pool)
        .await
        .unwrap();
}

async fn say(app: &axum::Router, actors: &Actors, conversation: &str) -> Vec<(String, Value)> {
    let response = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conversation}/messages"),
            Some(&actors.student),
            Some(json!({"content":"我認為如此，因為這是我的理由。"})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    parse_sse(&text_body(response).await)
}

async fn saved_ai_texts(pool: &PgPool, conversation: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq",
    )
    .bind(conversation.parse::<Uuid>().unwrap())
    .fetch_all(pool)
    .await
    .unwrap()
}

fn streamed_text(events: &[(String, Value)]) -> String {
    events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, data)| data["text"].as_str().unwrap())
        .collect()
}

#[sqlx::test]
async fn dimension_ids_and_keyword_annotations_never_reach_the_student(pool: PgPool) {
    // Reply 要 'static 字串；測試程序結束前都用得到，直接洩漏即可
    let meta_tail: &'static str = Box::leak(format!("課程）。{META_ASKING_D3}").into_boxed_str());
    let ai = FakeAi::with(vec![Reply(vec![
        "你會接受要求標註AI貢獻（d",
        "3）這類條件嗎？（關鍵詞：標註、",
        meta_tail,
    ])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    set_dimension_rules(&pool, &conversation, true).await;

    let events = say(&app, &actors, &conversation).await;

    let expected = "你會接受要求標註AI貢獻這類條件嗎？。";
    assert_eq!(streamed_text(&events), expected, "{events:?}");
    assert_eq!(saved_ai_texts(&pool, &conversation).await, vec![expected]);
    // 維度進度仍從 META 取得，不受過濾影響
    let asked: Vec<String> = sqlx::query_scalar(
        "SELECT unnest(question_dimensions) FROM messages WHERE conversation_id=$1 AND role='ai'",
    )
    .bind(conversation.parse::<Uuid>().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(asked, vec!["d3"]);
}

#[sqlx::test]
async fn conversations_without_dimension_rules_keep_the_reply_as_written(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        r#"請看 d3（關鍵詞：標註）。<<<META>>>{"question_type":"clarify"}"#,
    ])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let actors = seed_actors(&app).await;
    let conversation = start_conversation(&app, &actors).await;
    set_dimension_rules(&pool, &conversation, false).await;

    let events = say(&app, &actors, &conversation).await;

    assert_eq!(streamed_text(&events), "請看 d3（關鍵詞：標註）。");
    assert_eq!(
        saved_ai_texts(&pool, &conversation).await,
        vec!["請看 d3（關鍵詞：標註）。"]
    );
}

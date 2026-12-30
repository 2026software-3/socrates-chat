use crate::common;

use std::sync::Arc;

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    ai::{ChatRole, continuation_instruction, language_instruction, language_retry_instruction},
    config::Config,
};
use sqlx::PgPool;

struct Setup {
    app: Router,
    a: Actors,
    ai: Arc<FakeAi>,
    conv: String,
}

async fn setup(pool: PgPool, scripts: Vec<Script>, config: Config) -> Setup {
    let ai = FakeAi::with(scripts);
    let app = test_app_with_config(pool, ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    Setup { app, a, ai, conv }
}

async fn say(s: &Setup, text: &str, language: Option<&str>) -> (StatusCode, Vec<(String, Value)>) {
    let mut body = json!({ "content": text });
    if let Some(language) = language {
        body["language"] = json!(language);
    }
    let res = send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/messages", s.conv),
            Some(&s.a.student),
            Some(body),
        ),
    )
    .await;
    let status = res.status();
    let text = text_body(res).await;
    let events = if status == StatusCode::OK {
        parse_sse(&text)
    } else {
        vec![("error".into(), serde_json::from_str(&text).unwrap())]
    };
    (status, events)
}

fn deltas(events: &[(String, Value)]) -> String {
    events
        .iter()
        .filter(|(n, _)| n == "delta")
        .map(|(_, d)| d["text"].as_str().unwrap())
        .collect()
}

const ZH_REPLY: &str = "你說的「正義」是什麼意思？可以再多說一點你心裡的標準嗎？\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}";
const EN_REPLY: &str = "You said justice matters most here. What do you mean by justice in this situation?\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}";

async fn languages(pool: &PgPool, conv: &str) -> (String, Vec<Option<String>>) {
    let id: uuid::Uuid = conv.parse().unwrap();
    let current: String = sqlx::query_scalar("SELECT language FROM conversations WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
    let versions = sqlx::query_scalar(
        "SELECT rules_version FROM messages WHERE conversation_id = $1 AND role = 'ai' ORDER BY seq",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap();
    (current, versions)
}

#[sqlx::test]
async fn switching_language_mid_conversation_uses_that_languages_prompt(pool: PgPool) {
    let s = setup(
        pool.clone(),
        vec![Reply(vec![ZH_REPLY]), Reply(vec![EN_REPLY])],
        test_config(),
    )
    .await;

    let (status, _) = say(&s, "我認為應該拉桿。", None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, events) = say(&s, "Because saving five people is more just.", Some("en")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(deltas(&events).starts_with("You said justice"));

    {
        let reqs = s.ai.requests.lock().unwrap();
        assert!(!reqs[0].system.contains("and only in English"));
        assert!(
            !reqs[0]
                .messages
                .last()
                .unwrap()
                .content
                .contains(language_instruction("zh-TW"))
        );
        assert!(reqs[1].system.contains("and only in English"));
        assert_eq!(reqs[1].messages[0].content, "我認為應該拉桿。");
        assert!(
            reqs[1]
                .messages
                .last()
                .unwrap()
                .content
                .ends_with(language_instruction("en"))
        );
    }

    let (current, versions) = languages(&pool, &s.conv).await;
    assert_eq!(current, "en");
    assert_eq!(
        versions,
        [
            Some("v1.25/zh-TW".to_string()),
            Some("v1.25/en".to_string())
        ]
    );
}

#[sqlx::test]
async fn a_wrong_language_reply_after_switching_is_retried_before_anything_is_streamed(
    pool: PgPool,
) {
    let s = setup(
        pool,
        vec![
            Reply(vec![ZH_REPLY]),
            Reply(vec![ZH_REPLY]),
            Reply(vec![EN_REPLY]),
        ],
        test_config(),
    )
    .await;
    say(&s, "我認為應該拉桿。", None).await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;

    let text = deltas(&events);
    assert!(text.starts_with("You said justice"), "{text}");
    assert!(!text.contains('正'));
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 3);
    let reqs = s.ai.requests.lock().unwrap();
    assert!(
        reqs[2]
            .messages
            .last()
            .unwrap()
            .content
            .ends_with(language_retry_instruction("en"))
    );
}

#[sqlx::test]
async fn a_single_language_conversation_is_checked_too(pool: PgPool) {
    let s = setup(
        pool,
        vec![Reply(vec![EN_REPLY]), Reply(vec![ZH_REPLY])],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "我認為應該拉桿。", None).await;
    assert!(deltas(&events).starts_with("你說的"));
    assert_eq!(s.ai.request_count(), 2);
    let reqs = s.ai.requests.lock().unwrap();
    assert!(
        !reqs[0]
            .messages
            .last()
            .unwrap()
            .content
            .contains(language_instruction("zh-TW"))
    );
}

#[sqlx::test]
async fn omitted_language_keeps_the_current_one(pool: PgPool) {
    let s = setup(
        pool.clone(),
        vec![Reply(vec![EN_REPLY]), Reply(vec![EN_REPLY])],
        test_config(),
    )
    .await;
    say(&s, "I would pull the lever.", Some("en")).await;
    say(&s, "Because five is more than one.", None).await;
    let (current, versions) = languages(&pool, &s.conv).await;
    assert_eq!(current, "en");
    assert!(versions.iter().all(|v| v.as_deref() == Some("v1.25/en")));
}

#[sqlx::test]
async fn unsupported_language_is_rejected(pool: PgPool) {
    let s = setup(pool, vec![], test_config()).await;
    let (status, events) = say(&s, "Bonjour", Some("fr")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(events[0].1["error"]["code"], "invalid_language");
    assert_eq!(s.ai.request_count(), 0);
}

async fn post(s: &Setup, text: &str, language: &str) -> axum::response::Response {
    send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/messages", s.conv),
            Some(&s.a.student),
            Some(json!({ "content": text, "language": language })),
        ),
    )
    .await
}

#[sqlx::test]
async fn switching_language_while_a_reply_is_generating_only_affects_the_next_turn(pool: PgPool) {
    let (open, gate) = tokio::sync::watch::channel(false);
    let s = setup(
        pool.clone(),
        vec![Gated(vec![ZH_REPLY], gate), Reply(vec![EN_REPLY])],
        test_config(),
    )
    .await;

    let first = post(&s, "我認為應該拉桿。", "zh-TW").await;
    assert_eq!(first.status(), StatusCode::OK);

    let refused = post(&s, "Because five is more than one.", "en").await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(refused).await["error"]["code"],
        "reply_in_progress"
    );
    assert_eq!(languages(&pool, &s.conv).await.0, "zh-TW");

    open.send(true).unwrap();
    let events = parse_sse(&text_body(first).await);
    assert!(deltas(&events).starts_with("你說的"));
    assert_eq!(events.last().unwrap().0, "done");

    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert!(deltas(&events).starts_with("You said justice"));
    let (current, versions) = languages(&pool, &s.conv).await;
    assert_eq!(current, "en");
    assert_eq!(
        versions,
        [
            Some("v1.25/zh-TW".to_string()),
            Some("v1.25/en".to_string())
        ]
    );
}

#[sqlx::test]
async fn after_the_retry_limit_the_reply_is_passed_through_instead_of_failing(pool: PgPool) {
    let s = setup(
        pool.clone(),
        vec![
            Reply(vec![ZH_REPLY]),
            Reply(vec![ZH_REPLY]),
            Reply(vec![ZH_REPLY]),
            Reply(vec![ZH_REPLY]),
        ],
        test_config(),
    )
    .await;
    say(&s, "我認為應該拉桿。", None).await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert!(deltas(&events).starts_with("你說的"));
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 4);
    let generating: bool =
        sqlx::query_scalar("SELECT generating_since IS NOT NULL FROM conversations WHERE id = $1")
            .bind(s.conv.parse::<uuid::Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!generating, "the claim must be released");
}

#[sqlx::test]
async fn the_retry_limit_is_configurable(pool: PgPool) {
    let mut config = test_config();
    config.language_guard.max_retries = 0;
    let s = setup(
        pool,
        vec![Reply(vec![ZH_REPLY]), Reply(vec![ZH_REPLY])],
        config,
    )
    .await;
    say(&s, "我認為應該拉桿。", None).await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert!(deltas(&events).starts_with("你說的"));
    assert_eq!(s.ai.request_count(), 2);
}

const EN_THEN_ZH: &str = "You said justice matters most here, and that is an important point. 但是你有沒有想過，如果那五個人是罪犯呢？這樣還公平嗎？\n<<<META>>>\n{\"question_type\":\"counterexample\",\"advance\":false}";
const EN_CONTINUATION: &str = "But have you considered whether it would still be fair if those five people were criminals?\n<<<META>>>\n{\"question_type\":\"counterexample\",\"advance\":false}";

async fn switched_setup(pool: PgPool, rest: Vec<Script>, config: Config) -> Setup {
    let mut scripts = vec![Reply(vec![ZH_REPLY])];
    scripts.extend(rest);
    let s = setup(pool, scripts, config).await;
    say(&s, "我認為應該拉桿。", None).await;
    s
}

#[sqlx::test]
async fn a_reply_that_switches_language_midway_continues_from_the_breakpoint(pool: PgPool) {
    let s = switched_setup(
        pool.clone(),
        vec![Reply(vec![EN_THEN_ZH]), Reply(vec![EN_CONTINUATION])],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;

    let text = deltas(&events);
    assert_eq!(
        text.trim_end(),
        "You said justice matters most here, and that is an important point. But have you considered whether it would still be fair if those five people were criminals?"
    );
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(events.last().unwrap().1["question_type"], "counterexample");

    {
        let reqs = s.ai.requests.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        let n = reqs[2].messages.len();
        assert_eq!(n, reqs[1].messages.len() + 2);
        assert_eq!(reqs[2].messages[n - 2].role, ChatRole::Assistant);
        assert_eq!(
            reqs[2].messages[n - 2].content,
            "You said justice matters most here, and that is an important point. "
        );
        assert_eq!(
            reqs[2].messages[n - 1].content,
            continuation_instruction("en")
        );
    }

    let content: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id = $1 AND role = 'ai' ORDER BY seq DESC LIMIT 1",
    )
    .bind(s.conv.parse::<uuid::Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(content, text.trim_end());
}

#[sqlx::test]
async fn a_continuation_that_repeats_what_was_sent_is_not_shown_twice(pool: PgPool) {
    const REPEATING: &str = "You said justice matters most here, and that is an important point. But have you considered whether it would still be fair if those five people were criminals?\n<<<META>>>\n{\"question_type\":\"counterexample\",\"advance\":false}";
    let s = switched_setup(
        pool,
        vec![
            Reply(vec![EN_THEN_ZH]),
            Reply(vec![
                "You said justice ",
                "matters most here, and that ",
                &REPEATING[45..],
            ]),
        ],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert_eq!(
        deltas(&events).trim_end(),
        "You said justice matters most here, and that is an important point. But have you considered whether it would still be fair if those five people were criminals?"
    );
}

#[sqlx::test]
async fn a_continuation_repeating_the_last_clause_in_small_pieces_is_not_shown_twice(pool: PgPool) {
    let s = switched_setup(
        pool,
        vec![
            Reply(vec![EN_THEN_ZH]),
            Reply(vec!["and that", " is an important point.", EN_CONTINUATION]),
        ],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert_eq!(
        deltas(&events).trim_end(),
        "You said justice matters most here, and that is an important point. But have you considered whether it would still be fair if those five people were criminals?"
    );
}

#[sqlx::test]
async fn a_short_closing_sentence_in_simplified_chinese_is_rewritten(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            Reply(vec![
                "你說的「正義」是什麼意思？可以再多說一點你心裡的標準嗎？",
                "谢谢。\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}",
            ]),
            Reply(vec![
                "謝謝你。\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}",
            ]),
        ],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "我認為應該拉桿。", None).await;
    assert_eq!(
        deltas(&events).trim_end(),
        "你說的「正義」是什麼意思？可以再多說一點你心裡的標準嗎？謝謝你。"
    );
    assert_eq!(s.ai.request_count(), 2);
}

#[sqlx::test]
async fn a_rejected_stream_is_cut_off_instead_of_waiting_for_it_to_finish(pool: PgPool) {
    // 後面的片段跑完會超過測試設定的 1 秒完整回覆期限：沒有中斷上游就會逾時失敗
    let s = switched_setup(
        pool,
        vec![
            Paced(
                vec![
                    "但是你有沒有想過，如果那五個人是罪犯呢？這樣還公平嗎？",
                    "我",
                    "們",
                    "再",
                    "想",
                    "一",
                    "想",
                    "這",
                    "件",
                    "事",
                    "。",
                ],
                std::time::Duration::from_millis(150),
            ),
            Reply(vec![EN_REPLY]),
        ],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert!(deltas(&events).starts_with("You said justice"));
    assert_eq!(events.last().unwrap().0, "done");
}

#[sqlx::test]
async fn a_continuation_that_hangs_times_out_cleanly(pool: PgPool) {
    let s = switched_setup(
        pool.clone(),
        vec![Reply(vec![EN_THEN_ZH]), Hang, Hang],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    let (name, error) = events.last().unwrap();
    assert_eq!(name, "error");
    assert_eq!(error["code"], "ai_unavailable");
    let (generating, ai_messages): (bool, i64) = sqlx::query_as(
        "SELECT generating_since IS NOT NULL,
                (SELECT count(*) FROM messages WHERE conversation_id = c.id AND role = 'ai')
         FROM conversations c WHERE id = $1",
    )
    .bind(s.conv.parse::<uuid::Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!generating);
    assert_eq!(ai_messages, 1, "the partial reply is not saved");
}

#[sqlx::test]
async fn quoting_a_whole_sentence_in_another_language_is_rewritten(pool: PgPool) {
    const QUOTING: &str = "You wrote “我認為應該拉桿，因為救五個人比較正義”, which is a striking claim. What makes you believe it?\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}";
    let s = switched_setup(
        pool,
        vec![Reply(vec![QUOTING]), Reply(vec![EN_REPLY])],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "我認為應該拉桿，因為救五個人比較正義。", Some("en")).await;
    let text = deltas(&events);
    assert!(text.starts_with("You said justice"), "{text}");
    assert!(!text.contains('拉'));
    assert_eq!(s.ai.request_count(), 3);
}

#[sqlx::test]
async fn chinese_typed_into_the_english_interface_is_still_answered_in_english(pool: PgPool) {
    let s = setup(
        pool.clone(),
        vec![Reply(vec![ZH_REPLY]), Reply(vec![EN_REPLY])],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "我認為應該拉桿，因為救五個人比較正義。", Some("en")).await;
    assert!(deltas(&events).starts_with("You said justice"));
    assert_eq!(s.ai.request_count(), 2);
    let reqs = s.ai.requests.lock().unwrap();
    assert!(
        reqs[0]
            .messages
            .last()
            .unwrap()
            .content
            .ends_with(language_instruction("en"))
    );
}

#[sqlx::test]
async fn a_short_chinese_message_in_the_english_interface_adds_no_language_instruction(
    pool: PgPool,
) {
    let s = setup(pool, vec![Reply(vec![EN_REPLY])], test_config()).await;
    say(&s, "好", Some("en")).await;
    let reqs = s.ai.requests.lock().unwrap();
    assert!(
        !reqs[0]
            .messages
            .last()
            .unwrap()
            .content
            .contains(language_instruction("en"))
    );
}

fn delta_count(events: &[(String, Value)]) -> usize {
    events.iter().filter(|(n, _)| n == "delta").count()
}

const LONG_SENTENCE: &str = "You said that saving five people is more just than saving one, but what would you say if the one person were someone you love and the five were strangers you have never met before today?";

async fn pieces_with_window(pool: PgPool, window_units: usize) -> Vec<(String, Value)> {
    let mut config = test_config();
    config.language_guard.window_units = window_units;
    let mut chunks: Vec<&'static str> = LONG_SENTENCE.split_inclusive(' ').collect();
    chunks.push("\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}");
    let s = switched_setup(pool, vec![Reply(chunks)], config).await;
    say(&s, "Because five is more than one.", Some("en"))
        .await
        .1
}

#[sqlx::test]
async fn the_window_is_counted_in_words_for_english(pool: PgPool) {
    let events = pieces_with_window(pool, 10).await;
    let pieces: Vec<String> = events
        .iter()
        .filter(|(n, _)| n == "delta")
        .map(|(_, d)| d["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        pieces[0],
        "You said that saving five people is more just than "
    );
    assert_eq!(pieces[0].split_whitespace().count(), 10);
    assert!(pieces.len() >= 4, "{pieces:?}");
    assert_eq!(deltas(&events).trim_end(), LONG_SENTENCE);
}

#[sqlx::test]
async fn a_large_window_holds_the_sentence_until_it_ends(pool: PgPool) {
    let events = pieces_with_window(pool, 400).await;
    assert!(delta_count(&events) <= 2, "{}", delta_count(&events));
    assert_eq!(deltas(&events).trim_end(), LONG_SENTENCE);
}

#[sqlx::test]
async fn the_foreign_share_threshold_is_configurable(pool: PgPool) {
    const MIXED: &str = "You said 正義很重要 but what about the five people?\n<<<META>>>\n{\"question_type\":\"clarify\",\"advance\":false}";
    let mut lenient = test_config();
    lenient.language_guard.max_foreign_share = 0.95;
    let s = switched_setup(pool, vec![Reply(vec![MIXED])], lenient).await;
    let (_, events) = say(&s, "Because five is more than one.", Some("en")).await;
    assert!(deltas(&events).contains("正義很重要"));
    assert_eq!(s.ai.request_count(), 2);
}

const TREE: &str = r#"{"topic_id":"TREE","title":"Accionar la palanca","nodes":[{"id":"TREE-C0","kind":"claim","label":"Accionar la palanca","source_round":1,"evidence":"我認為應該拉桿。","parent":null,"relation":null,"origin":"user"}],"views":[{"status":"current","root_id":"TREE-C0"}],"transitions":[]}"#;

#[sqlx::test]
async fn the_argument_tree_uses_account_language_and_keeps_mixed_language_quotes(pool: PgPool) {
    let s = setup(
        pool.clone(),
        vec![
            Reply(vec![ZH_REPLY]),
            Reply(vec![EN_REPLY]),
            Reply(vec![TREE]),
        ],
        test_config(),
    )
    .await;
    say(&s, "我認為應該拉桿。", None).await;
    say(&s, "Because five is more than one.", Some("en")).await;
    sqlx::query("UPDATE users SET language = 'es' WHERE email = 'student@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(s.conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();

    let path = format!("/api/conversations/{}/argument-tree", s.conv);
    let res = send(&s.app, json_req("POST", &path, Some(&s.a.student), None)).await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let mut tree = Value::Null;
    for _ in 0..1000 {
        tree = json_body(send(&s.app, get(&path, Some(&s.a.student))).await).await;
        if tree["status"] != "pending" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(tree["status"], "ready", "{tree}");

    let reqs = s.ai.requests.lock().unwrap();
    let request = reqs.last().unwrap();
    assert_eq!(
        tree["prompt_version"],
        "main-argument-tree-policy-shift-v3/es"
    );
    assert_eq!(
        request.system,
        socrates_chat_backend::summary::main_argument_tree::prompt_for("es")
    );
    let input = &request.messages[0].content;
    assert!(input.contains("我認為應該拉桿。"));
    assert!(input.contains("Because five is more than one."));
}

#[sqlx::test]
async fn a_failure_before_any_text_reaches_the_student_is_retried(pool: PgPool) {
    let s = setup(
        pool,
        vec![FailAfter(vec!["講到一半"]), Reply(vec![ZH_REPLY])],
        test_config(),
    )
    .await;
    let (_, events) = say(&s, "我認為應該拉桿。", None).await;
    assert!(deltas(&events).starts_with("你說的"));
    assert!(!deltas(&events).contains("講到一半"));
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 2);
}

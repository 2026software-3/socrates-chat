use crate::common;

use std::sync::Arc;

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::config::Config;
use sqlx::PgPool;

struct Setup {
    app: Router,
    a: Actors,
    ai: Arc<FakeAi>,
    conv: String,
}

async fn setup(pool: PgPool, scripts: Vec<Script>) -> Setup {
    setup_with_config(pool, scripts, test_config()).await
}

async fn setup_with_config(pool: PgPool, scripts: Vec<Script>, config: Config) -> Setup {
    let ai = FakeAi::with(scripts);
    let app = test_app_with_config(pool, ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    Setup { app, a, ai, conv }
}

async fn say(s: &Setup, text: &str) -> Vec<(String, Value)> {
    let res = send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/messages", s.conv),
            Some(&s.a.student),
            Some(json!({"content": text})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let mut events = parse_sse(&text_body(res).await);
    let (name, saved) = events.remove(0);
    assert_eq!(name, "message");
    assert_eq!(saved["role"], "student");
    assert_eq!(saved["content"], text);
    assert_eq!(saved["auto_ended"], false);
    events
}

async fn stream_events(s: &Setup) -> Vec<(String, Value)> {
    let res = send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/stream", s.conv),
            Some(&s.a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    parse_sse(&text_body(res).await)
}

async fn saved_stage(s: &Setup, pool: &PgPool) -> i16 {
    sqlx::query_scalar("SELECT stage FROM conversations WHERE id = $1::uuid")
        .bind(&s.conv)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn detail(s: &Setup) -> Value {
    json_body(
        send(
            &s.app,
            get(
                &format!("/api/conversations/{}", s.conv),
                Some(&s.a.student),
            ),
        )
        .await,
    )
    .await
}

const REPLY: [&str; 3] = [
    "你說的「正義」",
    "是什麼意思？\n<<<META>>>\n",
    "{\"question_type\":\"clarify\",\"advance\":false}",
];

#[sqlx::test]
async fn streams_reply_saves_it_and_hides_meta(pool: PgPool) {
    let s = setup(pool, vec![Reply(REPLY.to_vec())]).await;
    let events = say(&s, "我認為應該拉桿。").await;

    let deltas: String = events
        .iter()
        .filter(|(n, _)| n == "delta")
        .map(|(_, d)| d["text"].as_str().unwrap())
        .collect();
    assert_eq!(deltas, "你說的「正義」是什麼意思？\n");
    assert!(!deltas.contains("META"));
    let (name, done) = events.last().unwrap();
    assert_eq!(name, "done");
    assert_eq!(done["question_type"], "clarify");
    assert!(done.get("stage").is_none(), "{done}");
    assert_eq!(done["suggest_end"], false);

    let d = detail(&s).await;
    let msgs = d["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1]["role"], "ai");
    assert_eq!(msgs[1]["content"], "你說的「正義」是什麼意思？");
    assert_eq!(msgs[1]["question_type"], "clarify");

    let reqs = s.ai.requests.lock().unwrap();
    assert!(reqs[0].system.contains("電車難題"));
    assert_eq!(reqs[0].messages.len(), 1);
}

#[sqlx::test]
async fn rules_version_is_recorded_on_ai_reply(pool: PgPool) {
    let s = setup(pool.clone(), vec![Reply(REPLY.to_vec())]).await;
    say(&s, "嗨").await;
    let (v,): (Option<String>,) =
        sqlx::query_as("SELECT rules_version FROM messages WHERE role = 'ai'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(v.as_deref(), Some(socrates_chat_backend::ai::RULES_VERSION));
}

#[sqlx::test]
async fn english_conversation_uses_an_english_prompt_and_version(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        "What do you mean?<<<META>>>{\"question_type\":\"clarify\",\"advance\":false}",
    ])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let updated = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.student),
            Some(json!({"language": "en"})),
        ),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let conv = start_conversation(&app, &a).await;
    let setup = Setup { app, a, ai, conv };

    say(&setup, "I would pull the lever.").await;

    {
        let requests = setup.ai.requests.lock().unwrap();
        assert!(requests[0].system.contains("and only in English"));
    }
    let version: String =
        sqlx::query_scalar("SELECT rules_version FROM messages WHERE role = 'ai'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(version, "v1.25/en");
}

#[sqlx::test]
async fn stage_advances_one_step_at_a_time_and_never_back(pool: PgPool) {
    let adv = || {
        Reply(vec![
            "問題？<<<META>>>{\"question_type\":\"reason\",\"advance\":true}",
        ])
    };
    let stay = || {
        Reply(vec![
            "問題？<<<META>>>{\"question_type\":\"reason\",\"advance\":false}",
        ])
    };
    let s = setup(pool.clone(), vec![adv(), stay(), adv(), adv()]).await;

    say(&s, "一").await;
    assert_eq!(saved_stage(&s, &pool).await, 2);
    say(&s, "二").await;
    assert_eq!(saved_stage(&s, &pool).await, 2);
    let done = say(&s, "三").await.last().unwrap().1.clone();
    assert_eq!(saved_stage(&s, &pool).await, 3);
    assert_eq!(done["suggest_end"], false);
    let done = say(&s, "四").await.last().unwrap().1.clone();
    assert_eq!(saved_stage(&s, &pool).await, 3);
    assert_eq!(done["suggest_end"], true);
    assert_eq!(detail(&s).await["converge_ready"], true);
}

#[sqlx::test]
async fn bad_meta_keeps_stage_and_still_saves_reply(pool: PgPool) {
    let s = setup(pool.clone(), vec![Reply(vec!["只有文字，沒有結構化段落"])]).await;
    let events = say(&s, "嗨").await;
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(saved_stage(&s, &pool).await, 1);
    assert_eq!(detail(&s).await["messages"].as_array().unwrap().len(), 2);
}

#[sqlx::test]
async fn retries_once_when_nothing_was_streamed(pool: PgPool) {
    let s = setup(pool, vec![Fail, Reply(REPLY.to_vec())]).await;
    let events = say(&s, "嗨").await;
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 2);
}

#[sqlx::test]
async fn gives_up_after_one_retry_and_keeps_student_message(pool: PgPool) {
    let s = setup(pool, vec![Fail, Fail, Reply(REPLY.to_vec())]).await;
    let events = say(&s, "我的想法很長很長").await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "error");
    assert_eq!(events[0].1["code"], "ai_unavailable");
    assert_eq!(s.ai.request_count(), 2);

    let msgs = detail(&s).await["messages"].clone();
    assert_eq!(msgs.as_array().unwrap().len(), 1);
    assert_eq!(msgs[0]["content"], "我的想法很長很長");

    let events = stream_events(&s).await;
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(detail(&s).await["messages"].as_array().unwrap().len(), 2);
}

#[sqlx::test]
async fn mid_stream_failure_is_not_retried_and_discards_partial(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            FailAfter(vec!["講到一半，我想先問你一件事。"]),
            Reply(REPLY.to_vec()),
        ],
    )
    .await;
    let events = say(&s, "嗨").await;
    assert_eq!(events.last().unwrap().0, "error");
    assert_eq!(s.ai.request_count(), 1);
    assert_eq!(detail(&s).await["messages"].as_array().unwrap().len(), 1);
}

/// 分隔標記已出現（回覆已完整）後才中斷：學生已讀到整段回覆，照常保存、不重試，只缺 META。
#[sqlx::test]
async fn failure_after_the_meta_marker_keeps_the_complete_reply(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            FailAfter(vec![
                "你說的「正義」",
                "是什麼意思？\n<<<META>>>\n",
                "{\"question_",
            ]),
            Reply(REPLY.to_vec()),
        ],
    )
    .await;
    let events = say(&s, "嗨").await;
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");
    assert_eq!(s.ai.request_count(), 1);
    let messages = detail(&s).await["messages"].clone();
    assert_eq!(messages.as_array().unwrap().len(), 2);
    assert_eq!(messages[1]["content"], "你說的「正義」是什麼意思？");
}

#[sqlx::test]
async fn first_token_timeout_counts_as_failure_and_retries(pool: PgPool) {
    let s = setup(pool, vec![Hang, Hang]).await;
    let events = say(&s, "嗨").await;
    assert_eq!(events.last().unwrap().1["code"], "ai_unavailable");
    assert_eq!(s.ai.request_count(), 2);
}

#[sqlx::test]
async fn reasoning_before_the_first_word_does_not_trip_the_first_token_timeout(pool: PgPool) {
    let paced = [""].into_iter().chain(REPLY).collect();
    let s = setup(
        pool,
        vec![Paced(paced, std::time::Duration::from_millis(150))],
    )
    .await;
    let events = say(&s, "嗨").await;
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 1);
    assert!(
        events
            .iter()
            .filter(|(n, _)| n == "delta")
            .all(|(_, d)| !d["text"].as_str().unwrap().is_empty())
    );
}

#[sqlx::test]
async fn nothing_to_reply_when_last_message_is_ai(pool: PgPool) {
    let s = setup(pool, vec![Reply(REPLY.to_vec())]).await;
    let url = format!("/api/conversations/{}/stream", s.conv);
    let res = send(&s.app, json_req("POST", &url, Some(&s.a.student), None)).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    say(&s, "嗨").await;
    let res = send(&s.app, json_req("POST", &url, Some(&s.a.student), None)).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(res).await["error"]["code"], "nothing_to_reply");
    assert_eq!(s.ai.request_count(), 1);
}

#[sqlx::test]
async fn stream_rejects_ended_conversation(pool: PgPool) {
    let s = setup(pool.clone(), vec![]).await;
    seed_student_message(&pool, &s.conv, "嗨").await;
    sqlx::query("UPDATE conversations SET status = 'ended'")
        .execute(&pool)
        .await
        .unwrap();
    let res = send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/stream", s.conv),
            Some(&s.a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(s.ai.request_count(), 0);
}

const CLOSING: &str =
    "謝謝你的討論，今天就到這裡。<<<META>>>{\"question_type\":\"wrap_up\",\"advance\":false}";

async fn summary_rows(s: &Setup) -> Value {
    let res = send(
        &s.app,
        get(
            &format!("/api/conversations/{}/summary", s.conv),
            Some(&s.a.student),
        ),
    )
    .await;
    json_body(res).await
}

#[sqlx::test]
async fn a_closing_reply_at_the_wrap_up_turn_ends_the_discussion(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            Reply(REPLY.to_vec()),
            Reply(REPLY.to_vec()),
            Reply(vec![CLOSING]),
            Reply(vec!["<<<META>>>{}"]),
        ],
    )
    .await;
    say(&s, "一").await;
    say(&s, "二").await;
    let done = say(&s, "三").await.last().unwrap().1.clone();
    assert_eq!(done["ended"], true);
    assert_eq!(detail(&s).await["status"], "ended");
    assert!(summary_rows(&s).await["status"].is_string());
}

#[sqlx::test]
async fn an_early_closing_reply_does_not_end_the_discussion(pool: PgPool) {
    let s = setup(pool, vec![Reply(vec![CLOSING])]).await;
    let done = say(&s, "一").await.last().unwrap().1.clone();
    assert_eq!(done["ended"], false);
    assert_eq!(detail(&s).await["status"], "active");
}

#[sqlx::test]
async fn a_closing_reply_once_converged_ends_the_discussion(pool: PgPool) {
    let adv = || {
        Reply(vec![
            "問題？<<<META>>>{\"question_type\":\"reason\",\"advance\":true}",
        ])
    };
    let config = Config {
        wrap_up_turn: 15,
        max_turns: 20,
        ..test_config()
    };
    let s = setup_with_config(
        pool,
        vec![
            adv(),
            adv(),
            Reply(vec![
                "謝謝你的討論。<<<META>>>{\"question_type\":\"wrap_up\",\"advance\":true}",
            ]),
        ],
        config,
    )
    .await;
    say(&s, "一").await;
    say(&s, "二").await;
    let done = say(&s, "三").await.last().unwrap().1.clone();
    assert_eq!(done["ended"], true);
    assert_eq!(detail(&s).await["status"], "ended");
}

#[sqlx::test]
async fn prompt_asks_to_wrap_up_from_configured_turn(pool: PgPool) {
    let s = setup(
        pool,
        vec![
            Reply(REPLY.to_vec()),
            Reply(REPLY.to_vec()),
            Reply(REPLY.to_vec()),
        ],
    )
    .await;
    for t in ["一", "二", "三"] {
        say(&s, t).await;
    }
    let reqs = s.ai.requests.lock().unwrap().clone();
    assert!(!reqs[1].system.contains("當前最高優先指令"));
    assert!(reqs[2].system.contains("當前最高優先指令"));
    // 歷史裡的追問會蓋過系統提示，所以模型最後讀到的也要是收尾指令；但不寫進紀錄
    assert_eq!(reqs[1].messages.last().unwrap().content, "二");
    let last = &reqs[2].messages.last().unwrap().content;
    assert!(last.starts_with("三"));
    assert!(last.contains("本次例外"));
    assert_eq!(reqs[2].messages.len(), 5);
    let saved = detail(&s).await;
    assert!(
        saved["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["content"] == "三")
    );
}

#[sqlx::test]
async fn reading_the_stream_url_does_not_generate_a_reply(pool: PgPool) {
    let s = setup(pool.clone(), vec![Reply(REPLY.to_vec())]).await;
    seed_student_message(&pool, &s.conv, "嗨").await;
    let url = format!("/api/conversations/{}/stream", s.conv);
    let res = send(&s.app, get(&url, Some(&s.a.student))).await;
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(s.ai.request_count(), 0);
    assert_eq!(stream_events(&s).await.last().unwrap().0, "done");
}

#[sqlx::test]
async fn stream_is_owner_only(pool: PgPool) {
    let s = setup(pool.clone(), vec![Reply(REPLY.to_vec())]).await;
    seed_student_message(&pool, &s.conv, "嗨").await;
    let url = format!("/api/conversations/{}/stream", s.conv);
    for cookie in [&s.a.teacher, &s.a.admin] {
        assert_eq!(
            send(&s.app, json_req("POST", &url, Some(cookie), None))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        send(&s.app, json_req("POST", &url, Some(&s.a.outsider), None))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(&s.app, json_req("POST", &url, None, None))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(s.ai.request_count(), 0);
}

#[sqlx::test]
async fn only_one_reply_stream_per_conversation(pool: PgPool) {
    let s = setup(pool.clone(), vec![Reply(REPLY.to_vec())]).await;
    seed_student_message(&pool, &s.conv, "嗨").await;
    let url = format!("/api/conversations/{}/stream", s.conv);

    sqlx::query("UPDATE conversations SET generating_since = now()")
        .execute(&pool)
        .await
        .unwrap();
    let res = send(&s.app, json_req("POST", &url, Some(&s.a.student), None)).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(res).await["error"]["code"], "reply_in_progress");
    let res = send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/messages", s.conv),
            Some(&s.a.student),
            Some(json!({"content": "插話"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(s.ai.request_count(), 0);

    sqlx::query("UPDATE conversations SET generating_since = now() - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(stream_events(&s).await.last().unwrap().0, "done");
    let (g,): (Option<chrono::DateTime<chrono::Utc>>,) =
        sqlx::query_as("SELECT generating_since FROM conversations")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(g.is_none());
}

#[sqlx::test]
async fn second_stream_joins_the_running_reply_instead_of_starting_another(pool: PgPool) {
    let config = Config {
        ai_first_token_timeout: std::time::Duration::from_secs(1),
        ..test_config()
    };
    let s = setup_with_config(
        pool.clone(),
        vec![Hang, Hang, Reply(REPLY.to_vec())],
        config,
    )
    .await;
    seed_student_message(&pool, &s.conv, "嗨").await;
    let url = format!("/api/conversations/{}/stream", s.conv);

    let (app, cookie, url1) = (s.app.clone(), s.a.student.clone(), url.clone());
    let first = tokio::spawn(async move {
        text_body(send(&app, json_req("POST", &url1, Some(&cookie), None)).await).await
    });
    wait_until_generating(&s).await;
    let second =
        text_body(send(&s.app, json_req("POST", &url, Some(&s.a.student), None)).await).await;
    let events = parse_sse(&first.await.unwrap());
    assert_eq!(events.last().unwrap().0, "error");
    assert_eq!(parse_sse(&second), events);
    assert_eq!(s.ai.request_count(), 2);

    assert_eq!(stream_events(&s).await.last().unwrap().0, "done");
}

async fn wait_until_generating(s: &Setup) {
    for _ in 0..200 {
        if detail(s).await["generating"] == true {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("reply never started generating");
}

#[sqlx::test]
async fn leaving_mid_reply_and_coming_back_resumes_the_same_reply(pool: PgPool) {
    let pace = std::time::Duration::from_millis(400);
    let config = Config {
        ai_first_token_timeout: std::time::Duration::from_secs(2),
        ai_total_timeout: std::time::Duration::from_secs(5),
        ..test_config()
    };
    let s = setup_with_config(pool.clone(), vec![Paced(REPLY.to_vec(), pace)], config).await;
    assert_eq!(detail(&s).await["generating"], false);

    let res = send(
        &s.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/messages", s.conv),
            Some(&s.a.student),
            Some(json!({"content": "嗨"})),
        ),
    )
    .await;
    let mut body = res.into_body().into_data_stream();
    let mut seen = String::new();
    while !seen.contains("event: delta") {
        let chunk = futures_util::StreamExt::next(&mut body)
            .await
            .unwrap()
            .unwrap();
        seen.push_str(std::str::from_utf8(&chunk).unwrap());
    }
    drop(body);

    assert_eq!(detail(&s).await["generating"], true);
    let events = stream_events(&s).await;
    let text: String = events
        .iter()
        .filter(|(name, _)| name == "delta")
        .map(|(_, v)| v["text"].as_str().unwrap())
        .collect();
    assert_eq!(text, "你說的「正義」是什麼意思？\n");
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 1);

    let d = detail(&s).await;
    assert_eq!(d["generating"], false);
    assert_eq!(d["messages"][1]["content"], "你說的「正義」是什麼意思？");
}

#[sqlx::test]
async fn judgement_reason_is_stored_but_never_streamed(pool: PgPool) {
    let s = setup(
        pool.clone(),
        vec![Reply(vec![
            "請說明理由？<<<META>>>{\"question_type\":\"reason\",\"advance\":false,\"reason\":\"尚未說明關鍵詞\"}",
        ])],
    )
    .await;
    let events = say(&s, "嗨").await;
    assert!(!format!("{events:?}").contains("尚未說明關鍵詞"));
    let (r,): (Option<String>,) =
        sqlx::query_as("SELECT advance_reason FROM messages WHERE role = 'ai'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(r.as_deref(), Some("尚未說明關鍵詞"));
    assert!(!detail(&s).await.to_string().contains("尚未說明關鍵詞"));
}

#[sqlx::test]
async fn failure_after_only_hidden_meta_prefix_still_retries(pool: PgPool) {
    let s = setup(pool, vec![FailAfter(vec!["<<<MET"]), Reply(REPLY.to_vec())]).await;
    assert_eq!(say(&s, "嗨").await.last().unwrap().0, "done");
    assert_eq!(s.ai.request_count(), 2);
}

#[sqlx::test]
async fn posting_a_message_holds_the_claim_until_the_reply_finishes(pool: PgPool) {
    let s = setup(pool.clone(), vec![Hang, Hang]).await;
    let url = format!("/api/conversations/{}/messages", s.conv);

    let (app, cookie, url1) = (s.app.clone(), s.a.student.clone(), url.clone());
    let first = tokio::spawn(async move {
        let req = json_req("POST", &url1, Some(&cookie), Some(json!({"content": "嗨"})));
        text_body(send(&app, req).await).await
    });
    let mut claimed = false;
    for _ in 0..200 {
        let (g,): (Option<chrono::DateTime<chrono::Utc>>,) =
            sqlx::query_as("SELECT generating_since FROM conversations")
                .fetch_one(&pool)
                .await
                .unwrap();
        if g.is_some() {
            claimed = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(claimed, "POST never claimed the conversation");

    let res = send(
        &s.app,
        json_req(
            "POST",
            &url,
            Some(&s.a.student),
            Some(json!({"content": "插話"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(res).await["error"]["code"], "reply_in_progress");

    let events = parse_sse(&first.await.unwrap());
    assert_eq!(events[0].0, "message");
    assert_eq!(events.last().unwrap().1["code"], "ai_unavailable");
    let d = detail(&s).await;
    assert_eq!(d["messages"].as_array().unwrap().len(), 1);
    assert_eq!(d["turn_count"], 1);
    let (g,): (Option<chrono::DateTime<chrono::Utc>>,) =
        sqlx::query_as("SELECT generating_since FROM conversations")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(g.is_none());
}

/// 詳情要先讀對話列、再讀訊息：回覆若在兩次讀取之間寫入，訊息一定已含那則回覆，
/// 不會出現對話列已收斂、訊息卻還停在學生那一則的組合。用 `topics` 的鎖讓對話列查詢停住，
/// 在這段期間寫入 AI 回覆並把對話標成可收斂，再看詳情回傳的兩者是否一致。
#[sqlx::test]
async fn detail_never_returns_conversation_state_newer_than_its_messages(pool: PgPool) {
    // 連線數要夠讓詳情的各查詢同時取得連線，否則平行讀取也會因排隊而碰巧依序執行
    let wide = sqlx::postgres::PgPoolOptions::new()
        .max_connections(8)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let app = test_app(wide);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我覺得要看結果").await;
    let id: uuid::Uuid = conv.parse().unwrap();

    let mut writer = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE topics IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *writer)
        .await
        .unwrap();
    let reading = tokio::spawn({
        let app = app.clone();
        let student = a.student.clone();
        let path = format!("/api/conversations/{conv}");
        async move { json_body(send(&app, get(&path, Some(&student))).await).await }
    });
    wait_until_blocked_on_lock(&pool).await;
    sqlx::query("INSERT INTO messages (conversation_id, role, content) VALUES ($1, 'ai', $2)")
        .bind(id)
        .bind("那你會怎麼權衡不同人的結果？")
        .execute(&mut *writer)
        .await
        .unwrap();
    sqlx::query("UPDATE conversations SET converge_ready = true WHERE id = $1")
        .bind(id)
        .execute(&mut *writer)
        .await
        .unwrap();
    writer.commit().await.unwrap();

    let detail = reading.await.unwrap();
    assert_eq!(detail["converge_ready"], true);
    let roles: Vec<&str> = detail["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["student", "ai"]);
}

#[test]
fn a_replaced_reply_finishes_only_itself() {
    use socrates_chat_backend::chat::reply::{LiveReplies, event};
    use tokio::sync::mpsc::{self, error::TryRecvError};
    use uuid::Uuid;

    let replies = LiveReplies::default();
    let id = Uuid::new_v4();
    let (old_tx, mut old_rx) = mpsc::unbounded_channel();
    let (new_tx, mut new_rx) = mpsc::unbounded_channel();
    let old = replies.start(id, old_tx, None);
    let new = replies.start(id, new_tx, None);

    replies.finish(old, event("error", json!({"code": "ai_unavailable"})), true);
    assert!(old_rx.try_recv().is_ok());
    assert_eq!(old_rx.try_recv().unwrap_err(), TryRecvError::Disconnected);
    assert!(replies.is_live(id));
    assert_eq!(new_rx.try_recv().unwrap_err(), TryRecvError::Empty);

    new.delta("嗨");
    assert!(new_rx.try_recv().is_ok());
    let mut joined = replies.join(id).expect("the new reply is still joinable");
    assert!(joined.try_recv().is_ok());
    replies.finish(new, event("done", json!({})), false);
    assert!(!replies.is_live(id));
    assert!(new_rx.try_recv().is_ok());
    assert!(joined.try_recv().is_ok());
}

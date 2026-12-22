//! 離題檢查：送進教學 LLM 前攔下離題訊息。`FakeAi` 依序回應檢查與教學兩種呼叫。
use crate::common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{Json, Router, http::StatusCode, routing::post};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState, app,
    classrooms::ai_store::{self, ModelRef},
    config::Config,
    off_topic::Settings,
    teacher_keys::{crypto::KeyCipher, store as keys},
};
use sqlx::PgPool;
use uuid::Uuid;

const OFF: &str = "{\"off_topic_probability\":0.5}";
const ON: &str = "{\"off_topic_probability\":0.49}";
const REPLY: &str = "為什麼？<<<META>>>{\"question_type\":\"reason\",\"advance\":false}";
const WARNING: &str = "你的回答似乎偏離了目前的討論主題，請回到原本的問題並重新回答。";
const CHECK: &str = "離題判斷器";

fn guarded() -> Config {
    Config {
        off_topic: Some(Settings {
            threshold: 0.5,
            timeout: Duration::from_secs(10),
            gemini_decisions_model: None,
            openai_decisions_model: None,
        }),
        ..test_config()
    }
}

struct World {
    app: Router,
    ai: Arc<FakeAi>,
    a: Actors,
    conv: String,
    id: Uuid,
    pool: PgPool,
}

async fn world(pool: PgPool, config: Config, scripts: Vec<Script>) -> World {
    let ai = FakeAi::with(scripts);
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    World {
        app,
        ai,
        a,
        id: conv.parse().unwrap(),
        conv,
        pool,
    }
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct State {
    status: String,
    turn_count: i32,
    generating: bool,
}

fn state(status: &str, turn_count: i32) -> State {
    State {
        status: status.into(),
        turn_count,
        generating: false,
    }
}

impl World {
    async fn say(&self, text: &str) -> Vec<(String, Value)> {
        let (status, events) = student_says_events(&self.app, &self.a, &self.conv, text).await;
        assert_eq!(status, StatusCode::OK, "{events:?}");
        events.unwrap()
    }

    async fn state(&self) -> State {
        sqlx::query_as(
            "SELECT status, turn_count, generating_since IS NOT NULL AS generating
             FROM conversations WHERE id = $1",
        )
        .bind(self.id)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn set_turns(&self, turns: i32) {
        sqlx::query("UPDATE conversations SET turn_count = $2 WHERE id = $1")
            .bind(self.id)
            .bind(turns)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    async fn contents(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT content FROM messages WHERE conversation_id = $1 ORDER BY seq")
            .bind(self.id)
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    async fn checks(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT d.status FROM off_topic_detections d JOIN messages m ON m.id = d.message_id
             WHERE d.conversation_id = $1 ORDER BY m.seq",
        )
        .bind(self.id)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }

    /// 依序列出每次 AI 呼叫是不是離題檢查。
    fn calls(&self) -> Vec<bool> {
        let requests = self.ai.requests.lock().unwrap();
        requests.iter().map(|r| r.system.contains(CHECK)).collect()
    }
}

fn text(events: &[(String, Value)]) -> String {
    events
        .iter()
        .filter(|(name, _)| name == "delta")
        .filter_map(|(_, d)| d["text"].as_str())
        .collect()
}

fn auto_ended(events: &[(String, Value)]) -> bool {
    events[0].1["auto_ended"] == true
}

#[sqlx::test]
async fn an_off_topic_message_gets_the_fixed_reply_without_a_teaching_call(pool: PgPool) {
    let w = world(pool, guarded(), vec![Reply(vec![OFF])]).await;
    let events = w.say("晚餐吃什麼").await;
    assert_eq!(text(&events), WARNING);
    let (name, done) = events.last().unwrap();
    assert_eq!(name, "done");
    assert_eq!(done["ended"], false);
    assert_eq!(done["stage"], 1);
    assert_eq!(w.calls(), [true]);
    assert_eq!(w.checks().await, ["off_topic"]);
    // 不算回合，也不佔住回覆
    assert_eq!(w.state().await, state("active", 0));
    assert_eq!(w.contents().await, ["晚餐吃什麼", WARNING]);
}

#[sqlx::test]
async fn an_on_topic_message_is_answered(pool: PgPool) {
    let w = world(pool, guarded(), vec![Reply(vec![ON]), Reply(vec![REPLY])]).await;
    assert_eq!(text(&w.say("我會拉桿").await), "為什麼？");
    assert_eq!(w.calls(), [true, false]);
    assert_eq!(w.checks().await, ["on_topic"]);
    assert_eq!(w.state().await, state("active", 1));
}

#[sqlx::test]
async fn a_failed_or_malformed_check_lets_the_message_through(pool: PgPool) {
    let w = world(
        pool,
        guarded(),
        vec![
            Fail,
            Reply(vec![REPLY]),
            Reply(vec!["{\"off_topic_probability\":7}"]),
            Reply(vec![REPLY]),
        ],
    )
    .await;
    for said in ["一", "二"] {
        assert_eq!(text(&w.say(said).await), "為什麼？");
    }
    assert_eq!(w.checks().await, ["unavailable", "unavailable"]);
    assert_eq!(w.state().await, state("active", 2));
}

fn quick_timeout() -> Config {
    let mut config = guarded();
    // flaky-ok: 檢查是 Hang（永不回應），逾時必定觸發；機器慢只會更晚放行，結果不變
    config.off_topic.as_mut().unwrap().timeout = Duration::from_millis(200);
    config
}

#[sqlx::test]
async fn a_check_that_never_answers_lets_the_message_through(pool: PgPool) {
    let w = world(pool, quick_timeout(), vec![Hang, Reply(vec![REPLY])]).await;
    assert_eq!(text(&w.say("我會拉桿").await), "為什麼？");
    assert_eq!(w.checks().await, ["unavailable"]);
}

#[sqlx::test]
async fn nothing_is_checked_or_stored_when_the_feature_is_off(pool: PgPool) {
    let w = world(pool, test_config(), vec![Reply(vec![REPLY])]).await;
    assert_eq!(text(&w.say("晚餐吃什麼").await), "為什麼？");
    w.set_turns(4).await;
    assert!(auto_ended(&w.say("最後").await));
    assert!(!w.calls().contains(&true));
    assert!(w.checks().await.is_empty());
    assert_eq!(w.state().await, state("ended", 5));
}

#[sqlx::test]
async fn an_off_topic_message_at_the_turn_limit_does_not_end_the_conversation(pool: PgPool) {
    let w = world(
        pool,
        guarded(),
        vec![Reply(vec![OFF]), Reply(vec![OFF]), Reply(vec![ON])],
    )
    .await;
    w.set_turns(4).await;
    for _ in 0..2 {
        let events = w.say("晚餐吃什麼").await;
        assert!(!auto_ended(&events));
        assert_eq!(text(&events), WARNING);
        assert_eq!(w.state().await, state("active", 4));
    }
    // 保存前就判斷過，回覆時不再判斷一次
    assert_eq!(w.calls(), [true, true]);
    assert!(auto_ended(&w.say("我會拉桿").await));
    assert_eq!(w.state().await, state("ended", 5));
    assert_eq!(w.checks().await, ["off_topic", "off_topic", "on_topic"]);
}

#[sqlx::test]
async fn a_check_that_never_answers_at_the_turn_limit_still_ends_the_conversation(pool: PgPool) {
    let w = world(pool, quick_timeout(), vec![Hang]).await;
    w.set_turns(4).await;
    assert!(auto_ended(&w.say("我會拉桿").await));
    assert_eq!(w.state().await, state("ended", 5));
}

#[sqlx::test]
async fn leaving_during_the_check_at_the_turn_limit_leaves_nothing_stuck(pool: PgPool) {
    let w = world(pool, guarded(), vec![Hang, Reply(vec![ON])]).await;
    w.set_turns(4).await;
    let (app, cookie, conv) = (w.app.clone(), w.a.student.clone(), w.conv.clone());
    let request = tokio::spawn(async move {
        send(
            &app,
            json_req(
                "POST",
                &format!("/api/conversations/{conv}/messages"),
                Some(&cookie),
                Some(json!({"content": "我會拉桿"})),
            ),
        )
        .await
    });
    wait_until_ai_called(&w.ai, 1).await;
    request.abort();
    assert!(request.await.is_err());
    assert_eq!(w.state().await, state("active", 4));
    assert!(w.contents().await.is_empty());
    assert!(auto_ended(&w.say("我會拉桿").await));
}

/// 同時送出兩則時只有一則存得下；被拒的那則仍計入額度，不能用來免費觸發 AI 呼叫。
#[sqlx::test]
async fn a_refused_message_at_the_turn_limit_keeps_its_ai_charge(pool: PgPool) {
    let (open, gate) = tokio::sync::watch::channel(false);
    let w = world(
        pool,
        guarded(),
        vec![Gated(vec![ON], gate.clone()), Gated(vec![ON], gate)],
    )
    .await;
    w.set_turns(4).await;
    let release = async {
        wait_until_ai_called(&w.ai, 2).await;
        open.send(true).unwrap();
    };
    let (first, second, ()) = tokio::join!(
        student_says(&w.app, &w.a, &w.conv, "甲"),
        student_says(&w.app, &w.a, &w.conv, "乙"),
        release,
    );
    let mut statuses = [first.0, second.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    assert_eq!(ai_calls_used(&w).await, 1);
}

#[sqlx::test]
async fn no_check_is_made_at_the_turn_limit_while_a_reply_is_in_progress(pool: PgPool) {
    let w = world(pool, guarded(), vec![]).await;
    w.set_turns(4).await;
    sqlx::query("UPDATE conversations SET generating_since = now() WHERE id = $1")
        .bind(w.id)
        .execute(&w.pool)
        .await
        .unwrap();
    let (status, _) = student_says(&w.app, &w.a, &w.conv, "甲").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(w.ai.request_count(), 0);
}

async fn ai_calls_used(w: &World) -> u64 {
    let res = send(&w.app, get("/api/me/usage", Some(&w.a.student))).await;
    json_body(res).await["used"].as_u64().unwrap()
}

#[sqlx::test]
async fn blocked_answers_stay_out_of_the_teaching_history_but_reach_the_summary(pool: PgPool) {
    let w = world(
        pool,
        guarded(),
        vec![
            Reply(vec![OFF]),
            Reply(vec![ON]),
            Reply(vec![REPLY]),
            Reply(vec!["{\"stance\":\"會拉桿\",\"reasons\":\"救五人\"}"]),
        ],
    )
    .await;
    w.say("晚餐吃什麼").await;
    w.say("我會拉桿").await;
    {
        let requests = w.ai.requests.lock().unwrap();
        let teaching = &requests[2].messages;
        assert_eq!(teaching.len(), 1, "{teaching:?}");
        assert!(teaching[0].content.contains("我會拉桿"));
        // 下一次檢查的提問也不是固定提示
        assert!(!requests[1].messages[0].content.contains(WARNING));
    }
    let res = send(
        &w.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/end", w.conv),
            Some(&w.a.student),
            None,
        ),
    )
    .await;
    assert!(res.status().is_success());
    wait_until_ai_called(&w.ai, 4).await;
    let requests = w.ai.requests.lock().unwrap();
    let summary = &requests[3];
    let sent = format!(
        "{}{}",
        summary.system,
        summary
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<String>()
    );
    assert!(sent.contains("晚餐吃什麼"), "{sent}");
}

#[sqlx::test]
async fn editing_a_blocked_message_checks_the_new_text(pool: PgPool) {
    let w = world(
        pool,
        guarded(),
        vec![Reply(vec![OFF]), Reply(vec![ON]), Reply(vec![REPLY])],
    )
    .await;
    w.say("晚餐吃什麼").await;
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM messages WHERE conversation_id = $1 ORDER BY seq")
            .bind(w.id)
            .fetch_all(&w.pool)
            .await
            .unwrap();
    let res = send(
        &w.app,
        json_req(
            "POST",
            &format!("/api/conversations/{}/messages/{}/edit", w.conv, ids[0]),
            Some(&w.a.student),
            Some(json!({"content": "我會拉桿", "last_message_id": ids[1]})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(text(&parse_sse(&text_body(res).await)), "為什麼？");
    assert_eq!(w.checks().await, ["on_topic"]);
    assert_eq!(w.state().await, state("active", 1));
}

#[sqlx::test]
async fn retrying_a_failed_reply_does_not_check_the_same_message_again(pool: PgPool) {
    let w = world(
        pool,
        guarded(),
        vec![Reply(vec![ON]), Fail, Fail, Reply(vec![REPLY])],
    )
    .await;
    assert_eq!(w.say("我會拉桿").await.last().unwrap().0, "error");
    let res = send(
        &w.app,
        json_req(
            "GET",
            &format!("/api/conversations/{}/stream", w.conv),
            Some(&w.a.student),
            None,
        ),
    )
    .await;
    assert_eq!(text(&parse_sse(&text_body(res).await)), "為什麼？");
    assert_eq!(w.calls(), [true, false, false, false]);
}

const ENC: &str = "k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

/// 教室的主模型用 `provider`，啟用 `enabled` 這幾家的決策模型；
/// 回傳學生送出一則訊息後看到的文字與 Decisions API 被呼叫的次數。
async fn with_decisions_model(pool: PgPool, provider: &str, enabled: &[&str]) -> (String, usize) {
    let gemini = provider == "gemini";
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let fake = Router::new()
        .route(
            "/v1/decisions",
            post(move |Json(body): Json<Value>| async move {
                assert_eq!(body["model"], "decision-model");
                counter.fetch_add(1, Ordering::SeqCst);
                Json(if gemini {
                    json!({
                        "answers": {"off_topic": {"type": "noul", "noul": 0.9, "confidence": 0.9}},
                        "usage": {"total_input_tokens": 819, "total_output_tokens": 0},
                    })
                } else {
                    json!({"answers": [
                        {"type": "predicate", "name": "off_topic", "probability": 0.9}
                    ]})
                })
            }),
        )
        .fallback(|| async { StatusCode::BAD_REQUEST });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });

    register_fixture_pool(&pool);
    let cipher = Arc::new(KeyCipher::parse(ENC).unwrap());
    let mut config = guarded();
    config.teacher_key_cipher = Some(cipher.clone());
    config.classroom_ai_routing = true;
    let settings = config.off_topic.as_mut().unwrap();
    let model = |p| enabled.contains(&p).then(|| "decision-model".to_string());
    settings.gemini_decisions_model = model("gemini");
    settings.openai_decisions_model = model("openai");
    let app = app(AppState::new(
        pool.clone(),
        config,
        Arc::new(FakeIdentity),
        FakeAi::with(vec![]),
    )
    .with_route_endpoint(endpoint));
    let a = seed_actors(&app).await;
    let classroom: Uuid = a.classroom.parse().unwrap();
    let owner: Uuid = sqlx::query_scalar("SELECT created_by FROM classrooms WHERE id = $1")
        .bind(classroom)
        .fetch_one(&pool)
        .await
        .unwrap();
    let conv = start_conversation(&app, &a).await;
    for p in ["openai", "gemini"] {
        keys::add(
            &pool,
            &cipher,
            owner,
            p,
            &format!("synthetic-{p}-key-1111-2222-3333"),
        )
        .await
        .unwrap();
    }
    let model = ModelRef {
        provider: provider.into(),
        model: "classroom-model".into(),
    };
    ai_store::set(&pool, classroom, model, vec![])
        .await
        .unwrap();
    let (_, events) = student_says_events(&app, &a, &conv, "晚餐吃什麼").await;
    (text(&events.unwrap()), hits.load(Ordering::SeqCst))
}

#[sqlx::test]
async fn openai_classrooms_use_the_configured_decisions_model(pool: PgPool) {
    assert_eq!(
        with_decisions_model(pool, "openai", &["openai"]).await,
        (WARNING.to_string(), 1)
    );
}

#[sqlx::test]
async fn gemini_classrooms_use_the_decision_model_and_record_its_usage(pool: PgPool) {
    assert_eq!(
        with_decisions_model(pool.clone(), "gemini", &["gemini"]).await,
        (WARNING.to_string(), 1)
    );
    let usage: (String, i64, i64) = sqlx::query_as(
        "SELECT provider, requests, input_tokens FROM teacher_key_usage WHERE model = 'decision-model'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(usage, ("gemini".to_string(), 1, 819));
}

/// 教師選的供應商沒有啟用決策模型時，就算有別家的 key，學生內容也不送去別家。
#[sqlx::test]
async fn a_decision_model_of_another_provider_is_never_used(pool: PgPool) {
    assert_eq!(
        with_decisions_model(pool, "gemini", &["openai"]).await,
        (String::new(), 0)
    );
}

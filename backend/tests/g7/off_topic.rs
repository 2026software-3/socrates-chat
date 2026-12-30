//! 離題檢查：送進教學 LLM 前攔下離題訊息。`FakeAi` 依序回應檢查與教學兩種呼叫。
use crate::common;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState, app,
    classrooms::ai_store::{self, ModelRef},
    config::Config,
    off_topic::Settings,
    system_ai::key_store,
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
    assert!(done.get("stage").is_none(), "{done}");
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
            "POST",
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

/// 供應商收到的一次判斷請求：（呼叫方式, 模型, key）。
type Call = (&'static str, String, String);

/// 管理者選的一個判斷模型：（供應商、模型、呼叫方式）。
type Chosen<'a> = (&'a str, &'a str, &'a str);

/// 名稱是這些的模型會失敗，其他都判定離題。
const HANGS: &str = "hangs";
const LIMITED: &str = "limited";
const GARBLED: &str = "garbled";

#[derive(Default)]
enum Place<'a> {
    /// 個人練習（系統 key）
    #[default]
    Practice,
    /// 主模型是這家供應商的教室
    Classroom(&'a str),
    /// 教師還沒設定模型的舊教室
    Transitional,
}

#[derive(Default)]
struct Check<'a> {
    place: Place<'a>,
    /// 教師在主模型供應商沒有 key
    without_teacher_key: bool,
    /// 教師為教室設的備援供應商
    classroom_fallbacks: &'a [&'a str],
    /// 部署預設啟用決策模型的供應商
    defaults: &'a [&'a str],
    chosen: Option<Chosen<'a>>,
    /// 管理者選的備援，依嘗試順序
    fallbacks: &'a [Chosen<'a>],
}

/// 學生送出一則訊息，回傳看到的文字與供應商收到的判斷請求。
/// 每家供應商都有教師 key（`teacher-…`）與系統 key（`system-…`）可用。
async fn check_with(pool: &PgPool, case: Check<'_>) -> (String, Vec<Call>) {
    let calls: Arc<Mutex<Vec<Call>>> = Arc::default();
    let record = |method: &'static str| {
        let calls = calls.clone();
        move |headers: HeaderMap, Json(body): Json<Value>| async move {
            let gemini = headers.get("x-goog-api-key");
            let key = gemini
                .or(headers.get("authorization"))
                .unwrap()
                .to_str()
                .unwrap()
                .trim_start_matches("Bearer ")
                .to_owned();
            let model = body["model"].as_str().unwrap().to_owned();
            calls.lock().unwrap().push((method, model.clone(), key));
            match model.as_str() {
                HANGS => std::future::pending().await,
                LIMITED => return (StatusCode::TOO_MANY_REQUESTS, Json(json!({}))),
                GARBLED => return (StatusCode::OK, Json(json!({}))),
                _ => {}
            }
            let body = if method == "json" {
                json!({
                    "id": "x", "object": "chat.completion", "model": "m",
                    "choices": [{"index": 0, "finish_reason": "stop", "message": {
                        "role": "assistant", "content": "{\"off_topic_probability\":0.9}"
                    }}],
                    "usage": {"prompt_tokens": 9, "completion_tokens": 1, "total_tokens": 10},
                })
            } else if gemini.is_some() {
                json!({
                    "answers": {"off_topic": {"type": "noul", "noul": 0.9, "confidence": 0.9}},
                    "usage": {"total_input_tokens": 819, "total_output_tokens": 0},
                })
            } else {
                json!({"answers": [
                    {"type": "predicate", "name": "off_topic", "probability": 0.9}
                ]})
            };
            (StatusCode::OK, Json(body))
        }
    };
    let fake = Router::new()
        .route("/v1/decisions", post(record("decisions")))
        .route("/v1/chat/completions", post(record("json")))
        .fallback(|| async { StatusCode::BAD_REQUEST });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });

    register_fixture_pool(pool);
    let cipher = Arc::new(KeyCipher::parse(ENC).unwrap());
    let mut config = guarded();
    config.teacher_key_cipher = Some(cipher.clone());
    config.classroom_ai_routing = true;
    let settings = config.off_topic.as_mut().unwrap();
    // 卡住的模型要等到逾時才換下一個；其他模型立刻回應，3 秒留有餘裕
    settings.timeout = Duration::from_secs(3);
    let default = |p| {
        case.defaults
            .contains(&p)
            .then(|| "default-model".to_string())
    };
    settings.gemini_decisions_model = default("gemini");
    settings.openai_decisions_model = default("openai");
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
        .fetch_one(pool)
        .await
        .unwrap();
    let conv = match case.place {
        Place::Practice => {
            let topic = seed_topic("電車難題").await;
            let body = Some(json!({"topic_id": topic}));
            let req = json_req("POST", "/api/conversations", Some(&a.student), body);
            json_body(send(&app, req).await).await["id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        _ => start_conversation(&app, &a).await,
    };
    for p in ["openai", "gemini"] {
        if !(case.without_teacher_key && matches!(case.place, Place::Classroom(own) if own == p)) {
            let teacher = format!("teacher-{p}-key-1111-2222-3333");
            keys::add(pool, &cipher, owner, p, &teacher).await.unwrap();
        }
        let system = format!("system-{p}-key-1111-2222-3333");
        key_store::add(pool, &cipher, owner, p, &system)
            .await
            .unwrap();
    }
    match case.place {
        Place::Practice => {}
        Place::Classroom(provider) => {
            let model = ModelRef {
                provider: provider.into(),
                model: "classroom-model".into(),
            };
            let fallbacks = case.classroom_fallbacks.iter().map(|p| ModelRef {
                provider: p.to_string(),
                model: "classroom-fallback".into(),
            });
            ai_store::set(pool, classroom, model, fallbacks.collect())
                .await
                .unwrap();
        }
        Place::Transitional => {
            sqlx::query("UPDATE classrooms SET ai_transitional = true")
                .execute(pool)
                .await
                .unwrap();
        }
    }
    if let Some((provider, model, method)) = case.chosen {
        sqlx::query("INSERT INTO off_topic_model (provider, model, method) VALUES ($1, $2, $3)")
            .bind(provider)
            .bind(model)
            .bind(method)
            .execute(pool)
            .await
            .unwrap();
    }
    for (position, (provider, model, method)) in (1_i16..).zip(case.fallbacks) {
        sqlx::query(
            "INSERT INTO off_topic_fallbacks (position, provider, model, method)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(position)
        .bind(provider)
        .bind(model)
        .bind(method)
        .execute(pool)
        .await
        .unwrap();
    }
    let (_, events) = student_says_events(&app, &a, &conv, "晚餐吃什麼").await;
    let calls = calls.lock().unwrap().clone();
    (text(&events.unwrap()), calls)
}

fn call(method: &'static str, model: &str, key: &str) -> Call {
    (method, model.into(), format!("{key}-key-1111-2222-3333"))
}

#[sqlx::test]
async fn classrooms_use_the_default_decision_model_of_their_own_provider(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("gemini"),
            defaults: &["gemini"],
            chosen: None,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(
        calls,
        [call("decisions", "default-model", "teacher-gemini")]
    );
    let usage: (String, i64, i64) = sqlx::query_as(
        "SELECT provider, requests, input_tokens FROM teacher_key_usage WHERE model = 'default-model'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(usage, ("gemini".to_string(), 1, 819));
}

#[sqlx::test]
async fn openai_classrooms_can_have_a_default_decision_model_too(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("openai"),
            defaults: &["openai"],
            chosen: None,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(
        calls,
        [call("decisions", "default-model", "teacher-openai")]
    );
}

/// 管理者選的供應商與教室相同：用管理者選的模型，但付費與送出的都是教師自己的 key。
#[sqlx::test]
async fn the_chosen_model_applies_to_classrooms_of_the_same_provider(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("openai"),
            defaults: &["openai"],
            chosen: Some(("openai", "chosen-model", "json")),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(calls, [call("json", "chosen-model", "teacher-openai")]);
}

/// 教師選了別家供應商：不把學生內容送到管理者選的那一家，也不用系統 key。
#[sqlx::test]
async fn the_chosen_provider_never_sees_classrooms_of_another_provider(pool: PgPool) {
    let (_, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("openai"),
            defaults: &["gemini"],
            chosen: Some(("gemini", "chosen-model", "decisions")),
            ..Default::default()
        },
    )
    .await;
    // 退回教室原本的模型與教師 key；學生之後的教學回覆也只送同一家
    assert_eq!(
        calls.first(),
        Some(&call("json", "classroom-model", "teacher-openai"))
    );
    assert!(calls.iter().all(|c| c.2.starts_with("teacher-openai")));
}

#[sqlx::test]
async fn personal_practice_uses_the_chosen_model_with_the_system_key(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            defaults: &["gemini"],
            chosen: Some(("gemini", "chosen-model", "decisions")),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(calls, [call("decisions", "chosen-model", "system-gemini")]);
    let usage: (String, i64) = sqlx::query_as(
        "SELECT provider, input_tokens FROM system_ai_usage WHERE model = 'chosen-model'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(usage, ("gemini".to_string(), 819));
}

#[sqlx::test]
async fn a_chosen_general_model_answers_with_json(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            defaults: &[],
            chosen: Some(("openai", "chosen-model", "json")),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(calls, [call("json", "chosen-model", "system-openai")]);
}

async fn detection(pool: &PgPool) -> (String, Option<String>) {
    sqlx::query_as("SELECT status, model FROM off_topic_detections")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// 逾時、限流、回應格式錯誤都依序換下一個；備援可以是別家供應商、別種呼叫方式，用那一家的系統 key。
#[sqlx::test]
async fn fallbacks_are_tried_in_order_until_one_answers(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            chosen: Some(("gemini", HANGS, "decisions")),
            fallbacks: &[
                ("openai", LIMITED, "json"),
                ("gemini", GARBLED, "decisions"),
                ("openai", "last-model", "decisions"),
            ],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(
        calls,
        [
            call("decisions", HANGS, "system-gemini"),
            call("json", LIMITED, "system-openai"),
            call("decisions", GARBLED, "system-gemini"),
            call("decisions", "last-model", "system-openai"),
        ]
    );
    assert_eq!(
        detection(&pool).await,
        ("off_topic".into(), Some("last-model".into()))
    );
    // 判斷模型被限流不影響同一把 key 用在教學對話
    let cooling: i64 =
        sqlx::query_scalar("SELECT count(*) FROM system_api_keys WHERE status <> 'ok'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(cooling, 0);
}

#[sqlx::test]
async fn the_message_goes_through_only_after_every_model_failed(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            chosen: Some(("gemini", GARBLED, "decisions")),
            fallbacks: &[("openai", LIMITED, "decisions")],
            ..Default::default()
        },
    )
    .await;
    assert_ne!(shown, WARNING);
    assert_eq!(
        calls,
        [
            call("decisions", GARBLED, "system-gemini"),
            call("decisions", LIMITED, "system-openai"),
        ]
    );
    assert_eq!(detection(&pool).await, ("unavailable".into(), None));
}

/// 先試教室主模型供應商（不論管理者的順序），再試教師設為備援的供應商，都用教師自己的 key。
#[sqlx::test]
async fn classrooms_fall_back_to_the_providers_their_teacher_chose(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("gemini"),
            classroom_fallbacks: &["openai"],
            chosen: Some(("openai", "second", "json")),
            fallbacks: &[("gemini", GARBLED, "decisions")],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(
        calls,
        [
            call("decisions", GARBLED, "teacher-gemini"),
            call("json", "second", "teacher-openai"),
        ]
    );
}

/// 管理者的清單沒有列到教師的備援供應商時，用教師為它設的模型；主模型供應商沒有 key 就直接試它。
#[sqlx::test]
async fn an_unlisted_fallback_provider_uses_the_teachers_own_model(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("gemini"),
            classroom_fallbacks: &["openai"],
            without_teacher_key: true,
            defaults: &["gemini"],
            ..Default::default()
        },
    )
    .await;
    assert_eq!(shown, WARNING);
    assert_eq!(
        calls,
        [call("json", "classroom-fallback", "teacher-openai")]
    );
}

/// 教師還沒設定模型的舊教室：教學對話仍用系統 key，但離題檢查不用，直接放行。
#[sqlx::test]
async fn transitional_classrooms_are_never_checked_with_the_system_key(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Transitional,
            defaults: &["gemini", "openai"],
            chosen: Some(("gemini", "chosen-model", "decisions")),
            fallbacks: &[("openai", "second", "json")],
            ..Default::default()
        },
    )
    .await;
    assert_ne!(shown, WARNING);
    assert!(calls.is_empty(), "{calls:?}");
    assert_eq!(detection(&pool).await, ("unavailable".into(), None));
}

/// 教師在選定的供應商都沒有可用的 key：放行，不用系統 key，也不送到教師沒為教室選的供應商。
#[sqlx::test]
async fn classrooms_without_a_teacher_key_are_let_through(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("gemini"),
            without_teacher_key: true,
            defaults: &["gemini"],
            chosen: Some(("gemini", "chosen-model", "decisions")),
            fallbacks: &[("openai", "second", "decisions")],
            ..Default::default()
        },
    )
    .await;
    assert_ne!(shown, WARNING);
    assert!(calls.is_empty(), "{calls:?}");
    assert_eq!(detection(&pool).await, ("unavailable".into(), None));
}

/// 教師沒選的供應商不當備援：寧可放行，也不把學生內容送過去或改用系統 key。
#[sqlx::test]
async fn fallbacks_the_teacher_did_not_choose_never_see_the_classroom(pool: PgPool) {
    let (shown, calls) = check_with(
        &pool,
        Check {
            place: Place::Classroom("gemini"),
            chosen: Some(("gemini", GARBLED, "decisions")),
            fallbacks: &[("openai", "other-provider", "decisions")],
            ..Default::default()
        },
    )
    .await;
    assert_ne!(shown, WARNING);
    assert_eq!(
        calls.first(),
        Some(&call("decisions", GARBLED, "teacher-gemini"))
    );
    assert!(calls.iter().all(|c| c.2.starts_with("teacher-gemini")));
    assert_eq!(detection(&pool).await, ("unavailable".into(), None));
}

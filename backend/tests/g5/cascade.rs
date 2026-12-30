use crate::common;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState, app,
    config::Config,
    voice::cascade::{
        HeardTracker, VoiceSession, allow_client_event, allow_server_event, heard_chars,
        record_heard, voice_session_prompt,
    },
};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

const SECRET: &str = "synthetic-llm-secret";
const CHAT: &str = "/internal/cascade/v1/chat/completions";
const REPLY: [&str; 2] = [
    "你為什麼",
    "這樣認為？<<<META>>>{\"question_type\":\"clarify\"}",
];

fn enabled() -> Config {
    Config {
        cascade_realtime_url: Some("ws://127.0.0.1:1/v1/realtime".into()),
        cascade_llm_token: Some(SECRET.into()),
        ..test_config()
    }
}

struct Rig {
    app: Router,
    state: AppState,
    ai: Arc<FakeAi>,
}

fn rig(pool: PgPool, scripts: Vec<Script>, config: Config) -> Rig {
    register_fixture_pool(&pool);
    let ai = FakeAi::with(scripts);
    let state = AppState::new(pool, config, Arc::new(FakeIdentity), ai.clone());
    Rig {
        app: app(state.clone()),
        state,
        ai,
    }
}

async fn owner(pool: &PgPool, conversation: &str) -> Uuid {
    let id: Uuid = conversation.parse().unwrap();
    sqlx::query_scalar("SELECT user_id FROM conversations WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn llm_req(token: Option<&str>, body: Value) -> Request<Body> {
    let mut b = Request::builder()
        .method("POST")
        .uri(CHAT)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    b.body(Body::from(body.to_string())).unwrap()
}

fn turn(system: &str, text: &str) -> Value {
    json!({
        "model": "rust",
        "stream": true,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": text},
        ],
    })
}

async fn text_of(res: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn deltas(body: &str) -> String {
    body.lines()
        .filter_map(|l| l.strip_prefix("data: "))
        .filter(|d| *d != "[DONE]")
        .filter_map(|d| serde_json::from_str::<Value>(d).ok())
        .filter_map(|v| {
            v["choices"][0]["delta"]["content"]
                .as_str()
                .map(String::from)
        })
        .collect()
}

#[sqlx::test]
async fn the_llm_endpoint_needs_the_shared_secret(pool: PgPool) {
    let r = rig(pool, vec![], enabled());
    let a = seed_actors(&r.app).await;
    let body = turn("x", "y");

    let none = send(&r.app, llm_req(None, body.clone())).await;
    assert_eq!(none.status(), StatusCode::UNAUTHORIZED);
    let wrong = send(&r.app, llm_req(Some("nope"), body.clone())).await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let mut with_cookie = llm_req(None, body);
    with_cookie
        .headers_mut()
        .insert(header::COOKIE, a.student.parse().unwrap());
    let res = send(&r.app, with_cookie).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn the_llm_endpoint_is_absent_until_configured(pool: PgPool) {
    let r = rig(pool, vec![], test_config());
    let res = send(&r.app, llm_req(Some(SECRET), turn("x", "y"))).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn the_startup_probe_gets_a_token_without_touching_ai(pool: PgPool) {
    let r = rig(pool, vec![], enabled());
    let models = Request::builder()
        .uri("/internal/cascade/v1/models")
        .header(header::AUTHORIZATION, format!("Bearer {SECRET}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&r.app, models).await.status(), StatusCode::OK);

    let res = send(
        &r.app,
        llm_req(
            Some(SECRET),
            json!({"model": "rust", "stream": true, "max_tokens": 1,
                   "messages": [{"role": "user", "content": "hi"}]}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!deltas(&text_of(res).await).is_empty());
    assert_eq!(r.ai.request_count(), 0);
}

#[sqlx::test]
async fn an_unknown_voice_session_is_refused(pool: PgPool) {
    let r = rig(pool, vec![], enabled());
    let res = send(
        &r.app,
        llm_req(Some(SECRET), turn(&voice_session_prompt("forged"), "你好")),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(r.ai.request_count(), 0);
}

#[sqlx::test]
async fn a_spoken_turn_runs_the_normal_reply_pipeline(pool: PgPool) {
    let r = rig(pool.clone(), vec![Reply(REPLY.to_vec())], enabled());
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let id: Uuid = conv.parse().unwrap();
    let session = r
        .state
        .voice_sessions
        .open(owner(&pool, &conv).await, id)
        .unwrap();

    // cascade 打斷後會在 system 後面加註解，代號要仍然認得
    let system = format!(
        "{} A reply was interrupted.",
        voice_session_prompt(session.token())
    );
    let res = send(
        &r.app,
        llm_req(
            Some(SECRET),
            turn(&system, "我的信箱是 student@example.test"),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = text_of(res).await;
    assert_eq!(deltas(&body), "你為什麼這樣認為？");
    assert!(body.trim_end().ends_with("data: [DONE]"));

    let request = r.ai.requests.lock().unwrap().last().cloned().unwrap();
    assert!(!request.system.contains("voice-session"));
    assert!(
        !request
            .messages
            .iter()
            .any(|m| m.content.contains("student@example.test"))
    );

    let detail = send(
        &r.app,
        get(&format!("/api/conversations/{conv}"), Some(&a.student)),
    )
    .await;
    let detail = json_body(detail).await;
    let messages = detail["messages"].as_array().unwrap();
    let student = messages.iter().rfind(|m| m["role"] == "student").unwrap();
    assert_eq!(student["source"], "speech-cascade");
    assert_eq!(messages.last().unwrap()["role"], "ai");

    let usage = json_body(send(&r.app, get("/api/me/usage", Some(&a.student))).await).await;
    assert_eq!(usage["used"], 1);
}

async fn saved_speech(pool: PgPool, first: Value, second: Value) -> (Vec<String>, i64) {
    let r = rig(
        pool.clone(),
        vec![Reply(REPLY.to_vec()), Reply(REPLY.to_vec())],
        enabled(),
    );
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let id: Uuid = conv.parse().unwrap();
    let session = r
        .state
        .voice_sessions
        .open(owner(&pool, &conv).await, id)
        .unwrap();
    let system = voice_session_prompt(session.token());
    for mut body in [first, second] {
        body["messages"][0]["content"] = json!(system);
        let res = send(&r.app, llm_req(Some(SECRET), body)).await;
        assert_eq!(res.status(), StatusCode::OK);
        text_of(res).await;
    }
    let detail = send(
        &r.app,
        get(&format!("/api/conversations/{conv}"), Some(&a.student)),
    )
    .await;
    let detail = json_body(detail).await;
    let saved = detail["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["source"] == "speech-cascade")
        .map(|m| m["content"].as_str().unwrap().to_string())
        .collect();
    (saved, detail["turn_count"].as_i64().unwrap())
}

fn history(messages: &[(&str, &str)]) -> Value {
    let mut all = vec![json!({"role": "system", "content": ""})];
    all.extend(
        messages
            .iter()
            .map(|(role, content)| json!({"role": role, "content": content})),
    );
    json!({"model": "rust", "stream": true, "messages": all})
}

#[sqlx::test]
async fn a_turn_cascade_joined_after_an_unheard_reply_is_its_own_message_in_the_same_round(
    pool: PgPool,
) {
    let (saved, rounds) = saved_speech(
        pool,
        history(&[("user", "合成的第一句")]),
        // 回覆一個字都沒被聽到：cascade 把回覆移除，前後兩句以空格併成一則
        history(&[("user", "合成的第一句 合成的第二句")]),
    )
    .await;
    assert_eq!(saved, ["合成的第一句", "合成的第二句"]);
    assert_eq!(rounds, 1);
}

#[sqlx::test]
async fn a_student_repeating_themselves_is_not_trimmed(pool: PgPool) {
    let (saved, rounds) = saved_speech(
        pool,
        history(&[("user", "合成的第一句")]),
        history(&[
            ("user", "合成的第一句"),
            ("assistant", "你為什麼這樣認為？"),
            ("user", "合成的第一句 我再說一次"),
        ]),
    )
    .await;
    assert_eq!(saved, ["合成的第一句", "合成的第一句 我再說一次"]);
    assert_eq!(rounds, 2);
}

/// 語音的兩條寫入路徑也存下送出當時的狀態；接著說的那則與上一則同一回合（S-02.5、F-43.1）。
#[sqlx::test]
async fn spoken_messages_keep_the_state_they_were_sent_in(pool: PgPool) {
    let v = voice(
        pool.clone(),
        vec![Reply(REPLY.to_vec()), Reply(REPLY.to_vec())],
    )
    .await;
    let res = v.say(&[("user", "合成的第一句")]).await;
    assert_eq!(res.status(), StatusCode::OK);
    text_of(res).await;
    sqlx::query("UPDATE conversations SET stage = 2 WHERE id = $1")
        .bind(v.id)
        .execute(&pool)
        .await
        .unwrap();
    // 回覆一個字都沒被聽到，cascade 把前後兩句併成一則送來
    let res = v.say(&[("user", "合成的第一句 合成的第二句")]).await;
    assert_eq!(res.status(), StatusCode::OK);
    text_of(res).await;

    let states: Vec<(String, Option<i16>, Option<i32>)> = sqlx::query_as(
        "SELECT content, rewind_stage, rewind_turn_count FROM messages
         WHERE conversation_id = $1 AND role = 'student' ORDER BY seq",
    )
    .bind(v.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        states,
        [
            ("合成的第一句".to_string(), Some(1), Some(1)),
            ("合成的第二句".to_string(), Some(2), Some(1)),
        ]
    );
}

/// 離題提示沒被聽到又接著說：上一句已經判斷完並退回回合，接著說的是新的一輪，不是同一回合的下一則。
#[sqlx::test]
async fn speaking_over_an_off_topic_notice_starts_a_new_turn(pool: PgPool) {
    let config = Config {
        off_topic: Some(socrates_chat_backend::off_topic::Settings {
            threshold: 0.5,
            timeout: std::time::Duration::from_secs(10),
            gemini_decisions_model: None,
            openai_decisions_model: None,
        }),
        ..enabled()
    };
    let v = voice_with(
        pool.clone(),
        vec![
            Reply(vec!["{\"off_topic_probability\":0.9}"]),
            Reply(vec!["{\"off_topic_probability\":0.1}"]),
            Reply(REPLY.to_vec()),
        ],
        config,
    )
    .await;
    let spoken = deltas(&text_of(v.say(&[("user", "合成的第一句")]).await).await);
    assert!(spoken.contains("偏離了目前的討論主題"), "{spoken}");
    let turns = || async {
        sqlx::query_scalar::<_, i32>("SELECT turn_count FROM conversations WHERE id = $1")
            .bind(v.id)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(turns().await, 0);
    let res = v.say(&[("user", "合成的第一句 合成的第二句")]).await;
    assert_eq!(res.status(), StatusCode::OK);
    text_of(res).await;
    assert_eq!(turns().await, 1);
    let requests = v.r.ai.requests.lock().unwrap();
    let teaching = &requests[2].messages;
    assert_eq!(teaching.len(), 1, "{teaching:?}");
    assert!(teaching[0].content.contains("合成的第二句"));
}

struct Voice {
    r: Rig,
    a: Actors,
    conv: String,
    id: Uuid,
    session: VoiceSession,
    system: String,
    pool: PgPool,
}

async fn voice(pool: PgPool, scripts: Vec<Script>) -> Voice {
    voice_with(pool, scripts, enabled()).await
}

async fn voice_with(pool: PgPool, scripts: Vec<Script>, config: Config) -> Voice {
    let r = rig(pool.clone(), scripts, config);
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let id: Uuid = conv.parse().unwrap();
    let session = r
        .state
        .voice_sessions
        .open(owner(&pool, &conv).await, id)
        .unwrap();
    let system = voice_session_prompt(session.token());
    Voice {
        r,
        a,
        conv,
        id,
        session,
        system,
        pool,
    }
}

impl Voice {
    async fn say(&self, messages: &[(&str, &str)]) -> axum::response::Response {
        let mut body = history(messages);
        body["messages"][0]["content"] = json!(self.system);
        send(&self.r.app, llm_req(Some(SECRET), body)).await
    }

    async fn detail(&self) -> Vec<(String, String)> {
        let path = format!("/api/conversations/{}", self.conv);
        let res = send(&self.r.app, get(&path, Some(&self.a.student))).await;
        json_body(res).await["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["role"].as_str().unwrap().to_string(),
                    m["content"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    async fn speech(&self) -> Vec<String> {
        let path = format!("/api/conversations/{}", self.conv);
        let res = send(&self.r.app, get(&path, Some(&self.a.student))).await;
        json_body(res).await["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["source"] == "speech-cascade")
            .map(|m| m["content"].as_str().unwrap().to_string())
            .collect()
    }
}

impl Voice {
    async fn turn_count(&self) -> i64 {
        let path = format!("/api/conversations/{}", self.conv);
        let res = send(&self.r.app, get(&path, Some(&self.a.student))).await;
        json_body(res).await["turn_count"].as_i64().unwrap()
    }

    async fn roles(&self) -> Vec<String> {
        self.detail()
            .await
            .into_iter()
            .map(|(role, _)| role)
            .collect()
    }
}

#[sqlx::test]
async fn a_failed_reply_tells_the_browser_and_the_next_turn_answers_both_sentences(pool: PgPool) {
    let mut v = voice(pool, vec![Fail, Fail, Reply(REPLY.to_vec())]).await;
    let mut notices = v.session.take_notices().unwrap();

    let res = v.say(&[("user", "合成的第一句")]).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!deltas(&text_of(res).await).is_empty());
    assert!(
        notices
            .recv()
            .await
            .unwrap()
            .contains("socrates.turn.failed")
    );

    // 上一句還沒有回覆：接著說的話不再被 409 擋下，存成獨立的一則學生訊息，AI 一次回答兩句
    let res = v
        .say(&[
            ("user", "合成的第一句"),
            ("assistant", "x"),
            ("user", "第二句"),
        ])
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!deltas(&text_of(res).await).is_empty());
    assert_eq!(v.speech().await, ["合成的第一句", "第二句"]);
    assert_eq!(v.roles().await, ["student", "student", "ai"]);
    // 第一句已經算過一回合，併進去的這句不多算
    assert_eq!(v.turn_count().await, 1);
    assert_eq!(v.r.ai.request_count(), 3);
    assert!(
        notices.try_recv().is_err(),
        "a joined turn is not a failed turn"
    );
}

#[sqlx::test]
async fn a_new_voice_session_after_an_unanswered_turn_joins_it_instead_of_refusing(pool: PgPool) {
    let mut v = voice(pool, vec![Fail, Fail, Reply(REPLY.to_vec())]).await;
    let mut notices = v.session.take_notices().unwrap();
    // 串流要讀完，後端才會跑完這一輪並送出失敗通知
    text_of(v.say(&[("user", "合成的第一句")]).await).await;
    assert!(
        notices
            .recv()
            .await
            .unwrap()
            .contains("socrates.turn.failed")
    );

    // 瀏覽器逾時後關掉連線再重連：新的語音會話沒有任何記憶（cascade 歷史只有這一句，後端也沒有記下上一句）
    drop(notices);
    let Voice {
        r,
        a,
        conv,
        id,
        session,
        pool,
        ..
    } = v;
    drop(session);
    let session = r
        .state
        .voice_sessions
        .open(owner(&pool, &conv).await, id)
        .unwrap();
    let system = voice_session_prompt(session.token());
    let v = Voice {
        r,
        a,
        conv,
        id,
        session,
        system,
        pool,
    };
    let res = v.say(&[("user", "重連後的第二句")]).await;

    assert_eq!(res.status(), StatusCode::OK);
    assert!(!deltas(&text_of(res).await).is_empty());
    assert_eq!(v.speech().await, ["合成的第一句", "重連後的第二句"]);
    assert_eq!(v.roles().await, ["student", "student", "ai"]);
    assert_eq!(v.turn_count().await, 1);
}

#[sqlx::test]
async fn a_reply_failing_midway_is_not_a_finished_turn(pool: PgPool) {
    let mut v = voice(pool, vec![FailAfter(vec!["你為什麼這樣想呢？"])]).await;
    let mut notices = v.session.take_notices().unwrap();

    let res = v.say(&[("user", "合成的第一句")]).await;
    assert_eq!(deltas(&text_of(res).await), "你為什麼這樣想呢？");
    assert!(
        notices
            .recv()
            .await
            .unwrap()
            .contains("socrates.turn.failed")
    );
    assert_eq!(v.detail().await.last().unwrap().0, "student");
}

#[sqlx::test]
async fn a_finished_turn_sends_no_notice(pool: PgPool) {
    let mut v = voice(pool, vec![Reply(REPLY.to_vec())]).await;
    let mut notices = v.session.take_notices().unwrap();
    text_of(v.say(&[("user", "合成的第一句")]).await).await;
    assert!(notices.try_recv().is_err());
}

#[sqlx::test]
async fn a_refused_turn_stays_part_of_the_next_join(pool: PgPool) {
    let v = voice(
        pool.clone(),
        vec![Reply(REPLY.to_vec()), Reply(REPLY.to_vec())],
    )
    .await;
    text_of(v.say(&[("user", "第一句")]).await).await;

    let set_status = |status: &'static str| {
        sqlx::query("UPDATE conversations SET status = $1 WHERE id = $2")
            .bind(status)
            .bind(v.id)
            .execute(&pool)
    };
    set_status("ended").await.unwrap();
    let res = v
        .say(&[("user", "第一句"), ("assistant", "x"), ("user", "第二句")])
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    set_status("active").await.unwrap();

    // 第二句沒有存到；cascade 把它併進下一句時不能當成已存過
    let res = v
        .say(&[
            ("user", "第一句"),
            ("assistant", "x"),
            ("user", "第二句 第三句"),
        ])
        .await;
    text_of(res).await;
    assert_eq!(v.speech().await, ["第一句", "第二句 第三句"]);
}

#[sqlx::test]
async fn a_late_join_waits_for_the_turn_before_it(pool: PgPool) {
    let pace = std::time::Duration::from_millis(100);
    let v = voice(
        pool,
        vec![
            Paced(vec!["回", "覆", "一"], pace),
            Reply(REPLY.to_vec()),
            Reply(REPLY.to_vec()),
        ],
    )
    .await;
    let first = v.say(&[("user", "第一句")]).await;
    let second = [("user", "第一句"), ("assistant", "x"), ("user", "第二句")];
    let joined = [
        ("user", "第一句"),
        ("assistant", "x"),
        ("user", "第二句 第三句"),
    ];
    let (a, b) = tokio::join!(v.say(&second), async {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        v.say(&joined).await
    });
    text_of(first).await;
    text_of(a).await;
    text_of(b).await;
    assert_eq!(v.speech().await, ["第一句", "第二句", "第三句"]);
}

#[sqlx::test]
async fn a_reply_the_cascade_abandons_before_any_text_does_not_block_the_next_turn(pool: PgPool) {
    let slow = Config {
        ai_first_token_timeout: std::time::Duration::from_secs(30),
        ..enabled()
    };
    let v = voice_with(pool, vec![Hang, Reply(REPLY.to_vec())], slow).await;
    let first = v.say(&[("user", "第一句")]).await;
    for _ in 0..500 {
        if !v.r.ai.requests.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(v.r.ai.requests.lock().unwrap().len(), 1);
    drop(first);

    let next = async {
        let res = v.say(&[("user", "第一句 第二句")]).await;
        assert_eq!(res.status(), StatusCode::OK);
        text_of(res).await
    };
    let body = tokio::time::timeout(std::time::Duration::from_secs(3), next)
        .await
        .expect("the next turn waited for the abandoned reply");
    assert_eq!(deltas(&body), "你為什麼這樣認為？");
    assert_eq!(v.speech().await, ["第一句", "第二句"]);
}

#[sqlx::test]
async fn a_partly_heard_reply_keeps_the_turns_apart(pool: PgPool) {
    let v = voice(
        pool,
        vec![Reply(vec!["聽到一部分的回覆"]), Reply(REPLY.to_vec())],
    )
    .await;
    text_of(v.say(&[("user", "第一句")]).await).await;
    record_heard(&v.r.state, v.id, 4).await;

    // cascade 只算整句所以仍會併句，但學生其實聽到一部分，接著說的是回應
    text_of(v.say(&[("user", "第一句 第二句")]).await).await;
    assert_eq!(v.speech().await, ["第一句", "第二句"]);
    assert!(v.detail().await.iter().any(|m| m.1 == "聽到一部"));
}

/// 畫面與 API 只顯示聽到的部分；AI 的上下文保留完整回覆，才不會忘記自己問過什麼、反覆重問
/// （2026-12-10 需求方決定，取代原本「AI 只看聽到的部分」）。
#[sqlx::test]
async fn the_api_shows_what_was_heard_while_the_ai_keeps_the_whole_reply(pool: PgPool) {
    let v = voice(
        pool.clone(),
        vec![
            Reply(vec!["你聽到這句。沒聽到這句。"]),
            Reply(REPLY.to_vec()),
        ],
    )
    .await;
    text_of(v.say(&[("user", "第一句")]).await).await;

    record_heard(&v.r.state, v.id, 5).await;

    let ai = |d: Vec<(String, String)>| d.into_iter().rfind(|m| m.0 == "ai").unwrap().1;
    assert_eq!(ai(v.detail().await), "你聽到這句");
    text_of(
        v.say(&[
            ("user", "第一句"),
            ("assistant", "你聽到這句"),
            ("user", "第二句"),
        ])
        .await,
    )
    .await;
    let request = v.r.ai.requests.lock().unwrap().last().cloned().unwrap();
    assert!(
        request
            .messages
            .iter()
            .any(|m| m.content == "你聽到這句。沒聽到這句。")
    );

    let full: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE content LIKE '%沒聽到%'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(full, 1);
}

#[sqlx::test]
async fn a_reply_nobody_heard_leaves_the_screen_but_not_the_ai_history(pool: PgPool) {
    let v = voice(
        pool,
        vec![Reply(vec!["完全沒聽到的回覆"]), Reply(REPLY.to_vec())],
    )
    .await;
    text_of(v.say(&[("user", "第一句")]).await).await;

    record_heard(&v.r.state, v.id, 0).await;

    // cascade 也把回覆移除並併句；這不是未回覆的訊息，要能繼續，接著說的存成獨立的一則
    let res = v.say(&[("user", "第一句 第二句")]).await;
    assert_eq!(res.status(), StatusCode::OK);
    text_of(res).await;
    assert_eq!(v.speech().await, ["第一句", "第二句"]);
    let request = v.r.ai.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(request.messages.last().unwrap().content, "第二句");
    assert!(request.messages.iter().any(|m| m.content == "第一句"));
    let turns: i32 = sqlx::query_scalar("SELECT turn_count FROM conversations WHERE id = $1")
        .bind(v.id)
        .fetch_one(&v.pool)
        .await
        .unwrap();
    assert_eq!(turns, 1);
    let contents: Vec<&str> = request
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(
        contents[contents.len() - 3..],
        ["第一句", "完全沒聽到的回覆", "第二句"]
    );
    assert!(!v.detail().await.iter().any(|m| m.1.contains("沒聽到")));
}

#[sqlx::test]
async fn the_summary_sees_only_what_was_heard(pool: PgPool) {
    let v = voice(
        pool,
        vec![
            Reply(vec!["你聽到這句。沒聽到這句。"]),
            Reply(vec!["合成的總結"]),
        ],
    )
    .await;
    text_of(v.say(&[("user", "第一句")]).await).await;
    record_heard(&v.r.state, v.id, 5).await;

    let path = format!("/api/conversations/{}/end", v.conv);
    let res = send(&v.r.app, json_req("POST", &path, Some(&v.a.student), None)).await;
    assert!(res.status().is_success());
    for _ in 0..500 {
        if v.r.ai.request_count() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let request = v.r.ai.requests.lock().unwrap().last().cloned().unwrap();
    let all: String = request
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert!(all.contains("你聽到這句"));
    assert!(!all.contains("沒聽到"));
}

#[sqlx::test]
async fn a_cut_during_generation_applies_when_the_reply_is_saved(pool: PgPool) {
    let pace = std::time::Duration::from_millis(100);
    let v = voice(
        pool,
        vec![Paced(vec!["你聽到這句。", "沒聽到這句。"], pace)],
    )
    .await;
    let res = v.say(&[("user", "第一句")]).await;

    record_heard(&v.r.state, v.id, 5).await;

    text_of(res).await;
    let ai = v.detail().await.into_iter().rfind(|m| m.0 == "ai").unwrap();
    assert_eq!(ai.1, "你聽到這句");
}

#[sqlx::test]
async fn a_voice_reply_keeps_its_claim_until_what_was_heard_is_saved(pool: PgPool) {
    sqlx::query(
        "CREATE FUNCTION slow_heard() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN PERFORM pg_sleep(0.6); RETURN NEW; END $$",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER slow_heard BEFORE UPDATE OF heard_chars ON messages
         FOR EACH ROW EXECUTE FUNCTION slow_heard()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let pace = std::time::Duration::from_millis(100);
    let v = voice(
        pool.clone(),
        vec![Paced(vec!["你聽到這句。", "沒聽到這句。"], pace)],
    )
    .await;
    let before: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(seq), 0) FROM messages WHERE conversation_id = $1")
            .bind(v.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let res = v.say(&[("user", "第一句")]).await;
    record_heard(&v.r.state, v.id, 5).await;

    let watch = async {
        let (mut held, mut released_early) = (false, false);
        loop {
            let row: Option<(bool, Option<i32>)> = sqlx::query_as(
                "SELECT c.generating_since IS NULL, m.heard_chars
                 FROM conversations c
                 JOIN messages m ON m.conversation_id = c.id AND m.role = 'ai' AND m.seq > $2
                 WHERE c.id = $1 ORDER BY m.seq DESC LIMIT 1",
            )
            .bind(v.id)
            .bind(before)
            .fetch_optional(&pool)
            .await
            .unwrap();
            match row {
                Some((unclaimed, None)) if unclaimed => released_early = true,
                Some((_, None)) => held = true,
                Some((_, Some(_))) => return (held, released_early),
                None => {}
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let (_, watched) = tokio::join!(
        text_of(res),
        tokio::time::timeout(std::time::Duration::from_secs(15), watch)
    );
    let (held, released_early) = watched.expect("the heard position was never saved");

    assert!(
        !released_early,
        "the claim was released before what was heard was saved"
    );
    assert!(
        held,
        "the window between saving the reply and saving what was heard was never observed"
    );
}

#[sqlx::test]
async fn an_unheard_reply_can_be_generated_again(pool: PgPool) {
    let v = voice(
        pool,
        vec![
            Reply(vec!["完全沒聽到的回覆"]),
            Reply(vec!["重新產生的回覆"]),
        ],
    )
    .await;
    text_of(v.say(&[("user", "第一句")]).await).await;
    record_heard(&v.r.state, v.id, 0).await;

    let path = format!("/api/conversations/{}/stream", v.conv);
    let res = send(&v.r.app, json_req("POST", &path, Some(&v.a.student), None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    text_of(res).await;
    let ai = v.detail().await.into_iter().rfind(|m| m.0 == "ai").unwrap();
    assert_eq!(ai.1, "重新產生的回覆");
    // 結尾沒人聽到的回覆被重新產生取代，不算 AI 說過的話
    let request = v.r.ai.requests.lock().unwrap().last().cloned().unwrap();
    assert_eq!(request.messages.last().unwrap().content, "第一句");
    assert!(
        !request
            .messages
            .iter()
            .any(|m| m.content.contains("沒聽到"))
    );
}

#[test]
fn cascade_events_say_how_much_was_heard() {
    let heard = json!({"type": "sglang.response.heard", "text_end": 12});
    assert_eq!(heard_chars(&heard), Some(12));
    let cancelled = json!({"type": "response.done", "response": {"status": "cancelled"}});
    assert_eq!(heard_chars(&cancelled), Some(0));
    let finished = json!({"type": "response.done", "response": {"status": "completed"}});
    assert_eq!(heard_chars(&finished), None);
    assert_eq!(
        heard_chars(&json!({"type": "response.output_audio.delta"})),
        None
    );
}

fn progress(text_end: u64, audio_ms: f64) -> Value {
    json!({"type": "sglang.response.progress", "text_end": text_end, "audio_ms": audio_ms})
}

fn truncate(audio_end_ms: f64) -> Value {
    json!({"type": "conversation.item.truncate", "audio_end_ms": audio_end_ms})
}

fn heard(text_end: u64) -> Value {
    json!({"type": "sglang.response.heard", "text_end": text_end})
}

#[test]
fn a_cut_inside_a_sentence_counts_the_part_that_played() {
    let mut t = HeardTracker::default();
    t.from_cascade(&progress(30, 8000.0));
    t.from_client(&truncate(6000.0));
    assert_eq!(t.from_cascade(&heard(0)), Some(22));
}

#[test]
fn a_cut_in_a_later_sentence_starts_from_the_sentence_before() {
    let mut t = HeardTracker::default();
    t.from_cascade(&progress(10, 3000.0));
    t.from_cascade(&progress(30, 7000.0));
    t.from_client(&truncate(5000.0));
    assert_eq!(t.from_cascade(&heard(10)), Some(20));
}

#[test]
fn a_cut_past_the_known_audio_estimates_from_the_speaking_rate() {
    let mut t = HeardTracker::default();
    t.from_client(&truncate(2000.0));
    assert_eq!(t.from_cascade(&heard(0)), Some(7));

    let mut t = HeardTracker::default();
    t.from_cascade(&progress(10, 3000.0));
    t.from_client(&truncate(4000.0));
    assert_eq!(t.from_cascade(&heard(10)), Some(13));
}

#[test]
fn a_blip_of_audio_does_not_count_as_heard() {
    let mut t = HeardTracker::default();
    t.from_client(&truncate(500.0));
    assert_eq!(t.from_cascade(&heard(0)), Some(0));
}

#[test]
fn a_new_reply_starts_a_new_timeline() {
    let mut t = HeardTracker::default();
    t.from_cascade(&progress(30, 8000.0));
    t.from_cascade(&json!({"type": "response.created"}));
    t.from_client(&truncate(2000.0));
    assert_eq!(t.from_cascade(&heard(0)), Some(7));
}

#[test]
fn the_tracker_never_goes_below_what_cascade_reports() {
    let mut t = HeardTracker::default();
    t.from_cascade(&progress(30, 8000.0));
    t.from_client(&truncate(1000.0));
    assert_eq!(t.from_cascade(&heard(12)), Some(12));
}

#[sqlx::test]
async fn a_user_has_one_voice_session_and_closing_frees_it(pool: PgPool) {
    let r = rig(pool, vec![], enabled());
    let user = Uuid::new_v4();
    let first = r.state.voice_sessions.open(user, Uuid::new_v4()).unwrap();
    assert!(r.state.voice_sessions.open(user, Uuid::new_v4()).is_none());
    let token = first.token().to_string();
    drop(first);
    assert!(r.state.voice_sessions.lookup(&token).is_none());
    assert!(r.state.voice_sessions.open(user, Uuid::new_v4()).is_some());
}

#[sqlx::test]
async fn the_voice_socket_checks_login_and_ownership(pool: PgPool) {
    let r = rig(pool, vec![], enabled());
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let other = add_student(&r.app, &a, "other-student", "other@example.test").await;
    let path = format!("/api/conversations/{conv}/voice");

    assert_eq!(
        send(&r.app, get(&path, None)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(&r.app, get(&path, Some(&other))).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&r.app, get(&path, Some(&a.teacher))).await.status(),
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test]
async fn the_voice_socket_refuses_other_sites(pool: PgPool) {
    let r = rig(pool, vec![], enabled());
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let req = Request::builder()
        .uri(format!("/api/conversations/{conv}/voice"))
        .header(header::COOKIE, a.student.as_str())
        .header(header::ORIGIN, "https://evil.example")
        .body(Body::empty())
        .unwrap();
    let res = send(&r.app, req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(res).await["error"]["code"], "csrf");
}

#[sqlx::test]
async fn the_voice_socket_is_unavailable_until_configured(pool: PgPool) {
    let r = rig(pool, vec![], test_config());
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let res = send(
        &r.app,
        get(
            &format!("/api/conversations/{conv}/voice"),
            Some(&a.student),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
}

async fn voice_realtime_flag(pool: PgPool, config: Config) -> Value {
    let r = rig(pool, vec![], config);
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let res = send(
        &r.app,
        get(&format!("/api/conversations/{conv}"), Some(&a.student)),
    )
    .await;
    json_body(res).await["voice_realtime"].clone()
}

#[sqlx::test]
async fn the_conversation_says_when_server_voice_is_on(pool: PgPool) {
    assert_eq!(voice_realtime_flag(pool, enabled()).await, true);
}

#[sqlx::test]
async fn the_conversation_says_when_server_voice_is_off(pool: PgPool) {
    assert_eq!(voice_realtime_flag(pool, test_config()).await, false);
}

fn only_the_url() -> Config {
    Config {
        cascade_llm_token: None,
        ..enabled()
    }
}

fn only_the_token() -> Config {
    Config {
        cascade_realtime_url: None,
        ..enabled()
    }
}

#[sqlx::test]
async fn the_conversation_hides_server_voice_without_the_token(pool: PgPool) {
    assert_eq!(voice_realtime_flag(pool, only_the_url()).await, false);
}

#[sqlx::test]
async fn the_conversation_hides_server_voice_without_the_url(pool: PgPool) {
    assert_eq!(voice_realtime_flag(pool, only_the_token()).await, false);
}

async fn voice_socket_error(pool: PgPool, config: Config) -> (StatusCode, Value) {
    let r = rig(pool, vec![], config);
    let a = seed_actors(&r.app).await;
    let conv = start_conversation(&r.app, &a).await;
    let res = send(
        &r.app,
        get(
            &format!("/api/conversations/{conv}/voice"),
            Some(&a.student),
        ),
    )
    .await;
    (res.status(), json_body(res).await)
}

#[sqlx::test]
async fn the_voice_socket_is_unavailable_without_the_token(pool: PgPool) {
    let (status, body) = voice_socket_error(pool, only_the_url()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "voice_unavailable");
}

#[sqlx::test]
async fn the_voice_socket_is_unavailable_without_the_url(pool: PgPool) {
    let (status, body) = voice_socket_error(pool, only_the_token()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "voice_unavailable");
}

#[test]
fn the_browser_cannot_change_the_session_or_reach_other_controls() {
    assert!(allow_client_event("input_audio_buffer.append"));
    assert!(allow_client_event("response.cancel"));
    assert!(allow_client_event("conversation.item.truncate"));
    // session.update 能改掉 instructions，也就是別人的會話代號
    assert!(!allow_client_event("session.update"));
    assert!(!allow_client_event("input_audio_buffer.commit"));
    assert!(!allow_client_event("anything.else"));
}

#[test]
fn the_session_token_never_reaches_the_browser() {
    assert!(!allow_server_event("session.created"));
    assert!(!allow_server_event("session.updated"));
    assert!(allow_server_event("session.closed"));
    assert!(allow_server_event("response.output_audio.delta"));
}

fn routed() -> Config {
    Config {
        classroom_ai_routing: true,
        ..enabled()
    }
}

#[sqlx::test]
async fn a_classroom_without_a_usable_teacher_key_pauses_voice_and_never_uses_the_system_key(
    pool: PgPool,
) {
    let mut v = voice_with(pool, vec![Reply(REPLY.to_vec())], routed()).await;
    let mut notices = v.session.take_notices().unwrap();
    let res = v.say(&[("user", "合成的第一句")]).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!deltas(&text_of(res).await).is_empty());
    let notice: Value = serde_json::from_str(&notices.recv().await.unwrap()).unwrap();
    assert_eq!(notice["type"], "socrates.turn.failed");
    assert_eq!(notice["code"], "classroom_ai_unavailable");
    assert_eq!(v.r.ai.request_count(), 0, "不得使用系統 key");
}

#[sqlx::test]
async fn a_transitional_classroom_keeps_voice_on_the_system_key(pool: PgPool) {
    let v = voice_with(pool.clone(), vec![Reply(REPLY.to_vec())], routed()).await;
    sqlx::query("UPDATE classrooms SET ai_transitional = true")
        .execute(&pool)
        .await
        .unwrap();
    let res = v.say(&[("user", "合成的第一句")]).await;
    assert_eq!(deltas(&text_of(res).await), "你為什麼這樣認為？");
    assert_eq!(v.r.ai.request_count(), 1);
}

#[sqlx::test]
async fn voice_in_a_configured_classroom_uses_the_creators_key_and_model(pool: PgPool) {
    use axum::{extract::State, http::HeaderMap, response::Response};
    use socrates_chat_backend::{
        classrooms::ai_store::{self, ModelRef},
        teacher_keys::crypto::KeyCipher,
        teacher_keys::store as keys,
    };
    use std::sync::Mutex;

    const ENC: &str = "k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
    const KEY: &str = "sk-synthetic-VOIC-1111-2222-3333-vvvv";
    type Seen = Arc<Mutex<Vec<(String, String)>>>;
    async fn handle(
        State(seen): State<Seen>,
        headers: HeaderMap,
        body: axum::body::Bytes,
    ) -> Response {
        let key = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim_start_matches("Bearer ")
            .to_owned();
        let model = serde_json::from_slice::<Value>(&body).unwrap_or_default()["model"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        seen.lock().unwrap().push((key, model));
        let chunk = |d: Value| format!("data: {d}\n\n");
        let mut b = String::new();
        for t in ["你為什麼", "這樣認為？"] {
            b += &chunk(
                json!({"id":"c","object":"chat.completion.chunk","model":"m",
                "choices":[{"index":0,"delta":{"role":"assistant","content":t}}]}),
            );
        }
        b += &chunk(
            json!({"id":"c","object":"chat.completion.chunk","model":"m",
            "choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
        );
        b += "data: [DONE]\n\n";
        Response::builder()
            .header("content-type", "text/event-stream")
            .body(Body::from(b))
            .unwrap()
    }
    let seen: Seen = Arc::default();
    let provider = Router::new().fallback(handle).with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });

    register_fixture_pool(&pool);
    let mut config = routed();
    config.teacher_key_cipher = Some(Arc::new(KeyCipher::parse(ENC).unwrap()));
    let ai = FakeAi::with(vec![Reply(REPLY.to_vec())]);
    let state = AppState::new(pool.clone(), config, Arc::new(FakeIdentity), ai.clone())
        .with_route_endpoint(format!("http://{addr}/v1/"));
    let app = app(state.clone());
    let a = seed_actors(&app).await;
    let classroom: Uuid = a.classroom.parse().unwrap();
    let teacher: Uuid = sqlx::query_scalar("SELECT created_by FROM classrooms WHERE id = $1")
        .bind(classroom)
        .fetch_one(&pool)
        .await
        .unwrap();
    keys::add(
        &pool,
        &KeyCipher::parse(ENC).unwrap(),
        teacher,
        "openai",
        KEY,
    )
    .await
    .unwrap();
    ai_store::set(
        &pool,
        classroom,
        ModelRef {
            provider: "openai".into(),
            model: "voice-classroom-model".into(),
        },
        vec![],
    )
    .await
    .unwrap();
    let conv = start_conversation(&app, &a).await;
    let session = state
        .voice_sessions
        .open(owner(&pool, &conv).await, conv.parse().unwrap())
        .unwrap();
    let mut body = history(&[("user", "合成的第一句")]);
    body["messages"][0]["content"] = json!(voice_session_prompt(session.token()));
    let res = send(&app, llm_req(Some(SECRET), body)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(deltas(&text_of(res).await), "你為什麼這樣認為？");
    assert_eq!(
        seen.lock().unwrap().clone(),
        vec![(KEY.to_string(), "voice-classroom-model".to_string())]
    );
    assert_eq!(ai.request_count(), 0, "不得使用系統 key");
}

#[sqlx::test]
async fn the_shared_secret_still_guards_the_endpoint_when_routing_is_on(pool: PgPool) {
    let r = rig(pool, vec![], routed());
    let res = send(&r.app, llm_req(Some("wrong"), turn("x", "y"))).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let res = send(&r.app, llm_req(None, turn("x", "y"))).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

//! F-40.5 (#599): 教室對話呼叫依教室設定，用教室建立者的同供應商 key；不退回系統 key；所有資料皆為合成。
mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, Response, StatusCode, header},
};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState, app,
    classroom_ai_store::{self, ModelRef},
    system_key_store,
    teacher_key_crypto::KeyCipher,
    teacher_key_store::{self as keys, KeyStatus},
    teacher_key_usage::{self as usage, Range},
};
use sqlx::PgPool;
use uuid::Uuid;

const ENC: &str = "k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
const KEY_1: &str = "sk-synthetic-AAAA-1111-2222-3333-aaaa";
const KEY_2: &str = "sk-synthetic-BBBB-1111-2222-3333-bbbb";
const OTHER_TEACHER_KEY: &str = "sk-synthetic-ZZZZ-1111-2222-3333-zzzz";
const MODEL: &str = "classroom-model";

#[derive(Clone)]
enum Behavior {
    Ok,
    Status(u16, &'static str),
    /// 429，並以 `Retry-After` 要求等待這麼多秒
    LimitedFor(&'static str),
}

#[derive(Clone, Debug)]
struct Seen {
    key: String,
    model: String,
}

#[derive(Clone, Default)]
struct Fake {
    behaviors: Arc<Mutex<HashMap<String, Behavior>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Fake {
    fn set(&self, key: &str, b: Behavior) {
        self.behaviors.lock().unwrap().insert(key.into(), b);
    }
    fn keys_seen(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.key.clone())
            .collect()
    }
}

fn sse(data: Value) -> String {
    format!("data: {data}\n\n")
}

async fn handle(State(f): State<Fake>, headers: HeaderMap, body: Bytes) -> Response<Body> {
    let key = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_default();
    f.seen.lock().unwrap().push(Seen {
        key: key.clone(),
        model: parsed["model"].as_str().unwrap_or("").to_owned(),
    });
    match f
        .behaviors
        .lock()
        .unwrap()
        .get(&key)
        .cloned()
        .unwrap_or(Behavior::Ok)
    {
        Behavior::Status(status, body) => Response::builder()
            .status(StatusCode::from_u16(status).unwrap())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap(),
        Behavior::LimitedFor(secs) => Response::builder()
            .status(StatusCode::TOO_MANY_REQUESTS)
            .header(header::CONTENT_TYPE, "application/json")
            .header("retry-after", secs)
            .body(Body::from(r#"{"error":{"message":"slow down"}}"#))
            .unwrap(),
        Behavior::Ok => {
            let mut b = String::new();
            for t in ["好的，", "請說說你的理由？"] {
                b += &sse(
                    json!({"id":"c","object":"chat.completion.chunk","model":MODEL,
                    "choices":[{"index":0,"delta":{"role":"assistant","content":t}}]}),
                );
            }
            b += &sse(
                json!({"id":"c","object":"chat.completion.chunk","model":MODEL,
                "choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
            );
            b += &sse(
                json!({"id":"c","object":"chat.completion.chunk","model":MODEL,"choices":[],
                "usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18}}),
            );
            b += "data: [DONE]\n\n";
            Response::builder()
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from(b))
                .unwrap()
        }
    }
}

async fn spawn_fake() -> (String, Fake) {
    let fake = Fake::default();
    let app = Router::new().fallback(handle).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/v1/"), fake)
}

struct World {
    app: Router,
    a: Actors,
    pool: PgPool,
    fake: Fake,
    system: Arc<FakeAi>,
    owner: Uuid,
    classroom: Uuid,
    conv: String,
}

async fn world(pool: PgPool) -> World {
    let (endpoint, fake) = spawn_fake().await;
    register_fixture_pool(&pool);
    let mut config = test_config();
    config.teacher_key_cipher = Some(Arc::new(KeyCipher::parse(ENC).unwrap()));
    config.classroom_ai_routing = true;
    // 換 key、換備援都要多幾次往返；預設的 200 毫秒在平行測試下會逾時而觸發重試
    config.ai_first_token_timeout = Duration::from_secs(5);
    config.ai_total_timeout = Duration::from_secs(10);
    // 系統 key 路徑：若被呼叫就會回覆「SYSTEM」，測試用它確認有沒有退回系統 key
    let system = FakeAi::with((0..10).map(|_| Script::Reply(vec!["SYSTEM"])).collect());
    let app = app(
        AppState::new(pool.clone(), config, Arc::new(FakeIdentity), system.clone())
            .with_route_endpoint(endpoint),
    );
    let a = seed_actors(&app).await;
    let classroom: Uuid = a.classroom.parse().unwrap();
    let owner: Uuid = sqlx::query_scalar("SELECT created_by FROM classrooms WHERE id=$1")
        .bind(classroom)
        .fetch_one(&pool)
        .await
        .unwrap();
    let conv = start_conversation(&app, &a).await;
    World {
        app,
        a,
        pool,
        fake,
        system,
        owner,
        classroom,
        conv,
    }
}

impl World {
    async fn add_key(&self, owner: Uuid, provider: &str, key: &str) -> Uuid {
        keys::add(
            &self.pool,
            &KeyCipher::parse(ENC).unwrap(),
            owner,
            provider,
            key,
        )
        .await
        .unwrap()
        .id
    }
    async fn configure(&self) {
        classroom_ai_store::set(
            &self.pool,
            self.classroom,
            ModelRef {
                provider: "openai".into(),
                model: MODEL.into(),
            },
            vec![],
        )
        .await
        .unwrap();
    }
    async fn say(&self) -> Vec<(String, Value)> {
        let (_, events) =
            student_says_events(&self.app, &self.a, &self.conv, "我覺得應該拉桿").await;
        events.expect("SSE stream")
    }
    async fn status_of(&self, id: Uuid) -> KeyStatus {
        keys::list_for_owner(&self.pool, self.owner)
            .await
            .unwrap()
            .into_iter()
            .find(|k| k.id == id)
            .unwrap()
            .status
    }
}

fn error_code(events: &[(String, Value)]) -> Option<String> {
    events
        .iter()
        .find(|(n, _)| n == "error")
        .and_then(|(_, d)| d["code"].as_str().map(str::to_owned))
}

fn reply_text(events: &[(String, Value)]) -> String {
    events
        .iter()
        .filter(|(n, _)| n == "delta")
        .filter_map(|(_, d)| d["text"].as_str().or(d["content"].as_str()))
        .collect()
}

async fn wait_usage(w: &World, key: Uuid, requests: i64) -> usage::Totals {
    for _ in 0..200 {
        let t = usage::totals_for_key(&w.pool, key, Range::All)
            .await
            .unwrap();
        if t.requests >= requests {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("usage was not recorded");
}

#[sqlx::test]
async fn configured_classroom_replies_with_the_creators_key_and_model_not_the_system_key(
    pool: PgPool,
) {
    let w = world(pool).await;
    let key = w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert!(events.iter().any(|(n, _)| n == "done"));
    let seen = w.fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (seen[0].key.as_str(), seen[0].model.as_str()),
        (KEY_1, MODEL)
    );
    assert_eq!(w.system.request_count(), 0, "不得使用系統 key");
    // 用量：一次請求與供應商回報的 token，記在實際模型上
    let t = wait_usage(&w, key, 1).await;
    assert_eq!(
        (
            t.requests,
            t.input_tokens,
            t.output_tokens,
            t.unreported_requests
        ),
        (1, 11, 7, 0)
    );
    let model: String = sqlx::query_scalar("SELECT model FROM teacher_key_usage WHERE key_id=$1")
        .bind(key)
        .fetch_one(&w.pool)
        .await
        .unwrap();
    assert_eq!(model, MODEL);
}

#[sqlx::test]
async fn classroom_without_a_setting_or_key_is_unavailable_and_never_falls_back_to_the_system_key(
    pool: PgPool,
) {
    let w = world(pool).await;
    // 沒設定
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    // 有設定但沒有 key
    w.configure().await;
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.system.request_count(), 0);
    assert!(w.fake.keys_seen().is_empty());
}

#[sqlx::test]
async fn transitional_classroom_keeps_using_the_system_key(pool: PgPool) {
    let w = world(pool.clone()).await;
    sqlx::query("UPDATE classrooms SET ai_transitional = true")
        .execute(&pool)
        .await
        .unwrap();
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.system.request_count(), 1);
    assert!(w.fake.keys_seen().is_empty());
    // 清除過渡旗標後不再退回系統 key
    classroom_ai_store::clear_transitional(&pool, w.classroom)
        .await
        .unwrap();
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.system.request_count(), 1);
}

#[sqlx::test]
async fn keys_rotate_between_calls(pool: PgPool) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "openai", KEY_2).await;
    w.configure().await;
    for _ in 0..2 {
        assert_eq!(error_code(&w.say().await), None);
    }
    let seen = w.fake.keys_seen();
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0], seen[1], "輪流使用：{seen:?}");
}

#[sqlx::test]
async fn rejected_limited_or_exhausted_key_is_recorded_and_the_next_key_is_tried(pool: PgPool) {
    for (behavior, expected) in [
        (
            Behavior::Status(401, r#"{"error":{"message":"bad key"}}"#),
            KeyStatus::Invalid,
        ),
        (
            Behavior::Status(429, r#"{"error":{"message":"slow down"}}"#),
            KeyStatus::RateLimited,
        ),
        (
            Behavior::Status(429, r#"{"error":{"code":"insufficient_quota"}}"#),
            KeyStatus::QuotaExhausted,
        ),
        (Behavior::Status(402, "{}"), KeyStatus::QuotaExhausted),
    ] {
        let w = world(pool_clone(&pool).await).await;
        let bad = w.add_key(w.owner, "openai", KEY_1).await;
        let good = w.add_key(w.owner, "openai", KEY_2).await;
        w.configure().await;
        w.fake.set(KEY_1, behavior);
        let events = w.say().await;
        assert_eq!(error_code(&events), None, "{events:?}");
        assert!(reply_text(&events).contains("請說說你的理由"), "{events:?}");
        // 不論輪到哪把先，最後一定由好的那把回覆
        assert_eq!(w.fake.keys_seen().last().map(String::as_str), Some(KEY_2));
        assert_eq!(w.status_of(good).await, KeyStatus::Ok);
        if w.fake.keys_seen().contains(&KEY_1.to_string()) {
            assert_eq!(w.status_of(bad).await, expected);
        }
        assert_eq!(w.system.request_count(), 0);
    }
}

/// `#[sqlx::test]` 每個測試只給一個資料庫；迴圈裡要重新開始時清掉上一輪的資料。
/// 上一輪請求觸發的背景寫入（例如金鑰狀態）可能還在跑，先等它們結束，免得和 TRUNCATE 互相鎖死（40P01）。
async fn pool_clone(pool: &PgPool) -> PgPool {
    wait_until_no_other_db_activity(pool).await;
    sqlx::query("TRUNCATE users, classrooms, teachers RESTART IDENTITY CASCADE")
        .execute(pool)
        .await
        .unwrap();
    pool.clone()
}

/// 等這個資料庫上除了自己以外沒有進行中或交易中的連線（輪詢實際狀態，最多 10 秒）。
/// 這裡的 `world()` 直接建 app，沒有 `TASKS_AT_START` 基準，所以不能用 `wait_until_background_idle`。
async fn wait_until_no_other_db_activity(pool: &PgPool) {
    for _ in 0..1000 {
        let busy: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND pid <> pg_backend_pid()
               AND state IN ('active', 'idle in transaction')",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if busy == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("上一輪的背景寫入沒有在時限內結束");
}

#[sqlx::test]
async fn failing_key_enters_cooldown_then_gets_another_chance(pool: PgPool) {
    let w = world(pool.clone()).await;
    let bad = w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    w.fake.set(KEY_1, Behavior::Status(401, "{}"));
    // 只有一把且失效：整個教室不可用
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.status_of(bad).await, KeyStatus::Invalid);
    let before = w.fake.keys_seen().len();
    // 冷卻中不再打擾供應商
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.fake.keys_seen().len(), before);
    // 冷卻過後再給一次機會；這次成功，狀態恢復
    w.fake.set(KEY_1, Behavior::Ok);
    sqlx::query("UPDATE teacher_api_keys SET status_at = now() - interval '11 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.status_of(bad).await, KeyStatus::Ok);
}

#[sqlx::test]
async fn rate_limited_key_waits_as_long_as_the_providers_retry_after(pool: PgPool) {
    let w = world(pool.clone()).await;
    let key = w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    w.fake.set(KEY_1, Behavior::LimitedFor("300"));
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.status_of(key).await, KeyStatus::RateLimited);
    let saved: Option<i32> =
        sqlx::query_scalar("SELECT retry_after_secs FROM teacher_api_keys WHERE id = $1")
            .bind(key)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved, Some(300));
    w.fake.set(KEY_1, Behavior::Ok);
    let before = w.fake.keys_seen().len();
    // 已超過固定的 60 秒冷卻，但還沒到供應商要求的 300 秒：不打擾供應商
    sqlx::query("UPDATE teacher_api_keys SET status_at = now() - interval '2 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.fake.keys_seen().len(), before);
    // 等滿之後再試；成功後狀態與等待時間都清除
    sqlx::query("UPDATE teacher_api_keys SET status_at = now() - interval '6 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.status_of(key).await, KeyStatus::Ok);
    let saved: Option<i32> =
        sqlx::query_scalar("SELECT retry_after_secs FROM teacher_api_keys WHERE id = $1")
            .bind(key)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved, None);
}

#[sqlx::test]
async fn a_key_that_recovers_stays_usable_for_the_retry_of_the_same_call(pool: PgPool) {
    let w = world(pool.clone()).await;
    let key = w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    assert_eq!(error_code(&w.say().await), None);
    // 唯一的 key 曾受頻率限制，冷卻已過
    sqlx::query(
        "UPDATE teacher_api_keys SET status = 'rate_limited', status_at = now() - interval '2 minutes'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let before = w.fake.keys_seen().len();
    // 總結：第一次成功連上（key 恢復）但輸出不是總結格式，於是以同一個路由重試一次。
    // 重試必須仍能用這把剛恢復的 key，而不是當成失敗的 key 跳過、回報教室 AI 不可用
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
    assert!(res.status().is_success(), "{}", res.status());
    let summary = settled_summary(&w.app, &w.a.student, &w.conv).await;
    assert_eq!(summary["status"], "failed", "{summary}");
    assert_eq!(w.fake.keys_seen().len(), before + 2, "兩次嘗試都送到供應商");
    assert_eq!(w.status_of(key).await, KeyStatus::Ok);
}

#[sqlx::test]
async fn other_errors_do_not_switch_keys_or_change_key_status(pool: PgPool) {
    let w = world(pool).await;
    let k1 = w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    w.fake.set(
        KEY_1,
        Behavior::Status(500, r#"{"error":"PROVIDERBODY-SENTINEL"}"#),
    );
    let events = w.say().await;
    assert_eq!(error_code(&events).as_deref(), Some("ai_unavailable"));
    assert_eq!(w.status_of(k1).await, KeyStatus::Ok);
    assert!(!format!("{events:?}").contains("PROVIDERBODY-SENTINEL"));
    // 失敗的請求也記一次（供應商沒回報 token）
    let t = wait_usage(&w, k1, 1).await;
    assert!(t.requests >= 1 && t.unreported_requests >= 1);
}

#[sqlx::test]
async fn disabled_creator_or_removed_teacher_role_stops_ai_until_restored(pool: PgPool) {
    let w = world(pool.clone()).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    sqlx::query("UPDATE users SET disabled_at = now() WHERE id = $1")
        .bind(w.owner)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = $1")
        .bind(w.owner)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(error_code(&w.say().await), None);
    // 教師身分被移除
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=$1")
        .bind(w.owner)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM teachers WHERE email = $1")
        .bind(&email)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    sqlx::query("INSERT INTO teachers (email) VALUES ($1)")
        .bind(&email)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.system.request_count(), 0);
}

#[sqlx::test]
async fn another_teachers_key_is_never_used_for_this_classroom(pool: PgPool) {
    let w = world(pool.clone()).await;
    let other = seed_user(&pool, "other-teacher@example.com").await;
    w.add_key(other, "openai", OTHER_TEACHER_KEY).await;
    w.configure().await;
    // 建立者自己沒有 key：不能借用別人的
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert!(w.fake.keys_seen().is_empty());
    // 建立者的 key 只在同供應商才算
    w.add_key(w.owner, "anthropic", KEY_2).await;
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert!(w.fake.keys_seen().is_empty());
}

const FALLBACK_MODEL: &str = "fallback-model";

impl World {
    /// 主模型 openai，備援 deepseek（各有自己的 key）。
    async fn configure_with_fallback(&self) {
        classroom_ai_store::set(
            &self.pool,
            self.classroom,
            ModelRef {
                provider: "openai".into(),
                model: MODEL.into(),
            },
            vec![ModelRef {
                provider: "deepseek".into(),
                model: FALLBACK_MODEL.into(),
            }],
        )
        .await
        .unwrap();
    }
    fn models_seen(&self) -> Vec<String> {
        self.fake
            .seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.model.clone())
            .collect()
    }
    async fn position(&self) -> i16 {
        sqlx::query_scalar("SELECT ai_fallback_position FROM conversations WHERE id = $1")
            .bind(Uuid::parse_str(&self.conv).unwrap())
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[sqlx::test]
async fn rate_limited_primary_switches_to_the_fallback_and_the_conversation_stays_there(
    pool: PgPool,
) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    w.fake.set(
        KEY_1,
        Behavior::Status(429, r#"{"error":{"message":"slow"}}"#),
    );
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert!(reply_text(&events).contains("請說說你的理由"), "{events:?}");
    assert_eq!(w.models_seen(), vec![MODEL, FALLBACK_MODEL]);
    assert_eq!(w.position().await, 1);
    // 主模型恢復了，同一場對話仍持續用備援，不跳回主模型
    w.fake.set(KEY_1, Behavior::Ok);
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.models_seen(), vec![MODEL, FALLBACK_MODEL, FALLBACK_MODEL]);
    assert_eq!(w.system.request_count(), 0, "不得使用系統 key");
}

impl World {
    /// 把這場對話「換用備援」的時間往前挪，模擬黏著期已過。
    async fn age_fallback(&self, minutes: i32) {
        sqlx::query(
            "UPDATE conversations SET ai_fallback_at = now() - make_interval(mins => $2) WHERE id = $1",
        )
        .bind(Uuid::parse_str(&self.conv).unwrap())
        .bind(minutes)
        .execute(&self.pool)
        .await
        .unwrap();
    }
    /// 主模型的 key 冷卻已過。
    async fn cool_down_keys(&self) {
        sqlx::query(
            "UPDATE teacher_api_keys SET status_at = now() - interval '2 hours' WHERE status <> 'ok'",
        )
        .execute(&self.pool)
        .await
        .unwrap();
    }
}

#[sqlx::test]
async fn the_fallback_sticks_only_for_a_while_then_the_conversation_retries_the_primary(
    pool: PgPool,
) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    w.fake.set(
        KEY_1,
        Behavior::Status(429, r#"{"error":{"message":"slow"}}"#),
    );
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.position().await, 1);
    // 主模型恢復、key 冷卻也過了，但黏著期內仍留在備援（同場不來回換模型）
    w.fake.set(KEY_1, Behavior::Ok);
    w.cool_down_keys().await;
    w.age_fallback(5).await;
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(
        w.models_seen().last().map(String::as_str),
        Some(FALLBACK_MODEL)
    );
    assert_eq!(w.position().await, 1);
    // 黏著期過了：重新從主模型開始，成功後位置歸零
    w.age_fallback(11).await;
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.models_seen().last().map(String::as_str), Some(MODEL));
    assert_eq!(w.position().await, 0);
    // 之後的回合都從主模型開始
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.models_seen().last().map(String::as_str), Some(MODEL));
}

#[sqlx::test]
async fn a_fallback_position_with_no_timestamp_does_not_trap_the_conversation(pool: PgPool) {
    // 這個欄位加進來之前就已經卡在備援的對話：沒有時間戳，視為已過期
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    sqlx::query(
        "UPDATE conversations SET ai_fallback_position = 1, ai_fallback_at = NULL WHERE id = $1",
    )
    .bind(Uuid::parse_str(&w.conv).unwrap())
    .execute(&w.pool)
    .await
    .unwrap();
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.models_seen(), vec![MODEL]);
    assert_eq!(w.position().await, 0);
}

#[sqlx::test]
async fn changing_the_settings_restarts_conversations_on_the_primary_model(pool: PgPool) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    w.fake.set(
        KEY_1,
        Behavior::Status(429, r#"{"error":{"message":"slow"}}"#),
    );
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.position().await, 1);
    // 教師改了設定、拿掉備援：這場對話不能卡在已不存在的位置
    w.fake.set(KEY_1, Behavior::Ok);
    w.configure().await;
    assert_eq!(w.position().await, 0);
    // 主模型的 key 冷卻已過
    sqlx::query(
        "UPDATE teacher_api_keys SET status_at = now() - interval '2 minutes' WHERE status <> 'ok'",
    )
    .execute(&w.pool)
    .await
    .unwrap();
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.models_seen().last().map(String::as_str), Some(MODEL));
}

#[sqlx::test]
async fn a_stored_position_beyond_the_current_list_starts_from_the_primary(pool: PgPool) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    sqlx::query("UPDATE conversations SET ai_fallback_position = 3 WHERE id = $1")
        .bind(Uuid::parse_str(&w.conv).unwrap())
        .execute(&w.pool)
        .await
        .unwrap();
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.models_seen(), vec![MODEL]);
}

#[sqlx::test]
async fn invalid_or_exhausted_primary_keys_also_trigger_the_switch(pool: PgPool) {
    for (i, behavior) in [
        Behavior::Status(401, "{}"),
        Behavior::Status(402, "{}"),
        Behavior::Status(429, r#"{"error":{"code":"insufficient_quota"}}"#),
    ]
    .into_iter()
    .enumerate()
    {
        let w = world(if i == 0 {
            pool.clone()
        } else {
            pool_clone(&pool).await
        })
        .await;
        w.add_key(w.owner, "openai", KEY_1).await;
        w.add_key(w.owner, "deepseek", KEY_2).await;
        w.configure_with_fallback().await;
        w.fake.set(KEY_1, behavior);
        assert_eq!(error_code(&w.say().await), None);
        assert_eq!(
            w.models_seen().last().map(String::as_str),
            Some(FALLBACK_MODEL)
        );
        assert_eq!(w.position().await, 1);
    }
}

#[sqlx::test]
async fn ordinary_failures_do_not_switch_to_the_fallback(pool: PgPool) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    w.fake.set(KEY_1, Behavior::Status(500, "{}"));
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("ai_unavailable")
    );
    assert!(!w.models_seen().contains(&FALLBACK_MODEL.to_string()));
    assert_eq!(w.position().await, 0);
}

#[sqlx::test]
async fn primary_and_fallback_both_unusable_means_unavailable_never_the_system_key(pool: PgPool) {
    let w = world(pool).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    w.fake.set(KEY_1, Behavior::Status(429, "{}"));
    w.fake.set(KEY_2, Behavior::Status(401, "{}"));
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    assert_eq!(w.system.request_count(), 0);
}

#[sqlx::test]
async fn fallback_without_a_key_is_skipped_and_a_missing_primary_key_uses_the_fallback(
    pool: PgPool,
) {
    let w = world(pool).await;
    // 主模型沒有 key（例如尚未新增），備援有 key：直接用備援
    w.add_key(w.owner, "deepseek", KEY_2).await;
    w.configure_with_fallback().await;
    assert_eq!(error_code(&w.say().await), None);
    assert_eq!(w.models_seen(), vec![FALLBACK_MODEL]);
}

/// 等到這個功能的 AI 診斷事件出現；回傳（失敗分類、錯誤代碼、教室）。
async fn wait_diagnostic(pool: &PgPool, function: &str) -> (String, String, Option<Uuid>) {
    for _ in 0..200 {
        let row: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
            "SELECT failure_class, error_code, classroom_id FROM diagnostic_events
              WHERE kind = 'ai' AND function = $1 AND failure_class IS NOT NULL
              ORDER BY occurred_at DESC LIMIT 1",
        )
        .bind(function)
        .fetch_optional(pool)
        .await
        .unwrap();
        if let Some(row) = row {
            return row;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no diagnostic event for {function}");
}

#[sqlx::test]
async fn an_unconfigured_classroom_is_recorded_in_diagnostics_for_replies_and_summaries(
    pool: PgPool,
) {
    let w = world(pool.clone()).await;
    // 教師加了 key，但還沒設定教室的模型
    w.add_key(w.owner, "openai", KEY_1).await;
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    let expected = (
        "classroom_ai_unavailable".to_owned(),
        "classroom_ai_unavailable".to_owned(),
        Some(w.classroom),
    );
    assert_eq!(wait_diagnostic(&pool, "chat_reply").await, expected);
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
    assert!(res.status().is_success(), "{}", res.status());
    assert_eq!(
        settled_summary(&w.app, &w.a.student, &w.conv).await["status"],
        "failed"
    );
    assert_eq!(wait_diagnostic(&pool, "summary").await, expected);
    assert!(w.fake.keys_seen().is_empty(), "沒有路由就不會呼叫供應商");
}

#[sqlx::test]
async fn a_classroom_whose_keys_all_fail_is_recorded_with_the_classroom_code(pool: PgPool) {
    let w = world(pool.clone()).await;
    w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    w.fake.set(KEY_1, Behavior::Status(401, "{}"));
    assert_eq!(
        error_code(&w.say().await).as_deref(),
        Some("classroom_ai_unavailable")
    );
    let (class, code, classroom) = wait_diagnostic(&pool, "chat_reply").await;
    assert_eq!(class, "classroom_ai_unavailable");
    assert_eq!(code, "classroom_ai_unavailable");
    assert_eq!(classroom, Some(w.classroom));
}

// ---- 系統用途（管理者在介面設定的系統 key 與模型）----

const SYSTEM_KEY: &str = "sk-synthetic-SSSS-1111-2222-3333-ssss";
const SYSTEM_MODEL: &str = "system-model";

impl World {
    /// 過渡中的教室走系統用途的路由；管理者（教室建立者）設定系統 key 與模型。
    async fn system_setup(&self, with_setting: bool) -> Uuid {
        sqlx::query("UPDATE classrooms SET ai_transitional = true")
            .execute(&self.pool)
            .await
            .unwrap();
        let key = system_key_store::add(
            &self.pool,
            &KeyCipher::parse(ENC).unwrap(),
            self.owner,
            "openai",
            SYSTEM_KEY,
        )
        .await
        .unwrap()
        .id;
        if with_setting {
            system_key_store::set_setting(&self.pool, self.owner, "openai", SYSTEM_MODEL)
                .await
                .unwrap();
        }
        key
    }
    async fn system_status(&self, id: Uuid) -> String {
        sqlx::query_scalar("SELECT status FROM system_api_keys WHERE id = $1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[sqlx::test]
async fn system_purposes_use_the_admin_configured_key_and_model_and_record_system_usage(
    pool: PgPool,
) {
    let w = world(pool.clone()).await;
    let key = w.system_setup(true).await;
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.system.request_count(), 0, "不該用主機的 key");
    let seen = w.fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (seen[0].key.as_str(), seen[0].model.as_str()),
        (SYSTEM_KEY, SYSTEM_MODEL)
    );
    // 用量記在系統用量，不是教師 key 用量
    for _ in 0..200 {
        let n: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(requests), 0)::bigint FROM system_ai_usage WHERE key_id = $1",
        )
        .bind(key)
        .fetch_one(&pool)
        .await
        .unwrap();
        if n == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("system usage was not recorded");
}

#[sqlx::test]
async fn system_purposes_keep_using_the_host_key_until_a_model_is_set(pool: PgPool) {
    let w = world(pool.clone()).await;
    w.system_setup(false).await;
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.system.request_count(), 1);
    assert!(w.fake.keys_seen().is_empty());
}

#[sqlx::test]
async fn a_failing_system_key_is_recorded_and_the_host_key_takes_over(pool: PgPool) {
    let w = world(pool.clone()).await;
    let key = w.system_setup(true).await;
    w.fake.set(SYSTEM_KEY, Behavior::Status(401, "{}"));
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.system_status(key).await, "invalid");
    assert_eq!(
        w.system.request_count(),
        1,
        "管理者設定的 key 都不能用時退回主機的 key"
    );
    // 冷卻中不再打擾供應商，直接用主機的 key
    let before = w.fake.keys_seen().len();
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.fake.keys_seen().len(), before);
    assert_eq!(w.system.request_count(), 2);
}

#[sqlx::test]
async fn the_system_setting_does_not_affect_a_configured_classroom(pool: PgPool) {
    let w = world(pool.clone()).await;
    w.system_setup(true).await;
    // 教室已經設定自己的教師 key 與模型：只用教師的 key
    sqlx::query("UPDATE classrooms SET ai_transitional = false")
        .execute(&pool)
        .await
        .unwrap();
    w.add_key(w.owner, "openai", KEY_1).await;
    w.configure().await;
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    let seen = w.fake.seen.lock().unwrap().clone();
    assert_eq!(
        (seen[0].key.as_str(), seen[0].model.as_str()),
        (KEY_1, MODEL)
    );
    assert_eq!(w.system.request_count(), 0);
}

const SYSTEM_FALLBACK_MODEL: &str = "system-fallback-model";
const SYSTEM_KEY_2: &str = "sk-synthetic-DDDD-1111-2222-3333-dddd";

impl World {
    /// 系統主模型 openai，備援 deepseek（各有自己的系統 key）。
    async fn system_setup_with_fallback(&self) {
        self.system_setup(true).await;
        system_key_store::add(
            &self.pool,
            &KeyCipher::parse(ENC).unwrap(),
            self.owner,
            "deepseek",
            SYSTEM_KEY_2,
        )
        .await
        .unwrap();
        system_key_store::set_fallbacks(
            &mut self.pool.acquire().await.unwrap(),
            &[system_key_store::Setting {
                provider: "deepseek".into(),
                model: SYSTEM_FALLBACK_MODEL.into(),
            }],
        )
        .await
        .unwrap();
    }
}

#[sqlx::test]
async fn a_rate_limited_system_primary_switches_to_the_fallback_of_another_provider(pool: PgPool) {
    let w = world(pool).await;
    w.system_setup_with_fallback().await;
    w.fake.set(
        SYSTEM_KEY,
        Behavior::Status(429, r#"{"error":{"message":"slow"}}"#),
    );
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert!(reply_text(&events).contains("請說說你的理由"), "{events:?}");
    assert_eq!(w.models_seen(), vec![SYSTEM_MODEL, SYSTEM_FALLBACK_MODEL]);
    assert_eq!(w.fake.keys_seen(), vec![SYSTEM_KEY, SYSTEM_KEY_2]);
    assert_eq!(w.system.request_count(), 0, "不該用主機的 key");
}

#[sqlx::test]
async fn a_system_fallback_without_a_usable_key_is_skipped_and_the_primary_still_works(
    pool: PgPool,
) {
    let w = world(pool.clone()).await;
    w.system_setup(true).await;
    // 備援的供應商沒有任何系統 key：不影響主模型
    system_key_store::set_fallbacks(
        &mut pool.acquire().await.unwrap(),
        &[system_key_store::Setting {
            provider: "deepseek".into(),
            model: SYSTEM_FALLBACK_MODEL.into(),
        }],
    )
    .await
    .unwrap();
    let events = w.say().await;
    assert_eq!(error_code(&events), None, "{events:?}");
    assert_eq!(w.models_seen(), vec![SYSTEM_MODEL]);
}

#[sqlx::test]
async fn ordinary_system_failures_do_not_switch_to_the_system_fallback(pool: PgPool) {
    let w = world(pool).await;
    w.system_setup_with_fallback().await;
    w.fake.set(
        SYSTEM_KEY,
        Behavior::Status(500, r#"{"error":{"message":"boom"}}"#),
    );
    let _ = w.say().await;
    assert!(
        !w.models_seen().contains(&SYSTEM_FALLBACK_MODEL.to_owned()),
        "5xx 不換備援：{:?}",
        w.models_seen()
    );
}

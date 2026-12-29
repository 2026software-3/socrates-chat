#![allow(dead_code)]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
};
use futures_util::{FutureExt, StreamExt, stream};
use http_body_util::BodyExt;
use serde_json::Value;
use socrates_chat_backend::{
    AppState,
    ai::key_pool::KeyPool,
    ai::{
        AiChunk, AiError, AiProvider, AiRequest, AiStream, ReplySchema, StructuredCompletion,
        StructuredRequest,
    },
    api_limit::ApiLimits,
    app,
    auth::identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
    config::Config,
};
use sqlx::{Connection, PgPool};
use tower::ServiceExt;

pub const APP_URL: &str = "https://app.test";

pub fn rust_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}

pub struct FakeIdentity;

#[async_trait]
impl IdentityProvider for FakeIdentity {
    async fn start(&self) -> Result<AuthRequest, IdentityError> {
        let n = uuid::Uuid::new_v4();
        Ok(AuthRequest {
            url: format!("https://idp.test/authorize?state=st-{n}"),
            state: format!("st-{n}"),
            nonce: format!("nonce-{n}"),
            pkce_verifier: format!("verifier-{n}"),
        })
    }

    async fn finish(
        &self,
        code: &str,
        _nonce: &str,
        _pkce_verifier: &str,
    ) -> Result<Identity, IdentityError> {
        let mut parts = code.splitn(3, ':');
        let kind = parts.next().unwrap_or_default();
        let sub = parts.next().ok_or(IdentityError)?;
        let email = parts.next().ok_or(IdentityError)?;
        match kind {
            "ok" | "unverified" => Ok(Identity {
                sub: sub.to_string(),
                email: email.to_string(),
                email_verified: kind == "ok",
                name: Some(format!("User {sub}")),
            }),
            _ => Err(IdentityError),
        }
    }
}

/// 不會擋下任何請求的頻率與並發上限，給大量送請求的負載測試與 fuzzing 用。
pub fn unlimited_api() -> ApiLimits {
    ApiLimits {
        ip_burst: u32::MAX,
        ip_per_second: u32::MAX,
        user_burst: u32::MAX,
        user_per_second: u32::MAX,
        max_concurrent: usize::MAX,
    }
}

pub fn test_config() -> Config {
    Config {
        exploration_shadow: false,
        exploration_dynamic_experiment: false,
        exploration_view_enabled: false,
        exploration_parameters: Default::default(),
        exploration_strategy: None,
        exploration_strategy_ab: None,
        exploration_active_classrooms: Vec::new(),
        exploration_dynamic_all: false,
        exploration_ledger_model: None,
        exploration_concepts: false,
        database_url: String::new(),
        app_base_url: APP_URL.to_string(),
        google_client_id: "test-client".to_string(),
        google_client_secret: "test-secret".to_string(),
        google_redirect_url: format!("{APP_URL}/api/auth/google/callback"),
        google_translation_api_key: None,
        summary_translation_retry_secs: None,
        google_books_api_key: None,
        brave_book_search_key: None,
        book_embeddings: None,
        book_digests: None,
        book_search_fallback: Default::default(),
        book_recommendation_diagnostics_dir: None,
        book_proposal_mode: Default::default(),
        book_lookup_mode: Default::default(),
        book_verification_cache_ttl: None,
        admin_emails: vec!["admin@example.com".to_string()],
        admin_initial_password: None,
        cookie_secure: true,
        listen_addr: "127.0.0.1:0".to_string(),
        trusted_proxies: vec![],
        login_rate_burst: socrates_chat_backend::auth::login_rate_limit::DEFAULT_BURST,
        login_rate_replenish: socrates_chat_backend::auth::login_rate_limit::DEFAULT_REPLENISH,
        ai_usage_max: 1000,
        api_limits: ApiLimits::default(),
        ai_usage_window: Duration::from_secs(3600),
        frontend_dir: None,
        openai_keys: Arc::new(KeyPool::new(vec!["test-key".to_string()]).unwrap()),
        openai_model: "test-model".to_string(),
        openai_base_url: "http://127.0.0.1:1".to_string(),
        openai_stt_base_url: None,
        openai_tts_base_url: None,
        cascade_realtime_url: None,
        cascade_llm_token: None,
        cascade_max_sessions: None,
        internal_listen_addr: None,
        openai_fallback_models: vec![],
        openai_reasoning_effort: None,
        openai_stt_model: None,
        openai_tts_model: None,
        openai_tts_voice: "alloy".to_string(),
        openai_tts_fallback_model: None,
        voice_direct: socrates_chat_backend::voice::orchestrator::DirectVoiceConfig::default(),
        wrap_up_turn: 3,
        max_turns: 5,
        off_topic: None,
        language_guard: socrates_chat_backend::ai::lang_check::GuardSettings::default(),
        ai_first_token_timeout: Duration::from_millis(1000),
        ai_total_timeout: Duration::from_secs(3),
        argument_tree_timeout: Duration::from_millis(1000),
        request_timeout: Duration::from_secs(10),
        demo_mode: false,
        smtp: None,
        teacher_key_cipher: None,
        classroom_ai_routing: false,
        monitored_services: vec![],
        service_probe_interval:
            socrates_chat_backend::observability::service_monitor::DEFAULT_PROBE_INTERVAL,
        database_max_connections: socrates_chat_backend::config::DEFAULT_DATABASE_MAX_CONNECTIONS,
        metrics_token: None,
        // 測試預設不隨機取樣，也不把慢請求納入，只有錯誤與診斷失敗事件會保存；要別的取樣就覆寫。
        trace_capture: socrates_chat_backend::observability::trace_spans::CaptureConfig {
            slow_threshold: Duration::from_secs(3600),
            sample_percent: 0,
        },
    }
}

pub enum Script {
    Reply(Vec<&'static str>),
    Fail,
    FailStatus(u16),
    FailAfter(Vec<&'static str>),
    Hang,
    Paced(Vec<&'static str>, std::time::Duration),
    Gated(Vec<&'static str>, tokio::sync::watch::Receiver<bool>),
}

#[derive(Default)]
pub struct FakeAi {
    scripts: Mutex<VecDeque<Script>>,
    pub topic_translation_scripts: Mutex<VecDeque<Script>>,
    pub topic_translation_requests: Mutex<Vec<AiRequest>>,
    pub requests: Mutex<Vec<AiRequest>>,
    /// 宣告支援結構化輸出（像 OpenAI、Gemini）；沒開的話對話走分隔標記格式
    structured: bool,
    /// 每次結構化串流收到的 schema
    pub schemas: Mutex<Vec<ReplySchema>>,
}

impl FakeAi {
    pub fn with(scripts: Vec<Script>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        })
    }

    /// 像 OpenAI 與 Gemini 一樣支援結構化輸出：腳本回的是 JSON 物件文字（`reply` 是正文）。
    pub fn structured(scripts: Vec<Script>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            structured: true,
            ..Self::default()
        })
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

#[async_trait]
impl AiProvider for FakeAi {
    async fn complete_json(&self, req: StructuredRequest) -> Result<StructuredCompletion, AiError> {
        if req.name == "book_recommendations" {
            return Err(AiError::unclassified());
        }
        let content = socrates_chat_backend::ai::collect_background(
            self,
            AiRequest {
                system: req.system,
                messages: vec![socrates_chat_backend::ai::ChatTurn {
                    role: socrates_chat_backend::ai::ChatRole::User,
                    content: serde_json::to_string(&req.input)
                        .map_err(|_| AiError::unclassified())?,
                }],
            },
            Duration::from_secs(30),
        )
        .await?;
        Ok(StructuredCompletion {
            content,
            model: "test-model".into(),
        })
    }

    fn supports_structured_chat(&self) -> bool {
        self.structured
    }

    async fn stream_chat_structured(
        &self,
        req: AiRequest,
        schema: ReplySchema,
    ) -> Result<AiStream, AiError> {
        self.schemas.lock().unwrap().push(schema);
        self.stream_chat(req).await
    }

    async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError> {
        let script = if req.system.starts_with("topic-translation-v1:") {
            self.topic_translation_requests.lock().unwrap().push(req);
            self.topic_translation_scripts.lock().unwrap().pop_front()
        } else {
            self.requests.lock().unwrap().push(req);
            self.scripts.lock().unwrap().pop_front()
        };
        match script {
            Some(Script::Reply(chunks)) => Ok(stream::iter(
                chunks.into_iter().map(|c| Ok(AiChunk::Text(c.to_string()))),
            )
            .boxed()),
            Some(Script::FailAfter(chunks)) => Ok(stream::iter(
                chunks
                    .into_iter()
                    .map(|c| Ok(AiChunk::Text(c.to_string())))
                    .chain([Err(AiError::unclassified())]),
            )
            .boxed()),
            Some(Script::Hang) => std::future::pending().await,
            Some(Script::Paced(chunks, delay)) => Ok(stream::iter(chunks)
                .then(move |c| async move {
                    tokio::time::sleep(delay).await;
                    Ok(AiChunk::Text(c.to_string()))
                })
                .boxed()),
            Some(Script::Gated(chunks, mut gate)) => Ok(stream::once(async move {
                let _ = gate.wait_for(|open| *open).await;
                stream::iter(
                    chunks
                        .into_iter()
                        .map(|c| Ok::<AiChunk, AiError>(AiChunk::Text(c.to_string()))),
                )
            })
            .flatten()
            .boxed()),
            Some(Script::FailStatus(status)) => {
                Err(AiError::unclassified().with_http_status(status))
            }
            Some(Script::Fail) | None => Err(AiError::unclassified()),
        }
    }
}

pub async fn seed_user(pool: &PgPool, email: &str) -> uuid::Uuid {
    sqlx::query_scalar("INSERT INTO users (email) VALUES ($1) RETURNING id")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

pub fn test_app(pool: PgPool) -> Router {
    test_app_with_ai(pool, FakeAi::with(vec![]))
}

pub fn test_app_with_ai(pool: PgPool, ai: Arc<FakeAi>) -> Router {
    test_app_with_config(pool, ai, test_config())
}

thread_local! {
    /// 只存連線設定、不存連線池。
    /// sqlx 測試在自己的執行緒上用單執行緒 runtime 跑，所以不同測試不會互相覆蓋。
    static FIXTURE_DB: std::cell::RefCell<Option<std::sync::Arc<sqlx::postgres::PgConnectOptions>>> =
        const { std::cell::RefCell::new(None) };
}

pub fn register_fixture_pool(pool: &PgPool) {
    FIXTURE_DB.with(|o| *o.borrow_mut() = Some(pool.connect_options()));
}

pub fn test_app_with_config(pool: PgPool, ai: Arc<FakeAi>, config: Config) -> Router {
    register_fixture_pool(&pool);
    let router = app(AppState::new(pool, config, Arc::new(FakeIdentity), ai));
    TASKS_AT_START.with(|c| c.set(alive_tasks()));
    router
}

thread_local! {
    static TASKS_AT_START: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn alive_tasks() -> usize {
    tokio::runtime::Handle::current()
        .metrics()
        .num_alive_tasks()
}

pub async fn wait_until_blocked_on_lock(pool: &PgPool) {
    wait_until_connections_blocked_on_lock(pool, 1).await;
}

pub async fn wait_until_connections_blocked_on_lock(pool: &PgPool, n: i64) {
    for _ in 0..1000 {
        let blocked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if blocked >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("卡在鎖上的連線不到 {n} 條");
}

pub async fn wait_for_job(app: &Router, cookie: &str, id: &str) -> Value {
    for _ in 0..1000 {
        let res = send(app, get(&format!("/api/ai-jobs/{id}"), Some(cookie))).await;
        let http = res.status();
        let job = json_body(res).await;
        assert!(
            http == StatusCode::OK && job["status"].is_string(),
            "輪詢背景工作 {id} 時收到 {http}：{job}"
        );
        if job["status"] != "pending" {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("背景工作 {id} 沒有在時限內結束");
}

pub async fn wait_until_background_idle() {
    wait_until_background_tasks_at_most(0).await;
}

pub async fn wait_until_background_tasks_at_most(remaining: usize) {
    let baseline = TASKS_AT_START.with(|c| c.get());
    for _ in 0..1000 {
        if alive_tasks() <= baseline + remaining {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "背景工作沒有在時限內降到 {remaining} 個以內：存活 {}，基準 {baseline}",
        alive_tasks()
    );
}

pub fn parse_sse(body: &str) -> Vec<(String, Value)> {
    body.split("\n\n")
        .filter_map(|block| {
            let mut name = None;
            let mut data = None;
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    name = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("data:") {
                    data = serde_json::from_str(v.trim()).ok();
                }
            }
            Some((name?, data?))
        })
        .collect()
}

pub async fn text_body(res: Response<Body>) -> String {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8_lossy(&bytes).to_string()
}

pub async fn send(app: &Router, req: Request<Body>) -> Response<Body> {
    app.clone().oneshot(req).await.unwrap()
}

pub async fn json_body(res: Response<Body>) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

pub async fn pages_after(app: &Router, base: &str, cookie: &str, first: Value) -> Vec<Value> {
    let sep = if base.contains('?') { '&' } else { '?' };
    let mut pages = vec![first];
    while let Some(cursor) = pages.last().unwrap()["next_cursor"].as_str() {
        assert!(pages.len() < 30, "too many pages");
        let url = format!("{base}{sep}cursor={cursor}");
        let res = send(app, get(&url, Some(cookie))).await;
        assert_eq!(res.status(), StatusCode::OK, "{url}");
        pages.push(json_body(res).await);
    }
    pages
}

pub async fn all_pages(app: &Router, base: &str, cookie: &str) -> Vec<Value> {
    let res = send(app, get(base, Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK, "{base}");
    pages_after(app, base, cookie, json_body(res).await).await
}

pub fn items_of(pages: &[Value]) -> Value {
    Value::Array(
        pages
            .iter()
            .flat_map(|p| p["items"].as_array().unwrap().iter().cloned())
            .collect(),
    )
}

pub async fn all_items(app: &Router, base: &str, cookie: &str) -> Value {
    items_of(&all_pages(app, base, cookie).await)
}

pub async fn assert_json_error(res: Response<Body>, status: StatusCode, code: &str) {
    assert_eq!(res.status(), status);
    let rid = res.headers()["x-request-id"].to_str().unwrap().to_string();
    assert!(
        res.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("application/json")
    );
    let body = json_body(res).await;
    assert_eq!(body["error"]["code"], code);
    assert_eq!(body["error"]["request_id"], rid);
}

pub fn short_timeout() -> Config {
    Config {
        request_timeout: Duration::from_millis(1000),
        ai_first_token_timeout: Duration::from_secs(3),
        ai_total_timeout: Duration::from_secs(5),
        ..test_config()
    }
}

pub fn location(res: &Response<Body>) -> String {
    res.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_string()
}

pub fn session_cookie(res: &Response<Body>) -> Option<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("sid=") && !v.starts_with("sid=;"))
        .map(|v| v.split(';').next().unwrap().to_string())
}

/// 回應裡名為 `name` 的 Set-Cookie，只取 `name=value` 部分。
pub fn set_cookie(res: &Response<Body>, name: &str) -> Option<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.split_once('=').is_some_and(|(k, _)| k == name))
        .map(|v| v.split(';').next().unwrap().to_string())
}

/// 同一個瀏覽器開始 Google 登入：回傳 state，以及 callback 時要帶回去、綁定這個瀏覽器的 cookie。
pub async fn start_google_login(app: &Router) -> (String, String) {
    let res = send(app, get("/api/auth/google/login", None)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let state = location(&res).split("state=").nth(1).unwrap().to_string();
    let cookie = set_cookie(&res, "oauth_state").expect("login should set the oauth_state cookie");
    (state, cookie)
}

/// 用 `cookie`（`None` 表示另一個沒有綁定 cookie 的瀏覽器）送出 Google callback。
pub async fn google_callback(
    app: &Router,
    cookie: Option<&str>,
    code: &str,
    state: &str,
) -> Response<Body> {
    send(
        app,
        get(
            &format!("/api/auth/google/callback?code={code}&state={state}"),
            cookie,
        ),
    )
    .await
}

pub async fn login_as(app: &Router, sub: &str, email: &str) -> String {
    let (state, cookie) = start_google_login(app).await;
    let res = google_callback(app, Some(&cookie), &format!("ok:{sub}:{email}"), &state).await;
    session_cookie(&res).expect("login should set a session cookie")
}

pub fn get(path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::get(path);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::empty()).unwrap()
}

pub struct Actors {
    pub admin: String,
    pub teacher: String,
    pub student: String,
    pub outsider: String,
    pub classroom: String,
}

pub async fn create_classroom(app: &Router, cookie: &str, name: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/classrooms",
            Some(cookie),
            Some(serde_json::json!({"name": name})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

pub async fn import_roster_linking_emails(
    app: &Router,
    cookie: &str,
    classroom: &str,
    text: &str,
) -> Response<Body> {
    import_roster_linking_emails_as(app, Some(cookie), classroom, text).await
}

pub async fn import_roster_linking_emails_as(
    app: &Router,
    cookie: Option<&str>,
    classroom: &str,
    text: &str,
) -> Response<Body> {
    let (text, emails) = fixture_roster(text);
    let response = send(
        app,
        json_req(
            "POST",
            &format!("/api/classrooms/{classroom}/roster/import"),
            cookie,
            Some(serde_json::json!({"text": text})),
        ),
    )
    .await;
    if response.status().is_success() {
        let options = FIXTURE_DB
            .with(|o| o.borrow().clone())
            .expect("先呼叫 test_app 建立 app");
        let mut conn = sqlx::PgConnection::connect_with(&options).await.unwrap();
        for (student_id, email) in emails {
            sqlx::query("UPDATE users SET email = $1 WHERE student_id = $2 AND email IS NULL")
                .bind(email)
                .bind(student_id)
                .execute(&mut conn)
                .await
                .unwrap();
        }
        conn.close().await.unwrap();
    }
    response
}

pub fn fixture_student_id(email: &str) -> String {
    use sha2::{Digest, Sha256};
    let email = email.trim().to_ascii_lowercase();
    if email == "student@example.com" {
        return "10000000A".to_string();
    }
    let digest = Sha256::digest(email.as_bytes());
    let number = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 100_000_000;
    format!("{number:08}A")
}

fn fixture_roster(text: &str) -> (String, Vec<(String, String)>) {
    let mut lines = Vec::new();
    let mut emails = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        if fields.len() == 1 && !line.contains('@') {
            lines.push(line.to_string());
            continue;
        }
        let (name, student_id, email) = if fields.len() >= 2 {
            (
                fields[0].to_string(),
                fields[1].to_ascii_uppercase(),
                fields.get(2).copied().unwrap_or("").to_ascii_lowercase(),
            )
        } else {
            let email = line.trim().to_ascii_lowercase();
            ("測試學生".to_string(), fixture_student_id(&email), email)
        };
        lines.push(format!("{name},{student_id}"));
        if !email.is_empty() {
            emails.push((student_id, email));
        }
    }
    (lines.join("\n"), emails)
}

pub async fn create_topic(app: &Router, a: &Actors, title: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/topics",
            Some(&a.teacher),
            Some(serde_json::json!({"title": title, "description": "你會拉桿嗎？"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

pub async fn seed_topic(title: &str) -> String {
    let options = FIXTURE_DB
        .with(|options| options.borrow().clone())
        .expect("先呼叫 test_app 建立 app");
    let mut conn = sqlx::PgConnection::connect_with(&options).await.unwrap();
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO topics (title, description) VALUES ($1, '你會拉桿嗎？') RETURNING id",
    )
    .bind(title)
    .fetch_one(&mut conn)
    .await
    .unwrap();
    id.to_string()
}

pub async fn create_activity(app: &Router, a: &Actors, title: &str, topic_id: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/activities",
            Some(&a.teacher),
            Some(serde_json::json!({
                "title": title,
                "description": "你會拉桿嗎？",
                "topic_ids": [topic_id],
                "classroom_id": a.classroom,
            })),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

pub async fn publish_activity(app: &Router, a: &Actors, title: &str, topic_id: &str) -> String {
    let act = create_activity(app, a, title, topic_id).await;
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/activities/{act}/publish"),
            Some(&a.teacher),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    act
}

pub async fn published_activity_with_topic(app: &Router, a: &Actors, title: &str) -> String {
    let topic = seed_topic(title).await;
    publish_activity(app, a, title, &topic).await
}

pub async fn start_from_activity(app: &Router, cookie: &str, activity_id: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/conversations",
            Some(cookie),
            Some(serde_json::json!({"activity_id": activity_id})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

pub async fn add_student(app: &Router, a: &Actors, sub: &str, email: &str) -> String {
    let res = import_roster_linking_emails(app, &a.admin, &a.classroom, email).await;
    assert!(res.status().is_success());
    login_as(app, sub, email).await
}

pub async fn start_conversation(app: &Router, a: &Actors) -> String {
    let act = published_activity_with_topic(app, a, "電車難題").await;
    start_from_activity(app, &a.student, &act).await
}

pub async fn student_says(app: &Router, a: &Actors, conv: &str, text: &str) -> (StatusCode, Value) {
    let (status, events) = student_says_events(app, a, conv, text).await;
    match events {
        Ok(events) => (
            status,
            events
                .into_iter()
                .find(|(n, _)| n == "message")
                .map(|(_, d)| d)
                .unwrap_or(Value::Null),
        ),
        Err(body) => (status, body),
    }
}

pub async fn student_says_events(
    app: &Router,
    a: &Actors,
    conv: &str,
    text: &str,
) -> (StatusCode, Result<Vec<(String, Value)>, Value>) {
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(&a.student),
            Some(serde_json::json!({"content": text})),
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

pub async fn settled_summary(app: &Router, cookie: &str, conv: &str) -> Value {
    for _ in 0..400 {
        let res = send(
            app,
            get(&format!("/api/conversations/{conv}/summary"), Some(cookie)),
        )
        .await;
        let v = json_body(res).await;
        if v["status"] != "pending" {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("summary stayed pending");
}

pub async fn wait_until_topic_translations_requested(ai: &FakeAi, n: usize) {
    for _ in 0..500 {
        if ai.topic_translation_requests.lock().unwrap().len() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("topic translation was not requested {n} times");
}

pub async fn wait_until_ai_called(ai: &FakeAi, n: usize) {
    for _ in 0..500 {
        if ai.request_count() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("AI was not called {n} times");
}

pub async fn retry_summary(app: &Router, cookie: &str, conv: &str) -> StatusCode {
    send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/summary/retry"),
            Some(cookie),
            None,
        ),
    )
    .await
    .status()
}

pub async fn seed_student_message(pool: &PgPool, conv: &str, text: &str) {
    let id: uuid::Uuid = conv.parse().unwrap();
    sqlx::query("INSERT INTO messages (conversation_id, role, content) VALUES ($1, 'student', $2)")
        .bind(id)
        .bind(text)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE conversations SET turn_count = turn_count + 1 WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

pub async fn seed_classroom(app: &Router, admin: &str) -> (String, String) {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(admin),
            Some(serde_json::json!({"email": "teacher@example.com"})),
        ),
    )
    .await;
    assert!(res.status().is_success());
    let teacher = login_as(app, "sub-teacher", "teacher@example.com").await;
    let classroom = create_classroom(app, &teacher, "測試教室").await;
    (teacher, classroom)
}

pub async fn seed_actors(app: &Router) -> Actors {
    let admin = login_as(app, "sub-admin", "admin@example.com").await;
    let (teacher, classroom) = seed_classroom(app, &admin).await;
    let res = import_roster_linking_emails(
        app,
        &admin,
        &classroom,
        "學生,10000000A,student@example.com",
    )
    .await;
    assert!(res.status().is_success());
    Actors {
        student: login_as(app, "sub-student", "student@example.com").await,
        outsider: login_as(app, "sub-outsider", "outsider@example.com").await,
        teacher,
        admin,
        classroom,
    }
}

pub fn json_req(
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ORIGIN, APP_URL)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(match body {
        Some(v) => Body::from(v.to_string()),
        None => Body::empty(),
    })
    .unwrap()
}

/// 針對需要從空白資料庫驗證 migration 順序／冪等性的測試：
/// 就算 `template1` 已被 `prepare_test_template` 預先跑過 migration，仍強制從 `template0`
/// 建立乾淨的空白資料庫，測試結束（含 panic）後再強制刪除。
pub async fn with_empty_test_db<F, Fut>(f: F)
where
    F: FnOnce(PgPool) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    use std::str::FromStr;

    let url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            dotenvy::var("DATABASE_URL").expect("DATABASE_URL must be set for database tests")
        });
    let base_opts = sqlx::postgres::PgConnectOptions::from_str(&url).expect("invalid DATABASE_URL");
    let db_name = format!("_socrates_empty_{}", uuid::Uuid::new_v4().simple());

    let mut admin = sqlx::PgConnection::connect_with(&base_opts)
        .await
        .expect("connect to postgres admin database");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        r#"CREATE DATABASE "{db_name}" TEMPLATE template0"#
    )))
    .execute(&mut admin)
    .await
    .expect("create empty test database from template0");

    let test_opts = base_opts.database(&db_name);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect_with(test_opts)
        .await
        .expect("connect to empty test database");

    let outcome = std::panic::AssertUnwindSafe(f(pool.clone()))
        .catch_unwind()
        .await;
    pool.close().await;

    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        r#"DROP DATABASE IF EXISTS "{db_name}" WITH (FORCE)"#
    )))
    .execute(&mut admin)
    .await;
    let _ = admin.close().await;

    if let Err(payload) = outcome {
        std::panic::resume_unwind(payload);
    }
}

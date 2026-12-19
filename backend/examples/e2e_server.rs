//! 跨前後端 E2E 用的後端：真的 router、真的 PostgreSQL、真的 session 與 SSE，
//! 只把外部服務換掉（Google 身分、AI），並在啟動時種好合成資料。
//!
//! 不進正式映像、不改 `main.rs`；Playwright 的 webServer 啟動它（frontend/playwright.fullstack.config.ts）。
//! 從 backend/ 執行：
//!   E2E_PASSWORD=... DATABASE_URL=postgres://... APP_BASE_URL=http://127.0.0.1:5175 cargo run --example e2e_server
//! 必要環境變數與 `Config::from_env` 相同（GOOGLE_CLIENT_ID、GOOGLE_CLIENT_SECRET、OPENAI_MODEL 給假值即可），另加 E2E_PASSWORD。
//! 資料庫必須是空的或可丟棄的：啟動時會跑 migration 並寫入固定帳號與測試密碼，不可連到任何真實資料庫。

use std::{net::SocketAddr, sync::Arc};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, header},
};
use futures_util::{StreamExt, stream};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState,
    ai::{AiChunk, AiError, AiProvider, AiRequest, AiStream},
    app,
    auth::identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
    auth::password,
    config::Config,
};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

const ADMIN_EMAIL: &str = "admin@e2e.test";
const TEACHER_EMAIL: &str = "teacher@e2e.test";
const STUDENT_ID: &str = "10000000A";
const STUDENT_NAME: &str = "測試學生";
const CLASSROOM: &str = "E2E 教室";
const ACTIVITY: &str = "E2E 電車難題";
/// 假 AI 固定的回覆：測試用它確認「串流回覆真的經過後端到達畫面」。
const AI_REPLY: &str = "你為什麼認為這樣做是對的？";

/// 假的 Google：只在啟動時的種子流程裡用（程序內直接呼叫），瀏覽器走的是密碼登入。
/// 授權碼格式 `ok:<sub>:<email>`。
struct StubIdentity;

#[async_trait]
impl IdentityProvider for StubIdentity {
    async fn start(&self) -> Result<AuthRequest, IdentityError> {
        let n = uuid::Uuid::new_v4();
        Ok(AuthRequest {
            url: format!("https://idp.invalid/authorize?state=st-{n}"),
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
        match (parts.next(), parts.next(), parts.next()) {
            (Some("ok"), Some(sub), Some(email)) => Ok(Identity {
                sub: sub.to_string(),
                email: email.to_string(),
                email_verified: true,
                name: Some(format!("E2E {sub}")),
            }),
            _ => Err(IdentityError),
        }
    }
}

/// 假的 AI：每次都回同一句追問，分兩段送出以走過串流路徑。
struct ScriptedAi;

#[async_trait]
impl AiProvider for ScriptedAi {
    async fn stream_chat(&self, _req: AiRequest) -> Result<AiStream, AiError> {
        let (head, tail) = AI_REPLY.split_at(AI_REPLY.char_indices().nth(5).map_or(0, |(i, _)| i));
        Ok(stream::iter([head.to_string(), tail.to_string()])
            .map(|c| Ok(AiChunk::Text(c)))
            .boxed())
    }
}

fn request(
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
    origin: &str,
) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ORIGIN, origin)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(body.map_or_else(Body::empty, |v| Body::from(v.to_string())))
        .expect("valid request")
}

/// 種子流程：直接對 router 送請求（不經網路），與後端整合測試的夾具相同。
struct Seeder {
    app: Router,
    origin: String,
}

impl Seeder {
    async fn call(&self, req: Request<Body>) -> axum::response::Response {
        self.app
            .clone()
            .oneshot(req)
            .await
            .expect("router is infallible")
    }

    async fn expect_ok(&self, what: &str, req: Request<Body>) -> Value {
        let res = self.call(req).await;
        let status = res.status();
        let bytes = res
            .into_body()
            .collect()
            .await
            .expect("read body")
            .to_bytes();
        assert!(
            status.is_success(),
            "seed step `{what}` failed with {status}"
        );
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    }

    /// 走真正的 Google callback 流程取得 session cookie（身分服務是假的）。
    async fn google_session(&self, sub: &str, email: &str) -> String {
        let res = self
            .call(
                Request::get("/api/auth/google/login")
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await;
        let url = res
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .expect("login redirects")
            .to_string();
        let state = url.split("state=").nth(1).expect("state in redirect");
        // 同一個瀏覽器：帶回登入時拿到的 oauth_state cookie（state 綁定瀏覽器，S-08.2）
        let bound = res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with("oauth_state="))
            .and_then(|v| v.split(';').next())
            .expect("login binds the state to this browser")
            .to_string();
        let res = self
            .call(
                Request::get(format!(
                    "/api/auth/google/callback?code=ok:{sub}:{email}&state={state}"
                ))
                .header(header::COOKIE, bound)
                .body(Body::empty())
                .expect("valid request"),
            )
            .await;
        res.headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with("sid=") && !v.starts_with("sid=;"))
            .and_then(|v| v.split(';').next())
            .expect("login sets a session cookie")
            .to_string()
    }

    fn json(&self, method: &str, path: &str, cookie: &str, body: Option<Value>) -> Request<Body> {
        request(method, path, Some(cookie), body, &self.origin)
    }
}

#[tokio::main]
async fn main() {
    let mut config = Config::from_env().expect("invalid configuration");
    // 走注入的假 AI，不查資料庫裡的教師／系統 key
    config.classroom_ai_routing = false;
    config.admin_emails = vec![ADMIN_EMAIL.to_string()];
    let origin = config.app_base_url.clone();
    let addr = config.listen_addr.clone();

    let pool = PgPoolOptions::new()
        .max_connections(config.database_max_connections)
        .connect(&config.database_url)
        .await
        .expect("failed to connect to database");
    sqlx::migrate!()
        .run(&pool)
        .await
        .expect("failed to run migrations");

    let state = AppState::new(
        pool.clone(),
        config,
        Arc::new(StubIdentity),
        Arc::new(ScriptedAi),
    );
    let router = app(state);
    let seed = Seeder {
        app: router.clone(),
        origin,
    };

    // 管理者 → 教師 → 教室 → 名單 → 題目 → 已發布的活動
    let admin = seed.google_session("sub-admin", ADMIN_EMAIL).await;
    seed.expect_ok(
        "add teacher",
        seed.json(
            "POST",
            "/api/admin/teachers",
            &admin,
            Some(json!({"email": TEACHER_EMAIL})),
        ),
    )
    .await;
    let teacher = seed.google_session("sub-teacher", TEACHER_EMAIL).await;
    let classroom = seed
        .expect_ok(
            "create classroom",
            seed.json(
                "POST",
                "/api/classrooms",
                &teacher,
                Some(json!({"name": CLASSROOM})),
            ),
        )
        .await["id"]
        .as_str()
        .expect("classroom id")
        .to_string();
    seed.expect_ok(
        "import roster",
        seed.json(
            "POST",
            &format!("/api/classrooms/{classroom}/roster/import"),
            &teacher,
            Some(json!({"text": format!("{STUDENT_NAME},{STUDENT_ID}")})),
        ),
    )
    .await;
    let topic = seed
        .expect_ok(
            "create topic",
            seed.json(
                "POST",
                "/api/topics",
                &teacher,
                Some(json!({"title": ACTIVITY, "description": "你會拉桿嗎？"})),
            ),
        )
        .await["id"]
        .as_str()
        .expect("topic id")
        .to_string();
    let activity = seed
        .expect_ok(
            "create activity",
            seed.json(
                "POST",
                "/api/activities",
                &teacher,
                Some(json!({
                    "title": ACTIVITY,
                    "description": "你會拉桿嗎？",
                    "topic_ids": [topic],
                    "classroom_id": classroom,
                })),
            ),
        )
        .await["id"]
        .as_str()
        .expect("activity id")
        .to_string();
    seed.expect_ok(
        "publish activity",
        seed.json(
            "POST",
            &format!("/api/activities/{activity}/publish"),
            &teacher,
            None,
        ),
    )
    .await;

    // 瀏覽器走密碼登入（學生用學號）：直接把三個帳號設成公開的測試密碼、不要求改密碼
    // 三個帳號共用的密碼由 Playwright 設定每次執行隨機產生，再經環境變數傳進來；原始碼裡沒有固定密碼
    let e2e_password = std::env::var("E2E_PASSWORD").expect("E2E_PASSWORD is required");
    let hash = password::hash(&e2e_password).expect("hash e2e password");
    for email in [ADMIN_EMAIL, TEACHER_EMAIL] {
        let done = sqlx::query(
            "UPDATE users SET password_hash = $1, must_change_password = false WHERE email = $2",
        )
        .bind(&hash)
        .bind(email)
        .execute(&pool)
        .await
        .expect("set e2e password");
        assert_eq!(done.rows_affected(), 1, "no user with email {email}");
    }
    let done = sqlx::query(
        "UPDATE users SET password_hash = $1, must_change_password = false WHERE student_id = $2",
    )
    .bind(&hash)
    .bind(STUDENT_ID)
    .execute(&pool)
    .await
    .expect("set e2e password");
    assert_eq!(
        done.rows_affected(),
        1,
        "no user with student_id {STUDENT_ID}"
    );

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("failed to bind listener");
    // Playwright 的 webServer 以 /health 判斷就緒；種子在 bind 之前完成，所以連得上就代表資料已備好
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .expect("server error");
}

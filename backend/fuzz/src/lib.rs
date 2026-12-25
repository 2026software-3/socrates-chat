//! HTTP fuzz target 共用的環境：真正的 router 加上拋棄式 PostgreSQL 資料庫，只有 Google 身分與 AI 是假的。

use std::{str::FromStr, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, Uri},
};
use socrates_chat_backend::{
    AppState,
    ai::{AiError, AiProvider, AiRequest, AiStream},
    app,
    books::sources::{BookCandidate, BookSource, BookSourceError, RelatedEdition},
    books::store::Book,
    teacher_keys::crypto::KeyCipher,
};
use sqlx::{Connection, PgConnection, PgPool, postgres::PgConnectOptions};
use tower::ServiceExt;

#[path = "../../tests/common/mod.rs"]
mod common;

/// 一律失敗的 AI：不連外，也不像測試用的 FakeAi 那樣累積每次請求。
struct NoAi;

#[async_trait::async_trait]
impl AiProvider for NoAi {
    async fn stream_chat(&self, _req: AiRequest) -> Result<AiStream, AiError> {
        Err(AiError::unclassified())
    }
}

/// 查不到任何書目的來源：不連外。
struct NoBooks;

#[async_trait::async_trait]
impl BookSource for NoBooks {
    async fn search(&self, _query: &str) -> Result<Vec<BookCandidate>, BookSourceError> {
        Ok(Vec::new())
    }

    async fn related(&self, _book: &Book) -> Result<Vec<RelatedEdition>, BookSourceError> {
        Ok(Vec::new())
    }
}

pub struct Env {
    rt: tokio::runtime::Runtime,
    app: Router,
    actors: common::Actors,
    placeholders: Vec<(&'static str, String)>,
}

impl Env {
    /// `name` 是 target 名稱。每次啟動都重建資料庫 `socrates_fuzz_<name>`，
    /// 讓 crash 輸入能從相同的初始資料重現。
    pub fn new(name: &str) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (app, actors, placeholders) = rt.block_on(async {
            let pool = fresh_database(&format!("socrates_fuzz_{name}")).await;
            common::register_fixture_pool(&pool);
            let mut config = common::test_config();
            // 放寬限流，否則大部分請求會停在 429
            config.ai_usage_max = 1_000_000_000;
            config.login_rate_burst = u32::MAX;
            config.api_limits = common::unlimited_api();
            // 沒設定時供應商金鑰相關端點一律回 503
            let cipher =
                KeyCipher::parse("fuzz:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").unwrap();
            config.teacher_key_cipher = Some(Arc::new(cipher));
            let state = AppState::new(pool, config, Arc::new(common::FakeIdentity), Arc::new(NoAi))
                .with_book_source(Arc::new(NoBooks));
            let app = app(state);
            let actors = common::seed_actors(&app).await;
            let placeholders = seed(&app, &actors).await;
            (app, actors, placeholders)
        });
        Self {
            rt,
            app,
            actors,
            placeholders,
        }
    }

    pub fn cookie(&self, role: &str) -> Option<&str> {
        match role {
            "admin" => Some(&self.actors.admin),
            "teacher" => Some(&self.actors.teacher),
            "student" => Some(&self.actors.student),
            _ => None,
        }
    }

    /// 把 `{topic}` 之類的佔位字串換成這次執行建立的 id。
    pub fn fill(&self, text: &str) -> String {
        self.placeholders
            .iter()
            .fold(text.to_owned(), |t, (name, id)| t.replace(name, id))
    }

    /// 送出請求。任何輸入都不該讓後端回 5xx；handler panic 則由 libFuzzer 的 hook 直接中止。
    pub fn send(&self, req: Request<Body>) -> StatusCode {
        let what = format!("{} {}", req.method(), req.uri());
        let status = self
            .rt
            .block_on(self.app.clone().oneshot(req))
            .unwrap()
            .status();
        assert!(!status.is_server_error(), "{what} returned {status}");
        status
    }
}

/// 模糊測試的路徑可能不是合法 URI，這種輸入到不了後端。
pub fn api_uri(path_and_query: &str) -> Option<Uri> {
    path_and_query
        .starts_with("/api/")
        .then(|| path_and_query.parse().ok())
        .flatten()
}

async fn fresh_database(name: &str) -> PgPool {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL must point to a throwaway server");
    let options = PgConnectOptions::from_str(&url).unwrap();
    let mut admin = PgConnection::connect_with(&options).await.unwrap();
    for sql in [
        format!(r#"DROP DATABASE IF EXISTS "{name}" WITH (FORCE)"#),
        format!(r#"CREATE DATABASE "{name}" TEMPLATE template0"#),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    let pool = PgPool::connect_with(options.database(name)).await.unwrap();
    sqlx::migrate!("../migrations").run(&pool).await.unwrap();
    pool
}

/// 被修改的物件與被引用的物件分開，封存或停用前者不會讓其他請求都被擋下。
async fn seed(app: &Router, actors: &common::Actors) -> Vec<(&'static str, String)> {
    let topic = common::create_topic(app, actors, "電車難題").await;
    let activity = common::publish_activity(app, actors, "第一週", &topic).await;
    let res = common::send(
        app,
        common::json_req(
            "POST",
            "/api/books",
            Some(&actors.teacher),
            Some(serde_json::json!({"title": "正義"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let book = common::json_body(res).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    vec![
        ("{classroom}", actors.classroom.clone()),
        (
            "{edit_classroom}",
            common::create_classroom(app, &actors.teacher, "修改用").await,
        ),
        (
            "{edit_topic}",
            common::create_topic(app, actors, "修改用").await,
        ),
        (
            "{edit_activity}",
            common::create_activity(app, actors, "修改用", &topic).await,
        ),
        (
            "{conversation}",
            common::start_from_activity(app, &actors.student, &activity).await,
        ),
        ("{topic}", topic),
        ("{activity}", activity),
        ("{book}", book),
    ]
}

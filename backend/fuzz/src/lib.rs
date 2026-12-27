//! HTTP fuzz target 共用的環境：真正的 router 加上拋棄式 PostgreSQL 資料庫，只有 Google 身分與 AI 是假的。

use std::{str::FromStr, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, Uri},
};
use serde_json::{Value, json};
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
            let state = AppState::new(
                pool.clone(),
                config,
                Arc::new(common::FakeIdentity),
                Arc::new(NoAi),
            )
            .with_book_source(Arc::new(NoBooks));
            let app = app(state);
            let actors = common::seed_actors(&app).await;
            let placeholders = seed(&app, &actors, &pool).await;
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
        let res = self.rt.block_on(self.app.clone().oneshot(req)).unwrap();
        let status = res.status();
        assert!(!status.is_server_error(), "{what} returned {status}");
        if status == StatusCode::TOO_MANY_REQUESTS {
            // 被全站限流擋下就到不了 handler，繼續跑只會得到假的「沒有問題」
            let body = self.rt.block_on(common::text_body(res));
            assert!(!body.contains("\"rate_limited\""), "{what} was throttled");
        }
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

async fn created(app: &Router, cookie: &str, path: &str, body: Value) -> Value {
    let req = common::json_req("POST", path, Some(cookie), Some(body));
    let res = common::send(app, req).await;
    assert!(
        res.status().is_success(),
        "seeding {path}: {}",
        res.status()
    );
    common::json_body(res).await
}

async fn listed(app: &Router, cookie: &str, path: &str) -> Value {
    common::json_body(common::send(app, common::get(path, Some(cookie))).await).await
}

fn text(value: &Value) -> String {
    value.as_str().expect("seeded id").to_owned()
}

/// 被修改的物件與被引用的物件分開，封存或停用前者不會讓其他請求都被擋下。
async fn seed(app: &Router, actors: &common::Actors, pool: &PgPool) -> Vec<(&'static str, String)> {
    let (admin, teacher) = (actors.admin.as_str(), actors.teacher.as_str());
    let topic = common::create_topic(app, actors, "電車難題").await;
    let activity = common::publish_activity(app, actors, "第一週", &topic).await;
    let conversation = common::start_from_activity(app, &actors.student, &activity).await;
    common::seed_student_message(pool, &conversation, "合成訊息").await;
    let message: uuid::Uuid = sqlx::query_scalar("SELECT id FROM messages LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap();
    let student: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price, enabled)
         VALUES ('synthetic_part', 'hat', 101, '測試部件', 'Test part', 'Pieza de prueba', 0, true)",
    )
    .execute(pool)
    .await
    .unwrap();
    let book = created(app, teacher, "/api/books", json!({"title": "正義"})).await;
    let edit_book = created(app, teacher, "/api/books", json!({"title": "論自由"})).await;
    let key = |n| json!({"provider": "openai", "key": format!("sk-synthetic-{n}-1111-2222-3333")});
    let teacher_key = created(app, teacher, "/api/teacher/keys", key(1)).await;
    let system_key = created(app, admin, "/api/admin/system-ai/keys", key(2)).await;
    let complaint = json!({"category": "other", "description": "合成"});
    let req = common::json_req("POST", "/api/complaints", Some(teacher), Some(complaint));
    assert!(common::send(app, req).await.status().is_success());
    let notice = json!({"kind": "general", "text_zh_tw": "公告"});
    let announcement = created(app, admin, "/api/admin/announcements", notice).await;
    let node = json!({"name": "種子", "realtime_url": "ws://127.0.0.1:9/v1", "max_sessions": 1});
    let voice_node = created(app, admin, "/api/admin/voice-nodes", node).await;
    let service = json!({"name": "種子", "kind": "asr", "url": "http://127.0.0.1:9/v1"});
    let service_node = created(app, admin, "/api/admin/voice-service-nodes", service).await;
    vec![
        ("{classroom}", actors.classroom.clone()),
        (
            "{edit_classroom}",
            common::create_classroom(app, teacher, "修改用").await,
        ),
        (
            "{edit_topic}",
            common::create_topic(app, actors, "修改用").await,
        ),
        (
            "{edit_activity}",
            common::create_activity(app, actors, "修改用", &topic).await,
        ),
        ("{conversation}", conversation),
        ("{message}", message.to_string()),
        ("{student}", student.to_string()),
        ("{topic}", topic),
        ("{activity}", activity),
        ("{book}", text(&book["id"])),
        ("{work}", text(&book["work_id"])),
        ("{edit_book}", text(&edit_book["id"])),
        ("{edit_work}", text(&edit_book["work_id"])),
        ("{key}", text(&teacher_key["id"])),
        ("{system_key}", text(&system_key["id"])),
        ("{announcement}", text(&announcement["id"])),
        (
            "{complaint}",
            text(&listed(app, admin, "/api/admin/complaints").await[0]["id"]),
        ),
        ("{part}", "synthetic_part".to_owned()),
        ("{voice_node}", text(&voice_node["node"]["id"])),
        ("{service_node}", text(&service_node["id"])),
    ]
}

use crate::common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Router,
    http::{StatusCode, header},
};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{AppState, app, openapi};
use sqlx::{PgPool, postgres::PgPoolOptions};

const SECRET_URL: &str = "postgres://leaky_user:leaky_pass@127.0.0.1:1/leaky_db";

fn unreachable_pool() -> PgPool {
    PgPoolOptions::new().connect_lazy(SECRET_URL).unwrap()
}

fn app_with_frontend(pool: PgPool) -> (Router, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("socrates-ready-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>SPA</title>").unwrap();
    let mut config = test_config();
    config.frontend_dir = Some(dir.clone());
    let state = AppState::new(pool, config, Arc::new(FakeIdentity), FakeAi::with(vec![]));
    (app(state), dir)
}

#[sqlx::test]
async fn ready_returns_200_when_database_is_reachable(pool: PgPool) {
    let app = test_app(pool);

    let res = send(&app, get("/ready", None)).await;

    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(json_body(res).await, json!({ "status": "ok" }));
}

#[sqlx::test]
async fn ready_is_an_api_route_not_the_spa_fallback(pool: PgPool) {
    let (app, dir) = app_with_frontend(pool);

    let res = send(&app, get("/ready", None)).await;

    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    let body = text_body(res).await;
    assert!(!body.contains("<title>SPA</title>"), "got the SPA: {body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({ "status": "ok" })
    );
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn ready_returns_503_when_database_is_unreachable() {
    let app = test_app(unreachable_pool());

    let res = send(&app, get("/ready", None)).await;

    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    let body = json_body(res).await;
    assert_eq!(body["error"]["code"], "database_unavailable");
}

#[tokio::test]
async fn ready_returns_503_when_pool_is_closed() {
    let pool = unreachable_pool();
    pool.close().await;
    let app = test_app(pool);

    let res = send(&app, get("/ready", None)).await;

    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = json_body(res).await;
    assert_eq!(body["error"]["code"], "database_unavailable");
}

#[tokio::test]
async fn ready_failure_is_json_even_with_frontend_mounted() {
    let (app, dir) = app_with_frontend(unreachable_pool());

    let res = send(&app, get("/ready", None)).await;

    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    assert!(!text_body(res).await.contains("<title>SPA</title>"));
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn ready_failure_body_leaks_nothing_internal() {
    let app = test_app(unreachable_pool());

    let res = send(&app, get("/ready", None)).await;

    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = text_body(res).await;
    let parsed: Value = serde_json::from_str(&body).unwrap();
    let error = parsed["error"].as_object().unwrap();
    let mut keys: Vec<_> = error.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["code", "request_id"]);
    assert_eq!(parsed.as_object().unwrap().len(), 1);

    let lower = body.to_lowercase();
    for leaked in [
        "leaky_user",
        "leaky_pass",
        "leaky_db",
        "127.0.0.1",
        "postgres",
        "refused",
        "sqlx",
        "select",
        "panicked",
        "backtrace",
        "stack",
    ] {
        assert!(!lower.contains(leaked), "body leaks `{leaked}`: {body}");
    }
}

/// 單一連線的 pool 被測試自己占住；沒有逾時的話會等到 pool 預設的 30 秒。
#[sqlx::test]
async fn ready_returns_503_in_bounded_time_when_database_hangs(pool: PgPool) {
    let hung = PgPoolOptions::new()
        .max_connections(1)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let _held = hung.acquire().await.unwrap();
    let app = test_app(hung.clone());

    let started = Instant::now();
    let res = send(&app, get("/ready", None)).await;
    // flaky-ok: 資料庫卡住時探針的逾時遠小於 pool 預設的 30 秒；8 秒上限擋的是「沒有逾時」
    let took = started.elapsed();

    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "database_unavailable"
    );
    assert!(took < Duration::from_secs(8), "ready took {took:?}");
}

#[test]
fn ready_is_documented_in_openapi() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let ready = &document["paths"]["/ready"]["get"];
    assert!(
        ready.is_object(),
        "missing get /ready from the API contract"
    );
    assert_eq!(ready["security"], json!([{}]));
    assert!(ready["responses"]["200"].is_object());
    assert!(
        ready["responses"]["503"]["description"]
            .as_str()
            .unwrap()
            .contains("database_unavailable")
    );
}

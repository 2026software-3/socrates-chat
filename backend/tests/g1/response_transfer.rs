use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::*;
use http_body_util::BodyExt;
use serde_json::json;
use sqlx::PgPool;

fn accepting_gzip(mut req: Request<Body>) -> Request<Body> {
    req.headers_mut()
        .insert(header::ACCEPT_ENCODING, "gzip, br".parse().unwrap());
    req
}

#[sqlx::test]
async fn large_json_is_gzipped_only_when_accepted(pool: PgPool) {
    let app = test_app(pool);
    let res = send(&app, get("/api/openapi.json", None)).await;
    assert!(!res.headers().contains_key(header::CONTENT_ENCODING));
    let plain = res.into_body().collect().await.unwrap().to_bytes();

    let res = send(&app, accepting_gzip(get("/api/openapi.json", None))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_ENCODING], "gzip");
    assert_eq!(res.headers()[header::VARY], "accept-encoding");
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    let packed = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(packed[..2], [0x1f, 0x8b], "gzip magic number");
    assert!(packed.len() * 4 < plain.len());
}

#[sqlx::test]
async fn small_json_is_sent_as_is(pool: PgPool) {
    let app = test_app(pool);
    let res = send(&app, accepting_gzip(get("/api/me", None))).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(!res.headers().contains_key(header::CONTENT_ENCODING));
    assert_eq!(json_body(res).await["error"]["code"], "unauthorized");
}

/// 壓縮會緩衝輸出，逐字回覆就不即時了。
#[sqlx::test]
async fn the_reply_stream_is_never_compressed(pool: PgPool) {
    let app = test_app_with_ai(
        pool,
        FakeAi::with(vec![Script::Reply(vec!["你為什麼", "這樣想？"])]),
    );
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let req = json_req(
        "POST",
        &format!("/api/conversations/{conv}/messages"),
        Some(&a.student),
        Some(json!({"content": "我會拉桿"})),
    );
    let res = send(&app, accepting_gzip(req)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!res.headers().contains_key(header::CONTENT_ENCODING));
    let events = parse_sse(&text_body(res).await);
    assert!(events.iter().any(|(name, _)| name == "delta"));
}

/// 管理端點的 `no-store` 由壓縮層外面的 `http_pipeline` 加上，壓縮層看不到。
#[sqlx::test]
async fn admin_responses_are_never_compressed(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let res = send(
        &app,
        accepting_gzip(get("/api/admin/parts", Some(&a.admin))),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    assert!(!res.headers().contains_key(header::CONTENT_ENCODING));
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert!(body.len() > 1024, "必須大於壓縮門檻，測試才有意義");
}

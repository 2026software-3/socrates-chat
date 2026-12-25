use crate::common;

use std::net::SocketAddr;

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, Response, StatusCode, header},
};
use common::*;
use serde_json::json;
use socrates_chat_backend::{api_limit::ApiLimits, client_ip::parse_cidrs};
use sqlx::PgPool;

const PUBLIC: &str = "/api/announcements";

fn limits(change: impl FnOnce(&mut ApiLimits)) -> socrates_chat_backend::config::Config {
    let mut config = test_config();
    config.api_limits.ip_per_second = 1;
    config.api_limits.user_per_second = 1;
    change(&mut config.api_limits);
    config
}

fn app(pool: PgPool, change: impl FnOnce(&mut ApiLimits)) -> axum::Router {
    test_app_with_config(pool, FakeAi::with(vec![]), limits(change))
}

fn from_ip(mut req: Request<Body>, ip: &str) -> Request<Body> {
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(ip.parse().unwrap(), 40_000)));
    req
}

async fn call(app: &axum::Router, ip: &str, path: &str, cookie: Option<&str>) -> Response<Body> {
    send(app, from_ip(get(path, cookie), ip)).await
}

async fn assert_rate_limited(res: Response<Body>) {
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = res.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(wait >= 1);
    let body = json_body(res).await;
    assert_eq!(body["error"]["code"], "rate_limited");
    assert!(body["error"]["request_id"].is_string());
}

/// 一直送到被擋下為止。額度每秒會回補一個，所以不假設剛好第幾個被擋，只要求一定會被擋。
async fn assert_becomes_limited(app: &axum::Router, ip: &str, path: &str, cookie: Option<&str>) {
    for _ in 0..200 {
        let res = call(app, ip, path, cookie).await;
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            return assert_rate_limited(res).await;
        }
    }
    panic!("{path} from {ip} was never limited");
}

#[sqlx::test]
async fn anonymous_requests_are_limited_per_ip(pool: PgPool) {
    let app = app(pool, |l| l.ip_burst = 3);
    for _ in 0..3 {
        assert_eq!(
            call(&app, "198.51.100.7", PUBLIC, None).await.status(),
            StatusCode::OK
        );
    }
    assert_becomes_limited(&app, "198.51.100.7", PUBLIC, None).await;
    assert_eq!(
        call(&app, "198.51.100.8", PUBLIC, None).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test]
async fn changing_a_forged_cookie_does_not_get_a_fresh_allowance(pool: PgPool) {
    let app = app(pool, |l| l.ip_burst = 3);
    for i in 0..200 {
        let cookie = format!("sid=forged-{i}");
        let res = call(&app, "198.51.100.7", "/api/me", Some(&cookie)).await;
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            return assert_rate_limited(res).await;
        }
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    panic!("forged cookies were never limited");
}

#[sqlx::test]
async fn signed_in_users_are_limited_by_account_not_by_shared_ip(pool: PgPool) {
    let app = app(pool, |l| {
        l.ip_burst = 100;
        l.user_burst = 4;
    });
    let a = login_as(&app, "sub-a", "a@example.com").await;
    let b = login_as(&app, "sub-b", "b@example.com").await;
    let campus = "203.0.113.5";
    // 第一次請求認出帳號（算在 IP 上），之後才算在帳號上
    for _ in 0..5 {
        assert_eq!(
            call(&app, campus, "/api/me", Some(&a)).await.status(),
            StatusCode::OK
        );
    }
    assert_becomes_limited(&app, campus, "/api/me", Some(&a)).await;
    assert_eq!(
        call(&app, campus, "/api/me", Some(&b)).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test]
async fn a_recognised_user_keeps_working_when_the_shared_ip_is_exhausted(pool: PgPool) {
    let app = app(pool, |l| l.ip_burst = 3);
    let cookie = login_as(&app, "sub-a", "a@example.com").await;
    let campus = "203.0.113.5";
    assert_eq!(
        call(&app, campus, "/api/me", Some(&cookie)).await.status(),
        StatusCode::OK
    );
    assert_becomes_limited(&app, campus, PUBLIC, None).await;
    assert_eq!(
        call(&app, campus, "/api/me", Some(&cookie)).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test]
async fn the_real_client_behind_the_proxy_is_counted(pool: PgPool) {
    let mut config = limits(|l| l.ip_burst = 1);
    config.trusted_proxies = parse_cidrs("172.16.0.0/12").unwrap();
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config);
    let via_proxy = |forwarded_for: &str| {
        let mut req = from_ip(get(PUBLIC, None), "172.18.0.3");
        req.headers_mut()
            .insert("x-forwarded-for", forwarded_for.parse().unwrap());
        req
    };
    let mut limited = false;
    for i in 0..200 {
        let forged_left_entry = format!("6.6.6.{i}, 203.0.113.9");
        let res = send(&app, via_proxy(&forged_left_entry)).await;
        if res.status() == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited, "a forged left entry must not give a new allowance");
    assert_eq!(
        send(&app, via_proxy("203.0.113.10")).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test]
async fn probes_do_not_share_the_api_allowance(pool: PgPool) {
    let app = app(pool, |l| l.ip_burst = 2);
    let ip = "198.51.100.7";
    assert_becomes_limited(&app, ip, PUBLIC, None).await;
    assert_eq!(
        call(&app, ip, "/ready", None).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        call(&app, ip, "/ready", None).await.status(),
        StatusCode::OK
    );
    assert_becomes_limited(&app, ip, "/ready", None).await;
    for _ in 0..5 {
        assert_eq!(
            call(&app, ip, "/health", None).await.status(),
            StatusCode::OK
        );
    }
}

/// 本文一直沒送完的登入請求會占住一個處理名額，直到請求被取消。
fn stalled_login() -> Request<Body> {
    let (parts, _) = json_req("POST", "/api/auth/login", None, Some(json!({}))).into_parts();
    let never = futures_util::stream::pending::<Result<axum::body::Bytes, std::io::Error>>();
    Request::from_parts(parts, Body::from_stream(never))
}

#[sqlx::test]
async fn full_anonymous_capacity_is_rejected_at_once_and_spares_signed_in_users(pool: PgPool) {
    let app = app(pool, |l| l.max_concurrent = 1);
    let cookie = login_as(&app, "sub-a", "a@example.com").await;
    let ip = "198.51.100.7";
    assert_eq!(
        call(&app, ip, "/api/me", Some(&cookie)).await.status(),
        StatusCode::OK
    );

    let mut stalled = Box::pin(send(&app, stalled_login()));
    assert!(
        futures_util::poll!(&mut stalled).is_pending(),
        "the body never completes"
    );

    let res = call(&app, "203.0.113.20", PUBLIC, None).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(res.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(json_body(res).await["error"]["code"], "server_busy");
    assert_eq!(
        call(&app, ip, "/api/me", Some(&cookie)).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        call(&app, ip, "/ready", None).await.status(),
        StatusCode::OK
    );

    drop(stalled);
    assert_eq!(
        call(&app, "203.0.113.20", PUBLIC, None).await.status(),
        StatusCode::OK,
        "the slot is returned"
    );
}

#[test]
fn defaults_let_a_whole_class_behind_one_ip_open_the_app_at_once() {
    const STUDENTS: u32 = 120;
    const REQUESTS_BEFORE_THE_ACCOUNT_IS_RECOGNISED: u32 = 8;
    let limits = ApiLimits::default();
    assert!(limits.ip_burst >= STUDENTS * REQUESTS_BEFORE_THE_ACCOUNT_IS_RECOGNISED);
    assert!(
        limits.max_concurrent > limits.user_burst as usize,
        "one account cannot fill every slot"
    );
}

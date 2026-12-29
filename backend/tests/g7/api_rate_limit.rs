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

const HOME: &str = "198.51.100.10";
const ELSEWHERE: &str = "198.51.100.20";

/// 撤銷後的 session 從別處大量送出請求，再確認同一個帳號的額度沒有被用掉。
/// 用公開端點：不必通過登入檢查的請求也不能算在帳號上。
async fn assert_does_not_use_the_accounts_allowance(
    app: &axum::Router,
    revoked: &str,
    current: &str,
) {
    assert_eq!(
        call(app, HOME, "/api/me", Some(current)).await.status(),
        StatusCode::OK
    );
    for _ in 0..20 {
        assert_eq!(
            call(app, ELSEWHERE, PUBLIC, Some(revoked)).await.status(),
            StatusCode::OK
        );
    }
    assert_eq!(
        call(app, ELSEWHERE, "/api/me", Some(revoked))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(app, HOME, "/api/me", Some(current)).await.status(),
        StatusCode::OK
    );
}

/// 帳號額度只有幾個、來源 IP 的額度充足，才分得出請求算在哪一邊。
fn small_account_allowance(pool: PgPool) -> axum::Router {
    app(pool, |l| {
        l.ip_burst = 1000;
        l.user_burst = 10;
    })
}

async fn remembered_login(app: &axum::Router, sub: &str, email: &str) -> String {
    let cookie = login_as(app, sub, email).await;
    assert_eq!(
        call(app, ELSEWHERE, "/api/me", Some(&cookie))
            .await
            .status(),
        StatusCode::OK
    );
    cookie
}

#[sqlx::test]
async fn a_signed_out_session_no_longer_counts_against_the_account(pool: PgPool) {
    let app = small_account_allowance(pool);
    let old = remembered_login(&app, "sub-a", "a@example.com").await;
    let out = send(&app, json_req("POST", "/api/auth/logout", Some(&old), None)).await;
    assert_eq!(out.status(), StatusCode::NO_CONTENT);
    let new = login_as(&app, "sub-a", "a@example.com").await;
    assert_does_not_use_the_accounts_allowance(&app, &old, &new).await;
}

#[sqlx::test]
async fn sessions_revoked_by_a_password_reset_no_longer_count(pool: PgPool) {
    let app = small_account_allowance(pool);
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    let old = remembered_login(&app, "sub-a", "a@example.com").await;
    let reset = send(
        &app,
        json_req(
            "POST",
            "/api/admin/users/reset-password",
            Some(&admin),
            Some(json!({"email": "a@example.com"})),
        ),
    )
    .await;
    assert_eq!(reset.status(), StatusCode::OK);
    let new = login_as(&app, "sub-a", "a@example.com").await;
    assert_does_not_use_the_accounts_allowance(&app, &old, &new).await;
}

#[sqlx::test]
async fn changing_the_password_drops_the_other_sessions_but_keeps_this_one(pool: PgPool) {
    let app = small_account_allowance(pool);
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    let reset = send(
        &app,
        json_req(
            "POST",
            "/api/admin/users/reset-password",
            Some(&admin),
            Some(json!({"email": "a@example.com"})),
        ),
    )
    .await;
    let temporary = json_body(reset).await["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();
    let login = send(
        &app,
        json_req(
            "POST",
            "/api/auth/login",
            None,
            Some(json!({"account": "a@example.com", "password": temporary})),
        ),
    )
    .await;
    let current = session_cookie(&login).unwrap();
    let old = {
        let login = send(
            &app,
            json_req(
                "POST",
                "/api/auth/login",
                None,
                Some(json!({"account": "a@example.com", "password": temporary})),
            ),
        )
        .await;
        session_cookie(&login).unwrap()
    };
    assert_eq!(
        call(&app, ELSEWHERE, "/api/me", Some(&old)).await.status(),
        StatusCode::OK
    );
    let changed = send(
        &app,
        json_req(
            "POST",
            "/api/auth/change-password",
            Some(&current),
            Some(json!({
                "current_password": temporary,
                "new_password": "synthetic-password-1",
            })),
        ),
    )
    .await;
    assert_eq!(changed.status(), StatusCode::NO_CONTENT);
    assert_does_not_use_the_accounts_allowance(&app, &old, &current).await;
    assert_becomes_limited(&app, HOME, "/api/me", Some(&current)).await;
}

#[sqlx::test]
async fn sessions_revoked_by_disabling_the_account_no_longer_count(pool: PgPool) {
    let app = small_account_allowance(pool.clone());
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    let old = remembered_login(&app, "sub-a", "a@example.com").await;
    let id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = 'a@example.com'")
        .fetch_one(&pool)
        .await
        .unwrap();
    for disabled in [true, false] {
        let res = send(
            &app,
            json_req(
                "PUT",
                &format!("/api/admin/users/{id}/status"),
                Some(&admin),
                Some(json!({"disabled": disabled})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
    }
    let new = login_as(&app, "sub-a", "a@example.com").await;
    assert_does_not_use_the_accounts_allowance(&app, &old, &new).await;
}

/// 過期或直接從資料庫刪除的 session：第一個需要登入的請求被拒之後就不再算在帳號上。
#[sqlx::test]
async fn a_session_that_the_database_rejects_stops_counting(pool: PgPool) {
    let app = small_account_allowance(pool.clone());
    let old = remembered_login(&app, "sub-a", "a@example.com").await;
    sqlx::query("DELETE FROM sessions")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, ELSEWHERE, "/api/me", Some(&old)).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let new = login_as(&app, "sub-a", "a@example.com").await;
    assert_does_not_use_the_accounts_allowance(&app, &old, &new).await;
}

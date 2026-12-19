use crate::common;

use std::net::SocketAddr;

use axum::{body::Body, extract::ConnectInfo, http::StatusCode};
use common::*;
use serde_json::json;
use socrates_chat_backend::{
    auth::login_rate_limit::{DEFAULT_BURST, DEFAULT_REPLENISH},
    auth::store::MAX_EMAIL_LOGIN_FAILURES,
    client_ip::parse_cidrs,
};
use sqlx::PgPool;

async fn login_from(
    app: &axum::Router,
    peer: Option<&str>,
    forwarded_for: Option<&str>,
    email: &str,
    pw: &str,
) -> axum::http::Response<Body> {
    let mut req = json_req(
        "POST",
        "/api/auth/login",
        None,
        Some(json!({"email": email, "password": pw})),
    );
    if let Some(peer) = peer {
        let addr = SocketAddr::new(peer.parse().unwrap(), 40_000);
        req.extensions_mut().insert(ConnectInfo(addr));
    }
    if let Some(xff) = forwarded_for {
        req.headers_mut()
            .insert("x-forwarded-for", xff.parse().unwrap());
    }
    send(app, req).await
}

async fn account(app: &axum::Router, email: &str) -> String {
    let admin = login_as(app, "sub-admin", "admin@example.com").await;
    let res = send(
        app,
        json_req(
            "POST",
            "/api/admin/users/reset-password",
            Some(&admin),
            Some(json!({"email": email})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await["temporary_password"]
        .as_str()
        .unwrap()
        .to_string()
}

fn config_trusting(cidrs: &str) -> socrates_chat_backend::config::Config {
    let mut config = test_config();
    config.trusted_proxies = parse_cidrs(cidrs).unwrap();
    config
}

async fn fail(app: &axum::Router, peer: &str, xff: Option<&str>, email: &str, n: usize) {
    for i in 0..n {
        let res = login_from(app, Some(peer), xff, email, "nope-nope").await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "failure #{i}");
    }
}

fn status(res: &axum::http::Response<Body>) -> StatusCode {
    res.status()
}

#[sqlx::test]
async fn five_failures_from_the_same_ip_lock_that_email_there(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "student@example.com").await;
    fail(&app, "198.51.100.7", None, "student@example.com", 5).await;

    let res = login_from(
        &app,
        Some("198.51.100.7"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json_body(res).await["error"]["code"], "too_many_attempts");
}

#[sqlx::test]
async fn failures_from_another_ip_do_not_lock_the_real_user_out(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "admin2@example.com").await;
    fail(&app, "198.51.100.7", None, "admin2@example.com", 5).await;
    let locked = login_from(
        &app,
        Some("198.51.100.7"),
        None,
        "admin2@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&locked), StatusCode::TOO_MANY_REQUESTS);

    let ok = login_from(
        &app,
        Some("203.0.113.20"),
        None,
        "admin2@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);
}

#[sqlx::test]
async fn many_emails_failing_from_one_ip_do_not_lock_the_whole_ip(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "student@example.com").await;
    for i in 0..25 {
        let res = login_from(
            &app,
            Some("198.51.100.7"),
            None,
            &format!("other{i}@example.com"),
            "nope-nope",
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "email #{i}");
    }
    let ok = login_from(
        &app,
        Some("198.51.100.7"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);
}

#[sqlx::test]
async fn the_lock_expires(pool: PgPool) {
    let app = test_app(pool.clone());
    fail(&app, "198.51.100.7", None, "x@example.com", 5).await;
    sqlx::query("UPDATE login_failures SET locked_until = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();

    let res = login_from(
        &app,
        Some("198.51.100.7"),
        None,
        "x@example.com",
        "nope-nope",
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn success_clears_only_its_own_ip_counter(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "student@example.com").await;
    fail(&app, "198.51.100.7", None, "student@example.com", 4).await;
    fail(&app, "203.0.113.20", None, "student@example.com", 4).await;

    let ok = login_from(
        &app,
        Some("203.0.113.20"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);

    let fifth = login_from(
        &app,
        Some("198.51.100.7"),
        None,
        "student@example.com",
        "nope-nope",
    )
    .await;
    assert_eq!(status(&fifth), StatusCode::UNAUTHORIZED);
    let locked = login_from(
        &app,
        Some("198.51.100.7"),
        None,
        "student@example.com",
        "nope-nope",
    )
    .await;
    assert_eq!(status(&locked), StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn admin_reset_clears_the_lock_for_every_ip(pool: PgPool) {
    let app = test_app(pool);
    account(&app, "student@example.com").await;
    fail(&app, "198.51.100.7", None, "student@example.com", 5).await;
    fail(&app, "203.0.113.20", None, "student@example.com", 5).await;

    let new_temp = account(&app, "student@example.com").await;
    for peer in ["198.51.100.7", "203.0.113.20"] {
        let res = login_from(&app, Some(peer), None, "student@example.com", &new_temp).await;
        assert_eq!(status(&res), StatusCode::OK, "{peer}");
    }
}

#[sqlx::test]
async fn requests_without_ip_information_share_one_email_lock(pool: PgPool) {
    let app = test_app(pool);
    for i in 0..5 {
        let res = login_from(&app, None, None, "x@example.com", "nope-nope").await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "failure #{i}");
    }
    let res = login_from(&app, None, None, "x@example.com", "nope-nope").await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn forged_forwarded_for_from_an_untrusted_peer_does_not_dodge_the_lock(pool: PgPool) {
    let app = test_app(pool);
    for i in 0..5 {
        let xff = format!("10.9.9.{i}");
        let res = login_from(
            &app,
            Some("198.51.100.7"),
            Some(&xff),
            "x@example.com",
            "nope-nope",
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let res = login_from(
        &app,
        Some("198.51.100.7"),
        Some("10.9.9.99"),
        "x@example.com",
        "nope-nope",
    )
    .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn a_direct_client_cannot_borrow_the_proxy_trust(pool: PgPool) {
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config_trusting("127.0.0.0/8"));
    for i in 0..5 {
        let xff = format!("10.9.9.{i}");
        let res = login_from(
            &app,
            Some("198.51.100.7"),
            Some(&xff),
            "x@example.com",
            "nope-nope",
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let res = login_from(
        &app,
        Some("198.51.100.7"),
        Some("10.9.9.99"),
        "x@example.com",
        "nope-nope",
    )
    .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn behind_a_trusted_proxy_the_forwarded_client_is_the_lock_unit(pool: PgPool) {
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config_trusting("127.0.0.0/8"));
    let temp = account(&app, "student@example.com").await;
    fail(
        &app,
        "127.0.0.1",
        Some("203.0.113.9"),
        "student@example.com",
        5,
    )
    .await;

    let blocked = login_from(
        &app,
        Some("127.0.0.1"),
        Some("203.0.113.9"),
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&blocked), StatusCode::TOO_MANY_REQUESTS);
    let other = login_from(
        &app,
        Some("127.0.0.1"),
        Some("203.0.113.10"),
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&other), StatusCode::OK);
}

#[sqlx::test]
async fn behind_a_trusted_proxy_forged_left_entries_do_not_dodge_the_lock(pool: PgPool) {
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config_trusting("127.0.0.0/8"));
    for i in 0..5 {
        // 代理在最右邊追加真正的用戶端位址；左邊是用戶端自己塞的假資料
        let xff = format!("10.9.9.{i}, 203.0.113.9");
        let res = login_from(
            &app,
            Some("127.0.0.1"),
            Some(&xff),
            "x@example.com",
            "nope-nope",
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let res = login_from(
        &app,
        Some("127.0.0.1"),
        Some("10.9.9.99, 203.0.113.9"),
        "x@example.com",
        "nope-nope",
    )
    .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
}

async fn cheap_request(app: &axum::Router, peer: &str, xff: Option<&str>) -> StatusCode {
    let mut req = json_req("POST", "/api/auth/login", None, Some(json!({})));
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer.parse().unwrap(), 40_000)));
    if let Some(xff) = xff {
        req.headers_mut()
            .insert("x-forwarded-for", xff.parse().unwrap());
    }
    send(app, req).await.status()
}

#[sqlx::test]
async fn one_ip_flooding_the_login_endpoint_is_rate_limited(pool: PgPool) {
    let app = test_app(pool);
    for i in 0..DEFAULT_BURST {
        assert_ne!(
            cheap_request(&app, "198.51.100.7", None).await,
            StatusCode::TOO_MANY_REQUESTS,
            "request #{i}"
        );
    }
    let mut req = json_req("POST", "/api/auth/login", None, Some(json!({})));
    req.extensions_mut().insert(ConnectInfo(SocketAddr::new(
        "198.51.100.7".parse().unwrap(),
        40_000,
    )));
    let res = send(&app, req).await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json_body(res).await["error"]["code"], "too_many_attempts");

    assert_ne!(
        cheap_request(&app, "203.0.113.20", None).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[sqlx::test]
async fn burst_and_replenish_interval_come_from_the_config(pool: PgPool) {
    let mut config = test_config();
    config.login_rate_burst = 3;
    config.login_rate_replenish = std::time::Duration::from_secs(2);
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config);
    for i in 0..3 {
        assert_ne!(
            cheap_request(&app, "198.51.100.8", None).await,
            StatusCode::TOO_MANY_REQUESTS,
            "request #{i}"
        );
    }
    assert_eq!(
        cheap_request(&app, "198.51.100.8", None).await,
        StatusCode::TOO_MANY_REQUESTS,
        "burst of 3 is used up"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while cheap_request(&app, "198.51.100.8", None).await == StatusCode::TOO_MANY_REQUESTS {
        assert!(
            std::time::Instant::now() < deadline,
            "one request is replenished"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        cheap_request(&app, "198.51.100.8", None).await,
        StatusCode::TOO_MANY_REQUESTS,
        "only one"
    );
}

const WHOLE_CLASS_BEHIND_ONE_CAMPUS_NAT: u32 = 60;
const MIN_REPLENISH_SECS_AGAINST_ARGON2_FLOOD: u64 = 3;
const _: () = {
    assert!(DEFAULT_BURST >= WHOLE_CLASS_BEHIND_ONE_CAMPUS_NAT);
    assert!(DEFAULT_REPLENISH.as_secs() >= MIN_REPLENISH_SECS_AGAINST_ARGON2_FLOOD);
};

#[sqlx::test]
async fn the_rate_limit_is_per_forwarded_client_behind_a_trusted_proxy(pool: PgPool) {
    let app = test_app_with_config(pool, FakeAi::with(vec![]), config_trusting("127.0.0.0/8"));
    for _ in 0..DEFAULT_BURST {
        cheap_request(&app, "127.0.0.1", Some("203.0.113.9")).await;
    }
    assert_eq!(
        cheap_request(&app, "127.0.0.1", Some("203.0.113.9")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_ne!(
        cheap_request(&app, "127.0.0.1", Some("203.0.113.10")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

async fn fail_from_many_ips(app: &axum::Router, email: &str, n: i32) {
    for i in 0..n {
        let peer = format!("198.51.{}.{}", 100 + i / 200, 1 + i % 200);
        let res = login_from(app, Some(&peer), None, email, "nope-nope").await;
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "failure from ip #{i}"
        );
    }
}

#[sqlx::test]
async fn failures_spread_across_many_ips_eventually_lock_the_email_everywhere(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "student@example.com").await;
    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES).await;

    let res = login_from(
        &app,
        Some("203.0.113.77"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&res), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json_body(res).await["error"]["code"], "too_many_attempts");
}

#[sqlx::test]
async fn staying_below_the_email_cap_does_not_lock(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "student@example.com").await;
    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES - 1).await;

    let ok = login_from(
        &app,
        Some("203.0.113.77"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);
}

#[sqlx::test]
async fn a_successful_login_resets_the_email_total(pool: PgPool) {
    let app = test_app(pool);
    let temp = account(&app, "student@example.com").await;
    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES - 1).await;
    let ok = login_from(
        &app,
        Some("203.0.113.77"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);

    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES - 1).await;
    let again = login_from(
        &app,
        Some("203.0.113.78"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&again), StatusCode::OK);
}

#[sqlx::test]
async fn the_email_cap_only_affects_that_email(pool: PgPool) {
    let app = test_app(pool);
    let other = account(&app, "other@example.com").await;
    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES).await;

    let ok = login_from(
        &app,
        Some("203.0.113.77"),
        None,
        "other@example.com",
        &other,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);
}

#[sqlx::test]
async fn admin_reset_lifts_the_email_cap_lock(pool: PgPool) {
    let app = test_app(pool);
    account(&app, "student@example.com").await;
    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES).await;

    let new_temp = account(&app, "student@example.com").await;
    let ok = login_from(
        &app,
        Some("203.0.113.77"),
        None,
        "student@example.com",
        &new_temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);
}

#[sqlx::test]
async fn the_email_cap_lock_expires(pool: PgPool) {
    let app = test_app(pool.clone());
    let temp = account(&app, "student@example.com").await;
    fail_from_many_ips(&app, "student@example.com", MAX_EMAIL_LOGIN_FAILURES).await;
    sqlx::query("UPDATE login_failures SET locked_until = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();

    let ok = login_from(
        &app,
        Some("203.0.113.77"),
        None,
        "student@example.com",
        &temp,
    )
    .await;
    assert_eq!(status(&ok), StatusCode::OK);
}

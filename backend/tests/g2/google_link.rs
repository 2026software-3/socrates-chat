use std::sync::{Arc, LazyLock};

use crate::common;
use async_trait::async_trait;
use axum::{Router, body::Body, http::Request, http::Response, http::StatusCode};
use common::*;
use serde_json::json;
use socrates_chat_backend::{
    AppState,
    auth::identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
};
use sqlx::PgPool;

const STUDENT: &str = "11234567A";

/// 每次執行隨機產生的合成密碼，這裡的學生共用。
static PASSWORD: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());

fn wrong_password() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn emailless_student(app: &Router, a: &Actors, student_id: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/classrooms/{}/roster/import", a.classroom),
            Some(&a.teacher),
            Some(json!({"text": format!("連結測試,{student_id}")})),
        ),
    )
    .await;
    let temp = json_body(res).await["credentials"][0]["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();
    let res = send(
        app,
        json_req(
            "POST",
            "/api/auth/login",
            None,
            Some(json!({"account": student_id, "password": temp})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let temp_cookie = session_cookie(&res).unwrap();
    let new_password = PASSWORD.as_str();
    let changed = send(
        app,
        json_req(
            "POST",
            "/api/auth/change-password",
            Some(&temp_cookie),
            Some(json!({"current_password": temp, "new_password": new_password})),
        ),
    )
    .await;
    assert!(changed.status().is_success());
    sign_in(app, student_id).await
}

async fn sign_in(app: &Router, student_id: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/auth/login",
            None,
            Some(json!({"account": student_id, "password": PASSWORD.as_str()})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    session_cookie(&res).unwrap()
}

async fn confirmed(
    app: &Router,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    password: &str,
) -> Response<Body> {
    let body = json!({"current_password": password});
    send(app, json_req(method, path, cookie, Some(body))).await
}

async fn link(app: &Router, cookie: Option<&str>, password: &str) -> Response<Body> {
    confirmed(app, "POST", "/api/auth/google/link", cookie, password).await
}

async fn unlink(app: &Router, cookie: Option<&str>, password: &str) -> Response<Body> {
    confirmed(app, "DELETE", "/api/me/google-link", cookie, password).await
}

async fn start(app: &Router, cookie: &str) -> String {
    let res = link(app, Some(cookie), &PASSWORD).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let url = body["authorize_url"].as_str().unwrap();
    url.split("state=").nth(1).unwrap().to_string()
}

async fn finish(app: &Router, cookie: Option<&str>, code: &str, state: &str) -> Response<Body> {
    let mut b = Request::get(format!(
        "/api/auth/google/callback?code={code}&state={state}"
    ));
    if let Some(c) = cookie {
        b = b.header("cookie", c);
    }
    send(app, b.body(Body::empty()).unwrap()).await
}

async fn me(app: &Router, cookie: &str) -> serde_json::Value {
    json_body(send(app, get("/api/me", Some(cookie))).await).await
}

#[sqlx::test]
async fn only_a_signed_in_student_can_start_linking(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    assert_eq!(
        link(&app, None, &wrong_password()).await.status(),
        StatusCode::UNAUTHORIZED
    );
    for cookie in [&a.teacher, &a.admin] {
        assert_eq!(
            link(&app, Some(cookie), &wrong_password()).await.status(),
            StatusCode::FORBIDDEN
        );
    }
}

#[sqlx::test]
async fn a_verified_google_email_is_attached_and_google_login_returns_to_the_same_account(
    pool: PgPool,
) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let id = me(&app, &cookie).await["id"].clone();
    let state = start(&app, &cookie).await;
    let res = finish(&app, Some(&cookie), "ok:sub-link:Mine@Example.com", &state).await;
    assert_eq!(location(&res), format!("{APP_URL}/account?link=ok"));
    let after = me(&app, &cookie).await;
    assert_eq!(after["email"], "mine@example.com");
    let google = login_as(&app, "sub-link", "mine@example.com").await;
    assert_eq!(me(&app, &google).await["id"], id);
}

#[sqlx::test]
async fn an_unverified_google_email_is_not_attached(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let state = start(&app, &cookie).await;
    let res = finish(
        &app,
        Some(&cookie),
        "unverified:sub-x:x@example.com",
        &state,
    )
    .await;
    assert_eq!(
        location(&res),
        format!("{APP_URL}/account?link_error=email_not_verified")
    );
    assert_eq!(me(&app, &cookie).await["email"], json!(null));
}

#[sqlx::test]
async fn an_email_that_belongs_to_another_account_is_refused(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    for taken in [
        "student@example.com",
        "teacher@example.com",
        "admin@example.com",
    ] {
        let state = start(&app, &cookie).await;
        let res = finish(&app, Some(&cookie), &format!("ok:sub-t:{taken}"), &state).await;
        assert_eq!(
            location(&res),
            format!("{APP_URL}/account?link_error=email_in_use"),
            "{taken}"
        );
    }
    assert_eq!(me(&app, &cookie).await["email"], json!(null));
}

#[sqlx::test]
async fn a_google_account_already_bound_elsewhere_is_refused(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    login_as(&app, "sub-taken", "elsewhere@example.com").await;
    let state = start(&app, &cookie).await;
    let res = finish(
        &app,
        Some(&cookie),
        "ok:sub-taken:other@example.com",
        &state,
    )
    .await;
    assert_eq!(
        location(&res),
        format!("{APP_URL}/account?link_error=email_in_use")
    );
}

#[sqlx::test]
async fn the_callback_must_come_from_the_same_signed_in_student(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    for other in [None, Some(a.student.as_str())] {
        let state = start(&app, &cookie).await;
        let res = finish(&app, other, "ok:sub-y:y@example.com", &state).await;
        assert_eq!(
            location(&res),
            format!("{APP_URL}/account?link_error=invalid_state")
        );
    }
    assert_eq!(me(&app, &cookie).await["email"], json!(null));
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-y:y@example.com", &state).await;
    let again = finish(&app, Some(&cookie), "ok:sub-z:z@example.com", &state).await;
    assert!(location(&again).contains("error=invalid_state"));
    assert!(session_cookie(&again).is_none());
    assert_eq!(me(&app, &cookie).await["email"], "y@example.com");
}

#[sqlx::test]
async fn linking_again_replaces_the_email_and_the_old_google_account_no_longer_signs_in(
    pool: PgPool,
) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let id = me(&app, &cookie).await["id"].clone();
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-old:old@example.com", &state).await;
    let state = start(&app, &cookie).await;
    let res = finish(&app, Some(&cookie), "ok:sub-new:new@example.com", &state).await;
    assert!(location(&res).ends_with("/account?link=ok"));
    assert_eq!(me(&app, &cookie).await["email"], "new@example.com");
    let old = login_as(&app, "sub-old", "old@example.com").await;
    assert_ne!(me(&app, &old).await["id"], id);
    let new = login_as(&app, "sub-new", "new@example.com").await;
    assert_eq!(me(&app, &new).await["id"], id);
}

#[sqlx::test]
async fn unlinking_clears_the_email_and_the_student_id_still_signs_in(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-u:u@example.com", &state).await;
    let res = unlink(&app, Some(&cookie), &PASSWORD).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(me(&app, &cookie).await["email"], json!(null));
    assert_eq!(
        send(&app, get("/api/me", Some(&cookie))).await.status(),
        StatusCode::OK
    );
    for c in [&a.teacher, &a.admin] {
        let res = unlink(&app, Some(c), &PASSWORD).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
    assert_eq!(
        unlink(&app, None, &PASSWORD).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test]
async fn linking_and_unlinking_are_audited_by_account_id_only(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let id = me(&app, &cookie).await["id"].as_str().unwrap().to_owned();
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-a:audited@example.com", &state).await;
    let other = emailless_student(&app, &a, "11234567B").await;
    let started = json_body(link(&app, Some(&other), &PASSWORD).await).await;
    let state = started["authorize_url"]
        .as_str()
        .unwrap()
        .split("state=")
        .nth(1)
        .unwrap();
    let refused = finish(&app, Some(&other), "ok:sub-a:audited@example.com", state).await;
    assert!(location(&refused).contains("link_error=email_in_use"));
    let res = unlink(&app, Some(&cookie), &PASSWORD).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT action, actor_id::text, target_email FROM audit_logs
         WHERE action IN ('link_google', 'unlink_google') ORDER BY created_at, id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let expected = |action: &str| (action.to_owned(), id.clone(), id.clone());
    assert_eq!(rows, [expected("link_google"), expected("unlink_google")]);
}

/// Google 暫時連不上的身分供應者。
struct UnreachableIdentity;

#[async_trait]
impl IdentityProvider for UnreachableIdentity {
    async fn start(&self) -> Result<AuthRequest, IdentityError> {
        Err(IdentityError)
    }

    async fn finish(&self, _: &str, _: &str, _: &str) -> Result<Identity, IdentityError> {
        Err(IdentityError)
    }
}

#[sqlx::test]
async fn when_google_is_unreachable_the_browser_is_sent_back_with_an_error(pool: PgPool) {
    let seeding = test_app(pool.clone());
    let a = seed_actors(&seeding).await;
    let cookie = emailless_student(&seeding, &a, STUDENT).await;
    let down = socrates_chat_backend::app(AppState::new(
        pool,
        test_config(),
        Arc::new(UnreachableIdentity),
        FakeAi::with(vec![]),
    ));

    let res = send(&down, get("/api/auth/google/login", None)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&res),
        format!("{APP_URL}/login?error=login_failed")
    );

    let res = link(&down, Some(&cookie), &PASSWORD).await;
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(json_body(res).await["error"]["code"], "google_unavailable");
}

async fn reset(app: &Router, admin: &str, body: serde_json::Value) -> Response<Body> {
    let path = "/api/admin/users/reset-password";
    send(app, json_req("POST", path, Some(admin), Some(body))).await
}

async fn signed_in(app: &Router, cookie: &str) -> bool {
    send(app, get("/api/me", Some(cookie))).await.status() == StatusCode::OK
}

#[sqlx::test]
async fn linking_and_unlinking_need_the_current_password_and_lock_after_repeated_mistakes(
    pool: PgPool,
) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-p:p@example.com", &state).await;

    for attempt in 0..5 {
        let res = if attempt % 2 == 0 {
            link(&app, Some(&cookie), &wrong_password()).await
        } else {
            unlink(&app, Some(&cookie), &wrong_password()).await
        };
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            json_body(res).await["error"]["code"],
            "invalid_current_password"
        );
    }
    for res in [
        link(&app, Some(&cookie), &PASSWORD).await,
        unlink(&app, Some(&cookie), &PASSWORD).await,
    ] {
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    }
    assert_eq!(me(&app, &cookie).await["email"], "p@example.com");
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_login_states WHERE link_user_id IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending, 0);
}

#[sqlx::test]
async fn a_correct_password_clears_earlier_mistakes(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    for _ in 0..2 {
        for _ in 0..4 {
            let res = link(&app, Some(&cookie), &wrong_password()).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }
        start(&app, &cookie).await;
    }
}

#[sqlx::test]
async fn a_link_can_only_be_finished_in_the_session_that_confirmed_it(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let other_device = sign_in(&app, STUDENT).await;
    let state = start(&app, &cookie).await;
    let res = finish(&app, Some(&other_device), "ok:sub-s:s@example.com", &state).await;
    assert_eq!(
        location(&res),
        format!("{APP_URL}/account?link_error=invalid_state")
    );
    assert_eq!(me(&app, &cookie).await["email"], json!(null));
}

#[sqlx::test]
async fn a_pending_link_ends_with_the_session_when_the_password_is_reset(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let state = start(&app, &cookie).await;
    let res = reset(&app, &a.admin, json!({"student_number": STUDENT})).await;
    assert_eq!(res.status(), StatusCode::OK);
    finish(&app, Some(&cookie), "ok:sub-r:r@example.com", &state).await;
    let email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE student_id = $1")
        .bind(STUDENT)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(email, None);
}

#[sqlx::test]
async fn linking_and_unlinking_sign_out_the_other_devices(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let other_device = sign_in(&app, STUDENT).await;
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-d:d@example.com", &state).await;
    assert!(!signed_in(&app, &other_device).await);
    assert!(signed_in(&app, &cookie).await);

    let google = login_as(&app, "sub-d", "d@example.com").await;
    let res = unlink(&app, Some(&cookie), &PASSWORD).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(!signed_in(&app, &google).await);
    assert!(signed_in(&app, &cookie).await);
}

#[sqlx::test]
async fn an_admin_reset_keeps_the_google_link_unless_asked_to_remove_it(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let cookie = emailless_student(&app, &a, STUDENT).await;
    let id = me(&app, &cookie).await["id"].clone();
    let state = start(&app, &cookie).await;
    finish(&app, Some(&cookie), "ok:sub-k:k@example.com", &state).await;

    let res = reset(&app, &a.admin, json!({"email": "k@example.com"})).await;
    assert_eq!(json_body(res).await["email"], "k@example.com");
    let google = login_as(&app, "sub-k", "k@example.com").await;
    assert_eq!(me(&app, &google).await["id"], id);

    let body = json!({"student_number": STUDENT, "unlink_google": true});
    let res = reset(&app, &a.admin, body).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["email"], json!(null));
    let google = login_as(&app, "sub-k", "k@example.com").await;
    assert_ne!(me(&app, &google).await["id"], id);
    let targets: Vec<String> =
        sqlx::query_scalar("SELECT target_email FROM audit_logs WHERE action = 'unlink_google'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(targets, [id.as_str().unwrap()]);
}

#[sqlx::test]
async fn removing_the_google_link_is_only_for_accounts_with_a_student_number(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let body = json!({"email": "teacher@example.com", "unlink_google": true});
    let res = reset(&app, &a.admin, body).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(res).await["error"]["code"], "not_a_student");
    assert!(signed_in(&app, &a.teacher).await);
}

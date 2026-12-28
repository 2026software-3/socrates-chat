use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::*;
use sqlx::PgPool;

#[sqlx::test]
async fn login_redirects_to_google_and_stores_state(pool: PgPool) {
    let app = test_app(pool.clone());
    let res = send(&app, get("/api/auth/google/login", None)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(location(&res).starts_with("https://idp.test/authorize"));
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM oauth_login_states")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test]
async fn callback_creates_session_with_secure_cookie(pool: PgPool) {
    let app = test_app(pool.clone());
    let (state, bound) = start_google_login(&app).await;

    let res = google_callback(&app, Some(&bound), "ok:sub-1:Alice@Example.com", &state).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), APP_URL);
    let set_cookie = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with("sid="))
        .unwrap();
    for attr in ["HttpOnly", "Secure", "SameSite=Lax", "Path=/"] {
        assert!(set_cookie.contains(attr), "missing {attr}: {set_cookie}");
    }

    let token = set_cookie
        .strip_prefix("sid=")
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert!(token.len() >= 43, "256-bit token expected");
    let (email,): (String,) = sqlx::query_as("SELECT email FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(email, "alice@example.com");
}

#[sqlx::test]
async fn first_login_uses_accept_language_but_later_logins_keep_the_saved_preference(pool: PgPool) {
    let app = test_app(pool.clone());
    let (state, bound) = start_google_login(&app).await;
    let first = Request::get(format!(
        "/api/auth/google/callback?code=ok:sub-lang:lang@example.com&state={state}"
    ))
    .header(header::COOKIE, &bound)
    .header(header::ACCEPT_LANGUAGE, "fr-FR, es-MX;q=0.9, en;q=0.8")
    .body(Body::empty())
    .unwrap();
    let cookie = session_cookie(&send(&app, first).await).unwrap();
    let me = json_body(send(&app, get("/api/me", Some(&cookie))).await).await;
    assert_eq!(me["language"], "es");

    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&cookie),
            Some(serde_json::json!({"language": "en"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let (state, bound) = start_google_login(&app).await;
    let later = Request::get(format!(
        "/api/auth/google/callback?code=ok:sub-lang:lang@example.com&state={state}"
    ))
    .header(header::COOKIE, &bound)
    .header(header::ACCEPT_LANGUAGE, "zh-TW")
    .body(Body::empty())
    .unwrap();
    let cookie = session_cookie(&send(&app, later).await).unwrap();
    let me = json_body(send(&app, get("/api/me", Some(&cookie))).await).await;
    assert_eq!(me["language"], "en");
}

#[sqlx::test]
async fn callback_with_unknown_state_is_rejected_without_session(pool: PgPool) {
    let app = test_app(pool.clone());
    let res = send(
        &app,
        get(
            "/api/auth/google/callback?code=ok:sub-1:a@example.com&state=nope",
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&res),
        format!("{APP_URL}/login?error=invalid_state")
    );
    assert!(session_cookie(&res).is_none());
}

#[sqlx::test]
async fn state_is_single_use(pool: PgPool) {
    let app = test_app(pool);
    let (state, bound) = start_google_login(&app).await;
    let first = google_callback(&app, Some(&bound), "ok:sub-1:a@example.com", &state).await;
    assert!(session_cookie(&first).is_some());
    let second = google_callback(&app, Some(&bound), "ok:sub-1:a@example.com", &state).await;
    assert!(session_cookie(&second).is_none());
    assert_eq!(
        location(&second),
        format!("{APP_URL}/login?error=invalid_state")
    );
}

/// state 要綁定發起登入的瀏覽器（RFC 6749 §10.12）：攔下別人的 callback 網址
/// 傳給受害者時，受害者不能被登入成攻擊者的帳號（登入 CSRF）。
#[sqlx::test]
async fn login_binds_the_state_to_this_browser_with_a_short_lived_cookie(pool: PgPool) {
    let app = test_app(pool);
    let res = send(&app, get("/api/auth/google/login", None)).await;
    let state = location(&res).split("state=").nth(1).unwrap().to_string();
    let cookie = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with("oauth_state="))
        .expect("login should bind the state to this browser");
    assert!(
        cookie.starts_with(&format!("oauth_state={state};")),
        "{cookie}"
    );
    for attr in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/api/auth/google/callback;",
        "Max-Age=600",
    ] {
        assert!(cookie.contains(attr), "missing {attr}: {cookie}");
    }
}

#[sqlx::test]
async fn a_callback_from_another_browser_is_rejected_without_session(pool: PgPool) {
    let app = test_app(pool.clone());
    // 攻擊者自己開始登入、攔下 callback 網址
    let (attacker_state, _) = start_google_login(&app).await;
    let (other_state, _) = start_google_login(&app).await;
    // 受害者的瀏覽器：沒有綁定 cookie，或帶著自己另一次登入的 cookie
    let (_, victim_cookie) = start_google_login(&app).await;

    for (cookie, state) in [
        (None, &attacker_state),
        (Some(victim_cookie.as_str()), &other_state),
    ] {
        let res = google_callback(&app, cookie, "ok:sub-attacker:x@example.com", state).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            location(&res),
            format!("{APP_URL}/login?error=invalid_state")
        );
        assert!(session_cookie(&res).is_none());
    }
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

fn cleared_state_cookie(res: &axum::http::Response<Body>) -> Option<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with("oauth_state="))
        .map(str::to_owned)
}

#[sqlx::test]
async fn the_callback_clears_the_state_cookie_it_belongs_to(pool: PgPool) {
    let app = test_app(pool);
    let (state, bound) = start_google_login(&app).await;
    let ok = google_callback(&app, Some(&bound), "ok:sub-1:a@example.com", &state).await;
    // 使用者在 Google 取消，callback 失敗也一樣清掉
    let (state, bound) = start_google_login(&app).await;
    let cancelled = send(
        &app,
        get(
            &format!("/api/auth/google/callback?error=access_denied&state={state}"),
            Some(&bound),
        ),
    )
    .await;
    for res in [ok, cancelled] {
        let cleared = cleared_state_cookie(&res).expect("callback should clear the state cookie");
        assert!(cleared.starts_with("oauth_state=;"), "{cleared}");
        assert!(cleared.contains("Max-Age=0"), "{cleared}");
        assert!(
            cleared.contains("Path=/api/auth/google/callback;"),
            "{cleared}"
        );
    }
}

/// 別的網站把人導到 `callback?state=亂填` 時，不能順手清掉進行中那次登入的 cookie。
#[sqlx::test]
async fn a_callback_for_another_state_keeps_the_pending_login(pool: PgPool) {
    let app = test_app(pool);
    let (state, bound) = start_google_login(&app).await;
    let junk = google_callback(&app, Some(&bound), "ok:sub-1:a@example.com", "junk").await;
    assert!(cleared_state_cookie(&junk).is_none());
    assert_eq!(
        location(&junk),
        format!("{APP_URL}/login?error=invalid_state")
    );
    let res = google_callback(&app, Some(&bound), "ok:sub-1:a@example.com", &state).await;
    assert!(session_cookie(&res).is_some());
}

/// HTTP/2 可能把 cookie 拆成好幾個 `Cookie` header（RFC 9113 §8.2.3）。
#[sqlx::test]
async fn the_state_cookie_is_found_in_any_cookie_header(pool: PgPool) {
    let app = test_app(pool);
    let (state, bound) = start_google_login(&app).await;
    let req = Request::get(format!(
        "/api/auth/google/callback?code=ok:sub-1:a@example.com&state={state}"
    ))
    .header(header::COOKIE, "theme=dark")
    .header(header::COOKIE, &bound)
    .body(Body::empty())
    .unwrap();
    let res = send(&app, req).await;
    assert!(session_cookie(&res).is_some());
}

/// 從別名網域（或 localhost／127.0.0.1 混用）開始登入時，cookie 會設在 callback 收不到的主機上，
/// 所以先導到 `GOOGLE_REDIRECT_URL` 的主機再開始。
#[sqlx::test]
async fn login_from_another_host_restarts_on_the_callback_host(pool: PgPool) {
    let app = test_app(pool.clone());
    let from_alias = |query: &str| {
        Request::get(format!("/api/auth/google/login{query}"))
            .header(header::HOST, "old-alias.test")
            .body(Body::empty())
            .unwrap()
    };
    let res = send(&app, from_alias("")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&res),
        format!("{APP_URL}/api/auth/google/login?canonical=1")
    );
    assert!(set_cookie(&res, "oauth_state").is_none());
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM oauth_login_states")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);

    // 已經導過一次就直接開始（代理改寫 Host 時不會無限導向）
    let res = send(&app, from_alias("?canonical=1")).await;
    assert!(location(&res).starts_with("https://idp.test/authorize"));
    assert!(set_cookie(&res, "oauth_state").is_some());

    // 本來就在 callback 的主機（連接埠與大小寫不影響）：直接開始
    let res = send(
        &app,
        Request::get("/api/auth/google/login")
            .header(header::HOST, "App.Test:443")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(location(&res).starts_with("https://idp.test/authorize"));
}

#[sqlx::test]
async fn unverified_email_is_rejected(pool: PgPool) {
    let app = test_app(pool.clone());
    let (state, bound) = start_google_login(&app).await;
    let res = google_callback(&app, Some(&bound), "unverified:sub-1:a@example.com", &state).await;
    assert_eq!(
        location(&res),
        format!("{APP_URL}/login?error=email_not_verified")
    );
    assert!(session_cookie(&res).is_none());
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test]
async fn failed_token_exchange_is_rejected(pool: PgPool) {
    let app = test_app(pool);
    let (state, bound) = start_google_login(&app).await;
    let res = google_callback(&app, Some(&bound), "garbage", &state).await;
    assert_eq!(
        location(&res),
        format!("{APP_URL}/login?error=login_failed")
    );
    assert!(session_cookie(&res).is_none());
}

#[sqlx::test]
async fn user_cancelling_consent_redirects_with_error(pool: PgPool) {
    let app = test_app(pool);
    let res = send(
        &app,
        get(
            "/api/auth/google/callback?error=access_denied&state=x",
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&res),
        format!("{APP_URL}/login?error=access_denied")
    );
    assert!(session_cookie(&res).is_none());
}

#[sqlx::test]
async fn me_requires_login(pool: PgPool) {
    let app = test_app(pool);
    let res = send(&app, get("/api/me", None)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let body = json_body(res).await;
    assert_eq!(body["error"]["code"], "unauthorized");
    assert!(body["error"]["request_id"].as_str().unwrap().len() > 8);

    let res = send(&app, get("/api/me", Some("sid=not-a-real-token"))).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn me_returns_profile_for_logged_in_user(pool: PgPool) {
    let app = test_app(pool);
    let cookie = login_as(&app, "sub-1", "alice@example.com").await;
    let res = send(&app, get("/api/me", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["email"], "alice@example.com");
    assert_eq!(body["display_name"], "User sub-1");
    assert_eq!(body["is_admin"], false);
}

#[sqlx::test]
async fn admin_email_becomes_admin_on_first_login(pool: PgPool) {
    let app = test_app(pool);
    let cookie = login_as(&app, "sub-a", "Admin@Example.com").await;
    let body = json_body(send(&app, get("/api/me", Some(&cookie))).await).await;
    assert_eq!(body["is_admin"], true);
}

#[sqlx::test]
async fn idle_session_expires_after_seven_days(pool: PgPool) {
    let app = test_app(pool.clone());
    let cookie = login_as(&app, "sub-1", "alice@example.com").await;
    sqlx::query("UPDATE sessions SET last_seen_at = now() - interval '8 days'")
        .execute(&pool)
        .await
        .unwrap();
    let res = send(&app, get("/api/me", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn logout_deletes_session_and_clears_cookie(pool: PgPool) {
    let app = test_app(pool.clone());
    let cookie = login_as(&app, "sub-1", "alice@example.com").await;
    let res = send(
        &app,
        json_req("POST", "/api/auth/logout", Some(&cookie), None),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cleared = res.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cleared.contains("Max-Age=0"));
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    let res = send(&app, get("/api/me", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn cross_site_post_is_rejected(pool: PgPool) {
    let app = test_app(pool.clone());
    let cookie = login_as(&app, "sub-1", "alice@example.com").await;

    let evil = Request::post("/api/auth/logout")
        .header(header::COOKIE, &cookie)
        .header(header::ORIGIN, "https://evil.test")
        .body(Body::empty())
        .unwrap();
    let res = send(&app, evil).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(res).await["error"]["code"], "csrf");

    let no_origin = Request::post("/api/auth/logout")
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, no_origin).await.status(), StatusCode::FORBIDDEN);

    let res = send(&app, get("/api/me", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test]
async fn abandoned_login_states_are_purged_on_next_login(pool: PgPool) {
    let app = test_app(pool.clone());
    send(&app, get("/api/auth/google/login", None)).await;
    sqlx::query("UPDATE oauth_login_states SET created_at = now() - interval '11 minutes'")
        .execute(&pool)
        .await
        .unwrap();
    send(&app, get("/api/auth/google/login", None)).await;
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM oauth_login_states")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1, "只剩剛建立的那一筆");
}

fn pick_preferred_language(value: &str) -> &'static str {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(header::ACCEPT_LANGUAGE, value.parse().unwrap());
    socrates_chat_backend::auth::preferred_language(&headers)
}

#[test]
fn accept_language_picks_the_highest_q_supported_language() {
    assert_eq!(pick_preferred_language("en, es"), "en");
    assert_eq!(
        pick_preferred_language("fr-FR, es-MX;q=0.9, en;q=0.8"),
        "es"
    );
    assert_eq!(pick_preferred_language("en;q=0.1, es;q=0.9"), "es");
    assert_eq!(pick_preferred_language("en; q=0.2, zh-TW; q=0.7"), "zh-TW");
    assert_eq!(pick_preferred_language("zh-TW"), "zh-TW");
}

#[test]
fn accept_language_ignores_languages_the_browser_refuses() {
    assert_eq!(pick_preferred_language("es;q=0, en"), "en");
    assert_eq!(pick_preferred_language("en;q=0.000, es;q=0.1"), "es");
    assert_eq!(pick_preferred_language("es;q=0"), "zh-TW");
    assert_eq!(pick_preferred_language("fr, *;q=0.5"), "zh-TW");
}

mod google_oidc_discovery_and_jwks {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use std::time::Duration;

    use axum::{
        Json, Router,
        http::StatusCode,
        routing::{get, post},
    };
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use openidconnect::core::{CoreJwsSigningAlgorithm, CoreRsaPrivateSigningKey};
    use openidconnect::{JsonWebKeyId, PrivateSigningKey};
    use serde_json::json;
    use socrates_chat_backend::auth::identity::{
        DISCOVERY_COOLDOWN, GoogleIdentity, Identity, IdentityError, IdentityProvider,
    };

    fn new_key(kid: &str) -> (String, Arc<CoreRsaPrivateSigningKey>) {
        use rsa::pkcs1::{EncodeRsaPrivateKey, LineEnding};

        let pem = rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048)
            .unwrap()
            .to_pkcs1_pem(LineEnding::LF)
            .unwrap();
        let key =
            CoreRsaPrivateSigningKey::from_pem(&pem, Some(JsonWebKeyId::new(kid.to_string())))
                .unwrap();
        (kid.to_string(), Arc::new(key))
    }

    type Key = Arc<Mutex<Option<(String, Arc<CoreRsaPrivateSigningKey>)>>>;

    /// 本機假 issuer：`up` 為 false 時 discovery 回 503；`hits`、`token_hits` 記錄被打幾次。
    /// JWKS 公開 `published`，token 端點用 `signer` 簽 ID token。
    struct Issuer {
        url: String,
        /// 假 ID token 帶的 nonce；登入時要用同一個值。
        nonce: String,
        up: Arc<AtomicBool>,
        hits: Arc<AtomicUsize>,
        token_hits: Arc<AtomicUsize>,
        published: Key,
        signer: Key,
    }

    impl Issuer {
        fn rotate_to(&self, kid: &str) {
            let key = new_key(kid);
            *self.published.lock().unwrap() = Some(key.clone());
            *self.signer.lock().unwrap() = Some(key);
        }

        fn sign_with_unpublished(&self, kid: &str) {
            *self.signer.lock().unwrap() = Some(new_key(kid));
        }
    }

    fn id_token(issuer: &str, nonce: &str, kid: &str, key: &CoreRsaPrivateSigningKey) -> String {
        let header = json!({"alg": "RS256", "kid": kid}).to_string();
        let claims = json!({
            "iss": issuer,
            "sub": "synthetic-subject",
            "aud": "synthetic-client-id",
            "exp": 9_999_999_999u64,
            "iat": 1_700_000_000u64,
            "nonce": nonce,
            "email": "rotation@example.com",
            "email_verified": true
        })
        .to_string();
        let message = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(claims)
        );
        let signature = key
            .sign(
                &CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
                message.as_bytes(),
            )
            .unwrap();
        format!("{message}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    async fn fake_issuer(up: bool) -> Issuer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let up = Arc::new(AtomicBool::new(up));
        let hits = Arc::new(AtomicUsize::new(0));
        let metadata = json!({
            "issuer": url,
            "authorization_endpoint": format!("{url}/auth"),
            "token_endpoint": format!("{url}/token"),
            "jwks_uri": format!("{url}/jwks"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256"]
        });
        let (is_up, count) = (up.clone(), hits.clone());
        let token_hits = Arc::new(AtomicUsize::new(0));
        let published = Key::default();
        let signer = Key::default();
        let (jwks_key, token_key) = (published.clone(), signer.clone());
        let (token_count, token_issuer) = (token_hits.clone(), url.clone());
        let nonce = format!("synthetic-nonce-{}", uuid::Uuid::new_v4());
        let token_nonce = nonce.clone();
        let app = Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || {
                    count.fetch_add(1, Ordering::SeqCst);
                    let ok = is_up.load(Ordering::SeqCst);
                    let metadata = metadata.clone();
                    async move {
                        if ok {
                            Ok(Json(metadata))
                        } else {
                            Err(StatusCode::SERVICE_UNAVAILABLE)
                        }
                    }
                }),
            )
            .route(
                "/jwks",
                get(move || {
                    let keys: Vec<_> = jwks_key
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(_, key)| key.as_verification_key())
                        .collect();
                    async move { Json(json!({"keys": keys})) }
                }),
            )
            .route(
                "/token",
                post(move || {
                    token_count.fetch_add(1, Ordering::SeqCst);
                    let (kid, key) = token_key.lock().unwrap().clone().unwrap();
                    let id_token = id_token(&token_issuer, &token_nonce, &kid, &key);
                    async move {
                        Json(json!({
                            "access_token": "synthetic-access-token",
                            "token_type": "Bearer",
                            "id_token": id_token
                        }))
                    }
                }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Issuer {
            url,
            nonce,
            up,
            hits,
            token_hits,
            published,
            signer,
        }
    }

    fn provider(issuer: &Issuer, cooldown: Duration) -> GoogleIdentity {
        GoogleIdentity::new(
            "synthetic-client-id",
            "synthetic-client-secret",
            "https://app.test/api/auth/google/callback",
        )
        .unwrap()
        .with_test_issuer(&issuer.url, cooldown)
        .unwrap()
    }

    async fn finish(google: &GoogleIdentity, issuer: &Issuer) -> Result<Identity, IdentityError> {
        google
            .finish("synthetic-code", &issuer.nonce, "verifier")
            .await
    }

    #[tokio::test]
    async fn discovery_is_not_attempted_until_first_use_and_is_then_cached() {
        let issuer = fake_issuer(true).await;
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 0);

        let first = google.start().await.unwrap();
        assert!(first.url.starts_with(&format!("{}/auth?", issuer.url)));
        google.start().await.unwrap();
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn discovery_failure_is_retried_once_the_issuer_recovers() {
        let issuer = fake_issuer(false).await;
        let google = provider(&issuer, Duration::ZERO);
        assert!(google.start().await.is_err());
        assert!(finish(&google, &issuer).await.is_err());

        issuer.up.store(true, Ordering::SeqCst);
        assert!(google.start().await.is_ok());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn logins_during_the_cooldown_fail_without_calling_the_issuer_again() {
        let issuer = fake_issuer(false).await;
        let google = provider(&issuer, Duration::from_secs(3600));
        let (a, b, c) = tokio::join!(google.start(), google.start(), google.start());
        assert!(a.is_err() && b.is_err() && c.is_err());

        issuer.up.store(true, Ordering::SeqCst);
        assert!(google.start().await.is_err());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn rotated_signing_keys_are_refetched_without_exchanging_the_code_again() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        finish(&google, &issuer).await.unwrap();

        issuer.rotate_to("key-b");
        let identity = finish(&google, &issuer).await.unwrap();
        assert_eq!(identity.sub, "synthetic-subject");
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 2);
        assert_eq!(issuer.token_hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn concurrent_logins_after_a_rotation_refetch_once() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        finish(&google, &issuer).await.unwrap();

        issuer.rotate_to("key-b");
        let (a, b, c) = tokio::join!(
            finish(&google, &issuer),
            finish(&google, &issuer),
            finish(&google, &issuer)
        );
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_signature_no_published_key_matches_is_rejected_after_one_refetch() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, DISCOVERY_COOLDOWN);
        google.start().await.unwrap();

        issuer.sign_with_unpublished("key-x");
        assert!(finish(&google, &issuer).await.is_err());
        assert_eq!(issuer.hits.load(Ordering::SeqCst), 2);
        assert_eq!(issuer.token_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_refetch_keeps_the_cached_keys_and_is_retried_later() {
        let issuer = fake_issuer(true).await;
        issuer.rotate_to("key-a");
        let google = provider(&issuer, Duration::ZERO);
        finish(&google, &issuer).await.unwrap();

        issuer.rotate_to("key-b");
        issuer.up.store(false, Ordering::SeqCst);
        assert!(finish(&google, &issuer).await.is_err());
        assert!(google.start().await.is_ok());

        issuer.up.store(true, Ordering::SeqCst);
        assert!(finish(&google, &issuer).await.is_ok());
    }
}

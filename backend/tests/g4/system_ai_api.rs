use crate::common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{
    AppState,
    ai::providers::{
        KeyCheck, KeyVerifier, ListUnavailable, ModelCheckError, ModelLister, ModelVerifier,
        Provider,
    },
    app,
    off_topic::Method,
    system_ai::key_store,
    teacher_keys::crypto::KeyCipher,
};
use sqlx::PgPool;

const ENC: &str = "k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
const KEY_A: &str = "sk-synthetic-AAAA-1111-2222-3333-aaaa";
const KEY_B: &str = "sk-synthetic-BBBB-1111-2222-3333-bbbb";
const KEY_NEW: &str = "sk-synthetic-NNNN-1111-2222-3333-nnnn";
const TEACHER_KEY: &str = "sk-synthetic-TTTT-1111-2222-3333-tttt";

#[derive(Default)]
struct Fake {
    key_result: Mutex<Option<KeyCheck>>,
    model_failure: Mutex<Option<ModelCheckError>>,
    model_calls: Mutex<Vec<(String, String, String)>>,
    lists: Mutex<std::collections::HashMap<String, Vec<String>>>,
    list_calls: Mutex<Vec<String>>,
}

#[async_trait]
impl ModelLister for Fake {
    async fn list_models(&self, _: &Provider, key: &str) -> Result<Vec<String>, ListUnavailable> {
        self.list_calls.lock().unwrap().push(key.into());
        self.lists
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or(ListUnavailable)
    }
}

#[async_trait]
impl KeyVerifier for Fake {
    async fn verify_key(&self, _: &Provider, _: &str) -> KeyCheck {
        self.key_result.lock().unwrap().unwrap_or(KeyCheck::Usable)
    }
}

#[async_trait]
impl ModelVerifier for Fake {
    async fn verify_model(
        &self,
        p: &Provider,
        model: &str,
        key: &str,
    ) -> Result<(), ModelCheckError> {
        self.model_calls
            .lock()
            .unwrap()
            .push((p.id.into(), model.into(), key.into()));
        match *self.model_failure.lock().unwrap() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn verify_off_topic_model(
        &self,
        p: &Provider,
        model: &str,
        key: &str,
    ) -> Result<Method, ModelCheckError> {
        self.verify_model(p, model, key).await?;
        Ok(if model.contains("decision") {
            Method::Decisions
        } else {
            Method::Json
        })
    }
}

fn build(pool: PgPool, with_cipher: bool, fake: Arc<Fake>) -> Router {
    register_fixture_pool(&pool);
    let mut config = test_config();
    if with_cipher {
        config.teacher_key_cipher = Some(Arc::new(KeyCipher::parse(ENC).unwrap()));
        config.classroom_ai_routing = true;
    }
    app(
        AppState::new(pool, config, Arc::new(FakeIdentity), FakeAi::with(vec![]))
            .with_key_verifier(fake.clone())
            .with_model_lister(fake.clone())
            .with_model_verifier(fake),
    )
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = send(app, json_req(method, path, cookie, body)).await;
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or("")
}

const BASE: &str = "/api/admin/system-ai";

async fn add(app: &Router, cookie: &str, provider: &str, key: &str) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("{BASE}/keys"),
        Some(cookie),
        Some(json!({"provider": provider, "key": key})),
    )
    .await
}

async fn audit_actions(pool: &PgPool) -> Vec<(String, String)> {
    sqlx::query_as("SELECT action, target_email FROM audit_logs WHERE action LIKE 'system_%' ORDER BY created_at, id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn admin_adds_replaces_tests_and_deletes_system_keys_without_leaking_them(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    let (s, item) = add(&app, &a.admin, "openai", KEY_A).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        (
            item["provider"].as_str(),
            item["mask"].as_str(),
            item["status"].as_str()
        ),
        (Some("openai"), Some("…aaaa"), Some("ok"))
    );
    let id = item["id"].as_str().unwrap().to_owned();
    let (_, o) = call(&app, "GET", BASE, Some(&a.admin), None).await;
    assert_eq!(o["source"], "host_file");
    assert_eq!(o["keys"].as_array().unwrap().len(), 1);
    assert!(!format!("{item}{o}").contains(KEY_A));
    let stored: String = sqlx::query_scalar("SELECT t::text FROM system_api_keys t")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!stored.contains(KEY_A));

    sqlx::query("UPDATE system_api_keys SET status = 'invalid', status_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    let (s, r) = call(
        &app,
        "PUT",
        &format!("{BASE}/keys/{id}"),
        Some(&a.admin),
        Some(json!({"key": KEY_B})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (r["id"].as_str(), r["mask"].as_str(), r["status"].as_str()),
        (Some(id.as_str()), Some("…bbbb"), Some("ok"))
    );

    sqlx::query("UPDATE system_api_keys SET status = 'rate_limited', status_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    *fake.key_result.lock().unwrap() = Some(KeyCheck::ConnectionFailed);
    let (_, t) = call(
        &app,
        "POST",
        &format!("{BASE}/keys/{id}/test"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!(t["result"], "connection_failed");
    let status: String = sqlx::query_scalar("SELECT status FROM system_api_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "rate_limited");
    *fake.key_result.lock().unwrap() = Some(KeyCheck::Usable);
    let (_, t) = call(
        &app,
        "POST",
        &format!("{BASE}/keys/{id}/test"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!(t["result"], "usable");
    let status: String = sqlx::query_scalar("SELECT status FROM system_api_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "ok");

    let (s, _) = call(
        &app,
        "DELETE",
        &format!("{BASE}/keys/{id}"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, e) = call(
        &app,
        "DELETE",
        &format!("{BASE}/keys/{id}"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!((s, code(&e)), (StatusCode::NOT_FOUND, "not_found"));
    assert_eq!(
        audit_actions(&pool).await,
        vec![
            ("system_key_added".into(), "openai".into()),
            ("system_key_replaced".into(), "openai".into()),
            ("system_key_deleted".into(), "openai".into()),
        ]
    );
}

#[sqlx::test]
async fn validation_and_duplicates_cover_teacher_keys_too(pool: PgPool) {
    let app = build(pool.clone(), true, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    let (s, e) = add(&app, &a.admin, "ollama", KEY_A).await;
    assert_eq!((s, code(&e)), (StatusCode::BAD_REQUEST, "invalid_provider"));
    for bad in ["", "has space", &"x".repeat(513)] {
        let (s, e) = add(&app, &a.admin, "openai", bad).await;
        assert_eq!(
            (s, code(&e)),
            (StatusCode::BAD_REQUEST, "invalid_key"),
            "{bad:?}"
        );
    }
    assert_eq!(
        add(&app, &a.admin, "openai", KEY_A).await.0,
        StatusCode::CREATED
    );
    let (s, e) = add(&app, &a.admin, "anthropic", KEY_A).await;
    assert_eq!((s, code(&e)), (StatusCode::CONFLICT, "key_already_exists"));
    call(
        &app,
        "POST",
        "/api/teacher/keys",
        Some(&a.teacher),
        Some(json!({"provider":"openai","key":TEACHER_KEY})),
    )
    .await;
    let (s, e) = add(&app, &a.admin, "openai", TEACHER_KEY).await;
    assert_eq!((s, code(&e)), (StatusCode::CONFLICT, "key_already_exists"));
    for p in [
        format!("{BASE}/keys/00000000-0000-0000-0000-000000000000/test"),
        format!("{BASE}/keys/not-a-uuid/test"),
    ] {
        assert_eq!(
            call(&app, "POST", &p, Some(&a.admin), None).await.0,
            StatusCode::NOT_FOUND
        );
    }
}

/// 兩個請求同時把不同項目換成同一把 key：先查重複時看不到對方未提交的更新，由資料庫的唯一限制擋下。
#[sqlx::test]
async fn replacing_with_a_key_another_request_is_saving_is_a_conflict(pool: PgPool) {
    let app = build(pool.clone(), true, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    let (_, first) = add(&app, &a.admin, "openai", KEY_A).await;
    let (_, second) = add(&app, &a.admin, "openai", KEY_B).await;
    let id = |item: &Value| item["id"].as_str().unwrap().to_owned();
    let cipher = KeyCipher::parse(ENC).unwrap();
    let mut other = pool.begin().await.unwrap();
    key_store::replace(&mut other, &cipher, id(&first).parse().unwrap(), KEY_NEW)
        .await
        .unwrap()
        .unwrap();

    let path = format!("{BASE}/keys/{}", id(&second));
    let request = call(
        &app,
        "PUT",
        &path,
        Some(&a.admin),
        Some(json!({"key": KEY_NEW})),
    );
    let release = async {
        wait_until_blocked_on_lock(&pool).await;
        other.commit().await.unwrap();
    };
    let ((s, e), ()) = tokio::join!(request, release);
    assert_eq!((s, code(&e)), (StatusCode::CONFLICT, "key_already_exists"));
}

#[sqlx::test]
async fn model_is_verified_with_a_system_key_before_it_is_saved_and_can_be_cleared(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    let put = |model: &str| json!({"provider": "openai", "model": model});
    let (s, e) = call(
        &app,
        "PUT",
        &format!("{BASE}/model"),
        Some(&a.admin),
        Some(put("gpt-x")),
    )
    .await;
    assert_eq!(
        (s, code(&e)),
        (StatusCode::BAD_REQUEST, "no_key_for_provider")
    );
    add(&app, &a.admin, "openai", KEY_A).await;
    *fake.model_failure.lock().unwrap() = Some(ModelCheckError::ModelNotFound);
    let (s, e) = call(
        &app,
        "PUT",
        &format!("{BASE}/model"),
        Some(&a.admin),
        Some(put("nope")),
    )
    .await;
    assert_eq!((s, code(&e)), (StatusCode::BAD_REQUEST, "model_not_found"));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM system_ai_settings")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    *fake.model_failure.lock().unwrap() = None;
    let (s, o) = call(
        &app,
        "PUT",
        &format!("{BASE}/model"),
        Some(&a.admin),
        Some(put("  gpt-x  ")),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (o["source"].as_str(), o["setting"]["model"].as_str()),
        (Some("database"), Some("gpt-x"))
    );
    assert_eq!(
        fake.model_calls.lock().unwrap().last().cloned(),
        Some(("openai".into(), "gpt-x".into(), KEY_A.into()))
    );
    for bad in [
        json!({"provider":"nope","model":"m"}),
        json!({"provider":"openai","model":" "}),
        json!({"provider":"openai","model":"x".repeat(201)}),
    ] {
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("{BASE}/model"),
                Some(&a.admin),
                Some(bad)
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (s, o) = call(
        &app,
        "DELETE",
        &format!("{BASE}/model"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!(
        (s, o["source"].as_str(), o["keys"].as_array().map(Vec::len)),
        (StatusCode::OK, Some("host_file"), Some(1))
    );
    assert_eq!(
        audit_actions(&pool)
            .await
            .iter()
            .map(|(a, _)| a.as_str())
            .collect::<Vec<_>>(),
        [
            "system_key_added",
            "system_ai_model_set",
            "system_ai_model_cleared"
        ]
    );
}

#[sqlx::test]
async fn only_admins_can_manage_system_ai(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    let (_, item) = add(&app, &a.admin, "openai", KEY_A).await;
    let id = item["id"].as_str().unwrap();
    let calls: Vec<(&str, String, Option<Value>)> = vec![
        ("GET", BASE.into(), None),
        (
            "PUT",
            format!("{BASE}/model"),
            Some(json!({"provider":"openai","model":"m"})),
        ),
        ("DELETE", format!("{BASE}/model"), None),
        (
            "POST",
            format!("{BASE}/keys"),
            Some(json!({"provider":"openai","key":KEY_B})),
        ),
        (
            "PUT",
            format!("{BASE}/keys/{id}"),
            Some(json!({"key": KEY_B})),
        ),
        ("DELETE", format!("{BASE}/keys/{id}"), None),
        ("POST", format!("{BASE}/keys/{id}/test"), None),
    ];
    for (m, p, b) in &calls {
        let (s, e) = call(&app, m, p, None, b.clone()).await;
        assert_eq!(
            (s, code(&e)),
            (StatusCode::UNAUTHORIZED, "unauthorized"),
            "{m} {p}"
        );
        for cookie in [&a.teacher, &a.student, &a.outsider] {
            assert_eq!(
                call(&app, m, p, Some(cookie), b.clone()).await.0,
                StatusCode::FORBIDDEN,
                "{m} {p}"
            );
        }
    }
    assert!(fake.model_calls.lock().unwrap().is_empty());
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM system_api_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let (s, _) = call(
        &app,
        "DELETE",
        &format!("/api/admin/teacher-keys/{id}"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, mine) = call(&app, "GET", "/api/teacher/keys", Some(&a.teacher), None).await;
    assert_eq!(mine.as_array().unwrap().len(), 0);
}

#[sqlx::test]
async fn csrf_origin_is_required(pool: PgPool) {
    let app = build(pool.clone(), true, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    let req = axum::http::Request::builder()
        .method("POST")
        .uri(format!("{BASE}/keys"))
        .header(axum::http::header::COOKIE, a.admin.clone())
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({"provider":"openai","key":KEY_A}).to_string(),
        ))
        .unwrap();
    assert_eq!(send(&app, req).await.status(), StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn without_an_encryption_key_keys_cannot_be_added(pool: PgPool) {
    let app = build(pool, false, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    let (s, e) = add(&app, &a.admin, "openai", KEY_A).await;
    assert_eq!(
        (s, code(&e)),
        (StatusCode::SERVICE_UNAVAILABLE, "teacher_keys_unavailable")
    );
    let (s, o) = call(&app, "GET", BASE, Some(&a.admin), None).await;
    assert_eq!(
        (
            s,
            o["encryption_configured"].as_bool(),
            o["routing_enabled"].as_bool()
        ),
        (StatusCode::OK, Some(false), Some(false))
    );
}

#[sqlx::test]
async fn model_suggestions_come_from_the_system_keys_only(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    fake.lists
        .lock()
        .unwrap()
        .insert(KEY_A.into(), vec!["gpt-b".into(), "gpt-a".into()]);
    fake.lists
        .lock()
        .unwrap()
        .insert(TEACHER_KEY.into(), vec!["teacher-only".into()]);
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    let url = format!("{BASE}/models?provider=openai");
    call(
        &app,
        "POST",
        "/api/teacher/keys",
        Some(&a.teacher),
        Some(json!({"provider":"openai","key":TEACHER_KEY})),
    )
    .await;
    let (s, v) = call(&app, "GET", &url, Some(&a.admin), None).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("no_key")));
    assert!(fake.list_calls.lock().unwrap().is_empty());
    add(&app, &a.admin, "openai", KEY_A).await;
    let (_, v) = call(&app, "GET", &url, Some(&a.admin), None).await;
    assert_eq!(v["status"], "ok");
    assert_eq!(v["models"], json!(["gpt-b", "gpt-a"]));
    assert_eq!(*fake.list_calls.lock().unwrap(), vec![KEY_A.to_owned()]);
    fake.lists.lock().unwrap().clear();
    let (s, v) = call(&app, "GET", &url, Some(&a.admin), None).await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("unavailable"))
    );
    let status: String = sqlx::query_scalar("SELECT status FROM system_api_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "ok");
    let (s, e) = call(
        &app,
        "GET",
        &format!("{BASE}/models?provider=nope"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!((s, code(&e)), (StatusCode::BAD_REQUEST, "invalid_provider"));
    assert_eq!(
        call(&app, "GET", &url, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    for cookie in [&a.teacher, &a.student, &a.outsider] {
        assert_eq!(
            call(&app, "GET", &url, Some(cookie), None).await.0,
            StatusCode::FORBIDDEN
        );
    }
}

#[sqlx::test]
async fn system_usage_is_listed_by_model_for_admins_only(pool: PgPool) {
    let app = build(pool.clone(), true, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    let (_, item) = add(&app, &a.admin, "openai", KEY_A).await;
    let id: uuid::Uuid = item["id"].as_str().unwrap().parse().unwrap();
    let url = format!("{BASE}/usage");
    let (s, v) = call(&app, "GET", &url, Some(&a.admin), None).await;
    assert_eq!(
        (s, v["range"].as_str(), v["totals"]["requests"].as_i64()),
        (StatusCode::OK, Some("7d"), Some(0))
    );
    for (model, tokens) in [
        ("gpt-a", Some((10, 5))),
        ("gpt-a", Some((1, 1))),
        ("gpt-b", None),
    ] {
        socrates_chat_backend::system_ai::key_store::record_usage(
            &pool, id, "openai", model, tokens,
        )
        .await
        .unwrap();
    }
    let (_, v) = call(
        &app,
        "GET",
        &format!("{url}?range=all"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!(
        v["totals"],
        json!({"requests": 3, "input_tokens": 11, "output_tokens": 6, "unreported_requests": 1})
    );
    assert_eq!(
        v["items"][0],
        json!({"provider":"openai","model":"gpt-a","requests":2,"input_tokens":11,"output_tokens":6,"unreported_requests":0})
    );
    assert_eq!(v["items"][1]["model"], "gpt-b");
    let (s, e) = call(
        &app,
        "GET",
        &format!("{url}?range=bad"),
        Some(&a.admin),
        None,
    )
    .await;
    assert_eq!((s, code(&e)), (StatusCode::BAD_REQUEST, "invalid_range"));
    assert_eq!(
        call(&app, "GET", &url, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    for cookie in [&a.teacher, &a.student, &a.outsider] {
        assert_eq!(
            call(&app, "GET", &url, Some(cookie), None).await.0,
            StatusCode::FORBIDDEN
        );
    }
}

async fn put_model(app: &Router, cookie: &str, body: Value) -> (StatusCode, Value) {
    call(
        app,
        "PUT",
        &format!("{BASE}/model"),
        Some(cookie),
        Some(body),
    )
    .await
}

#[sqlx::test]
async fn admin_sets_ordered_fallbacks_across_providers_and_each_one_is_verified(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    add(&app, &a.admin, "openai", KEY_A).await;
    add(&app, &a.admin, "deepseek", KEY_B).await;
    let body = json!({
        "provider": "openai", "model": "gpt-x",
        "fallbacks": [
            {"provider": "deepseek", "model": "  ds-1  "},
            {"provider": "openai", "model": "gpt-y"}
        ]
    });
    let (s, o) = put_model(&app, &a.admin, body).await;
    assert_eq!(s, StatusCode::OK, "{o}");
    assert_eq!(o["source"], "database");
    assert_eq!(
        o["setting"]["fallbacks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (
                f["provider"].as_str().unwrap(),
                f["model"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [("deepseek", "ds-1"), ("openai", "gpt-y")]
    );
    let mut calls = fake.model_calls.lock().unwrap().clone();
    calls.sort();
    assert_eq!(
        calls,
        [
            ("deepseek".into(), "ds-1".into(), KEY_B.into()),
            ("openai".into(), "gpt-x".into(), KEY_A.into()),
            ("openai".into(), "gpt-y".into(), KEY_A.into()),
        ]
    );
    let (s, o) = put_model(
        &app,
        &a.admin,
        json!({"provider": "openai", "model": "gpt-x"}),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(o["setting"]["fallbacks"], json!([]));
    put_model(
        &app,
        &a.admin,
        json!({"provider": "openai", "model": "gpt-x", "fallbacks": [{"provider": "deepseek", "model": "ds-1"}]}),
    )
    .await;
    call(
        &app,
        "DELETE",
        &format!("{BASE}/model"),
        Some(&a.admin),
        None,
    )
    .await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM system_ai_fallbacks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test]
async fn fallback_errors_name_which_entry_failed_and_nothing_is_saved(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    add(&app, &a.admin, "openai", KEY_A).await;
    let with =
        |fallbacks: Value| json!({"provider": "openai", "model": "gpt-x", "fallbacks": fallbacks});
    let (s, e) = put_model(
        &app,
        &a.admin,
        with(
            json!([{"provider": "openai", "model": "ok"}, {"provider": "deepseek", "model": "ds"}]),
        ),
    )
    .await;
    assert_eq!(
        (s, code(&e)),
        (StatusCode::BAD_REQUEST, "no_key_for_provider")
    );
    assert_eq!(e["error"]["target"], "fallback_2");
    let four: Vec<Value> = (0..4)
        .map(|i| json!({"provider": "openai", "model": format!("m{i}")}))
        .collect();
    let (s, e) = put_model(&app, &a.admin, with(Value::Array(four))).await;
    assert_eq!(
        (s, code(&e)),
        (StatusCode::BAD_REQUEST, "too_many_fallbacks")
    );
    let (_, e) = put_model(
        &app,
        &a.admin,
        with(json!([{"provider": "nope", "model": "m"}])),
    )
    .await;
    assert_eq!(
        (code(&e), e["error"]["target"].as_str()),
        ("invalid_provider", Some("fallback_1"))
    );
    let (_, e) = put_model(
        &app,
        &a.admin,
        with(json!([{"provider": "openai", "model": " "}])),
    )
    .await;
    assert_eq!(
        (code(&e), e["error"]["target"].as_str()),
        ("invalid_model", Some("fallback_1"))
    );
    *fake.model_failure.lock().unwrap() = Some(ModelCheckError::ModelNotFound);
    let (s, e) = put_model(
        &app,
        &a.admin,
        with(json!([{"provider": "openai", "model": "nope"}])),
    )
    .await;
    assert_eq!((s, code(&e)), (StatusCode::BAD_REQUEST, "model_not_found"));
    assert_eq!(e["error"]["target"], "primary");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM system_ai_settings")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

const OFF_TOPIC: &str = "/api/admin/system-ai/off-topic-model";

#[sqlx::test]
async fn admin_chooses_any_provider_and_model_for_the_off_topic_check(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    let put = async |provider: &str, model: &str| {
        let body = json!({"provider": provider, "model": model});
        call(&app, "PUT", OFF_TOPIC, Some(&a.admin), Some(body)).await
    };
    let (s, r) = put("gemini", "gemini-decision-2").await;
    assert_eq!(
        (s, code(&r)),
        (StatusCode::BAD_REQUEST, "no_key_for_provider")
    );
    let (s, r) = put("nope", "x").await;
    assert_eq!((s, code(&r)), (StatusCode::BAD_REQUEST, "invalid_provider"));

    add(&app, &a.admin, "gemini", KEY_A).await;
    add(&app, &a.admin, "openai", KEY_B).await;
    let (s, r) = put("gemini", " gemini-decision-2 ").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["off_topic_enabled"], false);
    assert_eq!(
        r["off_topic_model"],
        json!({"provider": "gemini", "provider_name": "Google Gemini", "model": "gemini-decision-2", "method": "decisions", "fallbacks": []})
    );
    let (_, r) = put("openai", "gpt-small").await;
    assert_eq!(r["off_topic_model"]["method"], "json");
    assert_eq!(
        *fake.model_calls.lock().unwrap(),
        [
            ("gemini".into(), "gemini-decision-2".into(), KEY_A.into()),
            ("openai".into(), "gpt-small".into(), KEY_B.into())
        ]
    );

    // 驗證沒過就保留原設定
    *fake.model_failure.lock().unwrap() = Some(ModelCheckError::ModelNotFound);
    let (s, r) = put("gemini", "missing").await;
    assert_eq!((s, code(&r)), (StatusCode::BAD_REQUEST, "model_not_found"));
    let (_, r) = call(&app, "GET", BASE, Some(&a.admin), None).await;
    assert_eq!(r["off_topic_model"]["model"], "gpt-small");
    assert_eq!(r["setting"], Value::Null);

    for _ in 0..2 {
        let (s, r) = call(&app, "DELETE", OFF_TOPIC, Some(&a.admin), None).await;
        assert_eq!((s, &r["off_topic_model"]), (StatusCode::OK, &Value::Null));
    }
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action || ':' || target_email FROM audit_logs WHERE action LIKE 'off_topic_%' ORDER BY created_at, id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        actions,
        [
            "off_topic_model_set:gemini",
            "off_topic_model_set:openai",
            "off_topic_model_cleared:openai"
        ]
    );
}

#[sqlx::test]
async fn only_admins_can_choose_the_off_topic_model(pool: PgPool) {
    let app = build(pool, true, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    for method in ["PUT", "DELETE"] {
        let body = (method == "PUT").then(|| json!({"provider": "gemini", "model": "m"}));
        let (s, _) = call(&app, method, OFF_TOPIC, None, body.clone()).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        for cookie in [&a.student, &a.teacher] {
            let (s, _) = call(&app, method, OFF_TOPIC, Some(cookie), body.clone()).await;
            assert_eq!(s, StatusCode::FORBIDDEN);
        }
    }
}

#[sqlx::test]
async fn off_topic_fallbacks_are_verified_ordered_and_replaced_as_a_whole(pool: PgPool) {
    let fake = Arc::new(Fake::default());
    let app = build(pool.clone(), true, fake.clone());
    let a = seed_actors(&app).await;
    add(&app, &a.admin, "gemini", KEY_A).await;
    add(&app, &a.admin, "openai", KEY_B).await;
    let put = async |fallbacks: Value| {
        let body =
            json!({"provider": "gemini", "model": "gemini-decision-2", "fallbacks": fallbacks});
        call(&app, "PUT", OFF_TOPIC, Some(&a.admin), Some(body)).await
    };
    let saved = json!([
        {"provider": "openai", "provider_name": "OpenAI", "model": "gpt-small", "method": "json"},
        {"provider": "gemini", "provider_name": "Google Gemini", "model": "gemini-decision-1", "method": "decisions"}
    ]);
    let (s, r) = put(json!([
        {"provider": "openai", "model": " gpt-small "},
        {"provider": "gemini", "model": "gemini-decision-1"}
    ]))
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["off_topic_model"]["model"], "gemini-decision-2");
    assert_eq!(r["off_topic_model"]["fallbacks"], saved);
    assert_eq!(fake.model_calls.lock().unwrap().len(), 3);

    // 任何一個有問題都不儲存，並指出是哪一個
    let x = json!({"provider": "openai", "model": "x"});
    let (s, r) = put(json!([x, x, x, x])).await;
    assert_eq!(
        (s, code(&r)),
        (StatusCode::BAD_REQUEST, "too_many_fallbacks")
    );
    let (s, r) = put(json!([x, {"provider": "deepseek", "model": "ds"}])).await;
    assert_eq!(
        (s, code(&r)),
        (StatusCode::BAD_REQUEST, "no_key_for_provider")
    );
    assert_eq!(r["error"]["target"], "fallback_2");
    let (_, r) = call(&app, "GET", BASE, Some(&a.admin), None).await;
    assert_eq!(r["off_topic_model"]["fallbacks"], saved);

    let (_, r) = put(json!([])).await;
    assert_eq!(r["off_topic_model"]["fallbacks"], json!([]));
    put(json!([x])).await;
    let (_, r) = call(&app, "DELETE", OFF_TOPIC, Some(&a.admin), None).await;
    assert_eq!(r["off_topic_model"], Value::Null);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM off_topic_fallbacks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test]
async fn search_keys_are_masked_role_scoped_and_not_chat_providers(pool: PgPool) {
    let app = build(pool.clone(), true, Arc::new(Fake::default()));
    let a = seed_actors(&app).await;
    let (s, system) = add(&app, &a.admin, "brave_search", KEY_A).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(system["provider_name"], "Brave Search");
    let body = json!({"provider":"google_books","key":TEACHER_KEY});
    for cookie in [None, Some(a.student.as_str()), Some(a.outsider.as_str())] {
        let (s, _) = call(
            &app,
            "POST",
            "/api/teacher/keys",
            cookie,
            Some(body.clone()),
        )
        .await;
        assert!(matches!(
            s,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ));
    }
    let (s, teacher) = call(
        &app,
        "POST",
        "/api/teacher/keys",
        Some(&a.teacher),
        Some(body),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, mine) = call(&app, "GET", "/api/teacher/keys", Some(&a.teacher), None).await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    assert_eq!(mine[0]["provider"], "google_books");
    assert!(!format!("{teacher}{mine}").contains(TEACHER_KEY));
    assert!(!system.to_string().contains(KEY_A));
    let (s, _) = call(
        &app,
        "GET",
        "/api/teacher/keys/models?provider=google_books",
        Some(&a.teacher),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let path = format!("/api/teacher/keys/{}/test", system["id"].as_str().unwrap());
    let (s, _) = call(&app, "POST", &path, Some(&a.teacher), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

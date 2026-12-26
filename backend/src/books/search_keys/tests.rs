use super::*;
use crate::teacher_keys::crypto::KeyCipher;
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use serde_json::json;

fn cipher() -> KeyCipher {
    KeyCipher::parse("k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=").unwrap()
}

async fn teacher(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query("INSERT INTO teachers(email) VALUES($1)")
        .bind(email)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query_scalar("INSERT INTO users(email) VALUES($1) RETURNING id")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn classroom_owner_then_system_then_env_and_no_cross_teacher_usage(pool: PgPool) {
    let cipher = cipher();
    let owner = teacher(&pool, "owner@example.org").await;
    let other = teacher(&pool, "other@example.org").await;
    let classroom = sqlx::query_scalar(
        "INSERT INTO classrooms(name,created_by) VALUES('synthetic',$1) RETURNING id",
    )
    .bind(owner)
    .fetch_one(&pool)
    .await
    .unwrap();
    store::add(&pool, &cipher, owner, GOOGLE, "owner")
        .await
        .unwrap();
    store::add(&pool, &cipher, other, GOOGLE, "other")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, GOOGLE, "system")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, BRAVE, "brave")
        .await
        .unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let app = Router::new().fallback(get(move |uri: axum::http::Uri, h: HeaderMap| {
        assert_eq!(uri.path(), "/");
        let id = h
            .get("x-goog-api-key")
            .or_else(|| h.get("x-subscription-token"))
            .unwrap()
            .to_str()
            .unwrap();
        seen.lock().unwrap().push(id.to_owned());
        let code = match id {
            "owner" => StatusCode::UNAUTHORIZED,
            "system" => StatusCode::TOO_MANY_REQUESTS,
            "env" | "brave" => StatusCode::OK,
            _ => panic!("wrong key"),
        };
        async move { (code, Json(json!({"totalItems":0,"web":{"results":[]}}))) }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let rotations = Rotations::default();
    let plan = Plan::resolve(&pool, &cipher, &rotations, None, Some(classroom)).await;
    let http = reqwest::Client::new();
    plan.run(async {
        lookup(http.get(&url), GOOGLE, "search", Some("env"), None)
            .await
            .unwrap();
        lookup(http.get(&url), GOOGLE, "detail", Some("env"), None)
            .await
            .unwrap();
        lookup(http.get(&url), BRAVE, "search", Some("unused"), None)
            .await
            .unwrap();
    })
    .await;
    assert_eq!(
        *calls.lock().unwrap(),
        ["owner", "system", "env", "env", "brave"]
    );
    let rows: Vec<(Uuid, i64)> =
        sqlx::query_as("SELECT classroom_id,requests FROM teacher_key_usage")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [(classroom, 1)]);
    let counts: i64 = sqlx::query_scalar("SELECT sum(requests)::bigint FROM system_ai_usage")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(counts, 2);
    let next = Plan::resolve(&pool, &cipher, &rotations, None, Some(classroom)).await;
    assert!(!next.has(GOOGLE));
    assert!(next.has(BRAVE));
    server.abort();
}

#[sqlx::test]
async fn rotating_manual_search_has_no_classroom_and_personal_uses_system(pool: PgPool) {
    let cipher = cipher();
    let owner = teacher(&pool, "manual@example.org").await;
    for secret in ["first", "second"] {
        store::add(&pool, &cipher, owner, GOOGLE, secret)
            .await
            .unwrap();
    }
    key_store::add(&pool, &cipher, owner, GOOGLE, "system")
        .await
        .unwrap();
    let rotations = Rotations::default();
    for expected in ["first", "second", "first"] {
        let plan = Plan::resolve(&pool, &cipher, &rotations, Some(owner), None).await;
        plan.run(async {
            let choices = attempts(GOOGLE, true);
            assert_eq!(choices[0].secret(), expected);
            choices[0].finish("search", Some(KeyStatus::Ok), None).await;
        })
        .await;
    }
    let rows: Vec<i64> = sqlx::query_scalar(
        "SELECT requests FROM teacher_key_usage WHERE classroom_id IS NULL ORDER BY requests",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, [1, 2]);
    let personal = Plan::resolve(&pool, &cipher, &rotations, None, None).await;
    personal
        .run(async {
            assert!(attempts(GOOGLE, true).is_empty());
            assert_eq!(attempts(GOOGLE, false)[0].secret(), "system");
        })
        .await;
    assert!(!available(GOOGLE));
}

#[sqlx::test]
async fn shared_import_uses_system_google_only(pool: PgPool) {
    struct SharedSource;
    #[async_trait::async_trait]
    impl crate::books::sources::BookSource for SharedSource {
        async fn search(
            &self,
            _: &str,
        ) -> Result<Vec<crate::books::sources::BookCandidate>, crate::books::sources::BookSourceError>
        {
            assert!(attempts(GOOGLE, true).is_empty());
            assert_eq!(attempts(GOOGLE, false)[0].secret(), "shared");
            Ok(vec![])
        }
    }
    let cipher = cipher();
    let owner = teacher(&pool, "import@example.org").await;
    store::add(&pool, &cipher, owner, GOOGLE, "teacher")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, GOOGLE, "shared")
        .await
        .unwrap();
    let report = crate::books::import::import_shared_csv(
        &pool,
        "title\nSynthetic import\n",
        &SharedSource,
        Some(&cipher),
    )
    .await
    .unwrap();
    assert_eq!(report.added, 1);
}

#[sqlx::test]
async fn cooling_brave_keys_still_reach_the_openai_fallback(pool: PgPool) {
    let cipher = cipher();
    let owner = teacher(&pool, "cooldown@example.org").await;
    let classroom = sqlx::query_scalar(
        "INSERT INTO classrooms(name,created_by) VALUES('synthetic',$1) RETURNING id",
    )
    .bind(owner)
    .fetch_one(&pool)
    .await
    .unwrap();
    let rotations = Rotations::default();
    let load = || Plan::resolve(&pool, &cipher, &rotations, None, Some(classroom));
    let config = SearchFallback {
        enabled: true,
        backup: None,
        openai: Some(("synthetic-model".into(), "synthetic-key".into())),
    };

    // Keys for another service do not turn on web lookup.
    key_store::add(&pool, &cipher, owner, GOOGLE, "google")
        .await
        .unwrap();
    assert!(load().await.web_search(&config).is_none());

    store::add(&pool, &cipher, owner, BRAVE, "owner")
        .await
        .unwrap();
    key_store::add(&pool, &cipher, owner, BRAVE, "system")
        .await
        .unwrap();
    load()
        .await
        .run(async {
            for teacher in [true, false] {
                let keys = attempts(BRAVE, teacher);
                assert_eq!(keys.len(), 1);
                keys[0]
                    .finish("search", Some(KeyStatus::QuotaExhausted), None)
                    .await;
            }
        })
        .await;

    let plan = load().await;
    assert!(!plan.has(BRAVE));
    let (search, fallback) = plan
        .web_search(&config)
        .expect("cooling keys must not turn off web lookup");
    assert!(fallback.is_some());
    // No usable key: Brave fails before sending, which hands over to the fallback.
    plan.run(async {
        assert!(attempts(BRAVE, true).is_empty());
        assert!(attempts(BRAVE, false).is_empty());
        assert!(search.search("Synthetic Author", "en").await.is_err());
    })
    .await;

    let off = SearchFallback {
        enabled: false,
        ..config
    };
    assert!(load().await.web_search(&off).is_none());
}

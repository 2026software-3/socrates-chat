use crate::common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

async fn active(app: &Router, cookie: Option<&str>) -> (StatusCode, Value) {
    let res = send(app, get("/api/ai-jobs/active", cookie)).await;
    (res.status(), json_body(res).await)
}

fn ids(body: &Value) -> Vec<String> {
    body["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap().to_string())
        .collect()
}

async fn fixture(pool: &PgPool) -> (Router, Actors, Uuid) {
    let mut config = test_config();
    config.summary_translation_retry_secs = std::num::NonZeroU32::new(60);
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let a = seed_actors(&app).await;
    let conv: Uuid = start_conversation(&app, &a).await.parse().unwrap();
    (app, a, conv)
}

async fn exec(pool: &PgPool, sql: &'static str, conv: Uuid) {
    sqlx::query(sql).bind(conv).execute(pool).await.unwrap();
}

#[sqlx::test]
async fn requires_login(pool: PgPool) {
    let app = test_app(pool);
    let res = send(&app, get("/api/ai-jobs/active", None)).await;
    assert_json_error(res, StatusCode::UNAUTHORIZED, "unauthorized").await;
}

#[sqlx::test]
async fn lists_own_pending_work_with_ids_only(pool: PgPool) {
    let (app, a, conv) = fixture(&pool).await;
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status) VALUES ($1, 'pending')",
        conv,
    )
    .await;
    exec(
        &pool,
        "UPDATE conversations SET generating_since = now() WHERE id = $1",
        conv,
    )
    .await;

    let (status, body) = active(&app, Some(&a.student)).await;
    assert_eq!(status, StatusCode::OK);
    let mut got = ids(&body);
    got.sort();
    assert_eq!(
        got,
        vec![format!("reply:{conv}"), format!("summary:{conv}")]
    );
    let job = body["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["kind"] == "summary")
        .unwrap();
    assert_eq!(job["status"], "pending");
    assert_eq!(job["label_key"], "jobs.summary");
    assert_eq!(job["scope"]["conversation_id"], conv.to_string());
    assert_eq!(job["retryable"], false);
    assert!(job["finished_at"].is_null());
    let mut keys: Vec<_> = job.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "finished_at",
            "id",
            "kind",
            "label_key",
            "retryable",
            "scope",
            "started_at",
            "status"
        ]
    );
    assert_eq!(job["scope"].as_object().unwrap().len(), 1);
}

#[sqlx::test]
async fn never_shows_other_peoples_work(pool: PgPool) {
    let (app, a, conv) = fixture(&pool).await;
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status) VALUES ($1, 'pending')",
        conv,
    )
    .await;
    exec(
        &pool,
        "UPDATE conversations SET generating_since = now() WHERE id = $1",
        conv,
    )
    .await;
    for cookie in [&a.outsider, &a.teacher, &a.admin] {
        let (status, body) = active(&app, Some(cookie)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(ids(&body).is_empty(), "{body}");
    }
}

#[sqlx::test]
async fn finished_work_is_listed_only_for_ten_minutes_and_failed_can_be_retried(pool: PgPool) {
    let (app, a, conv) = fixture(&pool).await;
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status, started_at) VALUES ($1, 'failed', now() - interval '1 minute')",
        conv,
    )
    .await;
    let (_, body) = active(&app, Some(&a.student)).await;
    assert_eq!(body["jobs"][0]["status"], "failed");
    assert_eq!(body["jobs"][0]["retryable"], true);

    exec(
        &pool,
        "UPDATE summaries SET started_at = now() - interval '11 minutes' WHERE conversation_id = $1",
        conv,
    )
    .await;
    assert!(ids(&active(&app, Some(&a.student)).await.1).is_empty());
}

#[sqlx::test]
async fn long_running_pending_work_stays_listed_but_a_stale_reply_marker_does_not(pool: PgPool) {
    let (app, a, conv) = fixture(&pool).await;
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status, started_at) VALUES ($1, 'pending', now() - interval '2 hours')",
        conv,
    )
    .await;
    exec(
        &pool,
        "UPDATE conversations SET generating_since = now() - interval '2 hours' WHERE id = $1",
        conv,
    )
    .await;
    assert_eq!(
        ids(&active(&app, Some(&a.student)).await.1),
        vec![format!("summary:{conv}")]
    );
}

#[sqlx::test]
async fn disabled_translation_worker_does_not_advertise_or_poll_missing_translations(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let conv: Uuid = start_conversation(&app, &a).await.parse().unwrap();
    sqlx::query("UPDATE users SET language = 'en' WHERE email = 'student@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status, stance, reasons, completed_at)
                 VALUES ($1, 'ready', 's', 'r', now() - interval '40 days')",
        conv,
    )
    .await;
    for sql in [
        "INSERT INTO summary_translations (conversation_id, language) VALUES ($1, 'es')",
        "INSERT INTO summary_translations (conversation_id, language) VALUES ($1, 'en')",
    ] {
        exec(&pool, sql, conv).await;
        let summary = settled_summary(&app, &a.student, &conv.to_string()).await;
        assert_eq!(summary["translation_pending"], false);
        assert_eq!(summary["stance"], "s");
        assert!(ids(&active(&app, Some(&a.student)).await.1).is_empty());
    }
}

#[sqlx::test]
async fn translation_progress_matches_summary_through_queue_retry_and_completion(pool: PgPool) {
    let (app, a, conv) = fixture(&pool).await;
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status, stance, reasons, completed_at)
         VALUES ($1, 'ready', 's', 'r', now() - interval '1 hour')",
        conv,
    )
    .await;
    // 原語言不需要翻譯，且總結本身已超出最近完成的時間窗。
    assert!(ids(&active(&app, Some(&a.student)).await.1).is_empty());
    sqlx::query("UPDATE users SET language = 'en' WHERE email = 'student@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    let id = format!("summary_translation:{conv}");
    for sql in [
        "INSERT INTO summary_translations (conversation_id, language) VALUES ($1, 'en')",
        "UPDATE summary_translations SET attempt_token = gen_random_uuid() WHERE conversation_id = $1",
        "UPDATE summary_translations SET attempt_token = NULL, available_at = now() + interval '1 hour'
         WHERE conversation_id = $1",
    ] {
        exec(&pool, sql, conv).await;
        let summary = settled_summary(&app, &a.student, &conv.to_string()).await;
        assert_eq!(summary["translation_pending"], true);
        let (_, body) = active(&app, Some(&a.student)).await;
        assert_eq!(ids(&body), vec![id.clone()]);
        assert_eq!(body["jobs"][0]["status"], "pending");
        assert_ne!(body["jobs"][0]["started_at"], summary["completed_at"]);
        assert!(body["jobs"][0]["finished_at"].is_null());
    }

    // 讓 worker 實際完成英文補譯，其他語言已完成，不消耗測試回覆。
    exec(
        &pool,
        "INSERT INTO summary_translations (conversation_id, language, stance, reasons)
         VALUES ($1, 'es', 's', 'r')",
        conv,
    )
    .await;
    exec(
        &pool,
        "UPDATE summary_translations SET available_at = now() WHERE conversation_id = $1",
        conv,
    )
    .await;
    let state = socrates_chat_backend::AppState::new(
        pool.clone(),
        test_config(),
        std::sync::Arc::new(FakeIdentity),
        FakeAi::with(vec![Script::Reply(vec![
            r#"{"stance":"Pull the lever","reasons":"Save more people"}"#,
        ])]),
    );
    socrates_chat_backend::summary::translation::process_batch(
        &state,
        std::time::Duration::from_secs(60),
    )
    .await
    .unwrap();
    let summary = settled_summary(&app, &a.student, &conv.to_string()).await;
    assert_eq!(summary["translation_pending"], false);
    let (_, body) = active(&app, Some(&a.student)).await;
    assert_eq!(ids(&body), vec![id]);
    assert_eq!(body["jobs"][0]["status"], "ready");
    assert!(body["jobs"][0]["finished_at"].is_string());
    exec(
        &pool,
        "UPDATE summary_translations SET completed_at = now() - interval '11 minutes'
         WHERE conversation_id = $1 AND language = 'en'",
        conv,
    )
    .await;
    assert!(ids(&active(&app, Some(&a.student)).await.1).is_empty());

    // 舊版已完成的西文譯文沒有完成時間，不應重新排隊或發出新通知。
    sqlx::query("UPDATE users SET language = 'es' WHERE email = 'student@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    let summary = settled_summary(&app, &a.student, &conv.to_string()).await;
    assert_eq!(summary["translation_pending"], false);
    assert!(ids(&active(&app, Some(&a.student)).await.1).is_empty());
}

#[sqlx::test]
async fn includes_radar_argument_tree_and_pending_translation(pool: PgPool) {
    let (app, a, conv) = fixture(&pool).await;
    sqlx::query("UPDATE users SET language = 'en' WHERE email = 'student@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    exec(
        &pool,
        "INSERT INTO summaries (conversation_id, status, stance, reasons, completed_at)
         VALUES ($1, 'ready', 's', 'r', now())",
        conv,
    )
    .await;
    exec(
        &pool,
        "INSERT INTO conversation_radar_results (conversation_id, status) VALUES ($1, 'pending')",
        conv,
    )
    .await;
    exec(
        &pool,
        "INSERT INTO conversation_argument_trees (conversation_id, status, attempt, prompt_version)
         VALUES ($1, 'pending', 1, 'v')",
        conv,
    )
    .await;
    // 只有缺少譯文，還沒有排入補譯工作時，不得把總結完成時間當成翻譯起點。
    assert!(
        !ids(&active(&app, Some(&a.student)).await.1)
            .contains(&format!("summary_translation:{conv}"))
    );
    exec(
        &pool,
        "INSERT INTO summary_translations (conversation_id, language) VALUES ($1, 'en')",
        conv,
    )
    .await;
    let mut got = ids(&active(&app, Some(&a.student)).await.1);
    got.sort();
    assert_eq!(
        got,
        vec![
            format!("argument_tree:{conv}"),
            format!("radar:{conv}"),
            format!("summary:{conv}"),
            format!("summary_translation:{conv}"),
        ]
    );
}

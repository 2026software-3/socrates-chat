use crate::common;

use axum::{Router, http::StatusCode};
use common::{Script::*, *};
use serde_json::Value;
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};

const GOOD: &str = r#"{"topic_id":"TREE","title":"工具使用","nodes":[{"id":"TREE-C0","kind":"claim","label":"支持工具","source_round":1,"evidence":"我支持工具。","parent":null,"relation":null,"origin":"user"},{"id":"TREE-P1","kind":"premise","label":"節省時間","source_round":1,"evidence":"可以省時。","parent":"TREE-C0","relation":"support","origin":"user"}],"views":[{"status":"current","root_id":"TREE-C0"}],"transitions":[]}"#;
const SHIFTED: &str = r#"{"topic_id":"TREE","title":"工具使用","nodes":[{"id":"TREE-H0","kind":"claim","label":"原立場：支持工具","source_round":1,"evidence":"我支持工具。","parent":null,"relation":null,"origin":"user"},{"id":"TREE-C0","kind":"claim","label":"目前立場：不使用工具","source_round":2,"evidence":"後來我改成不要使用工具。","parent":null,"relation":null,"origin":"user"}],"views":[{"status":"original","root_id":"TREE-H0"},{"status":"current","root_id":"TREE-C0"}],"transitions":[{"from_root":"TREE-H0","to_root":"TREE-C0","source_round":2,"evidence":"後來我改成不要使用工具。","label":"從支持使用轉為不使用"}]}"#;

async fn fixture(pool: &PgPool, ai: Arc<FakeAi>) -> (Router, Actors, String) {
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(pool, &conv, "我支持工具。").await;
    seed_student_message(pool, &conv, "可以省時。\nuser@example.com").await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(pool)
        .await
        .unwrap();
    (app, a, conv)
}

async fn request(
    app: &Router,
    method: &str,
    cookie: Option<&str>,
    conv: &str,
) -> (StatusCode, Value) {
    let path = format!("/api/conversations/{conv}/argument-tree");
    let response = send(app, json_req(method, &path, cookie, None)).await;
    let status = response.status();
    (status, json_body(response).await)
}

async fn settled(app: &Router, cookie: &str, conv: &str) -> Value {
    // 有測試會讓 AI 回覆刻意拖到 1.5 秒（超過一般 AI 逾時），預期成功的路徑要留足餘裕。
    for _ in 0..1000 {
        let (status, body) = request(app, "GET", Some(cookie), conv).await;
        assert_eq!(status, StatusCode::OK);
        if body["status"] != "pending" {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("tree generation did not settle");
}

#[sqlx::test]
async fn owner_generates_validated_tree_and_reads_it_after_reloading(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    assert_eq!(
        request(&app, "GET", Some(&a.student), &conv).await.1["status"],
        "missing"
    );
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.0,
        StatusCode::ACCEPTED
    );
    let tree = settled(&app, &a.student, &conv).await;
    assert_eq!(tree["status"], "ready");
    assert_eq!(tree["tree"]["node_count"], 2);
    assert_eq!(tree["tree"]["root"]["id"], "TREE-C0");
    assert!(tree["completed_at"].is_string());
    assert!(
        tree["prompt_version"]
            .as_str()
            .unwrap()
            .ends_with("v3/zh-TW")
    );
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.0,
        StatusCode::OK
    );
    assert_eq!(ai.request_count(), 1);
    let fresh_ai = FakeAi::with(vec![]);
    let restarted_app = test_app_with_ai(pool.clone(), fresh_ai.clone());
    assert_eq!(
        request(&restarted_app, "GET", Some(&a.student), &conv)
            .await
            .1,
        tree
    );
    assert_eq!(fresh_ai.request_count(), 0);
    let reqs = ai.requests.lock().unwrap();
    let payload: Value = serde_json::from_str(&reqs[0].messages[0].content).unwrap();
    assert_eq!(payload["rounds"].as_array().unwrap().len(), 1);
    assert!(
        payload["rounds"][0]["user_answer"]
            .as_str()
            .unwrap()
            .contains("[EMAIL]")
    );
    assert!(!reqs[0].messages[0].content.contains("user@example.com"));
    assert!(payload.get("student_name").is_none());
    assert!(payload["rounds"][0].get("source_message_indices").is_none());
}

#[sqlx::test]
async fn two_roots_and_transition_are_saved_without_rejection(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![SHIFTED])]);
    let (app, a, conv) = fixture(&pool, ai).await;
    let id = conv.parse::<uuid::Uuid>().unwrap();
    sqlx::query(
        "INSERT INTO messages (conversation_id, role, content) VALUES ($1, 'ai', '後來怎麼想？')",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    seed_student_message(&pool, &conv, "後來我改成不要使用工具。").await;
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.0,
        StatusCode::ACCEPTED
    );
    let result = settled(&app, &a.student, &conv).await;
    assert_eq!(result["status"], "ready", "{result}");
    assert_eq!(result["tree"]["root"]["id"], "TREE-C0");
    assert_eq!(result["tree"]["original_root"]["id"], "TREE-H0");
    assert_eq!(result["tree"]["transitions"][0]["from_root"], "TREE-H0");
    assert_eq!(result["tree"]["node_count"], 2);
}

#[sqlx::test]
async fn tree_api_enforces_login_membership_role_and_ownership(pool: PgPool) {
    let ai = FakeAi::with(vec![]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    import_roster_linking_emails(
        &app,
        &a.admin,
        &a.classroom,
        "其他學生,10000001A,other@example.com",
    )
    .await;
    let other = login_as(&app, "sub-other", "other@example.com").await;
    for method in ["GET", "POST"] {
        assert_eq!(
            request(&app, method, None, &conv).await.0,
            StatusCode::UNAUTHORIZED
        );
        for cookie in [&a.teacher, &a.admin, &a.outsider] {
            assert_eq!(
                request(&app, method, Some(cookie), &conv).await.0,
                StatusCode::FORBIDDEN
            );
        }
        assert_eq!(
            request(&app, method, Some(&other), &conv).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(
                &app,
                method,
                Some(&a.student),
                &uuid::Uuid::new_v4().to_string()
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(ai.request_count(), 0);
}

#[sqlx::test]
async fn tree_api_rejects_active_or_empty_dialogues_without_model_calls(pool: PgPool) {
    let ai = FakeAi::with(vec![]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    sqlx::query("UPDATE conversations SET status = 'active', ended_at = NULL WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = request(&app, "POST", Some(&a.student), &conv).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "conversation_not_ended");
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM messages WHERE conversation_id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.1["error"]["code"],
        "empty_conversation"
    );
    assert_eq!(ai.request_count(), 0);
}

#[sqlx::test]
async fn malformed_model_output_is_not_saved_and_failure_can_be_retried(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![r#"{"private":"never expose this"}"#]),
        Reply(vec![GOOD]),
    ]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    request(&app, "POST", Some(&a.student), &conv).await;
    let failed = settled(&app, &a.student, &conv).await;
    assert_eq!(failed["status"], "failed");
    assert!(failed["tree"].is_null());
    assert!(!failed.to_string().contains("never expose"));
    let usage = json_body(send(&app, get("/api/me/usage", Some(&a.student))).await).await;
    assert_eq!(usage["used"], 0);
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(settled(&app, &a.student, &conv).await["status"], "ready");
    assert_eq!(ai.request_count(), 2);
    let usage = json_body(send(&app, get("/api/me/usage", Some(&a.student))).await).await;
    assert_eq!(usage["used"], 1);
}

#[sqlx::test]
async fn failed_generation_refunds_before_publishing_failure(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![r#"{"private":"invalid tree"}"#])]);
    let (app, a, conv) = fixture(&pool, ai).await;
    sqlx::raw_sql(
        "CREATE FUNCTION hold_tree_failure() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.status = 'failed' THEN
                 PERFORM pg_advisory_xact_lock(652);
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER hold_tree_failure BEFORE UPDATE ON conversation_argument_trees
         FOR EACH ROW EXECUTE FUNCTION hold_tree_failure();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(652)")
        .execute(&mut *gate)
        .await
        .unwrap();
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.0,
        StatusCode::ACCEPTED
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory'
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())
                 AND classid = 0 AND objid = 652 AND NOT granted)",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("failure update should reach the database gate");
    let usage = json_body(send(&app, get("/api/me/usage", Some(&a.student))).await).await;
    gate.rollback().await.unwrap();
    assert_eq!(settled(&app, &a.student, &conv).await["status"], "failed");
    assert_eq!(usage["used"], 0, "refund must precede the failure update");
}

#[sqlx::test]
async fn concurrent_clicks_start_only_one_generation(pool: PgPool) {
    let ai = FakeAi::with(vec![Paced(vec![GOOD], Duration::from_millis(400))]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    let (one, two) = tokio::join!(
        request(&app, "POST", Some(&a.student), &conv),
        request(&app, "POST", Some(&a.student), &conv),
    );
    assert_eq!(one.0, StatusCode::ACCEPTED);
    assert_eq!(two.0, StatusCode::ACCEPTED);
    assert_eq!(settled(&app, &a.student, &conv).await["status"], "ready");
    assert_eq!(ai.request_count(), 1);
}

#[sqlx::test]
async fn tree_generation_timeout_and_quota_are_safe(pool: PgPool) {
    let ai = FakeAi::with(vec![Hang]);
    let mut config = test_config();
    // flaky-ok: FakeAi 的 Hang 永不回應，逾時必定先於回應發生；機器慢只會更晚失敗，預期的 failed 狀態不變
    config.argument_tree_timeout = Duration::from_millis(35);
    config.ai_usage_max = 1;
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我支持工具。").await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    request(&app, "POST", Some(&a.student), &conv).await;
    assert_eq!(settled(&app, &a.student, &conv).await["status"], "failed");
    assert_eq!(
        json_body(send(&app, get("/api/me/usage", Some(&a.student))).await).await["used"],
        0
    );
}

#[sqlx::test]
async fn stale_generation_can_be_retried_and_deleting_conversation_cascades(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let (app, a, conv) = fixture(&pool, ai).await;
    sqlx::query("INSERT INTO conversation_argument_trees (conversation_id, status, attempt, prompt_version, updated_at) VALUES ($1, 'pending', 1, 'old', now() - interval '1 day')")
        .bind(conv.parse::<uuid::Uuid>().unwrap()).execute(&pool).await.unwrap();
    assert_eq!(
        request(&app, "GET", Some(&a.student), &conv).await.1["status"],
        "failed"
    );
    request(&app, "POST", Some(&a.student), &conv).await;
    assert_eq!(settled(&app, &a.student, &conv).await["status"], "ready");
    sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conversation_argument_trees")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

async fn generate_with(
    pool: &PgPool,
    ai: Arc<FakeAi>,
    config: socrates_chat_backend::config::Config,
) -> (String, Value, Vec<DiagnosticRow>) {
    let app = test_app_with_config(pool.clone(), ai, config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(pool, &conv, "我支持工具。").await;
    seed_student_message(pool, &conv, "可以省時。").await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(pool)
        .await
        .unwrap();
    request(&app, "POST", Some(&a.student), &conv).await;
    let view = settled(&app, &a.student, &conv).await;
    socrates_chat_backend::observability::diagnostics::flush().await;
    let rows = diagnostic_rows(pool).await;
    (conv, view, rows)
}

type DiagnosticRow = (
    String,
    Option<String>,
    Option<String>,
    Option<uuid::Uuid>,
    Option<uuid::Uuid>,
    Option<String>,
);

async fn diagnostic_rows(pool: &PgPool) -> Vec<DiagnosticRow> {
    sqlx::query_as(
        "SELECT function, failure_class, error_code, user_id, classroom_id, model
         FROM diagnostic_events WHERE kind = 'ai' AND function = 'argument_tree'
         ORDER BY occurred_at",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn a_timed_out_generation_records_a_timeout_diagnostic_event(pool: PgPool) {
    let mut config = test_config();
    // flaky-ok: FakeAi 的 Hang 永不回應，逾時必定先於回應發生；機器慢只會更晚失敗，記錄的 timeout 分類不變
    config.argument_tree_timeout = Duration::from_millis(35);
    let (conv, view, rows) = generate_with(&pool, FakeAi::with(vec![Hang]), config).await;
    assert_eq!(view["status"], "failed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (function, class, code, user, classroom, _model) = &rows[0];
    assert_eq!(function, "argument_tree");
    assert_eq!(class.as_deref(), Some("timeout"));
    assert_eq!(code.as_deref(), Some("argument_tree_ai_failed"));
    let owner: uuid::Uuid = sqlx::query_scalar("SELECT user_id FROM conversations WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(*user, Some(owner));
    assert!(classroom.is_some());
}

#[sqlx::test]
async fn a_provider_error_records_its_failure_class(pool: PgPool) {
    let (_, view, rows) = generate_with(&pool, FakeAi::with(vec![Fail]), test_config()).await;
    assert_eq!(view["status"], "failed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1.as_deref(), Some("service_error"));
    assert_eq!(rows[0].2.as_deref(), Some("argument_tree_ai_failed"));
}

#[sqlx::test]
async fn output_that_fails_validation_records_a_validation_event_with_the_model(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![r#"{"private":"never expose this"}"#])]);
    let (_, view, rows) = generate_with(&pool, ai, test_config()).await;
    assert_eq!(view["status"], "failed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1.as_deref(), Some("invalid_output"));
    assert_eq!(
        rows[0].2.as_deref(),
        Some("argument_tree_validation_failed")
    );
    assert_eq!(rows[0].5.as_deref(), Some("test-model"));
    assert!(!format!("{rows:?}").contains("never expose"));
}

#[sqlx::test]
async fn a_successful_generation_records_a_success_event(pool: PgPool) {
    let (_, view, rows) =
        generate_with(&pool, FakeAi::with(vec![Reply(vec![GOOD])]), test_config()).await;
    assert_eq!(view["status"], "ready");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1, None);
    assert_eq!(rows[0].2, None);
    assert_eq!(rows[0].5.as_deref(), Some("test-model"));
}

#[sqlx::test]
async fn generation_may_outlast_the_general_ai_timeout(pool: PgPool) {
    let mut config = test_config();
    config.ai_total_timeout = Duration::from_millis(1000);
    config.argument_tree_timeout = Duration::from_secs(5);
    let ai = FakeAi::with(vec![Paced(vec![GOOD], Duration::from_millis(1500))]);
    let (_, view, rows) = generate_with(&pool, ai, config).await;
    assert_eq!(view["status"], "ready");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1, None);
}

#[sqlx::test]
async fn a_slow_job_is_not_expired_before_its_own_deadline(pool: PgPool) {
    let mut config = test_config();
    config.ai_total_timeout = Duration::from_secs(1);
    config.argument_tree_timeout = Duration::from_secs(100);
    let ai = FakeAi::with(vec![]);
    let app = test_app_with_config(pool.clone(), ai, config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我支持工具。").await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let id = conv.parse::<uuid::Uuid>().unwrap();
    sqlx::query("INSERT INTO conversation_argument_trees (conversation_id, status, attempt, prompt_version, updated_at) VALUES ($1, 'pending', 1, 'v', now() - interval '60 seconds')")
        .bind(id).execute(&pool).await.unwrap();
    assert_eq!(
        request(&app, "GET", Some(&a.student), &conv).await.1["status"],
        "pending"
    );
    sqlx::query("UPDATE conversation_argument_trees SET updated_at = now() - interval '200 seconds' WHERE conversation_id = $1")
        .bind(id).execute(&pool).await.unwrap();
    assert_eq!(
        request(&app, "GET", Some(&a.student), &conv).await.1["status"],
        "failed"
    );
}

#[test]
fn saved_tree_endpoints_have_openapi_contracts() {
    let doc = serde_json::to_value(socrates_chat_backend::openapi::document()).unwrap();
    let path = &doc["paths"]["/api/conversations/{id}/argument-tree"];
    assert!(path["get"]["responses"]["200"].is_object());
    assert!(path["post"]["responses"]["202"].is_object());
}

#[sqlx::test]
async fn exhausted_quota_blocks_generation_before_any_model_call(pool: PgPool) {
    let ai = FakeAi::with(vec![]);
    let mut config = test_config();
    config.ai_usage_max = 0;
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我支持工具。").await;
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = request(&app, "POST", Some(&a.student), &conv).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "ai_usage_exceeded");
    assert_eq!(
        request(&app, "GET", Some(&a.student), &conv).await.1["status"],
        "missing"
    );
    assert_eq!(ai.request_count(), 0);
}

#[sqlx::test]
async fn a_superseded_job_cannot_overwrite_the_new_attempt(pool: PgPool) {
    let ai = FakeAi::with(vec![Paced(vec![GOOD], Duration::from_millis(80))]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    request(&app, "POST", Some(&a.student), &conv).await;
    sqlx::query(
        "UPDATE conversation_argument_trees SET attempt = attempt + 1 WHERE conversation_id = $1",
    )
    .bind(conv.parse::<uuid::Uuid>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    wait_until_background_idle().await;
    let current = request(&app, "GET", Some(&a.student), &conv).await.1;
    assert_eq!(current["status"], "pending");
    assert!(current["tree"].is_null());
    assert_eq!(
        json_body(send(&app, get("/api/me/usage", Some(&a.student))).await).await["used"],
        0
    );
}

#[sqlx::test]
async fn archived_classrooms_allow_saved_reads_but_no_new_generation(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let (app, a, conv) = fixture(&pool, ai.clone()).await;
    sqlx::query("UPDATE classrooms SET is_archived = true WHERE id = $1")
        .bind(a.classroom.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = request(&app, "POST", Some(&a.student), &conv).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "classroom_archived");
    assert_eq!(ai.request_count(), 0);
    sqlx::query("UPDATE classrooms SET is_archived = false WHERE id = $1")
        .bind(a.classroom.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    request(&app, "POST", Some(&a.student), &conv).await;
    settled(&app, &a.student, &conv).await;
    sqlx::query("UPDATE classrooms SET is_archived = true WHERE id = $1")
        .bind(a.classroom.parse::<uuid::Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        request(&app, "GET", Some(&a.student), &conv).await.1["status"],
        "ready"
    );
    assert_eq!(
        request(&app, "POST", Some(&a.student), &conv).await.0,
        StatusCode::OK
    );
    assert_eq!(ai.request_count(), 1);
}

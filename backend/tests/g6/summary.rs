use crate::common;

use std::time::Duration;

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::config::Config;
use sqlx::PgPool;

const GOOD: &str = "{\"stance\":\"會拉桿\",\"reasons\":\"救五人優先\"}";
const INCOMPLETE: &str = "{\"stance\":\"會拉桿\"}";

async fn end(app: &Router, cookie: &str, conv: &str) -> (StatusCode, Value) {
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/end"),
            Some(cookie),
            None,
        ),
    )
    .await;
    let s = res.status();
    (s, json_body(res).await)
}

#[sqlx::test]
async fn ending_generates_a_saved_summary(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我會拉桿，因為五個人比一個人多。").await;

    let (status, body) = end(&app, &a.student, &conv).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["status"], "pending");

    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["status"], "ready");
    assert_eq!(s["stance"], "會拉桿");
    assert_eq!(s["reasons"], "救五人優先");
    let unlocks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM achievement_unlocks u JOIN users ON users.id = u.user_id
         WHERE email = 'student@example.com' AND achievement_id = 'first_dialogue'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        unlocks, 1,
        "a ready summary awards the first-dialogue achievement"
    );
    let awards: Vec<(String, i32)> = sqlx::query_as(
        "SELECT source_type, delta FROM point_ledger p JOIN users ON users.id = p.user_id
         WHERE email = 'student@example.com' ORDER BY source_type",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        awards,
        vec![("achievement".into(), 10), ("conversation".into(), 10)]
    );

    let (st, _) = student_says(&app, &a, &conv, "還想補充").await;
    assert_eq!(st, StatusCode::CONFLICT);
    let reqs = ai.requests.lock().unwrap();
    assert!(reqs[0].messages[0].content.contains("學生：我會拉桿"));
    assert!(reqs[0].system.contains("電車難題"));
}

#[sqlx::test]
async fn spanish_conversation_uses_spanish_summary_prompt_transcript_and_version(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![
        "{\"stance\":\"Accionaría la palanca\",\"reasons\":\"Salvar a cinco personas\",\"claim\":\"Accionar la palanca\"}",
    ])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let updated = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.student),
            Some(json!({"language": "es"})),
        ),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "Accionaría la palanca.").await;

    assert_eq!(end(&app, &a.student, &conv).await.0, StatusCode::ACCEPTED);
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );
    for _ in 0..400 {
        if ai.request_count() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(ai.request_count(), 2, "claim grouping did not call the AI");

    {
        let requests = ai.requests.lock().unwrap();
        assert!(
            requests[0]
                .system
                .contains("Escribe el resumen únicamente en español")
        );
        assert!(
            requests[0].messages[0]
                .content
                .contains("Estudiante: Accionaría la palanca.")
        );
        assert!(requests[1].system.contains("只使用繁體中文"));
        assert!(!requests[1].system.contains("Agrupa la afirmación"));
    }
    let version: String =
        sqlx::query_scalar("SELECT rules_version FROM summaries WHERE conversation_id = $1")
            .bind(uuid::Uuid::parse_str(&conv).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(version, "v1.25/es");
}

#[sqlx::test]
async fn cannot_end_an_empty_conversation_and_ending_twice_is_idempotent(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD]), Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let (st, body) = end(&app, &a.student, &conv).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "empty_conversation");

    seed_student_message(&pool, &conv, "想法").await;
    assert_eq!(end(&app, &a.student, &conv).await.0, StatusCode::ACCEPTED);
    settled_summary(&app, &a.student, &conv).await;
    assert_eq!(end(&app, &a.student, &conv).await.0, StatusCode::OK);
    assert_eq!(ai.request_count(), 1, "不會重複產生總結");
}

#[sqlx::test]
async fn failed_summary_is_marked_and_can_be_retried(pool: PgPool) {
    let ai = FakeAi::with(vec![Fail, Fail, Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;

    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["status"], "failed");
    assert!(s["stance"].is_null());
    assert_eq!(ai.request_count(), 2);
    let student_id: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let unlocks: i64 =
        sqlx::query_scalar("SELECT count(*) FROM achievement_unlocks WHERE user_id = $1")
            .bind(student_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(unlocks, 0, "a failed summary is not a completed dialogue");

    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/summary/retry"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );

    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/summary/retry"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "summary_not_retryable"
    );
}

#[sqlx::test]
async fn incomplete_ai_result_counts_as_failure(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![INCOMPLETE]), Reply(vec!["不是 JSON"])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["status"], "failed");
    assert!(s["stance"].is_null() && s["reasons"].is_null());
}

#[sqlx::test]
async fn first_attempt_incomplete_then_complete_is_ready(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![INCOMPLETE]), Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );
}

#[sqlx::test]
async fn stale_pending_summary_can_be_retried_but_fresh_one_cannot(pool: PgPool) {
    let ai = FakeAi::with(vec![Hang, Hang, Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    sqlx::query("UPDATE summaries SET status = 'pending', started_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    let retry = || {
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/summary/retry"),
            Some(&a.student),
            None,
        )
    };
    assert_eq!(send(&app, retry()).await.status(), StatusCode::CONFLICT);
    sqlx::query("UPDATE summaries SET started_at = now() - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(send(&app, retry()).await.status(), StatusCode::ACCEPTED);
}

#[sqlx::test]
async fn reaching_turn_limit_ends_conversation_and_summarises(pool: PgPool) {
    let reply = || Reply(vec!["然後呢？"]);
    let ai = FakeAi::with(vec![reply(), reply(), reply(), reply(), Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    for i in 1..5 {
        let (st, body) = student_says(&app, &a, &conv, &format!("第{i}則")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body["auto_ended"], false);
    }
    let (st, body) = student_says(&app, &a, &conv, "第5則").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(body["auto_ended"], true);
    assert_eq!(body["content"], "第5則");

    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );
    let d = json_body(
        send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(&a.student)),
        )
        .await,
    )
    .await;
    assert_eq!(d["status"], "ended");
    assert_eq!(
        student_says(&app, &a, &conv, "第6則").await.0,
        StatusCode::CONFLICT
    );
}

#[sqlx::test]
async fn summary_endpoints_are_owner_only_and_read_only(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    let unlocks_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM achievement_unlocks WHERE achievement_id = 'first_dialogue'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    for cookie in [&a.teacher, &a.admin] {
        let res = send(
            &app,
            get(&format!("/api/conversations/{conv}/summary"), Some(cookie)),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(end(&app, cookie, &conv).await.0, StatusCode::FORBIDDEN);
        let res = send(
            &app,
            json_req(
                "POST",
                &format!("/api/conversations/{conv}/summary/retry"),
                Some(cookie),
                None,
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
    let res = send(
        &app,
        get(
            &format!("/api/conversations/{conv}/summary"),
            Some(&a.outsider),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let res = send(
        &app,
        get(&format!("/api/conversations/{conv}/summary"), None),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let res = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/conversations/{conv}/summary"),
            Some(&a.student),
            Some(json!({"stance": "改掉"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["stance"], "會拉桿");
    let unlocks_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM achievement_unlocks WHERE achievement_id = 'first_dialogue'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        unlocks_after, unlocks_before,
        "unauthorized summary requests must not cause additional achievement awards"
    );
}

#[sqlx::test]
async fn teacher_sees_identified_summaries_but_never_message_text(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "這句是私密的對話原文").await;
    let _active = start_conversation(&app, &a).await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;

    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["conversation_id"], conv);
    assert_eq!(rows[0]["student_email"], "student@example.com");
    assert_eq!(rows[0]["student_name"], "學生");
    assert_eq!(rows[0]["language"], "zh-TW");
    assert_eq!(rows[0]["stance"], "會拉桿");
    assert!(!list.to_string().contains("私密的對話原文"));

    // 學生被移出名單後，教師仍看得到過去的總結（S-01.4）
    send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/classrooms/{}/roster/student@example.com", a.classroom),
            Some(&a.admin),
            None,
        ),
    )
    .await;
    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[sqlx::test]
async fn teacher_translates_a_summary_into_their_account_language_without_conversation_text(
    pool: PgPool,
) {
    let translated = "{\"stance\":\"Would pull the lever\",\"reasons\":\"Save more people\"}";
    let ai = FakeAi::with(vec![Reply(vec![GOOD]), Reply(vec![translated])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "這句是私密的對話原文").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    let updated = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.teacher),
            Some(json!({"language": "en"})),
        ),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);

    // 沒有啟用背景補譯時，沒有工作會完成這份翻譯，不能顯示等待中。
    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    assert_eq!(list[0]["translation_pending"], false);
    assert!(list[0]["translation"].is_null());
    assert_eq!(list[0]["stance"], "會拉桿");
    let mut config = test_config();
    config.summary_translation_retry_secs = std::num::NonZeroU32::new(60);
    let with_worker = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let list = all_items(&with_worker, "/api/summaries", &a.teacher).await;
    assert_eq!(list[0]["translation_pending"], true);

    let (status, body) = post_translation(&app, Some(&a.teacher), &conv).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "language": "en",
            "stance": "Would pull the lever",
            "reasons": "Save more people",
        })
    );

    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    assert_eq!(list[0]["translation"]["language"], "en");
    assert_eq!(list[0]["translation"]["stance"], "Would pull the lever");
    assert_eq!(list[0]["translation_pending"], false);
    assert_eq!(list[0]["stance"], "會拉桿");

    // 教師按需補譯也會填入學生共用的譯文，完成時間供全域進度通知使用。
    let completed: bool = sqlx::query_scalar(
        "SELECT completed_at IS NOT NULL FROM summary_translations
         WHERE conversation_id = $1 AND language = 'en'",
    )
    .bind(uuid::Uuid::parse_str(&conv).unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(completed);

    let admin = all_items(&app, "/api/summaries", &a.admin).await;
    assert!(admin[0]["translation"].is_null());
    assert_eq!(admin[0]["stance"], "message");

    let updated = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.student),
            Some(json!({"language": "en"})),
        ),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let student = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(student["translation"]["reasons"], "Save more people");
    assert_eq!(student["reasons"], "救五人優先");

    let requests = ai.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let translation = &requests[1];
    assert!(
        translation
            .system
            .contains("Translate the summary into English")
    );
    assert!(translation.messages[0].content.contains("會拉桿"));
    assert!(translation.messages[0].content.contains("救五人優先"));
    for private in ["這句是私密的對話原文", "student@example.com", "學生"] {
        assert!(!translation.messages[0].content.contains(private));
    }
}

#[sqlx::test]
async fn backfill_saves_each_language_independently_and_retries_only_missing_versions(
    pool: PgPool,
) {
    let english = r#"{"stance":"Pull the lever","reasons":"Save more people [EMAIL]"}"#;
    let bad_spanish = r#"{"stance":"Mover la palanca","reasons":"Salvar a más personas"}"#;
    let spanish = r#"{"stance":"Mover la palanca","reasons":"Salvar a más personas [EMAIL]"}"#;
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Reply(vec![english]),
        Reply(vec![bad_spanish]),
        Reply(vec![spanish]),
    ]);
    register_fixture_pool(&pool);
    let state = socrates_chat_backend::AppState::new(
        pool.clone(),
        test_config(),
        std::sync::Arc::new(FakeIdentity),
        ai.clone(),
    );
    let app = socrates_chat_backend::app(state.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "這句是私密的對話原文").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    let id = uuid::Uuid::parse_str(&conv).unwrap();
    sqlx::query("UPDATE summaries SET reasons = $2 WHERE conversation_id = $1")
        .bind(id)
        .bind("救五人優先 synthetic@example.com")
        .execute(&pool)
        .await
        .unwrap();

    let delay = Duration::from_secs(60);
    let pass = || socrates_chat_backend::summary::translation::process_batch(&state, delay);
    assert_eq!(pass().await.unwrap(), 2);
    let versions = || {
        sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT language, stance FROM summary_translations WHERE conversation_id = $1 ORDER BY language",
    ).bind(id).fetch_all(&pool)
    };
    assert_eq!(
        versions().await.unwrap(),
        vec![
            ("en".into(), Some("Pull the lever".into())),
            ("es".into(), None)
        ]
    );
    assert_eq!(pass().await.unwrap(), 0);

    sqlx::query("UPDATE summary_translations SET available_at = now() WHERE stance IS NULL")
        .execute(&pool)
        .await
        .unwrap();
    let (first, second) = tokio::join!(pass(), pass());
    assert_eq!(first.unwrap() + second.unwrap(), 1);
    assert_eq!(pass().await.unwrap(), 0);
    assert_eq!(
        versions().await.unwrap(),
        vec![
            ("en".into(), Some("Pull the lever".into())),
            ("es".into(), Some("Mover la palanca".into())),
        ]
    );
    let original = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(original["reasons"], "救五人優先 synthetic@example.com");
    let deleted = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/conversations/{conv}"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    assert!(versions().await.unwrap().is_empty());
    let requests = ai.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    for request in &requests[1..] {
        let fields: Value = serde_json::from_str(&request.messages[0].content).unwrap();
        assert_eq!(
            fields,
            json!({"stance": "會拉桿", "reasons": "救五人優先 [EMAIL]"})
        );
    }
}

#[sqlx::test]
async fn summary_translation_keeps_teacher_scope_and_admin_masking_boundaries(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD]), Fail]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    let path = format!("/api/summaries/{conv}/translation");

    for (cookie, expected) in [
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(
            send(&app, json_req("POST", &path, cookie, None))
                .await
                .status(),
            expected
        );
    }

    send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&a.admin),
            Some(json!({"email": "other-teacher@example.com"})),
        ),
    )
    .await;
    let other = login_as(&app, "sub-other-teacher", "other-teacher@example.com").await;
    assert_eq!(
        send(&app, json_req("POST", &path, Some(&other), None))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );

    send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.teacher),
            Some(json!({"language": "en"})),
        ),
    )
    .await;
    let (status, failed) = post_translation(&app, Some(&a.teacher), &conv).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(failed["error"]["code"], "ai_unavailable");
    assert_eq!(ai.request_count(), 2, "拒絕的請求不得呼叫 AI");
}

#[sqlx::test]
async fn admin_view_of_summaries_is_masked(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;

    let list = all_items(&app, "/api/summaries", &a.admin).await;
    let row = &list[0];
    for f in ["stance", "reasons"] {
        assert_eq!(row[f], "message");
    }
    assert!(!list.to_string().contains("會拉桿"));
}

#[sqlx::test]
async fn teacher_summary_list_denies_everyone_else(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    for (cookie, expected) in [
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(
            send(&app, get("/api/summaries", cookie)).await.status(),
            expected
        );
    }
}

#[sqlx::test]
async fn deleting_conversation_removes_summary_from_teacher_view(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    let res = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/conversations/{conv}"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    assert!(list.as_array().unwrap().is_empty());
}

#[sqlx::test]
async fn admin_who_is_also_teacher_still_sees_masked_summaries(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&a.admin),
            Some(json!({"email": "admin@example.com"})),
        ),
    )
    .await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;

    let list = all_items(&app, "/api/summaries", &a.admin).await;
    assert_eq!(list[0]["stance"], "message");
    assert!(!list.to_string().contains("會拉桿"));
}

#[sqlx::test]
async fn teacher_list_only_contains_student_conversations(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "試用").await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.teacher),
            Some(json!({"activity_id": act})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;

    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["conversation_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![conv.as_str()]);
}

#[sqlx::test]
async fn ending_waits_for_an_in_flight_ai_reply(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD])]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;

    sqlx::query("UPDATE conversations SET generating_since = now()")
        .execute(&pool)
        .await
        .unwrap();
    let (st, body) = end(&app, &a.student, &conv).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "reply_in_progress");
    let d = json_body(
        send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(&a.student)),
        )
        .await,
    )
    .await;
    assert_eq!(d["status"], "active");

    sqlx::query("UPDATE conversations SET generating_since = NULL")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(end(&app, &a.student, &conv).await.0, StatusCode::ACCEPTED);
}

#[sqlx::test]
async fn superseded_generation_cannot_overwrite_the_newer_one(pool: PgPool) {
    let config = Config {
        ai_total_timeout: Duration::from_millis(1500),
        ..test_config()
    };
    let ai = FakeAi::with(vec![Hang, Reply(vec![GOOD])]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    wait_until_ai_called(&ai, 1).await;
    sqlx::query("UPDATE summaries SET started_at = now() - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/summary/retry"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );

    wait_until_background_idle().await;
    let s = settled_summary(&app, &a.student, &conv).await;
    assert_eq!(s["status"], "ready");
    assert_eq!(s["stance"], "會拉桿");
}

#[sqlx::test]
async fn orphaned_pending_summaries_are_failed_on_startup(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    sqlx::query("UPDATE conversations SET status = 'ended'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO summaries (conversation_id) VALUES ($1::uuid)")
        .bind(&conv)
        .execute(&pool)
        .await
        .unwrap();
    let n = socrates_chat_backend::summary::recover_orphaned(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "failed"
    );
}

async fn translation_fixture(
    pool: PgPool,
    ai: std::sync::Arc<FakeAi>,
    limit: Option<(usize, Duration)>,
) -> (Router, Actors, String) {
    translation_fixture_with_config(pool, ai, limit, test_config()).await
}

async fn translation_fixture_with_config(
    pool: PgPool,
    ai: std::sync::Arc<FakeAi>,
    limit: Option<(usize, Duration)>,
    config: Config,
) -> (Router, Actors, String) {
    register_fixture_pool(&pool);
    let mut state = socrates_chat_backend::AppState::new(
        pool.clone(),
        config,
        std::sync::Arc::new(FakeIdentity),
        ai,
    );
    if let Some((max, window)) = limit {
        state = state.with_translation_limit(max, window);
    }
    let app = socrates_chat_backend::app(state);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "想法").await;
    end(&app, &a.student, &conv).await;
    settled_summary(&app, &a.student, &conv).await;
    (app, a, conv)
}

async fn set_teacher_language(app: &Router, a: &Actors, language: &str) {
    let res = send(
        app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.teacher),
            Some(json!({"language": language})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

async fn translate(app: &Router, a: &Actors, conv: &str) -> (StatusCode, Value) {
    post_translation(app, Some(&a.teacher), conv).await
}

async fn post_translation(app: &Router, cookie: Option<&str>, conv: &str) -> (StatusCode, Value) {
    let path = format!("/api/summaries/{conv}/translation");
    let res = send(app, json_req("POST", &path, cookie, None)).await;
    let (status, body) = (res.status(), json_body(res).await);
    if status != StatusCode::ACCEPTED {
        return (status, body);
    }
    let job = wait_for_job(app, cookie.unwrap(), body["job_id"].as_str().unwrap()).await;
    match job["status"].as_str().unwrap() {
        "ready" => {
            let res = send(app, json_req("POST", &path, cookie, None)).await;
            (res.status(), json_body(res).await)
        }
        _ => {
            let code = job["error_code"].as_str().unwrap();
            let status = if code == "ai_usage_exceeded" {
                StatusCode::TOO_MANY_REQUESTS
            } else {
                StatusCode::BAD_GATEWAY
            };
            (status, json!({"error": {"code": code}}))
        }
    }
}

async fn forget_translations(pool: &PgPool) {
    sqlx::query("DELETE FROM summary_translations")
        .execute(pool)
        .await
        .unwrap();
}

fn translation_reply(reasons_chars: usize) -> &'static str {
    let body = json!({"stance": "Would pull", "reasons": "x".repeat(reasons_chars)});
    Box::leak(body.to_string().into_boxed_str())
}

#[sqlx::test]
async fn translation_is_not_cut_off_by_the_general_request_timeout(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Paced(vec![translation_reply(10)], Duration::from_millis(1500)),
    ]);
    let (app, a, conv) = translation_fixture(pool.clone(), ai.clone(), None).await;
    set_teacher_language(&app, &a, "en").await;
    let short_app = socrates_chat_backend::app(socrates_chat_backend::AppState::new(
        pool,
        short_timeout(),
        std::sync::Arc::new(FakeIdentity),
        ai,
    ));
    let (status, body) = translate(&short_app, &a, &conv).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["stance"], "Would pull");
}

#[sqlx::test]
async fn translation_counts_against_the_ai_usage_limit_and_failures_are_refunded(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Fail,
        Reply(vec![translation_reply(10)]),
    ]);
    let config = Config {
        ai_usage_max: 1,
        ..test_config()
    };
    let (app, a, conv) =
        translation_fixture_with_config(pool.clone(), ai.clone(), None, config).await;
    set_teacher_language(&app, &a, "en").await;

    assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::BAD_GATEWAY);
    assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::OK);
    forget_translations(&pool).await;
    let before = ai.request_count();
    let (status, body) = translate(&app, &a, &conv).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "ai_usage_exceeded");
    assert_eq!(ai.request_count(), before);
}

#[sqlx::test]
async fn translation_that_grows_past_the_summary_limit_is_not_silently_truncated(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Reply(vec![translation_reply(3000)]),
    ]);
    let (app, a, conv) = translation_fixture(pool, ai, None).await;
    set_teacher_language(&app, &a, "en").await;
    let (status, body) = translate(&app, &a, &conv).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["reasons"].as_str().unwrap().chars().count(), 3000);
}

#[sqlx::test]
async fn translation_over_the_hard_cap_fails_instead_of_returning_a_cut_text(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Reply(vec![translation_reply(9000)]),
    ]);
    let (app, a, conv) = translation_fixture(pool, ai, None).await;
    set_teacher_language(&app, &a, "en").await;
    let (status, body) = translate(&app, &a, &conv).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(body["error"]["code"], "ai_unavailable");
}

#[sqlx::test]
async fn translation_requests_are_rate_limited_per_teacher(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Reply(vec![translation_reply(10)]),
        Reply(vec![translation_reply(10)]),
        Reply(vec![translation_reply(10)]),
    ]);
    let (app, a, conv) = translation_fixture(
        pool.clone(),
        ai.clone(),
        Some((2, Duration::from_secs(600))),
    )
    .await;

    for _ in 0..5 {
        assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::OK);
    }
    assert_eq!(ai.request_count(), 1);

    set_teacher_language(&app, &a, "en").await;
    assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::OK);
    forget_translations(&pool).await;
    assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::OK);
    forget_translations(&pool).await;
    let (status, body) = translate(&app, &a, &conv).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "too_many_translations");
    assert_eq!(ai.request_count(), 3, "超過額度的請求不得呼叫 AI");
}

#[sqlx::test]
async fn a_failed_translation_does_not_use_up_the_teachers_quota(pool: PgPool) {
    let ai = FakeAi::with(vec![
        Reply(vec![GOOD]),
        Fail,
        Reply(vec!["{\"stance\":\"x\"}"]),
        Reply(vec![translation_reply(9000)]),
        Reply(vec![translation_reply(10)]),
    ]);
    let (app, a, conv) =
        translation_fixture(pool.clone(), ai, Some((1, Duration::from_secs(600)))).await;
    set_teacher_language(&app, &a, "en").await;

    for _ in 0..3 {
        assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::BAD_GATEWAY);
    }
    assert_eq!(translate(&app, &a, &conv).await.0, StatusCode::OK);
    forget_translations(&pool).await;
    assert_eq!(
        translate(&app, &a, &conv).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[sqlx::test]
async fn translation_is_a_background_job_and_the_saved_result_is_returned_without_another_call(
    pool: PgPool,
) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD]), Reply(vec![translation_reply(10)])]);
    let (app, a, conv) = translation_fixture(pool, ai.clone(), None).await;
    set_teacher_language(&app, &a, "en").await;
    let path = format!("/api/summaries/{conv}/translation");

    let res = send(&app, json_req("POST", &path, Some(&a.teacher), None)).await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let body = json_body(res).await;
    let job = wait_for_job(&app, &a.teacher, body["job_id"].as_str().unwrap()).await;
    assert_eq!(job["status"], "ready");

    let res = send(&app, json_req("POST", &path, Some(&a.teacher), None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["stance"], "Would pull");
    assert_eq!(ai.request_count(), 2);
}

#[sqlx::test]
async fn a_second_translation_request_while_running_joins_the_same_job(pool: PgPool) {
    let ai = FakeAi::with(vec![Reply(vec![GOOD]), Hang]);
    let (app, a, conv) = translation_fixture(pool, ai.clone(), None).await;
    set_teacher_language(&app, &a, "en").await;
    let path = format!("/api/summaries/{conv}/translation");

    let first = send(&app, json_req("POST", &path, Some(&a.teacher), None)).await;
    assert_eq!(first.status(), StatusCode::ACCEPTED);
    let first = json_body(first).await;
    wait_until_ai_called(&ai, 2).await;
    let second = send(&app, json_req("POST", &path, Some(&a.teacher), None)).await;
    assert_eq!(second.status(), StatusCode::ACCEPTED);
    assert_eq!(json_body(second).await["job_id"], first["job_id"]);
    assert_eq!(ai.request_count(), 2, "加入進行中的工作不會再呼叫 AI");

    let active = json_body(send(&app, get("/api/ai-jobs/active", Some(&a.teacher))).await).await;
    let jobs = active["jobs"].as_array().unwrap();
    assert!(jobs.iter().any(|j| j["kind"] == "summary_translation_view"
        && j["status"] == "pending"
        && j["scope"]["conversation_id"] == conv.as_str()));
}

/// 管理者調整成就時的回溯與總結完成同時進行，兩邊都要成功，不能互相等待到死結。
#[sqlx::test]
async fn completing_a_summary_during_an_achievement_backfill_does_not_deadlock(pool: PgPool) {
    use socrates_chat_backend::achievements::{backfill, record_completed_conversation};
    use uuid::Uuid;

    let app = test_app_with_ai(pool.clone(), FakeAi::with(vec![Reply(vec![GOOD])]));
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "合成訊息").await;
    // 回溯依使用者 ID 逐一鎖定，最小的 ID 會排在這位學生之前。
    let first = Uuid::from_u128(1);
    sqlx::query("INSERT INTO users (id, email) VALUES ($1, 'first@example.com')")
        .bind(first)
        .execute(&pool)
        .await
        .unwrap();
    let student: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    for user in [first, student] {
        record_completed_conversation(&pool, user, Uuid::new_v4(), chrono::Utc::now())
            .await
            .unwrap();
    }

    // 讓回溯停在第一位學生，此時它已鎖住成就目錄。
    let mut hold = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
        .bind(first)
        .execute(&mut *hold)
        .await
        .unwrap();
    let running = tokio::spawn({
        let pool = pool.clone();
        async move { backfill(&pool, "first_dialogue").await }
    });
    wait_until_blocked_on_lock(&pool).await;
    assert_eq!(end(&app, &a.student, &conv).await.0, StatusCode::ACCEPTED);
    wait_until_connections_blocked_on_lock(&pool, 2).await;
    hold.rollback().await.unwrap();

    running.await.unwrap().unwrap();
    wait_until_background_idle().await;
    assert_eq!(
        settled_summary(&app, &a.student, &conv).await["status"],
        "ready"
    );
}

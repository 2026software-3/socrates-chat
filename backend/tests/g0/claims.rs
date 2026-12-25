use crate::common;

use std::{sync::Arc, time::Duration};

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::config::Config;
use sqlx::PgPool;

fn summary(claim: &str, reasons: &str) -> String {
    json!({"stance": "示範立場", "reasons": reasons, "claim": claim}).to_string()
}

async fn wait_for_requests(ai: &Arc<FakeAi>, n: usize) {
    for _ in 0..200 {
        if ai.request_count() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("AI was not called {n} times");
}

async fn wait_for_group(pool: &PgPool, conversation: &str) {
    let id: uuid::Uuid = conversation.parse().unwrap();
    for _ in 0..400 {
        let grouped: Option<bool> = sqlx::query_scalar(
            "SELECT claim_group_id IS NOT NULL FROM summaries WHERE conversation_id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap();
        if grouped == Some(true) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the claim was never assigned to a group");
}

async fn finish(
    app: &Router,
    cookie: &str,
    activity: &str,
    ai: &Arc<FakeAi>,
    pool: &PgPool,
    n: usize,
) {
    let conv = end_conversation(app, cookie, activity, ai, pool, n).await;
    wait_for_group(pool, &conv).await;
}

async fn finish_ungrouped(
    app: &Router,
    cookie: &str,
    activity: &str,
    ai: &Arc<FakeAi>,
    pool: &PgPool,
    n: usize,
) {
    end_conversation(app, cookie, activity, ai, pool, n).await;
}

async fn end_conversation(
    app: &Router,
    cookie: &str,
    activity: &str,
    ai: &Arc<FakeAi>,
    pool: &PgPool,
    n: usize,
) -> String {
    let conv = start_from_activity(app, cookie, activity).await;
    seed_student_message(pool, &conv, "我的想法").await;
    send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/end"),
            Some(cookie),
            None,
        ),
    )
    .await;
    wait_for_requests(ai, n).await;
    conv
}

async fn class(app: &Router, cookie: &str) -> Value {
    json_body(send(app, get("/api/dashboard/class", Some(cookie))).await).await
}

async fn regroup(app: &Router, cookie: Option<&str>, activity: &str) -> (StatusCode, Value) {
    let data = class(app, cookie.unwrap_or("")).await;
    let topic = data["activities"]
        .as_array()
        .and_then(|xs| xs.iter().find(|x| x["activity_id"] == activity))
        .map(|x| x["topics"][0]["topic_id"].clone())
        .unwrap_or_else(|| json!(uuid::Uuid::nil()));
    let res = send(
        app,
        json_req(
            "POST",
            "/api/dashboard/class/regroup",
            cookie,
            Some(json!({"activity_id": activity, "topic_id": topic})),
        ),
    )
    .await;
    let status = res.status();
    let body = json_body(res).await;
    if status != StatusCode::ACCEPTED {
        return (status, body);
    }
    let job = wait_for_job(app, cookie.unwrap(), body["job_id"].as_str().unwrap()).await;
    match job["status"].as_str().unwrap() {
        "ready" => (StatusCode::NO_CONTENT, Value::Null),
        "failed" => {
            let code = job["error_code"].as_str().unwrap();
            (StatusCode::BAD_GATEWAY, json!({"error": {"code": code}}))
        }
        other => panic!("重新分組工作沒有結束：{other}"),
    }
}

#[sqlx::test]
async fn similar_claims_share_a_group_and_the_second_call_sees_existing_names(pool: PgPool) {
    let s1 = summary("該拉桿", "救五人比救一人重要");
    let s2 = summary("應該拉桿", "結果最重要");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Reply(vec![Box::leak(s2.into_boxed_str())]),
        Reply(vec!["{\"group\":\" 拉桿 \"}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish(&app, &a.student, &act, &ai, &pool, 2).await;
    finish(&app, &student2, &act, &ai, &pool, 4).await;

    let d = class(&app, &a.teacher).await;
    let activity = &d["activities"][0];
    let topic = &activity["topics"][0];
    assert_eq!(activity["activity_id"], act.as_str());
    assert_eq!(topic["title"], "電車難題");
    let claims = topic["claims"].as_array().unwrap();
    assert_eq!(claims.len(), 1, "意思相近的主張歸成同一群");
    assert_eq!(claims[0]["name"], "拉桿");
    assert_eq!(claims[0]["count"], 2);
    assert_eq!(claims[0]["other"], false);
    let reasons = claims[0]["reasons"].as_array().unwrap();
    assert!(
        reasons.contains(&json!("救五人比救一人重要")) && reasons.contains(&json!("結果最重要"))
    );
    assert!(
        claims[0].get("radar").is_none(),
        "6 維雷達圖已取消（S-04.6）"
    );
    assert_eq!(topic["ungrouped"], 0);

    let reqs = ai.requests.lock().unwrap();
    let assign = &reqs[3];
    assert!(assign.system.contains("- 拉桿"));
    assert_eq!(assign.messages[0].content, "應該拉桿");
    assert!(
        !assign.system.contains("我的想法") && !assign.messages[0].content.contains("我的想法")
    );
}

/// 回歸（staging 2026-12-08）：只回「都可以」或附和引導者的學生，主張被 AI 併進實質主張群，
/// 教師看不出有多少人沒表態。「未明確表態」自成一群，不交給 AI，重新分組時也一樣。
#[sqlx::test]
async fn claims_without_a_position_get_their_own_group_without_asking_the_ai(pool: PgPool) {
    let s1 = summary("未明確表態", "學生只回答都可以");
    let s2 = summary("該拉桿", "救五人比救一人重要");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec![Box::leak(s2.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Reply(vec!["{\"groups\":[{\"name\":\"拉桿\",\"members\":[1]}]}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish(&app, &a.student, &act, &ai, &pool, 1).await;
    finish(&app, &student2, &act, &ai, &pool, 3).await;

    let names = |d: &Value| -> Vec<(String, i64)> {
        let mut names: Vec<(String, i64)> = d["activities"][0]["topics"][0]["claims"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["name"].as_str().unwrap().to_owned(),
                    c["count"].as_i64().unwrap(),
                )
            })
            .collect();
        names.sort();
        names
    };
    let expected = vec![("拉桿".to_owned(), 1), ("未明確表態".to_owned(), 1)];
    let dashboard = class(&app, &a.teacher).await;
    assert_eq!(names(&dashboard), expected);
    let topic = &dashboard["activities"][0]["topics"][0];
    assert_eq!(topic["students_participating"], 2);
    assert_eq!(topic["students_without_position"], 1);
    assert_eq!(topic["ungrouped"], 0);
    {
        let reqs = ai.requests.lock().unwrap();
        assert_eq!(reqs.len(), 3, "沒表態的主張不呼叫 AI 分組");
        assert_eq!(reqs[2].messages[0].content, "該拉桿");
        assert!(!reqs[2].system.contains("未明確表態"), "{}", reqs[2].system);
    }

    let (status, _) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(names(&class(&app, &a.teacher).await), expected);
    let reqs = ai.requests.lock().unwrap();
    assert!(reqs[3].system.contains("1. 該拉桿"), "{}", reqs[3].system);
    assert!(!reqs[3].system.contains("未明確表態"), "{}", reqs[3].system);
}

#[sqlx::test]
async fn failed_grouping_leaves_the_claim_ungrouped_until_regroup(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Fail,
        Reply(vec!["{\"groups\":[{\"name\":\"拉桿\",\"members\":[1]}]}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish_ungrouped(&app, &a.student, &act, &ai, &pool, 2).await;

    let d = class(&app, &a.teacher).await;
    assert_eq!(d["completed"], 1);
    assert!(
        d["activities"][0]["topics"][0]["claims"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(d["activities"][0]["topics"][0]["ungrouped"], 1);

    let (status, _) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let d = class(&app, &a.teacher).await;
    assert_eq!(d["activities"][0]["topics"][0]["claims"][0]["name"], "拉桿");
    assert_eq!(d["activities"][0]["topics"][0]["ungrouped"], 0);
    let reqs = ai.requests.lock().unwrap();
    assert!(reqs[2].system.contains("1. 該拉桿"));
}

#[sqlx::test]
async fn regroup_counts_against_the_ai_usage_limit_and_failures_are_refunded(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Fail,
        Reply(vec!["{\"groups\":[{\"name\":\"拉桿\",\"members\":[1]}]}"]),
    ]);
    let config = Config {
        ai_usage_max: 1,
        ..test_config()
    };
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish(&app, &a.student, &act, &ai, &pool, 2).await;
    let usage = |cookie: String| {
        let app = app.clone();
        async move {
            json_body(send(&app, get("/api/me/usage", Some(&cookie))).await).await["used"].clone()
        }
    };

    assert_eq!(
        regroup(&app, Some(&a.teacher), &act).await.0,
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(usage(a.teacher.clone()).await, 0);

    assert_eq!(
        regroup(&app, Some(&a.teacher), &act).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(usage(a.teacher.clone()).await, 1);
    let before = ai.request_count();
    let (status, body) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "ai_usage_exceeded");
    assert_eq!(ai.request_count(), before);
}

#[sqlx::test]
async fn regroup_is_for_teachers_and_keeps_old_groups_when_the_ai_fails(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Fail,
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish(&app, &a.student, &act, &ai, &pool, 2).await;

    for (cookie, status) in [
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(regroup(&app, cookie, &act).await.0, status);
    }
    assert_eq!(ai.request_count(), 2, "未授權的請求不能碰到 AI");

    let (status, body) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(body["error"]["code"], "ai_unavailable");
    assert_eq!(
        class(&app, &a.teacher).await["activities"][0]["topics"][0]["claims"][0]["name"],
        "拉桿"
    );

    let other = published_activity_with_topic(&app, &a, "說謊可以嗎").await;
    let (status, body) = regroup(&app, Some(&a.teacher), &other).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "no_claims");
    let (status, _) = regroup(&app, Some(&a.teacher), &uuid::Uuid::new_v4().to_string()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn the_smallest_groups_are_merged_into_other_and_admins_see_no_claims(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    let act_id: uuid::Uuid = act.parse().unwrap();
    for n in 1..=8_i32 {
        let (gid,): (uuid::Uuid,) = sqlx::query_as(
            "INSERT INTO claim_groups (activity_id, topic_id, name) VALUES ($1, (SELECT topic_id FROM activity_topics WHERE activity_id = $1 ORDER BY position LIMIT 1), $2) RETURNING id",
        )
        .bind(act_id)
        .bind(format!("主張{n}"))
        .fetch_one(&pool)
        .await
        .unwrap();
        for i in 0..n {
            sqlx::query(
                "WITH u AS (INSERT INTO users (email) VALUES ($5) RETURNING id),
                      c AS (INSERT INTO conversations (user_id, activity_id, topic_id, classroom_id, title, status, ended_at)
                            SELECT id, $1, (SELECT topic_id FROM activity_topics WHERE activity_id = $1 ORDER BY position LIMIT 1), (SELECT classroom_id FROM activities WHERE id = $1),
                                   '電車難題', 'ended', now() FROM u RETURNING id)
                 INSERT INTO summaries (conversation_id, status, stance, reasons, claim,
                                        claim_group_id, completed_at)
                 SELECT id, 'ready', 's', $3, $4, $2, now() FROM c",
            )
            .bind(act_id)
            .bind(gid)
            .bind(format!("理由{n}"))
            .bind(format!("主張{n}"))
            .bind(format!("s{n}-{i}@example.com"))
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    let d = class(&app, &a.teacher).await;
    let claims = d["activities"][0]["topics"][0]["claims"]
        .as_array()
        .unwrap();
    assert_eq!(claims.len(), 7);
    let names: Vec<&str> = claims[..6]
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["主張8", "主張7", "主張6", "主張5", "主張4", "主張3"]
    );
    assert_eq!(claims[6]["other"], true);
    assert!(claims[6]["name"].is_null());
    assert_eq!(claims[6]["count"], 2 + 1);
    assert_eq!(claims[0]["reasons"], json!(["理由8"]), "同樣的理由只列一次");

    let d = class(&app, &a.admin).await;
    assert_eq!(d["masked"], true);
    assert!(d["activities"].as_array().unwrap().is_empty());
}

#[sqlx::test]
async fn students_and_teachers_see_the_claim_but_admins_get_the_masked_text(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish(&app, &a.student, &act, &ai, &pool, 2).await;

    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    assert_eq!(list[0]["claim"], "該拉桿");
    let list = all_items(&app, "/api/summaries", &a.admin).await;
    assert_eq!(list[0]["claim"], "message");
    let me = json_body(send(&app, get("/api/dashboard/me", Some(&a.student))).await).await;
    assert_eq!(me["recent"][0]["claim"], "該拉桿");
}

#[sqlx::test]
async fn groups_are_scoped_to_the_activity_not_the_topic(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let s2 = summary("該拉桿", "理由乙");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Reply(vec![Box::leak(s2.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let topic = seed_topic("電車難題").await;
    let act1 = publish_activity(&app, &a, "第一週", &topic).await;
    let act2 = publish_activity(&app, &a, "第二週", &topic).await;
    finish(&app, &a.student, &act1, &ai, &pool, 2).await;
    finish(&app, &student2, &act2, &ai, &pool, 4).await;

    let d = class(&app, &a.teacher).await;
    let activities = d["activities"].as_array().unwrap();
    assert_eq!(activities.len(), 2, "同一題目的兩個活動分開彙整");
    for act in activities {
        assert_eq!(act["completed"], 1);
        assert_eq!(act["topics"][0]["claims"][0]["name"], "拉桿");
        assert_eq!(act["topics"][0]["claims"][0]["count"], 1);
    }
    let reqs = ai.requests.lock().unwrap();
    assert!(!reqs[3].system.contains("- 拉桿"));
}

#[sqlx::test]
async fn regroup_may_wait_for_the_ai_longer_than_the_general_timeout(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Hang,
    ]);
    let seed = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&seed).await;
    let act = published_activity_with_topic(&seed, &a, "電車難題").await;
    finish(&seed, &a.student, &act, &ai, &pool, 2).await;

    let config = Config {
        // flaky-ok: 第三次呼叫是 Hang（永不回應），首字逾時必定觸發；機器慢只會更晚失敗，預期的 ai_unavailable 不變
        ai_first_token_timeout: Duration::from_millis(300),
        // flaky-ok: 同上，Hang 永不回應，總逾時也必定觸發
        ai_total_timeout: Duration::from_millis(600),
        ..short_timeout()
    };
    let app = test_app_with_config(pool, ai, config);
    let (status, body) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(body["error"]["code"], "ai_unavailable");
}

#[sqlx::test]
async fn regroup_uses_the_teachers_language_not_the_first_conversations(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Fail,
        Reply(vec!["{\"groups\":[{\"name\":\"Pull\",\"members\":[1]}]}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish_ungrouped(&app, &a.student, &act, &ai, &pool, 2).await;
    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/me",
            Some(&a.teacher),
            Some(json!({"language": "en"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let (status, _) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let reqs = ai.requests.lock().unwrap();
    assert!(
        reqs[2].system.contains("only in English"),
        "group names follow the teacher's language: {}",
        reqs[2].system
    );
    assert_eq!(reqs[2].messages[0].content, "Please group the claims.");
}

#[sqlx::test]
async fn incremental_grouping_names_groups_in_the_classroom_owners_language(pool: PgPool) {
    let s1 = summary("該拉桿", "理由甲");
    let s2 = summary("Pull the lever", "reason b");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(s1.into_boxed_str())]),
        Reply(vec!["{\"group\":\"Palanca\"}"]),
        Reply(vec![Box::leak(s2.into_boxed_str())]),
        Reply(vec!["{\"group\":\"Palanca\"}"]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let patch_language = |cookie: String, language: &'static str| {
        let app = app.clone();
        async move {
            let res = send(
                &app,
                json_req(
                    "PATCH",
                    "/api/me",
                    Some(&cookie),
                    Some(json!({"language": language})),
                ),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
        }
    };
    patch_language(a.teacher.clone(), "es").await;
    patch_language(student2.clone(), "en").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    finish(&app, &a.student, &act, &ai, &pool, 2).await;
    finish(&app, &student2, &act, &ai, &pool, 4).await;

    let reqs = ai.requests.lock().unwrap();
    for assign in [&reqs[1], &reqs[3]] {
        assert!(
            assign.system.contains("únicamente en español"),
            "group names follow the classroom owner's language: {}",
            assign.system
        );
    }
}

/// 動態維度對話（`EXPLORATION_DYNAMIC_ALL=true`）與舊對話的混合分群。
/// 正式環境 2026-12-22 起新對話都走動態維度；活動內早先完成的舊對話不會變，兩種對話的主張要分到同一組群。
fn dynamic_config() -> Config {
    let mut config = test_config();
    config.exploration_dynamic_all = true;
    config
}

/// 開對話並結束它。`dynamic = false` 時刪掉探索狀態，模擬改版前建立、沒有動態維度的舊對話。
async fn end_conversation_as(
    app: &Router,
    cookie: &str,
    activity: &str,
    ai: &Arc<FakeAi>,
    pool: &PgPool,
    n: usize,
    dynamic: bool,
) -> String {
    let conv = start_from_activity(app, cookie, activity).await;
    let id: uuid::Uuid = conv.parse().unwrap();
    if !dynamic {
        sqlx::query("DELETE FROM exploration_states WHERE conversation_id = $1")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }
    let mode: Option<String> =
        sqlx::query_scalar("SELECT mode FROM exploration_states WHERE conversation_id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await
            .unwrap();
    assert_eq!(
        mode.as_deref(),
        dynamic.then_some("local_active"),
        "對話的維度模式與測試設定不符"
    );
    seed_student_message(pool, &conv, "我的想法").await;
    send(
        app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/end"),
            Some(cookie),
            None,
        ),
    )
    .await;
    wait_for_requests(ai, n).await;
    conv
}

#[sqlx::test]
async fn dynamic_and_legacy_conversations_in_one_activity_share_a_group(pool: PgPool) {
    let legacy = summary("該拉桿", "救五人比救一人重要");
    let dynamic = summary("應該拉桿", "結果最重要");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(legacy.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Reply(vec![Box::leak(dynamic.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), dynamic_config());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;

    let old = end_conversation_as(&app, &a.student, &act, &ai, &pool, 2, false).await;
    wait_for_group(&pool, &old).await;
    let new = end_conversation_as(&app, &student2, &act, &ai, &pool, 4, true).await;
    wait_for_group(&pool, &new).await;

    let d = class(&app, &a.teacher).await;
    let topic = &d["activities"][0]["topics"][0];
    let claims = topic["claims"].as_array().unwrap();
    assert_eq!(claims.len(), 1, "新舊對話的主張歸成同一群：{claims:?}");
    assert_eq!(claims[0]["name"], "拉桿");
    assert_eq!(claims[0]["count"], 2);
    assert_eq!(topic["ungrouped"], 0);

    let reqs = ai.requests.lock().unwrap();
    assert!(
        reqs[3].system.contains("- 拉桿"),
        "動態對話分組時看得到舊對話已建立的群組名稱"
    );
    assert_eq!(reqs[3].messages[0].content, "應該拉桿");
}

#[sqlx::test]
async fn dynamic_conversations_grouped_first_are_seen_by_later_legacy_ones(pool: PgPool) {
    let dynamic = summary("該拉桿", "理由甲");
    let legacy = summary("應該拉桿", "理由乙");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(dynamic.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Reply(vec![Box::leak(legacy.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), dynamic_config());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;

    let new = end_conversation_as(&app, &a.student, &act, &ai, &pool, 2, true).await;
    wait_for_group(&pool, &new).await;
    let old = end_conversation_as(&app, &student2, &act, &ai, &pool, 4, false).await;
    wait_for_group(&pool, &old).await;

    let d = class(&app, &a.teacher).await;
    let topic = &d["activities"][0]["topics"][0];
    assert_eq!(topic["claims"].as_array().unwrap().len(), 1);
    assert_eq!(topic["claims"][0]["count"], 2);
    assert_eq!(topic["ungrouped"], 0);
}

#[sqlx::test]
async fn dynamic_conversation_without_a_position_joins_the_unclear_group_with_legacy_ones(
    pool: PgPool,
) {
    let legacy = summary("未明確表態", "只說都可以");
    let dynamic = summary("未明確表態", "附和引導者");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(legacy.into_boxed_str())]),
        Reply(vec![Box::leak(dynamic.into_boxed_str())]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), dynamic_config());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;

    let old = end_conversation_as(&app, &a.student, &act, &ai, &pool, 1, false).await;
    wait_for_group(&pool, &old).await;
    let new = end_conversation_as(&app, &student2, &act, &ai, &pool, 2, true).await;
    wait_for_group(&pool, &new).await;

    assert_eq!(ai.request_count(), 2, "沒有表態的主張不交給 AI 分組");
    let d = class(&app, &a.teacher).await;
    let topic = &d["activities"][0]["topics"][0];
    assert_eq!(topic["claims"].as_array().unwrap().len(), 1);
    assert_eq!(topic["claims"][0]["count"], 2);
}

/// 老師按「重新分組」時，動態維度與舊對話的主張一起送出、一起分組。
#[sqlx::test]
async fn regroup_includes_dynamic_and_legacy_claims_together(pool: PgPool) {
    let legacy = summary("該拉桿", "理由甲");
    let dynamic = summary("不該拉桿", "理由乙");
    let ai = FakeAi::with(vec![
        Reply(vec![Box::leak(legacy.into_boxed_str())]),
        Reply(vec!["{\"group\":\"拉桿\"}"]),
        Reply(vec![Box::leak(dynamic.into_boxed_str())]),
        Reply(vec!["{\"group\":\"不拉桿\"}"]),
        Reply(vec![
            "{\"groups\":[{\"name\":\"拉桿派\",\"members\":[1]},{\"name\":\"不拉桿派\",\"members\":[2]}]}",
        ]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), dynamic_config());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    let old = end_conversation_as(&app, &a.student, &act, &ai, &pool, 2, false).await;
    wait_for_group(&pool, &old).await;
    let new = end_conversation_as(&app, &student2, &act, &ai, &pool, 4, true).await;
    wait_for_group(&pool, &new).await;

    let (status, _) = regroup(&app, Some(&a.teacher), &act).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    {
        let reqs = ai.requests.lock().unwrap();
        let prompt = &reqs[4].system;
        assert!(
            prompt.contains("該拉桿") && prompt.contains("不該拉桿"),
            "重新分組要同時帶上舊對話與動態對話的主張：{prompt}"
        );
    }
    let d = class(&app, &a.teacher).await;
    let topic = &d["activities"][0]["topics"][0];
    assert_eq!(topic["claims"].as_array().unwrap().len(), 2);
    assert_eq!(topic["ungrouped"], 0);
}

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

/// 直接寫入 `count` 位合成學生在活動第一題的總結；`group` 為 `None` 表示尚未歸群。
async fn seed_claims(
    pool: &PgPool,
    activity: uuid::Uuid,
    group: Option<&str>,
    claim: &str,
    count: usize,
) {
    let mut group_id: Option<uuid::Uuid> = None;
    if let Some(name) = group {
        group_id = sqlx::query_scalar(
            "INSERT INTO claim_groups (activity_id, topic_id, name)
             VALUES ($1, (SELECT topic_id FROM activity_topics WHERE activity_id = $1 ORDER BY position LIMIT 1), $2)
             ON CONFLICT (activity_id, topic_id, name) DO UPDATE SET name = EXCLUDED.name
             RETURNING id",
        )
        .bind(activity)
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap();
    }
    for _ in 0..count {
        sqlx::query(
            "WITH u AS (INSERT INTO users (email) VALUES ($5) RETURNING id),
                  c AS (INSERT INTO conversations (user_id, activity_id, topic_id, classroom_id, title, status, ended_at)
                        SELECT id, $1, (SELECT topic_id FROM activity_topics WHERE activity_id = $1 ORDER BY position LIMIT 1), (SELECT classroom_id FROM activities WHERE id = $1),
                               '電車難題', 'ended', now() FROM u RETURNING id)
             INSERT INTO summaries (conversation_id, status, stance, reasons, claim,
                                    claim_group_id, completed_at)
             SELECT id, 'ready', 's', $3, $4, $2, now() FROM c",
        )
        .bind(activity)
        .bind(group_id)
        .bind(format!("{claim}的理由"))
        .bind(claim)
        .bind(format!("{}@example.com", uuid::Uuid::new_v4()))
        .execute(pool)
        .await
        .unwrap();
    }
}

#[sqlx::test]
async fn the_smallest_groups_are_merged_into_other_and_admins_see_no_claims(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    let act_id: uuid::Uuid = act.parse().unwrap();
    for n in 1..=8_usize {
        let name = format!("主張{n}");
        seed_claims(&pool, act_id, Some(&name), &name, n).await;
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
    assert_eq!(
        claims[0]["reasons"],
        json!(["主張8的理由"]),
        "同樣的理由只列一次"
    );
    assert!(
        claims.iter().all(|c| c["no_position"] == false),
        "沒有未表態者時不標記任何群組"
    );

    let d = class(&app, &a.admin).await;
    assert_eq!(d["masked"], true);
    assert!(d["activities"][0]["topics"][0].get("claims").is_none());
    assert!(!d.to_string().contains("主張"), "主張與理由都不得出現");
}

#[sqlx::test]
async fn no_position_groups_are_flagged_and_never_merged_into_other(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    let act_id: uuid::Uuid = act.parse().unwrap();
    // 8 群實質主張（2 到 9 人），三種語言的未表態群各 1 人，是人數最少的群
    for n in 2..=9_usize {
        let name = format!("主張{n}");
        seed_claims(&pool, act_id, Some(&name), &name, n).await;
    }
    let unclear = ["未明確表態", "No clear position", "Sin postura clara"];
    for name in unclear {
        seed_claims(&pool, act_id, Some(name), name, 1).await;
    }
    // 尚未歸群的未表態者，只算在 students_without_position
    seed_claims(&pool, act_id, None, "未明確表態。", 1).await;
    // 群組和主張對不上：未表態者不留在實質主張群，實質主張也不算進未表態群
    seed_claims(&pool, act_id, Some("主張9"), "No clear position", 1).await;
    seed_claims(&pool, act_id, Some("未明確表態"), "其實有主張", 1).await;

    let d = class(&app, &a.teacher).await;
    let topic = &d["activities"][0]["topics"][0];
    let claims = topic["claims"].as_array().unwrap();
    let (no_position, stated): (Vec<&Value>, Vec<&Value>) =
        claims.iter().partition(|c| c["no_position"] == true);

    let stated: Vec<(Option<&str>, bool, i64)> = stated
        .iter()
        .map(|c| {
            (
                c["name"].as_str(),
                c["other"].as_bool().unwrap(),
                c["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        stated,
        [
            (Some("主張9"), false, 9),
            (Some("主張8"), false, 8),
            (Some("主張7"), false, 7),
            (Some("主張6"), false, 6),
            (Some("主張5"), false, 5),
            (Some("主張4"), false, 4),
            (None, true, 3 + 2),
        ],
        "未表態群不佔實質主張的六個名額，也不併進其他"
    );
    let mut names: Vec<&str> = no_position
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["No clear position", "Sin postura clara", "未明確表態"]
    );
    assert!(
        no_position
            .iter()
            .all(|c| c["count"] == 1 && c["other"] == false)
    );

    assert_eq!(topic["students_without_position"], 3 + 1 + 1);
    assert_eq!(topic["ungrouped"], 1, "未表態群裡的實質主張視為尚未分組");
    let shown = stated.iter().map(|(_, _, count)| count).sum::<i64>()
        + topic["ungrouped"].as_i64().unwrap()
        + topic["students_without_position"].as_i64().unwrap();
    assert_eq!(shown, topic["students_participating"].as_i64().unwrap());

    let d = class(&app, &a.admin).await;
    assert_eq!(d["masked"], true);
    assert_eq!(
        d["activities"][0]["topics"][0]["students_participating"],
        topic["students_participating"]
    );
    for name in unclear {
        assert!(!d.to_string().contains(name));
    }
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
        dynamic.then_some("dynamic"),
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

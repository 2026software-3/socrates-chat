use crate::common;

use std::time::Duration;

use axum::{Router, http::StatusCode};
use common::Script::*;
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;

const AGREE: &str = "{\"stance\":\"會拉桿\",\"reasons\":\"救五人\",\"claim\":\"該拉桿\"}";
const DISAGREE: &str = "{\"stance\":\"不拉\",\"reasons\":\"不能殺人\",\"claim\":\"不拉桿\"}";
const GROUP_PULL: &str = "{\"group\":\"拉桿\"}";
const GROUP_NOT_PULL: &str = "{\"group\":\"不拉桿\"}";
const NO_CLASS: &str = "{\"stance\":\"還在想\",\"reasons\":\"不確定\",\"turning_points\":\"無\"}";

async fn settle_grouping(pool: &PgPool, conv: &str) {
    let id: uuid::Uuid = conv.parse().unwrap();
    for _ in 0..400 {
        let (done,): (bool,) = sqlx::query_as(
            "SELECT s.claim IS NULL OR s.claim_group_id IS NOT NULL OR c.activity_id IS NULL
             FROM summaries s JOIN conversations c ON c.id = s.conversation_id
             WHERE s.conversation_id = $1",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
        if done {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("claim grouping did not finish");
}

async fn finished_conversation(app: &Router, cookie: &str, source: Value, pool: &PgPool) -> String {
    let res = send(
        app,
        json_req("POST", "/api/conversations", Some(cookie), Some(source)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let conv = json_body(res).await["id"].as_str().unwrap().to_string();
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
    settled_summary(app, cookie, &conv).await;
    settle_grouping(pool, &conv).await;
    conv
}

async fn add_teacher(app: &Router, admin: &str, sub: &str, email: &str) -> String {
    let body = Some(json!({"email": email}));
    let res = send(
        app,
        json_req("POST", "/api/admin/teachers", Some(admin), body),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    login_as(app, sub, email).await
}

async fn create_topic(app: &Router, cookie: &str, title: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/topics",
            Some(cookie),
            Some(json!({"title": title})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

struct Seeded {
    app: Router,
    a: Actors,
    ai: std::sync::Arc<FakeAi>,
    act1: String,
    act2: String,
}

async fn seeded(pool: PgPool) -> Seeded {
    let ai = FakeAi::with(vec![
        Reply(vec![AGREE]),
        Reply(vec![GROUP_PULL]),
        Reply(vec![DISAGREE]),
        Reply(vec![GROUP_NOT_PULL]),
        Reply(vec![NO_CLASS]),
        Reply(vec![AGREE]),
    ]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;
    let act1 = published_activity_with_topic(&app, &a, "電車難題").await;
    let act2 = published_activity_with_topic(&app, &a, "說謊可以嗎").await;
    finished_conversation(&app, &a.student, json!({"activity_id": act1}), &pool).await;
    finished_conversation(&app, &student2, json!({"activity_id": act1}), &pool).await;
    finished_conversation(&app, &a.student, json!({"activity_id": act2}), &pool).await;
    let practice = seed_topic("自由意志").await;
    finished_conversation(&app, &a.student, json!({"topic_id": practice}), &pool).await;
    Seeded {
        app,
        a,
        ai,
        act1,
        act2,
    }
}

#[sqlx::test]
async fn teachers_manage_the_topic_bank(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let id = create_topic(&app, &a.teacher, "  電車難題  ").await;

    let list = json_body(send(&app, get("/api/topics", Some(&a.teacher))).await).await;
    assert_eq!(list[0]["title"], "電車難題");
    let res = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/topics/{id}"),
            Some(&a.teacher),
            Some(json!({"is_active": false})),
        ),
    )
    .await;
    assert_eq!(json_body(res).await["is_active"], false);
    let avail = json_body(send(&app, get("/api/catalog", Some(&a.student))).await).await;
    assert!(avail["topics"].as_array().unwrap().is_empty());

    let blank = send(
        &app,
        json_req(
            "POST",
            "/api/topics",
            Some(&a.teacher),
            Some(json!({"title": " "})),
        ),
    )
    .await;
    assert_eq!(blank.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn topic_bank_is_closed_to_students_and_outsiders(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let id = create_topic(&app, &a.teacher, "T").await;
    for (cookie, status) in [
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(
            send(&app, get("/api/topics", cookie)).await.status(),
            status
        );
        for (m, p, b) in [
            ("POST", "/api/topics".to_string(), json!({"title": "x"})),
            ("PATCH", format!("/api/topics/{id}"), json!({"title": "x"})),
        ] {
            let res = send(&app, json_req(m, &p, cookie, Some(b))).await;
            assert_eq!(res.status(), status, "{m} {p}");
        }
    }
}

#[sqlx::test]
async fn builtin_trolley_problem_is_seeded_once_and_respects_edits(pool: PgPool) {
    use socrates_chat_backend::catalog::seed_builtin_topics;
    seed_builtin_topics(&pool).await.unwrap();
    seed_builtin_topics(&pool).await.unwrap();
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;

    let avail = json_body(send(&app, get("/api/catalog", Some(&a.student))).await).await;
    let topics = avail["topics"].as_array().unwrap();
    assert_eq!(topics.len(), 1, "重複啟動不會重複建立");
    assert_eq!(topics[0]["title"], "電車難題");
    assert!(
        topics[0]["guiding_questions"][0]
            .as_str()
            .unwrap()
            .contains("拉桿")
    );

    let id = topics[0]["id"].as_str().unwrap();
    send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/topics/{id}"),
            Some(&a.teacher),
            Some(json!({"title": "改過的題目", "is_active": false})),
        ),
    )
    .await;
    seed_builtin_topics(&pool).await.unwrap();
    let all = json_body(send(&app, get("/api/topics", Some(&a.teacher))).await).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(all[0]["title"], "改過的題目");
    assert_eq!(all[0]["is_active"], false);
}

#[sqlx::test]
async fn summary_has_a_claim_but_no_school_classification(pool: PgPool) {
    let Seeded { app, a, .. } = seeded(pool).await;
    let list = all_items(&app, "/api/summaries", &a.teacher).await;
    let claims: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["claim"].clone())
        .collect();
    assert!(claims.contains(&json!("不拉桿")) && claims.contains(&json!("該拉桿")));
    assert!(claims.contains(&Value::Null), "沒有主張的總結照常列出");
    for r in list.as_array().unwrap() {
        assert!(r.get("framework").is_none() && r.get("framework_scores").is_none());
    }
    let conv = json_body(send(&app, get("/api/conversations", Some(&a.student))).await).await;
    let id = conv["items"][0]["id"].as_str().unwrap();
    let s = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/summary"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert!(s.get("framework").is_none() && s.get("framework_scores").is_none());
}

#[sqlx::test]
async fn class_distribution_is_per_activity_and_ignores_practice(pool: PgPool) {
    let Seeded {
        app,
        a,
        ai,
        act1,
        act2,
    } = seeded(pool).await;
    let d = json_body(send(&app, get("/api/dashboard/class", Some(&a.teacher))).await).await;
    assert_eq!(d["masked"], false);
    assert_eq!(d["students_total"], 2);
    assert_eq!(d["students_participating"], 2);
    assert_eq!(d["completed"], 3, "個人練習不列入教師的彙整");
    assert!(d.get("frameworks").is_none() && d.get("radar").is_none());

    let activities = d["activities"].as_array().unwrap();
    assert_eq!(activities.len(), 2);
    assert_eq!(activities[0]["activity_id"], act1.as_str());
    assert_eq!(activities[0]["title"], "電車難題", "完成場數多的在前");
    assert_eq!(activities[0]["completed"], 2);
    assert!(activities[0].get("radar").is_none());
    let claims = activities[0]["topics"][0]["claims"].as_array().unwrap();
    let names: Vec<&str> = claims.iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["不拉桿", "拉桿"]);
    assert!(claims[0].get("radar").is_none());
    assert_eq!(activities[1]["activity_id"], act2.as_str());
    assert_eq!(activities[1]["completed"], 1);
    assert!(
        activities[1]["topics"][0]["claims"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let missing = &activities[1]["topics"][0];
    assert_eq!(missing["students_participating"], 1);
    assert_eq!(
        missing["students_without_position"], 0,
        "模型漏填主張不代表未表態"
    );
    assert_eq!(missing["ungrouped"], 0);
    assert_eq!(ai.request_count(), 6);
}

#[sqlx::test]
async fn topic_counts_use_ready_claims_independently_of_group_assignment(pool: PgPool) {
    let Seeded { app, a, act1, .. } = seeded(pool.clone()).await;
    let student3 = add_student(&app, &a, "third", "third@example.com").await;
    let student4 = add_student(&app, &a, "fourth", "fourth@example.com").await;
    let student5 = add_student(&app, &a, "fifth", "fifth@example.com").await;
    // 模擬分組尚未完成，以及總結未就緒的狀態。
    for (cookie, status, claim) in [
        (&student3, "ready", "「NO CLEAR POSITION.」"),
        (&student4, "ready", "Sin postura clara"),
        (&student5, "pending", "未明確表態"),
    ] {
        let id = start_from_activity(&app, cookie, &act1)
            .await
            .parse::<uuid::Uuid>()
            .unwrap();
        sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO summaries (conversation_id, status, stance, reasons, claim, completed_at)
             VALUES ($1, $2, '測試立場', '測試理由', $3, CASE WHEN $2 = 'ready' THEN now() END)",
        )
        .bind(id)
        .bind(status)
        .bind(claim)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE summaries SET claim_group_id = NULL WHERE claim = '不拉桿'")
        .execute(&pool)
        .await
        .unwrap();

    let d = json_body(send(&app, get("/api/dashboard/class", Some(&a.teacher))).await).await;
    let topic = &d["activities"][0]["topics"][0];
    assert_eq!(topic["completed"], 4);
    assert_eq!(topic["students_participating"], 4);
    assert_eq!(topic["students_without_position"], 2);
    assert_eq!(topic["ungrouped"], 1);
    assert_eq!(topic["claims"].as_array().unwrap().len(), 1);
    assert!(!d.to_string().contains("@example.com"));
}

/// 管理者的回應：主張一律遮蔽，只給參與人數。整份比對，多出任何欄位都會失敗。
fn participation(students: (i64, i64), activities: Value) -> Value {
    json!({
        "masked": true,
        "students_total": students.0,
        "students_participating": students.1,
        "activities": activities,
    })
}

async fn classroom_dashboard(app: &Router, cookie: &str, classroom: &str) -> Value {
    let path = format!("/api/dashboard/class?classroom_id={classroom}");
    let res = send(app, get(&path, Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await
}

#[sqlx::test]
async fn admins_see_participation_counts_without_claims_or_students(pool: PgPool) {
    let Seeded {
        app, a, act1, act2, ..
    } = seeded(pool).await;
    let teacher = classroom_dashboard(&app, &a.teacher, &a.classroom).await;
    let topic = |activity: usize| teacher["activities"][activity]["topics"][0]["topic_id"].clone();
    // 同一位學生參與兩個活動，總數只計一次；個人練習的題目不列入
    let expected = participation(
        (2, 2),
        json!([
            {"activity_id": act1, "title": "電車難題", "topics": [
                {"topic_id": topic(0), "title": "電車難題", "students_participating": 2},
            ]},
            {"activity_id": act2, "title": "說謊可以嗎", "topics": [
                {"topic_id": topic(1), "title": "說謊可以嗎", "students_participating": 1},
            ]},
        ]),
    );
    let admin = classroom_dashboard(&app, &a.admin, &a.classroom).await;
    assert_eq!(admin, expected);
    let all = json_body(send(&app, get("/api/dashboard/class", Some(&a.admin))).await).await;
    assert_eq!(all, expected, "不帶教室時涵蓋全部教室");

    let shown_to_teacher = teacher.to_string();
    let body = admin.to_string();
    let secrets = ["不拉桿", "拉桿", "救五人", "不能殺人"];
    for (i, secret) in secrets.iter().enumerate() {
        assert!(shown_to_teacher.contains(secret), "secrets[{i}] missing");
        assert!(!body.contains(secret), "secrets[{i}] was sent to an admin");
    }
    assert!(!body.contains("自由意志") && !body.contains("@example.com"));
}

#[sqlx::test]
async fn admin_participation_is_empty_without_activities_and_zero_without_participants(
    pool: PgPool,
) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let admin = classroom_dashboard(&app, &a.admin, &a.classroom).await;
    assert_eq!(admin, participation((1, 0), json!([])));

    let act = published_activity_with_topic(&app, &a, "電車難題").await;
    // 對話已開始但沒有總結，不算參與
    start_from_activity(&app, &a.student, &act).await;
    let admin = classroom_dashboard(&app, &a.admin, &a.classroom).await;
    let topic = admin["activities"][0]["topics"][0]["topic_id"].clone();
    assert!(topic.is_string());
    assert_eq!(
        admin,
        participation(
            (1, 0),
            json!([{"activity_id": act, "title": "電車難題", "topics": [
                {"topic_id": topic, "title": "電車難題", "students_participating": 0},
            ]}])
        )
    );
}

#[sqlx::test]
async fn admin_participation_keeps_students_removed_from_the_roster(pool: PgPool) {
    let Seeded { app, a, .. } = seeded(pool).await;
    let path = format!(
        "/api/classrooms/{}/roster/student2@example.com",
        a.classroom
    );
    let res = send(&app, json_req("DELETE", &path, Some(&a.teacher), None)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let teacher = classroom_dashboard(&app, &a.teacher, &a.classroom).await;
    let admin = classroom_dashboard(&app, &a.admin, &a.classroom).await;
    assert_eq!(admin["students_total"], 1);
    for d in [&teacher, &admin] {
        assert_eq!(d["students_participating"], 2, "範圍與教師端相同");
        assert_eq!(d["activities"][0]["topics"][0]["students_participating"], 2);
    }
}

#[sqlx::test]
async fn class_dashboard_is_closed_to_students_outsiders_and_other_teachers(pool: PgPool) {
    let Seeded { app, a, .. } = seeded(pool).await;
    let other = add_teacher(&app, &a.admin, "sub-t2", "teacher2@example.com").await;
    let scoped = format!("/api/dashboard/class?classroom_id={}", a.classroom);
    for path in ["/api/dashboard/class", scoped.as_str()] {
        for (cookie, status) in [
            (Some(a.student.as_str()), StatusCode::FORBIDDEN),
            (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
            (None, StatusCode::UNAUTHORIZED),
        ] {
            assert_eq!(send(&app, get(path, cookie)).await.status(), status);
        }
    }
    assert_eq!(
        send(&app, get(&scoped, Some(&other))).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn teachers_and_admins_cannot_take_part_in_discussions(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let t = create_topic(&app, &a.teacher, "T").await;
    for cookie in [&a.teacher, &a.admin] {
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/conversations",
                Some(cookie),
                Some(json!({"topic_id": t})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        for path in ["/api/catalog", "/api/conversations", "/api/dashboard/me"] {
            let res = send(&app, get(path, Some(cookie))).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(json_body(res).await["error"]["code"], "forbidden");
        }
    }
    let d = json_body(send(&app, get("/api/dashboard/class", Some(&a.teacher))).await).await;
    assert_eq!(d["completed"], 0);
}

#[sqlx::test]
async fn personal_dashboard_counts_only_my_own_conversations(pool: PgPool) {
    let Seeded { app, a, .. } = seeded(pool.clone()).await;
    sqlx::query(
        r#"UPDATE topics SET translations = '{"en":{"title":"Localized dashboard title"}}'"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    let localized =
        json_body(send(&app, get("/api/dashboard/me?language=en", Some(&a.student))).await).await;
    assert!(
        localized["recent"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["title"] == "Localized dashboard title")
    );
    let d = json_body(send(&app, get("/api/dashboard/me", Some(&a.student))).await).await;
    assert_eq!(d["total_conversations"], 3);
    assert_eq!(d["total_turns"], 3);
    assert_eq!(d["completed"], 3);
    assert!(d.get("radar").is_none() && d.get("frameworks").is_none());
    let recent = d["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 3);
    assert!(
        recent.iter().all(|row| row.get("stage").is_none()),
        "{recent:?}"
    );
    let recent = d["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 3);
    assert!(recent[0]["title"].is_string());
    assert!(recent[0]["stance"].is_string());
    for r in recent {
        assert!(r.get("framework").is_none() && r.get("framework_scores").is_none());
    }

    for (cookie, status) in [
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(
            send(&app, get("/api/dashboard/me", cookie)).await.status(),
            status
        );
    }
}

#[sqlx::test]
async fn personal_dashboard_counts_active_windows_and_points_earned(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let student2 = add_student(&app, &a, "sub-student2", "student2@example.com").await;

    let act = published_activity_with_topic(&app, &a, "教室題目").await;
    let topic_active = seed_topic("進行中練習").await;
    let topic_failed = seed_topic("總結失敗練習").await;
    let topic_7d_out = seed_topic("超過7天練習").await;
    let topic_30d_in = seed_topic("30天邊界內練習").await;
    let topic_30d_out = seed_topic("超過30天練習").await;

    // 1. 進行中對話（status = 'active'，應計入 in_progress、7d、30d、total）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic_active})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let conv_active: uuid::Uuid = json_body(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // 從剛建立的對話直接取得 student1 的 user_id，不依賴寫死的 email
    let (student1_id,): (uuid::Uuid,) =
        sqlx::query_as("SELECT user_id FROM conversations WHERE id = $1")
            .bind(conv_active)
            .fetch_one(&pool)
            .await
            .unwrap();

    // 2. 已結束但總結失敗（status = 'ended'，不應計入 in_progress 與 completed）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic_failed})),
        ),
    )
    .await;
    let conv_failed: uuid::Uuid = json_body(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(conv_failed)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO summaries (conversation_id, status)
         VALUES ($1, 'failed')",
    )
    .bind(conv_failed)
    .execute(&pool)
    .await
    .unwrap();

    // 3. 教室活動對話：設為 6 天 23 小時前（7 天邊界內）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"activity_id": act})),
        ),
    )
    .await;
    let conv_7d_in: uuid::Uuid = json_body(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query(
        "UPDATE conversations
         SET status = 'ended',
             created_at = now() - interval '6 days 23 hours',
             ended_at = now() - interval '6 days 23 hours'
         WHERE id = $1",
    )
    .bind(conv_7d_in)
    .execute(&pool)
    .await
    .unwrap();

    // 4. 個人練習對話：設為 7 天 1 小時前（剛超過 7 天邊界，仍在 30 天內）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic_7d_out})),
        ),
    )
    .await;
    let conv_7d_out: uuid::Uuid = json_body(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query(
        "UPDATE conversations
         SET status = 'ended',
             created_at = now() - interval '7 days 1 hour',
             ended_at = now() - interval '7 days 1 hour'
         WHERE id = $1",
    )
    .bind(conv_7d_out)
    .execute(&pool)
    .await
    .unwrap();

    // 5. 個人練習對話：設為 29 天 23 小時前（30 天邊界內）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic_30d_in})),
        ),
    )
    .await;
    let conv_30d_in: uuid::Uuid = json_body(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query(
        "UPDATE conversations
         SET status = 'ended',
             created_at = now() - interval '29 days 23 hours',
             ended_at = now() - interval '29 days 23 hours'
         WHERE id = $1",
    )
    .bind(conv_30d_in)
    .execute(&pool)
    .await
    .unwrap();

    // 6. 個人練習對話：設為 30 天 1 小時前（剛超過 30 天邊界，僅計入 total_conversations）
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic_30d_out})),
        ),
    )
    .await;
    let conv_30d_out: uuid::Uuid = json_body(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query(
        "UPDATE conversations
         SET status = 'ended',
             created_at = now() - interval '30 days 1 hour',
             ended_at = now() - interval '30 days 1 hour'
         WHERE id = $1",
    )
    .bind(conv_30d_out)
    .execute(&pool)
    .await
    .unwrap();

    // 7. 其他學生的進行中對話與點數（不可混入）
    let res2 = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&student2),
            Some(json!({"topic_id": topic_active})),
        ),
    )
    .await;
    let conv_other: uuid::Uuid = json_body(res2).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let (student2_id,): (uuid::Uuid,) =
        sqlx::query_as("SELECT user_id FROM conversations WHERE id = $1")
            .bind(conv_other)
            .fetch_one(&pool)
            .await
            .unwrap();

    // 8. 寫入點數異動紀錄（+10、+25 入帳，-15 扣點，管理者調整 +500／-500／+40 不計；points_earned 應為 35）
    sqlx::query(
        "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price)
         VALUES
           ($1, 10, '完成對話', 'conversation', 'c1', NULL),
           ($1, 25, '解鎖成就', 'achievement', 'a1', NULL),
           ($1, -15, '購買部件', 'purchase', 'p1', 15),
           ($1, 500, '誤加', 'admin_adjustment', 'adj1', NULL),
           ($1, -500, '更正', 'admin_adjustment', 'adj2', NULL),
           ($1, 40, '補發', 'admin_adjustment', 'adj3', NULL),
           ($2, 100, '他人點數', 'conversation', 'c2', NULL)",
    )
    .bind(student1_id)
    .bind(student2_id)
    .execute(&pool)
    .await
    .unwrap();

    let d = json_body(send(&app, get("/api/dashboard/me", Some(&a.student))).await).await;
    assert_eq!(d["total_conversations"], 6);
    assert_eq!(
        d["in_progress"], 1,
        "只有 status = 'active' 才算進行中，總結失敗不算"
    );
    assert_eq!(d["completed"], 0);
    assert_eq!(
        d["conversations_7d"], 3,
        "現在、總結失敗(剛建立)、6天23小時前共 3 場"
    );
    assert_eq!(
        d["conversations_30d"], 5,
        "上述 3 場加上 7天1小時前、29天23小時前共 5 場"
    );
    assert_eq!(
        d["points_earned"], 35,
        "只加總正數 delta（10 + 25），忽略扣點、管理者調整與他人紀錄"
    );
}

#[sqlx::test]
async fn personal_dashboard_still_counts_archived_conversations(pool: PgPool) {
    // 學生封存只從自己的清單隱藏，不影響統計（S-14）
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let topic = seed_topic("封存練習").await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": topic})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    let res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{id}/archive"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let list = json_body(send(&app, get("/api/conversations", Some(&a.student))).await).await;
    assert!(list["items"].as_array().unwrap().is_empty());
    let d = json_body(send(&app, get("/api/dashboard/me", Some(&a.student))).await).await;
    assert_eq!(d["total_conversations"], 1);
    assert_eq!(d["in_progress"], 1);
    assert_eq!(d["conversations_30d"], 1);
    assert_eq!(d["conversations_7d"], 1);
}

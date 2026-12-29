use crate::common;

use axum::http::StatusCode;
use common::*;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test]
async fn student_claims_completed_daily_task_once_and_unlocks_first_reward(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    socrates_chat_backend::achievements::record_completed_conversation(
        &pool,
        user_id,
        Uuid::new_v4(),
        chrono::Utc::now(),
    )
    .await
    .unwrap();

    let res = send(&app, get("/api/tasks", Some(&actors.student))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let tasks = json_body(res).await;
    let daily = tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == "daily_dialogue")
        .unwrap();
    assert_eq!(daily["progress"], 1);
    assert_eq!(daily["claimed"], false);
    let start = daily["period_start"].as_str().unwrap();
    let body = json!({"period_start": start});
    let claim = send(
        &app,
        json_req(
            "POST",
            "/api/tasks/daily_dialogue/claim",
            Some(&actors.student),
            Some(body.clone()),
        ),
    )
    .await;
    assert_eq!(claim.status(), StatusCode::OK);
    let repeated = send(
        &app,
        json_req(
            "POST",
            "/api/tasks/daily_dialogue/claim",
            Some(&actors.student),
            Some(body),
        ),
    )
    .await;
    assert_eq!(repeated.status(), StatusCode::CONFLICT);
    let rewards: Vec<(String, i32)> = sqlx::query_as("SELECT source_type, delta FROM point_ledger WHERE user_id = $1 ORDER BY source_type, delta")
        .bind(user_id).fetch_all(&pool).await.unwrap();
    assert_eq!(
        rewards,
        vec![
            ("achievement".into(), 10),
            ("achievement".into(), 10),
            ("task".into(), 5)
        ]
    );
}

#[sqlx::test]
async fn tasks_require_student_and_admin_configuration_requires_admin(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(send(&app, get("/api/tasks", cookie)).await.status(), status);
        assert_eq!(
            send(
                &app,
                json_req(
                    "POST",
                    "/api/tasks/daily_dialogue/claim",
                    cookie,
                    Some(json!({"period_start":"2026-01-01"}))
                )
            )
            .await
            .status(),
            status
        );
    }
    for cookie in [a.student.as_str(), a.teacher.as_str(), a.outsider.as_str()] {
        assert_eq!(
            send(&app, get("/api/admin/tasks", Some(cookie)))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &app,
                json_req(
                    "PATCH",
                    "/api/admin/tasks/daily_dialogue",
                    Some(cookie),
                    Some(json!({"goal":2,"reward":8}))
                )
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        send(&app, get("/api/admin/tasks", None)).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test]
async fn incomplete_expired_and_duplicate_claims_do_not_pay(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let daily = json_body(send(&app, get("/api/tasks", Some(&a.student))).await).await;
    let start = daily
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == "daily_dialogue")
        .unwrap()["period_start"]
        .as_str()
        .unwrap();
    let body = json!({"period_start":start});
    assert_eq!(
        send(
            &app,
            json_req(
                "POST",
                "/api/tasks/daily_dialogue/claim",
                Some(&a.student),
                Some(body.clone())
            )
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            &app,
            json_req(
                "POST",
                "/api/tasks/daily_dialogue/claim",
                Some(&a.student),
                Some(json!({"period_start":"2020-01-01"}))
            )
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM point_ledger WHERE source_type='task'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    socrates_chat_backend::achievements::record_completed_conversation(
        &pool,
        user_id,
        Uuid::new_v4(),
        chrono::Utc::now(),
    )
    .await
    .unwrap();
    let one = send(
        &app,
        json_req(
            "POST",
            "/api/tasks/daily_dialogue/claim",
            Some(&a.student),
            Some(body.clone()),
        ),
    );
    let two = send(
        &app,
        json_req(
            "POST",
            "/api/tasks/daily_dialogue/claim",
            Some(&a.student),
            Some(body),
        ),
    );
    let (one, two) = tokio::join!(one, two);
    let mut statuses = [one.status(), two.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger WHERE source_type='task' AND user_id=$1",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test]
async fn admin_updates_task_and_audits_changes(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    for body in [json!({"goal":0,"reward":8}), json!({"goal":1,"reward":0})] {
        assert_eq!(
            send(
                &app,
                json_req(
                    "PATCH",
                    "/api/admin/tasks/daily_dialogue",
                    Some(&a.admin),
                    Some(body)
                )
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
    }
    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/tasks/daily_dialogue",
            Some(&a.admin),
            Some(json!({"goal":2,"reward":8})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(
        (body["goal"].as_i64(), body["reward"].as_i64()),
        (Some(2), Some(8))
    );
    let audit: (serde_json::Value, serde_json::Value) = sqlx::query_as("SELECT old_value, new_value FROM audit_logs WHERE action='task_updated' AND target_email='daily_dialogue'").fetch_one(&pool).await.unwrap();
    assert_eq!(
        (audit.0["reward"].as_i64(), audit.1["reward"].as_i64()),
        (Some(5), Some(8))
    );
}

#[sqlx::test]
async fn daily_progress_uses_taipei_midnight_and_weekly_task_can_be_claimed(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("INSERT INTO achievement_completion_events (user_id, conversation_id, completed_at) SELECT $1, gen_random_uuid(), (((clock_timestamp() AT TIME ZONE 'Asia/Taipei')::date - 1)::timestamp AT TIME ZONE 'Asia/Taipei') + interval '23 hours 59 minutes 59 seconds'")
        .bind(user_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO achievement_completion_events (user_id, conversation_id, completed_at) SELECT $1, gen_random_uuid(), ((clock_timestamp() AT TIME ZONE 'Asia/Taipei')::date::timestamp AT TIME ZONE 'Asia/Taipei') FROM generate_series(1,5)")
        .bind(user_id).execute(&pool).await.unwrap();
    let list = json_body(send(&app, get("/api/tasks", Some(&a.student))).await).await;
    let daily = list
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == "daily_dialogue")
        .unwrap();
    assert_eq!(
        daily["progress"], 5,
        "the event before Taipei midnight belongs to the previous day"
    );
    let weekly = list
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == "weekly_dialogue")
        .unwrap();
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/tasks/weekly_dialogue/claim",
            Some(&a.student),
            Some(json!({"period_start":weekly["period_start"]})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let reward: i32 = sqlx::query_scalar(
        "SELECT delta FROM point_ledger WHERE user_id=$1 AND source_type='task'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reward, 20);
}

#[sqlx::test]
async fn failed_achievement_award_rolls_back_the_task_claim(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email='student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    socrates_chat_backend::achievements::record_completed_conversation(
        &pool,
        user_id,
        Uuid::new_v4(),
        chrono::Utc::now(),
    )
    .await
    .unwrap();
    sqlx::raw_sql("CREATE FUNCTION reject_task_achievement() RETURNS trigger AS $$ BEGIN IF NEW.achievement_id = 'first_task_reward' THEN RAISE EXCEPTION 'synthetic error'; END IF; RETURN NEW; END $$ LANGUAGE plpgsql; CREATE TRIGGER reject_task_achievement BEFORE INSERT ON achievement_unlocks FOR EACH ROW EXECUTE FUNCTION reject_task_achievement();").execute(&pool).await.unwrap();
    let list = json_body(send(&app, get("/api/tasks", Some(&a.student))).await).await;
    let daily = list
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == "daily_dialogue")
        .unwrap();
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/tasks/daily_dialogue/claim",
            Some(&a.student),
            Some(json!({"period_start":daily["period_start"]})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger WHERE user_id=$1 AND source_type='task'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn task_migration_upgrades_existing_ledger_and_preserves_audit_actions() {
    common::with_empty_test_db(|pool| async move {
    let migrator = sqlx::migrate!();
    migrator.run_to(20261107000300, &pool).await.unwrap();
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (email) VALUES ('prior-task@example.com') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id) VALUES ($1, 10, 'test', 'admin_adjustment', 'prior')").bind(user_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO audit_logs (actor_id, action, target_email) VALUES ($1, 'achievement_created', 'example')").bind(user_id).execute(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM point_ledger WHERE user_id=$1")
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 8);
    sqlx::query("INSERT INTO audit_logs (actor_id, action, target_email) VALUES ($1, 'achievement_updated', 'example'), ($1, 'task_updated', 'daily_dialogue')").bind(user_id).execute(&pool).await.unwrap();
}).await;
}

async fn student_id(pool: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn complete(pool: &PgPool, user_id: Uuid, conversation: &str) {
    socrates_chat_backend::achievements::record_completed_conversation(
        pool,
        user_id,
        conversation.parse().unwrap(),
        chrono::Utc::now(),
    )
    .await
    .unwrap();
}

/// Insert events on the given day of the current Asia/Taipei week (0 is Monday), at noon.
async fn event_on_week_day(
    pool: &PgPool,
    user_id: Uuid,
    day: i32,
    is_practice: Option<bool>,
    topic_id: Option<Uuid>,
) {
    sqlx::query(
        "INSERT INTO achievement_completion_events
            (user_id, conversation_id, completed_at, is_practice, topic_id)
         SELECT $1, gen_random_uuid(),
            (date_trunc('week', clock_timestamp() AT TIME ZONE 'Asia/Taipei')
             + $2 * interval '1 day' + interval '12 hours') AT TIME ZONE 'Asia/Taipei', $3, $4",
    )
    .bind(user_id)
    .bind(day)
    .bind(is_practice)
    .bind(topic_id)
    .execute(pool)
    .await
    .unwrap();
}

async fn task(app: &axum::Router, cookie: &str, id: &str) -> serde_json::Value {
    let list = json_body(send(app, get("/api/tasks", Some(cookie))).await).await;
    list.as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == id)
        .unwrap_or_else(|| panic!("missing task {id}"))
        .clone()
}

async fn claim_status(app: &axum::Router, cookie: &str, id: &str) -> StatusCode {
    let start = task(app, cookie, id).await["period_start"].clone();
    send(
        app,
        json_req(
            "POST",
            &format!("/api/tasks/{id}/claim"),
            Some(cookie),
            Some(json!({"period_start": start})),
        ),
    )
    .await
    .status()
}

async fn start_practice(app: &axum::Router, cookie: &str, topic_id: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/conversations",
            Some(cookie),
            Some(json!({"topic_id": topic_id})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

#[sqlx::test]
async fn eight_tasks_are_listed_in_the_specified_order(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let expected = [
        ("daily_dialogue", "daily", "conversations", 1, 5),
        ("daily_second_dialogue", "daily", "conversations", 2, 5),
        ("daily_practice", "daily", "practices", 1, 5),
        ("weekly_dialogue", "weekly", "conversations", 5, 20),
        ("weekly_active_days", "weekly", "active_days", 3, 10),
        ("weekly_topics", "weekly", "topics", 3, 15),
        ("weekly_practice", "weekly", "practices", 3, 10),
        ("weekly_daily_tasks", "weekly", "daily_task_claims", 3, 10),
    ];
    for (path, cookie) in [("/api/tasks", &a.student), ("/api/admin/tasks", &a.admin)] {
        let list = json_body(send(&app, get(path, Some(cookie))).await).await;
        let actual: Vec<_> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|task| {
                (
                    task["id"].as_str().unwrap(),
                    task["period"].as_str().unwrap(),
                    task["condition"].as_str().unwrap_or("missing"),
                    task["goal"].as_i64().unwrap(),
                    task["reward"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(actual, expected, "{path}");
    }
}

#[sqlx::test]
async fn activity_conversations_do_not_count_as_practice(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;

    complete(&pool, user_id, &start_conversation(&app, &a).await).await;
    assert_eq!(
        task(&app, &a.student, "daily_dialogue").await["progress"],
        1
    );
    for id in ["daily_practice", "weekly_practice"] {
        assert_eq!(task(&app, &a.student, id).await["progress"], 0, "{id}");
    }
    assert_eq!(
        claim_status(&app, &a.student, "daily_practice").await,
        StatusCode::CONFLICT
    );

    let topic = seed_topic("個人練習題").await;
    let practice = start_practice(&app, &a.student, &topic).await;
    complete(&pool, user_id, &practice).await;
    complete(&pool, user_id, &practice).await;
    for id in ["daily_practice", "weekly_practice"] {
        assert_eq!(task(&app, &a.student, id).await["progress"], 1, "{id}");
    }
    assert_eq!(
        task(&app, &a.student, "daily_second_dialogue").await["progress"],
        2
    );
    for expected in [StatusCode::OK, StatusCode::CONFLICT] {
        assert_eq!(
            claim_status(&app, &a.student, "daily_practice").await,
            expected
        );
    }
}

#[sqlx::test]
async fn active_days_count_each_taipei_day_once(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;
    for day in [0, 0, 0, -1, 7] {
        event_on_week_day(&pool, user_id, day, None, None).await;
    }
    assert_eq!(
        task(&app, &a.student, "weekly_active_days").await["progress"],
        1,
        "same-day events count once and other weeks do not count"
    );
    event_on_week_day(&pool, user_id, 1, None, None).await;
    assert_eq!(
        claim_status(&app, &a.student, "weekly_active_days").await,
        StatusCode::CONFLICT
    );
    event_on_week_day(&pool, user_id, 6, None, None).await;
    for expected in [StatusCode::OK, StatusCode::CONFLICT] {
        assert_eq!(
            claim_status(&app, &a.student, "weekly_active_days").await,
            expected
        );
    }
}

#[sqlx::test]
async fn redoing_a_topic_after_deleting_the_conversation_counts_once(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;
    let topic = seed_topic("重做的題目").await;

    for expected_dialogues in [1, 2] {
        let conversation = start_practice(&app, &a.student, &topic).await;
        complete(&pool, user_id, &conversation).await;
        let deleted = send(
            &app,
            json_req(
                "DELETE",
                &format!("/api/conversations/{conversation}"),
                Some(&a.student),
                None,
            ),
        )
        .await;
        assert!(deleted.status().is_success());
        assert_eq!(
            task(&app, &a.student, "weekly_dialogue").await["progress"],
            expected_dialogues
        );
        assert_eq!(task(&app, &a.student, "weekly_topics").await["progress"], 1);
    }

    event_on_week_day(&pool, user_id, 0, None, None).await;
    event_on_week_day(&pool, user_id, 0, Some(false), Some(Uuid::new_v4())).await;
    assert_eq!(
        claim_status(&app, &a.student, "weekly_topics").await,
        StatusCode::CONFLICT,
        "an event without a known topic does not count"
    );
    event_on_week_day(&pool, user_id, 0, Some(false), Some(Uuid::new_v4())).await;
    for expected in [StatusCode::OK, StatusCode::CONFLICT] {
        assert_eq!(
            claim_status(&app, &a.student, "weekly_topics").await,
            expected
        );
    }
}

#[sqlx::test]
async fn claimed_daily_tasks_count_by_the_week_of_their_period(pool: PgPool) {
    async fn daily_claim(pool: &PgPool, user_id: Uuid, task_id: &str, day: i32) {
        sqlx::query(
            "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id)
             SELECT $1, 5, 'task_reward', 'task', $2 || ':' ||
                (date_trunc('week', clock_timestamp() AT TIME ZONE 'Asia/Taipei')::date + $3)",
        )
        .bind(user_id)
        .bind(task_id)
        .bind(day)
        .execute(pool)
        .await
        .unwrap();
    }

    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;
    let other = seed_user(&pool, "other-student@example.com").await;
    daily_claim(&pool, user_id, "daily_dialogue", -1).await;
    daily_claim(&pool, user_id, "daily_dialogue", 7).await;
    daily_claim(&pool, user_id, "weekly_dialogue", 0).await;
    daily_claim(&pool, other, "daily_dialogue", 0).await;
    assert_eq!(
        task(&app, &a.student, "weekly_daily_tasks").await["progress"],
        0,
        "other weeks, weekly tasks and other students do not count"
    );

    daily_claim(&pool, user_id, "daily_dialogue", 0).await;
    daily_claim(&pool, user_id, "daily_practice", 0).await;
    assert_eq!(
        claim_status(&app, &a.student, "weekly_daily_tasks").await,
        StatusCode::CONFLICT
    );
    daily_claim(&pool, user_id, "daily_dialogue", 6).await;
    for expected in [StatusCode::OK, StatusCode::CONFLICT] {
        assert_eq!(
            claim_status(&app, &a.student, "weekly_daily_tasks").await,
            expected
        );
    }
}

#[sqlx::test]
async fn another_students_events_do_not_advance_any_task(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let other = seed_user(&pool, "other-student@example.com").await;
    for day in 0..7 {
        event_on_week_day(&pool, other, day, Some(true), Some(Uuid::new_v4())).await;
    }
    let list = json_body(send(&app, get("/api/tasks", Some(&a.student))).await).await;
    for task in list.as_array().unwrap() {
        assert_eq!(task["progress"], 0, "{}", task["id"]);
        assert_eq!(
            claim_status(&app, &a.student, task["id"].as_str().unwrap()).await,
            StatusCode::CONFLICT
        );
    }
}

#[sqlx::test]
async fn admin_can_change_an_added_task_and_it_is_audited(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let res = send(
        &app,
        json_req(
            "PATCH",
            "/api/admin/tasks/weekly_topics",
            Some(&a.admin),
            Some(json!({"goal": 1, "reward": 7})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    event_on_week_day(
        &pool,
        student_id(&pool).await,
        0,
        Some(true),
        Some(Uuid::new_v4()),
    )
    .await;
    assert_eq!(
        claim_status(&app, &a.student, "weekly_topics").await,
        StatusCode::OK
    );
    let reward: i32 =
        sqlx::query_scalar("SELECT delta FROM point_ledger WHERE source_type = 'task'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reward, 7);
    let (old, new): (serde_json::Value, serde_json::Value) = sqlx::query_as(
        "SELECT old_value, new_value FROM audit_logs
         WHERE action = 'task_updated' AND target_email = 'weekly_topics'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((&old["goal"], &old["reward"]), (&json!(3), &json!(15)));
    assert_eq!((&new["goal"], &new["reward"]), (&json!(1), &json!(7)));
}

#[tokio::test]
async fn migration_backfills_events_and_keeps_admin_task_settings() {
    common::with_empty_test_db(|pool| async move {
        let migrator = sqlx::migrate!();
        migrator.run_to(20261222000200, &pool).await.unwrap();
        let user_id = seed_user(&pool, "prior-events@example.com").await;
        let topic_id: Uuid = sqlx::query_scalar(
            "INSERT INTO topics (title) VALUES ('合成題目') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let classroom: Uuid = sqlx::query_scalar(
            "INSERT INTO classrooms (name, created_by) VALUES ('合成教室', $1) RETURNING id",
        )
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let activity: Uuid = sqlx::query_scalar(
            "INSERT INTO activities (title, classroom_id, created_by) VALUES ('合成活動', $1, $2) RETURNING id",
        )
        .bind(classroom)
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let mut events = Vec::new();
        for (activity_id, classroom_id) in [(None, None), (Some(activity), Some(classroom))] {
            events.push(
                sqlx::query_scalar::<_, Uuid>(
                    "INSERT INTO conversations (user_id, activity_id, classroom_id, topic_id, title)
                     VALUES ($1, $2, $3, $4, '合成對話') RETURNING id",
                )
                .bind(user_id)
                .bind(activity_id)
                .bind(classroom_id)
                .bind(topic_id)
                .fetch_one(&pool)
                .await
                .unwrap(),
            );
        }
        events.push(Uuid::new_v4());
        for id in &events {
            sqlx::query("INSERT INTO achievement_completion_events (user_id, conversation_id) VALUES ($1, $2)")
                .bind(user_id)
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE tasks SET goal = 4, reward = 9 WHERE id = 'daily_dialogue'")
            .execute(&pool)
            .await
            .unwrap();

        migrator.run(&pool).await.unwrap();

        let mut actual = Vec::new();
        for id in &events {
            actual.push(
                sqlx::query_as::<_, (Option<bool>, Option<Uuid>)>(
                    "SELECT is_practice, topic_id FROM achievement_completion_events WHERE conversation_id = $1",
                )
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap(),
            );
        }
        assert_eq!(
            actual,
            [
                (Some(true), Some(topic_id)),
                (Some(false), Some(topic_id)),
                (None, None),
            ],
            "an event whose conversation is gone stays unknown"
        );
        let settings: (i32, i32) =
            sqlx::query_as("SELECT goal, reward FROM tasks WHERE id = 'daily_dialogue'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(settings, (4, 9));
    })
    .await;
}

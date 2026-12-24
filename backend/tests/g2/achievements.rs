use chrono::{DateTime, Duration, FixedOffset, TimeZone, Utc};
use socrates_chat_backend::achievements::{
    Unlock, record_completed_conversation, record_completed_conversation_in_tx,
    record_dimension_score, record_part_purchase, record_task_reward, record_task_reward_in_tx,
};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common;

async fn user(pool: &PgPool) -> Uuid {
    common::seed_user(pool, "achievement-student@example.com").await
}

async fn complete(
    pool: &PgPool,
    user_id: Uuid,
    conversation_id: Uuid,
    at: DateTime<Utc>,
) -> Vec<Unlock> {
    record_completed_conversation(pool, user_id, conversation_id, at)
        .await
        .unwrap()
}

async fn counts(pool: &PgPool, user_id: Uuid) -> (i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM achievement_unlocks WHERE user_id=$1),
                (SELECT count(*) FROM point_ledger WHERE user_id=$1 AND source_type='achievement')",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn taipei_time(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    FixedOffset::east_opt(8 * 60 * 60)
        .unwrap()
        .with_ymd_and_hms(year, month, day, hour, minute, 0)
        .unwrap()
        .with_timezone(&Utc)
}

#[sqlx::test]
async fn completion_unlocks_once_and_duplicate_events_do_not_award_points(pool: PgPool) {
    let user_id = user(&pool).await;
    let conversation_id = Uuid::new_v4();
    let completed_at = taipei_time(2026, 10, 24, 12, 0);

    let first = complete(&pool, user_id, conversation_id, completed_at).await;
    let repeated = complete(&pool, user_id, conversation_id, completed_at).await;

    assert_eq!(first.len(), 1);
    assert_eq!(first[0].achievement_id, "first_dialogue");
    assert_eq!(first[0].points, 10);
    assert!(repeated.is_empty());
    assert_eq!(counts(&pool, user_id).await, (1, 1));
    let award: (i32, String) = sqlx::query_as(
        "SELECT delta, source_id FROM point_ledger
         WHERE user_id = $1 AND source_type = 'achievement'",
    )
    .bind(user_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(award, (10, "first_dialogue:1".to_string()));
}

#[sqlx::test]
async fn simultaneous_completions_cannot_skip_a_threshold(pool: PgPool) {
    let user_id = user(&pool).await;
    let at = taipei_time(2026, 10, 24, 12, 0);
    let (left, right) = tokio::join!(
        complete(&pool, user_id, Uuid::new_v4(), at),
        complete(&pool, user_id, Uuid::new_v4(), at),
    );
    assert_eq!(left.len() + right.len(), 1);
    let events: i64 =
        sqlx::query_scalar("SELECT count(*) FROM achievement_completion_events WHERE user_id=$1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((events, counts(&pool, user_id).await.0), (2, 1));
}

#[sqlx::test]
async fn completion_unlocks_progress_levels_and_taipei_streak_once(pool: PgPool) {
    let user_id = user(&pool).await;
    let start = taipei_time(2026, 10, 21, 0, 5);
    let mut unlocked_by_completion = Vec::new();
    for i in 0..50 {
        let at = start + Duration::days(i / 17);
        unlocked_by_completion.push(complete(&pool, user_id, Uuid::new_v4(), at).await);
    }
    assert!(
        unlocked_by_completion[4]
            .iter()
            .any(|u| u.achievement_id == "dialogue_path" && u.level == 1)
    );
    let levels: Vec<(String, i32)> = sqlx::query_as(
        "SELECT achievement_id, level FROM achievement_unlocks WHERE user_id=$1 ORDER BY achievement_id, level",
    )
    .bind(user_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    for expected in [
        ("dialogue_path", 1),
        ("dialogue_path", 2),
        ("dialogue_path", 3),
        ("three_day_streak", 1),
    ] {
        assert!(
            levels.contains(&(expected.0.into(), expected.1)),
            "{expected:?}"
        );
    }
    let total_unlocks = unlocked_by_completion.iter().map(Vec::len).sum::<usize>();
    assert_eq!(
        total_unlocks,
        levels.len(),
        "each level is reported exactly once"
    );
}

#[sqlx::test]
async fn score_task_and_purchase_signals_are_idempotent(pool: PgPool) {
    let user_id = user(&pool).await;
    for scores in [&[5; 5][..], &[1, 1, 1, 1, 1, 4], &[1, 1, 1, 1, 1, 6]] {
        assert!(
            record_dimension_score(&pool, user_id, scores)
                .await
                .unwrap()
                .is_empty()
        );
    }
    let scores = [1, 1, 1, 1, 1, 5];
    let results = [
        record_dimension_score(&pool, user_id, &scores).await,
        record_dimension_score(&pool, user_id, &scores).await,
        record_task_reward(&pool, user_id).await,
        record_task_reward(&pool, user_id).await,
        record_part_purchase(&pool, user_id).await,
        record_part_purchase(&pool, user_id).await,
    ];
    let unlocked: Vec<usize> = results.iter().map(|r| r.as_ref().unwrap().len()).collect();
    assert_eq!(unlocked, [1, 0, 1, 0, 1, 0]);
    assert_eq!(counts(&pool, user_id).await, (3, 3));
}

#[sqlx::test]
async fn event_transaction_rollback_also_rolls_back_achievement_and_points(pool: PgPool) {
    let user_id = user(&pool).await;
    let at = taipei_time(2026, 10, 24, 12, 0);
    let mut tx = pool.begin().await.unwrap();
    let from_reward = record_task_reward_in_tx(&mut tx, user_id).await.unwrap();
    let from_completion = record_completed_conversation_in_tx(&mut tx, user_id, Uuid::new_v4(), at)
        .await
        .unwrap();
    assert_eq!((from_reward.len(), from_completion.len()), (1, 1));
    tx.rollback().await.unwrap();
    assert_eq!(counts(&pool, user_id).await, (0, 0));
}

#[sqlx::test]
async fn account_deletion_cascades_to_unlocks(pool: PgPool) {
    let user_id = user(&pool).await;
    complete(&pool, user_id, Uuid::new_v4(), Utc::now()).await;
    sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(counts(&pool, user_id).await.0, 0);
}

async fn streak_unlocks(pool: &PgPool, user_id: Uuid) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM achievement_unlocks
         WHERE user_id = $1 AND achievement_id = 'three_day_streak'",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn a_missed_day_resets_the_streak_until_three_adjacent_days_follow(pool: PgPool) {
    let user_id = user(&pool).await;
    let day = |n: i64| taipei_time(2026, 10, 1, 12, 0) + Duration::days(n - 1);
    for n in [1, 2, 4] {
        complete(&pool, user_id, Uuid::new_v4(), day(n)).await;
    }
    assert_eq!(streak_unlocks(&pool, user_id).await, 0);

    complete(&pool, user_id, Uuid::new_v4(), day(5)).await;
    assert_eq!(
        streak_unlocks(&pool, user_id).await,
        0,
        "days 4 and 5 are only two"
    );
    let sixth = complete(&pool, user_id, Uuid::new_v4(), day(6)).await;
    assert!(sixth.iter().any(|u| u.achievement_id == "three_day_streak"));

    let after_gap = complete(&pool, user_id, Uuid::new_v4(), day(20)).await;
    assert!(after_gap.is_empty());
    assert_eq!(streak_unlocks(&pool, user_id).await, 1);
}

#[sqlx::test]
async fn streak_days_are_split_at_taipei_midnight_not_utc_midnight(pool: PgPool) {
    let user_id = user(&pool).await;
    let late = taipei_time(2026, 10, 20, 23, 59);
    let after_midnight = late + Duration::minutes(2);
    complete(&pool, user_id, Uuid::new_v4(), late).await;
    complete(&pool, user_id, Uuid::new_v4(), after_midnight).await;
    assert_eq!(
        streak_unlocks(&pool, user_id).await,
        0,
        "two adjacent days are not three"
    );

    let third = complete(
        &pool,
        user_id,
        Uuid::new_v4(),
        after_midnight + Duration::days(1),
    )
    .await;
    assert!(third.iter().any(|u| u.achievement_id == "three_day_streak"));

    let other = common::seed_user(&pool, "same-day@example.com").await;
    let morning = taipei_time(2026, 10, 21, 0, 5);
    for at in [
        morning,
        morning + Duration::hours(20),
        morning + Duration::days(1),
    ] {
        complete(&pool, other, Uuid::new_v4(), at).await;
    }
    assert_eq!(
        streak_unlocks(&pool, other).await,
        0,
        "two distinct days only"
    );
}

#[sqlx::test]
async fn completion_events_do_not_depend_on_the_conversation_still_existing(pool: PgPool) {
    let referenced: Vec<String> = sqlx::query_scalar(
        "SELECT ccu.table_name::text
         FROM information_schema.table_constraints tc
         JOIN information_schema.constraint_column_usage ccu ON ccu.constraint_name = tc.constraint_name
         WHERE tc.table_name = 'achievement_completion_events' AND tc.constraint_type = 'FOREIGN KEY'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        referenced,
        vec!["users".to_string()],
        "deleting a conversation must not delete its completion event or unlocks"
    );
}

#[sqlx::test]
async fn zero_point_unlock_writes_no_ledger_row(pool: PgPool) {
    sqlx::query("UPDATE achievements SET points = 0 WHERE id = 'first_dialogue'")
        .execute(&pool)
        .await
        .unwrap();
    let user_id = user(&pool).await;

    let unlocked = complete(&pool, user_id, Uuid::new_v4(), Utc::now()).await;

    assert_eq!(unlocked.len(), 1);
    assert_eq!(unlocked[0].points, 0);
    assert_eq!(counts(&pool, user_id).await, (1, 0));
}

#[sqlx::test]
async fn achievements_and_points_survive_removal_and_account_disabling(pool: PgPool) {
    use axum::http::StatusCode;
    use common::{
        get, import_roster_linking_emails, json_body, json_req, login_as, seed_actors, send,
        test_app,
    };
    use serde_json::json;

    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    complete(&pool, user_id, Uuid::new_v4(), Utc::now()).await;
    assert_eq!(counts(&pool, user_id).await, (1, 1));

    let path = format!(
        "/api/classrooms/{}/roster/student@example.com",
        actors.classroom
    );
    assert_eq!(
        send(&app, json_req("DELETE", &path, Some(&actors.teacher), None))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(&app, get("/api/points", Some(&actors.student)))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(counts(&pool, user_id).await, (1, 1));
    assert!(
        import_roster_linking_emails(
            &app,
            &actors.teacher,
            &actors.classroom,
            "student@example.com"
        )
        .await
        .status()
        .is_success()
    );
    assert_eq!(
        json_body(send(&app, get("/api/points", Some(&actors.student))).await).await["balance"],
        10
    );

    let status_path = format!("/api/admin/users/{user_id}/status");
    for disabled in [true, false] {
        let response = send(
            &app,
            json_req(
                "PUT",
                &status_path,
                Some(&actors.admin),
                Some(json!({"disabled": disabled})),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(counts(&pool, user_id).await, (1, 1));
    }
    let student = login_as(&app, "sub-student", "student@example.com").await;
    assert_eq!(
        json_body(send(&app, get("/api/points", Some(&student))).await).await["balance"],
        10
    );
}

/// Seed ledger rows as earlier claims or purchases, without running any achievement check.
async fn seed_ledger(
    pool: &PgPool,
    user_id: Uuid,
    source: &str,
    ids: std::ops::Range<i32>,
    price: i32,
) {
    sqlx::query(
        "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price)
         SELECT $1, CASE WHEN $2 = 'purchase' THEN -$5 ELSE 5 END, 'synthetic', $2,
                'synthetic-' || $5 || ':' || n, CASE WHEN $2 = 'purchase' THEN $5 END
         FROM generate_series($3, $4 - 1) AS n",
    )
    .bind(user_id)
    .bind(source)
    .bind(ids.start)
    .bind(ids.end)
    .bind(price)
    .execute(pool)
    .await
    .unwrap();
}

async fn unlocked_levels(pool: &PgPool, user_id: Uuid, id: &str) -> Vec<i32> {
    sqlx::query_scalar(
        "SELECT level FROM achievement_unlocks
         WHERE user_id = $1 AND achievement_id = $2 ORDER BY level",
    )
    .bind(user_id)
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Ledger awards of one achievement; every unlocked level must be paid exactly once.
async fn paid(pool: &PgPool, user_id: Uuid, id: &str) -> Vec<(String, i32)> {
    sqlx::query_as(
        "SELECT source_id, delta FROM point_ledger
         WHERE user_id = $1 AND source_type = 'achievement' AND source_id LIKE $2 || ':%'
         ORDER BY source_id",
    )
    .bind(user_id)
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn student_id(pool: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn conversation_on(pool: &PgPool, user_id: Uuid, topic: Uuid) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO conversations (user_id, topic_id, title) VALUES ($1, $2, 'synthetic') RETURNING id",
    )
    .bind(user_id)
    .bind(topic)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn ids(unlocks: &[Unlock]) -> Vec<(&str, i32)> {
    unlocks
        .iter()
        .map(|u| (u.achievement_id.as_str(), u.level))
        .collect()
}

#[sqlx::test]
async fn the_tenth_distinct_topic_unlocks_wide_explorer_once(pool: PgPool) {
    let user_id = user(&pool).await;
    let topics: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO topics (title) SELECT 'synthetic ' || n FROM generate_series(1, 11) n RETURNING id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let at = taipei_time(2026, 10, 24, 12, 0);
    let mut last = Uuid::nil();
    for topic in &topics[..9] {
        last = conversation_on(&pool, user_id, *topic).await;
        complete(&pool, user_id, last, at).await;
    }
    // Deleting and redoing a topic, or an event with an unknown topic, is not a tenth topic.
    sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(last)
        .execute(&pool)
        .await
        .unwrap();
    let redone = conversation_on(&pool, user_id, topics[8]).await;
    complete(&pool, user_id, redone, at).await;
    complete(&pool, user_id, Uuid::new_v4(), at).await;
    // Another student's topics do not count either.
    let other = common::seed_user(&pool, "other@example.com").await;
    let theirs = conversation_on(&pool, other, topics[9]).await;
    complete(&pool, other, theirs, at).await;
    assert!(
        unlocked_levels(&pool, user_id, "wide_explorer")
            .await
            .is_empty()
    );

    let tenth = conversation_on(&pool, user_id, topics[9]).await;
    let unlocked = complete(&pool, user_id, tenth, at).await;
    assert_eq!(ids(&unlocked), [("wide_explorer", 1)]);
    assert!(complete(&pool, user_id, tenth, at).await.is_empty());
    let eleventh = conversation_on(&pool, user_id, topics[10]).await;
    assert!(complete(&pool, user_id, eleventh, at).await.is_empty());
    assert_eq!(
        paid(&pool, user_id, "wide_explorer").await,
        [("wide_explorer:1".to_string(), 10)]
    );
}

#[sqlx::test]
async fn all_rounder_needs_every_dimension_of_one_conversation(pool: PgPool) {
    let user_id = user(&pool).await;
    for scores in [
        &[4, 4, 4, 4, 4, 3][..],
        &[3, 4, 4, 4, 4, 4],
        &[4; 5],
        &[4, 4, 4, 4, 4, 6],
    ] {
        assert!(
            record_dimension_score(&pool, user_id, scores)
                .await
                .unwrap()
                .is_empty(),
            "{scores:?}"
        );
    }
    let unlocked = record_dimension_score(&pool, user_id, &[4; 6])
        .await
        .unwrap();
    assert_eq!(ids(&unlocked), [("all_rounder", 1)]);
    assert!(
        record_dimension_score(&pool, user_id, &[4; 6])
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        paid(&pool, user_id, "all_rounder").await,
        [("all_rounder:1".to_string(), 10)]
    );
}

#[sqlx::test]
async fn seven_adjacent_days_and_a_hundred_dialogues_unlock_the_longer_goals(pool: PgPool) {
    let user_id = user(&pool).await;
    let start = taipei_time(2026, 10, 1, 12, 0);
    for n in 0..6 {
        complete(&pool, user_id, Uuid::new_v4(), start + Duration::days(n)).await;
    }
    assert!(
        unlocked_levels(&pool, user_id, "steady_thinker")
            .await
            .is_empty()
    );
    complete(&pool, user_id, Uuid::new_v4(), start + Duration::days(6)).await;
    assert_eq!(unlocked_levels(&pool, user_id, "steady_thinker").await, [1]);

    for _ in 7..99 {
        complete(&pool, user_id, Uuid::new_v4(), start).await;
    }
    assert!(
        unlocked_levels(&pool, user_id, "hundred_dialogues")
            .await
            .is_empty()
    );
    let hundredth = complete(&pool, user_id, Uuid::new_v4(), start).await;
    assert_eq!(ids(&hundredth), [("hundred_dialogues", 1)]);
}

#[sqlx::test]
async fn the_tenth_claimed_task_unlocks_task_regular_and_a_rejected_claim_does_not_count(
    pool: PgPool,
) {
    use axum::http::StatusCode;
    use common::{get, json_body, json_req, seed_actors, send, test_app};
    use serde_json::json;

    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;
    let other = common::seed_user(&pool, "other@example.com").await;
    seed_ledger(&pool, other, "task", 0..20, 0).await;
    seed_ledger(&pool, user_id, "task", 0..8, 0).await;
    for _ in 0..2 {
        complete(&pool, user_id, Uuid::new_v4(), Utc::now()).await;
    }
    let list = json_body(send(&app, get("/api/tasks", Some(&a.student))).await).await;
    let start = list[0]["period_start"].clone();
    let claim = |id: &str| {
        send(
            &app,
            json_req(
                "POST",
                &format!("/api/tasks/{id}/claim"),
                Some(&a.student),
                Some(json!({ "period_start": start })),
            ),
        )
    };
    assert_eq!(claim("daily_dialogue").await.status(), StatusCode::OK);
    assert_eq!(claim("daily_dialogue").await.status(), StatusCode::CONFLICT);
    assert_eq!(claim("daily_practice").await.status(), StatusCode::CONFLICT);
    assert!(
        unlocked_levels(&pool, user_id, "task_regular")
            .await
            .is_empty()
    );

    assert_eq!(
        claim("daily_second_dialogue").await.status(),
        StatusCode::OK
    );
    assert_eq!(unlocked_levels(&pool, user_id, "task_regular").await, [1]);
    assert_eq!(
        paid(&pool, user_id, "task_regular").await,
        [("task_regular:1".to_string(), 10)]
    );
}

#[sqlx::test]
async fn simultaneous_claims_reach_the_tenth_reward_exactly_once(pool: PgPool) {
    use axum::http::StatusCode;
    use common::{get, json_body, json_req, seed_actors, send, test_app};
    use serde_json::json;

    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;
    seed_ledger(&pool, user_id, "task", 0..8, 0).await;
    for _ in 0..2 {
        complete(&pool, user_id, Uuid::new_v4(), Utc::now()).await;
    }
    let list = json_body(send(&app, get("/api/tasks", Some(&a.student))).await).await;
    let start = list[0]["period_start"].clone();
    let claim = |id: &str| {
        send(
            &app,
            json_req(
                "POST",
                &format!("/api/tasks/{id}/claim"),
                Some(&a.student),
                Some(json!({ "period_start": start })),
            ),
        )
    };
    let (one, two) = tokio::join!(claim("daily_dialogue"), claim("daily_second_dialogue"));
    assert_eq!(
        (one.status(), two.status()),
        (StatusCode::OK, StatusCode::OK)
    );
    assert_eq!(
        paid(&pool, user_id, "task_regular").await,
        [("task_regular:1".to_string(), 10)]
    );
}

#[sqlx::test]
async fn the_third_part_bought_with_points_unlocks_style_collector(pool: PgPool) {
    use axum::http::StatusCode;
    use common::{json_req, seed_actors, send, test_app};
    use serde_json::json;

    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user_id = student_id(&pool).await;
    let other = common::seed_user(&pool, "other@example.com").await;
    seed_ledger(&pool, other, "purchase", 0..5, 30).await;
    seed_ledger(&pool, user_id, "purchase", 0..2, 30).await;
    seed_ledger(&pool, user_id, "purchase", 0..4, 0).await;
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id) VALUES ($1, 90, 'test', 'admin_adjustment', 'synthetic')")
        .bind(user_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price, enabled) VALUES
            ('synthetic_free', 'hat', 101, '測試', 'Test', 'Prueba', 0, true),
            ('synthetic_paid', 'hat', 102, '測試', 'Test', 'Prueba', 30, true)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let buy = |part: &str, price: i32| {
        send(
            &app,
            json_req(
                "POST",
                &format!("/api/parts/{part}/purchase"),
                Some(&a.student),
                Some(json!({ "expected_price": price })),
            ),
        )
    };
    assert_eq!(buy("synthetic_free", 0).await.status(), StatusCode::OK);
    assert!(
        unlocked_levels(&pool, user_id, "style_collector")
            .await
            .is_empty(),
        "free parts do not count"
    );
    let (one, two) = tokio::join!(buy("synthetic_paid", 30), buy("synthetic_paid", 30));
    let mut statuses = [one.status(), two.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    assert_eq!(
        unlocked_levels(&pool, user_id, "style_collector").await,
        [1]
    );
    assert_eq!(
        paid(&pool, user_id, "style_collector").await,
        [("style_collector:1".to_string(), 10)]
    );
}

#[sqlx::test]
async fn simultaneous_backfills_award_each_level_once(pool: PgPool) {
    use socrates_chat_backend::achievements::backfill;

    let user_id = user(&pool).await;
    seed_ledger(&pool, user_id, "task", 0..30, 0).await;
    let (one, two) = tokio::join!(
        backfill(&pool, "task_regular"),
        backfill(&pool, "task_regular")
    );
    assert_eq!(one.unwrap().len() + two.unwrap().len(), 2);
    assert!(
        record_task_reward(&pool, user_id)
            .await
            .unwrap()
            .iter()
            .all(|u| u.achievement_id == "first_task_reward")
    );
    assert_eq!(
        paid(&pool, user_id, "task_regular").await,
        [
            ("task_regular:1".to_string(), 10),
            ("task_regular:2".to_string(), 10)
        ]
    );
}

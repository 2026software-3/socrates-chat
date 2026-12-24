use crate::common;

use uuid::Uuid;

#[tokio::test]
async fn historical_conversation_rewards_create_events_and_award_met_achievements() {
    common::with_empty_test_db(|pool| async move {
    let migrator = sqlx::migrate!();
    migrator.run_to(20261013000000, &pool).await.unwrap();
    let user_id: Uuid =
        sqlx::query_scalar("INSERT INTO users (email) VALUES ('history@example.com') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    for (day, n) in [
        ("2026-10-01T16:00:00Z", 2),
        ("2026-10-02T16:00:00Z", 2),
        ("2026-10-03T16:00:00Z", 1),
    ] {
        for _ in 0..n {
            sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, created_at) VALUES ($1, 10, 'conversation_completed', 'conversation', $2, $3::timestamptz)")
                .bind(user_id).bind(Uuid::new_v4().to_string()).bind(day).execute(&pool).await.unwrap();
        }
    }
    migrator.run(&pool).await.unwrap();
    let events: i64 =
        sqlx::query_scalar("SELECT count(*) FROM achievement_completion_events WHERE user_id=$1")
            .bind(user_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(events, 5);
    let (conversation_id, completed_at): (Uuid, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "SELECT conversation_id, completed_at FROM achievement_completion_events WHERE user_id = $1 LIMIT 1",
    ).bind(user_id).fetch_one(&pool).await.unwrap();
    assert!(
        socrates_chat_backend::achievements::record_completed_conversation(
            &pool,
            user_id,
            conversation_id,
            completed_at,
        )
        .await
        .unwrap()
        .is_empty()
    );
    let awards: Vec<(String, i32)> = sqlx::query_as("SELECT source_id, delta FROM point_ledger WHERE user_id=$1 AND source_type='achievement' ORDER BY source_id")
        .bind(user_id).fetch_all(&pool).await.unwrap();
    assert_eq!(
        awards,
        vec![
            ("dialogue_path:1".into(), 10),
            ("first_dialogue:1".into(), 10),
            ("three_day_streak:1".into(), 10)
        ]
    );
}).await;
}

#[tokio::test]
async fn upgrade_from_deployed_schema_preserves_audit_and_backfills_achievements() {
    common::with_empty_test_db(|pool| async move {
    let migrator = sqlx::migrate!();
    migrator.run_to(20261107000100, &pool).await.unwrap();
    let already_has_column: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'audit_logs' AND column_name = 'old_value')",
    ).fetch_one(&pool).await.unwrap();
    assert!(
        !already_has_column,
        "deployed audit schema must be unchanged"
    );
    let user_id: Uuid =
        sqlx::query_scalar("INSERT INTO users (email) VALUES ('upgrade@example.com') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("INSERT INTO audit_logs (actor_id, action, target_email) VALUES ($1, 'login', 'upgrade@example.com')")
        .bind(user_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id) VALUES ($1, 10, 'conversation_completed', 'conversation', $2)")
        .bind(user_id).bind(Uuid::new_v4().to_string()).execute(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();
    migrator.run(&pool).await.unwrap();
    let audit: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE action = 'login' AND target_email = 'upgrade@example.com'")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(audit, 1);
    let achievements: i64 = sqlx::query_scalar("SELECT count(*) FROM achievement_unlocks WHERE user_id=$1 AND achievement_id='first_dialogue'")
        .bind(user_id).fetch_one(&pool).await.unwrap();
    assert_eq!(achievements, 1);
    sqlx::query("INSERT INTO audit_logs (actor_id, action, target_email, new_value) VALUES ($1, 'achievement_created', 'first_dialogue', '{}'::jsonb)")
        .bind(user_id).execute(&pool).await.unwrap();
}).await;
}

#[tokio::test]
async fn expansion_unlocks_for_students_who_already_qualify_and_reruns_pay_nothing() {
    common::with_empty_test_db(|pool| async move {
        let migrator = sqlx::migrate!();
        migrator.run_to(20261224000100, &pool).await.unwrap();
        let (done, short) = (
            common::seed_user(&pool, "qualified@example.com").await,
            common::seed_user(&pool, "not-yet@example.com").await,
        );
        // `done` meets every new goal at some level; `short` is one step below each of them.
        for (user_id, dialogues, topics, days, claims, parts, lowest) in [
            (done, 100, 10, 14, 30, 3, 4),
            (short, 99, 9, 6, 9, 2, 3),
        ] {
            sqlx::query(
                "WITH t AS (SELECT array_agg(gen_random_uuid()) AS ids FROM generate_series(1, $3))
                 INSERT INTO achievement_completion_events
                    (user_id, conversation_id, completed_at, is_practice, topic_id)
                 SELECT $1, gen_random_uuid(),
                        '2026-10-01T04:00:00Z'::timestamptz + (n % $4) * interval '1 day',
                        true, t.ids[n % $3 + 1]
                 FROM t, generate_series(0, $2 - 1) n",
            )
            .bind(user_id)
            .bind(dialogues)
            .bind(topics)
            .bind(days)
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price)
                 SELECT $1, 5, 'synthetic', 'task', 'synthetic:' || n, NULL FROM generate_series(1, $2) n
                 UNION ALL
                 SELECT $1, -30, 'synthetic', 'purchase', 'paid-' || n, 30 FROM generate_series(1, $3) n
                 UNION ALL
                 SELECT $1, 0, 'synthetic', 'purchase', 'free-' || n, 0 FROM generate_series(1, 5) n",
            )
            .bind(user_id)
            .bind(claims)
            .bind(parts)
            .execute(&pool)
            .await
            .unwrap();
            let radar = |scores: serde_json::Value, version: &'static str| {
                let pool = pool.clone();
                async move {
                    let id: Uuid = sqlx::query_scalar(
                        "INSERT INTO conversations (user_id, title, status, ended_at)
                         VALUES ($1, 'synthetic', 'ended', now()) RETURNING id",
                    )
                    .bind(user_id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                    sqlx::query(
                        "INSERT INTO summaries (conversation_id, status, stance, reasons, completed_at)
                         VALUES ($1, 'ready', 'synthetic', 'synthetic', now())",
                    )
                    .bind(id)
                    .execute(&pool)
                    .await
                    .unwrap();
                    sqlx::query(
                        "INSERT INTO conversation_radar_results
                            (conversation_id, status, scores, rules_version, completed_at)
                         VALUES ($1, 'ready', $2, $3, now())",
                    )
                    .bind(id)
                    .bind(scores)
                    .bind(version)
                    .execute(&pool)
                    .await
                    .unwrap();
                }
            };
            radar(
                serde_json::json!({"d1": 5, "d2": 5, "d3": 5, "d4": 5, "d5": 5, "d6": lowest}),
                "radar-scoring-v2",
            )
            .await;
            // Neither an incomplete radar nor a stance radar qualifies.
            radar(serde_json::json!({"d1": 5, "d2": 5}), "radar-scoring-v2").await;
            radar(
                serde_json::json!({"d1": 2, "d2": 2, "d3": 2, "d4": 2, "d5": 2, "d6": 2}),
                "radar-stance-v2",
            )
            .await;
        }

        migrator.run(&pool).await.unwrap();

        let expected = [
            "all_rounder:1",
            "hundred_dialogues:1",
            "steady_thinker:1",
            "steady_thinker:2",
            "style_collector:1",
            "task_regular:1",
            "task_regular:2",
            "wide_explorer:1",
        ];
        for run in 0..3 {
            if run > 0 {
                sqlx::raw_sql(include_str!(
                    "../../migrations/20261225000100_backfill_expanded_achievements.sql"
                ))
                .execute(&pool)
                .await
                .unwrap();
            }
            let unlocked: Vec<String> = sqlx::query_scalar(
                "SELECT achievement_id || ':' || level FROM achievement_unlocks
                 WHERE user_id = $1 ORDER BY achievement_id COLLATE \"C\", level",
            )
            .bind(done)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(unlocked, expected, "run {run}");
            let paid: Vec<(String, i32)> = sqlx::query_as(
                "SELECT source_id, delta FROM point_ledger
                 WHERE user_id = $1 AND source_type = 'achievement' ORDER BY source_id COLLATE \"C\"",
            )
            .bind(done)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(paid, expected.map(|id| (id.to_string(), 10)), "run {run}");
            let unearned: i64 =
                sqlx::query_scalar("SELECT count(*) FROM achievement_unlocks WHERE user_id = $1")
                    .bind(short)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(unearned, 0, "run {run}");
        }

        // The live code agrees with the migration: nothing is left to unlock.
        for id in [
            "steady_thinker",
            "hundred_dialogues",
            "wide_explorer",
            "all_rounder",
            "task_regular",
            "style_collector",
        ] {
            let again = socrates_chat_backend::achievements::backfill(&pool, id)
                .await
                .unwrap();
            assert!(again.is_empty(), "{id}: {again:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn expansion_keeps_an_achievement_an_administrator_already_created_with_the_same_id() {
    common::with_empty_test_db(|pool| async move {
        let migrator = sqlx::migrate!();
        migrator.run_to(20261224000100, &pool).await.unwrap();
        sqlx::query(
            "INSERT INTO achievements
                (id, level, condition_type, threshold, points, name_zh_tw, name_en, name_es,
                 description_zh_tw, description_en, description_es, sort_order)
             VALUES ('steady_thinker', 1, 'completed_conversations', 40, 5,
                     '自訂', 'Custom', 'Propio', '說明', 'Text', 'Texto', 20)",
        )
        .execute(&pool)
        .await
        .unwrap();
        migrator.run(&pool).await.unwrap();
        let kept: Vec<(i32, String, i32)> = sqlx::query_as(
            "SELECT level, condition_type, threshold FROM achievements WHERE id = 'steady_thinker'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(kept, [(1, "completed_conversations".to_string(), 40)]);
        let total: i64 = sqlx::query_scalar("SELECT count(DISTINCT id) FROM achievements")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(total, 12);
    })
    .await;
}

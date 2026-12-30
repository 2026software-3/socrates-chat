use crate::common;

use std::num::{NonZeroI32, NonZeroU32};

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::points::{self, Entry, Source};
use sqlx::PgPool;
use uuid::Uuid;

async fn user_id(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn conversation_entry(user_id: Uuid, conversation_id: &str) -> Entry<'_> {
    Entry::award(
        user_id,
        NonZeroU32::new(10).unwrap(),
        "conversation_completed",
        Source::Conversation,
        conversation_id,
    )
}

async fn record(pool: &PgPool, entry: &Entry<'_>) -> bool {
    let mut conn = pool.acquire().await.unwrap();
    points::record(&mut conn, entry).await.unwrap()
}

async fn ledger_rows(pool: &PgPool, user_id: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM point_ledger WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn my_points(app: &Router, cookie: &str) -> Value {
    let res = send(app, get("/api/points", Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await
}

async fn seeded(pool: &PgPool) -> (Router, Actors, Uuid) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let student = user_id(pool, "student@example.com").await;
    (app, a, student)
}

#[sqlx::test]
async fn the_same_event_is_recorded_only_once(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let conv = Uuid::new_v4().to_string();

    assert!(record(&pool, &conversation_entry(student, &conv)).await);
    assert!(!record(&pool, &conversation_entry(student, &conv)).await);

    assert_eq!(ledger_rows(&pool, student).await, 1);
    assert_eq!(my_points(&app, &a.student).await["balance"], 10);
}

#[sqlx::test]
async fn concurrent_duplicates_are_recorded_only_once(pool: PgPool) {
    let (_, _, student) = seeded(&pool).await;
    let conv = Uuid::new_v4().to_string();
    let entry = conversation_entry(student, &conv);

    let (x, y) = tokio::join!(record(&pool, &entry), record(&pool, &entry));

    assert!(x ^ y, "exactly one of the two writes should insert");
    assert_eq!(ledger_rows(&pool, student).await, 1);
}

#[sqlx::test]
async fn different_events_each_get_recorded(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let (c1, c2) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    assert!(record(&pool, &conversation_entry(student, &c1)).await);
    assert!(record(&pool, &conversation_entry(student, &c2)).await);
    let achievement = Entry::award(
        student,
        NonZeroU32::new(10).unwrap(),
        "achievement_unlocked",
        Source::Achievement,
        &c1,
    );
    assert!(record(&pool, &achievement).await);

    assert_eq!(my_points(&app, &a.student).await["balance"], 30);
}

#[sqlx::test]
async fn balance_is_the_sum_of_credits_and_debits(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let conv = Uuid::new_v4().to_string();
    record(&pool, &conversation_entry(student, &conv)).await;
    let purchase = Entry::purchase(student, "part_unlocked", "part-hat", 7);
    record(&pool, &purchase).await;

    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(points::balance(&mut conn, student).await.unwrap(), 3);
    assert_eq!(my_points(&app, &a.student).await["balance"], 3);
}

#[sqlx::test]
async fn new_student_has_zero_balance(pool: PgPool) {
    let (app, a, _) = seeded(&pool).await;
    let body = my_points(&app, &a.student).await;
    assert_eq!(body, json!({"balance": 0}));
}

#[sqlx::test]
async fn students_see_only_their_balance_not_the_ledger(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let conv = Uuid::new_v4().to_string();
    record(&pool, &conversation_entry(student, &conv)).await;

    assert_eq!(my_points(&app, &a.student).await, json!({"balance": 10}));
}

#[sqlx::test]
async fn deleting_a_conversation_keeps_its_points(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let conv = start_conversation(&app, &a).await;
    record(&pool, &conversation_entry(student, &conv)).await;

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

    // 不追回點數，帳本紀錄仍在（S-07.2 2.5）
    assert_eq!(my_points(&app, &a.student).await["balance"], 10);
    assert_eq!(ledger_rows(&pool, student).await, 1);
}

#[sqlx::test]
async fn deleting_the_account_removes_its_ledger(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    record(&pool, &conversation_entry(student, "c1")).await;

    let res = send(
        &app,
        json_req(
            "DELETE",
            "/api/students/student@example.com",
            Some(&a.teacher),
            Some(json!({"confirm_student_number": "10000000A"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(ledger_rows(&pool, student).await, 0);
}

#[sqlx::test]
async fn students_only_see_their_own_points(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let other_cookie = add_student(&app, &a, "sub-other", "other@example.com").await;
    let other = user_id(&pool, "other@example.com").await;
    record(&pool, &conversation_entry(student, "mine")).await;
    record(&pool, &conversation_entry(other, "theirs")).await;
    record(&pool, &conversation_entry(other, "theirs-2")).await;

    assert_eq!(my_points(&app, &a.student).await["balance"], 10);
    assert_eq!(my_points(&app, &other_cookie).await["balance"], 20);
}

#[sqlx::test]
async fn points_are_only_readable_by_enrolled_students(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    record(&pool, &conversation_entry(student, "c1")).await;

    let res = send(&app, get("/api/points", None)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    for (cookie, code) in [
        (&a.teacher, "forbidden"),
        (&a.admin, "forbidden"),
        (&a.outsider, "not_enrolled"),
    ] {
        let res = send(&app, get("/api/points", Some(cookie))).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(json_body(res).await["error"]["code"], code);
    }

    let res = send(
        &app,
        get(&format!("/api/points/{student}"), Some(&a.teacher)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn the_database_rejects_unknown_sources_and_negative_prices(pool: PgPool) {
    let (_, _, student) = seeded(&pool).await;
    for (source_type, unit_price) in [("gift", None), ("purchase", Some(-1))] {
        let r = sqlx::query(
            "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price)
             VALUES ($1, -1, 'test', $2, 'x', $3)",
        )
        .bind(student)
        .bind(source_type)
        .bind(unit_price)
        .execute(&pool)
        .await;
        assert!(
            r.is_err(),
            "{source_type} / {unit_price:?} should be rejected"
        );
    }
}

async fn insert_raw(
    pool: &PgPool,
    user_id: Uuid,
    source_type: &str,
    delta: i32,
    unit_price: Option<i32>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price)
         VALUES ($1, $2, 'test', $3, $4, $5)",
    )
    .bind(user_id)
    .bind(delta)
    .bind(source_type)
    .bind(Uuid::new_v4().to_string())
    .bind(unit_price)
    .execute(pool)
    .await
    .map(|_| ())
}

#[sqlx::test]
async fn the_database_keeps_delta_and_unit_price_consistent(pool: PgPool) {
    let (_, _, student) = seeded(&pool).await;

    for (source_type, delta, unit_price) in [
        ("purchase", -30, Some(30)),
        ("purchase", 0, Some(0)),
        ("conversation", 10, None),
        ("task", 5, None),
        ("admin_adjustment", 3, None),
        ("admin_adjustment", -3, None),
    ] {
        assert!(
            insert_raw(&pool, student, source_type, delta, unit_price)
                .await
                .is_ok(),
            "{source_type} / {delta} / {unit_price:?} should be accepted"
        );
    }

    for (source_type, delta, unit_price) in [
        ("purchase", 30, Some(30)),
        ("purchase", -10, Some(30)),
        ("purchase", -30, None),
        ("conversation", 0, None),
        ("admin_adjustment", 0, None),
        ("conversation", 10, Some(10)),
        ("admin_adjustment", -5, Some(5)),
    ] {
        assert!(
            insert_raw(&pool, student, source_type, delta, unit_price)
                .await
                .is_err(),
            "{source_type} / {delta} / {unit_price:?} should be rejected"
        );
    }
}

#[sqlx::test]
async fn constructors_produce_entries_the_database_accepts(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let conv = Uuid::new_v4().to_string();

    assert!(record(&pool, &conversation_entry(student, &conv)).await);
    assert!(
        record(
            &pool,
            &Entry::purchase(student, "part_unlocked", "free-part", 0)
        )
        .await
    );
    let adjustment_id = Uuid::new_v4().to_string();
    let adjustment = Entry::adjustment(
        student,
        NonZeroI32::new(-3).unwrap(),
        "correction",
        &adjustment_id,
    );
    assert!(record(&pool, &adjustment).await);
    assert!(
        record(
            &pool,
            &Entry::purchase(student, "part_unlocked", "part-hat", 7)
        )
        .await
    );

    assert_eq!(ledger_rows(&pool, student).await, 4);
    assert_eq!(my_points(&app, &a.student).await["balance"], 0);
}

#[test]
#[should_panic(expected = "award 只接受入帳來源")]
fn award_rejects_spending_sources() {
    let _ = Entry::award(
        Uuid::nil(),
        NonZeroU32::new(1).unwrap(),
        "wrong",
        Source::Purchase,
        "part",
    );
}

#[sqlx::test]
async fn migrations_can_run_again_on_a_migrated_database(pool: PgPool) {
    sqlx::migrate!().run(&pool).await.unwrap();
    sqlx::migrate!().run(&pool).await.unwrap();
}

/// 直接寫入指定時間的帳本紀錄；`at` 是 SQL 時間運算式，只用測試內的常數。
async fn insert_at(pool: &PgPool, user_id: Uuid, source: (&str, &str), delta: i32, at: &str) {
    let unit_price = (source.0 == "purchase").then_some(-delta);
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price, created_at)
         VALUES ($1, $2, 'secret-reason', $3, $4, $5, {at})"
    )))
    .bind(user_id)
    .bind(delta)
    .bind(source.0)
    .bind(source.1)
    .bind(unit_price)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_history(pool: &PgPool, student: Uuid) {
    for (source, delta, at) in [
        (("conversation", "c1"), 100, "'2026-11-20T01:00:00Z'"),
        (
            ("task", "weekly_dialogue:2026-11-16"),
            20,
            "'2026-11-20T02:00:00Z'",
        ),
        (("purchase", "part-hat"), -30, "'2026-11-20T03:00:00Z'"),
        (
            ("task", "daily_dialogue:2026-11-21"),
            5,
            "'2026-11-21T01:00:00Z'",
        ),
        (("admin_adjustment", "adj-1"), -3, "'2026-11-21T02:00:00Z'"),
        (("achievement", "first:1"), 10, "'2026-11-21T03:00:00Z'"),
    ] {
        insert_at(pool, student, source, delta, at).await;
    }
}

fn summarize(items: &Value) -> Vec<(String, i64, i64)> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["source"].as_str().unwrap().to_owned(),
                i["delta"].as_i64().unwrap(),
                i["balance_after"].as_i64().unwrap(),
            )
        })
        .collect()
}

fn expected(rows: &[(&str, i64, i64)]) -> Vec<(String, i64, i64)> {
    rows.iter()
        .map(|(s, d, b)| ((*s).to_owned(), *d, *b))
        .collect()
}

#[sqlx::test]
async fn history_lists_own_entries_newest_first_with_running_balance(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    add_student(&app, &a, "sub-other", "other@example.com").await;
    let other = user_id(&pool, "other@example.com").await;
    seed_history(&pool, student).await;
    insert_at(
        &pool,
        other,
        ("conversation", "theirs"),
        500,
        "'2026-11-20T01:30:00Z'",
    )
    .await;

    let items = all_items(&app, "/api/points/history", &a.student).await;
    assert_eq!(
        summarize(&items),
        expected(&[
            ("achievement", 10, 102),
            ("admin_adjustment", -3, 92),
            ("task", 5, 95),
            ("purchase", -30, 90),
            ("task", 20, 120),
            ("conversation", 100, 100),
        ])
    );
    assert_eq!(items[0]["created_at"], "2026-11-21T03:00:00Z");
    assert_eq!(items[2]["task_period"], "daily");
    assert_eq!(items[4]["task_period"], "weekly");
    assert_eq!(items[5]["task_period"], Value::Null);
}

#[sqlx::test]
async fn history_never_returns_ledger_ids_or_reasons(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    seed_history(&pool, student).await;

    let body = json_body(send(&app, get("/api/points/history", Some(&a.student))).await).await;
    for item in body["items"].as_array().unwrap() {
        let mut keys: Vec<_> = item.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "balance_after",
                "created_at",
                "delta",
                "source",
                "task_period"
            ]
        );
    }
    assert!(!body.to_string().contains("secret-reason"));
}

#[tokio::test]
async fn history_preserves_legacy_order_and_appends_new_postings() {
    common::with_empty_test_db(|pool| async move {
        let migrations = sqlx::migrate!();
        migrations.run_to(20261227040000, &pool).await.unwrap();
        let (app, a, student) = seeded(&pool).await;
        // Legacy rows were ordered by timestamp even when inserted out of order.
        insert_at(
            &pool,
            student,
            ("conversation", "second"),
            20,
            "now() + interval '2 days'",
        )
        .await;
        insert_at(
            &pool,
            student,
            ("conversation", "first"),
            10,
            "now() + interval '1 day'",
        )
        .await;
        migrations.run(&pool).await.unwrap();
        assert!(record(&pool, &conversation_entry(student, "new")).await);
        let items = all_items(&app, "/api/points/history?limit=1", &a.student).await;
        assert_eq!(
            summarize(&items),
            expected(&[
                ("conversation", 10, 40),
                ("conversation", 20, 30),
                ("conversation", 10, 10)
            ])
        );
    })
    .await;
}

#[sqlx::test]
async fn history_orders_purchase_before_its_reward_across_pages(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    insert_at(
        &pool,
        student,
        ("conversation", "initial"),
        50,
        "now() - interval '1 day'",
    )
    .await;
    let mut tx = pool.begin().await.unwrap();
    for (id, source, delta, price) in [
        (Uuid::from_u128(2), "purchase", -30, Some(30)),
        (Uuid::from_u128(1), "achievement", 5, None),
    ] {
        sqlx::query(
            "INSERT INTO point_ledger (id,user_id,delta,reason,source_type,source_id,unit_price)
                     VALUES ($1,$2,$3,'test',$4,'synthetic',$5)",
        )
        .bind(id)
        .bind(student)
        .bind(delta)
        .bind(source)
        .bind(price)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let items = all_items(&app, "/api/points/history?limit=1", &a.student).await;
    assert_eq!(
        summarize(&items),
        expected(&[
            ("achievement", 5, 25),
            ("purchase", -30, 20),
            ("conversation", 50, 50)
        ])
    );
}

#[sqlx::test]
async fn history_pages_keep_order_and_balance_even_with_equal_timestamps(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    for i in 0..5 {
        insert_at(
            &pool,
            student,
            ("conversation", &format!("c{i}")),
            10,
            "'2026-11-20T01:00:00Z'",
        )
        .await;
    }

    let pages = all_pages(&app, "/api/points/history?limit=2", &a.student).await;
    assert_eq!(pages.len(), 3);
    let balances: Vec<_> = summarize(&items_of(&pages))
        .into_iter()
        .map(|(_, _, b)| b)
        .collect();
    assert_eq!(balances, [50, 40, 30, 20, 10]);
}

#[sqlx::test]
async fn history_filters_by_direction_and_keeps_the_real_balance(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    seed_history(&pool, student).await;
    // 免費部件的點數沒有變動，不是獲得也不是花費
    insert_at(
        &pool,
        student,
        ("purchase", "free-part"),
        0,
        "'2026-11-22T01:00:00Z'",
    )
    .await;

    let spent = all_items(
        &app,
        "/api/points/history?direction=spent&limit=1",
        &a.student,
    )
    .await;
    assert_eq!(
        summarize(&spent),
        expected(&[("admin_adjustment", -3, 92), ("purchase", -30, 90)])
    );
    let earned = all_items(&app, "/api/points/history?direction=earned", &a.student).await;
    assert_eq!(
        summarize(&earned),
        expected(&[
            ("achievement", 10, 102),
            ("task", 5, 95),
            ("task", 20, 120),
            ("conversation", 100, 100),
        ])
    );
    let all = all_items(&app, "/api/points/history", &a.student).await;
    assert_eq!(all.as_array().unwrap().len(), 6);
}

#[sqlx::test]
async fn history_rejects_bad_filters_and_cursors(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    seed_history(&pool, student).await;

    for (query, code) in [
        ("direction=all", "invalid_filter"),
        ("direction=", "invalid_filter"),
        ("limit=0", "invalid_limit"),
        ("cursor=nope", "invalid_cursor"),
    ] {
        let res = send(
            &app,
            get(&format!("/api/points/history?{query}"), Some(&a.student)),
        )
        .await;
        assert_json_error(res, StatusCode::BAD_REQUEST, code).await;
    }

    let first = json_body(
        send(
            &app,
            get(
                "/api/points/history?direction=earned&limit=1",
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    let cursor = first["next_cursor"].as_str().unwrap();
    let res = send(
        &app,
        get(
            &format!("/api/points/history?direction=spent&cursor={cursor}"),
            Some(&a.student),
        ),
    )
    .await;
    assert_json_error(res, StatusCode::BAD_REQUEST, "invalid_cursor").await;
}

#[sqlx::test]
async fn daily_totals_cover_the_last_seven_taipei_days(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    let midnight = |days_ago: i32| {
        format!(
            "((now() AT TIME ZONE 'Asia/Taipei')::date - {days_ago})::timestamp AT TIME ZONE 'Asia/Taipei'"
        )
    };
    for (id, source, delta, at) in [
        ("today", "conversation", 10, midnight(0)),
        // 台北午夜前一秒算前一天
        (
            "yesterday",
            "conversation",
            20,
            format!("{} - interval '1 second'", midnight(0)),
        ),
        ("part", "purchase", -7, midnight(1)),
        ("adjustment", "admin_adjustment", -2, midnight(1)),
        ("oldest", "conversation", 40, midnight(6)),
        (
            "too-old",
            "conversation",
            80,
            format!("{} - interval '1 second'", midnight(6)),
        ),
    ] {
        insert_at(&pool, student, (source, id), delta, &at).await;
    }
    let dates: Vec<String> = sqlx::query_scalar(
        "SELECT ((now() AT TIME ZONE 'Asia/Taipei')::date - n)::text FROM generate_series(6, 0, -1) n",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    let res = send(&app, get("/api/points/daily", Some(&a.student))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let totals = [(40, 0), (0, 0), (0, 0), (0, 0), (0, 0), (20, 9), (10, 0)];
    let want: Vec<_> = dates
        .iter()
        .zip(totals)
        .map(|(date, (earned, spent))| json!({"date": date, "earned": earned, "spent": spent}))
        .collect();
    assert_eq!(json_body(res).await, Value::from(want));
}

#[sqlx::test]
async fn new_student_has_empty_history_and_zero_daily_totals(pool: PgPool) {
    let (app, a, _) = seeded(&pool).await;
    add_student(&app, &a, "sub-other", "other@example.com").await;
    let other = user_id(&pool, "other@example.com").await;
    insert_at(&pool, other, ("conversation", "theirs"), 10, "now()").await;

    let history = json_body(send(&app, get("/api/points/history", Some(&a.student))).await).await;
    assert_eq!(history, json!({"items": [], "next_cursor": null}));
    let daily = json_body(send(&app, get("/api/points/daily", Some(&a.student))).await).await;
    let days = daily.as_array().unwrap();
    assert_eq!(days.len(), 7);
    assert!(days.iter().all(|d| d["earned"] == 0 && d["spent"] == 0));
}

#[sqlx::test]
async fn history_is_only_readable_by_enrolled_students(pool: PgPool) {
    let (app, a, student) = seeded(&pool).await;
    seed_history(&pool, student).await;

    for path in ["/api/points/history", "/api/points/daily"] {
        let res = send(&app, get(path, None)).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        for (cookie, code) in [
            (&a.teacher, "forbidden"),
            (&a.admin, "forbidden"),
            (&a.outsider, "not_enrolled"),
        ] {
            assert_json_error(
                send(&app, get(path, Some(cookie))).await,
                StatusCode::FORBIDDEN,
                code,
            )
            .await;
        }
    }
}

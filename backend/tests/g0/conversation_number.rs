//! 對話的「TAV.」版號（#990）：學生的第幾場對話，建立時保存，之後不變也不重用。

use crate::common;
use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    migrate::{Migration, Migrator},
};
use uuid::Uuid;

const NUMBER_VERSION: i64 = 20261218000000;

async fn create(app: &Router, cookie: &str, topic: &str) -> (StatusCode, Value) {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/conversations",
            Some(cookie),
            Some(json!({"topic_id": topic})),
        ),
    )
    .await;
    (res.status(), json_body(res).await)
}

/// 建立一場個人練習，回傳 (對話 ID, 版號)。
async fn practice(app: &Router, cookie: &str, topic: &str) -> (String, i64) {
    let (status, body) = create(app, cookie, topic).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let number = body["conversation_number"].as_i64();
    (
        body["id"].as_str().unwrap().to_owned(),
        number.unwrap_or_else(|| panic!("建立的回應要有版號：{body}")),
    )
}

/// 依列表順序回傳每場的 (對話 ID, 版號)；逐頁讀完。
async fn listed(app: &Router, cookie: &str, base: &str) -> Vec<(String, i64)> {
    let items = all_items(app, base, cookie).await;
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_owned(),
                c["conversation_number"].as_i64().expect("列表要有版號"),
            )
        })
        .collect()
}

async fn detail_number(app: &Router, cookie: &str, id: &str) -> Option<i64> {
    let res = send(app, get(&format!("/api/conversations/{id}"), Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await["conversation_number"].as_i64()
}

async fn delete(app: &Router, cookie: &str, id: &str) {
    let path = format!("/api/conversations/{id}");
    let res = send(app, json_req("DELETE", &path, Some(cookie), None)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

async fn user_id(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn numbers_follow_creation_order_and_never_change(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("合成題目").await;

    let activity = published_activity_with_topic(&app, &a, "合成活動").await;
    let (c1, n1) = practice(&app, &a.student, &topic).await;
    let c2 = start_from_activity(&app, &a.student, &activity).await;
    let (c3, n3) = practice(&app, &a.student, &topic).await;
    assert_eq!((n1, n3), (1, 3));
    for (id, number) in [(&c1, 1), (&c2, 2), (&c3, 3)] {
        assert_eq!(detail_number(&app, &a.student, id).await, Some(number));
    }

    // 最早的對話有新訊息，列表順序改變，版號不變；逐頁讀取也一樣
    sqlx::query(
        "INSERT INTO messages (conversation_id, role, content, created_at)
         VALUES ($1, 'student', '合成訊息', now() + interval '1 hour')",
    )
    .bind(c1.parse::<Uuid>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let expected = vec![(c1.clone(), 1), (c3.clone(), 3), (c2.clone(), 2)];
    for base in ["/api/conversations", "/api/conversations?limit=1"] {
        assert_eq!(listed(&app, &a.student, base).await, expected);
    }

    // 篩選與封存檢視
    let filtered = format!("/api/conversations?activity_id={activity}");
    assert_eq!(listed(&app, &a.student, &filtered).await, [(c2.clone(), 2)]);
    let path = format!("/api/conversations/{c2}/archive");
    let res = send(&app, json_req("POST", &path, Some(&a.student), None)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        listed(&app, &a.student, "/api/conversations").await,
        [(c1, 1), (c3, 3)]
    );
    assert_eq!(
        listed(&app, &a.student, "/api/conversations?archived=true").await,
        [(c2.clone(), 2)]
    );
    assert_eq!(detail_number(&app, &a.student, &c2).await, Some(2));
}

/// 不遞補、不重用（待確認）：刪除中間或最新一場後，其他版號不變，新的對話拿下一個沒用過的號碼。
#[sqlx::test]
async fn deleted_numbers_are_neither_shifted_nor_reused(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("合成題目").await;
    let (c1, _) = practice(&app, &a.student, &topic).await;
    let (c2, _) = practice(&app, &a.student, &topic).await;
    let (c3, _) = practice(&app, &a.student, &topic).await;

    delete(&app, &a.student, &c1).await;
    assert_eq!(
        listed(&app, &a.student, "/api/conversations").await,
        [(c3.clone(), 3), (c2.clone(), 2)]
    );

    delete(&app, &a.student, &c3).await;
    let (c4, n4) = practice(&app, &a.student, &topic).await;
    assert_eq!(n4, 4, "刪除最新一場後不可重用它的號碼");

    for id in [&c2, &c4] {
        delete(&app, &a.student, id).await;
    }
    assert_eq!(practice(&app, &a.student, &topic).await.1, 5);
}

/// 教師刪除活動會連帶刪除對話；活動內重新開始同一題也拿新的號碼，失敗的 409 不佔號。
#[sqlx::test]
async fn restarting_gets_a_new_number_and_rejected_starts_use_none(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("合成題目").await;
    let activity = published_activity_with_topic(&app, &a, "合成活動").await;
    let first = start_from_activity(&app, &a.student, &activity).await;

    let again = json!({"activity_id": activity});
    let req = json_req("POST", "/api/conversations", Some(&a.student), Some(again));
    let res = send(&app, req).await;
    assert_json_error(res, StatusCode::CONFLICT, "activity_already_started").await;
    assert_eq!(practice(&app, &a.student, &topic).await.1, 2);

    delete(&app, &a.student, &first).await;
    let restarted = start_from_activity(&app, &a.student, &activity).await;
    assert_eq!(detail_number(&app, &a.student, &restarted).await, Some(3));

    sqlx::query("DELETE FROM activities WHERE id = $1")
        .bind(activity.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(practice(&app, &a.student, &topic).await.1, 4);
}

#[sqlx::test]
async fn students_are_numbered_independently_and_cannot_read_each_other(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let other = add_student(&app, &a, "sub-other", "other@example.com").await;
    let topic = seed_topic("合成題目").await;

    let (mine, n1) = practice(&app, &a.student, &topic).await;
    let (theirs, m1) = practice(&app, &other, &topic).await;
    let (theirs2, m2) = practice(&app, &other, &topic).await;
    let (mine2, n2) = practice(&app, &a.student, &topic).await;
    assert_eq!((n1, n2, m1, m2), (1, 2, 1, 2));

    assert_eq!(
        listed(&app, &a.student, "/api/conversations").await,
        [(mine2, 2), (mine.clone(), 1)]
    );
    assert_eq!(
        listed(&app, &other, "/api/conversations").await,
        [(theirs2, 2), (theirs.clone(), 1)]
    );

    let path = format!("/api/conversations/{theirs}");
    let res = send(&app, get(&path, Some(&a.student))).await;
    assert_json_error(res, StatusCode::NOT_FOUND, "not_found").await;
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
    ] {
        for path in ["/api/conversations".to_owned(), path.clone()] {
            let res = send(&app, get(&path, cookie)).await;
            assert_eq!(res.status(), status, "{path}");
            assert!(
                !json_body(res)
                    .await
                    .to_string()
                    .contains("conversation_number")
            );
        }
    }
}

/// 同時建立：第一場還沒提交時，第二場要等它，提交後拿下一個號碼；第一場若放棄，號碼不留空缺。
#[sqlx::test]
async fn simultaneous_creations_get_distinct_numbers(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("合成題目").await;
    let student = user_id(&pool, "student@example.com").await;

    let mut expected = 1;
    for commit in [true, false] {
        let mut tx = pool.begin().await.unwrap();
        let first: i32 = sqlx::query_scalar(
            "INSERT INTO conversations (user_id, title) VALUES ($1, '合成對話')
             RETURNING conversation_number",
        )
        .bind(student)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(first, expected);

        let finish = async {
            wait_until_blocked_on_lock(&pool).await;
            if commit {
                tx.commit().await.unwrap();
            } else {
                tx.rollback().await.unwrap();
            }
        };
        let ((_, second), ()) = tokio::join!(practice(&app, &a.student, &topic), finish);
        let taken = if commit { first + 1 } else { first };
        assert_eq!(second, i64::from(taken));
        expected = taken + 1;
    }

    let next = || practice(&app, &a.student, &topic);
    let (w, x, y, z) = tokio::join!(next(), next(), next(), next());
    let mut numbers = [w.1, x.1, y.1, z.1];
    numbers.sort_unstable();
    let start = i64::from(expected);
    assert_eq!(numbers, [start, start + 1, start + 2, start + 3]);
}

/// 刪除帳號與建立對話同時發生：建立的一方等刪除完成後失敗，不形成 deadlock，也不留下對話。
#[sqlx::test]
async fn account_deletion_does_not_deadlock_with_a_new_conversation(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("合成題目").await;
    let student = user_id(&pool, "student@example.com").await;
    practice(&app, &a.student, &topic).await;

    // 與刪除帳號的端點相同的鎖序：先鎖帳號，再刪除（連帶刪除對話）
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
        .bind(student)
        .execute(&mut *tx)
        .await
        .unwrap();
    let remove = async {
        wait_until_blocked_on_lock(&pool).await;
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(student)
            .execute(&mut *tx)
            .await
            .expect("刪除帳號不可因 deadlock 失敗");
        tx.commit().await.unwrap();
    };
    let ((status, _), ()) = tokio::join!(create(&app, &a.student, &topic), remove);
    assert_ne!(status, StatusCode::CREATED);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM conversations WHERE user_id = $1")
        .bind(student)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

fn migrator(keep: impl Fn(&Migration) -> bool) -> Migrator {
    let all = sqlx::migrate!("./migrations");
    Migrator::with_migrations(all.iter().filter(|m| keep(m)).cloned().collect())
}

/// 既有資料：依建立時間補號（時間相同時依 ID），之後由資料庫接續編號，包含不知道這個欄位的寫入。
#[tokio::test]
async fn existing_conversations_are_numbered_by_creation_time() {
    with_empty_test_db(|pool| async move {
        migrator(|m| m.version < NUMBER_VERSION)
            .run(&pool)
            .await
            .unwrap();
        let one = seed_user(&pool, "one@example.test").await;
        let two = seed_user(&pool, "two@example.test").await;
        let none = seed_user(&pool, "none@example.test").await;
        // 寫入順序故意與建立時間相反
        for (id, user, created) in [
            (9u128, one, "2026-11-03T00:00:00Z"),
            (2, one, "2026-11-02T00:00:00Z"),
            (1, one, "2026-11-02T00:00:00Z"),
            (5, one, "2026-11-01T00:00:00Z"),
            (4, two, "2026-11-02T12:00:00Z"),
            (3, two, "2026-11-01T12:00:00Z"),
        ] {
            sqlx::query(
                "INSERT INTO conversations (id, user_id, title, created_at)
                 VALUES ($1, $2, '合成對話', $3::text::timestamptz)",
            )
            .bind(Uuid::from_u128(id))
            .bind(user)
            .bind(created)
            .execute(&pool)
            .await
            .unwrap();
        }

        let all = sqlx::migrate!("./migrations");
        all.run(&pool).await.unwrap();
        all.run(&pool).await.unwrap();

        let numbered: Vec<(Uuid, Uuid, i32)> = sqlx::query_as(
            "SELECT user_id, id, conversation_number FROM conversations
             ORDER BY user_id = $1 DESC, conversation_number",
        )
        .bind(one)
        .fetch_all(&pool)
        .await
        .unwrap();
        let expected = [
            (one, 5, 1),
            (one, 1, 2),
            (one, 2, 3),
            (one, 9, 4),
            (two, 3, 1),
            (two, 4, 2),
        ]
        .map(|(user, id, n)| (user, Uuid::from_u128(id), n));
        assert_eq!(numbered, expected);

        // 刪除最新一場後由舊版程式的寫法（不帶版號）新增，仍接續既有的最大號碼
        sqlx::query("DELETE FROM conversations WHERE id = $1")
            .bind(Uuid::from_u128(9))
            .execute(&pool)
            .await
            .unwrap();
        for (user, expected) in [(one, 5), (two, 3), (none, 1)] {
            // 同一個敘述寫入多筆也各自編號；自行指定的號碼不採用
            let numbers: Vec<i32> = sqlx::query_scalar(
                "INSERT INTO conversations (user_id, title, conversation_number)
                 VALUES ($1, '合成對話', 99), ($1, '合成對話', 99)
                 RETURNING conversation_number",
            )
            .bind(user)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(numbers, [expected, expected + 1]);
        }

        // 資料庫保證同一位學生不重複
        let err =
            sqlx::query("UPDATE conversations SET conversation_number = 1 WHERE user_id = $1")
                .bind(two)
                .execute(&pool)
                .await
                .unwrap_err();
        assert_eq!(
            err.as_database_error().and_then(|e| e.constraint()),
            Some("conversations_user_number_uniq")
        );
    })
    .await;
}

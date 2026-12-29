use crate::common;
use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn all_pages(app: &Router, base: &str, cookie: &str) -> Vec<Value> {
    let sep = if base.contains('?') { '&' } else { '?' };
    let mut path = base.to_string();
    let mut pages = Vec::new();
    loop {
        let res = send(app, get(&path, Some(cookie))).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        let page = json_body(res).await;
        let next = page["next_cursor"].as_str().map(str::to_string);
        pages.push(page);
        assert!(pages.len() <= 30, "too many pages");
        match next {
            Some(cursor) => path = format!("{base}{sep}cursor={cursor}"),
            None => break,
        }
    }
    pages
}

fn field(pages: &[Value], name: &str) -> Vec<String> {
    pages
        .iter()
        .flat_map(|p| p["items"].as_array().unwrap().iter())
        .map(|r| r[name].as_str().unwrap().to_string())
        .collect()
}

async fn enroll(app: &Router, a: &Actors, n: usize) -> Vec<String> {
    let emails: Vec<String> = (1..=n).map(|i| format!("s{i:02}@example.com")).collect();
    let res = import_roster_linking_emails(app, &a.admin, &a.classroom, &emails.join("\n")).await;
    assert!(res.status().is_success());
    emails
}

async fn error_code(app: &Router, path: &str, cookie: &str) -> (StatusCode, String) {
    let res = send(app, get(path, Some(cookie))).await;
    let status = res.status();
    let code = json_body(res).await["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    (status, code)
}

#[sqlx::test]
async fn students_paginate_by_id_with_total_on_every_page(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let mut want = enroll(&app, &a, 5).await;
    want.push("student@example.com".into());
    want.sort();

    let base = format!("/api/classrooms/{}/students?limit=2", a.classroom);
    let pages = all_pages(&app, &base, &a.teacher).await;
    assert_eq!(pages.len(), 3);
    let mut emails = field(&pages, "email");
    emails.sort();
    assert_eq!(emails, want);
    let ids = field(&pages, "id");
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    for p in &pages {
        assert_eq!(p["total"], 6);
    }
    assert_eq!(pages[2]["next_cursor"], Value::Null);
}

#[sqlx::test]
async fn students_items_only_carry_allowed_fields(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let res = send(
        &app,
        get(
            &format!("/api/classrooms/{}/students", a.classroom),
            Some(&a.teacher),
        ),
    )
    .await;
    let page = json_body(res).await;
    let mut keys: Vec<&str> = page["items"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "completed_conversations",
            "disabled",
            "display_name",
            "email",
            "has_account",
            "id",
            "student_number"
        ]
    );
    let mut top: Vec<&str> = page
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    top.sort();
    assert_eq!(top, ["items", "next_cursor", "total"]);
}

#[sqlx::test]
async fn students_q_matches_email_or_display_name_across_all_pages(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    enroll(&app, &a, 12).await;
    sqlx::query("UPDATE users SET display_name = 'Alice Synthetic' WHERE email IN ('s03@example.com', 's11@example.com')")
        .execute(&pool)
        .await
        .unwrap();
    let base = format!("/api/classrooms/{}/students", a.classroom);

    for (q, want) in [
        (
            "S1",
            vec!["s10@example.com", "s11@example.com", "s12@example.com"],
        ),
        ("alice", vec!["s03@example.com", "s11@example.com"]),
        ("%20SYNTH", vec!["s03@example.com", "s11@example.com"]),
        ("s11", vec!["s11@example.com"]),
        ("no-such-text", vec![]),
        ("%25", vec![]),
        ("_", vec![]),
        ("s_1", vec![]),
        ("%20alice%20", vec!["s03@example.com", "s11@example.com"]),
    ] {
        let pages = all_pages(&app, &format!("{base}?limit=1&q={q}"), &a.teacher).await;
        let mut emails = field(&pages, "email");
        emails.sort();
        assert_eq!(emails, want, "{q}");
        for p in &pages {
            assert_eq!(p["total"], want.len(), "{q}");
        }
    }
    let page = json_body(send(&app, get(&format!("{base}?limit=1"), Some(&a.teacher))).await).await;
    assert_eq!(page["total"], 13);
}

#[sqlx::test]
async fn students_q_matches_the_student_number(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    enroll(&app, &a, 3).await;
    // 只有學號、沒有電子郵件的學生：教師只能用姓名或學號找到他
    sqlx::query(
        "UPDATE users SET student_id = '11500004D', email = NULL WHERE email = 's01@example.com'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let base = format!("/api/classrooms/{}/students", a.classroom);
    for (q, want) in [
        ("11500004", vec!["11500004D"]),
        ("11500004d", vec!["11500004D"]),
        ("%2011500004D%20", vec!["11500004D"]),
        ("11500004E", vec![]),
        ("1150000_D", vec![]),
    ] {
        let pages = all_pages(&app, &format!("{base}?limit=1&q={q}"), &a.teacher).await;
        assert_eq!(field(&pages, "student_number"), want, "{q}");
        for p in &pages {
            assert_eq!(p["total"], want.len(), "{q}");
        }
    }
}

#[sqlx::test]
async fn students_q_never_matches_other_fields(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE email = 'student@example.com'")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO conversations (user_id, classroom_id, title) VALUES ($1, $2::uuid, 'Secret synthetic topic')")
        .bind(user)
        .bind(&a.classroom)
        .execute(&pool)
        .await
        .unwrap();
    let page = json_body(
        send(
            &app,
            get(
                &format!("/api/classrooms/{}/students?q=secret", a.classroom),
                Some(&a.teacher),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(page["items"], json!([]));
    assert_eq!(page["total"], 0);
}

#[sqlx::test]
async fn students_q_is_scoped_to_the_classroom(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let other = create_classroom(&app, &a.teacher, "另一間").await;
    import_roster_linking_emails(&app, &a.teacher, &other, "elsewhere@example.com").await;
    let page = json_body(
        send(
            &app,
            get(
                &format!("/api/classrooms/{}/students?q=elsewhere", a.classroom),
                Some(&a.teacher),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(page["items"], json!([]));
    assert_eq!(page["total"], 0);
}

#[sqlx::test]
async fn students_cursor_is_bound_to_q(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    enroll(&app, &a, 6).await;
    let base = format!("/api/classrooms/{}/students", a.classroom);
    let first =
        json_body(send(&app, get(&format!("{base}?limit=1&q=s0"), Some(&a.teacher))).await).await;
    let cursor = first["next_cursor"].as_str().unwrap();
    for q in ["s0", "S0", "%20s0%20"] {
        let res = send(
            &app,
            get(
                &format!("{base}?limit=1&q={q}&cursor={cursor}"),
                Some(&a.teacher),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK, "{q}");
    }
    for query in ["q=s1", "x=1"] {
        let (status, code) = error_code(
            &app,
            &format!("{base}?limit=1&{query}&cursor={cursor}"),
            &a.teacher,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(code, "invalid_cursor", "{query}");
    }
    let plain =
        json_body(send(&app, get(&format!("{base}?limit=1"), Some(&a.teacher))).await).await;
    let plain_cursor = plain["next_cursor"].as_str().unwrap();
    let (status, code) = error_code(
        &app,
        &format!("{base}?limit=1&q=s0&cursor={plain_cursor}"),
        &a.teacher,
    )
    .await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::BAD_REQUEST, "invalid_cursor")
    );
    let decoded = String::from_utf8(
        base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, cursor).unwrap(),
    )
    .unwrap();
    assert!(
        !decoded.contains("s0@") && !decoded.contains("\"s0\""),
        "{decoded}"
    );
}

#[sqlx::test]
async fn students_validate_input(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let base = format!("/api/classrooms/{}/students", a.classroom);
    let too_long = "a".repeat(101);
    for (query, code) in [
        ("limit=0", "invalid_limit"),
        ("limit=201", "invalid_limit"),
        ("limit=-1", "invalid_limit"),
        ("limit=x", "invalid_limit"),
        ("limit=", "invalid_limit"),
        ("cursor=broken", "invalid_cursor"),
        ("cursor=", "invalid_cursor"),
        ("cursor=e30", "invalid_cursor"),
        ("q=", "invalid_filter"),
        ("q=%20%20", "invalid_filter"),
        (&format!("q={too_long}"), "invalid_filter"),
    ] {
        let (status, got) = error_code(&app, &format!("{base}?{query}"), &a.teacher).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(got, code, "{query}");
    }
    let res = send(&app, get(&format!("{base}?limit=200"), Some(&a.teacher))).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test]
async fn students_authorization_is_preserved(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let other_teacher = {
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/admin/teachers",
                Some(&a.admin),
                Some(json!({"email": "teacher2@example.com"})),
            ),
        )
        .await;
        assert!(res.status().is_success());
        login_as(&app, "sub-teacher2", "teacher2@example.com").await
    };
    let path = format!("/api/classrooms/{}/students?limit=2&q=student", a.classroom);
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(other_teacher.as_str()), StatusCode::NOT_FOUND),
        (Some(a.teacher.as_str()), StatusCode::OK),
        (Some(a.admin.as_str()), StatusCode::OK),
    ] {
        assert_eq!(send(&app, get(&path, cookie)).await.status(), status);
    }
}

#[sqlx::test]
async fn roster_paginates_by_id_as_objects(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let mut want = enroll(&app, &a, 4).await;
    want.push("student@example.com".into());
    want.sort();
    let base = format!("/api/classrooms/{}/roster?limit=2", a.classroom);
    let pages = all_pages(&app, &base, &a.teacher).await;
    assert_eq!(pages.len(), 3);
    let mut emails = field(&pages, "email");
    emails.sort();
    assert_eq!(emails, want);
    let ids = field(&pages, "id");
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    assert!(pages[0]["items"][0]["id"].is_string());
    assert_eq!(pages[2]["next_cursor"], Value::Null);
}

#[sqlx::test]
async fn roster_validates_input_and_rejects_foreign_cursors(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    enroll(&app, &a, 3).await;
    let base = format!("/api/classrooms/{}", a.classroom);
    for (query, code) in [
        ("limit=0", "invalid_limit"),
        ("limit=201", "invalid_limit"),
        ("limit=x", "invalid_limit"),
        ("cursor=broken", "invalid_cursor"),
        ("cursor=", "invalid_cursor"),
    ] {
        let (status, got) = error_code(&app, &format!("{base}/roster?{query}"), &a.teacher).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(got, code, "{query}");
    }
    let students = json_body(
        send(
            &app,
            get(&format!("{base}/students?limit=1"), Some(&a.teacher)),
        )
        .await,
    )
    .await;
    let cursor = students["next_cursor"].as_str().unwrap();
    let (status, code) =
        error_code(&app, &format!("{base}/roster?cursor={cursor}"), &a.teacher).await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::BAD_REQUEST, "invalid_cursor")
    );
}

#[sqlx::test]
async fn roster_empty_page_and_authorization(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let empty = create_classroom(&app, &a.teacher, "空教室").await;
    let page = json_body(
        send(
            &app,
            get(&format!("/api/classrooms/{empty}/roster"), Some(&a.teacher)),
        )
        .await,
    )
    .await;
    assert_eq!(page, json!({"items": [], "next_cursor": null}));
    let path = format!("/api/classrooms/{}/roster", a.classroom);
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.teacher.as_str()), StatusCode::OK),
        (Some(a.admin.as_str()), StatusCode::OK),
    ] {
        assert_eq!(send(&app, get(&path, cookie)).await.status(), status);
    }
}

async fn seed_activities(pool: &PgPool, classroom: &str, topic: &str, specs: &[(u128, &str)]) {
    for (n, created) in specs {
        let id = Uuid::from_u128(*n);
        sqlx::query(
            "INSERT INTO activities (id, title, classroom_id, status, created_at)
             VALUES ($1, 'Synthetic', $2::uuid, 'draft', $3::timestamptz)",
        )
        .bind(id)
        .bind(classroom)
        .bind(created)
        .execute(pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO activity_topics (activity_id, topic_id, position)
             VALUES ($1, $2::uuid, 0)",
        )
        .bind(id)
        .bind(topic)
        .execute(pool)
        .await
        .unwrap();
    }
}

#[sqlx::test]
async fn activities_paginate_newest_first_with_stable_ties(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "Synthetic topic").await;
    seed_activities(
        &pool,
        &a.classroom,
        &topic,
        &[
            (6, "2026-01-03T00:00:00Z"),
            (1, "2026-01-02T00:00:00Z"),
            (2, "2026-01-02T00:00:00Z"),
            (3, "2026-01-02T00:00:00Z"),
            (4, "2026-01-02T00:00:00Z"),
            (5, "2026-01-01T00:00:00Z"),
        ],
    )
    .await;
    let pages = all_pages(&app, "/api/activities?limit=2", &a.teacher).await;
    assert_eq!(pages.len(), 3);
    let want: Vec<String> = [6u128, 1, 2, 3, 4, 5]
        .iter()
        .map(|n| Uuid::from_u128(*n).to_string())
        .collect();
    assert_eq!(field(&pages, "id"), want);
    assert_eq!(pages[2]["next_cursor"], Value::Null);
}

#[sqlx::test]
async fn activities_filter_status_before_pagination_and_combine_with_archive(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("測試題目").await;
    let time = "2026-01-02T00:00:00Z";
    seed_activities(
        &pool,
        &a.classroom,
        &topic,
        &[(1, time), (2, time), (3, time), (4, time), (5, time)],
    )
    .await;
    sqlx::query(
        "UPDATE activities SET status = CASE WHEN id = $1 THEN 'closed' ELSE 'published' END,
            is_archived = id = $2, opens_at = now() + interval '1 day'
         WHERE id <> $3",
    )
    .bind(Uuid::from_u128(3))
    .bind(Uuid::from_u128(5))
    .bind(Uuid::from_u128(1))
    .execute(&pool)
    .await
    .unwrap();
    for (filter, expected) in [
        ("published", vec![2, 4]),
        ("draft", vec![1]),
        ("closed", vec![3]),
        ("published&archived=true", vec![5]),
        ("draft&archived=true", vec![]),
    ] {
        let url = format!(
            "/api/activities?classroom_id={}&limit=1&status={filter}",
            a.classroom
        );
        let pages = all_pages(&app, &url, &a.teacher).await;
        let ids: Vec<_> = expected
            .into_iter()
            .map(|id| Uuid::from_u128(id).to_string())
            .collect();
        assert_eq!(field(&pages, "id"), ids, "{filter}");
        assert_eq!(pages.len(), ids.len().max(1));
    }
}

#[sqlx::test]
async fn activities_count_each_current_student_once_from_the_first_conversation(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let t1 = seed_topic("第一題").await;
    let t2 = seed_topic("第二題").await;
    let activity = publish_activity(&app, &a, "活動", &t1).await;
    let other = publish_activity(&app, &a, "未參與活動", &t1).await;
    sqlx::query("INSERT INTO activity_topics (activity_id, topic_id, position) VALUES ($1::uuid, $2::uuid, 1)")
        .bind(&activity).bind(&t2).execute(&pool).await.unwrap();
    for topic in [&t1, &t2] {
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/conversations",
                Some(&a.student),
                Some(json!({"activity_id": activity, "topic_id": topic})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED);
    }
    let removed = add_student(&app, &a, "removed", "removed@example.com").await;
    let disabled = add_student(&app, &a, "disabled", "disabled@example.com").await;
    let second = add_student(&app, &a, "second", "second@example.com").await;
    let conv = start_from_activity(&app, &removed, &activity).await;
    seed_student_message(&pool, &conv, "合成機密訊息").await;
    start_from_activity(&app, &disabled, &activity).await;
    sqlx::query("DELETE FROM enrollments WHERE user_id = (SELECT id FROM users WHERE email = 'removed@example.com')")
        .execute(&pool).await.unwrap();
    sqlx::query("UPDATE users SET disabled_at = now() WHERE email = 'disabled@example.com'")
        .execute(&pool)
        .await
        .unwrap();

    let check_counts = |page: &Value, participating| {
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        for (id, count) in [(&activity, participating), (&other, 0)] {
            let row = items.iter().find(|r| r["id"] == *id).unwrap();
            assert_eq!(row["students_participating"], count);
            assert_eq!(row["students_total"], 2);
        }
        assert!(!page.to_string().contains("合成機密訊息"));
        assert!(!page.to_string().contains("@example.com"));
    };
    let url = "/api/activities?status=published";
    // 開了兩題但尚未送訊息也算一人。
    check_counts(
        &json_body(send(&app, get(url, Some(&a.teacher))).await).await,
        1,
    );

    // 第二位學生結束並封存對話後仍算參與，管理者只看得到人數。
    let id = start_from_activity(&app, &second, &activity).await;
    seed_student_message(&pool, &id, "名單內合成機密訊息").await;
    sqlx::query(
        "UPDATE conversations SET status = 'ended', ended_at = now(), archived_at = now()
         WHERE id = $1::uuid",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    for cookie in [&a.teacher, &a.admin] {
        check_counts(
            &json_body(send(&app, get(url, Some(cookie))).await).await,
            2,
        );
    }
}

#[sqlx::test]
async fn activities_pagination_keeps_classroom_scope(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "Synthetic topic").await;
    let other = create_classroom(&app, &a.teacher, "另一間").await;
    let (t2, room_other) = {
        let res = send(
            &app,
            json_req(
                "POST",
                "/api/admin/teachers",
                Some(&a.admin),
                Some(json!({"email": "teacher2@example.com"})),
            ),
        )
        .await;
        assert!(res.status().is_success());
        let cookie = login_as(&app, "sub-teacher2", "teacher2@example.com").await;
        let room = create_classroom(&app, &cookie, "他班").await;
        (cookie, room)
    };
    seed_activities(
        &pool,
        &a.classroom,
        &topic,
        &[(1, "2026-01-03T00:00:00Z"), (2, "2026-01-02T00:00:00Z")],
    )
    .await;
    seed_activities(&pool, &other, &topic, &[(3, "2026-01-01T00:00:00Z")]).await;
    seed_activities(&pool, &room_other, &topic, &[(4, "2026-01-04T00:00:00Z")]).await;

    let ids =
        |n: &[u128]| -> Vec<String> { n.iter().map(|n| Uuid::from_u128(*n).to_string()).collect() };
    let mine = all_pages(&app, "/api/activities?limit=1", &a.teacher).await;
    assert_eq!(field(&mine, "id"), ids(&[1, 2, 3]));
    let one = all_pages(
        &app,
        &format!("/api/activities?limit=1&classroom_id={}", a.classroom),
        &a.teacher,
    )
    .await;
    assert_eq!(field(&one, "id"), ids(&[1, 2]));
    let theirs = all_pages(&app, "/api/activities?limit=1", &t2).await;
    assert_eq!(field(&theirs, "id"), ids(&[4]));
    let admin = all_pages(&app, "/api/activities?limit=2", &a.admin).await;
    assert_eq!(field(&admin, "id"), ids(&[4, 1, 2, 3]));
    assert_eq!(admin[0]["items"][0]["students_total"], 0);
    assert_eq!(admin[0]["items"][0]["students_participating"], 0);
    assert_eq!(admin[0]["items"][1]["students_total"], 1);
    let res = send(
        &app,
        get(
            &format!("/api/activities?status=draft&classroom_id={room_other}"),
            Some(&a.teacher),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn activities_validate_input_default_and_authorization(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "Synthetic topic").await;
    for (query, code) in [
        ("status=unknown", "validation"),
        ("status=", "validation"),
        ("limit=0", "invalid_limit"),
        ("limit=201", "invalid_limit"),
        ("limit=", "invalid_limit"),
        ("cursor=broken", "invalid_cursor"),
        ("cursor=", "invalid_cursor"),
    ] {
        let (status, got) = error_code(&app, &format!("/api/activities?{query}"), &a.teacher).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(got, code, "{query}");
    }
    let empty = json_body(send(&app, get("/api/activities", Some(&a.teacher))).await).await;
    assert_eq!(empty, json!({"items": [], "next_cursor": null}));
    sqlx::query(
        "WITH ins_a AS (
             INSERT INTO activities (title, classroom_id, created_at)
             SELECT 'Synthetic', $2::uuid, now() - make_interval(secs => g)
             FROM generate_series(1, 201) g
             RETURNING id
         )
         INSERT INTO activity_topics (activity_id, topic_id, position)
         SELECT id, $1::uuid, 0 FROM ins_a",
    )
    .bind(&topic)
    .bind(&a.classroom)
    .execute(&pool)
    .await
    .unwrap();
    for (query, count) in [("", 50), ("?limit=200", 200)] {
        let page = json_body(
            send(
                &app,
                get(&format!("/api/activities{query}"), Some(&a.teacher)),
            )
            .await,
        )
        .await;
        assert_eq!(page["items"].as_array().unwrap().len(), count);
        assert!(page["next_cursor"].is_string());
    }
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.teacher.as_str()), StatusCode::OK),
        (Some(a.admin.as_str()), StatusCode::OK),
    ] {
        assert_eq!(
            send(&app, get("/api/activities?limit=2&status=draft", cookie))
                .await
                .status(),
            status
        );
    }
}

/// 「待處理」卡（#1111）：進行中且在 `closes_before` 之前截止的活動，依截止時間由近到遠。
#[sqlx::test]
async fn activities_closing_soon_lists_only_open_activities_by_deadline(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = create_topic(&app, &a, "Synthetic topic").await;
    let archived_room = create_classroom(&app, &a.teacher, "已封存").await;
    // 建立時間與截止時間的順序相反，證明不是沿用列表的排序
    let day = |n: u128| format!("2026-01-{n:02}T00:00:00Z");
    let days: Vec<(u128, String)> = (1..=11).map(|n| (n, day(n))).collect();
    let specs: Vec<(u128, &str)> = days.iter().map(|(n, d)| (*n, d.as_str())).collect();
    seed_activities(&pool, &a.classroom, &topic, &specs).await;
    seed_activities(
        &pool,
        &archived_room,
        &topic,
        &[(12, "2026-01-12T00:00:00Z")],
    )
    .await;
    // (id, 狀態, 封存, 開放, 截止)；時間是相對於截止界線 2100-01-04 的固定值或相對於現在的界線
    for (id, status, archived, opens, closes) in [
        (1, "published", false, None, Some("2100-01-01T00:00:00Z")),
        (2, "published", false, None, Some("2100-01-02T00:00:00Z")),
        (
            3,
            "published",
            false,
            Some("2026-01-01T00:00:00Z"),
            Some("2100-01-02T00:00:00Z"),
        ),
        (4, "published", false, None, Some("2100-01-03T23:59:59Z")),
        // 剛好在界線上不算
        (5, "published", false, None, Some("2100-01-04T00:00:00Z")),
        // 已過期、沒有截止時間、尚未開放、草稿、已結束、已封存
        (6, "published", false, None, Some("2026-01-02T00:00:00Z")),
        (7, "published", false, None, None),
        (
            8,
            "published",
            false,
            Some("2099-12-31T00:00:00Z"),
            Some("2100-01-01T00:00:00Z"),
        ),
        (9, "draft", false, None, Some("2100-01-01T00:00:00Z")),
        (10, "closed", false, None, Some("2100-01-01T00:00:00Z")),
        (11, "published", true, None, Some("2100-01-01T00:00:00Z")),
        (12, "published", false, None, Some("2100-01-01T00:00:00Z")),
    ] {
        sqlx::query(
            "UPDATE activities SET status = $2, is_archived = $3,
                    opens_at = $4::timestamptz, closes_at = $5::timestamptz WHERE id = $1",
        )
        .bind(Uuid::from_u128(id))
        .bind(status)
        .bind(archived)
        .bind(opens)
        .bind(closes)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE classrooms SET is_archived = true WHERE id = $1::uuid")
        .bind(&archived_room)
        .execute(&pool)
        .await
        .unwrap();

    let ids =
        |n: &[u128]| -> Vec<String> { n.iter().map(|n| Uuid::from_u128(*n).to_string()).collect() };
    let base = "/api/activities?closes_before=2100-01-04T00:00:00Z";
    for cookie in [&a.teacher, &a.admin] {
        let top = json_body(send(&app, get(&format!("{base}&limit=3"), Some(cookie))).await).await;
        assert_eq!(field(&[top], "id"), ids(&[1, 2, 3]));
        // 截止時間相同時以 id 排序，翻頁不重複也不漏
        let pages = all_pages(&app, &format!("{base}&limit=1"), cookie).await;
        assert_eq!(field(&pages, "id"), ids(&[1, 2, 3, 4]));
    }
    for (query, expected) in [
        (
            format!("{base}&classroom_id={}", a.classroom),
            vec![1, 2, 3, 4],
        ),
        (format!("{base}&classroom_id={archived_room}"), vec![]),
        (format!("{base}&status=draft"), vec![]),
        (format!("{base}&archived=true"), vec![]),
    ] {
        let pages = all_pages(&app, &query, &a.teacher).await;
        assert_eq!(field(&pages, "id"), ids(&expected), "{query}");
    }

    let first =
        json_body(send(&app, get(&format!("{base}&limit=1"), Some(&a.teacher))).await).await;
    let cursor = first["next_cursor"].as_str().unwrap();
    // 兩種排序的游標不能混用
    let (status, code) = error_code(
        &app,
        &format!("/api/activities?cursor={cursor}"),
        &a.teacher,
    )
    .await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::BAD_REQUEST, "invalid_cursor")
    );
    for bad in ["", "soon", "2100-01-04", "-9999-01-01T00:00:00Z"] {
        let (status, code) = error_code(
            &app,
            &format!("/api/activities?closes_before={bad}"),
            &a.teacher,
        )
        .await;
        assert_eq!(
            (status, code.as_str()),
            (StatusCode::BAD_REQUEST, "validation"),
            "{bad}"
        );
    }
}

#[sqlx::test]
async fn activities_closing_soon_keeps_authorization_and_participation(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let topic = seed_topic("測試題目").await;
    let activity = publish_activity(&app, &a, "快截止", &topic).await;
    sqlx::query("UPDATE activities SET closes_at = '2100-01-01T00:00:00Z' WHERE id = $1::uuid")
        .bind(&activity)
        .execute(&pool)
        .await
        .unwrap();
    start_from_activity(&app, &a.student, &activity).await;
    let added = send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&a.admin),
            Some(json!({"email": "teacher2@example.com"})),
        ),
    )
    .await;
    assert!(added.status().is_success());
    let other_teacher = login_as(&app, "sub-teacher2", "teacher2@example.com").await;

    let base = "/api/activities?closes_before=2100-01-02T00:00:00Z&limit=3";
    let scoped = format!("{base}&classroom_id={}", a.classroom);
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(&a.student), StatusCode::FORBIDDEN),
        (Some(&a.outsider), StatusCode::FORBIDDEN),
        (Some(&other_teacher), StatusCode::NOT_FOUND),
        (Some(&a.teacher), StatusCode::OK),
        (Some(&a.admin), StatusCode::OK),
    ] {
        let res = send(&app, get(&scoped, cookie.map(String::as_str))).await;
        assert_eq!(res.status(), status);
        if status == StatusCode::OK {
            let page = json_body(res).await;
            assert_eq!(page["items"][0]["id"], activity.as_str());
            assert_eq!(page["items"][0]["students_participating"], 1);
            assert_eq!(page["items"][0]["students_total"], 1);
        }
    }
    let theirs = json_body(send(&app, get(base, Some(&other_teacher))).await).await;
    assert_eq!(theirs["items"], json!([]));
}

#[sqlx::test]
async fn roster_and_student_pages_are_stable_when_an_email_is_added(pool: PgPool) {
    let app = test_app(pool.clone());
    let actors = seed_actors(&app).await;
    let room = create_classroom(&app, &actors.teacher, "分頁測試教室").await;
    let response = import_roster_linking_emails(
        &app,
        &actors.teacher,
        &room,
        "甲,11111111A,\n乙,22222222B,\n丙,33333333C,",
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    for endpoint in ["roster", "students"] {
        let base = format!("/api/classrooms/{room}/{endpoint}?limit=1");
        let first = json_body(send(&app, get(&base, Some(&actors.teacher))).await).await;
        let first_id = first["items"][0]["id"].as_str().unwrap();
        let cursor = first["next_cursor"].as_str().unwrap();
        sqlx::query("UPDATE users SET email = 'zzz@example.com' WHERE id = $1::uuid")
            .bind(first_id)
            .execute(&pool)
            .await
            .unwrap();
        let unseen: Uuid = sqlx::query_scalar("SELECT user_id FROM enrollments WHERE classroom_id = $1::uuid AND user_id <> $2::uuid ORDER BY user_id LIMIT 1")
            .bind(&room)
            .bind(first_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE users SET email = '000@example.com' WHERE id = $1")
            .bind(unseen)
            .execute(&pool)
            .await
            .unwrap();
        let mut next = Some(cursor.to_owned());
        let mut rest = Vec::new();
        while let Some(cursor) = next {
            let page = json_body(
                send(
                    &app,
                    get(&format!("{base}&cursor={cursor}"), Some(&actors.teacher)),
                )
                .await,
            )
            .await;
            rest.extend(field(std::slice::from_ref(&page), "id"));
            next = page["next_cursor"].as_str().map(str::to_owned);
            assert!(rest.len() <= 3);
        }
        assert_eq!(rest.len(), 2);
        assert!(!rest.iter().any(|id| id == first_id));
        assert!(rest.contains(&unseen.to_string()));
        sqlx::query("UPDATE users SET email = NULL WHERE id = $1::uuid")
            .bind(first_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE users SET email = NULL WHERE id = $1")
            .bind(unseen)
            .execute(&pool)
            .await
            .unwrap();
    }
}

use crate::common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;

async fn post(app: &Router, path: &str, cookie: Option<&str>, body: Option<Value>) -> StatusCode {
    send(app, json_req("POST", path, cookie, body))
        .await
        .status()
}

async fn add_teacher(app: &Router, admin: &str, sub: &str, email: &str) -> String {
    let res = post(
        app,
        "/api/admin/teachers",
        Some(admin),
        Some(json!({"email": email})),
    )
    .await;
    assert_eq!(res, StatusCode::NO_CONTENT);
    login_as(app, sub, email).await
}

async fn students(app: &Router, cookie: &str, classroom: &str) -> Value {
    let path = format!("/api/classrooms/{classroom}/students");
    json_body(send(app, get(&path, Some(cookie))).await).await["items"].clone()
}

async fn audit_actions(pool: &PgPool) -> Vec<(String, String, Option<String>)> {
    sqlx::query_as("SELECT action, target_email, reason FROM audit_logs
         WHERE action IN ('account_disabled', 'account_enabled', 'student_deleted') ORDER BY created_at, id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn student_list_shows_account_state_to_teachers_and_admins_only(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    import_roster_linking_emails(
        &app,
        &a.teacher,
        &a.classroom,
        "學生,12000006A,later@example.com",
    )
    .await;

    for cookie in [&a.teacher, &a.admin] {
        let list = students(&app, cookie, &a.classroom).await;
        let rows = list.as_array().unwrap();
        let by = |e: &str| rows.iter().find(|r| r["email"] == e).unwrap().clone();
        assert_eq!(by("student@example.com")["has_account"], true);
        assert_eq!(by("student@example.com")["disabled"], false);
        assert_eq!(by("later@example.com")["has_account"], true);
        assert_eq!(by("later@example.com")["completed_conversations"], 0);
    }
    for (cookie, status) in [
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        let res = send(
            &app,
            get(&format!("/api/classrooms/{}/students", a.classroom), cookie),
        )
        .await;
        assert_eq!(res.status(), status);
    }
}

async fn user_id(pool: &PgPool, email: &str) -> uuid::Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email=$1")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn status_put_is_idempotent_revokes_sessions_and_audits(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let extra = login_as(&app, "sub-student", "student@example.com").await;
    let id = user_id(&pool, "student@example.com").await;
    let path = format!("/api/admin/users/{id}/status");
    for disabled in [true, true, false, false] {
        let res = send(
            &app,
            json_req(
                "PUT",
                &path,
                Some(&a.admin),
                Some(json!({"disabled":disabled,"reason":" synthetic "})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        if disabled {
            for cookie in [&a.student, &extra] {
                assert_eq!(
                    send(&app, get("/api/me", Some(cookie))).await.status(),
                    StatusCode::UNAUTHORIZED
                );
            }
        }
    }
    let actions = audit_actions(&pool).await;
    assert_eq!(actions.len(), 2);
    assert_eq!(
        actions[0],
        (
            "account_disabled".into(),
            "student@example.com".into(),
            Some("synthetic".into())
        )
    );
    assert_eq!(actions[1].0, "account_enabled");
    let cookie = login_as(&app, "sub-student", "student@example.com").await;
    assert_eq!(
        send(
            &app,
            get(&format!("/api/conversations/{conv}"), Some(&cookie))
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        students(&app, &a.admin, &a.classroom).await[0]["id"],
        id.to_string()
    );
    for suffix in ["disable", "enable"] {
        assert_eq!(
            post(
                &app,
                &format!("/api/admin/users/student@example.com/{suffix}"),
                Some(&a.admin),
                None
            )
            .await,
            StatusCode::NOT_FOUND
        );
    }
}

#[sqlx::test]
async fn status_put_works_for_students_without_an_email(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = user_id(&pool, "student@example.com").await;
    sqlx::query("UPDATE users SET email = NULL WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    for disabled in [true, false] {
        let res = send(
            &app,
            json_req(
                "PUT",
                &format!("/api/admin/users/{id}/status"),
                Some(&a.admin),
                Some(json!({"disabled": disabled})),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            students(&app, &a.admin, &a.classroom).await[0]["disabled"],
            disabled
        );
    }
    // 沒有電子郵件時，稽核以帳號 UUID 指出對象
    assert_eq!(
        audit_actions(&pool).await,
        [
            ("account_disabled".into(), id.to_string(), None),
            ("account_enabled".into(), id.to_string(), None)
        ]
    );
}

#[sqlx::test]
async fn status_change_and_password_reset_of_the_same_student_do_not_deadlock(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = user_id(&pool, "student@example.com").await;

    // 鎖住學生的 session，讓重設密碼停在已鎖住帳號、還沒寫稽核的地方
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM sessions WHERE user_id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let reset = send(
        &app,
        json_req(
            "POST",
            "/api/admin/users/reset-password",
            Some(&a.admin),
            Some(json!({"email": "student@example.com"})),
        ),
    );
    let disable = async {
        wait_until_blocked_on_lock(&pool).await;
        send(
            &app,
            json_req(
                "PUT",
                &format!("/api/admin/users/{id}/status"),
                Some(&a.admin),
                Some(json!({"disabled": true})),
            ),
        )
        .await
    };
    let release = async {
        wait_until_connections_blocked_on_lock(&pool, 2).await;
        tx.commit().await.unwrap();
    };
    let (reset, disable, ()) = tokio::join!(reset, disable, release);
    assert_eq!(
        (reset.status(), disable.status()),
        (StatusCode::OK, StatusCode::NO_CONTENT)
    );
}

#[sqlx::test]
async fn two_admins_cannot_disable_each_other_at_the_same_time(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    sqlx::query("UPDATE users SET is_admin = true WHERE email = 'teacher@example.com'")
        .execute(&pool)
        .await
        .unwrap();
    let first = user_id(&pool, "admin@example.com").await;
    let second = user_id(&pool, "teacher@example.com").await;

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE is_admin FOR UPDATE")
        .execute(&mut *tx)
        .await
        .unwrap();
    let disable = async |cookie: &str, id: uuid::Uuid| {
        let path = format!("/api/admin/users/{id}/status");
        send(
            &app,
            json_req("PUT", &path, Some(cookie), Some(json!({"disabled": true}))),
        )
        .await
        .status()
    };
    let release = async {
        wait_until_connections_blocked_on_lock(&pool, 2).await;
        tx.commit().await.unwrap();
    };
    let (one, other, ()) = tokio::join!(
        disable(&a.admin, second),
        disable(&a.teacher, first),
        release
    );
    let mut statuses = [one, other];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::NO_CONTENT, StatusCode::CONFLICT]);
}

#[sqlx::test]
async fn status_put_requires_admin_and_existing_uuid(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = user_id(&pool, "student@example.com").await;
    for disabled in [true, false] {
        for (cookie, status) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
            (Some(a.student.as_str()), StatusCode::FORBIDDEN),
            (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        ] {
            let res = send(
                &app,
                json_req(
                    "PUT",
                    &format!("/api/admin/users/{id}/status"),
                    cookie,
                    Some(json!({"disabled":disabled})),
                ),
            )
            .await;
            assert_eq!(res.status(), status);
        }
        assert_eq!(
            send(
                &app,
                json_req(
                    "PUT",
                    &format!("/api/admin/users/{}/status", uuid::Uuid::new_v4()),
                    Some(&a.admin),
                    Some(json!({"disabled":disabled}))
                )
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
    }
    assert!(audit_actions(&pool).await.is_empty());
    assert_eq!(
        send(
            &app,
            json_req(
                "PUT",
                &format!("/api/admin/users/{id}/status"),
                Some(&a.admin),
                Some(json!({}))
            )
        )
        .await
        .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[sqlx::test]
async fn status_put_preserves_admin_safety_under_concurrency(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = user_id(&pool, "admin@example.com").await;
    let res = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/admin/users/{id}/status"),
            Some(&a.admin),
            Some(json!({"disabled":true})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(res).await["error"]["code"], "cannot_disable_self");
    let mut cfg = test_config();
    cfg.admin_emails.push("admin2@example.com".into());
    let app2 = test_app_with_config(pool.clone(), FakeAi::with(vec![]), cfg);
    let admin2 = login_as(&app2, "sub-admin2", "admin2@example.com").await;
    let id2 = user_id(&pool, "admin2@example.com").await;
    let req1 = json_req(
        "PUT",
        &format!("/api/admin/users/{id2}/status"),
        Some(&a.admin),
        Some(json!({"disabled":true})),
    );
    let req2 = json_req(
        "PUT",
        &format!("/api/admin/users/{id}/status"),
        Some(&admin2),
        Some(json!({"disabled":true})),
    );
    let (r1, r2) = tokio::join!(send(&app, req1), send(&app, req2));
    let statuses = [r1.status(), r2.status()];
    assert!(statuses.contains(&StatusCode::NO_CONTENT));
    assert!(statuses.iter().all(|s| {
        [
            StatusCode::NO_CONTENT,
            StatusCode::CONFLICT,
            StatusCode::FORBIDDEN,
            StatusCode::UNAUTHORIZED,
        ]
        .contains(s)
    }));
    let active: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE is_admin AND disabled_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(active, 1);
}

#[sqlx::test]
async fn disabled_account_cannot_use_google_login(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = user_id(&pool, "student@example.com").await;
    assert_eq!(
        send(
            &app,
            json_req(
                "PUT",
                &format!("/api/admin/users/{id}/status"),
                Some(&a.admin),
                Some(json!({"disabled":true}))
            )
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    let (state, bound) = start_google_login(&app).await;
    let res = google_callback(
        &app,
        Some(&bound),
        "ok:sub-student:student@example.com",
        &state,
    )
    .await;
    assert!(location(&res).ends_with("/login?error=account_disabled"));
    assert!(session_cookie(&res).is_none());
}

#[sqlx::test]
async fn status_audit_failure_rolls_back_account_and_sessions(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = user_id(&pool, "student@example.com").await;
    sqlx::raw_sql("CREATE FUNCTION reject_status_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'synthetic failure'; END $$; CREATE TRIGGER reject_status_audit BEFORE INSERT ON audit_logs FOR EACH ROW EXECUTE FUNCTION reject_status_audit();").execute(&pool).await.unwrap();
    let res = send(
        &app,
        json_req(
            "PUT",
            &format!("/api/admin/users/{id}/status"),
            Some(&a.admin),
            Some(json!({"disabled":true})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(json_body(res).await["error"]["code"], "internal");
    assert_eq!(
        send(&app, get("/api/me", Some(&a.student))).await.status(),
        StatusCode::OK
    );
    let disabled: bool =
        sqlx::query_scalar("SELECT disabled_at IS NOT NULL FROM users WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!disabled);
}

#[sqlx::test]
async fn disabled_account_cannot_use_password_login(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/users/reset-password",
            Some(&a.admin),
            Some(json!({"email": "student@example.com"})),
        ),
    )
    .await;
    let temp = json_body(res).await["temporary_password"]
        .as_str()
        .unwrap()
        .to_string();
    let id = user_id(&pool, "student@example.com").await;
    assert_eq!(
        send(
            &app,
            json_req(
                "PUT",
                &format!("/api/admin/users/{id}/status"),
                Some(&a.admin),
                Some(json!({"disabled":true}))
            )
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );

    let login = |pw: String| {
        send(
            &app,
            json_req(
                "POST",
                "/api/auth/login",
                None,
                Some(json!({"email": "student@example.com", "password": pw})),
            ),
        )
    };
    let res = login(temp).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(res).await["error"]["code"], "account_disabled");
    let res = login("wrong-password".into()).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn deleting_a_student_removes_account_data_and_roster_entry(pool: PgPool) {
    let ai = FakeAi::with(vec![]);
    let app = test_app_with_ai(pool.clone(), ai);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "我會拉桿").await;
    sqlx::query("INSERT INTO summaries (conversation_id) VALUES ($1)")
        .bind(uuid::Uuid::parse_str(&conv).unwrap())
        .execute(&pool)
        .await
        .unwrap();

    let res = send(
        &app,
        json_req(
            "DELETE",
            "/api/students/student@example.com",
            Some(&a.teacher),
            Some(json!({"confirm_student_number": "99999999A"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(res).await["error"]["code"],
        "confirmation_mismatch"
    );
    assert_eq!(
        students(&app, &a.teacher, &a.classroom)
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let res = send(
        &app,
        json_req(
            "DELETE",
            "/api/students/student@example.com",
            Some(&a.teacher),
            Some(json!({"confirm_student_number": " 10000000a "})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    assert!(
        students(&app, &a.teacher, &a.classroom)
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
    for sql in [
        "SELECT count(*) FROM users WHERE email = 'student@example.com'",
        "SELECT count(*) FROM conversations",
        "SELECT count(*) FROM messages",
        "SELECT count(*) FROM summaries",
    ] {
        let (n,): (i64,) = sqlx::query_as(sql).fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0, "{sql}");
    }
    assert_eq!(
        send(&app, get("/api/me", Some(&a.student))).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        audit_actions(&pool).await,
        vec![(
            "student_deleted".to_string(),
            "student@example.com".to_string(),
            None
        )]
    );

    let res = send(
        &app,
        json_req(
            "DELETE",
            "/api/students/student@example.com",
            Some(&a.admin),
            Some(json!({"confirm_student_number": "10000000A"})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn delete_is_limited_to_teachers_and_never_removes_staff(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let body = |_e: &str| Some(json!({"confirm_student_number": "10000000A"}));
    for (cookie, status) in [
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (None, StatusCode::UNAUTHORIZED),
    ] {
        assert_eq!(
            send(
                &app,
                json_req(
                    "DELETE",
                    "/api/students/student@example.com",
                    cookie,
                    body("student@example.com")
                )
            )
            .await
            .status(),
            status
        );
    }
    for email in ["teacher@example.com", "admin@example.com"] {
        let res = send(
            &app,
            json_req(
                "DELETE",
                &format!("/api/students/{email}"),
                Some(&a.admin),
                body(email),
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CONFLICT, "{email}");
        assert_eq!(json_body(res).await["error"]["code"], "not_a_student");
    }
    assert_eq!(
        send(&app, get("/api/me", Some(&a.teacher))).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test]
async fn teachers_cannot_delete_students_outside_their_own_classrooms(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let second = add_teacher(&app, &a.admin, "sub-t2", "teacher2@example.com").await;
    let other_room = create_classroom(&app, &second, "別人的教室").await;
    import_roster_linking_emails(
        &app,
        &second,
        &other_room,
        "theirs@example.com\nstudent@example.com",
    )
    .await;

    let delete = |cookie: &str, email: &str| {
        send(
            &app,
            json_req(
                "DELETE",
                &format!("/api/students/{email}"),
                Some(cookie),
                Some(json!({"confirm_student_number": fixture_student_id(email)})),
            ),
        )
    };
    let count = |email: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM enrollments e JOIN users u ON u.id = e.user_id WHERE u.email = $1")
                .bind(email)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };

    let res = delete(&a.teacher, "theirs@example.com").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(count("theirs@example.com").await, 1);
    let res = delete(&a.teacher, "student@example.com").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(count("student@example.com").await, 2);
    let res = delete(&a.teacher, "nobody@example.com").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert!(audit_actions(&pool).await.is_empty());

    assert_eq!(
        delete(&second, "theirs@example.com").await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        delete(&a.admin, "student@example.com").await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(count("student@example.com").await, 0);
}

#[sqlx::test]
async fn deleting_a_student_without_email_requires_student_number_confirmation(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let response =
        import_roster_linking_emails(&app, &a.teacher, &a.classroom, "無信箱學生,87654321a,").await;
    assert_eq!(response.status(), StatusCode::OK);
    let id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE student_id = '87654321A'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let path = format!("/api/students/{id}");
    let request = |cookie: Option<&str>, confirmation: &str| {
        json_req(
            "DELETE",
            &path,
            cookie,
            Some(json!({"confirm_student_number": confirmation})),
        )
    };
    assert_eq!(
        send(&app, request(None, "87654321A")).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(&app, request(Some(&a.student), "87654321A"))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let other = add_teacher(&app, &a.admin, "other-teacher", "other-teacher@example.com").await;
    assert_eq!(
        send(&app, request(Some(&other), "87654321A"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let wrong = send(&app, request(Some(&a.teacher), "87654321B")).await;
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(wrong).await["error"]["code"],
        "confirmation_mismatch"
    );
    let archive = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/classrooms/{}", a.classroom),
            Some(&a.teacher),
            Some(json!({"is_archived": true})),
        ),
    )
    .await;
    assert_eq!(archive.status(), StatusCode::OK);
    assert_eq!(
        send(&app, request(Some(&a.teacher), " 87654321a "))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    let remains: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!remains);
    let audit = audit_actions(&pool).await;
    assert!(
        audit
            .iter()
            .any(|(action, target, _)| action == "student_deleted" && target == &id.to_string())
    );
    assert!(!format!("{audit:?}").contains("87654321"));
}

#[sqlx::test]
async fn deleting_a_student_with_email_also_requires_student_number_confirmation(pool: PgPool) {
    let app = test_app(pool);
    let a = seed_actors(&app).await;
    let path = "/api/students/student@example.com";
    let email_only = send(
        &app,
        json_req(
            "DELETE",
            path,
            Some(&a.teacher),
            Some(json!({"confirm_email": "student@example.com"})),
        ),
    )
    .await;
    assert_eq!(email_only.status(), StatusCode::BAD_REQUEST);
    let wrong = send(
        &app,
        json_req(
            "DELETE",
            path,
            Some(&a.teacher),
            Some(
                json!({"confirm_student_number": "99999999A", "confirm_email": "student@example.com"}),
            ),
        ),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
    let valid = send(
        &app,
        json_req(
            "DELETE",
            path,
            Some(&a.teacher),
            Some(json!({"confirm_student_number": "10000000a"})),
        ),
    )
    .await;
    assert_eq!(valid.status(), StatusCode::NO_CONTENT);
}

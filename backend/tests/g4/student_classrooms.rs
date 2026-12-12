use crate::common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;

async fn setup_teacher(app: &Router, admin: &str, sub: &str, email: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(admin),
            Some(json!({"email": email})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    login_as(app, sub, email).await
}

async fn me_classrooms(app: &Router, cookie: &str) -> Vec<Value> {
    let res = send(app, get("/api/me", Some(cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    body["classrooms"]
        .as_array()
        .expect("GET /api/me should return classrooms array")
        .clone()
}

#[sqlx::test]
async fn returns_all_enrolled_classrooms_including_ones_without_activities_and_excludes_others(
    pool: PgPool,
) {
    let app = test_app(pool.clone());
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    let teacher_a = setup_teacher(&app, &admin, "sub-ta", "ta@example.com").await;
    let teacher_b = setup_teacher(&app, &admin, "sub-tb", "tb@example.com").await;

    let room_empty = create_classroom(&app, &teacher_a, "哲學導論（尚無活動）").await;
    let room_with_activity = create_classroom(&app, &teacher_a, "倫理學專題").await;
    let room_other = create_classroom(&app, &teacher_b, "其他教師的教室").await;

    // 只有倫理學專題有活動，哲學導論完全沒有活動
    let topic_id: String = sqlx::query_scalar(
        "INSERT INTO topics (title, description, is_active) VALUES ('正義論', '說明', true) RETURNING id::text",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let act_res = send(
        &app,
        json_req(
            "POST",
            "/api/activities",
            Some(&teacher_a),
            Some(json!({
                "title": "期中討論",
                "description": "",
                "classroom_id": room_with_activity,
                "topic_ids": [topic_id]
            })),
        ),
    )
    .await;
    assert_eq!(act_res.status(), StatusCode::CREATED);

    let student_email = "s1@example.com";
    assert!(
        import_roster_linking_emails(&app, &teacher_a, &room_empty, student_email)
            .await
            .status()
            .is_success()
    );
    assert!(
        import_roster_linking_emails(&app, &teacher_a, &room_with_activity, student_email)
            .await
            .status()
            .is_success()
    );
    assert!(
        import_roster_linking_emails(&app, &teacher_b, &room_other, "s2@example.com")
            .await
            .status()
            .is_success()
    );

    // 匯入名單建立帳號後才呼叫 login_as
    let student_cookie = login_as(&app, "sub-s1", student_email).await;
    let other_student_cookie = login_as(&app, "sub-s2", "s2@example.com").await;

    let classrooms = me_classrooms(&app, &student_cookie).await;
    assert_eq!(classrooms.len(), 2);
    assert_eq!(
        classrooms,
        vec![
            json!({
                "id": room_with_activity,
                "name": "倫理學專題",
                "is_archived": false,
            }),
            json!({
                "id": room_empty,
                "name": "哲學導論（尚無活動）",
                "is_archived": false,
            }),
        ]
    );

    // 另一位學生只看得到自己的教室，看不到 s1 的教室
    let other_classrooms = me_classrooms(&app, &other_student_cookie).await;
    assert_eq!(other_classrooms.len(), 1);
    assert_eq!(other_classrooms[0]["id"], room_other);
}

#[sqlx::test]
async fn includes_archived_classrooms_with_is_archived_true(pool: PgPool) {
    let app = test_app(pool.clone());
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    let teacher = setup_teacher(&app, &admin, "sub-t", "teacher@example.com").await;
    let room = create_classroom(&app, &teacher, "114 上學期哲學").await;

    assert!(
        import_roster_linking_emails(&app, &teacher, &room, "student@example.com")
            .await
            .status()
            .is_success()
    );
    let student_cookie = login_as(&app, "sub-s", "student@example.com").await;

    let archive_res = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/classrooms/{room}"),
            Some(&teacher),
            Some(json!({"is_archived": true})),
        ),
    )
    .await;
    assert_eq!(archive_res.status(), StatusCode::OK);

    let classrooms = me_classrooms(&app, &student_cookie).await;
    assert_eq!(
        classrooms,
        vec![json!({
            "id": room,
            "name": "114 上學期哲學",
            "is_archived": true,
        })]
    );
}

#[sqlx::test]
async fn omits_deleted_classrooms_and_removed_enrollments(pool: PgPool) {
    let app = test_app(pool.clone());
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    let teacher = setup_teacher(&app, &admin, "sub-t", "teacher@example.com").await;

    let room_keep = create_classroom(&app, &teacher, "保留教室").await;
    let room_remove = create_classroom(&app, &teacher, "移出名單教室").await;
    let room_delete = create_classroom(&app, &teacher, "刪除教室").await;

    let student_email = "student@example.com";
    for room in [&room_keep, &room_remove, &room_delete] {
        assert!(
            import_roster_linking_emails(&app, &teacher, room, student_email)
                .await
                .status()
                .is_success()
        );
    }
    let student_cookie = login_as(&app, "sub-s", student_email).await;
    assert_eq!(me_classrooms(&app, &student_cookie).await.len(), 3);

    // 1. 從 room_remove 名單移出
    let del_member = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/classrooms/{room_remove}/roster/{student_email}"),
            Some(&teacher),
            None,
        ),
    )
    .await;
    assert_eq!(del_member.status(), StatusCode::NO_CONTENT);

    // 2. 刪除 room_delete 教室
    let del_room = send(
        &app,
        json_req(
            "DELETE",
            &format!("/api/classrooms/{room_delete}"),
            Some(&teacher),
            Some(json!({"confirm_name": "刪除教室"})),
        ),
    )
    .await;
    assert_eq!(del_room.status(), StatusCode::NO_CONTENT);

    let remaining = me_classrooms(&app, &student_cookie).await;
    assert_eq!(
        remaining,
        vec![json!({
            "id": room_keep,
            "name": "保留教室",
            "is_archived": false,
        })]
    );
}

#[sqlx::test]
async fn authorization_unauthenticated_outsider_teacher_and_admin(pool: PgPool) {
    let app = test_app(pool.clone());

    // 1. 未登入回 401
    let unauth = send(&app, get("/api/me", None)).await;
    assert_json_error(unauth, StatusCode::UNAUTHORIZED, "unauthorized").await;

    // 2. 管理者（未在任何名單內）回傳空陣列
    let admin = login_as(&app, "sub-admin", "admin@example.com").await;
    assert!(me_classrooms(&app, &admin).await.is_empty());

    // 3. 教師建立教室但未在任何修課名單內 -> 回傳空陣列（不會回傳自己管理的教室）
    let teacher = setup_teacher(&app, &admin, "sub-t", "teacher@example.com").await;
    let managed_room = create_classroom(&app, &teacher, "教師管理的教室").await;
    assert!(me_classrooms(&app, &teacher).await.is_empty());

    // 4. 不在任何名單內的帳號（先建 user 紀錄再登入）-> 回傳空陣列
    seed_user(&pool, "outsider@example.com").await;
    let outsider = login_as(&app, "sub-out", "outsider@example.com").await;
    assert!(me_classrooms(&app, &outsider).await.is_empty());

    // 5. 教師兼學生：直接以已存在的 teacher@example.com 匯入修課名單，只回傳自己修課的教室
    let teacher_b = setup_teacher(&app, &admin, "sub-tb", "tb@example.com").await;
    let enrolled_room = create_classroom(&app, &teacher_b, "教師進修班").await;
    let teacher_sid = fixture_student_id("teacher@example.com");
    sqlx::query("UPDATE users SET student_id = $1, imported_name = '進修教師' WHERE email = 'teacher@example.com'")
        .bind(&teacher_sid)
        .execute(&pool)
        .await
        .unwrap();
    let enroll_res = send(
        &app,
        json_req(
            "POST",
            &format!("/api/classrooms/{enrolled_room}/roster/import"),
            Some(&teacher_b),
            Some(json!({"text": format!("進修教師,{teacher_sid}")})),
        ),
    )
    .await;
    assert_eq!(enroll_res.status(), StatusCode::OK);

    let dual_role_classrooms = me_classrooms(&app, &teacher).await;
    assert_eq!(dual_role_classrooms.len(), 1);
    assert_eq!(dual_role_classrooms[0]["id"], enrolled_room);
    assert_ne!(dual_role_classrooms[0]["id"], managed_room);
}

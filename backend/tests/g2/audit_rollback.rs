//! 稽核紀錄與業務變更一起提交：寫不進稽核時，變更也不能留下（#971）。

use crate::common;

use std::sync::Arc;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{auth::password, teacher_keys::crypto::KeyCipher};
use sqlx::PgPool;

/// 會被稽核的資料。`sessions` 的 `last_seen_at` 每個請求都可能更新，所以只看有哪些。
async fn snapshot(pool: &PgPool) -> Vec<Option<String>> {
    let mut out = Vec::new();
    for sql in [
        "SELECT string_agg(a::text, E'\\n' ORDER BY a.id) FROM announcements a",
        "SELECT string_agg(m::text, E'\\n') FROM maintenance_mode m",
        "SELECT string_agg(k::text, E'\\n' ORDER BY k.id) FROM system_api_keys k",
        "SELECT string_agg(concat_ws('|', id, email, google_sub, password_hash), E'\\n' ORDER BY id) FROM users",
        "SELECT string_agg(concat_ws('|', id, must_change_password), E'\\n' ORDER BY id) FROM sessions",
        "SELECT string_agg(action, E'\\n' ORDER BY id) FROM audit_logs",
    ] {
        out.push(sqlx::query_scalar(sql).fetch_one(pool).await.unwrap());
    }
    out
}

async fn created(app: &Router, cookie: &str, path: &str, body: Value) -> String {
    let res = send(app, json_req("POST", path, Some(cookie), Some(body))).await;
    assert_eq!(res.status(), StatusCode::CREATED, "{path}");
    json_body(res).await["id"].as_str().unwrap().to_owned()
}

#[sqlx::test]
async fn nothing_changes_when_the_audit_entry_cannot_be_written(pool: PgPool) {
    let mut config = test_config();
    config.teacher_key_cipher = Some(Arc::new(
        KeyCipher::parse("k1:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=").unwrap(),
    ));
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let a = seed_actors(&app).await;
    let old_password = format!("Old-{}", uuid::Uuid::new_v4());
    let hash = password::hash(&old_password).unwrap();
    sqlx::query(
        "UPDATE users SET password_hash = $1, email = 'linked@example.com', google_sub = 'sub-linked'
         WHERE student_id IS NOT NULL",
    )
    .bind(hash)
    .execute(&pool)
    .await
    .unwrap();
    let notice = json!({"kind": "general", "text_zh_tw": "公告"});
    let notice_id = created(&app, &a.admin, "/api/admin/announcements", notice.clone()).await;
    let key =
        |n: u8| json!({"provider": "openai", "key": format!("sk-synthetic-{n}-1111-2222-3333")});
    let key_id = created(&app, &a.admin, "/api/admin/system-ai/keys", key(1)).await;

    sqlx::raw_sql(
        "CREATE FUNCTION refuse_audit() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE EXCEPTION 'synthetic audit failure'; END $$;
         CREATE TRIGGER refuse_audit BEFORE INSERT ON audit_logs
             FOR EACH ROW EXECUTE FUNCTION refuse_audit();",
    )
    .execute(&pool)
    .await
    .unwrap();

    let before = snapshot(&pool).await;
    let notice_path = format!("/api/admin/announcements/{notice_id}");
    let key_path = format!("/api/admin/system-ai/keys/{key_id}");
    let new_password = json!({"current_password": old_password, "new_password": format!("New-{}", uuid::Uuid::new_v4())});
    let sign_in = json!({"account": "linked@example.com", "password": old_password});
    for (method, path, cookie, body) in [
        (
            "POST",
            "/api/admin/announcements",
            Some(&a.admin),
            Some(notice),
        ),
        (
            "PATCH",
            &notice_path,
            Some(&a.admin),
            Some(json!({"enabled": false})),
        ),
        ("DELETE", &notice_path, Some(&a.admin), None),
        (
            "PUT",
            "/api/admin/maintenance",
            Some(&a.admin),
            Some(json!({"enabled": true})),
        ),
        (
            "POST",
            "/api/admin/system-ai/keys",
            Some(&a.admin),
            Some(key(2)),
        ),
        (
            "PUT",
            &key_path,
            Some(&a.admin),
            Some(json!({"key": "sk-synthetic-3-1111-2222-3333"})),
        ),
        ("DELETE", &key_path, Some(&a.admin), None),
        (
            "POST",
            "/api/auth/change-password",
            Some(&a.student),
            Some(new_password),
        ),
        (
            "DELETE",
            "/api/me/google-link",
            Some(&a.student),
            Some(json!({"current_password": old_password})),
        ),
        ("POST", "/api/auth/login", None, Some(sign_in)),
    ] {
        let res = send(
            &app,
            json_req(method, path, cookie.map(String::as_str), body),
        )
        .await;
        assert_eq!(
            res.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "{method} {path}"
        );
        assert_eq!(snapshot(&pool).await, before, "{method} {path} 留下了變更");
    }
    // 維護模式的記憶體狀態也不能先改
    assert_eq!(
        send(&app, get("/api/me", Some(&a.student))).await.status(),
        StatusCode::OK
    );
}

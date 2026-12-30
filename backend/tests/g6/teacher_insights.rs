//! #816 教師單場總結的讀取範圍與敏感資料遮蔽。

use crate::{common::*, logs};
use axum::{Router, http::StatusCode};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

async fn ended_activity(app: &Router, pool: &PgPool, a: &Actors) -> Uuid {
    let id = start_conversation(app, a).await;
    seed_student_message(pool, &id, "合成逐字稿原文").await;
    let id = id.parse::<Uuid>().unwrap();
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn save_summary(pool: &PgPool, id: Uuid) {
    sqlx::query(
        "INSERT INTO summaries (conversation_id, status, stance, reasons, claim, completed_at,
                                starting_point, key_question, take_away_question)
         VALUES ($1, 'ready', '合成立場', '合成理由', '合成主張', now(),
                 '合成起點', '合成追問？', '合成帶走問題？')",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn teacher_reads_only_the_saved_summary_for_one_ended_activity(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = ended_activity(&app, &pool, &a).await;
    save_summary(&pool, id).await;
    let path = format!("/api/summaries/{id}/insights");
    // 只擷取讀取請求，排除其他測試寫入 fixture 時的 SQL。
    let (captured, _guard) = logs::capture(|writer| {
        socrates_chat_backend::observability::logging::json_subscriber()
            .with_writer(writer)
            .with_max_level(tracing::Level::TRACE)
    });
    let res = send(&app, get(&path, Some(&a.teacher))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["cache-control"], "no-store");
    assert_eq!(
        json_body(res).await,
        json!({
            "conversation_id": id, "status": "ready",
            "stance": "合成立場", "reasons": "合成理由", "claim": "合成主張"
        })
    );
    let log = captured.text();
    for secret in [
        "合成逐字稿原文",
        "合成立場",
        "合成理由",
        "合成主張",
        "合成追問",
    ] {
        assert!(!log.contains(secret));
    }
}

#[sqlx::test]
async fn teacher_insights_reject_other_roles_and_hide_out_of_scope_ids(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = ended_activity(&app, &pool, &a).await;
    save_summary(&pool, id).await;
    let path = format!("/api/summaries/{id}/insights");
    let res = send(
        &app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(&a.admin),
            Some(json!({"email": "other-teacher@example.com"})),
        ),
    )
    .await;
    assert!(res.status().is_success());
    let other = login_as(&app, "sub-other", "other-teacher@example.com").await;
    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(other.as_str()), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(send(&app, get(&path, cookie)).await.status(), expected);
    }
    let tree_path = format!("/api/summaries/{id}/argument-tree");
    assert_eq!(
        send(&app, get(&tree_path, Some(&other))).await.status(),
        StatusCode::NOT_FOUND
    );
    let active = start_conversation(&app, &a).await;
    let practice = send(
        &app,
        json_req(
            "POST",
            "/api/conversations",
            Some(&a.student),
            Some(json!({"topic_id": create_topic(&app, &a, "個人練習").await})),
        ),
    )
    .await;
    assert_eq!(practice.status(), StatusCode::CREATED);
    let practice_id = json_body(practice).await["id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(practice_id)
        .execute(&pool)
        .await
        .unwrap();
    save_summary(&pool, practice_id).await;
    for hidden in [active, practice_id.to_string(), Uuid::new_v4().to_string()] {
        let tree_path = format!("/api/summaries/{hidden}/argument-tree");
        assert_eq!(
            send(&app, get(&tree_path, Some(&a.teacher))).await.status(),
            StatusCode::NOT_FOUND
        );
        let path = format!("/api/summaries/{hidden}/insights");
        let res = send(&app, get(&path, Some(&a.teacher))).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
}

#[sqlx::test]
async fn teacher_insights_mask_admin_and_dual_role_accounts(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = ended_activity(&app, &pool, &a).await;
    save_summary(&pool, id).await;
    let path = format!("/api/summaries/{id}/insights");
    for dual in [false, true] {
        if dual {
            let res = send(
                &app,
                json_req(
                    "POST",
                    "/api/admin/teachers",
                    Some(&a.admin),
                    Some(json!({"email": "admin@example.com"})),
                ),
            )
            .await;
            assert!(res.status().is_success());
        }
        let tree_path = format!("/api/summaries/{id}/argument-tree");
        assert_eq!(
            send(&app, get(&tree_path, Some(&a.admin))).await.status(),
            StatusCode::FORBIDDEN
        );
        let res = send(&app, get(&path, Some(&a.admin))).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            json_body(res).await,
            json!({
                "conversation_id": id, "status": "ready",
                "stance": "message", "reasons": "message", "claim": "message"
            })
        );
    }
}

#[sqlx::test]
async fn teacher_insights_keep_missing_and_incomplete_summaries_empty(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = ended_activity(&app, &pool, &a).await;
    let path = format!("/api/summaries/{id}/insights");
    for status in ["missing", "pending", "failed"] {
        if status != "missing" {
            sqlx::query(
                "INSERT INTO summaries (conversation_id, status) VALUES ($1, $2)
                 ON CONFLICT (conversation_id) DO UPDATE SET status = EXCLUDED.status",
            )
            .bind(id)
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        }
        let res = send(&app, get(&path, Some(&a.teacher))).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            json_body(res).await,
            json!({"conversation_id": id, "status": status, "stance": null, "reasons": null, "claim": null})
        );
    }
    let transcript = format!("/api/summaries/{id}/messages");
    let res = send(&app, get(&transcript, Some(&a.teacher))).await;
    assert_eq!(
        json_body(res).await["messages"][0]["content"],
        "合成逐字稿原文"
    );
}

#[sqlx::test]
async fn teacher_argument_tree_only_reads_saved_results(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let id = ended_activity(&app, &pool, &a).await;
    let path = format!("/api/summaries/{id}/argument-tree");
    for status in ["missing", "pending", "failed", "ready"] {
        let tree = (status == "ready").then(|| json!({"title":"合成邏輯樹"}));
        if status != "missing" {
            sqlx::query("INSERT INTO conversation_argument_trees (conversation_id, status, attempt, prompt_version, tree)
                         VALUES ($1, $2, 1, 'test/en', $3)
                         ON CONFLICT (conversation_id) DO UPDATE SET status = EXCLUDED.status, tree = EXCLUDED.tree")
                .bind(id).bind(status).bind(&tree).execute(&pool).await.unwrap();
        }
        let res = send(&app, get(&path, Some(&a.teacher))).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()["cache-control"], "no-store");
        let body = json_body(res).await;
        assert_eq!(body["status"], status);
        assert_eq!(body["tree"], json!(tree));
        if status == "ready" {
            assert_eq!(body["prompt_version"], "test/en");
        }
    }
    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.student.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(send(&app, get(&path, cookie)).await.status(), expected);
    }
}

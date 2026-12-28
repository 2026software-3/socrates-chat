mod common;
use axum::http::StatusCode;
use common::*;
use serde_json::Value;
use socrates_chat_backend::exploration_store;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test]
async fn student_preview_requires_owner_and_feature_switch(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let url = format!("/api/conversations/{conv}/exploration");
    let res = send(&app, json_req("GET", &url, Some(&a.student), None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value = json_body(res).await;
    assert_eq!(body["status"], "unavailable");
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            send(&app, json_req("GET", &url, cookie, None))
                .await
                .status(),
            status
        );
    }
    let other = add_student(&app, &a, "another", "synthetic-other@example.test").await;
    assert_eq!(
        send(&app, json_req("GET", &url, Some(&other), None))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let outside = login_as(&app, "outside", "synthetic-outside@example.test").await;
    assert_eq!(
        send(&app, json_req("GET", &url, Some(&outside), None))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let mut tx = pool.begin().await.unwrap();
    exploration_store::initialize(&mut tx, conv.parse::<Uuid>().unwrap(), &Default::default())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    // Even existing shadow data must remain hidden while the independent preview switch is off.
    let res = send(&app, json_req("GET", &url, Some(&a.student), None)).await;
    assert_eq!(json_body(res).await["axes"], serde_json::json!([]));
}

#[sqlx::test]
async fn preview_replaces_the_radar_only_for_shadow_conversations_and_reports_partial(
    pool: PgPool,
) {
    let mut config = test_config();
    config.exploration_shadow = true;
    config.exploration_view_enabled = true;
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let res = send(
        &app,
        json_req(
            "GET",
            &format!("/api/conversations/{conv}/exploration"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    let view = json_body(res).await;
    assert_eq!(view["status"], "partial");
    assert_eq!(view["axes"], serde_json::json!([]));
    let res = send(
        &app,
        json_req(
            "GET",
            &format!("/api/conversations/{conv}/radar"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    let radar = json_body(res).await;
    assert_eq!(
        radar["exploration"]["schema_version"],
        "addc-exploration-v0.2"
    );
    sqlx::query("DELETE FROM exploration_states WHERE conversation_id=$1")
        .bind(conv.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let res = send(
        &app,
        json_req(
            "GET",
            &format!("/api/conversations/{conv}/radar"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    assert!(json_body(res).await.get("exploration").is_none());
}

/// 學生改採新立場後，探索圖保留舊線並標成已修正（superseded）；撤回的線照舊不顯示。
#[sqlx::test]
async fn superseded_lines_stay_on_the_map_with_their_status(pool: PgPool) {
    use socrates_chat_backend::argument_registry::{Branch, Registry};
    use sqlx::types::Json;
    let mut config = test_config();
    config.exploration_shadow = true;
    config.exploration_view_enabled = true;
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let id = conv.parse::<Uuid>().unwrap();
    let Json(mut r): Json<Registry> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    for (branch, status, by) in [
        ("old", "superseded", Some("new")),
        ("new", "active", None),
        ("gone", "retracted", None),
    ] {
        r.branches.push(Branch {
            id: branch.into(),
            proposition: format!("Synthetic claim {branch}"),
            label: branch.into(),
            status: status.into(),
            created_order: r.branches.len(),
            evidence_refs: vec![],
            score: 10.,
            debt: 0.,
            revised_at: 0.,
            superseded_by: by.map(Into::into),
        });
    }
    sqlx::query("UPDATE exploration_states SET state=$2 WHERE conversation_id=$1")
        .bind(id)
        .bind(Json(&r))
        .execute(&pool)
        .await
        .unwrap();
    let res = send(
        &app,
        json_req(
            "GET",
            &format!("/api/conversations/{conv}/exploration"),
            Some(&a.student),
            None,
        ),
    )
    .await;
    let view = json_body(res).await;
    let axes: Vec<_> = view["axes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["branch_id"].clone(), a["status"].clone()))
        .collect();
    assert_eq!(
        axes,
        vec![
            (serde_json::json!("old"), serde_json::json!("superseded")),
            (serde_json::json!("new"), serde_json::json!("active")),
        ]
    );
}

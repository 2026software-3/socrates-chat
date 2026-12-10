mod common;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{argument_registry::Registry, exploration_store};
use sqlx::{PgPool, types::Json};
use uuid::Uuid;

fn batch() -> Value {
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],
        "progress_class":"NO_PROGRESS","engagement":"answer","next_question":{"text":"Why?","branch":null,"debt":null,"opens_topic":false,"pending_label":null},"current_topic_status":"open",
        "wrapup_intent":"none","major_change":false,"context_incomplete":false})
}

#[sqlx::test]
async fn shadow_is_fixed_at_creation_uses_one_call_and_leaves_legacy_stage_unchanged(pool: PgPool) {
    let reply = format!(
        "Why?<<<META>>>{}",
        json!({"question_type":"reason","advance":true,"exploration":batch()})
    );
    let ai = FakeAi::with(vec![Script::Reply(vec![Box::leak(reply.into_boxed_str())])]);
    let mut config = test_config();
    config.exploration_shadow = true;
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let (status, events) = student_says_events(&app, &a, &conv, "Synthetic answer").await;
    assert!(status.is_success());
    let events = events.unwrap();
    assert!(
        !events.iter().any(|(name, _)| name == "error"),
        "{events:?}"
    );
    assert_eq!(ai.requests.lock().unwrap().len(), 1);
    assert!(
        ai.requests.lock().unwrap()[0]
            .system
            .contains("addc-shadow-v0.2.2")
    );
    let id: Uuid = conv.parse().unwrap();
    let (stage, status): (i16, String) =
        sqlx::query_as("SELECT stage,status FROM conversations WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stage, 2);
    assert_eq!(status, "active");
    let accepted: bool =
        sqlx::query_scalar("SELECT accepted FROM exploration_evaluations WHERE conversation_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(accepted);
    let Json(state): Json<Registry> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(state.revision, 1);
    assert!((state.scores.h - 0.35).abs() < 1e-6);
}

#[sqlx::test]
async fn evaluation_retry_rollback_and_stale_revision_never_double_count(pool: PgPool) {
    let app = test_app(pool.clone());
    let a = seed_actors(&app).await;
    let conv: Uuid = start_conversation(&app, &a).await.parse().unwrap();
    let mut tx = pool.begin().await.unwrap();
    exploration_store::initialize(&mut tx, conv, &Default::default())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    seed_student_message(&pool, &conv.to_string(), "Synthetic").await;
    let ctx = exploration_store::context(&pool, conv)
        .await
        .unwrap()
        .unwrap();
    let ai: Uuid = sqlx::query_scalar(
        "INSERT INTO messages (conversation_id,role,content) VALUES ($1,'ai','Why?') RETURNING id",
    )
    .bind(conv)
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    exploration_store::save(&mut tx, conv, ai, &ctx, Some(&batch()), "Why?")
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    for _ in 0..2 {
        let mut tx = pool.begin().await.unwrap();
        exploration_store::save(&mut tx, conv, ai, &ctx, Some(&batch()), "Why?")
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM exploration_states")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(revision, 1);
    sqlx::query("UPDATE messages SET heard_chars=0 WHERE id=$1")
        .bind(ai)
        .execute(&pool)
        .await
        .unwrap();
    let context = exploration_store::context(&pool, conv)
        .await
        .unwrap()
        .unwrap();
    let next_ai:Uuid=sqlx::query_scalar("INSERT INTO messages (conversation_id,role,content) VALUES ($1,'ai','Different question?') RETURNING id").bind(conv).fetch_one(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    exploration_store::save(
        &mut tx,
        conv,
        next_ai,
        &context,
        Some(&batch()),
        "Different question?",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let Json(after): Json<Registry> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(conv)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!((after.scores.h - 0.35).abs() < 1e-6);
    assert_eq!(after.pending_question.unwrap().text, "Different question?");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test]
async fn malformed_optional_analysis_does_not_break_chat_or_update_scores(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Reply(vec![
        "Why?<<<META>>>{\"question_type\":\"reason\",\"advance\":true,\"exploration\":{\"events\":\"bad\"}}",
    ])]);
    let mut config = test_config();
    config.exploration_shadow = true;
    let app = test_app_with_config(pool.clone(), ai, config);
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let (_, events) = student_says_events(&app, &a, &conv, "Synthetic").await;
    assert!(!events.unwrap().iter().any(|(n, _)| n == "error"));
    let (accepted, reason): (bool, String) =
        sqlx::query_as("SELECT accepted,reason FROM exploration_evaluations")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!accepted);
    assert_eq!(reason, "invalid_schema");
    let Json(state): Json<Registry> = sqlx::query_scalar("SELECT state FROM exploration_states")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state.scores.h, 0.);
    assert!(state.partial);
    assert_eq!(state.pending_question.as_ref().unwrap().text, "Why?");
    assert!(state.pending_question.as_ref().unwrap().branch.is_none());
}

#[sqlx::test]
async fn default_legacy_has_no_shadow_state_or_prompt(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Reply(vec![
        "Why?<<<META>>>{\"question_type\":\"reason\"}",
    ])]);
    let app = test_app_with_ai(pool.clone(), ai.clone());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let (_, events) = student_says_events(&app, &a, &conv, "Synthetic").await;
    events.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_states")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    assert!(
        !ai.requests.lock().unwrap()[0]
            .system
            .contains("addc-shadow")
    );
}

#[sqlx::test]
async fn older_experimental_versions_are_retained_without_silently_using_the_new_prompt(
    pool: PgPool,
) {
    let ai = FakeAi::with(vec![
        Script::Reply(vec!["Why?<<<META>>>{\"question_type\":\"reason\"}"]),
        Script::Reply(vec!["Why?<<<META>>>{\"question_type\":\"reason\"}"]),
    ]);
    let mut config = test_config();
    config.exploration_shadow = true;
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let actors = seed_actors(&app).await;
    for (query, version) in [
        (
            "UPDATE exploration_states SET prompt_version=$2 WHERE conversation_id=$1",
            "addc-shadow-v0.2.1",
        ),
        (
            "UPDATE exploration_states SET rule_version=$2 WHERE conversation_id=$1",
            "unknown-older-rule",
        ),
    ] {
        let conv = start_conversation(&app, &actors).await;
        let cid = conv.parse::<Uuid>().unwrap();
        sqlx::query(query)
            .bind(cid)
            .bind(version)
            .execute(&pool)
            .await
            .unwrap();
        let before: Value =
            sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
                .bind(cid)
                .fetch_one(&pool)
                .await
                .unwrap();
        let (_, events) = student_says_events(&app, &actors, &conv, "Synthetic answer").await;
        assert!(!events.unwrap().iter().any(|(name, _)| name == "error"));
        let after: Value =
            sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
                .bind(cid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(before, after);
    }
    assert_eq!(ai.request_count(), 2);
    assert!(
        ai.requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| !request.system.contains("addc-shadow"))
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test]
async fn server_freezes_incomplete_context_even_when_model_claims_it_is_complete(pool: PgPool) {
    use socrates_chat_backend::argument_registry::{Branch, LedgerEvent};
    use socrates_chat_backend::exploration_events::EventType;
    let reply = Box::leak(
        format!(
            "Why?<<<META>>>{}",
            json!({"question_type":"reason","exploration":batch()})
        )
        .into_boxed_str(),
    );
    let mut config = test_config();
    config.exploration_shadow = true;
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![Script::Reply(vec![reply])]),
        config,
    );
    let actors = seed_actors(&app).await;
    let conv = start_conversation(&app, &actors).await;
    let cid = conv.parse::<Uuid>().unwrap();
    let Json(mut registry): Json<Registry> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(cid)
            .fetch_one(&pool)
            .await
            .unwrap();
    for n in 0..10 {
        let bid = Uuid::new_v4().to_string();
        let evidence = Uuid::new_v4();
        registry.branches.push(Branch {
            id: bid.clone(),
            proposition: format!("Claim {n}: {}", "x".repeat(250)),
            label: format!("Topic {n}"),
            status: "active".into(),
            created_order: n,
            evidence_refs: vec![evidence],
            score: 0.,
            debt: 0.,
            revised_at: 0.,
            superseded_by: None,
        });
        registry.events.push(LedgerEvent {
            id: Uuid::new_v4().to_string(),
            student_message_id: evidence,
            branch: bid,
            kind: EventType::CoreClaim,
            proposition: format!("claim {n}"),
            evidence: "Synthetic".into(),
            question_id: None,
            active: true,
        });
    }
    registry.recompute().unwrap();
    let before = registry.scores;
    sqlx::query("UPDATE exploration_states SET state=$2 WHERE conversation_id=$1")
        .bind(cid)
        .bind(Json(registry))
        .execute(&pool)
        .await
        .unwrap();
    let (_, events) = student_says_events(&app, &actors, &conv, "Synthetic answer").await;
    assert!(!events.unwrap().iter().any(|(name, _)| name == "error"));
    let (accepted, reason): (bool, String) = sqlx::query_as(
        "SELECT accepted,reason FROM exploration_evaluations WHERE conversation_id=$1",
    )
    .bind(cid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!accepted);
    assert_eq!(reason, "context_budget_incomplete");
    let Json(after): Json<Registry> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(cid)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(before, after.scores);
    assert_eq!(after.rejected_turns, 1);
    assert_eq!(after.branches.len(), 10);
}

#[sqlx::test]
async fn one_hundred_parallel_conversations_three_languages_have_no_extra_calls_or_cross_state(
    pool: PgPool,
) {
    let script = Box::leak(
        format!(
            "Why?<<<META>>>{}",
            json!({"question_type":"reason","exploration":batch()})
        )
        .into_boxed_str(),
    );
    let ai = FakeAi::with(
        (0..100)
            .map(|_| Script::Reply(vec![script as &str]))
            .collect(),
    );
    let mut config = test_config();
    config.exploration_shadow = true;
    config.ai_usage_max = 1000;
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let actors = seed_actors(&app).await;
    let original: Uuid = start_conversation(&app, &actors).await.parse().unwrap();
    let mut ids = Vec::new();
    for i in 0..100 {
        let language = ["zh-TW", "en", "es"][i % 3];
        let id: Uuid = sqlx::query_scalar("INSERT INTO conversations (user_id,topic_id,classroom_id,title,description,language) SELECT user_id,topic_id,classroom_id,title,description,$2 FROM conversations WHERE id=$1 RETURNING id")
            .bind(original).bind(language).fetch_one(&pool).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        exploration_store::initialize(&mut tx, id, &Default::default())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        ids.push(id.to_string());
    }
    let results = futures_util::future::join_all(
        ids.iter()
            .map(|id| student_says_events(&app, &actors, id, "Synthetic answer")),
    )
    .await;
    for (status, events) in results {
        assert!(status.is_success());
        assert!(!events.unwrap().iter().any(|(n, _)| n == "error"));
    }
    assert_eq!(ai.requests.lock().unwrap().len(), 100);
    let evaluated: i64 =
        sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations WHERE accepted")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(evaluated, 100);
    let states: Vec<Json<Registry>> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE revision=1")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(states.len(), 100);
    let mut student_ids = std::collections::BTreeSet::new();
    for Json(state) in states {
        assert!((state.scores.h - 0.35).abs() < 1e-6);
        assert!(student_ids.insert(state.last_evaluated_student_message_id.unwrap()));
    }
}

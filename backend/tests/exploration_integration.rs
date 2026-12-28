//! HTTP/transaction contracts for the opt-in ADDC side channel. All data is synthetic.
mod common;
use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::argument_registry::Registry;
use sqlx::{PgPool, types::Json};
use uuid::Uuid;

fn config() -> socrates_chat_backend::config::Config {
    let mut config = test_config();
    config.exploration_shadow = true;
    config.exploration_view_enabled = true;
    config
}
fn batch() -> Value {
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],
        "progress_class":"NO_PROGRESS","engagement":"answer","next_question":{"text":"Why?","branch":null,"debt":null,"opens_topic":false,"pending_label":null},
        "current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false})
}
fn first() -> Value {
    let mut b = batch();
    b["branch_operations"] = json!([{"op":"ADD","reference":"a","proposition":"Prefer pulling","label":"Preference","evidence":"prefer"}]);
    b["events"] = json!([
        {"branch":"a","kind":"CORE_CLAIM","proposition":"Prefer pulling","evidence":"prefer","previous_question_id":null},
        {"branch":"a","kind":"NEW_REASON","proposition":"Personal preference","evidence":"like it","previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"a","kind":"REASON_MISSING","question":"Why is preference relevant?","evidence":"prefer","source_event":"event:0","critical":false}]);
    b["next_question"]["branch"] = json!("a");
    b["next_question"]["debt"] = json!("debt:0");
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b
}
fn encoded(b: Value) -> &'static str {
    Box::leak(
        format!(
            "Why?<<<META>>>{}",
            json!({"question_type":"reason","exploration":b})
        )
        .into_boxed_str(),
    )
}
async fn state(pool: &PgPool, conv: &str) -> Registry {
    let Json(state) =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(conv.parse::<Uuid>().unwrap())
            .fetch_one(pool)
            .await
            .unwrap();
    state
}
async fn say(app: &Router, actors: &Actors, conv: &str, text: &str) -> Vec<(String, Value)> {
    let (status, events) = student_says_events(app, actors, conv, text).await;
    assert_eq!(status, StatusCode::OK);
    events.unwrap()
}

#[sqlx::test]
async fn revision_and_debt_changes_are_atomic_through_the_actual_chat_endpoint(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Reply(vec![encoded(first())])]);
    let app = test_app_with_config(pool.clone(), ai, config());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let events = say(&app, &a, &conv, "I prefer pulling because I like it").await;
    assert_eq!(events.last().unwrap().0, "done");
    let before = state(&pool, &conv).await;
    assert_eq!((before.scores.p, before.scores.d), (15., 10.));
    let mut b = batch();
    b["major_change"] = json!(true);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b["branch_operations"] = json!([{"op":"REVISE","branch":before.branches[0].id,"proposition":"Oppose pulling","label":"Opposition","evidence":"oppose pulling","invalidate_events":before.events.iter().map(|e|e.id.clone()).collect::<Vec<_>>()}]);
    b["events"] = json!([{"branch":before.branches[0].id,"kind":"CORE_CLAIM","proposition":"Oppose pulling","evidence":"oppose pulling","previous_question_id":null}]);
    b["debt_operations"] = json!([
        {"op":"WITHDRAW","debt":before.debts[0].id,"evidence":"oppose pulling"},
        {"op":"OPEN","branch":before.branches[0].id,"kind":"REASON_MISSING","question":"Why oppose?","evidence":"oppose pulling","source_event":"event:0","critical":false}]);
    b["next_question"]["branch"] = json!(before.branches[0].id);
    b["next_question"]["debt"] = json!("debt:1");
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![Script::Reply(vec![encoded(b)])]),
        config(),
    );
    assert_eq!(
        say(&app, &a, &conv, "I now oppose pulling")
            .await
            .last()
            .unwrap()
            .0,
        "done"
    );
    let after = state(&pool, &conv).await;
    assert_eq!((after.scores.p, after.scores.d), (5., 10.));
    assert_eq!(after.revision, 2);
    assert!(after.events[..2].iter().all(|e| !e.active));
    assert_eq!(after.debts[0].status, "withdrawn");
    assert_eq!(
        after.pending_question.as_ref().unwrap().debt.as_ref(),
        Some(&after.debts[1].id)
    );
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM exploration_evaluations WHERE conversation_id=$1 AND accepted",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 2);
}

#[sqlx::test]
async fn failed_provider_attempts_never_commit_exploration_or_advance_h(pool: PgPool) {
    let ai = FakeAi::with(vec![Script::Fail, Script::Fail]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let before = state(&pool, &conv).await;
    let events = say(&app, &a, &conv, "I prefer pulling because I like it").await;
    assert_eq!(events.last().unwrap().0, "error");
    assert_eq!(events.last().unwrap().1["code"], "ai_unavailable");
    assert_eq!(ai.request_count(), 2);
    assert_eq!(state(&pool, &conv).await, before);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test]
async fn commit_failure_rolls_back_reply_registry_and_evaluation_together(pool: PgPool) {
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![Script::Reply(vec![encoded(first())])]),
        config(),
    );
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let before = state(&pool, &conv).await;
    sqlx::raw_sql("CREATE FUNCTION fail_exploration_commit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'synthetic deferred commit failure'; END $$;
      CREATE CONSTRAINT TRIGGER fail_exploration_commit AFTER INSERT ON exploration_evaluations DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION fail_exploration_commit();")
        .execute(&pool).await.unwrap();
    let events = say(&app, &a, &conv, "I prefer pulling because I like it").await;
    assert_eq!(events.last().unwrap().0, "error");
    assert_eq!(events.last().unwrap().1["code"], "internal");
    assert!(!format!("{events:?}").contains("deferred commit failure"));
    assert_eq!(state(&pool, &conv).await, before);
    let counts:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM messages WHERE conversation_id=$1 AND role='ai'),(SELECT count(*) FROM exploration_evaluations WHERE conversation_id=$1)").bind(conv.parse::<Uuid>().unwrap()).fetch_one(&pool).await.unwrap();
    assert_eq!(counts, (0, 0));
}

#[sqlx::test]
async fn concurrent_requests_for_the_same_conversation_produce_one_evaluation(pool: PgPool) {
    let (release, gate) = tokio::sync::watch::channel(false);
    let ai = FakeAi::with(vec![Script::Gated(vec![encoded(first())], gate)]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    let client = app.clone();
    let cookie = a.student.clone();
    let id = conv.clone();
    let first = tokio::spawn(async move {
        let response = send(
            &client,
            json_req(
                "POST",
                &format!("/api/conversations/{id}/messages"),
                Some(&cookie),
                Some(json!({"content":"I prefer pulling because I like it"})),
            ),
        )
        .await;
        (response.status(), parse_sse(&text_body(response).await))
    });
    wait_until_ai_called(&ai, 1).await;
    let response = send(
        &app,
        json_req(
            "POST",
            &format!("/api/conversations/{conv}/messages"),
            Some(&a.student),
            Some(json!({"content":"A concurrent answer"})),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    release.send(true).unwrap();
    let (status, events) = first.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(events.last().unwrap().0, "done");
    assert_eq!(ai.request_count(), 1);
    assert_eq!(state(&pool, &conv).await.revision, 1);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test]
async fn manual_end_respects_ownership_and_preserves_partial_exploration_at_any_score(
    pool: PgPool,
) {
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    seed_student_message(&pool, &conv, "An unscored final answer").await;
    let before = state(&pool, &conv).await;
    let url = format!("/api/conversations/{conv}/end");
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            send(&app, json_req("POST", &url, cookie, None))
                .await
                .status(),
            status
        );
    }
    let other = add_student(
        &app,
        &a,
        "shadow-other",
        "synthetic-shadow-other@example.test",
    )
    .await;
    assert_eq!(
        send(&app, json_req("POST", &url, Some(&other), None))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, json_req("POST", &url, Some(&a.student), None))
            .await
            .status(),
        StatusCode::ACCEPTED
    );
    assert_eq!(state(&pool, &conv).await, before);
    let status: String = sqlx::query_scalar("SELECT status FROM conversations WHERE id=$1")
        .bind(conv.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "ended");
    let view = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{conv}/exploration"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(view["status"], "partial");
    assert_eq!(view["axes"], json!([]));
    wait_until_background_idle().await;
}

#[sqlx::test]
async fn a_partially_heard_question_is_not_counted_as_stagnation_via_http(pool: PgPool) {
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![Script::Reply(vec![encoded(first())])]),
        config(),
    );
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    say(&app, &a, &conv, "I prefer pulling because I like it").await;
    let before = state(&pool, &conv).await;
    sqlx::query(
        "UPDATE messages SET source='speech-cascade',heard_chars=1 WHERE conversation_id=$1 AND role='ai'",
    )
    .bind(conv.parse::<Uuid>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![Script::Reply(vec![encoded(batch())])]),
        config(),
    );
    assert_eq!(
        say(&app, &a, &conv, "I prefer pulling because I like it")
            .await
            .last()
            .unwrap()
            .0,
        "done"
    );
    let after = state(&pool, &conv).await;
    assert_eq!(after.scores, before.scores);
    assert_eq!(after.branches, before.branches);
    let reason:String=sqlx::query_scalar("SELECT reason FROM exploration_evaluations WHERE conversation_id=$1 ORDER BY revision DESC LIMIT 1").bind(conv.parse::<Uuid>().unwrap()).fetch_one(&pool).await.unwrap();
    assert_eq!(reason, "question_not_heard");
}

#[sqlx::test]
async fn persisted_ready_does_not_start_a_new_request_or_end_a_conversation_on_reload(
    pool: PgPool,
) {
    let mut settings = config();
    settings.exploration_parameters.bias = 10.;
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![Script::Reply(vec![encoded(first())])]),
        settings,
    );
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    say(&app, &a, &conv, "I prefer pulling because I like it").await;
    let before = state(&pool, &conv).await;
    assert_eq!(
        before.candidate,
        socrates_chat_backend::argument_registry::Candidate::ConvergeReady
    );
    let ai = FakeAi::with(vec![]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    for path in [
        format!("/api/conversations/{conv}"),
        format!("/api/conversations/{conv}/exploration"),
    ] {
        assert_eq!(
            send(&app, get(&path, Some(&a.student))).await.status(),
            StatusCode::OK
        );
    }
    assert_eq!(ai.request_count(), 0);
    assert_eq!(state(&pool, &conv).await, before);
    let status: String = sqlx::query_scalar("SELECT status FROM conversations WHERE id=$1")
        .bind(conv.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "active");
}

const TREE: &str = r#"{"topic_id":"TREE","title":"工具使用","nodes":[{"id":"TREE-C0","kind":"claim","label":"支持工具","source_round":1,"evidence":"我支持工具。","parent":null,"relation":null,"origin":"user"},{"id":"TREE-P1","kind":"premise","label":"節省時間","source_round":1,"evidence":"可以省時。","parent":"TREE-C0","relation":"support","origin":"user"}],"views":[{"status":"current","root_id":"TREE-C0"}],"transitions":[]}"#;

#[sqlx::test]
async fn on_demand_tree_enforces_end_gate_and_cache_without_reclassifying_exploration(
    pool: PgPool,
) {
    let mut b = batch();
    b["branch_operations"] = json!([{"op":"ADD","reference":"a","proposition":"工具可以省時","label":"效率","evidence":"省時"}]);
    b["events"] = json!([{"branch":"a","kind":"CORE_CLAIM","proposition":"工具可以省時","evidence":"省時","previous_question_id":null}]);
    let ai = FakeAi::with(vec![
        Script::Reply(vec![encoded(b)]),
        Script::Reply(vec![TREE]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    let a = seed_actors(&app).await;
    let conv = start_conversation(&app, &a).await;
    say(&app, &a, &conv, "我支持工具。可以省時。").await;
    let before = state(&pool, &conv).await;
    let url = format!("/api/conversations/{conv}/argument-tree");
    assert_eq!(
        send(&app, json_req("POST", &url, Some(&a.student), None))
            .await
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(ai.request_count(), 1);
    sqlx::query("UPDATE conversations SET status='ended',ended_at=now() WHERE id=$1")
        .bind(conv.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(send(&app, get(&url, cookie)).await.status(), status);
    }
    let other = add_student(&app, &a, "tree-other", "synthetic-tree-other@example.test").await;
    assert_eq!(
        send(&app, get(&url, Some(&other))).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, json_req("POST", &url, Some(&a.student), None))
            .await
            .status(),
        StatusCode::ACCEPTED
    );
    let tree = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let result = json_body(send(&app, get(&url, Some(&a.student))).await).await;
            if result["status"] != "pending" {
                break result;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("tree should finish");
    assert_eq!(tree["status"], "ready");
    assert_eq!(tree["tree"]["root"]["label"], "支持工具");
    assert_eq!(before.branches[0].label, "效率");
    assert_eq!(state(&pool, &conv).await, before);
    assert_eq!(
        send(&app, json_req("POST", &url, Some(&a.student), None))
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(ai.request_count(), 2);
}

const RENAME_VERSION: i64 = 20261227040000;

#[tokio::test]
async fn renaming_the_mode_keeps_existing_conversations_dynamic() {
    use socrates_chat_backend::{
        dialogue_scoring::Parameters, exploration_events as events, exploration_store as store,
    };
    with_empty_test_db(|pool| async move {
        let all = sqlx::migrate!();
        sqlx::migrate::Migrator::with_migrations(
            all.iter()
                .filter(|m| m.version < RENAME_VERSION)
                .cloned()
                .collect(),
        )
        .run(&pool)
        .await
        .unwrap();
        let user = seed_user(&pool, "student@example.com").await;
        let mut registry = Registry::new(Parameters::default()).unwrap();
        registry.local_autonomy = true;
        let dynamic_state = serde_json::to_value(&registry).unwrap();
        registry.local_autonomy = false;
        let shadow_state = serde_json::to_value(&registry).unwrap();
        let mut rows = Vec::new();
        for (mode, rule, prompt, state) in [
            ("local_active", store::LOCAL_RULE_VERSION, store::LEGACY_LOCAL_PROMPT_VERSION, &dynamic_state),
            ("local_active", store::LOCAL_RULE_VERSION, store::LOCAL_PROMPT_VERSION, &dynamic_state),
            ("shadow", events::RULE_VERSION, events::PROMPT_VERSION, &shadow_state),
        ] {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO conversations (user_id, title) VALUES ($1, '合成題目') RETURNING id",
            )
            .bind(user)
            .fetch_one(&pool)
            .await
            .unwrap();
            sqlx::query("INSERT INTO messages (conversation_id, role, content) VALUES ($1, 'student', '合成想法')")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
            let stored: String = sqlx::query_scalar("INSERT INTO exploration_states (conversation_id, mode, rule_version, parameter_version, prompt_version, state) VALUES ($1, $2, $3, 'synthetic', $4, $5) RETURNING state::text")
                .bind(id)
                .bind(mode)
                .bind(rule)
                .bind(prompt)
                .bind(state)
                .fetch_one(&pool)
                .await
                .unwrap();
            rows.push((id, stored));
        }

        all.run(&pool).await.unwrap();

        let mut modes = Vec::new();
        for (id, stored) in &rows {
            let (mode, kept): (String, String) =
                sqlx::query_as("SELECT mode, state::text FROM exploration_states WHERE conversation_id = $1")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(&kept, stored);
            modes.push(mode);
        }
        assert_eq!(modes, ["dynamic", "dynamic", "shadow"]);
        for (id, _) in &rows[..2] {
            let context = store::context(&pool, *id).await.unwrap().unwrap();
            assert!(context.registry.local_autonomy);
        }
        let rejected = sqlx::query("UPDATE exploration_states SET mode = 'local_active'")
            .execute(&pool)
            .await;
        assert!(rejected.is_err());
    })
    .await;
}

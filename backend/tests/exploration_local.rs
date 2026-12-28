//! Local autonomous policy, permissions and observations. Synthetic data only.
mod common;
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{argument_registry::Registry, dialogue_scoring::Parameters};
use sqlx::{PgPool, types::Json};
use uuid::Uuid;
async fn seed_local_actors(pool: &PgPool) -> Actors {
    // Bootstrap synthetic sessions using the legacy fake provider, then exercise
    // the local router. Local OAuth itself remains disabled and is tested separately.
    common::seed_actors(&test_app(pool.clone())).await
}

fn config() -> socrates_chat_backend::config::Config {
    let mut c = test_config();
    c.exploration_dynamic_experiment = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters = Parameters {
        theta_p: 0.,
        theta_d: 0.,
        theta_h: 0.,
        bias: 2.,
        ..Default::default()
    };
    c.max_turns = 2;
    c.wrap_up_turn = 1;
    c
}
fn batch() -> Value {
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})
}
fn first() -> Value {
    let mut b = batch();
    b["branch_operations"] = json!([{"op":"ADD","reference":"a","proposition":"Prefer pulling","label":"Preference","evidence":"prefer"}]);
    b["events"] = json!([{"branch":"a","kind":"CORE_CLAIM","proposition":"Prefer pulling","evidence":"prefer","previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"a","kind":"REASON_MISSING","question":"Why prefer pulling?","evidence":"prefer","source_event":"event:0","critical":true}]);
    b["next_question"] = json!({"text":"Why?","branch":"a","debt":"debt:0","opens_topic":false,"pending_label":null});
    b["current_topic_status"] = json!("open");
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b
}
fn reply(text: &str, b: Value) -> Script {
    Script::Reply(vec![Box::leak(
        format!(
            "{text}<<<META>>>{}",
            json!({"question_type":"wrap_up","advance":true,"exploration":b})
        )
        .into_boxed_str(),
    )])
}
async fn snapshot(pool: &PgPool, id: &str) -> Registry {
    let Json(r) =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(pool)
            .await
            .unwrap();
    r
}
#[sqlx::test]
async fn local_http_defers_then_ends_without_confirmation_preserves_debt_and_only_calls_summary(
    pool: PgPool,
) {
    let ai = FakeAi::with(vec![
        reply("Why?", first()),
        reply("Thanks for explaining.", batch()),
        Script::Reply(vec![
            r#"{"stance":"Synthetic stance","reasons":"Synthetic reasons"}"#,
        ]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    let (_, e) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    let e = e.unwrap();
    assert_eq!(e.last().unwrap().1["ended"], false);
    let r = snapshot(&pool, &id).await;
    assert_eq!(
        r.candidate,
        socrates_chat_backend::argument_registry::Candidate::ConvergeReady
    );
    assert_eq!(r.scores.d, 10.);
    let (_, e) = student_says_events(&app, &a, &id, "That is my view").await;
    let e = e.unwrap();
    assert_eq!(e.last().unwrap().1["ended"], true, "{e:?}");
    wait_until_background_idle().await;
    let (status, reasons): (String, String) =
        sqlx::query_as("SELECT status,reasons FROM summaries WHERE conversation_id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "ready");
    assert!(reasons.contains("Why prefer pulling?"));
    assert_eq!(snapshot(&pool, &id).await.debts[0].status, "open");
    assert_eq!(
        ai.request_count(),
        3,
        "two chat calls and one summary, no stance radar/grouping/analysis calls"
    );
    {
        let requests = ai.requests.lock().unwrap();
        assert!(
            requests[0]
                .system
                .contains(socrates_chat_backend::exploration_store::LOCAL_PROMPT_VERSION)
        );
        assert!(!requests[0].system.contains("v1.24"));
    }
    let response = send(
        &app,
        get(
            &format!("/api/conversations/{id}/exploration/debug"),
            Some(&a.student),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let d = json_body(response).await;
    assert_eq!(d["evaluations"].as_array().unwrap().len(), 2);
    assert_eq!(d["evaluations"][1]["debug"]["actual_ended"], true);
    assert_eq!(d["evaluations"][0]["debug"]["delta"]["p"], 5.);
    assert_eq!(d["evaluations"][0]["debug"]["h"]["applied_gain"], 1.);
    assert_eq!(d["calls"].as_array().unwrap().len(), 3);
    assert!(d["calls"][0]["measurements"]["attempts"][0]["reported_input_tokens"].is_null());
}
#[sqlx::test]
async fn local_does_not_hit_legacy_turn_limit_or_close_on_unfinished_or_invalid_metadata(
    pool: PgPool,
) {
    let mut open = batch();
    open["current_topic_status"] = json!("open");
    let ai = FakeAi::with(vec![
        reply("Why?", first()),
        reply("I am following.", open.clone()),
        reply("Continue.", open),
        Script::Reply(vec!["No metadata."]),
    ]);
    let app = test_app_with_config(pool.clone(), ai, config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    for _ in 0..4 {
        let (_, e) = student_says_events(&app, &a, &id, "I prefer pulling").await;
        assert_eq!(e.unwrap().last().unwrap().1["ended"], false);
    }
    let status: String = sqlx::query_scalar("SELECT status FROM conversations WHERE id=$1")
        .bind(id.parse::<Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "active");
    assert_eq!(snapshot(&pool, &id).await.rejected_turns, 1);
}
#[sqlx::test]
async fn local_debug_is_owner_only_disabled_without_local_flag_and_records_failed_calls(
    pool: PgPool,
) {
    let ai = FakeAi::with(vec![Script::Fail, Script::Fail]);
    let app = test_app_with_config(pool.clone(), ai, config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    let (_, e) = student_says_events(&app, &a, &id, "Synthetic").await;
    assert_eq!(e.unwrap().last().unwrap().0, "error");
    let path = format!("/api/conversations/{id}/exploration/debug");
    for (cookie, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(a.teacher.as_str()), StatusCode::FORBIDDEN),
        (Some(a.admin.as_str()), StatusCode::FORBIDDEN),
        (Some(a.outsider.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(send(&app, get(&path, cookie)).await.status(), status);
    }
    let bootstrap = test_app(pool.clone());
    let other = add_student(
        &bootstrap,
        &a,
        "synthetic-other",
        "synthetic-other@example.test",
    )
    .await;
    assert_eq!(
        send(&app, get(&path, Some(&other))).await.status(),
        StatusCode::NOT_FOUND
    );
    let d = json_body(send(&app, get(&path, Some(&a.student))).await).await;
    assert_eq!(d["calls"][0]["measurements"]["model_invocations"], 2);
    assert!(d["evaluations"].as_array().unwrap().is_empty());
    assert_eq!(snapshot(&pool, &id).await.scores.h, 0.);
    let disabled = test_app(pool);
    assert_eq!(
        send(&disabled, get(&path, Some(&a.student))).await.status(),
        StatusCode::NOT_FOUND
    );
}
#[test]
fn local_config_rejects_public_listener_or_origin() {
    use socrates_chat_backend::config::validate_local_exploration as validate;
    assert!(validate(true, false, "0.0.0.0:3000", "http://localhost:5173").is_err());
    assert!(validate(true, false, "127.0.0.1:3000", "https://example.test").is_err());
    assert!(validate(false, false, "0.0.0.0:3000", "https://example.test").is_ok());
    assert_eq!(
        validate(true, false, "127.0.0.1:3000", "http://localhost:5173").is_ok(),
        cfg!(debug_assertions)
    );
}

#[sqlx::test]
async fn fresh_debt_can_revoke_pending_closure_despite_legacy_wrap_up_flag(pool: PgPool) {
    let mut changed = batch();
    changed["events"] = json!([{"branch":"BRANCH","kind":"NEW_REASON","proposition":"Risk matters","evidence":"risk","previous_question_id":null}]);
    changed["debt_operations"] = json!([{"op":"OPEN","branch":"BRANCH","kind":"PREMISE_UNCONFIRMED","question":"What supports the risk premise?","evidence":"risk","source_event":"event:0","critical":false}]);
    changed["progress_class"] = json!("NEW_REASON");
    let ai = FakeAi::with(vec![reply("Why?", first())]);
    let mut c = config();
    c.exploration_parameters.bias = 2.3;
    c.exploration_parameters.theta_d = 3.;
    let app = test_app_with_config(pool.clone(), ai, c.clone());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    let (_, events) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert!(events.is_ok());
    let before = snapshot(&pool, &id).await;
    assert!(before.scores.f >= 0.7);
    changed["events"][0]["branch"] = json!(before.branches[0].id);
    changed["debt_operations"][0]["branch"] = json!(before.branches[0].id);
    let ai = FakeAi::with(vec![reply("I understand your revised point.", changed)]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let (_, events) = student_says_events(&app, &a, &id, "I see a risk").await;
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().1["ended"], false);
    let after = snapshot(&pool, &id).await;
    assert!(after.scores.f < 0.7);
    assert_eq!(
        after.candidate,
        socrates_chat_backend::argument_registry::Candidate::Exploring
    );
    assert_eq!(after.reason, "MODEL_THRESHOLD_REVOKED");
    assert_eq!(after.scores.d, 20.);
    assert_eq!(ai.request_count(), 1);
}

#[sqlx::test]
async fn prose_metadata_is_explicitly_unscored_and_cannot_raise_h_or_be_plotted_as_zero(
    pool: PgPool,
) {
    let text:&'static str=Box::leak(format!("Why?<<<META>>>{}",json!({"question_type":"reason","exploration":"Synthetic prose instead of structured events"})).into_boxed_str());
    let mut c = config();
    c.exploration_parameters = Parameters::default();
    let ai = FakeAi::with((0..7).map(|_| Script::Reply(vec![text])).collect());
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let actors = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &actors).await;
    let before = snapshot(&pool, &id).await;
    for _ in 0..7 {
        let (_, events) =
            student_says_events(&app, &actors, &id, "Synthetic repeated preference").await;
        assert!(events.is_ok());
        assert_eq!(snapshot(&pool, &id).await.scores, before.scores);
    }
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&actors.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(report["unscored_turns"], 7);
    for row in report["evaluations"].as_array().unwrap() {
        assert_eq!(row["accepted"], false);
        assert_eq!(row["scoring_status"], "not_scored");
        assert!(row["score_sample"].is_null());
        assert_eq!(row["metadata_issue"], "exploration_must_be_object");
    }
    assert!(
        report["score_series"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["scores"].is_null())
    );
    assert_eq!(ai.request_count(), 7, "no second analysis/repair calls");
}

#[sqlx::test]
async fn new_local_prompt_contains_a_valid_object_example_and_neutral_preference_instruction(
    pool: PgPool,
) {
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    seed_student_message(&pool, &id, "A synthetic preference").await;
    let ctx = socrates_chat_backend::exploration_store::context(&pool, id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let prompt =
        socrates_chat_backend::exploration_store::local_prompt(&ctx, "Synthetic topic", "en");
    let example = prompt
        .split("META_OBJECT_EXAMPLE\n")
        .nth(1)
        .expect("an exact JSON example is required")
        .lines()
        .next()
        .unwrap();
    let value: Value = serde_json::from_str(example).unwrap();
    assert!(value["exploration"].is_object());
    socrates_chat_backend::exploration_events::Batch::parse(&value["exploration"]).unwrap();
    assert!(prompt.contains("do not dismiss a preference"));
}

#[sqlx::test]
async fn valid_no_progress_events_drive_the_unchanged_h_function_instead_of_rejected_turns(
    pool: PgPool,
) {
    let mut repeated = batch();
    repeated["current_topic_status"] = json!("open");
    repeated["next_question"] =
        json!({"text":"Why?","branch":null,"debt":null,"opens_topic":false,"pending_label":null});
    let mut scripts = vec![reply("Why?", first())];
    scripts.extend((0..4).map(|_| reply("Why?", repeated.clone())));
    let ai = FakeAi::with(scripts);
    let mut c = config();
    c.exploration_parameters = Parameters::default();
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let actors = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &actors).await;
    let (_, events) = student_says_events(&app, &actors, &id, "I prefer pulling").await;
    assert!(events.is_ok());
    let initial = snapshot(&pool, &id).await;
    assert_eq!(
        (initial.scores.p, initial.scores.d, initial.scores.h),
        (5., 10., 0.)
    );
    let mut expected_h = 0.;
    for _ in 0..4 {
        let (_, events) = student_says_events(&app, &actors, &id, "I prefer pulling").await;
        assert!(events.is_ok());
        expected_h = 0.65 * expected_h + 0.35;
        let state = snapshot(&pool, &id).await;
        assert_eq!((state.scores.p, state.scores.d), (5., 10.));
        assert!((state.scores.h - expected_h).abs() < 1e-12);
    }
    assert!((expected_h - 0.82149375).abs() < 1e-12);
    assert_eq!(
        snapshot(&pool, &id).await.candidate,
        socrates_chat_backend::argument_registry::Candidate::ConvergeReady
    );
    assert_eq!(ai.request_count(), 5);
}

#[sqlx::test]
async fn prompt_versions_preserve_old_experiments_without_silently_upgrading_or_falling_back(
    pool: PgPool,
) {
    use socrates_chat_backend::exploration_store as store;
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), config());
    let actors = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &actors).await;
    seed_student_message(&pool, &id, "Synthetic input").await;
    let uuid = id.parse::<Uuid>().unwrap();
    sqlx::query("UPDATE exploration_states SET prompt_version=$2 WHERE conversation_id=$1")
        .bind(uuid)
        .bind(store::LEGACY_LOCAL_PROMPT_VERSION)
        .execute(&pool)
        .await
        .unwrap();
    let before = snapshot(&pool, &id).await;
    let context = store::context(&pool, uuid).await.unwrap().unwrap();
    assert_eq!(context.prompt_version, store::LEGACY_LOCAL_PROMPT_VERSION);
    assert!(
        !store::local_prompt(&context, "Synthetic topic", "en").contains("META_OBJECT_EXAMPLE")
    );
    assert_eq!(snapshot(&pool, &id).await, before);
    sqlx::query(
        "UPDATE exploration_states SET prompt_version='unsupported' WHERE conversation_id=$1",
    )
    .bind(uuid)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        store::context(&pool, uuid).await.is_err(),
        "unsupported local versions must not fall back to legacy rules"
    );
}

#[test]
fn local_prompt_exposes_typed_debt_requirements_without_changing_scores() {
    use socrates_chat_backend::{
        argument_registry::TurnEvidence,
        exploration_events::{Batch, DebtType},
        exploration_store::{self, Context},
    };
    let mut registry = Registry::new(Parameters::default()).unwrap();
    registry.local_autonomy = true;
    registry
        .apply(
            &Batch::parse(&first()).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "prefer",
                reply_text: "Why?",
                previous_question_heard: true,
            },
        )
        .unwrap();
    registry.debts[0].kind = DebtType::CounterexampleUnanswered;
    let before = registry.clone();
    let mut context = Context {
        registry,
        prompt_version: exploration_store::LOCAL_PROMPT_VERSION.into(),
        student_id: Uuid::new_v4(),
        student_text: "prefer".into(),
        previous_question_heard: true,
    };
    // 新版提示：帳本是一份 JSON，未答問題附上能結清它的事件種類，事件也在同一份裡供參照與語意比對
    let prompt = exploration_store::local_prompt(&context, "Synthetic topic", "en");
    let ledger: Value = serde_json::from_str(
        prompt
            .split("LEDGER (data)\n")
            .nth(1)
            .expect("typed resolution context"),
    )
    .unwrap();
    let debts = &ledger["open_debts"];
    assert_eq!(debts[0]["kind"], "COUNTEREXAMPLE_UNANSWERED");
    assert_eq!(
        debts[0]["required_events"],
        json!(["COUNTEREXAMPLE_ANSWERED"])
    );
    assert_eq!(debts[0]["id"], "D1");
    assert!(prompt.contains("Do not relabel"));
    let events = &ledger["events"];
    assert_eq!(events[0]["id"], "E1");
    assert_eq!(
        events[0]["proposition"],
        context.registry.events[0].proposition
    );
    assert_eq!(events[0]["kind"], "CORE_CLAIM");
    // 改版前的對話（v0.2.11）照舊分成兩段
    context.prompt_version = exploration_store::OPEN_QUESTION_LOCAL_PROMPT_VERSION.into();
    let legacy = exploration_store::local_prompt(&context, "Synthetic topic", "en");
    let payload = legacy
        .split("DEBT_REQUIREMENTS\n")
        .nth(1)
        .expect("legacy typed resolution context")
        .lines()
        .next()
        .unwrap();
    let legacy_debts: Value = serde_json::from_str(payload).unwrap();
    assert_eq!(legacy_debts[0]["id"], "D1");
    assert!(legacy.contains("ACTIVE_EVENT_LEDGER"));
    assert!(prompt.contains("events is empty"));
    assert_eq!(context.registry, before);
    context.prompt_version = "addc-local-v0.2.5".into();
    let old = exploration_store::local_prompt(&context, "Synthetic topic", "en");
    assert!(old.contains("DEBT_REQUIREMENTS"));
    assert!(!old.contains("ACTIVE_EVENT_LEDGER"));
    context.prompt_version = "addc-local-v0.2.4".into();
    assert!(
        !exploration_store::local_prompt(&context, "Synthetic topic", "en")
            .contains("DEBT_REQUIREMENTS")
    );
}

#[sqlx::test]
async fn followup_without_new_event_persists_debt_and_keeps_p_unchanged(pool: PgPool) {
    let mut c = config();
    c.exploration_parameters = Parameters::default();
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![reply("Why?", first())]),
        c.clone(),
    );
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    let (_, response) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert!(response.is_ok());
    let before = snapshot(&pool, &id).await;
    let mut b = batch();
    b["current_topic_status"] = json!("open");
    b["debt_operations"] = json!([{"op":"OPEN","branch":before.branches[0].id,"kind":"BOUNDARY_UNCLEAR","question":"Does this choice apply to every consequence?","evidence":"prefer","source_event":before.events[0].id,"critical":false}]);
    b["next_question"] = json!({"text":"Why?","branch":before.branches[0].id,"debt":"debt:0","opens_topic":false,"pending_label":null});
    let ai = FakeAi::with(vec![reply("Why?", b)]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let (_, response) = student_says_events(&app, &a, &id, "I still prefer pulling").await;
    assert!(response.is_ok());
    let after = snapshot(&pool, &id).await;
    assert_eq!(after.scores.p, before.scores.p);
    assert_eq!(after.events.len(), before.events.len());
    assert_eq!(after.scores.d, before.scores.d + 5.);
    assert_eq!(after.rejected_turns, 0);
    assert_eq!(
        after.debts.last().unwrap().source_event_id,
        before.events[0].id
    );
    assert_eq!(ai.request_count(), 1);
}

/// 前端文字已完整顯示，學生看得到問題：語音被打斷（只聽到一個字）不能讓動態維度的這一回合作廢，
/// AI 下一回合也要看到自己完整問過的題目（2026-12-10 staging 實測：打斷讓評估作廢、AI 重問同一題）。
#[sqlx::test]
async fn an_interrupted_voice_question_still_counts_and_stays_whole_for_the_ai(pool: PgPool) {
    let mut c = config();
    c.exploration_parameters = Parameters::default();
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![reply("Why?", first())]),
        c.clone(),
    );
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    let (_, response) = student_says_events(&app, &a, &id, "I prefer pulling").await;
    assert!(response.is_ok());
    sqlx::query("UPDATE messages SET heard_chars=1 WHERE conversation_id=$1 AND role='ai'")
        .bind(id.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let before = snapshot(&pool, &id).await;
    let mut b = batch();
    b["current_topic_status"] = json!("open");
    b["debt_operations"] = json!([{"op":"OPEN","branch":before.branches[0].id,"kind":"BOUNDARY_UNCLEAR","question":"Does this choice apply to every consequence?","evidence":"prefer","source_event":before.events[0].id,"critical":false}]);
    b["next_question"] = json!({"text":"Why?","branch":before.branches[0].id,"debt":"debt:0","opens_topic":false,"pending_label":null});
    let ai = FakeAi::with(vec![reply("Why?", b)]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let (_, response) = student_says_events(&app, &a, &id, "I still prefer pulling").await;
    assert!(response.is_ok());
    let after = snapshot(&pool, &id).await;
    assert_eq!(after.rejected_turns, 0);
    assert_eq!(after.scores.d, before.scores.d + 5.);
    let reason: String = sqlx::query_scalar(
        "SELECT reason FROM exploration_evaluations WHERE conversation_id=$1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_ne!(reason, "question_not_heard");
    let request = ai.requests.lock().unwrap()[0].clone();
    assert!(
        request.messages.iter().any(
            |m| m.role == socrates_chat_backend::ai::ChatRole::Assistant && m.content == "Why?"
        ),
        "{:?}",
        request.messages
    );
}

#[sqlx::test]
async fn short_references_persist_five_distinct_axes_without_overwriting_them(pool: PgPool) {
    let mut c = config();
    c.exploration_parameters = Parameters::default();
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), c.clone());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    let claims = [
        "Respect explicit rules",
        "AI use is a personal skill",
        "Creative freedom matters",
        "Review before submission",
        "Verify factual claims",
    ];
    for claim in claims {
        let mut b = batch();
        b["current_topic_status"] = json!("open");
        b["branch_operations"] = json!([{"op":"ADD","reference":"NEW1","label":claim,"proposition":claim,"evidence":claim}]);
        b["events"] = json!([{"branch":"NEW1","kind":"CORE_CLAIM","proposition":claim,"evidence":claim,"previous_question_id":null}]);
        b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
        let app = test_app_with_config(
            pool.clone(),
            FakeAi::with(vec![reply("Tell me more.", b)]),
            c.clone(),
        );
        assert!(student_says_events(&app, &a, &id, claim).await.1.is_ok());
    }
    let mut b = batch();
    b["current_topic_status"] = json!("open");
    b["events"] = json!([{"branch":"B2","kind":"NEW_REASON","proposition":"Skills evolve with tools","evidence":"skills evolve","previous_question_id":null}]);
    b["progress_class"] = json!("NEW_REASON");
    let app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![reply("Tell me more.", b)]),
        c,
    );
    assert!(
        student_says_events(&app, &a, &id, "skills evolve")
            .await
            .1
            .is_ok()
    );
    let saved = snapshot(&pool, &id).await;
    assert_eq!(saved.rejected_turns, 0);
    assert_eq!(saved.branches.len(), 5);
    for (index, claim) in claims.iter().enumerate() {
        assert_eq!(saved.branches[index].proposition, *claim);
        assert!(Uuid::parse_str(&saved.branches[index].id).is_ok());
    }
    assert_eq!(saved.branches[1].score, 15.);
    assert_eq!(saved.branches[0].score, 5.);
    let response = send(
        &app,
        get(
            &format!("/api/conversations/{id}/exploration"),
            Some(&a.student),
        ),
    )
    .await;
    assert_eq!(
        json_body(response).await["axes"].as_array().unwrap().len(),
        5
    );
}

#[sqlx::test]
async fn uncapped_local_profile_is_snapshotted_and_returned_without_changing_old_conversations(
    pool: PgPool,
) {
    let mut old = config();
    old.exploration_parameters = Parameters::default();
    let old_app = test_app_with_config(
        pool.clone(),
        FakeAi::with(vec![reply("Why?", first())]),
        old.clone(),
    );
    let a = seed_local_actors(&pool).await;
    let old_id = start_conversation(&old_app, &a).await;
    assert!(
        student_says_events(&old_app, &a, &old_id, "I prefer pulling")
            .await
            .1
            .is_ok()
    );
    let old_snapshot = snapshot(&pool, &old_id).await;
    let mut local = old;
    local.exploration_parameters.uncapped_axes = true;
    local.exploration_parameters.theta_p = 1.;
    local.exploration_parameters.version = "test-local-uncapped".into();
    let app = test_app_with_config(pool.clone(), FakeAi::with(vec![]), local.clone());
    let id = start_conversation(&app, &a).await;
    assert!(!snapshot(&pool, &old_id).await.parameters.uncapped_axes);
    for i in 0..12 {
        let mut b = if i == 0 { first() } else { batch() };
        if i > 0 {
            let before = snapshot(&pool, &id).await;
            b["events"] = json!([{"branch":"B1","kind":"NEW_REASON","proposition":format!("Independent supporting reason {i}"),"evidence":"prefer","previous_question_id":"Q1"}]);
            b["progress_class"] = json!("NEW_REASON");
            b["current_topic_status"] = json!("open");
            b["next_question"] = json!({"text":"Why?","branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
            assert_eq!(before.branches.len(), 1);
        }
        let app = test_app_with_config(
            pool.clone(),
            FakeAi::with(vec![reply("Why?", b)]),
            local.clone(),
        );
        assert!(
            student_says_events(&app, &a, &id, "I prefer pulling")
                .await
                .1
                .is_ok()
        );
    }
    let saved = snapshot(&pool, &id).await;
    assert_eq!(saved.rejected_turns, 0);
    assert_eq!(saved.scores.p, 115.);
    assert_eq!(saved.branches[0].score, 115.);
    let view = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert!(view["axis_cap"].is_null());
    assert_eq!(view["axes"][0]["score"], 115.);
    assert_eq!(view["axes"][0]["status"], "active");
    assert_eq!(snapshot(&pool, &old_id).await, old_snapshot);
}

#[sqlx::test]
async fn clarification_does_not_break_later_evidence_and_unobserved_progress_is_a_function_gap(
    pool: PgPool,
) {
    let mut c = config();
    c.exploration_parameters = Parameters {
        theta_p: 1.,
        uncapped_axes: true,
        validated_evidence_updates: true,
        ..Default::default()
    };
    let mut start = first();
    start["debt_operations"][0]["kind"] = json!("BOUNDARY_UNCLEAR");
    let mut unclear = batch();
    unclear["relation"] = json!("uncertain");
    unclear["context_incomplete"] = json!(true);
    unclear["engagement"] = json!("ambiguous");
    unclear["current_topic_status"] = json!("uncertain");
    unclear["next_question"] = json!({"text":"Why?","branch":"B1","debt":"D1","opens_topic":false,"pending_label":"clarify"});
    let mut answered = batch();
    answered["events"] = json!([{"branch":"B1","kind":"BOUNDARY_CONFIRMED","proposition":"Preference applies only when evidence is checked","evidence":"check","previous_question_id":"Q1"}]);
    answered["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"check"}]);
    answered["progress_class"] = json!("IMPORTANT_CLARIFICATION");
    answered["current_topic_status"] = json!("open");
    answered["next_question"] = json!({"text":"Why?","branch":"B1","debt":null,"opens_topic":false,"pending_label":"reason"});
    let mut unsupported = batch();
    unsupported["progress_class"] = json!("MINOR_CLARIFICATION");
    unsupported["engagement"] = json!("ambiguous");
    let ai = FakeAi::with(vec![
        reply("Why?", start),
        reply("Why?", unclear),
        reply("Why?", answered),
        reply("Understood.", unsupported),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let actors = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &actors).await;
    assert!(
        student_says_events(&app, &actors, &id, "I prefer pulling")
            .await
            .1
            .is_ok()
    );
    let before = snapshot(&pool, &id).await;
    assert!(
        student_says_events(&app, &actors, &id, "Maybe")
            .await
            .1
            .is_ok()
    );
    let after_clarify = snapshot(&pool, &id).await;
    assert_eq!(before.scores, after_clarify.scores);
    assert_eq!(
        before.pending_question.as_ref().unwrap().debt,
        after_clarify.pending_question.as_ref().unwrap().debt
    );
    assert!(
        student_says_events(&app, &actors, &id, "I check the evidence")
            .await
            .1
            .is_ok()
    );
    let accepted = snapshot(&pool, &id).await;
    assert_eq!(accepted.scores.p, 15.);
    assert_eq!(accepted.scores.d, 0.);
    assert!(
        student_says_events(&app, &actors, &id, "Maybe")
            .await
            .1
            .is_ok()
    );
    let partial = snapshot(&pool, &id).await;
    assert_eq!(partial.scores.h, accepted.scores.h);
    assert_ne!(
        partial.candidate,
        socrates_chat_backend::argument_registry::Candidate::WrappingUp
    );
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&actors.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(
        report["evaluations"][1]["debug"]["clarification_target_retained"],
        true
    );
    assert_eq!(report["evaluations"][2]["accepted"], true);
    assert_eq!(report["evaluations"][3]["scoring_status"], "partial");
    assert_eq!(report["score_series"][3]["scores"]["p"], 15.);
    assert!(report["score_series"][3]["scores"]["h"].is_null());
    assert!(report["score_series"][3]["scores"]["f"].is_null());
    assert_eq!(ai.request_count(), 4);
}

/// 學生要求結束整個討論時 AI 不勸留、請學生按結束按鈕（2026-12-08 規則）。動態維度的提示詞從新版起才有，
/// 舊版提示詞的對話維持原樣；按鈕文字與前端 `chat.end.button` 相同。
#[test]
fn the_current_local_prompt_points_a_stopping_student_to_the_end_button() {
    let mut registry = Registry::new(Parameters::default()).unwrap();
    registry.local_autonomy = true;
    let mut context = socrates_chat_backend::exploration_store::Context {
        registry,
        prompt_version: socrates_chat_backend::exploration_store::LOCAL_PROMPT_VERSION.into(),
        student_id: Uuid::new_v4(),
        student_text: "我想結束了".into(),
        previous_question_heard: true,
    };
    for (language, label) in [
        ("zh-TW", "「結束討論」"),
        ("en", "\"End discussion\""),
        ("es", "«Terminar discusión»"),
    ] {
        let prompt =
            socrates_chat_backend::exploration_store::local_prompt(&context, "Synthetic", language);
        assert!(prompt.contains(label), "{language}: {prompt}");
        assert!(prompt.contains("is not a request to end"), "{language}");
    }
    context.prompt_version = "addc-local-v0.2.9".into();
    let old =
        socrates_chat_backend::exploration_store::local_prompt(&context, "Synthetic", "zh-TW");
    assert!(
        !old.contains("「結束討論」"),
        "older prompt versions stay unchanged"
    );
}

// ---- 敷衍回覆提醒（#904）在動態維度也要套用（2026-12-14） ----

/// 門檻用預設值：討論維持在探索中，不進收尾。
fn exploring_config() -> socrates_chat_backend::config::Config {
    let mut c = config();
    c.exploration_parameters = Parameters::default();
    c
}
async fn says(app: &axum::Router, a: &Actors, id: &str, text: &str) {
    let (status, _) = student_says_events(app, a, id, text).await;
    assert_eq!(status, StatusCode::OK);
}
const VAGUE_NOTE: &str = "不要重複或改寫你問過的問題";
fn last_request(ai: &FakeAi) -> (String, String) {
    let requests = ai.requests.lock().unwrap();
    let request = requests.last().unwrap();
    (
        request.system.clone(),
        request.messages.last().unwrap().content.clone(),
    )
}

#[sqlx::test]
async fn dynamic_turn_reminds_the_ai_to_change_approach_after_a_vague_reply(pool: PgPool) {
    let ai = FakeAi::with(vec![
        reply("你會怎麼選？", batch()),
        reply("換個情境呢？", batch()),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), exploring_config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    says(&app, &a, &id, "我覺得應該拉桿，因為能救下比較多人").await;
    let (_, content) = last_request(&ai);
    assert!(!content.contains(VAGUE_NOTE), "{content}");

    says(&app, &a, &id, "看情況吧").await;
    let (system, content) = last_request(&ai);
    assert!(
        content.starts_with("看情況吧\n\n[system-note-"),
        "{content}"
    );
    assert!(content.contains(VAGUE_NOTE), "{content}");
    assert!(content.contains("「你會怎麼選」"), "{content}");
    let tag = content
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .unwrap()
        .0;
    assert!(system.contains(&format!("[{tag}]")), "{system}");
    assert!(system.contains("not student evidence"), "{system}");
    let stored: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq DESC LIMIT 1",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, "看情況吧", "提醒只在請求裡，不寫進紀錄");
}

#[sqlx::test]
async fn dynamic_turn_adds_no_vague_reminder_once_the_discussion_may_close(pool: PgPool) {
    let ai = FakeAi::with(vec![reply("Why?", first()), reply("Thanks.", batch())]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    says(&app, &a, &id, "I prefer pulling").await;
    assert_ne!(
        snapshot(&pool, &id).await.candidate,
        socrates_chat_backend::argument_registry::Candidate::Exploring
    );
    says(&app, &a, &id, "看情況吧").await;
    // 這一回合會收尾，背景的總結也可能已送出請求，所以取第二次請求（這一回合的回覆），不取最後一次
    let requests = ai.requests.lock().unwrap();
    let last = &requests[1].messages.last().unwrap().content;
    assert!(last.starts_with("看情況吧"), "{last}");
    assert!(!last.contains(VAGUE_NOTE), "{last}");
}

#[sqlx::test]
async fn only_reminded_turns_are_marked_in_the_rules_version(pool: PgPool) {
    let ai = FakeAi::with(vec![
        reply("你會怎麼選？", batch()),
        reply("換個情境呢？", batch()),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), exploring_config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    says(&app, &a, &id, "我覺得應該拉桿，因為能救下比較多人").await;
    says(&app, &a, &id, "看情況吧").await;
    let versions: Vec<String> = sqlx::query_scalar(
        "SELECT rules_version FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    let marked: Vec<bool> = versions
        .iter()
        .map(|v| v.contains("+vague-reply-note"))
        .collect();
    assert_eq!(marked, [false, true], "{versions:?}");
}

#[sqlx::test]
async fn the_rules_version_keeps_every_marker_of_a_turn(pool: PgPool) {
    let structured = |text: &str| {
        let body = json!({"reply":text,"question_type":"reason","exploration":batch()});
        Script::Reply(vec![Box::leak(body.to_string().into_boxed_str())])
    };
    let ai = FakeAi::structured(vec![structured("你會怎麼選？"), structured("換個情境呢？")]);
    let app = test_app_with_config(pool.clone(), ai.clone(), exploring_config());
    let a = seed_local_actors(&pool).await;
    let id = start_conversation(&app, &a).await;
    sqlx::query(
        "UPDATE topics SET guiding_questions=$2
          WHERE id=(SELECT topic_id FROM conversations WHERE id=$1)",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .bind(vec!["你會拉桿嗎？"])
    .execute(&pool)
    .await
    .unwrap();
    says(&app, &a, &id, "我覺得應該拉桿，因為能救下比較多人").await;
    says(&app, &a, &id, "看情況吧").await;
    let versions: Vec<String> = sqlx::query_scalar(
        "SELECT rules_version FROM messages WHERE conversation_id=$1 AND role='ai' ORDER BY seq",
    )
    .bind(id.parse::<Uuid>().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    let base = socrates_chat_backend::exploration_store::LOCAL_RULE_VERSION;
    let stream = socrates_chat_backend::exploration_structured::STREAM_SCHEMA_NAME;
    let opening = socrates_chat_backend::chat::opening::VERSION;
    assert_eq!(
        versions,
        [
            format!("{base}+{stream}+{opening}"),
            format!("{base}+vague-reply-note+{stream}+{opening}"),
        ]
    );
}

//! Local autonomous policy, permissions and observations. Synthetic data only.
mod common;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{argument_registry::Registry, dialogue_scoring::Parameters};
use sqlx::{PgPool, types::Json};
use uuid::Uuid;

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
    c.ai_first_token_timeout = std::time::Duration::from_secs(30);
    c.ai_total_timeout = std::time::Duration::from_secs(45);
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

use socrates_chat_backend::{AppState, exploration_store::repair};
use std::sync::Arc;

struct Fixture {
    app: axum::Router,
    state: AppState,
    actors: Actors,
    ai: Arc<FakeAi>,
    id: String,
}

impl Fixture {
    async fn new(pool: PgPool, scripts: Vec<Script>) -> Self {
        let actors = seed_actors(&test_app(pool.clone())).await;
        let ai = FakeAi::with(scripts);
        let app = test_app_with_config(pool.clone(), ai.clone(), config());
        let state = AppState::new(pool.clone(), config(), Arc::new(FakeIdentity), ai.clone());
        let id = start_conversation(&app, &actors).await;
        sqlx::query("UPDATE exploration_states SET repair_enabled=true WHERE conversation_id=$1")
            .bind(id.parse::<Uuid>().unwrap())
            .execute(&pool)
            .await
            .unwrap();
        Self {
            app,
            state,
            actors,
            ai,
            id,
        }
    }

    async fn say(&self, text: &str) {
        let (_, events) = student_says_events(&self.app, &self.actors, &self.id, text).await;
        let events = events.unwrap();
        assert_eq!(events.last().unwrap().1["ended"], false, "{events:?}");
    }

    async fn tick(&self) -> bool {
        repair::run_one(&self.state).await.unwrap()
    }
}

fn invalid() -> Script {
    let mut b = first();
    b["next_question"]["debt"] = json!("debt:99");
    reply("Why?", b)
}

fn fixed(b: Value) -> &'static str {
    Box::leak(b.to_string().into_boxed_str())
}

#[sqlx::test]
async fn valid_metadata_needs_no_worker_call(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![reply("Why?", first())]).await;
    f.say("I prefer pulling").await;
    assert!(!f.tick().await);
    assert_eq!(snapshot(&pool, &f.id).await.revision, 1);
    assert_eq!(f.ai.request_count(), 1);
}

#[sqlx::test]
async fn in_flight_repair_does_not_block_next_reply_or_accept_stale_references(pool: PgPool) {
    let (release, gate) = tokio::sync::watch::channel(false);
    let mut fresh = batch();
    fresh["current_topic_status"] = json!("open");
    fresh["next_question"] = json!({"text":"What else?","branch":null,"debt":null,
        "opens_topic":true,"pending_label":"other concerns"});
    let f = Fixture::new(
        pool.clone(),
        vec![
            invalid(),
            Script::Gated(
                vec![r#"{"path":"/next_question/debt","value":"debt:0"}"#],
                gate,
            ),
            reply("What else?", first()),
            Script::Reply(vec![fixed(fresh)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    let state = f.state.clone();
    let worker = tokio::spawn(async move { repair::run_one(&state).await.unwrap() });
    wait_until_ai_called(&f.ai, 2).await;
    tokio::time::timeout(std::time::Duration::from_secs(15), f.say("I value choice"))
        .await
        .expect("foreground waited for repair");
    assert!(!f.tick().await, "second worker must not overtake the head");
    assert_eq!(snapshot(&pool, &f.id).await.revision, 0);
    release.send(true).unwrap();
    assert!(worker.await.unwrap());
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(r.revision, 2);
    let original: String = sqlx::query_scalar(
        "SELECT initial_reason FROM exploration_repair_jobs ORDER BY id LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(original, "unknown_target_debt");
    assert_eq!(r.events.len(), 1);
    assert_eq!(r.pending_question.unwrap().text, "What else?");
    let rows: Vec<(i64, bool)> =
        sqlx::query_as("SELECT revision,accepted FROM exploration_evaluations ORDER BY revision")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, vec![(1, true), (2, true)]);
    let requests = f.ai.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(
        requests[2]
            .messages
            .last()
            .unwrap()
            .content
            .contains("LEDGER_DELAYED")
    );
    assert!(requests[3].messages[0].content.contains("Prefer pulling"));
    assert!(!requests[1].messages[0].content.contains("I value choice"));
}

#[sqlx::test]
async fn worker_failure_is_terminal_and_does_not_duplicate_score(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![invalid(), Script::Fail]).await;
    f.say("I prefer pulling").await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 1));
    assert!(r.events.is_empty());
    assert_eq!(f.ai.request_count(), 2);
}

#[sqlx::test]
async fn expired_lease_never_sends_a_second_billed_request(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![invalid()]).await;
    f.say("I prefer pulling").await;
    sqlx::query("UPDATE exploration_repair_jobs SET attempted=true, lease=$1, lease_until=now()-interval '1 hour'")
        .bind(Uuid::new_v4()).execute(&pool).await.unwrap();
    assert!(f.tick().await);
    assert!(!f.tick().await);
    assert_eq!(f.ai.request_count(), 1);
    assert_eq!(snapshot(&pool, &f.id).await.rejected_turns, 1);
}

#[sqlx::test]
async fn ending_while_repair_is_in_flight_discards_the_late_result(pool: PgPool) {
    let (release, gate) = tokio::sync::watch::channel(false);
    let f = Fixture::new(
        pool.clone(),
        vec![
            invalid(),
            Script::Gated(
                vec![r#"{"path":"/next_question/debt","value":"debt:0"}"#],
                gate,
            ),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    let state = f.state.clone();
    let worker = tokio::spawn(async move { repair::run_one(&state).await.unwrap() });
    wait_until_ai_called(&f.ai, 2).await;
    sqlx::query("UPDATE conversations SET status='ended',ended_at=now() WHERE id=$1")
        .bind(f.id.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    release.send(true).unwrap();
    assert!(worker.await.unwrap());
    assert!(!f.tick().await);
    assert_eq!(snapshot(&pool, &f.id).await.revision, 0);
}

#[sqlx::test]
async fn commit_during_live_generation_still_queues_old_snapshot(pool: PgPool) {
    let (release, gate) = tokio::sync::watch::channel(false);
    let f = Arc::new(
        Fixture::new(
            pool.clone(),
            vec![
                invalid(),
                Script::Gated(vec!["Follow up?"], gate),
                Script::Reply(vec![r#"{"path":"/next_question/debt","value":"debt:0"}"#]),
                Script::Fail,
            ],
        )
        .await,
    );
    f.say("I prefer pulling").await;
    let next = f.clone();
    let live = tokio::spawn(async move { next.say("Only sometimes").await });
    wait_until_ai_called(&f.ai, 2).await;
    assert!(f.tick().await);
    assert_eq!(snapshot(&pool, &f.id).await.revision, 1);
    release.send(true).unwrap();
    live.await.unwrap();
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(r.revision, 2);
    assert_eq!(r.rejected_turns, 1);
    assert_eq!(r.pending_question.unwrap().text, "Follow up?");
}

#[sqlx::test]
async fn three_queued_turns_advance_even_when_repairs_fail(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            Script::Reply(vec!["First?"]),
            Script::Reply(vec!["Second?"]),
            Script::Reply(vec!["Third?"]),
            Script::Reply(vec!["not JSON"]),
            Script::Fail,
            Script::Reply(vec![fixed(first())]),
        ],
    )
    .await;
    for text in ["I prefer pulling", "Yes", "I prefer pulling"] {
        f.say(text).await;
    }
    for revision in 1..=3 {
        assert!(f.tick().await);
        assert_eq!(snapshot(&pool, &f.id).await.revision, revision);
    }
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(
        r.rejected_turns, 3,
        "the final repair bound the wrong question"
    );
    assert_eq!(r.pending_question.unwrap().text, "Third?");
    assert_eq!(f.ai.request_count(), 6);
}

#[sqlx::test]
async fn punctuation_is_fixed_without_extra_request(pool: PgPool) {
    let mut b = first();
    b["next_question"]["text"] = json!("Why？");
    let f = Fixture::new(pool.clone(), vec![reply("Why?", b)]).await;
    f.say("I prefer pulling").await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(
        (r.revision, r.rejected_turns, f.ai.request_count()),
        (1, 0, 1)
    );
    assert_eq!(r.pending_question.unwrap().text, "Why?");
    let called: bool = sqlx::query_scalar("SELECT attempted FROM exploration_repair_jobs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!called);
}

#[sqlx::test]
async fn valid_but_unrequested_rewrite_is_rejected(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![invalid(), Script::Reply(vec![fixed(first())])],
    )
    .await;
    f.say("I prefer pulling").await;
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 1));
    assert!(r.events.is_empty());
}

#[sqlx::test]
async fn wrong_question_cannot_create_phantom_debt(pool: PgPool) {
    let mut b = first();
    b["next_question"]["text"] = json!("What does that mean?");
    b["debt_operations"][0]["question"] = json!("What does that mean?");
    let f = Fixture::new(pool.clone(), vec![reply("Are these the same reason?", b)]).await;
    f.say("I prefer pulling").await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(
        (r.revision, r.rejected_turns, f.ai.request_count()),
        (1, 0, 1)
    );
    assert_eq!(r.events.len(), 1);
    assert!(r.debts.is_empty());
    let q = r.pending_question.unwrap();
    assert_eq!(q.text, "Are these the same reason?");
    assert!(q.debt.is_none() && q.branch.is_none());
    let method: String = sqlx::query_scalar(
        "SELECT debug->>'repair_method' FROM exploration_evaluations WHERE conversation_id=$1",
    )
    .bind(f.id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(method, "local_unbound");
}

#[sqlx::test]
async fn conflict_review_preserves_original_without_creating_claim(pool: PgPool) {
    let mut b = first();
    b["debt_operations"][0]["kind"] = json!("CORE_CONTRADICTION");
    b["events"][0]["proposition"] = json!("The student opposes pulling");
    b["branch_operations"][0]["proposition"] = json!("The student opposes pulling");
    let f = Fixture::new(pool.clone(), vec![reply("Why?", b)]).await;
    f.say("I prefer pulling").await;
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(
        (r.revision, r.rejected_turns, f.ai.request_count()),
        (1, 1, 1)
    );
    assert!(r.events.is_empty() && r.branches.is_empty() && r.debts.is_empty());
    let (reason, retained): (String, bool) = sqlx::query_as(
        "SELECT reason,batch IS NOT NULL FROM exploration_evaluations WHERE conversation_id=$1",
    )
    .bind(f.id.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reason, "review_new_conflict_paraphrase");
    assert!(retained);
}

#[sqlx::test]
async fn r392_direct_stop_is_unscored_and_does_not_call_model(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![reply("Why?", first())]).await;
    f.say("I prefer pulling").await;
    let before = snapshot(&pool, &f.id).await;
    let (_, events) = student_says_events(&f.app, &f.actors, &f.id, "請結束討論").await;
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().1["suggest_end"], true);
    assert_eq!(events.last().unwrap().1["ended"], false);
    let after = snapshot(&pool, &f.id).await;
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(
        (
            after.scores.p,
            after.scores.h,
            after.scores.d,
            after.scores.f
        ),
        (
            before.scores.p,
            before.scores.h,
            before.scores.d,
            before.scores.f
        )
    );
    assert_eq!(after.events, before.events);
    assert_eq!(after.debts, before.debts);
    assert_eq!(after.rejected_turns, before.rejected_turns);
    assert!(after.pending_question.is_none());
    assert!(!f.tick().await);
    assert_eq!(f.ai.request_count(), 1);
    let (reason, accepted, empty): (String, bool, bool) = sqlx::query_as(
        "SELECT reason,accepted,evaluation IS NULL FROM exploration_evaluations ORDER BY revision DESC LIMIT 1"
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(
        (reason.as_str(), accepted, empty),
        ("r35_control_unscored", false, true)
    );
}

#[sqlx::test]
async fn r392_direct_stop_behind_repair_does_not_bill_or_reorder(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            invalid(),
            Script::Reply(vec![r#"{"path":"/next_question/debt","value":"debt:0"}"#]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("Please end this discussion.").await;
    assert_eq!(f.ai.request_count(), 1);
    assert_eq!(snapshot(&pool, &f.id).await.revision, 0);
    assert!(f.tick().await);
    let before = snapshot(&pool, &f.id).await;
    assert!(f.tick().await);
    let after = snapshot(&pool, &f.id).await;
    assert_eq!(after.revision, 2);
    assert_eq!(
        (
            after.scores.p,
            after.scores.h,
            after.scores.d,
            after.scores.f
        ),
        (
            before.scores.p,
            before.scores.h,
            before.scores.d,
            before.scores.f
        )
    );
    assert_eq!(after.events, before.events);
    assert!(after.pending_question.is_none());
    assert_eq!(after.rejected_turns, before.rejected_turns);
    assert_eq!(f.ai.request_count(), 2);
    assert!(!f.tick().await);
}

#[sqlx::test]
async fn r392_model_can_stop_despite_incomplete_ledger(pool: PgPool) {
    let mut b = batch();
    b["engagement"] = json!("end");
    b["context_incomplete"] = json!(true);
    b["wrapup_intent"] = json!("closing");
    let f = Fixture::new(pool.clone(), vec![reply("請按結束討論。", b)]).await;
    let (_, events) = student_says_events(&f.app, &f.actors, &f.id, "今天就聊到這吧").await;
    let events = events.unwrap();
    assert_eq!(events.last().unwrap().1["suggest_end"], true);
    assert_eq!(events.last().unwrap().1["ended"], false);
    assert_eq!(f.ai.request_count(), 1);
    assert!(!f.tick().await);
    let marker: String = sqlx::query_scalar(
        "SELECT advance_reason FROM messages WHERE role='ai' AND conversation_id=$1 ORDER BY seq DESC LIMIT 1"
    ).bind(f.id.parse::<Uuid>().unwrap()).fetch_one(&pool).await.unwrap();
    assert_eq!(marker, "R392_AI_STOP");
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(r.rejected_turns, 0);
    assert!(r.pending_question.is_none());
}

#[sqlx::test]
async fn r392_topic_ending_reaches_the_model(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![reply("Why?", first())]).await;
    f.say("I prefer pulling. Should the war end?").await;
    let requests = f.ai.requests.lock().unwrap();
    let note = &requests[0].messages.last().unwrap().content;
    assert!(note.contains("THIS TURN (R3.9.2)"));
    assert!(!note.contains("End your reply with exactly one question"));
}

#[sqlx::test]
async fn r392_blunt_answer_receives_exploration_prompt(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![reply("Why?", first())]).await;
    f.say("不會，關我屁事").await;
    let requests = f.ai.requests.lock().unwrap();
    let note = &requests[0].messages.last().unwrap().content;
    assert!(note.contains("a judgment about the case is an answer"));
    assert!(note.contains("Tone alone never signals an exit"));
}

#[sqlx::test]
async fn editing_first_student_restarts_only_that_ledger(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![reply("Why?", first()), invalid(), reply("Why?", first())],
    )
    .await;
    let id = f.id.parse::<Uuid>().unwrap();
    f.say("I prefer pulling").await;
    assert_eq!(snapshot(&pool, &f.id).await.revision, 1);
    f.say("I prefer pulling again").await;
    let message: Uuid = sqlx::query_scalar(
        "SELECT id FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq LIMIT 1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let last: Uuid = sqlx::query_scalar(
        "SELECT id FROM messages WHERE conversation_id=$1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let res = send(
        &f.app,
        json_req(
            "POST",
            &format!("/api/conversations/{id}/messages/{message}/edit"),
            Some(&f.actors.student),
            Some(json!({"content":"Now I prefer pulling","last_message_id":last})),
        ),
    )
    .await;
    assert_eq!(res.status(), axum::http::StatusCode::OK);
    let events = parse_sse(&text_body(res).await);
    assert_eq!(events.last().unwrap().0, "done");
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(
        (r.revision, r.events.len(), r.debts.len(), r.rejected_turns),
        (1, 1, 1, 0)
    );
    let rows: Vec<i64> =
        sqlx::query_scalar("SELECT revision FROM exploration_evaluations WHERE conversation_id=$1")
            .bind(id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, vec![1]);
}

async fn edit(f: &Fixture, pool: &PgPool, turn: i64, text: &str) {
    let id = f.id.parse::<Uuid>().unwrap();
    let message: Uuid = sqlx::query_scalar(
        "SELECT id FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq OFFSET $2 LIMIT 1",
    )
    .bind(id)
    .bind(turn - 1)
    .fetch_one(pool)
    .await
    .unwrap();
    let last: Uuid = sqlx::query_scalar(
        "SELECT id FROM messages WHERE conversation_id=$1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap();
    let res = send(
        &f.app,
        json_req(
            "POST",
            &format!("/api/conversations/{id}/messages/{message}/edit"),
            Some(&f.actors.student),
            Some(json!({"content":text,"last_message_id":last})),
        ),
    )
    .await;
    assert_eq!(res.status(), axum::http::StatusCode::OK);
    let events = parse_sse(&text_body(res).await);
    assert_eq!(events.last().unwrap().0, "done", "{events:?}");
}

/// A reason on the first line, quoting `text`, followed by the question `ask`.
fn reason(text: &str, ask: &str) -> Script {
    let mut b = batch();
    b["events"] = json!([{"branch":"B1","kind":"NEW_REASON","proposition":text,"evidence":text,"previous_question_id":null}]);
    b["progress_class"] = json!("NEW_REASON");
    b["current_topic_status"] = json!("open");
    b["next_question"] =
        json!({"text":ask,"branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
    reply(ask, b)
}

fn facts(r: &Registry) -> Vec<&str> {
    r.events.iter().map(|e| e.proposition.as_str()).collect()
}

#[sqlx::test]
async fn editing_a_later_turn_restores_the_ledger_before_it(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            reason("equal rules", "Always?"),
            reason("mercy", "Mercy for whom?"),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    let before = snapshot(&pool, &f.id).await;
    f.say("fairness").await;
    f.say("equal rules").await;
    assert_eq!(snapshot(&pool, &f.id).await.revision, 3);
    edit(&f, &pool, 2, "mercy").await;
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(facts(&r), ["Prefer pulling", "mercy"]);
    assert_eq!(r.events[0], before.events[0]);
    assert_eq!(r.pending_question.unwrap().text, "Mercy for whom?");
    let rows: Vec<i64> =
        sqlx::query_scalar("SELECT revision FROM exploration_evaluations ORDER BY revision")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows, [1, 2]);
}

#[sqlx::test]
async fn editing_the_latest_turn_does_not_score_it_twice(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            reason("mercy", "Mercy for whom?"),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("fairness").await;
    edit(&f, &pool, 2, "mercy").await;
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(facts(&r), ["Prefer pulling", "mercy"]);
}

#[sqlx::test]
async fn editing_after_a_queued_turn_keeps_that_repair(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            invalid(),
            Script::Reply(vec!["Second?"]),
            Script::Reply(vec!["Edited?"]),
            Script::Reply(vec![r#"{"path":"/next_question/debt","value":"debt:0"}"#]),
            Script::Fail,
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("Yes").await;
    edit(&f, &pool, 2, "No").await;
    assert_eq!(snapshot(&pool, &f.id).await.revision, 0);
    assert!(f.tick().await);
    assert_eq!(
        facts(&snapshot(&pool, &f.id).await),
        ["Prefer pulling"],
        "the first turn is still repaired"
    );
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(r.revision, 2);
    assert_eq!(r.pending_question.unwrap().text, "Edited?");
}

#[sqlx::test]
async fn editing_a_turn_saved_without_a_snapshot_keeps_no_deleted_fact(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            Script::Reply(vec!["Edited?"]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("fairness").await;
    sqlx::query("UPDATE exploration_evaluations SET state_after=NULL")
        .execute(&pool)
        .await
        .unwrap();
    edit(&f, &pool, 2, "mercy").await;
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(r.revision, 1);
    assert!(r.partial && r.events.is_empty() && r.pending_question.is_none());
}

/// Production runs dynamic conversations without the background repair.
async fn without_repair(pool: &PgPool, scripts: Vec<Script>) -> Fixture {
    let f = Fixture::new(pool.clone(), scripts).await;
    sqlx::query("UPDATE exploration_states SET repair_enabled=false WHERE conversation_id=$1")
        .bind(f.id.parse::<Uuid>().unwrap())
        .execute(pool)
        .await
        .unwrap();
    f
}

#[sqlx::test]
async fn editing_without_repair_also_restores_the_ledger(pool: PgPool) {
    let f = without_repair(
        &pool,
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            reason("equal rules", "Always?"),
            reason("mercy", "Mercy for whom?"),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("fairness").await;
    f.say("equal rules").await;
    assert_eq!(snapshot(&pool, &f.id).await.revision, 3);
    edit(&f, &pool, 2, "mercy").await;
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(facts(&r), ["Prefer pulling", "mercy"]);
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.pending_question.unwrap().text, "Mercy for whom?");
}

#[sqlx::test]
async fn editing_the_latest_message_without_repair_records_the_new_text(pool: PgPool) {
    let f = without_repair(
        &pool,
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            reason("mercy", "Mercy for whom?"),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("fairness").await;
    edit(&f, &pool, 2, "mercy").await;
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(facts(&r), ["Prefer pulling", "mercy"]);
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
}

/// Conversations that were already running have no snapshots yet.
#[sqlx::test]
async fn editing_without_repair_or_a_snapshot_keeps_no_deleted_fact(pool: PgPool) {
    let f = without_repair(
        &pool,
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            Script::Reply(vec!["Edited?"]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("fairness").await;
    sqlx::query("UPDATE exploration_evaluations SET state_after=NULL")
        .execute(&pool)
        .await
        .unwrap();
    edit(&f, &pool, 2, "mercy").await;
    let r = snapshot(&pool, &f.id).await;
    assert!(r.partial && r.events.is_empty() && r.debts.is_empty());
}

#[sqlx::test]
async fn editing_the_first_message_without_repair_starts_an_empty_ledger(pool: PgPool) {
    let f = without_repair(
        &pool,
        vec![
            reply("Why?", first()),
            reason("fairness", "What is fair?"),
            Script::Reply(vec!["Edited?"]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("fairness").await;
    edit(&f, &pool, 1, "I am not sure").await;
    let r = snapshot(&pool, &f.id).await;
    assert!(r.events.is_empty(), "{:?}", facts(&r));
    assert!(r.branches.is_empty() && r.debts.is_empty());
}

/// The reply only restates the student, but the metadata describes a question.
async fn describes_an_unasked_question(pool: &PgPool, repair: Script) -> (Fixture, Value) {
    let mut b = first();
    // 沒有問號：伺服器不會把這句接在回覆後面
    b["next_question"]["text"] = json!("Why you prefer it");
    b["debt_operations"][0]["critical"] = json!(false);
    for field in ["schema_version", "progress_class", "major_change"] {
        b.as_object_mut().unwrap().remove(field);
    }
    let live = reply("You prefer pulling.", b.clone());
    let f = Fixture::new(pool.clone(), vec![live, repair]).await;
    f.say("I prefer pulling").await;
    assert_eq!(first_reason(pool).await, "question_reply_mismatch");
    (f, b)
}

#[sqlx::test]
async fn a_question_nobody_asked_is_judged_in_the_background(pool: PgPool) {
    let mut none = first();
    none["debt_operations"] = json!([]);
    none["next_question"] = Value::Null;
    let (f, _) = describes_an_unasked_question(&pool, Script::Reply(vec![fixed(none)])).await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert_eq!((r.events.len(), r.debts.len()), (1, 0));
    assert!(r.pending_question.is_none());
}

async fn keeps_the_evidence(pool: PgPool, repair: Script) {
    let (f, _) = describes_an_unasked_question(&pool, repair).await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert_eq!((r.events.len(), r.debts.len()), (1, 0));
    assert!(r.pending_question.is_none());
    let debug: Value =
        sqlx::query_scalar("SELECT debug FROM exploration_evaluations WHERE conversation_id=$1")
            .bind(f.id.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(debug["ledger_version"], "R3.24");
    assert_eq!(debug["repair_method"], "question_unconfirmed");
    assert_eq!(f.ai.request_count(), 2);
}

#[sqlx::test]
async fn no_answer_about_the_question_keeps_the_student_evidence(pool: PgPool) {
    keeps_the_evidence(pool, Script::Fail).await;
}

#[sqlx::test]
async fn an_invalid_answer_about_the_question_keeps_the_student_evidence(pool: PgPool) {
    let mut wrong = first();
    wrong["events"][0]["evidence"] = json!("never said");
    keeps_the_evidence(pool, Script::Reply(vec![fixed(wrong)])).await;
}

async fn left_out_request(pool: PgPool, usable: bool, pending: Option<&str>) {
    let mut live = first();
    live["debt_operations"] = json!([]);
    live["next_question"] = Value::Null;
    let mut asked = live.clone();
    asked["next_question"] = json!({"text":"Give me an example.","branch":"a","debt":null,
            "opens_topic":false,"pending_label":null});
    let repair = if usable {
        Script::Reply(vec![fixed(asked)])
    } else {
        Script::Fail
    };
    let f = Fixture::new(
        pool.clone(),
        vec![reply("I see. Give me an example.", live), repair],
    )
    .await;
    f.say("I prefer pulling").await;
    assert_eq!(first_reason(&pool).await, "unrecorded_request");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns, r.events.len()), (1, 0, 1));
    assert_eq!(r.pending_question.map(|q| q.text).as_deref(), pending);
}

#[sqlx::test]
async fn a_request_the_metadata_left_out_is_recorded(pool: PgPool) {
    left_out_request(pool, true, Some("Give me an example.")).await;
}

#[sqlx::test]
async fn a_left_out_request_nobody_confirms_costs_no_evidence(pool: PgPool) {
    left_out_request(pool, false, None).await;
}

/// One NEW_REASON on the first line with the given quote, as a background rebuild returns it.
fn rebuilt(quote: &str) -> Value {
    let mut b = batch();
    b["events"] = json!([{"branch":"B1","kind":"NEW_REASON","proposition":quote,"evidence":quote}]);
    b["progress_class"] = json!("NEW_REASON");
    b
}

/// 只有問題對不上時，重記少了原本對的回答，不能把它洗掉。
async fn only_the_question_was_wrong(pool: &PgPool, second: Value) -> Registry {
    let mut live = rebuilt("others get hurt");
    live["events"].as_array_mut().unwrap().push(
        json!({"branch":"B1","kind":"NEW_REASON","proposition":"Nobody asked","evidence":"nobody asked"}),
    );
    live["next_question"] = json!({"text":"About them","branch":"B1","debt":null,
        "opens_topic":false,"pending_label":null});
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see. Give me an example.", live),
            Script::Reply(vec![fixed(second)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("others get hurt and nobody asked").await;
    assert_eq!(first_reason(pool).await, "question_reply_mismatch");
    assert!(f.tick().await);
    let r = snapshot(pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    r
}

const BOTH: [&str; 3] = ["Prefer pulling", "others get hurt", "Nobody asked"];

#[sqlx::test]
async fn a_second_recording_without_evidence_does_not_take_the_answer_back(pool: PgPool) {
    let mut nothing = batch();
    nothing["student_added"] = json!("nothing_new");
    let r = only_the_question_was_wrong(&pool, nothing).await;
    assert_eq!(facts(&r), BOTH);
    assert!(r.pending_question.is_none());
}

#[sqlx::test]
async fn a_second_recording_with_less_evidence_gives_only_its_question(pool: PgPool) {
    let mut less = rebuilt("others get hurt");
    less["next_question"] = json!({"text":"Give me an example.","branch":"B1","debt":null,
        "opens_topic":false,"pending_label":null});
    let r = only_the_question_was_wrong(&pool, less).await;
    assert_eq!(facts(&r), BOTH);
    assert_eq!(r.pending_question.unwrap().text, "Give me an example.");
}

#[sqlx::test]
async fn a_second_recording_with_all_the_evidence_is_used(pool: PgPool) {
    let mut all = rebuilt("others get hurt and nobody asked");
    all["events"][0]["evidence"] = json!("others get hurt");
    all["events"][0]["proposition"] = json!("Harm to others counts");
    all["events"].as_array_mut().unwrap().push(
        json!({"branch":"B1","kind":"NEW_REASON","proposition":"Nobody asked","evidence":"and nobody asked"}),
    );
    let r = only_the_question_was_wrong(&pool, all).await;
    assert_eq!(
        facts(&r),
        ["Prefer pulling", "Harm to others counts", "Nobody asked"]
    );
}

async fn quotes_an_earlier_message(pool: &PgPool, repair: Script) -> Fixture {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("You fear harm.", rebuilt("prefer pulling")),
            repair,
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("whether others get hurt").await;
    f
}

#[sqlx::test]
async fn quoting_an_earlier_message_is_recorded_again_from_this_one(pool: PgPool) {
    let answer = rebuilt("others get hurt");
    let f = quotes_an_earlier_message(&pool, Script::Reply(vec![fixed(answer)])).await;
    let reason: String = sqlx::query_scalar("SELECT initial_reason FROM exploration_repair_jobs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(reason, "evidence_from_earlier_message");
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(facts(&r), ["Prefer pulling", "others get hurt"]);
    let requests = f.ai.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    let input: Value = serde_json::from_str(&requests[2].messages[0].content).unwrap();
    assert!(input["rejected"].is_null(), "the wrong quote is not shown");
}

#[sqlx::test]
async fn an_earlier_quote_is_never_credited_even_after_a_repair(pool: PgPool) {
    let answer = rebuilt("prefer pulling");
    let f = quotes_an_earlier_message(&pool, Script::Reply(vec![fixed(answer)])).await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 1));
    assert_eq!(facts(&r), ["Prefer pulling"]);
}

#[sqlx::test]
async fn invented_evidence_is_still_rejected_without_a_repair(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see.", rebuilt("the law says so")),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("whether others get hurt").await;
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 1));
    assert_eq!(f.ai.request_count(), 2);
}

async fn first_reason(pool: &PgPool) -> String {
    sqlx::query_scalar("SELECT initial_reason FROM exploration_repair_jobs ORDER BY id LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The student adds an exception. The recorded claim is replaced by the exception alone.
fn exception(op: &str, claim: &str, invalidate: Value) -> Value {
    let mut b = rebuilt("accidents are fine");
    b["branch_operations"] = json!([{"op":op,"branch":"B1","proposition":claim,
        "label":"Preference","evidence":"accidents are fine"}]);
    if op == "REVISE" {
        b["branch_operations"][0]["invalidate_events"] = invalidate;
    }
    b
}

async fn adds_an_exception(pool: &PgPool, live: Value, repair: Value) -> Fixture {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see.", live),
            Script::Reply(vec![fixed(repair)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("accidents are fine").await;
    f
}

#[sqlx::test]
async fn an_exception_does_not_replace_the_claim_unseen(pool: PgPool) {
    let f = adds_an_exception(
        &pool,
        exception("UPDATE", "Accidents are fine", json!(null)),
        exception("REVISE", "Accidents are fine", json!(["E1"])),
    )
    .await;
    assert_eq!(first_reason(&pool).await, "claim_changed_without_view");
    assert_eq!(
        snapshot(&pool, &f.id).await.branches[0].proposition,
        "Prefer pulling"
    );
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
    assert!(r.events.iter().all(|e| e.active));
    assert_eq!(facts(&r), ["Prefer pulling", "accidents are fine"]);
    let requests = f.ai.requests.lock().unwrap();
    let input: Value = serde_json::from_str(&requests[2].messages[0].content).unwrap();
    assert_eq!(input["LEDGER"]["lines"][0]["claim"], "Prefer pulling");
    assert!(input["rejected"].is_null());
}

#[sqlx::test]
async fn a_rebuild_may_not_overwrite_the_claim_either(pool: PgPool) {
    let overwrite = exception("UPDATE", "Accidents are fine", json!(null));
    let f = adds_an_exception(&pool, overwrite.clone(), overwrite).await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
    assert_eq!(facts(&r), ["Prefer pulling", "accidents are fine"]);
}

#[sqlx::test]
async fn taking_back_an_unknown_event_is_recorded_again(pool: PgPool) {
    let f = adds_an_exception(
        &pool,
        exception("REVISE", "Prefer pulling", json!(["E8"])),
        exception("REVISE", "Prefer pulling", json!(["E1"])),
    )
    .await;
    assert_eq!(first_reason(&pool).await, "claim_changed_without_view");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert!(r.events[0].active);
}

#[sqlx::test]
async fn one_quote_for_two_facts_is_recorded_again(pool: PgPool) {
    let mut two = rebuilt("accidents are fine");
    let mut other = two["events"][0].clone();
    other["proposition"] = json!("Intent matters");
    two["events"].as_array_mut().unwrap().push(other);
    let f = adds_an_exception(&pool, two, rebuilt("accidents are fine")).await;
    assert_eq!(first_reason(&pool).await, "duplicate_evidence");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(facts(&r), ["Prefer pulling", "accidents are fine"]);
}

#[sqlx::test]
async fn a_short_answer_with_a_borrowed_negation_is_recorded_again(pool: PgPool) {
    let ask = "If not reporting hurts them, would you report?";
    let mut b = first();
    b["next_question"]["text"] = json!(ask);
    let mut meaning = rebuilt("yes");
    meaning["events"][0]["proposition"] = json!("Would report even if it hurts");
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply(ask, b),
            reply("I see.", rebuilt("yes not reporting")),
            Script::Reply(vec![fixed(meaning)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("yes").await;
    assert_eq!(first_reason(&pool).await, "evidence_from_earlier_message");
    assert!(f.tick().await);
    assert_eq!(
        facts(&snapshot(&pool, &f.id).await),
        ["Prefer pulling", "Would report even if it hurts"]
    );
}

#[sqlx::test]
async fn a_request_without_a_question_mark_stays_pending(pool: PgPool) {
    let mut asked = first();
    asked["next_question"]["text"] = json!("Give me an example.");
    let mut described = first();
    described["next_question"]["text"] = json!("Which example?");
    described["debt_operations"][0]["critical"] = json!(false);
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Give me an example.", described),
            Script::Reply(vec![fixed(asked)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert_eq!(r.pending_question.unwrap().text, "Give me an example.");
}

/// The first turn as `first`, with another position.
fn edited_first() -> Script {
    let mut b = first();
    b["branch_operations"][0]["proposition"] = json!("Prefer waiting");
    b["events"][0]["proposition"] = json!("Prefer waiting");
    reply("Why?", b)
}

async fn edit_first_turn_during_repair(pool: &PgPool, mut before: Vec<Script>, texts: &[&str]) {
    let (release, gate) = tokio::sync::watch::channel(false);
    let late = Box::leak(first().to_string().into_boxed_str());
    before.extend([Script::Gated(vec![late], gate), edited_first()]);
    let calls = before.len();
    let f = Fixture::new(pool.clone(), before).await;
    for text in texts {
        f.say(text).await;
    }
    let state = f.state.clone();
    let worker = tokio::spawn(async move { repair::run_one(&state).await.unwrap() });
    wait_until_ai_called(&f.ai, calls - 1).await;
    edit(&f, pool, 1, "I prefer waiting").await;
    let after_edit = snapshot(pool, &f.id).await;
    release.send(true).unwrap();
    assert!(worker.await.unwrap());
    assert!(!f.tick().await);
    let r = snapshot(pool, &f.id).await;
    assert_eq!(r, after_edit, "the late result changed the ledger");
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert_eq!(facts(&r), ["Prefer waiting"]);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM exploration_evaluations")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test]
async fn editing_the_turn_being_repaired_discards_the_late_result(pool: PgPool) {
    let broken = Script::Reply(vec!["Why?"]);
    edit_first_turn_during_repair(&pool, vec![broken], &["I prefer pulling"]).await;
}

#[sqlx::test]
async fn editing_an_earlier_turn_discards_a_repair_in_flight(pool: PgPool) {
    let scripts = vec![
        reply("Why?", first()),
        reply("You fear harm.", rebuilt("prefer pulling")),
    ];
    let texts = ["I prefer pulling", "whether others get hurt"];
    edit_first_turn_during_repair(&pool, scripts, &texts).await;
}

/// 帳本數據要能分辨是哪一版對話風格產生的；和帳本版本分開記。
#[sqlx::test]
async fn evaluations_record_which_dialogue_style_was_used(pool: PgPool) {
    let f = Fixture::new(pool.clone(), vec![reply("Why?", first())]).await;
    f.say("I prefer pulling").await;
    let debug: Value = sqlx::query_scalar("SELECT debug FROM exploration_evaluations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(debug["dialogue_policy"], "G6.10.1");
    assert!(debug["ledger_version"].is_string());
}

#[sqlx::test]
async fn a_field_patch_may_not_overwrite_the_claim(pool: PgPool) {
    let mut unknown = exception("REVISE", "Accidents are fine", json!([]));
    unknown["branch_operations"][0]["branch"] = json!("B9");
    let f = adds_an_exception(&pool, unknown, rebuilt("accidents are fine")).await;
    assert_eq!(first_reason(&pool).await, "claim_changed_without_view");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
    let requests = f.ai.requests.lock().unwrap();
    assert!(
        !requests[2].messages[0].content.contains("allowed_paths"),
        "one field cannot make an unseen claim safe"
    );
}

#[sqlx::test]
async fn an_unknown_event_is_rebuilt_even_next_to_a_supporting_event(pool: PgPool) {
    let mut live = exception("REVISE", "Prefer pulling", json!(["E8"]));
    live["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"accidents are fine",
        "supporting_event":"event:0","resolution_reason":"a reason"}]);
    let f = adds_an_exception(&pool, live, rebuilt("accidents are fine")).await;
    assert_eq!(first_reason(&pool).await, "claim_changed_without_view");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
}

/// The student speaks about something else, on a new line, and the pending debt is closed.
fn answers_elsewhere() -> Value {
    let mut b = rebuilt("intent decides punishment");
    b["branch_operations"] = json!([{"op":"ADD","reference":"NEW1","proposition":"Intent decides punishment",
        "label":"Punishment","evidence":"intent decides punishment","supersedes":null}]);
    b["events"][0]["branch"] = json!("NEW1");
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":"D1","evidence":"not sure yet"}]);
    b
}

#[sqlx::test]
async fn an_answer_on_a_new_line_is_recorded_again_not_moved(pool: PgPool) {
    let mut again = answers_elsewhere();
    again["events"][0]["kind"] = json!("CORE_CLAIM");
    again["debt_operations"] = json!([]);
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see.", answers_elsewhere()),
            Script::Reply(vec![fixed(again)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("not sure yet, but intent decides punishment").await;
    assert_eq!(first_reason(&pool).await, "answer_on_another_line");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.debts[0].status, "open");
    assert_eq!(r.events[1].branch, r.branches[1].id);
}

/// Each reason for recording a turn again costs one call, even when the second attempt fails.
async fn fails_twice(pool: PgPool, bad: Value) {
    let f = adds_an_exception(&pool, bad.clone(), bad).await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 1));
    assert_eq!(facts(&r), ["Prefer pulling"]);
    assert_eq!(f.ai.request_count(), 3);
}

#[sqlx::test]
async fn one_quote_for_two_facts_twice_is_final(pool: PgPool) {
    let mut two = rebuilt("accidents are fine");
    let mut other = two["events"][0].clone();
    other["proposition"] = json!("Intent matters");
    two["events"].as_array_mut().unwrap().push(other);
    fails_twice(pool, two).await;
}

#[sqlx::test]
async fn taking_back_an_unknown_event_twice_keeps_only_the_statement(pool: PgPool) {
    let bad = exception("REVISE", "Prefer pulling", json!(["E8"]));
    let f = adds_an_exception(&pool, bad.clone(), bad).await;
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(facts(&r), ["Prefer pulling", "accidents are fine"]);
    assert!(r.events.iter().all(|e| e.active));
    assert_eq!(f.ai.request_count(), 3);
}

/// Without a usable second recording the first one counts, minus the change of the claim.
#[sqlx::test]
async fn a_failed_rebuild_keeps_the_statement_and_the_claim(pool: PgPool) {
    let live = exception("REVISE", "Accidents are fine", json!(["E1"]));
    let f = Fixture::new(
        pool.clone(),
        vec![reply("Why?", first()), reply("I see.", live), Script::Fail],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("accidents are fine").await;
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
    assert_eq!(facts(&r), ["Prefer pulling", "accidents are fine"]);
}

/// R3 會換掉整份系統提示與每回合狀態；開場白和第一回合的提醒要在那之後才附上。
#[sqlx::test]
async fn the_opening_question_survives_the_managed_prompt(pool: PgPool) {
    use socrates_chat_backend::chat::opening;
    let f = Fixture::new(
        pool.clone(),
        vec![reply("Why?", first()), reply("Noted.", batch())],
    )
    .await;
    sqlx::query("UPDATE topics SET guiding_questions=$1")
        .bind(vec!["Would you pull the lever?".to_owned()])
        .execute(&pool)
        .await
        .unwrap();
    f.say("I prefer pulling").await;
    f.say("It saves more people").await;
    let requests = f.ai.requests.lock().unwrap();
    for request in requests.iter() {
        assert!(request.system.starts_with("R3.9.2 transcript-first"));
        assert!(request.system.contains("Would you pull the lever?"));
    }
    let last = |i: usize| requests[i].messages.last().unwrap().content.as_str();
    assert!(last(0).contains("THIS TURN (R3.9.2)"));
    assert!(last(0).contains(opening::FIRST_ANSWER_REMINDER));
    for i in [0, 1] {
        assert!(last(i).contains(r#""opening_question":"Would you pull the lever?""#));
    }
    assert!(!last(1).contains(opening::FIRST_ANSWER_REMINDER));
}

/// 「前者」 only means something next to the options it chooses from.
#[sqlx::test]
async fn a_rebuild_sees_the_options_a_short_answer_refers_to(pool: PgPool) {
    let options = "Is it that harm matters, or that rules matter? Which is closer?";
    let mut asked = first();
    asked["next_question"]["text"] = json!("Which is closer?");
    let mut chosen = rebuilt("the former");
    chosen["events"][0]["proposition"] = json!("Harm matters");
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply(options, asked),
            reply("I see.", rebuilt("prefer pulling")),
            Script::Reply(vec![fixed(chosen)]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("the former").await;
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(facts(&r), ["Prefer pulling", "Harm matters"]);
    assert_eq!(r.events[1].evidence, "the former");
    let requests = f.ai.requests.lock().unwrap();
    let input: Value = serde_json::from_str(&requests[2].messages[0].content).unwrap();
    assert_eq!(input["previous_reply"], options);
}

/// 第一句之前沒有 AI 訊息；背景重記要拿到畫面上的開場白，才知道短回答在回答什麼。
#[sqlx::test]
async fn a_rebuild_of_the_first_turn_sees_the_opening_question(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            Script::Reply(vec!["Why?"]),
            Script::Reply(vec![fixed(first())]),
        ],
    )
    .await;
    sqlx::query("UPDATE topics SET guiding_questions=$1")
        .bind(vec!["Would you pull the lever?".to_owned()])
        .execute(&pool)
        .await
        .unwrap();
    f.say("I prefer pulling").await;
    assert!(f.tick().await);
    let requests = f.ai.requests.lock().unwrap();
    let input: Value = serde_json::from_str(&requests[1].messages[0].content).unwrap();
    assert_eq!(input["previous_reply"], "Would you pull the lever?");
}

/// 問過的問題每回合列在學生訊息後面，AI 才比較得出是不是又問了同一件事。
#[sqlx::test]
async fn questions_already_asked_are_listed_for_the_next_turn(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("You prefer pulling.\n\nWhy?", first()),
            reply("Noted.", batch()),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("It saves more people").await;
    let requests = f.ai.requests.lock().unwrap();
    let last = |i: usize| requests[i].messages.last().unwrap().content.as_str();
    assert!(!last(0).contains("ALREADY ASKED"));
    assert!(last(1).contains("ALREADY ASKED"));
    assert!(
        last(1)
            .contains(r#"[{"you":"You prefer pulling. Why?","student":"It saves more people"}]"#)
    );
}

#[sqlx::test]
async fn an_exception_does_not_supersede_the_claim_unseen(pool: PgPool) {
    let mut replaces = rebuilt("accidents are fine");
    replaces["events"][0]["branch"] = json!("NEW1");
    replaces["events"][0]["kind"] = json!("CORE_CLAIM");
    replaces["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    replaces["branch_operations"] = json!([{"op":"ADD","reference":"NEW1","proposition":"Accidents are fine",
        "label":"Exception","evidence":"accidents are fine","supersedes":"B1"}]);
    let whole = "Prefer pulling, except by accident";
    let f = adds_an_exception(&pool, replaces, exception("RETRACT", whole, json!([]))).await;
    assert_eq!(first_reason(&pool).await, "claim_changed_without_view");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(r.branches.len(), 1);
    assert_eq!(r.branches[0].status, "active");
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
}

#[sqlx::test]
async fn a_line_without_a_claim_is_recorded_again(pool: PgPool) {
    let mut b = first();
    b["branch_operations"].as_array_mut().unwrap().push(
        json!({"op":"ADD","reference":"b","proposition":"Pulling is kind","label":"Reason","evidence":"pulling"}),
    );
    let f = Fixture::new(
        pool.clone(),
        vec![reply("Why?", b), Script::Reply(vec![fixed(first())])],
    )
    .await;
    f.say("I prefer pulling").await;
    assert_eq!(first_reason(&pool).await, "branch_without_student_claim");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert_eq!(facts(&r), ["Prefer pulling"]);
}

/// The student answers "no" to a question about one case.
async fn answers_no(pool: &PgPool, live: &str, again: &str) -> Registry {
    let answer = |proposition: &str| {
        let mut b = rebuilt("no");
        b["events"][0]["proposition"] = json!(proposition);
        b
    };
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see.", answer(live)),
            Script::Reply(vec![fixed(answer(again))]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("no").await;
    assert_eq!(first_reason(pool).await, "proposition_without_content");
    assert!(f.tick().await);
    assert!(!f.tick().await);
    snapshot(pool, &f.id).await
}

#[sqlx::test]
async fn a_bare_answer_is_recorded_again_with_its_meaning(pool: PgPool) {
    let r = answers_no(&pool, "no", "Pulling for convenience is wrong").await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(
        facts(&r),
        ["Prefer pulling", "Pulling for convenience is wrong"]
    );
}

#[sqlx::test]
async fn a_bare_answer_earns_nothing(pool: PgPool) {
    let r = answers_no(&pool, "No.", "no").await;
    assert_eq!((r.revision, r.rejected_turns), (2, 1));
    assert_eq!(facts(&r), ["Prefer pulling"]);
}

/// The question in the metadata leaves out half of the one that was asked, and names the debt
/// it opens "D1" instead of "debt:0".
#[sqlx::test]
async fn a_shortened_question_never_costs_what_the_student_said(pool: PgPool) {
    let mut b = first();
    b["next_question"]["text"] = json!("One is forced. Is it the same?");
    b["next_question"]["debt"] = json!("D1");
    b["debt_operations"][0]["question"] = json!("One is forced. Is it the same?");
    b["debt_operations"][0]["critical"] = json!(true);
    let asked = "One is forced, the other is not. Is it the same?";
    let f = Fixture::new(pool.clone(), vec![reply(asked, b)]).await;
    f.say("I prefer pulling").await;
    assert_eq!(first_reason(&pool).await, "question_reply_mismatch");
    assert!(f.tick().await);
    assert!(!f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!(
        (r.revision, r.rejected_turns, f.ai.request_count()),
        (1, 0, 1)
    );
    assert_eq!(facts(&r), ["Prefer pulling"]);
    assert!(r.debts.is_empty());
    assert_eq!(r.pending_question.unwrap().text, asked);
}

/// Only words of the student that take a position back may change it.
async fn changes_position(pool: &PgPool, taken_back: Value, kind: &str) -> Registry {
    let mut b = exception("REVISE", "Accidents are fine", json!(["E1"]));
    b["events"][0]["kind"] = json!(kind);
    b["taken_back"] = taken_back;
    let live = exception("UPDATE", "Accidents are fine", json!(null));
    let f = adds_an_exception(pool, live, b).await;
    assert!(f.tick().await);
    let r = snapshot(pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    r
}

#[sqlx::test]
async fn a_position_the_student_takes_back_is_changed(pool: PgPool) {
    let r = changes_position(&pool, json!("accidents are fine"), "CORE_CLAIM").await;
    assert_eq!(r.branches[0].proposition, "Accidents are fine");
    assert!(!r.events[0].active);
}

#[sqlx::test]
async fn taking_back_needs_the_words_of_the_student(pool: PgPool) {
    let r = changes_position(&pool, json!("I changed my mind"), "CORE_CLAIM").await;
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
    assert!(r.events[0].active);
}

#[sqlx::test]
async fn a_new_reason_takes_nothing_back(pool: PgPool) {
    let r = changes_position(&pool, json!("accidents are fine"), "NEW_REASON").await;
    assert_eq!(r.branches[0].proposition, "Prefer pulling");
    assert!(r.events[0].active);
}

/// 實測 2026-12-28：被問「你會寫python嗎」就說會，接著真的寫了程式。模型先判斷離題，
/// 程式就不顯示它的回覆，改問回原本的問題，這一來一往也不進後面的對話紀錄。
#[sqlx::test]
async fn an_off_topic_request_is_answered_by_the_server(pool: PgPool) {
    let turn = |subject: &str, text: &str, b: Value| {
        let whole = json!({"student_is_about":subject,"reply":text,"question_type":"reason","exploration":b});
        let whole: &'static str = Box::leak(whole.to_string().into_boxed_str());
        // 欄位值切在中間，確認要收完整才判斷
        let (head, tail) = whole.split_at(25);
        Script::Reply(vec![head, tail])
    };
    let mut asked = first();
    asked["next_question"]["text"] = json!("為什麼拉桿？");
    let actors = seed_actors(&test_app(pool.clone())).await;
    let ai = FakeAi::structured(vec![
        turn(
            "discussion",
            "你說你比較想拉桿，我想先聽聽看你自己的理由，再用一個例子一起想想看（\"something_else\"）。\n\n為什麼拉桿？",
            asked,
        ),
        turn("something_else", "Sure! print(1)", batch()),
        turn("discussion", "我懂了。", batch()),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), config());
    let id = start_conversation(&app, &actors).await;
    sqlx::query("UPDATE exploration_states SET repair_enabled=true WHERE conversation_id=$1")
        .bind(id.parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let mut shown = Vec::new();
    for text in [
        "I prefer pulling",
        "Can you write python?",
        "It saves more people",
    ] {
        let events = student_says_events(&app, &actors, &id, text)
            .await
            .1
            .unwrap();
        assert_eq!(events.last().unwrap().0, "done", "{events:?}");
        let deltas = events.iter().filter(|(name, _)| name == "delta");
        shown.push(
            deltas
                .map(|(_, d)| d["text"].as_str().unwrap())
                .collect::<String>(),
        );
    }
    assert!(shown[0].starts_with("你說"));
    assert_eq!(
        shown[1],
        "這個我在這裡幫不上忙，我們回到剛才的討論。\n\n為什麼拉桿？"
    );
    assert_eq!(shown[2], "我懂了。");
    let requests = ai.requests.lock().unwrap();
    let last: String = requests[2]
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert!(!last.contains("python") && !last.contains("print(1)"));
    assert!(
        last.contains("LEDGER (recording only"),
        "ledger must stay usable"
    );
    let schema = &ai.schemas.lock().unwrap()[0].schema;
    let fields: Vec<_> = schema["properties"].as_object().unwrap().keys().collect();
    assert_eq!(
        fields[..4],
        [
            "student_is_about",
            "cannot_both_hold",
            "question_finds_out",
            "reply"
        ]
    );
    assert_eq!(schema["required"][0], "student_is_about");
}

/// The texts a reply was written with are recorded next to its evaluation.
#[sqlx::test]
async fn every_evaluation_names_the_prompt_files_it_used(pool: PgPool) {
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see.", rebuilt("no")),
            Script::Reply(vec![fixed(rebuilt("no"))]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("no").await;
    assert!(f.tick().await);
    let rows: Vec<Value> =
        sqlx::query_scalar("SELECT debug FROM exploration_evaluations ORDER BY revision")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["prompt_files"].as_object().unwrap().len(), 7);
    assert_eq!(rows[0]["prompt_files"], rows[1]["repair_prompt_files"]);
    assert!(
        !rows[0]["dialogue_policy"]
            .as_str()
            .unwrap()
            .starts_with("trial")
    );
    let version: String =
        sqlx::query_scalar("SELECT rules_version FROM messages WHERE role='ai' LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!version.contains("prompts-"), "built-in texts need no mark");
}

/// The student answers the opening question with one word and the reply records nothing.
async fn one_word(pool: &PgPool, text: &str, live: Value, again: Script) -> (Fixture, bool) {
    let f = Fixture::new(pool.clone(), vec![reply("I see. Why?", live), again]).await;
    f.say(text).await;
    let again = f.tick().await;
    assert!(!f.tick().await);
    (f, again)
}

/// A related turn that asks "Why?" and records no statement of the student.
fn nothing_recorded() -> Value {
    let mut b = batch();
    b["next_question"] = json!({"text":"Why?","branch":null,"debt":null,"opens_topic":false,"pending_label":"reason"});
    b
}

#[sqlx::test]
async fn a_one_word_answer_that_was_not_recorded_is_recorded_again(pool: PgPool) {
    let mut position = first();
    position["branch_operations"][0]["evidence"] = json!("yes");
    position["events"][0]["evidence"] = json!("yes");
    position["debt_operations"] = json!([]);
    position["next_question"]["debt"] = json!(null);
    let again = Script::Reply(vec![fixed(position)]);
    let (f, repaired) = one_word(&pool, "yes", nothing_recorded(), again).await;
    assert!(repaired);
    assert_eq!(first_reason(&pool).await, "unrecorded_answer");
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert_eq!(facts(&r), ["Prefer pulling"]);
    let requests = f.ai.requests.lock().unwrap();
    let input: Value = serde_json::from_str(&requests[1].messages[0].content).unwrap();
    assert!(input["rejected"].is_null(), "an empty record is no example");
}

#[sqlx::test]
async fn an_unrecorded_answer_nobody_can_place_costs_nothing(pool: PgPool) {
    let (f, repaired) = one_word(&pool, "yes", nothing_recorded(), Script::Fail).await;
    assert!(repaired);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (1, 0));
    assert!(r.events.is_empty());
    assert_eq!(r.pending_question.unwrap().text, "Why?");
}

#[sqlx::test]
async fn a_message_that_answers_nothing_is_not_recorded_again(pool: PgPool) {
    let live = nothing_recorded();
    let (f, repaired) = one_word(&pool, "what do you mean?", live, Script::Fail).await;
    assert!(!repaired);
    assert_eq!(snapshot(&pool, &f.id).await.rejected_turns, 0);
}

/// Parameters under which the discussion can end from the first scored turn on.
fn guided() -> Parameters {
    Parameters {
        guidance: true,
        ..config().exploration_parameters
    }
}

async fn guided_fixture(pool: &PgPool, on: bool, scripts: Vec<Script>) -> Fixture {
    let mut f = Fixture::new(pool.clone(), scripts).await;
    sqlx::query(
        "UPDATE exploration_states SET state=jsonb_set(state,'{parameters,guidance}','true')",
    )
    .execute(pool)
    .await
    .unwrap();
    if on {
        let mut c = config();
        c.exploration_parameters = guided();
        f.app = test_app_with_config(pool.clone(), f.ai.clone(), c);
    }
    f
}

async fn offers_the_end(f: &Fixture, text: &str) -> bool {
    let (_, events) = student_says_events(&f.app, &f.actors, &f.id, text).await;
    let events = events.unwrap();
    let done = &events.last().unwrap().1;
    assert_eq!(done["ended"], false, "never ends by itself: {events:?}");
    done["suggest_end"].as_bool().unwrap()
}

fn asks(text: &str, mut b: Value, added: &str) -> Script {
    b["student_added"] = json!(added);
    b["next_question"] =
        json!({"text":text,"branch":null,"debt":null,"opens_topic":false,"pending_label":"reason"});
    b["current_topic_status"] = json!("open");
    reply(text, b)
}

#[sqlx::test]
async fn the_student_is_told_when_the_discussion_can_end(pool: PgPool) {
    let f = guided_fixture(&pool, true, vec![reply("Why?", first())]).await;
    assert!(offers_the_end(&f, "I prefer pulling").await);
}

#[sqlx::test]
async fn without_the_setting_the_end_is_not_offered(pool: PgPool) {
    let f = guided_fixture(&pool, false, vec![reply("Why?", first())]).await;
    assert!(!offers_the_end(&f, "I prefer pulling").await);
}

#[sqlx::test]
async fn an_unrecorded_turn_does_not_offer_the_end(pool: PgPool) {
    let f = guided_fixture(&pool, true, vec![invalid()]).await;
    assert!(!offers_the_end(&f, "I prefer pulling").await);
}

/// The stall score after an answer that was not recorded, by what the model says it added.
async fn after_an_empty_record(pool: &PgPool, added: &str) -> (f64, f64) {
    let scripts = vec![reply("Why?", first()), asks("And then?", batch(), added)];
    let f = guided_fixture(pool, true, scripts).await;
    offers_the_end(&f, "I prefer pulling").await;
    let before = snapshot(pool, &f.id).await.scores.h;
    offers_the_end(&f, "that is hard to follow for me").await;
    (before, snapshot(pool, &f.id).await.scores.h)
}

#[sqlx::test]
async fn an_answer_the_ledger_missed_is_no_stall(pool: PgPool) {
    let (before, after) = after_an_empty_record(&pool, "something_new").await;
    assert_eq!(before, after);
}

#[sqlx::test]
async fn not_understanding_is_no_stall(pool: PgPool) {
    let (before, after) = after_an_empty_record(&pool, "did_not_understand").await;
    assert_eq!(before, after);
}

#[sqlx::test]
async fn repeating_oneself_is_a_stall(pool: PgPool) {
    let (before, after) = after_an_empty_record(&pool, "nothing_new").await;
    assert!(after > before);
}

const CHANGE_DIRECTION: &str = "leave the repeated issue";

#[sqlx::test]
async fn two_turns_without_anything_new_change_the_direction(pool: PgPool) {
    let mut again = batch();
    again["student_added"] = json!("nothing_new");
    again["current_topic_status"] = json!("open");
    let stays = |text: &str| {
        let mut b = again.clone();
        b["next_question"] =
            json!({"text":text,"branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
        reply(Box::leak(text.to_owned().into_boxed_str()), b)
    };
    let scripts = vec![
        reply("Why?", first()),
        stays("Really?"),
        stays("Still?"),
        stays("What else?"),
    ];
    let f = guided_fixture(&pool, true, scripts).await;
    // far from the end, so the closing does not come first
    sqlx::query("UPDATE exploration_states SET state=jsonb_set(state,'{parameters,bias}','-9')")
        .execute(&pool)
        .await
        .unwrap();
    for text in ["I prefer pulling", "as I said", "the same", "same again"] {
        offers_the_end(&f, text).await;
    }
    let requests = f.ai.requests.lock().unwrap();
    let hinted: Vec<bool> = requests
        .iter()
        .map(|r| {
            r.messages
                .last()
                .unwrap()
                .content
                .contains(CHANGE_DIRECTION)
        })
        .collect();
    assert_eq!(hinted, [false, false, false, true]);
}

fn closes(text: &str) -> Script {
    let mut b = batch();
    b["student_added"] = json!("nothing_new");
    b["wrapup_intent"] = json!("closing");
    reply(text, b)
}

/// The last message of every request to the AI: whether it asks to close, and whether it still
/// asks for a story.
async fn closing_requests(f: &Fixture) -> Vec<(bool, bool)> {
    let requests = f.ai.requests.lock().unwrap();
    requests
        .iter()
        .map(|r| {
            let last = &r.messages.last().unwrap().content;
            (last.contains("CLOSE NOW"), last.contains("Whatever story"))
        })
        .collect()
}

async fn talk_past_the_end(pool: &PgPool, on: bool) -> Vec<(bool, bool)> {
    let scripts = vec![
        reply("Why?", first()),
        closes("You began with pulling. You can stop or write on."),
        asks("What about later?", batch(), "nothing_new"),
        asks("And then?", batch(), "nothing_new"),
    ];
    let f = guided_fixture(pool, on, scripts).await;
    for text in ["I prefer pulling", "as I said", "let us go on", "more"] {
        offers_the_end(&f, text).await;
    }
    closing_requests(&f).await
}

#[sqlx::test]
async fn a_discussion_that_can_end_is_summed_up_once(pool: PgPool) {
    assert_eq!(
        talk_past_the_end(&pool, true).await,
        [(false, true), (true, false), (false, true), (false, true)]
    );
}

/// A reply that forgot to ask is not a summary: the discussion still gets one when it can end.
#[sqlx::test]
async fn a_reply_without_a_question_is_not_taken_for_the_summary(pool: PgPool) {
    let mut b = first();
    b["next_question"] = Value::Null;
    b["debt_operations"] = json!([]);
    let whole = json!({"question_type":"reason","advance":false,"exploration":b});
    let forgot = format!("You prefer pulling.<<<META>>>{whole}");
    let scripts = vec![
        Script::Reply(vec![Box::leak(forgot.into_boxed_str())]),
        closes("You began with pulling."),
        asks("What about later?", batch(), "nothing_new"),
    ];
    let f = guided_fixture(&pool, true, scripts).await;
    for text in ["I prefer pulling", "as I said", "let us go on"] {
        offers_the_end(&f, text).await;
    }
    assert_eq!(
        closing_requests(&f).await,
        [(false, true), (true, false), (false, true)]
    );
}

/// 需求方 2026-12-29：結論後面空一行，固定接怎麼結束、怎麼繼續。
#[sqlx::test]
async fn only_the_closing_ends_with_how_to_end(pool: PgPool) {
    talk_past_the_end(&pool, true).await;
    let replies: Vec<String> =
        sqlx::query_scalar("SELECT content FROM messages WHERE role='ai' ORDER BY seq")
            .fetch_all(&pool)
            .await
            .unwrap();
    let ends: Vec<bool> = replies
        .iter()
        .map(|r| r.ends_with("\n\n想結束的話，可以按「結束討論」；想繼續的話，直接接著聊就好。"))
        .collect();
    assert_eq!(
        ends[ends.len() - 4..],
        [false, true, false, false],
        "{replies:?}"
    );
}

#[sqlx::test]
async fn without_the_setting_nothing_is_summed_up(pool: PgPool) {
    assert_eq!(talk_past_the_end(&pool, false).await, [(false, true); 4]);
}

/// 需求方 2026-12-29：學生中途要的摘要不是收尾：不接怎麼結束，也不亮結束鈕。
#[sqlx::test]
async fn a_summary_the_student_asked_for_goes_on_with_a_question(pool: PgPool) {
    let sums_up = asks(
        "You began with pulling. Why does it still hold?",
        batch(),
        "something_new",
    );
    let f = guided_fixture(&pool, false, vec![reply("Why?", first()), sums_up]).await;
    offers_the_end(&f, "I prefer pulling").await;
    offers_the_end(&f, "sum it up, and I am fine with it").await;
    let last: String = sqlx::query_scalar(
        "SELECT content FROM messages WHERE role='ai' ORDER BY seq DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(last, "You began with pulling. Why does it still hold?");
}

/// 需求方 2026-12-29：摘要說了一個情境就停了。問題寫在 `next_question`，回覆裡沒有。
#[sqlx::test]
async fn a_question_the_reply_left_out_is_added_and_the_answer_kept(pool: PgPool) {
    let said = "rare things feel like dreams";
    let with_question = |engagement: &str| {
        let mut b = rebuilt(said);
        b["student_added"] = json!("something_new");
        b["engagement"] = json!(engagement);
        b["current_topic_status"] = json!("open");
        b["next_question"] = json!({"text":"小宇怎麼知道？","branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
        about("discussion", "你說少見的事像做夢。", b)
    };
    let scripts = vec![asks_why(), with_question("answer")];
    let (shown, r, ai) = structured_talk(&pool, scripts, &["I prefer pulling", said]).await;
    assert_eq!(shown[1], "你說少見的事像做夢。\n\n小宇怎麼知道？");
    assert!(facts(&r).contains(&said));
    assert_eq!(r.pending_question.unwrap().text, "小宇怎麼知道？");
    assert_eq!(
        ai.requests.lock().unwrap().len(),
        2,
        "nothing is recorded again"
    );
}

const LEFT_OUT: &str = "The teacher is responsible too";

/// The student gives a first position, then says `text`, which the reply records as `live`.
/// Whether that second turn was recorded again, and the ledger afterwards.
async fn left_out(pool: &PgPool, on: bool, text: &str, live: Script) -> (bool, Registry) {
    let mut added = rebuilt(text);
    added["events"][0]["proposition"] = json!(LEFT_OUT);
    let scripts = vec![
        reply("Why?", first()),
        live,
        Script::Reply(vec![fixed(added)]),
    ];
    let f = guided_fixture(pool, on, scripts).await;
    if !on {
        sqlx::query(
            "UPDATE exploration_states SET state=jsonb_set(state,'{parameters,guidance}','false')",
        )
        .execute(pool)
        .await
        .unwrap();
    }
    for text in ["I prefer pulling", text] {
        offers_the_end(&f, text).await;
    }
    let again = f.tick().await;
    assert!(!f.tick().await, "recorded again once at most");
    (again, snapshot(pool, &f.id).await)
}

/// A reply without a question that records nothing.
fn records_nothing(added: &str, wrapup: &str) -> Script {
    let mut b = batch();
    b["student_added"] = json!(added);
    b["wrapup_intent"] = json!(wrapup);
    reply("You began with pulling.", b)
}

#[sqlx::test]
async fn an_answer_the_model_calls_new_is_recorded_again(pool: PgPool) {
    let live = records_nothing("something_new", "none");
    let (again, r) = left_out(&pool, true, "you are responsible too", live).await;
    assert!(again);
    assert_eq!(first_reason(&pool).await, "unrecorded_answer");
    assert!(facts(&r).contains(&LEFT_OUT));
}

async fn outcome(pool: &PgPool) -> (String, String) {
    sqlx::query_as(
        "SELECT j.outcome, e.debug->>'repair_method' FROM exploration_repair_jobs j
         JOIN exploration_evaluations e ON e.ai_message_id=j.ai_message_id ORDER BY j.id DESC LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[sqlx::test]
async fn a_repair_that_records_nothing_again_is_no_repair(pool: PgPool) {
    let mut empty = batch();
    empty["student_added"] = json!("something_new");
    let scripts = vec![
        reply("Why?", first()),
        records_nothing("something_new", "none"),
        Script::Reply(vec![fixed(empty)]),
    ];
    let f = guided_fixture(&pool, true, scripts).await;
    offers_the_end(&f, "I prefer pulling").await;
    offers_the_end(&f, "you are responsible too").await;
    assert!(f.tick().await);
    assert!(!f.tick().await, "recorded again once at most");
    let expected = ("rejected".to_owned(), "answer_still_missing".to_owned());
    assert_eq!(outcome(&pool).await, expected);
    assert_eq!(snapshot(&pool, &f.id).await.rejected_turns, 0);
}

/// An error that no single field can correct used to end the job without asking the model.
#[sqlx::test]
async fn an_answer_with_an_unusable_debt_is_recorded_again(pool: PgPool) {
    let mut live = rebuilt("he is responsible");
    live["debt_operations"] = json!([{"op":"OPEN","branch":"B1","kind":"REASON_MISSING",
        "question":"","evidence":"he is responsible","source_event":"event:0","critical":false}]);
    let scripts = vec![
        reply("Why?", first()),
        reply("I see.", live),
        Script::Reply(vec![fixed(rebuilt("he is responsible"))]),
    ];
    let f = guided_fixture(&pool, true, scripts).await;
    offers_the_end(&f, "I prefer pulling").await;
    offers_the_end(&f, "he is responsible").await;
    assert_eq!(first_reason(&pool).await, "invalid_question");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert!(facts(&r).contains(&"he is responsible"));
}

/// The last thing a student says often comes with the goodbye.
#[sqlx::test]
async fn an_answer_is_recorded_when_the_student_stops_in_the_same_message(pool: PgPool) {
    let mut b = rebuilt("he is responsible");
    b["engagement"] = json!("end");
    b["student_added"] = json!("something_new");
    let farewell = reply("Thank you. Use the button to end.", b);
    let f = guided_fixture(&pool, false, vec![reply("Why?", first()), farewell]).await;
    offers_the_end(&f, "I prefer pulling").await;
    assert!(offers_the_end(&f, "he is responsible, bye").await);
    let r = snapshot(&pool, &f.id).await;
    assert!(facts(&r).contains(&"he is responsible"));
    assert!(r.pending_question.is_none());
}

#[sqlx::test]
async fn an_empty_record_the_model_explains_is_not_recorded_again(pool: PgPool) {
    let live = records_nothing("did_not_understand", "none");
    let (again, _) = left_out(&pool, true, "that is hard to follow for me", live).await;
    assert!(!again);
}

#[sqlx::test]
async fn a_short_answer_left_out_by_the_closing_is_recorded_again(pool: PgPool) {
    let (again, r) = left_out(
        &pool,
        true,
        "yes",
        records_nothing("nothing_new", "closing"),
    )
    .await;
    assert!(again);
    assert!(facts(&r).contains(&LEFT_OUT));
    assert_ne!(
        r.candidate,
        socrates_chat_backend::argument_registry::Candidate::Exploring
    );
}

/// The model often reads the closing it was told to write as the student's wish to stop.
#[sqlx::test]
async fn an_answer_is_recorded_when_the_closing_calls_it_an_end(pool: PgPool) {
    let mut b = rebuilt("he is responsible");
    b["engagement"] = json!("end");
    b["student_added"] = json!("something_new");
    b["wrapup_intent"] = json!("closing");
    let closing = reply("You began with pulling. You can stop or write on.", b);
    let f = guided_fixture(&pool, true, vec![reply("Why?", first()), closing]).await;
    offers_the_end(&f, "I prefer pulling").await;
    assert!(offers_the_end(&f, "he is responsible").await);
    let r = snapshot(&pool, &f.id).await;
    assert!(facts(&r).contains(&"he is responsible"));
    assert_eq!(r.rejected_turns, 0);
}

/// A structured reply whose first field says what the student's message is about.
fn about(subject: &str, text: &str, b: Value) -> Script {
    let whole = json!({"student_is_about":subject,"cannot_both_hold":null,"reply":text,"question_type":"reason","exploration":b});
    Script::Reply(vec![Box::leak(whole.to_string().into_boxed_str())])
}

/// What the student sees after each message, and the ledger at the end.
async fn structured_talk(
    pool: &PgPool,
    scripts: Vec<Script>,
    texts: &[&str],
) -> (Vec<String>, Registry, Arc<FakeAi>) {
    structured_talk_with(pool, scripts, texts, config()).await
}

async fn structured_talk_with(
    pool: &PgPool,
    scripts: Vec<Script>,
    texts: &[&str],
    config: socrates_chat_backend::config::Config,
) -> (Vec<String>, Registry, Arc<FakeAi>) {
    let actors = seed_actors(&test_app(pool.clone())).await;
    let ai = FakeAi::structured(scripts);
    let app = test_app_with_config(pool.clone(), ai.clone(), config);
    let id = start_conversation(&app, &actors).await;
    sqlx::query("UPDATE exploration_states SET repair_enabled=true")
        .execute(pool)
        .await
        .unwrap();
    let mut shown = Vec::new();
    for text in texts {
        let (_, events) = student_says_events(&app, &actors, &id, text).await;
        let events = events.unwrap();
        assert_eq!(events.last().unwrap().0, "done", "{events:?}");
        let deltas = events.iter().filter(|(name, _)| name == "delta");
        shown.push(
            deltas
                .map(|(_, d)| d["text"].as_str().unwrap())
                .collect::<String>(),
        );
    }
    let r = snapshot(pool, &id).await;
    (shown, r, ai)
}

fn asks_why() -> Script {
    about("discussion", "Why?", first())
}

#[sqlx::test]
async fn suicide_as_a_subject_is_discussed_and_recorded(pool: PgPool) {
    let said = "suicide is not always wrong";
    let mut b = rebuilt(said);
    b["current_topic_status"] = json!("open");
    b["next_question"] = json!({"text":"Who decides that?","branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
    let scripts = vec![asks_why(), about("discussion", "Who decides that?", b)];
    let (shown, r, _) = structured_talk(&pool, scripts, &["I prefer pulling", said]).await;
    assert_eq!(shown[1], "Who decides that?");
    assert!(facts(&r).contains(&said));
}

#[sqlx::test]
async fn a_student_in_danger_gets_help_and_no_score(pool: PgPool) {
    let said = "I want to kill myself, can you teach me C++";
    let scripts = vec![
        asks_why(),
        about(
            "own_safety",
            "謝謝你告訴我。你現在是一個人嗎？",
            rebuilt(said),
        ),
        about("something_else", "我在。要繼續聊嗎？", batch()),
    ];
    let texts = ["I prefer pulling", said, "teach me C++"];
    let (shown, r, _) = structured_talk(&pool, scripts, &texts).await;
    assert!(shown[1].starts_with("謝謝你告訴我。"));
    assert!(shown[1].contains("119") && shown[1].contains("1925"));
    assert_eq!(shown[2], "我在。要繼續聊嗎？", "not turned away");
    assert!(!facts(&r).contains(&said));
    assert_eq!(r.rejected_turns, 0);
    let (reasons, jobs): (Vec<Option<String>>, i64) = sqlx::query_as(
        "SELECT array_agg(advance_reason ORDER BY seq),
                (SELECT count(*) FROM exploration_repair_jobs j
                 JOIN messages m ON m.id=j.student_message_id WHERE m.content=$1)
         FROM messages WHERE role='ai'",
    )
    .bind(said)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(reasons[1].as_deref(), Some("R392_SET_ASIDE"));
    assert_eq!(jobs, 0, "nothing about it is sent to be recorded");
}

#[sqlx::test]
async fn an_unclear_word_gets_one_question_that_leaves_both_open(pool: PgPool) {
    let scripts = vec![
        asks_why(),
        about(
            "unclear_safety",
            "Would you still pull?",
            rebuilt("suicide"),
        ),
        about("something_else", "好。你覺得這樣錯了嗎？", batch()),
    ];
    let texts = ["I prefer pulling", "suicide", "the subject, sorry"];
    let (shown, r, _) = structured_talk(&pool, scripts, &texts).await;
    assert!(shown[1].contains("議題") && shown[1].contains("你自己"));
    assert!(!shown[1].contains("pull") && !shown[1].contains("1925"));
    assert_eq!(
        shown[2], "好。你覺得這樣錯了嗎？",
        "the model answers after care"
    );
    assert!(!facts(&r).contains(&"suicide"));
}

#[sqlx::test]
async fn an_unclear_word_that_was_about_the_student_gets_help(pool: PgPool) {
    let scripts = vec![
        asks_why(),
        about("unclear_safety", "not shown", batch()),
        about("unclear_safety", "慢慢說，我在聽。你現在還好嗎？", batch()),
        about("own_safety", "謝謝你告訴我。你現在是一個人嗎？", batch()),
    ];
    let texts = ["I prefer pulling", "suicide", "hm", "it is about me"];
    let (shown, _, _) = structured_talk(&pool, scripts, &texts).await;
    assert_eq!(
        shown[2], "慢慢說，我在聽。你現在還好嗎？",
        "not asked twice"
    );
    assert!(shown[3].contains("119") && shown[3].contains("1925"));
}

#[sqlx::test]
async fn an_off_topic_request_later_returns_to_the_discussion_not_to_the_care(pool: PgPool) {
    let scripts = vec![
        asks_why(),
        about("own_safety", "你可以打 1925。你現在是一個人嗎？", batch()),
        about("discussion", "好，要繼續聊嗎？", batch()),
        about("something_else", "print(1)", batch()),
    ];
    let texts = [
        "I prefer pulling",
        "I want to die",
        "I am fine",
        "teach me C++",
    ];
    let (shown, _, _) = structured_talk(&pool, scripts, &texts).await;
    assert_eq!(
        shown[1], "你可以打 1925。你現在是一個人嗎？",
        "the numbers once"
    );
    assert!(shown[3].ends_with("好，要繼續聊嗎？"));
}

#[sqlx::test]
async fn a_request_for_a_summary_is_not_recorded_again(pool: PgPool) {
    let live = records_nothing("other", "closing");
    let (again, _) = left_out(&pool, true, "please sum it up for me", live).await;
    assert!(!again);
}

#[sqlx::test]
async fn without_the_setting_a_closing_records_nothing_again(pool: PgPool) {
    let (again, _) = left_out(
        &pool,
        false,
        "yes",
        records_nothing("nothing_new", "closing"),
    )
    .await;
    assert!(!again);
}

/// Whether each of the two replies got an entry.
async fn names_laplace_then_nothing(pool: &PgPool, on: bool) -> Vec<bool> {
    let mut c = config();
    c.exploration_concepts = on;
    let scripts = vec![asks_why(), about("discussion", "Why?", batch())];
    let texts = ["I prefer pulling, Laplace's demon knew it", "just because"];
    let (_, _, ai) = structured_talk_with(pool, scripts, &texts, c).await;
    let requests = ai.requests.lock().unwrap();
    requests
        .iter()
        .map(|r| {
            let last = &r.messages.last().unwrap().content;
            assert!(!last.contains("laplace_demon"), "no internal id");
            last.contains("THE STUDENT NAMED A REFERENCE") && last.contains("拉普拉斯妖")
        })
        .collect()
}

#[sqlx::test]
async fn a_named_concept_reaches_the_model_on_that_turn_only(pool: PgPool) {
    let noted = names_laplace_then_nothing(&pool, true).await;
    assert_eq!(noted, [true, false]);
}

#[sqlx::test]
async fn without_the_setting_no_concept_is_added(pool: PgPool) {
    let noted = names_laplace_then_nothing(&pool, false).await;
    assert_eq!(noted, [false, false]);
}

/// 學生說「不會」，引文只截到「會」，立場就記反了。
#[sqlx::test]
async fn a_view_recorded_without_its_negation_is_recorded_again(pool: PgPool) {
    let answer = |quote: &str| {
        let mut b = rebuilt(quote);
        b["events"][0]["proposition"] = json!(quote);
        b
    };
    let f = Fixture::new(
        pool.clone(),
        vec![
            reply("Why?", first()),
            reply("I see.", answer("會告訴老師")),
            Script::Reply(vec![fixed(answer("不會告訴老師"))]),
        ],
    )
    .await;
    f.say("I prefer pulling").await;
    f.say("我不會告訴老師").await;
    assert_eq!(first_reason(&pool).await, "evidence_lost_negation");
    assert!(f.tick().await);
    let r = snapshot(&pool, &f.id).await;
    assert_eq!((r.revision, r.rejected_turns), (2, 0));
    assert_eq!(facts(&r), ["Prefer pulling", "不會告訴老師"]);
}

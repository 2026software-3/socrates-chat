mod common;
use common::*;
use serde_json::{Value, json};
use socrates_chat_backend::{dialogue_scoring::Parameters, exploration_strategy::Policy};
use sqlx::PgPool;
fn plan(axis: &str, reference: &str, evidence: &str) -> Value {
    json!({"input_class":"NEW_INFORMATION","evidence":evidence,"reason":"A student-supported position needs further exploration","previous_reply_quote":null,"confirmed_event":null,"local_converged":false,"local_reason":"The reason or scope remains open","contradictions":[],"candidates":[{"target_id":"T1","axis_id":axis,"objective":"Understand the reason without changing the position","evidence_refs":[reference],"missing_information":"The applicability of this reason","relevance":0.8,"novelty":0.8,"debt_id":null,"debt_weight":0.,"transition_cost":0.1,"repetition_risk":0.1}],"decision":{"strategy":"DEEPEN","target_id":"T1","reason":"Follow the student's criterion","excluded":[]}})
}
fn batch(first: bool) -> Value {
    let axis = if first { "NEW1" } else { "B1" };
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":if first{json!([{"op":"ADD","reference":"NEW1","proposition":"Prefer pulling","label":"Choice","evidence":"prefer","supersedes":null}])}else{json!([])},"events":[{"branch":axis,"kind":if first{"CORE_CLAIM"}else{"NEW_REASON"},"proposition":if first{"Prefer pulling"}else{"Fairness supports this choice"},"evidence":if first{"prefer"}else{"fairness"},"previous_question_id":null}],"debt_operations":[],"progress_class":if first{"NEW_CORE_OR_MAJOR_BREAKTHROUGH"}else{"NEW_REASON"},"engagement":"answer","next_question":{"text":"Why?","branch":axis,"debt":null,"opens_topic":false,"pending_label":"reason"},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":plan(axis,"event:0",if first{"prefer"}else{"fairness"})})
}
fn reply(v: Value) -> Script {
    Script::Reply(vec![Box::leak(
        format!(
            "Why?<<<META>>>{}",
            json!({"question_type":"reason","advance":false,"exploration":v})
        )
        .into_boxed_str(),
    )])
}

#[sqlx::test]
async fn structured_transport_uses_one_completion_per_turn_and_only_displays_reply(pool: PgPool) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters.validated_evidence_updates = true;
    c.exploration_strategy = Some(Policy {
        structured_output: true,
        ..Default::default()
    });
    let scripts = [true,false].into_iter().map(|first| {
        let value=json!({"reply":"Why?","metadata":{"question_type":"reason","advance":false,"exploration":batch(first)}});
        Script::Reply(vec![Box::leak(value.to_string().into_boxed_str())])
    }).collect();
    let ai = FakeAi::with(scripts);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    for text in ["I prefer pulling", "Because fairness matters"] {
        let events = student_says_events(&app, &a, &id, text).await.1.unwrap();
        let deltas: Vec<_> = events.iter().filter(|(kind, _)| kind == "delta").collect();
        assert_eq!(deltas.len(), 1);
        assert!(
            !serde_json::to_string(&deltas)
                .unwrap()
                .contains("exploration")
        );
    }
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(report["snapshot"]["scores"]["p"], 15.);
    assert_eq!(
        report["snapshot"]["strategy"]["policy"]["structured_output"],
        true
    );
    assert_eq!(ai.request_count(), 2);
    assert!(
        ai.requests.lock().unwrap()[0]
            .system
            .contains("STRUCTURED TRANSPORT OVERRIDE")
    );
}

/// staging 全開（2026-12-09）：語意策略模式搭配結構化串流（不開緩衝的 structured_output），
/// schema 帶 strategy，學生只收到 reply，策略分析與分數照常記錄。
#[sqlx::test]
async fn semantic_strategy_streams_structured_reply(pool: PgPool) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters.validated_evidence_updates = true;
    c.exploration_strategy = Some(Policy::default());
    let scripts = [true, false]
        .into_iter()
        .map(|first| {
            let body = json!({"reply":"Why?","question_type":"reason","exploration":batch(first)})
                .to_string();
            let (head, tail) = body.split_at(4);
            Script::Reply(vec![
                Box::leak(head.to_string().into_boxed_str()),
                Box::leak(tail.to_string().into_boxed_str()),
            ])
        })
        .collect();
    let ai = FakeAi::structured(scripts);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    for text in ["I prefer pulling", "Because fairness matters"] {
        let events = student_says_events(&app, &a, &id, text).await.1.unwrap();
        let shown: String = events
            .iter()
            .filter(|(kind, _)| kind == "delta")
            .map(|(_, data)| data["text"].as_str().unwrap())
            .collect();
        assert_eq!(shown, "Why?", "only the reply field reaches the student");
    }
    {
        let schemas = ai.schemas.lock().unwrap();
        assert_eq!(
            schemas.len(),
            2,
            "every strategy turn streams structured output"
        );
        assert!(
            schemas[0].schema["properties"]["exploration"]["properties"]
                .as_object()
                .unwrap()
                .contains_key("strategy")
        );
        let system = &ai.requests.lock().unwrap()[0].system;
        assert!(!system.contains("<<<META>>>"), "one output format only");
        assert!(system.contains("PHASE_A_SEMANTIC_STRATEGY"));
    }
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(report["snapshot"]["scores"]["p"], 15.);
    assert!(
        !report["snapshot"]["strategy"]["analysis"].is_null(),
        "{report}"
    );
}

#[sqlx::test]
async fn invalid_structured_output_never_leaks_partial_body_or_commits_scores(pool: PgPool) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_strategy = Some(Policy {
        structured_output: true,
        ..Default::default()
    });
    let ai = FakeAi::with(vec![
        Script::Reply(vec![r#"{"reply":"SHOULD_NOT_APPEAR"}"#]),
        Script::Reply(vec![r#"{"reply":"SHOULD_NOT_APPEAR"}"#]),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    let result = student_says_events(&app, &a, &id, "I prefer pulling")
        .await
        .1;
    let events = result.as_ref().unwrap();
    assert!(events.iter().any(|(kind, _)| kind == "error"));
    assert!(
        !events
            .iter()
            .any(|(kind, _)| kind == "delta" || kind == "done")
    );
    assert!(
        !serde_json::to_string(&result)
            .unwrap()
            .contains("SHOULD_NOT_APPEAR")
    );
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(report["snapshot"]["scores"]["p"], 0.);
    assert!(report["evaluations"].as_array().unwrap().is_empty());
    assert_eq!(ai.request_count(), 2);
}

#[sqlx::test]
async fn delivered_question_survives_missing_metadata_and_bad_strategy_does_not_drop_next_evidence(
    pool: PgPool,
) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters.validated_evidence_updates = true;
    c.exploration_strategy = Some(Policy::default());
    let mut third = batch(false);
    third["events"][0]["previous_question_id"] = json!("model-hallucinated-id");
    third["strategy"] = json!({"input_class":"BROKEN"});
    let ai = FakeAi::with(vec![
        reply(batch(true)),
        Script::Reply(vec!["What matters?"]),
        reply(third),
    ]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    let path = format!("/api/conversations/{id}/exploration/debug");
    for text in ["I prefer pulling", "I need a moment"] {
        assert!(student_says_events(&app, &a, &id, text).await.1.is_ok());
    }
    let report = json_body(send(&app, get(&path, Some(&a.student))).await).await;
    let question = report["snapshot"]["pending_question"]["id"].clone();
    assert_eq!(
        report["snapshot"]["delivered_replies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        report["snapshot"]["delivered_replies"][1]["scoring_accepted"],
        false
    );
    assert_eq!(
        question,
        report["snapshot"]["delivered_replies"][1]["ai_message_id"]
    );
    assert_eq!(report["snapshot"]["scores"]["p"], 5.);
    assert_eq!(report["snapshot"]["scores"]["h"], 0.);
    assert!(
        student_says_events(&app, &a, &id, "Because fairness matters")
            .await
            .1
            .is_ok()
    );
    let report = json_body(send(&app, get(&path, Some(&a.student))).await).await;
    assert_eq!(report["snapshot"]["scores"]["p"], 15.);
    // 新理由落在已有 P 5 的線上：0.35 × (1 − 0.5 × e^(−5/60))
    let gain = 0.5 * socrates_chat_backend::dialogue_scoring::saturation_factor(5., 0.);
    assert!(
        (report["snapshot"]["scores"]["h"].as_f64().unwrap() - 0.35 * (1. - gain)).abs() < 1e-12
    );
    assert_eq!(report["snapshot"]["events"][1]["question_id"], question);
    assert_eq!(
        report["snapshot"]["strategy"]["validation_error"],
        "invalid_strategy_schema"
    );
    assert_eq!(ai.request_count(), 3);
}
#[sqlx::test]
async fn phase_a_saves_strategy_feedback_without_extra_calls_and_keeps_it_owner_only(pool: PgPool) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters = Parameters {
        theta_p: 1.,
        uncapped_axes: true,
        validated_evidence_updates: true,
        ..Default::default()
    };
    c.exploration_strategy = Some(Policy {
        max_candidates: 3,
        ..Default::default()
    });
    let ai = FakeAi::with(vec![reply(batch(true)), reply(batch(false))]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    assert!(
        student_says_events(&app, &a, &id, "I prefer pulling")
            .await
            .1
            .is_ok()
    );
    assert!(
        student_says_events(&app, &a, &id, "Because fairness matters")
            .await
            .1
            .is_ok()
    );
    let path = format!("/api/conversations/{id}/exploration/debug");
    let report = json_body(send(&app, get(&path, Some(&a.student))).await).await;
    assert_eq!(report["rule_version"], "addc-local-v0.3.0-phase-a");
    assert_eq!(
        report["snapshot"]["strategy"]["policy"]["max_candidates"],
        3
    );
    assert_eq!(report["snapshot"]["strategy"]["q_enabled"], false);
    assert_eq!(report["snapshot"]["scores"]["p"], 15.);
    assert_eq!(report["unscored_turns"], 0);
    assert_eq!(ai.request_count(), 2);
    {
        let requests = ai.requests.lock().unwrap();
        assert!(requests[0].system.contains("PHASE_A_SEMANTIC_STRATEGY"));
        assert!(
            requests[1]
                .system
                .contains("Understand the reason without changing the position")
        );
        assert!(requests[1].messages.len() <= 12);
    }
    assert_eq!(
        send(&app, get(&path, None)).await.status(),
        axum::http::StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(&app, get(&path, Some(&a.teacher))).await.status(),
        axum::http::StatusCode::FORBIDDEN
    );
}

#[sqlx::test]
async fn outgoing_question_mismatch_preserves_verified_incoming_reason(pool: PgPool) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters.validated_evidence_updates = true;
    c.exploration_strategy = Some(Policy::default());
    let mut second = batch(false);
    second["next_question"]["text"] = json!("A paraphrase not actually delivered?");
    let ai = FakeAi::with(vec![reply(batch(true)), reply(second)]);
    let app = test_app_with_config(pool.clone(), ai.clone(), c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    for text in ["I prefer pulling", "Because fairness matters"] {
        assert!(student_says_events(&app, &a, &id, text).await.1.is_ok());
    }
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(report["snapshot"]["scores"]["p"], 15.);
    // 新理由落在已有 P 5 的線上：0.35 × (1 − 0.5 × e^(−5/60))
    let gain = 0.5 * socrates_chat_backend::dialogue_scoring::saturation_factor(5., 0.);
    assert!(
        (report["snapshot"]["scores"]["h"].as_f64().unwrap() - 0.35 * (1. - gain)).abs() < 1e-12
    );
    assert_eq!(
        report["snapshot"]["strategy"]["validation_error"],
        "question_reply_mismatch"
    );
    assert_eq!(report["snapshot"]["pending_question"]["text"], "Why?");
    assert!(
        (report["score_series"][1]["scores"]["h"].as_f64().unwrap() - 0.35 * (1. - gain)).abs()
            < 1e-12
    );
    assert_eq!(ai.request_count(), 2);
}

/// 學生明確要求結束、AI 決定收尾的那一回合，對話真的結束並開始產生總結；同一回合開的新線照樣記下
/// （2026-12-10 staging 漢斯題：學生要結束卻因新線讓分數掉回門檻下，對話繼續）。
#[sqlx::test]
async fn a_student_request_to_end_closes_the_conversation_when_the_ai_concludes(pool: PgPool) {
    let mut c = test_config();
    c.exploration_local_active = true;
    c.exploration_view_enabled = true;
    c.exploration_parameters.validated_evidence_updates = true;
    c.exploration_strategy = Some(Policy::default());
    let end = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[{"op":"ADD","reference":"NEW1","proposition":"Recovery should not change the sentence","label":"Outcome","evidence":"recovery","supersedes":null}],"events":[{"branch":"NEW1","kind":"CORE_CLAIM","proposition":"Recovery should not change the sentence","evidence":"recovery","previous_question_id":null}],"debt_operations":[],"progress_class":"NEW_CORE_OR_MAJOR_BREAKTHROUGH","engagement":"end","next_question":null,"current_topic_status":"clarified","wrapup_intent":"closing","major_change":false,"context_incomplete":false,
        "strategy":{"input_class":"NEW_INFORMATION","evidence":"let us stop","reason":"The student asked to stop","previous_reply_quote":null,"confirmed_event":null,"local_converged":true,"local_reason":"The student asked to stop","contradictions":[],"candidates":[],"decision":{"strategy":"CONCLUDE","target_id":null,"reason":"The student asked to stop","excluded":[]}}});
    let closing = format!(
        "You think recovery should not change the sentence.<<<META>>>{}",
        json!({"question_type":"wrap_up","advance":false,"exploration":end})
    );
    let ai = FakeAi::with(vec![
        reply(batch(true)),
        Script::Reply(vec![Box::leak(closing.into_boxed_str())]),
        Script::Reply(vec![
            r#"{"stance":"Synthetic stance","reasons":"Synthetic reasons"}"#,
        ]),
    ]);
    let app = test_app_with_config(pool.clone(), ai, c);
    let a = seed_actors(&test_app(pool.clone())).await;
    let id = start_conversation(&app, &a).await;
    let events = student_says_events(&app, &a, &id, "I prefer pulling")
        .await
        .1
        .unwrap();
    assert_eq!(events.last().unwrap().1["ended"], false);
    let events = student_says_events(&app, &a, &id, "recovery should not matter, let us stop")
        .await
        .1
        .unwrap();
    assert_eq!(events.last().unwrap().1["ended"], true, "{events:?}");
    wait_until_background_idle().await;
    let status: String = sqlx::query_scalar("SELECT status FROM conversations WHERE id=$1")
        .bind(id.parse::<uuid::Uuid>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "ended");
    let report = json_body(
        send(
            &app,
            get(
                &format!("/api/conversations/{id}/exploration/debug"),
                Some(&a.student),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(report["snapshot"]["reason"], "USER_REQUEST");
    assert_eq!(report["snapshot"]["branches"].as_array().unwrap().len(), 2);
    assert_eq!(report["evaluations"][1]["debug"]["actual_ended"], true);
}

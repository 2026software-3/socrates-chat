use serde_json::json;
use socrates_chat_backend::{
    argument_registry::{Registry, TurnEvidence},
    dialogue_scoring::Parameters,
    exploration_events::Batch,
    exploration_strategy::{Analysis, Policy, State},
};
use uuid::Uuid;
fn seeded() -> Registry {
    let mut r = Registry::new(Parameters::default()).unwrap();
    r.local_autonomy = true;
    let b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[{"op":"ADD","reference":"new","proposition":"Pleasure can justify pulling despite greater casualties","label":"Pleasure","evidence":"pleasure"}],"events":[{"branch":"new","kind":"CORE_CLAIM","proposition":"Pleasure can justify pulling despite greater casualties","evidence":"pleasure","previous_question_id":null}],"debt_operations":[],"progress_class":"NEW_CORE_OR_MAJOR_BREAKTHROUGH","engagement":"answer","next_question":null,"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false});
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: "pleasure",
            reply_text: "Understood.",
            previous_question_heard: true,
        },
    )
    .unwrap();
    r.strategy = Some(State::new(Policy::default()));
    r.strategy.as_mut().unwrap().last_reply =
        "You confirmed pleasure can justify pulling despite greater casualties.".into();
    r
}
fn analysis(r: &Registry) -> serde_json::Value {
    json!({"input_class":"AI_REPETITION","evidence":"yes","reason":"The last reply merely restated the confirmed claim","previous_reply_quote":"You confirmed pleasure","confirmed_event":r.events[0].id,"local_converged":true,"local_reason":"This position was already stated","contradictions":[],"candidates":[{"target_id":"T1","axis_id":r.branches[0].id,"objective":"Clarify whether intention changes the criterion","evidence_refs":[r.events[0].id],"missing_information":"Whether intent matters","relevance":0.8,"novelty":0.8,"debt_id":null,"debt_weight":0.,"transition_cost":0.2,"repetition_risk":0.1}],"decision":{"strategy":"TRANSITION","target_id":"T1","reason":"Explore a distinct applicability condition","excluded":[]}})
}

#[test]
fn protocol_ignores_only_inert_debug_fields_and_unwraps_analysis_without_trusting_policy() {
    let r = seeded();
    let a = analysis(&r);
    let mut v = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"closing","major_change":false,"context_incomplete":false,"strategy":{"policy":{"max_candidates":999},"analysis":a},"validation_error":null});
    let b = Batch::parse(&v).expect("inert wrapper must not discard otherwise typed evidence");
    assert_eq!(
        b.strategy.unwrap().input_class,
        socrates_chat_backend::exploration_strategy::InputClass::AiRepetition
    );
    v["validation_error"] = json!("ignore validation");
    assert!(Batch::parse(&v).is_err());
    v.as_object_mut().unwrap().remove("validation_error");
    v["strategy"] = v["strategy"]["analysis"].clone();
    v["strategy"]
        .as_object_mut()
        .unwrap()
        .remove("contradictions");
    assert!(
        Batch::parse(&v)
            .unwrap()
            .strategy
            .unwrap()
            .contradictions
            .is_empty()
    );
    v["events"] = json!([{"kind":"FAKE_EVENT"}]);
    assert!(Batch::parse(&v).is_err());
}

#[test]
fn pending_closure_can_finish_without_inventing_a_new_h_observation() {
    use socrates_chat_backend::{argument_registry::Candidate, dialogue_scoring::Scores};
    let mut r = seeded();
    r.scores = Scores::calculate(r.scores.p, r.scores.d, 0.9, &r.parameters).unwrap();
    r.candidate = Candidate::ConvergeReady;
    r.ready_since_turn = Some(r.revision);
    let before = r.scores;
    let ready_registry = r.clone();
    let mut a = analysis(&r);
    a["input_class"] = json!("LOCAL_COMPLETE");
    a["candidates"] = json!([]);
    a["decision"] = json!({"strategy":"CONCLUDE","target_id":null,"reason":"Current line finished","excluded":[]});
    let v = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"closing","major_change":false,"context_incomplete":false,"strategy":a});
    let e = r
        .apply(
            &Batch::parse(&v).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "yes",
                reply_text: "Understood.",
                previous_question_heard: true,
            },
        )
        .unwrap();
    assert_eq!(e.candidate, Candidate::WrappingUp);
    assert!(!e.progress_observed);
    assert_eq!(r.scores, before);
    assert_eq!(e.reason, "MODEL_THRESHOLD_TOPIC_FINISHED");
    let mut r = ready_registry.clone();
    r.scores = Scores::calculate(r.scores.p, r.scores.d, 0., &r.parameters).unwrap();
    let e = r
        .apply(
            &Batch::parse(&v).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "yes",
                reply_text: "Understood.",
                previous_question_heard: true,
            },
        )
        .unwrap();
    assert_ne!(e.candidate, Candidate::WrappingUp);
    for (field, value) in [
        ("strategy", serde_json::Value::Null),
        ("engagement", json!("refusal")),
        ("context_incomplete", json!(true)),
    ] {
        let mut r = ready_registry.clone();
        let mut invalid = v.clone();
        invalid[field] = value;
        let result = r.apply(
            &Batch::parse(&invalid).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "yes",
                reply_text: "Understood.",
                previous_question_heard: true,
            },
        );
        assert!(result.is_err() || r.candidate != Candidate::WrappingUp);
    }
}
#[test]
fn candidates_are_bounded_evidence_linked_and_do_not_enable_q() {
    let r = seeded();
    let mut v = analysis(&r);
    let a: Analysis = serde_json::from_value(v.clone()).unwrap();
    a.validate(&r, "yes").unwrap();
    assert!(!a.h_eligible(false));
    v["candidates"][0]["evidence_refs"] = json!(["invented"]);
    assert!(
        serde_json::from_value::<Analysis>(v)
            .unwrap()
            .validate(&r, "yes")
            .is_err()
    );
    let mut v = analysis(&r);
    let target = v["candidates"][0].clone();
    v["candidates"] = json!(
        (0..7)
            .map(|i| {
                let mut t = target.clone();
                t["target_id"] = json!(format!("T{i}"));
                t
            })
            .collect::<Vec<_>>()
    );
    assert!(
        serde_json::from_value::<Analysis>(v)
            .unwrap()
            .validate(&r, "yes")
            .is_err()
    );
}

#[test]
fn phase_a_keeps_verified_events_when_strategy_shape_is_invalid_and_binds_server_question() {
    use socrates_chat_backend::exploration_store::{Context, parse_batch};
    let mut r = seeded();
    r.bind_unclassified_question(Uuid::new_v4(), "Why does pleasure matter?");
    let question = r.pending_question.as_ref().unwrap().id.clone();
    let mut context = Context {
        prompt_version: socrates_chat_backend::exploration_strategy::PROMPT_VERSION.into(),
        registry: r,
        student_id: Uuid::new_v4(),
        student_text: "It expresses my autonomy".into(),
        previous_question_heard: true,
    };
    let raw = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"kind":"NEW_REASON","branch":"B1","proposition":"Autonomy supports the preference","evidence":"autonomy","previous_question_id":"invented-model-id"}],"debt_operations":[],"progress_class":"NEW_REASON","engagement":"answer","next_question":null,"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":{"input_class":"INVALID_CLASS"}});
    let b = parse_batch(&context, &raw).expect("strategy failure must not discard typed event");
    assert_eq!(
        b.events[0].previous_question_id.as_deref(),
        Some(question.as_str())
    );
    let before = context.registry.scores;
    let baseline = context.clone();
    let e = context
        .registry
        .apply(
            &b,
            TurnEvidence {
                student_id: context.student_id,
                student_text: &context.student_text,
                reply_text: "Understood.",
                previous_question_heard: true,
            },
        )
        .unwrap();
    assert!(e.scores.p > before.p);
    // 新理由落在已有 P 5 的線上：0.35 × (1 − 0.5 × e^(−5/60))
    let gain = 0.5 * socrates_chat_backend::dialogue_scoring::saturation_factor(5., 0.);
    assert!((e.scores.h - 0.35 * (1. - gain)).abs() < 1e-12);
    assert!(e.progress_observed);
    let expected_scores = e.scores;
    assert_ne!(
        e.candidate,
        socrates_chat_backend::argument_registry::Candidate::WrappingUp
    );
    assert_eq!(
        context
            .registry
            .strategy
            .as_ref()
            .unwrap()
            .validation_error
            .as_deref(),
        Some("invalid_strategy_schema")
    );
    let mut invalid = raw.clone();
    invalid["events"][0]["evidence"] = json!("never said");
    let b = parse_batch(&context, &invalid).unwrap();
    assert!(
        context
            .registry
            .apply(
                &b,
                TurnEvidence {
                    student_id: Uuid::new_v4(),
                    student_text: "autonomy",
                    reply_text: "Understood.",
                    previous_question_heard: true
                }
            )
            .is_err()
    );
    let mut bad_question = raw.clone();
    bad_question["events"] = json!([]);
    bad_question["progress_class"] = json!("NO_PROGRESS");
    bad_question["next_question"] = json!({"text":"A different question?","branch":"B1","debt":null,"opens_topic":false,"pending_label":null});
    let b = parse_batch(&context, &bad_question).unwrap();
    let before = context.registry.scores;
    let e = context
        .registry
        .apply(
            &b,
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "autonomy",
                reply_text: "What else matters?",
                previous_question_heard: true,
            },
        )
        .expect("outgoing question failure must not discard incoming evidence");
    assert_eq!(e.scores.h, before.h);
    assert!(!e.progress_observed);
    assert_eq!(
        context.registry.pending_question.as_ref().unwrap().text,
        "What else matters?"
    );
    assert!(
        e.reason_codes
            .contains(&"question_reply_mismatch".to_string())
    );
    let mut bad_plan = analysis(&baseline.registry);
    bad_plan["input_class"] = json!("NEW_INFORMATION");
    bad_plan["evidence"] = json!("autonomy");
    bad_plan["candidates"][0]["debt_id"] = json!("unknown-future-debt");
    for strategy in [serde_json::Value::Null, bad_plan.clone()] {
        let mut isolated = baseline.clone();
        let mut input = raw.clone();
        input["strategy"] = strategy;
        let b = parse_batch(&isolated, &input).unwrap();
        let e = isolated
            .registry
            .apply(
                &b,
                TurnEvidence {
                    student_id: isolated.student_id,
                    student_text: &isolated.student_text,
                    reply_text: "Understood.",
                    previous_question_heard: true,
                },
            )
            .unwrap();
        assert_eq!(e.scores, expected_scores);
        assert!(e.progress_observed);
    }
    // Without an event or usable current-turn evidence, unknown stays unknown.
    for (input_class, evidence, observed) in [
        ("STABLE_AFTER_EXPLORATION", "autonomy", true),
        ("STABLE_AFTER_EXPLORATION", "not actually said", false),
        ("NEW_INFORMATION", "autonomy", false),
    ] {
        let mut isolated = baseline.clone();
        let mut input = raw.clone();
        input["events"] = json!([]);
        input["progress_class"] = json!("NO_PROGRESS");
        input["strategy"] = bad_plan.clone();
        input["strategy"]["input_class"] = json!(input_class);
        input["strategy"]["evidence"] = json!(evidence);
        let b = parse_batch(&isolated, &input).unwrap();
        let e = isolated
            .registry
            .apply(
                &b,
                TurnEvidence {
                    student_id: isolated.student_id,
                    student_text: &isolated.student_text,
                    reply_text: "Understood.",
                    previous_question_heard: true,
                },
            )
            .unwrap();
        assert_eq!(e.progress_observed, observed);
        assert_eq!(
            e.scores.h,
            if observed {
                0.35
            } else {
                baseline.registry.scores.h
            }
        );
    }
}

#[test]
fn delivery_history_is_bounded_idempotent_and_farewell_is_not_a_question() {
    let mut r = seeded();
    let before = r.scores;
    let ai = Uuid::new_v4();
    let student = Uuid::new_v4();
    r.bind_unclassified_question(student, "Why?");
    r.record_delivered_reply(ai, student, "Why?", false);
    r.record_delivered_reply(ai, student, "Why?", false);
    assert_eq!(r.delivered_replies.len(), 1);
    assert_eq!(r.pending_question.as_ref().unwrap().id, ai.to_string());
    r.bind_unclassified_question(Uuid::new_v4(), "Thank you. Rest well.");
    r.record_delivered_reply(
        Uuid::new_v4(),
        Uuid::new_v4(),
        "Thank you. Rest well.",
        false,
    );
    assert!(r.pending_question.is_none());
    assert!(r.delivered_replies.last().unwrap().question_id.is_none());
    for _ in 0..40 {
        r.record_delivered_reply(Uuid::new_v4(), Uuid::new_v4(), "Done.", false);
    }
    assert_eq!(r.delivered_replies.len(), 32);
    assert_eq!(r.scores, before);
}
#[test]
fn contradiction_must_quote_the_student_and_reference_a_real_prior_claim() {
    let r = seeded();
    let mut v = analysis(&r);
    v["input_class"] = json!("AMBIGUOUS");
    v["evidence"] = json!("more deaths");
    v["contradictions"] = json!([{"prior_event":r.events[0].id,"current_evidence":"more deaths","interpretation":"Possibly refers to causing or avoiding deaths","kind":"AI_MISINTERPRETATION","reason":"Do not assume the socially preferred reading"}]);
    v["decision"]["strategy"] = json!("CONTRADICTION");
    let a: Analysis = serde_json::from_value(v.clone()).unwrap();
    a.validate(&r, "more deaths").unwrap();
    assert!(!a.h_eligible(false));
    v["contradictions"][0]["current_evidence"] = json!("fewer deaths");
    assert!(
        serde_json::from_value::<Analysis>(v)
            .unwrap()
            .validate(&r, "more deaths")
            .is_err()
    );
}

#[test]
fn ai_repetition_does_not_increase_h_p_or_debt_and_model_choice_is_not_q_argmax() {
    use socrates_chat_backend::exploration_strategy::InputClass;
    let mut r = seeded();
    let before = r.clone();
    let mut v = analysis(&r);
    let mut second = v["candidates"][0].clone();
    second["target_id"] = json!("T2");
    second["objective"] = json!("Clarify who may make the decision");
    second["novelty"] = json!(0.3);
    v["candidates"].as_array_mut().unwrap().push(second);
    v["decision"]["target_id"] = json!("T2");
    let b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":{"text":"Who decides?","branch":r.branches[0].id,"debt":null,"opens_topic":false,"pending_label":"new condition"},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":v});
    let e = r
        .apply(
            &Batch::parse(&b).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "yes",
                reply_text: "Who decides?",
                previous_question_heard: true,
            },
        )
        .unwrap();
    assert_eq!(r.scores, before.scores);
    assert_eq!(r.events, before.events);
    assert_eq!(r.debts, before.debts);
    assert!(!e.progress_observed);
    let state = r.strategy.as_ref().unwrap();
    assert!(!state.q_enabled);
    assert_eq!(
        state.analysis.as_ref().unwrap().input_class,
        InputClass::AiRepetition
    );
    assert_eq!(
        state
            .analysis
            .as_ref()
            .unwrap()
            .decision
            .target_id
            .as_deref(),
        Some("T2")
    );
    assert!(e.reason_codes.iter().any(|s| s == "AI_CAUSED_STAGNATION"));
}
#[test]
fn no_target_below_threshold_is_a_conflict_and_cannot_force_conclusion() {
    let mut r = seeded();
    let mut v = analysis(&r);
    v["candidates"] = json!([]);
    v["decision"]["strategy"] = serde_json::Value::Null;
    v["decision"]["target_id"] = serde_json::Value::Null;
    let b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":v});
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: "yes",
            reply_text: "Understood.",
            previous_question_heard: true,
        },
    )
    .unwrap();
    assert_ne!(
        r.candidate,
        socrates_chat_backend::argument_registry::Candidate::WrappingUp
    );
    assert!(
        r.strategy
            .unwrap()
            .conflicts
            .iter()
            .any(|s| s == "NO_VALID_TARGET_BELOW_GLOBAL_THRESHOLD")
    );
}
#[test]
fn possible_contradiction_cannot_overwrite_the_original_claim() {
    let mut r = seeded();
    let before = r.clone();
    let mut v = analysis(&r);
    v["input_class"] = json!("AMBIGUOUS");
    v["evidence"] = json!("more deaths");
    v["contradictions"] = json!([{"prior_event":r.events[0].id,"current_evidence":"more deaths","interpretation":"Unclear whether causing or preventing deaths","kind":"AI_MISINTERPRETATION","reason":"Keep both readings open"}]);
    v["decision"]["strategy"] = json!("CONTRADICTION");
    let b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[{"op":"UPDATE","branch":r.branches[0].id,"proposition":"Only fewer deaths justify pulling","label":"Casualties","evidence":"more deaths"}],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"ambiguous","next_question":null,"current_topic_status":"uncertain","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":v});
    assert_eq!(
        r.apply(
            &Batch::parse(&b).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "more deaths",
                reply_text: "Understood.",
                previous_question_heard: true
            }
        )
        .unwrap_err(),
        "strategy_unconfirmed_claim_overwrite"
    );
    assert_eq!(r, before);
}
#[test]
fn phase_a_bounds_prompt_context_and_recent_messages_without_scanning_history() {
    let mut messages = (0..100)
        .map(|_| socrates_chat_backend::ai::ChatTurn {
            role: socrates_chat_backend::ai::ChatRole::User,
            content: "x".repeat(2000),
        })
        .collect::<Vec<_>>();
    socrates_chat_backend::exploration_strategy::bound_messages(&mut messages);
    assert!(messages.len() <= 12);
    assert!(messages.iter().map(|m| m.content.len()).sum::<usize>() <= 16000);
    let mut r = seeded();
    let core = r.events[0].clone();
    for i in 0..100 {
        let mut e = core.clone();
        e.id = format!("event{i}");
        r.events.push(e);
    }
    let projection = socrates_chat_backend::exploration_strategy::prompt_selection(&r);
    assert!(projection.events.len() <= 16);
    assert!(projection.events.iter().any(|e| e.id == core.id));
}

#[test]
fn target_debt_weight_is_derived_from_a_real_same_axis_debt_not_a_model_guess() {
    use socrates_chat_backend::{argument_registry::Debt, exploration_events::DebtType};
    let mut r = seeded();
    r.debts.push(Debt {
        id: "debt-test".into(),
        branch: r.branches[0].id.clone(),
        kind: DebtType::BoundaryUnclear,
        question: "What is its scope?".into(),
        source_event_id: r.events[0].id.clone(),
        status: "open".into(),
        evidence: "pleasure".into(),
        critical: false,
        weight_version: r.parameters.version.clone(),
    });
    let mut v = analysis(&r);
    v["candidates"][0]["debt_id"] = json!("debt-test");
    v["candidates"][0]["debt_weight"] = json!(0.);
    let a: Analysis = serde_json::from_value(v.clone()).unwrap();
    let current = TurnEvidence {
        student_id: Uuid::new_v4(),
        student_text: "yes",
        reply_text: "Who decides?",
        previous_question_heard: true,
    };
    let checked = a.validate_turn(&r, &current, &Default::default()).unwrap();
    assert_eq!(checked.candidates[0].debt_weight, 5.);
    v["candidates"][0]["debt_id"] = json!("not-a-debt");
    assert!(
        serde_json::from_value::<Analysis>(v)
            .unwrap()
            .validate_turn(&r, &current, &Default::default())
            .is_err()
    );
}

#[test]
fn completed_objective_repetition_uses_canonical_objective_not_reply_length() {
    let r = seeded();
    let a: Analysis = serde_json::from_value(analysis(&r)).unwrap();
    let mut same = a.clone();
    same.candidates[0].objective = format!("  {}  ", a.candidates[0].objective.to_uppercase());
    assert!(same.repeats_completed_goal(Some(&a)));
    same.candidates[0].objective = "Test a different applicability boundary".into();
    assert!(!same.repeats_completed_goal(Some(&a)));
}

/// 防繞圈（staging 2026-12-10 Haiku 重測）：AI 在同一條線穿插反例，按策略計數會一直歸零。
/// 改為看最近 drill_limit+1 題裡有幾題問同一條線，不分策略；達上限後學生的回答算停滯，提示要求換到別的面向。
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    /// 有內容的回答（模型標重要釐清）
    Substantive,
    /// 語意不明的短答（「嗯」）
    Ambiguous,
}

fn line_turn(
    r: &mut Registry,
    strategy: &str,
    question_branch: Option<&str>,
    n: u32,
    answer: Answer,
    reply_matches: bool,
) {
    line_turn_with(
        r,
        strategy,
        question_branch,
        n,
        answer,
        reply_matches,
        |_| {},
    );
}

fn line_turn_with(
    r: &mut Registry,
    strategy: &str,
    question_branch: Option<&str>,
    n: u32,
    answer: Answer,
    reply_matches: bool,
    edit: impl FnOnce(&mut serde_json::Value),
) {
    let branch = r.branches[0].id.clone();
    let event = r.events[0].id.clone();
    let text = format!("How would you judge it {n}?");
    let (said, evidence) = match answer {
        Answer::Substantive => (format!("because harm {n} matters"), format!("harm {n}")),
        Answer::Ambiguous => ("嗯".to_string(), "嗯".to_string()),
    };
    let input_class = match answer {
        Answer::Substantive => "NEW_INFORMATION",
        Answer::Ambiguous => "AMBIGUOUS",
    };
    let a = json!({"input_class":input_class,"evidence":evidence,"reason":"A student-supported position needs further exploration","previous_reply_quote":null,"confirmed_event":null,"local_converged":false,"local_reason":"The reason remains open","contradictions":[],"candidates":[{"target_id":"T1","axis_id":branch,"objective":"Understand the reason","evidence_refs":[event],"missing_information":"The applicability of this reason","relevance":0.8,"novelty":0.8,"debt_id":null,"debt_weight":0.,"transition_cost":0.1,"repetition_risk":0.1}],"decision":{"strategy":strategy,"target_id":"T1","reason":"Follow the student's criterion","excluded":[]}});
    let (events, progress) = match answer {
        Answer::Substantive => (
            json!([{"branch":branch,"kind":"PREMISE_CLARIFIED","proposition":format!("Harm clarification {n}"),"evidence":evidence,"previous_question_id":null}]),
            "IMPORTANT_CLARIFICATION",
        ),
        Answer::Ambiguous => (json!([]), "NO_PROGRESS"),
    };
    let mut b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":events,"debt_operations":[],"progress_class":progress,"engagement":"answer","next_question":{"text":text,"branch":question_branch,"debt":null,"opens_topic":false,"pending_label":"criterion"},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":a});
    edit(&mut b);
    let shown = if reply_matches {
        text.clone()
    } else {
        format!("Put differently, how would you judge case {n}?")
    };
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: &said,
            reply_text: &shown,
            previous_question_heard: true,
        },
    )
    .unwrap();
}

fn guard_context(r: &Registry) -> socrates_chat_backend::exploration_store::Context {
    socrates_chat_backend::exploration_store::Context {
        prompt_version: "test".into(),
        registry: r.clone(),
        student_id: Uuid::new_v4(),
        student_text: "because harm matters".into(),
        previous_question_heard: true,
    }
}

fn last_line(r: &Registry) -> Option<String> {
    r.recent_lines.last().cloned().flatten()
}

#[test]
fn staying_on_one_line_past_the_limit_counts_as_stagnation_whatever_the_strategy() {
    use socrates_chat_backend::{argument_registry::Candidate, exploration_store::loop_guard};
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    // 穿插反例也是同一條線：照樣累加
    for (n, strategy) in [(1, "DEEPEN"), (2, "COUNTEREXAMPLE"), (3, "CLARIFY")] {
        assert!(loop_guard(&guard_context(&r)).is_none(), "turn {n}");
        line_turn(
            &mut r,
            strategy,
            Some(&branch),
            n,
            Answer::Substantive,
            true,
        );
    }
    assert!(r.drilling_past_limit());
    assert_eq!(r.circling_line(), Some(branch.as_str()));
    let guard =
        loop_guard(&guard_context(&r)).expect("third question on one line raises the guard");
    assert!(guard.contains("LOOP GUARD") && guard.contains("TRANSITION"));
    assert!(guard.contains("3 of your last 4 questions"));
    assert!(guard.contains("Never re-ask"));
    assert!(guard.contains(&format!("{:?}", r.branches[0].label)));

    // 回答同一條線的第三題：即使模型標重要釐清，H 也以無進展計
    let mut unlimited = r.clone();
    unlimited.parameters.drill_limit = None;
    line_turn(
        &mut r,
        "COUNTEREXAMPLE",
        Some(&branch),
        4,
        Answer::Substantive,
        true,
    );
    line_turn(
        &mut unlimited,
        "COUNTEREXAMPLE",
        Some(&branch),
        4,
        Answer::Substantive,
        true,
    );
    assert!(r.scores.h > unlimited.scores.h);
    assert_eq!(
        r.recent_lines.len(),
        4,
        "only the last drill_limit+1 questions are kept"
    );

    // 問句和記錄的下一題對不上（question_reply_mismatch）仍算在那條線上
    let mut mismatched = r.clone();
    line_turn(
        &mut mismatched,
        "DEEPEN",
        Some(&branch),
        5,
        Answer::Substantive,
        false,
    );
    assert_eq!(last_line(&mismatched), Some(branch.clone()));
    assert!(mismatched.drilling_past_limit());

    // 最近一題不屬於這條線：這一題的回答不算繞圈、不提醒
    let mut moved = r.clone();
    line_turn(&mut moved, "TRANSITION", None, 5, Answer::Substantive, true);
    assert!(!moved.drilling_past_limit());
    assert!(loop_guard(&guard_context(&moved)).is_none());

    // 持續停在同一條線：幾回合內 H 到停滯門檻，進入可收斂
    for n in 5..=7 {
        line_turn(
            &mut r,
            "COUNTEREXAMPLE",
            Some(&branch),
            n,
            Answer::Substantive,
            true,
        );
    }
    assert!(
        r.scores.h >= r.parameters.stagnation_threshold,
        "{}",
        r.scores.h
    );
    assert_ne!(r.candidate, Candidate::Exploring);
}

fn ask(r: &mut Registry, n: u32, line: Option<&str>) {
    line_turn(r, "DEEPEN", line, n, Answer::Substantive, true);
}

/// staging 2026-12-10 漢斯場：AI 被提醒後只到別條線問一題就回來，連續計數歸零，繞圈一直沒被擋下。
/// 改看最近 drill_limit+1 題裡有幾題在同一條線。
#[test]
fn a_brief_detour_to_another_line_does_not_reset_the_loop_count() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    ask(&mut r, 1, Some(&branch));
    ask(&mut r, 2, Some(&branch));
    ask(&mut r, 3, None);
    assert!(
        !r.drilling_past_limit(),
        "the detour itself is not circling"
    );
    ask(&mut r, 4, Some(&branch));
    assert!(
        r.drilling_past_limit(),
        "3 of the last 4 questions are on one line despite the detour"
    );
    // 兩次換線：最近 4 題只剩 2 題在這條線
    let mut twice = seeded();
    twice.parameters.drill_limit = Some(3);
    for (n, line) in [
        (1, Some(branch.as_str())),
        (2, None),
        (3, None),
        (4, Some(branch.as_str())),
    ] {
        ask(&mut twice, n, line);
    }
    assert!(!twice.drilling_past_limit());
}

fn revise_on(branch: String) -> impl FnOnce(&mut serde_json::Value) {
    move |b| {
        b["branch_operations"] = json!([{"op":"REVISE","branch":branch,"proposition":"Harm matters more than pleasure","label":"Harm first","evidence":"matters","invalidate_events":[]}]);
    }
}

fn event_on(branch: String, kind: &'static str, n: u32) -> impl FnOnce(&mut serde_json::Value) {
    move |b| {
        b["events"] = json!([{"branch":branch,"kind":kind,"proposition":format!("Turning point {n}"),"evidence":format!("harm {n}"),"previous_question_id":null}]);
        if kind == "CORE_CLAIM" {
            b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
        }
    }
}

/// staging 2026-12-10 第六輪：單線對話裡學生改立場（漢斯 T6）、開新的核心主張（電車 T7），
/// 防繞圈計數把這一回合算成停滯，H 反而上升、對話提早收尾。轉折回合不算強制停滯。
#[test]
fn a_turning_point_is_not_forced_into_stagnation_by_the_loop_guard() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for n in 1..=3 {
        ask(&mut r, n, Some(&branch));
    }
    assert!(r.drilling_past_limit());
    let h = r.scores.h;
    let after = |gain: f64| r.parameters.next_h_with_gain(h, gain).unwrap();

    let mut plain = r.clone();
    ask(&mut plain, 4, Some(&branch));
    assert!(
        (plain.scores.h - after(0.)).abs() < 1e-9,
        "an ordinary answer while circling still counts as stagnation"
    );

    type Edit = Box<dyn FnOnce(&mut serde_json::Value)>;
    let cases: [(&str, Edit, f64); 3] = [
        ("revise", Box::new(revise_on(branch.clone())), 0.75),
        (
            "core claim",
            Box::new(event_on(branch.clone(), "CORE_CLAIM", 4)),
            1.,
        ),
        (
            "contradiction resolved",
            Box::new(event_on(branch.clone(), "CONTRADICTION_RESOLVED", 4)),
            0.75,
        ),
    ];
    for (name, edit, gain) in cases {
        let mut turned = r.clone();
        line_turn_with(
            &mut turned,
            "DEEPEN",
            Some(&branch),
            4,
            Answer::Substantive,
            true,
            edit,
        );
        assert!(
            (turned.scores.h - after(gain)).abs() < 1e-9,
            "{name}: h {} expected {}",
            turned.scores.h,
            after(gain)
        );
        assert!(turned.scores.h < plain.scores.h, "{name}");
    }
}

/// 改寫立場後那條線重新計數；新核心主張、解決矛盾不重設（只是這一回合不算停滯）。
#[test]
fn a_revised_stance_restarts_the_loop_count_on_that_line() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for n in 1..=3 {
        ask(&mut r, n, Some(&branch));
    }

    let mut core = r.clone();
    line_turn_with(
        &mut core,
        "DEEPEN",
        Some(&branch),
        4,
        Answer::Substantive,
        true,
        event_on(branch.clone(), "CORE_CLAIM", 4),
    );
    assert!(core.drilling_past_limit(), "a core claim keeps the count");

    line_turn_with(
        &mut r,
        "DEEPEN",
        Some(&branch),
        4,
        Answer::Substantive,
        true,
        revise_on(branch.clone()),
    );
    assert_eq!(last_line(&r), Some(branch.clone()));
    assert!(
        !r.drilling_past_limit(),
        "questions before the revision no longer count"
    );
    ask(&mut r, 5, Some(&branch));
    assert!(!r.drilling_past_limit());
    ask(&mut r, 6, Some(&branch));
    assert!(
        r.drilling_past_limit(),
        "the revised line is counted afresh"
    );
}

fn open_new_line(b: &mut serde_json::Value) {
    b["branch_operations"] = json!([{"op":"ADD","reference":"NEW1","proposition":"Acting and allowing differ","label":"Acting vs allowing","evidence":"harm 2"}]);
    b["events"] = json!([{"branch":"NEW1","kind":"CORE_CLAIM","proposition":"Acting and allowing differ","evidence":"harm 2","previous_question_id":null}]);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    opens_topic(b);
}

#[test]
fn a_mismatched_question_still_counts_a_new_line_but_not_the_previous_topic() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let old = r.branches[0].id.clone();
    line_turn_with(
        &mut r,
        "TRANSITION",
        Some(&old),
        1,
        Answer::Substantive,
        false,
        opens_topic,
    );
    assert_eq!(r.recent_lines, vec![None]);

    line_turn_with(
        &mut r,
        "TRANSITION",
        Some("NEW1"),
        2,
        Answer::Substantive,
        false,
        open_new_line,
    );
    assert_eq!(r.pending_question.as_ref().unwrap().branch, None);
    assert_eq!(
        r.strategy.as_ref().unwrap().validation_error.as_deref(),
        Some("question_reply_mismatch")
    );
    assert_eq!(last_line(&r).as_ref(), Some(&r.branches[1].id));
}

fn opens_topic(b: &mut serde_json::Value) {
    b["next_question"]["opens_topic"] = json!(true);
}

/// staging 2026-12-10 第七輪電車場：AI 換到「主動與不介入」的新面向（TRANSITION、opens_topic），
/// 題目卻綁在原本那條線，防繞圈照算、學生的回答也全記成舊線的新理由。開新面向的題目不算在舊線上。
#[test]
fn a_question_opening_a_new_aspect_does_not_count_on_the_old_line() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    ask(&mut r, 1, Some(&branch));
    let mut same = r.clone();
    ask(&mut same, 2, Some(&branch));
    ask(&mut same, 3, Some(&branch));
    assert!(same.drilling_past_limit());

    line_turn_with(
        &mut r,
        "TRANSITION",
        Some(&branch),
        2,
        Answer::Substantive,
        true,
        opens_topic,
    );
    assert_eq!(last_line(&r), None);
    ask(&mut r, 3, Some(&branch));
    assert!(!r.drilling_past_limit());
}

#[test]
fn answering_a_new_aspect_asks_the_model_to_start_a_new_line() {
    use socrates_chat_backend::exploration_store::aspect_guard;
    let mut r = seeded();
    let branch = r.branches[0].id.clone();
    line_turn_with(
        &mut r,
        "TRANSITION",
        Some(&branch),
        1,
        Answer::Substantive,
        true,
        opens_topic,
    );
    let guard = aspect_guard(&guard_context(&r)).expect("the student is answering a new aspect");
    assert!(guard.contains("NEW ASPECT") && guard.contains("CORE_CLAIM"));
    assert!(guard.contains("\"criterion\""), "{guard}");
    assert!(guard.contains("not as NEW_REASON on an earlier line"));

    let mut ordinary = r.clone();
    ask(&mut ordinary, 2, Some(&branch));
    assert!(aspect_guard(&guard_context(&ordinary)).is_none());

    // 題目綁的是這回合剛開的線：這個面向已經是一條線了
    let mut opened = r.clone();
    line_turn_with(
        &mut opened,
        "TRANSITION",
        Some("NEW1"),
        2,
        Answer::Substantive,
        true,
        open_new_line,
    );
    assert_eq!(opened.branches.len(), 2);
    assert!(aspect_guard(&guard_context(&opened)).is_none());
}

#[test]
fn superseded_lines_stay_visible_to_the_model_only_for_comparison() {
    use socrates_chat_backend::exploration_store::prompt;
    let mut r = seeded();
    assert!(!prompt(&guard_context(&r), "zh-TW").contains("superseded_lines_read_only"));
    r.branches[0].status = "superseded".into();
    r.branches[0].superseded_by = Some("later".into());
    let text = prompt(&guard_context(&r), "zh-TW");
    assert!(text.contains("superseded_lines_read_only"));
    assert!(text.contains(&r.branches[0].proposition));
    assert!(text.contains("\"replaced_by\":\"later\""));
    assert!(text.contains("supersedes nullable"));
}

/// staging 2026-12-10 漢斯場：學生回答了綁定待答問題的題目，模型只記釐清事件、沒有送 RESOLVE，
/// 債務一直開著，AI 被提醒換線時就回頭重問（同一題問了三、四次）。
#[test]
fn an_answered_bound_question_is_settled_by_the_server() {
    use socrates_chat_backend::{
        argument_registry::{Debt, PendingQuestion},
        exploration_events::DebtType,
    };
    let base = {
        let mut r = seeded();
        let branch = r.branches[0].id.clone();
        r.debts.push(Debt {
            id: "debt-key".into(),
            branch: branch.clone(),
            kind: DebtType::NewTopicUnclarified,
            question: "Is the key taking things or ignoring lives?".into(),
            source_event_id: r.events[0].id.clone(),
            status: "open".into(),
            evidence: "pleasure".into(),
            critical: false,
            weight_version: r.parameters.version.clone(),
        });
        r.pending_question = Some(PendingQuestion {
            id: "q-key".into(),
            text: "Is the key taking things or ignoring lives?".into(),
            branch: Some(branch),
            opens_topic: false,
            debt: Some("debt-key".into()),
            pending_label: None,
        });
        r.recompute().unwrap();
        r
    };
    let branch = base.branches[0].id.clone();
    let status = |r: &Registry| {
        r.debts
            .iter()
            .find(|d| d.id == "debt-key")
            .unwrap()
            .status
            .clone()
    };

    let mut settled = base.clone();
    settled.parameters.settle_answered = true;
    let mut kept = base.clone();
    line_turn(
        &mut settled,
        "TRANSITION",
        Some(&branch),
        1,
        Answer::Substantive,
        true,
    );
    line_turn(
        &mut kept,
        "TRANSITION",
        Some(&branch),
        1,
        Answer::Substantive,
        true,
    );
    assert_eq!(status(&settled), "resolved");
    assert!(settled.scores.d < kept.scores.d, "settled debt leaves D");
    assert_eq!(status(&kept), "open", "off by default");

    // 語意不明的短答不算回答了這一題
    let mut mumbled = base.clone();
    mumbled.parameters.settle_answered = true;
    line_turn(
        &mut mumbled,
        "CLARIFY",
        Some(&branch),
        1,
        Answer::Ambiguous,
        true,
    );
    assert_eq!(status(&mumbled), "open");
}

#[test]
fn closing_rules_are_added_only_when_the_discussion_may_end() {
    use socrates_chat_backend::{argument_registry::Candidate, exploration_store::closing_guard};
    let mut r = seeded();
    r.candidate = Candidate::ConvergeReady;
    assert!(
        closing_guard(&guard_context(&r)).is_none(),
        "off by default"
    );
    r.parameters.faithful_closing = true;
    let closing = closing_guard(&guard_context(&r)).expect("pending closure adds the rules");
    assert!(closing.contains("CLOSING RULES"));
    assert!(closing.contains("respond to the student's latest message"));
    assert!(closing.contains("never add conclusions"));
    r.candidate = Candidate::Exploring;
    assert!(closing_guard(&guard_context(&r)).is_none());
    r.candidate = Candidate::ConvergeReady;
    r.local_autonomy = false;
    assert!(closing_guard(&guard_context(&r)).is_none());
}

#[test]
fn a_short_ambiguous_answer_on_a_saturated_line_still_counts_as_stagnation() {
    let mut r = seeded();
    r.parameters.drill_limit = Some(2);
    let branch = r.branches[0].id.clone();
    for n in 1..=2 {
        line_turn(
            &mut r,
            "CLARIFY",
            Some(&branch),
            n,
            Answer::Substantive,
            true,
        );
    }
    let h = r.scores.h;
    line_turn(&mut r, "CLARIFY", Some(&branch), 3, Answer::Ambiguous, true);
    assert!(
        r.scores.h > h,
        "a mumble on an exhausted line is stagnation, not a missing observation"
    );
}

#[test]
fn repeated_ambiguous_answers_count_as_stagnation_from_the_second_one() {
    let mut r = seeded();
    r.parameters.ambiguous_limit = Some(2);
    let branch = r.branches[0].id.clone();
    let mut plain = r.clone();
    plain.parameters.ambiguous_limit = None;
    line_turn(
        &mut r,
        "CLARIFY",
        Some(&branch),
        1,
        Answer::Substantive,
        true,
    );
    line_turn(
        &mut plain,
        "CLARIFY",
        Some(&branch),
        1,
        Answer::Substantive,
        true,
    );
    let h = r.scores.h;

    // 第一次語意不明：仍不計（可能只是一時沒聽懂）
    line_turn(&mut r, "CLARIFY", Some(&branch), 2, Answer::Ambiguous, true);
    assert_eq!(r.scores.h, h);
    assert_eq!(r.ambiguous_streak, 1);
    // 第二次起算無進展
    line_turn(&mut r, "CLARIFY", Some(&branch), 3, Answer::Ambiguous, true);
    assert!(r.scores.h > h);
    assert_eq!(r.ambiguous_streak, 2);
    // 未設定時，語意不明一律不計
    for n in 2..=3 {
        line_turn(
            &mut plain,
            "CLARIFY",
            Some(&branch),
            n,
            Answer::Ambiguous,
            true,
        );
    }
    assert_eq!(plain.scores.h, h);
    // 有內容的回答讓計數歸零
    line_turn(
        &mut r,
        "CLARIFY",
        Some(&branch),
        4,
        Answer::Substantive,
        true,
    );
    assert_eq!(r.ambiguous_streak, 0);
}

#[test]
fn loop_parameters_are_off_by_default_and_absent_from_serialized_state() {
    let p = Parameters::default();
    assert_eq!(p.drill_limit, None);
    assert_eq!(p.ambiguous_limit, None);
    assert!(!p.settle_answered && !p.faithful_closing);
    let value = serde_json::to_value(&p).unwrap();
    for field in [
        "drill_limit",
        "ambiguous_limit",
        "settle_answered",
        "faithful_closing",
    ] {
        assert!(value.get(field).is_none(), "{field}");
    }
    let value = serde_json::to_value(seeded()).unwrap();
    for field in ["recent_lines", "ambiguous_streak"] {
        assert!(value.get(field).is_none(), "{field}");
    }
    for bad in [0, 1, 11] {
        let p = Parameters {
            drill_limit: Some(bad),
            ..Parameters::default()
        };
        assert!(p.validate().is_err(), "drill_limit {bad}");
    }
    for bad in [0, 11] {
        let p = Parameters {
            ambiguous_limit: Some(bad),
            ..Parameters::default()
        };
        assert!(p.validate().is_err(), "ambiguous_limit {bad}");
    }
}

/// 新版蘇格拉底提示（2026-12-20）把防繞圈寫在「這回合」一段：伺服器不再另外附加，提示裡有同樣的資訊，
/// 而且學生剛露出的矛盾仍優先。舊版對話照舊附加。
#[test]
fn the_socratic_prompt_carries_the_loop_guard_itself() {
    use socrates_chat_backend::exploration_store::{
        LOCAL_PROMPT_VERSION, local_prompt, loop_guard,
    };
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    for (n, strategy) in [(1, "DEEPEN"), (2, "COUNTEREXAMPLE"), (3, "CLARIFY")] {
        line_turn(
            &mut r,
            strategy,
            Some(&branch),
            n,
            Answer::Substantive,
            true,
        );
    }
    assert_eq!(r.circling_line(), Some(branch.as_str()));
    let mut context = guard_context(&r);
    assert!(
        loop_guard(&context).is_some(),
        "legacy conversations keep the appended guard"
    );
    context.prompt_version = LOCAL_PROMPT_VERSION.into();
    assert!(loop_guard(&context).is_none());
    let prompt = local_prompt(&context, "Synthetic topic", "en");
    assert!(
        prompt.contains("Loop guard: 3 of your last 4 questions"),
        "{prompt}"
    );
    assert!(prompt.contains(&format!("{:?}", r.branches[0].label)));
    assert!(prompt.contains("move 1 still comes first"));
    assert!(!prompt.contains("LOOP GUARD (server)"));
}

/// 只有伺服器這回合可能收尾時，才允許不提問的收尾回覆；否則一定要以一個問題結尾
/// （staging 2026-12-19 學生被「了解，……」的無問句回覆卡住，只好問「不問我問題？」）。
#[test]
fn the_socratic_prompt_only_allows_a_questionless_reply_when_the_server_may_close() {
    use socrates_chat_backend::{
        argument_registry::Candidate,
        exploration_store::{LOCAL_PROMPT_VERSION, closing_guard, local_prompt},
    };
    let mut r = seeded();
    r.parameters.faithful_closing = true;
    r.candidate = Candidate::Exploring;
    let mut context = guard_context(&r);
    context.prompt_version = LOCAL_PROMPT_VERSION.into();
    let open = local_prompt(&context, "Synthetic topic", "zh-TW");
    assert!(open.contains("End your reply with exactly one question"));
    assert!(!open.contains("close this turn by default"));
    context.registry.candidate = Candidate::ConvergeReady;
    let closing = local_prompt(&context, "Synthetic topic", "zh-TW");
    assert!(closing.contains("close this turn by default"));
    assert!(closing.contains("restate only what the student actually said"));
    assert!(
        closing.contains("retrace the main line of the whole discussion"),
        "the closing reply reviews the whole discussion, not just the last exchange"
    );
    assert!(!closing.contains("End your reply with exactly one question"));
    assert!(
        closing_guard(&context).is_none(),
        "the closing rules are already in the prompt"
    );
    for prompt in [&open, &closing] {
        assert!(
            prompt.contains("「結束討論」"),
            "the stop-request rule is always present"
        );
    }
}

/// 帳本用這回合的短代號（不出現 UUID），每個未答問題附上能結清它的事件種類；結構化傳輸換掉分隔標記的格式段。
#[test]
fn the_socratic_prompt_uses_turn_local_references_and_a_swappable_format() {
    use socrates_chat_backend::{
        exploration_socratic::STRUCTURED_FORMAT,
        exploration_store::{LOCAL_PROMPT_VERSION, local_prompt, structured_transport},
        exploration_structured::STREAM_SCHEMA_NAME,
    };
    let mut r = seeded();
    r.strategy = None;
    let mut context = guard_context(&r);
    context.prompt_version = LOCAL_PROMPT_VERSION.into();
    let prompt = local_prompt(&context, "Synthetic topic", "es");
    assert!(prompt.contains("\"id\":\"B1\""), "{prompt}");
    assert!(
        !prompt.contains(&r.branches[0].id),
        "no UUIDs in the prompt"
    );
    assert!(prompt.contains("<<<META>>>"));
    let structured = structured_transport(&prompt);
    assert!(!structured.contains("<<<META>>>"), "{structured}");
    assert!(structured.contains(STRUCTURED_FORMAT));
    assert!(structured.ends_with(&format!("Transport: {STREAM_SCHEMA_NAME}")));
    assert!(structured.contains("LEDGER (data)"));
}

/// 伺服器說這回合可以收尾、模型也照做（不提問、標已釐清），但學生這則訊息的新證據讓評分退回探索時，
/// 新版提示的對話照已送出的收尾回覆結束；否則學生會收到一則沒有問題、對話又沒結束的回覆
/// （離線模擬 2026-12-20：12 場裡 7 回合這樣卡住）。舊版提示的對話與沒被允許收尾的回合不變。
#[test]
fn a_close_the_server_offered_ends_the_discussion_even_if_new_evidence_revokes_readiness() {
    use socrates_chat_backend::{
        argument_registry::Candidate,
        exploration_store::{LOCAL_PROMPT_VERSION, honor_offered_close},
    };
    let r = seeded();
    let branch = r.branches[0].id.clone();
    let close = Batch::parse(&json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"branch":branch,"kind":"NEW_REASON","proposition":"Pleasure matters to people","evidence":"because harm matters","previous_question_id":null}],"debt_operations":[],"progress_class":"NEW_REASON","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})).unwrap();
    let mut asks = close.clone();
    asks.next_question = Batch::parse(&json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],"progress_class":"NO_PROGRESS","engagement":"answer","next_question":{"text":"Why?","branch":null,"debt":null,"opens_topic":false,"pending_label":null},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false})).unwrap().next_question;
    let run = |version: &str, offered: Candidate, batch: &Batch| {
        let mut context = guard_context(&r);
        context.prompt_version = version.into();
        context.registry.candidate = offered;
        let mut after = context.registry.clone();
        let mut evaluation = after
            .apply(
                batch,
                TurnEvidence {
                    student_id: context.student_id,
                    student_text: &context.student_text,
                    reply_text: "You weigh harm.",
                    previous_question_heard: true,
                },
            )
            .unwrap();
        // 新證據讓分數掉回門檻以下
        after.candidate = Candidate::Exploring;
        evaluation.candidate = Candidate::Exploring;
        evaluation.reason = "MODEL_THRESHOLD_REVOKED".into();
        honor_offered_close(&context, batch, &mut after, &mut evaluation);
        (after.candidate, evaluation)
    };
    let (candidate, evaluation) = run(LOCAL_PROMPT_VERSION, Candidate::ConvergeReady, &close);
    assert_eq!(candidate, Candidate::WrappingUp);
    assert_eq!(evaluation.candidate, Candidate::WrappingUp);
    assert_eq!(evaluation.reason, "OFFERED_CLOSE_TAKEN");
    assert_eq!(
        run(LOCAL_PROMPT_VERSION, Candidate::Exploring, &close).0,
        Candidate::Exploring,
        "a close the server did not offer is not honored"
    );
    assert_eq!(
        run(LOCAL_PROMPT_VERSION, Candidate::ConvergeReady, &asks).0,
        Candidate::Exploring,
        "a reply that asks a question keeps the discussion going"
    );
    let mut opens = close.clone();
    opens.debt_operations = Batch::parse(&json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"branch":branch,"kind":"NEW_REASON","proposition":"Pleasure matters to people","evidence":"because harm matters","previous_question_id":null}],"debt_operations":[{"op":"OPEN","branch":branch,"kind":"PREMISE_UNCONFIRMED","question":"What supports it?","evidence":"because harm matters","source_event":"event:0","critical":false}],"progress_class":"NEW_REASON","engagement":"answer","next_question":null,"current_topic_status":"clarified","wrapup_intent":"none","major_change":false,"context_incomplete":false})).unwrap().debt_operations;
    assert_eq!(
        run(LOCAL_PROMPT_VERSION, Candidate::ConvergeReady, &opens).0,
        Candidate::Exploring,
        "a debt opened this turn still revokes the close"
    );
    assert_eq!(
        run("addc-local-v0.2.11", Candidate::ConvergeReady, &close).0,
        Candidate::Exploring,
        "legacy conversations keep their original scoring"
    );
}

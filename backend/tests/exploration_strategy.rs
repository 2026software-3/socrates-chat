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
    assert_eq!(e.scores.h, 0.175);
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

/// 防繞圈（staging 2026-12-10 Haiku 測試）：同一條線連續 DEEPEN／CLARIFY 達 drill_limit，
/// 學生的回答在 H 算作停滯，且下一回合提示要求換做法；換成反例或換線就重新計數。
#[test]
fn drilling_one_line_past_the_limit_dampens_progress_and_raises_the_loop_guard() {
    use socrates_chat_backend::exploration_store::{Context, loop_guard};
    let mut r = seeded();
    r.parameters.drill_limit = Some(3);
    let branch = r.branches[0].id.clone();
    let event = r.events[0].id.clone();
    let turn = |r: &mut Registry, strategy: &str, question_branch: Option<&str>, n: u32| {
        let text = format!("How would you judge it {n}?");
        let said = format!("because harm {n} matters");
        let evidence = format!("harm {n}");
        let a = json!({"input_class":"NEW_INFORMATION","evidence":evidence,"reason":"A student-supported position needs further exploration","previous_reply_quote":null,"confirmed_event":null,"local_converged":false,"local_reason":"The reason remains open","contradictions":[],"candidates":[{"target_id":"T1","axis_id":branch,"objective":"Understand the reason","evidence_refs":[event],"missing_information":"The applicability of this reason","relevance":0.8,"novelty":0.8,"debt_id":null,"debt_weight":0.,"transition_cost":0.1,"repetition_risk":0.1}],"decision":{"strategy":strategy,"target_id":"T1","reason":"Follow the student's criterion","excluded":[]}});
        let b = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"branch":branch,"kind":"PREMISE_CLARIFIED","proposition":format!("Harm clarification {n}"),"evidence":evidence,"previous_question_id":null}],"debt_operations":[],"progress_class":"IMPORTANT_CLARIFICATION","engagement":"answer","next_question":{"text":text,"branch":question_branch,"debt":null,"opens_topic":false,"pending_label":"criterion"},"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false,"strategy":a});
        r.apply(
            &Batch::parse(&b).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: &said,
                reply_text: &text,
                previous_question_heard: true,
            },
        )
        .unwrap();
    };
    let context = |r: &Registry| Context {
        prompt_version: "test".into(),
        registry: r.clone(),
        student_id: Uuid::new_v4(),
        student_text: "because harm matters".into(),
        previous_question_heard: true,
    };
    for n in 1..=3 {
        assert!(loop_guard(&context(&r)).is_none(), "turn {n}");
        turn(
            &mut r,
            if n == 2 { "CLARIFY" } else { "DEEPEN" },
            Some(&branch),
            n,
        );
        assert_eq!(r.drill_streak, n);
    }
    assert!(r.drilling_past_limit());
    let guard = loop_guard(&context(&r)).expect("third refinement on one line raises the guard");
    assert!(guard.contains("LOOP GUARD") && guard.contains("COUNTEREXAMPLE"));
    assert!(guard.contains(&format!("{:?}", r.branches[0].label)));

    // 回答第三個細化問題：即使模型標重要釐清，H 也以無進展計
    let mut unlimited = r.clone();
    unlimited.parameters.drill_limit = None;
    turn(&mut r, "DEEPEN", Some(&branch), 4);
    turn(&mut unlimited, "DEEPEN", Some(&branch), 4);
    assert!(r.scores.h > unlimited.scores.h);
    assert_eq!(r.drill_streak, 4);
    let mut switched = r.clone();
    // 繼續在同一條線打轉：幾回合內 H 到停滯門檻，進入可收斂
    for n in 5..=7 {
        turn(&mut r, "DEEPEN", Some(&branch), n);
    }
    assert!(
        r.scores.h >= r.parameters.stagnation_threshold,
        "{}",
        r.scores.h
    );
    assert_ne!(
        r.candidate,
        socrates_chat_backend::argument_registry::Candidate::Exploring
    );

    // 換成反例：重新計數、不再提醒
    turn(&mut switched, "COUNTEREXAMPLE", Some(&branch), 5);
    assert_eq!(switched.drill_streak, 0);
    assert!(loop_guard(&context(&switched)).is_none());
    turn(&mut switched, "DEEPEN", Some(&branch), 6);
    assert_eq!(switched.drill_streak, 1);
}

#[test]
fn drill_limit_is_off_by_default_and_absent_from_serialized_parameters() {
    let p = Parameters::default();
    assert_eq!(p.drill_limit, None);
    assert!(
        serde_json::to_value(&p)
            .unwrap()
            .get("drill_limit")
            .is_none()
    );
    let r = seeded();
    assert!(
        serde_json::to_value(&r)
            .unwrap()
            .get("drill_streak")
            .is_none()
    );
    for bad in [0, 1, 11] {
        let p = Parameters {
            drill_limit: Some(bad),
            ..Parameters::default()
        };
        assert!(p.validate().is_err(), "{bad}");
    }
}

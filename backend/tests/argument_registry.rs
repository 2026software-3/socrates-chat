use serde_json::json;
use socrates_chat_backend::argument_registry::{Branch, Debt, LedgerEvent, PendingQuestion};
use socrates_chat_backend::exploration_events::DebtType;
use socrates_chat_backend::exploration_events::EventType;
use socrates_chat_backend::{
    argument_registry::{Candidate, Registry, TurnEvidence},
    dialogue_scoring::Parameters,
    exploration_events::Batch,
};
use uuid::Uuid;

fn empty() -> serde_json::Value {
    json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[],"debt_operations":[],
        "progress_class":"NO_PROGRESS","engagement":"answer","next_question":null,"current_topic_status":"open",
        "wrapup_intent":"none","major_change":false,"context_incomplete":false})
}
fn first() -> serde_json::Value {
    let mut b = empty();
    b["branch_operations"] = json!([{"op":"ADD","reference":"a","proposition":"Prefer pulling","label":"Preference","evidence":"prefer"}]);
    b["events"] = json!([{"branch":"a","kind":"CORE_CLAIM","proposition":"Prefer pulling","evidence":"prefer","previous_question_id":null},
        {"branch":"a","kind":"NEW_REASON","proposition":"Personal preference","evidence":"like it","previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"a","kind":"REASON_MISSING","question":"Why is this relevant?","evidence":"prefer","source_event":"event:0","critical":false}]);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b["next_question"] =
        json!({"text":"Why?","branch":"a","debt":null,"opens_topic":false,"pending_label":null});
    b
}
fn apply(
    r: &mut Registry,
    b: serde_json::Value,
    student: Uuid,
    heard: bool,
) -> Result<(), &'static str> {
    r.apply(
        &Batch::parse(&b)?,
        TurnEvidence {
            student_id: student,
            student_text: "I prefer pulling because I like it",
            reply_text: if b["next_question"].is_null() {
                "Thanks."
            } else {
                "Why?"
            },
            previous_question_heard: heard,
        },
    )
    .map(|_| ())
}

#[test]
fn four_repetitions_stall_without_clearing_debt_or_inventing_progress() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    assert_eq!((r.scores.p, r.scores.d, r.scores.h), (15., 10., 0.));
    for _ in 0..4 {
        let mut b = empty();
        b["next_question"] = json!({"text":"Why?","branch":r.branches[0].id,"debt":null,"opens_topic":false,"pending_label":null});
        apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    }
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    assert!((r.scores.h - 0.82149375).abs() < 1e-6);
    assert_eq!((r.scores.p, r.scores.d), (15., 10.));
    // Already streamed question blocks closing even when ready.
    assert!(r.pending_question.is_some());
    apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.reason, "STALLED_INCOMPLETE");
}

#[test]
fn ledger_ids_replay_deterministically_and_retries_are_rejected() {
    let id = Uuid::new_v4();
    let mut a = Registry::new(Parameters::default()).unwrap();
    let mut b = a.clone();
    apply(&mut a, first(), id, true).unwrap();
    apply(&mut b, first(), id, true).unwrap();
    assert_eq!(a, b);
    let snapshot = a.clone();
    assert_eq!(apply(&mut a, first(), id, true), Err("already_evaluated"));
    assert_eq!(a, snapshot);
}

#[test]
fn bad_evidence_foreign_ids_partial_voice_and_limits_are_atomic() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let original = r.clone();
    let mut b = first();
    b["events"][1]["evidence"] = json!("not said");
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("invalid_evidence")
    );
    assert_eq!(r, original);
    assert_eq!(
        apply(&mut r, first(), Uuid::new_v4(), false),
        Err("question_not_heard")
    );
    assert_eq!(r, original);
    let mut b = first();
    b["events"][1]["branch"] = json!(Uuid::new_v4());
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("unknown_branch")
    );
    assert_eq!(r, original);
    let mut b = first();
    b["events"] = json!(vec![b["events"][0].clone(); 9]);
    assert!(Batch::parse(&b).is_err());
}

#[test]
fn refusal_and_unrelated_input_cannot_clear_debts_or_update_h() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let snapshot = r.clone();
    let mut b = empty();
    b["engagement"] = json!("refusal");
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":r.debts[0].id,"evidence":"prefer"}]);
    assert!(apply(&mut r, b, Uuid::new_v4(), true).is_err());
    assert_eq!(r, snapshot);
    for relation in ["off_topic", "uncertain"] {
        let mut b = empty();
        b["relation"] = json!(relation);
        assert!(apply(&mut r, b, Uuid::new_v4(), true).is_err());
        assert_eq!(r, snapshot);
    }
}

#[test]
fn ai_question_alone_does_not_create_a_student_axis() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let mut b = empty();
    b["next_question"] = json!({"text":"Why?","branch":null,"debt":null,"opens_topic":true,"pending_label":"Family obligations"});
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert!(r.branches.is_empty());
    assert_eq!(r.scores.p, 0.);
    assert!(r.pending_question.is_some());
}

#[test]
fn major_new_direction_revokes_ready_without_reentering_in_same_turn() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    r.candidate = Candidate::ConvergeReady;
    r.scores.h = 1.;
    let mut b = first();
    b["major_change"] = json!(true);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::Exploring);
    assert!(r.ready_since_turn.is_none());
}

#[test]
fn same_evidence_cannot_be_scored_as_multiple_facts() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let original = r.clone();
    let mut b = first();
    b["events"][1]["evidence"] = json!("prefer");
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("duplicate_evidence")
    );
    assert_eq!(r, original);
}

#[test]
fn critical_debt_upgrade_revokes_candidate_even_if_model_omits_major_flag() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    r.candidate = Candidate::ConvergeReady;
    let mut b = empty();
    b["debt_operations"] = json!([{"op":"OPEN","branch":r.branches[0].id,"kind":"CORE_CONTRADICTION","question":r.debts[0].question,"evidence":"prefer","source_event":r.events[0].id,"critical":true}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.debts.len(), 1);
    assert!(r.debts[0].critical);
    assert_eq!(r.candidate, Candidate::Exploring);
}

#[test]
fn empty_context_cannot_advance_to_wrapping_even_with_high_stagnation() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    for _ in 0..10 {
        apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    }
    assert_ne!(r.candidate, Candidate::WrappingUp);
    assert!(r.branches.is_empty());
}

#[test]
fn visible_question_cannot_be_omitted_from_pending_metadata() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    assert_eq!(
        r.apply(
            &Batch::parse(&empty()).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "Synthetic",
                reply_text: "Why?",
                previous_question_heard: true
            }
        ),
        Err("missing_question_binding")
    );
}

#[test]
fn canonical_duplicates_do_not_score_twice_and_retraction_preserves_history() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let mut b = empty();
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"NEW_REASON","proposition":"  PERSONAL preference  ","evidence":"like it","previous_question_id":null}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 15.);
    assert_eq!(r.events.len(), 2);
    let mut b = empty();
    b["branch_operations"] =
        json!([{"op":"RETRACT","branch":r.branches[0].id,"evidence":"prefer"}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 0.);
    assert_eq!(r.scores.d, 0.);
    assert_eq!(r.events.len(), 2);
    assert!(r.events.iter().all(|e| !e.active));
    assert_eq!(r.debts[0].status, "withdrawn");
}

#[test]
fn merge_keeps_earliest_axis_and_recomputes_uncapped_ledger_with_deduplication() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    for (order, name) in ["early", "later"].into_iter().enumerate() {
        r.branches.push(Branch {
            id: name.into(),
            proposition: name.into(),
            label: name.into(),
            status: "active".into(),
            created_order: order,
            evidence_refs: vec![],
            score: 0.,
            debt: 0.,
            revised_at: 0.,
            superseded_by: None,
        });
        for n in 0..12 {
            r.events.push(LedgerEvent {
                id: format!("{name}-{n}"),
                student_message_id: Uuid::new_v4(),
                branch: name.into(),
                kind: EventType::NewReason,
                proposition: format!("fact-{n}"),
                evidence: "prefer".into(),
                question_id: None,
                active: true,
            });
        }
    }
    r.recompute().unwrap();
    assert_eq!(r.scores.p, 200.);
    let mut b = empty();
    b["branch_operations"] =
        json!([{"op":"MERGE","branch":"early","into":"later","evidence":"prefer"}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 100.);
    assert_eq!(r.branches[0].status, "active");
    assert_eq!(r.branches[1].status, "merged");
    // Removing three facts below the cap must use underlying ledger, not 100 - 30.
    for e in &mut r.events {
        if ["fact-0", "fact-1", "fact-2"].contains(&e.proposition.as_str()) {
            e.active = false;
        }
    }
    r.recompute().unwrap();
    assert_eq!(r.scores.p, 90.);
}

#[test]
fn resolving_one_debt_requires_matching_new_evidence_not_an_unrelated_answer() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let original = r.clone();
    let mut b = empty();
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":r.debts[0].id,"evidence":"prefer"}]);
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("unsupported_debt_resolution")
    );
    assert_eq!(r, original);
}

#[test]
fn same_words_can_answer_a_new_counterexample_when_meaning_and_question_are_new() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let pending = r.pending_question.as_ref().unwrap().id.clone();
    let mut b = empty();
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"COUNTEREXAMPLE_ANSWERED","proposition":"Preference also survives family exception","evidence":"prefer","previous_question_id":pending}]);
    b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 30.);
    assert_eq!(r.scores.d, 10.);
    // 線上已有 P 15，這次的進展打折：0.75 × e^(−15/60)
    let gain = 0.75 * (-15. / socrates_chat_backend::dialogue_scoring::SATURATION_TAU).exp();
    assert!((r.scores.h - 0.35 * (1. - gain)).abs() < 1e-9);
}

#[test]
fn incremental_branch_cache_matches_full_ledger_replay() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    for n in 0..16 {
        let text = format!("synthetic distinct reason {n}");
        let mut b = empty();
        b["events"] = json!([{"branch":r.branches[0].id,"kind":"NEW_REASON","proposition":text,"evidence":text,"previous_question_id":null}]);
        r.apply(
            &Batch::parse(&b).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: &text,
                reply_text: "Thanks.",
                previous_question_heard: true,
            },
        )
        .unwrap();
        let mut replay = r.clone();
        replay.recompute().unwrap();
        assert_eq!(r.scores, replay.scores);
        assert_eq!(r.branches, replay.branches);
        assert_eq!(r.branches[0].evidence_refs.len(), n + 2);
    }
}

#[test]
fn t21_crossing_threshold_preserves_an_already_streamed_new_topic_without_policy_violation() {
    let parameters = Parameters {
        theta_p: 0.,
        theta_d: 0.,
        theta_h: 0.,
        bias: 2.,
        ..Parameters::default()
    };
    let mut r = Registry::new(parameters).unwrap();
    let mut b = first();
    b["next_question"] = json!({"text":"Why?","branch":null,"debt":null,"opens_topic":true,"pending_label":"Another issue"});
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    assert_eq!(r.reason, "threshold_reached");
    assert!(r.pending_question.as_ref().unwrap().opens_topic);
    assert_eq!(r.branches.len(), 1);
    assert_eq!(r.scores.d, 10.);
}

fn ready_registry() -> Registry {
    let parameters = Parameters {
        theta_p: 0.,
        theta_d: 0.,
        theta_h: 0.,
        bias: 2.,
        ..Parameters::default()
    };
    let mut r = Registry::new(parameters).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    r
}

#[test]
fn t28_exact_ready_exit_and_stagnation_thresholds_are_inclusive() {
    let mut r = Registry::new(Parameters {
        theta_p: 0.,
        theta_d: 0.,
        theta_h: 0.,
        bias: 0.,
        ready_threshold: 0.5,
        ..Parameters::default()
    })
    .unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.f, 0.5);
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);

    r.parameters.ready_threshold = 0.7;
    r.parameters.exit_threshold = Some(0.5);
    apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);

    let mut stalled = Registry::new(Parameters {
        beta: 0.5,
        stagnation_threshold: 0.5,
        theta_p: 0.,
        theta_d: 0.,
        theta_h: 0.,
        bias: -2.,
        ..Parameters::default()
    })
    .unwrap();
    apply(&mut stalled, first(), Uuid::new_v4(), true).unwrap();
    assert_eq!(stalled.scores.h, 0.);
    apply(&mut stalled, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(stalled.scores.h, 0.5);
    assert_eq!(stalled.candidate, Candidate::ConvergeReady);
}

#[test]
fn t22_ready_does_not_treat_an_indebted_topic_as_completed() {
    let mut r = ready_registry();
    let mut b = empty();
    b["current_topic_status"] = json!("clarified");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    assert_eq!(r.reason, "finish_current_topic");
    assert_eq!(r.scores.d, 10.);
}

#[test]
fn t15_critical_debt_survives_a_stalled_incomplete_candidate() {
    let mut r = ready_registry();
    r.scores.h = 1.;
    r.debts[0].critical = true;
    apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.reason, "STALLED_INCOMPLETE");
    assert!(r.debts[0].critical);
    assert_eq!(r.debts[0].status, "open");
}

#[test]
fn t19_a_low_scoring_single_tested_claim_has_no_minimum_score_gate() {
    let mut r = Registry::new(Parameters {
        theta_p: 0.,
        theta_d: 0.,
        theta_h: 0.,
        bias: 2.,
        ..Parameters::default()
    })
    .unwrap();
    let mut b = first();
    b["debt_operations"] = json!([]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    let mut b = empty();
    b["current_topic_status"] = json!("clarified");
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"BOUNDARY_CONFIRMED","proposition":"A specific applicability boundary","evidence":"prefer","previous_question_id":r.pending_question.as_ref().unwrap().id}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 25.);
    assert_eq!(r.scores.d, 0.);
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.reason, "NATURAL_CONVERGENCE");
}

#[test]
fn t20_ambiguous_confirmation_and_refusal_never_force_end_or_immediately_prompt_again() {
    let mut r = ready_registry();
    r.candidate = Candidate::WrappingUp;
    r.scores.h = 0.9;
    let mut b = empty();
    b["engagement"] = json!("ambiguous");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.scores.h, 0.9);
    assert_eq!(r.reason, "awaiting_explicit_confirmation");
    let mut b = empty();
    b["engagement"] = json!("continue");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::Exploring);
    assert!(r.confirmation_declined);
    apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::Exploring);
}

#[test]
fn t23_ordinary_reason_does_not_revoke_ready_even_with_an_unsupported_major_flag() {
    let mut r = ready_registry();
    let mut b = empty();
    b["major_change"] = json!(true);
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"NEW_REASON","proposition":"Additional supporting reason","evidence":"like it","previous_question_id":null}]);
    b["next_question"] = json!({"text":"Why?","branch":r.branches[0].id,"debt":null,"opens_topic":false,"pending_label":null});
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    assert_eq!(r.reason, "finish_current_topic");
}

#[test]
fn t25_a_newly_answered_topic_does_not_inherit_the_previous_topics_local_stagnation() {
    let mut r = ready_registry();
    r.scores.h = 1.;
    r.local_no_progress = 10;
    r.local_explorations = 10;
    let question = r.pending_question.as_mut().unwrap();
    question.branch = None;
    question.opens_topic = true;
    question.pending_label = Some("Other topic".into());
    let mut b = empty();
    b["branch_operations"] = json!([{"op":"ADD","reference":"new","proposition":"Independent new core claim","label":"New topic","evidence":"prefer"}]);
    b["events"] = json!([{"branch":"new","kind":"CORE_CLAIM","proposition":"Independent new core claim","evidence":"prefer","previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"new","kind":"REASON_MISSING","question":"What supports this new claim?","evidence":"prefer","source_event":"event:0","critical":false}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.active_topic_id.as_ref(), Some(&r.branches[1].id));
    assert_eq!(r.local_no_progress, 0);
    assert_eq!(r.local_explorations, 0);
    assert!((r.scores.h - 0.65).abs() < 1e-6);
    assert_eq!(r.candidate, Candidate::ConvergeReady);
}

#[test]
fn t28_hysteresis_is_optional_and_does_not_silently_replace_the_default_exit_rule() {
    assert!(Parameters::default().exit_threshold.is_none());
    for (exit, expected) in [
        (None, Candidate::Exploring),
        (Some(0.5), Candidate::ConvergeReady),
    ] {
        let parameters = Parameters {
            theta_p: 0.,
            theta_d: 0.,
            theta_h: 0.,
            bias: 1.5_f64.ln(),
            exit_threshold: exit,
            ..Parameters::default()
        };
        let mut r = Registry::new(parameters).unwrap();
        r.candidate = Candidate::ConvergeReady;
        r.scores.h = 1.;
        apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
        assert!((r.scores.f - 0.6).abs() < 1e-6);
        assert!(r.scores.h < 0.8);
        assert_eq!(r.candidate, expected);
    }
}

fn answer_counterexample(
    r: &mut Registry,
    proposition: &str,
    resolve: &str,
) -> Result<(), &'static str> {
    let mut b = empty();
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"COUNTEREXAMPLE_ANSWERED","proposition":proposition,"evidence":"prefer","previous_question_id":r.pending_question.as_ref().unwrap().id}]);
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":resolve,"evidence":"prefer"}]);
    apply(r, b, Uuid::new_v4(), true)
}

#[test]
fn t02_same_literal_answer_to_distinct_counterexamples_closes_only_each_corresponding_debt() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let mut b = first();
    b["debt_operations"] = json!([]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    for (question, proposition) in [
        (
            "Would you still pull for a relative?",
            "Preference holds in the family case",
        ),
        (
            "Would you still pull if it had no effect?",
            "Preference holds without causal effect",
        ),
    ] {
        // A controlled prefix containing an actually asked counterexample and its unique debt.
        let debt_id = Uuid::new_v4().to_string();
        r.debts.push(Debt {
            id: debt_id.clone(),
            branch: r.branches[0].id.clone(),
            kind: DebtType::CounterexampleUnanswered,
            question: question.into(),
            source_event_id: r.events[0].id.clone(),
            status: "open".into(),
            evidence: "prefer".into(),
            critical: false,
            weight_version: r.parameters.version.clone(),
        });
        r.pending_question = Some(PendingQuestion {
            id: Uuid::new_v4().to_string(),
            text: question.into(),
            branch: Some(r.branches[0].id.clone()),
            opens_topic: false,
            debt: Some(debt_id.clone()),
            pending_label: None,
        });
        r.recompute().unwrap();
        assert_eq!(r.scores.d, 15.);
        answer_counterexample(&mut r, proposition, &debt_id).unwrap();
        assert_eq!(r.scores.d, 0.);
        assert_eq!(r.debts.last().unwrap().status, "resolved");
    }
    assert_eq!(r.scores.p, 45.);
    assert!(r.scores.h < 0.8);
}

#[test]
fn t02_answer_to_one_counterexample_cannot_clear_another_debt_of_the_same_type_and_branch() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    r.debts[0].kind = DebtType::CounterexampleUnanswered;
    r.pending_question.as_mut().unwrap().debt = Some(r.debts[0].id.clone());
    let mut other = r.debts[0].clone();
    other.id = Uuid::new_v4().to_string();
    other.question = "An earlier different counterexample".into();
    let other_id = other.id.clone();
    r.debts.push(other);
    r.recompute().unwrap();
    let before = r.clone();
    assert_eq!(
        answer_counterexample(&mut r, "Answer to current example", &other_id),
        Err("debt_question_mismatch")
    );
    assert_eq!(r, before);
}

#[test]
fn newly_opened_debt_can_bind_the_visible_next_question_in_the_same_response() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let mut b = first();
    b["next_question"]["debt"] = json!("debt:0");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(
        r.pending_question.as_ref().unwrap().debt.as_deref(),
        Some(r.debts[0].id.as_str())
    );
    let mut invalid = first();
    invalid["next_question"]["debt"] = json!("debt:99");
    let mut empty = Registry::new(Parameters::default()).unwrap();
    let before = empty.clone();
    assert_eq!(
        apply(&mut empty, invalid, Uuid::new_v4(), true),
        Err("unknown_target_debt")
    );
    assert_eq!(empty, before);
}

#[test]
fn a_duplicate_open_binds_the_question_to_the_retained_debt() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let mut b = first();
    let mut duplicate = b["debt_operations"][0].clone();
    duplicate["question"] = json!("WHY  is this relevant?");
    b["debt_operations"].as_array_mut().unwrap().push(duplicate);
    b["next_question"]["debt"] = json!("debt:1");

    apply(&mut r, b, Uuid::new_v4(), true).unwrap();

    assert_eq!(r.debts.len(), 1);
    assert_eq!(
        r.pending_question.unwrap().debt.as_ref(),
        Some(&r.debts[0].id)
    );
}

#[test]
fn a_mismatched_question_rejects_the_entire_turn_before_resolving_references() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    let before = r.clone();
    let mut b = first();
    b["next_question"]["text"] = json!("What else?");
    b["next_question"]["branch"] = json!("unknown");

    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("question_reply_mismatch")
    );
    assert_eq!(r, before);
}

fn eighty_point_prefix() -> Registry {
    let mut r = ready_registry();
    r.debts[0].status = "resolved".into();
    for (i, kind) in [
        EventType::PremiseClarified,
        EventType::CounterexampleAnswered,
        EventType::PremiseClarified,
        EventType::NewReason,
        EventType::NewReason,
    ]
    .into_iter()
    .enumerate()
    {
        r.events.push(LedgerEvent {
            id: Uuid::new_v4().to_string(),
            student_message_id: Uuid::new_v4(),
            branch: r.branches[0].id.clone(),
            kind,
            proposition: format!("Distinct prefix fact {i}"),
            evidence: "Synthetic prefix evidence".into(),
            question_id: Some(Uuid::new_v4().to_string()),
            active: true,
        });
    }
    r.recompute().unwrap();
    assert_eq!(r.scores.p, 80.);
    assert_eq!(r.scores.d, 0.);
    r
}

fn add_independent_topic(r: &mut Registry, label: &str) {
    let claim = format!("Independent {label} claim");
    let mut b = empty();
    b["branch_operations"] =
        json!([{"op":"ADD","reference":"new","proposition":claim,"label":label,"evidence":claim}]);
    b["events"] = json!([{"branch":"new","kind":"CORE_CLAIM","proposition":claim,"evidence":claim,"previous_question_id":null}]);
    b["debt_operations"] = json!([{"op":"OPEN","branch":"new","kind":"REASON_MISSING","question":format!("What supports {label}?"),"evidence":claim,"source_event":"event:0","critical":false}]);
    b["major_change"] = json!(true);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b["next_question"] = json!({"text":"Why?","branch":"new","debt":"debt:0","opens_topic":false,"pending_label":null});
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: &claim,
            reply_text: "Why?",
            previous_question_heard: true,
        },
    )
    .unwrap();
}

#[test]
fn t03_deep_branch_then_new_branch_has_the_published_80_85_120_totals() {
    let mut r = eighty_point_prefix();
    add_independent_topic(&mut r, "family");
    assert_eq!((r.scores.p, r.scores.d), (85., 10.));
    assert_eq!(r.candidate, Candidate::Exploring);
    assert!(r.ready_since_turn.is_none());
    let branch = r.branches[1].id.clone();
    let debt = r.debts.last().unwrap().id.clone();
    let mut b = empty();
    b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
    b["events"] = json!([
        {"branch":branch,"kind":"NEW_REASON","proposition":"Care justifies special consideration","evidence":"care","previous_question_id":null},
        {"branch":branch,"kind":"PREMISE_CLARIFIED","proposition":"A special responsibility is assumed","evidence":"responsibility","previous_question_id":null},
        {"branch":branch,"kind":"BOUNDARY_CONFIRMED","proposition":"The obligation has a limited scope","evidence":"scope","previous_question_id":r.pending_question.as_ref().unwrap().id}]);
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":debt,"evidence":"care"}]);
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: Uuid::new_v4(),
            student_text: "care responsibility scope",
            reply_text: "Thanks.",
            previous_question_heard: true,
        },
    )
    .unwrap();
    assert_eq!((r.scores.p, r.scores.d), (120., 0.));
    assert_eq!(r.branches[1].score, 40.);
}

#[test]
fn t04_many_shallow_branches_and_a_high_classifier_cannot_hide_unresolved_debt() {
    let mut r = eighty_point_prefix();
    for n in 0..5 {
        add_independent_topic(&mut r, &format!("shallow-{n}"));
    }
    assert_eq!((r.scores.p, r.scores.d), (105., 50.));
    assert!(r.scores.f >= r.parameters.ready_threshold);
    let mut b = empty();
    b["current_topic_status"] = json!("clarified");
    apply(&mut r, b.clone(), Uuid::new_v4(), true).unwrap();
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    assert_ne!(r.reason, "NATURAL_CONVERGENCE");
    assert_eq!(r.debts.iter().filter(|d| d.status == "open").count(), 5);
}

#[test]
fn t06_revision_invalidates_old_evidence_and_replaces_only_the_explicitly_withdrawn_debt() {
    let mut r = ready_registry();
    let branch = r.branches[0].id.clone();
    let original_debt = r.debts[0].id.clone();
    let original_events: Vec<_> = r.events.iter().map(|e| e.id.clone()).collect();
    let student = Uuid::new_v4();
    let mut b = empty();
    b["branch_operations"] = json!([{"op":"REVISE","branch":branch,"proposition":"Oppose pulling","label":"Opposition","evidence":"oppose pulling","invalidate_events":original_events}]);
    b["events"] = json!([{"branch":branch,"kind":"CORE_CLAIM","proposition":"Oppose pulling","evidence":"oppose pulling","previous_question_id":null}]);
    b["debt_operations"] = json!([
        {"op":"WITHDRAW","debt":original_debt,"evidence":"oppose pulling"},
        {"op":"OPEN","branch":branch,"kind":"REASON_MISSING","question":"Why oppose pulling?","evidence":"oppose pulling","source_event":"event:0","critical":false}]);
    b["major_change"] = json!(true);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    r.apply(
        &Batch::parse(&b).unwrap(),
        TurnEvidence {
            student_id: student,
            student_text: "I now oppose pulling",
            reply_text: "Thanks.",
            previous_question_heard: true,
        },
    )
    .unwrap();
    assert_eq!((r.scores.p, r.scores.d), (5., 10.));
    assert_eq!(r.candidate, Candidate::Exploring);
    assert_eq!(r.branches[0].id, branch);
    assert_eq!(r.branches[0].created_order, 0);
    assert_eq!(r.events.len(), 3);
    assert!(r.events[..2].iter().all(|e| !e.active));
    assert_eq!(r.debts[0].status, "withdrawn");
    assert_eq!(r.debts[1].status, "open");
    assert_ne!(r.debts[1].id, original_debt);
    assert!(r.branches[0].evidence_refs.contains(&student));
}

#[test]
fn t06_invalid_revision_evidence_ids_reject_the_whole_batch_atomically() {
    let original = ready_registry();
    for (ids, reason) in [
        (vec![Uuid::new_v4().to_string()], "unknown_event"),
        (vec![original.events[0].id.clone(); 2], "duplicate_event"),
    ] {
        let mut r = original.clone();
        let mut b = empty();
        b["branch_operations"] = json!([{"op":"REVISE","branch":r.branches[0].id,"proposition":"Revised claim","label":"Revision","evidence":"prefer","invalidate_events":ids}]);
        assert_eq!(apply(&mut r, b, Uuid::new_v4(), true), Err(reason));
        assert_eq!(r, original);
    }
}

fn local_registry() -> Registry {
    let original = ready_registry();
    let mut value = serde_json::to_value(original).unwrap();
    value["local_autonomy"] = json!(true);
    serde_json::from_value(value).unwrap()
}

#[test]
fn local_model_closes_a_finished_topic_without_confirmation_or_extra_debt_counterexample_gates() {
    let mut r = local_registry();
    assert_eq!(r.scores.d, 10.);
    let mut b = empty();
    b["current_topic_status"] = json!("clarified");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.debts[0].status, "open");
    assert_eq!(r.reason, "MODEL_THRESHOLD_TOPIC_FINISHED");
}

#[test]
fn local_model_keeps_a_streamed_question_and_revokes_when_the_model_threshold_no_longer_holds() {
    let mut r = local_registry();
    let mut b = empty();
    b["current_topic_status"] = json!("clarified");
    b["next_question"] = json!({"text":"Why?","branch":r.branches[0].id,"debt":null,"opens_topic":false,"pending_label":null});
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    r.parameters.bias = -2.;
    apply(&mut r, empty(), Uuid::new_v4(), true).unwrap();
    assert_eq!(r.candidate, Candidate::Exploring);
    assert!(r.ready_since_turn.is_none());
}

#[test]
fn local_new_direction_is_not_an_extra_veto_when_the_model_threshold_still_holds() {
    let mut r = local_registry();
    add_independent_topic(&mut r, "family");
    assert!(r.scores.f >= r.parameters.ready_threshold);
    assert_eq!(r.candidate, Candidate::ConvergeReady);
}

#[test]
fn local_h_threshold_does_not_require_an_extra_local_stagnation_counter() {
    let mut r = local_registry();
    r.parameters.bias = -4.;
    r.scores.h = 1.;
    r.local_explorations = 0;
    r.local_no_progress = 0;
    let mut b = empty();
    b["current_topic_status"] = json!("stalled");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert!(r.scores.f < r.parameters.ready_threshold);
    assert!(r.scores.h >= r.parameters.stagnation_threshold);
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.debts[0].status, "open");
}

#[test]
fn boundary_event_cannot_clear_counterexample_but_matching_answer_can() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    r.debts[0].kind = DebtType::CounterexampleUnanswered;
    r.pending_question.as_mut().unwrap().debt = Some(r.debts[0].id.clone());
    let before = r.clone();
    let mut b = empty();
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"BOUNDARY_CONFIRMED","proposition":"Preference survives the specific challenge scenario","evidence":"prefer","previous_question_id":r.pending_question.as_ref().unwrap().id}]);
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":r.debts[0].id,"evidence":"prefer"}]);
    b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
    assert_eq!(
        apply(&mut r, b.clone(), Uuid::new_v4(), true),
        Err("unsupported_debt_resolution")
    );
    assert_eq!(
        r, before,
        "invalid analysis is atomic and never partially scored"
    );
    b["events"][0]["kind"] = json!("COUNTEREXAMPLE_ANSWERED");
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.debts[0].status, "resolved");
    assert_eq!(r.scores.d, 0.);
    assert_eq!(r.scores.p, before.scores.p + 15.);
}

#[test]
fn followup_debt_can_reference_existing_evidence_without_inventing_progress() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let before = r.clone();
    let mut b = empty();
    b["debt_operations"] = json!([{"op":"OPEN","branch":r.branches[0].id,"kind":"BOUNDARY_UNCLEAR","question":"Does preference hold for every consequence?","evidence":"like it","source_event":"event:0","critical":false}]);
    b["next_question"] = json!({"text":"Why?","branch":r.branches[0].id,"debt":"debt:0","opens_topic":false,"pending_label":null});
    assert_eq!(
        apply(&mut r, b.clone(), Uuid::new_v4(), true),
        Err("unknown_source_event")
    );
    assert_eq!(r, before);
    b["debt_operations"][0]["source_event"] = json!(r.events[1].id);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.events.len(), before.events.len());
    assert_eq!(r.scores.p, before.scores.p);
    assert_eq!(r.scores.d, before.scores.d + 5.);
    assert_eq!(r.debts.last().unwrap().source_event_id, before.events[1].id);
}

#[test]
fn repeated_reason_with_canonical_meaning_does_not_gain_points_under_another_category() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let before = r.clone();
    for kind in ["NEW_REASON", "PREMISE_CLARIFIED"] {
        let mut b = empty();
        b["events"] = json!([{"branch":r.branches[0].id,"kind":kind,"proposition":before.events[1].proposition,"evidence":"prefer","previous_question_id":null}]);
        apply(&mut r, b, Uuid::new_v4(), true).unwrap();
        assert_eq!(r.scores.p, before.scores.p);
        assert_eq!(r.events.len(), before.events.len());
    }
}

#[test]
fn raw_observation_keeps_growing_past_axis_cap_without_changing_decision_math() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let branch = r.branches[0].id.clone();
    for i in 0..12 {
        let mut b = empty();
        b["events"] = json!([{"branch":branch,"kind":"NEW_REASON","proposition":format!("Additional fact {i}"),"evidence":"like it","previous_question_id":null}]);
        apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    }
    let scores = r.scores;
    let raw = r.raw_axis_scores();
    assert_eq!(raw[&branch], 135.);
    assert_eq!(r.scores.p, 100.);
    assert_eq!(r.scores, scores);
    r.events.last_mut().unwrap().active = false;
    assert_eq!(r.raw_axis_scores()[&branch], 125.);
}

#[test]
fn uncapped_axis_profile_accumulates_and_retracts_without_changing_legacy_snapshots() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    for i in 0..12 {
        let mut b = empty();
        b["events"] = json!([{"branch":r.branches[0].id,"kind":"NEW_REASON","proposition":format!("Independent supporting fact {i}"),"evidence":"like it","previous_question_id":null}]);
        apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    }
    let legacy = r.clone();
    assert_eq!(legacy.scores.p, 100.);
    let mut profile = serde_json::to_value(&r.parameters).unwrap();
    profile["uncapped_axes"] = json!(true);
    profile["theta_p"] = json!(1.);
    r.parameters = serde_json::from_value(profile).expect("explicit uncapped experiment profile");
    r.recompute().unwrap();
    assert_eq!(r.scores.p, 135.);
    assert_eq!(r.branches[0].score, 135.);
    assert_eq!(legacy.scores.p, 100.);
    let mut b = empty();
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"NEW_REASON","proposition":"Independent supporting fact 0","evidence":"like it","previous_question_id":null}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 135., "duplicates remain unscored");
    let mut b = empty();
    b["branch_operations"] =
        json!([{"op":"RETRACT","branch":r.branches[0].id,"evidence":"prefer"}]);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.scores.p, 0.);
    let mut old = serde_json::to_value(&legacy.parameters).unwrap();
    old.as_object_mut().unwrap().remove("uncapped_axes");
    assert_eq!(
        serde_json::from_value::<Parameters>(old).unwrap(),
        legacy.parameters
    );
}

fn enable_validated_updates(r: &mut Registry) {
    let mut p = serde_json::to_value(&r.parameters).unwrap();
    p["validated_evidence_updates"] = json!(true);
    r.parameters = serde_json::from_value(p).expect("versioned validated evidence profile");
    r.local_autonomy = true;
}

#[test]
fn overstated_progress_keeps_valid_events_but_never_invents_unobserved_h() {
    let mut legacy = Registry::new(Parameters::default()).unwrap();
    apply(&mut legacy, first(), Uuid::new_v4(), true).unwrap();
    let mut b = empty();
    b["events"] = json!([{"branch":legacy.branches[0].id,"kind":"NEW_REASON","proposition":"Another supported reason","evidence":"like it","previous_question_id":null}]);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    assert_eq!(
        apply(&mut legacy, b.clone(), Uuid::new_v4(), true),
        Err("unsupported_progress")
    );
    let mut r = legacy.clone();
    enable_validated_updates(&mut r);
    let h = r.scores.h;
    let e = r
        .apply(
            &Batch::parse(&b).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "I like it",
                reply_text: "Understood.",
                previous_question_heard: true,
            },
        )
        .unwrap();
    assert_eq!(r.scores.p, 25.);
    assert!(e.progress_observed);
    // 新理由落在已有 P 15 的線上，進展打折
    let gain = 0.5 * socrates_chat_backend::dialogue_scoring::saturation_factor(15., 0.);
    assert!(
        (r.scores.h - (r.parameters.beta * h + (1. - r.parameters.beta) * (1. - gain))).abs()
            < 1e-12
    );
    let mut empty_batch = empty();
    empty_batch["progress_class"] = json!("MINOR_CLARIFICATION");
    empty_batch["current_topic_status"] = json!("clarified");
    let h = r.scores.h;
    let e = r
        .apply(
            &Batch::parse(&empty_batch).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: "Maybe",
                reply_text: "Understood.",
                previous_question_heard: true,
            },
        )
        .unwrap();
    assert!(!e.progress_observed);
    assert_eq!(r.scores.h, h);
    assert_ne!(r.candidate, Candidate::WrappingUp);
    assert!(r.partial);
}

#[test]
fn cross_turn_resolution_needs_explicit_current_evidence_link() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    enable_validated_updates(&mut r);
    r.debts[0].kind = DebtType::BoundaryUnclear;
    let mut b = empty();
    b["events"] = json!([{"branch":r.branches[0].id,"kind":"BOUNDARY_CONFIRMED","proposition":"Preference is limited to harmless actions","evidence":"like it","previous_question_id":r.pending_question.as_ref().unwrap().id}]);
    b["progress_class"] = json!("IMPORTANT_CLARIFICATION");
    b["debt_operations"] = json!([{"op":"RESOLVE","debt":r.debts[0].id,"evidence":"like it"}]);
    let before = r.clone();
    assert_eq!(
        apply(&mut r, b.clone(), Uuid::new_v4(), true),
        Err("debt_question_mismatch")
    );
    assert_eq!(r, before);
    b["debt_operations"][0]["supporting_event"] = json!("event:0");
    b["debt_operations"][0]["resolution_reason"] =
        json!("This answer specifies the applicability limit of the earlier claim");
    let mut wrong = b.clone();
    wrong["debt_operations"][0]["supporting_event"] = json!(r.events[0].id);
    assert_eq!(
        apply(&mut r, wrong, Uuid::new_v4(), true),
        Err("unsupported_debt_resolution")
    );
    assert_eq!(r, before);
    let mut missing_reason = b.clone();
    missing_reason["debt_operations"][0]["resolution_reason"] = json!("");
    assert_eq!(
        apply(&mut r, missing_reason, Uuid::new_v4(), true),
        Err("missing_resolution_reason")
    );
    assert_eq!(r, before);
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert_eq!(r.debts[0].status, "resolved");
}

#[test]
fn ambiguous_clarification_retains_only_the_verified_existing_debt_without_scoring() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    enable_validated_updates(&mut r);
    r.pending_question.as_mut().unwrap().debt = Some(r.debts[0].id.clone());
    let before = r.clone();
    let mut b = empty();
    b["relation"] = json!("uncertain");
    b["context_incomplete"] = json!(true);
    b["engagement"] = json!("ambiguous");
    b["next_question"] = json!({"text":"Why?","branch":r.branches[0].id,"debt":r.debts[0].id,"opens_topic":false,"pending_label":"clarify"});
    let batch = Batch::parse(&b).unwrap();
    assert!(r.bind_verified_clarification(&batch, Uuid::new_v4(), "Why?"));
    assert_eq!(r.scores, before.scores);
    assert_eq!(r.events, before.events);
    assert_eq!(r.debts, before.debts);
    assert_eq!(
        r.pending_question.as_ref().unwrap().debt,
        before.pending_question.as_ref().unwrap().debt
    );
    b["next_question"]["debt"] = json!("unknown-target");
    assert!(!r.bind_verified_clarification(&Batch::parse(&b).unwrap(), Uuid::new_v4(), "Why?"));
    b["next_question"]["debt"] = json!(r.debts[0].id);
    assert!(!r.bind_verified_clarification(
        &Batch::parse(&b).unwrap(),
        Uuid::new_v4(),
        "A different question?"
    ));
    b["relation"] = json!("off_topic");
    assert!(!r.bind_verified_clarification(&Batch::parse(&b).unwrap(), Uuid::new_v4(), "Why?"));
}

fn reason_on(branch: &str, proposition: &str) -> serde_json::Value {
    let mut b = empty();
    b["events"] = json!([{"branch":branch,"kind":"NEW_REASON","proposition":proposition,"evidence":"because","previous_question_id":null}]);
    b["progress_class"] = json!("NEW_REASON");
    b
}

#[test]
fn new_content_on_a_deep_line_counts_less_toward_h() {
    use socrates_chat_backend::dialogue_scoring::SATURATION_TAU;
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let branch = r.branches[0].id.clone();
    let (mut expected, mut undiscounted) = (r.scores.h, r.scores.h);
    for i in 0..6 {
        let p_before = r.branches[0].score;
        apply(
            &mut r,
            reason_on(&branch, &format!("Reason {i}")),
            Uuid::new_v4(),
            true,
        )
        .unwrap();
        let gain = 0.5 * (-p_before / SATURATION_TAU).exp();
        expected = 0.65 * expected + 0.35 * (1. - gain);
        undiscounted = 0.65 * undiscounted + 0.35 * 0.5;
        assert!(
            (r.scores.h - expected).abs() < 1e-9,
            "turn {i}: {} vs {expected}",
            r.scores.h
        );
    }
    assert_eq!(r.branches[0].score, 75.);
    // 不打折時 H 收斂在 1 − 0.5；打折後同一條線越挖越深，H 繼續往上
    assert!(r.scores.h > undiscounted + 0.15);
    assert_eq!(r.branches[0].revised_at, 0.);
}

#[test]
fn a_revised_stance_restarts_the_line_and_core_claims_are_not_discounted() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let branch = r.branches[0].id.clone();
    for i in 0..5 {
        apply(
            &mut r,
            reason_on(&branch, &format!("Reason {i}")),
            Uuid::new_v4(),
            true,
        )
        .unwrap();
    }
    assert_eq!(r.branches[0].score, 65.);

    // 改寫立場那回合不打折，之後從改寫時的 P 重新起算
    let mut b = reason_on(&branch, "Life outweighs the rule");
    b["branch_operations"] = json!([{"op":"REVISE","branch":branch,"proposition":"Revised claim","label":"Revision","evidence":"prefer","invalidate_events":[]}]);
    let h = r.scores.h;
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert!((r.scores.h - (0.65 * h + 0.35 * 0.5)).abs() < 1e-9);
    assert_eq!(r.branches[0].revised_at, r.branches[0].score);
    let h = r.scores.h;
    apply(
        &mut r,
        reason_on(&branch, "Fresh reason after revising"),
        Uuid::new_v4(),
        true,
    )
    .unwrap();
    assert!((r.scores.h - (0.65 * h + 0.35 * 0.5)).abs() < 1e-9);
    let saved = serde_json::to_value(&r).unwrap();
    assert!(saved["branches"][0]["revised_at"].as_f64().unwrap() > 0.);

    // 新的核心主張不打折
    let mut b = empty();
    b["events"] = json!([{"branch":branch,"kind":"CORE_CLAIM","proposition":"A new core claim","evidence":"pulling","previous_question_id":null}]);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    let h = r.scores.h;
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();
    assert!((r.scores.h - 0.65 * h).abs() < 1e-9);
}

fn asked_on(branch: &str, proposition: &str) -> serde_json::Value {
    let mut b = reason_on(branch, proposition);
    b["next_question"] =
        json!({"text":"Why?","branch":branch,"debt":null,"opens_topic":false,"pending_label":null});
    b
}

fn supersede(old: &str) -> serde_json::Value {
    let mut b = empty();
    b["branch_operations"] = json!([{"op":"ADD","reference":"n","proposition":"Life outweighs the rule","label":"Life first","evidence":"because I like it","supersedes":old}]);
    b["events"] = json!([{"branch":"n","kind":"CORE_CLAIM","proposition":"Life outweighs the rule","evidence":"because I like it","previous_question_id":null}]);
    b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
    b["major_change"] = json!(true);
    b["next_question"] =
        json!({"text":"Why?","branch":"n","debt":null,"opens_topic":false,"pending_label":null});
    b
}

/// staging 2026-12-10 第七輪漢斯場：學生改採新立場時模型開了新線，舊線仍是「討論中」且分數最高，
/// 之後的內容又記回舊線、AI 回頭重問舊線的題目。改採新立場時舊線標成已修正、保留作紀錄，之後只能記到新線。
#[test]
fn a_new_stance_supersedes_the_old_line_which_stays_as_history() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    r.parameters.drill_limit = Some(3);
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let old = r.branches[0].id.clone();
    for i in 0..3 {
        apply(
            &mut r,
            asked_on(&old, &format!("Reason {i}")),
            Uuid::new_v4(),
            true,
        )
        .unwrap();
    }
    assert!(r.drilling_past_limit());
    let old_score = r.branches[0].score;
    assert!(
        r.debts
            .iter()
            .any(|d| d.branch == old && d.status == "open")
    );

    let h = r.scores.h;
    apply(&mut r, supersede(&old), Uuid::new_v4(), true).unwrap();
    let new = r.branches[1].id.clone();
    let line = &r.branches[0];
    assert_eq!(line.status, "superseded");
    assert_eq!(line.superseded_by.as_deref(), Some(new.as_str()));
    assert_eq!(
        line.score, old_score,
        "the old line's exploration still counts"
    );
    assert_eq!(line.debt, 0.);
    assert!(
        r.debts
            .iter()
            .filter(|d| d.branch == old)
            .all(|d| d.status == "withdrawn"),
        "questions about the abandoned stance are no longer pending"
    );
    assert_eq!(r.scores.p, old_score + 5.);
    assert_eq!(r.scores.d, 0.);
    // 轉折回合：不算防繞圈的強制停滯，核心主張不打折；舊線的計數重設
    assert!((r.scores.h - 0.65 * h).abs() < 1e-9);
    assert!(!r.drilling_past_limit());
    assert!(
        r.recent_lines
            .iter()
            .all(|l| l.as_deref() != Some(old.as_str()))
    );

    // 之後的內容只能記到新線
    assert_eq!(
        apply(&mut r, reason_on(&old, "Late reason"), Uuid::new_v4(), true),
        Err("unknown_branch")
    );
    apply(
        &mut r,
        reason_on(&new, "Reason for the new stance"),
        Uuid::new_v4(),
        true,
    )
    .unwrap();
    assert_eq!(r.branches[0].score, old_score);

    let saved = serde_json::to_value(&r).unwrap();
    assert_eq!(saved["branches"][0]["superseded_by"], json!(new));
    assert!(saved["branches"][1].get("superseded_by").is_none());
    let mut restored: Registry = serde_json::from_value(saved).unwrap();
    restored.recompute().unwrap();
    assert_eq!(restored.branches, r.branches);
    assert_eq!(restored.scores.p, r.scores.p);
}

#[test]
fn only_an_existing_line_untouched_this_turn_can_be_superseded() {
    let mut r = Registry::new(Parameters::default()).unwrap();
    apply(&mut r, first(), Uuid::new_v4(), true).unwrap();
    let old = r.branches[0].id.clone();
    let before = r.clone();

    assert_eq!(
        apply(&mut r, supersede("no-such-line"), Uuid::new_v4(), true),
        Err("unknown_branch")
    );
    // 同一回合又改寫被取代的舊線：先改寫是操作衝突，先取代則舊線已是紀錄
    let update = json!({"op":"UPDATE","branch":old,"proposition":"Reworded","label":"Preference","evidence":"prefer"});
    let mut b = supersede(&old);
    b["branch_operations"] = json!([update.clone(), b["branch_operations"][0].clone()]);
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("conflicting_operation")
    );
    let mut b = supersede(&old);
    b["branch_operations"].as_array_mut().unwrap().push(update);
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("unknown_branch")
    );
    let mut b = supersede("x");
    b["branch_operations"] = json!([
        {"op":"ADD","reference":"x","proposition":"Another view","label":"Other","evidence":"pulling"},
        b["branch_operations"][0].clone()
    ]);
    assert_eq!(
        apply(&mut r, b, Uuid::new_v4(), true),
        Err("conflicting_operation"),
        "a line added in the same turn cannot be superseded"
    );
    assert_eq!(r, before, "rejected batches leave the ledger untouched");

    apply(&mut r, supersede(&old), Uuid::new_v4(), true).unwrap();
    let mut again = supersede(&old);
    again["branch_operations"][0]["proposition"] = json!("Yet another stance");
    again["events"][0]["proposition"] = json!("Yet another stance");
    assert_eq!(
        apply(&mut r, again, Uuid::new_v4(), true),
        Err("unknown_branch"),
        "a superseded line is history"
    );
}

fn research_parameters() -> Parameters {
    serde_json::from_str(include_str!(
        "../eval/dialogue_scoring/local-research-parameters.json"
    ))
    .unwrap()
}

/// 每回合都開一條新維度（新核心主張＋新理由）時，各回合的 F、H 與狀態。
fn open_a_new_line_every_turn(parameters: Parameters, turns: usize) -> (Registry, Vec<Candidate>) {
    let mut r = Registry::new(parameters).unwrap();
    r.local_autonomy = true;
    let mut candidates = vec![];
    for i in 0..turns {
        let mut b = empty();
        let reference = format!("n{i}");
        b["branch_operations"] = json!([{"op":"ADD","reference":reference,"proposition":format!("Claim {i}"),
            "label":format!("Aspect {i}"),"evidence":format!("claim{i}")}]);
        b["events"] = json!([
            {"branch":reference,"kind":"CORE_CLAIM","proposition":format!("Claim {i}"),"evidence":format!("claim{i}"),"previous_question_id":null},
            {"branch":reference,"kind":"NEW_REASON","proposition":format!("Reason {i}"),"evidence":format!("reason{i}"),"previous_question_id":null}]);
        b["progress_class"] = json!("NEW_CORE_OR_MAJOR_BREAKTHROUGH");
        b["next_question"] = json!({"text":"Why?","branch":reference,"debt":null,"opens_topic":false,"pending_label":null});
        let text = format!("claim{i} because reason{i}");
        r.apply(
            &Batch::parse(&b).unwrap(),
            TurnEvidence {
                student_id: Uuid::new_v4(),
                student_text: &text,
                reply_text: "Why?",
                previous_question_heard: true,
            },
        )
        .unwrap();
        candidates.push(r.candidate);
    }
    (r, candidates)
}

/// 全場新意預算（novelty_tau，2026-12-21）：學生每回合都提出新的維度時，舊算法的 H 每回合都被拉回去，
/// 永遠到不了收尾門檻；設了預算後新維度照樣記下、分數照算，但越後面的新線越不會拉低 H，一定會收尾。
#[test]
fn a_novelty_budget_lets_new_dimensions_grow_but_always_converges() {
    let turns = 40;
    let (old, old_candidates) = open_a_new_line_every_turn(research_parameters(), turns);
    assert!(
        old_candidates.iter().all(|c| *c == Candidate::Exploring),
        "without a budget, a new line every turn never converges"
    );
    assert_eq!(old.earned_weight, 0., "not tracked without novelty_tau");

    let mut parameters = research_parameters();
    parameters.novelty_tau = Some(150.);
    let (r, candidates) = open_a_new_line_every_turn(parameters, turns);
    let first_ready = candidates
        .iter()
        .position(|c| *c != Candidate::Exploring)
        .expect("a novelty budget always converges");
    assert!(
        (5..=20).contains(&first_ready),
        "early new lines still count as progress, later ones converge: ready at turn {}",
        first_ready + 1
    );
    assert_eq!(
        r.branches.len(),
        turns,
        "every new dimension is still recorded"
    );
    assert_eq!(r.scores.p, old.scores.p, "scores are unchanged");
    assert_eq!(r.earned_weight, 15. * turns as f64);
    assert!(
        candidates[first_ready..]
            .iter()
            .all(|c| *c != Candidate::Exploring),
        "once the budget is spent, more new lines do not revoke readiness"
    );
}

/// 第一回合沒有折扣：設了預算的對話一開始和舊算法完全一樣。
#[test]
fn the_novelty_budget_does_not_change_the_first_turn() {
    let mut parameters = research_parameters();
    parameters.novelty_tau = Some(150.);
    let (old, _) = open_a_new_line_every_turn(research_parameters(), 1);
    let (new, _) = open_a_new_line_every_turn(parameters, 1);
    assert_eq!(old.scores, new.scores);
}

/// 舊快照（沒有 novelty_tau、earned_weight）照樣讀得到，序列化不變；預算超出範圍時參數不合法。
#[test]
fn the_novelty_budget_is_optional_and_validated() {
    let parameters = research_parameters();
    let serialized = serde_json::to_value(&parameters).unwrap();
    assert!(serialized.get("novelty_tau").is_none());
    let r = Registry::new(parameters.clone()).unwrap();
    let snapshot = serde_json::to_value(&r).unwrap();
    assert!(snapshot.get("earned_weight").is_none());
    let loaded: Registry = serde_json::from_value(snapshot).unwrap();
    assert_eq!(loaded.earned_weight, 0.);
    for (tau, valid) in [
        (150., true),
        (20., true),
        (5000., true),
        (0., false),
        (10., false),
        (f64::INFINITY, false),
    ] {
        let mut p = parameters.clone();
        p.novelty_tau = Some(tau);
        assert_eq!(p.validate().is_ok(), valid, "{tau}");
    }
}

/// 建議的新意預算參數檔（`local-research-parameters-novelty.json`）讀得進來且合法：
/// 部署時整份貼進 `EXPLORATION_PARAMETERS_JSON`，不合法會讓服務起不來。
#[test]
fn the_suggested_novelty_parameters_are_valid() {
    let parameters: Parameters = serde_json::from_str(include_str!(
        "../eval/dialogue_scoring/local-research-parameters-novelty.json"
    ))
    .unwrap();
    parameters.validate().unwrap();
    assert!(parameters.novelty_tau.is_some());
    let base = research_parameters();
    assert_ne!(parameters.version, base.version);
    assert!(parameters.ready_threshold > base.ready_threshold);
    assert!(parameters.stagnation_threshold > base.stagnation_threshold);
}

#[test]
fn merged_line_carries_its_question_and_debt_until_the_answer_allows_convergence() {
    let mut r = eighty_point_prefix();
    add_independent_topic(&mut r, "family");
    let kept = r.branches[0].id.clone();
    let later = r.branches[1].id.clone();
    let debt = r.debts[1].id.clone();
    let mut merge = empty();
    merge["branch_operations"] =
        json!([{"op":"MERGE","branch":later,"into":kept,"evidence":"prefer"}]);
    merge["next_question"] =
        json!({"text":"Why?","branch":later,"debt":debt,"opens_topic":false,"pending_label":null});
    apply(&mut r, merge, Uuid::new_v4(), true).unwrap();

    let pending = r.pending_question.as_ref().unwrap();
    assert_eq!(pending.branch.as_ref(), Some(&kept));
    assert_eq!(pending.debt.as_ref(), Some(&debt));
    assert_eq!(r.debts[1].branch, kept);
    assert_eq!((r.scores.p, r.scores.d), (85., 10.));
    assert_eq!(r.candidate, Candidate::ConvergeReady);
    let mut replay = r.clone();
    replay.recompute().unwrap();
    assert_eq!(r.branches, replay.branches);
    assert_eq!(r.scores, replay.scores);

    let mut answer = reason_on(&kept, "Family is part of my preference");
    answer["debt_operations"] = json!([{"op":"RESOLVE","debt":debt,"evidence":"because"}]);
    answer["current_topic_status"] = json!("clarified");
    apply(&mut r, answer, Uuid::new_v4(), true).unwrap();
    assert_eq!((r.scores.p, r.scores.d), (95., 0.));
    assert_eq!(r.candidate, Candidate::WrappingUp);
    assert_eq!(r.reason, "NATURAL_CONVERGENCE");
}

#[test]
fn binding_a_withdrawn_debt_rolls_back_supersession_and_allows_a_corrected_retry() {
    let mut r = ready_registry();
    let before = r.clone();
    let student = Uuid::new_v4();
    let mut b = supersede(&r.branches[0].id);
    b["next_question"]["debt"] = json!(r.debts[0].id);
    assert_eq!(
        apply(&mut r, b.clone(), student, true),
        Err("unknown_target_debt")
    );
    assert_eq!(r, before);

    b["next_question"]["debt"] = json!(null);
    apply(&mut r, b, student, true).unwrap();
    assert_eq!(r.debts[0].status, "withdrawn");
    assert_eq!((r.scores.p, r.scores.d), (20., 0.));
    assert_eq!(r.candidate, Candidate::Exploring);
    assert_eq!(
        r.pending_question.unwrap().branch.as_ref(),
        Some(&r.branches[1].id)
    );
}

#[test]
fn replacing_a_resolved_debt_with_a_critical_question_uses_the_operation_index() {
    let mut r = ready_registry();
    let branch = r.branches[0].id.clone();
    let mut b = reason_on(&branch, "Preference explains the choice");
    b["debt_operations"] = json!([
        {"op":"RESOLVE","debt":r.debts[0].id,"evidence":"because"},
        {"op":"OPEN","branch":branch,"kind":"BOUNDARY_UNCLEAR","question":"Where does this reason stop applying?","evidence":"because","source_event":"event:0","critical":true}
    ]);
    b["next_question"] = json!({"text":"Why?","branch":branch,"debt":"debt:1","opens_topic":false,"pending_label":null});
    apply(&mut r, b, Uuid::new_v4(), true).unwrap();

    assert_eq!(r.debts[0].status, "resolved");
    assert_eq!(r.debts[1].status, "open");
    assert_eq!(
        r.pending_question.unwrap().debt.as_ref(),
        Some(&r.debts[1].id)
    );
    assert_eq!(r.scores.p, 25.);
    assert_eq!(
        r.scores.d,
        r.parameters.debt_weights[DebtType::BoundaryUnclear.index()]
    );
    assert_eq!(r.candidate, Candidate::Exploring);
    assert!(r.ready_since_turn.is_none());
}

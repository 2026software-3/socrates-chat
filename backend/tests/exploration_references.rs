use serde_json::json;
use socrates_chat_backend::{
    argument_registry::{Branch, Registry},
    dialogue_scoring::Parameters,
    exploration_references::LocalReferences,
};
use uuid::Uuid;

fn registry() -> Registry {
    let mut r = Registry::new(Parameters::default()).unwrap();
    r.branches.push(Branch {
        id: "8c3176c7-2972-a12e-3f91-5cd5d444a18e".into(),
        proposition: "Respect explicit rules".into(),
        label: "Rules".into(),
        status: "active".into(),
        created_order: 0,
        evidence_refs: vec![Uuid::new_v4()],
        score: 5.,
        debt: 0.,
        revised_at: 0.,
        superseded_by: None,
    });
    r
}

#[test]
fn short_references_are_exact_and_never_rewrite_evidence_or_claims() {
    let r = registry();
    let refs = LocalReferences::new(&r);
    let mut value =
        json!({"branch":"B1","evidence":"B1","proposition":"B1","next_question":{"branch":"B1"}});
    refs.decode(&mut value);
    assert_eq!(value["branch"], r.branches[0].id);
    assert_eq!(value["next_question"]["branch"], r.branches[0].id);
    assert_eq!(value["evidence"], "B1");
    assert_eq!(value["proposition"], "B1");
    let mut wrong = json!({"branch":"b1","into":"B2","reference":"NEW1"});
    refs.decode(&mut wrong);
    assert_eq!(wrong, json!({"branch":"b1","into":"B2","reference":"NEW1"}));
    let encoded = refs.prompt_registry(&r);
    assert_eq!(encoded.branches[0].id, "B1");
    assert_eq!(
        encoded.branches[0].evidence_refs,
        r.branches[0].evidence_refs
    );
    assert_eq!(r.branches[0].id, "8c3176c7-2972-a12e-3f91-5cd5d444a18e");
}

/// 改採新立場：ADD 的 supersedes 用短引用指向舊線；已修正的線在提示裡也用短引用指向取代它的新線。
#[test]
fn superseding_references_use_the_same_branch_aliases() {
    let mut r = registry();
    let old = r.branches[0].id.clone();
    let mut value = json!({"op":"ADD","reference":"NEW1","supersedes":"B1","evidence":"B1"});
    LocalReferences::new(&r).decode(&mut value);
    assert_eq!(value["supersedes"], old);
    assert_eq!(value["reference"], "NEW1");
    assert_eq!(value["evidence"], "B1");

    let mut newer = r.branches[0].clone();
    newer.id = "0b6f4c1e-7d1a-4f43-9a52-6a1c0e8d2f10".into();
    r.branches[0].status = "superseded".into();
    r.branches[0].superseded_by = Some(newer.id.clone());
    r.branches.push(newer);
    let encoded = LocalReferences::new(&r).prompt_registry(&r);
    assert_eq!(encoded.branches[0].superseded_by.as_deref(), Some("B2"));
}

#[test]
fn aliases_cover_debts_events_questions_and_revisions_without_crossing_namespaces() {
    use socrates_chat_backend::argument_registry::{Debt, LedgerEvent, PendingQuestion};
    use socrates_chat_backend::exploration_events::{DebtType, EventType};
    let mut r = registry();
    let branch = r.branches[0].id.clone();
    r.events.push(LedgerEvent {
        id: "event-uuid".into(),
        student_message_id: Uuid::new_v4(),
        branch: branch.clone(),
        kind: EventType::CoreClaim,
        proposition: "Respect rules".into(),
        evidence: "rules".into(),
        question_id: None,
        active: true,
    });
    r.debts.push(Debt {
        id: "debt-uuid".into(),
        branch: branch.clone(),
        kind: DebtType::ReasonMissing,
        question: "Why?".into(),
        source_event_id: "event-uuid".into(),
        status: "open".into(),
        evidence: "rules".into(),
        critical: false,
        weight_version: "test".into(),
    });
    r.pending_question = Some(PendingQuestion {
        id: "question-uuid".into(),
        text: "Why?".into(),
        branch: Some(branch),
        opens_topic: false,
        debt: Some("debt-uuid".into()),
        pending_label: None,
    });
    let refs = LocalReferences::new(&r);
    let encoded = refs.prompt_registry(&r);
    assert_eq!(encoded.events[0].id, "E1");
    assert_eq!(encoded.debts[0].id, "D1");
    assert_eq!(encoded.debts[0].source_event_id, "E1");
    assert_eq!(encoded.pending_question.unwrap().id, "Q1");
    let mut raw = json!({"events":[{"branch":"B1","previous_question_id":"Q1"}],"debt_operations":[{"debt":"D1","source_event":"E1"}],"branch_operations":[{"branch":"B1","into":"B1","invalidate_events":["E1"]}]});
    refs.decode(&mut raw);
    assert_eq!(raw["events"][0]["previous_question_id"], "question-uuid");
    assert_eq!(raw["debt_operations"][0]["debt"], "debt-uuid");
    assert_eq!(raw["debt_operations"][0]["source_event"], "event-uuid");
    assert_eq!(
        raw["branch_operations"][0]["invalidate_events"][0],
        "event-uuid"
    );
    r.branches[0].status = "retracted".into();
    assert_eq!(
        LocalReferences::new(&r).prompt_registry(&r).branches[0].id,
        "B1"
    );
}

#[test]
fn versioned_alias_parsing_preserves_unknown_references_and_rejects_readding_an_existing_axis() {
    use socrates_chat_backend::{
        argument_registry::TurnEvidence,
        exploration_store::{self, Context},
    };
    let mut r = registry();
    r.local_autonomy = true;
    let mut context = Context {
        registry: r,
        prompt_version: exploration_store::LOCAL_PROMPT_VERSION.into(),
        student_id: Uuid::new_v4(),
        student_text: "rules".into(),
        previous_question_heard: true,
        prompts: socrates_chat_backend::exploration_socratic::prompts::Prompts::built_in(),
    };
    let raw = json!({"schema_version":"addc-events-v0.2","relation":"related","branch_operations":[],"events":[{"branch":"B1","kind":"NEW_REASON","proposition":"Fair rules support equal treatment","evidence":"rules","previous_question_id":null}],"debt_operations":[],"progress_class":"NEW_REASON","engagement":"answer","next_question":null,"current_topic_status":"open","wrapup_intent":"none","major_change":false,"context_incomplete":false});
    let decoded = exploration_store::parse_batch(&context, &raw).unwrap();
    assert_eq!(decoded.events[0].branch, context.registry.branches[0].id);
    context.prompt_version = "addc-local-v0.2.7".into();
    assert_eq!(
        exploration_store::parse_batch(&context, &raw)
            .unwrap()
            .events[0]
            .branch,
        context.registry.branches[0].id
    );
    assert!(
        !exploration_store::local_prompt(&context, "Synthetic topic", "en")
            .contains("OPEN_AND_BIND_EXAMPLE")
    );
    context.prompt_version = "addc-local-v0.2.6".into();
    assert_eq!(
        exploration_store::parse_batch(&context, &raw)
            .unwrap()
            .events[0]
            .branch,
        "B1"
    );
    context.prompt_version = exploration_store::LOCAL_PROMPT_VERSION.into();
    let mut bad = raw.clone();
    bad["events"][0]["branch"] = json!("B99");
    let batch = exploration_store::parse_batch(&context, &bad).unwrap();
    let mut copy = context.registry.clone();
    let evidence = || TurnEvidence {
        student_id: context.student_id,
        student_text: "rules",
        reply_text: "Understood.",
        previous_question_heard: true,
    };
    assert_eq!(
        copy.apply(&batch, evidence()).unwrap_err(),
        "unknown_branch"
    );
    assert_eq!(copy, context.registry);
    bad = raw;
    bad["branch_operations"] = json!([{"op":"ADD","reference":"B1","label":"Different criterion","proposition":"Another position","evidence":"rules"}]);
    let batch = exploration_store::parse_batch(&context, &bad).unwrap();
    assert_eq!(
        copy.apply(&batch, evidence()).unwrap_err(),
        "duplicate_or_invalid_branch"
    );
    assert_eq!(copy, context.registry);
}

#[test]
fn new_prompt_demonstrates_creating_and_binding_a_real_debt_atomically() {
    use socrates_chat_backend::{
        argument_registry::TurnEvidence,
        exploration_events::Batch,
        exploration_store::{self, Context},
    };
    let mut r = Registry::new(Parameters::default()).unwrap();
    r.local_autonomy = true;
    let c = Context {
        registry: r.clone(),
        prompt_version: exploration_store::LOCAL_PROMPT_VERSION.into(),
        student_id: Uuid::new_v4(),
        student_text: "I prefer not to pull".into(),
        previous_question_heard: true,
        prompts: socrates_chat_backend::exploration_socratic::prompts::Prompts::built_in(),
    };
    let prompt = exploration_store::local_prompt(&c, "Synthetic topic", "en");
    let text = prompt
        .split("OPEN_AND_BIND_EXAMPLE\n")
        .nth(1)
        .expect("complete debt binding example")
        .lines()
        .next()
        .unwrap();
    let raw: serde_json::Value = serde_json::from_str(text).unwrap();
    let batch = Batch::parse(&raw).unwrap();
    let evidence = || TurnEvidence {
        student_id: c.student_id,
        student_text: &c.student_text,
        reply_text: "Why?",
        previous_question_heard: true,
    };
    let mut broken = raw.clone();
    broken["debt_operations"] = json!([]);
    assert_eq!(
        r.apply(&Batch::parse(&broken).unwrap(), evidence())
            .unwrap_err(),
        "unknown_target_debt"
    );
    assert_eq!(r, c.registry);
    r.apply(&batch, evidence()).unwrap();
    assert_eq!(
        r.pending_question.as_ref().unwrap().debt.as_ref().unwrap(),
        &r.debts[0].id
    );
    assert_eq!(r.debts[0].status, "open");
    let mut unbound = raw;
    unbound["debt_operations"] = json!([]);
    unbound["next_question"]["debt"] = serde_json::Value::Null;
    let mut clean = c.registry.clone();
    clean
        .apply(&Batch::parse(&unbound).unwrap(), evidence())
        .unwrap();
    assert!(clean.pending_question.unwrap().debt.is_none());
}

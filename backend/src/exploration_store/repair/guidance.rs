//! What the scoring may tell the model and the student in repaired conversations
//! (`Parameters::guidance`). Only hints: nothing here ends a discussion.
use crate::{
    argument_registry::{Candidate, Debt, Registry},
    dialogue_scoring::Parameters,
    exploration_events::{DebtType, EventType},
};
use serde_json::{Value, json};

/// Turns in a row that brought nothing new before the model is told to change direction.
const STALLED_TURNS: u64 = 2;

/// New conversations keep a copy of the parameters. Removing the setting also stops the hints
/// in conversations that were started with it.
pub(crate) fn enabled(config: &Parameters, registry: &Registry) -> bool {
    config.guidance && registry.parameters.guidance
}

/// What the scoring says about the reply that is about to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hints {
    Off,
    On,
    /// The discussion can end and the model has not summed it up yet.
    Close,
}

/// `closed`: an earlier reply already closed. Whoever writes on afterwards wants to continue, so
/// the discussion is closed once and never again on every turn.
pub(crate) fn hints(config: &Parameters, r: &Registry, closed: bool) -> Hints {
    if !enabled(config, r) {
        Hints::Off
    } else if can_end(r) && !closed {
        Hints::Close
    } else {
        Hints::On
    }
}

pub(crate) fn stalled(r: &Registry) -> bool {
    r.local_no_progress >= STALLED_TURNS
}

/// The student may be told that the discussion can end.
pub(crate) fn can_end(r: &Registry) -> bool {
    r.candidate != Candidate::Exploring
}

/// One earlier point worth returning to, in the student's words only: a claim the model wrote
/// down wrongly must not steer the reply. The question being answered now is never repeated.
/// A contradiction is always worth it; anything else only when the discussion is stuck, because
/// the ledger often keeps a point open after the student has moved on.
pub(crate) fn open_point(r: &Registry) -> Option<Value> {
    let asked = r.pending_question.as_ref().and_then(|q| q.debt.as_deref());
    let mut open = r
        .debts
        .iter()
        .rev()
        .filter(|d| d.status == "open" && Some(d.id.as_str()) != asked && on_active_line(r, d));
    let debt = open
        .clone()
        .find(|d| d.kind == DebtType::CoreContradiction)
        .or_else(|| {
            stalled(r)
                .then(|| open.find(|d| d.kind != DebtType::ReasonMissing))
                .flatten()
        })?;
    let mut said: Vec<&str> = Vec::new();
    if debt.kind == DebtType::CoreContradiction {
        said.extend(
            r.events
                .iter()
                .find(|e| e.active && e.branch == debt.branch && e.kind == EventType::CoreClaim)
                .map(|e| e.evidence.as_str()),
        );
    }
    if !said.contains(&debt.evidence.as_str()) {
        said.push(&debt.evidence);
    }
    Some(json!({"kind":debt.kind,"student_said":said}))
}

fn on_active_line(r: &Registry, debt: &Debt) -> bool {
    r.branches
        .iter()
        .any(|b| b.id == debt.branch && b.status == "active")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::argument_registry::{Branch, LedgerEvent, PendingQuestion};
    use uuid::Uuid;

    fn debt(id: &str, kind: DebtType, evidence: &str) -> Debt {
        Debt {
            id: id.into(),
            branch: "b".into(),
            kind,
            question: "WRITTEN BY THE MODEL".into(),
            source_event_id: "e".into(),
            status: "open".into(),
            evidence: evidence.into(),
            critical: false,
            weight_version: String::new(),
        }
    }

    fn registry(debts: Vec<Debt>) -> Registry {
        let mut r = Registry::new(Parameters::default()).unwrap();
        r.branches.push(Branch {
            id: "b".into(),
            proposition: "WRITTEN BY THE MODEL".into(),
            label: "WRITTEN BY THE MODEL".into(),
            status: "active".into(),
            created_order: 0,
            evidence_refs: vec![],
            score: 0.,
            debt: 0.,
            revised_at: 0.,
            superseded_by: None,
        });
        r.events.push(LedgerEvent {
            id: "e".into(),
            student_message_id: Uuid::nil(),
            branch: "b".into(),
            kind: EventType::CoreClaim,
            proposition: "WRITTEN BY THE MODEL".into(),
            evidence: "大家都要負責".into(),
            question_id: None,
            active: true,
        });
        r.debts = debts;
        r
    }

    #[test]
    fn a_contradiction_is_shown_in_the_words_of_the_student() {
        let r = registry(vec![
            debt("d1", DebtType::CoreContradiction, "他不用負責"),
            debt("d2", DebtType::CounterexampleUnanswered, "看情況"),
        ]);
        let shown = open_point(&r).unwrap();
        assert_eq!(shown["student_said"], json!(["大家都要負責", "他不用負責"]));
        assert!(!shown.to_string().contains("WRITTEN BY THE MODEL"));
    }

    #[test]
    fn the_model_gets_the_open_point_only_with_guidance() {
        let mut registry = registry(vec![debt("d1", DebtType::CoreContradiction, "他不用負責")]);
        registry.local_autonomy = true;
        let c = crate::exploration_store::Context {
            registry,
            prompt_version: crate::exploration_store::LOCAL_PROMPT_VERSION.into(),
            student_id: Uuid::nil(),
            student_text: "嗯".into(),
            previous_question_heard: true,
            prompts: crate::exploration_socratic::prompts::Prompts::built_in(),
        };
        for (hints, guided) in [(Hints::Off, false), (Hints::On, true)] {
            let mut parts = crate::exploration_store::LocalPrompt {
                system: String::new(),
                turn_state: None,
            };
            super::super::Mode::Current.adjust(&mut parts, &c, "題目", "zh-TW", hints);
            let note = parts.turn_state.unwrap();
            assert_eq!(note.contains("OPEN POINT"), guided);
            assert!(!note.contains("{{"));
        }
    }

    #[test]
    fn other_open_points_wait_until_the_discussion_is_stuck() {
        let mut r = registry(vec![
            debt("d1", DebtType::CounterexampleUnanswered, "舊的"),
            debt("d2", DebtType::CounterexampleUnanswered, "新的"),
            debt("d3", DebtType::ReasonMissing, "沒有理由"),
        ]);
        assert_eq!(open_point(&r), None);
        r.local_no_progress = STALLED_TURNS;
        assert_eq!(open_point(&r).unwrap()["student_said"], json!(["新的"]));
    }

    #[test]
    fn the_question_being_answered_and_finished_points_are_left_out() {
        let mut settled = debt("d1", DebtType::CoreContradiction, "已回答");
        settled.status = "resolved".into();
        let mut r = registry(vec![
            settled,
            debt("d2", DebtType::CoreContradiction, "正在回答"),
        ]);
        r.pending_question = Some(PendingQuestion {
            id: "q".into(),
            text: "?".into(),
            branch: Some("b".into()),
            opens_topic: false,
            pending_label: None,
            debt: Some("d2".into()),
        });
        assert_eq!(open_point(&r), None);
        r.pending_question = None;
        assert!(open_point(&r).is_some());
        r.branches[0].status = "retracted".into();
        assert_eq!(open_point(&r), None);
    }

    #[test]
    fn the_discussion_is_closed_once() {
        let on = Parameters {
            guidance: true,
            ..Default::default()
        };
        let mut r = Registry::new(on.clone()).unwrap();
        assert_eq!(hints(&on, &r, false), Hints::On);
        r.candidate = Candidate::ConvergeReady;
        assert_eq!(hints(&on, &r, false), Hints::Close);
        assert_eq!(hints(&on, &r, true), Hints::On);
        assert_eq!(hints(&Parameters::default(), &r, false), Hints::Off);
    }

    #[test]
    fn removing_the_setting_stops_the_hints_everywhere() {
        let on = Parameters {
            guidance: true,
            ..Default::default()
        };
        let started_with_it = Registry::new(on.clone()).unwrap();
        assert!(enabled(&on, &started_with_it));
        assert!(!enabled(&Parameters::default(), &started_with_it));
        assert!(!enabled(&on, &registry(vec![])));
    }
}

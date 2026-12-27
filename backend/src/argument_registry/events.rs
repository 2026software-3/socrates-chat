//! 驗證本回合的證據與回答對象，再把可計分的新事實寫入帳本。
use super::{
    LedgerEvent, Registry, TurnEvidence, bounded, branches::BranchChanges, id, key,
    line_saturation, proof,
};
use crate::{
    dialogue_scoring::{Progress, novelty_factor},
    exploration_events::{Event, EventType},
};
use std::collections::BTreeSet;
use uuid::Uuid;

/// 先算整回合共用的新意折扣，再累加這回合的證據權重。
pub(super) struct EvidenceProgress {
    pub progress: Progress,
    pub gain: f64,
    pub novelty: f64,
    pub breakthrough: bool,
}

impl Registry {
    pub(super) fn apply_events(
        &mut self,
        events: &[Event],
        turn: &TurnEvidence<'_>,
        changes: &BranchChanges,
    ) -> Result<EvidenceProgress, &'static str> {
        let mut progress = Progress::NoProgress;
        // H 用的進展：同一條線挖得越深，新內容打越多折（新主張、解決矛盾、改寫立場不打折）；
        // 設了 novelty_tau 時，所有進展再乘上全場新意折扣（越後面的新線越不會把 H 拉回去）
        let mut gain: f64 = 0.;
        let novelty = novelty_factor(self.earned_weight, self.parameters.novelty_tau);
        // 改寫立場、改採新立場（取代舊線）、新核心主張、解決矛盾是真正的轉折：這一回合不算防繞圈的強制停滯
        let mut breakthrough = !changes.revised.is_empty() || !changes.superseded.is_empty();
        let mut evidence_used = BTreeSet::new();
        for (index, event) in events.iter().enumerate() {
            proof(turn.student_text, &event.evidence)?;
            if !evidence_used.insert(key(&event.evidence)) {
                return Err("duplicate_evidence");
            }
            if !bounded(&event.proposition) {
                return Err("invalid_proposition");
            }
            let bid = self.branch(&event.branch, &changes.refs)?;
            self.check_answer_reference(event, &bid)?;
            // A semantic fact has only one scoring category; synonyms must share a canonical proposition.
            let proposition_key = key(&event.proposition);
            if self
                .events
                .iter()
                .any(|x| x.active && x.branch == bid && key(&x.proposition) == proposition_key)
            {
                continue;
            }
            if event.kind.progress().gain() > progress.gain() {
                progress = event.kind.progress();
            }
            let factor = if matches!(
                event.kind,
                EventType::CoreClaim | EventType::ContradictionResolved
            ) {
                breakthrough = true;
                1.
            } else {
                line_saturation(&self.branches, &changes.revised, &bid)
            };
            gain = gain.max(event.kind.progress().gain() * factor * novelty);
            if self.parameters.novelty_tau.is_some() {
                self.earned_weight += self.parameters.event_weights[event.kind.index()];
            }
            if let Some(branch) = self.branches.iter_mut().find(|branch| branch.id == bid)
                && !branch.evidence_refs.contains(&turn.student_id)
            {
                branch.evidence_refs.push(turn.student_id);
            }
            self.events.push(LedgerEvent {
                id: id(turn.student_id, "event", index),
                student_message_id: turn.student_id,
                branch: bid,
                kind: event.kind,
                proposition: event.proposition.clone(),
                evidence: event.evidence.clone(),
                question_id: event.previous_question_id.clone(),
                active: true,
            });
        }
        Ok(EvidenceProgress {
            progress,
            gain,
            novelty,
            breakthrough,
        })
    }

    fn check_answer_reference(&self, event: &Event, bid: &str) -> Result<(), &'static str> {
        let previous = self.pending_question.as_ref();
        if matches!(
            event.kind,
            EventType::CounterexampleAnswered | EventType::BoundaryConfirmed
        ) {
            if event.previous_question_id.as_deref() != previous.map(|p| p.id.as_str())
                || previous.is_none()
            {
                return Err("unasked_question");
            }
            if self.strategy.is_some()
                && previous
                    .and_then(|q| q.branch.as_ref())
                    .is_some_and(|branch| branch != bid)
            {
                return Err("question_branch_mismatch");
            }
        } else if event.previous_question_id.is_some()
            && event.previous_question_id.as_deref() != previous.map(|p| p.id.as_str())
        {
            return Err("unknown_question");
        }
        Ok(())
    }

    pub(super) fn check_new_claims(&self, student_id: Uuid) -> Result<(), &'static str> {
        for branch in self.branches.iter().filter(|branch| {
            branch.status == "active" && branch.evidence_refs.first() == Some(&student_id)
        }) {
            if !self
                .events
                .iter()
                .any(|e| e.active && e.branch == branch.id && e.kind == EventType::CoreClaim)
            {
                return Err("branch_without_student_claim");
            }
        }
        Ok(())
    }
}

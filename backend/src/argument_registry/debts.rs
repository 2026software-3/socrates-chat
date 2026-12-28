//! 待答問題只能由同一條論點上的有效證據結清。撤回和作答保留不同的狀態。
use super::{
    Debt, LedgerEvent, Registry, TurnEvidence, bounded, branches::BranchChanges,
    events::EvidenceProgress, id, key, line_saturation, proof,
};
use crate::{
    dialogue_scoring::Progress,
    exploration_events::{Batch, DebtOperation, DebtType, Engagement, EventType},
    exploration_strategy::InputClass,
};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(super) struct DebtChanges {
    pub new_critical: bool,
    pub settled_branch: Option<String>,
}

fn event_id(reference: &str, student: Uuid) -> String {
    reference
        .strip_prefix("event:")
        .and_then(|s| s.parse::<usize>().ok())
        .map(|index| id(student, "event", index))
        .unwrap_or_else(|| reference.to_owned())
}

fn supports_debt(debt: DebtType, event: EventType) -> bool {
    match debt {
        DebtType::NewTopicUnclarified => {
            matches!(event, EventType::CoreClaim | EventType::NewReason)
        }
        DebtType::ReasonMissing => event == EventType::NewReason,
        DebtType::PremiseUnconfirmed => event == EventType::PremiseClarified,
        DebtType::CounterexampleUnanswered => event == EventType::CounterexampleAnswered,
        DebtType::CoreContradiction => event == EventType::ContradictionResolved,
        DebtType::BoundaryUnclear => event == EventType::BoundaryConfirmed,
    }
}

impl Registry {
    pub(super) fn apply_debts(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        changes: &BranchChanges,
        earned: &mut EvidenceProgress,
    ) -> Result<DebtChanges, &'static str> {
        let mut new_critical = false;
        for (index, operation) in b.debt_operations.iter().enumerate() {
            match operation {
                DebtOperation::Open {
                    branch,
                    kind,
                    question,
                    evidence,
                    source_event,
                    critical,
                } => {
                    proof(turn.student_text, evidence)?;
                    let bid = self.branch(branch, &changes.refs)?;
                    if !bounded(question) {
                        return Err("invalid_question");
                    }
                    let source = event_id(source_event, turn.student_id);
                    if !self
                        .events
                        .iter()
                        .any(|e| e.id == source && e.active && e.branch == bid)
                    {
                        return Err("unknown_source_event");
                    }
                    let critical = *critical || *kind == DebtType::CoreContradiction;
                    let question_key = key(question);
                    if let Some(existing) = self.debts.iter_mut().find(|d| {
                        d.branch == bid && d.status == "open" && key(&d.question) == question_key
                    }) {
                        new_critical |= !existing.critical && critical;
                        existing.critical |= critical;
                        continue;
                    }
                    self.debts.push(Debt {
                        id: id(turn.student_id, "debt", index),
                        branch: bid,
                        kind: *kind,
                        question: question.clone(),
                        source_event_id: source,
                        status: "open".into(),
                        evidence: evidence.clone(),
                        critical,
                        weight_version: self.parameters.version.clone(),
                    });
                    new_critical |= critical;
                }
                DebtOperation::Resolve { debt, evidence, .. }
                | DebtOperation::Withdraw { debt, evidence } => {
                    proof(turn.student_text, evidence)?;
                    if b.engagement == Engagement::Refusal {
                        return Err("refusal_cannot_clear_debt");
                    }
                    let index = self
                        .debts
                        .iter()
                        .position(|d| d.id == *debt && d.status == "open")
                        .ok_or("unknown_debt")?;
                    let status = if let DebtOperation::Resolve {
                        supporting_event,
                        resolution_reason,
                        ..
                    } = operation
                    {
                        self.check_resolution(
                            &self.debts[index],
                            turn.student_id,
                            supporting_event.as_deref(),
                            resolution_reason.as_deref(),
                        )?;
                        "resolved"
                    } else {
                        "withdrawn"
                    };
                    let debt = &mut self.debts[index];
                    debt.status = status.into();
                    debt.evidence = evidence.clone();
                    let progress = Progress::MinorClarification;
                    if earned.progress.gain() < progress.gain() {
                        earned.progress = progress;
                    }
                    earned.gain = earned.gain.max(
                        progress.gain()
                            * line_saturation(&self.branches, &changes.revised, &debt.branch)
                            * earned.novelty,
                    );
                }
            }
        }
        let settled_branch = self.settle_answered(b, &changes.refs);
        Ok(DebtChanges {
            new_critical,
            settled_branch,
        })
    }

    fn check_resolution(
        &self,
        debt: &Debt,
        student: Uuid,
        supporting_event: Option<&str>,
        resolution_reason: Option<&str>,
    ) -> Result<(), &'static str> {
        let supports = |event: &LedgerEvent| {
            event.active
                && event.student_message_id == student
                && event.branch == debt.branch
                && supports_debt(debt.kind, event.kind)
        };
        if let Some(reference) = supporting_event {
            if !self.parameters.validated_evidence_updates || !self.local_autonomy {
                return Err("unsupported_evidence_link");
            }
            if !resolution_reason.is_some_and(bounded) {
                return Err("missing_resolution_reason");
            }
            let source = event_id(reference, student);
            if !self.events.iter().any(|e| e.id == source && supports(e)) {
                return Err("unsupported_debt_resolution");
            }
        } else {
            if matches!(
                debt.kind,
                DebtType::CounterexampleUnanswered | DebtType::BoundaryUnclear
            ) && self
                .pending_question
                .as_ref()
                .and_then(|q| q.debt.as_deref())
                != Some(debt.id.as_str())
            {
                return Err("debt_question_mismatch");
            }
            if !self.events.iter().any(supports) {
                return Err("unsupported_debt_resolution");
            }
        }
        Ok(())
    }

    /// 學生已回答上一題但模型省略 RESOLVE 時，用同一條線上本回合已驗證的證據結清。
    fn settle_answered(&mut self, b: &Batch, refs: &BTreeMap<String, String>) -> Option<String> {
        if !self.parameters.settle_answered
            || b.engagement != Engagement::Answer
            || b.strategy.as_ref().is_some_and(|a| {
                !matches!(
                    a.input_class,
                    InputClass::NewInformation
                        | InputClass::StableAfterExploration
                        | InputClass::LocalComplete
                )
            })
        {
            return None;
        }
        let target = self.pending_question.as_ref()?.debt.as_deref()?;
        let index = self
            .debts
            .iter()
            .position(|d| d.id == target && d.status == "open")?;
        let branch = &self.debts[index].branch;
        let answer = b
            .events
            .iter()
            .find(|e| self.branch(&e.branch, refs).is_ok_and(|bid| &bid == branch))?;
        let debt = &mut self.debts[index];
        debt.status = "resolved".into();
        debt.evidence = answer.evidence.clone();
        Some(debt.branch.clone())
    }
}

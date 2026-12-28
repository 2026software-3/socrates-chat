use std::collections::{BTreeMap, BTreeSet};

use crate::{
    dialogue_scoring::{Progress, novelty_factor},
    exploration_events::*,
};

use super::{
    Branch, Debt, LedgerEvent, PendingQuestion, Registry, SUPERSEDED, TurnEvidence, bounded, id,
    key, line_saturation, proof, resolve_event_ref,
};

pub(super) struct BranchOpsOutcome {
    pub refs: BTreeMap<String, String>,
    pub revised: BTreeSet<String>,
    pub superseded: BTreeSet<String>,
    pub changed_direction: bool,
}

pub(super) struct EventsOutcome {
    pub progress: Progress,
    pub gain: f64,
    pub novelty: f64,
    pub breakthrough: bool,
}

pub(super) struct DebtOpsOutcome {
    pub changed_direction: bool,
    pub new_critical: bool,
}

impl Registry {
    pub(super) fn validate_batch_preconditions(
        &self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
    ) -> Result<(), &'static str> {
        // Conservative punctuation check: a rejected shadow batch cannot erase visible questions.
        if self.strategy.is_none()
            && b.next_question.is_none()
            && turn.reply_text.contains(['?', '？', '¿'])
        {
            return Err("missing_question_binding");
        }
        if b.schema_version != SCHEMA_VERSION
            || b.events.len() > 8
            || b.branch_operations.len() > 4
            || b.debt_operations.len() > 8
        {
            return Err("invalid_schema");
        }
        if b.relation != Relation::Related || b.context_incomplete || !turn.previous_question_heard
        {
            return Err(if !turn.previous_question_heard {
                "question_not_heard"
            } else {
                "context_incomplete_or_unrelated"
            });
        }
        if self.strategy.is_some()
            && let Some(analysis) = &b.strategy
        {
            use crate::exploration_strategy::{ContradictionKind, InputClass};
            if analysis.input_class == InputClass::AiRepetition
                && (!b.events.is_empty()
                    || !b.branch_operations.is_empty()
                    || !b.debt_operations.is_empty())
            {
                return Err("strategy_repetition_with_new_operations");
            }
            for c in &analysis.contradictions {
                if matches!(
                    c.kind,
                    ContradictionKind::PossibleConflict | ContradictionKind::AiMisinterpretation
                ) && let Some(prior) = self.events.iter().find(|e| e.id == c.prior_event)
                    && b.branch_operations.iter().any(|op| {
                        matches!(
                            op,
                            BranchOperation::Update {
                                branch,
                                proposition,
                                ..
                            } if *branch == prior.branch
                                && self.branches.iter().any(|b| {
                                    b.id == *branch && key(&b.proposition) != key(proposition)
                                })
                        )
                    })
                {
                    return Err("strategy_unconfirmed_claim_overwrite");
                }
            }
        }
        Ok(())
    }

    pub(super) fn apply_branch_ops(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
    ) -> Result<BranchOpsOutcome, &'static str> {
        let mut refs = BTreeMap::new();
        let mut touched = BTreeSet::new();
        let mut revised = BTreeSet::new();
        let mut superseded = BTreeSet::new();
        let mut changed_direction = false;
        for (index, operation) in b.branch_operations.iter().enumerate() {
            match operation {
                BranchOperation::Add {
                    reference,
                    proposition,
                    label,
                    evidence,
                    supersedes,
                } => {
                    proof(turn.student_text, evidence)?;
                    // 被取代的舊線：必須是這回合之前就有、仍在討論中的線，且這回合沒有其他操作
                    let old = supersedes
                        .as_ref()
                        .map(|old| {
                            let old = self.branch(old, &refs)?;
                            if refs.values().any(|new| *new == old) || !touched.insert(old.clone())
                            {
                                return Err("conflicting_operation");
                            }
                            Ok(old)
                        })
                        .transpose()?;
                    if !bounded(proposition)
                        || !bounded(label)
                        || !bounded(reference)
                        || refs.contains_key(reference)
                        || self.branches.iter().any(|x| {
                            x.id == *reference
                                || (x.status == "active" && key(&x.proposition) == key(proposition))
                        })
                    {
                        return Err("duplicate_or_invalid_branch");
                    }
                    let bid = id(turn.student_id, "branch", index);
                    refs.insert(reference.clone(), bid.clone());
                    self.branches.push(Branch {
                        id: bid.clone(),
                        proposition: proposition.clone(),
                        label: label.clone(),
                        status: "active".into(),
                        created_order: self.branches.len(),
                        evidence_refs: vec![turn.student_id],
                        score: 0.,
                        debt: 0.,
                        revised_at: 0.,
                        superseded_by: None,
                    });
                    if let Some(old) = old {
                        let branch = self
                            .branches
                            .iter_mut()
                            .find(|x| x.id == old)
                            .ok_or("unknown_branch")?;
                        branch.status = SUPERSEDED.into();
                        branch.superseded_by = Some(bid);
                        // 舊立場上還沒回答的問題不再追問
                        for d in &mut self.debts {
                            if d.branch == old && d.status == "open" {
                                d.status = "withdrawn".into();
                                d.evidence = evidence.clone();
                            }
                        }
                        superseded.insert(old);
                    }
                    changed_direction = true;
                }
                BranchOperation::Update {
                    branch,
                    proposition,
                    label,
                    evidence,
                }
                | BranchOperation::Revise {
                    branch,
                    proposition,
                    label,
                    evidence,
                    ..
                } => {
                    proof(turn.student_text, evidence)?;
                    let bid = self.branch(branch, &refs)?;
                    if !touched.insert(bid.clone()) || !bounded(proposition) || !bounded(label) {
                        return Err("conflicting_operation");
                    }
                    if let BranchOperation::Revise {
                        invalidate_events, ..
                    } = operation
                    {
                        if invalidate_events.len() > 64 {
                            return Err("operation_limit");
                        }
                        let mut seen = BTreeSet::new();
                        for eid in invalidate_events {
                            if !seen.insert(eid) {
                                return Err("duplicate_event");
                            }
                            let event = self
                                .events
                                .iter_mut()
                                .find(|e| e.id == *eid && e.branch == bid && e.active)
                                .ok_or("unknown_event")?;
                            event.active = false;
                        }
                        revised.insert(bid.clone());
                        changed_direction = true;
                    }
                    let branch = self
                        .branches
                        .iter_mut()
                        .find(|x| x.id == bid)
                        .ok_or("unknown_branch")?;
                    branch.proposition = proposition.clone();
                    branch.label = label.clone();
                    branch.evidence_refs.push(turn.student_id);
                }
                BranchOperation::Merge {
                    branch,
                    into,
                    evidence,
                } => {
                    proof(turn.student_text, evidence)?;
                    let source = self.branch(branch, &refs)?;
                    let target = self.branch(into, &refs)?;
                    if source == target
                        || !touched.insert(source.clone())
                        || !touched.insert(target.clone())
                    {
                        return Err("conflicting_operation");
                    }
                    let a = self
                        .branches
                        .iter()
                        .position(|x| x.id == source)
                        .ok_or("unknown_branch")?;
                    let c = self
                        .branches
                        .iter()
                        .position(|x| x.id == target)
                        .ok_or("unknown_branch")?;
                    // Always keep the earliest established ID and axis order.
                    let (keep, remove) = if a < c { (a, c) } else { (c, a) };
                    let kept = self.branches[keep].id.clone();
                    let removed = self.branches[remove].id.clone();
                    self.branches[remove].status = "merged".into();
                    let evidence = self.branches[remove].evidence_refs.clone();
                    self.branches[keep].evidence_refs.extend(evidence);
                    for e in &mut self.events {
                        if e.branch == removed {
                            e.branch = kept.clone();
                        }
                    }
                    for d in &mut self.debts {
                        if d.branch == removed {
                            d.branch = kept.clone();
                        }
                    }
                    for value in refs.values_mut() {
                        if *value == removed {
                            *value = kept.clone();
                        }
                    }
                    refs.insert(removed.clone(), kept.clone());
                    if self.active_topic_id.as_ref() == Some(&removed) {
                        self.active_topic_id = Some(kept);
                    }
                }
                BranchOperation::Retract { branch, evidence } => {
                    proof(turn.student_text, evidence)?;
                    let bid = self.branch(branch, &refs)?;
                    if !touched.insert(bid.clone()) {
                        return Err("conflicting_operation");
                    }
                    self.branches
                        .iter_mut()
                        .find(|x| x.id == bid)
                        .ok_or("unknown_branch")?
                        .status = "retracted".into();
                    for e in &mut self.events {
                        if e.branch == bid {
                            e.active = false;
                        }
                    }
                    for d in &mut self.debts {
                        if d.branch == bid && d.status == "open" {
                            d.status = "withdrawn".into();
                            d.evidence = evidence.clone();
                        }
                    }
                    changed_direction = true;
                }
            }
        }
        Ok(BranchOpsOutcome {
            refs,
            revised,
            superseded,
            changed_direction,
        })
    }

    pub(super) fn apply_events(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        previous: Option<&PendingQuestion>,
        branch_ops: &BranchOpsOutcome,
    ) -> Result<EventsOutcome, &'static str> {
        let mut progress = Progress::NoProgress;
        // H 用的進展：同一條線挖得越深，新內容打越多折（新主張、解決矛盾、改寫立場不打折）；
        // 設了 novelty_tau 時，所有進展再乘上全場新意折扣（越後面的新線越不會把 H 拉回去）
        let mut gain: f64 = 0.;
        let novelty = novelty_factor(self.earned_weight, self.parameters.novelty_tau);
        // 改寫立場、改採新立場（取代舊線）、新核心主張、解決矛盾是真正的轉折：這一回合不算防繞圈的強制停滯
        let mut breakthrough = !branch_ops.revised.is_empty() || !branch_ops.superseded.is_empty();
        let mut evidence_used = BTreeSet::new();
        for (index, event) in b.events.iter().enumerate() {
            proof(turn.student_text, &event.evidence)?;
            if !evidence_used.insert(key(&event.evidence)) {
                return Err("duplicate_evidence");
            }
            if !bounded(&event.proposition) {
                return Err("invalid_proposition");
            }
            let bid = self.branch(&event.branch, &branch_ops.refs)?;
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
                        .is_some_and(|branch| branch != &bid)
                {
                    return Err("question_branch_mismatch");
                }
            } else if event.previous_question_id.is_some()
                && event.previous_question_id.as_deref() != previous.map(|p| p.id.as_str())
            {
                return Err("unknown_question");
            }
            // A semantic fact has only one scoring category; synonyms must share a canonical proposition.
            if self.events.iter().any(|x| {
                x.active && x.branch == bid && key(&x.proposition) == key(&event.proposition)
            }) {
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
                line_saturation(&self.branches, &branch_ops.revised, &bid)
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
        Ok(EventsOutcome {
            progress,
            gain,
            novelty,
            breakthrough,
        })
    }

    pub(super) fn apply_debt_ops(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        previous: Option<&PendingQuestion>,
        branch_ops: &BranchOpsOutcome,
        events: &mut EventsOutcome,
    ) -> Result<DebtOpsOutcome, &'static str> {
        let mut changed_direction = branch_ops.changed_direction;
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
                    let bid = self.branch(branch, &branch_ops.refs)?;
                    if !bounded(question) {
                        return Err("invalid_question");
                    }
                    // Source may be this turn's zero-based event ref, or an existing ledger UUID.
                    let source = resolve_event_ref(source_event, turn.student_id);
                    if !self
                        .events
                        .iter()
                        .any(|e| e.id == source && e.active && e.branch == bid)
                    {
                        return Err("unknown_source_event");
                    }
                    let is_critical = *critical || *kind == DebtType::CoreContradiction;
                    if let Some(existing) = self.debts.iter_mut().find(|d| {
                        d.branch == bid && d.status == "open" && key(&d.question) == key(question)
                    }) {
                        let upgrade = !existing.critical && is_critical;
                        existing.critical |= is_critical;
                        new_critical |= upgrade;
                        changed_direction |= upgrade;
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
                        critical: is_critical,
                        weight_version: self.parameters.version.clone(),
                    });
                    if is_critical {
                        changed_direction = true;
                        new_critical = true;
                    }
                }
                DebtOperation::Resolve { debt, evidence, .. }
                | DebtOperation::Withdraw { debt, evidence } => {
                    proof(turn.student_text, evidence)?;
                    if b.engagement == Engagement::Refusal {
                        return Err("refusal_cannot_clear_debt");
                    }
                    let debt = self
                        .debts
                        .iter_mut()
                        .find(|d| d.id == *debt && d.status == "open")
                        .ok_or("unknown_debt")?;
                    let explicit_link = if let DebtOperation::Resolve {
                        supporting_event: Some(reference),
                        resolution_reason,
                        ..
                    } = operation
                    {
                        if !self.parameters.validated_evidence_updates || !self.local_autonomy {
                            return Err("unsupported_evidence_link");
                        }
                        if !resolution_reason.as_ref().is_some_and(|s| bounded(s)) {
                            return Err("missing_resolution_reason");
                        }
                        let source = resolve_event_ref(reference, turn.student_id);
                        if !self.events.iter().any(|e| {
                            e.id == source
                                && e.active
                                && e.student_message_id == turn.student_id
                                && e.branch == debt.branch
                                && debt.kind.required_events().contains(&e.kind)
                        }) {
                            return Err("unsupported_debt_resolution");
                        }
                        true
                    } else {
                        false
                    };
                    if matches!(operation, DebtOperation::Resolve { .. })
                        && matches!(
                            debt.kind,
                            DebtType::CounterexampleUnanswered | DebtType::BoundaryUnclear
                        )
                        && previous.and_then(|q| q.debt.as_deref()) != Some(debt.id.as_str())
                        && !explicit_link
                    {
                        return Err("debt_question_mismatch");
                    }
                    if matches!(operation, DebtOperation::Resolve { .. })
                        && !self.events.iter().any(|e| {
                            e.active
                                && e.student_message_id == turn.student_id
                                && e.branch == debt.branch
                                && debt.kind.required_events().contains(&e.kind)
                        })
                    {
                        return Err("unsupported_debt_resolution");
                    }
                    debt.status = if matches!(operation, DebtOperation::Resolve { .. }) {
                        "resolved"
                    } else {
                        "withdrawn"
                    }
                    .into();
                    debt.evidence = evidence.clone();
                    if events.progress.gain() < Progress::MinorClarification.gain() {
                        events.progress = Progress::MinorClarification;
                    }
                    events.gain = events.gain.max(
                        Progress::MinorClarification.gain()
                            * line_saturation(&self.branches, &branch_ops.revised, &debt.branch)
                            * events.novelty,
                    );
                }
            }
        }
        Ok(DebtOpsOutcome {
            changed_direction,
            new_critical,
        })
    }

    /// 研究參數 `settle_answered`：學生實質回答了上一題綁定的債務（同一條線上有這回合驗證過的事件），
    /// 伺服器直接結清。模型常只記釐清事件而不送 RESOLVE，債務留著，AI 就會回頭重問已答過的題目。
    pub(super) fn settle_answered_debt(
        &mut self,
        b: &Batch,
        previous: Option<&PendingQuestion>,
        refs: &BTreeMap<String, String>,
    ) -> Option<String> {
        if !self.parameters.settle_answered || b.engagement != Engagement::Answer {
            return None;
        }
        if !b.strategy.as_ref().is_none_or(|a| {
            use crate::exploration_strategy::InputClass;
            matches!(
                a.input_class,
                InputClass::NewInformation
                    | InputClass::StableAfterExploration
                    | InputClass::LocalComplete
            )
        }) {
            return None;
        }
        let target = previous.and_then(|q| q.debt.as_deref())?;
        let branch = self
            .debts
            .iter()
            .find(|d| d.id == target && d.status == "open")
            .map(|d| d.branch.clone())?;
        let answer = b
            .events
            .iter()
            .find(|e| self.branch(&e.branch, refs).is_ok_and(|bid| bid == branch))
            .map(|e| e.evidence.clone())?;
        let debt = self
            .debts
            .iter_mut()
            .find(|d| d.id == target && d.status == "open")?;
        debt.status = "resolved".into();
        debt.evidence = answer;
        Some(branch)
    }

    pub(super) fn verify_new_branches_have_claims(
        &self,
        student_id: uuid::Uuid,
    ) -> Result<(), &'static str> {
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

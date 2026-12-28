//! Deterministic ADDC ledger replay and reversible candidate state. No AI or database calls.
use crate::{
    dialogue_scoring::{Parameters, Progress, Scores, novelty_factor, saturation_factor},
    exploration_events::*,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Branch {
    pub id: String,
    pub proposition: String,
    pub label: String,
    pub status: String,
    pub created_order: usize,
    pub evidence_refs: Vec<Uuid>,
    pub score: f64,
    pub debt: f64,
    /// 上次改寫立場（REVISE）時這條線的 P；之後累積的 P 才算這條線的飽和程度。
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub revised_at: f64,
    /// 學生改採新立場時，取代這條線的新線（`status` 為 `superseded`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
}

/// 已修正（被新立場取代）的線：保留作紀錄、分數照算，但不再接受事件、問題與待答問題。
pub const SUPERSEDED: &str = "superseded";
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEvent {
    pub id: String,
    pub student_message_id: Uuid,
    pub branch: String,
    pub kind: EventType,
    pub proposition: String,
    pub evidence: String,
    pub question_id: Option<String>,
    pub active: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Debt {
    pub id: String,
    pub branch: String,
    pub kind: DebtType,
    pub question: String,
    pub source_event_id: String,
    pub status: String,
    pub evidence: String,
    pub critical: bool,
    pub weight_version: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Candidate {
    #[default]
    Exploring,
    ConvergeReady,
    WrappingUp,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingQuestion {
    pub id: String,
    pub text: String,
    pub branch: Option<String>,
    pub opens_topic: bool,
    #[serde(default)]
    pub debt: Option<String>,
    #[serde(default)]
    pub pending_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeliveredReply {
    pub ai_message_id: Uuid,
    pub student_message_id: Uuid,
    pub text: String,
    pub question_id: Option<String>,
    pub scoring_accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub local_autonomy: bool,
    #[serde(default)]
    pub strategy: Option<crate::exploration_strategy::State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy_ab: Option<crate::exploration_strategy::Assignment>,
    pub parameters: Parameters,
    pub revision: u64,
    pub last_evaluated_student_message_id: Option<Uuid>,
    pub branches: Vec<Branch>,
    pub events: Vec<LedgerEvent>,
    pub debts: Vec<Debt>,
    pub scores: Scores,
    pub candidate: Candidate,
    pub ready_since_turn: Option<u64>,
    pub reason: String,
    pub active_topic_id: Option<String>,
    pub pending_question: Option<PendingQuestion>,
    #[serde(default)]
    pub delivered_replies: Vec<DeliveredReply>,
    pub topic_started_turn: u64,
    pub local_explorations: u64,
    pub local_no_progress: u64,
    pub confirmation_declined: bool,
    pub partial: bool,
    #[serde(default)]
    pub rejected_turns: u64,
    /// AI 最近各題問的是哪條線（舊到新，沒有線為 None；只留最近 drill_limit+1 題），
    /// `Parameters::drill_limit` 防繞圈用；未設定 drill_limit 時永遠是空的。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_lines: Vec<Option<String>>,
    /// 連續語意不明的回答數（`Parameters::ambiguous_limit` 用）。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ambiguous_streak: u32,
    /// 整場累積的證據權重（只增不減，`Parameters::novelty_tau` 用）；未設定 novelty_tau 時永遠是 0。
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub earned_weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    pub scores: Scores,
    pub candidate: Candidate,
    pub reason: String,
    pub progress: Progress,
    #[serde(default = "observed_progress_default")]
    pub progress_observed: bool,
    pub reason_codes: Vec<String>,
}

fn observed_progress_default() -> bool {
    true
}

pub struct TurnEvidence<'a> {
    pub student_id: Uuid,
    pub student_text: &'a str,
    pub reply_text: &'a str,
    pub previous_question_heard: bool,
}

pub(crate) fn key(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn bounded(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 500
}
fn proof(text: &str, quote: &str) -> Result<(), &'static str> {
    if !bounded(quote) || !text.contains(quote) {
        Err("invalid_evidence")
    } else {
        Ok(())
    }
}
pub(crate) fn id(student: Uuid, kind: &str, index: usize) -> String {
    let digest = Sha256::digest(format!("{student}/{kind}/{index}"));
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes).to_string()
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

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_f64(x: &f64) -> bool {
    *x == 0.
}

/// 這回合在這條線上的新內容還算多少進展。這回合改寫了立場的線重新起算，不打折。
fn line_saturation(branches: &[Branch], revised: &BTreeSet<String>, branch: &str) -> f64 {
    if revised.contains(branch) {
        return 1.;
    }
    branches
        .iter()
        .find(|b| b.id == branch)
        .map_or(1., |b| saturation_factor(b.score, b.revised_at))
}

impl Registry {
    pub fn new(parameters: Parameters) -> Result<Self, &'static str> {
        parameters.validate().map_err(|_| "invalid_parameters")?;
        let scores =
            Scores::calculate(0., 0., 0., &parameters).map_err(|_| "invalid_parameters")?;
        Ok(Self {
            local_autonomy: false,
            strategy: None,
            strategy_ab: None,
            parameters,
            scores,
            revision: 0,
            last_evaluated_student_message_id: None,
            branches: vec![],
            events: vec![],
            debts: vec![],
            candidate: Candidate::Exploring,
            ready_since_turn: None,
            reason: "initial".into(),
            active_topic_id: None,
            pending_question: None,
            delivered_replies: vec![],
            topic_started_turn: 0,
            local_explorations: 0,
            local_no_progress: 0,
            confirmation_declined: false,
            partial: true,
            rejected_turns: 0,
            recent_lines: vec![],
            ambiguous_streak: 0,
            earned_weight: 0.,
        })
    }

    /// Clone first: any invalid reference or evidence rejects the entire batch, without partial updates.
    pub fn apply(
        &mut self,
        batch: &Batch,
        turn: TurnEvidence<'_>,
    ) -> Result<Evaluation, &'static str> {
        if self.last_evaluated_student_message_id == Some(turn.student_id) {
            return Err("already_evaluated");
        }
        let mut next = self.clone();
        let evaluation = next.apply_inner(batch, turn)?;
        *self = next;
        Ok(evaluation)
    }

    fn branch(
        &self,
        reference: &str,
        refs: &BTreeMap<String, String>,
    ) -> Result<String, &'static str> {
        let reference = refs.get(reference).map(String::as_str).unwrap_or(reference);
        self.branches
            .iter()
            .find(|b| b.id == reference && b.status == "active")
            .map(|b| b.id.clone())
            .ok_or("unknown_branch")
    }

    fn apply_inner(
        &mut self,
        b: &Batch,
        turn: TurnEvidence<'_>,
    ) -> Result<Evaluation, &'static str> {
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
                if matches!(c.kind,ContradictionKind::PossibleConflict|ContradictionKind::AiMisinterpretation)
                    && let Some(prior)=self.events.iter().find(|e|e.id==c.prior_event)
                    && b.branch_operations.iter().any(|op|matches!(op,BranchOperation::Update{branch,proposition,..}
                        if *branch==prior.branch && self.branches.iter().any(|b|b.id==*branch&&key(&b.proposition)!=key(proposition)))) {
                    return Err("strategy_unconfirmed_claim_overwrite");
                }
            }
        }
        let previous = self.pending_question.clone();
        let previously_ready = self.candidate != Candidate::Exploring;
        let mut refs = BTreeMap::new();
        let mut touched = BTreeSet::new();
        let mut revised = BTreeSet::new();
        let mut superseded = BTreeSet::new();
        let mut changed_direction = false;
        let mut new_critical = false;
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
        let mut progress = Progress::NoProgress;
        // H 用的進展：同一條線挖得越深，新內容打越多折（新主張、解決矛盾、改寫立場不打折）；
        // 設了 novelty_tau 時，所有進展再乘上全場新意折扣（越後面的新線越不會把 H 拉回去）
        let mut gain: f64 = 0.;
        let novelty = novelty_factor(self.earned_weight, self.parameters.novelty_tau);
        // 改寫立場、改採新立場（取代舊線）、新核心主張、解決矛盾是真正的轉折：這一回合不算防繞圈的強制停滯
        let mut breakthrough = !revised.is_empty() || !superseded.is_empty();
        let mut evidence_used = BTreeSet::new();
        for (index, event) in b.events.iter().enumerate() {
            proof(turn.student_text, &event.evidence)?;
            if !evidence_used.insert(key(&event.evidence)) {
                return Err("duplicate_evidence");
            }
            if !bounded(&event.proposition) {
                return Err("invalid_proposition");
            }
            let bid = self.branch(&event.branch, &refs)?;
            if matches!(
                event.kind,
                EventType::CounterexampleAnswered | EventType::BoundaryConfirmed
            ) {
                if event.previous_question_id.as_deref() != previous.as_ref().map(|p| p.id.as_str())
                    || previous.is_none()
                {
                    return Err("unasked_question");
                }
                if self.strategy.is_some()
                    && previous
                        .as_ref()
                        .and_then(|q| q.branch.as_ref())
                        .is_some_and(|branch| branch != &bid)
                {
                    return Err("question_branch_mismatch");
                }
            } else if event.previous_question_id.is_some()
                && event.previous_question_id.as_deref() != previous.as_ref().map(|p| p.id.as_str())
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
                line_saturation(&self.branches, &revised, &bid)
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
                    let bid = self.branch(branch, &refs)?;
                    if !bounded(question) {
                        return Err("invalid_question");
                    }
                    // Source may be this turn's zero-based event ref, or an existing ledger UUID.
                    let source = source_event
                        .strip_prefix("event:")
                        .and_then(|s| s.parse::<usize>().ok())
                        .map(|i| id(turn.student_id, "event", i))
                        .unwrap_or_else(|| source_event.clone());
                    if !self
                        .events
                        .iter()
                        .any(|e| e.id == source && e.active && e.branch == bid)
                    {
                        return Err("unknown_source_event");
                    }
                    if let Some(existing) = self.debts.iter_mut().find(|d| {
                        d.branch == bid && d.status == "open" && key(&d.question) == key(question)
                    }) {
                        let upgrade = !existing.critical
                            && (*critical || *kind == DebtType::CoreContradiction);
                        existing.critical |= *critical || *kind == DebtType::CoreContradiction;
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
                        critical: *critical || *kind == DebtType::CoreContradiction,
                        weight_version: self.parameters.version.clone(),
                    });
                    if *critical || *kind == DebtType::CoreContradiction {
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
                        let source = reference
                            .strip_prefix("event:")
                            .and_then(|s| s.parse::<usize>().ok())
                            .map(|i| id(turn.student_id, "event", i))
                            .unwrap_or_else(|| reference.clone());
                        if !self.events.iter().any(|e| {
                            e.id == source
                                && e.active
                                && e.student_message_id == turn.student_id
                                && e.branch == debt.branch
                                && supports_debt(debt.kind, e.kind)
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
                        && previous.as_ref().and_then(|q| q.debt.as_deref())
                            != Some(debt.id.as_str())
                        && !explicit_link
                    {
                        return Err("debt_question_mismatch");
                    }
                    if matches!(operation, DebtOperation::Resolve { .. })
                        && !self.events.iter().any(|e| {
                            e.active
                                && e.student_message_id == turn.student_id
                                && e.branch == debt.branch
                                && supports_debt(debt.kind, e.kind)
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
                    if progress.gain() < Progress::MinorClarification.gain() {
                        progress = Progress::MinorClarification;
                    }
                    gain = gain.max(
                        Progress::MinorClarification.gain()
                            * line_saturation(&self.branches, &revised, &debt.branch)
                            * novelty,
                    );
                }
            }
        }
        // 研究參數 settle_answered：學生實質回答了上一題綁定的債務（同一條線上有這回合驗證過的事件），
        // 伺服器直接結清。模型常只記釐清事件而不送 RESOLVE，債務留著，AI 就會回頭重問已答過的題目。
        let mut settled_branch = None;
        if self.parameters.settle_answered
            && b.engagement == Engagement::Answer
            && b.strategy.as_ref().is_none_or(|a| {
                use crate::exploration_strategy::InputClass;
                matches!(
                    a.input_class,
                    InputClass::NewInformation
                        | InputClass::StableAfterExploration
                        | InputClass::LocalComplete
                )
            })
            && let Some(target) = previous.as_ref().and_then(|q| q.debt.as_deref())
            && let Some(branch) = self
                .debts
                .iter()
                .find(|d| d.id == target && d.status == "open")
                .map(|d| d.branch.clone())
            && let Some(answer) = b
                .events
                .iter()
                .find(|e| self.branch(&e.branch, &refs).is_ok_and(|bid| bid == branch))
                .map(|e| e.evidence.clone())
            && let Some(debt) = self
                .debts
                .iter_mut()
                .find(|d| d.id == target && d.status == "open")
        {
            debt.status = "resolved".into();
            debt.evidence = answer;
            settled_branch = Some(branch);
        }
        for branch in self.branches.iter().filter(|branch| {
            branch.status == "active" && branch.evidence_refs.first() == Some(&turn.student_id)
        }) {
            if !self
                .events
                .iter()
                .any(|e| e.active && e.branch == branch.id && e.kind == EventType::CoreClaim)
            {
                return Err("branch_without_student_claim");
            }
        }
        // Never let an unsubstantiated progress label lower H.
        let progress_mismatch = b.progress_class.gain() > progress.gain();
        if progress_mismatch && !(self.local_autonomy && self.parameters.validated_evidence_updates)
        {
            return Err("unsupported_progress");
        }
        // A supported event determines gain. An empty contradictory proposal is not
        // evidence of stagnation: keep H unobserved and forbid autonomous termination.
        let strategy_analysis = if self.strategy.is_some() {
            Some(
                b.strategy
                    .as_ref()
                    .ok_or(if b.strategy_error.is_some() {
                        "invalid_strategy_schema"
                    } else {
                        "missing_strategy_analysis"
                    })
                    .and_then(|a| a.validate_turn(self, &turn, &refs)),
            )
        } else {
            None
        };
        let repeated_completed_goal = progress == Progress::NoProgress
            && strategy_analysis.as_ref().is_some_and(|a| {
                a.as_ref().is_ok_and(|a| {
                    a.repeats_completed_goal(
                        self.strategy.as_ref().and_then(|s| s.analysis.as_ref()),
                    )
                })
            });
        // Supported current-turn progress does not depend on a future plan.
        // Without progress, retain the existing current-input classification and
        // evidence checks; absent input is not evidence of zero progress.
        let ambiguous_streak =
            if b.strategy.as_ref().is_some_and(|a| {
                a.input_class == crate::exploration_strategy::InputClass::Ambiguous
            }) {
                self.ambiguous_streak.saturating_add(1)
            } else {
                0
            };
        // 回答的題目所在的線，最近 drill_limit+1 題裡已有 drill_limit 題，或連續第 ambiguous_limit 次語意不明：
        // 算作停滯（H 以無進展計），持續打轉的對話幾回合內就會到 stagnation_threshold 而收斂；
        // 這一回合有轉折（改寫立場、新核心主張、解決矛盾）時不算
        let forced_stagnation = !breakthrough
            && (self.drilling_past_limit()
                || self
                    .parameters
                    .ambiguous_limit
                    .is_some_and(|limit| ambiguous_streak >= limit));
        // 沒有事件可能是帳本漏記，也可能是學生看不懂或抱怨：模型沒說「沒有新內容」就當成不知道
        let unexplained = self.parameters.guidance
            && progress == Progress::NoProgress
            && b.student_added != Some(StudentAdded::NothingNew);
        let forced_stagnation = forced_stagnation && !unexplained;
        let progress_observed = forced_stagnation
            || (!unexplained
                && (!progress_mismatch || progress != Progress::NoProgress)
                && (self.strategy.is_none()
                    || progress != Progress::NoProgress
                    || b.strategy.as_ref().is_some_and(|a| {
                        a.input_class
                            == crate::exploration_strategy::InputClass::StableAfterExploration
                            && proof(turn.student_text, &a.evidence).is_ok()
                    })));
        let mut affected = BTreeSet::new();
        let mut include = |reference: &String| {
            affected.insert(reference.clone());
            if let Some(resolved) = refs.get(reference) {
                affected.insert(resolved.clone());
            }
        };
        for operation in &b.branch_operations {
            match operation {
                BranchOperation::Add {
                    reference,
                    supersedes,
                    ..
                } => {
                    include(reference);
                    if let Some(old) = supersedes {
                        include(old);
                    }
                }
                BranchOperation::Update { branch, .. }
                | BranchOperation::Revise { branch, .. }
                | BranchOperation::Retract { branch, .. } => include(branch),
                BranchOperation::Merge { branch, into, .. } => {
                    include(branch);
                    include(into);
                }
            }
        }
        for event in &b.events {
            include(&event.branch);
        }
        if let Some(branch) = &settled_branch {
            include(branch);
        }
        for operation in &b.debt_operations {
            match operation {
                DebtOperation::Open { branch, .. } => include(branch),
                DebtOperation::Resolve { debt, .. } | DebtOperation::Withdraw { debt, .. } => {
                    if let Some(debt) = self.debts.iter().find(|d| d.id == *debt) {
                        include(&debt.branch);
                    }
                }
            }
        }
        self.recompute_affected(&affected)?;
        for branch in self.branches.iter_mut().filter(|b| revised.contains(&b.id)) {
            branch.revised_at = branch.score;
        }
        let was_wrapping = self.candidate == Candidate::WrappingUp;
        if progress_observed
            && (self.local_autonomy || !was_wrapping || progress != Progress::NoProgress)
        {
            let gain = if forced_stagnation { 0. } else { gain };
            self.scores.h = self
                .parameters
                .next_h_with_gain(self.scores.h, gain)
                .map_err(|_| "invalid_scores")?;
        }
        self.scores = Scores::calculate(
            self.scores.p,
            self.scores.d,
            self.scores.h,
            &self.parameters,
        )
        .map_err(|_| "invalid_scores")?;
        self.revision += 1;
        let new_cores: Vec<_> = self
            .events
            .iter()
            .filter(|e| {
                e.active
                    && e.student_message_id == turn.student_id
                    && e.kind == EventType::CoreClaim
            })
            .map(|e| e.branch.clone())
            .collect();
        let current = previous
            .as_ref()
            .and_then(|q| q.branch.as_ref())
            .and_then(|bid| self.branch(bid, &refs).ok())
            .or_else(|| {
                if new_cores.len() == 1 {
                    Some(new_cores[0].clone())
                } else if previous.as_ref().is_some_and(|q| q.opens_topic) {
                    None
                } else {
                    self.active_topic_id
                        .as_ref()
                        .and_then(|bid| self.branch(bid, &refs).ok())
                }
            });
        if current != self.active_topic_id {
            self.active_topic_id = current.clone();
            self.topic_started_turn = self.revision;
            self.local_explorations = 0;
            self.local_no_progress = 0;
        }
        let explored_current = current.as_ref().is_some_and(|bid| {
            previous
                .as_ref()
                .is_some_and(|q| q.branch.as_ref() == Some(bid))
        });
        if explored_current && progress_observed {
            self.local_explorations += 1;
            self.local_no_progress = if progress == Progress::NoProgress {
                self.local_no_progress + 1
            } else {
                0
            };
        }
        let major = (b.major_change && changed_direction) || new_critical;
        let ready = self.scores.f >= self.parameters.ready_threshold
            || self.scores.h >= self.parameters.stagnation_threshold;
        let exit = self
            .parameters
            .exit_threshold
            .unwrap_or(self.parameters.ready_threshold);
        let mut reason = "exploring";
        // A completed line can consume an existing ready state without treating
        // its acknowledgement as new stagnation evidence. Reevaluate the ledger
        // after this turn; missing/invalid strategy and refusals never authorize it.
        let finish_pending = self.local_autonomy
            && previously_ready
            && ready
            && !progress_mismatch
            && matches!(b.engagement, Engagement::Answer | Engagement::Continue)
            && b.next_question.is_none()
            && b.current_topic_status == TopicStatus::Clarified
            && strategy_analysis.as_ref().is_some_and(|a| {
                a.as_ref().is_ok_and(|a| {
                    a.input_class == crate::exploration_strategy::InputClass::LocalComplete
                        && a.local_converged
                        && a.decision.strategy
                            == Some(crate::exploration_strategy::Strategy::Conclude)
                })
            });
        if finish_pending {
            self.candidate = Candidate::WrappingUp;
            reason = "MODEL_THRESHOLD_TOPIC_FINISHED";
        } else if !progress_observed {
            if self.candidate == Candidate::WrappingUp {
                self.candidate = Candidate::ConvergeReady;
            }
            reason = "EVIDENCE_ACCEPTED_PROGRESS_UNOBSERVED";
        } else if self.local_autonomy {
            // Experimental model only: no minimum P, evidence-count, debt-zero,
            // critical-debt or independent local-stagnation gates.
            if !ready && (self.candidate == Candidate::Exploring || self.scores.f < exit) {
                self.candidate = Candidate::Exploring;
                self.ready_since_turn = None;
                reason = "MODEL_THRESHOLD_REVOKED";
            } else if self.candidate == Candidate::Exploring {
                self.candidate = Candidate::ConvergeReady;
                self.ready_since_turn = Some(self.revision);
                reason = "MODEL_THRESHOLD_REACHED";
            } else if b.next_question.is_none()
                && (b.current_topic_status == TopicStatus::Clarified
                    || (b.current_topic_status == TopicStatus::Stalled
                        && self.scores.h >= self.parameters.stagnation_threshold))
            {
                self.candidate = Candidate::WrappingUp;
                reason = "MODEL_THRESHOLD_TOPIC_FINISHED";
            } else {
                self.candidate = Candidate::ConvergeReady;
                reason = "MODEL_THRESHOLD_FINISH_CURRENT_TOPIC";
            }
        } else if b.engagement == Engagement::End {
            reason = "USER_REQUEST";
        } else if major
            || b.engagement == Engagement::Continue
            || (was_wrapping && progress != Progress::NoProgress)
        {
            self.candidate = Candidate::Exploring;
            self.ready_since_turn = None;
            self.confirmation_declined = was_wrapping;
            reason = "candidate_revoked";
        } else if self.candidate != Candidate::Exploring
            && self.scores.f < exit
            && self.scores.h < self.parameters.stagnation_threshold
        {
            self.candidate = Candidate::Exploring;
            self.ready_since_turn = None;
            reason = "below_threshold";
        } else if self.candidate == Candidate::Exploring && ready {
            if !self.confirmation_declined || progress != Progress::NoProgress {
                self.candidate = Candidate::ConvergeReady;
                self.ready_since_turn = Some(self.revision);
                self.confirmation_declined = false;
                reason = "threshold_reached";
            }
        } else if self.candidate == Candidate::ConvergeReady {
            let active: Vec<_> = self.events.iter().filter(|e| e.active).collect();
            let has_claim = active.iter().any(|e| e.kind == EventType::CoreClaim);
            let has_reason = active.iter().any(|e| e.kind == EventType::NewReason);
            let tested = current.as_ref().is_some_and(|bid| {
                active.iter().any(|e| {
                    &e.branch == bid
                        && matches!(
                            e.kind,
                            EventType::CounterexampleAnswered | EventType::BoundaryConfirmed
                        )
                })
            });
            let local_debt = current
                .as_ref()
                .and_then(|bid| self.branches.iter().find(|x| &x.id == bid))
                .map(|b| b.debt)
                .unwrap_or(f64::INFINITY);
            let stalled = self.scores.h >= self.parameters.stagnation_threshold
                && self.local_no_progress > 0
                && self.local_explorations > 0;
            let current_claim_and_reason = current.as_ref().is_some_and(|bid| {
                active
                    .iter()
                    .any(|e| &e.branch == bid && e.kind == EventType::CoreClaim)
                    && active
                        .iter()
                        .any(|e| &e.branch == bid && e.kind == EventType::NewReason)
            });
            let complete = current_claim_and_reason
                && local_debt == 0.
                && tested
                && b.current_topic_status == TopicStatus::Clarified;
            let natural = complete
                && self.scores.d == 0.
                && has_claim
                && has_reason
                && self.scores.f >= self.parameters.ready_threshold
                && !self.debts.iter().any(|d| d.status == "open" && d.critical);
            // A newly streamed question always remains pending; never cut it off to summarize.
            if b.next_question.is_none() && (natural || stalled) {
                self.candidate = Candidate::WrappingUp;
                reason = if natural {
                    "NATURAL_CONVERGENCE"
                } else if self.scores.d > 0. {
                    "STALLED_INCOMPLETE"
                } else {
                    "STALLED"
                };
            } else {
                reason = "finish_current_topic";
            }
        } else if was_wrapping {
            reason = "awaiting_explicit_confirmation";
        }
        let question_binding = (|| -> Result<Option<PendingQuestion>, &'static str> {
            if let Some(q) = &b.next_question {
                if !bounded(&q.text) || !turn.reply_text.contains(&q.text) {
                    return Err("question_reply_mismatch");
                }
                let branch = q
                    .branch
                    .as_ref()
                    .map(|s| self.branch(s, &refs))
                    .transpose()?;
                let target_debt = q
                    .debt
                    .as_ref()
                    .map(|reference| {
                        if let Some(index) = reference
                            .strip_prefix("debt:")
                            .and_then(|s| s.parse::<usize>().ok())
                        {
                            if !matches!(
                                b.debt_operations.get(index),
                                Some(DebtOperation::Open { .. })
                            ) {
                                return Err("unknown_target_debt");
                            }
                            let generated = id(turn.student_id, "debt", index);
                            // Deduplication may have retained an existing debt instead of a generated ID.
                            let DebtOperation::Open { question, .. } = &b.debt_operations[index]
                            else {
                                return Err("unknown_target_debt");
                            };
                            self.debts
                                .iter()
                                .find(|d| {
                                    d.status == "open"
                                        && Some(&d.branch) == branch.as_ref()
                                        && (d.id == generated || key(&d.question) == key(question))
                                })
                                .map(|d| d.id.clone())
                                .ok_or("unknown_target_debt")
                        } else {
                            Ok(reference.clone())
                        }
                    })
                    .transpose()?;
                if let Some(debt_id) = &target_debt
                    && !self.debts.iter().any(|d| {
                        d.id == *debt_id && d.status == "open" && Some(&d.branch) == branch.as_ref()
                    })
                {
                    return Err("unknown_target_debt");
                }
                if q.opens_topic && !q.pending_label.as_ref().is_some_and(|s| bounded(s)) {
                    return Err("missing_pending_label");
                }
                if previously_ready && self.candidate != Candidate::Exploring && q.opens_topic {
                    reason = "policy_violation_new_topic";
                }
                Ok(Some(PendingQuestion {
                    id: id(turn.student_id, "question", 0),
                    text: q.text.clone(),
                    branch,
                    opens_topic: q.opens_topic,
                    debt: target_debt,
                    pending_label: q.pending_label.clone(),
                }))
            } else {
                if self.strategy.is_some() && turn.reply_text.contains(['?', '？', '¿']) {
                    return Err("untracked_visible_question");
                }
                Ok(None)
            }
        })();
        // 這一題問的是哪條線：綁定失敗（例如問句和記錄的下一題對不上）時仍看模型記錄的分支，不中斷計數。
        // 開新面向的題目（opens_topic）不算在原本那條線上：學生回答後才會成為新線（這回合剛開的新線除外）
        let new_line = |branch: &String| refs.values().any(|new| new == branch);
        let line = match &question_binding {
            Ok(question) => question
                .as_ref()
                .and_then(|q| q.branch.clone().filter(|b| !q.opens_topic || new_line(b))),
            Err(_) => b.next_question.as_ref().and_then(|q| {
                q.branch
                    .as_ref()
                    .and_then(|reference| self.branch(reference, &refs).ok())
                    .filter(|b| !q.opens_topic || new_line(b))
            }),
        };
        let mut question_error = None;
        match question_binding {
            Ok(question) => self.pending_question = question,
            Err(error) if self.strategy.is_some() => {
                question_error = Some(error);
                self.bind_unclassified_question(turn.student_id, turn.reply_text);
                // A visible question still needs an answer before ending, but
                // its failed binding cannot undo this turn's mathematical input.
                if self.candidate == Candidate::WrappingUp {
                    self.candidate = Candidate::ConvergeReady;
                    reason = "MODEL_THRESHOLD_FINISH_CURRENT_TOPIC";
                }
            }
            Err(error) => return Err(error),
        }
        if let Some(limit) = self.parameters.drill_limit {
            // 改寫立場後，那條線重新開始計數：之前問過的題不再算作繞圈（被新立場取代的線也一樣）
            for past in &mut self.recent_lines {
                if past
                    .as_ref()
                    .is_some_and(|l| revised.contains(l) || superseded.contains(l))
                {
                    *past = None;
                }
            }
            self.recent_lines.push(line);
            let excess = self.recent_lines.len().saturating_sub(limit as usize + 1);
            self.recent_lines.drain(..excess);
        }
        self.ambiguous_streak = ambiguous_streak;
        self.last_evaluated_student_message_id = Some(turn.student_id);
        self.partial = !progress_observed;
        self.reason = reason.into();
        let mut reason_codes = if progress == Progress::NoProgress
            && b.next_question
                .as_ref()
                .zip(previous.as_ref())
                .is_some_and(|(new, old)| key(&new.text) == key(&old.text))
        {
            vec!["AI_REPEATED_QUESTION".into()]
        } else {
            vec![]
        };
        if progress_mismatch {
            reason_codes.push("DECLARED_PROGRESS_EXCEEDS_EVIDENCE".into());
        }
        if !progress_observed {
            reason_codes.push("H_AND_F_UNOBSERVED".into());
        }
        if let Some(error) = question_error {
            reason_codes.push(error.into());
        }
        if let Some(state) = &mut self.strategy {
            use crate::exploration_strategy::{InputClass, Strategy};
            state.conflicts.clear();
            state.normalizations.clear();
            match strategy_analysis {
                Some(Ok(analysis)) => {
                    if repeated_completed_goal {
                        state.conflicts.push("REPEATED_COMPLETED_OBJECTIVE".into());
                    }
                    if let Some(target) = analysis.selected_target() {
                        if self.pending_question.is_none() {
                            state
                                .conflicts
                                .push("SELECTED_TARGET_WITHOUT_QUESTION".into());
                        } else if target.axis_id.is_some()
                            && self
                                .pending_question
                                .as_ref()
                                .and_then(|q| q.branch.as_ref())
                                != target.axis_id.as_ref()
                        {
                            state
                                .conflicts
                                .push("QUESTION_AXIS_DIFFERS_FROM_SELECTED_TARGET".into());
                        }
                    }
                    if b.strategy.as_ref().is_some_and(|raw| {
                        raw.candidates.iter().any(|t| {
                            analysis.candidates.iter().any(|a| {
                                a.target_id == t.target_id
                                    && (a.debt_weight - t.debt_weight).abs() > 1e-9
                            })
                        })
                    }) {
                        state
                            .normalizations
                            .push("DEBT_WEIGHT_FROM_VERIFIED_LEDGER".into());
                    }
                    if analysis.input_class == InputClass::AiRepetition {
                        reason_codes.push("AI_CAUSED_STAGNATION".into());
                    }
                    if analysis.candidates.is_empty() && !ready {
                        state
                            .conflicts
                            .push("NO_VALID_TARGET_BELOW_GLOBAL_THRESHOLD".into());
                    }
                    if analysis.decision.strategy == Some(Strategy::Conclude)
                        && self.candidate != Candidate::WrappingUp
                    {
                        state
                            .conflicts
                            .push("CONCLUDE_NOT_AUTHORIZED_BY_FRESH_STATE".into());
                    }
                    if previously_ready
                        && ready
                        && analysis.decision.strategy == Some(Strategy::Transition)
                    {
                        state.conflicts.push("PENDING_CLOSURE_NEW_TARGET".into());
                    }
                    state.analysis = Some(analysis);
                    state.validation_error = None;
                }
                Some(Err(error)) => {
                    state.analysis = None;
                    state.validation_error = Some(error.into());
                    state.conflicts.push("STRATEGY_ANALYSIS_UNAVAILABLE".into());
                }
                None => {}
            }
            state.last_reply = turn.reply_text.chars().take(1500).collect();
            if let Some(error) = question_error {
                state.validation_error = Some(error.into());
                state
                    .conflicts
                    .push("DELIVERED_QUESTION_UNCLASSIFIED".into());
            }
            state.q_enabled = false;
            state.global_thresholds_met = ready;
            state.global_observed = progress_observed;
            state.closure_pending = self.candidate == Candidate::ConvergeReady;
        }
        Ok(Evaluation {
            scores: self.scores,
            candidate: self.candidate,
            reason: reason.into(),
            progress,
            progress_observed,
            reason_codes,
        })
    }

    /// An ambiguous, operation-free clarification can preserve the exact existing target.
    /// It remains unscored: this only binds the verified visible question, never evidence.
    /// 學生正在回答的題目所在的線已被問到上限（未設定 `drill_limit` 時永遠 false）。
    pub fn drilling_past_limit(&self) -> bool {
        self.circling_line().is_some()
    }

    /// 最近一題所在的線，若最近 `drill_limit`+1 題裡有 `drill_limit` 題都問這條線（中間短暫換線仍算）。
    pub fn circling_line(&self) -> Option<&str> {
        let limit = self.parameters.drill_limit? as usize;
        let last = self.recent_lines.last()?.as_deref()?;
        let start = self.recent_lines.len().saturating_sub(limit + 1);
        let count = self.recent_lines[start..]
            .iter()
            .filter(|line| line.as_deref() == Some(last))
            .count();
        (count >= limit).then_some(last)
    }

    pub fn bind_verified_clarification(&mut self, b: &Batch, student: Uuid, reply: &str) -> bool {
        if !self.local_autonomy
            || !self.parameters.validated_evidence_updates
            || !b.branch_operations.is_empty()
            || !b.events.is_empty()
            || !b.debt_operations.is_empty()
            || b.progress_class != Progress::NoProgress
            || b.engagement != Engagement::Ambiguous
            || b.relation == Relation::OffTopic
        {
            return false;
        }
        let Some(q) = &b.next_question else {
            return false;
        };
        let Some(previous) = &self.pending_question else {
            return false;
        };
        if q.opens_topic
            || !bounded(&q.text)
            || !reply.contains(&q.text)
            || q.branch.is_none()
            || q.debt.is_none()
            || q.branch != previous.branch
            || q.debt != previous.debt
            || !self
                .branches
                .iter()
                .any(|b| b.status == "active" && Some(&b.id) == q.branch.as_ref())
            || !self.debts.iter().any(|d| {
                d.status == "open"
                    && Some(&d.id) == q.debt.as_ref()
                    && Some(&d.branch) == q.branch.as_ref()
            })
        {
            return false;
        }
        self.pending_question = Some(PendingQuestion {
            id: id(student, "question", 0),
            text: q.text.clone(),
            branch: q.branch.clone(),
            debt: q.debt.clone(),
            opens_topic: false,
            pending_label: q.pending_label.clone(),
        });
        true
    }

    /// An invalid batch cannot leave an older question bound to the newly streamed reply.
    /// Retain the actual visible text conservatively, without assigning it to a student branch.
    pub fn bind_unclassified_question(&mut self, student: Uuid, reply: &str) {
        if self.strategy.is_some() && !reply.contains(['?', '？']) {
            self.pending_question = None;
            return;
        }
        self.pending_question = Some(PendingQuestion {
            id: id(student, "question", 0),
            text: reply.to_owned(),
            branch: None,
            opens_topic: true,
            debt: None,
            pending_label: Some("unclassified".into()),
        });
        if self.strategy.is_none() {
            self.active_topic_id = None;
            self.local_explorations = 0;
            self.local_no_progress = 0;
        }
    }

    /// Delivery history is independent of scoring success. IDs come from stored
    /// assistant messages, not model output; failed analysis cannot erase a reply.
    pub fn record_delivered_reply(&mut self, ai: Uuid, student: Uuid, reply: &str, accepted: bool) {
        if self.strategy.is_none() || self.delivered_replies.iter().any(|r| r.ai_message_id == ai) {
            return;
        }
        if let Some(q) = &mut self.pending_question {
            q.id = ai.to_string();
        }
        self.delivered_replies.push(DeliveredReply {
            ai_message_id: ai,
            student_message_id: student,
            text: reply.chars().take(4000).collect(),
            question_id: self.pending_question.as_ref().map(|q| q.id.clone()),
            scoring_accepted: accepted,
        });
        if self.delivered_replies.len() > 32 {
            self.delivered_replies.remove(0);
        }
    }

    /// Recompute from the effective ledger, including after merge/retraction; never subtract capped P.
    /// Observation only: active unique event weights before per-axis decision caps.
    /// Retractions and merged duplicate facts never become new earned evidence.
    pub fn raw_axis_scores(&self) -> BTreeMap<String, f64> {
        self.branches
            .iter()
            .filter(|b| b.status == "active" || b.status == SUPERSEDED)
            .map(|branch| {
                let mut seen = BTreeSet::new();
                let raw = self
                    .events
                    .iter()
                    .filter(|e| e.active && e.branch == branch.id)
                    .filter(|e| seen.insert(key(&e.proposition)))
                    .map(|e| self.parameters.event_weights[e.kind.index()])
                    .sum();
                (branch.id.clone(), raw)
            })
            .collect()
    }

    pub fn recompute(&mut self) -> Result<(), &'static str> {
        let all = self.branches.iter().map(|b| b.id.clone()).collect();
        self.recompute_affected(&all)
    }

    fn recompute_affected(&mut self, affected: &BTreeSet<String>) -> Result<(), &'static str> {
        self.parameters
            .validate()
            .map_err(|_| "invalid_parameters")?;
        let mut total_p = 0.;
        let mut total_d = 0.;
        for branch in &mut self.branches {
            if !affected.contains(&branch.id) {
                total_p += branch.score;
                total_d += branch.debt;
                continue;
            }
            let mut seen = BTreeSet::new();
            let p: f64 = self
                .events
                .iter()
                .filter(|e| e.active && e.branch == branch.id)
                .filter(|e| seen.insert(key(&e.proposition)))
                .map(|e| self.parameters.event_weights[e.kind.index()])
                .sum();
            let mut debts = BTreeSet::new();
            let d: f64 = self
                .debts
                .iter()
                .filter(|d| d.status == "open" && d.branch == branch.id)
                .filter(|d| debts.insert(key(&d.question)))
                .map(|d| self.parameters.debt_weights[d.kind.index()])
                .sum();
            // 已修正的線保留作紀錄，探索成果照算；待答問題已撤回
            branch.score = if branch.status == "active" || branch.status == SUPERSEDED {
                if self.parameters.uncapped_axes {
                    p
                } else {
                    p.min(self.parameters.branch_max)
                }
            } else {
                0.
            };
            branch.debt = if branch.status == "active" { d } else { 0. };
            total_p += branch.score;
            total_d += branch.debt;
        }
        self.scores = Scores::calculate(total_p, total_d, self.scores.h, &self.parameters)
            .map_err(|_| "invalid_scores")?;
        Ok(())
    }
}

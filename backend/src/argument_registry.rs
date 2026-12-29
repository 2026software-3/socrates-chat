//! Deterministic ADDC ledger replay and reversible candidate state. No AI or database calls.
use crate::{
    dialogue_scoring::{Parameters, Progress, Scores, saturation_factor},
    exploration_events::*,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

mod ops;
mod state;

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

pub(crate) fn bounded(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 500
}

pub(crate) fn parse_ref_index(reference: &str, prefix: &str) -> Option<usize> {
    reference.strip_prefix(prefix)?.parse::<usize>().ok()
}

pub(crate) fn resolve_event_ref(reference: &str, student: Uuid) -> String {
    parse_ref_index(reference, "event:")
        .map(|i| id(student, "event", i))
        .unwrap_or_else(|| reference.to_owned())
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
        self.validate_batch_preconditions(b, &turn)?;
        let previous = self.pending_question.clone();
        let previously_ready = self.candidate != Candidate::Exploring;

        let branch_ops = self.apply_branch_ops(b, &turn)?;
        let mut events = self.apply_events(b, &turn, previous.as_ref(), &branch_ops)?;
        let debt_ops =
            self.apply_debt_ops(b, &turn, previous.as_ref(), &branch_ops, &mut events)?;
        let settled_branch = self.settle_answered_debt(b, previous.as_ref(), &branch_ops.refs);
        self.verify_new_branches_have_claims(turn.student_id)?;

        // Never let an unsubstantiated progress label lower H.
        let progress_mismatch = b.progress_class.gain() > events.progress.gain();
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
                    .and_then(|a| a.validate_turn(self, &turn, &branch_ops.refs)),
            )
        } else {
            None
        };
        let repeated_completed_goal = events.progress == Progress::NoProgress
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
        let forced_stagnation = !events.breakthrough
            && (self.drilling_past_limit()
                || self
                    .parameters
                    .ambiguous_limit
                    .is_some_and(|limit| ambiguous_streak >= limit));
        // 沒有事件可能是帳本漏記，也可能是學生看不懂或抱怨：模型沒說「沒有新內容」就當成不知道
        let unexplained = self.parameters.guidance
            && events.progress == Progress::NoProgress
            && b.student_added != Some(StudentAdded::NothingNew);
        let forced_stagnation = forced_stagnation && !unexplained;
        let progress_observed = forced_stagnation
            || (!unexplained
                && (!progress_mismatch || events.progress != Progress::NoProgress)
                && (self.strategy.is_none()
                    || events.progress != Progress::NoProgress
                    || b.strategy.as_ref().is_some_and(|a| {
                        a.input_class
                            == crate::exploration_strategy::InputClass::StableAfterExploration
                            && proof(turn.student_text, &a.evidence).is_ok()
                    })));

        let topic = self.recompute_scores_and_topic(&state::ScoreUpdateContext {
            batch: b,
            turn: &turn,
            previous: previous.as_ref(),
            branch_ops: &branch_ops,
            settled_branch: settled_branch.as_ref(),
            progress: events.progress,
            gain: events.gain,
            progress_observed,
            forced_stagnation,
        })?;
        let ready = self.scores.f >= self.parameters.ready_threshold
            || self.scores.h >= self.parameters.stagnation_threshold;
        let mut reason = self.transition_candidate(&state::TransitionContext {
            batch: b,
            previous_ready: previously_ready,
            was_wrapping: topic.was_wrapping,
            current: topic.current.as_deref(),
            progress: events.progress,
            progress_mismatch,
            progress_observed,
            changed_direction: debt_ops.changed_direction,
            new_critical: debt_ops.new_critical,
            strategy_analysis: strategy_analysis.as_ref(),
        });
        let question_error =
            self.bind_next_question(b, &turn, &branch_ops, previously_ready, &mut reason)?;

        self.ambiguous_streak = ambiguous_streak;
        self.last_evaluated_student_message_id = Some(turn.student_id);
        self.partial = !progress_observed;
        self.reason = reason.into();
        let mut reason_codes = if events.progress == Progress::NoProgress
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
        self.reconcile_strategy(
            b,
            turn.reply_text,
            strategy_analysis,
            repeated_completed_goal,
            previously_ready,
            ready,
            progress_observed,
            question_error,
            &mut reason_codes,
        );
        Ok(Evaluation {
            scores: self.scores,
            candidate: self.candidate,
            reason: reason.into(),
            progress: events.progress,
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

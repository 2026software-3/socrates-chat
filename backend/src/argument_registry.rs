//! Deterministic ADDC ledger replay and reversible candidate state. No AI or database calls.
mod branches;
mod convergence;
mod debts;
mod events;
mod questions;
mod scoring;
mod strategy;

use crate::{
    dialogue_scoring::{Parameters, Progress, Scores},
    exploration_events::{Batch, DebtType, EventType, Relation, SCHEMA_VERSION},
};
use scoring::line_saturation;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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

fn key(s: &str) -> String {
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

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_f64(x: &f64) -> bool {
    *x == 0.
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

    fn validate_batch(&self, b: &Batch, turn: &TurnEvidence<'_>) -> Result<(), &'static str> {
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
        self.check_strategy_operations(b)
    }

    fn apply_inner(
        &mut self,
        b: &Batch,
        turn: TurnEvidence<'_>,
    ) -> Result<Evaluation, &'static str> {
        self.validate_batch(b, &turn)?;
        let previously_ready = self.candidate != Candidate::Exploring;
        let changes = self.apply_branches(&b.branch_operations, &turn)?;
        let mut evidence = self.apply_events(&b.events, &turn, &changes)?;
        let debts = self.apply_debts(b, &turn, &changes, &mut evidence)?;
        self.check_new_claims(turn.student_id)?;
        let progress = evidence.progress;
        // Never let an unsubstantiated progress label lower H.
        let progress_mismatch = b.progress_class.gain() > progress.gain();
        if progress_mismatch && !(self.local_autonomy && self.parameters.validated_evidence_updates)
        {
            return Err("unsupported_progress");
        }
        // 先用已驗證的帳本檢查策略。策略無效時仍保留本回合可計分的證據。
        let strategy_analysis = self.analyze_strategy(b, &turn, &changes.refs);
        let progress_observed =
            self.update_scores(b, &turn, &changes, &debts, &evidence, progress_mismatch)?;
        self.revision += 1;
        self.update_topic(turn.student_id, &changes.refs, progress, progress_observed);
        let (mut reason, ready) = self.update_convergence(
            b,
            strategy_analysis.as_ref(),
            convergence::TurnProgress {
                progress,
                progress_observed,
                progress_mismatch,
                changed_direction: changes.changed_direction,
                new_critical: debts.new_critical,
            },
        );
        let repeated_question = progress == Progress::NoProgress
            && b.next_question
                .as_ref()
                .zip(self.pending_question.as_ref())
                .is_some_and(|(new, old)| key(&new.text) == key(&old.text));
        let question_error = match self.resolve_next_question(b, &turn, &changes.refs) {
            Ok(question) => {
                if previously_ready
                    && self.candidate != Candidate::Exploring
                    && question.as_ref().is_some_and(|q| q.opens_topic)
                {
                    reason = "policy_violation_new_topic";
                }
                self.pending_question = question;
                None
            }
            Err(error) if self.strategy.is_some() => {
                // 已顯示但未能分類的問題仍要等學生回答，這回合驗證過的證據照計。
                self.bind_unclassified_question(turn.student_id, turn.reply_text);
                if self.candidate == Candidate::WrappingUp {
                    self.candidate = Candidate::ConvergeReady;
                    reason = "MODEL_THRESHOLD_FINISH_CURRENT_TOPIC";
                }
                Some(error)
            }
            Err(error) => return Err(error),
        };
        self.record_question_line(
            b.next_question.as_ref(),
            &changes.refs,
            &changes.revised,
            &changes.superseded,
        );
        self.last_evaluated_student_message_id = Some(turn.student_id);
        self.partial = !progress_observed;
        self.reason = reason.into();
        let mut reason_codes = Vec::new();
        if repeated_question {
            reason_codes.push("AI_REPEATED_QUESTION".into());
        }
        if progress_mismatch {
            reason_codes.push("DECLARED_PROGRESS_EXCEEDS_EVIDENCE".into());
        }
        if !progress_observed {
            reason_codes.push("H_AND_F_UNOBSERVED".into());
        }
        if let Some(error) = question_error {
            reason_codes.push(error.into());
        }
        self.record_strategy_diagnostics(
            b,
            &turn,
            &mut reason_codes,
            strategy::Diagnostics {
                strategy_analysis,
                progress,
                ready,
                previously_ready,
                progress_observed,
                question_error,
            },
        );
        Ok(Evaluation {
            scores: self.scores,
            candidate: self.candidate,
            reason: reason.into(),
            progress,
            progress_observed,
            reason_codes,
        })
    }
}

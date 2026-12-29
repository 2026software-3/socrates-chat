use std::collections::{BTreeMap, BTreeSet};

use crate::{
    dialogue_scoring::{Progress, Scores},
    exploration_events::*,
    exploration_strategy::{Analysis, InputClass, Strategy},
};

use super::{
    Candidate, PendingQuestion, Registry, TurnEvidence, bounded, id, key, ops::BranchOpsOutcome,
    parse_ref_index,
};

pub(super) struct TopicState {
    pub current: Option<String>,
    pub was_wrapping: bool,
}

pub(super) struct TransitionContext<'a> {
    pub batch: &'a Batch,
    pub previous_ready: bool,
    pub was_wrapping: bool,
    pub current: Option<&'a str>,
    pub progress: Progress,
    pub progress_mismatch: bool,
    pub progress_observed: bool,
    pub changed_direction: bool,
    pub new_critical: bool,
    pub strategy_analysis: Option<&'a Result<Analysis, &'static str>>,
}

pub(super) struct ScoreUpdateContext<'a> {
    pub batch: &'a Batch,
    pub turn: &'a TurnEvidence<'a>,
    pub previous: Option<&'a PendingQuestion>,
    pub branch_ops: &'a BranchOpsOutcome,
    pub settled_branch: Option<&'a String>,
    pub progress: Progress,
    pub gain: f64,
    pub progress_observed: bool,
    pub forced_stagnation: bool,
}

impl Registry {
    pub(super) fn recompute_scores_and_topic(
        &mut self,
        ctx: &ScoreUpdateContext<'_>,
    ) -> Result<TopicState, &'static str> {
        let b = ctx.batch;
        let turn = ctx.turn;
        let previous = ctx.previous;
        let branch_ops = ctx.branch_ops;
        let settled_branch = ctx.settled_branch;
        let progress = ctx.progress;
        let gain = ctx.gain;
        let progress_observed = ctx.progress_observed;
        let forced_stagnation = ctx.forced_stagnation;
        let mut affected = BTreeSet::new();
        let mut include = |reference: &String| {
            affected.insert(reference.clone());
            if let Some(resolved) = branch_ops.refs.get(reference) {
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
        if let Some(branch) = settled_branch {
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
        for branch in self
            .branches
            .iter_mut()
            .filter(|b| branch_ops.revised.contains(&b.id))
        {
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
            .and_then(|q| q.branch.as_ref())
            .and_then(|bid| self.branch(bid, &branch_ops.refs).ok())
            .or_else(|| {
                if new_cores.len() == 1 {
                    Some(new_cores[0].clone())
                } else if previous.is_some_and(|q| q.opens_topic) {
                    None
                } else {
                    self.active_topic_id
                        .as_ref()
                        .and_then(|bid| self.branch(bid, &branch_ops.refs).ok())
                }
            });
        if current != self.active_topic_id {
            self.active_topic_id = current.clone();
            self.topic_started_turn = self.revision;
            self.local_explorations = 0;
            self.local_no_progress = 0;
        }
        let explored_current = current
            .as_ref()
            .is_some_and(|bid| previous.is_some_and(|q| q.branch.as_ref() == Some(bid)));
        if explored_current && progress_observed {
            self.local_explorations += 1;
            self.local_no_progress = if progress == Progress::NoProgress {
                self.local_no_progress + 1
            } else {
                0
            };
        }
        Ok(TopicState {
            current,
            was_wrapping,
        })
    }

    pub(super) fn transition_candidate(&mut self, ctx: &TransitionContext<'_>) -> &'static str {
        let b = ctx.batch;
        let major = (b.major_change && ctx.changed_direction) || ctx.new_critical;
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
            && ctx.previous_ready
            && ready
            && !ctx.progress_mismatch
            && matches!(b.engagement, Engagement::Answer | Engagement::Continue)
            && b.next_question.is_none()
            && b.current_topic_status == TopicStatus::Clarified
            && ctx.strategy_analysis.is_some_and(|a| {
                a.as_ref().is_ok_and(|a| {
                    a.input_class == InputClass::LocalComplete
                        && a.local_converged
                        && a.decision.strategy == Some(Strategy::Conclude)
                })
            });
        if finish_pending {
            self.candidate = Candidate::WrappingUp;
            reason = "MODEL_THRESHOLD_TOPIC_FINISHED";
        } else if !ctx.progress_observed {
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
            || (ctx.was_wrapping && ctx.progress != Progress::NoProgress)
        {
            self.candidate = Candidate::Exploring;
            self.ready_since_turn = None;
            self.confirmation_declined = ctx.was_wrapping;
            reason = "candidate_revoked";
        } else if self.candidate != Candidate::Exploring
            && self.scores.f < exit
            && self.scores.h < self.parameters.stagnation_threshold
        {
            self.candidate = Candidate::Exploring;
            self.ready_since_turn = None;
            reason = "below_threshold";
        } else if self.candidate == Candidate::Exploring && ready {
            if !self.confirmation_declined || ctx.progress != Progress::NoProgress {
                self.candidate = Candidate::ConvergeReady;
                self.ready_since_turn = Some(self.revision);
                self.confirmation_declined = false;
                reason = "threshold_reached";
            }
        } else if self.candidate == Candidate::ConvergeReady {
            let active: Vec<_> = self.events.iter().filter(|e| e.active).collect();
            let has_claim = active.iter().any(|e| e.kind == EventType::CoreClaim);
            let has_reason = active.iter().any(|e| e.kind == EventType::NewReason);
            let tested = ctx.current.is_some_and(|bid| {
                active.iter().any(|e| {
                    e.branch == bid
                        && matches!(
                            e.kind,
                            EventType::CounterexampleAnswered | EventType::BoundaryConfirmed
                        )
                })
            });
            let local_debt = ctx
                .current
                .and_then(|bid| self.branches.iter().find(|x| x.id == bid))
                .map(|b| b.debt)
                .unwrap_or(f64::INFINITY);
            let stalled = self.scores.h >= self.parameters.stagnation_threshold
                && self.local_no_progress > 0
                && self.local_explorations > 0;
            let current_claim_and_reason = ctx.current.is_some_and(|bid| {
                active
                    .iter()
                    .any(|e| e.branch == bid && e.kind == EventType::CoreClaim)
                    && active
                        .iter()
                        .any(|e| e.branch == bid && e.kind == EventType::NewReason)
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
        } else if ctx.was_wrapping {
            reason = "awaiting_explicit_confirmation";
        }
        reason
    }

    pub(super) fn bind_next_question(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        branch_ops: &BranchOpsOutcome,
        previously_ready: bool,
        reason: &mut &'static str,
    ) -> Result<Option<&'static str>, &'static str> {
        let question_binding =
            self.resolve_next_question(b, turn, &branch_ops.refs, previously_ready, reason);
        // 這一題問的是哪條線：綁定失敗（例如問句和記錄的下一題對不上）時仍看模型記錄的分支，不中斷計數。
        // 開新面向的題目（opens_topic）不算在原本那條線上：學生回答後才會成為新線（這回合剛開的新線除外）
        let new_line = |branch: &String| branch_ops.refs.values().any(|new| new == branch);
        let line = match &question_binding {
            Ok(question) => question
                .as_ref()
                .and_then(|q| q.branch.clone().filter(|b| !q.opens_topic || new_line(b))),
            Err(_) => b.next_question.as_ref().and_then(|q| {
                q.branch
                    .as_ref()
                    .and_then(|reference| self.branch(reference, &branch_ops.refs).ok())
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
                    *reason = "MODEL_THRESHOLD_FINISH_CURRENT_TOPIC";
                }
            }
            Err(error) => return Err(error),
        }
        if let Some(limit) = self.parameters.drill_limit {
            // 改寫立場後，那條線重新開始計數：之前問過的題不再算作繞圈（被新立場取代的線也一樣）
            for past in &mut self.recent_lines {
                if past.as_ref().is_some_and(|l| {
                    branch_ops.revised.contains(l) || branch_ops.superseded.contains(l)
                }) {
                    *past = None;
                }
            }
            self.recent_lines.push(line);
            let excess = self.recent_lines.len().saturating_sub(limit as usize + 1);
            self.recent_lines.drain(..excess);
        }
        Ok(question_error)
    }

    fn resolve_next_question(
        &self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        refs: &BTreeMap<String, String>,
        previously_ready: bool,
        reason: &mut &'static str,
    ) -> Result<Option<PendingQuestion>, &'static str> {
        let Some(q) = &b.next_question else {
            if self.strategy.is_some() && turn.reply_text.contains(['?', '？', '¿']) {
                return Err("untracked_visible_question");
            }
            return Ok(None);
        };
        if !bounded(&q.text) || !turn.reply_text.contains(&q.text) {
            return Err("question_reply_mismatch");
        }
        let branch = q
            .branch
            .as_ref()
            .map(|s| self.branch(s, refs))
            .transpose()?;
        let target_debt = q
            .debt
            .as_ref()
            .map(|reference| {
                if let Some(index) = parse_ref_index(reference, "debt:") {
                    let Some(DebtOperation::Open { question, .. }) = b.debt_operations.get(index)
                    else {
                        return Err("unknown_target_debt");
                    };
                    let generated = id(turn.student_id, "debt", index);
                    // Deduplication may have retained an existing debt instead of a generated ID.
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
            *reason = "policy_violation_new_topic";
        }
        Ok(Some(PendingQuestion {
            id: id(turn.student_id, "question", 0),
            text: q.text.clone(),
            branch,
            opens_topic: q.opens_topic,
            debt: target_debt,
            pending_label: q.pending_label.clone(),
        }))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "整合單回合策略狀態的各個驗證結果"
    )]
    pub(super) fn reconcile_strategy(
        &mut self,
        b: &Batch,
        reply_text: &str,
        strategy_analysis: Option<Result<Analysis, &'static str>>,
        repeated_completed_goal: bool,
        previously_ready: bool,
        ready: bool,
        progress_observed: bool,
        question_error: Option<&'static str>,
        reason_codes: &mut Vec<String>,
    ) {
        let Some(state) = &mut self.strategy else {
            return;
        };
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
        state.last_reply = reply_text.chars().take(1500).collect();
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
}

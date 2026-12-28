//! 綁定下一題後，比對策略分析與實際送達的問題，記錄衝突與正規化結果。
use super::{Candidate, Registry, TurnEvidence, key};
use crate::{
    dialogue_scoring::Progress,
    exploration_events::{Batch, BranchOperation},
    exploration_strategy::{Analysis, ContradictionKind, InputClass, Strategy},
};
use std::collections::BTreeMap;

pub(super) struct Diagnostics {
    pub strategy_analysis: Option<Result<Analysis, &'static str>>,
    pub progress: Progress,
    pub ready: bool,
    pub previously_ready: bool,
    pub progress_observed: bool,
    pub question_error: Option<&'static str>,
}

impl Registry {
    /// 在論點寫入前檢查策略，避免以尚未證實的矛盾改寫原主張。
    pub(super) fn check_strategy_operations(&self, b: &Batch) -> Result<(), &'static str> {
        let (Some(_), Some(analysis)) = (&self.strategy, &b.strategy) else {
            return Ok(());
        };
        if analysis.input_class == InputClass::AiRepetition
            && (!b.events.is_empty()
                || !b.branch_operations.is_empty()
                || !b.debt_operations.is_empty())
        {
            return Err("strategy_repetition_with_new_operations");
        }
        for contradiction in &analysis.contradictions {
            if !matches!(
                contradiction.kind,
                ContradictionKind::PossibleConflict | ContradictionKind::AiMisinterpretation
            ) {
                continue;
            }
            let Some(prior) = self
                .events
                .iter()
                .find(|e| e.id == contradiction.prior_event)
            else {
                continue;
            };
            for op in &b.branch_operations {
                if let BranchOperation::Update {
                    branch,
                    proposition,
                    ..
                } = op
                    && *branch == prior.branch
                    && self.branches.iter().any(|line| {
                        line.id == *branch && key(&line.proposition) != key(proposition)
                    })
                {
                    return Err("strategy_unconfirmed_claim_overwrite");
                }
            }
        }
        Ok(())
    }

    pub(super) fn analyze_strategy(
        &self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        refs: &BTreeMap<String, String>,
    ) -> Option<Result<Analysis, &'static str>> {
        self.strategy.as_ref()?;
        let missing = if b.strategy_error.is_some() {
            "invalid_strategy_schema"
        } else {
            "missing_strategy_analysis"
        };
        Some(
            b.strategy
                .as_ref()
                .ok_or(missing)
                .and_then(|a| a.validate_turn(self, turn, refs)),
        )
    }

    pub(super) fn record_strategy_diagnostics(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        reason_codes: &mut Vec<String>,
        diagnostics: Diagnostics,
    ) {
        let Diagnostics {
            strategy_analysis,
            progress,
            ready,
            previously_ready,
            progress_observed,
            question_error,
        } = diagnostics;
        let Some(state) = &mut self.strategy else {
            return;
        };
        state.conflicts.clear();
        state.normalizations.clear();
        match strategy_analysis {
            Some(Ok(analysis)) => {
                if progress == Progress::NoProgress
                    && analysis.repeats_completed_goal(state.analysis.as_ref())
                {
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
}

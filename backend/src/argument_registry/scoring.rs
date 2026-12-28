//! 從本回合受影響的分支更新 P、D 和停滯程度，完整重算共用相同的計分規則。
use super::{
    Branch, Candidate, LedgerEvent, Registry, SUPERSEDED, TurnEvidence, branches::BranchChanges,
    debts::DebtChanges, events::EvidenceProgress, key, proof,
};
use crate::{
    dialogue_scoring::{Parameters, Progress, Scores, saturation_factor},
    exploration_events::{Batch, BranchOperation, DebtOperation},
};
use std::collections::{BTreeMap, BTreeSet};

/// 這回合在這條線上的新內容還算多少進展。這回合改寫了立場的線重新起算，不打折。
pub(super) fn line_saturation(
    branches: &[Branch],
    revised: &BTreeSet<String>,
    branch: &str,
) -> f64 {
    if revised.contains(branch) {
        return 1.;
    }
    branches
        .iter()
        .find(|b| b.id == branch)
        .map_or(1., |b| saturation_factor(b.score, b.revised_at))
}

fn axis_points(events: &[LedgerEvent], parameters: &Parameters, branch: &str) -> f64 {
    let mut seen = BTreeSet::new();
    events
        .iter()
        .filter(|e| e.active && e.branch == branch)
        .filter(|e| seen.insert(key(&e.proposition)))
        .map(|e| parameters.event_weights[e.kind.index()])
        .sum()
}

impl Registry {
    /// 回傳這回合是否有足夠的證據更新停滯程度。
    pub(super) fn update_scores(
        &mut self,
        b: &Batch,
        turn: &TurnEvidence<'_>,
        changes: &BranchChanges,
        debts: &DebtChanges,
        evidence: &EvidenceProgress,
        progress_mismatch: bool,
    ) -> Result<bool, &'static str> {
        let progress = evidence.progress;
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
        let forced_stagnation = !evidence.breakthrough
            && (self.drilling_past_limit()
                || self
                    .parameters
                    .ambiguous_limit
                    .is_some_and(|limit| ambiguous_streak >= limit));
        let progress_observed = forced_stagnation
            || ((!progress_mismatch || progress != Progress::NoProgress)
                && (self.strategy.is_none()
                    || progress != Progress::NoProgress
                    || b.strategy.as_ref().is_some_and(|a| {
                        a.input_class
                            == crate::exploration_strategy::InputClass::StableAfterExploration
                            && proof(turn.student_text, &a.evidence).is_ok()
                    })));
        let affected = self.affected_branches(b, &changes.refs, debts.settled_branch.as_deref());
        self.recompute_affected(&affected)?;
        for branch in self
            .branches
            .iter_mut()
            .filter(|b| changes.revised.contains(&b.id))
        {
            branch.revised_at = branch.score;
        }
        let was_wrapping = self.candidate == Candidate::WrappingUp;
        if progress_observed
            && (self.local_autonomy || !was_wrapping || progress != Progress::NoProgress)
        {
            let gain = if forced_stagnation { 0. } else { evidence.gain };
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
        self.ambiguous_streak = ambiguous_streak;
        Ok(progress_observed)
    }

    fn affected_branches(
        &self,
        b: &Batch,
        refs: &BTreeMap<String, String>,
        settled_branch: Option<&str>,
    ) -> BTreeSet<String> {
        let mut affected = BTreeSet::new();
        let mut include = |reference: &str| {
            affected.insert(reference.to_owned());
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
        affected
    }

    /// Observation only: active unique event weights before per-axis decision caps.
    /// Retractions and merged duplicate facts never become new earned evidence.
    pub fn raw_axis_scores(&self) -> BTreeMap<String, f64> {
        self.branches
            .iter()
            .filter(|b| b.status == "active" || b.status == SUPERSEDED)
            .map(|branch| {
                let raw = axis_points(&self.events, &self.parameters, &branch.id);
                (branch.id.clone(), raw)
            })
            .collect()
    }

    /// 合併或撤回後從有效帳本重算，避免直接從已封頂的 P 扣除分數。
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
            let p = axis_points(&self.events, &self.parameters, &branch.id);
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

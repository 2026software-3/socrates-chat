//! 套用論點操作，保留本回合的別名與異動，供後續證據、計分和問句使用。
use super::{Branch, Registry, SUPERSEDED, TurnEvidence, bounded, id, key, proof};
use crate::exploration_events::BranchOperation;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct BranchChanges {
    pub refs: BTreeMap<String, String>,
    pub revised: BTreeSet<String>,
    pub superseded: BTreeSet<String>,
    pub changed_direction: bool,
}

impl Registry {
    pub(super) fn branch(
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

    pub(super) fn apply_branches(
        &mut self,
        operations: &[BranchOperation],
        turn: &TurnEvidence<'_>,
    ) -> Result<BranchChanges, &'static str> {
        let mut refs = BTreeMap::new();
        let mut touched = BTreeSet::new();
        let mut revised = BTreeSet::new();
        let mut superseded = BTreeSet::new();
        let mut changed_direction = false;
        for (index, operation) in operations.iter().enumerate() {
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
                        self.withdraw_branch_debts(&old, evidence);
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
                        self.invalidate_branch_events(&bid, invalidate_events)?;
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
                    self.merge_branches(&source, &target, &mut refs)?;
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
                    self.withdraw_branch_debts(&bid, evidence);
                    changed_direction = true;
                }
            }
        }
        Ok(BranchChanges {
            refs,
            revised,
            superseded,
            changed_direction,
        })
    }

    fn merge_branches(
        &mut self,
        source: &str,
        target: &str,
        refs: &mut BTreeMap<String, String>,
    ) -> Result<(), &'static str> {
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
        Ok(())
    }

    fn invalidate_branch_events(
        &mut self,
        bid: &str,
        invalidate_events: &[String],
    ) -> Result<(), &'static str> {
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
        Ok(())
    }

    fn withdraw_branch_debts(&mut self, branch: &str, evidence: &str) {
        for debt in &mut self.debts {
            if debt.branch == branch && debt.status == "open" {
                debt.status = "withdrawn".into();
                debt.evidence = evidence.to_owned();
            }
        }
    }
}

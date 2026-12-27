//! 依本回合更新後的分數與追問紀錄判斷是否收斂，再綁定下一題。
use super::{Candidate, Registry};
use crate::{
    dialogue_scoring::Progress,
    exploration_events::{Batch, Engagement, EventType, TopicStatus},
    exploration_strategy::Analysis,
};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(super) struct TurnProgress {
    pub progress: Progress,
    pub progress_observed: bool,
    pub progress_mismatch: bool,
    pub changed_direction: bool,
    pub new_critical: bool,
}

impl Registry {
    pub(super) fn update_topic(
        &mut self,
        student_id: Uuid,
        refs: &BTreeMap<String, String>,
        progress: Progress,
        progress_observed: bool,
    ) {
        let previous = &self.pending_question;
        let new_cores: Vec<_> = self
            .events
            .iter()
            .filter(|e| {
                e.active && e.student_message_id == student_id && e.kind == EventType::CoreClaim
            })
            .map(|e| e.branch.clone())
            .collect();
        let current = previous
            .as_ref()
            .and_then(|q| q.branch.as_ref())
            .and_then(|bid| self.branch(bid, refs).ok())
            .or_else(|| {
                if new_cores.len() == 1 {
                    Some(new_cores[0].clone())
                } else if previous.as_ref().is_some_and(|q| q.opens_topic) {
                    None
                } else {
                    self.active_topic_id
                        .as_ref()
                        .and_then(|bid| self.branch(bid, refs).ok())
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
    }

    /// 回傳狀態轉移的原因與全域門檻是否達標。達標後仍可能需要追問當前主題。
    pub(super) fn update_convergence(
        &mut self,
        b: &Batch,
        strategy_analysis: Option<&Result<Analysis, &'static str>>,
        turn: TurnProgress,
    ) -> (&'static str, bool) {
        let TurnProgress {
            progress,
            progress_observed,
            progress_mismatch,
            changed_direction,
            new_critical,
        } = turn;
        let previously_ready = self.candidate != Candidate::Exploring;
        let was_wrapping = self.candidate == Candidate::WrappingUp;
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
            && strategy_analysis.is_some_and(|a| {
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
            if let Some(closing_reason) = self.shadow_closing_reason(b) {
                self.candidate = Candidate::WrappingUp;
                reason = closing_reason;
            } else {
                reason = "finish_current_topic";
            }
        } else if was_wrapping {
            reason = "awaiting_explicit_confirmation";
        }
        (reason, ready)
    }

    fn shadow_closing_reason(&self, b: &Batch) -> Option<&'static str> {
        let current = &self.active_topic_id;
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
        // 送達的新問題必須先讓學生回答。
        if b.next_question.is_some() || !(natural || stalled) {
            return None;
        }
        Some(if natural {
            "NATURAL_CONVERGENCE"
        } else if self.scores.d > 0. {
            "STALLED_INCOMPLETE"
        } else {
            "STALLED"
        })
    }
}

//! 解析已送出的下一題、追蹤同一條線的追問，並保留實際送達的問句。
use super::{DeliveredReply, PendingQuestion, Registry, TurnEvidence, bounded, id, key};
use crate::{
    dialogue_scoring::Progress,
    exploration_events::{Batch, DebtOperation, Engagement, NextQuestion, Relation},
};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

impl Registry {
    pub(super) fn resolve_next_question(
        &self,
        batch: &Batch,
        turn: &TurnEvidence<'_>,
        refs: &BTreeMap<String, String>,
    ) -> Result<Option<PendingQuestion>, &'static str> {
        let Some(q) = &batch.next_question else {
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
        let debt = q
            .debt
            .as_deref()
            .map(|reference| {
                self.resolve_question_debt(
                    reference,
                    branch.as_deref(),
                    &batch.debt_operations,
                    turn.student_id,
                )
            })
            .transpose()?;
        if q.opens_topic && !q.pending_label.as_ref().is_some_and(|s| bounded(s)) {
            return Err("missing_pending_label");
        }
        Ok(Some(PendingQuestion {
            id: id(turn.student_id, "question", 0),
            text: q.text.clone(),
            branch,
            opens_topic: q.opens_topic,
            debt,
            pending_label: q.pending_label.clone(),
        }))
    }

    /// `debt:N` 指向本回合索引 N 的操作（從 0 起算）。重複的 OPEN 會保留舊 ID，需在同一條線上按問題比對。
    fn resolve_question_debt(
        &self,
        reference: &str,
        branch: Option<&str>,
        operations: &[DebtOperation],
        student: Uuid,
    ) -> Result<String, &'static str> {
        let index = reference
            .strip_prefix("debt:")
            .and_then(|s| s.parse::<usize>().ok());
        let (target, question) = if let Some(index) = index {
            let Some(DebtOperation::Open { question, .. }) = operations.get(index) else {
                return Err("unknown_target_debt");
            };
            (id(student, "debt", index), Some(key(question)))
        } else {
            (reference.to_owned(), None)
        };
        self.debts
            .iter()
            .find(|d| {
                d.status == "open"
                    && Some(d.branch.as_str()) == branch
                    && (d.id == target || question.as_ref().is_some_and(|q| key(&d.question) == *q))
            })
            .map(|d| d.id.clone())
            .ok_or("unknown_target_debt")
    }

    /// 即使問句綁定失敗，防繞圈仍看模型提議的分支。開新面向時只計入本回合剛開的線。
    pub(super) fn record_question_line(
        &mut self,
        proposed: Option<&NextQuestion>,
        refs: &BTreeMap<String, String>,
        revised: &BTreeSet<String>,
        superseded: &BTreeSet<String>,
    ) {
        let Some(limit) = self.parameters.drill_limit else {
            return;
        };
        let line = proposed.and_then(|q| {
            let branch = self.branch(q.branch.as_deref()?, refs).ok()?;
            (!q.opens_topic || refs.values().any(|new| *new == branch)).then_some(branch)
        });
        // 立場改寫或被取代之後，舊問題不再算作繞圈，仍保留它在最近幾題中的位置。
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

    /// An ambiguous, operation-free clarification can preserve the exact existing target.
    /// It remains unscored: this only binds the verified visible question, never evidence.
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
}

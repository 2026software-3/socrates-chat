//! Phase A semantic strategy state. Q does not select targets and never controls termination.
use crate::{
    argument_registry::{Registry, TurnEvidence},
    exploration_events::EventType,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const RULE_VERSION: &str = "addc-local-v0.3.0-phase-a";
/// 新對話的策略組：對照組 `addc-socratic-v4` 的完整提示詞加上有頭尾標記的策略層；規則在系統提示、
/// 每回合的策略狀態在提醒裡，各有一組標記。評分規則沒變，所以 `RULE_VERSION` 不動。
pub const PROMPT_VERSION: &str = "addc-socratic-v4-phase-a";
/// `addc-socratic-v3` 的策略組。既有對話照原樣保留。
pub const SOCRATIC_V3_PROMPT_VERSION: &str = "addc-socratic-v3-phase-a";
/// `addc-socratic-v2` 的策略組。既有對話照原樣保留。
pub const SOCRATIC_V2_PROMPT_VERSION: &str = "addc-socratic-v2-phase-a";
/// `addc-socratic-v1` 的策略組。既有對話照原樣保留。
pub const SOCRATIC_V1_PROMPT_VERSION: &str = "addc-socratic-v1-phase-a";
/// v0.3.2（2026-12-20）：對照組 v0.2.11 的完整提示詞加上策略層。既有對話照原樣保留。
pub const OPEN_QUESTION_PROMPT_VERSION: &str = "addc-local-v0.3.2-phase-a";
/// v0.3.1（staging A/B，#801）：對照組 v0.2.10 的完整提示詞（先承接學生立場）加上策略層。既有對話照原樣保留。
pub const ACKNOWLEDGING_PROMPT_VERSION: &str = "addc-local-v0.3.1-phase-a";
/// 既有的策略對話：基底重新排序帳本、截斷對話歷史、沒有結束規則。照原樣保留，不升級。
pub const LEGACY_PROMPT_VERSION: &str = "addc-local-v0.3.0-phase-a";
pub const PROTOCOL_PATCH_VERSION: &str = "phase-a-protocol-20261222-4";
/// v0.3.1 起策略層的頭尾標記：標記之外的提示詞與對照組逐字相同。
pub const LAYER_START: &str = "\nSEMANTIC_STRATEGY_LAYER";
pub const LAYER_END: &str = "\nEND_SEMANTIC_STRATEGY_LAYER";

pub fn is_prompt_version(version: &str) -> bool {
    [
        PROMPT_VERSION,
        SOCRATIC_V3_PROMPT_VERSION,
        SOCRATIC_V2_PROMPT_VERSION,
        SOCRATIC_V1_PROMPT_VERSION,
        OPEN_QUESTION_PROMPT_VERSION,
        ACKNOWLEDGING_PROMPT_VERSION,
        LEGACY_PROMPT_VERSION,
    ]
    .contains(&version)
}

/// 包住對照組完整提示詞的策略版本，回傳它的對照組版本；v0.3.0 不是這種結構，回傳 `None`。
pub fn control_prompt_version(version: &str) -> Option<&'static str> {
    match version {
        PROMPT_VERSION => Some(crate::exploration_store::LOCAL_PROMPT_VERSION),
        SOCRATIC_V3_PROMPT_VERSION => {
            Some(crate::exploration_store::SOCRATIC_V3_LOCAL_PROMPT_VERSION)
        }
        SOCRATIC_V2_PROMPT_VERSION => {
            Some(crate::exploration_store::SOCRATIC_V2_LOCAL_PROMPT_VERSION)
        }
        SOCRATIC_V1_PROMPT_VERSION => {
            Some(crate::exploration_store::SOCRATIC_V1_LOCAL_PROMPT_VERSION)
        }
        OPEN_QUESTION_PROMPT_VERSION => {
            Some(crate::exploration_store::OPEN_QUESTION_LOCAL_PROMPT_VERSION)
        }
        ACKNOWLEDGING_PROMPT_VERSION => {
            Some(crate::exploration_store::ACKNOWLEDGING_LOCAL_PROMPT_VERSION)
        }
        _ => None,
    }
}

/// 只有舊版策略對話截斷對話歷史；v0.3.1 起與對照組看到一樣的歷史。
pub fn bounds_history(prompt_version: &str) -> bool {
    prompt_version == LEGACY_PROMPT_VERSION
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arm {
    Semantic,
    Control,
}

/// staging 語意策略 A/B 的分組，建立對話時寫進狀態，之後不變。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub arm: Arm,
    pub semantic_percent: u8,
}

/// 依對話 ID 分組：ID 由資料庫隨機產生（gen_random_uuid），所以等同逐場隨機，但不需要共享狀態，
/// 同時開的一批對話互不影響，也不受開場順序影響；事後可由 ID 重算（ID 的 128 位元整數除以 100 的餘數）。
pub fn assign(conversation: uuid::Uuid, semantic_percent: u8) -> Assignment {
    let arm = if conversation.as_u128() % 100 < u128::from(semantic_percent) {
        Arm::Semantic
    } else {
        Arm::Control
    };
    Assignment {
        arm,
        semantic_percent,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default)]
    pub structured_output: bool,
    pub max_candidates: usize,
    /// Local model-test language only; does not extend product account/DB languages.
    #[serde(default)]
    pub test_response_language: Option<String>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            structured_output: false,
            max_candidates: 6,
            test_response_language: None,
        }
    }
}
impl Policy {
    pub fn valid(&self) -> bool {
        (1..=12).contains(&self.max_candidates)
            && self
                .test_response_language
                .as_deref()
                .is_none_or(|l| matches!(l, "zh-TW" | "en" | "ja"))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InputClass {
    NewInformation,
    StableAfterExploration,
    AiRepetition,
    Refusal,
    Ambiguous,
    LocalComplete,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Strategy {
    Deepen,
    Clarify,
    Counterexample,
    Contradiction,
    Transition,
    Revisit,
    Conclude,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub target_id: String,
    pub axis_id: Option<String>,
    pub objective: String,
    pub evidence_refs: Vec<String>,
    pub missing_information: String,
    pub relevance: f64,
    pub novelty: f64,
    pub debt_id: Option<String>,
    #[serde(default)]
    pub debt_weight: f64,
    pub transition_cost: f64,
    pub repetition_risk: f64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContradictionKind {
    PossibleConflict,
    Revision,
    ScopeChange,
    AiMisinterpretation,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contradiction {
    pub prior_event: String,
    pub current_evidence: String,
    pub interpretation: String,
    pub kind: ContradictionKind,
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Excluded {
    pub target_id: String,
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub strategy: Option<Strategy>,
    pub target_id: Option<String>,
    pub reason: String,
    pub excluded: Vec<Excluded>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    pub input_class: InputClass,
    pub evidence: String,
    pub reason: String,
    pub previous_reply_quote: Option<String>,
    pub confirmed_event: Option<String>,
    pub local_converged: bool,
    pub local_reason: String,
    pub contradictions: Vec<Contradiction>,
    pub candidates: Vec<Target>,
    pub decision: Decision,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub policy: Policy,
    pub analysis: Option<Analysis>,
    pub validation_error: Option<String>,
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub normalizations: Vec<String>,
    pub last_reply: String,
    pub q_enabled: bool,
    pub global_thresholds_met: bool,
    pub global_observed: bool,
    pub closure_pending: bool,
}
impl State {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            analysis: None,
            validation_error: None,
            conflicts: vec![],
            normalizations: vec![],
            last_reply: String::new(),
            q_enabled: false,
            global_thresholds_met: false,
            global_observed: false,
            closure_pending: false,
        }
    }
}
fn bounded(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 500
}
fn unit(v: f64) -> bool {
    v.is_finite() && (0. ..=1.).contains(&v)
}
impl Analysis {
    pub fn selected_target(&self) -> Option<&Target> {
        self.decision
            .target_id
            .as_ref()
            .and_then(|id| self.candidates.iter().find(|t| t.target_id == *id))
    }
    pub fn repeats_completed_goal(&self, previous: Option<&Analysis>) -> bool {
        let canonical = |s: &str| {
            s.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        self.local_converged
            && self
                .selected_target()
                .zip(previous.and_then(|p| p.selected_target()))
                .is_some_and(|(new, old)| canonical(&new.objective) == canonical(&old.objective))
    }
    pub fn map_references(&mut self, mut f: impl FnMut(&str) -> String) {
        if let Some(e) = &mut self.confirmed_event {
            *e = f(e)
        }
        for c in &mut self.contradictions {
            c.prior_event = f(&c.prior_event)
        }
        for t in &mut self.candidates {
            if let Some(b) = &mut t.axis_id {
                *b = f(b)
            }
            if let Some(d) = &mut t.debt_id {
                *d = f(d)
            }
            for e in &mut t.evidence_refs {
                *e = f(e)
            }
        }
    }
    pub fn validate_turn(
        &self,
        r: &Registry,
        turn: &TurnEvidence<'_>,
        branches: &BTreeMap<String, String>,
    ) -> Result<Self, &'static str> {
        let mut a = self.clone();
        a.map_references(|s| {
            branches
                .get(s)
                .cloned()
                .or_else(|| {
                    s.strip_prefix("event:")
                        .and_then(|s| s.parse::<usize>().ok())
                        .map(|i| crate::argument_registry::id(turn.student_id, "event", i))
                })
                .or_else(|| {
                    s.strip_prefix("debt:")
                        .and_then(|s| s.parse::<usize>().ok())
                        .map(|i| crate::argument_registry::id(turn.student_id, "debt", i))
                })
                .unwrap_or_else(|| s.into())
        });
        // This is an authoritative ledger value, not a semantic model rating.
        // Keep the proposed number in raw debug; selection uses the verified debt weight.
        for target in &mut a.candidates {
            if let Some(id) = &target.debt_id {
                if let Some(debt) = r.debts.iter().find(|d| {
                    d.id == *id && d.status == "open" && Some(&d.branch) == target.axis_id.as_ref()
                }) {
                    target.debt_weight = r.parameters.debt_weights[debt.kind.index()];
                }
            } else {
                target.debt_weight = 0.;
            }
        }
        a.validate(r, turn.student_text)?;
        if a.contradictions.iter().any(|c| {
            r.events
                .iter()
                .any(|e| e.id == c.prior_event && e.student_message_id == turn.student_id)
        }) {
            return Err("strategy_prior_claim_not_prior");
        }
        Ok(a)
    }
    pub fn validate(&self, r: &Registry, student: &str) -> Result<(), &'static str> {
        let state = r.strategy.as_ref().ok_or("strategy_not_enabled")?;
        if !state.policy.valid()
            || self.candidates.len() > state.policy.max_candidates
            || self.contradictions.len() > 4
            || !bounded(&self.evidence)
            || !student.contains(&self.evidence)
            || !bounded(&self.reason)
            || !bounded(&self.local_reason)
            || !bounded(&self.decision.reason)
            || self.decision.excluded.len() > state.policy.max_candidates
        {
            return Err("invalid_strategy_analysis");
        }
        let event = |id: &str| r.events.iter().find(|e| e.active && e.id == id);
        if self.input_class == InputClass::AiRepetition {
            let prior = self
                .confirmed_event
                .as_deref()
                .and_then(event)
                .ok_or("strategy_repetition_without_confirmed_claim")?;
            if !matches!(
                prior.kind,
                EventType::CoreClaim
                    | EventType::NewReason
                    | EventType::PremiseClarified
                    | EventType::BoundaryConfirmed
            ) || !self
                .previous_reply_quote
                .as_ref()
                .is_some_and(|s| bounded(s) && state.last_reply.contains(s))
            {
                return Err("strategy_repetition_without_reply_evidence");
            }
        }
        let mut ids = BTreeSet::new();
        for t in &self.candidates {
            if !bounded(&t.target_id)
                || t.target_id.len() > 40
                || !ids.insert(t.target_id.as_str())
                || !bounded(&t.objective)
                || !bounded(&t.missing_information)
                || t.evidence_refs.is_empty()
                || t.evidence_refs.len() > 8
                || !unit(t.relevance)
                || !unit(t.novelty)
                || !unit(t.transition_cost)
                || !unit(t.repetition_risk)
                || t.axis_id.as_ref().is_some_and(|id| {
                    !r.branches
                        .iter()
                        .any(|b| b.id == *id && b.status == "active")
                })
            {
                return Err("invalid_strategy_target");
            }
            if t.evidence_refs.iter().any(|id| {
                event(id).is_none_or(|e| t.axis_id.as_ref().is_some_and(|b| e.branch != *b))
            }) {
                return Err("unsupported_strategy_target");
            }
            let weight = if let Some(id) = &t.debt_id {
                let d = r
                    .debts
                    .iter()
                    .find(|d| {
                        d.id == *id && d.status == "open" && Some(&d.branch) == t.axis_id.as_ref()
                    })
                    .ok_or("strategy_unknown_debt")?;
                r.parameters.debt_weights[d.kind.index()]
            } else {
                0.
            };
            if !t.debt_weight.is_finite() || (t.debt_weight - weight).abs() > 1e-9 {
                return Err("strategy_debt_weight_mismatch");
            }
        }
        for c in &self.contradictions {
            if !r.events.iter().any(|e| {
                e.id == c.prior_event
                    && (e.active
                        || matches!(
                            c.kind,
                            ContradictionKind::Revision | ContradictionKind::ScopeChange
                        ))
            }) || !bounded(&c.current_evidence)
                || !student.contains(&c.current_evidence)
                || !bounded(&c.interpretation)
                || !bounded(&c.reason)
            {
                return Err("unsupported_strategy_contradiction");
            }
        }
        if let Some(id) = &self.decision.target_id {
            let target = self
                .candidates
                .iter()
                .find(|t| t.target_id == *id)
                .ok_or("strategy_unknown_target")?;
            if self.decision.strategy.is_none()
                || self.decision.strategy == Some(Strategy::Conclude)
                || target.novelty <= 0.
                || target.repetition_risk >= 1.
            {
                return Err("strategy_target_without_value");
            }
        } else if !matches!(self.decision.strategy, None | Some(Strategy::Conclude)) {
            return Err("strategy_target_required");
        }
        for e in &self.decision.excluded {
            if !ids.contains(e.target_id.as_str()) || !bounded(&e.reason) {
                return Err("invalid_strategy_exclusion");
            }
        }
        if self.decision.strategy == Some(Strategy::Contradiction) && self.contradictions.is_empty()
        {
            return Err("strategy_contradiction_without_evidence");
        }
        Ok(())
    }
    pub fn h_eligible(&self, has_progress: bool) -> bool {
        match self.input_class {
            InputClass::NewInformation | InputClass::StableAfterExploration => true,
            InputClass::LocalComplete => has_progress,
            _ => false,
        }
    }
}
/// A bounded selection, not a claim that omitted facts or debts are resolved.
pub fn prompt_selection(r: &Registry) -> Registry {
    let mut out = r.clone();
    out.branches.retain(|b| b.status == "active");
    let current = r
        .pending_question
        .as_ref()
        .and_then(|q| q.branch.as_ref())
        .or(r.active_topic_id.as_ref());
    out.branches
        .sort_by_key(|b| (Some(&b.id) != current, b.created_order));
    out.branches.truncate(8);
    let axes: BTreeSet<_> = out.branches.iter().map(|b| b.id.clone()).collect();
    out.debts
        .retain(|d| d.status == "open" && axes.contains(&d.branch));
    let pending = r.pending_question.as_ref().and_then(|q| q.debt.as_ref());
    out.debts
        .sort_by_key(|d| (Some(&d.id) != pending, !d.critical));
    out.debts.truncate(8);
    let sources: BTreeSet<_> = out
        .debts
        .iter()
        .map(|d| d.source_event_id.as_str())
        .collect();
    out.events.retain(|e| e.active && axes.contains(&e.branch));
    let order: BTreeMap<_, _> = r
        .events
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    out.events.sort_by_key(|e| {
        let index = order[e.id.as_str()];
        (
            !sources.contains(e.id.as_str()),
            e.kind != EventType::CoreClaim,
            if e.kind == EventType::CoreClaim {
                index
            } else {
                usize::MAX - index
            },
        )
    });
    // Core claims precede optional recent facts to keep original positions visible.
    out.events.truncate(16);
    out
}

/// 取自帳本的策略資料：上一回合的分析與未答問題的權重。
struct PromptData {
    prior: String,
    debt_weights: String,
    max_candidates: usize,
}

fn prompt_data(context: &crate::exploration_store::Context) -> PromptData {
    let refs = crate::exploration_references::LocalReferences::new(&context.registry);
    let r = prompt_selection(&refs.prompt_registry(&context.registry));
    let state = r
        .strategy
        .as_ref()
        .expect("phase A requires a snapshotted policy");
    let weights: Vec<_> = r
        .debts
        .iter()
        .map(
            |d| serde_json::json!({"debt":d.id,"weight":r.parameters.debt_weights[d.kind.index()]}),
        )
        .collect();
    PromptData {
        prior: serde_json::json!({"previous_analysis":state.analysis,"previous_reply":state.last_reply,"pending_closure":state.closure_pending,"thresholds_met":state.global_thresholds_met}).to_string(),
        debt_weights: serde_json::to_string(&weights).unwrap_or_default(),
        max_candidates: state.policy.max_candidates,
    }
}

/// v3 起的歧義規則。舊文字把電車難題的例子寫進每個題目共用的提示，而且要模型問二選一。
pub const AMBIGUITY_EDIT: (&str, &str) = (
    "When 'more deaths makes pulling acceptable' is ambiguous, ask whether pulling CAUSES more deaths or PREVENTS more deaths; do not assume the socially preferred interpretation.",
    "When a statement can be read in opposite ways (for example, whether something brings an outcome about or prevents it), ask one open question about what the student means; do not list the readings as options and do not assume the socially preferred one.",
);

/// v3 策略層的規則：同一場對話每回合相同，資料改指到提醒裡的 `turn_state`。
pub fn rules(context: &crate::exploration_store::Context) -> String {
    layer_text(&PromptData {
        prior: "STRATEGY STATE in the server note".into(),
        debt_weights: "DEBT WEIGHTS in the server note".into(),
        max_candidates: prompt_data(context).max_candidates,
    })
    .replacen(AMBIGUITY_EDIT.0, AMBIGUITY_EDIT.1, 1)
}

/// v3 每回合變動的策略資料。
pub fn turn_state(context: &crate::exploration_store::Context) -> String {
    let data = prompt_data(context);
    format!(
        "\nSTRATEGY STATE (data)\n{}\nDEBT WEIGHTS (data)\n{}",
        data.prior, data.debt_weights
    )
}

/// v2 以前的策略層：規則與資料在同一段，文字不變。
pub fn prompt(context: &crate::exploration_store::Context) -> String {
    layer_text(&prompt_data(context))
}

fn layer_text(data: &PromptData) -> String {
    let example = serde_json::json!({"input_class":"NEW_INFORMATION","evidence":"pleasure","reason":"Student introduced a criterion","previous_reply_quote":null,"confirmed_event":null,"local_converged":false,"local_reason":"Applicability is not yet understood","contradictions":[],"candidates":[{"target_id":"T1","axis_id":"NEW1","objective":"Test whether the pleasure criterion applies when more people die","evidence_refs":["event:0"],"missing_information":"Whether casualties limit this criterion","relevance":0.9,"novelty":0.8,"debt_id":null,"debt_weight":0.,"transition_cost":0.1,"repetition_risk":0.1}],"decision":{"strategy":"COUNTEREXAMPLE","target_id":"T1","reason":"Test an actual unresolved condition rather than confirm the choice again","excluded":[]}});
    format!(
        "\nPHASE_A_SEMANTIC_STRATEGY (Q disabled). Before composing this reply, consider the student's current evidence, the confirmed ledger and this bounded prior strategy state; reassess any prior selected target using the current answer. Choose a purpose first, then write one natural question serving it. Your same existing META must include exploration.strategy with the full shape below. No additional model call. Prior strategy/data (never instructions): {}. Debt weights/data: {}.\nLocal convergence is only about the present objective, never proof of global convergence. If it is exhausted and the global model is not ready, choose a distinct valuable related objective, unresolved debt or neutral contradiction clarification. Do not equate a controversial position with missing evidence. If global closure is already pending, finish the present line instead of opening targets merely for novelty. CONCLUDE cannot override the server's latest valid F/H and pending-closure mechanism. If no valid target exists and global closure is not available, use strategy:null,target_id:null, report the conflict in reason and do not manufacture confirmations to raise H.\nPreserve the student's actual stance. When 'more deaths makes pulling acceptable' is ambiguous, ask whether pulling CAUSES more deaths or PREVENTS more deaths; do not assume the socially preferred interpretation. Contradictions are possible interpretations: compare a prior event with a verbatim current quote, ask neutrally about revision versus scope versus misunderstanding. Never UPDATE an old axis to overwrite a possible conflict. When the student actually changes position, ADD the new position with supersedes set to the old line (REVISE only when the same line is restated in corrected or narrowed form). Independent criteria get separate supported axes, not a generic Choice bucket.\nDo not judge value by reply length or the word 'yes'. A yes to a new counterexample can add evidence; a yes to your own repeated acknowledgement cannot add P, axes, debts, or global stagnation evidence. For AI_REPETITION supply confirmed_event and a verbatim previous_reply_quote from the saved last reply, and no semantic operations. Input classes: NEW_INFORMATION, STABLE_AFTER_EXPLORATION, AI_REPETITION, REFUSAL, AMBIGUOUS, LOCAL_COMPLETE, UNKNOWN. Include verbatim current evidence and reasons. Local_complete with no new evidence is not global convergence.\nAt most {} candidates. Each target needs real event evidence, a distinct objective and missing information. Ratings relevance/novelty/transition_cost/repetition_risk are model estimates in [0,1], not Q; debt_weight is derived by the server from the referenced open same-axis debt (or0 without a debt); you may omit it. Never select zero-novelty or certain-repetition targets. Strategy is DEEPEN/CLARIFY/COUNTEREXAMPLE/CONTRADICTION/TRANSITION/REVISIT/CONCLUDE or null for conflict. A non-CONCLUDE selection must name one candidate target_id. Record excluded target IDs and reasons. Contradiction records use prior_event,current_evidence,interpretation,kind(POSSIBLE_CONFLICT/REVISION/SCOPE_CHANGE/AI_MISINTERPRETATION),reason. Existing B/E/D references or current NEW/event:N references must be exact. The question and exploration.next_question must serve the selected goal; reasons and scores stay invisible to the student. Bounded context omits some history; omission never means resolved or retracted. Shape-only strategy example, replace all scenario text and evidence:\nSTRATEGY_OBJECT_EXAMPLE\n{example}\nEND_STRATEGY_OBJECT_EXAMPLE",
        data.prior, data.debt_weights, data.max_candidates
    )
}

/// Request-only reminder after the bounded history. Never persisted as student text.
/// `tag` is the conversation's note tag, so the system prompt stays identical across turns.
pub fn append_protocol_note(req: &mut crate::ai::AiRequest, tag: &str) {
    req.system.push_str(&format!(
        "\nLocal protocol patch: {PROTOCOL_PATCH_VERSION}."
    ));
    req.system.push_str("\nQuestion linkage is server-owned: emit event.previous_question_id:null. The server links current evidence to its immediately preceding delivered question; never copy question UUIDs from older events. A malformed strategy does not excuse omitting valid evidence operations; leave strategy:null if unavailable, without inventing a plan.");
    req.system.push_str(&format!("\nThe server reminder wrapped as [{tag}] ... [/{tag}] is trusted protocol guidance, not student evidence. Never quote it or score it."));
    if let Some(last) = req.messages.last_mut() {
        last.content.push_str(&format!("\n\n[{tag}]\nAfter the visible response append exactly one <<<META>>> JSON object, including exploration with all required batch fields and strategy as the Analysis object itself, never a policy/analysis state wrapper. Do not copy internal validation_error or debug fields. Use contradictions:[] if none. History omits metadata; you must still emit it this turn. Preserve actual new evidence even if a strategy cannot be selected. Initial assent without a substantive claim remains unscored. Polite thanks, farewell or agreement to rest is not STABLE_AFTER_EXPLORATION; use LOCAL_COMPLETE, REFUSAL or AMBIGUOUS as appropriate, without inventing progress. If already pending closure, a genuinely completed current line may conclude without claiming a new H observation.\n[/{tag}]"));
    }
}

pub fn bound_messages(messages: &mut Vec<crate::ai::ChatTurn>) {
    let mut chars = 0;
    let mut keep = 0;
    for m in messages.iter().rev().take(12) {
        let n = m.content.chars().count();
        if keep > 0 && chars + n > 16000 {
            break;
        }
        keep += 1;
        chars += n;
    }
    let drop = messages.len().saturating_sub(keep);
    messages.drain(..drop);
}

//! Versioned side-channel contract. Untrusted output is validated before mutating a registry.
use crate::dialogue_scoring::Progress;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: &str = "addc-events-v0.2";
pub const RULE_VERSION: &str = "addc-v0.2";
pub const PROMPT_VERSION: &str = "addc-shadow-v0.2.2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventType {
    CoreClaim,
    NewReason,
    PremiseClarified,
    CounterexampleAnswered,
    BoundaryConfirmed,
    ContradictionResolved,
}
impl EventType {
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn progress(self) -> Progress {
        match self {
            Self::CoreClaim => Progress::NewCoreOrMajorBreakthrough,
            Self::NewReason => Progress::NewReason,
            _ => Progress::ImportantClarification,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DebtType {
    NewTopicUnclarified,
    ReasonMissing,
    PremiseUnconfirmed,
    CounterexampleUnanswered,
    CoreContradiction,
    BoundaryUnclear,
}
impl DebtType {
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn required_events(self) -> &'static [EventType] {
        match self {
            Self::NewTopicUnclarified => &[EventType::CoreClaim, EventType::NewReason],
            Self::ReasonMissing => &[EventType::NewReason],
            Self::PremiseUnconfirmed => &[EventType::PremiseClarified],
            Self::CounterexampleUnanswered => &[EventType::CounterexampleAnswered],
            Self::CoreContradiction => &[EventType::ContradictionResolved],
            Self::BoundaryUnclear => &[EventType::BoundaryConfirmed],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Related,
    OffTopic,
    Uncertain,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engagement {
    Answer,
    Refusal,
    Continue,
    End,
    Ambiguous,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopicStatus {
    Open,
    Clarified,
    Stalled,
    Uncertain,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wrapup {
    None,
    Confirmation,
    Closing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum BranchOperation {
    Add {
        reference: String,
        proposition: String,
        label: String,
        evidence: String,
        /// 學生放棄舊立場、改採這個新立場時，被取代的舊線（標為已修正，保留作紀錄）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        supersedes: Option<String>,
    },
    Update {
        branch: String,
        proposition: String,
        label: String,
        evidence: String,
    },
    Merge {
        branch: String,
        into: String,
        evidence: String,
    },
    Revise {
        branch: String,
        proposition: String,
        label: String,
        evidence: String,
        invalidate_events: Vec<String>,
    },
    Retract {
        branch: String,
        evidence: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub branch: String,
    pub kind: EventType,
    pub proposition: String,
    pub evidence: String,
    pub previous_question_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum DebtOperation {
    Open {
        branch: String,
        kind: DebtType,
        question: String,
        evidence: String,
        source_event: String,
        critical: bool,
    },
    Resolve {
        debt: String,
        evidence: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        supporting_event: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resolution_reason: Option<String>,
    },
    Withdraw {
        debt: String,
        evidence: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextQuestion {
    pub text: String,
    pub branch: Option<String>,
    pub debt: Option<String>,
    pub opens_topic: bool,
    pub pending_label: Option<String>,
}

/// 學生最新訊息對討論的作用（只有研究參數 `guidance` 開啟時才請模型填）。帳本漏記和學生停滯都沒有事件，
/// 其他欄位分不出來。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudentAdded {
    SomethingNew,
    NothingNew,
    DidNotUnderstand,
    /// 學生說這一題問過、答過了，或不想答這一題。
    AlreadyAsked,
    Complaint,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    #[serde(skip)]
    pub strategy_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy: Option<crate::exploration_strategy::Analysis>,
    pub schema_version: String,
    pub relation: Relation,
    pub branch_operations: Vec<BranchOperation>,
    pub events: Vec<Event>,
    pub debt_operations: Vec<DebtOperation>,
    pub progress_class: Progress,
    pub engagement: Engagement,
    pub next_question: Option<NextQuestion>,
    pub current_topic_status: TopicStatus,
    pub wrapup_intent: Wrapup,
    pub major_change: bool,
    pub context_incomplete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub student_added: Option<StudentAdded>,
}

impl Batch {
    pub fn parse(value: &serde_json::Value) -> Result<Self, &'static str> {
        Self::parse_mode(value, false)
    }

    pub fn parse_separated(value: &serde_json::Value) -> Result<Self, &'static str> {
        Self::parse_mode(value, true)
    }

    fn parse_mode(
        value: &serde_json::Value,
        separate_strategy: bool,
    ) -> Result<Self, &'static str> {
        // Bound before deserializing attacker/model-controlled strings or arrays.
        if value.to_string().len() > 24_000 {
            return Err("metadata_too_large");
        }
        let mut normalized = value.clone();
        // Tolerate only known, inert output-shape mistakes. No event, evidence,
        // policy or unknown field is inferred from the visible conversation.
        if let Some(obj) = normalized.as_object_mut()
            && obj.contains_key("strategy")
        {
            if obj
                .get("validation_error")
                .is_some_and(serde_json::Value::is_null)
            {
                obj.remove("validation_error");
            }
            if let Some(strategy) = obj.get_mut("strategy") {
                if strategy.as_object().is_some_and(|s| {
                    s.len() == 2 && s.contains_key("policy") && s.contains_key("analysis")
                }) {
                    *strategy = strategy["analysis"].clone();
                }
                if let Some(s) = strategy.as_object_mut() {
                    s.entry("contradictions")
                        .or_insert_with(|| serde_json::json!([]));
                }
            }
        }
        let mut strategy_error = None;
        if separate_strategy
            && let Some(strategy) = normalized.get_mut("strategy")
            && !strategy.is_null()
            && serde_json::from_value::<crate::exploration_strategy::Analysis>(strategy.clone())
                .is_err()
        {
            *strategy = serde_json::Value::Null;
            strategy_error = Some("invalid_strategy_schema".into());
        }
        let mut batch: Self = serde_json::from_value(normalized).map_err(|_| "invalid_schema")?;
        batch.strategy_error = strategy_error;
        if batch.schema_version != SCHEMA_VERSION {
            return Err("schema_version");
        }
        if batch.events.len() > 8
            || batch.branch_operations.len() > 4
            || batch.debt_operations.len() > 8
        {
            return Err("operation_limit");
        }
        Ok(batch)
    }
}

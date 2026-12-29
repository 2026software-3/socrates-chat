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
        // Bound before deserializing attacker/model-controlled strings or arrays.
        if value.to_string().len() > 24_000 {
            return Err("metadata_too_large");
        }
        let batch: Self = serde_json::from_value(value.clone()).map_err(|_| "invalid_schema")?;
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

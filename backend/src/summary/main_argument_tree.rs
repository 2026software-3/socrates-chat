mod client;
mod render;
#[cfg(test)]
mod tests;
mod validate;

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ai::pii::mask;

#[doc(hidden)]
pub use client::parse_reasoning_effort;
pub use client::{MainTreeClient, RawCompletion, model_input, parse_response};
pub use render::render_html;
pub use validate::{parse_and_build, validate_and_build};

pub const SYSTEM_PROMPT: &str = include_str!("../../eval/main_argument_tree/prompt.zh-TW.md");
pub const OUTPUT_SCHEMA: &str = include_str!("../../eval/main_argument_tree/output_schema.json");

pub fn prompt_for(language: &str) -> &'static str {
    match language {
        "en" => include_str!("../../eval/main_argument_tree/prompt.en.md"),
        "es" => include_str!("../../eval/main_argument_tree/prompt.es.md"),
        _ => SYSTEM_PROMPT,
    }
}

pub fn prompt_version_for(language: &str) -> &'static str {
    match language {
        "en" => "main-argument-tree-policy-shift-v3/en",
        "es" => "main-argument-tree-policy-shift-v3/es",
        _ => "main-argument-tree-policy-shift-v3/zh-TW",
    }
}

const MAX_NODES: usize = 150;
const MAX_RAW_BYTES: usize = 1_000_000;

/// 保留未知輸入欄位，讓其他逐字稿 metadata 不會在遮蔽時消失。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transcript {
    pub topic_id: String,
    pub motion: String,
    pub rounds: Vec<TranscriptRound>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptRound {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub ai_question: String,
    pub user_answer: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Transcript {
    pub fn validate(&self) -> Result<(), TreeError> {
        if self.topic_id.trim().is_empty() || self.motion.trim().is_empty() {
            return Err(TreeError::Invalid("topic_id / motion 不得為空".into()));
        }
        if !(1..=100).contains(&self.rounds.len()) {
            return Err(TreeError::Invalid("逐字稿需有 1 至 100 輪".into()));
        }
        for (i, round) in self.rounds.iter().enumerate() {
            let expected = format!("{}-R{:02}", self.topic_id, i + 1);
            if round.round.is_some_and(|number| number != i + 1)
                || round.id.as_ref().is_some_and(|id| id != &expected)
                || (i > 0 && round.ai_question.trim().is_empty())
                || round.user_answer.trim().is_empty()
            {
                return Err(TreeError::Invalid(format!(
                    "第 {} 筆輪次 ID 不正確或問答為空",
                    i + 1
                )));
            }
        }
        Ok(())
    }
}

/// Accept the legacy rounds format or the current flattened chat/detail response.
/// Preserve array order: a user message answers the preceding assistant, never the following one.
pub fn parse_transcript(raw: &str) -> Result<Transcript, TreeError> {
    let value: Value = serde_json::from_str(raw).map_err(TreeError::Json)?;
    if value.get("rounds").is_some() {
        if value.get("messages").is_some() {
            return Err(TreeError::Invalid(
                "輸入不能同時包含 rounds 與 messages".into(),
            ));
        }
        let input: Transcript = serde_json::from_value(value).map_err(TreeError::Json)?;
        input.validate()?;
        return Ok(input);
    }
    let required_text = |keys: &[&str]| -> Result<String, TreeError> {
        keys.iter()
            .find_map(|key| value[*key].as_str().filter(|s| !s.trim().is_empty()))
            .map(str::to_owned)
            .ok_or_else(|| TreeError::Invalid(format!("聊天輸入缺少 {}", keys.join(" / "))))
    };
    let topic_id = required_text(&["topic_id", "conversation_id", "id"])?;
    let mut motion = required_text(&["title"])?;
    if let Some(description) = value["description"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
    {
        motion.push_str("\n\n");
        motion.push_str(description);
    }
    let messages = value["messages"]
        .as_array()
        .ok_or_else(|| TreeError::Invalid("聊天輸入缺少 messages 陣列".into()))?;
    let mut rounds: Vec<TranscriptRound> = Vec::new();
    let mut question = String::new();
    let mut question_type: Option<String> = None;
    let mut last_user = false;
    for (message_index, message) in messages.iter().enumerate() {
        let content = message["content"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| TreeError::Invalid("訊息 content 不可為空".into()))?;
        match message["role"].as_str() {
            Some("ai" | "assistant") => {
                if !question.is_empty() {
                    question.push('\n');
                }
                question.push_str(content);
                question_type = message["question_type"].as_str().map(str::to_owned);
                last_user = false;
            }
            Some("student" | "user") => {
                if last_user && let Some(previous) = rounds.last_mut() {
                    previous.user_answer.push('\n');
                    previous.user_answer.push_str(content);
                    if let Some(Value::Array(indices)) =
                        previous.extra.get_mut("source_message_indices")
                    {
                        indices.push(serde_json::json!(message_index + 1));
                    }
                    continue;
                }
                let mut extra = BTreeMap::new();
                extra.insert(
                    "source_message_indices".into(),
                    serde_json::json!([message_index + 1]),
                );
                if let Some(strategy) = question_type.take() {
                    extra.insert("question_type".into(), Value::String(strategy));
                }
                rounds.push(TranscriptRound {
                    round: Some(rounds.len() + 1),
                    id: None,
                    ai_question: std::mem::take(&mut question),
                    user_answer: content.into(),
                    extra,
                });
                last_user = true;
            }
            _ => {
                return Err(TreeError::Invalid(
                    "只接受 student / ai（或 user / assistant）訊息".into(),
                ));
            }
        }
    }
    let result = Transcript {
        topic_id,
        motion,
        rounds,
        extra: BTreeMap::new(),
    };
    result.validate()?;
    Ok(result)
}

/// 遮蔽解析後的文字值，不改結構識別碼；驗證與模型使用同一份遮蔽後的文字。
pub fn sanitized_transcript(input: &Transcript) -> Result<Transcript, TreeError> {
    input.validate()?;
    let mut result = input.clone();
    result.motion = mask(std::mem::take(&mut result.motion));
    for value in result.extra.values_mut() {
        mask_metadata(value);
    }
    for round in &mut result.rounds {
        round.ai_question = mask(std::mem::take(&mut round.ai_question));
        round.user_answer = mask(std::mem::take(&mut round.user_answer));
        for value in round.extra.values_mut() {
            mask_metadata(value);
        }
    }
    result.validate()?;
    Ok(result)
}

fn mask_metadata(value: &mut Value) {
    match value {
        Value::String(text) => *text = mask(std::mem::take(text)),
        Value::Array(items) => items.iter_mut().for_each(mask_metadata),
        Value::Object(fields) => fields.values_mut().for_each(mask_metadata),
        _ => {}
    }
}

#[derive(Debug)]
pub enum TreeError {
    Invalid(String),
    /// 模型輸出可解析，但違反樹的某一條驗證規則。`String` 可能含模型產生的文字，只供 `Display`，不得寫進日誌。
    Rejected(Rule, String),
    Api(String),
    Json(serde_json::Error),
}

/// 樹的驗證規則。`code()` 是固定字串，可以安全寫進日誌與診斷：不含對話或模型輸出的內容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    TopicIdMismatch,
    EmptyTitle,
    NodeCount,
    NodeIdOrLabel,
    SourceRoundOutOfRange,
    OriginKindMismatch,
    QuoteNotInRound,
    RootCount,
    RootShape,
    ViewsMismatch,
    TransitionMismatch,
    TransitionQuoteNotInRound,
    ParentMissing,
    ParentSelfOrNoRelation,
    RelationKindMismatch,
    DuplicateIndependentJudgment,
    Cycle,
    NotConnectedToRoot,
}

impl Rule {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TopicIdMismatch => "topic_id_mismatch",
            Self::EmptyTitle => "empty_title",
            Self::NodeCount => "node_count",
            Self::NodeIdOrLabel => "node_id_or_label",
            Self::SourceRoundOutOfRange => "source_round_out_of_range",
            Self::OriginKindMismatch => "origin_kind_mismatch",
            Self::QuoteNotInRound => "quote_not_in_round",
            Self::RootCount => "root_count",
            Self::RootShape => "root_shape",
            Self::ViewsMismatch => "views_mismatch",
            Self::TransitionMismatch => "transition_mismatch",
            Self::TransitionQuoteNotInRound => "transition_quote_not_in_round",
            Self::ParentMissing => "parent_missing",
            Self::ParentSelfOrNoRelation => "parent_self_or_no_relation",
            Self::RelationKindMismatch => "relation_kind_mismatch",
            Self::DuplicateIndependentJudgment => "duplicate_independent_judgment",
            Self::Cycle => "cycle",
            Self::NotConnectedToRoot => "not_connected_to_root",
        }
    }
}

impl TreeError {
    /// 失敗的原因類別，固定字串；`Json` 是輸出不符合 schema 或不是 JSON。
    pub const fn rule_code(&self) -> &'static str {
        match self {
            Self::Rejected(rule, _) => rule.code(),
            Self::Json(_) => "output_json",
            Self::Invalid(_) => "input_invalid",
            Self::Api(_) => "api",
        }
    }
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(s) | Self::Rejected(_, s) => write!(f, "tree validation: {s}"),
            Self::Api(s) => write!(f, "tree API: {s}"),
            Self::Json(e) => write!(f, "tree JSON: {e}"),
        }
    }
}
impl std::error::Error for TreeError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Claim,
    Premise,
    Boundary,
    Rebuttal,
    Precision,
    IndependentJudgment,
    OpposingProposition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    User,
    AssistantQuestionScenario,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Support,
    Attack,
    Qualify,
    Precision,
    Reflect,
    ContextOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutlineNode {
    pub id: String,
    pub kind: NodeKind,
    pub label: String,
    pub source_round: usize,
    pub evidence: String,
    pub parent: Option<String>,
    pub relation: Option<Relation>,
    pub origin: Origin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub topic_id: String,
    pub title: String,
    pub nodes: Vec<OutlineNode>,
    pub views: Vec<PositionView>,
    pub transitions: Vec<PositionTransition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionStatus {
    Original,
    Current,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PositionView {
    pub status: PositionStatus,
    pub root_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PositionTransition {
    pub from_root: String,
    pub to_root: String,
    pub source_round: usize,
    pub evidence: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayNode {
    #[serde(flatten)]
    pub node: OutlineNode,
    pub children: Vec<DisplayNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayTree {
    pub topic_id: String,
    pub title: String,
    pub node_count: usize,
    pub review_status: String,
    pub root: DisplayNode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_root: Option<DisplayNode>,
    #[serde(default)]
    pub views: Vec<PositionView>,
    #[serde(default)]
    pub transitions: Vec<PositionTransition>,
}

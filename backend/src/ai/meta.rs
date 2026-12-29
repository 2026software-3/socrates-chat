use serde::{Deserialize, de::DeserializeOwned};

use super::json_reply::Subject;

pub(super) fn extract_json<T: DeserializeOwned>(raw: &str) -> Option<T> {
    let (start, end) = (raw.find('{')?, raw.rfind('}')?);
    if end < start {
        return None;
    }
    serde_json::from_str(&raw[start..=end]).ok()
}

/// META 欄位名稱；只有這些名稱會出現在解析失敗的日誌裡，其他鍵只計數。
const META_KEYS: [&str; 6] = [
    "advance",
    "answered_dimensions",
    "question_dimensions",
    "question_type",
    "reason",
    "response_kind",
];

pub(crate) fn turn_meta_shape(delimited: bool, raw: &str) -> String {
    if delimited {
        meta_shape(raw)
    } else {
        "no_delimiter".into()
    }
}

/// 描述 META 的形狀供日誌使用：已知欄位名稱與 JSON 型別，不含任何值（值可能轉述學生原文）。
pub(crate) fn meta_shape(raw: &str) -> String {
    if raw.trim().is_empty() {
        return "empty".into();
    }
    let Some(start) = raw.find('{') else {
        return "no_json".into();
    };
    let end = raw
        .rfind('}')
        .filter(|&e| e > start)
        .map_or(raw.len(), |e| e + 1);
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str(&raw[start..end]) else {
        return "invalid_json".into();
    };
    let mut parts: Vec<String> = META_KEYS
        .iter()
        .filter_map(|key| {
            let kind = match map.get(*key)? {
                serde_json::Value::Null => "null",
                serde_json::Value::Bool(_) => "bool",
                serde_json::Value::Number(_) => "number",
                serde_json::Value::String(_) => "string",
                serde_json::Value::Array(_) => "array",
                serde_json::Value::Object(_) => "object",
            };
            Some(format!("{key}={kind}"))
        })
        .collect();
    let other = map
        .keys()
        .filter(|k| !META_KEYS.contains(&k.as_str()))
        .count();
    if other > 0 {
        parts.push(format!("other_keys={other}"));
    }
    parts.join(",")
}

pub(super) fn clip(s: &str, max: usize) -> Option<String> {
    let s: String = s.trim().chars().take(max).collect();
    (!s.is_empty()).then_some(s)
}

pub const META_DELIM: &str = "<<<META>>>";

/// 一次回覆分成「給學生看的文字」與「結構化結果」兩段；串流時文字立即送出，
/// 分隔標記之後的內容留在後端解析。
#[derive(Default)]
pub struct MetaSplitter {
    held: String,
    in_meta: bool,
    meta: String,
}

impl MetaSplitter {
    pub fn push(&mut self, chunk: &str) -> String {
        if self.in_meta {
            self.meta.push_str(chunk);
            return String::new();
        }
        self.held.push_str(chunk);
        if let Some(i) = self.held.find(META_DELIM) {
            self.meta = self.held[i + META_DELIM.len()..].to_string();
            self.in_meta = true;
            let text = self.held[..i].to_string();
            self.held.clear();
            return text;
        }
        // 暫存結尾可能是分隔標記開頭的部分，等下一段再判斷
        let keep = (1..META_DELIM.len())
            .rev()
            .find(|&n| {
                n <= self.held.len()
                    && self.held.is_char_boundary(self.held.len() - n)
                    && META_DELIM.starts_with(&self.held[self.held.len() - n..])
            })
            .unwrap_or(0);
        let rest = self.held.split_off(self.held.len() - keep);
        std::mem::replace(&mut self.held, rest)
    }

    /// 是否已經看到分隔標記（後面即使是空的也算）；用來在日誌分辨模型漏寫還是串流斷在 META。
    pub fn has_meta(&self) -> bool {
        self.in_meta
    }

    pub fn finish(self) -> (String, String) {
        if self.in_meta {
            (String::new(), self.meta)
        } else {
            (self.held, String::new())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnMeta {
    pub exploration: Option<serde_json::Value>,
    pub question_type: Option<String>,
    pub advance: bool,
    /// 模型對階段判斷的理由（S-03.2）；只供稽核與評估，不回傳給學生。
    pub reason: Option<String>,
    pub dimensions: crate::chat::dimension_dialogue::Progress,
    /// 模型在寫回覆前對學生這則訊息的判斷（只用於 R3 對話）。離題與看不清楚時沒有要顯示的回覆，由程式回固定的話。
    pub subject: Subject,
}

pub(super) const MAX_REASON_CHARS: usize = 500;

pub(crate) const QUESTION_TYPES: [&str; 6] = [
    "clarify",
    "reason",
    "assumption",
    "counterexample",
    "perspective",
    "wrap_up",
];

/// 解析結構化段落；格式不符時保守地當作「不晉級、未知類型」。
pub fn parse_meta(raw: &str) -> TurnMeta {
    parse_turn_meta(true, raw, 0)
}

/// 同 [`parse_meta`]；`delimited` 與 `reply_chars`（給學生看的文字長度）只用在解析失敗的日誌。
pub fn parse_turn_meta(delimited: bool, raw: &str, reply_chars: usize) -> TurnMeta {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        exploration: Option<serde_json::Value>,
        question_type: Option<String>,
        #[serde(default)]
        advance: bool,
        reason: Option<String>,
        #[serde(flatten)]
        dimensions: crate::chat::dimension_dialogue::Progress,
    }
    match extract_json::<Raw>(raw) {
        Some(r) => TurnMeta {
            exploration: r.exploration,
            question_type: r
                .question_type
                .filter(|q| QUESTION_TYPES.contains(&q.as_str())),
            advance: r.advance,
            reason: r.reason.and_then(|s| clip(&s, MAX_REASON_CHARS)),
            dimensions: r.dimensions,
            subject: Subject::default(),
        },
        None => {
            // 只記形狀（有無 META、欄位型別），不記內容；用來分辨模型漏掉 META 還是欄位型別不符
            tracing::warn!(
                shape = %turn_meta_shape(delimited, raw),
                reply_chars,
                "turn META could not be parsed"
            );
            TurnMeta {
                exploration: None,
                question_type: None,
                advance: false,
                reason: None,
                dimensions: Default::default(),
                subject: Subject::default(),
            }
        }
    }
}

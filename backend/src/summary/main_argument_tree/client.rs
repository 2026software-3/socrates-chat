use std::time::Duration;

use serde_json::Value;

use crate::config::load_openai_keys;

use super::{
    MAX_RAW_BYTES, OUTPUT_SCHEMA, SYSTEM_PROMPT, Transcript, TreeError, sanitized_transcript,
};

/// Typed, masked model payload. Never forward identity metadata or source-message bookkeeping.
pub fn model_input(input: &Transcript) -> Result<Value, TreeError> {
    let masked = sanitized_transcript(input)?;
    let rounds: Vec<Value> = masked
        .rounds
        .iter()
        .enumerate()
        .map(|(i, r)| {
            serde_json::json!({
                "round": i + 1,
                "ai_question": r.ai_question,
                "user_answer": r.user_answer,
                "question_type": r.extra.get("question_type").and_then(Value::as_str)
            })
        })
        .collect();
    Ok(serde_json::json!({"topic_id": masked.topic_id, "motion": masked.motion, "rounds": rounds}))
}

#[derive(Debug)]
pub struct RawCompletion {
    pub content: String,
    pub model: String,
    pub usage: Option<Value>,
    pub request_id: Option<String>,
}

pub struct MainTreeClient {
    pub(super) http: reqwest::Client,
    pub(super) base_url: String,
    pub(super) key: String,
    pub(super) model: String,
    pub(super) reasoning_effort: Option<String>,
}

impl MainTreeClient {
    #[doc(hidden)]
    pub fn for_test(
        http: reqwest::Client,
        base_url: String,
        key: String,
        model: String,
        reasoning_effort: Option<String>,
    ) -> Self {
        Self {
            http,
            base_url,
            key,
            model,
            reasoning_effort,
        }
    }

    pub fn from_env() -> Result<Self, TreeError> {
        let model = std::env::var("ANNOTATION_MODEL")
            .map_err(|_| TreeError::Invalid("請設定 ANNOTATION_MODEL".into()))?;
        if model.trim().is_empty() {
            return Err(TreeError::Invalid("ANNOTATION_MODEL 不可為空".into()));
        }
        let url_str = std::env::var("ANNOTATION_BASE_URL")
            .or_else(|_| std::env::var("OPENAI_BASE_URL"))
            .unwrap_or_else(|_| "https://api.openai.com/v1".into());
        let url = reqwest::Url::parse(&url_str)
            .map_err(|_| TreeError::Invalid("API base URL 無效".into()))?;
        if url.scheme() != "https"
            && !(url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1")))
        {
            return Err(TreeError::Invalid(
                "只有 HTTPS 或 localhost HTTP 可用".into(),
            ));
        }
        let key = load_openai_keys()
            .map_err(|_| TreeError::Invalid("無法讀取 API 金鑰".into()))?
            .into_iter()
            .next()
            .ok_or_else(|| TreeError::Invalid("沒有可用的 API 金鑰".into()))?;
        let secs = std::env::var("ANNOTATION_TIMEOUT_SECS")
            .ok()
            .and_then(|x| x.parse::<u64>().ok())
            .unwrap_or(300)
            .clamp(15, 900);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(secs))
            .build()
            .map_err(|_| TreeError::Api("HTTP client 建立失敗".into()))?;
        let effort = std::env::var("ANNOTATION_REASONING_EFFORT")
            .or_else(|_| std::env::var("OPENAI_REASONING_EFFORT"))
            .ok();
        let reasoning_effort = parse_reasoning_effort(effort.as_deref())?;
        Ok(Self {
            http,
            base_url: url_str.trim_end_matches('/').into(),
            key,
            model,
            reasoning_effort,
        })
    }

    pub fn request_body(&self, input: &Transcript) -> Result<Value, TreeError> {
        let masked = sanitized_transcript(input)?;
        let schema: Value = serde_json::from_str(OUTPUT_SCHEMA).map_err(TreeError::Json)?;
        let input = model_input(&masked)?;
        let mut body = serde_json::json!({
            "model": self.model, "stream": false, "store": false,
            "instructions": SYSTEM_PROMPT,
            "input": [{"role":"user", "content":serde_json::to_string(&input).map_err(TreeError::Json)?}],
            "text": {"format": {"type":"json_schema", "name":"main_argument_tree", "strict":true, "schema":schema}}
        });
        if let Some(effort) = &self.reasoning_effort {
            body["reasoning"] = serde_json::json!({"effort":effort});
        }
        Ok(body)
    }

    pub async fn complete(&self, input: &Transcript) -> Result<RawCompletion, TreeError> {
        let body = self.request_body(input)?;
        let response = self
            .http
            .post(format!("{}/responses", self.base_url))
            .bearer_auth(&self.key)
            .json(&body)
            .send()
            .await
            .map_err(|_| TreeError::Api("API 請求失敗或逾時".into()))?;
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|x| x.to_str().ok())
            .map(ToOwned::to_owned);
        if !response.status().is_success() {
            return Err(TreeError::Api(format!(
                "HTTP {}（請檢查 Responses endpoint、模型、reasoning effort 與 strict json_schema 支援）",
                response.status()
            )));
        }
        let answer: Value = response
            .json()
            .await
            .map_err(|_| TreeError::Api("API 回應並非 JSON".into()))?;
        parse_response(&answer, &self.model, request_id)
    }
}

#[doc(hidden)]
pub fn parse_reasoning_effort(value: Option<&str>) -> Result<Option<String>, TreeError> {
    match value.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(v @ ("none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")) => Ok(Some(v.into())),
        Some(_) => Err(TreeError::Invalid("reasoning effort 無效；使用 none/minimal/low/medium/high/xhigh/max（支援值依模型而定）".into())),
    }
}

/// Adapt the Responses wire envelope to the original RawCompletion contract.
/// Reasoning items are never mixed into the JSON payload or persisted.
pub fn parse_response(
    answer: &Value,
    fallback_model: &str,
    request_id: Option<String>,
) -> Result<RawCompletion, TreeError> {
    if answer["status"].as_str() != Some("completed") || !answer["error"].is_null() {
        return Err(TreeError::Api(
            "Responses 未完成或失敗；不接受部分輸出".into(),
        ));
    }
    let output = answer["output"]
        .as_array()
        .ok_or_else(|| TreeError::Api("Responses 缺少 output".into()))?;
    let mut content = String::new();
    for item in output {
        match item["type"].as_str() {
            Some("reasoning") => continue,
            Some("message") if item["role"] == "assistant" && item["status"] == "completed" => {
                let parts = item["content"]
                    .as_array()
                    .ok_or_else(|| TreeError::Api("Responses 訊息缺少 content".into()))?;
                for part in parts {
                    match part["type"].as_str() {
                        Some("refusal") => return Err(TreeError::Api("模型拒答".into())),
                        Some("output_text") => {
                            let text = part["text"]
                                .as_str()
                                .ok_or_else(|| TreeError::Api("Responses 缺少文字".into()))?;
                            if content.len().saturating_add(text.len()) > MAX_RAW_BYTES {
                                return Err(TreeError::Invalid("模型輸出超出限制".into()));
                            }
                            content.push_str(text);
                        }
                        _ => return Err(TreeError::Api("Responses 含非預期的內容類型".into())),
                    }
                }
            }
            _ => {
                return Err(TreeError::Api(
                    "Responses 含未完成訊息或非預期的輸出類型".into(),
                ));
            }
        }
    }
    if content.trim().is_empty() {
        return Err(TreeError::Invalid("模型輸出空白".into()));
    }
    let usage = answer.get("usage").filter(|v| v.is_object()).map(|v| {
        let mut usage = v.clone();
        for (new, old) in [
            ("input_tokens", "prompt_tokens"),
            ("output_tokens", "completion_tokens"),
            ("input_tokens_details", "prompt_tokens_details"),
            ("output_tokens_details", "completion_tokens_details"),
        ] {
            if let Some(value) = v.get(new) {
                usage[old] = value.clone();
            }
        }
        usage
    });
    Ok(RawCompletion {
        content,
        model: answer["model"].as_str().unwrap_or(fallback_model).into(),
        usage,
        request_id,
    })
}

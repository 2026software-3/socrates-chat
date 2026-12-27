//! genai 的錯誤（含 `Display`）可能帶請求內容與回應本文，也就是學生對話原文。
//! 這一層把它轉成自己的 `AiError` 後就丟掉，不記錄、不轉印；genai 自己寫的日誌由
//! `logging::env_filter` 整個關掉。

use std::{
    fmt,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use futures_util::StreamExt;
pub use genai::adapter::AdapterKind;
use genai::{
    ModelIden, ModelSpec, ServiceTarget,
    chat::{
        ChatMessage, ChatOptions, ChatRequest, ChatStreamEvent, JsonSpec, ReasoningEffort, Usage,
    },
    resolver::{AuthData, Endpoint},
    webc,
};
use serde_json::json;

use crate::{
    ai::{
        AiChunk, AiError, AiProvider, AiRequest, AiStream, ChatRole, ErrorKind, ReplySchema,
        StructuredCompletion, StructuredRequest,
    },
    observability::diagnostics::Failure,
};

/// 串流時能用 JSON schema 強制回覆格式的供應商（依各家文件）：
/// OpenAI、xAI、Mistral 走 Chat Completions 的 `response_format: json_schema`；
/// Gemini 走 `responseJsonSchema`；Anthropic 走 `output_config.format`。OpenRouter 只有部分模型支援，
/// 所以儲存前會實際測試（[`is_gateway`]）。
///
/// 不納入：Groq（文件寫明結構化輸出不支援串流）、DeepSeek（`response_format` 只有 `json_object`，
/// 不是 schema）、Together、Fireworks 與 Nebius（文件沒說明串流下的行為）。這些維持分隔標記格式。
///
/// 支援與否有的看模型（Anthropic、Mistral 的少數模型）。模型不接受時請求會被 400／422 拒絕，
/// 或收下了卻沒照格式回；兩種情況 `reply::generate` 都會改用分隔標記格式重送。
pub fn adapter_supports_structured_chat(adapter: AdapterKind) -> bool {
    matches!(
        adapter,
        AdapterKind::OpenAI
            | AdapterKind::Gemini
            | AdapterKind::Anthropic
            | AdapterKind::Xai
            | AdapterKind::Mistral
            | AdapterKind::OpenRouter
    )
}

/// 轉接供應商：自己不執行模型，把對話再轉給其他公司。每個模型背後的公司與支援的功能都不同，
/// 所以只收串流時能照 JSON schema 回覆的模型，每次請求也限制能轉給誰（見 [`AiTarget::options`]）。
pub fn is_gateway(adapter: AdapterKind) -> bool {
    matches!(adapter, AdapterKind::OpenRouter)
}

#[derive(Clone)]
pub struct AiTarget {
    adapter: AdapterKind,
    endpoint: String,
    model: String,
    api_key: String,
}

impl AiTarget {
    pub fn new(
        adapter: AdapterKind,
        endpoint: impl Into<String>,
        model: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        Self {
            adapter,
            endpoint: endpoint.into(),
            model: model.into(),
            api_key: api_key.into(),
        }
    }

    /// 這個目標的供應商串流時能不能用 JSON schema 強制格式，見 [`adapter_supports_structured_chat`]。
    pub fn supports_structured_chat(&self) -> bool {
        adapter_supports_structured_chat(self.adapter)
    }

    /// 把 genai 的錯誤轉成 [`AiError`]，並套用轉接供應商自己的錯誤格式。
    fn error(&self, error: &genai::Error) -> AiError {
        let mut classified = classify(error);
        if is_gateway(self.adapter) {
            // 開始產生後才發生的錯誤是 HTTP 200，狀態碼寫在事件的 `code`
            if let genai::Error::ChatResponse { body, .. } = error
                && let Some(status) = body["code"].as_u64().and_then(|c| u16::try_from(c).ok())
            {
                classified =
                    AiError::classified(status_class(status, None)).with_http_status(status);
            }
            // 無效的 key 是 401；403 是這一則內容被審核或帳號規則擋下，不能因此停用整把 key
            if classified.http_status == Some(403) {
                classified.class = Failure::ServiceError;
            }
        }
        classified.with_model(&self.model)
    }

    fn options(&self) -> ChatOptions {
        let mut options = ChatOptions::default().with_capture_usage(true);
        if is_gateway(self.adapter) {
            // 只轉給支援請求中所有參數（含 JSON schema）、而且不收集資料的公司；沒有符合的就回錯誤
            options = options.with_extra_body(json!({
                "provider": {"require_parameters": true, "data_collection": "deny"}
            }));
        }
        if matches!(self.adapter, AdapterKind::OpenRouter | AdapterKind::Nebius) {
            // genai 會把模型名稱結尾的 `-max`、`-high` 等拆成推理強度，但這兩家的模型 ID 本來就可能這樣結尾
            // （例如 `qwen/qwen3-max`）。指定 token 預算時不拆名稱，而 Chat Completions 也不會送出這個值。
            options = options.with_reasoning_effort(ReasoningEffort::Budget(0));
        }
        options
    }

    fn service_target(&self) -> ServiceTarget {
        // genai 以字串接上路徑，端點必須以 `/` 結尾
        let mut endpoint = self.endpoint.clone();
        if !endpoint.ends_with('/') {
            endpoint.push('/');
        }
        ServiceTarget {
            endpoint: Endpoint::from_owned(endpoint),
            auth: AuthData::from_single(self.api_key.clone()),
            model: ModelIden::new(self.adapter, self.model.clone()),
        }
    }
}

impl fmt::Debug for AiTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiTarget")
            .field("adapter", &self.adapter)
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// 供應商回報的 token 用量；`None` 代表供應商沒有回報（不估算）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input: Option<u64>,
    pub output: Option<u64>,
}

impl From<&Usage> for TokenUsage {
    fn from(usage: &Usage) -> Self {
        let count = |n: Option<i32>| n.map(|n| u64::try_from(n).unwrap_or(0));
        Self {
            input: count(usage.prompt_tokens),
            output: count(usage.completion_tokens),
        }
    }
}

#[derive(Clone)]
pub struct GenaiClient {
    inner: genai::Client,
}

impl GenaiClient {
    pub fn new() -> Result<Self, AiError> {
        genai::Client::new()
            .map(|inner| Self { inner })
            .map_err(|e| classify(&e))
    }

    pub fn provider(&self, target: AiTarget) -> GenaiProvider {
        GenaiProvider {
            client: self.inner.clone(),
            target,
            usage: Arc::default(),
        }
    }
}

/// 綁定單一目標的 `AiProvider`；一個實例對應一次呼叫（用量記在實例上）。
pub struct GenaiProvider {
    client: genai::Client,
    target: AiTarget,
    usage: Arc<Mutex<TokenUsage>>,
}

impl GenaiProvider {
    pub fn last_usage(&self) -> TokenUsage {
        *self.usage.lock().expect("usage lock poisoned")
    }
}

impl GenaiProvider {
    async fn stream(
        &self,
        req: AiRequest,
        schema: Option<ReplySchema>,
    ) -> Result<AiStream, AiError> {
        let trace = crate::observability::diagnostics::current_trace();
        if let Some(t) = &trace {
            t.note(1, &self.target.model);
            t.request_sent();
        }
        let messages = req
            .messages
            .into_iter()
            .map(|turn| match turn.role {
                ChatRole::User => ChatMessage::user(turn.content),
                ChatRole::Assistant => ChatMessage::assistant(turn.content),
            })
            .collect();
        let chat_req = ChatRequest::new(messages).with_system(req.system);
        let mut options = self.target.options();
        if let Some(schema) = schema {
            options = options.with_response_format(JsonSpec::new(schema.name, schema.schema));
        }
        let target = self.target.clone();

        let response = self
            .client
            .exec_chat_stream(
                ModelSpec::Target(self.target.service_target()),
                chat_req,
                Some(&options),
            )
            .await
            .map_err(|e| self.target.error(&e))?;

        let usage = self.usage.clone();
        let stream = response.stream.filter_map(move |event| {
            let usage = usage.clone();
            let target = target.clone();
            let trace = trace.clone();
            async move {
                match event {
                    Ok(ChatStreamEvent::Chunk(chunk)) => Some(Ok(AiChunk::Text(chunk.content))),
                    Ok(ChatStreamEvent::ReasoningChunk(_)) => Some(Ok(AiChunk::ReasoningStarted)),
                    Ok(ChatStreamEvent::End(end)) => {
                        if let Some(u) = end.captured_usage {
                            let measured = TokenUsage::from(&u);
                            if let Some(t) = &trace {
                                t.usage(measured.input, measured.output);
                            }
                            *usage.lock().expect("usage lock poisoned") = measured;
                        }
                        None
                    }
                    Ok(_) => None,
                    Err(e) => Some(Err(target.error(&e))),
                }
            }
        });
        Ok(stream.boxed())
    }
}

#[async_trait]
impl AiProvider for GenaiProvider {
    async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError> {
        self.stream(req, None).await
    }

    fn supports_structured_chat(&self) -> bool {
        self.target.supports_structured_chat()
    }

    async fn stream_chat_structured(
        &self,
        req: AiRequest,
        schema: ReplySchema,
    ) -> Result<AiStream, AiError> {
        self.stream(req, Some(schema)).await
    }

    async fn complete_json(&self, req: StructuredRequest) -> Result<StructuredCompletion, AiError> {
        let trace = crate::observability::diagnostics::current_trace();
        if let Some(t) = &trace {
            t.note(1, &self.target.model);
            t.request_sent();
        }
        let low = matches!(self.target.adapter, AdapterKind::OpenAI)
            && crate::books::recommendations::low_selection_effort(&req, &self.target.model);
        let chat_req = ChatRequest::new(vec![ChatMessage::user(req.input.to_string())])
            .with_system(req.system);
        let options = self
            .target
            .options()
            .with_response_format(JsonSpec::new(req.name, req.schema));
        let options = if low {
            options.with_reasoning_effort(ReasoningEffort::Low)
        } else {
            options
        };

        let response = self
            .client
            .exec_chat(
                ModelSpec::Target(self.target.service_target()),
                chat_req,
                Some(&options),
            )
            .await
            .map_err(|e| self.target.error(&e))?;

        *self.usage.lock().expect("usage lock poisoned") = TokenUsage::from(&response.usage);
        if let Some(t) = &trace {
            let usage = TokenUsage::from(&response.usage);
            t.usage(usage.input, usage.output);
        }
        let used_model = response.provider_model_iden.model_name.to_string();
        crate::books::recommendations::trace::record(
            "ai_usage",
            serde_json::json!({"model":used_model,"input_tokens":response.usage.prompt_tokens,"output_tokens":response.usage.completion_tokens,"cached_input_tokens":response.usage.prompt_tokens_details.as_ref().and_then(|d|d.cached_tokens),"cache_write_tokens":response.usage.prompt_tokens_details.as_ref().and_then(|d|d.cache_creation_tokens),"reasoning_tokens":response.usage.completion_tokens_details.as_ref().and_then(|d|d.reasoning_tokens)}),
        );
        let content = response
            .into_first_text()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| AiError::invalid_output().with_model(&used_model))?;
        Ok(StructuredCompletion {
            content,
            model: used_model,
        })
    }
}

fn classify(error: &genai::Error) -> AiError {
    if let Some(status) = error.status() {
        let body = failed_body(error);
        let class = status_class(status.as_u16(), body);
        let header_number = |name: &str| {
            error
                .headers()
                .and_then(|h| h.get(name))
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let retry_after = header_number("retry-after").map(Duration::from_secs);
        let code = body_json(body).and_then(|v| {
            v.pointer("/error/code")
                .and_then(|c| c.as_str())
                .map(str::to_owned)
        });
        return AiError::classified(class)
            .with_retry_after(retry_after)
            .with_http_status(status.as_u16())
            .with_rate_limit_details(
                code.as_deref(),
                header_number("x-ratelimit-remaining-requests"),
                header_number("x-ratelimit-remaining-tokens"),
            )
            .with_kind(ErrorKind::HttpStatus);
    }
    let (class, kind) = match error {
        genai::Error::WebModelCall { webc_error, .. }
        | genai::Error::WebAdapterCall { webc_error, .. } => match webc_error {
            webc::Error::Reqwest(e) if e.is_timeout() => (Failure::Timeout, ErrorKind::Timeout),
            webc::Error::Reqwest(e) if e.is_connect() => {
                (Failure::ConnectionFailed, ErrorKind::Connect)
            }
            // 供應商正常回應，但內容不是 JSON
            webc::Error::ResponseFailedNotJson { .. }
            | webc::Error::ResponseFailedInvalidJson { .. } => {
                (Failure::InvalidOutput, ErrorKind::InvalidJsonResponse)
            }
            _ => (Failure::ServiceError, ErrorKind::WebCall),
        },
        // 串流是惰性的：HTTP 錯誤與連線錯誤都包在這裡的 `BoxError` 裡
        genai::Error::WebStream { error, .. } => {
            if let Some(inner) = error.downcast_ref::<genai::Error>() {
                return classify(inner);
            }
            if is_connection_error(error.as_ref()) {
                (Failure::ConnectionFailed, ErrorKind::StreamTransport)
            } else {
                (Failure::ServiceError, ErrorKind::StreamTransport)
            }
        }
        // 串流中途的錯誤事件（例如 Gemini 的 `{"error":{"code":503,"status":"UNAVAILABLE"}}`）：
        // 只留固定的狀態代碼與數字代碼，訊息本文丟掉
        genai::Error::ChatResponse { body, .. } => {
            let Some(event) = body.get("error") else {
                return AiError::classified(Failure::ServiceError)
                    .with_kind(ErrorKind::StreamNoContent);
            };
            return AiError::classified(Failure::ServiceError)
                .with_kind(ErrorKind::StreamErrorEvent)
                .with_error_event(
                    event.get("status").and_then(|v| v.as_str()),
                    event.get("code").and_then(|v| v.as_u64()),
                );
        }
        genai::Error::StreamParse { .. } => (Failure::InvalidOutput, ErrorKind::StreamParse),
        // 供應商正常回應，但內容無法解析成預期格式
        genai::Error::NoChatResponse { .. } => (Failure::InvalidOutput, ErrorKind::NoResponse),
        genai::Error::ChatResponseGeneration { .. }
        | genai::Error::InvalidJsonResponseElement { .. }
        | genai::Error::StreamResponseNotSse { .. }
        | genai::Error::JsonValueExt(_)
        | genai::Error::SerdeJson(_) => (Failure::InvalidOutput, ErrorKind::ResponseFormat),
        _ => (Failure::ServiceError, ErrorKind::Other),
    };
    AiError::classified(class).with_kind(kind)
}

/// 沿 `source()` 鏈找 io 層的連線失敗；不具名 genai 內部使用的 reqwest 版本。
fn is_connection_error(error: &(dyn std::error::Error + 'static)) -> bool {
    use std::io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset, NotConnected};
    let mut current = Some(error);
    while let Some(e) = current {
        if let Some(io) = e.downcast_ref::<std::io::Error>()
            && matches!(
                io.kind(),
                ConnectionRefused | ConnectionReset | ConnectionAborted | NotConnected
            )
        {
            return true;
        }
        current = e.source();
    }
    false
}

fn failed_body(error: &genai::Error) -> Option<&str> {
    match error {
        genai::Error::HttpError { body, .. } => Some(body),
        genai::Error::WebModelCall { webc_error, .. }
        | genai::Error::WebAdapterCall { webc_error, .. } => match webc_error {
            webc::Error::ResponseFailedStatus { body, .. } => Some(body),
            _ => None,
        },
        _ => None,
    }
}

fn status_class(status: u16, body: Option<&str>) -> Failure {
    match status {
        401 | 403 => Failure::InvalidKey,
        // Gemini 對無效或已撤銷的 key 回 400（原因 API_KEY_INVALID）
        400 if body_reason(body, "API_KEY_INVALID") => Failure::InvalidKey,
        402 => Failure::QuotaExceeded,
        408 | 504 => Failure::Timeout,
        429 if is_quota_body(body) => Failure::QuotaExceeded,
        429 => Failure::RateLimited,
        // 容量錯誤（Anthropic 529 overloaded_error）與限流同等看待：換 key，再換備援模型
        529 => Failure::RateLimited,
        _ if body_error_type(body, "overloaded_error") => Failure::RateLimited,
        _ => Failure::ServiceError,
    }
}

fn body_json(body: Option<&str>) -> Option<serde_json::Value> {
    body.and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok())
}

fn body_error_type(body: Option<&str>, kind: &str) -> bool {
    body_json(body).is_some_and(|v| v.pointer("/error/type").and_then(|t| t.as_str()) == Some(kind))
}

/// Google 的錯誤細節：`error.details[].reason`。
fn body_reason(body: Option<&str>, reason: &str) -> bool {
    body_json(body).is_some_and(|v| {
        v.pointer("/error/details")
            .and_then(|d| d.as_array())
            .is_some_and(|d| {
                d.iter()
                    .any(|x| x.get("reason").and_then(|r| r.as_str()) == Some(reason))
            })
    })
}

fn is_quota_body(body: Option<&str>) -> bool {
    let Some(value) = body.and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok()) else {
        return false;
    };
    is_quota_value(&value)
}

pub(super) fn is_quota_value(value: &serde_json::Value) -> bool {
    ["/error/code", "/error/type"]
        .iter()
        .any(|p| value.pointer(p).and_then(|v| v.as_str()) == Some("insufficient_quota"))
}

#[cfg(test)]
mod tests;

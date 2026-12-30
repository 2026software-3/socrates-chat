#[doc(hidden)]
pub mod book_openai;
pub mod embeddings;
pub mod genai_provider;
pub mod job_store;
pub mod jobs;
pub mod json_reply;
pub mod key_pool;
pub mod lang_check;
mod meta;
#[doc(hidden)]
pub mod newline_entities;
pub mod openai;
pub mod pii;
mod prompts;
pub mod providers;
pub(crate) mod route;
mod summary_prompts;
pub mod usage;
pub mod usage_api;

use std::{future::Future, sync::OnceLock, time::Duration};

use async_trait::async_trait;
use futures_util::{StreamExt, stream::BoxStream};

#[doc(hidden)]
pub use crate::summary::google_translation::{
    Failure as GoogleTranslationFailure, GoogleTranslation,
};
pub(crate) use meta::QUESTION_TYPES;
pub use meta::{META_DELIM, MetaSplitter, TurnMeta, parse_meta, parse_turn_meta};
pub use openai::{OpenAiProvider, SseDecoder, SseItem, parse_sse_line};
pub use prompts::{
    PromptContext, RULES_VERSION, build_system_prompt, closing_instruction,
    continuation_instruction, continuation_instruction_structured, guiding_questions_inline,
    language_instruction, language_retry_instruction, rules_version,
};
#[doc(hidden)]
pub use summary_prompts::MAX_CLAIM_CHARS;
pub(crate) use summary_prompts::validated_summary_translation;
pub use summary_prompts::{
    Summary, TranslatedSummary, build_group_assign_prompt, build_regroup_prompt,
    build_summary_prompt, build_summary_translation_prompt, format_transcript, is_no_clear_claim,
    no_clear_claim, parse_group_name, parse_regroup, parse_summary, parse_summary_translation,
    regroup_user_message,
};

#[doc(hidden)]
#[derive(Debug, Default)]
pub struct AiUsageTrace {
    pub requests: i32,
    pub usage: Option<genai_provider::TokenUsage>,
}

#[doc(hidden)]
pub async fn traced_usage<F: Future>(future: F, capture_usage: bool) -> (F::Output, AiUsageTrace) {
    let (output, snapshot) =
        crate::observability::diagnostics::traced_usage(future, capture_usage).await;
    (
        output,
        AiUsageTrace {
            requests: snapshot.requests,
            usage: snapshot.usage,
        },
    )
}

/// 不跟隨重導向的共用 HTTP 連線池；呼叫端再依需要於單次請求上設定 `.timeout(...)`。
pub(crate) fn http_client() -> Result<&'static reqwest::Client, reqwest::Error> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let created = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    Ok(CLIENT.get_or_init(|| created))
}

/// 讀取不超過 `max_bytes` 的回應本文；超過上限或讀取失敗時提前中止並回傳 `None`。
pub(super) async fn read_bounded_body(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    if response.content_length() > Some(max_bytes as u64) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > max_bytes {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

pub(super) fn is_quota_error(value: &serde_json::Value) -> bool {
    ["/error/code", "/error/type"]
        .iter()
        .any(|p| value.pointer(p).and_then(serde_json::Value::as_str) == Some("insufficient_quota"))
}

/// 依供應商 HTTP 狀態碼與選擇性的錯誤 JSON 物件分類失敗原因。
pub(super) fn classify_http_status(
    status: u16,
    body: Option<&serde_json::Value>,
) -> crate::observability::diagnostics::Failure {
    use crate::observability::diagnostics::Failure;
    match status {
        401 | 403 => Failure::InvalidKey,
        402 => Failure::QuotaExceeded,
        408 | 504 => Failure::Timeout,
        429 if body.is_some_and(is_quota_error) => Failure::QuotaExceeded,
        429 => Failure::RateLimited,
        _ => Failure::ServiceError,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

impl ChatRole {
    pub fn from_db_role(role: &str) -> Self {
        if role == "student" {
            Self::User
        } else {
            Self::Assistant
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatTurn {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct AiRequest {
    pub system: String,
    pub messages: Vec<ChatTurn>,
}

const SCHEMA_IGNORED: &str = "schema_ignored";

/// 外部 AI 服務錯誤。不帶內部細節，避免被帶到回應或日誌（S-08.1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiError {
    pub(crate) class: crate::observability::diagnostics::Failure,
    pub(crate) model: Option<String>,
    pub(crate) provider_attempts: i32,
    pub(crate) retry_after: Option<Duration>,
    /// 供應商回的 HTTP 狀態碼（只有狀態碼，不含本文）；供模型驗證區分「模型不存在」（F-40.3）。
    pub(crate) http_status: Option<u16>,
    /// 供應商回應本文裡的固定錯誤代碼（如 `rate_limit_exceeded`）；只留像代碼的短字串，供日誌分辨限制種類。
    pub(crate) provider_code: Option<String>,
    /// `x-ratelimit-remaining-requests`／`-tokens`：供應商回報的剩餘額度（只有數字）。
    pub(crate) ratelimit_remaining_requests: Option<u64>,
    pub(crate) ratelimit_remaining_tokens: Option<u64>,
    /// 錯誤種類，只給日誌用。
    pub(crate) kind: Option<ErrorKind>,
    /// 串流中途錯誤事件的狀態代碼，是 [`RPC_STATUSES`] 的索引（例如 Gemini 的 `UNAVAILABLE`）。
    pub(crate) event_status: Option<u8>,
    /// 串流中途錯誤事件的數字代碼（例如 503）；不是 HTTP 狀態，是事件本文裡的代碼。
    pub(crate) event_code: Option<u16>,
}

/// Google API 的固定狀態代碼（google.rpc.Code）；錯誤事件只認這些，其他字串一律不留。
/// 用索引存，三個診斷欄位共只佔幾個位元組，`AiError` 不會因此變大（clippy `result_large_err`）。
pub const RPC_STATUSES: [&str; 17] = [
    "OK",
    "CANCELLED",
    "UNKNOWN",
    "INVALID_ARGUMENT",
    "DEADLINE_EXCEEDED",
    "NOT_FOUND",
    "ALREADY_EXISTS",
    "PERMISSION_DENIED",
    "RESOURCE_EXHAUSTED",
    "FAILED_PRECONDITION",
    "ABORTED",
    "OUT_OF_RANGE",
    "UNIMPLEMENTED",
    "INTERNAL",
    "UNAVAILABLE",
    "DATA_LOSS",
    "UNAUTHENTICATED",
];

/// 錯誤種類；日誌裡是固定的蛇形字串。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    HttpStatus,
    StreamErrorEvent,
    StreamNoContent,
    StreamTransport,
    StreamParse,
    Timeout,
    Connect,
    WebCall,
    InvalidJsonResponse,
    NoResponse,
    ResponseFormat,
    Deadline,
    Other,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HttpStatus => "http_status",
            Self::StreamErrorEvent => "stream_error_event",
            Self::StreamNoContent => "stream_no_content",
            Self::StreamTransport => "stream_transport",
            Self::StreamParse => "stream_parse",
            Self::Timeout => "timeout",
            Self::Connect => "connect",
            Self::WebCall => "web_call",
            Self::InvalidJsonResponse => "invalid_json_response",
            Self::NoResponse => "no_response",
            Self::ResponseFormat => "response_format",
            Self::Deadline => "deadline",
            Self::Other => "other",
        }
    }
}

impl AiError {
    /// 沒有更具體原因的失敗；呼叫端應盡量用 `classified` 明確選擇分類。
    pub const fn unclassified() -> Self {
        Self::classified(crate::observability::diagnostics::Failure::ServiceError)
    }

    pub const fn invalid_output() -> Self {
        Self::classified(crate::observability::diagnostics::Failure::InvalidOutput)
    }

    /// 結構化輸出：供應商收下請求，卻沒照 JSON schema 回（純文字，或沒有 `reply` 欄位）。
    /// 跟請求被 400 拒絕同樣處理：改用分隔標記格式重送。
    pub(crate) fn schema_ignored() -> Self {
        let mut error = Self::invalid_output();
        error.provider_code = Some(SCHEMA_IGNORED.to_string());
        error
    }

    pub(crate) fn is_schema_ignored(&self) -> bool {
        self.provider_code.as_deref() == Some(SCHEMA_IGNORED)
    }

    /// 供應商不接受 JSON schema：請求本身被拒絕，或收下了卻沒照格式回。
    /// 其他 4xx 是金鑰、額度或限流，不是格式問題。
    pub(crate) fn rejects_schema(&self) -> bool {
        matches!(self.http_status, Some(400 | 422)) || self.is_schema_ignored()
    }

    pub const fn classified(class: crate::observability::diagnostics::Failure) -> Self {
        Self {
            class,
            model: None,
            provider_attempts: 0,
            retry_after: None,
            http_status: None,
            provider_code: None,
            ratelimit_remaining_requests: None,
            ratelimit_remaining_tokens: None,
            kind: None,
            event_status: None,
            event_code: None,
        }
    }

    pub(crate) fn transport(error: &reqwest::Error) -> Self {
        use crate::observability::diagnostics::Failure;
        Self::classified(if error.is_timeout() {
            Failure::Timeout
        } else if error.is_connect() {
            Failure::ConnectionFailed
        } else {
            Failure::ServiceError
        })
    }

    pub(crate) async fn response(response: reqwest::Response) -> Self {
        let status = response.status().as_u16();
        // The response may include sensitive text. Only recognize fixed provider
        // codes on 429 and discard the body.
        let body = if status == 429 {
            tokio::time::timeout(
                Duration::from_millis(100),
                read_bounded_body(response, 64 * 1024),
            )
            .await
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        } else {
            None
        };
        Self::classified(classify_http_status(status, body.as_ref()))
    }

    pub fn class(&self) -> crate::observability::diagnostics::Failure {
        self.class
    }

    pub fn retry_after(&self) -> Option<Duration> {
        self.retry_after
    }

    pub fn http_status(&self) -> Option<u16> {
        self.http_status
    }

    pub fn provider_code(&self) -> Option<&str> {
        self.provider_code.as_deref()
    }

    pub fn ratelimit_remaining_requests(&self) -> Option<u64> {
        self.ratelimit_remaining_requests
    }

    pub fn ratelimit_remaining_tokens(&self) -> Option<u64> {
        self.ratelimit_remaining_tokens
    }

    /// 記下供應商的固定錯誤代碼與剩餘額度；代碼不像固定代碼（含空白、過長等）就不記，避免帶出本文。
    pub(crate) fn with_rate_limit_details(
        mut self,
        code: Option<&str>,
        remaining_requests: Option<u64>,
        remaining_tokens: Option<u64>,
    ) -> Self {
        self.provider_code = code
            .filter(|c| {
                (1..=64).contains(&c.len())
                    && c.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            })
            .map(str::to_owned);
        self.ratelimit_remaining_requests = remaining_requests;
        self.ratelimit_remaining_tokens = remaining_tokens;
        self
    }

    pub fn kind(&self) -> Option<&'static str> {
        self.kind.map(ErrorKind::as_str)
    }

    pub fn provider_status(&self) -> Option<&'static str> {
        RPC_STATUSES.get(usize::from(self.event_status?)).copied()
    }

    pub fn event_code(&self) -> Option<u16> {
        self.event_code
    }

    pub(crate) fn with_kind(mut self, kind: ErrorKind) -> Self {
        self.kind = Some(kind);
        self
    }

    /// 錯誤事件的代碼：狀態代碼只留 1–40 字的大寫英文與底線（例如 `UNAVAILABLE`），其餘丟掉。
    /// 錯誤事件的代碼：狀態代碼只認 [`RPC_STATUSES`] 裡的固定值，其餘（含自由文字）丟掉。
    pub(crate) fn with_error_event(mut self, status: Option<&str>, code: Option<u64>) -> Self {
        self.event_status = status
            .and_then(|s| RPC_STATUSES.iter().position(|known| *known == s))
            .and_then(|i| u8::try_from(i).ok());
        self.event_code = code.and_then(|c| u16::try_from(c).ok());
        self
    }

    pub fn with_http_status(mut self, status: u16) -> Self {
        self.http_status = Some(status);
        self
    }

    pub(crate) fn with_retry_after(mut self, retry_after: Option<Duration>) -> Self {
        self.retry_after = retry_after;
        self
    }

    pub(crate) fn with_model(mut self, model: &str) -> Self {
        self.model = Some(model.to_owned());
        self
    }

    pub(super) fn add_attempts(mut self, attempts: i32) -> Self {
        self.provider_attempts += attempts;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiChunk {
    /// 算作首個 token（S-03.5）
    ReasoningStarted,
    Text(String),
}

pub type AiStream = BoxStream<'static, Result<AiChunk, AiError>>;

/// A structured Responses request; input remains typed JSON until masking is complete.
#[derive(Debug, Clone)]
pub struct StructuredRequest {
    pub system: String,
    pub input: serde_json::Value,
    pub schema: serde_json::Value,
    pub name: String,
}

#[derive(Debug)]
pub struct StructuredCompletion {
    pub content: String,
    pub model: String,
}

/// 要求供應商把串流回覆限制成這個 JSON schema（結構化輸出）。
#[derive(Debug, Clone)]
pub struct ReplySchema {
    /// OpenAI 只允許英數、`-` 與 `_`
    pub name: String,
    pub schema: serde_json::Value,
}

#[async_trait]
pub trait AiProvider: Send + Sync {
    async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError>;

    /// 能否用 [`AiProvider::stream_chat_structured`] 強制回覆格式。不支援的供應商（或測試用的假 AI）維持預設的 `false`，
    /// 呼叫端改用分隔標記格式。
    fn supports_structured_chat(&self) -> bool {
        false
    }

    /// 同 [`AiProvider::stream_chat`]，但供應商必須依 `schema` 回一個 JSON 物件，格式由 API 保證，模型不會漏寫。
    /// 只能在 `supports_structured_chat()` 為真時呼叫；預設實作忽略 schema，只是為了不讓不支援的供應商當掉。
    async fn stream_chat_structured(
        &self,
        req: AiRequest,
        _schema: ReplySchema,
    ) -> Result<AiStream, AiError> {
        self.stream_chat(req).await
    }

    /// Providers without structured-output support fail explicitly.
    async fn complete_json(
        &self,
        _req: StructuredRequest,
    ) -> Result<StructuredCompletion, AiError> {
        Err(AiError::unclassified())
    }
}

pub struct SystemAiUnavailable {
    model: String,
}

impl SystemAiUnavailable {
    pub fn new(model: &str) -> Self {
        Self {
            model: model.to_owned(),
        }
    }

    pub(crate) fn error(&self) -> AiError {
        tracing::error!("system AI has no configured model or usable key");
        AiError::classified(crate::observability::diagnostics::Failure::InvalidKey)
            .with_model(&self.model)
    }
}

#[async_trait]
impl AiProvider for SystemAiUnavailable {
    async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
        Err(self.error())
    }

    async fn complete_json(&self, _: StructuredRequest) -> Result<StructuredCompletion, AiError> {
        Err(self.error())
    }
}

/// 把串流收成完整文字（總結等不需要逐字顯示的用途）；套用與對話相同的逾時規則（S-03.5）。
pub async fn collect(
    ai: &dyn AiProvider,
    req: AiRequest,
    first_token: Duration,
    total: Duration,
) -> Result<String, AiError> {
    use tokio::time::{Instant, timeout_at};
    let start = Instant::now();
    let first_deadline = start + first_token;
    let total_deadline = start + total;
    let mut stream = timeout_at(first_deadline, ai.stream_chat(req))
        .await
        .map_err(|_| AiError::classified(crate::observability::diagnostics::Failure::Timeout))??;
    let mut text = String::new();
    let mut got_chunk = false;
    loop {
        let limit = if got_chunk {
            total_deadline
        } else {
            first_deadline.min(total_deadline)
        };
        match timeout_at(limit, stream.next()).await {
            Err(_) => {
                return Err(AiError::classified(
                    crate::observability::diagnostics::Failure::Timeout,
                ));
            }
            Ok(Some(Err(error))) => return Err(error),
            Ok(None) => return Ok(text),
            Ok(Some(Ok(chunk))) => {
                got_chunk = true;
                if let AiChunk::Text(chunk) = chunk {
                    text.push_str(&chunk);
                }
            }
        }
    }
}

/// 背景用途（總結、主張分組）的 `collect`：只套用完整回覆上限，不套用首個 token 逾時。
/// 推理模型常先推理數十秒才輸出正文，背景工作沒有人在畫面前等第一個字，
/// 套用首字逾時只會讓它無故失敗。
pub async fn collect_background(
    ai: &dyn AiProvider,
    req: AiRequest,
    total: Duration,
) -> Result<String, AiError> {
    collect(ai, req, total, total).await
}

/// 背景工作要一個符合 `req.schema` 的 JSON 值，回傳原始文字，由呼叫端驗證內容。格式由供應商的結構化輸出保證；
/// 供應商（教師選的模型不一定支援）拒絕 schema 時，把 schema 寫進提示、改用一般文字再要一次。
/// 兩次合計不超過 `total`。
pub async fn collect_json(
    ai: &dyn AiProvider,
    req: StructuredRequest,
    total: Duration,
) -> Result<String, AiError> {
    let attempt = async {
        match ai.complete_json(req.clone()).await {
            Ok(done) => Ok(done.content),
            Err(error) if error.rejects_schema() => {
                tracing::warn!(
                    http_status = ?error.http_status,
                    schema = req.name,
                    "provider rejected the JSON schema; asking for JSON in the prompt instead"
                );
                let text = AiRequest {
                    system: format!(
                        "{}\nReturn only one JSON value that matches this JSON Schema, with no other text: {}",
                        req.system, req.schema
                    ),
                    messages: vec![ChatTurn {
                        role: ChatRole::User,
                        content: req.input.to_string(),
                    }],
                };
                collect_background(ai, text, total).await
            }
            Err(error) => Err(error),
        }
    };
    tokio::time::timeout(total, attempt)
        .await
        .map_err(|_| AiError::classified(crate::observability::diagnostics::Failure::Timeout))?
}

#[cfg(test)]
mod tests;

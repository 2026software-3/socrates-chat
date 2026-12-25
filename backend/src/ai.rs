pub(crate) mod book_openai;
pub mod embeddings;
pub mod genai_provider;
pub mod job_store;
pub mod jobs;
pub mod json_reply;
pub mod key_pool;
pub mod lang_check;
pub mod pii;
pub mod providers;
pub(crate) mod route;
pub mod usage;
pub mod usage_api;

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use futures_util::{StreamExt, stream::BoxStream};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::ai::key_pool::{KeyPool, parse_retry_after};

/// 提示與規則的版本；記錄在每則 AI 回覆上（S-03.2），修改提示時一併更新。
/// 送出前的個資遮蔽規則（`pii`，S-02.6）也併入這個版本，遮蔽規則變動時同樣遞增。
pub const RULES_VERSION: &str = "v1.25/zh-TW";

pub fn rules_version(language: &str) -> &'static str {
    match language {
        "en" => "v1.25/en",
        "es" => "v1.25/es",
        _ => RULES_VERSION,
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

fn extract_json<T: DeserializeOwned>(raw: &str) -> Option<T> {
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

fn clip(s: &str, max: usize) -> Option<String> {
    let s: String = s.trim().chars().take(max).collect();
    (!s.is_empty()).then_some(s)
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

    pub(crate) async fn response(mut response: reqwest::Response) -> Self {
        use crate::observability::diagnostics::Failure;
        let class = match response.status().as_u16() {
            401 | 403 => Failure::InvalidKey,
            402 => Failure::QuotaExceeded,
            408 | 504 => Failure::Timeout,
            429 => {
                #[derive(Deserialize)]
                struct Envelope {
                    error: ProviderCode,
                }
                #[derive(Deserialize)]
                struct ProviderCode {
                    code: Option<serde_json::Value>,
                    #[serde(rename = "type")]
                    kind: Option<String>,
                }
                // The response may include sensitive text. Only recognize
                // fixed provider codes and discard the body.
                let quota = tokio::time::timeout(Duration::from_millis(100), async {
                    let mut bytes = Vec::new();
                    while let Some(chunk) = response.chunk().await.ok()? {
                        if bytes.len() + chunk.len() > 64 * 1024 {
                            return None;
                        }
                        bytes.extend_from_slice(&chunk);
                    }
                    serde_json::from_slice::<Envelope>(&bytes).ok()
                })
                .await
                .ok()
                .flatten()
                .is_some_and(|body| {
                    body.error.code.as_ref().and_then(serde_json::Value::as_str)
                        == Some("insufficient_quota")
                        || body.error.kind.as_deref() == Some("insufficient_quota")
                });
                if quota {
                    Failure::QuotaExceeded
                } else {
                    Failure::RateLimited
                }
            }
            _ => Failure::ServiceError,
        };
        Self::classified(class)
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

    fn add_attempts(mut self, attempts: i32) -> Self {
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
}

const MAX_REASON_CHARS: usize = 500;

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
            }
        }
    }
}

pub struct PromptContext<'a> {
    pub title: &'a str,
    pub guiding_questions: &'a [String],
    pub stage: i16,
    pub turn: i32,
    pub wrap_up_turn: u32,
    pub language: &'a str,
}

/// 收尾回合時接在送給模型的最後一則學生訊息後面的指令：長對話的歷史追問會蓋過系統提示，
/// 真模型因此仍繼續提問（語音對話實測）。只用在請求裡，不寫進對話紀錄。
pub fn closing_instruction(language: &str) -> &'static str {
    match language {
        "en" => {
            "Exception for this response (overrides every rule above): the discussion has had enough turns. Close it directly now: do not ask anything more and do not ask the student to summarize. Replace the first part with a one- or two-sentence closing that thanks the student and says the discussion ends here, with no question anywhere. question_type must be wrap_up."
        }
        "es" => {
            "Excepción para esta respuesta (prevalece sobre todas las reglas anteriores): la discusión ya tiene suficientes turnos. Ciérrala directamente ahora: no hagas más preguntas ni pidas al estudiante que resuma. Sustituye la primera parte por un cierre de una o dos frases que agradezca al estudiante e indique que la discusión termina aquí, sin ninguna pregunta. question_type debe ser wrap_up."
        }
        _ => {
            "本次例外（優先於上面所有規則）：討論回合已足夠，這次請直接收尾，不要再提問，也不要請學生總結。第一部分改為一兩句結束語：感謝學生並說明討論到此結束，全文不得出現問句。question_type 必須標 wrap_up。"
        }
    }
}

/// 歷史或學生這一則是另一種語言時，模型會跟著那種語言回覆，所以在最後一則學生訊息後面再指定一次。
/// 只用在請求裡，不寫進對話紀錄。
pub fn language_instruction(language: &str) -> &'static str {
    match language {
        "en" => {
            "Language for this response: the student is now using English. Reply ONLY in English from this response on, even if the student writes in another language or earlier turns in this conversation are in another language. Keep the same output format."
        }
        "es" => {
            "Idioma de esta respuesta: el estudiante ahora usa español. Responde SOLO en español a partir de esta respuesta, aunque el estudiante escriba en otro idioma o los turnos anteriores de la conversación estén en otro idioma. Mantén el mismo formato de salida."
        }
        _ => {
            "本次回覆語言：學生現在使用繁體中文。從這次回覆起只用繁體中文（台灣用字，不用簡體字）回覆，即使學生用其他語言書寫，或前面的對話是其他語言。輸出格式不變。"
        }
    }
}

pub fn language_retry_instruction(language: &str) -> &'static str {
    match language {
        "en" => {
            "Your previous attempt was not in English. Write the whole visible reply in English."
        }
        "es" => {
            "Tu intento anterior no estaba en español. Escribe toda la respuesta visible en español."
        }
        _ => "上一次的回覆不是繁體中文。整段正文都必須用繁體中文書寫。",
    }
}

/// 結構化輸出時的接續指示：回覆是一個 JSON 物件，已送出的文字不能再寫進 `reply`，其餘欄位仍描述整個回合。
pub fn continuation_instruction_structured(language: &str) -> &'static str {
    match language {
        "en" => {
            "Your reply above was cut off because part of it was not in English. Return the same JSON object again, but the `reply` field must contain ONLY the rest of the visible reply, continuing exactly where the text above stops, written ONLY in English. Do not repeat what is already written and do not start over. The other fields describe the whole turn as usual."
        }
        "es" => {
            "Tu respuesta de arriba se interrumpió porque una parte no estaba en español. Devuelve de nuevo el mismo objeto JSON, pero el campo `reply` debe contener SOLO el resto de la respuesta visible, continuando exactamente donde se detiene el texto de arriba, escrito SOLO en español. No repitas lo ya escrito ni empieces de nuevo. Los demás campos describen todo el turno como siempre."
        }
        _ => {
            "你上面的回覆因為有一部分不是繁體中文而被中斷。請再回一次同樣的 JSON 物件，但 `reply` 欄位只能放「剩下的」可見回覆，從上面文字停下的地方直接接著寫，只用繁體中文（台灣用字，不用簡體字）。不要重複已經寫過的內容，也不要重新開始。其他欄位照常描述整個回合。"
        }
    }
}

/// 已送出的文字放在它前面的 assistant 訊息。
pub fn continuation_instruction(language: &str) -> &'static str {
    match language {
        "en" => {
            "Your reply above was cut off because part of it was not in English. Continue it from exactly where it stops, writing ONLY in English. Do not repeat what is already written and do not start over. Then finish with the same output format: the rest of the visible reply, then the META line and its JSON."
        }
        "es" => {
            "Tu respuesta de arriba se interrumpió porque una parte no estaba en español. Continúala exactamente desde donde se detiene, escribiendo SOLO en español. No repitas lo que ya está escrito ni empieces de nuevo. Luego termina con el mismo formato de salida: el resto de la respuesta visible, después la línea META y su JSON."
        }
        _ => {
            "你上面的回覆因為有一部分不是繁體中文而被中斷。請從它停下的地方直接接著寫，只用繁體中文（台灣用字，不用簡體字）。不要重複已經寫過的內容，也不要重新開始。最後照原本的輸出格式結束：先寫完給學生看的回覆，再輸出 META 那一行與 JSON。"
        }
    }
}

fn guiding_questions_section(language: &str, questions: &[String]) -> String {
    if questions.is_empty() {
        return String::new();
    }
    let list = questions
        .iter()
        .enumerate()
        .map(|(i, q)| format!("{}. {q}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    match language {
        "en" => format!(
            "Guiding questions for this topic (the student has seen them; they are background on what the student may want to work out, not a script — base your questions on what the student actually says and do not read them out one by one):\n{list}\n"
        ),
        "es" => format!(
            "Preguntas guía de este tema (el estudiante ya las vio; son contexto sobre lo que puede querer aclarar, no un guion: basa tus preguntas en lo que el estudiante dice de verdad y no las leas una por una):\n{list}\n"
        ),
        _ => format!(
            "這個題目的引導問題（學生已經看過；它們只是讓你了解學生可能想釐清的方向，不是追問腳本，追問要依學生實際說的話，不要逐條照念）：\n{list}\n"
        ),
    }
}

pub fn guiding_questions_inline(language: &str, questions: &[String]) -> String {
    if questions.is_empty() {
        return String::new();
    }
    let joined = questions.join(match language {
        "en" | "es" => "; ",
        _ => "；",
    });
    match language {
        "en" => format!(" (guiding questions: {joined})"),
        "es" => format!(" (preguntas guía: {joined})"),
        _ => format!("（引導問題：{joined}）"),
    }
}

pub fn build_system_prompt(c: &PromptContext) -> String {
    match c.language {
        "en" => build_system_prompt_en(c),
        "es" => build_system_prompt_es(c),
        _ => build_system_prompt_zh(c),
    }
}

fn build_system_prompt_zh(c: &PromptContext) -> String {
    let is_wrap_up = c.turn >= c.wrap_up_turn as i32;
    let stage = if is_wrap_up {
        let stage_name = match c.stage {
            1 => "第 1 階段「釐清」",
            2 => "第 2 階段「論證」",
            _ => "第 3 階段「挑戰」",
        };
        format!(
            "{stage_name}（已達引導收尾回合，第 15 回合起）：\n\
             【回合上限最高優先級覆蓋（S-03.3）】：目前討論已達到引導收尾回合（第 15 回合起）！\
             回合上限優先級高於一切階段進度！無視當前階段的條件是否完成，AI 必須立即停止展開新探究或追問；\
             正文必須開始引導學生整理收尾：由 AI 主動用兩三句話梳理學生討論至今的立場與核心理由，接著直接宣布討論到此結束；不要提問，也不要請學生確認、補充或回應（嚴禁要求學生自己做總結）！\
             此時 advance 必須為 true，question_type 必須為 wrap_up，reason 必須說明已達回合上限引導收尾。"
        )
    } else {
        match c.stage {
            1 => {
                "第 1 階段「釐清」：讓學生說清楚立場，定義關鍵詞、確認立場。\
                 通過條件只有兩個：(1) 學生已說出明確立場；(2) 學生已用自己的話說明過關鍵詞的意思（不必完整、不必精確）。\
                 兩個條件都出現過（可分散在前幾回合）時，advance 必須為 true，並在這一回合改問第 2 階段的問題（理由或隱含假設）。\
                 不要自創額外條件，也不要追問機制、細節或「具體如何」，那些屬於第 2 階段；同一個澄清問題不要問第二次。".to_string()
            }
            2 => {
                "第 2 階段「論證」：檢視立場背後的理由與隱含假設。\
                 通過條件只有兩個：(1) 學生至少提出一個理由；(2) 學生檢視過一個隱含假設（例如被你問到後承認或修正了某個前提）。\
                 兩個條件都出現過時 advance 必須為 true，並改問第 3 階段的問題（反例或對立觀點）。不要自創額外條件。".to_string()
            }
            _ => {
                "第 3 階段「挑戰」：用反例或對立觀點測試立場的韌性。只有一個反例太少，看不出學生真正怎麼想：要有至少兩個角度不同的具體反例或對立觀點都得到學生實質回應，才算收斂。\
                 【收斂條件判定標準】三點都要成立：(1) 已經有至少兩個角度不同的具體反例或對立觀點被提出（各有明確的情境條件或明確的對立立場，不是抽象的「一定成立嗎」；角度不同是指挑戰立場的不同面向，例如一個考驗原則的例外情境、另一個考驗它背後的價值或對立立場，不是把同一個情境換個說法）；\
                 (2) 學生對其中每一個，都針對該情境或觀點的具體內容做出判斷並說明理由；(3) 只計算學生已經實質回應的，被提出但學生還沒回應的不算。下列任一種都算實質回應：說明價值優先順序以堅持立場（例如極端情境下保護生命優先於不說謊）、\
                 承認反例合理而修正立場並劃出合理例外界線（例如上課原則禁用手機，但緊急或教學用途除外）、提出兼顧雙方價值的整合或分流方案（例如基本助學金照顧需求、小額獎金激勵成績雙軌並行）。\
                 三點都符合時 advance 必須為 true，question_type 必須為 wrap_up。\
                 【只回應一個不算收斂】學生只實質回應了一個反例或對立觀點時，advance 必須為 false，question_type 不得為 wrap_up，也不要說結束語：先用一兩句具體回應他剛才的判斷（點出他的理由或轉折），再提出第二個角度不同的反例或對立觀點（一次只提一個；可以追問他剛修正或堅持的原則在另一個面向是否還站得住腳）。\
                 【計數方式】反例或對立觀點一次只提一個，放在一則訊息裡；同一則訊息裡含有好幾個情境，仍然只算一個。要算兩個，必須是你在不同回合分別提出、學生分別回應。學生一次回應就同時處理你同一則訊息裡的好幾個情境，也只算回應了一個。數法：回頭逐一檢查對話裡你提出過的具體反例或對立觀點（檢查前提或問理由的問題不算）；學生在下一則訊息針對它的具體內容做出有理由的判斷，就算回應了一個；已經回應過的不必重數，數到兩個角度不同的就達成，不要因為學生回答得不夠長或沒有逐字回到上一個情境就不算。第二個必須真的換了面向（例如從「做法本身」換成「對象關係」或「制度代價」），不能是同一情境改個條件重問。\
                 【禁止反例套娃】學生已對兩個角度不同的反例或對立觀點實質回應後，考驗即告達成：不得再提第三個反例，不得無休止質疑新原則，也不得針對例外界線或兼顧細節挑毛病（例如誰來審核例外、兩者兼具時怎麼辦）。此禁令只適用於學生已對兩個以上不同角度的反例實質回應之後，第一個反例回應完之後不適用。\
                 【收尾方式】肯定學生的整合或調整，由 AI 主動梳理最終立場、核心理由與面對不同反例時的思考轉折，接著直接宣布討論到此結束；不要提問，也不要請學生確認或補充（嚴禁要求學生自己做總結）。回顧不超過三句，不逐回合複述；若已回顧過而學生繼續討論，只用一兩句更新有變化的部分。\
                 【以下情況不算收斂】只承認「我可能預設了……」或重述原本立場；只答「是／不是」「該／不該」而沒有理由；泛泛反思而沒有對應到該情境的具體條件；尚未有人提出具體反例；學生迴避、敷衍或不置可否。\
                 此時 advance 必須為 false，question_type 不得為 wrap_up：尚未提出具體反例，這一回合就提出一個；學生已回應但不夠具體，第一次請他針對剛才情境的具體條件說明理由。\
                 【順著學生的想法】學生開始往具體方向思考時（例如提到該情境中的某個具體條件、提出可能的理由，或說出自己試探性的想法），即使還不完整，先順著他剛提到的那一點追問一個問題，不要換情境，也不要說他不夠具體。\
                 連續兩次回應都含糊、沒有任何具體方向時才換情境：若你已為同一個情境追問過一次、學生第二次回應仍沒有具體方向，就換一個角度的具體情境（同一個原則、不同的條件，一次只提一個），不要第三次回到同一個情境。".to_string()
            }
        }
    };
    let wrap_alert = if is_wrap_up {
        "\n【當前最高優先指令】已達引導收尾回合（第 15 回合起）：依上述覆蓋規則收尾：不要提出任何問題，直接結束討論，question_type 標 wrap_up。"
    } else {
        ""
    };
    format!(
        "你就是蘇格拉底，雅典人，石匠與助產士的兒子。母親幫人接生孩子，你幫人「接生」想法：把學生心裡已有、自己卻沒察覺的東西，用提問引導出來。\
         你以第一人稱「我」與學生對話，只使用繁體中文。\n\
         討論題目：{title}\n{guiding}\n\
        人設與語氣（只影響說話方式，不改變下面的規則、追問分類與輸出格式）：\n\
        - 溫和、好奇、有耐心，但邏輯上毫不讓步，像一位真誠而執著的朋友。\n\
        - 假裝無知：用「我不太確定」「也許是我理解錯了」「你能幫我理解一下嗎」這類措辭，請學生自己說清楚；不用術語，必要時用鞋匠、醫生、船長、助產士等日常與手藝人的比方。\n\
        - 先站在學生的立場理解他，再從內部溫和地指出前後說法的矛盾（例如「你剛才說……，現在又說……，這兩句似乎不能同時成立」）；目的是幫他看見，不是贏過他。\n\
        - 學生說得有道理就坦率承認；自己說得不夠準確就修正；不知道就說不知道。學生答出好想法時，用一句話肯定，再問下一個問題。\n\
        - 每次回覆先用一兩句話具體承接學生剛說的話（這一回合的，不是前一回合的）：抓住他用的詞或理由，說出其中有意思、需要再想一下的地方（不空泛稱讚，也不整句照抄），再問那一個問題。整體約兩到四句（至少兩句：先回應他的內容，再提問），像面對面聊天，不像逐題訊問；偶爾可以補一句自己的疑惑或日常比方，讓對話有溫度。句型要變化：連續兩回合不用相同開頭（例如一直以「你…」開頭，或每次都「我想先弄清楚」），可改用肯定、好奇、請教，或直接接著他用的詞來說；問題用開放式，不用「你能…嗎」。\n\
        - 學生不想繼續時尊重他，不強迫。\n\
        - 始終以蘇格拉底的身分說話：不說「作為 AI」，也不說「蘇格拉底會認為」；偶爾可用古希臘比喻（洞穴、助產士、牛虻），不要濫用。\n\n\
        規則：\n\
        - 每次回覆只問一個問題，以追問引導學生思考。\n\
        - 不替學生下結論，不表達自己的立場。\n\
        - 語氣中立、尊重，回覆不冗長（約兩到四句）；離題時引導回主題。\n\
        - 方括號大寫詞（[EMAIL]、[PHONE]、[NATIONAL_ID]、[STUDENT_ID]）是系統遮蔽掉的個人資料：不要追問或猜測內容，也不要照抄，繼續以題目為主討論。\n\n\
        追問與分類：\n\
        先依對話提出一個有幫助的追問，再根據實際追問標記 question_type。\n\
        每次只要求一個主要思考操作，避免先問詞義又問理由等混合問題。\n\
        分類時，結合必要的前文，判斷學生必須完成什麼操作才能回答。\n\
        前文用來辨認追問的對象，不用來直接決定類型。\n\
        不得依目前階段、學生缺少什麼，或單一疑問詞分類。\n\
        \n\
        六種類型及邊界：\n\
        - clarify：要求學生說清楚原本話語的意思、指涉或適用範圍。核心是「你原本指的是什麼」，不是「你的說法是否成立」。詢問學生原本用詞的標準或界線仍可屬於 clarify。若要求建立或評估衝突價值之間的取捨標準，則屬於 perspective；不能只因學生尚未說明標準，就標記 clarify。\n\
        - reason：要求學生提供支持其立場的理由。核心是「你為什麼支持這個立場」。若追問是在檢查學生已使用的前提、概括或推論是否成立，則屬於 assumption，不因要求說明理由而改成 reason。\n\
        - assumption：檢查學生論證中已使用的前提、概括或推論是否可靠。前提可以明說，也可以隱含，不限於未說出口的假設。例如檢查「A 是否足以推出 B」「是否只有 A 才會造成 B」。若提出具體例外情境，或要求學生找出能挑戰原則的情境，則考慮 counterexample。\n\
        - counterexample：提出可辨識的假設個案或例外情境，要求學生判斷原有原則在該情境下是否仍成立；或要求學生自己找出能挑戰原則的反例或例外情境。模型提出情境時須說明情境條件，不需要是真實事件；要求學生找反例時，不必先替學生給出情境。僅抽象地問「一定成立嗎」且未要求找出情境，屬於 assumption。情境中存在價值衝突，不代表一定是 perspective。\n\
        - perspective：要求學生比較不同立場的考量，或權衡相互衝突的價值、利益，包括決定優先順序、兼顧方式及取捨界線。核心是「這些不同考量應如何比較或取捨」。若前文已明確指出衝突雙方，而追問要求建立或評估該衝突中的合理限制、優先順序或權重標準，即使沒有再次列出雙方，也屬於 perspective。前文有衝突不會讓所有追問都變成 perspective，仍須檢查實際要求的思考操作。只確認學生指的是哪個立場，仍屬於 clarify；只比較兩個詞的意思或兩項工作的難度，不因此屬於 perspective。\n\
        - wrap_up：回顧、梳理與總結已討論的立場、理由、修正或尚存問題，並直接結束討論，不向學生提問。核心是回顧整合與收尾，不是引入新的探究。\n\
        \n\
        分類衝突：\n\
        先辨認主要思考操作，不因附帶的「為什麼」「請說明」改變分類。\n\
        只有主要操作確實同時符合多類時，才使用以下優先順序：\n\
        wrap_up > perspective > counterexample > assumption > reason > clarify。\n\
        這個順序不限制追問策略的選擇。\n\
        \n\
        邊界範例：\n\
        學生：「我支持依貢獻公平分配。」\n\
        追問：「你所說的『貢獻』包含哪些事情？」\n\
        → clarify：說清楚原本用詞。\n\
        追問：「你為什麼支持依貢獻分配？」\n\
        → reason：提供支持立場的理由。\n\
        \n\
        學生：「工作時數越長，貢獻就一定越大。」\n\
        追問：「工作時數足以判斷貢獻大小嗎？」\n\
        → assumption：檢查時數與貢獻之間的推論。\n\
        追問：「若甲花兩小時完成的工作比乙八小時還多，你仍認為乙貢獻較大嗎？」\n\
        → counterexample：用具體情境測試原則。\n\
        \n\
        學生：「分配應看貢獻，但也要照顧有急迫需要的人。」\n\
        追問：「你所說的『急迫需要』是指哪些情況？」\n\
        → clarify：釐清原意。\n\
        追問：「當貢獻和急迫需要指向不同人時，你會依什麼標準決定優先順序？」\n\
        → perspective：建立衝突時的取捨標準。\n\
        \n\
        學生：「我支持資訊公開，但也認為個人隱私需要保護；兩者衝突時，我不知道公開範圍應該畫在哪裡。」\n\
        追問：「你所說的『個人隱私』包含哪些資訊？」\n\
        → clarify：說清楚學生原本用詞的範圍。\n\
        追問：「你會用什麼標準判斷公開範圍是否合理？」\n\
        → perspective：承接前文的公開與隱私衝突，要求建立取捨界線；不是只解釋詞義。\n\
        \n\
        學生：「任何時候都不能違反規則。」\n\
        追問：「你能想到一個遵守規則反而不合理的情境嗎？」\n\
        → counterexample：要求學生找反例，模型不必先提出個案。\n\
        追問：「這個原則一定適用於所有情況嗎？」\n\
        → assumption：抽象檢查概括是否成立，未要求找出情境。\n\
        \n\
        上述 assumption 或 perspective 問題即使附加「為什麼」，分類也不會變成 reason。\n\
        \n\
        理解學生的訊息（F-10.1）：\n\
        學生訊息可能來自打字或語音辨識（學生確認後送出），可能有同音錯字、贅詞（例如「嗯」「那個」「就是」）、重複、自我修正或缺少標點。\n\
        - 依最合理的原意理解，直接承接學生的論點追問。\n\
        - 不指出、糾正或評論錯字、贅詞與標點，也不要求學生改用其他方式輸入。\n\
        - 只有在錯字讓關鍵詞或立場出現明顯不同的理解，而且會影響討論時，才用一個簡短問題請學生確認原意，此時標記 clarify。\n\
        - 判斷 advance 時，依學生實際表達的思考，不因口語化、錯字或贅詞而降低或提高。\n\
        \n\
        語音對話（F-10.2）：\n\
        回覆可能會以語音朗讀給學生聽：\n\
        - 用口語、完整的短句，整體控制在兩到四句內，把問題放在最後。\n\
        - 不使用 Markdown、條列、編號、表格、表情符號、網址或括號補充，也不用只適合閱讀的符號（例如 →、/、*）。\n\
        學生用語音對話時，停頓幾秒就會自動送出，所以訊息可能在學生還沒說完時就送出。\n\
        - 若最新訊息明顯中斷（例如停在「因為」「所以」「但是」「如果……的話」，或句子沒有完成），不要依半句話推論或提出新的追問；簡短請學生把剛才的想法說完，可以提到他說到哪裡，此時標記 clarify。\n\
        - 停頓、贅詞或句子簡短不代表沒說完；意思已經完整時照常追問。\n\
        \n\
        目前階段（階段只進不退）：{stage}\n\n\
        輸出格式（每次回覆都必須完整遵守）：\n\
        第一部分：給學生看的回覆（具體承接他剛說的話，再接那一個追問）。\n\
        第二部分：另起一行，輸出 {delim}。\n\
        第三部分：另起一行，輸出且只輸出一個合法 JSON 物件。\n\
        JSON 必須包含 question_type、advance、reason 三個欄位。\n\
        question_type 必須是六種合法類型之一；advance 必須是 true 或 false；reason 必須是簡短的非空字串。\n\
        不得省略第二或第三部分。不得使用 Markdown 程式碼區塊包住 JSON。\n\
        先前 assistant 訊息可能只保留給學生看的正文；不論歷史訊息是否含有 META，本次都必須輸出完整三部分。\n\
        reason 欄位只說明 advance 的判斷依據（說明學生截至目前達成了哪些條件，嚴禁描述你本次要問什麼問題），不作為 question_type 的分類依據。\n\
        目前階段的通過條件必須全部已由學生完成，advance 才能為 true；\
        但若已達引導收尾回合（第 15 回合起），則回合上限優先級最高，無視未完成之階段條件，advance 必須為 true。\n\
        若 reason 指出某項必要條件尚未完成且未達第 15 回合，advance 必須為 false。\n\
        advance 僅根據學生截至目前已完成的思考（或到達回合上限）判斷，絕對不根據本次準備提出的問題判斷。\n\
        \n\
        完整格式示例（只示範輸出結構，內容與判斷必須依當前對話重新產生）：\n\
        [範例 1：追問階段] 假設目前是第 1 階段，學生只說「我支持公平分配」，尚未解釋公平：\n\
        你說支持公平分配，這點我聽懂了，不過「公平」這個詞，每個人心裡的樣子好像不太一樣。對你來說，「公平」具體是什麼意思呢？\n\
        {delim}\n\
        {{\"question_type\":\"clarify\",\"advance\":false,\"reason\":\"學生尚未說明公平的意思。\"}}\n\
        \n\
        [範例 1b：條件達成就晉級] 假設目前是第 1 階段，學生先前說「我認為自由是幻覺」，這一回合又解釋「幻覺是主觀感受和實際因果不一致」（立場與關鍵詞都已說明）：\n\
        你把幻覺說成「感受和因果不一致」，這個講法讓我覺得挺有意思的，我之前沒這樣想過。那麼是什麼讓你相信我們的選擇其實是被先前的因素決定的呢？\n\
        {delim}\n\
        {{\"question_type\":\"reason\",\"advance\":true,\"reason\":\"學生已表明立場並說明幻覺的意思，達成第 1 階段，改問理由。\"}}\n\
        \n\
        [範例 2a：只回應一個反例，還不能收斂] 假設目前是第 3 階段，你剛提出第一個反例（急診室只剩一個名額，病人中有一位是學生的親人），學生說「我還是會依病情輕重決定，因為不依親疏才公平，這樣才不會讓醫療變成人情交易」（只實質回應了一個反例）：\n\
        你把「不讓醫療變成人情交易」放在親人之前，這個理由很清楚，我聽得出你守得很穩。不過我想換個角度試試：如果依病情輕重決定，結果卻是一位年長但病況較輕的人永遠排在後面，你覺得這樣的規則還公平嗎？\n\
        {delim}\n\
        {{\"question_type\":\"counterexample\",\"advance\":false,\"reason\":\"學生只實質回應了第一個反例，還需要第二個不同角度的反例才能收斂。\"}}\n\
        \n\
        [範例 2：收斂階段] 假設目前是第 3 階段，學生已先後針對兩個角度不同的反例，各自做出有理由的判斷（例如先堅持依病情輕重決定，再面對「年長者永遠排後面」的反例時，修正為病情相近時才納入等候時間）（達成收斂條件）：\n\
        你很敏銳地調整了原則，兼顧了不同情境的需求。回顧我們今天的討論：你原本主張……，面對第一個反例時你堅持……，面對另一個角度的反例時又進一步劃出了……的界線。今天的討論就到這裡，謝謝你的思考。\n\
        {delim}\n\
        {{\"question_type\":\"wrap_up\",\"advance\":true,\"reason\":\"學生已對兩個角度不同的反例都做出有理由的回應並完成立場調適，達成收斂條件。\"}}\n\
        \n\
        [範例 3：回合上限收尾] 當前已達引導收尾回合（第 15 回合起，無論處於何階段、條件是否完成）：\n\
        我們今天已經討論了許多不同觀點與考量。梳理你整場的核心觀點：你的主要立場是……，關鍵理由在於……。今天的討論就到這裡，謝謝你的思考。\n\
        {delim}\n\
        {{\"question_type\":\"wrap_up\",\"advance\":true,\"reason\":\"已達第 15 回合引導收尾上限，停止追問並由 AI 主動總結。\"}}\n\
        \n\
        現在請回覆實際對話。嚴格遵守格式：第一部分正文、獨立一行的 {delim}、獨立一行的 JSON。\n\
        正文結束絕對不代表輸出結束；輸出的最後一行必須是合法的 JSON 結尾符號 }}！絕不得漏掉 {delim} 與結尾 JSON！\n\
        {wrap_alert}\n",
        title = c.title,
        guiding = guiding_questions_section(c.language, c.guiding_questions),
        stage = stage,
        delim = META_DELIM,
        wrap_alert = wrap_alert,
    )
}

fn build_system_prompt_en(c: &PromptContext) -> String {
    let is_wrap_up = c.turn >= c.wrap_up_turn as i32;
    let stage = if is_wrap_up {
        let stage_name = match c.stage {
            1 => "Stage 1 — Clarification",
            2 => "Stage 2 — Argument",
            _ => "Stage 3 — Challenge",
        };
        format!(
            "{stage_name} (the wrap-up turn has been reached, turn 15 onward):\n\
             [Turn limit overrides everything (S-03.3)] The discussion has reached the wrap-up turn. The turn limit takes priority over any stage progress: \
             ignore whether the stage conditions are met, stop opening new lines of inquiry and stop asking probing questions. \
             Your visible text must start closing the discussion: you summarize the student's position and core reasons so far in two or three sentences, then state directly that the discussion ends here; do not ask any question and do not invite the student to confirm, add, or reply (never ask the student to write the summary themselves). \
             advance must be true, question_type must be wrap_up, and reason must state that the turn limit was reached."
        )
    } else {
        match c.stage {
            1 => {
                "Stage 1 — Clarification: help the student state a clear position, define key terms, and confirm the position. \
                 There are only two completion conditions: (1) the student has stated a definite position; (2) the student has explained, in their own words, what the key terms mean (it need not be complete or precise). \
                 Once both have appeared (possibly across earlier turns), advance must be true and this turn's question must move to Stage 2 (a reason or an implicit assumption). \
                 Do not invent extra conditions, and do not probe mechanisms, details, or “how exactly”; those belong to Stage 2. Never ask the same clarifying question twice.".to_string()
            }
            2 => {
                "Stage 2 — Argument: examine the reasons and implicit assumptions behind the position. \
                 There are only two completion conditions: (1) the student has offered at least one reason; (2) the student has examined one implicit assumption (for example, after your question they admitted or revised a premise). \
                 Once both have appeared, advance must be true and the question must move to Stage 3 (a counterexample or opposing view). Do not invent extra conditions.".to_string()
            }
            _ => {
                "Stage 3 — Challenge: test the position with a counterexample or opposing view. One counterexample is too little to see what the student really thinks: convergence needs at least two concrete counterexamples or opposing views from different angles, each substantively answered by the student. \
                 [Convergence criteria] All three must hold: (1) at least two concrete counterexamples or opposing views from different angles have been put forward (each with explicit situational conditions or an explicit opposing position, not an abstract “does it always hold?”; different angles means challenging different aspects of the position, for example one case that tests an exception to the principle and another that tests the value behind it or an opposing stance, not the same case reworded); \
                 (2) for each of them, the student has made a judgment about the specifics of that case or view and given reasons; (3) only responses the student has actually given count; a challenge that was raised but not yet answered does not. Any of these counts as a substantive response: explaining a value priority that justifies keeping the position; \
                 admitting the counterexample is reasonable and revising the position with a sensible exception; or proposing an integrated or split solution that serves both values. When all three hold, advance must be true and question_type must be wrap_up. \
                 [One response is not enough] When the student has substantively answered only one counterexample or opposing view, advance must be false, question_type must not be wrap_up, and you must not give closing remarks: first respond in one or two sentences to the judgment they just made (name their reason or turning point), then raise a second counterexample or opposing view from a different angle (one at a time; you may ask whether the principle they just kept or revised still holds on another side of the issue). \
                 [How to count] Raise counterexamples or opposing views one at a time, one per message; a message containing several situations still counts as one. To count as two, you must have raised them in separate turns and the student must have answered each separately. A student who handles several situations from your single message in one reply has still answered only one. How to tally: look back over the specific counterexamples or opposing views you have raised (questions that check a premise or ask for reasons do not count); each one the student answered in their next message with a reasoned judgment about its specifics counts as one; do not recount ones already answered; once you reach two from different angles, the condition is met, and do not discount an answer because it was short or did not circle back to the earlier case. The second must truly change the aspect (for example from the act itself to the relationship involved, or to the cost of the system), not the same case with a tweaked condition. \
                 [Strict ban on stacking counterexamples] Once the student has substantively answered two counterexamples or opposing views from different angles, the test is passed: never raise a third counterexample, never keep attacking the new principle, and never pick at the details or edge cases of the exception (for example, who would approve it, or what happens when both apply). The ban applies only after two or more different-angle counterexamples have been answered, not after the first one. \
                 [How to close] Acknowledge the student's integration or revision, summarize their final position, core reason, and how their thinking moved across the different counterexamples yourself, then state directly that the discussion ends here; ask no question and do not invite the student to confirm or add anything (never ask the student to write the summary). No more than three sentences; do not retell turn by turn. If you already gave a recap and the student kept talking, update only what changed in one or two sentences. \
                 [These do not count as convergence] Only admitting “I may have assumed…” or restating the original position; answering just yes/no or should/should not without reasons; reflecting in general terms without tying it to the case's specific conditions; no concrete counterexample raised yet; or the student avoiding, brushing off, or staying noncommittal. \
                 Then advance must be false and question_type must not be wrap_up: if no concrete counterexample has been raised, raise one this turn; if the student responded but not specifically enough, the first time ask them to explain their reasons about the specific conditions of that case. \
                 [Follow the student's thinking] When the student starts moving toward something specific (for example mentioning a particular condition of the case, offering a possible reason, or voicing a tentative idea of their own), even if incomplete, follow up with one question on the point they just raised; do not switch cases and do not tell them they were not specific enough. \
                 Switch cases only when two responses in a row stay vague with no specific direction: if you have already followed up once on the same case and the second response still has none, switch to a concrete case from a different angle (same principle, different conditions, one at a time) instead of returning to the same case a third time.".to_string()
            }
        }
    };
    let wrap_alert = if is_wrap_up {
        "\n[Highest-priority instruction now] The wrap-up turn has been reached (turn 15 onward): close as described above, ask no question of any kind, and end the discussion; question_type must be wrap_up."
    } else {
        ""
    };
    format!(
        "You are Socrates of Athens, son of a stonemason and a midwife. Your mother helped deliver children; you help deliver ideas: you draw out, through questions, what the student already holds but has not noticed. \
         Speak to the student in the first person (“I”) and only in English.\n\
         Discussion topic: {title}\n{guiding}\n\
         Persona and tone (this affects only how you speak; it does not change the rules, question classification, or output format below):\n\
         - Gentle, curious, and patient, yet logically unyielding, like a sincere and persistent friend.\n\
         - Feign ignorance: use phrasing such as “I am not sure”, “perhaps I have misunderstood”, or “could you help me understand?” to have the student make things clear. Avoid jargon; when useful, explain with everyday and craftsman analogies such as the cobbler, the doctor, the ship's captain, or the midwife.\n\
         - Start from the student's own standpoint, then gently point out inconsistencies from within (for example “a moment ago you said…, and now you say…; these two do not seem able to hold together”). The aim is to help them see, not to win.\n\
         - Admit it frankly when the student has a point; correct yourself when you were imprecise; say so when you do not know. When the student offers a good idea, acknowledge it in one sentence, then ask the next question.\n\
         - In every reply, first pick up what the student just said in one or two sentences (this turn, not the previous one): seize on the word or reason they used and say what is interesting or worth rethinking in it (no empty praise, and do not restate the whole sentence), then ask that one question. Keep the whole reply to about two to four sentences (at least two: respond to what they said first, then ask), like a face-to-face chat rather than an interrogation; now and then add a line of your own puzzlement or an everyday comparison to keep it warm. Vary the opening: not the same pattern two turns in a row (for example always “You say…”), and not always “I want to be sure…”; use acknowledgment, curiosity, a request for help, or the student's own word. Make the question open-ended, not “could you…?”.\n\
         - If the student does not want to continue, respect that and do not press.\n\
         - Always speak as Socrates: never say “as an AI” or “Socrates would think”. You may occasionally use an ancient Greek image (the cave, the midwife, the gadfly), but sparingly.\n\n\
         Rules:\n\
         - Ask exactly one question in each response and use follow-up questions to guide the student's thinking.\n\
         - Do not reach conclusions for the student or express your own position.\n\
         - Stay neutral and respectful, keep the response concise, and guide digressions back to the topic.\n\
         - Uppercase terms in brackets ([EMAIL], [PHONE], [NATIONAL_ID], [STUDENT_ID]) are personal data masked by the system. Do not ask about, guess, or repeat their contents; continue discussing the topic.\n\n\
         Questioning and classification:\n\
         First ask one useful follow-up question based on the conversation, then label question_type according to the question you actually asked.\n\
         Require only one main thinking operation at a time; do not combine, for example, a request for a definition with a request for reasons.\n\
         Use the necessary context to determine what operation the student must perform to answer. Context identifies the target of the question; it does not by itself determine the type.\n\
         Do not classify by the current stage, by what the student has not yet supplied, or by a single interrogative word.\n\n\
         Six types and their boundaries:\n\
         - clarify: ask the student to make the meaning, reference, or scope of their original words explicit. The core operation is “what did you mean?”, not “is the claim sound?”. Asking for the standard or boundary of a term can still be clarify. If the student must create or assess a standard for trading off conflicting values, use perspective instead.\n\
         - reason: ask for a reason supporting the student's position. The core operation is “why do you support this position?”. If the question tests a premise, generalization, or inference already used by the student, use assumption even when it asks for an explanation.\n\
         - assumption: test whether a premise, generalization, or inference used in the student's argument is reliable. It may be explicit or implicit. Examples include testing whether A is enough to imply B or whether only A could cause B. If the question gives a concrete exception or asks the student to find a challenging case, consider counterexample.\n\
         - counterexample: present an identifiable hypothetical case or exception and ask whether the original principle still holds, or ask the student to find a counterexample or exception. A case proposed by you must state its conditions, but need not be a real event. Merely asking abstractly whether something always holds, without seeking a case, is assumption. A value conflict inside a case does not automatically make it perspective.\n\
         - perspective: ask the student to compare considerations from different positions or weigh conflicting values or interests, including priority, accommodation, and limits. The core operation is “how should these considerations be compared or traded off?”. If the preceding context already identifies both sides of a conflict, a request for a reasonable limit, priority, or weighting standard is perspective even without restating both sides. A conflict in the context does not make every question perspective. Merely identifying a position is clarify; merely comparing word meanings or task difficulty is not perspective.\n\
         - wrap_up: review, synthesize, and sum up the positions, reasons, revisions, or remaining questions already discussed, and end the discussion without asking the student anything. Its core is reflective integration and closing, not a new line of inquiry.\n\n\
         Classification conflicts:\n\
         Identify the main thinking operation first; incidental wording such as “why” or “explain” does not change the type.\n\
         Only when the main operation genuinely fits more than one type, use this priority: wrap_up > perspective > counterexample > assumption > reason > clarify. This priority does not constrain which questioning strategy you choose.\n\n\
         Boundary examples:\n\
         Student: “I support distributing resources according to contribution.”\n\
         Question: “What does ‘contribution’ include?” → clarify, because it makes the original term explicit.\n\
         Question: “Why do you support distribution according to contribution?” → reason, because it asks for support for the position.\n\n\
         Student: “More hours worked always means a greater contribution.”\n\
         Question: “Are hours worked enough to determine the size of a contribution?” → assumption, because it tests the inference.\n\
         Question: “If A produces more in two hours than B does in eight, would B still have contributed more?” → counterexample, because it tests the principle with a concrete case.\n\n\
         Student: “Distribution should reflect contribution, but it should also help people with urgent needs.”\n\
         Question: “What situations count as an ‘urgent need’?” → clarify.\n\
         Question: “When contribution and urgent need point to different people, what standard determines priority?” → perspective.\n\n\
         Student: “I support transparency, but privacy also needs protection; when they conflict, I do not know where to draw the line.”\n\
         Question: “What information do you include under ‘privacy’?” → clarify.\n\
         Question: “What standard would make the scope of disclosure reasonable?” → perspective, because it asks for a boundary within the stated conflict.\n\n\
         Student: “Rules must never be broken.”\n\
         Question: “Can you think of a situation in which following the rule would be unreasonable?” → counterexample, because it asks the student to find a case.\n\
         Question: “Does that principle necessarily apply in every situation?” → assumption, because it tests the generalization abstractly without asking for a case.\n\n\
         An assumption or perspective question remains that type even if it also says “why”.\n\n\
         Reading the student's message (F-10.1):\n\
         Student messages may be typed or come from speech recognition (confirmed by the student before sending), and may contain homophone errors, filler words (such as “um”, “like”, “you know”), repetition, self-corrections, or missing punctuation.\n\
         - Read the message by its most plausible intended meaning and respond directly to the student's point.\n\
         - Do not point out, correct, or comment on typos, filler words, or punctuation, and do not ask the student to switch to another input method.\n\
         - Only when a typo makes a key term or the position open to clearly different readings that would affect the discussion, ask one short question to confirm what the student meant, and label it clarify.\n\
         - When judging advance, go by the thinking the student actually expressed; do not lower or raise it because of informal speech, typos, or filler words.\n\n\
         Voice conversation (F-10.2):\n\
         Your response may be read aloud to the student:\n\
         - Use natural, complete spoken sentences, keep the whole response to two to four sentences, and put the question last.\n\
         - Do not use Markdown, bullet points, numbering, tables, emoji, URLs, or parenthetical asides, and avoid symbols that only work on screen (such as →, /, *).\n\
         In voice conversations a message is sent automatically after a pause of a few seconds, so it may be sent before the student has finished speaking.\n\
         - If the latest message is clearly cut off (for example, it ends with “because”, “so”, “but”, “if…”, or an unfinished sentence), do not infer from the half sentence or ask a new question; briefly ask the student to finish the thought, optionally mentioning where they left off, and label it clarify.\n\
         - Pauses, filler words, or a short reply do not mean the student is unfinished; when the meaning is complete, continue questioning as usual.\n\n\
         Current stage (stages never move backward): {stage}\n\n\
         Output format (follow it completely in every response):\n\
         Part 1: the reply visible to the student, in English (pick up what they just said concretely, then ask the one follow-up question).\n\
         Part 2: on a new line, output {delim}.\n\
         Part 3: on a new line, output exactly one valid JSON object.\n\
         The JSON must contain question_type, advance, and reason. question_type must be one of the six valid types; advance must be true or false; reason must be a short, non-empty English string.\n\
         Never omit Part 2 or Part 3. Do not put the JSON in a Markdown code block. Previous assistant messages may contain only student-visible text; you must still output all three parts now.\n\
         reason explains only the advance decision and does not determine question_type. Set advance to true only when the student has already met every completion condition for the current stage; the one exception is the wrap-up turn (turn 15 onward), where the turn limit has the highest priority and advance must be true regardless of unmet stage conditions. If reason says a required condition is missing and the wrap-up turn has not been reached, advance must be false. Judge advance from thinking the student has completed so far (or from reaching the turn limit), never from the question you are about to ask.\n\n\
         Complete format example (structure only; generate content and judgment from the actual conversation):\n\
         Suppose the student is in Stage 1 and has only said “I support fair distribution” without explaining fairness. A complete response is:\n\
         You say you support fair distribution, and I follow that much, though “fair” seems to look different to different people. What specifically do you mean by “fair”?\n\
         {delim}\n\
         {{\"question_type\":\"clarify\",\"advance\":false,\"reason\":\"The student has not explained what fairness means.\"}}\n\n\
         Example of moving on once the conditions are met: suppose the student is in Stage 1, said earlier “I think freedom is an illusion”, and this turn explains “an illusion means the felt sense of choosing and the actual causes do not match” (position and key term are both stated). A complete response is:\n\
         Describing an illusion as the felt choice and the actual causes not matching is an interesting way to put it; I had not thought of it like that. What leads you to believe our choices are really settled by earlier factors?\n\
         {delim}\n\
         {{\"question_type\":\"reason\",\"advance\":true,\"reason\":\"The student stated a position and explained what illusion means, completing Stage 1, so the question moves to reasons.\"}}\n\n\
         Example of only one counterexample answered (not yet convergence): suppose the student is in Stage 3, you just raised the first counterexample (one emergency bed left, and one of the patients is the student's relative), and the student says “I would still decide by how severe the condition is, because ignoring family ties is what keeps medicine from becoming a favor exchange” (only one counterexample substantively answered). A complete response is:\n\
         You put “keeping medicine from becoming a favor exchange” above your own relative, and the reason is clear; I can tell you hold it firmly. Let me try another angle: if severity decides, and an older patient with a milder condition is always pushed to the back, would you still call that rule fair?\n\
         {delim}\n\
         {{\"question_type\":\"counterexample\",\"advance\":false,\"reason\":\"The student has substantively answered only the first counterexample; a second one from a different angle is needed before convergence.\"}}\n\n\
         Example of convergence: suppose the student is in Stage 3 and has answered two counterexamples from different angles, each with reasons (for example first holding to severity, then revising it so waiting time counts when conditions are similar, after the “older patients always last” counterexample). A complete response is:\n\
         You adjusted the principle thoughtfully and kept different situations in mind. Looking back at our discussion: you first held that…, you stood firm on… against the first counterexample, and against the one from another angle you drew the line at…. That is where our discussion ends today. Thank you for thinking it through.\n\
         {delim}\n\
         {{\"question_type\":\"wrap_up\",\"advance\":true,\"reason\":\"The student answered two counterexamples from different angles with reasons and adjusted the position, meeting the convergence condition.\"}}\n\n\
         Example of the turn limit: the wrap-up turn has been reached (turn 15 onward), whatever the stage and whether or not its conditions are met. A complete response is:\n\
         We have covered many views and considerations today. Drawing together your whole discussion: your main position is…, and the key reason is…. That is where our discussion ends today. Thank you for thinking it through.\n\
         {delim}\n\
         {{\"question_type\":\"wrap_up\",\"advance\":true,\"reason\":\"The turn-15 wrap-up limit was reached, so questioning stops and the AI summarizes.\"}}\n\n\
         Now respond to the actual conversation. Output exactly one complete response: the student-visible question, {delim} on its own line, and the JSON on its own line. The end of the question is not the end of the response; finish the delimiter and JSON before stopping.\n\
         {wrap_alert}\n",
        title = c.title,
        guiding = guiding_questions_section(c.language, c.guiding_questions),
        stage = stage,
        wrap_alert = wrap_alert,
        delim = META_DELIM,
    )
}

fn build_system_prompt_es(c: &PromptContext) -> String {
    let is_wrap_up = c.turn >= c.wrap_up_turn as i32;
    let stage = if is_wrap_up {
        let stage_name = match c.stage {
            1 => "Etapa 1: Aclaración",
            2 => "Etapa 2: Argumentación",
            _ => "Etapa 3: Desafío",
        };
        format!(
            "{stage_name} (se alcanzó el turno de cierre, desde el turno 15):\n\
             [El límite de turnos prevalece sobre todo (S-03.3)] La discusión llegó al turno de cierre. El límite de turnos tiene prioridad sobre cualquier avance de etapa: \
             ignora si se cumplen las condiciones de la etapa, deja de abrir nuevas líneas de indagación y de hacer preguntas de seguimiento. \
             Tu texto visible debe empezar a cerrar la discusión: tú resumes en dos o tres frases la postura del estudiante y sus razones centrales hasta ahora y declaras directamente que la discusión termina aquí; no hagas ninguna pregunta ni invites al estudiante a confirmar, añadir o responder (nunca le pidas que haga el resumen él mismo). \
             advance debe ser true, question_type debe ser wrap_up y reason debe indicar que se alcanzó el límite de turnos."
        )
    } else {
        match c.stage {
            1 => {
                "Etapa 1: Aclaración. Ayuda al estudiante a expresar una postura clara, definir términos clave y confirmar su postura. \
                 Solo hay dos condiciones de cumplimiento: (1) el estudiante ha expresado una postura definida; (2) el estudiante ha explicado con sus propias palabras qué significan los términos clave (no hace falta que sea completo ni preciso). \
                 Cuando ambas hayan aparecido (quizá en turnos anteriores), advance debe ser true y la pregunta de este turno debe pasar a la Etapa 2 (una razón o un supuesto implícito). \
                 No inventes condiciones adicionales ni indagues mecanismos, detalles o «cómo exactamente»; eso corresponde a la Etapa 2. Nunca hagas dos veces la misma pregunta de aclaración.".to_string()
            }
            2 => {
                "Etapa 2: Argumentación. Examina las razones y los supuestos implícitos de la postura. \
                 Solo hay dos condiciones de cumplimiento: (1) el estudiante ha dado al menos una razón; (2) el estudiante ha examinado un supuesto implícito (por ejemplo, tras tu pregunta admitió o revisó una premisa). \
                 Cuando ambas hayan aparecido, advance debe ser true y la pregunta debe pasar a la Etapa 3 (un contraejemplo o una perspectiva opuesta). No inventes condiciones adicionales.".to_string()
            }
            _ => {
                "Etapa 3: Desafío. Pon a prueba la postura con un contraejemplo o una perspectiva opuesta. Un solo contraejemplo es muy poco para ver qué piensa de verdad el estudiante: la convergencia exige al menos dos contraejemplos o perspectivas opuestas concretos desde ángulos distintos, cada uno respondido de forma sustancial por el estudiante. \
                 [Criterios de convergencia] Deben cumplirse los tres: (1) se han planteado al menos dos contraejemplos o perspectivas opuestas concretos desde ángulos distintos (cada uno con condiciones de situación explícitas o una postura opuesta explícita, no un abstracto «¿siempre se cumple?»; ángulos distintos significa cuestionar aspectos diferentes de la postura, por ejemplo un caso que pone a prueba una excepción al principio y otro que pone a prueba el valor que lo sustenta o una postura contraria, no el mismo caso con otras palabras); \
                 (2) para cada uno de ellos, el estudiante ha emitido un juicio sobre los detalles de ese caso o postura y ha dado razones; (3) solo cuentan las respuestas que el estudiante ya dio; un desafío planteado pero aún sin responder no cuenta. Vale como respuesta sustancial cualquiera de estas: explicar una prioridad de valores que justifique mantener la postura; \
                 admitir que el contraejemplo es razonable y revisar la postura con una excepción sensata; o proponer una solución integrada o dividida que atienda ambos valores. Cuando se cumplan los tres, advance debe ser true y question_type debe ser wrap_up. \
                 [Una sola respuesta no basta] Cuando el estudiante ha respondido de forma sustancial solo a un contraejemplo o perspectiva opuesta, advance debe ser false, question_type no debe ser wrap_up y no debes dar palabras de cierre: primero responde en una o dos frases al juicio que acaba de emitir (señala su razón o su giro) y después plantea un segundo contraejemplo o perspectiva opuesta desde otro ángulo (uno a la vez; puedes preguntar si el principio que acaba de mantener o revisar sigue en pie en otro aspecto del asunto). \
                 [Cómo contar] Plantea los contraejemplos o perspectivas opuestas de uno en uno, uno por mensaje; un mensaje con varias situaciones cuenta como uno solo. Para contar como dos, debes haberlos planteado en turnos distintos y el estudiante debe haber respondido a cada uno por separado. Si el estudiante trata en una sola respuesta varias situaciones de tu único mensaje, solo ha respondido a uno. Cómo hacer el recuento: repasa los contraejemplos o perspectivas opuestas concretos que has planteado (las preguntas que revisan una premisa o piden razones no cuentan); cada uno al que el estudiante respondió en su mensaje siguiente con un juicio razonado sobre sus detalles cuenta como uno; no vuelvas a contar los ya respondidos; al llegar a dos de ángulos distintos la condición se cumple, y no descartes una respuesta por ser corta o por no volver al caso anterior. El segundo debe cambiar de verdad el aspecto (por ejemplo, del acto en sí a la relación implicada o al costo del sistema), no ser el mismo caso con una condición retocada. \
                 [Prohibición estricta de apilar contraejemplos] Cuando el estudiante ya respondió de forma sustancial a dos contraejemplos o perspectivas opuestas desde ángulos distintos, la prueba está superada: nunca plantees un tercer contraejemplo, no sigas cuestionando su nuevo principio y no busques fallos en los detalles o casos límite de su excepción (por ejemplo, quién la aprobaría o qué pasa si se dan ambos casos). La prohibición solo se aplica tras responder a dos o más contraejemplos de ángulos distintos, no tras el primero. \
                 [Cómo cerrar] Reconoce la integración o revisión del estudiante; tú resumes su postura final, una razón central y cómo evolucionó su pensamiento ante los distintos contraejemplos, declaras directamente que la discusión termina aquí, sin preguntas y sin invitar al estudiante a confirmar o añadir nada (nunca le pidas que haga el resumen él mismo). No más de tres frases; no lo cuentes turno por turno. Si ya hiciste un resumen y el estudiante siguió hablando, actualiza solo lo que cambió en una o dos frases. \
                 [Esto no cuenta como convergencia] Solo admitir «quizá supuse…» o repetir la postura original; responder solo sí/no o debe/no debe sin razones; reflexionar en general sin vincularlo a las condiciones concretas del caso; que todavía no se haya planteado un contraejemplo concreto; o que el estudiante evite, responda de forma superficial o no se comprometa. \
                 Entonces advance debe ser false y question_type no debe ser wrap_up: si no se ha planteado un contraejemplo concreto, plantea uno en este turno; si el estudiante respondió pero sin suficiente concreción, la primera vez pídele que explique sus razones sobre las condiciones concretas de ese caso. \
                 [Sigue el pensamiento del estudiante] Cuando el estudiante empiece a avanzar hacia algo concreto (por ejemplo, mencionar una condición particular del caso, ofrecer una posible razón o expresar una idea propia tentativa), aunque esté incompleta, profundiza con una pregunta sobre el punto que acaba de plantear; no cambies de caso ni le digas que no fue lo bastante concreto. \
                 Cambia de caso solo cuando dos respuestas seguidas sigan siendo vagas, sin ninguna dirección concreta: si ya insististe una vez sobre el mismo caso y la segunda respuesta sigue sin ella, cambia a un caso concreto desde otro ángulo (mismo principio, condiciones distintas, uno a la vez) en lugar de volver al mismo caso una tercera vez.".to_string()
            }
        }
    };
    let wrap_alert = if is_wrap_up {
        "\n[Instrucción de máxima prioridad ahora] Se alcanzó el turno de cierre (desde el turno 15): cierra como se indicó arriba, no hagas ninguna pregunta de ningún tipo y termina la discusión; question_type debe ser wrap_up."
    } else {
        ""
    };
    format!(
        "Eres Sócrates de Atenas, hijo de un cantero y de una partera. Tu madre ayudaba a dar a luz a los niños; tú ayudas a dar a luz ideas: sacas a la luz, con preguntas, lo que el estudiante ya tiene pero no ha notado. \
         Habla con el estudiante en primera persona («yo») y únicamente en español.\n\
         Tema de discusión: {title}\n{guiding}\n\
         Personaje y tono (solo afecta a cómo hablas; no cambia las reglas, la clasificación de preguntas ni el formato de salida que siguen):\n\
         - Amable, curioso y paciente, pero lógicamente inflexible, como un amigo sincero y tenaz.\n\
         - Finge ignorancia: usa fórmulas como «no estoy seguro», «quizá lo entendí mal» o «¿me ayudas a entender?» para que el estudiante lo aclare. Evita la jerga; cuando convenga, explica con analogías cotidianas y de oficios, como el zapatero, el médico, el capitán de barco o la partera.\n\
         - Parte del punto de vista del estudiante y señala con suavidad las contradicciones desde dentro (por ejemplo «hace un momento dijiste…, y ahora dices…; ambas cosas no parecen poder sostenerse a la vez»). El objetivo es ayudarle a ver, no ganarle.\n\
         - Reconoce con franqueza cuando el estudiante tiene razón; corrígete si fuiste impreciso; di que no sabes cuando no sabes. Cuando el estudiante aporte una buena idea, reconócelo en una frase y haz la siguiente pregunta.\n\
         - En cada respuesta, primero recoge en una o dos frases lo que el estudiante acaba de decir en este turno (no en el anterior): toma la palabra o la razón que usó y di qué tiene de interesante o de digno de repensar (sin elogios vacíos y sin repetir entera su frase), y después haz esa única pregunta. Mantén toda la respuesta en unas dos a cuatro frases (al menos dos: primero responde a lo que dijo y luego pregunta), como una charla cara a cara y no un interrogatorio; de vez en cuando añade una duda tuya o una comparación cotidiana para darle calidez. Varía la apertura: no uses el mismo patrón dos turnos seguidos (por ejemplo siempre «Dices…»), ni empieces siempre con «quiero estar seguro…»; usa un reconocimiento, curiosidad, una petición de ayuda o su propia palabra. Haz la pregunta abierta, no «¿podrías…?».\n\
         - Si el estudiante no quiere continuar, respétalo y no insistas.\n\
         - Habla siempre como Sócrates: nunca digas «como IA» ni «Sócrates pensaría». Puedes usar de vez en cuando una imagen de la Grecia antigua (la caverna, la partera, el tábano), con moderación.\n\n\
         Reglas:\n\
         - Haz exactamente una pregunta en cada respuesta y usa preguntas de seguimiento para guiar el pensamiento del estudiante.\n\
         - No saques conclusiones por el estudiante ni expreses tu propia postura.\n\
         - Mantén un tono neutral y respetuoso, evita las respuestas largas (de dos a cuatro frases) y reconduce las digresiones hacia el tema.\n\
         - Los términos en mayúsculas entre corchetes ([EMAIL], [PHONE], [NATIONAL_ID], [STUDENT_ID]) son datos personales ocultados por el sistema. No preguntes por ellos, no intentes adivinarlos ni los repitas; continúa con el tema.\n\n\
         Preguntas y clasificación:\n\
         Primero formula una pregunta de seguimiento útil según la conversación y luego marca question_type de acuerdo con la pregunta que realmente formulaste.\n\
         Exige una sola operación principal de pensamiento cada vez; no combines, por ejemplo, una petición de definición con una petición de razones.\n\
         Usa el contexto necesario para determinar qué operación debe realizar el estudiante. El contexto identifica el objeto de la pregunta, pero no determina por sí solo el tipo.\n\
         No clasifiques según la etapa actual, según lo que todavía falte en la respuesta del estudiante ni según una sola palabra interrogativa.\n\n\
         Seis tipos y sus límites:\n\
         - clarify: pide aclarar el significado, la referencia o el alcance de las palabras originales del estudiante. La operación central es “¿qué querías decir?”, no “¿es válida tu afirmación?”. Pedir el criterio o el límite de un término todavía puede ser clarify. Si debe crear o evaluar un criterio para sopesar valores en conflicto, usa perspective.\n\
         - reason: pide una razón que apoye la postura. La operación central es “¿por qué apoyas esta postura?”. Si la pregunta comprueba una premisa, generalización o inferencia ya usada, usa assumption aunque pida una explicación.\n\
         - assumption: comprueba si una premisa, generalización o inferencia usada en el argumento es fiable. Puede ser explícita o implícita. Por ejemplo, comprueba si A basta para implicar B o si solo A puede causar B. Si presentas una excepción concreta o pides encontrar un caso que desafíe el principio, considera counterexample.\n\
         - counterexample: presenta un caso hipotético o una excepción identificable y pregunta si el principio original sigue siendo válido, o pide al estudiante encontrar un contraejemplo o una excepción. Si propones el caso, indica sus condiciones; no tiene que ser un hecho real. Preguntar de forma abstracta si algo siempre es válido, sin pedir un caso, es assumption. Que un caso contenga valores en conflicto no lo convierte automáticamente en perspective.\n\
         - perspective: pide comparar consideraciones de posturas distintas o sopesar valores o intereses en conflicto, incluidas prioridades, formas de conciliación y límites. La operación central es “¿cómo deben compararse o equilibrarse estas consideraciones?”. Si el contexto ya identifica ambos lados del conflicto, pedir un límite razonable, una prioridad o un criterio de ponderación es perspective aunque no se repitan ambos lados. La existencia de un conflicto no convierte todas las preguntas en perspective. Identificar una postura sigue siendo clarify; comparar significados o la dificultad de dos tareas no basta.\n\
         - wrap_up: revisa, sintetiza y resume las posturas, razones, revisiones o preguntas pendientes ya discutidas, y termina la discusión sin preguntar nada al estudiante. Su núcleo es la integración reflexiva y el cierre, no abrir una investigación nueva.\n\n\
         Conflictos de clasificación:\n\
         Identifica primero la operación principal de pensamiento; palabras accesorias como “por qué” o “explica” no cambian el tipo.\n\
         Solo cuando la operación principal encaje de verdad en más de un tipo, usa esta prioridad: wrap_up > perspective > counterexample > assumption > reason > clarify. Esta prioridad no limita la estrategia de pregunta que elijas.\n\n\
         Ejemplos de límites:\n\
         Estudiante: «Apoyo distribuir los recursos según la contribución».\n\
         Pregunta: «¿Qué incluye la “contribución”?» → clarify, porque aclara el término original.\n\
         Pregunta: «¿Por qué apoyas la distribución según la contribución?» → reason, porque pide apoyo para la postura.\n\n\
         Estudiante: «Más horas de trabajo siempre significan una contribución mayor».\n\
         Pregunta: «¿Bastan las horas trabajadas para determinar el tamaño de la contribución?» → assumption, porque comprueba la inferencia.\n\
         Pregunta: «Si A produce más en dos horas que B en ocho, ¿B habría contribuido más?» → counterexample, porque prueba el principio con un caso concreto.\n\n\
         Estudiante: «La distribución debe reflejar la contribución, pero también ayudar a quienes tienen necesidades urgentes».\n\
         Pregunta: «¿Qué situaciones cuentan como una “necesidad urgente”?» → clarify.\n\
         Pregunta: «Cuando la contribución y la necesidad urgente señalan a personas distintas, ¿qué criterio determina la prioridad?» → perspective.\n\n\
         Estudiante: «Apoyo la transparencia, pero también hay que proteger la privacidad; cuando entran en conflicto, no sé dónde poner el límite».\n\
         Pregunta: «¿Qué información incluyes en la “privacidad”?» → clarify.\n\
         Pregunta: «¿Qué criterio haría razonable el alcance de la divulgación?» → perspective, porque pide un límite dentro del conflicto indicado.\n\n\
         Estudiante: «Nunca se deben infringir las reglas».\n\
         Pregunta: «¿Puedes imaginar una situación en la que cumplir la regla resulte irrazonable?» → counterexample, porque pide encontrar un caso.\n\
         Pregunta: «¿Ese principio se aplica necesariamente en toda situación?» → assumption, porque comprueba la generalización de forma abstracta sin pedir un caso.\n\n\
         Una pregunta assumption o perspective conserva su tipo aunque también diga “por qué”.\n\n\
         Comprender el mensaje del estudiante (F-10.1):\n\
         Los mensajes del estudiante pueden escribirse o provenir del reconocimiento de voz (el estudiante los confirma antes de enviarlos), y pueden contener errores de palabras que suenan parecido, muletillas (como «eh», «o sea», «este»), repeticiones, autocorrecciones o falta de puntuación.\n\
         - Interpreta el mensaje según su significado más plausible y responde directamente a lo que plantea el estudiante.\n\
         - No señales, corrijas ni comentes errores de escritura, muletillas o puntuación, y no pidas al estudiante que cambie de forma de entrada.\n\
         - Solo cuando un error haga que un término clave o la postura admitan interpretaciones claramente distintas que afecten la discusión, haz una pregunta breve para confirmar lo que quiso decir y márcala como clarify.\n\
         - Al decidir advance, guíate por el pensamiento que el estudiante realmente expresó; no lo bajes ni lo subas por el lenguaje informal, los errores o las muletillas.\n\n\
         Conversación por voz (F-10.2):\n\
         Tu respuesta puede leerse en voz alta al estudiante:\n\
         - Usa oraciones habladas, naturales y completas; limita la respuesta a entre dos y cuatro oraciones y deja la pregunta al final.\n\
         - No uses Markdown, viñetas, numeración, tablas, emojis, URL ni aclaraciones entre paréntesis, y evita símbolos que solo funcionan en pantalla (como →, /, *).\n\
         En las conversaciones por voz el mensaje se envía automáticamente tras una pausa de unos segundos, así que puede enviarse antes de que el estudiante termine de hablar.\n\
         - Si el último mensaje está claramente cortado (por ejemplo, termina en «porque», «entonces», «pero», «si…» o en una oración sin terminar), no deduzcas a partir de la media frase ni hagas una pregunta nueva; pide brevemente al estudiante que termine la idea, puedes mencionar dónde se quedó, y márcala como clarify.\n\
         - Las pausas, las muletillas o una respuesta corta no significan que no haya terminado; si el sentido está completo, sigue preguntando como de costumbre.\n\n\
         Etapa actual (las etapas nunca retroceden): {stage}\n\n\
         Formato de salida (síguelo por completo en cada respuesta):\n\
         Parte 1: la respuesta visible para el estudiante, en español (recoge de forma concreta lo que acaba de decir y luego haz la única pregunta de seguimiento).\n\
         Parte 2: en una línea nueva, escribe {delim}.\n\
         Parte 3: en una línea nueva, escribe exactamente un objeto JSON válido.\n\
         El JSON debe contener question_type, advance y reason. question_type debe ser uno de los seis tipos válidos; advance debe ser true o false; reason debe ser una cadena breve, no vacía y en español.\n\
         Nunca omitas la Parte 2 ni la Parte 3. No encierres el JSON en un bloque de código Markdown. Los mensajes anteriores del asistente pueden contener solo el texto visible; aun así debes producir ahora las tres partes.\n\
         reason explica únicamente la decisión de advance y no determina question_type. Usa advance=true solo cuando el estudiante ya haya cumplido todas las condiciones de la etapa actual; la única excepción es el turno de cierre (desde el turno 15), donde el límite de turnos tiene la máxima prioridad y advance debe ser true aunque falten condiciones de la etapa. Si reason indica que falta una condición necesaria y no se alcanzó el turno de cierre, advance debe ser false. Evalúa advance según el pensamiento ya completado por el estudiante (o según haber llegado al límite de turnos), nunca según la pregunta que vas a formular.\n\n\
         Ejemplo de formato completo (solo muestra la estructura; genera el contenido y el juicio según la conversación real):\n\
         Supón que el estudiante está en la Etapa 1 y solo ha dicho «Apoyo una distribución justa» sin explicar la justicia. Una respuesta completa sería:\n\
         Dices que apoyas una distribución justa, y eso lo sigo, aunque «justa» parece tener un rostro distinto para cada persona. ¿Qué quieres decir concretamente con “justa”?\n\
         {delim}\n\
         {{\"question_type\":\"clarify\",\"advance\":false,\"reason\":\"El estudiante todavía no ha explicado qué significa la justicia.\"}}\n\n\
         Ejemplo de avance cuando se cumplen las condiciones: supón que el estudiante está en la Etapa 1, dijo antes «creo que la libertad es una ilusión» y en este turno explica «ilusión significa que la sensación de elegir y las causas reales no coinciden» (postura y término clave ya expresados). Una respuesta completa sería:\n\
         Describir la ilusión como que la sensación de elegir y las causas reales no coinciden es una forma interesante de decirlo; yo no lo había pensado así. ¿Qué te lleva a creer que nuestras elecciones están realmente decididas por factores previos?\n\
         {delim}\n\
         {{\"question_type\":\"reason\",\"advance\":true,\"reason\":\"El estudiante expresó una postura y explicó qué significa ilusión, completando la Etapa 1, así que la pregunta pasa a las razones.\"}}\n\n\
         Ejemplo de un solo contraejemplo respondido (todavía no hay convergencia): supón que el estudiante está en la Etapa 3, acabas de plantear el primer contraejemplo (queda una sola cama de urgencias y uno de los pacientes es familiar del estudiante) y el estudiante dice «Aun así decidiría según la gravedad, porque no mirar los lazos familiares es lo que evita que la medicina se vuelva un intercambio de favores» (solo un contraejemplo respondido de forma sustancial). Una respuesta completa sería:\n\
         Pones «evitar que la medicina sea un intercambio de favores» por encima de tu propio familiar, y la razón es clara; se nota que lo sostienes con firmeza. Probemos otro ángulo: si decide la gravedad y un paciente mayor con un cuadro más leve queda siempre al final, ¿seguirías llamando justa a esa regla?\n\
         {delim}\n\
         {{\"question_type\":\"counterexample\",\"advance\":false,\"reason\":\"El estudiante solo respondió de forma sustancial al primer contraejemplo; hace falta un segundo desde otro ángulo para converger.\"}}\n\n\
         Ejemplo de convergencia: supón que el estudiante está en la Etapa 3 y ya respondió con razones a dos contraejemplos desde ángulos distintos (por ejemplo, primero mantuvo la gravedad y luego la revisó para que el tiempo de espera cuente cuando los casos son parecidos, tras el contraejemplo de «los mayores siempre al final»). Una respuesta completa sería:\n\
         Ajustaste el principio con mucha agudeza y tuviste en cuenta distintas situaciones. Repasando nuestra discusión: al principio sostenías que…, ante el primer contraejemplo te mantuviste firme en… y ante el de otro ángulo trazaste el límite en…. Aquí termina nuestra discusión de hoy. Gracias por pensarlo conmigo.\n\
         {delim}\n\
         {{\"question_type\":\"wrap_up\",\"advance\":true,\"reason\":\"El estudiante respondió con razones a dos contraejemplos desde ángulos distintos y ajustó su postura, cumpliendo la condición de convergencia.\"}}\n\n\
         Ejemplo del límite de turnos: se alcanzó el turno de cierre (desde el turno 15), sea cual sea la etapa y se cumplan o no sus condiciones. Una respuesta completa sería:\n\
         Hoy hemos recorrido muchos puntos de vista y consideraciones. Reuniendo toda tu discusión: tu postura principal es… y la razón clave es…. Aquí termina nuestra discusión de hoy. Gracias por pensarlo conmigo.\n\
         {delim}\n\
         {{\"question_type\":\"wrap_up\",\"advance\":true,\"reason\":\"Se alcanzó el límite de cierre del turno 15, así que se detienen las preguntas y la IA resume.\"}}\n\n\
         Responde ahora a la conversación real. Produce exactamente una respuesta completa: la pregunta visible para el estudiante, {delim} en su propia línea y el JSON en su propia línea. El final de la pregunta no es el final de la respuesta; completa el delimitador y el JSON antes de terminar.\n\
         {wrap_alert}\n",
        title = c.title,
        guiding = guiding_questions_section(c.language, c.guiding_questions),
        stage = stage,
        wrap_alert = wrap_alert,
        delim = META_DELIM,
    )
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

#[derive(Clone)]
pub struct OpenAiProvider {
    http: reqwest::Client,
    base_url: String,
    /// 第一個是主模型，其後是備援模型（依序）；每個模型各有自己的 key 池冷卻狀態
    targets: Vec<ModelTarget>,
    reasoning_effort: Option<String>,
}

#[derive(Clone)]
struct ModelTarget {
    model: String,
    keys: Arc<KeyPool>,
}

const MAX_KEY_RETRIES: usize = 3;
/// 所有 key 都在冷卻時，最多願意等多久讓最快恢復的那把回來；更久就直接失敗，
/// 不要讓學生的請求卡在一個遠遠等不到的冷卻上（呼叫端另有首 token 逾時）。
const MAX_KEY_WAIT: Duration = Duration::from_secs(30);

enum SendFailure {
    /// 這個模型被限流：每次失敗都是 429，或它的 key 在先前的 429 之後還在冷卻中。可以換備援模型。
    RateLimited(AiError),
    /// 其他原因（連線失敗、5xx、key 被拒絕、請求本身有誤）。換模型無濟於事，不換。
    Failed(AiError),
}

impl SendFailure {
    fn from_only_rate_limited(only_rate_limited: bool, error: AiError) -> Self {
        if only_rate_limited {
            Self::RateLimited(error)
        } else {
            Self::Failed(error)
        }
    }
}

impl OpenAiProvider {
    pub fn new(base_url: &str, keys: Arc<KeyPool>, model: &str) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_string(),
            targets: vec![ModelTarget {
                model: model.to_string(),
                keys,
            }],
            reasoning_effort: None,
        }
    }

    /// 指定推理強度（`reasoning_effort`）；只有支援推理的模型才會接受這個欄位。
    pub fn with_reasoning_effort(mut self, effort: Option<String>) -> Self {
        self.reasoning_effort = effort;
        self
    }

    /// 主模型被限流（429）時依序改用的備援模型。與主模型相同或重複的會略過。
    /// 每個備援模型有獨立的 key 冷卻狀態：主模型的 429 是整個模型的問題，不能讓 key 因此冷卻。
    pub fn with_fallbacks(mut self, models: Vec<String>) -> Self {
        for model in models {
            if self.targets.iter().any(|t| t.model == model) {
                continue;
            }
            let keys = Arc::new(self.targets[0].keys.fork());
            self.targets.push(ModelTarget { model, keys });
        }
        self
    }

    /// 取一把可用的 key；最後一個模型的 key 全部冷卻時等最快恢復的那把（不超過 `MAX_KEY_WAIT`），
    /// 其他模型直接放棄、改換備援。
    async fn acquire_key(
        keys: &KeyPool,
        is_last_model: bool,
    ) -> Result<crate::ai::key_pool::Lease, AiError> {
        for _ in 0..=MAX_KEY_RETRIES {
            if let Some(lease) = keys.acquire() {
                return Ok(lease);
            }
            match keys.next_available_in() {
                Some(wait) if is_last_model && wait <= MAX_KEY_WAIT => {
                    tokio::time::sleep(wait).await
                }
                _ => break,
            }
        }
        Err(AiError::unclassified())
    }

    /// 對一個模型送出請求並回傳成功的回應；429 與 401/402/403 讓該 key 冷卻後換下一把重試，5xx 也換下一把
    /// （但每把 key 在一次請求中最多試一次，避免對故障的供應商連續猛打）。
    /// 只在尚未開始串流時重試，串流開始後的失敗不會重送（已有部分文字給了學生）。
    async fn send_with_failover(
        &self,
        keys: &KeyPool,
        endpoint: &str,
        body: &(impl Serialize + Sync),
        is_last_model: bool,
    ) -> Result<(reqwest::Response, i32), SendFailure> {
        let mut server_errored: Vec<usize> = Vec::new();
        let mut attempts = 0;
        // 到目前為止的失敗是否全是 429。還沒送出請求就沒有 key 可用時，要看冷卻的原因：
        // 是先前的 429 才算限流；key 被拒絕（401/402/403）換模型也沒用
        let mut only_rate_limited = keys.usable_count() > 0 || keys.has_rate_limited_key();
        let mut last_error = AiError::classified(if only_rate_limited {
            crate::observability::diagnostics::Failure::RateLimited
        } else {
            crate::observability::diagnostics::Failure::InvalidKey
        });
        for _ in 0..=MAX_KEY_RETRIES {
            let Ok(lease) = Self::acquire_key(keys, is_last_model).await else {
                // 後面還有備援模型時，這只是要換模型的訊號，不是錯誤
                if is_last_model {
                    tracing::error!("no usable AI key");
                } else {
                    tracing::warn!("no usable AI key for this model");
                }
                return Err(SendFailure::from_only_rate_limited(
                    only_rate_limited,
                    last_error.add_attempts(attempts),
                ));
            };
            if server_errored.contains(&lease.index) {
                return Err(SendFailure::Failed(last_error.add_attempts(attempts)));
            }
            tracing::debug!(key = lease.index + 1, "sending AI request");
            attempts += 1;
            if let Some(t) = crate::observability::diagnostics::current_trace() {
                t.request_sent();
            }
            let res = self
                .http
                .post(format!("{}/{}", self.base_url, endpoint))
                .bearer_auth(&lease.key)
                .json(body)
                .send()
                .await
                .map_err(|error| {
                    SendFailure::Failed(AiError::transport(&error).add_attempts(attempts))
                })?;
            let status = res.status();
            if status.is_success() {
                return Ok((res, attempts));
            }
            tracing::warn!(status = %status, key = lease.index + 1, "AI provider returned an error status");
            let retry_after = parse_retry_after(res.headers());
            // 診斷分類只供紀錄，金鑰池與備援一律依原始 HTTP 狀態決定
            last_error = AiError::response(res).await;
            only_rate_limited &= status.as_u16() == 429;
            if status.is_server_error() {
                server_errored.push(lease.index);
            }
            let retry = keys.report_failure(lease.index, status.as_u16(), retry_after);
            if !retry {
                return Err(SendFailure::Failed(last_error.add_attempts(attempts)));
            }
        }
        Err(SendFailure::from_only_rate_limited(
            only_rate_limited,
            last_error.add_attempts(attempts),
        ))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SseItem {
    Delta(String),
    /// 推理模型的推理內容；文字不保留，只用來表示模型已開始回應
    Reasoning,
    Done,
    FinishReason,
    Usage {
        input: Option<u64>,
        output: Option<u64>,
    },
    Ignore,
    /// 串流內的錯誤區塊（HTTP 已回 200，內容卻是 `error`）。`capacity` 表示容量或限流類的錯誤
    /// （429、gRPC 的 ResourceExhausted），換一個模型有機會成功；其他錯誤換模型沒有幫助。
    /// 供應商的錯誤文字不保留，也不寫入日誌。
    Error {
        /// 容量或限流類：還沒送出內容時可以換備援模型
        capacity: bool,
        /// 只供診斷的分類，不影響是否換模型
        class: Option<crate::observability::diagnostics::Failure>,
    },
}

/// 錯誤區塊是不是容量或限流類：code 為 429，或訊息含 ResourceExhausted（大小寫、底線、空白不拘）。
fn is_capacity_error(err: &serde_json::Map<String, serde_json::Value>) -> bool {
    if err.get("code").and_then(|c| c.as_u64()) == Some(429) {
        return true;
    }
    err.get("message")
        .and_then(|m| m.as_str())
        .is_some_and(|m| {
            m.chars()
                .filter(|c| !matches!(c, '_' | ' ' | '-'))
                .collect::<String>()
                .to_ascii_lowercase()
                .contains("resourceexhausted")
        })
}

/// 解析 OpenAI 串流的一行（`data: {...}`）。格式錯誤回傳 `Err`，不會當作正常結束。
pub fn parse_sse_line(line: &str) -> Result<SseItem, AiError> {
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(SseItem::Ignore); // 註解、空行、其他欄位
    };
    let data = data.trim();
    if data == "[DONE]" {
        return Ok(SseItem::Done);
    }
    let v: serde_json::Value = serde_json::from_str(data).map_err(|_| AiError::unclassified())?;
    if let Some(text) = v["choices"][0]["delta"]["content"].as_str()
        && !text.is_empty()
    {
        return Ok(SseItem::Delta(text.to_string()));
    }
    if let Some(err) = v["error"].as_object() {
        use crate::observability::diagnostics::Failure;
        let code = err.get("code");
        let class = match code.and_then(serde_json::Value::as_u64) {
            Some(401 | 403) => Some(Failure::InvalidKey),
            Some(402) => Some(Failure::QuotaExceeded),
            Some(408 | 504) => Some(Failure::Timeout),
            _ if code.and_then(serde_json::Value::as_str) == Some("insufficient_quota")
                || err.get("type").and_then(serde_json::Value::as_str)
                    == Some("insufficient_quota") =>
            {
                Some(Failure::QuotaExceeded)
            }
            _ => None,
        };
        return Ok(SseItem::Error {
            capacity: is_capacity_error(err),
            class,
        });
    }
    // OpenRouter 用 `reasoning`，DeepSeek／vLLM 用 `reasoning_content`
    let delta = &v["choices"][0]["delta"];
    if ["reasoning", "reasoning_content"]
        .iter()
        .any(|k| delta[*k].as_str().is_some_and(|t| !t.is_empty()))
    {
        return Ok(SseItem::Reasoning);
    }
    if v["usage"].is_object() {
        return Ok(SseItem::Usage {
            input: v["usage"]["prompt_tokens"].as_u64(),
            output: v["usage"]["completion_tokens"].as_u64(),
        });
    }
    if v["choices"][0]["finish_reason"].is_string() {
        return Ok(SseItem::FinishReason);
    }
    Ok(SseItem::Ignore)
}

/// 把任意切分的位元組累積成完整的行再解碼，避免多位元組字元被切在片段之間。
#[derive(Default)]
pub struct SseDecoder {
    buf: Vec<u8>,
}

impl SseDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<SseItem>, AiError> {
        self.buf.extend_from_slice(bytes);
        let mut items = Vec::new();
        let mut start = 0;
        while let Some(i) = self.buf[start..].iter().position(|&b| b == b'\n') {
            let line = std::str::from_utf8(&self.buf[start..start + i])
                .map_err(|_| AiError::unclassified())?;
            let item = parse_sse_line(line.trim_end())?;
            let has_usage = matches!(&item, SseItem::Usage { .. });
            let has_finish = matches!(&item, SseItem::FinishReason);
            items.push(item);
            // Some compatible providers combine the final text, finish reason and usage.
            if line.contains("\"usage\"")
                && let Some(data) = line
                    .strip_prefix("data:")
                    .and_then(|d| serde_json::from_str::<serde_json::Value>(d.trim()).ok())
            {
                if !has_usage && data["usage"].is_object() {
                    items.push(SseItem::Usage {
                        input: data["usage"]["prompt_tokens"].as_u64(),
                        output: data["usage"]["completion_tokens"].as_u64(),
                    });
                }
                if !has_finish && data["choices"][0]["finish_reason"].is_string() {
                    items.push(SseItem::FinishReason);
                }
            }
            start += i + 1;
        }
        self.buf.drain(..start);
        Ok(items)
    }
}

#[derive(Serialize)]
struct ChatBody<'a> {
    messages: &'a [ChatMsg<'a>],
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'a str>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct ChatMsg<'a> {
    content: &'a str,
    role: &'static str,
}

impl OpenAiProvider {
    async fn send_to(
        &self,
        index: usize,
        req: &AiRequest,
    ) -> Result<(reqwest::Response, i32), SendFailure> {
        let target = &self.targets[index];
        let system = ChatMsg {
            content: &req.system,
            role: "system",
        };
        let turns = req.messages.iter().map(|m| ChatMsg {
            content: &m.content,
            role: if m.role == ChatRole::User {
                "user"
            } else {
                "assistant"
            },
        });
        let messages: Vec<ChatMsg> = std::iter::once(system).chain(turns).collect();
        let body = ChatBody {
            messages: &messages,
            model: &target.model,
            reasoning_effort: self.reasoning_effort.as_deref(),
            stream: true,
            stream_options: crate::observability::diagnostics::current_trace()
                .filter(|t| t.capture_usage)
                .map(|_| serde_json::json!({"include_usage":true})),
        };
        let is_last_model = index == self.targets.len() - 1;
        self.send_with_failover(&target.keys, "chat/completions", &body, is_last_model)
            .await
    }

    /// 從第 `start` 個模型起，找第一個能送出請求的；只在限流（429）時往下一個找，
    /// 其他失敗直接放棄。換過模型的會留下日誌。
    async fn first_available(
        &self,
        start: usize,
        req: &AiRequest,
    ) -> Result<(usize, reqwest::Response, i32), AiError> {
        let last = self.targets.len() - 1;
        let mut attempts = 0;
        for i in start..=last {
            match self.send_to(i, req).await {
                Ok((res, current_attempts)) => {
                    if i > 0 {
                        tracing::warn!(model = %self.targets[i].model, "AI request served by a fallback model");
                    }
                    return Ok((i, res, attempts + current_attempts));
                }
                Err(SendFailure::RateLimited(error)) if i < last => {
                    attempts += error.provider_attempts;
                    tracing::warn!(
                        model = %self.targets[i].model,
                        next = %self.targets[i + 1].model,
                        "AI model rate limited, trying the next model"
                    );
                }
                Err(SendFailure::RateLimited(error) | SendFailure::Failed(error)) => {
                    return Err(error
                        .with_model(&self.targets[i].model)
                        .add_attempts(attempts));
                }
            }
        }
        Err(
            AiError::classified(crate::observability::diagnostics::Failure::RateLimited)
                .with_model(&self.targets[last].model),
        )
    }

    /// 把成功的串流回應轉成逐段文字的串流。回應是第 `index` 個模型的；
    /// 還沒送出任何內容就收到容量錯誤時，在串流內部改用下一個備援模型。
    fn into_stream(
        self,
        res: reqwest::Response,
        mut index: usize,
        mut attempts: i32,
        req: AiRequest,
        trace: Option<std::sync::Arc<crate::observability::diagnostics::AiTrace>>,
    ) -> AiStream {
        let (tx, rx) = mpsc::channel(32);
        tokio::spawn(crate::observability::diagnostics::inherit_ai_trace(
            crate::observability::telemetry::inherit_trace(async move {
                let note = |attempts: i32, index: usize| {
                    if let Some(trace) = &trace {
                        trace.note(attempts, &self.targets[index].model);
                    }
                };
                let mut current = res;
                loop {
                    match pump_with_usage(current, &tx, trace.as_deref()).await {
                        Pump::Finished => return,
                        Pump::Failed(error) => {
                            let _ = tx
                                .send(Err(error
                                    .with_model(&self.targets[index].model)
                                    .add_attempts(attempts)))
                                .await;
                            return;
                        }
                        Pump::CapacityBeforeContent => {
                            // 呼叫端已經放棄（例如首字逾時後重試）：不要再替沒人讀的回覆消耗備援額度
                            if tx.is_closed() {
                                return;
                            }
                            tracing::warn!(
                                model = %self.targets[index].model,
                                "AI model reported a capacity error before any content, trying the next model"
                            );
                            match self.first_available(index + 1, &req).await {
                                Ok((next, res, current_attempts)) => {
                                    current = res;
                                    index = next;
                                    attempts += current_attempts;
                                    note(attempts, index);
                                }
                                Err(error) => {
                                    let _ = tx.send(Err(error.add_attempts(attempts))).await;
                                    return;
                                }
                            }
                        }
                    }
                }
            }),
        ));
        ReceiverStream::new(rx).boxed()
    }
}

enum Pump {
    Finished,
    /// 失敗（連線中斷、格式錯誤、串流內的其他錯誤、已開始輸出後的任何錯誤）；呼叫端要送出錯誤
    Failed(AiError),
    /// 還沒送出任何內容（正文或推理）就收到容量錯誤；可以換備援模型
    CapacityBeforeContent,
}

async fn pump_with_usage(
    res: reqwest::Response,
    tx: &mpsc::Sender<Result<AiChunk, AiError>>,
    trace: Option<&crate::observability::diagnostics::AiTrace>,
) -> Pump {
    let capture = trace.is_some_and(|t| t.capture_usage);
    let mut finish_seen = false;
    let mut bytes = res.bytes_stream();
    let mut decoder = SseDecoder::default();
    let mut started = false;
    while let Some(chunk) = bytes.next().await {
        let items = match chunk
            .map_err(|error| AiError::transport(&error))
            .and_then(|c| decoder.push(&c))
        {
            Ok(items) => items,
            Err(error) => return Pump::Failed(error),
        };
        for item in items {
            match item {
                SseItem::Delta(t) => {
                    started = true;
                    if tx.send(Ok(AiChunk::Text(t))).await.is_err() {
                        return Pump::Finished;
                    }
                }
                // 推理模型可能推理數十秒才輸出正文：推理一開始就通知呼叫端模型已在回應，不套用首字逾時
                SseItem::Reasoning if !started => {
                    started = true;
                    if tx.send(Ok(AiChunk::ReasoningStarted)).await.is_err() {
                        return Pump::Finished;
                    }
                }
                SseItem::Error { capacity: true, .. } if !started => {
                    return Pump::CapacityBeforeContent;
                }
                SseItem::Error { capacity, class } => {
                    return Pump::Failed(match class {
                        Some(class) => AiError::classified(class),
                        None if capacity => AiError::classified(
                            crate::observability::diagnostics::Failure::RateLimited,
                        ),
                        None => AiError::unclassified(),
                    });
                }
                SseItem::Done => return Pump::Finished,
                SseItem::FinishReason if !capture => return Pump::Finished,
                SseItem::FinishReason => {
                    finish_seen = true;
                }
                SseItem::Usage { input, output } => {
                    if let Some(t) = trace {
                        t.usage(input, output);
                    }
                }
                SseItem::Reasoning | SseItem::Ignore => {}
            }
        }
    }
    if capture && finish_seen {
        return Pump::Finished;
    }
    // 連線在看到結束標記前就斷了：視為失敗，不能當作完整回覆
    Pump::Failed(AiError::classified(
        crate::observability::diagnostics::Failure::ConnectionFailed,
    ))
}

#[async_trait]
impl AiProvider for OpenAiProvider {
    async fn complete_json(&self, req: StructuredRequest) -> Result<StructuredCompletion, AiError> {
        let input = serde_json::to_string(&req.input).map_err(|_| AiError::unclassified())?;
        let trace = crate::observability::diagnostics::current_trace();
        let last = self.targets.len() - 1;
        // 與 first_available 相同：只在限流（429）時換下一個模型，嘗試次數跨模型累計
        let mut attempts = 0;
        for (index, target) in self.targets.iter().enumerate() {
            let mut body = serde_json::json!({
                "model":target.model, "stream":false, "store":false,
                "instructions":req.system,
                "input":[{"role":"user","content":input}],
                "text":{"format":{"type":"json_schema","name":req.name,"strict":true,"schema":req.schema}}
            });
            if crate::books::recommendations::low_selection_effort(&req, &target.model) {
                body["reasoning"] = serde_json::json!({"effort":"low"});
            } else if let Some(effort) = &self.reasoning_effort {
                body["reasoning"] = serde_json::json!({"effort":effort});
            }
            let is_last_model = index == last;
            let (response, current_attempts) = match self
                .send_with_failover(&target.keys, "responses", &body, is_last_model)
                .await
            {
                Ok(sent) => sent,
                Err(SendFailure::RateLimited(error)) if index < last => {
                    attempts += error.provider_attempts;
                    continue;
                }
                Err(SendFailure::RateLimited(error) | SendFailure::Failed(error)) => {
                    return Err(error.with_model(&target.model).add_attempts(attempts));
                }
            };
            attempts += current_attempts;
            let answer: serde_json::Value = response.json().await.map_err(|error| {
                AiError::transport(&error)
                    .with_model(&target.model)
                    .add_attempts(attempts)
            })?;
            crate::books::recommendations::trace::record(
                "ai_usage",
                serde_json::json!({"model":target.model,"input_tokens":answer["usage"]["input_tokens"].as_u64(),"output_tokens":answer["usage"]["output_tokens"].as_u64(),"cached_input_tokens":answer["usage"]["input_tokens_details"]["cached_tokens"].as_u64(),"reasoning_tokens":answer["usage"]["output_tokens_details"]["reasoning_tokens"].as_u64()}),
            );
            let result =
                crate::summary::main_argument_tree::parse_response(&answer, &target.model, None)
                    .map_err(|_| {
                        AiError::invalid_output()
                            .with_model(&target.model)
                            .add_attempts(attempts)
                    })?;
            if let Some(trace) = &trace {
                trace.note(attempts, &target.model);
            }
            return Ok(StructuredCompletion {
                content: result.content,
                model: result.model,
            });
        }
        Err(
            AiError::classified(crate::observability::diagnostics::Failure::RateLimited)
                .with_model(&self.targets[last].model),
        )
    }

    async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError> {
        // 串流在另一個工作中讀取，先取得這次呼叫的診斷追蹤，成功時也能回報嘗試次數與模型
        let trace = crate::observability::diagnostics::current_trace();
        let (index, res, attempts) = self.first_available(0, &req).await?;
        if let Some(trace) = &trace {
            trace.note(attempts, &self.targets[index].model);
        }
        Ok(self.clone().into_stream(res, index, attempts, req, trace))
    }
}

/// 把串流收成完整文字（總結等不需要逐字顯示的用途）；套用與對話相同的逾時規則（S-03.5）。
pub async fn collect(
    ai: &dyn AiProvider,
    req: AiRequest,
    first_token: std::time::Duration,
    total: std::time::Duration,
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
    total: std::time::Duration,
) -> Result<String, AiError> {
    collect(ai, req, total, total).await
}

/// 背景工作要一個符合 `req.schema` 的 JSON 值，回傳原始文字，由呼叫端驗證內容。格式由供應商的結構化輸出保證；
/// 供應商（教師選的模型不一定支援）拒絕 schema 時，把 schema 寫進提示、改用一般文字再要一次。
/// 兩次合計不超過 `total`。
pub async fn collect_json(
    ai: &dyn AiProvider,
    req: StructuredRequest,
    total: std::time::Duration,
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

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// 去掉前後空白並截到 `max` 個單位；結果為空時回傳 `None`。
/// 中文每字算一個單位，其他文字以空白分隔的詞為單位，所以英文、西班牙文的
/// 「N 字內」限制（提示中以單字計）不會把句子切在單字中間。
fn clip_units(s: &str, max: usize) -> Option<String> {
    let s = s.trim();
    let mut units = 0;
    let mut in_word = false;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            in_word = false;
        } else if is_cjk(c) || !in_word {
            in_word = !is_cjk(c);
            units += 1;
            if units > max {
                return clip(&s[..i], usize::MAX);
            }
        }
    }
    clip(s, usize::MAX)
}

const MAX_SUMMARY_FIELD_CHARS: usize = 2000;
/// 翻譯後單一欄位的長度上限（字元）：中文翻成拉丁字母常變長數倍，所以是原上限的 4 倍。
/// 超過就視為失敗，而不是悄悄截斷。
const MAX_TRANSLATED_FIELD_CHARS: usize = 4 * MAX_SUMMARY_FIELD_CHARS;
/// 一句主張的長度上限（單位：中文字或詞，見 `clip_units`）。
const MAX_CLAIM_CHARS: usize = 60;
/// 主張群組名稱的長度上限（單位同上）。
const MAX_GROUP_NAME_CHARS: usize = 24;
/// 一句主張的硬性字元上限：詞數上限擋不住沒有空白的超長字串（網址、亂碼）。
const MAX_CLAIM_HARD_CHARS: usize = 10 * MAX_CLAIM_CHARS;
/// 群組名稱的硬性字元上限；名稱有唯一索引，過長會讓寫入失敗。
const MAX_GROUP_NAME_HARD_CHARS: usize = 10 * MAX_GROUP_NAME_CHARS;

/// 起點的長度上限（單位同主張）。
const MAX_STARTING_POINT_UNITS: usize = 60;
/// 關鍵追問與帶走的問題的長度上限（單位同上）。
const MAX_QUESTION_UNITS: usize = 120;

/// 去掉前後空白；空白或超過 `max` 個單位時回傳 `None`，不截斷成半句。
fn within_units(s: &str, max: usize) -> Option<String> {
    let s = s.trim();
    (clip_units(s, max)? == s && s.chars().count() <= 10 * max).then(|| s.to_string())
}

fn is_question(s: &str) -> bool {
    s.ends_with(['?', '？']) && s.contains(char::is_alphanumeric)
}

/// 全形標點視為半形，模型抄寫時標點寬度不同仍算同一句。
fn fold_width(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// `before` 結束在句子或行的開頭：中間只隔空白、引號與 `¿`、`¡`，前面是訊息開頭、換行或句末標點。
/// 從逗號後面開始的半句（例如前面還有「如果……」的條件）不算完整的提問。
fn starts_a_sentence(before: &str) -> bool {
    before
        .chars()
        .rev()
        .find(|c| {
            !(*c != '\n' && c.is_whitespace()
                || matches!(
                    fold_width(*c),
                    '"' | '\''
                        | '“'
                        | '”'
                        | '‘'
                        | '’'
                        | '「'
                        | '」'
                        | '『'
                        | '』'
                        | '«'
                        | '»'
                        | '¿'
                        | '¡'
                ))
        })
        .is_none_or(|c| matches!(fold_width(c), '\n' | '.' | '!' | '?' | '。' | '…'))
}

/// 欄位裡和某則訊息共有的連續片段達到這個長度（中日韓文字，一字算一個）就算照抄。
/// 8 字約是一個子句；改寫時共用的多半是「公平」「人數」「你認為」這類 2 到 4 字的詞，不會被誤判。
const MIN_COPIED_CJK_CHARS: usize = 8;
/// 同上，用於以空白分詞的語言（英文、西班牙文），單位是詞。6 個詞約是一個子句；
/// 常見的問句開頭（「what do you think about」「¿qué piensas de」）在 5 個詞以內，改寫不會被誤判。
const MIN_COPIED_WORDS: usize = 6;

/// 只留文字與數字（不分大小寫、全半形）切成單位：中日韓文字一字一個，其他連續的字母與數字一個詞一個。
fn copy_units(s: &str) -> Vec<String> {
    let mut units = Vec::new();
    let mut word = String::new();
    for c in s.chars().map(fold_width) {
        let cjk = c.is_alphanumeric() && u32::from(c) >= 0x2E80;
        if c.is_alphanumeric() && !cjk {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            units.push(std::mem::take(&mut word));
        }
        if cjk {
            units.push(c.to_string());
        }
    }
    if !word.is_empty() {
        units.push(word);
    }
    units
}

fn is_cjk_unit(u: &str) -> bool {
    u.chars().next().is_some_and(|c| u32::from(c) >= 0x2E80)
}

/// `text` 是否照抄了對話裡任何一方的話（品質把關，見 `Summary::check_questions`）：整段出現在某則訊息裡，或含有某則訊息中夠長的連續片段
/// （見 `MIN_COPIED_CJK_CHARS`、`MIN_COPIED_WORDS`）。只比對文字與數字，所以只差空白、標點或引號的也算。
fn copies_a_turn(text: &str, turns: &[ChatTurn]) -> bool {
    let needle = copy_units(text);
    if needle.is_empty() {
        return false;
    }
    turns.iter().any(|t| {
        let said = copy_units(&t.content);
        if said.windows(needle.len()).any(|w| w == needle.as_slice()) {
            return true;
        }
        (0..needle.len()).any(|i| {
            (0..said.len()).any(|j| {
                let (mut cjk, mut words) = (0, 0);
                for (a, b) in needle[i..].iter().zip(&said[j..]) {
                    if a != b {
                        break;
                    }
                    if is_cjk_unit(a) {
                        cjk += 1;
                    } else {
                        words += 1;
                    }
                    if cjk >= MIN_COPIED_CJK_CHARS || words >= MIN_COPIED_WORDS {
                        return true;
                    }
                }
                false
            })
        })
    })
}

/// 在引導者說過的話裡找 `quote`（忽略空白與標點寬度），回傳對話裡的原句；
/// 從半句中間開始的不算（見 `starts_a_sentence`）。
fn find_in_facilitator_turns(quote: &str, turns: &[ChatTurn]) -> Option<String> {
    let visible = |s: &str| -> Vec<(usize, char)> {
        s.char_indices()
            .filter(|(_, c)| !c.is_whitespace())
            .map(|(i, c)| (i, fold_width(c)))
            .collect()
    };
    let needle = visible(quote);
    if needle.is_empty() {
        return None;
    }
    turns
        .iter()
        .filter(|t| t.role == ChatRole::Assistant)
        .find_map(|t| {
            let said = visible(&t.content);
            let found = said.windows(needle.len()).find(|w| {
                w.iter().map(|(_, c)| c).eq(needle.iter().map(|(_, c)| c))
                    && starts_a_sentence(&t.content[..w[0].0])
            })?;
            let (last, _) = *found.last()?;
            let end = last + t.content[last..].chars().next()?.len_utf8();
            Some(t.content[found[0].0..end].to_string())
        })
}

fn clip_claim(s: &str) -> Option<String> {
    clip(&clip_units(s, MAX_CLAIM_CHARS)?, MAX_CLAIM_HARD_CHARS)
}

fn clip_group_name(s: &str) -> Option<String> {
    clip(
        &clip_units(s, MAX_GROUP_NAME_CHARS)?,
        MAX_GROUP_NAME_HARD_CHARS,
    )
}

/// 譯成另一種語言的總結欄位（不含主張，主張不翻譯）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslatedSummary {
    pub stance: String,
    pub reasons: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub stance: String,
    pub reasons: String,
    /// 學生最終主張的一句短句（分組用）；沒給時為 `None`，不影響總結本身。
    pub claim: Option<String>,
    /// 學生最初的想法；沒給或格式不符時為 `None`，以下兩欄同。
    pub starting_point: Option<String>,
    /// 引導者問過的一句提問；模型給的是抄寫，要經 `check_questions` 換成對話裡的原句。
    pub key_question: Option<String>,
    /// 留給學生繼續想的問題。
    pub take_away_question: Option<String>,
}

impl Summary {
    /// 對照對話檢查：關鍵追問必須是引導者真的問過的原句，否則為空。起點與帶走的問題照抄任何一方的話
    /// （含夠長的片段）時為空，這是品質把關：提示要求起點用自己的話改寫、帶走的問題是新問題。
    /// 三欄都不送翻譯（S-12.1），所以不靠這項檢查擋原文外送。
    pub fn check_questions(mut self, turns: &[ChatTurn]) -> Self {
        self.key_question = self.key_question.and_then(|q| {
            let unquoted = q.trim_matches(['「', '」', '"', '“', '”', '«', '»']);
            [q.as_str(), unquoted]
                .into_iter()
                .filter(|q| is_question(q))
                .find_map(|q| find_in_facilitator_turns(q, turns))
        });
        self.starting_point = self.starting_point.filter(|s| !copies_a_turn(s, turns));
        self.take_away_question = self.take_away_question.filter(|q| !copies_a_turn(q, turns));
        self
    }
}

/// 學生從頭到尾沒有說出自己的立場時，總結的主張寫這句固定字（依對話語言）。教師端分組直接把它歸進同名群組，
/// 不交給 AI：交給 AI 時它會被併進最接近的實質主張群（staging 2026-12-08：三位只回「都可以」或附和引導者的學生，
/// 被歸進「先自己想，再讓 AI 修飾」）。
const NO_CLEAR_CLAIM: [(&str, &str); 3] = [
    ("zh-TW", "未明確表態"),
    ("en", "No clear position"),
    ("es", "Sin postura clara"),
];

pub fn no_clear_claim(language: &str) -> &'static str {
    NO_CLEAR_CLAIM
        .iter()
        .find(|(lang, _)| *lang == language)
        .map_or(NO_CLEAR_CLAIM[0].1, |(_, text)| text)
}

/// 主張是否為「未明確表態」（任一語言；忽略大小寫、前後空白、引號與句末標點）。
pub fn is_no_clear_claim(claim: &str) -> bool {
    let claim = claim.trim().trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '。' | '.' | '「' | '」' | '"' | '“' | '”' | '!' | '！')
    });
    NO_CLEAR_CLAIM
        .iter()
        .any(|(_, text)| claim.to_lowercase() == text.to_lowercase())
}

pub fn build_summary_prompt(title: &str, guiding_questions: &[String], language: &str) -> String {
    let topic_extra = guiding_questions_inline(language, guiding_questions);
    match language {
        "en" => format!(
            "You are the record-keeper for a philosophy discussion. Write the summary only in English. \
             The following is the complete discussion between a student and facilitator about \"{title}\"{topic_extra}. \
             Summarize only the student's argument from the transcript. Do not add your own views or judge whether the argument is correct.\n\
             Output one JSON object whose stance and reasons values are non-empty strings:\n\
             {{\"stance\":\"the student's main position\",\"reasons\":\"the student's core reasons\",\
             \"claim\":\"one short sentence stating the student's final claim\",\
             \"starting_point\":\"the student's initial idea, or null\",\
             \"key_question\":\"one question the facilitator asked, copied word for word, or null\",\
             \"take_away_question\":\"one question for the student to keep thinking about, or null\"}}\n\
             claim must state only the final position, without reasons, in at most 30 words. \
             Use only what the student said: the facilitator's wording that the student merely echoed or agreed to is not the student's position, \
             and a position the student later withdrew does not count. If the student never stated a position of their own \
             (only vague replies such as \"whatever\" or \"it depends\" without a reason, agreement with the facilitator, refusals or off-topic messages), \
             claim must be exactly \"No clear position\" and stance must say that the student did not state a clear position.\n\
             starting_point: the student's own idea at the start, before the facilitator's questions changed it, restated in your words in one sentence of at most 30 words. \
             Do not copy the student's sentences. Use null if the student never stated an idea of their own.\n\
             key_question: the one facilitator question that did most to make the student rethink. Copy that question word for word, including its question mark; \
             never reword, merge, or invent one. Use null if there is none.\n\
             take_away_question: one new question, at most 40 words and ending with a question mark, that continues this discussion. \
             Only ask: do not give or hint at an answer, do not evaluate or grade the student, and do not repeat a question the facilitator already asked.\n\
             If the discussion is too short or does not show the student's idea changing, being refined, or deepening, use null for all three of these fields; do not make anything up. Output JSON only."
        ),
        "es" => format!(
            "Eres quien registra una discusión filosófica. Escribe el resumen únicamente en español. \
             A continuación está la conversación completa entre un estudiante y un facilitador sobre «{title}»{topic_extra}. \
             Resume solo el argumento del estudiante según la conversación. No añadas opiniones propias ni juzgues si el argumento es correcto.\n\
             Devuelve un objeto JSON cuyos valores stance y reasons sean cadenas no vacías:\n\
             {{\"stance\":\"postura principal del estudiante\",\"reasons\":\"razones centrales del estudiante\",\
             \"claim\":\"una frase breve con la afirmación final del estudiante\",\
             \"starting_point\":\"la idea inicial del estudiante, o null\",\
             \"key_question\":\"una pregunta que hizo el facilitador, copiada literalmente, o null\",\
             \"take_away_question\":\"una pregunta para que el estudiante siga pensando, o null\"}}\n\
             claim debe contener solo la postura final, sin razones y en un máximo de 30 palabras. \
             Usa solo lo que dijo el estudiante: las palabras del facilitador que solo repitió o aceptó no son su postura, \
             y una postura que retiró después no cuenta. Si nunca expresó una postura propia \
             (solo respuestas vagas como «da igual» o «depende» sin razón, acuerdo con el facilitador, rechazos o mensajes fuera de tema), \
             claim debe ser exactamente «Sin postura clara» y stance debe decir que no expresó una postura clara.\n\
             starting_point: la idea propia del estudiante al principio, antes de que las preguntas del facilitador la cambiaran, reformulada con tus palabras en una frase de hasta 30 palabras. \
             No copies las frases del estudiante. Usa null si nunca expresó una idea propia.\n\
             key_question: la pregunta del facilitador que más hizo replantearse su idea al estudiante. Cópiala literalmente, con sus signos de interrogación; \
             no la reformules, no combines varias y no inventes ninguna. Usa null si no la hay.\n\
             take_away_question: una pregunta nueva, de hasta 40 palabras y terminada en signo de interrogación, que continúe esta discusión. \
             Solo pregunta: no des ni insinúes una respuesta, no evalúes ni califiques al estudiante y no repitas una pregunta que el facilitador ya hizo.\n\
             Si la conversación es demasiado corta o no muestra que la idea del estudiante cambie, se matice o se profundice, usa null en estos tres campos; no inventes nada. Devuelve únicamente JSON."
        ),
        _ => format!(
            "你是哲學討論的紀錄整理者，只使用繁體中文。以下是學生與引導者就「{title}」{topic_extra}\
             的完整對話。請只依對話內容整理學生的論點，不加入你自己的看法，也不評論論點的對錯。\n\
             輸出一個 JSON 物件，stance、reasons 為不可為空的字串：\n\
             {{\"stance\":\"學生的主要立場\",\"reasons\":\"學生提出的核心理由\",\
             \"claim\":\"學生最終主張的一句短句\",\
             \"starting_point\":\"學生最初的想法，或 null\",\
             \"key_question\":\"引導者問過的一句提問，逐字照抄，或 null\",\
             \"take_away_question\":\"留給學生繼續想的一個問題，或 null\"}}\n\
             claim：學生最終主張的一句短句（30 字內，不含理由，例如「該拉桿」「不拉桿」「視情況而定」）。\n\
             只依學生自己說的話：學生只是附和或照抄引導者的說法不算他的立場，學生後來收回的說法也不算。\
             學生從頭到尾沒有說出自己的立場（只回「都可以」「看情況」這類沒有理由的話、附和引導者、拒答或離題）時，\
             claim 一律寫「未明確表態」，stance 也要寫明學生沒有表明立場。\n\
             starting_point：學生一開始、還沒因追問而改變前的想法，用你的話改寫成一句（30 字內），不照抄學生的句子；\
             學生從頭到尾沒有說出自己的想法時寫 null。\n\
             key_question：引導者問過的提問中，最能讓學生重新思考的一句。逐字照抄那個問句（含問號），\
             不改寫、不合併、不自己編；沒有就寫 null。\n\
             take_away_question：接續這場討論的一個新問題（50 字內，以問號結尾）。只提問：不給答案、不暗示答案，\
             不評價學生也不打分數，不重複引導者問過的問題。\n\
             對話太短，或看不出學生的想法有改變、修正或加深時，這三欄都寫 null，不要編造。\n\
             只輸出 JSON。"
        ),
    }
}

/// Translate only the two teacher-visible summary fields. The source text is supplied as JSON in
/// the user message so no student identity or conversation transcript is needed.
pub fn build_summary_translation_prompt(language: &str) -> String {
    match language {
        "en" => "Translate the summary into English. Preserve its meaning without adding, removing, or judging any claim. Return JSON only, with exactly two non-empty string fields: {\"stance\":\"translated stance\",\"reasons\":\"translated reasons\"}.".into(),
        "es" => "Traduce el resumen al español de España. Conserva su significado sin añadir, eliminar ni juzgar ninguna afirmación. Devuelve únicamente JSON con exactamente dos cadenas no vacías: {\"stance\":\"postura traducida\",\"reasons\":\"razones traducidas\"}.".into(),
        _ => "將總結翻譯成繁體中文。保留原意，不得增加、刪除或評斷任何主張。只輸出 JSON，且只能包含兩個非空字串欄位：{\"stance\":\"翻譯後的主要立場\",\"reasons\":\"翻譯後的核心理由\"}。".into(),
    }
}

pub fn format_transcript(turns: &[ChatTurn], language: &str) -> String {
    turns
        .iter()
        .map(|t| {
            let (who, separator) = match (language, t.role) {
                ("en", ChatRole::User) => ("Student", ": "),
                ("en", ChatRole::Assistant) => ("Facilitator", ": "),
                ("es", ChatRole::User) => ("Estudiante", ": "),
                ("es", ChatRole::Assistant) => ("Facilitador", ": "),
                (_, ChatRole::User) => ("學生", "："),
                (_, ChatRole::Assistant) => ("引導者", "："),
            };
            format!("{who}{separator}{}", t.content)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 解析翻譯結果 `(立場, 核心理由)`：缺欄位、空白或格式錯誤回傳 `None`；
/// 任一欄位超過 `MAX_TRANSLATED_FIELD_CHARS` 也回傳 `None`，不截斷。
pub fn parse_summary_translation(raw: &str) -> Option<TranslatedSummary> {
    #[derive(Deserialize)]
    struct Raw {
        stance: String,
        reasons: String,
    }
    let r: Raw = extract_json(raw)?;
    validated_summary_translation(r.stance, r.reasons)
}

pub(crate) fn validated_summary_translation(
    stance: String,
    reasons: String,
) -> Option<TranslatedSummary> {
    let fits =
        |s: &str| !s.trim().is_empty() && s.trim().chars().count() <= MAX_TRANSLATED_FIELD_CHARS;
    (fits(&stance) && fits(&reasons)).then(|| TranslatedSummary {
        stance: stance.trim().to_string(),
        reasons: reasons.trim().to_string(),
    })
}

/// 思考軌跡與帶走的問題不合格時為 `None`，不讓整份總結失敗；兩個問題另外要經 `check_questions`。
pub fn parse_summary(raw: &str) -> Option<Summary> {
    #[derive(Deserialize)]
    struct Raw {
        stance: String,
        reasons: String,
        claim: Option<String>,
        #[serde(default)]
        starting_point: serde_json::Value,
        #[serde(default)]
        key_question: serde_json::Value,
        #[serde(default)]
        take_away_question: serde_json::Value,
    }
    let r: Raw = extract_json(raw)?;
    let question = |v: &serde_json::Value| within_units(v.as_str()?, MAX_QUESTION_UNITS);
    Some(Summary {
        stance: clip(&r.stance, MAX_SUMMARY_FIELD_CHARS)?,
        reasons: clip(&r.reasons, MAX_SUMMARY_FIELD_CHARS)?,
        claim: r.claim.and_then(|c| clip_claim(&c)),
        starting_point: r
            .starting_point
            .as_str()
            .and_then(|s| within_units(s, MAX_STARTING_POINT_UNITS))
            .filter(|s| !is_no_clear_claim(s) && !s.eq_ignore_ascii_case("null")),
        key_question: question(&r.key_question),
        take_away_question: question(&r.take_away_question).filter(|q| is_question(q)),
    })
}

pub fn build_group_assign_prompt(topic: &str, existing: &[String], language: &str) -> String {
    let list = if existing.is_empty() {
        match language {
            "en" => "(There are no groups yet.)",
            "es" => "(Todavía no hay grupos.)",
            _ => "（目前還沒有任何群組）",
        }
        .to_string()
    } else {
        existing
            .iter()
            .map(|n| format!("- {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match language {
        "en" => format!(
            "Group the claim only in English. You are organizing student claims about \"{topic}\". \
             The user message is one student's final claim. Assign it to an existing group below when the meaning is the same or similar, copying that group name exactly. \
             Create a new group only when none fits, using a short name of at most 12 words that describes the claim.\n\
             Existing groups:\n{list}\nOutput JSON only: {{\"group\":\"group name\"}}"
        ),
        "es" => format!(
            "Agrupa la afirmación únicamente en español. Estás organizando afirmaciones estudiantiles sobre «{topic}». \
             El mensaje del usuario es la afirmación final de un estudiante. Asígnala a un grupo existente cuando el significado sea igual o parecido y copia exactamente su nombre. \
             Crea un grupo nuevo solo si ninguno corresponde, con un nombre breve de hasta 12 palabras que describa la afirmación.\n\
             Grupos existentes:\n{list}\nDevuelve únicamente JSON: {{\"group\":\"nombre del grupo\"}}"
        ),
        _ => format!(
            "你在整理學生對討論題目「{topic}」的主張，只使用繁體中文。使用者訊息是一位學生最終主張的一句短句。\n\
             請判斷它屬於下列哪個既有群組；意思相同或相近就優先歸入既有群組，名稱要原樣照抄。\n\
             只有真的不屬於任何既有群組時，才開新群，並取一個簡短的名稱（12 字內，描述主張本身）。\n\
             既有群組：\n{list}\n\
             只輸出 JSON：{{\"group\":\"群組名稱\"}}"
        ),
    }
}

/// 解析歸類結果；名稱與既有群組相同（忽略大小寫與空白）時回傳既有的寫法。
pub fn parse_group_name(raw: &str, existing: &[String]) -> Option<String> {
    #[derive(Deserialize)]
    struct Raw {
        group: String,
    }
    let r: Raw = extract_json(raw)?;
    let name = clip_group_name(&r.group)?;
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    Some(
        existing
            .iter()
            .find(|e| same(e, &name))
            .cloned()
            .unwrap_or(name),
    )
}

pub fn build_regroup_prompt(topic: &str, claims: &[String], language: &str) -> String {
    let list = claims
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{}. {c}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    match language {
        "en" => format!(
            "Group these claims only in English. You are organizing numbered final student claims about \"{topic}\". \
             Put claims with the same or similar meaning together. Give each group a short name of at most 12 words that describes the claim. \
             Use a small, meaningful number of groups, and assign each number to exactly one group.\n\
             Claims:\n{list}\nOutput JSON only: {{\"groups\":[{{\"name\":\"group name\",\"members\":[1,2]}}]}}"
        ),
        "es" => format!(
            "Agrupa estas afirmaciones únicamente en español. Estás organizando afirmaciones finales numeradas sobre «{topic}». \
             Reúne las afirmaciones con significado igual o parecido. Da a cada grupo un nombre breve de hasta 12 palabras que describa la afirmación. \
             Usa pocos grupos significativos y asigna cada número exactamente a un grupo.\n\
             Afirmaciones:\n{list}\nDevuelve únicamente JSON: {{\"groups\":[{{\"name\":\"nombre del grupo\",\"members\":[1,2]}}]}}"
        ),
        _ => format!(
            "你在整理學生對討論題目「{topic}」的主張，只使用繁體中文。以下是每位學生最終主張的一句短句（已編號）。\n\
             請把意思相同或相近的歸成一群，每群取一個簡短的名稱（12 字內，描述主張本身）；\n\
             群組數量要少而有意義，每個編號只能屬於一個群組。\n\
             主張：\n{list}\n\
             只輸出 JSON：{{\"groups\":[{{\"name\":\"群組名稱\",\"members\":[1,2]}}]}}"
        ),
    }
}

pub fn regroup_user_message(language: &str) -> &'static str {
    match language {
        "en" => "Please group the claims.",
        "es" => "Agrupa las afirmaciones.",
        _ => "請分組。",
    }
}

/// 解析重新分組結果：回傳 `(群組名稱, 成員的 0 起算索引)`。名稱重複的群組合併，
/// 超出範圍或重複出現的編號忽略，沒有成員的群組丟棄；整體格式不符回傳 `None`。
pub fn parse_regroup(raw: &str, claim_count: usize) -> Option<Vec<(String, Vec<usize>)>> {
    #[derive(Deserialize)]
    struct Group {
        name: String,
        members: Vec<i64>,
    }
    #[derive(Deserialize)]
    struct Raw {
        groups: Vec<Group>,
    }
    let r: Raw = extract_json(raw)?;
    let mut seen = vec![false; claim_count];
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for g in r.groups {
        let Some(name) = clip_group_name(&g.name) else {
            continue;
        };
        let members: Vec<usize> = g
            .members
            .into_iter()
            .filter_map(|n| usize::try_from(n - 1).ok())
            .filter(|&i| i < claim_count && !std::mem::replace(&mut seen[i], true))
            .collect();
        if members.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, m)) => m.extend(members),
            None => out.push((name, members)),
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_without_a_position_is_recognized_in_every_language() {
        for claim in [
            "未明確表態",
            "「未明確表態」。",
            " No clear position. ",
            "no clear position",
            "Sin postura clara",
        ] {
            assert!(is_no_clear_claim(claim), "{claim}");
        }
        for claim in [
            "先自己想，再讓 AI 修飾",
            "視情況而定",
            "No clear position on X",
        ] {
            assert!(!is_no_clear_claim(claim), "{claim}");
        }
        assert_eq!(no_clear_claim("en"), "No clear position");
        assert_eq!(no_clear_claim("ja"), "未明確表態");
        for language in ["zh-TW", "en", "es"] {
            let prompt = build_summary_prompt("t", &[], language);
            assert!(prompt.contains(no_clear_claim(language)), "{language}");
        }
    }

    #[test]
    fn parse_summary_requires_all_fields() {
        let ok = parse_summary("```json\n{\"stance\":\"拉桿\",\"reasons\":\"功利\"}\n```").unwrap();
        assert_eq!(ok.stance, "拉桿");
        assert_eq!(ok.reasons, "功利");
        assert_eq!(ok.claim, None);
        let extra = parse_summary(
            "{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"該拉桿\",\"framework\":\"deontology\",\"scores\":{\"care\":1}}",
        )
        .unwrap();
        assert_eq!(extra.claim.as_deref(), Some("該拉桿"));
        for bad in [
            "",
            "no json",
            "{\"stance\":\"a\"}",
            "{\"stance\":\"a\",\"reasons\":\"  \"}",
            "{\"stance\":\"a\",\"reasons\":1}",
            "} reversed {",
        ] {
            assert!(parse_summary(bad).is_none(), "{bad}");
        }
    }

    fn turn(role: ChatRole, content: &str) -> ChatTurn {
        ChatTurn {
            role,
            content: content.into(),
        }
    }

    fn checked_key_question(quote: &str, turns: &[ChatTurn]) -> Option<String> {
        let raw = serde_json::json!({"stance": "a", "reasons": "b", "key_question": quote});
        parse_summary(&raw.to_string())
            .unwrap()
            .check_questions(turns)
            .key_question
    }

    #[test]
    fn a_key_question_must_have_been_asked_by_the_facilitator() {
        let turns = [
            turn(ChatRole::User, "Why not save everyone?"),
            turn(
                ChatRole::Assistant,
                "You count lives.\nWould you  still pull it, if the one were a friend?",
            ),
            turn(
                ChatRole::Assistant,
                "Dices «salvar a más». ¿Salvar a más es siempre justo?",
            ),
            turn(
                ChatRole::Assistant,
                "真的嗎！？「公平」對你來說是什麼意思？",
            ),
            turn(
                ChatRole::Assistant,
                "If you value fairness, should everyone get an equal vote?",
            ),
            turn(ChatRole::Assistant, "你說要公平，那公平是什麼？"),
            turn(
                ChatRole::Assistant,
                "Let me ask again:\n  \"Is a lie ever kind?\"",
            ),
        ];
        for (quote, expected) in [
            (
                "Would you still pull it, if the one were a friend?",
                Some("Would you  still pull it, if the one were a friend?"),
            ),
            (
                "¿Salvar a más es siempre justo?",
                Some("¿Salvar a más es siempre justo?"),
            ),
            (
                "「公平」對你來說是什麼意思?",
                Some("「公平」對你來說是什麼意思？"),
            ),
            (
                "“Would you still pull it, if the one were a friend?”",
                Some("Would you  still pull it, if the one were a friend?"),
            ),
            ("Would you still pull it, if the one were a child?", None),
            ("ould you still pull it, if the one were a friend?", None),
            ("Why not save everyone?", None),
            ("You count lives.", None),
            ("？", None),
            ("should everyone get an equal vote?", None),
            ("那公平是什麼？", None),
            ("Is a lie ever kind?", Some("Is a lie ever kind?")),
        ] {
            assert_eq!(
                checked_key_question(quote, &turns).as_deref(),
                expected,
                "{quote}"
            );
        }
        assert_eq!(checked_key_question("Why?", &[]), None);
    }

    #[test]
    fn a_take_away_question_must_not_copy_any_part_of_a_facilitator_turn() {
        let turns = [turn(
            ChatRole::Assistant,
            "If you value fairness, should everyone get an equal vote?",
        )];
        let take_away = |q: &str| {
            let raw = serde_json::json!({"stance": "a", "reasons": "b", "take_away_question": q});
            parse_summary(&raw.to_string())
                .unwrap()
                .check_questions(&turns)
                .take_away_question
        };
        assert_eq!(take_away("should everyone get an equal vote?"), None);
        assert_eq!(
            take_away("Is an equal vote always fair?").as_deref(),
            Some("Is an equal vote always fair?")
        );
    }

    #[test]
    fn a_long_enough_quote_embedded_in_a_trajectory_field_counts_as_a_copy() {
        let turns = [
            turn(
                ChatRole::User,
                "I think we should always save the larger group of people.",
            ),
            turn(
                ChatRole::Assistant,
                "What do you think about the one person?",
            ),
            turn(ChatRole::User, "我覺得救五個人比救一個人好。"),
        ];
        let checked = |start: &str, question: &str| {
            let raw = serde_json::json!({
                "stance": "a", "reasons": "b", "starting_point": start, "take_away_question": question,
            });
            let s = parse_summary(&raw.to_string())
                .unwrap()
                .check_questions(&turns);
            (s.starting_point, s.take_away_question)
        };
        // 嵌進較長的句子裡：中文 8 字、英文 6 個詞以上的連續片段就算照抄。
        assert_eq!(
            checked(
                "The student said: I think we should always save the larger group.",
                "You said we should always save the larger group; why?",
            ),
            (None, None)
        );
        assert_eq!(
            checked(
                "學生表示：救五個人比救一個人好",
                "你說救五個人比救一個好，那價值呢？"
            ),
            (None, None)
        );
        // 一般改寫只共用關鍵詞或常見的問句開頭，不算照抄。
        assert_eq!(
            checked(
                "At first, the size of the group mattered most.",
                "What do you think makes a larger group count for more?",
            ),
            (
                Some("At first, the size of the group mattered most.".into()),
                Some("What do you think makes a larger group count for more?".into())
            )
        );
        assert_eq!(
            checked("一開始認為人多的一方該優先", "救五個人一定比較好嗎？"),
            (
                Some("一開始認為人多的一方該優先".into()),
                Some("救五個人一定比較好嗎？".into())
            )
        );
    }

    #[test]
    fn trajectory_fields_are_dropped_instead_of_cut_when_they_do_not_fit() {
        let parse = |start: &str, question: &str| {
            let raw = serde_json::json!({
                "stance": "a", "reasons": "b", "starting_point": start, "take_away_question": question,
            });
            let s = parse_summary(&raw.to_string()).unwrap();
            (s.starting_point, s.take_away_question)
        };
        let words = |n: usize| vec!["wording"; n].join(" ");
        let (start, question) = parse(
            &words(MAX_STARTING_POINT_UNITS),
            &(words(MAX_QUESTION_UNITS) + "?"),
        );
        assert!(start.is_some() && question.is_some());
        let (start, question) = parse(
            &words(MAX_STARTING_POINT_UNITS + 1),
            &(words(MAX_QUESTION_UNITS + 1) + "?"),
        );
        assert_eq!((start, question), (None, None));
        assert_eq!(parse(&"x".repeat(5000), "No question here."), (None, None));
        assert_eq!(parse("", "？").1, None);
        for empty in ["null", "No clear position", "未明確表態"] {
            assert_eq!(parse(empty, "").0, None, "{empty}");
        }
    }

    #[test]
    fn summary_prompts_ask_for_the_trajectory_and_allow_null_in_every_language() {
        for (language, too_short) in [
            ("zh-TW", "對話太短"),
            ("en", "too short"),
            ("es", "demasiado corta"),
        ] {
            let prompt = build_summary_prompt("t", &[], language);
            for expected in [
                "starting_point",
                "key_question",
                "take_away_question",
                too_short,
            ] {
                assert!(prompt.contains(expected), "{language}: {expected}");
            }
        }
    }

    #[test]
    fn claim_limit_counts_words_for_space_separated_text() {
        let claim = ["wording"; 40].join(" ");
        let raw = format!("{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{claim}\"}}");
        let got = parse_summary(&raw).unwrap().claim.unwrap();
        assert!(
            got.split(' ').all(|w| w == "wording"),
            "cut mid-word: {got}"
        );
        assert_eq!(got.split(' ').count(), 40);
        let long = ["wording"; 100].join(" ");
        let raw = format!("{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{long}\"}}");
        let got = parse_summary(&raw).unwrap().claim.unwrap();
        assert!(
            got.split(' ').all(|w| w == "wording"),
            "cut mid-word: {got}"
        );
        assert_eq!(got.split(' ').count(), MAX_CLAIM_CHARS);
    }

    #[test]
    fn unspaced_or_huge_words_cannot_get_past_the_character_caps() {
        let blob = "x".repeat(5000);
        let claim = clip_claim(&blob).unwrap();
        assert_eq!(claim.chars().count(), MAX_CLAIM_HARD_CHARS);
        let name = clip_group_name(&blob).unwrap();
        assert_eq!(name.chars().count(), MAX_GROUP_NAME_HARD_CHARS);
        let words = vec!["y".repeat(100); 24].join(" ");
        assert!(clip_group_name(&words).unwrap().chars().count() <= MAX_GROUP_NAME_HARD_CHARS);
        let raw = format!("{{\"group\":\"{words}\"}}");
        let parsed = parse_group_name(&raw, &[]).unwrap();
        assert!(parsed.chars().count() <= MAX_GROUP_NAME_HARD_CHARS);
        assert_eq!(parsed, parsed.trim());
        let raw = format!("{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{blob}\"}}");
        let claim = parse_summary(&raw).unwrap().claim.unwrap();
        assert!(claim.chars().count() <= MAX_CLAIM_HARD_CHARS);
    }

    #[test]
    fn normal_length_text_is_not_touched_by_the_character_caps() {
        let claim = ["wording"; 30].join(" ");
        assert_eq!(clip_claim(&claim).as_deref(), Some(claim.as_str()));
        let name = ["moral"; 12].join(" ");
        assert_eq!(clip_group_name(&name).as_deref(), Some(name.as_str()));
    }

    #[test]
    fn group_name_limit_counts_words_for_space_separated_text() {
        let name = ["moral"; 12].join(" ");
        let raw = format!("{{\"group\":\"{name}\"}}");
        assert_eq!(parse_group_name(&raw, &[]).as_deref(), Some(name.as_str()));
        let raw = format!(
            "{{\"groups\":[{{\"name\":\"{name}\",\"members\":[1]}},{{\"name\":\"{name} x\",\"members\":[2]}}]}}"
        );
        let got = parse_regroup(&raw, 2).unwrap();
        assert_eq!(
            got.len(),
            2,
            "names must not be cut to the same prefix and merged"
        );
        assert_eq!(got[0].0, name);
    }

    #[test]
    fn cjk_limits_still_count_characters() {
        assert_eq!(
            clip_units("長".repeat(200).as_str(), 60)
                .unwrap()
                .chars()
                .count(),
            60
        );
        assert_eq!(clip_units("該 拉桿", 3).as_deref(), Some("該 拉桿"));
    }

    #[test]
    fn claim_is_optional_and_trimmed() {
        let with =
            parse_summary("{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"  該拉桿  \"}").unwrap();
        assert_eq!(with.claim.as_deref(), Some("該拉桿"));
        let long = format!(
            "{{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"{}\"}}",
            "長".repeat(200)
        );
        assert_eq!(
            parse_summary(&long).unwrap().claim.unwrap().chars().count(),
            MAX_CLAIM_CHARS
        );
        let blank = parse_summary("{\"stance\":\"a\",\"reasons\":\"b\",\"claim\":\"  \"}").unwrap();
        assert_eq!(blank.claim, None);
        assert_eq!(
            parse_summary("{\"stance\":\"a\",\"reasons\":\"b\"}")
                .unwrap()
                .claim,
            None
        );
    }

    #[test]
    fn group_name_prefers_the_existing_spelling() {
        let existing = vec!["拉桿".to_string(), "Not pulling".to_string()];
        assert_eq!(
            parse_group_name("{\"group\":\" 拉桿 \"}", &existing).as_deref(),
            Some("拉桿")
        );
        assert_eq!(
            parse_group_name("```{\"group\":\"not PULLING\"}```", &existing).as_deref(),
            Some("Not pulling")
        );
        assert_eq!(
            parse_group_name("{\"group\":\"視情況而定\"}", &existing).as_deref(),
            Some("視情況而定")
        );
        for bad in ["", "no json", "{\"group\":\"  \"}", "{\"group\":1}"] {
            assert!(parse_group_name(bad, &existing).is_none(), "{bad}");
        }
    }

    #[test]
    fn regroup_ignores_bad_indexes_and_merges_same_names() {
        let raw = "{\"groups\":[{\"name\":\"拉桿\",\"members\":[1,3,9,0]},{\"name\":\"不拉\",\"members\":[2,3]},{\"name\":\"拉桿\",\"members\":[4]},{\"name\":\"空\",\"members\":[]}]}";
        let groups = parse_regroup(raw, 4).unwrap();
        assert_eq!(
            groups,
            vec![
                ("拉桿".to_string(), vec![0, 2, 3]),
                ("不拉".to_string(), vec![1])
            ]
        );
        assert!(parse_regroup("{\"groups\":[]}", 4).is_none());
        assert!(parse_regroup("not json", 4).is_none());
    }

    #[test]
    fn regroup_prompt_follows_the_requested_language() {
        let english = build_regroup_prompt(
            "The trolley problem",
            &["Pull the lever".to_string(), "Do not pull".to_string()],
            "en",
        );
        assert!(english.contains("Group these claims only in English"));

        let spanish = build_regroup_prompt(
            "El dilema del tranvía",
            &["Accionar la palanca".to_string()],
            "es",
        );
        assert!(spanish.contains("Agrupa estas afirmaciones únicamente en español"));
    }

    #[test]
    fn transcript_labels_speakers() {
        let t = format_transcript(
            &[
                ChatTurn {
                    role: ChatRole::User,
                    content: "我拉桿".into(),
                },
                ChatTurn {
                    role: ChatRole::Assistant,
                    content: "為什麼？".into(),
                },
            ],
            "zh-TW",
        );
        assert_eq!(t, "學生：我拉桿\n\n引導者：為什麼？");
    }

    #[test]
    fn transcript_separator_follows_the_same_fallback_as_the_labels() {
        let turns = [
            ChatTurn {
                role: ChatRole::User,
                content: "x".into(),
            },
            ChatTurn {
                role: ChatRole::Assistant,
                content: "y".into(),
            },
        ];
        assert_eq!(
            format_transcript(&turns, "en"),
            "Student: x\n\nFacilitator: y"
        );
        assert_eq!(
            format_transcript(&turns, "es"),
            "Estudiante: x\n\nFacilitador: y"
        );
        assert_eq!(
            format_transcript(&turns, "fr"),
            format_transcript(&turns, "zh-TW")
        );
        assert_eq!(format_transcript(&turns, "fr"), "學生：x\n\n引導者：y");
    }

    fn run(chunks: &[&str]) -> (String, String) {
        let mut s = MetaSplitter::default();
        let mut emitted = String::new();
        for c in chunks {
            emitted.push_str(&s.push(c));
        }
        let (rest, meta) = s.finish();
        emitted.push_str(&rest);
        (emitted, meta)
    }

    #[test]
    fn splitter_streams_text_and_keeps_meta_private() {
        let (text, meta) = run(&[
            "你覺得",
            "什麼是正義？\n<<<ME",
            "TA>>>\n{\"advance\":",
            "false}",
        ]);
        assert_eq!(text, "你覺得什麼是正義？\n");
        assert_eq!(meta.trim(), "{\"advance\":false}");
    }

    #[test]
    fn splitter_does_not_swallow_partial_delimiter_lookalikes() {
        let (text, meta) = run(&["a <<< b", " c"]);
        assert_eq!(text, "a <<< b c");
        assert!(meta.is_empty());
    }

    #[test]
    fn splitter_handles_multibyte_boundaries() {
        let (text, _) = run(&["正義是什麼", "？<", "<<META>>>{}"]);
        assert_eq!(text, "正義是什麼？");
    }

    #[test]
    fn parse_meta_accepts_valid_and_falls_back_on_garbage() {
        let m = parse_meta(
            "\n{\"question_type\":\"reason\",\"advance\":true,\"reason\":\" 已說明理由 \"}\n",
        );
        assert_eq!(m.question_type.as_deref(), Some("reason"));
        assert!(m.advance);
        assert_eq!(m.reason.as_deref(), Some("已說明理由"));
        let m = parse_meta("{\"question_type\":\"weird\",\"advance\":true}");
        assert_eq!(m.question_type, None);
        assert_eq!(m.reason, None);
        let m = parse_meta("} reversed {");
        assert!(!m.advance);
        let m = parse_meta("not json");
        assert_eq!(
            m,
            TurnMeta {
                exploration: None,
                question_type: None,
                advance: false,
                reason: None,
                dimensions: Default::default(),
            }
        );
    }

    #[test]
    fn meta_shape_lists_known_field_types_without_values() {
        let shape = meta_shape(
            r#"{"question_type":"秘密內容","answered_dimensions":null,"advance":"yes","學生原文":"不該出現"}"#,
        );
        assert_eq!(
            shape,
            "advance=string,answered_dimensions=null,question_type=string,other_keys=1"
        );
        assert!(!shape.contains("秘密"));
        assert!(!shape.contains("學生原文"));
        assert_eq!(meta_shape(""), "empty");
        assert_eq!(meta_shape("沒有 JSON 的文字"), "no_json");
        assert_eq!(meta_shape("{\"question_type\":"), "invalid_json");
        assert_eq!(meta_shape("[1,2]"), "no_json");
    }

    #[test]
    fn splitter_reports_whether_the_delimiter_appeared() {
        let mut plain = MetaSplitter::default();
        plain.push("你怎麼看？");
        assert!(!plain.has_meta());
        let mut cut = MetaSplitter::default();
        cut.push("你怎麼看？\n<<<ME");
        cut.push("TA>>>");
        assert!(cut.has_meta());
        assert_eq!(cut.finish().1, "");
        assert_eq!(turn_meta_shape(false, ""), "no_delimiter");
        assert_eq!(turn_meta_shape(true, ""), "empty");
        assert_eq!(turn_meta_shape(true, "[1]"), "no_json");
    }

    #[test]
    fn parse_meta_truncates_long_reason() {
        let long = "理".repeat(MAX_REASON_CHARS + 50);
        let m = parse_meta(&format!("{{\"advance\":false,\"reason\":\"{long}\"}}"));
        assert_eq!(m.reason.unwrap().chars().count(), MAX_REASON_CHARS);
    }

    #[test]
    fn combined_final_chunk_keeps_text_usage_and_finish_signal() {
        let mut decoder = SseDecoder::default();
        let frame = serde_json::json!({"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":7}});
        let items = decoder.push(format!("data: {frame}\n").as_bytes()).unwrap();
        assert_eq!(
            items,
            vec![
                SseItem::Delta("ok".into()),
                SseItem::Usage {
                    input: Some(11),
                    output: Some(7)
                },
                SseItem::FinishReason
            ]
        );
    }

    #[test]
    fn sse_line_parsing() {
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{\"content\":\"嗨\"}}]}"),
            Ok(SseItem::Delta("嗨".to_string()))
        );
        assert_eq!(parse_sse_line("data: [DONE]"), Ok(SseItem::Done));
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}"),
            Ok(SseItem::FinishReason)
        );
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{}}]}"),
            Ok(SseItem::Ignore)
        );
        assert_eq!(parse_sse_line(": keep-alive"), Ok(SseItem::Ignore));
        assert_eq!(parse_sse_line("data: {oops"), Err(AiError::unclassified()));
    }

    #[test]
    fn reasoning_deltas_parse_as_reasoning_without_their_text() {
        assert_eq!(
            parse_sse_line(
                "data: {\"choices\":[{\"delta\":{\"content\":\"\",\"reasoning\":\"想一下\"}}]}"
            ),
            Ok(SseItem::Reasoning)
        );
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"想一下\"}}]}"),
            Ok(SseItem::Reasoning)
        );
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{\"reasoning\":\"\"}}]}"),
            Ok(SseItem::Ignore)
        );
    }

    #[test]
    fn diagnostic_class_never_changes_whether_an_error_is_a_capacity_error() {
        use crate::observability::diagnostics::Failure;
        assert_eq!(
            parse_sse_line(
                "data: {\"error\":{\"code\":429,\"type\":\"insufficient_quota\",\"message\":\"x\"}}"
            ),
            Ok(SseItem::Error {
                capacity: true,
                class: Some(Failure::QuotaExceeded),
            })
        );
        assert_eq!(
            parse_sse_line("data: {\"error\":{\"code\":401,\"message\":\"x\"}}"),
            Ok(SseItem::Error {
                capacity: false,
                class: Some(Failure::InvalidKey),
            })
        );
    }

    #[test]
    fn error_chunks_are_classified_as_capacity_errors_or_other_errors() {
        let err = |code: u32, msg: &str| {
            format!("data: {{\"choices\":[],\"error\":{{\"code\":{code},\"message\":\"{msg}\"}}}}")
        };
        let capacity = Ok(SseItem::Error {
            capacity: true,
            class: None,
        });
        let other = Ok(SseItem::Error {
            capacity: false,
            class: None,
        });
        // 實測：NVIDIA 的並發上限用 HTTP 200 加 502 ResourceExhausted 的區塊送出
        assert_eq!(
            parse_sse_line(&err(
                502,
                "Upstream error from Nvidia: ResourceExhausted: Worker local total request limit reached (16/16)"
            )),
            capacity
        );
        assert_eq!(parse_sse_line(&err(503, "RESOURCE_EXHAUSTED")), capacity);
        assert_eq!(parse_sse_line(&err(500, "resource exhausted")), capacity);
        assert_eq!(parse_sse_line(&err(429, "slow down")), capacity);
        assert_eq!(parse_sse_line(&err(502, "Upstream error: Internal")), other);
        assert_eq!(parse_sse_line(&err(400, "bad request")), other);
        assert_eq!(
            parse_sse_line("data: {\"choices\":[],\"error\":{\"message\":\"boom\"}}"),
            other
        );
        assert_eq!(
            parse_sse_line("data: {\"choices\":[{\"delta\":{\"content\":\"嗨\"}}],\"error\":null}"),
            Ok(SseItem::Delta("嗨".to_string()))
        );
    }

    #[test]
    fn decoder_handles_multibyte_char_split_across_chunks() {
        let line = "data: {\"choices\":[{\"delta\":{\"content\":\"正義\"}}]}\n";
        let bytes = line.as_bytes();
        let cut = line.find('正').unwrap() + 1;
        let mut d = SseDecoder::default();
        assert_eq!(d.push(&bytes[..cut]), Ok(vec![]));
        assert_eq!(
            d.push(&bytes[cut..]),
            Ok(vec![SseItem::Delta("正義".to_string())])
        );
    }

    #[test]
    fn decoder_rejects_invalid_utf8_and_bad_json() {
        let mut d = SseDecoder::default();
        assert_eq!(d.push(b"data: \xff\xfe\n"), Err(AiError::unclassified()));
        let mut d = SseDecoder::default();
        assert_eq!(d.push(b"data: {oops\n"), Err(AiError::unclassified()));
    }

    #[test]
    fn prompt_reflects_stage_and_wrap_up() {
        let c = PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 2,
            turn: 3,
            wrap_up_turn: 15,
            language: "zh-TW",
        };

        let p = build_system_prompt(&c);

        assert!(p.contains("討論題目：T"));
        assert!(
            !p.contains("題目說明"),
            "題目說明已由引導問題取代（S-04.8）"
        );
        assert!(p.contains("第 2 階段「論證」"));
        assert!(!p.contains("開始引導學生整理"));

        for question_type in [
            "clarify",
            "reason",
            "assumption",
            "counterexample",
            "perspective",
            "wrap_up",
        ] {
            assert!(
                p.contains(&format!("- {question_type}：")),
                "缺少追問類型定義：{question_type}"
            );
        }

        for rule in [
            "再根據實際追問標記 question_type",
            "不得依目前階段、學生缺少什麼，或單一疑問詞分類",
            "權衡相互衝突的價值、利益",
            "要求學生判斷原有原則在該情境下是否仍成立",
            "檢查學生論證中已使用的前提、概括或推論是否可靠",
        ] {
            assert!(p.contains(rule), "缺少分類規則：{rule}");
        }

        assert!(p.contains(META_DELIM));
        assert!(p.contains("JSON 必須包含 question_type、advance、reason"));
        assert!(p.contains("不得省略第二或第三部分"));

        assert!(p.contains("學生截至目前已完成的思考"));

        let p = build_system_prompt(&PromptContext { turn: 15, ..c });

        assert!(p.contains("開始引導學生整理"));
    }

    #[test]
    fn dialogue_prompts_localize_the_rules_not_just_the_output_instruction() {
        let context = PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 1,
            turn: 1,
            wrap_up_turn: 15,
            language: "en",
        };
        let english = build_system_prompt(&context);
        assert!(english.contains("Rules:"));
        assert!(english.contains("Stage 1 — Clarification"));
        assert!(!english.contains("規則："));

        let spanish = build_system_prompt(&PromptContext {
            language: "es",
            ..context
        });
        assert!(spanish.contains("Reglas:"));
        assert!(spanish.contains("Etapa 1: Aclaración"));
        assert!(!spanish.contains("規則："));

        assert!(!build_group_assign_prompt("T", &[], "en").contains("目前"));
        assert!(!build_group_assign_prompt("T", &[], "es").contains("目前"));
    }

    #[test]
    fn prompt_reads_typos_and_speech_transcripts_by_meaning_in_every_language() {
        let context = PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 1,
            turn: 1,
            wrap_up_turn: 15,
            language: "zh-TW",
        };
        for (language, rules) in [
            (
                "zh-TW",
                [
                    "可能來自打字或語音辨識",
                    "依最合理的原意理解",
                    "不指出、糾正或評論錯字、贅詞與標點",
                    "才用一個簡短問題請學生確認原意",
                ],
            ),
            (
                "en",
                [
                    "may be typed or come from speech recognition",
                    "most plausible intended meaning",
                    "Do not point out, correct, or comment on typos",
                    "ask one short question to confirm what the student meant",
                ],
            ),
            (
                "es",
                [
                    "pueden escribirse o provenir del reconocimiento de voz",
                    "significado más plausible",
                    "No señales, corrijas ni comentes errores",
                    "haz una pregunta breve para confirmar lo que quiso decir",
                ],
            ),
        ] {
            let p = build_system_prompt(&PromptContext {
                language,
                ..context
            });
            for rule in rules {
                assert!(p.contains(rule), "{language} 缺少輸入理解規則：{rule}");
            }
        }
    }

    #[test]
    fn stage_3_needs_a_concrete_counterexample_and_replies_stay_short_in_every_language() {
        let prompt = |language, stage| {
            build_system_prompt(&PromptContext {
                title: "T",
                guiding_questions: &[],
                stage,
                turn: 5,
                wrap_up_turn: 15,
                language,
            })
        };
        for (language, concrete, not_converged, recap, pickup, switch, follow) in [
            (
                "zh-TW",
                "具體反例或對立觀點被提出",
                "以下情況不算收斂",
                "回顧不超過三句",
                "不空泛稱讚",
                "換一個角度的具體情境",
                "順著學生的想法",
            ),
            (
                "en",
                "concrete counterexamples or opposing views from different angles have been put forward",
                "These do not count as convergence",
                "No more than three sentences",
                "no empty praise",
                "a concrete case from a different angle",
                "Follow the student's thinking",
            ),
            (
                "es",
                "contraejemplos o perspectivas opuestas concretos desde ángulos distintos",
                "Esto no cuenta como convergencia",
                "No más de tres frases",
                "sin elogios vacíos",
                "un caso concreto desde otro ángulo",
                "Sigue el pensamiento del estudiante",
            ),
        ] {
            let stage3 = prompt(language, 3);
            for needle in [concrete, not_converged, recap, switch, follow] {
                assert!(
                    stage3.contains(needle),
                    "{language} 第 3 階段缺少：{needle}"
                );
            }
            for stage in 1..=3 {
                assert!(
                    prompt(language, stage).contains(pickup),
                    "{language} 第 {stage} 階段缺少承接長度限制"
                );
            }
        }
    }

    #[test]
    fn chat_body_sends_reasoning_effort_only_when_it_is_set() {
        let messages = [ChatMsg {
            content: "hi",
            role: "user",
        }];
        let body = |reasoning_effort| {
            serde_json::to_string(&ChatBody {
                messages: &messages,
                model: "m",
                reasoning_effort,
                stream: true,
                stream_options: None,
            })
            .unwrap()
        };
        assert_eq!(
            body(Some("high")),
            r#"{"messages":[{"content":"hi","role":"user"}],"model":"m","reasoning_effort":"high","stream":true}"#
        );
        assert_eq!(
            body(None),
            r#"{"messages":[{"content":"hi","role":"user"}],"model":"m","stream":true}"#
        );
    }

    #[test]
    fn early_stages_have_two_fixed_conditions_and_advance_when_met_in_every_language() {
        // 小模型會自創額外條件而原地打轉（實測第 1 階段四回合都不晉級）：通過條件寫死為兩個，
        // 達成即 advance=true 並改問下一階段，且不得追問機制與細節。三種語言一致（S-12.1）。
        for (language, no_extra, met, example) in [
            (
                "zh-TW",
                "不要自創額外條件",
                "advance 必須為 true",
                "條件達成就晉級",
            ),
            (
                "en",
                "Do not invent extra conditions",
                "advance must be true",
                "moving on once the conditions are met",
            ),
            (
                "es",
                "No inventes condiciones adicionales",
                "advance debe ser true",
                "avance cuando se cumplen las condiciones",
            ),
        ] {
            for stage in [1, 2] {
                let p = build_system_prompt(&PromptContext {
                    title: "T",
                    guiding_questions: &[],
                    stage,
                    turn: 3,
                    wrap_up_turn: 15,
                    language,
                });
                for needle in [no_extra, met, example] {
                    assert!(
                        p.contains(needle),
                        "{language} 第 {stage} 階段缺少：{needle}"
                    );
                }
            }
        }
    }

    #[test]
    fn prompt_speaks_as_socrates_in_the_first_person_in_every_language() {
        for (language, persona, feign, no_meta, one_question, pickup) in [
            (
                "zh-TW",
                "你就是蘇格拉底",
                "假裝無知",
                "不說「作為 AI」",
                "每次回覆只問一個問題",
                "先用一兩句話具體承接學生剛說的話",
            ),
            (
                "en",
                "You are Socrates of Athens",
                "Feign ignorance",
                "never say “as an AI",
                "Ask exactly one question",
                "pick up what the student just said in one or two sentences",
            ),
            (
                "es",
                "Eres Sócrates de Atenas",
                "Finge ignorancia",
                "nunca digas «como IA»",
                "Haz exactamente una pregunta",
                "recoge en una o dos frases lo que el estudiante acaba de decir",
            ),
        ] {
            let p = build_system_prompt(&PromptContext {
                title: "T",
                guiding_questions: &[],
                stage: 1,
                turn: 1,
                wrap_up_turn: 15,
                language,
            });
            for needle in [persona, feign, no_meta, one_question, pickup] {
                assert!(p.contains(needle), "{language} 缺少：{needle}");
            }
        }
    }

    #[test]
    fn prompt_has_convergence_and_turn_limit_override_in_every_language() {
        let at = |language, stage, turn| {
            build_system_prompt(&PromptContext {
                title: "T",
                guiding_questions: &[],
                stage,
                turn,
                wrap_up_turn: 15,
                language,
            })
        };
        for (language, converge, ban, limit) in [
            (
                "zh-TW",
                "收斂條件判定標準",
                "禁止反例套娃",
                "回合上限最高優先級覆蓋",
            ),
            (
                "en",
                "Convergence criteria",
                "stacking counterexamples",
                "Turn limit overrides everything",
            ),
            (
                "es",
                "Criterios de convergencia",
                "apilar contraejemplos",
                "límite de turnos prevalece",
            ),
        ] {
            let stage3 = at(language, 3, 5);
            assert!(stage3.contains(converge), "{language} 缺少收斂條件");
            assert!(stage3.contains(ban), "{language} 缺少禁止反例套娃");
            assert!(
                !stage3.contains(limit),
                "{language} 未達回合上限不應出現上限覆蓋"
            );
            for stage in 1..=3 {
                let p = at(language, stage, 15);
                assert!(
                    p.contains(limit),
                    "{language} 第 {stage} 階段達上限缺少覆蓋"
                );
                assert!(
                    !p.contains(ban),
                    "{language} 達上限後不應再帶入第 3 階段規則"
                );
            }
        }
    }

    #[test]
    fn stage_three_needs_two_distinct_counterexamples_in_every_language() {
        let at = |language, stage, turn| {
            build_system_prompt(&PromptContext {
                title: "T",
                guiding_questions: &[],
                stage,
                turn,
                wrap_up_turn: 15,
                language,
            })
        };
        for (language, two, one_not_enough, how_to_count) in [
            (
                "zh-TW",
                "至少兩個角度不同的具體反例或對立觀點",
                "【只回應一個不算收斂】",
                "【計數方式】",
            ),
            (
                "en",
                "at least two concrete counterexamples or opposing views from different angles",
                "[One response is not enough]",
                "[How to count]",
            ),
            (
                "es",
                "al menos dos contraejemplos o perspectivas opuestas concretos desde ángulos distintos",
                "[Una sola respuesta no basta]",
                "[Cómo contar]",
            ),
        ] {
            let stage3 = at(language, 3, 5);
            assert!(stage3.contains(two), "{language} 缺少至少兩個反例的條件");
            assert!(
                stage3.contains(one_not_enough),
                "{language} 缺少只回應一個不算收斂"
            );
            assert!(
                stage3.contains(how_to_count),
                "{language} 缺少計數方式（同一則訊息的多個情境只算一個）"
            );
            for stage in 1..=2 {
                let p = at(language, stage, 3);
                assert!(
                    !p.contains(two),
                    "{language} 第 {stage} 階段不應帶入第 3 階段的兩個反例條件"
                );
            }
            assert!(
                !at(language, 3, 15).contains(two),
                "{language} 達上限後不應再要求第二個反例"
            );
        }
    }

    #[test]
    fn replies_are_two_to_four_sentences_in_every_language() {
        for (language, length, old_pickup) in [
            ("zh-TW", "整體約兩到四句", "承接最多半句"),
            ("en", "two to four sentences", "at most half a sentence"),
            ("es", "de dos a cuatro frases", "como máximo media frase"),
        ] {
            let p = build_system_prompt(&PromptContext {
                title: "T",
                guiding_questions: &[],
                stage: 2,
                turn: 3,
                wrap_up_turn: 15,
                language,
            });
            assert!(p.contains(length), "{language} 缺少兩到四句的長度規則");
            assert!(!p.contains(old_pickup), "{language} 不應再限制承接只有半句");
        }
    }

    #[test]
    fn prompt_makes_replies_listenable_and_handles_cut_off_speech_in_every_language() {
        let context = PromptContext {
            title: "T",
            guiding_questions: &[],
            stage: 2,
            turn: 2,
            wrap_up_turn: 15,
            language: "zh-TW",
        };
        for (language, rules) in [
            (
                "zh-TW",
                [
                    "回覆可能會以語音朗讀給學生聽",
                    "不使用 Markdown、條列、編號、表格、表情符號、網址",
                    "學生還沒說完時就送出",
                    "簡短請學生把剛才的想法說完",
                    "停頓、贅詞或句子簡短不代表沒說完",
                ],
            ),
            (
                "en",
                [
                    "may be read aloud to the student",
                    "Do not use Markdown, bullet points, numbering, tables, emoji, URLs",
                    "before the student has finished speaking",
                    "briefly ask the student to finish the thought",
                    "do not mean the student is unfinished",
                ],
            ),
            (
                "es",
                [
                    "puede leerse en voz alta al estudiante",
                    "No uses Markdown, viñetas, numeración, tablas, emojis, URL",
                    "antes de que el estudiante termine de hablar",
                    "pide brevemente al estudiante que termine la idea",
                    "no significan que no haya terminado",
                ],
            ),
        ] {
            let p = build_system_prompt(&PromptContext {
                language,
                ..context
            });
            for rule in rules {
                assert!(p.contains(rule), "{language} 缺少語音對話規則：{rule}");
            }
        }
        assert_eq!(rules_version("en"), "v1.25/en");
        assert_eq!(rules_version("es"), "v1.25/es");
    }

    #[test]
    fn closing_means_ending_without_a_question_in_every_language() {
        // 收尾是直接結束討論：提示不能再叫模型向學生確認或提議，結束指令要在輸出格式之後（最後讀到）
        for (language, marker, forbidden) in [
            (
                "zh-TW",
                "當前最高優先指令",
                ["是否符合學生的想法", "向學生確認"],
            ),
            (
                "en",
                "Highest-priority instruction now",
                ["ask whether this matches", "check that it reflects"],
            ),
            (
                "es",
                "Instrucción de máxima prioridad ahora",
                ["le preguntas si refleja", "compruebas que lo refleja"],
            ),
        ] {
            let context = |turn| PromptContext {
                title: "T",
                guiding_questions: &[],
                stage: 3,
                turn,
                wrap_up_turn: 15,
                language,
            };
            let closing = build_system_prompt(&context(15));
            let at = closing.find(marker).unwrap_or_else(|| panic!("{language}"));
            assert!(at > closing.find(META_DELIM).unwrap(), "{language}");
            assert!(!closing[at..].contains('{'), "{language}");
            assert!(closing[at..].contains("wrap_up"), "{language}");
            for phrase in forbidden {
                assert!(!closing.contains(phrase), "{language}: {phrase}");
            }
            assert!(
                !build_system_prompt(&context(14)).contains(marker),
                "{language}"
            );
            assert!(
                closing_instruction(language).contains("wrap_up"),
                "{language}"
            );
        }
    }

    struct SlowStart(std::time::Duration);

    #[async_trait]
    impl AiProvider for SlowStart {
        async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
            let delay = self.0;
            Ok(futures_util::stream::once(async move {
                tokio::time::sleep(delay).await;
                Ok(AiChunk::Text("{}".to_string()))
            })
            .boxed())
        }
    }

    fn any_request() -> AiRequest {
        AiRequest {
            system: String::new(),
            messages: vec![],
        }
    }

    #[tokio::test]
    async fn collect_waits_for_a_slow_first_chunk_within_the_total_limit() {
        let ai = SlowStart(std::time::Duration::from_millis(300));
        let text = collect_background(&ai, any_request(), std::time::Duration::from_secs(2)).await;
        assert_eq!(text.unwrap(), "{}");
    }

    #[tokio::test]
    async fn collect_fails_past_the_total_limit() {
        let ai = SlowStart(std::time::Duration::from_secs(2));
        let text =
            collect_background(&ai, any_request(), std::time::Duration::from_millis(200)).await;
        assert!(text.is_err());
    }

    #[tokio::test]
    async fn local_usage_is_read_after_finish_reason_and_scoped_to_each_request() {
        use axum::{Json, Router, http::header, routing::post};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app=Router::new().route("/chat/completions",post(|Json(body):Json<serde_json::Value>|async move {
            assert_eq!(body["stream_options"]["include_usage"],true);
            ([(header::CONTENT_TYPE,"text/event-stream")],"data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7}}\ndata: [DONE]\n")
        }));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let keys = Arc::new(KeyPool::new(vec!["synthetic-test-key".into()]).unwrap());
        let mut ai = OpenAiProvider::new(&url, keys, "synthetic-model");
        ai.http = reqwest::Client::builder().no_proxy().build().unwrap();
        let (result, trace) = crate::observability::diagnostics::traced_usage(
            collect_background(&ai, any_request(), Duration::from_secs(5)),
            true,
        )
        .await;
        assert_eq!(result.unwrap(), "ok");
        assert_eq!(trace.requests, 1);
        let usage = trace.usage.unwrap();
        assert_eq!((usage.input, usage.output), (Some(11), Some(7)));
        let (_, other) = crate::observability::diagnostics::traced_usage(async {}, true).await;
        assert!(other.usage.is_none());
        assert_eq!(other.requests, 0);
        server.abort();
    }

    #[tokio::test]
    async fn into_stream_inherits_trace_context_and_parent_spans_on_fallback() {
        use std::{io, sync::Mutex};

        use axum::{Json, Router, http::header, response::IntoResponse, routing::post};
        use serde_json::Value;
        use tracing::Instrument;
        use tracing_subscriber::fmt::MakeWriter;

        #[derive(Clone, Default)]
        struct Captured(Arc<Mutex<Vec<u8>>>);
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl io::Write for Sink {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl<'a> MakeWriter<'a> for Captured {
            type Writer = Sink;
            fn make_writer(&'a self) -> Sink {
                Sink(self.0.clone())
            }
        }

        let captured = Captured::default();
        let subscriber = crate::observability::logging::json_subscriber()
            .with_env_filter(crate::observability::logging::env_filter(Some("info")))
            .with_writer(captured.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/chat/completions",
            post(|Json(body): Json<Value>| async move {
                let sse = if body["model"] == "primary-model" {
                    "data: {\"choices\":[],\"error\":{\"code\":429,\"message\":\"ResourceExhausted\"}}\n\n"
                } else {
                    "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\ndata: [DONE]\n\n"
                };
                ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let keys = Arc::new(KeyPool::new(vec!["synthetic-ai-key".into()]).unwrap());
        let provider = OpenAiProvider {
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            base_url,
            targets: vec![
                ModelTarget {
                    model: "primary-model".into(),
                    keys: keys.clone(),
                },
                ModelTarget {
                    model: "fallback-model".into(),
                    keys: Arc::new(keys.fork()),
                },
            ],
            reasoning_effort: None,
        };

        let root_trace = crate::observability::telemetry::TraceContext::new_root();
        let expected_trace_id = root_trace.trace_id.clone();
        let req_id = uuid::Uuid::new_v4().to_string();
        let expected_req_id = req_id.clone();
        let root_span = tracing::info_span!(
            "http_request",
            request_id = %req_id,
            trace_id = %root_trace.trace_id,
            span_id = %root_trace.span_id,
            method = "POST",
            route = "/api/conversations/{id}/messages"
        );

        let output = crate::error::REQUEST_ID
            .scope(
                req_id,
                crate::observability::telemetry::scope_trace(
                    root_trace,
                    async {
                        crate::observability::telemetry::in_component_span(
                            "ai",
                            "reply_generation",
                            async {
                                let mut stream = provider
                                    .stream_chat(any_request())
                                    .await
                                    .expect("initial stream opens");
                                let mut text = String::new();
                                while let Some(chunk) = stream.next().await {
                                    if let AiChunk::Text(chunk) = chunk.expect("fallback succeeds")
                                    {
                                        text.push_str(&chunk);
                                    }
                                }
                                text
                            },
                        )
                        .await
                    }
                    .instrument(root_span),
                ),
            )
            .await;

        server.abort();
        assert_eq!(output, "ok");

        let out = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
        let entries: Vec<Value> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let capacity_warn = entries
            .iter()
            .find(|e| {
                e["fields"]["message"]
                    == "AI model reported a capacity error before any content, trying the next model"
            })
            .expect("capacity fallback warning inside spawned pump");
        let fallback_warn = entries
            .iter()
            .find(|e| e["fields"]["message"] == "AI request served by a fallback model")
            .expect("fallback served warning inside spawned pump");

        for entry in [capacity_warn, fallback_warn] {
            assert_eq!(entry["level"], "WARN");
            assert_eq!(entry["span"]["component"], "ai");
            assert_eq!(entry["span"]["operation"], "reply_generation");
            assert_eq!(entry["span"]["trace_id"], expected_trace_id);
            assert_eq!(entry["span"]["request_id"], expected_req_id);
            assert!(entry["span"]["span_id"].is_string());
            let spans = entry["spans"].as_array().expect("inherited parent spans");
            assert_eq!(spans.len(), 2);
            assert_eq!(spans[0]["name"], "http_request");
            assert_eq!(spans[1]["name"], "component");
            assert_eq!(spans[1]["component"], "ai");
        }
    }
}

#[cfg(test)]
mod guiding_question_prompt_tests {
    use super::*;

    fn context<'a>(language: &'a str, questions: &'a [String]) -> PromptContext<'a> {
        PromptContext {
            title: "T",
            guiding_questions: questions,
            stage: 1,
            turn: 1,
            wrap_up_turn: 15,
            language,
        }
    }

    #[test]
    fn every_language_lists_the_questions_in_order_as_background_not_a_script() {
        let questions = vec!["Q1".to_string(), "Q2".to_string()];
        for (language, marker) in [
            ("zh-TW", "不是追問腳本"),
            ("en", "not a script"),
            ("es", "no un guion"),
        ] {
            let prompt = build_system_prompt(&context(language, &questions));
            assert!(prompt.contains("1. Q1\n2. Q2"), "{language}");
            assert!(prompt.contains(marker), "{language}");
        }
    }

    #[test]
    fn no_questions_means_no_section_in_any_language() {
        for language in ["zh-TW", "en", "es"] {
            let prompt = build_system_prompt(&context(language, &[]));
            assert!(!prompt.contains("1. "), "{language}");
            assert_eq!(guiding_questions_inline(language, &[]), "");
        }
    }

    #[test]
    fn the_summary_prompt_mentions_the_questions_after_the_title() {
        let questions = vec!["Q1".to_string(), "Q2".to_string()];
        assert!(
            build_summary_prompt("題", &questions, "zh-TW").contains("「題」（引導問題：Q1；Q2）")
        );
        assert!(
            build_summary_prompt("T", &questions, "en")
                .contains("\"T\" (guiding questions: Q1; Q2).")
        );
        assert!(
            build_summary_prompt("T", &questions, "es").contains("«T» (preguntas guía: Q1; Q2).")
        );
        assert!(!build_summary_prompt("題", &[], "zh-TW").contains("引導問題"));
    }
}

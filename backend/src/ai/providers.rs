//! 名單寫死在程式裡，不跟著 genai 升級增加，也不開放自訂 base URL：每家只用「單一 API key＋固定 https 端點」。
//! 排除 ollama 與 ollama_cloud、omlx（本機端點，SSRF）、vertex、bedrock、github_copilot、opencode_go（不是單一 key），
//! `openai_resp` 併入 OpenAI（名單只用 Chat Completions）。cohere 走自己的協定，這一版不納入。
//!
//! 兩種探測都有逾時，也不記錄 key 或回應內容：`verify_key` 只呼叫不產生費用的查詢端點、不送對話內容；
//! `verify_model` 送一次最小的串流與一次 JSON 結構化輸出請求，轉接供應商再加一次照 JSON schema 回覆的串流
//! （內容是固定的探測字串）。

use std::time::Duration;

use serde_json::json;
use tokio_stream::StreamExt;

use crate::{
    ai::genai_provider::{AdapterKind, AiTarget, GenaiClient, GenaiProvider, is_gateway},
    ai::{
        AiChunk, AiError, AiProvider, AiRequest, AiStream, ChatRole, ChatTurn, ReplySchema,
        StructuredRequest,
    },
    observability::diagnostics::Failure,
    off_topic::{Input, Method, decisions},
};

#[derive(Debug, Clone, Copy)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub adapter: AdapterKind,
    /// 固定的公開 https 端點，以 `/` 結尾。
    pub endpoint: &'static str,
}

const PROVIDERS: [Provider; 11] = [
    Provider {
        id: "openai",
        name: "OpenAI",
        adapter: AdapterKind::OpenAI,
        endpoint: "https://api.openai.com/v1/",
    },
    Provider {
        id: "anthropic",
        name: "Anthropic",
        adapter: AdapterKind::Anthropic,
        endpoint: "https://api.anthropic.com/v1/",
    },
    Provider {
        id: "gemini",
        name: "Google Gemini",
        adapter: AdapterKind::Gemini,
        endpoint: "https://generativelanguage.googleapis.com/v1beta/",
    },
    Provider {
        id: "groq",
        name: "Groq",
        adapter: AdapterKind::Groq,
        endpoint: "https://api.groq.com/openai/v1/",
    },
    Provider {
        id: "deepseek",
        name: "DeepSeek",
        adapter: AdapterKind::DeepSeek,
        endpoint: "https://api.deepseek.com/v1/",
    },
    Provider {
        id: "xai",
        name: "xAI",
        adapter: AdapterKind::Xai,
        endpoint: "https://api.x.ai/v1/",
    },
    Provider {
        id: "mistral",
        name: "Mistral AI",
        adapter: AdapterKind::Mistral,
        endpoint: "https://api.mistral.ai/v1/",
    },
    Provider {
        id: "together",
        name: "Together AI",
        adapter: AdapterKind::Together,
        endpoint: "https://api.together.xyz/v1/",
    },
    Provider {
        id: "fireworks",
        name: "Fireworks AI",
        adapter: AdapterKind::Fireworks,
        endpoint: "https://api.fireworks.ai/inference/v1/",
    },
    Provider {
        id: "openrouter",
        name: "OpenRouter",
        adapter: AdapterKind::OpenRouter,
        endpoint: "https://openrouter.ai/api/v1/",
    },
    Provider {
        id: "nebius",
        name: "Nebius",
        adapter: AdapterKind::Nebius,
        endpoint: "https://api.tokenfactory.nebius.com/v1/",
    },
];

impl Provider {
    /// 會把對話再轉給其他公司，見 [`is_gateway`]。
    pub fn is_gateway(&self) -> bool {
        is_gateway(self.adapter)
    }
}

pub fn providers() -> &'static [Provider] {
    &PROVIDERS
}

pub fn find(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

pub const KEY_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
pub const MODEL_STEP_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheck {
    Usable,
    ConnectionFailed,
}

/// key 認證測試：只呼叫模型清單端點（OpenRouter 是查詢 key 的端點）。成功、額度不足（402）與頻率限制（429）都算可用（key 本身有效）；
/// key 無效或已撤銷、其他錯誤、逾時都算連線失敗。
pub async fn verify_key(provider: &Provider, key: &str) -> KeyCheck {
    verify_key_at(provider.endpoint, provider.adapter, key, KEY_CHECK_TIMEOUT).await
}

#[async_trait::async_trait]
pub trait KeyVerifier: Send + Sync {
    async fn verify_key(&self, provider: &Provider, key: &str) -> KeyCheck;
}

pub struct HttpKeyVerifier;

#[async_trait::async_trait]
impl KeyVerifier for HttpKeyVerifier {
    async fn verify_key(&self, provider: &Provider, key: &str) -> KeyCheck {
        verify_key(provider, key).await
    }
}

#[async_trait::async_trait]
pub trait ModelVerifier: Send + Sync {
    async fn verify_model(
        &self,
        provider: &Provider,
        model: &str,
        key: &str,
    ) -> Result<(), ModelCheckError>;

    /// 離題檢查要用的模型：回傳可行的呼叫方式。
    async fn verify_off_topic_model(
        &self,
        provider: &Provider,
        model: &str,
        key: &str,
    ) -> Result<Method, ModelCheckError>;
}

pub struct HttpModelVerifier;

#[async_trait::async_trait]
impl ModelVerifier for HttpModelVerifier {
    async fn verify_model(
        &self,
        provider: &Provider,
        model: &str,
        key: &str,
    ) -> Result<(), ModelCheckError> {
        verify_model(provider, model, key).await
    }

    async fn verify_off_topic_model(
        &self,
        provider: &Provider,
        model: &str,
        key: &str,
    ) -> Result<Method, ModelCheckError> {
        verify_off_topic_model_at(provider, provider.endpoint, model, key, MODEL_STEP_TIMEOUT).await
    }
}

/// 供應商有決策 API 時先試它，不行再試一般模型的 JSON 輸出；送出的內容都是固定的探測字串。
async fn verify_off_topic_model_at(
    provider: &Provider,
    endpoint: &str,
    model: &str,
    key: &str,
    step_timeout: Duration,
) -> Result<Method, ModelCheckError> {
    if decisions::supports(provider.id) {
        let probe = decisions::probability(provider.id, endpoint, key, model, Input::probe());
        match tokio::time::timeout(step_timeout, probe).await {
            Ok(Ok(_)) => return Ok(Method::Decisions),
            Ok(Err(e)) if e.class == Failure::InvalidKey => {
                return Err(ModelCheckError::AuthFailed);
            }
            _ => {}
        }
    }
    let client = GenaiClient::new().map_err(|_| ModelCheckError::Other)?;
    let target = client.provider(AiTarget::new(provider.adapter, endpoint, model, key));
    retry_transient(|| probe_json(&target, step_timeout)).await?;
    Ok(Method::Json)
}

async fn verify_key_at(
    endpoint: &str,
    adapter: AdapterKind,
    key: &str,
    timeout: Duration,
) -> KeyCheck {
    let Ok(client) = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return KeyCheck::ConnectionFailed;
    };
    // OpenRouter 的文件示範不帶 key 就能列模型，列得出來不代表 key 有效
    let path = match adapter {
        AdapterKind::OpenRouter => "key",
        _ => "models",
    };
    let request = authenticated(client.get(format!("{endpoint}{path}")), adapter, key);
    match request.send().await {
        Ok(response) => {
            let status = response.status();
            if status.is_success() || matches!(status.as_u16(), 402 | 429) {
                KeyCheck::Usable
            } else {
                KeyCheck::ConnectionFailed
            }
        }
        Err(_) => KeyCheck::ConnectionFailed,
    }
}

/// 各家文件上的認證方式；key 只放標頭，不放網址。
fn authenticated(
    request: reqwest::RequestBuilder,
    adapter: AdapterKind,
    key: &str,
) -> reqwest::RequestBuilder {
    match adapter {
        AdapterKind::Anthropic => request
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01"),
        AdapterKind::Gemini => request.header("x-goog-api-key", key),
        _ => request.bearer_auth(key),
    }
}

pub const MODEL_LIST_MAX: usize = 500;
const MODEL_ID_MAX_CHARS: usize = 200;
const MODEL_LIST_MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListUnavailable;

/// 取供應商的模型清單，只當輸入建議；儲存時仍以 `verify_model` 驗證。
pub async fn list_models(provider: &Provider, key: &str) -> Result<Vec<String>, ListUnavailable> {
    list_models_at(provider.endpoint, provider.adapter, key, KEY_CHECK_TIMEOUT).await
}

#[async_trait::async_trait]
pub trait ModelLister: Send + Sync {
    async fn list_models(
        &self,
        provider: &Provider,
        key: &str,
    ) -> Result<Vec<String>, ListUnavailable>;
}

pub struct HttpModelLister;

#[async_trait::async_trait]
impl ModelLister for HttpModelLister {
    async fn list_models(
        &self,
        provider: &Provider,
        key: &str,
    ) -> Result<Vec<String>, ListUnavailable> {
        list_models(provider, key).await
    }
}

async fn list_models_at(
    endpoint: &str,
    adapter: AdapterKind,
    key: &str,
    timeout: Duration,
) -> Result<Vec<String>, ListUnavailable> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| ListUnavailable)?;
    // 各家預設只回一小頁，要求一次拿到最多
    let query: &[(&str, &str)] = match adapter {
        AdapterKind::Anthropic => &[("limit", "1000")],
        AdapterKind::Gemini => &[("pageSize", "1000")],
        AdapterKind::OpenRouter => &[
            ("supported_parameters", STRUCTURED_OUTPUTS),
            ("limit", "1000"),
        ],
        _ => &[],
    };
    let response = authenticated(client.get(format!("{endpoint}models")), adapter, key)
        .query(query)
        .send()
        .await
        .map_err(|_| ListUnavailable)?;
    if !response.status().is_success()
        || response.content_length() > Some(MODEL_LIST_MAX_BYTES as u64)
    {
        return Err(ListUnavailable);
    }
    let bytes = response.bytes().await.map_err(|_| ListUnavailable)?;
    if bytes.len() > MODEL_LIST_MAX_BYTES {
        return Err(ListUnavailable);
    }
    let body: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| ListUnavailable)?;
    Ok(parse_models(adapter, &body))
}

/// OpenRouter 用來標示「支援 JSON schema」的參數名稱。
const STRUCTURED_OUTPUTS: &str = "structured_outputs";

/// 供應商清單裡明顯不是文字對話的模型名稱片段（嵌入、語音、即時／音訊、圖片、影片、審核、重排，
/// 以及舊的補全模型）。教師 key 只用在文字對話，所以不列出這些；只是建議用的過濾，
/// 漏掉或多列都不影響儲存時的驗證（仍可手動輸入）。
const NON_CHAT_MARKERS: [&str; 23] = [
    "embed",
    "bge-",
    "-e5-",
    "/e5-",
    "whisper",
    "tts",
    "speech",
    "audio",
    "realtime",
    "-live",
    "transcribe",
    "dall-e",
    "image",
    "imagen",
    "sora",
    "video",
    "veo",
    "moderation",
    "rerank",
    "gpt-3.5-turbo-instruct",
    "davinci",
    "babbage",
    "aqa",
];

/// 從供應商的回應取出模型 ID：Gemini 是 `models[].name`（去掉 `models/`，且要支援 `generateContent`），
/// 其餘是 `data[].id`（OpenRouter 只留標示支援 JSON schema 的）。去除重複、不合規的 ID 與非對話模型，排序後最多 `MODEL_LIST_MAX` 個。
fn parse_models(adapter: AdapterKind, body: &serde_json::Value) -> Vec<String> {
    let mut ids: Vec<String> = if adapter == AdapterKind::Gemini {
        body["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| {
                m["supportedGenerationMethods"]
                    .as_array()
                    .is_none_or(|methods| methods.iter().any(|x| x == "generateContent"))
            })
            .filter_map(|m| m["name"].as_str())
            .map(|name| name.strip_prefix("models/").unwrap_or(name).to_owned())
            .collect()
    } else {
        body["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| {
                adapter != AdapterKind::OpenRouter
                    || m["supported_parameters"]
                        .as_array()
                        .is_some_and(|p| p.iter().any(|x| x == STRUCTURED_OUTPUTS))
            })
            .filter_map(|m| m["id"].as_str())
            .map(str::to_owned)
            .collect()
    };
    ids.retain(|id| {
        let lower = id.to_lowercase();
        !id.is_empty()
            && id.chars().count() <= MODEL_ID_MAX_CHARS
            && !id.chars().any(|c| c.is_whitespace() || c.is_control())
            && !NON_CHAT_MARKERS.iter().any(|m| lower.contains(m))
    });
    ids.sort();
    ids.dedup();
    ids.truncate(MODEL_LIST_MAX);
    ids
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelCheckError {
    AuthFailed,
    ModelNotFound,
    StreamingUnsupported,
    StructuredOutputUnsupported,
    Other,
}

impl ModelCheckError {
    pub fn code(self) -> &'static str {
        match self {
            Self::AuthFailed => "auth_failed",
            Self::ModelNotFound => "model_not_found",
            Self::StreamingUnsupported => "streaming_unsupported",
            Self::StructuredOutputUnsupported => "structured_output_unsupported",
            Self::Other => "other",
        }
    }
}

/// 模型驗證：對（供應商、模型、key）送一次最小的串流請求與一次 JSON 結構化輸出請求，兩者都成功才通過。
/// 轉接供應商（見 [`is_gateway`]）另外要能在串流時照 JSON schema 回覆。
pub async fn verify_model(
    provider: &Provider,
    model: &str,
    key: &str,
) -> Result<(), ModelCheckError> {
    verify_model_at(
        provider.endpoint,
        provider.adapter,
        model,
        key,
        MODEL_STEP_TIMEOUT,
    )
    .await
}

async fn verify_model_at(
    endpoint: &str,
    adapter: AdapterKind,
    model: &str,
    key: &str,
    step_timeout: Duration,
) -> Result<(), ModelCheckError> {
    let client = GenaiClient::new().map_err(|_| ModelCheckError::Other)?;
    let provider = client.provider(AiTarget::new(adapter, endpoint, model, key));

    // 供應商偶發的 503／429／連線中斷不代表模型不能用：每一步最多嘗試 `PROBE_ATTEMPTS` 次，
    // 認證失敗、模型不存在這類確定的結果不重試。
    retry_transient(|| probe_stream(&provider, is_gateway(adapter), step_timeout)).await?;
    if is_gateway(adapter) {
        retry_transient(|| probe_structured_stream(&provider, step_timeout)).await?;
    }
    retry_transient(|| probe_json(&provider, step_timeout)).await
}

const PROBE_ATTEMPTS: usize = 3;
const PROBE_RETRY_DELAY: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_millis(800)
};

struct ProbeFailure {
    reason: ModelCheckError,
    transient: bool,
}

impl ProbeFailure {
    fn definitive(reason: ModelCheckError) -> Self {
        Self {
            reason,
            transient: false,
        }
    }

    /// 暫時性錯誤：供應商 5xx／429／連線失敗（不含逾時，逾時已等滿一個步驟時限）。
    fn from_ai_error(e: &AiError, reason: ModelCheckError) -> Self {
        let transient = e.class == Failure::ConnectionFailed
            || e.http_status
                .is_some_and(|s| s == 429 || ((500..=599).contains(&s) && s != 504));
        Self { reason, transient }
    }
}

async fn retry_transient<F, Fut>(mut attempt: F) -> Result<(), ModelCheckError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<(), ProbeFailure>>,
{
    let mut tries = 0;
    loop {
        tries += 1;
        match attempt().await {
            Ok(()) => return Ok(()),
            Err(f) if f.transient && tries < PROBE_ATTEMPTS => {
                tokio::time::sleep(PROBE_RETRY_DELAY).await;
            }
            Err(f) => return Err(f.reason),
        }
    }
}

async fn probe_stream(
    provider: &GenaiProvider,
    gateway: bool,
    step_timeout: Duration,
) -> Result<(), ProbeFailure> {
    let step = collect_text(provider.stream_chat(AiRequest {
        system: "Reply with the single word OK.".into(),
        messages: vec![ChatTurn {
            role: ChatRole::User,
            content: "ping".into(),
        }],
    }));
    match tokio::time::timeout(step_timeout, step).await {
        Err(_) => Err(ProbeFailure::definitive(ModelCheckError::Other)),
        Ok(Ok(text)) if !text.is_empty() => Ok(()),
        Ok(Ok(_)) => Err(ProbeFailure::definitive(
            ModelCheckError::StreamingUnsupported,
        )),
        Ok(Err(e)) => {
            let reason = match (e.class, e.http_status) {
                (Failure::InvalidKey, _) => ModelCheckError::AuthFailed,
                (_, Some(404)) => ModelCheckError::ModelNotFound,
                // OpenRouter 對不存在的模型 ID 回 400（`… is not a valid model ID`）
                (_, Some(400)) if gateway => ModelCheckError::ModelNotFound,
                // 供應商回 200 卻不是事件串流
                (Failure::InvalidOutput, _) => ModelCheckError::StreamingUnsupported,
                _ => ModelCheckError::Other,
            };
            Err(ProbeFailure::from_ai_error(&e, reason))
        }
    }
}

/// 串流時會不會照 JSON schema 回覆。提示故意不提格式，只聽提示、忽略 schema 的模型過不了。
/// 走到這裡時一般串流已經成功，所以找不到可轉的公司（404、503）代表沒有一家支援 schema。
async fn probe_structured_stream(
    provider: &GenaiProvider,
    step_timeout: Duration,
) -> Result<(), ProbeFailure> {
    let step = collect_text(provider.stream_chat_structured(
        AiRequest {
            system: "Answer the question.".into(),
            messages: vec![ChatTurn {
                role: ChatRole::User,
                content: "Is ice cold?".into(),
            }],
        },
        ReplySchema {
            name: "probe".into(),
            schema: probe_schema(),
        },
    ));
    match tokio::time::timeout(step_timeout, step).await {
        Err(_) => Err(ProbeFailure::definitive(ModelCheckError::Other)),
        Ok(Ok(text)) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(reply) if reply["ok"].is_boolean() => Ok(()),
            _ => Err(ProbeFailure::definitive(
                ModelCheckError::StructuredOutputUnsupported,
            )),
        },
        Ok(Err(e)) => {
            let reason = match (e.class, e.http_status) {
                (Failure::InvalidKey, _) => ModelCheckError::AuthFailed,
                (_, Some(400 | 404 | 422 | 503)) | (Failure::InvalidOutput, _) => {
                    ModelCheckError::StructuredOutputUnsupported
                }
                _ => ModelCheckError::Other,
            };
            Err(ProbeFailure::from_ai_error(&e, reason))
        }
    }
}

/// 開啟串流並收完所有文字。
async fn collect_text(
    open: impl Future<Output = Result<AiStream, AiError>>,
) -> Result<String, AiError> {
    let mut stream = open.await?;
    let mut text = String::new();
    while let Some(item) = stream.next().await {
        if let AiChunk::Text(t) = item? {
            text.push_str(&t);
        }
    }
    Ok(text)
}

fn probe_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {"ok": {"type": "boolean"}},
        "required": ["ok"],
        "additionalProperties": false
    })
}

async fn probe_json(provider: &GenaiProvider, step_timeout: Duration) -> Result<(), ProbeFailure> {
    let step = provider.complete_json(StructuredRequest {
        system: "Return the JSON object {\"ok\": true}.".into(),
        input: json!({"probe": "ping"}),
        schema: probe_schema(),
        name: "probe".into(),
    });
    match tokio::time::timeout(step_timeout, step).await {
        Err(_) => Err(ProbeFailure::definitive(ModelCheckError::Other)),
        Ok(Ok(done)) => {
            if serde_json::from_str::<serde_json::Value>(&done.content).is_ok_and(|v| v.is_object())
            {
                Ok(())
            } else {
                Err(ProbeFailure::definitive(
                    ModelCheckError::StructuredOutputUnsupported,
                ))
            }
        }
        Ok(Err(e)) => {
            let reason = match (e.class, e.http_status) {
                (Failure::InvalidKey, _) => ModelCheckError::AuthFailed,
                (_, Some(404)) => ModelCheckError::ModelNotFound,
                // 400 多半是參數不被接受（例如 response_format）
                (_, Some(400)) | (Failure::InvalidOutput, _) => {
                    ModelCheckError::StructuredOutputUnsupported
                }
                _ => ModelCheckError::Other,
            };
            Err(ProbeFailure::from_ai_error(&e, reason))
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod off_topic_model_tests {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};

    use super::*;

    async fn verify(decisions: StatusCode, chat: StatusCode) -> Result<Method, ModelCheckError> {
        let answers = json!({"answers": [{"name": "off_topic", "probability": 0.1}]});
        let completion = json!({
            "id": "x", "object": "chat.completion", "model": "m",
            "choices": [{"index": 0, "finish_reason": "stop",
                         "message": {"role": "assistant", "content": "{\"ok\":true}"}}],
        });
        let app = Router::new()
            .route(
                "/v1/decisions",
                post(move || async move { (decisions, Json(answers)).into_response() }),
            )
            .route(
                "/v1/chat/completions",
                post(move || async move { (chat, Json(completion)).into_response() }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        verify_off_topic_model_at(
            find("openai").unwrap(),
            &endpoint,
            "m",
            "synthetic-key",
            MODEL_STEP_TIMEOUT,
        )
        .await
    }

    #[tokio::test]
    async fn the_decision_api_is_preferred_and_json_output_is_the_fallback() {
        let (ok, missing) = (StatusCode::OK, StatusCode::NOT_FOUND);
        assert_eq!(verify(ok, missing).await, Ok(Method::Decisions));
        assert_eq!(verify(missing, ok).await, Ok(Method::Json));
        assert_eq!(
            verify(missing, missing).await,
            Err(ModelCheckError::ModelNotFound)
        );
        assert_eq!(
            verify(StatusCode::UNAUTHORIZED, ok).await,
            Err(ModelCheckError::AuthFailed)
        );
    }
}

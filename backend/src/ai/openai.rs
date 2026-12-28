use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Serialize;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use super::{
    AiChunk, AiError, AiProvider, AiRequest, AiStream, ChatRole, StructuredCompletion,
    StructuredRequest,
    key_pool::{KeyPool, Lease, parse_retry_after},
};

#[derive(Clone)]
pub struct OpenAiProvider {
    pub(super) http: reqwest::Client,
    pub(super) base_url: String,
    /// 第一個是主模型，其後是備援模型（依序）；每個模型各有自己的 key 池冷卻狀態
    pub(super) targets: Vec<ModelTarget>,
    pub(super) reasoning_effort: Option<String>,
}

#[derive(Clone)]
pub(super) struct ModelTarget {
    pub(super) model: String,
    pub(super) keys: Arc<KeyPool>,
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

    /// 供契約測試建立不經由代理伺服器的本地客戶端。
    #[doc(hidden)]
    pub fn with_no_proxy(mut self) -> Self {
        self.http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("static HTTP configuration");
        self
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
    async fn acquire_key(keys: &KeyPool, is_last_model: bool) -> Result<Lease, AiError> {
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

#[doc(hidden)]
#[derive(Serialize)]
pub struct ChatBody<'a> {
    pub messages: &'a [ChatMsg<'a>],
    pub model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<&'a str>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_options: Option<serde_json::Value>,
}

#[doc(hidden)]
#[derive(Serialize)]
pub struct ChatMsg<'a> {
    pub content: &'a str,
    pub role: &'static str,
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

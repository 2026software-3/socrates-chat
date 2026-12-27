use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, Response, StatusCode, Uri, header},
};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use tracing_subscriber::fmt::MakeWriter;

use super::*;
use crate::{
    ai::{AiChunk, ChatRole, ChatTurn},
    observability::diagnostics::Failure,
    observability::logging,
};

const MODEL: &str = "the-model";
const KEY: &str = "sk-test-KEYSENTINEL";
const SYSTEM_TEXT: &str = "SYSTEMPROMPT-SENTINEL 你是蘇格拉底";
const STUDENT_TEXT: &str = "STUDENTMSG-SENTINEL 我覺得存在主義很難懂";
const PROVIDER_BODY: &str = "PROVIDERBODY-SENTINEL";
const SENTINELS: [&str; 4] = [KEY, SYSTEM_TEXT, STUDENT_TEXT, PROVIDER_BODY];
const JSON_TEXT: &str = r#"{"zz_marker_field":"ok"}"#;

#[derive(Clone, Copy, Debug)]
enum Family {
    OpenAi,
    Anthropic,
    Gemini,
}

const FAMILIES: [Family; 3] = [Family::OpenAi, Family::Anthropic, Family::Gemini];

fn sse(event: Option<&str>, data: Value) -> String {
    match event {
        Some(e) => format!("event: {e}\ndata: {data}\n\n"),
        None => format!("data: {data}\n\n"),
    }
}

impl Family {
    fn adapter(self) -> AdapterKind {
        match self {
            Self::OpenAi => AdapterKind::OpenAI,
            Self::Anthropic => AdapterKind::Anthropic,
            Self::Gemini => AdapterKind::Gemini,
        }
    }

    /// 各供應商文件上的認證方式（與 genai 的實作無關）。
    fn authenticated(self, h: &HeaderMap) -> bool {
        let get = |name: &str| h.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        match self {
            Self::OpenAi => get("authorization").is_some_and(|v| v == format!("Bearer {KEY}")),
            Self::Anthropic => get("x-api-key").as_deref() == Some(KEY),
            Self::Gemini => get("x-goog-api-key").as_deref() == Some(KEY),
        }
    }

    fn stream_body(self, usage: bool) -> String {
        match self {
            Self::OpenAi => {
                let mut b = String::new();
                for t in ["你", "好"] {
                    b += &sse(
                        None,
                        json!({"id":"c","object":"chat.completion.chunk","model":MODEL,
                            "choices":[{"index":0,"delta":{"role":"assistant","content":t}}]}),
                    );
                }
                b += &sse(
                    None,
                    json!({"id":"c","object":"chat.completion.chunk","model":MODEL,
                        "choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
                );
                if usage {
                    b += &sse(
                        None,
                        json!({"id":"c","object":"chat.completion.chunk","model":MODEL,"choices":[],
                            "usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18}}),
                    );
                }
                b + "data: [DONE]\n\n"
            }
            Self::Anthropic => {
                let start_usage = if usage {
                    json!({"input_tokens":11,"output_tokens":1})
                } else {
                    json!({})
                };
                let mut b = sse(
                    Some("message_start"),
                    json!({"type":"message_start","message":{"id":"m","type":"message",
                        "role":"assistant","model":MODEL,"content":[],"usage":start_usage}}),
                );
                b += &sse(
                    Some("content_block_start"),
                    json!({"type":"content_block_start","index":0,
                        "content_block":{"type":"text","text":""}}),
                );
                for t in ["你", "好"] {
                    b += &sse(
                        Some("content_block_delta"),
                        json!({"type":"content_block_delta","index":0,
                            "delta":{"type":"text_delta","text":t}}),
                    );
                }
                b += &sse(
                    Some("content_block_stop"),
                    json!({"type":"content_block_stop","index":0}),
                );
                let delta_usage = if usage {
                    json!({"output_tokens":7})
                } else {
                    json!({})
                };
                b += &sse(
                    Some("message_delta"),
                    json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},
                        "usage":delta_usage}),
                );
                b + &sse(Some("message_stop"), json!({"type":"message_stop"}))
            }
            Self::Gemini => {
                let mut b = sse(
                    None,
                    json!({"candidates":[{"content":{"role":"model","parts":[{"text":"你"}]}}]}),
                );
                let mut last = json!({"candidates":[{"content":{"role":"model",
                    "parts":[{"text":"好"}]},"finishReason":"STOP"}]});
                if usage {
                    last["usageMetadata"] = json!({"promptTokenCount":11,
                        "candidatesTokenCount":7,"totalTokenCount":18});
                }
                b += &sse(None, last);
                b
            }
        }
    }

    fn json_body(self, text: &str) -> String {
        match self {
            Self::OpenAi => json!({"id":"c","object":"chat.completion","model":MODEL,
                "choices":[{"index":0,"message":{"role":"assistant","content":text},
                    "finish_reason":"stop"}],
                "usage":{"prompt_tokens":11,"completion_tokens":7,"total_tokens":18}}),
            Self::Anthropic => json!({"id":"m","type":"message","role":"assistant","model":MODEL,
                "content":[{"type":"text","text":text}],"stop_reason":"end_turn",
                "usage":{"input_tokens":11,"output_tokens":7}}),
            Self::Gemini => json!({"candidates":[{"content":{"role":"model",
                "parts":[{"text":text}]},"finishReason":"STOP"}],
                "usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":7,
                    "totalTokenCount":18},"modelVersion":MODEL}),
        }
        .to_string()
    }
}

#[derive(Clone)]
enum Reply {
    Body {
        status: u16,
        content_type: &'static str,
        body: String,
        headers: Vec<(&'static str, &'static str)>,
    },
    /// 送出第一段後等 gate 被 notify 才斷線；gate 由測試端在讀到文字後放行。
    StreamThenAbort(String, Arc<tokio::sync::Notify>),
}

impl Reply {
    fn stream(body: String) -> Self {
        Self::Body {
            status: 200,
            content_type: "text/event-stream",
            body,
            headers: vec![],
        }
    }
    fn json(body: String) -> Self {
        Self::Body {
            status: 200,
            content_type: "application/json",
            body,
            headers: vec![],
        }
    }
    fn failure(status: u16, headers: Vec<(&'static str, &'static str)>, body: String) -> Self {
        Self::Body {
            status,
            content_type: "application/json",
            body,
            headers,
        }
    }
}

#[derive(Debug, Clone)]
struct Seen {
    uri: String,
    headers: HeaderMap,
    body: String,
}

type Requests = Arc<Mutex<Vec<Seen>>>;

#[derive(Clone)]
struct Srv {
    reply: Reply,
    seen: Requests,
}

async fn handle(State(s): State<Srv>, uri: Uri, headers: HeaderMap, body: Bytes) -> Response<Body> {
    s.seen.lock().unwrap().push(Seen {
        uri: uri.to_string(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    match s.reply {
        Reply::Body {
            status,
            content_type,
            body,
            headers,
        } => {
            let mut b = Response::builder()
                .status(StatusCode::from_u16(status).unwrap())
                .header(header::CONTENT_TYPE, content_type);
            for (k, v) in headers {
                b = b.header(k, v);
            }
            b.body(Body::from(body)).unwrap()
        }
        Reply::StreamThenAbort(first, gate) => {
            // 等客戶端讀到第一段（gate）才斷線；馬上斷會讓 TCP RST 把客戶端還沒讀的資料丟掉
            let body = stream::once(async move { Ok::<_, io::Error>(Bytes::from(first)) }).chain(
                stream::once(async move {
                    gate.notified().await;
                    Err(io::Error::other("connection reset"))
                }),
            );
            Response::builder()
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(body))
                .unwrap()
        }
    }
}

async fn spawn(reply: Reply) -> (String, Requests) {
    let seen: Requests = Arc::default();
    let app = Router::new().fallback(handle).with_state(Srv {
        reply,
        seen: seen.clone(),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/api/v1/"), seen)
}

fn provider(family: Family, endpoint: &str) -> GenaiProvider {
    GenaiClient::new()
        .unwrap()
        .provider(AiTarget::new(family.adapter(), endpoint, MODEL, KEY))
}

fn chat_request() -> AiRequest {
    AiRequest {
        system: SYSTEM_TEXT.into(),
        messages: vec![ChatTurn {
            role: ChatRole::User,
            content: STUDENT_TEXT.into(),
        }],
    }
}

fn json_request() -> StructuredRequest {
    StructuredRequest {
        system: SYSTEM_TEXT.into(),
        input: json!({"student": STUDENT_TEXT}),
        schema: json!({"type":"object",
            "properties":{"zz_marker_field":{"type":"string"}},
            "required":["zz_marker_field"],"additionalProperties":false}),
        name: "test_schema".into(),
    }
}

async fn drain(provider: &GenaiProvider) -> (String, Option<AiError>) {
    drain_releasing(provider, &tokio::sync::Notify::new()).await
}

/// 每收到一段文字就 notify，讓假伺服器在客戶端確實讀到內容後才斷線（不靠睡眠）。
async fn drain_releasing(
    provider: &GenaiProvider,
    gate: &tokio::sync::Notify,
) -> (String, Option<AiError>) {
    let mut stream = match provider.stream_chat(chat_request()).await {
        Ok(s) => s,
        Err(e) => return (String::new(), Some(e)),
    };
    let mut text = String::new();
    while let Some(item) = stream.next().await {
        match item {
            Ok(AiChunk::Text(t)) => {
                text.push_str(&t);
                gate.notify_one();
            }
            Ok(AiChunk::ReasoningStarted) => {}
            Err(e) => return (text, Some(e)),
        }
    }
    (text, None)
}

fn assert_clean(error: &AiError, context: &str) {
    let shown = format!("{error:?}");
    for s in SENTINELS {
        assert!(!shown.contains(s), "{context}: error leaks {s}: {shown}");
    }
}

#[tokio::test]
async fn streams_text_with_the_explicit_key_model_and_messages_for_every_family() {
    for family in FAMILIES {
        let (endpoint, seen) = spawn(Reply::stream(family.stream_body(false))).await;
        let (text, error) = drain(&provider(family, &endpoint)).await;
        assert!(error.is_none(), "{family:?}: {error:?}");
        assert_eq!(text, "你好", "{family:?}");

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "{family:?}: exactly one request");
        let req = &seen[0];
        assert!(family.authenticated(&req.headers), "{family:?}: {req:?}");
        assert!(req.body.contains(SYSTEM_TEXT), "{family:?}: system prompt");
        assert!(req.body.contains(STUDENT_TEXT), "{family:?}: student turn");
        assert!(
            req.uri.contains(MODEL) || req.body.contains(MODEL),
            "{family:?}: model"
        );
        assert!(
            !req.uri.contains(KEY) && !req.body.contains(KEY),
            "{family:?}: key only in the auth header"
        );
        for advanced in ["reasoning", "temperature", "thinking"] {
            assert!(
                !req.body.contains(advanced),
                "{family:?}: sends no advanced param {advanced}"
            );
        }
    }
}

#[tokio::test]
async fn reports_the_provider_token_usage_after_streaming() {
    for family in FAMILIES {
        let (endpoint, _) = spawn(Reply::stream(family.stream_body(true))).await;
        let p = provider(family, &endpoint);
        let (_, error) = drain(&p).await;
        assert!(error.is_none(), "{family:?}: {error:?}");
        assert_eq!(
            p.last_usage(),
            TokenUsage {
                input: Some(11),
                output: Some(7)
            },
            "{family:?}"
        );
    }
}

#[tokio::test]
async fn usage_stays_unreported_when_the_provider_gives_none() {
    for family in FAMILIES {
        let (endpoint, _) = spawn(Reply::stream(family.stream_body(false))).await;
        let p = provider(family, &endpoint);
        let (text, error) = drain(&p).await;
        assert!(error.is_none() && text == "你好", "{family:?}: {error:?}");
        assert_eq!(p.last_usage(), TokenUsage::default(), "{family:?}");
    }
}

fn reply_schema() -> ReplySchema {
    ReplySchema {
        name: "zz_reply".into(),
        schema: json!({"type":"object",
            "properties":{"zz_marker_field":{"type":"string"}},
            "required":["zz_marker_field"],"additionalProperties":false}),
    }
}

#[tokio::test]
async fn structured_streaming_sends_the_schema_only_when_asked_and_only_to_providers_that_support_it()
 {
    for family in [Family::OpenAi, Family::Gemini, Family::Anthropic] {
        let (endpoint, seen) = spawn(Reply::stream(family.stream_body(false))).await;
        let p = provider(family, &endpoint);
        assert!(p.supports_structured_chat(), "{family:?}");
        let mut stream = p
            .stream_chat_structured(chat_request(), reply_schema())
            .await
            .unwrap_or_else(|e| panic!("{family:?}: {e:?}"));
        let mut text = String::new();
        while let Some(item) = stream.next().await {
            if let AiChunk::Text(t) = item.unwrap() {
                text.push_str(&t);
            }
        }
        assert_eq!(text, "你好", "{family:?}");
        let body = seen.lock().unwrap()[0].body.clone();
        assert!(
            body.contains("zz_marker_field"),
            "{family:?}: schema sent: {body}"
        );
        assert!(body.contains(SYSTEM_TEXT), "{family:?}");
        let marker = match family {
            Family::OpenAi => "json_schema",
            Family::Gemini => "responseJsonSchema",
            Family::Anthropic => "output_config",
        };
        assert!(body.contains(marker), "{family:?}: {body}");

        // 沒要求結構化時，請求裡不帶 schema
        let (endpoint, seen) = spawn(Reply::stream(family.stream_body(false))).await;
        let (_, error) = drain(&provider(family, &endpoint)).await;
        assert!(error.is_none(), "{family:?}: {error:?}");
        let body = seen.lock().unwrap()[0].body.clone();
        assert!(
            !body.contains(marker) && !body.contains("zz_marker_field"),
            "{family:?}"
        );
    }
    // xAI、Mistral 與 OpenRouter 走 OpenAI 相容的 Chat Completions，送出的也是 `json_schema`
    for adapter in [
        AdapterKind::Xai,
        AdapterKind::Mistral,
        AdapterKind::OpenRouter,
    ] {
        let (endpoint, seen) = spawn(Reply::stream(Family::OpenAi.stream_body(false))).await;
        let p = GenaiClient::new()
            .unwrap()
            .provider(AiTarget::new(adapter, &endpoint, MODEL, KEY));
        assert!(p.supports_structured_chat(), "{adapter:?}");
        let mut stream = p
            .stream_chat_structured(chat_request(), reply_schema())
            .await
            .unwrap_or_else(|e| panic!("{adapter:?}: {e:?}"));
        let mut text = String::new();
        while let Some(item) = stream.next().await {
            if let AiChunk::Text(t) = item.unwrap() {
                text.push_str(&t);
            }
        }
        assert_eq!(text, "你好", "{adapter:?}");
        let body = seen.lock().unwrap()[0].body.clone();
        assert!(
            body.contains("json_schema") && body.contains("zz_marker_field"),
            "{adapter:?}: {body}"
        );
    }
    // Groq（結構化輸出不支援串流）、DeepSeek（沒有 json_schema）、Together、Fireworks、Nebius（文件沒說明串流）
    // 維持分隔標記格式
    for adapter in [
        AdapterKind::Groq,
        AdapterKind::DeepSeek,
        AdapterKind::Together,
        AdapterKind::Fireworks,
        AdapterKind::Nebius,
    ] {
        assert!(!adapter_supports_structured_chat(adapter), "{adapter:?}");
    }
}

fn openai_compatible(adapter: AdapterKind, endpoint: &str, model: &str) -> GenaiProvider {
    GenaiClient::new()
        .unwrap()
        .provider(AiTarget::new(adapter, endpoint, model, KEY))
}

/// 沒有 schema 的串流、有 schema 的串流與 JSON 請求，都只轉給支援所有參數且不收集資料的公司。
#[tokio::test]
async fn every_openrouter_request_limits_who_the_conversation_is_passed_on_to() {
    let limits = json!({"require_parameters": true, "data_collection": "deny"});
    let sent =
        |seen: &Requests| -> Value { serde_json::from_str(&seen.lock().unwrap()[0].body).unwrap() };
    let stream = || Reply::stream(Family::OpenAi.stream_body(false));

    let (endpoint, seen) = spawn(stream()).await;
    drain(&openai_compatible(
        AdapterKind::OpenRouter,
        &endpoint,
        MODEL,
    ))
    .await;
    assert_eq!(sent(&seen)["provider"], limits);

    let (endpoint, seen) = spawn(stream()).await;
    let p = openai_compatible(AdapterKind::OpenRouter, &endpoint, MODEL);
    let _: Vec<_> = p
        .stream_chat_structured(chat_request(), reply_schema())
        .await
        .unwrap()
        .collect()
        .await;
    assert_eq!(sent(&seen)["provider"], limits);
    assert_eq!(sent(&seen)["response_format"]["type"], "json_schema");

    let (endpoint, seen) = spawn(Reply::json(Family::OpenAi.json_body(JSON_TEXT))).await;
    openai_compatible(AdapterKind::OpenRouter, &endpoint, MODEL)
        .complete_json(json_request())
        .await
        .unwrap();
    assert_eq!(sent(&seen)["provider"], limits);

    for adapter in [AdapterKind::OpenAI, AdapterKind::Nebius] {
        let (endpoint, seen) = spawn(stream()).await;
        drain(&openai_compatible(adapter, &endpoint, MODEL)).await;
        assert!(sent(&seen).get("provider").is_none(), "{adapter:?}");
    }
}

#[tokio::test]
async fn model_ids_ending_like_a_reasoning_effort_are_sent_unchanged() {
    for adapter in [AdapterKind::OpenRouter, AdapterKind::Nebius] {
        for model in ["qwen/qwen3-max", "openai/o4-mini-high"] {
            let (endpoint, seen) = spawn(Reply::stream(Family::OpenAi.stream_body(false))).await;
            drain(&openai_compatible(adapter, &endpoint, model)).await;
            let body: Value = serde_json::from_str(&seen.lock().unwrap()[0].body).unwrap();
            assert_eq!(body["model"], model, "{adapter:?}");
            assert!(
                body.get("reasoning_effort").is_none(),
                "{adapter:?}: {body}"
            );
        }
    }
}

/// OpenRouter 的 403 是這一則內容被擋，不是 key 失效：不能讓一位學生的訊息停用整間教室的 key。
#[tokio::test]
async fn an_openrouter_403_does_not_count_as_an_invalid_key() {
    let failed = async |adapter, status| {
        let (endpoint, _) = spawn(Reply::failure(status, vec![], "{}".into())).await;
        let (_, error) = drain(&openai_compatible(adapter, &endpoint, MODEL)).await;
        error.unwrap().class
    };
    assert_eq!(
        failed(AdapterKind::OpenRouter, 403).await,
        Failure::ServiceError
    );
    assert_eq!(
        failed(AdapterKind::OpenRouter, 401).await,
        Failure::InvalidKey
    );
    assert_eq!(failed(AdapterKind::OpenAI, 403).await, Failure::InvalidKey);
}

/// OpenRouter 開始產生後才出錯時是 HTTP 200，狀態碼在事件裡。
#[tokio::test]
async fn openrouter_errors_inside_a_stream_keep_their_status() {
    for (code, class) in [
        (429, Failure::RateLimited),
        (402, Failure::QuotaExceeded),
        (403, Failure::ServiceError),
        (502, Failure::ServiceError),
    ] {
        let event = sse(
            None,
            json!({"id":"c","error":{"code":code,"message":PROVIDER_BODY},
                "choices":[{"index":0,"delta":{"content":""},"finish_reason":"error"}]}),
        );
        let (endpoint, _) = spawn(Reply::stream(event)).await;
        let (_, error) = drain(&openai_compatible(
            AdapterKind::OpenRouter,
            &endpoint,
            MODEL,
        ))
        .await;
        let error = error.unwrap();
        assert_eq!(error.class, class, "{code}");
        assert_eq!(error.http_status(), Some(code), "{code}");
        assert_clean(&error, &code.to_string());
    }
}

#[tokio::test]
async fn complete_json_sends_the_schema_and_returns_text_model_and_usage() {
    for family in FAMILIES {
        let (endpoint, seen) = spawn(Reply::json(family.json_body(JSON_TEXT))).await;
        let p = provider(family, &endpoint);
        let done = p
            .complete_json(json_request())
            .await
            .unwrap_or_else(|e| panic!("{family:?}: {e:?}"));
        assert_eq!(done.content, JSON_TEXT, "{family:?}");
        assert_eq!(done.model, MODEL, "{family:?}");
        assert_eq!(
            p.last_usage(),
            TokenUsage {
                input: Some(11),
                output: Some(7)
            },
            "{family:?}"
        );

        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "{family:?}");
        let req = &seen[0];
        assert!(family.authenticated(&req.headers), "{family:?}");
        assert!(req.body.contains("zz_marker_field"), "{family:?}: schema");
        if matches!(family, Family::OpenAi) {
            let body: Value = serde_json::from_str(&req.body).unwrap();
            assert_eq!(body["response_format"]["type"], "json_schema");
            assert_eq!(body["response_format"]["json_schema"]["strict"], true);
        }
        assert!(req.body.contains(SYSTEM_TEXT), "{family:?}: system");
        assert!(req.body.contains(STUDENT_TEXT), "{family:?}: input");
    }
}

#[tokio::test]
async fn a_successful_reply_without_usable_text_is_invalid_output() {
    for family in FAMILIES {
        let body = json!({"unexpected": PROVIDER_BODY}).to_string();
        let (endpoint, _) = spawn(Reply::json(body)).await;
        let error = provider(family, &endpoint)
            .complete_json(json_request())
            .await
            .expect_err("no text must not be a success");
        assert_eq!(error.class, Failure::InvalidOutput, "{family:?}");
        assert_clean(&error, &format!("{family:?}"));
    }
}

/// 閘道對串流請求回 200 但內容不是 SSE（例如錯誤頁）：是失敗，不是沒有內容的成功。
#[tokio::test]
async fn a_stream_answered_with_something_other_than_sse_is_invalid_output() {
    for family in FAMILIES {
        let body = json!({"unexpected": PROVIDER_BODY}).to_string();
        let (endpoint, _) = spawn(Reply::json(body)).await;
        let (text, error) = drain(&provider(family, &endpoint)).await;
        assert_eq!(text, "", "{family:?}");
        let error = error.unwrap_or_else(|| panic!("{family:?}: looked like an empty reply"));
        assert_eq!(error.class, Failure::InvalidOutput, "{family:?}");
        assert_clean(&error, &format!("{family:?}"));
    }
}

struct FailureCase {
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    body: String,
    class: Failure,
    retry_secs: Option<u64>,
}

fn case(
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    body: &str,
    class: Failure,
    retry_secs: Option<u64>,
) -> FailureCase {
    FailureCase {
        status,
        headers,
        body: body.to_owned(),
        class,
        retry_secs,
    }
}

fn failure_table() -> Vec<FailureCase> {
    let plain = json!({"error": {"message": PROVIDER_BODY}}).to_string();
    let quota =
        json!({"error": {"code": "insufficient_quota", "message": PROVIDER_BODY}}).to_string();
    // Gemini 對無效或已撤銷的 key 回 400 INVALID_ARGUMENT，原因在 details[].reason
    let gemini_bad_key = json!({"error": {"code": 400, "status": "INVALID_ARGUMENT", "message": PROVIDER_BODY,
        "details": [{"@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": "API_KEY_INVALID"}]}})
    .to_string();
    // Anthropic 容量不足：529 overloaded_error
    let overloaded =
        json!({"type": "error", "error": {"type": "overloaded_error", "message": PROVIDER_BODY}})
            .to_string();
    vec![
        case(400, vec![], &gemini_bad_key, Failure::InvalidKey, None),
        case(400, vec![], &plain, Failure::ServiceError, None),
        case(529, vec![], &overloaded, Failure::RateLimited, None),
        case(529, vec![], &plain, Failure::RateLimited, None),
        case(503, vec![], &overloaded, Failure::RateLimited, None),
        case(401, vec![], &plain, Failure::InvalidKey, None),
        case(403, vec![], &plain, Failure::InvalidKey, None),
        case(402, vec![], &plain, Failure::QuotaExceeded, None),
        case(
            429,
            vec![("retry-after", "7")],
            &plain,
            Failure::RateLimited,
            Some(7),
        ),
        case(429, vec![], &plain, Failure::RateLimited, None),
        case(429, vec![], &quota, Failure::QuotaExceeded, None),
        case(500, vec![], &plain, Failure::ServiceError, None),
        case(503, vec![], &plain, Failure::ServiceError, None),
    ]
}

#[tokio::test]
async fn classifies_http_failures_before_any_text_for_both_calls() {
    for family in FAMILIES {
        for FailureCase {
            status,
            headers,
            body,
            class,
            retry_secs,
        } in failure_table()
        {
            let (endpoint, _) = spawn(Reply::failure(status, headers, body)).await;
            let p = provider(family, &endpoint);
            let want_retry = retry_secs.map(Duration::from_secs);

            let (text, error) = drain(&p).await;
            let error = error.unwrap_or_else(|| panic!("{family:?} {status}: stream succeeded"));
            assert!(
                text.is_empty(),
                "{family:?} {status}: failed before any text"
            );
            assert_eq!(error.class, class, "{family:?} {status} stream");
            assert_eq!(
                error.retry_after(),
                want_retry,
                "{family:?} {status} stream"
            );
            assert_clean(&error, &format!("{family:?} {status} stream"));

            let error = p
                .complete_json(json_request())
                .await
                .expect_err("failure must not be a success");
            assert_eq!(error.class, class, "{family:?} {status} json");
            assert_eq!(error.retry_after(), want_retry, "{family:?} {status} json");
            assert_clean(&error, &format!("{family:?} {status} json"));
        }
    }
}

#[tokio::test]
async fn rate_limit_details_keep_only_the_fixed_code_and_remaining_counts() {
    let limited = json!({"error": {"code": "rate_limit_exceeded", "type": "requests",
        "message": PROVIDER_BODY}})
    .to_string();
    let headers = vec![
        ("retry-after", "1728"),
        ("x-ratelimit-remaining-requests", "0"),
        ("x-ratelimit-remaining-tokens", "12345"),
    ];
    let (endpoint, _) = spawn(Reply::failure(429, headers.clone(), limited.clone())).await;
    let p = provider(Family::OpenAi, &endpoint);
    let (_, error) = drain(&p).await;
    let error = error.expect("stream must fail");
    assert_eq!(error.class, Failure::RateLimited);
    assert_eq!(error.http_status(), Some(429));
    assert_eq!(error.retry_after(), Some(Duration::from_secs(1728)));
    assert_eq!(error.provider_code(), Some("rate_limit_exceeded"));
    assert_eq!(error.ratelimit_remaining_requests(), Some(0));
    assert_eq!(error.ratelimit_remaining_tokens(), Some(12345));
    assert_clean(&error, "rate limit stream");
    let error = p
        .complete_json(json_request())
        .await
        .expect_err("json must fail");
    assert_eq!(error.provider_code(), Some("rate_limit_exceeded"));
    assert_eq!(error.ratelimit_remaining_tokens(), Some(12345));

    for body in [
        json!({"error": {"code": format!("{PROVIDER_BODY} with spaces")}}).to_string(),
        json!({"error": {"code": "x".repeat(65)}}).to_string(),
        json!({"error": {"code": 429}}).to_string(),
    ] {
        let (endpoint, _) = spawn(Reply::failure(
            429,
            vec![("x-ratelimit-remaining-requests", "many")],
            body.clone(),
        ))
        .await;
        let (_, error) = drain(&provider(Family::OpenAi, &endpoint)).await;
        let error = error.expect("stream must fail");
        assert_eq!(error.provider_code(), None, "{body}");
        assert_eq!(error.ratelimit_remaining_requests(), None, "{body}");
        assert_clean(&error, &body);
    }
}

#[tokio::test]
async fn an_unreachable_endpoint_is_a_connection_failure() {
    // 綁定但不 listen，並持有到測試結束：連線一律被拒，平行的測試也拿不到這個埠。
    // 綁完就放掉的話，別的假伺服器可能剛好拿到同一個埠，連線就會意外成功。
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let endpoint = format!("http://{}/api/v1/", reserved.local_addr().unwrap());
    for family in FAMILIES {
        let (_, error) = drain(&provider(family, &endpoint)).await;
        let error = error.unwrap_or_else(|| panic!("{family:?}: connected to nothing"));
        assert_eq!(error.class, Failure::ConnectionFailed, "{family:?}");
        assert_clean(&error, &format!("{family:?}"));
    }
}

#[tokio::test]
async fn a_connection_cut_mid_stream_is_an_error_after_the_text_already_sent() {
    for family in FAMILIES {
        let first = family
            .stream_body(false)
            .split("\n\n")
            .take(match family {
                Family::OpenAi => 1,
                Family::Anthropic => 3,
                Family::Gemini => 1,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n\n";
        let gate = Arc::new(tokio::sync::Notify::new());
        let (endpoint, _) = spawn(Reply::StreamThenAbort(first, gate.clone())).await;
        let (text, error) = drain_releasing(&provider(family, &endpoint), &gate).await;
        assert_eq!(text, "你", "{family:?}: text before the cut is delivered");
        let error = error.unwrap_or_else(|| panic!("{family:?}: a cut stream looked complete"));
        assert_ne!(error.class, Failure::InvalidOutput, "{family:?}");
        assert_clean(&error, &format!("{family:?}"));
    }
}

// ---- 錯誤種類（只給日誌分辨原因，不含本文）----

/// Gemini 的第一段文字之後接一個 SSE 影格。
fn gemini_text_then(frame: Value) -> String {
    sse(
        None,
        json!({"candidates":[{"content":{"role":"model","parts":[{"text":"你"}]}}]}),
    ) + &sse(None, frame)
}

/// staging 的 Gemini 回覆常以 service_error 失敗：分得出是一開始就回 HTTP 錯誤，
/// 還是串流中途送了錯誤事件、斷線或送出無法解讀的影格。
#[tokio::test]
async fn gemini_failures_carry_their_kind_without_the_body() {
    // 一開始就回 HTTP 503
    let (endpoint, _) = spawn(Reply::failure(
        503,
        vec![],
        json!({"error":{"code":503,"message":PROVIDER_BODY,"status":"UNAVAILABLE"}}).to_string(),
    ))
    .await;
    let (text, error) = drain(&provider(Family::Gemini, &endpoint)).await;
    let error = error.expect("503 is an error");
    assert_eq!(text, "");
    assert_eq!(error.kind(), Some("http_status"));
    assert_eq!(error.http_status(), Some(503));
    assert_clean(&error, "http 503");

    // 串流中途送出錯誤事件：只留固定的狀態代碼與數字代碼
    let (endpoint, _) = spawn(Reply::stream(gemini_text_then(
        json!({"error":{"code":503,"message":PROVIDER_BODY,"status":"UNAVAILABLE"}}),
    )))
    .await;
    let (text, error) = drain(&provider(Family::Gemini, &endpoint)).await;
    let error = error.expect("error event");
    assert_eq!(text, "你");
    assert_eq!(error.class, Failure::ServiceError);
    assert_eq!(error.kind(), Some("stream_error_event"));
    assert_eq!(error.provider_status(), Some("UNAVAILABLE"));
    assert_eq!(error.event_code(), Some(503));
    assert_eq!(error.http_status(), None);
    assert_clean(&error, "error event");

    // 狀態代碼不是固定格式時不留
    let (endpoint, _) = spawn(Reply::stream(gemini_text_then(
        json!({"error":{"code":500,"status":format!("{PROVIDER_BODY} 自由文字")}}),
    )))
    .await;
    let (_, error) = drain(&provider(Family::Gemini, &endpoint)).await;
    let error = error.expect("error event");
    assert_eq!(error.kind(), Some("stream_error_event"));
    assert_eq!(error.provider_status(), None);
    assert_eq!(error.event_code(), Some(500));
    assert_clean(&error, "free-text status");

    // 沒有內容、沒有結束原因的影格
    let (endpoint, _) = spawn(Reply::stream(gemini_text_then(json!({"x":1})))).await;
    let (_, error) = drain(&provider(Family::Gemini, &endpoint)).await;
    assert_eq!(
        error.expect("empty frame").kind(),
        Some("stream_no_content")
    );

    // 不是 JSON 的影格
    let (endpoint, _) = spawn(Reply::stream(
        sse(
            None,
            json!({"candidates":[{"content":{"role":"model","parts":[{"text":"你"}]}}]}),
        ) + "data: not-json\n\n",
    ))
    .await;
    let (_, error) = drain(&provider(Family::Gemini, &endpoint)).await;
    assert_eq!(error.expect("bad frame").kind(), Some("stream_parse"));
}

#[tokio::test]
async fn a_mid_stream_disconnect_is_a_stream_transport_error_for_every_family() {
    for family in FAMILIES {
        let first = family
            .stream_body(false)
            .split("\n\n")
            .take(match family {
                Family::Anthropic => 3,
                _ => 1,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
            + "\n\n";
        let gate = Arc::new(tokio::sync::Notify::new());
        gate.notify_one();
        let (endpoint, _) = spawn(Reply::StreamThenAbort(first, gate)).await;
        let (_, error) = drain(&provider(family, &endpoint)).await;
        let error = error.unwrap_or_else(|| panic!("{family:?}"));
        assert_eq!(error.kind(), Some("stream_transport"), "{family:?}");
        assert_eq!(error.http_status(), None, "{family:?}");
    }
}

#[tokio::test]
async fn http_failures_are_http_status_kind_for_every_family() {
    for family in FAMILIES {
        let (endpoint, _) = spawn(Reply::failure(503, vec![], "{}".into())).await;
        let (_, error) = drain(&provider(family, &endpoint)).await;
        let error = error.unwrap_or_else(|| panic!("{family:?}"));
        assert_eq!(error.kind(), Some("http_status"), "{family:?}");
        assert_eq!(error.http_status(), Some(503), "{family:?}");
    }
}

// ---- 日誌不洩漏 ----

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

#[tokio::test]
async fn logs_never_contain_keys_prompts_conversation_or_provider_bodies() {
    let captured = Captured::default();
    let subscriber = logging::json_subscriber()
        .with_env_filter(logging::env_filter(Some("trace")))
        .with_writer(captured.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    for family in FAMILIES {
        for c in failure_table() {
            let (endpoint, _) = spawn(Reply::failure(c.status, c.headers, c.body)).await;
            let p = provider(family, &endpoint);
            let _ = drain(&p).await;
            let _ = p.complete_json(json_request()).await;
        }
        let (endpoint, _) = spawn(Reply::json(
            json!({"unexpected": PROVIDER_BODY, "echo": STUDENT_TEXT}).to_string(),
        ))
        .await;
        let _ = provider(family, &endpoint)
            .complete_json(json_request())
            .await;

        // 這裡只檢查日誌不洩漏，不看第一段是否送達，所以直接放行、不必等文字
        let gate = Arc::new(tokio::sync::Notify::new());
        gate.notify_one();
        let (endpoint, _) = spawn(Reply::StreamThenAbort(
            format!(
                "data: {}\n\n",
                json!({"echo": STUDENT_TEXT, "body": PROVIDER_BODY})
            ),
            gate.clone(),
        ))
        .await;
        let _ = drain_releasing(&provider(family, &endpoint), &gate).await;
    }

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    for s in SENTINELS {
        assert!(!logs.contains(s), "logs leak {s}");
    }
}

#[tokio::test]
async fn local_request_trace_gets_provider_usage_without_reading_shared_last_usage() {
    for family in FAMILIES {
        let (endpoint, _) = spawn(Reply::stream(family.stream_body(true))).await;
        let p = provider(family, &endpoint);
        let ((_, error), trace) =
            crate::observability::diagnostics::traced_usage(drain(&p), true).await;
        assert!(error.is_none());
        assert_eq!(trace.requests, 1);
        let usage = trace.usage.unwrap();
        assert_eq!((usage.input, usage.output), (Some(11), Some(7)));
    }
}

#[tokio::test]
async fn luna_uses_low_effort_for_initial_selection_proposals_and_verification() {
    let (endpoint, seen) = spawn(Reply::json(Family::OpenAi.json_body(JSON_TEXT))).await;
    let client = GenaiClient::new().unwrap();
    let name = "book_recommendations";
    let luna = "gpt-6-luna";
    for (model, schema, phase, complete, expected) in [
        (luna, name, "catalog", false, Some("low")),
        (luna, name, "catalog", true, None),
        (luna, name, "external", false, Some("low")),
        (luna, name, "external", true, None),
        (MODEL, name, "external", false, None),
        (luna, name, "proposals", false, Some("low")),
        (MODEL, name, "proposals", false, None),
        (luna, "book_verification", "", false, Some("low")),
        (MODEL, "book_verification", "", false, None),
        (luna, "book_recommendation_reasons", "writing", false, None),
        (luna, "unrelated", "catalog", false, None),
        (MODEL, name, "catalog", false, None),
    ] {
        let p = client.provider(AiTarget::new(
            Family::OpenAi.adapter(),
            &endpoint,
            model,
            KEY,
        ));
        let mut request = json_request();
        request.name = schema.into();
        request.input = json!({"phase":phase, "content_search_complete":complete});
        p.complete_json(request).await.unwrap();
        let body: Value = serde_json::from_str(&seen.lock().unwrap().last().unwrap().body).unwrap();
        assert_eq!(
            body["reasoning_effort"].as_str(),
            expected,
            "{model} {schema} {phase} {complete}"
        );
    }
}

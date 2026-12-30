#[path = "common/mod.rs"]
mod common;
#[path = "common/logs.rs"]
mod logs;

mod genai_provider_contract {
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
    use socrates_chat_backend::{
        ai::{
            AiChunk, AiError, AiProvider, AiRequest, ChatRole, ChatTurn, ReplySchema,
            StructuredRequest,
            genai_provider::{
                AdapterKind, AiTarget, GenaiClient, GenaiProvider, TokenUsage,
                adapter_supports_structured_chat,
            },
            traced_usage,
        },
        observability::diagnostics::Failure,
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
                Self::Anthropic => {
                    json!({"id":"m","type":"message","role":"assistant","model":MODEL,
                    "content":[{"type":"text","text":text}],"stop_reason":"end_turn",
                    "usage":{"input_tokens":11,"output_tokens":7}})
                }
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

    async fn handle(
        State(s): State<Srv>,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response<Body> {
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
                let body = stream::once(async move { Ok::<_, io::Error>(Bytes::from(first)) })
                    .chain(stream::once(async move {
                        gate.notified().await;
                        Err(io::Error::other("connection reset"))
                    }));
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
        // Groq、DeepSeek、Together、Fireworks、Nebius 維持分隔標記格式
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
        let sent = |seen: &Requests| -> Value {
            serde_json::from_str(&seen.lock().unwrap()[0].body).unwrap()
        };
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
                let (endpoint, seen) =
                    spawn(Reply::stream(Family::OpenAi.stream_body(false))).await;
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
            error.unwrap().class()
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
            assert_eq!(error.class(), class, "{code}");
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
            assert_eq!(error.class(), Failure::InvalidOutput, "{family:?}");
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
            assert_eq!(error.class(), Failure::InvalidOutput, "{family:?}");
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
        let overloaded = json!({"type": "error", "error": {"type": "overloaded_error", "message": PROVIDER_BODY}})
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
                let error =
                    error.unwrap_or_else(|| panic!("{family:?} {status}: stream succeeded"));
                assert!(
                    text.is_empty(),
                    "{family:?} {status}: failed before any text"
                );
                assert_eq!(error.class(), class, "{family:?} {status} stream");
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
                assert_eq!(error.class(), class, "{family:?} {status} json");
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
        assert_eq!(error.class(), Failure::RateLimited);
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
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let endpoint = format!("http://{}/api/v1/", reserved.local_addr().unwrap());
        for family in FAMILIES {
            let (_, error) = drain(&provider(family, &endpoint)).await;
            let error = error.unwrap_or_else(|| panic!("{family:?}: connected to nothing"));
            assert_eq!(error.class(), Failure::ConnectionFailed, "{family:?}");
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
            assert_ne!(error.class(), Failure::InvalidOutput, "{family:?}");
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
            json!({"error":{"code":503,"message":PROVIDER_BODY,"status":"UNAVAILABLE"}})
                .to_string(),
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
        assert_eq!(error.class(), Failure::ServiceError);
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

    #[tokio::test]
    async fn local_request_trace_gets_provider_usage_without_reading_shared_last_usage() {
        for family in FAMILIES {
            let (endpoint, _) = spawn(Reply::stream(family.stream_body(true))).await;
            let p = provider(family, &endpoint);
            let ((_, error), trace) = traced_usage(drain(&p), true).await;
            assert!(error.is_none());
            assert_eq!(trace.requests, 1);
            let usage = trace.usage.unwrap();
            assert_eq!((usage.input, usage.output), (Some(11), Some(7)));
        }
    }

    #[tokio::test]
    async fn luna_uses_low_effort_for_selection_proposals_verification_and_writing() {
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
            (
                luna,
                "book_recommendation_reasons",
                "writing",
                false,
                Some("low"),
            ),
            (MODEL, "book_recommendation_reasons", "writing", false, None),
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
            let body: Value =
                serde_json::from_str(&seen.lock().unwrap().last().unwrap().body).unwrap();
            assert_eq!(
                body["reasoning_effort"].as_str(),
                expected,
                "{model} {schema} {phase} {complete}"
            );
        }
    }
}

mod providers_http_contract {
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };

    use axum::{
        Json, Router,
        body::{Body, Bytes},
        extract::State,
        http::{HeaderMap, Method, Response, StatusCode, Uri, header},
        response::IntoResponse,
        routing::post,
    };
    use serde_json::{Value, json};
    use socrates_chat_backend::{
        ai::{
            genai_provider::AdapterKind,
            providers::{
                KeyCheck, ListUnavailable, MODEL_LIST_MAX, MODEL_STEP_TIMEOUT, ModelCheckError,
                find, list_models_at, verify_key_at, verify_model_at, verify_off_topic_model_at,
            },
        },
        off_topic::Method as OffTopicMethod,
    };

    const KEY: &str = "sk-test-KEYSENTINEL";
    const MODEL: &str = "the-model";
    /// 假服務會回應（成功或錯誤碼）時用的逾時：留足餘裕，CI 開覆蓋率變慢也不會誤判。
    const TIMEOUT: Duration = Duration::from_secs(10);
    /// 只給永遠不回應的假服務（`hanging()`）用：機器變慢只會更早逾時，結果一樣是失敗。
    // flaky-ok: 只用在預期逾時的失敗路徑（hanging），變慢不會讓斷言誤判
    const HANG_TIMEOUT: Duration = Duration::from_millis(300);

    #[derive(Clone)]
    struct Seen {
        method: Method,
        uri: String,
        headers: HeaderMap,
        body: String,
    }

    type Handler = Arc<dyn Fn(&Seen) -> Response<Body> + Send + Sync>;

    #[derive(Clone)]
    struct Srv {
        handler: Handler,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    async fn handle(
        State(s): State<Srv>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response<Body> {
        let seen = Seen {
            method,
            uri: uri.to_string(),
            headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        };
        s.seen.lock().unwrap().push(seen.clone());
        (s.handler)(&seen)
    }

    async fn spawn(handler: Handler) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let app = Router::new().fallback(handle).with_state(Srv {
            handler,
            seen: seen.clone(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}/api/v1/"), seen)
    }

    fn reply(status: u16, content_type: &str, body: impl Into<String>) -> Response<Body> {
        Response::builder()
            .status(StatusCode::from_u16(status).unwrap())
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(body.into()))
            .unwrap()
    }

    fn fixed(status: u16) -> Handler {
        Arc::new(move |_| reply(status, "application/json", r#"{"data":[]}"#))
    }

    async fn hanging() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        format!("http://{addr}/api/v1/")
    }

    const FAMILIES: [AdapterKind; 3] = [
        AdapterKind::OpenAI,
        AdapterKind::Anthropic,
        AdapterKind::Gemini,
    ];

    fn authenticated(adapter: AdapterKind, h: &HeaderMap) -> bool {
        let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_owned);
        match adapter {
            AdapterKind::Anthropic => get("x-api-key").as_deref() == Some(KEY),
            AdapterKind::Gemini => get("x-goog-api-key").as_deref() == Some(KEY),
            _ => get("authorization").as_deref() == Some(&format!("Bearer {KEY}")),
        }
    }

    async fn verify_model_fast(
        endpoint: &str,
        adapter: AdapterKind,
        model: &str,
        key: &str,
        timeout: Duration,
    ) -> Result<(), ModelCheckError> {
        verify_model_at(endpoint, adapter, model, key, timeout, Duration::ZERO).await
    }

    #[tokio::test]
    async fn verify_key_only_lists_models_and_sends_no_conversation_content() {
        for adapter in FAMILIES {
            let (endpoint, seen) = spawn(Arc::new(move |s| {
                if authenticated(adapter, &s.headers) {
                    reply(200, "application/json", r#"{"data":[],"models":[]}"#)
                } else {
                    reply(401, "application/json", "{}")
                }
            }))
            .await;
            assert_eq!(
                verify_key_at(&endpoint, adapter, KEY, TIMEOUT).await,
                KeyCheck::Usable,
                "{adapter:?}"
            );
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].method, Method::GET);
            assert!(seen[0].uri.starts_with("/api/v1/models"), "{}", seen[0].uri);
            assert!(seen[0].body.is_empty());
            assert!(!seen[0].uri.contains(KEY));
        }
    }

    /// OpenRouter 不帶 key 也可能列得出模型，所以要問查詢 key 的端點。
    #[tokio::test]
    async fn verify_key_asks_openrouter_about_the_key_instead_of_the_public_model_list() {
        let (endpoint, seen) = spawn(Arc::new(|s| {
            if s.uri.ends_with("/models") || authenticated(AdapterKind::OpenRouter, &s.headers) {
                reply(200, "application/json", r#"{"data":{}}"#)
            } else {
                reply(401, "application/json", "{}")
            }
        }))
        .await;
        let check = |key| verify_key_at(&endpoint, AdapterKind::OpenRouter, key, TIMEOUT);
        assert_eq!(check(KEY).await, KeyCheck::Usable);
        assert_eq!(check("wrong").await, KeyCheck::ConnectionFailed);
        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|s| s.uri == "/api/v1/key"));
    }

    #[tokio::test]
    async fn verify_key_wrong_key_or_rejection_is_connection_failed() {
        for adapter in FAMILIES {
            for status in [400, 401, 403, 404, 500, 503] {
                let (endpoint, _) = spawn(fixed(status)).await;
                assert_eq!(
                    verify_key_at(&endpoint, adapter, KEY, TIMEOUT).await,
                    KeyCheck::ConnectionFailed,
                    "{adapter:?} {status}"
                );
            }
        }
    }

    #[tokio::test]
    async fn verify_key_counts_quota_and_rate_limit_as_usable() {
        for status in [402, 429] {
            let (endpoint, _) = spawn(fixed(status)).await;
            assert_eq!(
                verify_key_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT).await,
                KeyCheck::Usable,
                "{status}"
            );
        }
    }

    /// 一定連不上的端點。socket 綁定但不 listen，呼叫端持有到測試結束：連線一律被拒，
    /// 平行的測試也拿不到這個埠。
    fn refused_endpoint() -> (tokio::net::TcpSocket, String) {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let endpoint = format!("http://{}/v1/", socket.local_addr().unwrap());
        (socket, endpoint)
    }

    #[tokio::test]
    async fn verify_key_unreachable_or_hanging_service_is_connection_failed() {
        let (_reserved, dead) = refused_endpoint();
        assert_eq!(
            verify_key_at(&dead, AdapterKind::OpenAI, KEY, TIMEOUT).await,
            KeyCheck::ConnectionFailed
        );
        let endpoint = hanging().await;
        assert_eq!(
            verify_key_at(&endpoint, AdapterKind::OpenAI, KEY, HANG_TIMEOUT).await,
            KeyCheck::ConnectionFailed
        );
    }

    fn openai_models(ids: &[&str]) -> String {
        json!({"object":"list","data": ids.iter().map(|id| json!({"id": id, "object": "model"})).collect::<Vec<_>>()})
            .to_string()
    }

    #[tokio::test]
    async fn list_models_returns_sorted_deduplicated_chat_models_and_hides_non_chat_ones() {
        let body = openai_models(&[
            "gpt-4o-mini",
            "gpt-4o",
            "gpt-4o",
            "text-embedding-3-small",
            "whisper-1",
            "tts-1",
            "dall-e-3",
            "gpt-image-1",
            "omni-moderation-latest",
            "gpt-4o-audio-preview",
            "gpt-4o-realtime-preview",
            "gpt-4o-mini-tts",
            "gpt-3.5-turbo-instruct",
            "davinci-002",
            "sora-2",
            "has space",
            "",
            &"x".repeat(201),
        ]);
        let (endpoint, seen) = spawn(Arc::new(move |s| {
            if authenticated(AdapterKind::OpenAI, &s.headers) {
                reply(200, "application/json", body.clone())
            } else {
                reply(401, "application/json", "{}")
            }
        }))
        .await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT).await,
            Ok(vec!["gpt-4o".to_owned(), "gpt-4o-mini".to_owned()])
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, Method::GET);
        assert!(seen[0].uri.starts_with("/api/v1/models"), "{}", seen[0].uri);
        assert!(seen[0].body.is_empty());
        assert!(!seen[0].uri.contains(KEY));
    }

    #[tokio::test]
    async fn list_models_asks_anthropic_and_gemini_for_a_full_page_and_reads_their_formats() {
        let (endpoint, seen) = spawn(Arc::new(|s| {
            if !authenticated(AdapterKind::Anthropic, &s.headers) {
                return reply(401, "application/json", "{}");
            }
            reply(
                200,
                "application/json",
                r#"{"data":[{"id":"claude-b","type":"model"},{"id":"claude-a","type":"model"}],"has_more":false}"#,
            )
        }))
        .await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::Anthropic, KEY, TIMEOUT).await,
            Ok(vec!["claude-a".to_owned(), "claude-b".to_owned()])
        );
        assert!(seen.lock().unwrap()[0].uri.contains("limit=1000"));

        let (endpoint, seen) = spawn(Arc::new(|s| {
            if !authenticated(AdapterKind::Gemini, &s.headers) {
                return reply(401, "application/json", "{}");
            }
            reply(
                200,
                "application/json",
                json!({"models":[
                    {"name":"models/gemini-pro","supportedGenerationMethods":["generateContent","countTokens"]},
                    {"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]},
                    {"name":"models/gemini-flash","supportedGenerationMethods":["generateContent"]},
                    {"name":"models/legacy-no-methods"}
                ]})
                .to_string(),
            )
        }))
        .await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::Gemini, KEY, TIMEOUT).await,
            Ok(vec![
                "gemini-flash".to_owned(),
                "gemini-pro".to_owned(),
                "legacy-no-methods".to_owned()
            ])
        );
        let seen = seen.lock().unwrap();
        assert!(seen[0].uri.contains("pageSize=1000"));
        assert!(!seen[0].uri.contains(KEY));
    }

    #[tokio::test]
    async fn list_models_only_suggests_openrouter_models_that_support_a_json_schema() {
        let (endpoint, seen) = spawn(Arc::new(|_| {
            reply(
                200,
                "application/json",
                json!({"data":[
                    {"id":"b/with-schema","supported_parameters":["response_format","structured_outputs"]},
                    {"id":"a/json-mode-only","supported_parameters":["response_format"]},
                    {"id":"c/unlabelled"}
                ]})
                .to_string(),
            )
        }))
        .await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::OpenRouter, KEY, TIMEOUT).await,
            Ok(vec!["b/with-schema".to_owned()])
        );
        let uri = seen.lock().unwrap()[0].uri.clone();
        assert!(
            uri.contains("supported_parameters=structured_outputs"),
            "{uri}"
        );
        assert!(uri.contains("limit=1000"), "{uri}");
    }

    #[tokio::test]
    async fn list_models_keeps_instruct_chat_models_but_not_embeddings_or_old_completion_models() {
        let body = openai_models(&[
            "meta-llama/Llama-3.3-70B-Instruct",
            "Qwen/Qwen3-235B-A22B-Instruct-2507",
            "intfloat/e5-mistral-7b-instruct",
            "intfloat/multilingual-e5-large-instruct",
            "BAAI/bge-multilingual-gemma2",
            "openai/gpt-3.5-turbo-instruct",
            "gpt-3.5-turbo-instruct-0914",
        ]);
        let (endpoint, _) = spawn(Arc::new(move |_| {
            reply(200, "application/json", body.clone())
        }))
        .await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::Nebius, KEY, TIMEOUT).await,
            Ok(vec![
                "Qwen/Qwen3-235B-A22B-Instruct-2507".to_owned(),
                "meta-llama/Llama-3.3-70B-Instruct".to_owned(),
            ])
        );
    }

    #[tokio::test]
    async fn list_models_keeps_at_most_the_cap() {
        let ids: Vec<String> = (0..MODEL_LIST_MAX + 100)
            .map(|i| format!("m-{i:04}"))
            .collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let body = openai_models(&refs);
        let (endpoint, _) = spawn(Arc::new(move |_| {
            reply(200, "application/json", body.clone())
        }))
        .await;
        let listed = list_models_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT)
            .await
            .unwrap();
        assert_eq!(listed.len(), MODEL_LIST_MAX);
        assert_eq!(listed[0], "m-0000");
    }

    #[tokio::test]
    async fn list_models_is_unavailable_for_rejections_bad_bodies_and_a_silent_service() {
        for status in [400, 401, 403, 404, 429, 500, 503] {
            let (endpoint, _) = spawn(fixed(status)).await;
            assert_eq!(
                list_models_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT).await,
                Err(ListUnavailable),
                "{status}"
            );
        }
        for body in ["not json", "<html></html>", ""] {
            let (endpoint, _) =
                spawn(Arc::new(move |_| reply(200, "application/json", body))).await;
            assert_eq!(
                list_models_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT).await,
                Err(ListUnavailable),
                "{body:?}"
            );
        }
        let (endpoint, _) = spawn(Arc::new(|_| reply(200, "application/json", "{}"))).await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT).await,
            Ok(Vec::new())
        );
        let (_reserved, dead) = refused_endpoint();
        assert_eq!(
            list_models_at(&dead, AdapterKind::OpenAI, KEY, TIMEOUT).await,
            Err(ListUnavailable)
        );
        let endpoint = hanging().await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::OpenAI, KEY, HANG_TIMEOUT).await,
            Err(ListUnavailable)
        );
    }

    #[tokio::test]
    async fn list_models_does_not_follow_redirects() {
        let (target, target_seen) = spawn(Arc::new(|_| {
            reply(200, "application/json", r#"{"data":[{"id":"leak"}]}"#)
        }))
        .await;
        let location = format!("{target}models");
        let (endpoint, _) = spawn(Arc::new(move |_| {
            Response::builder()
                .status(StatusCode::FOUND)
                .header(header::LOCATION, location.clone())
                .body(Body::empty())
                .unwrap()
        }))
        .await;
        assert_eq!(
            list_models_at(&endpoint, AdapterKind::OpenAI, KEY, TIMEOUT).await,
            Err(ListUnavailable)
        );
        assert!(target_seen.lock().unwrap().is_empty());
    }

    fn sse(data: Value) -> String {
        format!("data: {data}\n\n")
    }

    fn openai_stream() -> String {
        openai_stream_of(["O", "K"])
    }

    fn openai_stream_of(parts: [&str; 2]) -> String {
        let mut b = String::new();
        for t in parts {
            b += &sse(
                json!({"id":"c","object":"chat.completion.chunk","model":MODEL,
                "choices":[{"index":0,"delta":{"role":"assistant","content":t}}]}),
            );
        }
        b += &sse(
            json!({"id":"c","object":"chat.completion.chunk","model":MODEL,
            "choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
        );
        b + "data: [DONE]\n\n"
    }

    fn openai_json(text: &str) -> String {
        json!({"id":"c","object":"chat.completion","model":MODEL,
            "choices":[{"index":0,"message":{"role":"assistant","content":text},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5}})
        .to_string()
    }

    fn healthy() -> Handler {
        Arc::new(|s| {
            let body: Value = serde_json::from_str(&s.body).unwrap_or_default();
            if body["stream"] == json!(true) {
                reply(200, "text/event-stream", openai_stream())
            } else {
                reply(200, "application/json", openai_json(r#"{"ok":true}"#))
            }
        })
    }

    #[tokio::test]
    async fn verify_model_passes_after_one_stream_and_one_structured_request() {
        let (endpoint, seen) = spawn(healthy()).await;
        assert_eq!(
            verify_model_fast(&endpoint, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
            Ok(())
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let bodies: Vec<Value> = seen
            .iter()
            .map(|s| serde_json::from_str(&s.body).unwrap())
            .collect();
        assert_eq!(
            bodies.iter().filter(|b| b["stream"] == json!(true)).count(),
            1
        );
        assert!(bodies.iter().any(|b| b.get("response_format").is_some()));
        for s in seen.iter() {
            assert!(s.uri.ends_with("/chat/completions"));
            assert!(authenticated(AdapterKind::OpenAI, &s.headers));
            assert_eq!(
                s.body.matches(MODEL).count(),
                1,
                "model sent once: {}",
                s.body
            );
        }
    }

    #[tokio::test]
    async fn verify_model_reports_a_recognizable_reason_per_failure() {
        use ModelCheckError::*;
        for status in [401, 403] {
            let (e, _) = spawn(fixed(status)).await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
                Err(AuthFailed),
                "{status}"
            );
        }
        let (e, _) = spawn(fixed(404)).await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
            Err(ModelNotFound)
        );
        let (e, _) = spawn(Arc::new(|_| {
            reply(200, "application/json", openai_json("hi"))
        }))
        .await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
            Err(StreamingUnsupported)
        );
        let (e, _) = spawn(Arc::new(|s| {
            let body: Value = serde_json::from_str(&s.body).unwrap_or_default();
            if body["stream"] == json!(true) {
                reply(200, "text/event-stream", openai_stream())
            } else {
                reply(
                    400,
                    "application/json",
                    r#"{"error":{"message":"response_format unsupported"}}"#,
                )
            }
        }))
        .await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
            Err(StructuredOutputUnsupported)
        );
        let (e, _) = spawn(Arc::new(|s| {
            let body: Value = serde_json::from_str(&s.body).unwrap_or_default();
            if body["stream"] == json!(true) {
                reply(200, "text/event-stream", openai_stream())
            } else {
                reply(200, "application/json", openai_json("not json at all"))
            }
        }))
        .await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
            Err(StructuredOutputUnsupported)
        );
        for status in [429, 500, 503] {
            let (e, _) = spawn(fixed(status)).await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
                Err(Other),
                "{status}"
            );
        }
        let e = hanging().await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, HANG_TIMEOUT).await,
            Err(Other)
        );
    }

    /// `structured_stream` 決定帶 schema 的串流怎麼回；其餘請求都成功。
    fn gateway(structured_stream: impl Fn() -> Response<Body> + Send + Sync + 'static) -> Handler {
        let ok = healthy();
        Arc::new(move |s| {
            let body: Value = serde_json::from_str(&s.body).unwrap_or_default();
            if body["stream"] == json!(true) && body.get("response_format").is_some() {
                structured_stream()
            } else {
                ok(s)
            }
        })
    }

    #[tokio::test]
    async fn verify_model_accepts_an_openrouter_model_that_streams_the_schema() {
        let (e, seen) = spawn(gateway(|| {
            reply(
                200,
                "text/event-stream",
                openai_stream_of([r#"{"ok":"#, "true}"]),
            )
        }))
        .await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenRouter, MODEL, KEY, TIMEOUT).await,
            Ok(())
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3);
        for s in seen.iter() {
            let body: Value = serde_json::from_str(&s.body).unwrap();
            assert_eq!(
                body["provider"],
                json!({"require_parameters": true, "data_collection": "deny"}),
                "{body}"
            );
        }
    }

    #[tokio::test]
    async fn verify_model_refuses_an_openrouter_model_that_cannot_stream_the_schema() {
        // 照提示回了文字、忽略 schema；是 JSON 但不合 schema
        for parts in [["O", "K"], [r#"{"answer":"#, "true}"]] {
            let (e, _) = spawn(gateway(move || {
                reply(200, "text/event-stream", openai_stream_of(parts))
            }))
            .await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenRouter, MODEL, KEY, TIMEOUT).await,
                Err(ModelCheckError::StructuredOutputUnsupported),
                "{parts:?}"
            );
        }
        // 沒有可轉的公司支援，或拒絕 schema
        for status in [400, 404, 422, 503] {
            let (e, _) = spawn(gateway(move || reply(status, "application/json", "{}"))).await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenRouter, MODEL, KEY, TIMEOUT).await,
                Err(ModelCheckError::StructuredOutputUnsupported),
                "{status}"
            );
        }
    }

    #[tokio::test]
    async fn verify_model_reports_an_unknown_openrouter_model_id() {
        let (e, seen) = spawn(fixed(400)).await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenRouter, MODEL, KEY, TIMEOUT).await,
            Err(ModelCheckError::ModelNotFound)
        );
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn verify_model_does_not_ask_nebius_to_stream_a_schema() {
        let (e, seen) = spawn(healthy()).await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::Nebius, MODEL, KEY, TIMEOUT).await,
            Ok(())
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|s| !s.body.contains("\"provider\"")));
    }

    fn flaky(status: u16, n: usize) -> Handler {
        let count = Arc::new(Mutex::new(0usize));
        let ok = healthy();
        Arc::new(move |s| {
            let mut c = count.lock().unwrap();
            *c += 1;
            if *c <= n {
                reply(
                    status,
                    "application/json",
                    r#"{"error":{"message":"busy"}}"#,
                )
            } else {
                ok(s)
            }
        })
    }

    #[tokio::test]
    async fn verify_model_retries_transient_provider_errors() {
        for status in [429, 500, 503] {
            let (e, seen) = spawn(flaky(status, 1)).await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
                Ok(()),
                "stream {status}"
            );
            assert_eq!(seen.lock().unwrap().len(), 3);
            let (e, _) = spawn(flaky(status, 2)).await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
                Ok(()),
                "twice {status}"
            );
        }
        let count = Arc::new(Mutex::new(0usize));
        let ok = healthy();
        let (e, _) = spawn(Arc::new(move |s| {
            let body: Value = serde_json::from_str(&s.body).unwrap_or_default();
            if body["stream"] != json!(true) {
                let mut c = count.lock().unwrap();
                *c += 1;
                if *c == 1 {
                    return reply(503, "application/json", "{}");
                }
            }
            ok(s)
        }))
        .await;
        assert_eq!(
            verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn verify_model_does_not_retry_definitive_failures() {
        for (status, want) in [
            (401, ModelCheckError::AuthFailed),
            (404, ModelCheckError::ModelNotFound),
        ] {
            let (e, seen) = spawn(fixed(status)).await;
            assert_eq!(
                verify_model_fast(&e, AdapterKind::OpenAI, MODEL, KEY, TIMEOUT).await,
                Err(want)
            );
            assert_eq!(seen.lock().unwrap().len(), 1, "{status}");
        }
    }

    #[test]
    fn reason_codes_are_stable_strings() {
        use ModelCheckError::*;
        let codes: Vec<&str> = [
            AuthFailed,
            ModelNotFound,
            StreamingUnsupported,
            StructuredOutputUnsupported,
            Other,
        ]
        .iter()
        .map(|e| e.code())
        .collect();
        assert_eq!(
            codes,
            [
                "auth_failed",
                "model_not_found",
                "streaming_unsupported",
                "structured_output_unsupported",
                "other"
            ]
        );
    }

    async fn verify_off_topic(
        decisions: StatusCode,
        chat: StatusCode,
    ) -> Result<OffTopicMethod, ModelCheckError> {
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
            Duration::ZERO,
        )
        .await
    }

    #[tokio::test]
    async fn the_decision_api_is_preferred_and_json_output_is_the_fallback() {
        let (ok, missing) = (StatusCode::OK, StatusCode::NOT_FOUND);
        assert_eq!(
            verify_off_topic(ok, missing).await,
            Ok(OffTopicMethod::Decisions)
        );
        assert_eq!(
            verify_off_topic(missing, ok).await,
            Ok(OffTopicMethod::Json)
        );
        assert_eq!(
            verify_off_topic(missing, missing).await,
            Err(ModelCheckError::ModelNotFound)
        );
        assert_eq!(
            verify_off_topic(StatusCode::UNAUTHORIZED, ok).await,
            Err(ModelCheckError::AuthFailed)
        );
    }
}

mod openai_wire_and_summary_contract {
    use std::{sync::Arc, time::Duration};

    use async_trait::async_trait;
    use axum::{Json, Router, http::header, response::IntoResponse, routing::post};
    use futures_util::StreamExt;
    use serde_json::Value;
    use socrates_chat_backend::{
        ai::{
            AiChunk, AiError, AiProvider, AiRequest, AiStream, MAX_CLAIM_CHARS, OpenAiProvider,
            SseDecoder, SseItem, build_summary_prompt, collect_background, is_no_clear_claim,
            key_pool::KeyPool,
            no_clear_claim,
            openai::{ChatBody, ChatMsg},
            parse_group_name, parse_regroup, parse_sse_line, parse_summary, traced_usage,
        },
        error::REQUEST_ID,
        observability::{
            diagnostics::Failure,
            logging,
            telemetry::{TraceContext, in_component_span, scope_trace},
        },
    };
    use tracing::Instrument;

    use crate::logs;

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

    struct SlowStart(Duration);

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

    #[tokio::test(start_paused = true)]
    async fn collect_waits_for_a_slow_first_chunk_within_the_total_limit() {
        let ai = SlowStart(Duration::from_millis(300));
        let text = collect_background(&ai, any_request(), Duration::from_secs(2)).await;
        assert_eq!(text.unwrap(), "{}");
    }

    #[tokio::test(start_paused = true)]
    async fn collect_fails_past_the_total_limit() {
        let ai = SlowStart(Duration::from_secs(2));
        let text = collect_background(&ai, any_request(), Duration::from_millis(200)).await;
        assert!(text.is_err());
    }

    #[tokio::test]
    async fn local_usage_is_read_after_finish_reason_and_scoped_to_each_request() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/chat/completions",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["stream_options"]["include_usage"], true);
                (
                    [(header::CONTENT_TYPE, "text/event-stream")],
                    "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7}}\ndata: [DONE]\n",
                )
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let keys = Arc::new(KeyPool::new(vec!["synthetic-test-key".into()]).unwrap());
        let ai = OpenAiProvider::new(&url, keys, "synthetic-model").with_no_proxy();
        let (result, trace) = traced_usage(
            collect_background(&ai, any_request(), Duration::from_secs(5)),
            true,
        )
        .await;
        assert_eq!(result.unwrap(), "ok");
        assert_eq!(trace.requests, 1);
        let usage = trace.usage.unwrap();
        assert_eq!((usage.input, usage.output), (Some(11), Some(7)));
        let (_, other) = traced_usage(async {}, true).await;
        assert!(other.usage.is_none());
        assert_eq!(other.requests, 0);
        server.abort();
    }

    #[tokio::test]
    async fn into_stream_inherits_trace_context_and_parent_spans_on_fallback() {
        let (captured, _guard) = logs::capture(|writer| {
            logging::json_subscriber()
                .with_env_filter(logging::env_filter(Some("info")))
                .with_writer(writer)
                .finish()
        });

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
        let provider = OpenAiProvider::new(&base_url, keys, "primary-model")
            .with_fallbacks(vec!["fallback-model".into()])
            .with_no_proxy();

        let root_trace = TraceContext::new_root();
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

        let output = REQUEST_ID
            .scope(
                req_id,
                scope_trace(
                    root_trace,
                    async {
                        in_component_span("ai", "reply_generation", async {
                            let mut stream = provider
                                .stream_chat(any_request())
                                .await
                                .expect("initial stream opens");
                            let mut text = String::new();
                            while let Some(chunk) = stream.next().await {
                                if let AiChunk::Text(chunk) = chunk.expect("fallback succeeds") {
                                    text.push_str(&chunk);
                                }
                            }
                            text
                        })
                        .await
                    }
                    .instrument(root_span),
                ),
            )
            .await;

        server.abort();
        assert_eq!(output, "ok");

        let out = captured.text();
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

mod off_topic_decisions_contract {
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::post,
    };
    use serde_json::{Value, json};
    use socrates_chat_backend::{
        ai::AiError,
        observability::diagnostics::Failure,
        off_topic::{
            Input,
            decisions::{Outcome, probability},
        },
    };

    async fn ask(
        provider: &str,
        status: StatusCode,
        body: Value,
    ) -> (Result<Outcome, AiError>, HeaderMap, Value) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let app = Router::new().route(
            "/v1/decisions",
            post(
                move |headers: HeaderMap, Json(request): Json<Value>| async move {
                    tx.send((headers, request)).unwrap();
                    (status, Json(body))
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let input = Input {
            topic: "電車難題".into(),
            question: "為什麼？".into(),
            answer: "寄到 student@example.com".into(),
        };
        let result = probability(provider, &base, "test-key", "decision-model", input).await;
        server.abort();
        let (headers, request) = rx.recv().await.unwrap();
        (result, headers, request)
    }

    fn is_masked(data: &Value) {
        assert_eq!(data["topic"], "電車難題");
        let answer = data["answer"].as_str().unwrap();
        assert!(!answer.contains("student@example.com"), "{answer}");
    }

    #[tokio::test]
    async fn openai_gets_one_masked_predicate() {
        let (result, headers, request) = ask(
            "openai",
            StatusCode::OK,
            json!({"answers": [{"type": "predicate", "name": "off_topic", "probability": 0.95}]}),
        )
        .await;
        assert_eq!(result.unwrap(), (0.95, None));
        assert_eq!(headers["authorization"], "Bearer test-key");
        assert_eq!(request["model"], "decision-model");
        assert_eq!(request["questions"][0]["type"], "predicate");
        is_masked(&request["input"][0]["content"][0]["data"]);
    }

    #[tokio::test]
    async fn gemini_gets_one_masked_yes_no_question_and_reports_its_tokens() {
        let (result, headers, request) = ask(
            "gemini",
            StatusCode::OK,
            json!({
                "answers": {"off_topic": {"type": "noul", "noul": 0.95, "confidence": 0.95}},
                "usage": {"total_input_tokens": 819, "total_output_tokens": 0},
            }),
        )
        .await;
        assert_eq!(result.unwrap(), (0.95, Some((819, 0))));
        assert_eq!(headers["x-goog-api-key"], "test-key");
        assert!(!headers.contains_key("authorization"));
        assert_eq!(request["model"], "decision-model");
        let question = &request["questions"]["off_topic"];
        assert_eq!(question["type"], "noul");
        assert!(question["criteria"]["true_description"].is_string());
        assert!(question["criteria"]["false_description"].is_string());
        is_masked(&serde_json::from_str(request["input"].as_str().unwrap()).unwrap());
    }

    #[tokio::test]
    async fn refusals_bad_values_and_http_errors_are_failures() {
        for (provider, answers) in [
            ("openai", json!([{"type": "refusal", "name": "off_topic"}])),
            (
                "openai",
                json!([{"type": "predicate", "name": "off_topic", "probability": 1.5}]),
            ),
            ("openai", json!([])),
            ("gemini", json!({})),
            ("gemini", json!({"off_topic": {"type": "noul"}})),
            (
                "gemini",
                json!({"off_topic": {"type": "noul", "noul": 1.5}}),
            ),
        ] {
            let (result, ..) = ask(provider, StatusCode::OK, json!({"answers": answers})).await;
            assert_eq!(result.unwrap_err().class(), Failure::InvalidOutput);
        }
        for provider in ["openai", "gemini"] {
            let (result, ..) = ask(provider, StatusCode::UNAUTHORIZED, json!({})).await;
            assert_eq!(result.unwrap_err().class(), Failure::InvalidKey);
        }
    }

    /// Gemini 的輸入安全過濾回 400，不是回答；當成檢查失敗而放行，不會攔下求助訊息。
    #[tokio::test]
    async fn an_input_blocked_by_the_provider_is_a_failure() {
        let (result, ..) = ask(
            "gemini",
            StatusCode::BAD_REQUEST,
            json!({"error": {"code": "safety", "message": "blocked"}}),
        )
        .await;
        assert!(result.is_err());
    }
}

mod web_search_contract {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    use axum::{
        Json, Router,
        extract::Query,
        http::{HeaderMap, StatusCode},
        routing::get,
    };
    use serde_json::json;
    use socrates_chat_backend::books::web_search::{BookWebSearch, BraveBookSearch, cited_pages};

    #[tokio::test]
    async fn search_uses_language_and_bounds_results_without_fetching_page_urls() {
        let queries = Arc::new(Mutex::new(Vec::new()));
        let recorded = queries.clone();
        let app = Router::new().route(
            "/",
            get(
                move |Query(params): Query<HashMap<String, String>>, headers: HeaderMap| {
                    assert_eq!(headers["x-subscription-token"], "synthetic-key");
                    assert_eq!(params["count"], "5");
                    recorded.lock().unwrap().push(params["search_lang"].clone());
                    async {
                        Json(json!({"web":{"results":[
                            {"title":"Synthetic","url":"https://example.test/book","description":"X".repeat(1300)},
                            {"title":"Invalid","url":"file:///etc/passwd"},
                            {"title":"Invalid","url":"https://user:secret@example.test/"}
                        ]}}))
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = BraveBookSearch::with_url("synthetic-key".into(), url);
        for language in ["zh-TW", "en", "es"] {
            let books = client.search("Synthetic Author", language).await.unwrap();
            assert_eq!(books.len(), 1);
            assert_eq!(books[0].snippet.chars().count(), 1200);
        }
        assert_eq!(*queries.lock().unwrap(), ["zh-hant", "en", "es"]);
        server.abort();
    }

    #[tokio::test]
    async fn provider_error_is_distinct_from_normal_zero_results() {
        for (payload, empty) in [
            (json!({"query":{"original":"Synthetic"}}), true),
            (json!({"error":"PRIVATE_PROVIDER_BODY"}), false),
            (json!({"web":{"results":null}}), false),
        ] {
            let app = Router::new().route(
                "/",
                get(move || {
                    let payload = payload.clone();
                    async { Json(payload) }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });
            let result = BraveBookSearch::with_url("synthetic-key".into(), url)
                .search("Synthetic", "en")
                .await;
            if empty {
                assert!(result.unwrap().is_empty());
            } else {
                assert!(result.is_err());
            }
            server.abort();
        }
    }

    #[tokio::test]
    async fn only_exhausted_plan_retries_once_with_distinct_key() {
        for (status, code, retry) in [
            (429, "QUOTA_LIMITED", true),
            (402, "USAGE_LIMIT_EXCEEDED", true),
            (402, "CREDIT_EXHAUSTED", true),
            (429, "RATE_LIMITED", false),
            (401, "INVALID_KEY", false),
            (500, "QUOTA_LIMITED", false),
        ] {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let log = calls.clone();
            let app = Router::new().route(
                "/",
                get(move |h: HeaderMap| {
                    let key = h["x-subscription-token"].to_str().unwrap().to_owned();
                    log.lock().unwrap().push(key.clone());
                    async move {
                        if key == "primary" {
                            (
                                StatusCode::from_u16(status).unwrap(),
                                Json(json!({"error":{"code":code}})),
                            )
                        } else {
                            (StatusCode::OK, Json(json!({"query":{}})))
                        }
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            let client =
                BraveBookSearch::with_url("primary".into(), url).with_backup(Some("second".into()));
            assert_eq!(client.search("Synthetic", "en").await.is_ok(), retry);
            let expected = if retry {
                vec!["primary", "second"]
            } else {
                vec!["primary"]
            };
            assert_eq!(*calls.lock().unwrap(), expected);
            server.abort();
        }
    }

    #[tokio::test]
    async fn paid_fallback_requires_both_environment_keys_to_be_exhausted() {
        use socrates_chat_backend::books::web_search::BookSearchError;
        let app = Router::new().route(
            "/",
            get(|headers: HeaderMap| async move {
                let code = if headers["x-subscription-token"] == "limited" {
                    "RATE_LIMITED"
                } else {
                    "QUOTA_LIMITED"
                };
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({"error":{"code":code}})),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for (backup, exhausted) in [("limited", false), ("exhausted", true)] {
            let client = BraveBookSearch::with_url("primary".into(), url.clone())
                .with_backup(Some(backup.into()));
            let result = client.search("Synthetic", "en").await;
            assert_eq!(
                matches!(result, Err(BookSearchError::QuotaExhausted)),
                exhausted
            );
        }
        server.abort();
    }

    #[test]
    fn only_accept_completed_search_with_a_single_cited_source() {
        let mut body = json!({"status":"completed","output":[{"type":"web_search_call","status":"completed","action":{"type":"search","sources":[{"url":"https://example.test/a"}]}},{"type":"message","content":[{"type":"output_text","text":"Synthetic author and title","annotations":[{"type":"url_citation","url":"https://example.test/a","title":"Synthetic"}]}]}]});
        assert_eq!(cited_pages(&body).len(), 1);
        body["output"][1]["content"][0]["annotations"][0]["url"] =
            json!("https://example.test/a?utm_source=openai");
        assert_eq!(cited_pages(&body).len(), 1);
        body["output"][1]["content"][0]["annotations"][0]["url"] =
            json!("https://example.test/a?id=another");
        assert!(cited_pages(&body).is_empty());
        body["output"][1]["content"][0]["annotations"][0]["url"] = json!("https://other.test/");
        assert!(cited_pages(&body).is_empty());
        body["output"][1]["content"][0]["annotations"][0]["url"] = json!("https://example.test/a");
        body["output"][0]["status"] = json!("failed");
        assert!(cited_pages(&body).is_empty());
    }
}

mod google_translation_contract {
    use std::sync::Arc;

    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::post,
    };
    use serde_json::{Value, json};
    use socrates_chat_backend::{
        AppState,
        ai::{GoogleTranslation, GoogleTranslationFailure as Failure},
        error::REQUEST_ID,
        observability::{
            logging,
            metrics::Metrics,
            telemetry::{TraceContext, scope_trace},
        },
    };
    use sqlx::postgres::PgPoolOptions;
    use tracing::Instrument;

    use crate::{common, logs};

    #[tokio::test]
    async fn sends_only_masked_text_and_rejects_changed_placeholders() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/translate", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/translate",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["x-goog-api-key"], "synthetic-key");
                assert_eq!(
                    body,
                    json!({
                        "q": ["完成 {n} 場", "聯絡 [EMAIL]"],
                        "source": "zh-TW",
                        "target": body["target"],
                        "format": "text",
                    })
                );
                if body["target"] == "zh-TW" {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                let title = if body["target"] == "en" {
                    "Finish {n} dialogues"
                } else {
                    "Completa diálogos"
                };
                Json(json!({"data": {"translations": [
                    {"translatedText": title},
                    {"translatedText": "Contact [EMAIL]"}
                ]}}))
                .into_response()
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = GoogleTranslation::new("synthetic-key").unwrap();
        let input = ["完成 {n} 場", "聯絡 student@example.com"];
        assert_eq!(
            client.translate_at(&endpoint, "zh-TW", "en", input).await,
            Ok(["Finish {n} dialogues".into(), "Contact [EMAIL]".into()])
        );
        assert_eq!(
            client.translate_at(&endpoint, "zh-TW", "es", input).await,
            Err(Failure::Other)
        );
        assert_eq!(
            client
                .translate_at(&endpoint, "zh-TW", "zh-TW", input)
                .await,
            Err(Failure::Other)
        );
        server.abort();
    }

    #[tokio::test]
    async fn classifies_quota_403_separately_from_other_failures() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/translate", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/translate",
            post(|Json(body): Json<Value>| async move {
                match body["target"].as_str().unwrap_or_default() {
                    "en" => (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error": {
                            "code": 403,
                            "message": "Daily Limit Exceeded",
                            "errors": [{
                                "message": "Daily Limit Exceeded",
                                "domain": "usageLimits",
                                "reason": "dailyLimitExceeded",
                            }],
                            "status": "PERMISSION_DENIED",
                        }})),
                    )
                        .into_response(),
                    "es" => (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error": {
                            "code": 403,
                            "message": "User Rate Limit Exceeded",
                            "errors": [{"reason": "userRateLimitExceeded"}],
                        }})),
                    )
                        .into_response(),
                    "ja" => (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error": {
                            "code": 403,
                            "message": "The caller does not have permission",
                            "errors": [{"reason": "forbidden"}],
                        }})),
                    )
                        .into_response(),
                    _ => (StatusCode::FORBIDDEN, "blocked by proxy").into_response(),
                }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = GoogleTranslation::new("synthetic-key").unwrap();
        let input = ["完成 {n} 場"];
        assert_eq!(
            client.translate_at(&endpoint, "zh-TW", "en", input).await,
            Err(Failure::Quota)
        );
        assert_eq!(
            client.translate_at(&endpoint, "zh-TW", "es", input).await,
            Err(Failure::Quota)
        );
        assert_eq!(
            client.translate_at(&endpoint, "zh-TW", "ja", input).await,
            Err(Failure::Other)
        );
        assert_eq!(
            client
                .translate_at(&endpoint, "zh-TW", "zh-TW", input)
                .await,
            Err(Failure::Other)
        );
        server.abort();
    }

    #[tokio::test]
    async fn translate_endpoint_emits_component_span_metrics_and_pii_free_logs() {
        let (captured, _guard) = logs::capture(|writer| {
            logging::json_subscriber()
                .with_env_filter(logging::env_filter(Some("info")))
                .with_writer(writer)
                .finish()
        });

        const SECRET_API_KEY: &str = "synthetic-google-api-key-999";
        const SECRET_EMAIL: &str = "student-secret@example.com";
        const SECRET_UPSTREAM_BODY: &str = "UPSTREAM-ERROR-DETAIL-SHOULD-NOT-LOG";

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/translate", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/translate",
            post(|Json(body): Json<Value>| async move {
                match body["target"].as_str().unwrap_or_default() {
                    "en" => Json(json!({"data": {"translations": [
                        {"translatedText": "Contact [EMAIL]"}
                    ]}}))
                    .into_response(),
                    "es" => (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error": {
                            "code": 403,
                            "message": "Daily Limit Exceeded",
                            "errors": [{"reason": "dailyLimitExceeded"}],
                        }})),
                    )
                        .into_response(),
                    _ => (StatusCode::BAD_GATEWAY, SECRET_UPSTREAM_BODY).into_response(),
                }
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let metrics = Arc::new(Metrics::new());
        let client =
            GoogleTranslation::with_metrics_no_proxy(SECRET_API_KEY, metrics.clone()).unwrap();

        let parent_trace = TraceContext::new_root();
        let expected_trace_id = parent_trace.trace_id.clone();
        let expected_parent_span = parent_trace.span_id.clone();
        let req_id = uuid::Uuid::new_v4().to_string();
        let expected_req_id = req_id.clone();
        let root_span = tracing::info_span!(
            "http_request",
            request_id = %req_id,
            trace_id = %parent_trace.trace_id,
            span_id = %parent_trace.span_id,
            method = "POST",
            route = "/api/summaries/{id}/translation"
        );

        let input = [format!("聯絡 {SECRET_EMAIL}")];
        REQUEST_ID
            .scope(
                req_id,
                scope_trace(
                    parent_trace,
                    async {
                        assert_eq!(
                            client
                                .translate_endpoint(&endpoint, "zh-TW", "en", [input[0].as_str()])
                                .await,
                            Some(["Contact [EMAIL]".to_string()])
                        );
                        assert_eq!(
                            client
                                .translate_endpoint(&endpoint, "zh-TW", "es", [input[0].as_str()])
                                .await,
                            None
                        );
                        assert_eq!(
                            client
                                .translate_endpoint(&endpoint, "zh-TW", "ja", [input[0].as_str()])
                                .await,
                            None
                        );
                    }
                    .instrument(root_span),
                ),
            )
            .await;

        server.abort();

        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        let state = AppState::new(
            pool,
            common::test_config(),
            Arc::new(common::FakeIdentity),
            common::FakeAi::with(vec![]),
        );
        let prom = metrics.render(&state);
        assert!(prom.contains("socrates_translations_total{provider=\"google\",outcome=\"ok\"} 1"));
        assert!(
            prom.contains("socrates_translations_total{provider=\"google\",outcome=\"quota\"} 1")
        );
        assert!(
            prom.contains("socrates_translations_total{provider=\"google\",outcome=\"error\"} 1")
        );
        assert!(
            prom.contains("socrates_translation_duration_seconds_count{provider=\"google\"} 3")
        );

        let out = captured.text();
        assert!(!out.contains(SECRET_API_KEY));
        assert!(!out.contains(SECRET_EMAIL));
        assert!(!out.contains(SECRET_UPSTREAM_BODY));

        let lines: Vec<Value> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["level"], "WARN");
        assert_eq!(lines[0]["fields"]["outcome"], "quota");
        assert_eq!(lines[1]["level"], "WARN");
        assert_eq!(lines[1]["fields"]["outcome"], "error");
        for line in &lines {
            assert_eq!(line["span"]["component"], "translation");
            assert_eq!(line["span"]["operation"], "google_translate");
            assert_eq!(line["span"]["trace_id"], expected_trace_id);
            assert_eq!(line["span"]["parent_span_id"], expected_parent_span);
            assert_eq!(line["span"]["request_id"], expected_req_id);
            let spans = line["spans"].as_array().expect("span tree");
            assert_eq!(spans.len(), 2);
            assert_eq!(spans[0]["name"], "http_request");
            assert_eq!(spans[1]["name"], "component");
            assert_eq!(spans[1]["component"], "translation");
        }
    }
}

mod maintenance_exempt_tests {
    use super::super::{LONG_RUNNING_ROUTES, is_long_running_route, maintenance_exempt};

    fn frontend_contract_pattern() -> regex::Regex {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../frontend/src/test/contract.ts"
        );
        let source = std::fs::read_to_string(path).expect("frontend contract helper is readable");
        let literal = source
            .lines()
            .find_map(|line| line.strip_prefix("const MAINTENANCE_EXEMPT = /"))
            .and_then(|rest| rest.strip_suffix('/'))
            .expect("contract.ts declares MAINTENANCE_EXEMPT as a regex literal");
        regex::Regex::new(&literal.replace("\\/", "/")).expect("MAINTENANCE_EXEMPT compiles")
    }

    #[test]
    fn matches_the_frontend_contract_helper_for_every_documented_path() {
        let frontend = frontend_contract_pattern();
        let documented = crate::openapi::document().paths.paths.into_keys();
        for path in documented.chain(["/api/docs".into(), "/api/docs/index.html".into()]) {
            assert_eq!(
                maintenance_exempt(&path),
                frontend.is_match(&path),
                "{path}"
            );
        }
    }

    #[test]
    fn long_running_route_matcher_matches_constant_list() {
        for route in LONG_RUNNING_ROUTES {
            assert!(is_long_running_route(route), "{route}");
        }
        for route in crate::openapi::document().paths.paths.into_keys() {
            assert_eq!(
                is_long_running_route(&route),
                LONG_RUNNING_ROUTES.contains(&route.as_str()),
                "{route}"
            );
        }
    }
}

mod timeout_observability_tests {
    use std::{sync::Arc, time::Duration};

    use axum::{
        Router,
        body::Body,
        http::{Extensions, HeaderMap, HeaderValue, Request, StatusCode, Version, header},
        routing::get,
    };
    use futures_util::StreamExt;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    use super::super::{
        CSP_API_DOCS, CSP_DEFAULT, HSTS, MAX_BODY_BYTES, is_compressible, with_layers,
    };
    use crate::{
        AppState,
        ai::{AiError, AiProvider, AiRequest, AiStream, key_pool::KeyPool},
        api_limit,
        auth::identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
        config::Config,
        observability::{self, logging::Captured},
        router::health,
        summary, voice,
    };

    struct DummyId;
    #[async_trait::async_trait]
    impl IdentityProvider for DummyId {
        async fn start(&self) -> Result<AuthRequest, IdentityError> {
            Ok(AuthRequest {
                url: String::new(),
                state: String::new(),
                nonce: String::new(),
                pkce_verifier: String::new(),
            })
        }
        async fn finish(&self, _: &str, _: &str, _: &str) -> Result<Identity, IdentityError> {
            Err(IdentityError)
        }
    }

    struct DummyAi;
    #[async_trait::async_trait]
    impl AiProvider for DummyAi {
        async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
            Err(AiError::unclassified())
        }
    }

    fn dummy_state(request_timeout: Duration) -> AppState {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://unused@127.0.0.1:1/unused")
            .unwrap();
        let config = Config {
            exploration_shadow: false,
            exploration_dynamic_experiment: false,
            exploration_view_enabled: false,
            exploration_parameters: Default::default(),
            exploration_strategy: None,
            exploration_strategy_ab: None,
            exploration_active_classrooms: Vec::new(),
            exploration_dynamic_all: false,
            exploration_ledger_model: None,
            database_url: String::new(),
            app_base_url: "https://app.test".into(),
            google_client_id: "c".into(),
            google_client_secret: "s".into(),
            google_redirect_url: "https://app.test/cb".into(),
            google_translation_api_key: None,
            summary_translation_retry_secs: None,
            google_books_api_key: None,
            brave_book_search_key: None,
            book_embeddings: None,
            book_digests: None,
            book_search_fallback: Default::default(),
            book_recommendation_diagnostics_dir: None,
            book_proposal_mode: Default::default(),
            book_lookup_mode: Default::default(),
            book_verification_cache_ttl: None,
            admin_emails: vec![],
            admin_initial_password: None,
            cookie_secure: true,
            listen_addr: "127.0.0.1:0".into(),
            trusted_proxies: vec![],
            login_rate_burst: 10,
            login_rate_replenish: Duration::from_secs(1),
            ai_usage_max: 10,
            api_limits: api_limit::ApiLimits::default(),
            ai_usage_window: Duration::from_secs(60),
            frontend_dir: None,
            openai_keys: Arc::new(KeyPool::empty()),
            openai_model: "m".into(),
            openai_fallback_models: vec![],
            openai_reasoning_effort: None,
            openai_base_url: "http://127.0.0.1:1".into(),
            openai_stt_base_url: None,
            openai_tts_base_url: None,
            openai_stt_model: None,
            openai_tts_model: None,
            openai_tts_voice: "alloy".into(),
            openai_tts_fallback_model: None,
            voice_direct: voice::orchestrator::DirectVoiceConfig::default(),
            cascade_realtime_url: None,
            cascade_llm_token: None,
            cascade_max_sessions: None,
            internal_listen_addr: None,
            wrap_up_turn: 3,
            max_turns: 5,
            off_topic: None,
            language_guard: crate::ai::lang_check::GuardSettings::default(),
            ai_first_token_timeout: Duration::from_secs(1),
            ai_total_timeout: Duration::from_secs(3),
            argument_tree_timeout: Duration::from_secs(1),
            request_timeout,
            demo_mode: false,
            smtp: None,
            teacher_key_cipher: None,
            classroom_ai_routing: false,
            monitored_services: vec![],
            service_probe_interval: Duration::from_secs(30),
            database_max_connections: 1,
            metrics_token: None,
            trace_capture: observability::trace_spans::CaptureConfig::default(),
        };
        AppState::new(pool, config, Arc::new(DummyId), Arc::new(DummyAi))
    }

    #[test]
    fn only_storable_text_responses_are_compressible() {
        let compressible = |content_type: &'static str, cache: Option<&'static str>| {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
            if let Some(cache) = cache {
                headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            }
            is_compressible(
                StatusCode::OK,
                Version::HTTP_11,
                &headers,
                &Extensions::new(),
            )
        };
        assert!(compressible("application/json", None));
        assert!(compressible(
            "text/javascript; charset=utf-8",
            Some("public, max-age=86400")
        ));
        assert!(!compressible("application/json", Some("no-store")));
        assert!(!compressible("text/event-stream", None));
        assert!(!compressible("audio/wav", None));
    }

    #[tokio::test]
    async fn request_timeout_returns_408_traceparent_and_increments_metrics() {
        let state = dummy_state(Duration::from_millis(5));
        let router = with_layers(
            Router::new().route("/api/hang", get(std::future::pending::<StatusCode>)),
            state.clone(),
        );

        let res = router
            .oneshot(Request::get("/api/hang").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::REQUEST_TIMEOUT);
        assert!(
            res.headers()
                .contains_key(observability::telemetry::TRACEPARENT_HEADER)
        );

        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_request_timeouts_total{route=\"/api/hang\"} 1"));
        assert!(prom.contains(
            "socrates_http_request_errors_total{route=\"/api/hang\",error_code=\"request_timeout\"} 1"
        ));
    }

    #[tokio::test]
    async fn sse_stream_tracks_in_flight_errors_and_client_disconnects() {
        use std::convert::Infallible;

        use axum::response::sse::{Event, Sse};
        use tokio::sync::mpsc;
        use tokio_stream::wrappers::ReceiverStream;

        let state = dummy_state(Duration::from_secs(5));

        let (tx_ok, rx_ok) = mpsc::channel::<Result<Event, Infallible>>(4);
        let rx_ok = Arc::new(tokio::sync::Mutex::new(Some(rx_ok)));

        let (tx_err, rx_err) = mpsc::channel::<Result<Event, Infallible>>(4);
        let rx_err = Arc::new(tokio::sync::Mutex::new(Some(rx_err)));

        let (_tx_drop, rx_drop) = mpsc::channel::<Result<Event, Infallible>>(4);
        let rx_drop = Arc::new(tokio::sync::Mutex::new(Some(rx_drop)));

        let router = with_layers(
            Router::new()
                .route(
                    "/api/sse-ok",
                    get({
                        let rx_ok = Arc::clone(&rx_ok);
                        move || async move {
                            let rx = rx_ok.lock().await.take().unwrap();
                            Sse::new(ReceiverStream::new(rx))
                        }
                    }),
                )
                .route(
                    "/api/sse-err",
                    get({
                        let rx_err = Arc::clone(&rx_err);
                        move || async move {
                            let rx = rx_err.lock().await.take().unwrap();
                            Sse::new(ReceiverStream::new(rx))
                        }
                    }),
                )
                .route(
                    "/api/sse-drop",
                    get({
                        let rx_drop = Arc::clone(&rx_drop);
                        move || async move {
                            let rx = rx_drop.lock().await.take().unwrap();
                            Sse::new(ReceiverStream::new(rx))
                        }
                    }),
                ),
            state.clone(),
        );

        let res = router
            .clone()
            .oneshot(Request::get("/api/sse-ok").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(
            res.headers()
                .contains_key(observability::telemetry::TRACEPARENT_HEADER)
        );
        assert!(
            state
                .metrics
                .render(&state)
                .contains("socrates_http_requests_in_flight 1")
        );
        tx_ok
            .send(Ok(Event::default().event("done").data("{}")))
            .await
            .unwrap();
        drop(tx_ok);
        let _ = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_requests_in_flight 0"));
        assert!(prom.contains(
            "socrates_http_requests_total{method=\"GET\",route=\"/api/sse-ok\",status_class=\"2xx\"} 1"
        ));

        let res = router
            .clone()
            .oneshot(Request::get("/api/sse-err").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(
            state
                .metrics
                .render(&state)
                .contains("socrates_http_requests_in_flight 1")
        );
        tx_err
            .send(Ok(Event::default()
                .event("error")
                .data(r#"{"code":"ai_unavailable"}"#)))
            .await
            .unwrap();
        drop(tx_err);
        let _ = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_requests_in_flight 0"));
        assert!(prom.contains(
            "socrates_http_request_errors_total{route=\"/api/sse-err\",error_code=\"ai_unavailable\"} 1"
        ));

        let res = router
            .oneshot(Request::get("/api/sse-drop").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(
            state
                .metrics
                .render(&state)
                .contains("socrates_http_requests_in_flight 1")
        );
        drop(res);
        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_requests_in_flight 0"));
        assert!(prom.contains(
            "socrates_http_requests_total{method=\"GET\",route=\"/api/sse-drop\",status_class=\"2xx\"} 1"
        ));
        assert!(
            !prom.contains("socrates_http_requests_aborted_total{"),
            "SSE handoff must disarm RequestGuard and never record pre-response aborts: {prom}"
        );
    }

    #[tokio::test]
    async fn aborted_non_sse_request_logs_warning_and_increments_aborted_metric() {
        let captured = Captured::default();
        let subscriber = observability::logging::json_subscriber()
            .with_env_filter(observability::logging::env_filter(Some("info")))
            .with_writer(captured.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let state = dummy_state(Duration::from_secs(30));
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
        let entered_tx = Arc::new(tokio::sync::Mutex::new(Some(entered_tx)));
        let router = with_layers(
            Router::new().route(
                "/api/slow-non-sse",
                get({
                    let entered_tx = Arc::clone(&entered_tx);
                    move || async move {
                        if let Some(tx) = entered_tx.lock().await.take() {
                            let _ = tx.send(());
                        }
                        std::future::pending::<StatusCode>().await
                    }
                }),
            ),
            state.clone(),
        );

        let upstream_trace = "4bf92f3577b34da6a3ce929d0e0e4736";
        let req = Request::get("/api/slow-non-sse")
            .header(
                observability::telemetry::TRACEPARENT_HEADER,
                format!("00-{upstream_trace}-00f067aa0ba902b7-01"),
            )
            .body(Body::empty())
            .unwrap();

        let mut fut = Box::pin(router.oneshot(req));
        tokio::select! {
            _ = &mut fut => panic!("pending handler should not complete"),
            res = entered_rx => res.unwrap(),
        }
        assert!(
            state
                .metrics
                .render(&state)
                .contains("socrates_http_requests_in_flight 1")
        );

        drop(fut);

        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_requests_in_flight 0"));
        assert!(prom.contains(
            "socrates_http_requests_aborted_total{method=\"GET\",route=\"/api/slow-non-sse\"} 1"
        ));
        assert!(
            !prom.contains(
                "socrates_http_requests_total{method=\"GET\",route=\"/api/slow-non-sse\""
            )
        );

        let out = captured.text();
        let entry: serde_json::Value = serde_json::from_str(
            out.lines()
                .find(|l| l.contains("request aborted"))
                .expect("request aborted log line"),
        )
        .unwrap();
        assert_eq!(entry["level"], "WARN");
        assert_eq!(entry["fields"]["message"], "request aborted");
        assert_eq!(entry["fields"]["reason"], "client_disconnected");
        assert_eq!(entry["fields"]["method"], "GET");
        assert_eq!(entry["fields"]["route"], "/api/slow-non-sse");
        assert_eq!(entry["fields"]["trace_id"], upstream_trace);
        assert!(entry["fields"]["span_id"].is_string());
        assert!(entry["fields"]["request_id"].is_string());
        assert!(entry["fields"]["duration_ms"].is_u64());
        assert_eq!(entry["span"]["name"], "http_request");
        assert_eq!(entry["span"]["trace_id"], upstream_trace);
        assert_eq!(entry["span"]["parent_span_id"], "00f067aa0ba902b7");
    }

    #[tokio::test]
    async fn panicking_handler_logs_error_abort_without_leaking_payload_and_releases_in_flight() {
        use std::panic::AssertUnwindSafe;

        use futures_util::FutureExt;

        const PANIC_SECRET: &str = "SENSITIVE-HANDLER-PANIC-PAYLOAD-42";

        let captured = Captured::default();
        let subscriber = observability::logging::json_subscriber()
            .with_env_filter(observability::logging::env_filter(Some("info")))
            .with_writer(captured.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);

        let state = dummy_state(Duration::from_secs(30));
        let router = with_layers(
            Router::new().route(
                "/api/boom",
                get(|| async {
                    panic!("{PANIC_SECRET}");
                    #[allow(unreachable_code)]
                    StatusCode::OK
                }),
            ),
            state.clone(),
        );

        let upstream_trace = "abcdef0123456789abcdef0123456789";
        let req = Request::get("/api/boom")
            .header(
                observability::telemetry::TRACEPARENT_HEADER,
                format!("00-{upstream_trace}-1122334455667788-01"),
            )
            .body(Body::empty())
            .unwrap();

        let panicked = AssertUnwindSafe(router.oneshot(req)).catch_unwind().await;
        assert!(panicked.is_err());

        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_requests_in_flight 0"));
        assert!(prom.contains(
            "socrates_http_requests_aborted_total{method=\"GET\",route=\"/api/boom\"} 1"
        ));

        let out = captured.text();
        assert!(!out.contains(PANIC_SECRET));
        let entry: serde_json::Value = serde_json::from_str(
            out.lines()
                .find(|l| l.contains("request aborted"))
                .expect("panic request aborted log line"),
        )
        .unwrap();
        assert_eq!(entry["level"], "ERROR");
        assert_eq!(entry["fields"]["message"], "request aborted");
        assert_eq!(entry["fields"]["reason"], "panic");
        assert_eq!(entry["fields"]["route"], "/api/boom");
        assert_eq!(entry["fields"]["trace_id"], upstream_trace);
        assert_eq!(entry["span"]["name"], "http_request");
        assert_eq!(entry["span"]["trace_id"], upstream_trace);
        assert_eq!(entry["span"]["parent_span_id"], "1122334455667788");
    }

    #[tokio::test]
    async fn ai_translation_fallback_records_translation_metrics() {
        struct StubAi(Result<String, AiError>);
        #[async_trait::async_trait]
        impl AiProvider for StubAi {
            async fn stream_chat(&self, _: AiRequest) -> Result<AiStream, AiError> {
                let res = self.0.clone().map(crate::ai::AiChunk::Text);
                Ok(futures_util::stream::once(async move { res }).boxed())
            }
        }

        let mut state = dummy_state(Duration::from_secs(5));
        state.ai = Arc::new(StubAi(Ok(
            r#"{"stance":"Keep rule","reasons":"Fairness"}"#.into()
        )));
        let translated = summary::translation::via_ai(&state, "en", ["守規則", "公平"])
            .await
            .expect("ok AI summary translation");
        assert_eq!(translated.stance, "Keep rule");

        state.ai = Arc::new(StubAi(Err(AiError::unclassified())));
        assert!(
            summary::translation::via_ai(&state, "en", ["守規則", "公平"])
                .await
                .is_err()
        );

        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_translations_total{provider=\"ai\",outcome=\"ok\"} 1"));
        assert!(prom.contains("socrates_translations_total{provider=\"ai\",outcome=\"error\"} 1"));
        assert!(prom.contains("socrates_translation_duration_seconds_count{provider=\"ai\"} 2"));
    }

    #[tokio::test]
    async fn http_pipeline_preserves_csrf_body_limit_headers_and_rejections() {
        use axum::{body::Bytes, routing::post};

        let state = dummy_state(Duration::from_secs(5));
        let router = with_layers(
            Router::new()
                .route("/health", get(health))
                .route("/api/docs", get(|| async { "docs" }))
                .route(
                    "/api/echo",
                    post(|body: Bytes| async move { format!("len={}", body.len()) }),
                )
                .route(
                    "/internal/cascade/ping",
                    post(|body: Bytes| async move { format!("int={}", body.len()) }),
                ),
            state.clone(),
        );

        // 1. /health 回傳標準 JSON、安全標頭（含 HSTS）與追蹤標頭
        let res = router
            .clone()
            .oneshot(Request::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json"
        );
        assert_eq!(
            res.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
            CSP_DEFAULT
        );
        assert_eq!(
            res.headers()
                .get(header::STRICT_TRANSPORT_SECURITY)
                .unwrap(),
            HSTS
        );
        assert!(
            res.headers()
                .contains_key(observability::telemetry::REQUEST_ID_HEADER)
        );
        assert!(
            res.headers()
                .contains_key(observability::telemetry::TRACEPARENT_HEADER)
        );
        let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(body.as_ref(), br#"{"status":"ok"}"#);

        // 2. /api/docs 使用 CSP_API_DOCS
        let res = router
            .clone()
            .oneshot(Request::get("/api/docs").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            res.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
            CSP_API_DOCS
        );

        // 3. POST /api/echo 缺少 Origin 時被 CSRF 擋下，仍帶安全標頭與 request_id
        let res = router
            .clone()
            .oneshot(Request::post("/api/echo").body(Body::from("hi")).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(
            res.headers()
                .contains_key(observability::telemetry::REQUEST_ID_HEADER)
        );
        assert_eq!(res.headers().get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
        let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"]["code"], "csrf");
        assert!(json["error"]["request_id"].is_string());

        // 4. /internal/cascade/* 免 CSRF 檢查
        let res = router
            .clone()
            .oneshot(
                Request::post("/internal/cascade/ping")
                    .body(Body::from("ok"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // 5. 超過 DefaultBodyLimit（64 KiB）轉成結構化 413 payload_too_large
        let oversized = vec![b'a'; MAX_BODY_BYTES + 1];
        let res = router
            .clone()
            .oneshot(
                Request::post("/api/echo")
                    .header(header::ORIGIN, "https://app.test")
                    .body(Body::from(oversized))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"]["code"], "payload_too_large");

        // 6. 方法不符轉成結構化 405 method_not_allowed 且保留 Allow 標頭
        let res = router
            .clone()
            .oneshot(Request::get("/api/echo").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert!(res.headers().contains_key(header::ALLOW));
        let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"]["code"], "method_not_allowed");

        // 所有請求完成後 in-flight 必須歸零
        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_http_requests_in_flight 0\n"));
    }
}

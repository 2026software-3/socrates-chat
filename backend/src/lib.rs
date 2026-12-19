#![warn(clippy::print_stdout, clippy::print_stderr, clippy::unwrap_used)]

use std::{
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, MatchedPath, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::StreamExt;
use serde::Serialize;
use sqlx::PgPool;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};
use tracing::Instrument;
use utoipa_redoc::Redoc;

use crate::{
    ai::AiProvider,
    config::Config,
    error::{ApiError, ErrorBody},
    identity::IdentityProvider,
    pii::MaskingAi,
    voice::{OpenAiVoice, VoiceProvider},
};

/// SQL 條件：這場對話沒有進行中的回覆（未 claim，或 claim 已超過 `$2` 秒的逾時上限而視為過期）。
/// 定義在所有模組之前才能被它們使用。
macro_rules! generation_unclaimed {
    () => {
        "(generating_since IS NULL OR generating_since < now() - make_interval(secs => $2))"
    };
}

mod access_log;
pub mod accounts;
pub mod achievement_admin;
pub mod achievements;
pub mod activity_store;
pub mod admin_audit;
pub mod admin_health;
pub mod admin_teacher_keys;
pub(crate) mod admin_voice_nodes;
pub(crate) mod admin_voice_service_nodes;
pub mod ai;
pub mod ai_job_store;
pub mod ai_jobs;
pub mod ai_providers;
mod ai_route;
pub mod ai_usage;
pub mod announcements;
pub mod argument_tree;
pub mod auth;
pub mod auth_store;
pub mod book_editions;
pub mod book_import;
pub mod book_recommendations;
pub mod book_sources;
pub mod book_store;
pub mod book_verifications;
pub mod book_web_search;
pub mod book_works;
pub mod books;
pub mod cascade;
pub mod catalog;
pub mod chat;
pub mod claims;
pub mod classroom_ai_settings;
pub mod classroom_ai_store;
pub mod classroom_store;
pub mod classrooms;
pub mod client_ip;
pub mod complaints;
pub mod config;
pub mod dashboard;
pub mod demo;
pub mod diagnostics;
pub mod error;
pub mod error_fingerprints;
pub mod genai_provider;
mod google_translation;
pub mod healthcheck;
pub mod identity;
pub mod json_reply;
pub mod key_pool;
pub mod lang_check;
pub mod logging;
pub mod login_rate_limit;
pub mod mail;
pub mod main_argument_tree;
pub mod metrics;
pub(crate) mod mutex;
pub mod openapi;
pub mod pagination;
pub mod password;
pub mod pii;
pub mod points;
pub mod purchase;
pub mod radar;
pub mod radar_scoring;
pub mod radar_store;
pub mod reply;
pub mod request_stats;
pub mod roster;
pub mod roster_store;
pub mod service_monitor;
pub mod startup_retry;
pub mod student_notifications;
pub mod summary;
pub mod summary_translation;
pub mod system_ai;
pub mod system_key_store;
pub mod tasks;
pub mod teacher_key_crypto;
pub mod teacher_key_store;
pub mod teacher_key_usage;
pub mod teacher_keys;
pub mod telemetry;
pub mod topic_dimensions;
pub mod topic_translations;
pub mod trace_spans;
pub mod usage_api;
pub(crate) mod user_limit;
pub mod voice;
pub(crate) mod voice_node_relay;
pub mod voice_nodes;
pub mod voice_orchestrator;
pub mod voice_sentence;
pub mod voice_service_nodes;
pub mod voice_vad;

pub const MAX_BODY_BYTES: usize = 1024 * 1024;

/// 改用 `Config::long_request_timeout` 的路由。SSE 路由不在此列：AI 回覆在背景工作產生，
/// 標頭之前只有讀取 JSON body 與資料庫查詢，標頭送出後串流不受逾時影響。
pub const LONG_RUNNING_ROUTES: [&str; 14] = [
    "/api/books/search",
    "/api/books/{id}/editions",
    "/api/admin/announcements",
    "/api/admin/announcements/{id}",
    "/api/admin/announcements/{id}/retranslate",
    "/api/summaries/{id}/translation",
    "/api/voice/transcribe",
    "/api/voice/speech",
    "/api/classrooms/{id}/roster/import",
    "/api/teacher/keys/{id}/test",
    "/api/teacher/keys/models",
    "/api/admin/system-ai/model",
    "/api/admin/system-ai/models",
    "/api/admin/system-ai/keys/{id}/test",
];

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub identity: Arc<dyn IdentityProvider>,
    pub ai: Arc<dyn AiProvider>,
    /// 外部書目來源；可替換為測試來源，不讓測試呼叫真實服務。
    pub book_source: Arc<dyn book_sources::BookSource>,
    pub book_web_search: Option<Arc<dyn book_web_search::BookWebSearch>>,
    pub(crate) google_translation: Option<google_translation::GoogleTranslation>,
    pub(crate) dimension_jobs: Arc<topic_dimensions::Jobs>,
    pub voice: Arc<dyn VoiceProvider>,
    pub(crate) speech_slots: Arc<voice::SpeechSlots>,
    pub voice_sessions: Arc<cascade::VoiceSessions>,
    pub voice_nodes: Arc<voice_nodes::VoiceNodes>,
    pub voice_service_nodes: Arc<voice_service_nodes::VoiceServiceNodes>,
    pub voice_engine: Option<Arc<voice_orchestrator::VoiceEngine>>,
    pub live: Arc<reply::LiveReplies>,
    pub(crate) translation_limit: Arc<user_limit::UserLimiter>,
    pub(crate) summary_translation_wake: Arc<tokio::sync::Notify>,
    pub(crate) ai_usage: Arc<user_limit::UserLimiter>,
    pub(crate) maintenance: Arc<announcements::MaintenanceFlag>,
    pub(crate) announcement_retries: Arc<announcements::RetryJobs>,
    pub(crate) key_verifier: Arc<dyn ai_providers::KeyVerifier>,
    pub(crate) model_verifier: Arc<dyn ai_providers::ModelVerifier>,
    pub(crate) key_test_limit: Arc<user_limit::UserLimiter>,
    pub(crate) model_lister: Arc<dyn ai_providers::ModelLister>,
    pub(crate) model_list_limit: Arc<user_limit::UserLimiter>,
    pub(crate) key_rotation: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) route_endpoint: Option<String>,
    pub(crate) service_monitor: Arc<service_monitor::Monitor>,
    pub(crate) request_stats: Arc<request_stats::RequestStats>,
    pub(crate) metrics: Arc<metrics::Metrics>,
    pub(crate) process_started_at: chrono::DateTime<chrono::Utc>,
    pub(crate) last_cleanup: Arc<std::sync::atomic::AtomicI64>,
    pub(crate) version: String,
}

impl AppState {
    pub fn new(
        pool: PgPool,
        config: Config,
        identity: Arc<dyn IdentityProvider>,
        ai: Arc<dyn AiProvider>,
    ) -> Self {
        let voice = Arc::new(OpenAiVoice::from_config(&config));
        let book_source = Arc::new(book_sources::HttpBookSource::new(
            config.google_books_api_key.clone(),
        ));
        let book_web_search = config.brave_book_search_key.clone().map(|key| {
            Arc::new(book_web_search::BraveBookSearch::new(key))
                as Arc<dyn book_web_search::BookWebSearch>
        });
        let metrics = Arc::new(metrics::Metrics::new());
        let google_translation = config
            .google_translation_api_key
            .as_deref()
            .and_then(|key| {
                google_translation::GoogleTranslation::with_metrics(key, metrics.clone())
            });
        let ai_usage = Arc::new(user_limit::UserLimiter::new(
            config.ai_usage_max,
            config.ai_usage_window,
        ));
        let voice_service_nodes = Arc::new(
            voice_service_nodes::VoiceServiceNodes::with_metrics(
                config.voice_direct.asr_url.as_deref(),
                config.voice_direct.tts_url.as_deref(),
                metrics.clone(),
            )
            // 要在 `with_env_session` 之前：它依這個開關判斷 `VOICE_NODE_URL` 能不能用
            .with_insecure_node_http(config.voice_direct.allow_insecure_node_http)
            .with_env_session(
                config.voice_direct.node_url.as_deref(),
                config.voice_direct.node_token.clone(),
            )
            .with_token_cipher(config.teacher_key_cipher.clone()),
        );
        Self {
            pool,
            service_monitor: Arc::new(service_monitor::Monitor::with_metrics(
                &config.monitored_services,
                metrics.clone(),
            )),
            request_stats: Arc::default(),
            metrics,
            process_started_at: chrono::Utc::now(),
            last_cleanup: Arc::default(),
            version: version_from(std::env::var("GIT_COMMIT").ok().as_deref()),
            config: Arc::new(config),
            identity,
            ai: Arc::new(MaskingAi::new(ai)),
            google_translation,
            dimension_jobs: Arc::default(),
            voice,
            book_source,
            book_web_search,
            speech_slots: Arc::default(),
            voice_sessions: Arc::default(),
            voice_nodes: Arc::default(),
            voice_service_nodes,
            voice_engine: None,
            live: Arc::default(),
            translation_limit: Arc::default(),
            summary_translation_wake: Arc::default(),
            ai_usage,
            maintenance: Arc::default(),
            announcement_retries: Arc::default(),
            key_verifier: Arc::new(ai_providers::HttpKeyVerifier),
            model_verifier: Arc::new(ai_providers::HttpModelVerifier),
            key_test_limit: Arc::new(user_limit::UserLimiter::new(
                teacher_keys::KEY_TEST_MAX,
                teacher_keys::KEY_TEST_WINDOW,
            )),
            model_lister: Arc::new(ai_providers::HttpModelLister),
            model_list_limit: Arc::new(user_limit::UserLimiter::new(
                teacher_keys::MODEL_LIST_MAX_CALLS,
                teacher_keys::MODEL_LIST_WINDOW,
            )),
            key_rotation: Arc::default(),
            route_endpoint: None,
        }
    }

    pub fn with_book_source(mut self, source: Arc<dyn book_sources::BookSource>) -> Self {
        self.book_source = source;
        self
    }

    pub fn with_book_web_search(mut self, search: Arc<dyn book_web_search::BookWebSearch>) -> Self {
        self.book_web_search = Some(search);
        self
    }

    /// 啟動每日清理與請求統計的每分鐘寫入。
    pub fn spawn_housekeeping(&self) {
        book_verifications::spawn_cleanup(self.pool.clone());
        diagnostics::spawn_retention_with_metrics(
            self.pool.clone(),
            self.last_cleanup.clone(),
            self.metrics.clone(),
        );
        request_stats::spawn(self);
        error_fingerprints::spawn(self);
    }

    pub async fn flush_request_stats(&self) {
        self.request_stats.flush(&self.pool).await;
    }

    pub fn with_voice(mut self, voice: Arc<dyn VoiceProvider>) -> Self {
        self.voice = voice;
        self
    }

    pub fn with_voice_engine(mut self, engine: Arc<voice_orchestrator::VoiceEngine>) -> Self {
        self.voice_engine = Some(engine);
        self
    }

    pub fn with_google_translation(mut self, key: &str) -> Self {
        self.google_translation =
            google_translation::GoogleTranslation::with_metrics(key, self.metrics.clone());
        self
    }

    pub fn with_key_verifier(mut self, verifier: Arc<dyn ai_providers::KeyVerifier>) -> Self {
        self.key_verifier = verifier;
        self
    }

    pub fn with_model_lister(mut self, lister: Arc<dyn ai_providers::ModelLister>) -> Self {
        self.model_lister = lister;
        self
    }

    pub fn with_model_list_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        self.model_list_limit = Arc::new(user_limit::UserLimiter::new(max, window));
        self
    }

    pub fn with_model_verifier(mut self, verifier: Arc<dyn ai_providers::ModelVerifier>) -> Self {
        self.model_verifier = verifier;
        self
    }

    pub fn with_route_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.route_endpoint = Some(endpoint.into());
        self
    }

    pub fn with_key_test_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        self.key_test_limit = Arc::new(user_limit::UserLimiter::new(max, window));
        self
    }

    pub fn with_translation_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        self.translation_limit = Arc::new(user_limit::UserLimiter::new(max, window));
        self
    }
}

/// 版本字串：取 `GIT_COMMIT` 最後一段（部署的映像標籤像 `staging-abc123456789`）的前 12 碼；
/// 沒有提供時用套件版本。
fn version_from(commit: Option<&str>) -> String {
    commit
        .and_then(|v| v.trim().rsplit('-').next())
        .map(|v| v.chars().take(12).collect::<String>())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

#[cfg(test)]
mod version_tests {
    use super::version_from;

    #[test]
    fn takes_the_commit_part_of_an_image_tag() {
        assert_eq!(version_from(Some("staging-abc123456789")), "abc123456789");
        assert_eq!(version_from(Some(" abc1234567890123 ")), "abc123456789");
        assert_eq!(version_from(Some("")), env!("CARGO_PKG_VERSION"));
        assert_eq!(version_from(None), env!("CARGO_PKG_VERSION"));
    }
}

#[cfg(test)]
mod maintenance_exempt_tests {
    use super::maintenance_exempt;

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
}

#[cfg(test)]
mod timeout_observability_tests {
    use std::{sync::Arc, time::Duration};

    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode},
        routing::get,
    };
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        ai::{AiError, AiProvider, AiRequest, AiStream},
        identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
        key_pool::KeyPool,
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
            exploration_local_active: false,
            exploration_view_enabled: false,
            exploration_parameters: Default::default(),
            exploration_strategy: None,
            exploration_strategy_ab: None,
            exploration_active_classrooms: Vec::new(),
            exploration_dynamic_all: false,
            database_url: String::new(),
            app_base_url: "https://app.test".into(),
            google_client_id: "c".into(),
            google_client_secret: "s".into(),
            google_redirect_url: "https://app.test/cb".into(),
            google_translation_api_key: None,
            google_books_api_key: None,
            brave_book_search_key: None,
            book_recommendation_diagnostics_dir: None,
            book_verification_cache_ttl: None,
            admin_emails: vec![],
            admin_initial_password: None,
            cookie_secure: true,
            listen_addr: "127.0.0.1:0".into(),
            trusted_proxies: vec![],
            login_rate_burst: 10,
            login_rate_replenish: Duration::from_secs(1),
            ai_usage_max: 10,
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
            voice_direct: voice_orchestrator::DirectVoiceConfig::default(),
            cascade_realtime_url: None,
            cascade_llm_token: None,
            cascade_max_sessions: None,
            internal_listen_addr: None,
            wrap_up_turn: 3,
            max_turns: 5,
            language_guard: crate::lang_check::GuardSettings::default(),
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
            trace_capture: trace_spans::CaptureConfig::default(),
        };
        AppState::new(pool, config, Arc::new(DummyId), Arc::new(DummyAi))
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
        assert!(res.headers().contains_key(telemetry::TRACEPARENT_HEADER));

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
        assert!(res.headers().contains_key(telemetry::TRACEPARENT_HEADER));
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
        use std::{io, sync::Mutex};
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
        let subscriber = crate::logging::json_subscriber()
            .with_env_filter(crate::logging::env_filter(Some("info")))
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
                telemetry::TRACEPARENT_HEADER,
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

        let out = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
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
        use std::{io, panic::AssertUnwindSafe, sync::Mutex};

        use futures_util::FutureExt;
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

        const PANIC_SECRET: &str = "SENSITIVE-HANDLER-PANIC-PAYLOAD-42";

        let captured = Captured::default();
        let subscriber = crate::logging::json_subscriber()
            .with_env_filter(crate::logging::env_filter(Some("info")))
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
                telemetry::TRACEPARENT_HEADER,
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

        let out = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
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
        let translated = summary_translation::via_ai(&state, "en", ["守規則", "公平"])
            .await
            .expect("ok AI summary translation");
        assert_eq!(translated.stance, "Keep rule");

        state.ai = Arc::new(StubAi(Err(AiError::unclassified())));
        assert!(
            summary_translation::via_ai(&state, "en", ["守規則", "公平"])
                .await
                .is_err()
        );

        let prom = state.metrics.render(&state);
        assert!(prom.contains("socrates_translations_total{provider=\"ai\",outcome=\"ok\"} 1"));
        assert!(prom.contains("socrates_translations_total{provider=\"ai\",outcome=\"error\"} 1"));
        assert!(prom.contains("socrates_translation_duration_seconds_count{provider=\"ai\"} 2"));
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Health {
    #[schema(example = "ok")]
    status: &'static str,
}

/// 就緒檢查等資料庫回應的時間上限。資料庫卡住（連線被占滿、網路黑洞）時探針不能跟著卡住：
/// 它比 pool 預設的取連線逾時（30 秒）與全域請求逾時（10 秒）都短。
/// 探針端的逾時設定必須大於這個值，才收得到結構化的 503 而不是探針自己逾時。
const READY_DB_TIMEOUT: Duration = Duration::from_secs(3);

pub fn app(state: AppState) -> Router {
    let mut router = public_routes(&state);
    if state.config.internal_listen_addr.is_none() {
        router = router.merge(cascade::internal_routes());
    }
    with_layers(router, state)
}

/// 內部端點專用的 router（`INTERNAL_LISTEN_ADDR` 的監聽器）：同樣的中介層，只有 `/internal/cascade/*`。
pub fn internal_app(state: AppState) -> Router {
    with_layers(cascade::internal_routes(), state)
}

fn public_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/api/openapi.json", get(openapi_json))
        .merge(auth::routes(
            state.config.trusted_proxies.clone(),
            state.config.login_rate_burst,
            state.config.login_rate_replenish,
        ))
        .merge(roster::routes())
        .merge(classrooms::routes())
        .merge(classroom_ai_settings::routes())
        .merge(accounts::routes())
        .merge(dashboard::routes())
        .merge(claims::routes())
        .merge(catalog::routes())
        .merge(books::routes())
        .merge(book_editions::routes())
        .merge(book_works::routes())
        .merge(topic_dimensions::routes())
        .merge(radar::routes())
        .merge(exploration::routes())
        .merge(chat::routes())
        .merge(reply::routes())
        .merge(diagnostics::routes())
        .merge(trace_spans::routes())
        .merge(error_fingerprints::routes())
        .merge(service_monitor::routes())
        .merge(admin_health::routes())
        .merge(admin_audit::routes())
        .merge(metrics::routes())
        .merge(admin_voice_nodes::routes())
        .merge(admin_voice_service_nodes::routes())
        .merge(summary::routes())
        .merge(book_recommendations::routes())
        .merge(argument_tree::routes())
        .merge(voice::routes())
        .merge(cascade::routes())
        .merge(points::routes())
        .merge(tasks::routes())
        .merge(purchase::routes())
        .merge(achievement_admin::routes())
        .merge(achievements::routes())
        .merge(complaints::routes())
        .merge(demo::routes())
        .merge(ai_usage::routes())
        .merge(ai_jobs::routes())
        .merge(teacher_keys::routes())
        .merge(admin_teacher_keys::routes())
        .merge(system_ai::routes())
        .merge(usage_api::routes())
        .merge(announcements::routes())
        .merge(student_notifications::routes())
        .route("/api/docs/redoc.standalone.js", get(redoc_js))
        .route("/api/docs", get(redoc_html))
}

fn with_layers(router: Router<AppState>, state: AppState) -> Router {
    router
        .fallback(fallback)
        // 最內層：維護模式開啟時擋下非管理者；其餘層（CSRF、逾時、request ID、安全標頭）照常包住它
        .layer(middleware::from_fn_with_state(
            state.clone(),
            maintenance_gate,
        ))
        .layer(middleware::from_fn(api_rejections))
        .layer(middleware::from_fn_with_state(state.clone(), check_origin))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            request_timeout,
        ))
        // 最外層：讓所有錯誤回應（含 CSRF 拒絕）都帶 request ID
        .layer(middleware::from_fn_with_state(state.clone(), request_id))
        // 真正的最外層：所有回應（含錯誤與 CSRF 拒絕）都補上安全標頭
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_headers,
        ))
        .with_state(state)
}

/// Redoc HTML 以 `LazyLock` 延遲組裝，避免每個測試建立 `app()` 時重複建構與序列化整份 OpenAPI 文件。
async fn redoc_html() -> impl IntoResponse {
    static HTML: LazyLock<String> = LazyLock::new(|| {
        Redoc::new(openapi::document())
            .custom_html(include_str!("redoc.html"))
            .to_html()
    });
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        HTML.as_str(),
    )
}

/// Redoc 2.5.4 的 bundle（MIT，來源與授權見 `src/redoc/` 與 docs/THIRD-PARTY-NOTICES.md），
/// 由後端自己提供，讓 API reference 不依賴外部 CDN。
async fn redoc_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        include_str!("redoc/redoc.standalone.js"),
    )
}

async fn openapi_json() -> impl IntoResponse {
    static DOC: LazyLock<String> = LazyLock::new(|| {
        serde_json::to_string(&openapi::document()).expect("openapi document serializes")
    });
    ([(header::CONTENT_TYPE, "application/json")], DOC.as_str())
}

async fn health() -> Json<Health> {
    Json(Health { status: "ok" })
}

/// 就緒檢查（S-09.3）：以 `SELECT 1` 確認資料庫連得上，失敗或逾時回 503。
/// 與 `/health`（只表示程序存活）不同；探針不需登入。日誌與回應只帶固定的錯誤種類，
/// 不含連線字串、主機或資料庫的錯誤訊息。失敗的紀錄看 stdout 的 tracing 輸出。
#[utoipa::path(
    get,
    path = "/ready",
    tag = "ops",
    summary = "就緒檢查",
    description = "檢查資料庫連線（`SELECT 1`，最多等 3 秒）。公開，供探針與告警使用；`/health` 則只表示程序存活。",
    security(()),
    responses(
        (status = 200, description = "資料庫可連線", body = Health),
        (status = 503, description = "資料庫無法連線或逾時（`database_unavailable`）", body = ErrorBody)
    )
)]
pub(crate) async fn ready(State(state): State<AppState>) -> Response {
    match probe_database(&state.pool).await {
        Ok(Ok(_)) => Json(Health { status: "ok" }).into_response(),
        Ok(Err(e)) => {
            tracing::warn!(class = %error::db_error_class(&e), "readiness check failed");
            database_unavailable()
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "readiness check failed");
            database_unavailable()
        }
    }
}

async fn probe_database(
    pool: &PgPool,
) -> Result<Result<i32, sqlx::Error>, tokio::time::error::Elapsed> {
    telemetry::in_component_span(
        "database",
        "readiness_probe",
        tokio::time::timeout(
            READY_DB_TIMEOUT,
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool),
        ),
    )
    .await
}

fn database_unavailable() -> Response {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "database_unavailable",
        "資料庫暫時無法使用",
    )
    .into_response()
}

/// `/assets/` 底下是檔名帶內容雜湊的建置產物：可以長期快取，找不到就是 404（重新部署後舊分頁要的 chunk
/// 已不存在，不能拿 `index.html` 充數）。其餘（`index.html`、前端路由）每次重新驗證，部署後才拿得到新的檔名。
async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    let path = req.uri().path();
    let is_api = is_api_path(path);
    let Some(dir) = state.config.frontend_dir.as_ref().filter(|_| !is_api) else {
        return ApiError::not_found().into_response();
    };
    let hashed = path.starts_with("/assets/");
    let files = ServeDir::new(dir).precompressed_gzip();
    let served = if hashed {
        files.oneshot(req).await.map(IntoResponse::into_response)
    } else {
        files
            .fallback(ServeFile::new(dir.join("index.html")).precompressed_gzip())
            .oneshot(req)
            .await
            .map(IntoResponse::into_response)
    };
    let mut res = match served {
        Ok(res) => res,
        Err(never) => match never {},
    };
    let found = res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED;
    let cache = if hashed && found {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

async fn request_id(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let request_uuid = uuid::Uuid::new_v4();
    let id = request_uuid.to_string();
    let trace = telemetry::TraceContext::from_traceparent(
        req.headers()
            .get(telemetry::TRACEPARENT_HEADER)
            .and_then(|v| v.to_str().ok()),
    );
    let traceparent = trace.traceparent();
    let method = req.method().clone();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(MatchedPath::as_str)
        .unwrap_or(access_log::FALLBACK_ROUTE)
        .to_string();
    let span = tracing::info_span!(
        "http_request",
        request_id = %id,
        trace_id = %trace.trace_id,
        span_id = %trace.span_id,
        parent_span_id = trace.parent_span_id.as_deref(),
        method = %method,
        route = %route
    );
    let in_flight = state.metrics.track_http_in_flight();
    let started = Instant::now();
    let guard = access_log::RequestGuard::new(
        span.clone(),
        started,
        access_log::RequestLogEntry {
            request_id: id.clone(),
            trace_id: trace.trace_id.clone(),
            span_id: trace.span_id.clone(),
            method: method.to_string(),
            route: route.clone(),
            status: 0,
            duration_ms: 0,
            error_code: None,
        },
        state.metrics.clone(),
        in_flight,
    );
    let spans = Arc::new(trace_spans::Collector::default());
    let root_trace = trace.clone();
    let anchor = Arc::new(trace_spans::AsyncTraceAnchor::new(
        &state,
        root_trace.clone(),
        route.clone(),
        spans.clone(),
    ));
    let mut res = error::REQUEST_ID
        .scope(
            id,
            telemetry::scope_trace(
                trace,
                trace_spans::scope_anchor(
                    anchor.clone(),
                    trace_spans::scope(
                        spans.clone(),
                        diagnostics::scope_request(
                            request_uuid,
                            &route,
                            next.run(req).instrument(span.clone()),
                        ),
                    ),
                ),
            ),
        )
        .await;
    let (in_flight, mut entry) = guard.disarm();
    if let Ok(v) = HeaderValue::from_str(&entry.request_id) {
        res.headers_mut().insert(telemetry::REQUEST_ID_HEADER, v);
    }
    if let Ok(v) = HeaderValue::from_str(&traceparent) {
        res.headers_mut().insert(telemetry::TRACEPARENT_HEADER, v);
    }
    let status = res.status().as_u16();
    let elapsed = started.elapsed();
    let duration_ms = elapsed.as_millis() as u64;
    let error_code = res
        .extensions()
        .get::<error::ErrorCode>()
        .map(|code| code.0.to_string());
    entry.status = status;
    entry.duration_ms = duration_ms;
    entry.error_code = error_code;
    if is_event_stream(&res) {
        let (parts, body) = res.into_parts();
        let mut log =
            access_log::StreamLog::new(span, started, entry, state.clone(), anchor, in_flight);
        let body = Body::from_stream(body.into_data_stream().map(move |chunk| {
            if let Ok(bytes) = &chunk {
                log.observe(bytes);
            }
            chunk
        }));
        return Response::from_parts(parts, body);
    }
    state.request_stats.record(status, duration_ms);
    trace_spans::finish_with_anchor(&state, &anchor, status, elapsed, false);
    state.metrics.record_http_request(
        &entry.method,
        &entry.route,
        status,
        elapsed,
        entry.error_code.as_deref(),
    );
    access_log::record(&span, &entry);
    drop(in_flight);
    res
}

fn is_event_stream(res: &Response) -> bool {
    res.headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"))
}

fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

fn maintenance_exempt(path: &str) -> bool {
    matches!(
        path,
        "/api/announcements"
            | "/api/openapi.json"
            | "/api/auth/login"
            | "/api/auth/logout"
            | "/api/auth/google/login"
            | "/api/auth/google/callback"
    ) || path.starts_with("/api/docs")
}

async fn maintenance_gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    use axum::extract::FromRequestParts;

    let path = req.uri().path();
    let gated = is_api_path(path) || path.starts_with("/internal/");
    if !gated
        || maintenance_exempt(path)
        || (path == "/api/admin/metrics" && metrics::has_valid_metrics_token(&state, req.headers()))
        || !state.maintenance.is_on(&state.pool).await
    {
        return next.run(req).await;
    }
    let (mut parts, body) = req.into_parts();
    match auth::AnyCurrentUser::from_request_parts(&mut parts, &state).await {
        Ok(user) if user.0.roles.admin => {
            parts
                .extensions
                .insert(auth::MaintenanceAuthenticatedUser(user));
            next.run(Request::from_parts(parts, body)).await
        }
        Ok(_) => announcements::MAINTENANCE_ERROR.into_response(),
        Err(e) => {
            tracing::debug!(
                code = e.code,
                "maintenance gate could not resolve the session"
            );
            announcements::MAINTENANCE_ERROR.into_response()
        }
    }
}

/// 框架本身的拒絕（`Json`／`Path`／`Query` 解析失敗、方法不符、本文過大）是純文字，沒有 API error code。
/// `/api` 底下統一轉成標準錯誤格式，讓前端與 request log 都拿得到固定的 code；
/// 原回應的標頭（例如 405 的 `Allow`）與 extension（例如不進 ring 的標記）都保留。
async fn api_rejections(req: Request, next: Next) -> Response {
    let is_api = is_api_path(req.uri().path());
    let res = next.run(req).await;
    if !is_api || res.extensions().get::<error::ErrorCode>().is_some() {
        return res;
    }
    let (code, message) = match res.status() {
        StatusCode::BAD_REQUEST => ("bad_request", "請求格式不正確"),
        StatusCode::METHOD_NOT_ALLOWED => ("method_not_allowed", "不支援此方法"),
        StatusCode::PAYLOAD_TOO_LARGE => ("payload_too_large", "請求內容過大"),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ("unsupported_media_type", "不支援的內容類型"),
        StatusCode::UNPROCESSABLE_ENTITY => ("invalid_body", "請求內容不符合格式"),
        _ => return res,
    };
    let (original, _) = res.into_parts();
    let mut replaced = ApiError::new(original.status, code, message).into_response();
    for (name, value) in &original.headers {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            replaced.headers_mut().append(name.clone(), value.clone());
        }
    }
    replaced.extensions_mut().extend(original.extensions);
    replaced
}

/// 請求逾時：從收到請求到送出回應標頭為止（含讀取 body 與 handler 處理），
/// 避免慢速送出 body 的連線（slow-loris）長時間占用。逾時時中止 handler（交易未提交即回滾），
/// 回 `408 request_timeout`。
async fn request_timeout(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(MatchedPath::as_str)
        .unwrap_or(access_log::FALLBACK_ROUTE)
        .to_string();
    let limit = if LONG_RUNNING_ROUTES.contains(&route.as_str()) {
        state.config.long_request_timeout()
    } else {
        state.config.request_timeout
    };
    match tokio::time::timeout(limit, next.run(req)).await {
        Ok(res) => res,
        Err(_) => {
            state.metrics.record_http_timeout(&route);
            tracing::warn!(
                route = %route,
                timeout_ms = limit.as_millis() as u64,
                "request timed out"
            );
            ApiError::new(StatusCode::REQUEST_TIMEOUT, "request_timeout", "請求逾時")
                .into_response()
        }
    }
}

async fn check_origin(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    // 內部端點只認共用密鑰、不看 cookie，瀏覽器帶不上身分，沒有 CSRF 問題
    if !safe && !req.uri().path().starts_with(cascade::INTERNAL_PREFIX) {
        let origin = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok());
        if origin != Some(state.config.app_base_url.as_str()) {
            let route = req
                .extensions()
                .get::<MatchedPath>()
                .map(MatchedPath::as_str)
                .unwrap_or(access_log::FALLBACK_ROUTE);
            tracing::warn!(method = %req.method(), route, "csrf origin rejected");
            return Err(ApiError::forbidden("csrf", "請求來源不被允許"));
        }
    }
    Ok(next.run(req).await)
}

/// 一般頁面（SPA 與 API）的 CSP：只允許同源資源。樣式需 `'unsafe-inline'`（React 的 `style` 屬性）；
/// `blob:` 給語音播放與圖片預覽。圖片另外放行推薦書封的來源（S-06.3 §7.1）：Google Books、Open Library，
/// 以及 Open Library 轉址後的 archive.org（CSP 也檢查轉址後的網域）。
const CSP_DEFAULT: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob: https://books.google.com https://covers.openlibrary.org \
https://archive.org https://*.us.archive.org; media-src 'self' blob:; font-src 'self' data:; connect-src 'self'; \
object-src 'none'; base-uri 'self'; frame-ancestors 'none'; form-action 'self'";

/// `/api/docs` 的 Redoc 頁面有行內初始化 script，且用 blob worker，只有這個路徑放寬。
const CSP_API_DOCS: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
connect-src 'self'; worker-src blob:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; \
form-action 'self'";

/// HSTS 一年。不加 `includeSubDomains`／`preload`：網域可能是共用的（例如 Tailscale 的 ts.net）。
const HSTS: &str = "max-age=31536000";

/// 只有 `APP_BASE_URL` 是 https 時才送 HSTS（http 開發環境送了會讓瀏覽器之後拒絕 http）。
async fn security_headers(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let csp = if path == "/api/docs" || path.starts_with("/api/docs/") {
        CSP_API_DOCS
    } else {
        CSP_DEFAULT
    };
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if state.config.app_base_url.starts_with("https://") {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static(HSTS),
        );
    }
    res
}

pub mod argument_registry;
pub mod dialogue_scoring;
pub mod dimension_dialogue;
pub mod exploration;
pub mod exploration_debug;
pub mod exploration_events;
pub mod exploration_references;
pub mod exploration_store;
pub mod exploration_strategy;
pub mod exploration_structured;

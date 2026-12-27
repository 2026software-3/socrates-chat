#![warn(clippy::print_stdout, clippy::print_stderr, clippy::unwrap_used)]

use std::{
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, MatchedPath, Request, State},
    http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, Version, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::StreamExt;
use serde::Serialize;
use sqlx::PgPool;
use tower::ServiceExt;
use tower_http::{
    CompressionLevel,
    compression::{
        CompressionLayer,
        predicate::{Predicate, SizeAbove},
    },
    services::{ServeDir, ServeFile},
};
use tracing::Instrument;
use utoipa_redoc::Redoc;

use crate::{
    ai::AiProvider,
    ai::pii::MaskingAi,
    auth::identity::IdentityProvider,
    config::Config,
    error::{ApiError, ErrorBody},
    voice::{OpenAiVoice, VoiceProvider},
};

/// SQL 條件：這場對話沒有進行中的回覆（未 claim，或 claim 已超過 `$2` 秒的逾時上限而視為過期）。
/// 定義在所有模組之前才能被它們使用。
macro_rules! generation_unclaimed {
    () => {
        "(generating_since IS NULL OR generating_since < now() - make_interval(secs => $2))"
    };
}

pub mod accounts;
pub mod achievements;
pub mod ai;
pub mod announcements;
pub mod api_limit;
pub mod audit;
pub mod auth;
pub mod books;
pub mod catalog;
pub mod chat;
pub mod classrooms;
pub mod client_ip;
pub mod complaints;
pub mod config;
pub mod dashboard;
pub mod demo;
pub mod error;
pub mod healthcheck;
pub mod mail;
pub(crate) mod mutex;
pub mod off_topic;
pub mod openapi;
pub mod outfits;
pub mod pagination;
pub mod points;
pub mod purchase;
pub mod radar;
pub mod startup_retry;
pub mod student_notifications;
pub mod summary;
pub mod system_ai;
pub mod tasks;
pub mod teacher_keys;
pub(crate) mod user_limit;
pub mod voice;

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
pub struct AppState(Arc<AppStateInner>);

impl std::ops::Deref for AppState {
    type Target = AppStateInner;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for AppState {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

#[derive(Clone)]
pub struct AppStateInner {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub identity: Arc<dyn IdentityProvider>,
    pub ai: Arc<dyn AiProvider>,
    /// 外部書目來源；可替換為測試來源，不讓測試呼叫真實服務。
    pub(crate) search_rotations: Arc<books::search_keys::Rotations>,
    pub book_source: Arc<dyn books::sources::BookSource>,
    pub book_web_fallback: Option<Arc<dyn books::web_search::BookWebSearch>>,
    pub book_web_search: Option<Arc<dyn books::web_search::BookWebSearch>>,
    pub(crate) google_translation: Option<summary::google_translation::GoogleTranslation>,
    pub(crate) dimension_jobs: Arc<catalog::topic_dimensions::Jobs>,
    pub voice: Arc<dyn VoiceProvider>,
    pub(crate) speech_slots: Arc<voice::SpeechSlots>,
    pub voice_sessions: Arc<voice::cascade::VoiceSessions>,
    pub voice_nodes: Arc<voice::nodes::VoiceNodes>,
    pub voice_service_nodes: Arc<voice::service_nodes::VoiceServiceNodes>,
    pub voice_engine: Option<Arc<voice::orchestrator::VoiceEngine>>,
    pub live: Arc<chat::reply::LiveReplies>,
    pub(crate) translation_limit: Arc<user_limit::UserLimiter>,
    pub(crate) summary_translation_wake: Arc<tokio::sync::Notify>,
    pub(crate) ai_usage: Arc<user_limit::UserLimiter>,
    pub(crate) api_limiter: Arc<api_limit::ApiLimiter>,
    pub(crate) maintenance: Arc<announcements::MaintenanceFlag>,
    pub(crate) announcement_retries: Arc<announcements::RetryJobs>,
    pub(crate) key_verifier: Arc<dyn ai::providers::KeyVerifier>,
    pub(crate) model_verifier: Arc<dyn ai::providers::ModelVerifier>,
    pub(crate) key_test_limit: Arc<user_limit::UserLimiter>,
    pub(crate) model_lister: Arc<dyn ai::providers::ModelLister>,
    pub(crate) model_list_limit: Arc<user_limit::UserLimiter>,
    pub(crate) key_rotation: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) route_endpoint: Option<String>,
    pub(crate) service_monitor: Arc<observability::service_monitor::Monitor>,
    pub(crate) request_stats: Arc<observability::request_stats::RequestStats>,
    pub(crate) metrics: Arc<observability::metrics::Metrics>,
    pub(crate) process_started_at: chrono::DateTime<chrono::Utc>,
    pub(crate) last_cleanup: Arc<std::sync::atomic::AtomicI64>,
    pub(crate) version: String,
    pub(crate) enable_hsts: bool,
    pub(crate) static_files: Option<(ServeDir, ServeDir<ServeFile>)>,
}

impl AppState {
    pub fn new(
        pool: PgPool,
        config: Config,
        identity: Arc<dyn IdentityProvider>,
        ai: Arc<dyn AiProvider>,
    ) -> Self {
        let voice = Arc::new(OpenAiVoice::from_config(&config));
        let book_source = Arc::new(books::sources::HttpBookSource::new(
            config.google_books_api_key.clone(),
        ));
        let book_web_fallback = config
            .brave_book_search_key
            .as_ref()
            .and_then(|_| config.book_search_fallback.openai());
        let book_web_search = config.brave_book_search_key.clone().map(|key| {
            Arc::new(
                books::web_search::BraveBookSearch::new(key)
                    .with_backup(config.book_search_fallback.backup.clone()),
            ) as Arc<dyn books::web_search::BookWebSearch>
        });
        let metrics = Arc::new(observability::metrics::Metrics::new());
        let google_translation = config
            .google_translation_api_key
            .as_deref()
            .and_then(|key| {
                summary::google_translation::GoogleTranslation::with_metrics(key, metrics.clone())
            });
        let ai_usage = Arc::new(user_limit::UserLimiter::new(
            config.ai_usage_max,
            config.ai_usage_window,
        ));
        let api_limiter = Arc::new(api_limit::ApiLimiter::new(
            config.api_limits,
            config.trusted_proxies.clone(),
        ));
        let voice_service_nodes = Arc::new(
            voice::service_nodes::VoiceServiceNodes::with_metrics(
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
        let enable_hsts = config.app_base_url.starts_with("https://");
        let static_files = config.frontend_dir.as_ref().map(|dir| {
            (
                ServeDir::new(dir).precompressed_br().precompressed_gzip(),
                ServeDir::new(dir)
                    .precompressed_br()
                    .precompressed_gzip()
                    .fallback(
                        ServeFile::new(dir.join("index.html"))
                            .precompressed_br()
                            .precompressed_gzip(),
                    ),
            )
        });
        Self(Arc::new(AppStateInner {
            pool,
            service_monitor: Arc::new(observability::service_monitor::Monitor::with_metrics(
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
            search_rotations: Arc::default(),
            book_source,
            book_web_search,
            book_web_fallback,
            speech_slots: Arc::default(),
            voice_sessions: Arc::default(),
            voice_nodes: Arc::default(),
            voice_service_nodes,
            voice_engine: None,
            live: Arc::default(),
            translation_limit: Arc::default(),
            summary_translation_wake: Arc::default(),
            ai_usage,
            api_limiter,
            maintenance: Arc::default(),
            announcement_retries: Arc::default(),
            key_verifier: Arc::new(ai::providers::HttpKeyVerifier),
            model_verifier: Arc::new(ai::providers::HttpModelVerifier),
            key_test_limit: Arc::new(user_limit::UserLimiter::new(
                teacher_keys::KEY_TEST_MAX,
                teacher_keys::KEY_TEST_WINDOW,
            )),
            model_lister: Arc::new(ai::providers::HttpModelLister),
            model_list_limit: Arc::new(user_limit::UserLimiter::new(
                teacher_keys::MODEL_LIST_MAX_CALLS,
                teacher_keys::MODEL_LIST_WINDOW,
            )),
            key_rotation: Arc::default(),
            route_endpoint: None,
            enable_hsts,
            static_files,
        }))
    }

    pub fn with_book_source(mut self, source: Arc<dyn books::sources::BookSource>) -> Self {
        Arc::make_mut(&mut self.0).book_source = source;
        self
    }

    pub fn with_book_web_search(
        mut self,
        search: Arc<dyn books::web_search::BookWebSearch>,
    ) -> Self {
        Arc::make_mut(&mut self.0).book_web_search = Some(search);
        self
    }

    /// 啟動每日清理與請求統計的每分鐘寫入。
    pub fn spawn_housekeeping(&self) {
        books::verifications::spawn_cleanup(self.pool.clone());
        if let Some(service) = &self.config.book_digests {
            service.spawn_recovery(&self.pool);
        }
        observability::diagnostics::spawn_retention_with_metrics(
            self.pool.clone(),
            self.last_cleanup.clone(),
            self.metrics.clone(),
        );
        observability::request_stats::spawn(self);
        observability::error_fingerprints::spawn(self);
        api_limit::spawn_cleanup(self);
    }

    pub async fn flush_request_stats(&self) {
        self.request_stats.flush(&self.pool).await;
    }

    pub fn with_voice(mut self, voice: Arc<dyn VoiceProvider>) -> Self {
        Arc::make_mut(&mut self.0).voice = voice;
        self
    }

    pub fn with_voice_engine(mut self, engine: Arc<voice::orchestrator::VoiceEngine>) -> Self {
        Arc::make_mut(&mut self.0).voice_engine = Some(engine);
        self
    }

    pub fn with_google_translation(mut self, key: &str) -> Self {
        let metrics = self.metrics.clone();
        Arc::make_mut(&mut self.0).google_translation =
            summary::google_translation::GoogleTranslation::with_metrics(key, metrics);
        self
    }

    pub fn with_key_verifier(mut self, verifier: Arc<dyn ai::providers::KeyVerifier>) -> Self {
        Arc::make_mut(&mut self.0).key_verifier = verifier;
        self
    }

    pub fn with_model_lister(mut self, lister: Arc<dyn ai::providers::ModelLister>) -> Self {
        Arc::make_mut(&mut self.0).model_lister = lister;
        self
    }

    pub fn with_model_list_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        Arc::make_mut(&mut self.0).model_list_limit =
            Arc::new(user_limit::UserLimiter::new(max, window));
        self
    }

    pub fn with_model_verifier(mut self, verifier: Arc<dyn ai::providers::ModelVerifier>) -> Self {
        Arc::make_mut(&mut self.0).model_verifier = verifier;
        self
    }

    pub fn with_route_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        Arc::make_mut(&mut self.0).route_endpoint = Some(endpoint.into());
        self
    }

    pub fn with_key_test_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        Arc::make_mut(&mut self.0).key_test_limit =
            Arc::new(user_limit::UserLimiter::new(max, window));
        self
    }

    pub fn with_translation_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        Arc::make_mut(&mut self.0).translation_limit =
            Arc::new(user_limit::UserLimiter::new(max, window));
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

    #[test]
    fn long_running_route_matcher_matches_constant_list() {
        for route in super::LONG_RUNNING_ROUTES {
            assert!(super::is_long_running_route(route), "{route}");
        }
        for route in crate::openapi::document().paths.paths.into_keys() {
            assert_eq!(
                super::is_long_running_route(&route),
                super::LONG_RUNNING_ROUTES.contains(&route.as_str()),
                "{route}"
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
        ai::key_pool::KeyPool,
        ai::{AiError, AiProvider, AiRequest, AiStream},
        auth::identity::{AuthRequest, Identity, IdentityError, IdentityProvider},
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
        let subscriber = crate::observability::logging::json_subscriber()
            .with_env_filter(crate::observability::logging::env_filter(Some("info")))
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
        let subscriber = crate::observability::logging::json_subscriber()
            .with_env_filter(crate::observability::logging::env_filter(Some("info")))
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
        Arc::make_mut(&mut state.0).ai = Arc::new(StubAi(Ok(
            r#"{"stance":"Keep rule","reasons":"Fairness"}"#.into(),
        )));
        let translated = summary::translation::via_ai(&state, "en", ["守規則", "公平"])
            .await
            .expect("ok AI summary translation");
        assert_eq!(translated.stance, "Keep rule");

        Arc::make_mut(&mut state.0).ai = Arc::new(StubAi(Err(AiError::unclassified())));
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
        router = router.merge(voice::cascade::internal_routes());
    }
    with_layers(router, state)
}

/// 內部端點專用的 router（`INTERNAL_LISTEN_ADDR` 的監聽器）：同樣的中介層，只有 `/internal/cascade/*`。
pub fn internal_app(state: AppState) -> Router {
    with_layers(voice::cascade::internal_routes(), state)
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
        .merge(classrooms::roster::routes())
        .merge(classrooms::routes())
        .merge(classrooms::ai_settings::routes())
        .merge(accounts::routes())
        .merge(dashboard::routes())
        .merge(summary::claims::routes())
        .merge(catalog::routes())
        .merge(books::routes())
        .merge(books::editions::routes())
        .merge(books::works::routes())
        .merge(catalog::topic_dimensions::routes())
        .merge(radar::routes())
        .merge(exploration::routes())
        .merge(chat::routes())
        .merge(chat::reply::routes())
        .merge(observability::diagnostics::routes())
        .merge(observability::trace_spans::routes())
        .merge(observability::error_fingerprints::routes())
        .merge(observability::service_monitor::routes())
        .merge(observability::health::routes())
        .merge(observability::audit::routes())
        .merge(observability::metrics::routes())
        .merge(voice::admin_nodes::routes())
        .merge(voice::admin_service_nodes::routes())
        .merge(summary::routes())
        .merge(books::recommendations::routes())
        .merge(summary::argument_tree::routes())
        .merge(voice::routes())
        .merge(voice::cascade::routes())
        .merge(points::routes())
        .merge(tasks::routes())
        .merge(purchase::routes())
        .merge(outfits::routes())
        .merge(achievements::admin::routes())
        .merge(achievements::routes())
        .merge(complaints::routes())
        .merge(demo::routes())
        .merge(ai::usage::routes())
        .merge(ai::jobs::routes())
        .merge(teacher_keys::routes())
        .merge(teacher_keys::admin::routes())
        .merge(system_ai::routes())
        .merge(ai::usage_api::routes())
        .merge(announcements::routes())
        .merge(student_notifications::routes())
        .route("/api/docs/redoc.standalone.js", get(redoc_js))
        .route("/api/docs", get(redoc_html))
}

/// 比一個 TCP 封包還小的回應，壓縮省不到往返。
const COMPRESS_MIN_BYTES: u64 = 1024;

/// 只壓縮列出的文字類型：SSE 壓縮後會被緩衝，逐字輸出就不即時。
/// `no-store` 的回應可能含一次性密碼等機密，不壓縮，避免由壓縮後的長度推測內容（BREACH）。
fn is_compressible(_: StatusCode, _: Version, headers: &HeaderMap, _: &Extensions) -> bool {
    let is_text = headers.get(header::CONTENT_TYPE).is_some_and(|value| {
        ["application/json", "text/html", "text/javascript"]
            .iter()
            .any(|kind| value.as_bytes().starts_with(kind.as_bytes()))
    });
    let no_store = headers
        .get(header::CACHE_CONTROL)
        .is_some_and(|value| value == "no-store");
    is_text && !no_store
}

fn with_layers(router: Router<AppState>, state: AppState) -> Router {
    router
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Fastest)
                .compress_when(SizeAbove::new(COMPRESS_MIN_BYTES).and(is_compressible)),
        )
        // 合併所有請求中介層為單一層：避免每請求 6 次 Box::pin、6 次 state clone 與重複路由解析，
        // 同時保持完全一致的執行順序（安全標頭 → request_id/追蹤 → 逾時 → 頻率與並發上限 → CSRF → 維護模式 → 本文上限/handler → 框架拒絕轉換）。
        .layer(middleware::from_fn_with_state(state.clone(), http_pipeline))
        .with_state(state)
}

/// Redoc HTML 以 `LazyLock` 延遲組裝，避免每個測試建立 `app()` 時重複建構與序列化整份 OpenAPI 文件。
async fn redoc_html() -> impl IntoResponse {
    static HTML: LazyLock<String> = LazyLock::new(|| {
        Redoc::new(openapi::document())
            .custom_html(include_str!("redoc/redoc.html"))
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
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        DOC.as_str(),
    )
}

async fn health() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        r#"{"status":"ok"}"#,
    )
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
    observability::telemetry::in_component_span(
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
    let Some((hashed_files, spa_files)) = state.static_files.as_ref().filter(|_| !is_api) else {
        return ApiError::not_found().into_response();
    };
    let hashed = path.starts_with("/assets/");
    let served = if hashed {
        hashed_files
            .clone()
            .oneshot(req)
            .await
            .map(IntoResponse::into_response)
    } else {
        spa_files
            .clone()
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

#[inline]
fn is_long_running_route(route: &str) -> bool {
    matches!(
        route,
        "/api/books/search"
            | "/api/books/{id}/editions"
            | "/api/admin/announcements"
            | "/api/admin/announcements/{id}"
            | "/api/admin/announcements/{id}/retranslate"
            | "/api/summaries/{id}/translation"
            | "/api/voice/transcribe"
            | "/api/voice/speech"
            | "/api/classrooms/{id}/roster/import"
            | "/api/teacher/keys/{id}/test"
            | "/api/teacher/keys/models"
            | "/api/admin/system-ai/model"
            | "/api/admin/system-ai/models"
            | "/api/admin/system-ai/keys/{id}/test"
    )
}

#[inline]
fn apply_security_headers(res: &mut Response, csp: &'static str, enable_hsts: bool) {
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
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "cross-origin-opener-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    if enable_hsts {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static(HSTS),
        );
    }
}

/// PostgreSQL 的 text 不能含空字元，放行就會在查詢時變成 500。URI 不能直接放空字元，只會以 `%00` 出現。
#[inline]
fn has_nul_in_query(query: Option<&str>) -> bool {
    query.is_some_and(|q| q.contains("%00"))
}

#[inline]
fn normalize_api_rejection(res: Response) -> Response {
    if res.extensions().get::<error::ErrorCode>().is_some() {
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

async fn run_guarded(
    state: &AppState,
    req: Request,
    next: Next,
    route: &str,
    is_api: bool,
) -> Response {
    use axum::extract::FromRequestParts;

    // 頻率與並發上限最先檢查：被擋下的請求不查資料庫。名額持有到 handler 回應為止
    let _slot = match state.api_limiter.admit(&req) {
        Ok(slot) => slot,
        Err(rejected) => return *rejected,
    };

    if is_api && has_nul_in_query(req.uri().query()) {
        return ApiError::invalid_filter().into_response();
    }

    // 1. CSRF 來源檢查（安全方法與內部端點免檢）
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe
        && !req
            .uri()
            .path()
            .starts_with(voice::cascade::INTERNAL_PREFIX)
    {
        let origin = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok());
        if origin != Some(state.config.app_base_url.as_str()) {
            tracing::warn!(method = %req.method(), route, "csrf origin rejected");
            return ApiError::forbidden("csrf", "請求來源不被允許").into_response();
        }
    }

    // 2. 維護模式閘門（熱路徑為無鎖 AtomicU64 讀取）
    let path = req.uri().path();
    let gated = is_api || path.starts_with("/internal/");
    let req = if !gated
        || maintenance_exempt(path)
        || (path == "/api/admin/metrics"
            && observability::metrics::has_valid_metrics_token(state, req.headers()))
        || !state.maintenance.is_on(&state.pool).await
    {
        req
    } else {
        let (mut parts, body) = req.into_parts();
        match auth::AnyCurrentUser::from_request_parts(&mut parts, state).await {
            Ok(user) if user.0.roles.admin => {
                parts
                    .extensions
                    .insert(auth::MaintenanceAuthenticatedUser(user));
                Request::from_parts(parts, body)
            }
            Ok(_) => return announcements::MAINTENANCE_ERROR.into_response(),
            Err(e) => {
                tracing::debug!(
                    code = e.code,
                    "maintenance gate could not resolve the session"
                );
                return announcements::MAINTENANCE_ERROR.into_response();
            }
        }
    };

    // 3. 執行 handler 並在需要時將框架純文字拒絕轉為結構化 API 錯誤
    let res = next.run(req).await;
    if is_api {
        normalize_api_rejection(res)
    } else {
        res
    }
}

async fn http_pipeline(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let request_uuid = observability::telemetry::fast_uuid_v4();
    let id = request_uuid.to_string();
    let trace = observability::telemetry::TraceContext::from_traceparent(
        req.headers()
            .get(observability::telemetry::TRACEPARENT_HEADER)
            .and_then(|v| v.to_str().ok()),
    );
    let traceparent_hdr = trace.traceparent_header();
    let request_id_hdr = HeaderValue::from_bytes(id.as_bytes()).ok();
    let method = req.method().clone();
    let route_label =
        observability::access_log::RouteLabel::from_matched(req.extensions().get::<MatchedPath>());
    let route_str = route_label.as_str();
    let path = req.uri().path();
    let is_api = is_api_path(path);
    let is_admin_api = path.starts_with("/api/admin/");
    let csp = if path == "/api/docs" || path.starts_with("/api/docs/") {
        CSP_API_DOCS
    } else {
        CSP_DEFAULT
    };
    if is_admin_api {
        // 下方才加上的 `no-store` 在壓縮層外面，`is_compressible` 看不到，所以直接不接受壓縮
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    let limit = if is_long_running_route(route_str) {
        state.config.long_request_timeout()
    } else {
        state.config.request_timeout
    };
    let span = tracing::info_span!(
        "http_request",
        request_id = %id,
        trace_id = %trace.trace_id,
        span_id = %trace.span_id,
        parent_span_id = trace.parent_span_id.as_deref(),
        method = method.as_str(),
        route = route_str
    );
    let started = Instant::now();
    let guard = observability::access_log::RequestGuard::new(
        span.clone(),
        started,
        observability::access_log::RequestLogEntry {
            request_id: id.clone(),
            trace_id: trace.trace_id.clone(),
            span_id: trace.span_id.clone(),
            method,
            route: route_label.clone(),
            status: 0,
            duration_ms: 0,
            error_code: None,
            dynamic_error_code: None,
        },
        &state.metrics,
    );
    let ignored_trace = observability::trace_spans::is_ignored_route(route_str);
    let anchor = if ignored_trace {
        None
    } else {
        let spans = Arc::new(observability::trace_spans::Collector::default());
        Some((
            spans.clone(),
            Arc::new(observability::trace_spans::AsyncTraceAnchor::new(
                &state,
                trace.clone(),
                route_label.clone(),
                started,
                spans,
            )),
        ))
    };

    let state_ref = &state;
    let timed_fut = async {
        match tokio::time::timeout(limit, run_guarded(state_ref, req, next, route_str, is_api))
            .await
        {
            Ok(res) => res,
            Err(_) => {
                state_ref.metrics.record_http_timeout(route_str);
                tracing::warn!(
                    route = %route_str,
                    timeout_ms = limit.as_millis() as u64,
                    "request timed out"
                );
                ApiError::new(StatusCode::REQUEST_TIMEOUT, "request_timeout", "請求逾時")
                    .into_response()
            }
        }
    };

    let mut res = if let Some((spans, anchor_ref)) = anchor.as_ref() {
        error::REQUEST_ID
            .scope(
                id,
                observability::telemetry::scope_trace(
                    trace,
                    observability::trace_spans::scope_anchor(
                        anchor_ref.clone(),
                        observability::trace_spans::scope(
                            spans.clone(),
                            observability::diagnostics::scope_request_label(
                                request_uuid,
                                route_label.clone(),
                                timed_fut.instrument(span.clone()),
                            ),
                        ),
                    ),
                ),
            )
            .await
    } else {
        error::REQUEST_ID
            .scope(
                id,
                observability::telemetry::scope_trace(
                    trace,
                    observability::diagnostics::scope_request_label(
                        request_uuid,
                        route_label.clone(),
                        timed_fut.instrument(span.clone()),
                    ),
                ),
            )
            .await
    };

    let (in_flight, mut entry) = guard.disarm();
    if let Some(v) = request_id_hdr {
        res.headers_mut()
            .insert(observability::telemetry::REQUEST_ID_HEADER, v);
    }
    if let Some(v) = traceparent_hdr {
        res.headers_mut()
            .insert(observability::telemetry::TRACEPARENT_HEADER, v);
    }
    apply_security_headers(&mut res, csp, state.enable_hsts);
    if is_admin_api {
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }

    let status = res.status().as_u16();
    let elapsed = started.elapsed();
    let duration_ms = elapsed.as_millis() as u64;
    let error_code = res
        .extensions()
        .get::<error::ErrorCode>()
        .map(|code| code.0);
    entry.status = status;
    entry.duration_ms = duration_ms;
    entry.error_code = error_code;
    let anchor = anchor.map(|(_, a)| a);
    if is_event_stream(&res) {
        let (parts, body) = res.into_parts();
        let in_flight = in_flight.into_owned();
        let mut log = observability::access_log::StreamLog::new(
            span,
            started,
            entry,
            state.clone(),
            anchor,
            in_flight,
        );
        let body = Body::from_stream(body.into_data_stream().map(move |chunk| {
            if let Ok(bytes) = &chunk {
                log.observe(bytes);
            }
            chunk
        }));
        return Response::from_parts(parts, body);
    }
    state.request_stats.record(status, duration_ms);
    if let Some(anchor) = &anchor {
        observability::trace_spans::finish_with_anchor(&state, anchor, status, elapsed, false);
    }
    state.metrics.record_http_request(
        entry.method.as_str(),
        entry.route.as_str(),
        status,
        elapsed,
        entry.error_code_str(),
    );
    observability::access_log::record(&span, &entry);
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

/// 一般頁面（SPA 與 API）的 CSP：只允許同源資源。樣式需 `'unsafe-inline'`（sonner、Radix 在執行期插入 `<style>`，
/// 評估與接受風險見 docs/ops/security-scan.md）；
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

/// 只開語音對話要用的麥克風，其餘用不到的強大功能一律關閉（未列出的沿用瀏覽器預設，例如剪貼簿與自動播放）。
const PERMISSIONS_POLICY: &str = "microphone=(self), camera=(), geolocation=(), payment=(), usb=(), \
serial=(), hid=(), midi=(), display-capture=(), accelerometer=(), gyroscope=(), magnetometer=()";

/// HSTS 一年。不加 `includeSubDomains`／`preload`：網域可能是共用的（例如 Tailscale 的 ts.net）。
const HSTS: &str = "max-age=31536000";

pub mod argument_registry;
pub mod dialogue_scoring;
pub mod exploration;
pub mod exploration_debug;
pub mod exploration_events;
pub mod exploration_references;
pub mod exploration_socratic;
pub mod exploration_store;
pub mod exploration_strategy;
pub mod exploration_structured;
pub mod observability;

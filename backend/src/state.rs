use std::sync::Arc;

use sqlx::PgPool;
use tower_http::services::{ServeDir, ServeFile};

use crate::{
    ai::{AiProvider, pii::MaskingAi},
    announcements, api_limit,
    auth::identity::IdentityProvider,
    books, catalog, chat,
    config::Config,
    observability, summary, teacher_keys, user_limit,
    voice::{self, OpenAiVoice, VoiceProvider},
};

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
    pub(crate) key_verifier: Arc<dyn crate::ai::providers::KeyVerifier>,
    pub(crate) model_verifier: Arc<dyn crate::ai::providers::ModelVerifier>,
    pub(crate) key_test_limit: Arc<user_limit::UserLimiter>,
    pub(crate) model_lister: Arc<dyn crate::ai::providers::ModelLister>,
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
            key_verifier: Arc::new(crate::ai::providers::HttpKeyVerifier),
            model_verifier: Arc::new(crate::ai::providers::HttpModelVerifier),
            key_test_limit: Arc::new(user_limit::UserLimiter::new(
                teacher_keys::KEY_TEST_MAX,
                teacher_keys::KEY_TEST_WINDOW,
            )),
            model_lister: Arc::new(crate::ai::providers::HttpModelLister),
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

    pub fn with_key_verifier(
        mut self,
        verifier: Arc<dyn crate::ai::providers::KeyVerifier>,
    ) -> Self {
        Arc::make_mut(&mut self.0).key_verifier = verifier;
        self
    }

    pub fn with_model_lister(mut self, lister: Arc<dyn crate::ai::providers::ModelLister>) -> Self {
        Arc::make_mut(&mut self.0).model_lister = lister;
        self
    }

    pub fn with_model_list_limit(mut self, max: usize, window: std::time::Duration) -> Self {
        Arc::make_mut(&mut self.0).model_list_limit =
            Arc::new(user_limit::UserLimiter::new(max, window));
        self
    }

    pub fn with_model_verifier(
        mut self,
        verifier: Arc<dyn crate::ai::providers::ModelVerifier>,
    ) -> Self {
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

    #[doc(hidden)]
    pub fn wrap_router(self, router: axum::Router<AppState>) -> axum::Router {
        crate::pipeline::with_layers(router, self)
    }

    #[doc(hidden)]
    pub fn is_maintenance_exempt(path: &str) -> bool {
        crate::pipeline::maintenance_exempt(path)
    }

    #[doc(hidden)]
    pub fn is_long_running_route(route: &str) -> bool {
        crate::pipeline::is_long_running_route(route)
    }

    #[doc(hidden)]
    pub fn metrics(&self) -> &observability::metrics::Metrics {
        &self.metrics
    }

    #[doc(hidden)]
    pub fn metrics_arc(&self) -> Arc<observability::metrics::Metrics> {
        Arc::clone(&self.metrics)
    }

    #[doc(hidden)]
    pub async fn translate_summary_via_ai(
        &self,
        target: &str,
        fields: [&str; 2],
    ) -> Result<crate::ai::TranslatedSummary, crate::ai::AiError> {
        crate::summary::translation::via_ai(self, target, fields).await
    }

    #[doc(hidden)]
    pub fn with_service_monitor(
        mut self,
        monitor: Arc<observability::service_monitor::Monitor>,
    ) -> Self {
        Arc::make_mut(&mut self.0).service_monitor = monitor;
        self
    }

    #[doc(hidden)]
    pub fn try_acquire_ai_usage_at(&self, user: uuid::Uuid, now: std::time::Instant) -> bool {
        self.ai_usage.try_acquire_at(user, now)
    }

    #[doc(hidden)]
    pub fn refund_ai_usage(&self, user: uuid::Uuid, slot: std::time::Instant) {
        self.ai_usage.refund(user, slot);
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

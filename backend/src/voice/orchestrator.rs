//! 伺服器端直接語音協調器（Route 3）：以純 Rust + `pykeio/ort`（Silero VAD + Smart Turn v3.2）
//! 驅動 ASR（HTTP Whisper）→ 既有的對話／用量／遮蔽／存檔流程 → 增量斷句 → TTS（HTTP Kokoro）。
//! 音訊僅在記憶體中處理與轉送，不寫入資料庫、磁碟或日誌（S-05.4）。

mod http;
mod protocol;
mod session;

use std::{sync::Arc, time::Duration};

use sqlx::PgPool;

use crate::{
    config::ConfigError,
    voice::{
        service_nodes::{PooledAsr, PooledTts, VoiceServiceNodes},
        vad::{
            OrtSileroVadFactory, OrtSmartTurn, TurnDetector, TurnDetectorConfig, TurnModel,
            VadModel, init_ort_environment,
        },
    },
};

#[allow(unused_imports)]
pub(crate) use http::transcribe_with_retry;
pub use http::{HttpRealtimeAsr, HttpRealtimeTts, RealtimeAsr, RealtimeTts, VoiceBackendError};
pub use protocol::{
    AI_FAILED, ASR_FAILED, SUBMIT_FAILED, SessionLanguage, TTS_FAILED, VAD_FAILED, ended_reply,
    failed_reply, funnel, iso_language,
};
pub(crate) use protocol::{
    AbortOnDrop, CLIENT_IDLE_TIMEOUT, MIN_REPLY_WAIT_ATTEMPTS, REPLY_WAIT_STEP,
    ends_with_unanswered_student, new_id, send_json, send_turn_discarded, send_turn_failed,
    send_turn_failed_recoverable,
};
pub use session::run_session;

/// 直接語音協調器設定（`VOICE_*` 環境變數）。
#[derive(Debug, Clone, Default)]
pub struct DirectVoiceConfig {
    pub asr_url: Option<String>,
    pub tts_url: Option<String>,
    /// 獨立語音節點（S-21）的固定環境節點：`http://host:port`，不含路徑。
    pub node_url: Option<String>,
    /// 上述環境節點的 bearer 密鑰（`VOICE_NODE_TOKEN`）；節點沒設定時為 `None`。
    pub node_token: Option<crate::voice::service_nodes::NodeToken>,
    /// `VOICE_NODE_ALLOW_INSECURE_HTTP=1`：部署者表示節點所在網路可信，明文 `http://` 不限本機與 tailnet。
    pub allow_insecure_node_http: bool,
    pub asr_model: Option<String>,
    pub tts_model: Option<String>,
    pub tts_voice: Option<String>,
    pub vad_model: Option<String>,
    pub turn_model: Option<String>,
    pub ort_dylib_path: Option<String>,
    pub max_sessions: Option<usize>,
}

/// 持有共用 ASR／TTS 用戶端與 VAD／Smart Turn 模型，供所有語音 WebSocket 場次共用。
pub struct VoiceEngine {
    pub asr: Arc<dyn RealtimeAsr>,
    pub tts: Arc<dyn RealtimeTts>,
    vad_factory: Arc<dyn Fn() -> Box<dyn VadModel> + Send + Sync>,
    turn_model: Option<Arc<dyn TurnModel>>,
    pub max_sessions: Option<usize>,
    /// 多久沒收到瀏覽器的任何訊框就結束場次；預設 `CLIENT_IDLE_TIMEOUT`，測試可縮短。
    pub(super) idle_timeout: Duration,
    /// ASR／TTS 來自節點池（S-19.1）：可用性要看池裡有沒有健康的節點。`with_parts` 注入的假實作不算。
    pooled: bool,
}

impl VoiceEngine {
    pub fn with_parts(
        asr: Arc<dyn RealtimeAsr>,
        tts: Arc<dyn RealtimeTts>,
        vad_factory: Arc<dyn Fn() -> Box<dyn VadModel> + Send + Sync>,
        turn_model: Option<Arc<dyn TurnModel>>,
        max_sessions: Option<usize>,
    ) -> Self {
        Self {
            asr,
            tts,
            vad_factory,
            turn_model,
            max_sessions,
            idle_timeout: CLIENT_IDLE_TIMEOUT,
            pooled: false,
        }
    }

    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.idle_timeout = idle_timeout;
        self
    }

    pub fn is_pooled(&self) -> bool {
        self.pooled
    }

    /// 依環境設定初始化 ONNX 模型；ASR／TTS 走節點池（環境變數的網址是池裡的環境節點，其餘由管理頁登錄）。
    /// 沒設 `VOICE_VAD_MODEL`：兩個網址也都沒設時回傳 `Ok(None)`，設了任一個網址則啟動失敗。
    pub fn from_config(
        cfg: &DirectVoiceConfig,
        pool: &PgPool,
        nodes: &Arc<VoiceServiceNodes>,
    ) -> Result<Option<Arc<Self>>, ConfigError> {
        let Some(vad_path) = &cfg.vad_model else {
            if cfg.asr_url.is_none() && cfg.tts_url.is_none() {
                return Ok(None);
            }
            return Err(ConfigError(
                "VOICE_VAD_MODEL must be set when VOICE_ASR_URL or VOICE_TTS_URL is set".into(),
            ));
        };

        let env = init_ort_environment(cfg.ort_dylib_path.as_deref()).map_err(ConfigError)?;
        let vad_factory = OrtSileroVadFactory::load(&env, std::path::Path::new(vad_path), 1)
            .map_err(ConfigError)?;
        let turn_model: Option<Arc<dyn TurnModel>> = match &cfg.turn_model {
            Some(path) => Some(Arc::new(
                OrtSmartTurn::load(&env, std::path::Path::new(path), 2).map_err(ConfigError)?,
            )),
            None => None,
        };

        let asr_model = cfg
            .asr_model
            .clone()
            .unwrap_or_else(|| "whisper-small".to_string());
        let tts_model = cfg
            .tts_model
            .clone()
            .unwrap_or_else(|| "hexgrad/Kokoro-82M".to_string());
        let asr = Arc::new(PooledAsr::new(nodes.clone(), pool.clone(), asr_model));
        let tts = Arc::new(PooledTts::new(
            nodes.clone(),
            pool.clone(),
            tts_model,
            cfg.tts_voice.clone(),
        ));
        Ok(Some(Arc::new(Self {
            asr,
            tts,
            vad_factory: Arc::new(move || Box::new(vad_factory.new_stream())),
            turn_model,
            max_sessions: cfg.max_sessions,
            idle_timeout: CLIENT_IDLE_TIMEOUT,
            pooled: true,
        })))
    }

    pub fn detector(&self) -> TurnDetector {
        TurnDetector::new(
            (self.vad_factory)(),
            self.turn_model.clone(),
            TurnDetectorConfig::default(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use async_trait::async_trait;

    use super::{http::ASR_RETRY_DELAYS, *};

    fn lazy_pool() -> PgPool {
        PgPool::connect_lazy("postgres://127.0.0.1:1/none").unwrap()
    }

    #[tokio::test]
    async fn from_config_returns_none_when_unset_and_errors_on_urls_without_a_vad_model() {
        let nodes = Arc::new(VoiceServiceNodes::default());
        let pool = lazy_pool();
        assert!(
            VoiceEngine::from_config(&DirectVoiceConfig::default(), &pool, &nodes)
                .unwrap()
                .is_none()
        );
        for cfg in [
            DirectVoiceConfig {
                asr_url: Some("http://127.0.0.1:8101/v1".into()),
                ..DirectVoiceConfig::default()
            },
            DirectVoiceConfig {
                tts_url: Some("http://127.0.0.1:8100/v1".into()),
                ..DirectVoiceConfig::default()
            },
        ] {
            let err = VoiceEngine::from_config(&cfg, &pool, &nodes).err().unwrap();
            assert!(err.0.contains("VOICE_VAD_MODEL"), "{}", err.0);
        }
    }

    /// 依序回傳預先排好的結果的辨識，並記下被呼叫幾次。
    struct SequenceAsr {
        results: std::sync::Mutex<std::collections::VecDeque<Result<String, VoiceBackendError>>>,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl SequenceAsr {
        fn new(results: Vec<Result<String, VoiceBackendError>>) -> Self {
            Self {
                results: std::sync::Mutex::new(results.into()),
                calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl RealtimeAsr for SequenceAsr {
        async fn transcribe(
            &self,
            _wav: Vec<u8>,
            _lang: &str,
        ) -> Result<String, VoiceBackendError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Err(VoiceBackendError::ServerError))
        }
    }

    #[tokio::test]
    async fn transcribe_retries_transient_errors_until_one_succeeds() {
        let asr = SequenceAsr::new(vec![
            Err(VoiceBackendError::ServerError),
            Err(VoiceBackendError::Unreachable),
            Ok("好了".into()),
        ]);
        let text = transcribe_with_retry(&asr, vec![0], "zh").await;
        assert_eq!(text, Ok("好了".to_string()));
        assert_eq!(asr.calls(), 3);
    }

    #[tokio::test]
    async fn transcribe_gives_up_after_the_retries_and_reports_the_last_error() {
        let asr = SequenceAsr::new(vec![
            Err(VoiceBackendError::ServerError),
            Err(VoiceBackendError::ServerError),
            Err(VoiceBackendError::Unreachable),
        ]);
        let result = transcribe_with_retry(&asr, vec![0], "zh").await;
        assert_eq!(result, Err(VoiceBackendError::Unreachable));
        assert_eq!(asr.calls(), 1 + ASR_RETRY_DELAYS.len());
    }

    #[tokio::test]
    async fn transcribe_does_not_retry_a_request_the_asr_rejected() {
        let asr = SequenceAsr::new(vec![Err(VoiceBackendError::Failed), Ok("不該用到".into())]);
        let result = transcribe_with_retry(&asr, vec![0], "zh").await;
        assert_eq!(result, Err(VoiceBackendError::Failed));
        assert_eq!(asr.calls(), 1);
    }

    #[test]
    fn trilingual_helpers_cover_zh_tw_en_and_es() {
        assert_eq!(iso_language("zh-TW"), "zh");
        assert_eq!(iso_language("en"), "en");
        assert_eq!(iso_language("es"), "es");

        assert_ne!(ended_reply("zh-TW"), ended_reply("en"));
        assert_ne!(ended_reply("en"), ended_reply("es"));
        assert_ne!(failed_reply("zh-TW"), failed_reply("en"));
        assert_ne!(failed_reply("en"), failed_reply("es"));
    }
}

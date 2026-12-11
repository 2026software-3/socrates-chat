//! 伺服器端直接語音協調器（Route 3）：以純 Rust + `pykeio/ort`（Silero VAD + Smart Turn v3.2）
//! 驅動 ASR（HTTP Whisper）→ 既有的對話／用量／遮蔽／存檔流程 → 增量斷句 → TTS（HTTP Kokoro）。
//! 音訊僅在記憶體中處理與轉送，不寫入資料庫、磁碟或日誌（S-05.4）。

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use axum::extract::ws::{Message as ClientFrame, WebSocket};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use reqwest::multipart;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::{sync::mpsc, task::JoinHandle};
use uuid::Uuid;

use crate::{
    AppState,
    cascade::{HeardTracker, VoiceSession, record_heard},
    chat::{MAX_MESSAGE_CHARS, Submitted, rejoin_message, save_unsent_message, submit_message},
    config::ConfigError,
    reply::{Abandoned, ReplyText, begin_text_stream},
    voice_sentence::SentenceSplitter,
    voice_service_nodes::{PooledAsr, PooledTts, VoiceServiceNodes},
    voice_vad::{
        OrtSileroVadFactory, OrtSmartTurn, TurnDetector, TurnDetectorConfig, TurnEvent, TurnModel,
        VadModel, encode_wav_16k_mono, init_ort_environment,
    },
};

const SOURCE: &str = "speech-cascade";
/// 24 kHz 16-bit mono PCM，每包約 200 ms（4800 樣本 = 9600 位元組）。
const AUDIO_CHUNK_BYTES: usize = 9600;
const PCM_BYTES_PER_SECOND: u64 = 48_000;
/// 瀏覽器比伺服器晚收到、晚播完，回音又要再傳回來：估算播完之後多留這一小段。
const PLAYBACK_ECHO_TAIL: Duration = Duration::from_millis(500);
const REPLY_WAIT_STEP: Duration = Duration::from_millis(25);
/// 瀏覽器每 100 ms 就會上傳一幀音訊（沒說話也送靜音），這麼久沒收到任何訊框就是對方已經不在了
/// （網路切換、休眠、分頁被殺掉而連線沒正常關閉）。不收掉的話，這一場會一直占著「一位學生一場」的名額，
/// 學生重新連線只會收到 409 `voice_session_active`。
const CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(20);
const MIN_REPLY_WAIT_ATTEMPTS: u32 = 400;
/// 辨識遇到暫時性錯誤（節點逾時、5xx、連不上）時，同一段音訊再試的間隔；用完還失敗才放棄這一句。
/// 學生說的話不能因為一次網路抖動就丟掉。
const ASR_RETRY_DELAYS: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(800)];
/// 一段音訊從送出辨識到放棄的總時限（含重試）。逾時就放棄這一句，不能讓後面的句子無限期排在它後面。
const ASR_TOTAL_BUDGET: Duration = Duration::from_secs(45);
/// 連續幾次語音活動偵測出錯就放棄整個會話（單次出錯只重建偵測器、讓學生再說一次）。
const MAX_CONSECUTIVE_VAD_FAILURES: u32 = 3;

/// 語音端點錯誤；只帶內部狀態類別，不含原文或 URL。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceBackendError {
    /// 這個請求本身被拒或回應不能用（4xx、格式不符）：換節點也沒用，不影響節點的健康判斷
    Failed,
    /// 節點出錯或逾時（5xx、逾時、其他傳輸錯誤）：可換節點重試，但不計入健康判斷
    /// （學生的輸入可能造成，只有背景探測能降級節點）
    ServerError,
    /// 連不上節點（連線被拒、DNS 失敗）：與輸入無關，計入連續失敗
    Unreachable,
}

impl VoiceBackendError {
    fn transport(error: &reqwest::Error) -> Self {
        if error.is_connect() {
            Self::Unreachable
        } else {
            Self::ServerError
        }
    }

    fn status(status: reqwest::StatusCode) -> Self {
        if status.is_server_error() {
            Self::ServerError
        } else {
            Self::Failed
        }
    }
}

#[async_trait]
pub trait RealtimeAsr: Send + Sync {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError>;
}

#[async_trait]
pub trait RealtimeTts: Send + Sync {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError>;
}

/// 辨識一段音訊：暫時性錯誤（`ServerError`、`Unreachable`）依 [`ASR_RETRY_DELAYS`] 重試，
/// 請求本身被拒（`Failed`）不重試；整體受 [`ASR_TOTAL_BUDGET`] 限制。
pub(crate) async fn transcribe_with_retry(
    asr: &dyn RealtimeAsr,
    wav_16k: Vec<u8>,
    iso_lang: &str,
) -> Result<String, VoiceBackendError> {
    let attempts = async {
        let mut delays = ASR_RETRY_DELAYS.iter();
        loop {
            match asr.transcribe(wav_16k.clone(), iso_lang).await {
                Err(err @ (VoiceBackendError::ServerError | VoiceBackendError::Unreachable)) => {
                    match delays.next() {
                        Some(delay) => tokio::time::sleep(*delay).await,
                        None => return Err(err),
                    }
                }
                other => return other,
            }
        }
    };
    tokio::time::timeout(ASR_TOTAL_BUDGET, attempts)
        .await
        .unwrap_or(Err(VoiceBackendError::ServerError))
}

pub struct HttpRealtimeAsr {
    http: reqwest::Client,
    base_url: String,
    model: String,
}

impl HttpRealtimeAsr {
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: model.into(),
        }
    }
}

#[async_trait]
impl RealtimeAsr for HttpRealtimeAsr {
    async fn transcribe(
        &self,
        wav_16k: Vec<u8>,
        iso_lang: &str,
    ) -> Result<String, VoiceBackendError> {
        let part = multipart::Part::bytes(wav_16k)
            .file_name("speech.wav")
            .mime_str("audio/wav")
            .map_err(|_| VoiceBackendError::Failed)?;
        let form = multipart::Form::new()
            .part("file", part)
            .text("model", self.model.clone())
            .text("language", iso_lang.to_string());
        let mut req = self
            .http
            .post(format!("{}/audio/transcriptions", self.base_url))
            .multipart(form);
        if let Some(tp) = crate::telemetry::current_traceparent() {
            req = req.header(crate::telemetry::TRACEPARENT_HEADER, tp);
        }
        let res = req.send().await.map_err(|e| {
            let class = crate::ai::AiError::transport(&e).class;
            tracing::warn!(?class, "realtime ASR transport failed");
            VoiceBackendError::transport(&e)
        })?;
        if !res.status().is_success() {
            tracing::warn!(status = %res.status(), "realtime ASR returned non-success status");
            return Err(VoiceBackendError::status(res.status()));
        }
        let body: Value = res.json().await.map_err(|_| VoiceBackendError::Failed)?;
        body["text"]
            .as_str()
            .map(|t| t.trim().to_string())
            .ok_or(VoiceBackendError::Failed)
    }
}

pub struct HttpRealtimeTts {
    http: reqwest::Client,
    base_url: String,
    model: String,
    voice: Option<String>,
}

impl HttpRealtimeTts {
    pub fn new(
        base_url: impl Into<String>,
        model: impl Into<String>,
        voice: Option<String>,
    ) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(45))
                .build()
                .unwrap_or_default(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: model.into(),
            voice,
        }
    }
}

#[async_trait]
impl RealtimeTts for HttpRealtimeTts {
    async fn synthesize_pcm(
        &self,
        text: &str,
        iso_lang: &str,
    ) -> Result<Vec<u8>, VoiceBackendError> {
        let mut payload = json!({
            "model": self.model,
            "input": text,
            "language": iso_lang,
            "response_format": "pcm",
        });
        if let Some(voice) = &self.voice {
            payload["voice"] = json!(voice);
        }
        let mut req = self
            .http
            .post(format!("{}/audio/speech", self.base_url))
            .json(&payload);
        if let Some(tp) = crate::telemetry::current_traceparent() {
            req = req.header(crate::telemetry::TRACEPARENT_HEADER, tp);
        }
        let res = req.send().await.map_err(|e| {
            let class = crate::ai::AiError::transport(&e).class;
            tracing::warn!(?class, "realtime TTS transport failed");
            VoiceBackendError::transport(&e)
        })?;
        if !res.status().is_success() {
            tracing::warn!(status = %res.status(), "realtime TTS returned non-success status");
            return Err(VoiceBackendError::status(res.status()));
        }
        res.bytes()
            .await
            .map(Vec::from)
            .map_err(|_| VoiceBackendError::Failed)
    }
}

/// 直接語音協調器設定（`VOICE_*` 環境變數）。
#[derive(Debug, Clone, Default)]
pub struct DirectVoiceConfig {
    pub asr_url: Option<String>,
    pub tts_url: Option<String>,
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
    idle_timeout: Duration,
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

pub fn iso_language(lang: &str) -> &'static str {
    match lang {
        "zh-TW" | "zh" => "zh",
        "en" => "en",
        "es" => "es",
        _ => "zh",
    }
}

pub fn ended_reply(lang: &str) -> &'static str {
    match lang {
        "en" => "Thank you for this discussion. We can wrap up here for now.",
        "es" => "Gracias por esta conversación. Podemos terminar aquí por ahora.",
        _ => "這次的討論到這裡告一段落，謝謝你。",
    }
}

pub fn failed_reply(lang: &str) -> &'static str {
    match lang {
        "en" => "Sorry, I ran into a problem on my end. Let's pause the voice chat here.",
        "es" => "Lo siento, tuve un problema técnico. Vamos a pausar el chat de voz aquí.",
        _ => "抱歉，我這邊出了點問題，語音對話先停在這裡。",
    }
}

struct AbortOnDrop<T>(Option<JoinHandle<T>>);

impl<T> AbortOnDrop<T> {
    fn new(handle: JoinHandle<T>) -> Self {
        Self(Some(handle))
    }

    fn disarm(mut self) -> Option<JoinHandle<T>> {
        self.0.take()
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

enum ReplyOut {
    TextDelta {
        response_id: String,
        delta: String,
    },
    AudioDelta {
        response_id: String,
        item_id: String,
        delta_b64: String,
    },
    Progress {
        text_end: usize,
        audio_ms: f64,
    },
    Done {
        response_id: String,
    },
    TurnFailed {
        response_id: String,
        code: &'static str,
    },
}

/// 估算瀏覽器播 AI 的聲音播到何時。回覆產生得比播放快很多，`ActiveReply` 結束時通常還在播，
/// 所以要依送出的音訊長度推算；瀏覽器停播（插話、取消、截斷）時歸零。
#[derive(Default)]
struct Playback {
    ends_at: Option<Instant>,
}

impl Playback {
    fn queue(&mut self, pcm_bytes: usize, now: Instant) {
        let length = Duration::from_micros(pcm_bytes as u64 * 1_000_000 / PCM_BYTES_PER_SECOND);
        self.ends_at = Some(self.ends_at.map_or(now, |end| end.max(now)) + length);
    }

    fn stop(&mut self) {
        self.ends_at = None;
    }

    fn audible(&self, now: Instant) -> bool {
        self.ends_at
            .is_some_and(|end| now < end + PLAYBACK_ECHO_TAIL)
    }
}

struct ActiveReply {
    response_id: String,
    item_id: String,
    started: Instant,
    had_output: Arc<AtomicBool>,
    has_audio: bool,
    abandoned: Option<Abandoned>,
    _guard: AbortOnDrop<()>,
}

/// 語音會話的語言。學生開始語音時帶了介面語言，這場語音就用它辨識、合成，
/// 送出的每則訊息也把對話語言換成它；沒帶（舊版前端）就沿用對話目前的語言、不改動。
pub enum SessionLanguage {
    Requested(String),
    Conversation(String),
}

impl SessionLanguage {
    fn code(&self) -> &str {
        match self {
            Self::Requested(l) | Self::Conversation(l) => l,
        }
    }

    fn for_turn(&self) -> Option<&str> {
        match self {
            Self::Requested(l) => Some(l),
            Self::Conversation(_) => None,
        }
    }
}

struct SessionState<'a> {
    user: Uuid,
    conv_id: Uuid,
    conversation_lang: &'a str,
    turn_lang: Option<&'a str>,
    iso_lang: &'static str,
    engine: &'a Arc<VoiceEngine>,
    state: &'a AppState,
    heard_tracker: HeardTracker,
    active_reply: Option<ActiveReply>,
    last_item_id: Option<String>,
    last_reply_unheard: bool,
    pending_utterances: Vec<String>,
    asr_in_flight: usize,
    reply_tx: mpsc::UnboundedSender<ReplyOut>,
}

impl SessionState<'_> {
    async fn flush_pending_turn<S>(&mut self, is_speaking: bool, to_client: &mut S) -> bool
    where
        S: SinkExt<ClientFrame> + Unpin,
    {
        if self.pending_utterances.is_empty()
            || self.asr_in_flight != 0
            || is_speaking
            || self.active_reply.is_some()
        {
            return true;
        }
        let combined = std::mem::take(&mut self.pending_utterances).join(" ");
        if !try_open_turn(&combined, self, to_client).await {
            return false;
        }
        self.last_reply_unheard = false;
        true
    }

    /// 已經送到瀏覽器畫面上、卻沒能開始這一輪的發言：存下來，重整後還在，學生可以按「重試」。
    /// 存不起來也不影響結束流程；日誌只記錯誤碼，不記內容。
    async fn save_unsent(&self, text: &str) {
        if let Err(e) = save_unsent_message(
            self.state,
            self.user,
            self.conv_id,
            text,
            SOURCE,
            self.turn_lang,
        )
        .await
        {
            tracing::warn!(code = e.code, "could not save an unsent voice utterance");
        }
    }
}

async fn send_json<S>(tx: &mut S, value: Value) -> Result<(), ()>
where
    S: SinkExt<ClientFrame> + Unpin,
{
    tx.send(ClientFrame::Text(value.to_string().into()))
        .await
        .map_err(|_| ())
}

// `socrates.turn.failed` 的原因碼：瀏覽器與後台指標（`socrates_voice_turn_failures_total{reason}`）共用。
/// 語音活動偵測（VAD）模型推論出錯。
pub const VAD_FAILED: &str = "vad_failed";
/// 辨識（ASR）失敗：已重試仍失敗，這一句丟掉，會話繼續（`recoverable`）。
pub const ASR_FAILED: &str = "asr_failed";
/// 辨識完成後送出訊息失敗：維護模式、字數不合、同場對話已有進行中的回覆等。
pub const SUBMIT_FAILED: &str = "submit_failed";
/// AI 回覆失敗（已用完重試）。
pub const AI_FAILED: &str = "ai_failed";
/// 語音合成（TTS）失敗。
pub const TTS_FAILED: &str = "tts_failed";

/// 通知瀏覽器這一輪失敗並計入指標。
async fn send_turn_failed<S>(tx: &mut S, state: &AppState, code: &str)
where
    S: SinkExt<ClientFrame> + Unpin,
{
    state.metrics.record_voice_turn_failure(code);
    let _ = send_json(tx, json!({"type": "socrates.turn.failed", "code": code})).await;
}

/// 通知瀏覽器這一輪失敗，但會話還在、可以直接再說一次（`recoverable: true`），並計入指標。
/// 舊版瀏覽器不認得 `recoverable`，會當成一般失敗而結束語音，行為與以前相同。
async fn send_turn_failed_recoverable<S>(tx: &mut S, state: &AppState, code: &str) -> bool
where
    S: SinkExt<ClientFrame> + Unpin,
{
    state.metrics.record_voice_turn_failure(code);
    send_json(
        tx,
        json!({"type": "socrates.turn.failed", "code": code, "recoverable": true}),
    )
    .await
    .is_ok()
}

/// 語音回合漏斗的階段（`socrates_voice_turn_funnel_total{stage}`）：每次說話走到哪一關。
/// 失敗的原因另見 `socrates_voice_turn_failures_total{reason}`。
pub mod funnel {
    /// 偵測到開口。
    pub const SPEECH_DETECTED: &str = "speech_detected";
    /// 說話太短（不到最短語音長度），沒有送辨識。
    pub const TOO_SHORT: &str = "too_short";
    /// 送去辨識。
    pub const ASR_REQUESTED: &str = "asr_requested";
    /// 辨識完成但沒有內容（雜音、被幻聽過濾掉）。
    pub const EMPTY_TRANSCRIPT: &str = "empty_transcript";
    /// 辨識出文字。
    pub const TRANSCRIBED: &str = "transcribed";
    /// 文字已存成學生訊息並交給 AI（這句話確實傳到 LLM）。
    pub const DELIVERED: &str = "delivered";
}

/// 這一句沒有可用的內容（辨識結果為空），通知瀏覽器回到聆聽並提示再說一次。
async fn send_turn_discarded<S>(tx: &mut S, state: &AppState, reason: &str) -> bool
where
    S: SinkExt<ClientFrame> + Unpin,
{
    state
        .metrics
        .record_voice_turn_stage(funnel::EMPTY_TRANSCRIPT);
    send_json(
        tx,
        json!({"type": "socrates.turn.discarded", "reason": reason}),
    )
    .await
    .is_ok()
}

fn new_id() -> String {
    Uuid::new_v4().simple().to_string()
}

/// 一場伺服器直接協調的即時語音會話。
pub async fn run_session(
    client: WebSocket,
    session: VoiceSession,
    language: SessionLanguage,
    engine: Arc<VoiceEngine>,
    state: AppState,
) {
    let user = session.user_id();
    let conv_id = session.conversation_id();
    let conversation_lang = language.code();
    let iso_lang = iso_language(conversation_lang);
    let mut detector = engine.detector();
    let (mut to_client, mut from_client) = client.split();

    // 讓前端 RealtimeSession 立刻解除 10 秒 watchdog 並進入聆聽狀態。
    if send_json(
        &mut to_client,
        json!({"type": "sglang.input_audio.accepted"}),
    )
    .await
    .is_err()
    {
        return;
    }

    // 每段音訊一個遞增序號：辨識是各自並行的，短句可能比前面的長句先回來，
    // 但學生說話的順序必須保留，所以結果依序號排好才處理。
    let (asr_tx, mut asr_rx) =
        mpsc::unbounded_channel::<(u64, Result<String, VoiceBackendError>)>();
    let mut next_asr_seq: u64 = 0;
    let mut next_asr_release: u64 = 0;
    let mut asr_ready: BTreeMap<u64, Result<String, VoiceBackendError>> = BTreeMap::new();
    let mut vad_failures: u32 = 0;
    let mut playback = Playback::default();
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<ReplyOut>();

    let mut ctx = SessionState {
        user,
        conv_id,
        conversation_lang,
        turn_lang: language.for_turn(),
        iso_lang,
        engine: &engine,
        state: &state,
        heard_tracker: HeardTracker::for_language(conversation_lang),
        active_reply: None,
        last_item_id: None,
        // 重連（或上一場在回覆失敗後結束）時，對話最後一則可能是還沒有回覆的學生訊息：
        // 下一句要併進去（回合數不變），不能疊在它後面（會被 `unanswered_message` 擋下）。
        last_reply_unheard: ends_with_unanswered_student(&state.pool, conv_id).await,
        pending_utterances: Vec::new(),
        asr_in_flight: 0,
        reply_tx,
    };

    let mut last_client_frame = tokio::time::Instant::now();
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(last_client_frame + engine.idle_timeout) => {
                tracing::info!("voice session closed: no frames from the browser");
                break;
            }
            frame = from_client.next() => {
                if matches!(frame, Some(Ok(_))) {
                    last_client_frame = tokio::time::Instant::now();
                }
                match frame {
                    Some(Ok(ClientFrame::Text(raw))) => {
                        let Some(event) = serde_json::from_str::<Value>(&raw).ok() else {
                            continue;
                        };
                        match event["type"].as_str() {
                            Some("input_audio_buffer.append") => {
                                let Some(b64) = event["audio"].as_str() else {
                                    continue;
                                };
                                let Ok(pcm_bytes) = STANDARD.decode(b64) else {
                                    continue;
                                };
                                detector.set_ai_audible(playback.audible(Instant::now()));
                                let Ok(vad_events) = detector.feed_pcm16_le(&pcm_bytes).await else {
                                    vad_failures += 1;
                                    if vad_failures >= MAX_CONSECUTIVE_VAD_FAILURES {
                                        send_turn_failed(&mut to_client, &state, VAD_FAILED).await;
                                        break;
                                    }
                                    // 偵測器的內部狀態已不可信：換一個全新的，這一句請學生再說一次
                                    detector = engine.detector();
                                    if !send_turn_failed_recoverable(&mut to_client, &state, VAD_FAILED).await {
                                        break;
                                    }
                                    continue;
                                };
                                vad_failures = 0;
                                let mut keep_going = true;
                                for ev in vad_events {
                                    match ev {
                                        TurnEvent::SpeechStarted { .. } => {
                                            state.metrics.record_voice_turn_stage(funnel::SPEECH_DETECTED);
                                            // 瀏覽器收到 speech_started 就停播
                                            playback.stop();
                                            if send_json(&mut to_client, json!({"type": "input_audio_buffer.speech_started"})).await.is_err() {
                                                keep_going = false;
                                                break;
                                            }
                                            if let Some(reply) = ctx.active_reply.take() {
                                                cancel_active_reply(
                                                    reply,
                                                    ctx.state,
                                                    ctx.conv_id,
                                                    &ctx.heard_tracker,
                                                    &mut ctx.last_reply_unheard,
                                                    &mut to_client,
                                                ).await;
                                            }
                                        }
                                        TurnEvent::TurnStopped { valid, audio } => {
                                            if valid {
                                                if send_json(&mut to_client, json!({"type": "input_audio_buffer.speech_stopped"})).await.is_err() {
                                                    keep_going = false;
                                                    break;
                                                }
                                                state.metrics.record_voice_turn_stage(funnel::ASR_REQUESTED);
                                                let wav = encode_wav_16k_mono(&audio);
                                                ctx.asr_in_flight += 1;
                                                let asr = ctx.engine.asr.clone();
                                                let tx = asr_tx.clone();
                                                let lang_iso = ctx.iso_lang;
                                                let seq = next_asr_seq;
                                                next_asr_seq += 1;
                                                tokio::spawn(crate::diagnostics::inherit_request(async move {
                                                    let result = transcribe_with_retry(asr.as_ref(), wav, lang_iso).await;
                                                    let _ = tx.send((seq, result));
                                                }));
                                            } else {
                                                state.metrics.record_voice_turn_stage(funnel::TOO_SHORT);
                                                if !ctx.flush_pending_turn(detector.is_speaking(), &mut to_client).await {
                                                    keep_going = false;
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                                if !keep_going {
                                    break;
                                }
                            }
                            Some("response.cancel") => {
                                playback.stop();
                                if let Some(reply) = ctx.active_reply.take() {
                                    cancel_active_reply(
                                        reply,
                                        ctx.state,
                                        ctx.conv_id,
                                        &ctx.heard_tracker,
                                        &mut ctx.last_reply_unheard,
                                        &mut to_client,
                                    ).await;
                                }
                            }
                            Some("conversation.item.truncate") => {
                                let target = event["item_id"].as_str();
                                let matches_active = ctx
                                    .active_reply
                                    .as_ref()
                                    .is_some_and(|r| target == Some(r.item_id.as_str()));
                                let matches_last = ctx
                                    .last_item_id
                                    .as_deref()
                                    .is_some_and(|id| target == Some(id));
                                if target.is_none() || matches_active || matches_last {
                                    playback.stop();
                                    ctx.heard_tracker.from_client(&event);
                                    let chars = ctx.heard_tracker.estimated_heard();
                                    ctx.last_reply_unheard = chars == 0;
                                    record_heard(ctx.state, ctx.conv_id, chars).await;
                                }
                            }
                            // session.update 等其餘事件一律略過（S-05.5）。
                            _ => {}
                        }
                    }
                    Some(Ok(ClientFrame::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            },
            Some((seq, asr_res)) = asr_rx.recv() => {
                asr_ready.insert(seq, asr_res);
                // 依序號處理：前面的句子還沒回來時，後面先回來的要等
                let mut keep_going = true;
                while let Some(res) = asr_ready.remove(&next_asr_release) {
                    next_asr_release += 1;
                    if !handle_asr_result(res, detector.is_speaking(), &mut ctx, &mut to_client).await {
                        keep_going = false;
                        break;
                    }
                }
                if !keep_going {
                    break;
                }
            }
            Some(out) = reply_rx.recv() => {
                match out {
                    ReplyOut::TextDelta { response_id, delta } => {
                        if ctx.active_reply.as_ref().is_some_and(|r| r.response_id == response_id) {
                            let _ = send_json(
                                &mut to_client,
                                json!({
                                    "type": "response.output_text.delta",
                                    "response_id": response_id,
                                    "delta": delta,
                                }),
                            ).await;
                        }
                    }
                    ReplyOut::AudioDelta { response_id, item_id, delta_b64 } => {
                        if let Some(reply) = ctx.active_reply.as_mut().filter(|r| r.response_id == response_id) {
                            reply.has_audio = true;
                            playback.queue(delta_b64.len() * 3 / 4, Instant::now());
                            let _ = send_json(
                                &mut to_client,
                                json!({
                                    "type": "response.output_audio.delta",
                                    "response_id": response_id,
                                    "item_id": item_id,
                                    "delta": delta_b64,
                                }),
                            ).await;
                        }
                    }
                    ReplyOut::Progress { text_end, audio_ms } => {
                        ctx.heard_tracker.record_progress(text_end, audio_ms);
                    }
                    ReplyOut::Done { response_id } => {
                        if ctx.active_reply.as_ref().is_some_and(|r| r.response_id == response_id) {
                            ctx.active_reply = None;
                            ctx.last_reply_unheard = false;
                            let _ = send_json(
                                &mut to_client,
                                json!({
                                    "type": "response.done",
                                    "response": {"id": response_id, "status": "completed"},
                                }),
                            ).await;
                        }
                    }
                    ReplyOut::TurnFailed { response_id, code } => {
                        // 已被取消或換成新回覆的舊回覆晚到的失敗，與現在這一輪無關
                        if !ctx.active_reply.as_ref().is_some_and(|r| r.response_id == response_id) {
                            continue;
                        }
                        // AI 或語音合成這一輪失敗：學生訊息已保存，會話還能用，請他再說一次（或按重試）。
                        // 其餘原因（教室 AI 不可用等）再說一次也不會好，仍結束會話。
                        let recoverable = matches!(code, AI_FAILED | TTS_FAILED);
                        if let Some(reply) = ctx.active_reply.take() {
                            // 沒說完的回覆照取消處理：記下聽到多少、退回沒用到的額度，下一句併進同一回合
                            settle_unfinished_reply(
                                reply,
                                ctx.state,
                                ctx.conv_id,
                                &ctx.heard_tracker,
                                &mut ctx.last_reply_unheard,
                            ).await;
                        }
                        if recoverable {
                            if !send_turn_failed_recoverable(&mut to_client, ctx.state, code).await
                                || !ctx.flush_pending_turn(detector.is_speaking(), &mut to_client).await
                            {
                                break;
                            }
                        } else {
                            send_turn_failed(&mut to_client, ctx.state, code).await;
                            break;
                        }
                    }
                }
            }
        }
    }

    // 離開時還在等學生說完的發言：畫面上已經有了，不存的話重整後就不見
    if !ctx.pending_utterances.is_empty() {
        let text = std::mem::take(&mut ctx.pending_utterances).join(" ");
        ctx.save_unsent(&text).await;
    }

    drop(ctx.active_reply);
    drop(session);
    let _ = to_client.send(ClientFrame::Close(None)).await;
}

/// 對話最後一則是還沒有回覆的學生訊息（上一輪 AI 失敗、或連線在回覆前中斷）。
/// 查不到就當作沒有：多一次併句嘗試不會壞事，少一次才會被 `unanswered_message` 擋下，
/// 但查詢本身失敗時不該讓會話開不起來。
async fn ends_with_unanswered_student(pool: &PgPool, conv_id: Uuid) -> bool {
    sqlx::query_scalar::<_, String>(
        "SELECT role FROM messages WHERE conversation_id = $1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(conv_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .is_some_and(|role| role == "student")
}

/// 處理一段辨識的結果（已依說話順序排好）。回傳 `false` 表示連線已斷、該結束會話。
async fn handle_asr_result<S>(
    result: Result<String, VoiceBackendError>,
    is_speaking: bool,
    ctx: &mut SessionState<'_>,
    to_client: &mut S,
) -> bool
where
    S: SinkExt<ClientFrame> + Unpin,
{
    ctx.asr_in_flight = ctx.asr_in_flight.saturating_sub(1);
    let transcript = match result {
        Ok(transcript) => transcript,
        Err(_) => {
            // 已重試仍失敗：這一句丟掉，請學生再說一次，會話與其他句子不受影響
            if !send_turn_failed_recoverable(to_client, ctx.state, ASR_FAILED).await {
                return false;
            }
            return ctx.flush_pending_turn(is_speaking, to_client).await;
        }
    };
    let trimmed = transcript.trim().to_string();
    if trimmed.is_empty() {
        // 雜音或被幻聽過濾掉：明確告訴瀏覽器這一句沒有內容，否則畫面會一直停在「辨識中」
        if !send_turn_discarded(to_client, ctx.state, "empty_transcript").await {
            return false;
        }
        return ctx.flush_pending_turn(is_speaking, to_client).await;
    }
    ctx.state
        .metrics
        .record_voice_turn_stage(funnel::TRANSCRIBED);
    let item_id = new_id();
    if send_json(
        to_client,
        json!({
            "type": "conversation.item.input_audio_transcription.completed",
            "item_id": item_id,
            "transcript": trimmed,
        }),
    )
    .await
    .is_err()
    {
        return false;
    }
    // 若瀏覽器已在等上一則未被取消的回覆，先打斷（對應前端對齊契約）。
    if let Some(reply) = ctx.active_reply.take() {
        cancel_active_reply(
            reply,
            ctx.state,
            ctx.conv_id,
            &ctx.heard_tracker,
            &mut ctx.last_reply_unheard,
            to_client,
        )
        .await;
    }
    ctx.pending_utterances.push(trimmed);
    // patch_dialog 不變條件：使用者仍在說話（或有更晚的 ASR 進行中）時先累積，說完再開回覆。
    ctx.flush_pending_turn(is_speaking, to_client).await
}

async fn cancel_active_reply<S>(
    reply: ActiveReply,
    state: &AppState,
    conv_id: Uuid,
    heard_tracker: &HeardTracker,
    last_reply_unheard: &mut bool,
    to_client: &mut S,
) where
    S: SinkExt<ClientFrame> + Unpin,
{
    let response_id = reply.response_id.clone();
    settle_unfinished_reply(reply, state, conv_id, heard_tracker, last_reply_unheard).await;
    let _ = send_json(
        to_client,
        json!({
            "type": "response.done",
            "response": {"id": response_id, "status": "cancelled"},
        }),
    )
    .await;
}

/// 沒說完的回覆（被打斷或失敗）的收尾：停掉產生與合成、退回沒用到的額度、記下學生聽到多少，
/// 並標記「上一則沒被聽到」，讓學生接著說的話併進同一回合。
async fn settle_unfinished_reply(
    reply: ActiveReply,
    state: &AppState,
    conv_id: Uuid,
    heard_tracker: &HeardTracker,
    last_reply_unheard: &mut bool,
) {
    let had_output = reply.had_output.load(Ordering::Acquire);
    let started = reply.started;
    let has_audio = reply.has_audio;
    let abandoned = reply.abandoned;
    drop(reply._guard);

    if !had_output {
        if let Some(abandoned) = abandoned {
            abandoned.notify_one();
        }
        tracing::info!(
            sent_any = false,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "voice reply stream dropped before it finished"
        );
        *last_reply_unheard = true;
        record_heard(state, conv_id, 0).await;
    } else if !has_audio {
        *last_reply_unheard = true;
        record_heard(state, conv_id, 0).await;
    } else {
        let chars = heard_tracker.estimated_heard();
        *last_reply_unheard = chars == 0;
        record_heard(state, conv_id, chars).await;
    }
}

async fn try_open_turn<S>(utterance: &str, ctx: &mut SessionState<'_>, to_client: &mut S) -> bool
where
    S: SinkExt<ClientFrame> + Unpin,
{
    let content = utterance.trim();
    if content.is_empty() || content.chars().count() > MAX_MESSAGE_CHARS {
        send_turn_failed(to_client, ctx.state, SUBMIT_FAILED).await;
        return false;
    }

    let max_attempts =
        ((ctx.state.config.ai_total_timeout.as_millis() as u32) / 25).max(MIN_REPLY_WAIT_ATTEMPTS);
    let mut attempts = 0;
    let submitted = loop {
        // S-15.2：每次開新輪次前檢查維護模式，開啟即結束會話。
        if ctx.state.maintenance.is_on(&ctx.state.pool).await {
            send_turn_failed(to_client, ctx.state, SUBMIT_FAILED).await;
            return false;
        }
        let rejoined = if ctx.last_reply_unheard {
            rejoin_message(ctx.state, ctx.user, ctx.conv_id, content, SOURCE).await
        } else {
            Ok(None)
        };
        let result = match rejoined {
            Ok(Some(submitted)) => Ok(submitted),
            Ok(None) => {
                submit_message(
                    ctx.state,
                    ctx.user,
                    ctx.conv_id,
                    content,
                    SOURCE,
                    ctx.turn_lang,
                    true,
                )
                .await
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(s) => break s,
            Err(e) if e.code == "reply_in_progress" && attempts < max_attempts => {
                attempts += 1;
                tokio::time::sleep(REPLY_WAIT_STEP).await;
            }
            Err(_) => {
                // 這句已經顯示在畫面上（例如上一則還沒有回覆）：存成學生訊息，重整後還在
                ctx.save_unsent(content).await;
                send_turn_failed(to_client, ctx.state, SUBMIT_FAILED).await;
                return false;
            }
        }
    };

    // 學生訊息已保存、產生權利已取得：這句話確實傳到 LLM 這一關了
    ctx.state.metrics.record_voice_turn_stage(funnel::DELIVERED);
    let response_id = new_id();
    let item_id = new_id();
    ctx.last_item_id = Some(item_id.clone());
    ctx.heard_tracker.reset_turn();

    match submitted {
        Submitted::Ended(_) => {
            if send_json(
                to_client,
                json!({"type": "response.created", "response": {"id": response_id}}),
            )
            .await
            .is_err()
            {
                return false;
            }
            let had_output = Arc::new(AtomicBool::new(true));
            let tx = ctx.reply_tx.clone();
            let tts = ctx.engine.tts.clone();
            let resp_id = response_id.clone();
            let it_id = item_id.clone();
            let iso_lang = ctx.iso_lang;
            let fixed = ended_reply(ctx.conversation_lang).to_string();
            let handle = tokio::spawn(crate::diagnostics::inherit_request(async move {
                let _ = tx.send(ReplyOut::TextDelta {
                    response_id: resp_id.clone(),
                    delta: fixed.clone(),
                });
                match tts.synthesize_pcm(&fixed, iso_lang).await {
                    Ok(pcm) => {
                        for chunk in pcm.chunks(AUDIO_CHUNK_BYTES) {
                            let _ = tx.send(ReplyOut::AudioDelta {
                                response_id: resp_id.clone(),
                                item_id: it_id.clone(),
                                delta_b64: STANDARD.encode(chunk),
                            });
                        }
                        let _ = tx.send(ReplyOut::Done {
                            response_id: resp_id,
                        });
                    }
                    Err(_) => {
                        let _ = tx.send(ReplyOut::TurnFailed {
                            response_id: resp_id,
                            code: TTS_FAILED,
                        });
                    }
                }
            }));
            ctx.active_reply = Some(ActiveReply {
                response_id,
                item_id,
                started: Instant::now(),
                had_output,
                has_audio: false,
                abandoned: None,
                _guard: AbortOnDrop::new(handle),
            });
            true
        }
        Submitted::Reply {
            conversation,
            first,
        } => {
            let (mut text_rx, abandoned) =
                match begin_text_stream(ctx.state.clone(), ctx.user, *conversation, first).await {
                    Ok(pair) => pair,
                    Err(e) => {
                        let code = if e.code == "classroom_ai_unavailable" {
                            "classroom_ai_unavailable"
                        } else {
                            AI_FAILED
                        };
                        send_turn_failed(to_client, ctx.state, code).await;
                        return false;
                    }
                };
            if send_json(
                to_client,
                json!({"type": "response.created", "response": {"id": response_id}}),
            )
            .await
            .is_err()
            {
                abandoned.notify_one();
                return false;
            }

            let had_output = Arc::new(AtomicBool::new(false));
            let had_out_flag = had_output.clone();
            let tx = ctx.reply_tx.clone();
            let tts = ctx.engine.tts.clone();
            let resp_id = response_id.clone();
            let it_id = item_id.clone();
            let lang_owned = ctx.conversation_lang.to_string();
            let iso_lang = ctx.iso_lang;

            let handle = tokio::spawn(crate::diagnostics::inherit_request(async move {
                let (sent_tx, mut sent_rx) = mpsc::unbounded_channel::<(String, usize)>();
                let tts_tx = tx.clone();
                let tts_resp_id = resp_id.clone();
                let tts_item_id = it_id.clone();
                let tts_handle = tokio::spawn(crate::diagnostics::inherit_request(async move {
                    let mut cumulative_ms = 0.0f64;
                    while let Some((sentence, text_end)) = sent_rx.recv().await {
                        let pcm = tts.synthesize_pcm(&sentence, iso_lang).await?;
                        for chunk in pcm.chunks(AUDIO_CHUNK_BYTES) {
                            let _ = tts_tx.send(ReplyOut::AudioDelta {
                                response_id: tts_resp_id.clone(),
                                item_id: tts_item_id.clone(),
                                delta_b64: STANDARD.encode(chunk),
                            });
                        }
                        cumulative_ms += (pcm.len() as f64 / 48_000.0) * 1000.0;
                        let _ = tts_tx.send(ReplyOut::Progress {
                            text_end,
                            audio_ms: cumulative_ms,
                        });
                    }
                    Ok::<(), VoiceBackendError>(())
                }));
                let tts_abort = AbortOnDrop::new(tts_handle);

                let mut splitter = SentenceSplitter::new(&lang_owned);
                let mut failed = None;

                while let Some(item) = text_rx.recv().await {
                    match item {
                        ReplyText::Delta(delta) => {
                            had_out_flag.store(true, Ordering::Release);
                            let _ = tx.send(ReplyOut::TextDelta {
                                response_id: resp_id.clone(),
                                delta: delta.clone(),
                            });
                            for chunk in splitter.push(&delta) {
                                let _ = sent_tx.send((chunk.text, chunk.text_end_chars));
                            }
                        }
                        ReplyText::Failed(code) => {
                            failed = Some(code);
                            break;
                        }
                    }
                }

                if let Some(code) = failed {
                    let _ = tx.send(ReplyOut::TurnFailed {
                        response_id: resp_id,
                        code: code.unwrap_or(AI_FAILED),
                    });
                    return;
                }

                for chunk in splitter.finish() {
                    let _ = sent_tx.send((chunk.text, chunk.text_end_chars));
                }
                drop(sent_tx);

                if let Some(tts_join) = tts_abort.disarm() {
                    match tts_join.await {
                        Ok(Ok(())) => {
                            let _ = tx.send(ReplyOut::Done {
                                response_id: resp_id,
                            });
                        }
                        _ => {
                            let _ = tx.send(ReplyOut::TurnFailed {
                                response_id: resp_id,
                                code: TTS_FAILED,
                            });
                        }
                    }
                }
            }));

            ctx.active_reply = Some(ActiveReply {
                response_id,
                item_id,
                started: Instant::now(),
                had_output,
                has_audio: false,
                abandoned: Some(abandoned),
                _guard: AbortOnDrop::new(handle),
            });
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_lasts_as_long_as_the_queued_audio_plus_the_echo_tail() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let second = PCM_BYTES_PER_SECOND as usize;
        let mut playback = Playback::default();
        assert!(!playback.audible(at(0)));

        // 兩段各 1 秒的音訊很快送完，仍要依序播 2 秒
        playback.queue(second, at(0));
        playback.queue(second, at(100));
        assert!(playback.audible(at(2_499)));
        assert!(!playback.audible(at(2_500)));

        // 中間空了一段：新的音訊從現在起算
        playback.queue(second, at(10_000));
        assert!(playback.audible(at(11_499)));
        assert!(!playback.audible(at(11_500)));

        playback.queue(second, at(20_000));
        playback.stop();
        assert!(!playback.audible(at(20_000)));
    }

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

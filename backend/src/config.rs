use std::{
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::ai::key_pool::KeyPool;

mod exploration;
mod keys;

pub use exploration::{
    ExplorationMode, StrategyMode, exploration_mode, parse_classroom_list,
    research_parameters_allowed, strategy_mode, validate_dynamic_all, validate_local_exploration,
};
#[doc(hidden)]
pub use keys::gather_keys;
pub use keys::{
    load_openai_keys, resolve_google_api_key, retired_key_variables, teacher_key_cipher_from_env,
};

#[derive(Clone)]
pub struct Config {
    pub exploration_shadow: bool,
    pub exploration_dynamic_experiment: bool,
    pub exploration_view_enabled: bool,
    pub exploration_parameters: crate::dialogue_scoring::Parameters,
    pub exploration_strategy: Option<crate::exploration_strategy::Policy>,
    /// staging 語意策略 A/B（`EXPLORATION_STRATEGY_MODE=ab`）：新對話依對話 ID 分組，這個百分比的對話開語意策略，
    /// 其餘是對照組。`None` 表示不分組（策略全開或全關，看 `exploration_strategy`）。正式環境不設定。
    pub exploration_strategy_ab: Option<u8>,
    /// 動態維度模式（取消兩反例／六維）只對這些教室裡新建立的對話啟用；release build 也能用，
    /// 供 staging 體驗（`EXPLORATION_ACTIVE_CLASSROOMS`，逗號分隔的教室 UUID）。正式環境不設定。
    pub exploration_active_classrooms: Vec<uuid::Uuid>,
    /// `EXPLORATION_DYNAMIC_ALL=true`：所有新對話（含個人練習）都走動態維度模式，不限教室。
    /// release build 與公開網址都能用；與 shadow 不能同時開。
    pub exploration_dynamic_all: bool,
    /// 帳本背景重記用的模型（`EXPLORATION_LEDGER_MODEL`），與教室的主模型同一家供應商、同一把 key。
    /// `None` 表示和回覆用同一個模型。回覆時順便記的帳本屬於同一次呼叫，不受影響。
    pub exploration_ledger_model: Option<String>,
    /// 學生講到概念庫裡的名稱時，把那一條附給模型（試作，預設關閉）。
    pub exploration_concepts: bool,
    pub database_url: String,
    /// 前端／API 共用網域的根網址，例如 `https://socrates.example.edu`。
    /// 登入完成後導回此處，也是 CSRF `Origin` 檢查的比對對象。
    pub app_base_url: String,
    pub google_client_id: String,
    pub google_client_secret: String,
    pub google_redirect_url: String,
    pub google_translation_api_key: Option<String>,
    /// 未設定時不啟動學生總結補譯，也不要求學生端輪詢。
    pub summary_translation_retry_secs: Option<std::num::NonZeroU32>,
    pub google_books_api_key: Option<String>,
    /// Opt-in recommendation name verification; enabled only with the explicit switch.
    pub brave_book_search_key: Option<String>,
    pub book_digests: Option<crate::books::recommendations::BookDigests>,
    pub book_embeddings: Option<crate::ai::embeddings::Embeddings>,
    pub book_search_fallback: crate::books::web_search::SearchFallback,
    /// Opt-in local recommendation diagnostics; never served through the API.
    pub book_recommendation_diagnostics_dir: Option<PathBuf>,
    /// Optional comparison modes. Defaults preserve the normal proposal and source order.
    pub book_proposal_mode: crate::books::recommendations::ProposalMode,
    pub book_lookup_mode: crate::books::recommendations::LookupMode,
    /// Shared public-book identity records; opt in only after source storage rights are confirmed.
    pub book_verification_cache_ttl: Option<Duration>,
    /// 首次登入即成為管理者的信箱（小寫）。
    pub admin_emails: Vec<String>,
    /// 首位管理者內建登入的初始密碼；沒設定就不建立內建管理者帳號，只能用 Google 登入。
    pub admin_initial_password: Option<String>,
    pub cookie_secure: bool,
    pub listen_addr: String,
    /// 受信任的反向代理網段（`TRUSTED_PROXIES`，逗號分隔的 CIDR）。只有 TCP 對端落在這些網段時，
    /// 才採用 `X-Forwarded-For` 作為來源 IP；預設為空，一律用 TCP 對端。
    pub trusted_proxies: Vec<crate::client_ip::Cidr>,
    /// 登入請求頻率限制（`LOGIN_RATE_BURST`、`LOGIN_RATE_REPLENISH_SECS`）：每個來源 IP 一次最多連續幾個，
    /// 之後每隔多久回補一個。
    pub login_rate_burst: u32,
    pub login_rate_replenish: Duration,
    /// 每位使用者在一個滑動時間窗內最多可觸發幾次 AI 呼叫（`AI_USAGE_MAX`、`AI_USAGE_WINDOW_SECS`）。
    /// 計入使用者按下去才發生的呼叫：對話回覆、語音辨識與合成、教師翻譯總結與重新分組。
    pub ai_usage_max: usize,
    pub api_limits: crate::api_limit::ApiLimits,
    pub ai_usage_window: Duration,
    /// 前端建置產物目錄（`frontend/dist`）；設定後由後端同網域提供。
    pub frontend_dir: Option<PathBuf>,
    pub openai_keys: Arc<KeyPool>,
    pub openai_model: String,
    /// 主模型被限流（429）時依序改用的模型；空表示不啟用備援
    pub openai_fallback_models: Vec<String>,
    pub openai_reasoning_effort: Option<String>,
    pub openai_base_url: String,
    /// 語音辨識專用的 base URL（例如自架的 Whisper）；沒設定就用 `openai_base_url`
    pub openai_stt_base_url: Option<String>,
    /// 語音合成專用的自架服務 base URL；有設定時不送 OpenAI 金鑰、不扣 AI 用量。
    pub openai_tts_base_url: Option<String>,
    /// 語音備援用的 OpenAI 模型；沒設定就不啟用語音備援。
    pub openai_stt_model: Option<String>,
    pub openai_tts_model: Option<String>,
    pub openai_tts_voice: String,
    /// 自架 TTS 失敗時的 OpenAI 備援合成模型（選填）。
    pub openai_tts_fallback_model: Option<String>,
    /// Rust 直接協調語音對話的設定（`VOICE_*` 環境變數）。
    pub voice_direct: crate::voice::orchestrator::DirectVoiceConfig,
    /// cascade 的 `/v1/realtime` 位址；沒設定就不開放語音對話。
    pub cascade_realtime_url: Option<String>,
    /// cascade 呼叫內部 LLM 端點用的共用密鑰。
    pub cascade_llm_token: Option<String>,
    /// 環境節點的場次上限（`CASCADE_MAX_SESSIONS`）；沒設就不限。
    pub cascade_max_sessions: Option<usize>,
    /// 內部端點（`/internal/cascade/*`）改由這個位址的獨立監聽器提供（`INTERNAL_LISTEN_ADDR`）；
    /// 沒設時與公開端點同埠。
    pub internal_listen_addr: Option<std::net::SocketAddr>,
    /// 第幾回合起 AI 引導學生收尾。
    pub wrap_up_turn: u32,
    /// 回合上限：第幾回合時直接結束。
    pub max_turns: u32,
    /// 離題檢查（`OFF_TOPIC_*`）；`None` 表示關閉（預設），行為與沒有這個功能時相同。
    pub off_topic: Option<crate::off_topic::Settings>,
    pub language_guard: crate::ai::lang_check::GuardSettings,
    pub ai_first_token_timeout: Duration,
    pub ai_total_timeout: Duration,
    pub argument_tree_timeout: Duration,
    /// 一般 API 請求的逾時：從收到請求到送出回應標頭為止，含讀取 request body。
    pub request_timeout: Duration,
    /// 示範模式（`DEMO_MODE=true`）：啟動時建立固定密碼的示範帳號，並開放 `GET /api/demo/accounts`
    /// 讓登入頁一鍵填入。密碼公開，只能用在展示環境；示範帳號不含管理者。
    pub demo_mode: bool,
    /// 客訴通知信的 SMTP 設定；沒設定（缺主機、寄件人或收件信箱）就是 `None`，客訴照常保存、寄信狀態為 `skipped`。
    pub smtp: Option<crate::mail::SmtpConfig>,
    /// 教師 API key 的加密金鑰（`TEACHER_KEY_ENCRYPTION_KEYS`）；沒設定就是 `None`，教師 key 功能不可用。
    /// 設定了但格式錯誤時啟動失敗（錯誤訊息不含設定內容）。
    pub teacher_key_cipher: Option<Arc<crate::teacher_keys::crypto::KeyCipher>>,
    pub classroom_ai_routing: bool,
    pub monitored_services: Vec<crate::observability::service_monitor::MonitoredService>,
    /// 周邊服務背景探測間隔（`SERVICE_PROBE_INTERVAL_SECS`，10 至 300 秒，預設 30 秒）。
    pub service_probe_interval: Duration,
    /// 資料庫連線池上限（`DATABASE_MAX_CONNECTIONS`，1 至 100，預設 10）。
    pub database_max_connections: u32,
    /// Prometheus 指標端點（`GET /api/admin/metrics`）的選填 Bearer 密鑰（`METRICS_TOKEN`）；
    /// 未設定時只能以系統管理者 session 存取。
    pub metrics_token: Option<String>,
    /// 追蹤 span 的保存取樣（`TRACE_SLOW_MS` 預設 2000、`TRACE_SAMPLE_PERCENT` 預設 1，S-09.3）。
    pub trace_capture: crate::observability::trace_spans::CaptureConfig,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("app_base_url", &self.app_base_url)
            .field("listen_addr", &self.listen_addr)
            .field("database_url", &"<redacted>")
            .field("google_client_secret", &"<redacted>")
            .field(
                "google_translation_api_key",
                &self.google_translation_api_key.as_ref().map(|_| "<set>"),
            )
            .field(
                "google_books_api_key",
                &self.google_books_api_key.as_ref().map(|_| "<set>"),
            )
            .field(
                "brave_book_search_key",
                &self.brave_book_search_key.as_ref().map(|_| "<set>"),
            )
            .field(
                "admin_initial_password",
                &self.admin_initial_password.as_ref().map(|_| "<set>"),
            )
            .field(
                "cascade_llm_token",
                &self.cascade_llm_token.as_ref().map(|_| "<set>"),
            )
            .field(
                "metrics_token",
                &self.metrics_token.as_ref().map(|_| "<set>"),
            )
            .field("smtp", &self.smtp)
            .field("openai_model", &self.openai_model)
            .field("request_timeout", &self.request_timeout)
            .field("database_max_connections", &self.database_max_connections)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ConfigError {}

pub(crate) fn trimmed_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub(crate) fn utf8_env(name: &str) -> Result<Option<String>, ConfigError> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => Err(ConfigError(format!("{name} must be UTF-8"))),
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.is_empty())
}

fn required(name: &str) -> Result<String, ConfigError> {
    non_empty_env(name).ok_or_else(|| ConfigError(format!("missing environment variable {name}")))
}

fn optional_env<T>(
    name: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, ConfigError> {
    match utf8_env(name)? {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => parse(&v)
            .map(Some)
            .ok_or_else(|| ConfigError(format!("invalid {name}"))),
    }
}

pub(super) fn parse_or<T: std::str::FromStr>(name: &str, default: T) -> Result<T, ConfigError> {
    match env::var(name) {
        Ok(v) if !v.is_empty() => v
            .parse()
            .map_err(|_| ConfigError(format!("invalid value for {name}"))),
        _ => Ok(default),
    }
}

pub const DEFAULT_DATABASE_MAX_CONNECTIONS: u32 = 10;
const MIN_DATABASE_MAX_CONNECTIONS: u32 = 1;
// PostgreSQL 預設的 `max_connections` 是 100；上限不超過它，避免單一後端就用盡資料庫的連線。
const MAX_DATABASE_MAX_CONNECTIONS: u32 = 100;

/// 解析 `DATABASE_MAX_CONNECTIONS`：未設定或空白用預設 10；
/// 不是整數或不在 1 至 100 內時回錯誤，讓啟動失敗。
pub fn parse_database_max_connections(raw: Option<&str>) -> Result<u32, ConfigError> {
    parse_database_max_connections_or(raw, DEFAULT_DATABASE_MAX_CONNECTIONS)
}

/// 同上，但未設定或空白時用呼叫端指定的預設值（例如一次性工具要比服務更小的池）。
pub fn parse_database_max_connections_or(
    raw: Option<&str>,
    default: u32,
) -> Result<u32, ConfigError> {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(default);
    };
    raw.parse::<u32>()
        .ok()
        .filter(|n| (MIN_DATABASE_MAX_CONNECTIONS..=MAX_DATABASE_MAX_CONNECTIONS).contains(n))
        .ok_or_else(|| {
            ConfigError(format!(
                "DATABASE_MAX_CONNECTIONS must be a whole number between \
                 {MIN_DATABASE_MAX_CONNECTIONS} and {MAX_DATABASE_MAX_CONNECTIONS}"
            ))
        })
}

/// Google callback 設定的 `sid` 與登入綁定的 `oauth_state` cookie 都只屬於 callback 的主機，
/// 所以 `GOOGLE_REDIRECT_URL` 必須和 `APP_BASE_URL` 同一個主機（連接埠可不同，cookie 不分連接埠）。
/// 不一致時所有 Google 登入都會失敗，啟動時就擋下。
pub fn validate_google_redirect_url(
    app_base_url: &str,
    google_redirect_url: &str,
) -> Result<(), ConfigError> {
    let host = |name: &str, raw: &str| {
        reqwest::Url::parse(raw)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .ok_or_else(|| ConfigError(format!("{name} must be an absolute http(s) URL")))
    };
    let app = host("APP_BASE_URL", app_base_url)?;
    let redirect = host("GOOGLE_REDIRECT_URL", google_redirect_url)?;
    if app != redirect {
        return Err(ConfigError(format!(
            "GOOGLE_REDIRECT_URL host ({redirect}) must match APP_BASE_URL host ({app}); \
             login cookies are scoped to the callback host"
        )));
    }
    Ok(())
}

/// 回合設定必須是 `1 <= 引導收尾 <= 上限 <= 1000`；資料庫以 `i32` 計數，
/// 同時避免 `0` 或過大的值讓對話在第一則訊息就結束。
pub fn validate_turns(wrap_up_turn: u32, max_turns: u32) -> Result<(), ConfigError> {
    if wrap_up_turn >= 1 && wrap_up_turn <= max_turns && max_turns <= 1000 {
        Ok(())
    } else {
        Err(ConfigError(
            "WRAP_UP_TURN and MAX_TURNS must satisfy 1 <= WRAP_UP_TURN <= MAX_TURNS <= 1000".into(),
        ))
    }
}

/// 以逗號分隔的信箱清單，去空白並轉小寫。
pub fn parse_admin_emails(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

#[doc(hidden)]
pub fn parse_model_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(String::from)
        .collect()
}

#[doc(hidden)]
pub fn api_limits() -> Result<crate::api_limit::ApiLimits, ConfigError> {
    let default = crate::api_limit::ApiLimits::default();
    let limits = crate::api_limit::ApiLimits {
        ip_burst: parse_or("API_RATE_IP_BURST", default.ip_burst)?,
        ip_per_second: parse_or("API_RATE_IP_PER_SECOND", default.ip_per_second)?,
        user_burst: parse_or("API_RATE_USER_BURST", default.user_burst)?,
        user_per_second: parse_or("API_RATE_USER_PER_SECOND", default.user_per_second)?,
        max_concurrent: parse_or("API_MAX_CONCURRENT", default.max_concurrent)?,
    };
    if limits.ip_burst == 0
        || limits.ip_per_second == 0
        || limits.user_burst == 0
        || limits.user_per_second == 0
        || limits.max_concurrent == 0
    {
        return Err(ConfigError(
            "API_RATE_IP_BURST, API_RATE_IP_PER_SECOND, API_RATE_USER_BURST, \
             API_RATE_USER_PER_SECOND and API_MAX_CONCURRENT must be at least 1"
                .into(),
        ));
    }
    Ok(limits)
}

fn off_topic_settings() -> Result<Option<crate::off_topic::Settings>, ConfigError> {
    use crate::off_topic::Settings;
    if !parse_or("OFF_TOPIC_DETECTION_ENABLED", false)? {
        return Ok(None);
    }
    let settings = Settings {
        threshold: parse_or("OFF_TOPIC_THRESHOLD", Settings::DEFAULT_THRESHOLD)?,
        timeout: Duration::from_millis(parse_or(
            "OFF_TOPIC_TIMEOUT_MS",
            Settings::DEFAULT_TIMEOUT.as_millis() as u64,
        )?),
        // 沒設定或空字串用預設；`none` 表示不用決策模型
        gemini_decisions_model: Some(
            trimmed_env("OFF_TOPIC_GEMINI_DECISIONS_MODEL")
                .unwrap_or_else(|| Settings::DEFAULT_GEMINI_DECISIONS_MODEL.into()),
        )
        .filter(|v| v != "none"),
        openai_decisions_model: trimmed_env("OFF_TOPIC_OPENAI_DECISIONS_MODEL"),
    };
    settings.validate().map_err(ConfigError)?;
    Ok(Some(settings))
}

fn language_guard_settings() -> Result<crate::ai::lang_check::GuardSettings, ConfigError> {
    let default = crate::ai::lang_check::GuardSettings::default();
    let settings = crate::ai::lang_check::GuardSettings {
        window_units: parse_or("LANGUAGE_GUARD_WINDOW_UNITS", default.window_units)?,
        max_foreign_share: parse_or(
            "LANGUAGE_GUARD_MAX_FOREIGN_SHARE",
            default.max_foreign_share,
        )?,
        max_retries: parse_or("LANGUAGE_GUARD_MAX_RETRIES", default.max_retries)?,
    };
    settings.validate().map_err(ConfigError)?;
    Ok(settings)
}

struct BookConfig {
    google_books_api_key: Option<String>,
    brave_book_search_key: Option<String>,
    digests: Option<crate::books::recommendations::BookDigests>,
    embeddings: Option<crate::ai::embeddings::Embeddings>,
    search_fallback: crate::books::web_search::SearchFallback,
    diagnostics_dir: Option<PathBuf>,
    proposal_mode: crate::books::recommendations::ProposalMode,
    lookup_mode: crate::books::recommendations::LookupMode,
    verification_cache_ttl: Option<Duration>,
}

fn books_from_env(
    teacher_key_cipher: Option<Arc<crate::teacher_keys::crypto::KeyCipher>>,
    shared_google_api_key: Option<&str>,
) -> Result<BookConfig, ConfigError> {
    let web_verification = parse_or::<bool>("BOOK_RECOMMENDATION_WEB_VERIFICATION", false)?;
    let verification_cache_ttl =
        if parse_or::<bool>("BOOK_RECOMMENDATION_SHARED_VERIFICATION", false)? {
            let seconds = parse_or::<u64>("BOOK_VERIFICATION_CACHE_TTL_SECS", 86400)?;
            if !(1..=2_592_000).contains(&seconds) {
                return Err(ConfigError(
                    "BOOK_VERIFICATION_CACHE_TTL_SECS must be between 1 and 2592000".into(),
                ));
            }
            Some(Duration::from_secs(seconds))
        } else {
            None
        };
    let diagnostics_dir = parse_or::<bool>("BOOK_RECOMMENDATION_DIAGNOSTICS", false)?
        .then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../tmp/recommendation-diagnostics"));
    Ok(BookConfig {
        google_books_api_key: resolve_google_api_key(
            env::var("GOOGLE_BOOKS_API_KEY").ok().as_deref(),
            shared_google_api_key,
        ),
        brave_book_search_key: web_verification
            .then(|| trimmed_env("BRAVE_SEARCH_API_KEY"))
            .flatten(),
        digests: crate::books::recommendations::BookDigests::from_env(teacher_key_cipher.clone()),
        embeddings: crate::ai::embeddings::Embeddings::from_env(teacher_key_cipher),
        search_fallback: crate::books::web_search::SearchFallback::from_env(web_verification),
        diagnostics_dir,
        proposal_mode: parse_or("BOOK_RECOMMENDATION_PROPOSALS", Default::default())?,
        lookup_mode: parse_or("BOOK_RECOMMENDATION_LOOKUP", Default::default())?,
        verification_cache_ttl,
    })
}

fn direct_voice_from_env() -> Result<crate::voice::orchestrator::DirectVoiceConfig, ConfigError> {
    Ok(crate::voice::orchestrator::DirectVoiceConfig {
        asr_url: trimmed_env("VOICE_ASR_URL"),
        tts_url: trimmed_env("VOICE_TTS_URL"),
        node_url: trimmed_env("VOICE_NODE_URL"),
        node_token: trimmed_env("VOICE_NODE_TOKEN")
            .map(crate::voice::service_nodes::NodeToken::new),
        allow_insecure_node_http: env::var("VOICE_NODE_ALLOW_INSECURE_HTTP")
            .is_ok_and(|v| v.trim() == "1"),
        asr_model: trimmed_env("VOICE_ASR_MODEL"),
        tts_model: trimmed_env("VOICE_TTS_MODEL"),
        tts_voice: trimmed_env("VOICE_TTS_VOICE"),
        vad_model: trimmed_env("VOICE_VAD_MODEL"),
        turn_model: trimmed_env("VOICE_TURN_MODEL"),
        ort_dylib_path: trimmed_env("ORT_DYLIB_PATH"),
        max_sessions: optional_env("VOICE_MAX_SESSIONS", |v| {
            v.trim().parse::<usize>().ok().filter(|n| *n >= 1)
        })?,
    })
}

struct RateLimitConfig {
    login_rate_burst: u32,
    login_rate_replenish: Duration,
    ai_usage_max: usize,
    ai_usage_window: Duration,
    api_limits: crate::api_limit::ApiLimits,
}

fn rate_limits_from_env() -> Result<RateLimitConfig, ConfigError> {
    let login_rate_burst: u32 = parse_or(
        "LOGIN_RATE_BURST",
        crate::auth::login_rate_limit::DEFAULT_BURST,
    )?;
    let login_rate_replenish_secs: u64 = parse_or(
        "LOGIN_RATE_REPLENISH_SECS",
        crate::auth::login_rate_limit::DEFAULT_REPLENISH.as_secs(),
    )?;
    if login_rate_burst == 0 || login_rate_replenish_secs == 0 {
        return Err(ConfigError(
            "LOGIN_RATE_BURST and LOGIN_RATE_REPLENISH_SECS must be at least 1".into(),
        ));
    }
    let ai_usage_max: usize = parse_or("AI_USAGE_MAX", crate::ai::usage::DEFAULT_MAX)?;
    let ai_usage_window_secs: u64 = parse_or(
        "AI_USAGE_WINDOW_SECS",
        crate::ai::usage::DEFAULT_WINDOW.as_secs(),
    )?;
    if ai_usage_max == 0 || ai_usage_window_secs == 0 {
        return Err(ConfigError(
            "AI_USAGE_MAX and AI_USAGE_WINDOW_SECS must be at least 1".into(),
        ));
    }
    Ok(RateLimitConfig {
        login_rate_burst,
        login_rate_replenish: Duration::from_secs(login_rate_replenish_secs),
        ai_usage_max,
        ai_usage_window: Duration::from_secs(ai_usage_window_secs),
        api_limits: api_limits()?,
    })
}

impl Config {
    /// 環境變數 `ADMIN_EMAILS` 的第一個管理者信箱（小寫）；只有本人能重設其密碼。
    pub fn primary_admin_email(&self) -> Option<&str> {
        self.admin_emails.first().map(String::as_str)
    }

    /// 回覆產生的 claim 超過多久視為殘留（秒）。
    pub fn generation_stale_secs(&self) -> f64 {
        self.ai_total_timeout.as_secs_f64() * 2.0 + 10.0
    }

    /// 較長的請求逾時，給同步等待 AI／語音服務的端點：多出的 60 秒容納上傳 10 MB 音訊、
    /// 語音服務本身的 30 秒上限與資料庫操作；不會比一般請求逾時短。
    pub fn long_request_timeout(&self) -> Duration {
        (self.ai_total_timeout + Duration::from_secs(60)).max(self.request_timeout)
    }

    /// 伺服器端語音對話的 cascade 位址：網址與共用密鑰要同時設定才有值。
    /// 只有網址時 cascade 呼叫內部 LLM 端點會被拒絕，學生按得到即時語音卻等不到回覆。
    pub fn cascade_voice_url(&self) -> Option<&str> {
        match (&self.cascade_realtime_url, &self.cascade_llm_token) {
            (Some(url), Some(_)) => Some(url),
            _ => None,
        }
    }

    pub fn from_env() -> Result<Self, ConfigError> {
        let app_base_url = required("APP_BASE_URL")?.trim_end_matches('/').to_string();
        let listen_addr = env::var("LISTEN_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into());
        let exploration = exploration::ExplorationConfig::from_env(&listen_addr, &app_base_url)?;

        let monitored_services = match utf8_env("MONITORED_SERVICES")? {
            Some(value) => crate::observability::service_monitor::MonitoredService::parse(&value)?,
            None => Vec::new(),
        };
        let service_probe_interval = crate::observability::service_monitor::parse_probe_interval(
            utf8_env("SERVICE_PROBE_INTERVAL_SECS")?.as_deref(),
        )?;
        let database_max_connections =
            parse_database_max_connections(utf8_env("DATABASE_MAX_CONNECTIONS")?.as_deref())?;

        let google_redirect_url = env::var("GOOGLE_REDIRECT_URL")
            .unwrap_or_else(|_| format!("{app_base_url}/api/auth/google/callback"));
        validate_google_redirect_url(&app_base_url, &google_redirect_url)?;

        let wrap_up_turn = parse_or("WRAP_UP_TURN", 15)?;
        let max_turns = parse_or("MAX_TURNS", 20)?;
        validate_turns(wrap_up_turn, max_turns)?;

        let request_timeout_secs: u64 = parse_or("REQUEST_TIMEOUT_SECS", 10)?;
        if request_timeout_secs == 0 {
            return Err(ConfigError(
                "REQUEST_TIMEOUT_SECS must be at least 1".into(),
            ));
        }

        let limits = rate_limits_from_env()?;
        let teacher_key_cipher = teacher_key_cipher_from_env()?;
        let shared_google_api_key = env::var("GOOGLE_API_KEY").ok();
        let books = books_from_env(teacher_key_cipher.clone(), shared_google_api_key.as_deref())?;

        Ok(Self {
            exploration_shadow: exploration.shadow,
            exploration_dynamic_experiment: exploration.dynamic_experiment,
            exploration_view_enabled: exploration.view_enabled,
            exploration_parameters: exploration.parameters,
            exploration_strategy: exploration.strategy,
            exploration_strategy_ab: exploration.strategy_ab,
            exploration_active_classrooms: exploration.active_classrooms,
            exploration_dynamic_all: exploration.dynamic_all,
            exploration_ledger_model: exploration.ledger_model,
            exploration_concepts: parse_or("EXPLORATION_CONCEPTS", false)?,
            database_url: required("DATABASE_URL")?,
            app_base_url,
            google_client_id: required("GOOGLE_CLIENT_ID")?,
            google_client_secret: required("GOOGLE_CLIENT_SECRET")?,
            google_redirect_url,
            google_translation_api_key: resolve_google_api_key(
                env::var("GOOGLE_TRANSLATION_API_KEY").ok().as_deref(),
                shared_google_api_key.as_deref(),
            ),
            summary_translation_retry_secs: optional_env("SUMMARY_TRANSLATION_RETRY_SECS", |v| {
                v.trim().parse().ok()
            })?,
            google_books_api_key: books.google_books_api_key,
            brave_book_search_key: books.brave_book_search_key,
            book_digests: books.digests,
            book_embeddings: books.embeddings,
            book_search_fallback: books.search_fallback,
            book_recommendation_diagnostics_dir: books.diagnostics_dir,
            book_proposal_mode: books.proposal_mode,
            book_lookup_mode: books.lookup_mode,
            book_verification_cache_ttl: books.verification_cache_ttl,
            admin_emails: parse_admin_emails(&env::var("ADMIN_EMAILS").unwrap_or_default()),
            admin_initial_password: non_empty_env("ADMIN_INITIAL_PASSWORD"),
            cookie_secure: env::var("COOKIE_SECURE")
                .map(|v| v != "false")
                .unwrap_or(true),
            listen_addr,
            trusted_proxies: crate::client_ip::parse_cidrs(
                &env::var("TRUSTED_PROXIES").unwrap_or_default(),
            )
            .map_err(|e| ConfigError(format!("invalid TRUSTED_PROXIES: {e}")))?,
            login_rate_burst: limits.login_rate_burst,
            login_rate_replenish: limits.login_rate_replenish,
            ai_usage_max: limits.ai_usage_max,
            api_limits: limits.api_limits,
            ai_usage_window: limits.ai_usage_window,
            frontend_dir: non_empty_env("FRONTEND_DIR").map(Into::into),
            openai_keys: Arc::new(KeyPool::empty()),
            openai_model: required("OPENAI_MODEL")?,
            openai_fallback_models: parse_model_list(
                &env::var("OPENAI_FALLBACK_MODELS").unwrap_or_default(),
            ),
            openai_reasoning_effort: trimmed_env("OPENAI_REASONING_EFFORT"),
            openai_base_url: env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            openai_stt_base_url: non_empty_env("OPENAI_STT_BASE_URL"),
            openai_tts_base_url: non_empty_env("OPENAI_TTS_BASE_URL"),
            openai_stt_model: non_empty_env("OPENAI_STT_MODEL"),
            openai_tts_model: non_empty_env("OPENAI_TTS_MODEL"),
            openai_tts_voice: non_empty_env("OPENAI_TTS_VOICE").unwrap_or_else(|| "alloy".into()),
            openai_tts_fallback_model: trimmed_env("OPENAI_TTS_FALLBACK_MODEL"),
            voice_direct: direct_voice_from_env()?,
            cascade_realtime_url: non_empty_env("CASCADE_REALTIME_URL"),
            cascade_llm_token: non_empty_env("CASCADE_LLM_TOKEN"),
            cascade_max_sessions: optional_env("CASCADE_MAX_SESSIONS", |v| {
                v.trim().parse::<usize>().ok().filter(|n| *n >= 1)
            })?,
            internal_listen_addr: optional_env("INTERNAL_LISTEN_ADDR", |v| v.trim().parse().ok())?,
            wrap_up_turn,
            max_turns,
            off_topic: off_topic_settings()?,
            language_guard: language_guard_settings()?,
            ai_first_token_timeout: Duration::from_secs(parse_or(
                "AI_FIRST_TOKEN_TIMEOUT_SECS",
                15,
            )?),
            ai_total_timeout: Duration::from_secs(parse_or("AI_TOTAL_TIMEOUT_SECS", 60)?),
            argument_tree_timeout: Duration::from_secs(parse_or(
                "ARGUMENT_TREE_TIMEOUT_SECS",
                300,
            )?),
            request_timeout: Duration::from_secs(request_timeout_secs),
            demo_mode: env::var("DEMO_MODE").is_ok_and(|v| v == "true"),
            smtp: crate::mail::SmtpConfig::from_env()?,
            teacher_key_cipher,
            classroom_ai_routing: true,
            monitored_services,
            service_probe_interval,
            database_max_connections,
            metrics_token: trimmed_env("METRICS_TOKEN"),
            trace_capture: crate::observability::trace_spans::CaptureConfig::from_env()?,
        })
    }
}

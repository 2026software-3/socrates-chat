use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::ai::key_pool::{KeyPool, merge_keys, parse_key_lines};

#[derive(Debug, Clone)]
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
    pub frontend_dir: Option<std::path::PathBuf>,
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

#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ConfigError {}

fn required(name: &str) -> Result<String, ConfigError> {
    env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ConfigError(format!("missing environment variable {name}")))
}

pub fn teacher_key_cipher_from_env()
-> Result<Option<Arc<crate::teacher_keys::crypto::KeyCipher>>, ConfigError> {
    match env::var("TEACHER_KEY_ENCRYPTION_KEYS") {
        Ok(v) if !v.trim().is_empty() => crate::teacher_keys::crypto::KeyCipher::parse(&v)
            .map(|c| Some(Arc::new(c)))
            .map_err(|e| ConfigError(e.to_string())),
        _ => Ok(None),
    }
}

fn optional_env<T>(
    name: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, ConfigError> {
    match env::var(name) {
        Ok(v) if v.trim().is_empty() => Ok(None),
        Ok(v) => parse(&v)
            .map(Some)
            .ok_or_else(|| ConfigError(format!("invalid {name}"))),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => Err(ConfigError(format!("{name} must be UTF-8"))),
    }
}

fn parse_or<T: std::str::FromStr>(name: &str, default: T) -> Result<T, ConfigError> {
    match env::var(name) {
        Ok(v) if !v.is_empty() => v
            .parse()
            .map_err(|_| ConfigError(format!("invalid value for {name}"))),
        _ => Ok(default),
    }
}

/// 解析 Google API 金鑰：優先使用該服務專用變數，未設定或留白時改用共用的 `GOOGLE_API_KEY`。
pub fn resolve_google_api_key(specific: Option<&str>, shared: Option<&str>) -> Option<String> {
    [specific, shared]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|key| !key.is_empty())
        .map(str::to_owned)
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

/// 回合設定必須是 `1 <= 引導收尾 <= 上限 <= 1000`；資料庫以 `i32` 計數，
/// 同時避免 `0` 或過大的值讓對話在第一則訊息就結束。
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

fn api_limits() -> Result<crate::api_limit::ApiLimits, ConfigError> {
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

pub fn validate_turns(wrap_up_turn: u32, max_turns: u32) -> Result<(), ConfigError> {
    if wrap_up_turn >= 1 && wrap_up_turn <= max_turns && max_turns <= 1000 {
        Ok(())
    } else {
        Err(ConfigError(
            "WRAP_UP_TURN and MAX_TURNS must satisfy 1 <= WRAP_UP_TURN <= MAX_TURNS <= 1000".into(),
        ))
    }
}

fn off_topic_settings() -> Result<Option<crate::off_topic::Settings>, ConfigError> {
    use crate::off_topic::Settings;
    if !parse_or("OFF_TOPIC_DETECTION_ENABLED", false)? {
        return Ok(None);
    }
    let text = |name| {
        env::var(name)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let settings = Settings {
        threshold: parse_or("OFF_TOPIC_THRESHOLD", Settings::DEFAULT_THRESHOLD)?,
        timeout: Duration::from_millis(parse_or(
            "OFF_TOPIC_TIMEOUT_MS",
            Settings::DEFAULT_TIMEOUT.as_millis() as u64,
        )?),
        // 沒設定或空字串用預設；`none` 表示不用決策模型
        gemini_decisions_model: Some(
            text("OFF_TOPIC_GEMINI_DECISIONS_MODEL")
                .unwrap_or_else(|| Settings::DEFAULT_GEMINI_DECISIONS_MODEL.into()),
        )
        .filter(|v| v != "none"),
        openai_decisions_model: text("OFF_TOPIC_OPENAI_DECISIONS_MODEL"),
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

/// 以逗號分隔的信箱清單，去空白並轉小寫。
pub fn parse_admin_emails(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

const DEFAULT_KEY_FILES: [&str; 2] = [".apikeylist", "../.apikeylist"];

fn parse_model_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(String::from)
        .collect()
}

/// 讀取所有 API key：`OPENAI_API_KEYS`（逗號分隔）加上金鑰清單檔（一行一把），合併去重。
/// 清單檔由 `OPENAI_API_KEYS_FILE` 指定（指定了就必須讀得到），否則找預設位置，找不到也沒關係。
pub fn load_openai_keys() -> Result<Vec<String>, ConfigError> {
    let explicit = env::var("OPENAI_API_KEYS_FILE")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let candidates: Vec<PathBuf> = match &explicit {
        Some(p) => vec![p.clone()],
        None => DEFAULT_KEY_FILES.iter().map(PathBuf::from).collect(),
    };
    gather_keys(
        &env::var("OPENAI_API_KEYS").unwrap_or_default(),
        &candidates,
        explicit.is_some(),
    )
}

/// 已淘汰的主機 key 設定：應用程式不再讀取，設了也只會被忽略；啟動時列出來，免得以為還有效。
/// `is_set` 回報該環境變數是否設了非空值。
pub fn retired_key_variables(is_set: impl Fn(&str) -> bool) -> Vec<&'static str> {
    ["OPENAI_API_KEY", "OPENAI_API_KEYS", "OPENAI_API_KEYS_FILE"]
        .into_iter()
        .filter(|name| is_set(name))
        .collect()
}

fn gather_keys(
    env_list: &str,
    candidates: &[PathBuf],
    file_required: bool,
) -> Result<Vec<String>, ConfigError> {
    let from_env: Vec<String> = env_list
        .split(',')
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .collect();
    let from_file = read_first_key_file(candidates, file_required)?;
    Ok(merge_keys(vec![from_env, from_file]))
}

fn read_first_key_file(candidates: &[PathBuf], required: bool) -> Result<Vec<String>, ConfigError> {
    for path in candidates {
        match fs::read_to_string(path) {
            Ok(raw) => return Ok(parse_key_lines(&raw)),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !required => {}
            Err(e) => {
                // Docker secret 是 bind mount，沿用主機檔案的權限；容器內是非 root 使用者，
                // 檔案是 0600 就讀不到，所以把可能的原因講明
                return Err(ConfigError(format!(
                    "cannot read the API key file {} ({}); inside Docker the file must be \
                     readable by the container user, e.g. chmod 644",
                    Path::new(path).display(),
                    e.kind()
                )));
            }
        }
    }
    Ok(Vec::new())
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
        let exploration_mode = match env::var("EXPLORATION_MODE") {
            Ok(value) => exploration_mode(Some(&value))?,
            Err(env::VarError::NotPresent) => exploration_mode(None)?,
            Err(env::VarError::NotUnicode(_)) => {
                return Err(ConfigError("EXPLORATION_MODE must be UTF-8".into()));
            }
        };
        let exploration_dynamic_experiment = exploration_mode == ExplorationMode::DynamicExperiment;
        let exploration_shadow = exploration_mode == ExplorationMode::Shadow;
        let strategy_env = |name: &str| match env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(env::VarError::NotUnicode(_)) => Err(ConfigError(format!("{name} must be UTF-8"))),
        };
        let strategy_mode = strategy_mode(
            strategy_env("EXPLORATION_STRATEGY_MODE")?.as_deref(),
            strategy_env("EXPLORATION_STRATEGY_AB_SEMANTIC_PERCENT")?.as_deref(),
            exploration_dynamic_experiment,
        )?;
        let exploration_strategy = if strategy_mode == StrategyMode::Disabled {
            None
        } else {
            let policy = crate::exploration_strategy::Policy {
                structured_output: parse_or("EXPLORATION_STRUCTURED_OUTPUT", false)?,
                max_candidates: parse_or("EXPLORATION_STRATEGY_MAX_CANDIDATES", 6)?,
                test_response_language: env::var("EXPLORATION_STRATEGY_TEST_LANGUAGE").ok(),
            };
            if !policy.valid() {
                return Err(ConfigError("strategy candidate limit must be 1..12".into()));
            }
            Some(policy)
        };
        let exploration_strategy_ab = match strategy_mode {
            StrategyMode::Ab { semantic_percent } => Some(semantic_percent),
            _ => None,
        };
        let exploration_parameters: crate::dialogue_scoring::Parameters =
            match env::var("EXPLORATION_PARAMETERS_JSON") {
                Ok(raw) => serde_json::from_str(&raw)
                    .map_err(|_| ConfigError("invalid EXPLORATION_PARAMETERS_JSON".into()))?,
                Err(env::VarError::NotPresent) => Default::default(),
                Err(_) => return Err(ConfigError("invalid EXPLORATION_PARAMETERS_JSON".into())),
            };
        exploration_parameters
            .validate()
            .map_err(|_| ConfigError("invalid exploration parameters".into()))?;
        let exploration_active_classrooms =
            parse_classroom_list(&env::var("EXPLORATION_ACTIVE_CLASSROOMS").unwrap_or_default())?;
        let exploration_dynamic_all: bool = parse_or("EXPLORATION_DYNAMIC_ALL", false)?;
        validate_dynamic_all(exploration_dynamic_all, exploration_shadow)?;
        if (exploration_parameters.uncapped_axes
            || exploration_parameters.validated_evidence_updates
            || exploration_parameters.drill_limit.is_some()
            || exploration_parameters.ambiguous_limit.is_some()
            || exploration_parameters.settle_answered
            || exploration_parameters.faithful_closing
            || exploration_parameters.novelty_tau.is_some()
            || exploration_parameters.guidance)
            && !research_parameters_allowed(
                exploration_dynamic_experiment,
                exploration_shadow,
                !exploration_active_classrooms.is_empty() || exploration_dynamic_all,
            )
        {
            return Err(ConfigError(
                "uncapped axes, validated evidence updates, drill_limit, ambiguous_limit, settle_answered, \
                 faithful_closing, novelty_tau and guidance require dynamic-experiment exploration, \
                 or EXPLORATION_ACTIVE_CLASSROOMS / EXPLORATION_DYNAMIC_ALL without shadow mode"
                    .into(),
            ));
        }
        let monitored_services = match env::var("MONITORED_SERVICES") {
            Ok(value) => crate::observability::service_monitor::MonitoredService::parse(&value)?,
            Err(env::VarError::NotPresent) => Vec::new(),
            Err(env::VarError::NotUnicode(_)) => {
                return Err(ConfigError("MONITORED_SERVICES must be UTF-8".into()));
            }
        };
        let service_probe_interval = match env::var("SERVICE_PROBE_INTERVAL_SECS") {
            Ok(value) => crate::observability::service_monitor::parse_probe_interval(Some(&value))?,
            Err(env::VarError::NotPresent) => {
                crate::observability::service_monitor::DEFAULT_PROBE_INTERVAL
            }
            Err(env::VarError::NotUnicode(_)) => {
                return Err(ConfigError(
                    "SERVICE_PROBE_INTERVAL_SECS must be UTF-8".into(),
                ));
            }
        };
        let database_max_connections = match env::var("DATABASE_MAX_CONNECTIONS") {
            Ok(value) => parse_database_max_connections(Some(&value))?,
            Err(env::VarError::NotPresent) => DEFAULT_DATABASE_MAX_CONNECTIONS,
            Err(env::VarError::NotUnicode(_)) => {
                return Err(ConfigError("DATABASE_MAX_CONNECTIONS must be UTF-8".into()));
            }
        };
        let app_base_url = required("APP_BASE_URL")?.trim_end_matches('/').to_string();
        let listen_addr = env::var("LISTEN_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".into());
        validate_local_exploration(
            exploration_dynamic_experiment,
            parse_or("EXPLORATION_STAGING_UNLOCK", false)?,
            &listen_addr,
            &app_base_url,
        )?;
        let google_redirect_url = env::var("GOOGLE_REDIRECT_URL")
            .unwrap_or_else(|_| format!("{app_base_url}/api/auth/google/callback"));
        validate_google_redirect_url(&app_base_url, &google_redirect_url)?;
        let wrap_up_turn = parse_or("WRAP_UP_TURN", 15)?;
        let max_turns = parse_or("MAX_TURNS", 20)?;
        validate_turns(wrap_up_turn, max_turns)?;
        let language_guard = language_guard_settings()?;
        let request_timeout_secs: u64 = parse_or("REQUEST_TIMEOUT_SECS", 10)?;
        if request_timeout_secs == 0 {
            return Err(ConfigError(
                "REQUEST_TIMEOUT_SECS must be at least 1".into(),
            ));
        }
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
        let teacher_key_cipher = teacher_key_cipher_from_env()?;
        let web_verification = parse_or::<bool>("BOOK_RECOMMENDATION_WEB_VERIFICATION", false)?;
        let shared_google_api_key = env::var("GOOGLE_API_KEY").ok();
        Ok(Self {
            exploration_shadow,
            exploration_dynamic_experiment,
            exploration_view_enabled: exploration_dynamic_experiment
                || exploration_dynamic_all
                || !exploration_active_classrooms.is_empty()
                || parse_or("EXPLORATION_VIEW_ENABLED", false)?,
            exploration_parameters,
            exploration_strategy,
            exploration_strategy_ab,
            exploration_active_classrooms,
            exploration_dynamic_all,
            exploration_ledger_model: env::var("EXPLORATION_LEDGER_MODEL")
                .ok()
                .map(|model| model.trim().to_owned())
                .filter(|model| !model.is_empty()),
            book_proposal_mode: parse_or("BOOK_RECOMMENDATION_PROPOSALS", Default::default())?,
            book_lookup_mode: parse_or("BOOK_RECOMMENDATION_LOOKUP", Default::default())?,
            book_verification_cache_ttl: if parse_or::<bool>(
                "BOOK_RECOMMENDATION_SHARED_VERIFICATION",
                false,
            )? {
                let seconds = parse_or::<u64>("BOOK_VERIFICATION_CACHE_TTL_SECS", 86400)?;
                if !(1..=2_592_000).contains(&seconds) {
                    return Err(ConfigError(
                        "BOOK_VERIFICATION_CACHE_TTL_SECS must be between 1 and 2592000".into(),
                    ));
                }
                Some(Duration::from_secs(seconds))
            } else {
                None
            },
            book_recommendation_diagnostics_dir: parse_or::<bool>(
                "BOOK_RECOMMENDATION_DIAGNOSTICS",
                false,
            )?
            .then(|| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../tmp/recommendation-diagnostics")
            }),
            database_url: required("DATABASE_URL")?,
            google_client_id: required("GOOGLE_CLIENT_ID")?,
            google_client_secret: required("GOOGLE_CLIENT_SECRET")?,
            google_redirect_url,
            book_digests: crate::books::recommendations::BookDigests::from_env(
                teacher_key_cipher.clone(),
            ),
            book_embeddings: crate::ai::embeddings::Embeddings::from_env(
                teacher_key_cipher.clone(),
            ),
            book_search_fallback: crate::books::web_search::SearchFallback::from_env(
                web_verification,
            ),
            brave_book_search_key: if web_verification {
                env::var("BRAVE_SEARCH_API_KEY")
                    .ok()
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty())
            } else {
                None
            },
            google_books_api_key: resolve_google_api_key(
                env::var("GOOGLE_BOOKS_API_KEY").ok().as_deref(),
                shared_google_api_key.as_deref(),
            ),
            summary_translation_retry_secs: optional_env("SUMMARY_TRANSLATION_RETRY_SECS", |v| {
                v.trim().parse().ok()
            })?,
            google_translation_api_key: resolve_google_api_key(
                env::var("GOOGLE_TRANSLATION_API_KEY").ok().as_deref(),
                shared_google_api_key.as_deref(),
            ),
            admin_emails: parse_admin_emails(&env::var("ADMIN_EMAILS").unwrap_or_default()),
            admin_initial_password: env::var("ADMIN_INITIAL_PASSWORD")
                .ok()
                .filter(|v| !v.is_empty()),
            cookie_secure: env::var("COOKIE_SECURE")
                .map(|v| v != "false")
                .unwrap_or(true),
            listen_addr,
            trusted_proxies: crate::client_ip::parse_cidrs(
                &env::var("TRUSTED_PROXIES").unwrap_or_default(),
            )
            .map_err(|e| ConfigError(format!("invalid TRUSTED_PROXIES: {e}")))?,
            login_rate_burst,
            login_rate_replenish: Duration::from_secs(login_rate_replenish_secs),
            ai_usage_max,
            api_limits: api_limits()?,
            ai_usage_window: Duration::from_secs(ai_usage_window_secs),
            frontend_dir: env::var("FRONTEND_DIR")
                .ok()
                .filter(|v| !v.is_empty())
                .map(Into::into),
            openai_keys: Arc::new(KeyPool::empty()),
            openai_model: required("OPENAI_MODEL")?,
            openai_fallback_models: parse_model_list(
                &env::var("OPENAI_FALLBACK_MODELS").unwrap_or_default(),
            ),
            openai_reasoning_effort: env::var("OPENAI_REASONING_EFFORT")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            openai_base_url: env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".into()),
            openai_stt_base_url: env::var("OPENAI_STT_BASE_URL")
                .ok()
                .filter(|v| !v.is_empty()),
            openai_tts_base_url: env::var("OPENAI_TTS_BASE_URL")
                .ok()
                .filter(|v| !v.is_empty()),
            cascade_realtime_url: env::var("CASCADE_REALTIME_URL")
                .ok()
                .filter(|v| !v.is_empty()),
            cascade_llm_token: env::var("CASCADE_LLM_TOKEN").ok().filter(|v| !v.is_empty()),
            cascade_max_sessions: optional_env("CASCADE_MAX_SESSIONS", |v| {
                v.trim().parse::<usize>().ok().filter(|n| *n >= 1)
            })?,
            internal_listen_addr: optional_env("INTERNAL_LISTEN_ADDR", |v| v.trim().parse().ok())?,
            openai_stt_model: env::var("OPENAI_STT_MODEL").ok().filter(|v| !v.is_empty()),
            openai_tts_model: env::var("OPENAI_TTS_MODEL").ok().filter(|v| !v.is_empty()),
            openai_tts_voice: env::var("OPENAI_TTS_VOICE")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "alloy".into()),
            openai_tts_fallback_model: env::var("OPENAI_TTS_FALLBACK_MODEL")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            voice_direct: crate::voice::orchestrator::DirectVoiceConfig {
                asr_url: env::var("VOICE_ASR_URL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                tts_url: env::var("VOICE_TTS_URL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                node_url: env::var("VOICE_NODE_URL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                node_token: env::var("VOICE_NODE_TOKEN")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                    .map(crate::voice::service_nodes::NodeToken::new),
                allow_insecure_node_http: env::var("VOICE_NODE_ALLOW_INSECURE_HTTP")
                    .is_ok_and(|v| v.trim() == "1"),
                asr_model: env::var("VOICE_ASR_MODEL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                tts_model: env::var("VOICE_TTS_MODEL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                tts_voice: env::var("VOICE_TTS_VOICE")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                vad_model: env::var("VOICE_VAD_MODEL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                turn_model: env::var("VOICE_TURN_MODEL")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                ort_dylib_path: env::var("ORT_DYLIB_PATH")
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty()),
                max_sessions: optional_env("VOICE_MAX_SESSIONS", |v| {
                    v.trim().parse::<usize>().ok().filter(|n| *n >= 1)
                })?,
            },
            wrap_up_turn,
            max_turns,
            off_topic: off_topic_settings()?,
            language_guard,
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
            metrics_token: env::var("METRICS_TOKEN")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            trace_capture: crate::observability::trace_spans::CaptureConfig::from_env()?,
            app_base_url,
        })
    }
}

impl Config {
    /// 這個環境能不能跑動態維度對話（本地 dynamic-experiment，或指定了教室）。
    pub fn exploration_dynamic_available(&self) -> bool {
        self.exploration_dynamic_experiment
            || self.exploration_dynamic_all
            || !self.exploration_active_classrooms.is_empty()
    }

    /// 新對話的策略設定與 A/B 分組（建立時決定，之後不變）。不分組時 `Assignment` 是 `None`。
    pub fn strategy_for_new_conversation(
        &self,
        conversation: uuid::Uuid,
    ) -> (
        Option<crate::exploration_strategy::Policy>,
        Option<crate::exploration_strategy::Assignment>,
    ) {
        let Some(percent) = self.exploration_strategy_ab else {
            return (self.exploration_strategy.clone(), None);
        };
        let assignment = crate::exploration_strategy::assign(conversation, percent);
        let policy = (assignment.arm == crate::exploration_strategy::Arm::Semantic)
            .then(|| self.exploration_strategy.clone())
            .flatten();
        (policy, Some(assignment))
    }

    /// 這次新建立的對話（教室內或個人練習）是否走動態維度模式。
    pub fn exploration_dynamic_for(&self, classroom: Option<uuid::Uuid>) -> bool {
        self.exploration_dynamic_experiment
            || self.exploration_dynamic_all
            || classroom.is_some_and(|c| self.exploration_active_classrooms.contains(&c))
    }
}

/// `EXPLORATION_DYNAMIC_ALL` 與 shadow 模式不能同時開。
pub fn validate_dynamic_all(dynamic_all: bool, shadow: bool) -> Result<(), ConfigError> {
    if dynamic_all && shadow {
        return Err(ConfigError(
            "EXPLORATION_DYNAMIC_ALL cannot be combined with shadow mode".into(),
        ));
    }
    Ok(())
}

/// `EXPLORATION_MODE` 的解析結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorationMode {
    Legacy,
    Shadow,
    /// 所有新對話走動態維度，並開放語意策略與除錯端點。只要動態維度時用 `EXPLORATION_DYNAMIC_ALL`。
    DynamicExperiment,
}

pub fn exploration_mode(value: Option<&str>) -> Result<ExplorationMode, ConfigError> {
    match value {
        None | Some("legacy") => Ok(ExplorationMode::Legacy),
        Some("shadow") => Ok(ExplorationMode::Shadow),
        Some("dynamic-experiment") => Ok(ExplorationMode::DynamicExperiment),
        Some("local-active") => {
            tracing::warn!("EXPLORATION_MODE=local-active was renamed to dynamic-experiment");
            Ok(ExplorationMode::DynamicExperiment)
        }
        Some(_) => Err(ConfigError(
            "EXPLORATION_MODE must be legacy, shadow or dynamic-experiment".into(),
        )),
    }
}

/// `EXPLORATION_STRATEGY_MODE` 的解析結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyMode {
    Disabled,
    Semantic,
    Ab { semantic_percent: u8 },
}

pub fn strategy_mode(
    mode: Option<&str>,
    semantic_percent: Option<&str>,
    dynamic_experiment: bool,
) -> Result<StrategyMode, ConfigError> {
    let parsed = match mode {
        None | Some("disabled") => StrategyMode::Disabled,
        Some("semantic") => StrategyMode::Semantic,
        Some("ab") => StrategyMode::Ab {
            semantic_percent: match semantic_percent {
                None => 50,
                Some(raw) => raw
                    .parse()
                    .ok()
                    .filter(|p| (1..=99).contains(p))
                    .ok_or_else(|| {
                        ConfigError(
                            "EXPLORATION_STRATEGY_AB_SEMANTIC_PERCENT must be an integer from 1 to 99"
                                .into(),
                        )
                    })?,
            },
        },
        Some(_) => {
            return Err(ConfigError(
                "EXPLORATION_STRATEGY_MODE must be disabled, semantic or ab".into(),
            ));
        }
    };
    if semantic_percent.is_some() && !matches!(parsed, StrategyMode::Ab { .. }) {
        return Err(ConfigError(
            "EXPLORATION_STRATEGY_AB_SEMANTIC_PERCENT only applies to EXPLORATION_STRATEGY_MODE=ab"
                .into(),
        ));
    }
    match parsed {
        StrategyMode::Semantic if !dynamic_experiment => Err(ConfigError(
            "semantic strategy requires EXPLORATION_MODE=dynamic-experiment; Q control is not enabled".into(),
        )),
        StrategyMode::Ab { .. } if !dynamic_experiment => Err(ConfigError(
            "EXPLORATION_STRATEGY_MODE=ab requires EXPLORATION_MODE=dynamic-experiment".into(),
        )),
        mode => Ok(mode),
    }
}

/// 研究參數（軸不設上限、驗證過的證據更新）只給自主模式的對話：本機 dynamic-experiment，
/// 或 staging 列出的動態教室（2026-12-09 需求方同意）。不能同時開 shadow。
pub fn research_parameters_allowed(
    dynamic_experiment: bool,
    shadow: bool,
    classrooms_listed: bool,
) -> bool {
    dynamic_experiment || (classrooms_listed && !shadow)
}

/// `EXPLORATION_ACTIVE_CLASSROOMS`：逗號分隔的教室 UUID，空白與空項目略過。
pub fn parse_classroom_list(raw: &str) -> Result<Vec<uuid::Uuid>, ConfigError> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse().map_err(|_| {
                ConfigError("EXPLORATION_ACTIVE_CLASSROOMS must list classroom UUIDs".into())
            })
        })
        .collect()
}

/// Local autonomous experiment cannot be enabled in release builds or on public listeners/origins.
/// dynamic-experiment 預設只准本機 debug build。`staging_unlock`（`EXPLORATION_STAGING_UNLOCK=true`）解除這個限制，
/// 讓 staging 的 release build 也能開 #910 全部功能（2026-12-09 需求方決定）；正式環境不設定。
pub fn validate_local_exploration(
    enabled: bool,
    staging_unlock: bool,
    listen: &str,
    origin: &str,
) -> Result<(), ConfigError> {
    let local_listener = listen
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.ip().is_loopback());
    let local_origin = reqwest::Url::parse(origin)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "[::1]" || h == "::1");
    if enabled && !staging_unlock && (!cfg!(debug_assertions) || !local_listener || !local_origin) {
        return Err(ConfigError(
            "dynamic-experiment requires a debug build, loopback LISTEN_ADDR and localhost APP_BASE_URL \
             (or EXPLORATION_STAGING_UNLOCK=true on staging)"
                .into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exploration_mode_accepts_the_name_used_before_the_rename() {
        for (value, expected) in [
            (None, ExplorationMode::Legacy),
            (Some("legacy"), ExplorationMode::Legacy),
            (Some("shadow"), ExplorationMode::Shadow),
            (
                Some("dynamic-experiment"),
                ExplorationMode::DynamicExperiment,
            ),
            (Some("local-active"), ExplorationMode::DynamicExperiment),
        ] {
            assert_eq!(exploration_mode(value).unwrap(), expected, "{value:?}");
        }
        for unknown in ["", "dynamic", "local_active"] {
            assert!(exploration_mode(Some(unknown)).is_err(), "{unknown}");
        }
    }

    #[test]
    fn staging_unlock_lets_the_dynamic_experiment_run_on_a_public_host() {
        let (listen, origin) = ("0.0.0.0:3000", "https://staging.example.test");
        assert!(validate_local_exploration(true, false, listen, origin).is_err());
        assert!(validate_local_exploration(true, true, listen, origin).is_ok());
        assert!(
            validate_local_exploration(false, false, listen, origin).is_ok(),
            "legacy needs no unlock"
        );
    }

    #[test]
    fn research_parameters_only_reach_autonomous_conversations() {
        assert!(
            research_parameters_allowed(true, false, false),
            "dynamic-experiment"
        );
        assert!(
            research_parameters_allowed(false, false, true),
            "staging dynamic classrooms"
        );
        assert!(!research_parameters_allowed(false, false, false), "legacy");
        assert!(!research_parameters_allowed(false, true, false), "shadow");
        assert!(
            !research_parameters_allowed(false, true, true),
            "shadow conversations in other classrooms would get them too"
        );
    }

    #[test]
    fn dynamic_all_cannot_run_with_shadow_mode() {
        assert!(validate_dynamic_all(true, false).is_ok());
        assert!(validate_dynamic_all(false, true).is_ok());
        assert!(validate_dynamic_all(false, false).is_ok());
        assert!(validate_dynamic_all(true, true).is_err());
    }

    #[test]
    fn api_limits_come_from_the_environment_and_reject_zero() {
        const CHILD: &str = "SOCRATES_API_LIMITS_TEST_CHILD";
        const NAMES: [&str; 5] = [
            "API_RATE_IP_BURST",
            "API_RATE_IP_PER_SECOND",
            "API_RATE_USER_BURST",
            "API_RATE_USER_PER_SECOND",
            "API_MAX_CONCURRENT",
        ];
        match env::var(CHILD).as_deref() {
            Ok("values") => {
                let limits = api_limits().unwrap();
                assert_eq!(
                    limits,
                    crate::api_limit::ApiLimits {
                        ip_burst: 1,
                        ip_per_second: 2,
                        user_burst: 3,
                        user_per_second: 4,
                        max_concurrent: 5,
                    }
                );
                return;
            }
            Ok("zero") => {
                assert!(api_limits().is_err());
                return;
            }
            _ => {}
        }
        let run = |mode: &str, vars: Vec<(&str, String)>| {
            let status = std::process::Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "config::tests::api_limits_come_from_the_environment_and_reject_zero",
                ])
                .env_clear()
                .env(CHILD, mode)
                .envs(vars)
                .status()
                .unwrap();
            assert!(status.success(), "{mode}");
        };
        let numbered = NAMES.iter().zip(1..).map(|(n, v)| (*n, v.to_string()));
        run("values", numbered.collect());
        for name in NAMES {
            run("zero", vec![(name, "0".into())]);
        }
    }

    #[test]
    fn brave_is_optional_even_when_requested() {
        const CHILD: &str = "SOCRATES_BRAVE_CONFIG_TEST_CHILD";
        if env::var_os(CHILD).is_some() {
            let config = Config::from_env().expect("optional Brave key must not fail startup");
            assert_eq!(
                config.brave_book_search_key,
                env::var("EXPECTED_BRAVE_KEY").ok()
            );
            return;
        }
        for (enabled, key, expected) in [
            ("true", None, None),
            ("true", Some(""), None),
            ("true", Some(" \t "), None),
            ("false", Some("synthetic-key"), None),
            ("true", Some(" synthetic-key "), Some("synthetic-key")),
        ] {
            let mut command = std::process::Command::new(env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "config::tests::brave_is_optional_even_when_requested",
                    "--nocapture",
                ])
                .env_clear()
                .env(CHILD, "1")
                .env("APP_BASE_URL", "http://localhost:5173")
                .env(
                    "DATABASE_URL",
                    "postgres://synthetic:synthetic@localhost/synthetic",
                )
                .env("GOOGLE_CLIENT_ID", "synthetic-client")
                .env("GOOGLE_CLIENT_SECRET", "synthetic-secret")
                .env("OPENAI_MODEL", "synthetic-model")
                .env("BOOK_RECOMMENDATION_WEB_VERIFICATION", enabled);
            if let Some(key) = key {
                command.env("BRAVE_SEARCH_API_KEY", key);
            }
            if let Some(expected) = expected {
                command.env("EXPECTED_BRAVE_KEY", expected);
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "isolated configuration check failed: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    fn temp_file(name: &str, content: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("socrates-keys-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".apikeylist");
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn keys_merge_env_and_file_without_duplicates() {
        let f = temp_file("merge", "# keys\nk2\nk3\n");
        let keys = gather_keys("k1, k2 ,", &[f], false).unwrap();
        assert_eq!(keys, ["k1", "k2", "k3"]);
    }

    #[test]
    fn missing_default_file_is_fine_but_explicit_one_is_required() {
        let missing = PathBuf::from("/nonexistent/.apikeylist");
        assert_eq!(
            gather_keys("k1", std::slice::from_ref(&missing), false).unwrap(),
            ["k1"]
        );
        assert!(gather_keys("k1", &[missing], true).is_err());
    }

    #[test]
    fn first_existing_candidate_wins() {
        let f = temp_file("first", "from-file\n");
        let keys = gather_keys("", &[PathBuf::from("/nonexistent/x"), f], false).unwrap();
        assert_eq!(keys, ["from-file"]);
    }

    #[test]
    fn unreadable_key_file_error_does_not_leak_contents() {
        let err = gather_keys("", &[env::temp_dir()], true).unwrap_err();
        assert!(err.to_string().contains("cannot read"));
    }

    #[test]
    fn retired_key_variables_are_reported_when_set() {
        let set = |name: &str| matches!(name, "OPENAI_API_KEY" | "OPENAI_API_KEYS_FILE");
        assert_eq!(
            retired_key_variables(set),
            ["OPENAI_API_KEY", "OPENAI_API_KEYS_FILE"]
        );
        assert!(retired_key_variables(|_| false).is_empty());
    }

    #[test]
    fn unreadable_key_file_error_explains_permissions() {
        let err = gather_keys("", &[env::temp_dir()], true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("chmod 644"), "{err}");
    }

    #[test]
    fn turn_settings_are_validated() {
        assert!(validate_turns(15, 20).is_ok());
        assert!(validate_turns(1, 1).is_ok());
        assert!(validate_turns(20, 20).is_ok());
        for (wrap, max) in [(0, 20), (21, 20), (15, 0), (5, 1001), (5, u32::MAX)] {
            assert!(validate_turns(wrap, max).is_err(), "{wrap}/{max}");
        }
    }

    #[test]
    fn google_redirect_url_must_be_on_the_app_host() {
        for (app, redirect) in [
            (
                "https://app.test",
                "https://app.test/api/auth/google/callback",
            ),
            (
                "https://App.Test",
                "https://app.test/prefix/api/auth/google/callback",
            ),
            (
                "http://localhost:5173",
                "http://localhost:3000/api/auth/google/callback",
            ),
        ] {
            assert!(
                validate_google_redirect_url(app, redirect).is_ok(),
                "{app} {redirect}"
            );
        }
        for (app, redirect) in [
            (
                "https://app.test",
                "https://api.app.test/api/auth/google/callback",
            ),
            (
                "http://localhost:3000",
                "http://127.0.0.1:3000/api/auth/google/callback",
            ),
            ("https://app.test", "/api/auth/google/callback"),
        ] {
            assert!(
                validate_google_redirect_url(app, redirect).is_err(),
                "{app} {redirect}"
            );
        }
    }

    #[test]
    fn model_list_is_split_on_commas_trimmed_and_cleaned() {
        assert_eq!(parse_model_list(""), Vec::<String>::new());
        assert_eq!(parse_model_list("  , ,"), Vec::<String>::new());
        assert_eq!(parse_model_list("a"), ["a"]);
        assert_eq!(
            parse_model_list(" google/gemma:free , nvidia/x:free,,a "),
            ["google/gemma:free", "nvidia/x:free", "a"]
        );
    }

    #[test]
    fn database_max_connections_defaults_when_unset_or_blank() {
        for raw in [None, Some(""), Some("  \n")] {
            assert_eq!(
                parse_database_max_connections(raw).unwrap(),
                DEFAULT_DATABASE_MAX_CONNECTIONS
            );
        }
    }

    #[test]
    fn database_max_connections_accepts_the_whole_1_to_100_range() {
        assert_eq!(parse_database_max_connections(Some("1")).unwrap(), 1);
        assert_eq!(parse_database_max_connections(Some(" 25 ")).unwrap(), 25);
        assert_eq!(parse_database_max_connections(Some("100")).unwrap(), 100);
    }

    #[test]
    fn database_max_connections_outside_the_range_or_not_a_whole_number_fails_startup() {
        for raw in ["0", "101", "100000", "-5", "10.5", "10x", "abc"] {
            let error = parse_database_max_connections(Some(raw))
                .unwrap_err()
                .to_string();
            assert!(error.contains("DATABASE_MAX_CONNECTIONS"), "{raw}: {error}");
            assert!(
                error.contains('1') && error.contains("100"),
                "{raw}: {error}"
            );
        }
    }

    #[test]
    fn database_max_connections_uses_the_callers_default_when_unset_or_blank() {
        for raw in [None, Some(""), Some("  ")] {
            assert_eq!(parse_database_max_connections_or(raw, 3).unwrap(), 3);
        }
    }

    #[test]
    fn database_max_connections_explicit_value_beats_the_callers_default() {
        assert_eq!(
            parse_database_max_connections_or(Some("25"), 3).unwrap(),
            25
        );
    }

    #[test]
    fn database_max_connections_invalid_value_fails_even_with_a_custom_default() {
        for raw in ["0", "101", "abc"] {
            assert!(parse_database_max_connections_or(Some(raw), 3).is_err());
        }
    }

    #[test]
    fn primary_admin_is_the_first_entry_in_admin_emails() {
        let emails = parse_admin_emails(" First@Example.com , second@example.com ");
        assert_eq!(
            emails.first().map(String::as_str),
            Some("first@example.com")
        );
        assert!(
            emails
                .first()
                .is_some_and(|p| p.eq_ignore_ascii_case("FIRST@example.com"))
        );
        assert!(
            !emails
                .first()
                .is_some_and(|p| p.eq_ignore_ascii_case("second@example.com"))
        );
        assert!(parse_admin_emails(" , ").is_empty());
    }

    #[test]
    fn google_api_key_resolves_specific_override_or_shared_fallback() {
        for (specific, shared) in [
            (None, None),
            (Some(""), Some("")),
            (Some("  "), Some("\t\n")),
        ] {
            assert_eq!(resolve_google_api_key(specific, shared), None);
        }
        assert_eq!(
            resolve_google_api_key(None, Some("  shared-key  ")).as_deref(),
            Some("shared-key")
        );
        assert_eq!(
            resolve_google_api_key(Some(" specific-key "), None).as_deref(),
            Some("specific-key")
        );
        assert_eq!(
            resolve_google_api_key(Some("specific-key"), Some("shared-key")).as_deref(),
            Some("specific-key")
        );
        assert_eq!(
            resolve_google_api_key(Some("  "), Some("shared-key")).as_deref(),
            Some("shared-key")
        );
    }
}

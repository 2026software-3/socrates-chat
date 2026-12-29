use std::env;

use super::{Config, ConfigError, parse_or, utf8_env};

pub(super) struct ExplorationConfig {
    pub shadow: bool,
    pub dynamic_experiment: bool,
    pub view_enabled: bool,
    pub parameters: crate::dialogue_scoring::Parameters,
    pub strategy: Option<crate::exploration_strategy::Policy>,
    pub strategy_ab: Option<u8>,
    pub active_classrooms: Vec<uuid::Uuid>,
    pub dynamic_all: bool,
    pub ledger_model: Option<String>,
}

impl ExplorationConfig {
    pub(super) fn from_env(listen_addr: &str, app_base_url: &str) -> Result<Self, ConfigError> {
        let exploration_mode = exploration_mode(utf8_env("EXPLORATION_MODE")?.as_deref())?;
        let dynamic_experiment = exploration_mode == ExplorationMode::DynamicExperiment;
        let shadow = exploration_mode == ExplorationMode::Shadow;
        let mode = strategy_mode(
            utf8_env("EXPLORATION_STRATEGY_MODE")?.as_deref(),
            utf8_env("EXPLORATION_STRATEGY_AB_SEMANTIC_PERCENT")?.as_deref(),
            dynamic_experiment,
        )?;
        let strategy = if mode == StrategyMode::Disabled {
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
        let strategy_ab = match mode {
            StrategyMode::Ab { semantic_percent } => Some(semantic_percent),
            _ => None,
        };
        let parameters: crate::dialogue_scoring::Parameters =
            match env::var("EXPLORATION_PARAMETERS_JSON") {
                Ok(raw) => serde_json::from_str(&raw)
                    .map_err(|_| ConfigError("invalid EXPLORATION_PARAMETERS_JSON".into()))?,
                Err(env::VarError::NotPresent) => Default::default(),
                Err(_) => return Err(ConfigError("invalid EXPLORATION_PARAMETERS_JSON".into())),
            };
        parameters
            .validate()
            .map_err(|_| ConfigError("invalid exploration parameters".into()))?;
        let active_classrooms =
            parse_classroom_list(&env::var("EXPLORATION_ACTIVE_CLASSROOMS").unwrap_or_default())?;
        let dynamic_all: bool = parse_or("EXPLORATION_DYNAMIC_ALL", false)?;
        validate_dynamic_all(dynamic_all, shadow)?;
        if (parameters.uncapped_axes
            || parameters.validated_evidence_updates
            || parameters.drill_limit.is_some()
            || parameters.ambiguous_limit.is_some()
            || parameters.settle_answered
            || parameters.faithful_closing
            || parameters.novelty_tau.is_some()
            || parameters.guidance)
            && !research_parameters_allowed(
                dynamic_experiment,
                shadow,
                !active_classrooms.is_empty() || dynamic_all,
            )
        {
            return Err(ConfigError(
                "uncapped axes, validated evidence updates, drill_limit, ambiguous_limit, settle_answered, \
                 faithful_closing, novelty_tau and guidance require dynamic-experiment exploration, \
                 or EXPLORATION_ACTIVE_CLASSROOMS / EXPLORATION_DYNAMIC_ALL without shadow mode"
                    .into(),
            ));
        }
        validate_local_exploration(
            dynamic_experiment,
            parse_or("EXPLORATION_STAGING_UNLOCK", false)?,
            listen_addr,
            app_base_url,
        )?;
        let view_enabled = dynamic_experiment
            || dynamic_all
            || !active_classrooms.is_empty()
            || parse_or("EXPLORATION_VIEW_ENABLED", false)?;
        Ok(Self {
            shadow,
            dynamic_experiment,
            view_enabled,
            parameters,
            strategy,
            strategy_ab,
            active_classrooms,
            dynamic_all,
            ledger_model: env::var("EXPLORATION_LEDGER_MODEL")
                .ok()
                .map(|model| model.trim().to_owned())
                .filter(|model| !model.is_empty()),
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

//! 所有「為教室內對話內容所做的 AI 呼叫」都先經 `AppState::ai_for_conversation(教室, 對話)`，由這一個函式決定用誰的 key：
//! - 沒有教室（個人練習與全域操作）→ 系統 AI 設定（`system_route`）。
//! - 「過渡中」的教室（NTNU 上線前已存在、教師還沒設定）→ 系統 key，行為不變。
//! - 其他教室 → 只用該教室建立者在該供應商的 key，以教室設定的模型呼叫；**絕不退回系統 key，也絕不用別人的 key**。
//!   建立者帳號停用、不再是教師、沒設定模型、沒有可用 key 時，回 `Failure::ClassroomUnavailable`
//!   （學生看到「教室的 AI 服務暫時無法使用，請聯絡教師」）；復原或重新授予教師身分後自動恢復。

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicI16, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use chrono::Utc;
use futures_util::{StreamExt, stream};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    ai::genai_provider::{AiTarget, GenaiClient, GenaiProvider, adapter_supports_structured_chat},
    ai::pii::MaskingAi,
    ai::providers::{self, Provider},
    ai::{
        AiChunk, AiError, AiProvider, AiRequest, AiStream, ReplySchema, StructuredCompletion,
        StructuredRequest, SystemAiUnavailable,
    },
    classrooms::ai_store::ModelRef,
    observability::diagnostics::Failure,
    off_topic::{self, Method},
    system_ai::key_store,
    teacher_keys::store::{self as keys, KeyStatus, UsableKey},
    teacher_keys::usage,
};

pub const COOLDOWN_RATE_LIMITED: Duration = Duration::from_secs(60);
pub const COOLDOWN_QUOTA: Duration = Duration::from_secs(600);
pub const COOLDOWN_INVALID: Duration = Duration::from_secs(600);
/// 對話換用備援後，後續回合留在備援多久才重新試主模型（同場不來回換模型，也不每回合都先打一次剛失敗的主模型）。
pub const FALLBACK_STICKY: Duration = COOLDOWN_QUOTA;
/// 供應商的 `Retry-After` 最多採信這麼久，避免一個異常值讓 key 長期停用。
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);

pub(crate) struct Route {
    pub ai: Arc<dyn AiProvider>,
    pub model: String,
}

fn unavailable(scope: impl Into<Option<Uuid>>, reason: &'static str) -> AiError {
    let classroom = scope.into();
    tracing::warn!(?classroom, reason, "classroom AI unavailable");
    AiError::classified(Failure::ClassroomUnavailable)
}

fn client() -> Result<&'static GenaiClient, AiError> {
    static CLIENT: OnceLock<GenaiClient> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let created = GenaiClient::new()?;
    Ok(CLIENT.get_or_init(|| created))
}

impl AppState {
    /// 這次呼叫該用哪個 AI。`classroom` 是對話所屬的教室（個人練習與全域操作傳 `None`）；
    /// `conversation` 讓路由依對話目前用到的備援位置開始，換用備援後記回對話（同場持續用備援，F-40.6）。
    pub(crate) async fn ai_for_conversation(
        &self,
        classroom: Option<Uuid>,
        conversation: Option<Uuid>,
    ) -> Result<Route, AiError> {
        self.conversation_route(classroom, conversation, None).await
    }

    /// 帳本背景重記用的 AI：同一間教室、同一位教師的 key，可以改用較小的模型
    /// （`Config::exploration_ledger_model`；沒設定就和回覆相同）。沒有教室或過渡中的教室沿用系統 AI。
    /// 有自己的模型時不帶對話，它失敗換用備援才不會讓學生的對話也跟著換模型。
    pub(crate) async fn ai_for_ledger(
        &self,
        classroom: Option<Uuid>,
        conversation: Uuid,
    ) -> Result<Route, AiError> {
        let model = self.config.exploration_ledger_model.as_deref();
        let conversation = model.is_none().then_some(conversation);
        self.conversation_route(classroom, conversation, model)
            .await
    }

    async fn conversation_route(
        &self,
        classroom: Option<Uuid>,
        conversation: Option<Uuid>,
        primary_override: Option<&str>,
    ) -> Result<Route, AiError> {
        let Some(classroom) = classroom.filter(|_| self.config.classroom_ai_routing) else {
            return Ok(self.system_route().await);
        };
        #[derive(sqlx::FromRow)]
        struct ClassroomRouteRow {
            owner: Uuid,
            transitional: bool,
            disabled: bool,
            is_teacher: bool,
            primary_provider: Option<String>,
            primary_model: Option<String>,
            fallback_providers: Vec<String>,
            fallback_models: Vec<String>,
            start_position: i16,
        }
        // 單一 SQL 查詢一次取回教室權限、主/備援模型與對話備援黏著位置（1 條連線、1 次往返，
        // 過渡或未設定模型時不掃描備援與對話表），避免低連線池上限下多連線展開放大排隊。
        let row: Option<ClassroomRouteRow> = sqlx::query_as(
            "SELECT c.created_by AS owner,
                    c.ai_transitional AS transitional,
                    u.disabled_at IS NOT NULL AS disabled,
                    EXISTS (SELECT 1 FROM teachers t WHERE t.email = u.email) AS is_teacher,
                    m.provider AS primary_provider,
                    m.model AS primary_model,
                    CASE WHEN NOT c.ai_transitional AND m.provider IS NOT NULL THEN
                        COALESCE(
                            (SELECT array_agg(f.provider ORDER BY f.position)
                               FROM classroom_ai_fallbacks f WHERE f.classroom_id = c.id),
                            '{}'::text[]
                        )
                    ELSE '{}'::text[] END AS fallback_providers,
                    CASE WHEN NOT c.ai_transitional AND m.provider IS NOT NULL THEN
                        COALESCE(
                            (SELECT array_agg(f.model ORDER BY f.position)
                               FROM classroom_ai_fallbacks f WHERE f.classroom_id = c.id),
                            '{}'::text[]
                        )
                    ELSE '{}'::text[] END AS fallback_models,
                    CASE WHEN NOT c.ai_transitional AND m.provider IS NOT NULL AND $2::uuid IS NOT NULL THEN
                        COALESCE(
                            (SELECT CASE WHEN conv.ai_fallback_at > now() - make_interval(secs => $3)
                                         THEN conv.ai_fallback_position ELSE 0::smallint END
                               FROM conversations conv WHERE conv.id = $2),
                            0::smallint
                        )
                    ELSE 0::smallint END AS start_position
               FROM classrooms c
               JOIN users u ON u.id = c.created_by
               LEFT JOIN classroom_ai_models m ON m.classroom_id = c.id
              WHERE c.id = $1",
        )
        .bind(classroom)
        .bind(conversation)
        .bind(FALLBACK_STICKY.as_secs_f64())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| {
            tracing::error!(class = %crate::error::db_error_class(&e), "classroom AI route lookup failed");
            unavailable(classroom, "lookup_failed")
        })?;
        let Some(row) = row else {
            return Err(unavailable(classroom, "classroom_not_found"));
        };
        if row.transitional {
            return Ok(self.system_route().await);
        }
        if row.disabled {
            return Err(unavailable(classroom, "owner_disabled"));
        }
        if !row.is_teacher {
            return Err(unavailable(classroom, "owner_not_teacher"));
        }
        let owner = row.owner;
        let cipher = self
            .config
            .teacher_key_cipher
            .as_deref()
            .ok_or_else(|| unavailable(classroom, "key_encryption_not_configured"))?;
        let (Some(primary_provider), Some(primary_model)) =
            (row.primary_provider, row.primary_model)
        else {
            return Err(unavailable(classroom, "model_not_configured"));
        };
        // 同一場對話已換用備援就從那個位置開始，不跳回主模型
        // 但只黏 `FALLBACK_STICKY`：過了就重新從主模型開始，主模型的 key 恢復後對話不會永遠卡在備援。
        let mut models = Vec::with_capacity(1 + row.fallback_providers.len());
        models.push(ModelRef {
            provider: primary_provider,
            model: primary_override.map_or(primary_model, str::to_owned),
        });
        for (provider, model) in row.fallback_providers.into_iter().zip(row.fallback_models) {
            models.push(ModelRef { provider, model });
        }
        // 記下的位置超出目前清單（不應發生，設定變更時會歸零）：從主模型開始，不讓對話卡住
        let start_position = if usize::try_from(row.start_position).is_ok_and(|p| p < models.len())
        {
            row.start_position
        } else {
            0
        };
        let mut provider_ids: Vec<&'static str> = Vec::with_capacity(models.len());
        for (position, m) in models.iter().enumerate() {
            if (position as i16) < start_position {
                continue;
            }
            if let Some(provider) = providers::find(&m.provider)
                && !provider_ids.contains(&provider.id)
            {
                provider_ids.push(provider.id);
            }
        }
        let all_by_provider = keys::keys_for_providers(&self.pool, cipher, owner, &provider_ids)
            .await
            .map_err(|_| unavailable(classroom, "lookup_failed"))?;
        let mut targets = Vec::new();
        let mut any_key = false;
        for (position, m) in models.into_iter().enumerate() {
            let position = position as i16;
            if position < start_position {
                continue;
            }
            let Some(provider) = providers::find(&m.provider) else {
                continue;
            };
            let Some(all) = all_by_provider.get(provider.id) else {
                continue;
            };
            any_key |= !all.is_empty();
            let mut usable: Vec<UsableKey> =
                all.iter().filter(|k| is_eligible(k)).cloned().collect();
            if usable.is_empty() {
                continue;
            }
            let start = self.key_rotation.fetch_add(1, Ordering::Relaxed) % usable.len();
            usable.rotate_left(start);
            targets.push(Target {
                position,
                provider,
                model: m.model,
                keys: usable,
            });
        }
        let first_model = targets
            .first()
            .ok_or_else(|| {
                unavailable(
                    classroom,
                    if any_key {
                        "keys_cooling_down"
                    } else {
                        "no_key_for_provider"
                    },
                )
            })?
            .model
            .clone();
        let routed = Routed {
            pool: self.pool.clone(),
            owner: Owner::Classroom(classroom),
            conversation,
            endpoint: self.route_endpoint.clone(),
            targets,
            client: client()?,
            failed: Mutex::default(),
            settled: AtomicI16::new(0),
        };
        Ok(Route {
            ai: Arc::new(MaskingAi::new(Arc::new(routed))),
            model: first_model,
        })
    }

    /// 離題檢查要依序試的模型與 key。
    ///
    /// - 個人練習：管理者選的主模型與備援，用各供應商的系統 key；`None` 表示用系統 AI 路由。
    /// - 教室：只用教師自己的 key，也只試教師為教室選的供應商（見 `off_topic::classroom_choices`）。
    ///   過渡中的教室、教師不能用或沒有可用的 key 時回 `None`，呼叫端直接放行，**絕不改用系統 key**。
    pub(crate) async fn off_topic_route(
        &self,
        classroom: Option<Uuid>,
        settings: &off_topic::Settings,
    ) -> Option<OffTopicRoute> {
        #[derive(sqlx::FromRow)]
        struct ClassroomRow {
            transitional: bool,
            owner: Option<Uuid>,
            provider: Option<String>,
            model: Option<String>,
            fallback_providers: Vec<String>,
            fallback_models: Vec<String>,
        }
        if !self.config.classroom_ai_routing {
            return None;
        }
        let cipher = self.config.teacher_key_cipher.as_deref()?;
        let mut choices = off_topic::model_choices(&self.pool).await.ok()?;
        let mut teacher = None;
        if let Some(classroom) = classroom {
            let row: ClassroomRow = sqlx::query_as(
                "SELECT c.ai_transitional AS transitional,
                        CASE WHEN u.disabled_at IS NULL
                              AND EXISTS (SELECT 1 FROM teachers t WHERE t.email = u.email)
                             THEN u.id END AS owner,
                        m.provider, m.model,
                        ARRAY(SELECT f.provider FROM classroom_ai_fallbacks f
                               WHERE f.classroom_id = c.id ORDER BY f.position) AS fallback_providers,
                        ARRAY(SELECT f.model FROM classroom_ai_fallbacks f
                               WHERE f.classroom_id = c.id ORDER BY f.position) AS fallback_models
                   FROM classrooms c
                   JOIN users u ON u.id = c.created_by
                   LEFT JOIN classroom_ai_models m ON m.classroom_id = c.id
                  WHERE c.id = $1",
            )
            .bind(classroom)
            .fetch_optional(&self.pool)
            .await
            .ok()??;
            if row.transitional {
                return None;
            }
            let primary = ModelRef {
                provider: row.provider?,
                model: row.model?,
            };
            let fallbacks = row
                .fallback_providers
                .into_iter()
                .zip(row.fallback_models)
                .map(|(provider, model)| ModelRef { provider, model })
                .collect();
            choices = off_topic::classroom_choices(choices, primary, fallbacks, settings);
            teacher = Some((classroom, row.owner?));
        }
        let providers: Vec<&str> = choices.iter().map(|c| c.provider.as_str()).collect();
        let (keys, owner) = match teacher {
            Some((classroom, owner)) => (
                keys::keys_for_providers(&self.pool, cipher, owner, &providers).await,
                Owner::Classroom(classroom),
            ),
            None => (
                key_store::keys_for_providers(&self.pool, cipher, &providers).await,
                Owner::System(SystemAiUnavailable::new(&self.config.openai_model)),
            ),
        };
        let keys = keys.ok()?;
        let mut targets = Vec::new();
        let mut methods = Vec::new();
        for (position, choice) in (0_i16..).zip(choices) {
            let (Some(provider), Some(all)) = (
                providers::find(&choice.provider),
                keys.get(choice.provider.as_str()),
            ) else {
                continue;
            };
            let usable: Vec<UsableKey> = all.iter().filter(|k| is_eligible(k)).cloned().collect();
            if usable.is_empty() {
                continue;
            }
            targets.push(Target {
                position,
                provider,
                model: choice.model,
                keys: usable,
            });
            methods.push(choice.method);
        }
        if targets.is_empty() {
            return None;
        }
        Some(OffTopicRoute {
            routed: Routed {
                pool: self.pool.clone(),
                owner,
                conversation: None,
                endpoint: self.route_endpoint.clone(),
                targets,
                client: client().ok()?,
                failed: Mutex::default(),
                settled: AtomicI16::new(0),
            },
            methods,
        })
    }

    pub(crate) async fn system_route(&self) -> Route {
        match self.configured_system_route().await {
            Some(route) => route,
            None => Route {
                ai: self.ai.clone(),
                model: self.config.openai_model.clone(),
            },
        }
    }

    async fn configured_system_route(&self) -> Option<Route> {
        if !self.config.classroom_ai_routing {
            return None;
        }
        let cipher = self.config.teacher_key_cipher.as_deref()?;
        let (primary, fallbacks) = key_store::get_route_settings(&self.pool).await.ok()??;
        let mut models = Vec::with_capacity(1 + fallbacks.len());
        models.push(primary);
        models.extend(fallbacks);
        let mut provider_ids: Vec<&'static str> = Vec::with_capacity(models.len());
        for m in &models {
            if let Some(provider) = providers::find(&m.provider)
                && !provider_ids.contains(&provider.id)
            {
                provider_ids.push(provider.id);
            }
        }
        let all_by_provider = key_store::keys_for_providers(&self.pool, cipher, &provider_ids)
            .await
            .ok()?;
        let mut targets = Vec::new();
        for (position, m) in models.into_iter().enumerate() {
            let Some(provider) = providers::find(&m.provider) else {
                continue;
            };
            let Some(all) = all_by_provider.get(provider.id) else {
                continue;
            };
            let mut usable: Vec<UsableKey> =
                all.iter().filter(|k| is_eligible(k)).cloned().collect();
            if usable.is_empty() {
                continue;
            }
            let start = self.key_rotation.fetch_add(1, Ordering::Relaxed) % usable.len();
            usable.rotate_left(start);
            targets.push(Target {
                position: i16::try_from(position).unwrap_or(i16::MAX),
                provider,
                model: m.model,
                keys: usable,
            });
        }
        let model = targets.first()?.model.clone();
        let routed = Routed {
            pool: self.pool.clone(),
            owner: Owner::System(SystemAiUnavailable::new(&self.config.openai_model)),
            conversation: None,
            endpoint: self.route_endpoint.clone(),
            targets,
            client: client().ok()?,
            failed: Mutex::default(),
            settled: AtomicI16::new(0),
        };
        Some(Route {
            ai: Arc::new(MaskingAi::new(Arc::new(routed))),
            model,
        })
    }
}

/// 離題檢查依序要試的模型（見 `AppState::off_topic_route`）。
///
/// 與教學對話的路由不同：逾時與任何錯誤都換下一個，而且不改動 key 的狀態，
/// 判斷模型被限流或沒有權限時，同一把 key 仍可用在教學對話。
pub(crate) struct OffTopicRoute {
    routed: Routed,
    /// 與 `routed.targets` 一一對應
    methods: Vec<Method>,
}

impl OffTopicRoute {
    /// 回傳第一個成功的機率與回答的模型；每個模型各有 `limit` 的時間，全部失敗才回錯誤。
    pub(crate) async fn probability(
        &self,
        input: &off_topic::Input,
        limit: Duration,
    ) -> Result<(f64, String), AiError> {
        let mut result = Err(AiError::classified(Failure::ClassroomUnavailable));
        for (target, method) in self.routed.targets.iter().zip(&self.methods) {
            result = off_topic::within(limit, self.ask(target, *method, input)).await;
            match &result {
                Ok(_) => break,
                Err(e) => tracing::warn!(
                    classroom = ?self.routed.classroom(),
                    provider = target.provider.id,
                    model = %target.model,
                    position = target.position,
                    class = e.class.code(),
                    "off-topic model failed"
                ),
            }
        }
        result
    }

    /// 這個模型的 key 失效、額度用盡或被限流時換同一家的下一把。
    async fn ask(
        &self,
        target: &Target,
        method: Method,
        input: &off_topic::Input,
    ) -> Result<(f64, String), AiError> {
        let mut result = Err(AiError::classified(Failure::ClassroomUnavailable));
        for key in &target.keys {
            result = match method {
                Method::Decisions => self.decide(target, key, input).await,
                Method::Json => {
                    let gp = self.routed.provider_for(target, key);
                    let _guard = self.routed.guard(target, key, &gp);
                    off_topic::ask_json(&MaskingAi::new(gp), input).await
                }
            };
            if !matches!(&result, Err(e) if failover_status(e).is_some()) {
                break;
            }
        }
        result
    }

    async fn decide(
        &self,
        target: &Target,
        key: &UsableKey,
        input: &off_topic::Input,
    ) -> Result<(f64, String), AiError> {
        let (pool, provider, model) = (&self.routed.pool, target.provider.id, &target.model);
        let endpoint = self.routed.endpoint.as_deref();
        let result = off_topic::decisions::probability(
            provider,
            endpoint.unwrap_or(target.provider.endpoint),
            key.secret(),
            model,
            input.clone(),
        )
        .await;
        let tokens = result.as_ref().ok().and_then(|(_, tokens)| *tokens);
        let recorded = match self.routed.classroom() {
            Some(classroom) => {
                usage::record(pool, key.id, classroom, provider, model, tokens).await
            }
            None => key_store::record_usage(pool, key.id, provider, model, tokens).await,
        };
        if let Err(e) = recorded {
            usage::log_record_failure(&e);
        }
        result.map(|(probability, _)| (probability, model.clone()))
    }
}

pub(crate) fn is_eligible(key: &UsableKey) -> bool {
    let cooldown = match key.status {
        KeyStatus::Ok => return true,
        KeyStatus::RateLimited => key
            .retry_after
            .map_or(COOLDOWN_RATE_LIMITED, |d| d.min(MAX_RETRY_AFTER))
            .max(COOLDOWN_RATE_LIMITED),
        KeyStatus::QuotaExhausted => COOLDOWN_QUOTA,
        KeyStatus::Invalid => COOLDOWN_INVALID,
    };
    match key.status_at {
        Some(at) => (Utc::now() - at)
            .to_std()
            .map(|d| d >= cooldown)
            .unwrap_or(false),
        None => true,
    }
}

fn failover_status(error: &AiError) -> Option<KeyStatus> {
    match error.class {
        Failure::InvalidKey => Some(KeyStatus::Invalid),
        Failure::QuotaExceeded => Some(KeyStatus::QuotaExhausted),
        Failure::RateLimited => Some(KeyStatus::RateLimited),
        _ => None,
    }
}

struct Target {
    /// 0 是主模型，1–3 是備援
    position: i16,
    provider: &'static Provider,
    model: String,
    keys: Vec<UsableKey>,
}

enum Owner {
    Classroom(Uuid),
    System(SystemAiUnavailable),
}

struct Routed {
    pool: PgPool,
    owner: Owner,
    conversation: Option<Uuid>,
    /// 測試用：把所有供應商端點換成假服務
    endpoint: Option<String>,
    targets: Vec<Target>,
    client: &'static GenaiClient,
    /// 這次解析中已確定不能用的 key；同一次回覆的重試不再打擾它們
    failed: Mutex<HashSet<Uuid>>,
    /// 已成功換用的備援位置；之後的呼叫從這裡開始
    settled: AtomicI16,
}

impl Routed {
    fn classroom(&self) -> Option<Uuid> {
        match self.owner {
            Owner::Classroom(classroom) => Some(classroom),
            Owner::System(_) => None,
        }
    }

    fn all_keys_failed(&self) -> AiError {
        match &self.owner {
            Owner::Classroom(classroom) => unavailable(*classroom, "all_keys_failed"),
            Owner::System(unavailable) => unavailable.error(),
        }
    }

    fn provider_for(&self, target: &Target, key: &UsableKey) -> Arc<GenaiProvider> {
        Arc::new(
            self.client.provider(AiTarget::new(
                target.provider.adapter,
                self.endpoint
                    .clone()
                    .unwrap_or_else(|| target.provider.endpoint.to_owned()),
                target.model.clone(),
                key.secret(),
            )),
        )
    }

    fn guard(&self, target: &Target, key: &UsableKey, gp: &Arc<GenaiProvider>) -> UsageGuard {
        UsageGuard {
            pool: self.pool.clone(),
            key_id: key.id,
            classroom: self.classroom(),
            provider: target.provider.id,
            model: target.model.clone(),
            gp: gp.clone(),
        }
    }

    fn skip(&self, target: &Target, key: Option<&UsableKey>) -> bool {
        target.position < self.settled.load(Ordering::Relaxed)
            || key.is_some_and(|k| self.failed.lock().is_ok_and(|f| f.contains(&k.id)))
    }

    /// 記錄這把 key 的狀態（含供應商要求的等待時間）。只寫到同一把 key 上，
    /// 呼叫期間教師更換了 key 時不覆寫新 key 的狀態。失敗的 key 在這次解析中不再試；
    /// 恢復成 `Ok` 的 key 照常可用（之後的重試仍可用它）。
    async fn mark(&self, key: &UsableKey, status: KeyStatus, retry_after: Option<Duration>) {
        if status != KeyStatus::Ok
            && let Ok(mut failed) = self.failed.lock()
        {
            failed.insert(key.id);
        }
        let recorded = if self.classroom().is_some() {
            keys::set_status_after(&self.pool, key, status, retry_after).await
        } else {
            key_store::set_status_after(&self.pool, key, status, retry_after).await
        };
        if let Err(e) = recorded {
            tracing::warn!(class = %crate::error::db_error_class(&e), "failed to record key status");
        }
    }

    /// 這把 key 因失效、額度或限流不能用：記在日誌（只有 key 的識別碼與失敗分類），記錄狀態後換下一把。
    async fn fail_over(
        &self,
        target: &Target,
        key: &UsableKey,
        error: &AiError,
        status: KeyStatus,
    ) {
        tracing::warn!(
            classroom = ?self.classroom(),
            key_id = %key.id,
            provider = target.provider.id,
            model = %target.model,
            class = error.class.code(),
            status = status.as_str(),
            // 供應商拒絕的原因（只有狀態碼、秒數、固定代碼與剩餘額度，不含 key 或本文）
            http_status = error.http_status(),
            retry_after_secs = error.retry_after().map(|d| d.as_secs()),
            provider_code = error.provider_code(),
            ratelimit_remaining_requests = error.ratelimit_remaining_requests(),
            ratelimit_remaining_tokens = error.ratelimit_remaining_tokens(),
            "API key failed; trying the next"
        );
        self.mark(key, status, error.retry_after()).await;
    }

    async fn recovered(&self, key: &UsableKey) {
        if key.status != KeyStatus::Ok {
            self.mark(key, KeyStatus::Ok, None).await;
        }
    }

    /// 這個目標成功了：若是備援，記回對話並更新時間，黏著期內同場都從這裡開始；
    /// 若主模型成功，位置歸零，之後回合都從主模型開始。
    async fn settled_on(&self, target: &Target) {
        self.settled.fetch_max(target.position, Ordering::Relaxed);
        let Some(conversation) = self.conversation else {
            return;
        };
        let recorded = if target.position == 0 {
            sqlx::query(
                "UPDATE conversations SET ai_fallback_position = 0, ai_fallback_at = NULL
                  WHERE id = $1 AND (ai_fallback_position <> 0 OR ai_fallback_at IS NOT NULL)",
            )
            .bind(conversation)
            .execute(&self.pool)
            .await
        } else {
            // 黏著期內已經在更後面的備援就不往回退；同一個位置只更新時間；已過期的紀錄直接取代
            sqlx::query(
                "UPDATE conversations SET ai_fallback_position = $2, ai_fallback_at = now()
                  WHERE id = $1
                    AND (ai_fallback_position <= $2 OR ai_fallback_at IS NULL
                         OR ai_fallback_at <= now() - make_interval(secs => $3))",
            )
            .bind(conversation)
            .bind(target.position)
            .bind(FALLBACK_STICKY.as_secs_f64())
            .execute(&self.pool)
            .await
        };
        if let Err(e) = recorded {
            tracing::warn!(class = %crate::error::db_error_class(&e), "failed to record fallback position");
        }
    }
}

/// 一次呼叫結束（含串流中途被丟棄）時記一筆用量；供應商沒回報 token 時只計次數。
struct UsageGuard {
    pool: PgPool,
    key_id: Uuid,
    /// `None` 是系統用途
    classroom: Option<Uuid>,
    provider: &'static str,
    model: String,
    gp: Arc<GenaiProvider>,
}

impl Drop for UsageGuard {
    fn drop(&mut self) {
        let usage = self.gp.last_usage();
        let tokens = match (usage.input, usage.output) {
            (Some(i), Some(o)) => Some((
                i64::try_from(i).unwrap_or(i64::MAX),
                i64::try_from(o).unwrap_or(i64::MAX),
            )),
            _ => None,
        };
        let (pool, key, classroom, provider, model) = (
            self.pool.clone(),
            self.key_id,
            self.classroom,
            self.provider,
            std::mem::take(&mut self.model),
        );
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(crate::observability::telemetry::inherit_trace(async move {
                let recorded = match classroom {
                    Some(classroom) => {
                        usage::record(&pool, key, classroom, provider, &model, tokens).await
                    }
                    None => key_store::record_usage(&pool, key, provider, &model, tokens).await,
                };
                if let Err(e) = recorded {
                    usage::log_record_failure(&e);
                }
            }));
        }
    }
}

impl Routed {
    async fn route_stream(
        &self,
        req: AiRequest,
        schema: Option<ReplySchema>,
    ) -> Result<AiStream, AiError> {
        // 先試主模型的每把 key，全部因限流、額度用盡或失效不能用，才換下一個備援（F-40.6）；
        // 只在尚未送出任何內容時換，其餘錯誤照原樣回給呼叫端。
        for target in &self.targets {
            if self.skip(target, None) {
                continue;
            }
            for key in &target.keys {
                if self.skip(target, Some(key)) {
                    continue;
                }
                let gp = self.provider_for(target, key);
                let guard = self.guard(target, key, &gp);
                let opened = match &schema {
                    Some(schema) => gp.stream_chat_structured(req.clone(), schema.clone()).await,
                    None => gp.stream_chat(req.clone()).await,
                };
                let mut stream = match opened {
                    Ok(s) => s,
                    Err(e) => match failover_status(&e) {
                        Some(status) => {
                            self.fail_over(target, key, &e, status).await;
                            continue;
                        }
                        None => return Err(e),
                    },
                };
                // 串流是惰性的：HTTP 錯誤會是第一個元素。先取第一個元素，才知道這把 key 能不能用。
                match stream.next().await {
                    Some(Err(e)) => match failover_status(&e) {
                        Some(status) => {
                            self.fail_over(target, key, &e, status).await;
                            continue;
                        }
                        None => return Err(e),
                    },
                    Some(Ok(first)) => {
                        self.recovered(key).await;
                        self.settled_on(target).await;
                        let rest = stream::once(async move { Ok(first) }).chain(stream);
                        return Ok(rest
                            .chain(
                                stream::once(async move {
                                    drop(guard);
                                    None
                                })
                                .filter_map(|x: Option<Result<AiChunk, AiError>>| async move { x }),
                            )
                            .boxed());
                    }
                    None => {
                        self.recovered(key).await;
                        self.settled_on(target).await;
                        return Ok(stream::empty().boxed());
                    }
                }
            }
        }
        Err(self.all_keys_failed())
    }
}

#[async_trait]
impl AiProvider for Routed {
    async fn stream_chat(&self, req: AiRequest) -> Result<AiStream, AiError> {
        self.route_stream(req, None).await
    }

    /// 備援模型也算：只要有一個目標不支援，就整條路由都用分隔標記格式，不在換模型時才改格式。
    fn supports_structured_chat(&self) -> bool {
        !self.targets.is_empty()
            && self
                .targets
                .iter()
                .all(|target| adapter_supports_structured_chat(target.provider.adapter))
    }

    async fn stream_chat_structured(
        &self,
        req: AiRequest,
        schema: ReplySchema,
    ) -> Result<AiStream, AiError> {
        self.route_stream(req, Some(schema)).await
    }

    async fn complete_json(&self, req: StructuredRequest) -> Result<StructuredCompletion, AiError> {
        for target in &self.targets {
            if self.skip(target, None) {
                continue;
            }
            for key in &target.keys {
                if self.skip(target, Some(key)) {
                    continue;
                }
                let gp = self.provider_for(target, key);
                let _guard = self.guard(target, key, &gp);
                match gp.complete_json(req.clone()).await {
                    Ok(done) => {
                        self.recovered(key).await;
                        self.settled_on(target).await;
                        return Ok(done);
                    }
                    Err(e) => match failover_status(&e) {
                        Some(status) => self.fail_over(target, key, &e, status).await,
                        None => return Err(e),
                    },
                }
            }
        }
        Err(self.all_keys_failed())
    }
}

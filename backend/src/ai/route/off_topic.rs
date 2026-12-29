//! 離題檢查的路由與備援（見 `AppState::off_topic_route`）。

use std::{
    sync::{Mutex, atomic::AtomicI16},
    time::Duration,
};

use uuid::Uuid;

use super::{
    Owner, Routed, Target, build_targets, client, collect_provider_ids, failover_status,
    load_classroom_route, record_usage,
};
use crate::{
    AppState,
    ai::{AiError, SystemAiUnavailable, pii::MaskingAi},
    observability::diagnostics::Failure,
    off_topic::{self, Method},
    system_ai::key_store,
    teacher_keys::store::{self as keys, UsableKey},
};

impl AppState {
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
        if !self.config.classroom_ai_routing {
            return None;
        }
        let cipher = self.config.teacher_key_cipher.as_deref()?;
        let mut choices = off_topic::model_choices(&self.pool).await.ok()?;
        let mut teacher = None;
        if let Some(classroom) = classroom {
            let row = load_classroom_route(&self.pool, classroom, None)
                .await
                .ok()??;
            if row.transitional || row.disabled || !row.is_teacher {
                return None;
            }
            let owner = row.owner;
            let (primary, fallbacks) = row.into_models()?;
            choices = off_topic::classroom_choices(choices, primary, fallbacks, settings);
            teacher = Some((classroom, owner));
        }
        let provider_ids = collect_provider_ids(choices.iter().map(|c| c.provider.as_str()));
        let (all_keys, owner) = match teacher {
            Some((classroom, owner)) => (
                keys::keys_for_providers(&self.pool, cipher, owner, &provider_ids).await,
                Owner::Classroom(classroom),
            ),
            None => (
                key_store::keys_for_providers(&self.pool, cipher, &provider_ids).await,
                Owner::System(SystemAiUnavailable::new(&self.config.openai_model)),
            ),
        };
        let all_keys = all_keys.ok()?;
        let (targets, methods, _) = build_targets(
            (0_i16..)
                .zip(choices)
                .map(|(pos, c)| (pos, c.provider, c.model, c.method)),
            &all_keys,
            None,
        );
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
        record_usage(
            pool,
            key.id,
            self.routed.classroom(),
            provider,
            model,
            tokens,
        )
        .await;
        result.map(|(probability, _)| (probability, model.clone()))
    }
}

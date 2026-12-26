pub mod key_store;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    ai::providers::{self, KeyCheck},
    ai::usage_api::{self, RangeQuery, UsageReport},
    audit::{self, AuditAction, AuditEntry},
    auth::RequireAdmin,
    classrooms::ai_settings::{Entry, FALLBACK_TARGETS, check_error, entry},
    error::ApiError,
    off_topic,
    system_ai::key_store::{self as store, SystemKey},
    teacher_keys::store::{KeyStatus, UsableKey},
    teacher_keys::{self, KeyTestResult, ModelList, ModelsQuery, NewKey, ReplaceKey},
};

const USAGE_DAYS: i32 = 30;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/system-ai", get(overview))
        .route(
            "/api/admin/system-ai/model",
            put(set_model).delete(clear_model),
        )
        .route("/api/admin/system-ai/models", get(list_models))
        .route(
            "/api/admin/system-ai/off-topic-model",
            put(set_off_topic_model).delete(clear_off_topic_model),
        )
        .route("/api/admin/system-ai/usage", get(usage))
        .route("/api/admin/system-ai/keys", post(add_key))
        .route(
            "/api/admin/system-ai/keys/{id}",
            put(replace_key).delete(delete_key),
        )
        .route("/api/admin/system-ai/keys/{id}/test", post(test_key))
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ModelChoiceItem {
    provider: String,
    provider_name: String,
    model: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ModelSetting {
    provider: String,
    provider_name: String,
    model: String,
    /// 備援模型，依嘗試順序，最多 3 個，可跨供應商
    fallbacks: Vec<ModelChoiceItem>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct OffTopicModelItem {
    provider: String,
    provider_name: String,
    model: String,
    /// 儲存時測得的呼叫方式：`decisions`（決策 API）或 `json`（一般模型的 JSON 輸出）
    method: &'static str,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct OffTopicModel {
    provider: String,
    provider_name: String,
    model: String,
    /// 儲存時測得的呼叫方式：`decisions`（決策 API）或 `json`（一般模型的 JSON 輸出）
    method: &'static str,
    /// 備援模型，依嘗試順序，最多 3 個，可跨供應商
    fallbacks: Vec<OffTopicModelItem>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct SystemKeyItem {
    id: Uuid,
    provider: String,
    provider_name: String,
    /// 遮蔽識別，例如「…abcd」；完整 key 不會再顯示
    mask: String,
    /// `ok`、`invalid`、`rate_limited`、`quota_exhausted`
    status: &'static str,
    status_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    /// 最近 30 天的請求數與 token（供應商沒回報的請求只計在 `unreported_requests_30d`）
    requests_30d: i64,
    input_tokens_30d: i64,
    output_tokens_30d: i64,
    unreported_requests_30d: i64,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Overview {
    /// `database`：系統用途用這裡設定的模型與 key；`host_file`：尚未設定（主機 key 已淘汰，系統用途的 AI 無法使用）
    source: &'static str,
    /// 後端有沒有開教師 key 與路由功能（`CLASSROOM_AI_ROUTING`）；沒開時這裡的設定不會生效
    routing_enabled: bool,
    /// 有沒有設定 key 的加密金鑰（`TEACHER_KEY_ENCRYPTION_KEYS`）；沒有時無法新增 key
    encryption_configured: bool,
    setting: Option<ModelSetting>,
    /// 主機設定的模型（`OPENAI_MODEL`）：`source` 是 `host_file` 時使用它
    host_model: String,
    keys: Vec<SystemKeyItem>,
    /// 離題檢查有沒有啟用（`OFF_TOPIC_DETECTION_ENABLED`）
    off_topic_enabled: bool,
    /// 管理者選的離題檢查模型；沒有設定時用預設
    off_topic_model: Option<OffTopicModel>,
    /// 可選的供應商（管理者不能呼叫教師的供應商名單）
    providers: Vec<teacher_keys::ProviderItem>,
}

fn provider_name(id: &str) -> String {
    crate::books::search_keys::name(id).unwrap_or(id).to_owned()
}

fn off_topic_model(choices: Vec<off_topic::ModelChoice>) -> Option<OffTopicModel> {
    let mut items = choices.into_iter().map(|c| OffTopicModelItem {
        provider_name: provider_name(&c.provider),
        provider: c.provider,
        model: c.model,
        method: c.method.as_str(),
    });
    let primary = items.next()?;
    Some(OffTopicModel {
        provider: primary.provider,
        provider_name: primary.provider_name,
        model: primary.model,
        method: primary.method,
        fallbacks: items.collect(),
    })
}

async fn overview_of(state: &AppState) -> Result<Overview, ApiError> {
    let keys = store::list(&state.pool).await?;
    let usage = store::usage_by_key(&state.pool, USAGE_DAYS).await?;
    let setting = store::get_setting(&state.pool).await?;
    let fallbacks = if setting.is_some() {
        store::get_fallbacks(&state.pool).await?
    } else {
        Vec::new()
    };
    let in_use = state.config.classroom_ai_routing
        && state.config.teacher_key_cipher.is_some()
        && setting.as_ref().is_some_and(|s| {
            std::iter::once(s)
                .chain(&fallbacks)
                .any(|m| keys.iter().any(|k| k.provider == m.provider))
        });
    Ok(Overview {
        source: if in_use { "database" } else { "host_file" },
        routing_enabled: state.config.classroom_ai_routing,
        encryption_configured: state.config.teacher_key_cipher.is_some(),
        setting: setting.map(|s| ModelSetting {
            provider_name: provider_name(&s.provider),
            provider: s.provider,
            model: s.model,
            fallbacks: fallbacks
                .into_iter()
                .map(|f| ModelChoiceItem {
                    provider_name: provider_name(&f.provider),
                    provider: f.provider,
                    model: f.model,
                })
                .collect(),
        }),
        host_model: state.config.openai_model.clone(),
        off_topic_enabled: state.config.off_topic.is_some(),
        off_topic_model: off_topic_model(off_topic::model_choices(&state.pool).await?),
        keys: keys.into_iter().map(|k| item(k, &usage)).collect(),
        providers: providers::providers()
            .iter()
            .map(|p| teacher_keys::ProviderItem {
                id: p.id,
                name: p.name,
            })
            .collect(),
    })
}

fn item(k: SystemKey, usage: &[(Uuid, i64, i64, i64, i64)]) -> SystemKeyItem {
    let (requests, input, output, unreported) = usage
        .iter()
        .find(|u| u.0 == k.id)
        .map_or((0, 0, 0, 0), |u| (u.1, u.2, u.3, u.4));
    SystemKeyItem {
        provider_name: provider_name(&k.provider),
        id: k.id,
        provider: k.provider,
        mask: k.mask,
        status: k.status.0.as_str(),
        status_at: k.status_at,
        created_at: k.created_at,
        requests_30d: requests,
        input_tokens_30d: input,
        output_tokens_30d: output,
        unreported_requests_30d: unreported,
    }
}

#[utoipa::path(
    get,
    path = "/api/admin/system-ai",
    tag = "admin",
    summary = "系統 AI 設定：模型、key 狀態與近 30 天用量",
    responses((status = 200, body = Overview), crate::error::CommonErrors)
)]
pub(crate) async fn overview(
    RequireAdmin(_): RequireAdmin,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, ApiError> {
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(overview_of(&state).await?),
    ))
}

/// 系統用途的 AI 用量：依（供應商、模型）細分的請求次數與 token（各系統 key 加總），格式同教師的用量。
/// 不計金額；供應商沒回報 token 的請求只標示未回報。刪除 key 時該 key 的用量一併刪除。
#[utoipa::path(
    get,
    path = "/api/admin/system-ai/usage",
    tag = "admin",
    summary = "系統用途的 AI 用量",
    params(("range" = Option<String>, Query, description = "today、7d（預設）、30d、all")),
    responses((status = 200, body = UsageReport), (status = 400, description = "invalid_range", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn usage(
    RequireAdmin(_): RequireAdmin,
    State(state): State<AppState>,
    Query(q): Query<RangeQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let (range, name) = usage_api::parse_range(&q)?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(usage_api::report(
            name,
            store::usage_by_model(&state.pool, range).await?,
        )),
    ))
}

/// 用系統 key 向供應商取模型清單，給系統模型欄位當輸入建議（不是白名單，儲存時仍會驗證）。
/// 取不到時回 200 與 `status`（`no_key`／`unavailable`），前端退回手動輸入；不改動 key 狀態。
#[utoipa::path(
    get,
    path = "/api/admin/system-ai/models",
    tag = "admin",
    summary = "供應商的模型清單（系統 key，輸入建議）",
    params(ModelsQuery),
    responses(
        (status = 200, body = ModelList),
        (status = 400, description = "不支援的供應商（invalid_provider）"),
        (status = 429, description = "太頻繁（model_list_rate_limited）"),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn list_models(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Query(query): Query<ModelsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let provider = providers::find(&query.provider).ok_or(ApiError::bad_request(
        "invalid_provider",
        "不支援這個供應商",
    ))?;
    let cipher = teacher_keys::cipher(&state)?;
    if state.model_list_limit.try_acquire(cu.user.id).is_none() {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "model_list_rate_limited",
            "操作太頻繁，請稍後再試",
        ));
    }
    let keys = store::keys_for(&state.pool, cipher, provider.id).await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(teacher_keys::model_list_for(&state, provider, &keys).await),
    ))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FallbackBody {
    #[schema(example = "deepseek")]
    provider: String,
    #[schema(example = "deepseek-chat", max_length = 200)]
    model: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelBody {
    #[schema(example = "openai")]
    provider: String,
    #[schema(example = "gpt-4o-mini", max_length = 200)]
    model: String,
    /// 備援模型，依嘗試順序，最多 3 個，可跨供應商；整組取代，不給就是沒有備援
    #[serde(default)]
    fallbacks: Vec<FallbackBody>,
}

/// 檢查主模型與備援的格式、找出各供應商的一把系統 key，並計入這位管理者的驗證次數。
async fn entries_to_verify(
    state: &AppState,
    admin: Uuid,
    body: &ModelBody,
) -> Result<Vec<(Entry, UsableKey)>, ApiError> {
    if body.fallbacks.len() > store::MAX_FALLBACKS {
        return Err(ApiError::bad_request(
            "too_many_fallbacks",
            "備援模型最多 3 個",
        ));
    }
    let mut entries = vec![entry("primary", &body.provider, &body.model)?];
    for (i, f) in body.fallbacks.iter().enumerate() {
        entries.push(entry(FALLBACK_TARGETS[i], &f.provider, &f.model)?);
    }
    let cipher = teacher_keys::cipher(state)?;
    let mut checks = Vec::new();
    for e in entries {
        let keys = store::keys_for(&state.pool, cipher, e.provider.id).await?;
        let key = keys.into_iter().next().ok_or(
            ApiError::bad_request(
                "no_key_for_provider",
                "還沒有這個供應商的系統 key，請先新增",
            )
            .with_target(e.target),
        )?;
        checks.push((e, key));
    }
    if state.key_test_limit.try_acquire(admin).is_none() {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "key_test_rate_limited",
            "驗證太頻繁，請稍後再試",
        ));
    }
    Ok(checks)
}

/// 設定系統用途的主模型與備援（整組取代）。儲存前對主模型與每個備援，各用該供應商的一把系統 key
/// 送一次最小的串流與 JSON 請求驗證（會產生少量費用），全部通過才儲存；任何一個供應商沒有系統 key 就不能設定。
/// 錯誤帶 `target`（`primary`、`fallback_1`…`fallback_3`）說明是哪一個。
#[utoipa::path(
    put,
    path = "/api/admin/system-ai/model",
    tag = "admin",
    summary = "設定系統用途的主模型與備援（儲存前驗證）",
    request_body = ModelBody,
    responses(
        (status = 200, body = Overview),
        (status = 400, description = "invalid_provider、invalid_model、too_many_fallbacks、no_key_for_provider、model_auth_failed、model_not_found、model_streaming_unsupported、model_structured_output_unsupported、model_check_failed；錯誤可帶 target（primary、fallback_1…3）"),
        (status = 429, description = "驗證太頻繁（key_test_rate_limited）"),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn set_model(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<ModelBody>,
) -> Result<Json<Overview>, ApiError> {
    let checks = entries_to_verify(&state, cu.user.id, &body).await?;
    let results = futures_util::future::join_all(checks.iter().map(|(e, key)| {
        state
            .model_verifier
            .verify_model(e.provider, &e.model, key.secret())
    }))
    .await;
    for ((e, _), result) in checks.iter().zip(results) {
        result.map_err(|reason| check_error(reason, e.target))?;
    }
    let primary = &checks[0].0;
    let fallbacks: Vec<store::Setting> = checks[1..]
        .iter()
        .map(|(e, _)| store::Setting {
            provider: e.provider.id.to_owned(),
            model: e.model.clone(),
        })
        .collect();
    let mut tx = state.pool.begin().await?;
    store::set_setting(&mut *tx, cu.user.id, primary.provider.id, &primary.model).await?;
    store::set_fallbacks(&mut tx, &fallbacks).await?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::SystemAiModelSet,
            primary.provider.id,
        ),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(overview_of(&state).await?))
}

/// 清除設定：系統用途的 AI 暫時無法使用，直到重新設定。key 保留。
#[utoipa::path(
    delete,
    path = "/api/admin/system-ai/model",
    tag = "admin",
    summary = "清除系統用途的模型設定（key 保留）",
    responses((status = 200, body = Overview), crate::error::CommonErrors)
)]
pub(crate) async fn clear_model(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<Overview>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let previous = store::get_setting(&state.pool).await?;
    if store::clear_setting(&mut tx).await? {
        let target = previous.map_or("system", |s| {
            providers::find(&s.provider).map_or("system", |p| p.id)
        });
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, AuditAction::SystemAiModelCleared, target),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(overview_of(&state).await?))
}

/// 選離題檢查用的主模型與備援（整組取代）；主模型逾時、出錯或限流時依序改用備援，全部失敗才放行。
/// 儲存前對每個模型各用該供應商的一把系統 key 送最小請求驗證（少量費用），全部通過才儲存，
/// 並測出呼叫方式：供應商的決策 API 可用就用它，否則用 JSON 輸出。
/// 個人練習用系統 key；教室只試教師為教室選的供應商（主模型，再來是備援），並用教師自己的 key，絕不用系統 key。
#[utoipa::path(
    put,
    path = "/api/admin/system-ai/off-topic-model",
    tag = "admin",
    summary = "設定離題檢查用的主模型與備援（儲存前驗證）",
    request_body = ModelBody,
    responses(
        (status = 200, body = Overview),
        (status = 400, description = "invalid_provider、invalid_model、too_many_fallbacks、no_key_for_provider、model_auth_failed、model_not_found、model_structured_output_unsupported、model_check_failed；錯誤可帶 target（primary、fallback_1…3）"),
        (status = 429, description = "驗證太頻繁（key_test_rate_limited）"),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn set_off_topic_model(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<ModelBody>,
) -> Result<Json<Overview>, ApiError> {
    let checks = entries_to_verify(&state, cu.user.id, &body).await?;
    let results = futures_util::future::join_all(checks.iter().map(|(e, key)| {
        state
            .model_verifier
            .verify_off_topic_model(e.provider, &e.model, key.secret())
    }))
    .await;
    let mut choices = Vec::with_capacity(checks.len());
    for ((e, _), result) in checks.into_iter().zip(results) {
        choices.push(off_topic::ModelChoice {
            provider: e.provider.id.to_owned(),
            method: result.map_err(|reason| check_error(reason, e.target))?,
            model: e.model,
        });
    }
    let primary = &choices[0];
    let mut tx = state.pool.begin().await?;
    off_topic::set_model_choices(&mut tx, cu.user.id, primary, &choices[1..]).await?;
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::OffTopicModelSet, &primary.provider),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(overview_of(&state).await?))
}

/// 清除主模型與備援，離題檢查改用預設的模型。
#[utoipa::path(
    delete,
    path = "/api/admin/system-ai/off-topic-model",
    tag = "admin",
    summary = "清除離題檢查的模型設定（改用預設）",
    responses((status = 200, body = Overview), crate::error::CommonErrors)
)]
pub(crate) async fn clear_off_topic_model(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<Overview>, ApiError> {
    let mut tx = state.pool.begin().await?;
    if let Some(provider) = off_topic::clear_model_choices(&mut tx).await? {
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, AuditAction::OffTopicModelCleared, &provider),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(overview_of(&state).await?))
}

#[utoipa::path(
    post,
    path = "/api/admin/system-ai/keys",
    tag = "admin",
    summary = "新增系統 key",
    request_body = NewKey,
    responses(
        (status = 201, body = SystemKeyItem),
        (status = 400, description = "供應商不在名單（invalid_provider）或 key 格式不正確（invalid_key）"),
        (status = 409, description = "這把 key 已被系統或某位教師綁定（key_already_exists）"),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn add_key(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<NewKey>,
) -> Result<(StatusCode, Json<SystemKeyItem>), ApiError> {
    let provider = body.provider.as_str();
    if crate::books::search_keys::name(provider).is_none() {
        return Err(ApiError::bad_request(
            "invalid_provider",
            "不支援這個供應商",
        ));
    }
    let key = teacher_keys::clean_key(&body.key)?;
    let cipher = teacher_keys::cipher(&state)?;
    let mut tx = state.pool.begin().await?;
    let added = store::add_in(&mut tx, cipher, cu.user.id, provider, key)
        .await
        .map_err(teacher_keys::add_error)?;
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::SystemKeyAdded, provider),
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(item(added, &[]))))
}

#[utoipa::path(
    put,
    path = "/api/admin/system-ai/keys/{id}",
    tag = "admin",
    summary = "更換系統 key（供應商與歷史用量不變）",
    params(("id" = Uuid, Path)),
    request_body = ReplaceKey,
    responses((status = 200, body = SystemKeyItem), crate::error::CommonErrors)
)]
pub(crate) async fn replace_key(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Json(body): Json<ReplaceKey>,
) -> Result<Json<SystemKeyItem>, ApiError> {
    let id = teacher_keys::parse_id(&raw_id)?;
    let key = teacher_keys::clean_key(&body.key)?;
    let cipher = teacher_keys::cipher(&state)?;
    let mut tx = state.pool.begin().await?;
    let replaced = store::replace(&mut tx, cipher, id, key)
        .await
        .map_err(teacher_keys::add_error)?
        .ok_or_else(ApiError::not_found)?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::SystemKeyReplaced,
            &replaced.provider,
        ),
    )
    .await?;
    tx.commit().await?;
    let usage = store::usage_by_key(&state.pool, USAGE_DAYS).await?;
    Ok(Json(item(replaced, &usage)))
}

/// 刪除一把系統 key；該 key 的用量紀錄一併刪除。刪光目前模型供應商的 key 後，系統用途的 AI 暫時無法使用。
#[utoipa::path(
    delete,
    path = "/api/admin/system-ai/keys/{id}",
    tag = "admin",
    summary = "刪除系統 key",
    params(("id" = Uuid, Path)),
    responses((status = 204, description = "已刪除"), crate::error::CommonErrors)
)]
pub(crate) async fn delete_key(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = teacher_keys::parse_id(&raw_id)?;
    let mut tx = state.pool.begin().await?;
    let provider = store::delete(&mut *tx, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::SystemKeyDeleted, &provider),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// 測試一把系統 key：只呼叫供應商的模型清單端點、不送對話內容。可用就清掉先前記下的失效／額度／限流狀態。
#[utoipa::path(
    post,
    path = "/api/admin/system-ai/keys/{id}/test",
    tag = "admin",
    summary = "測試系統 key 是否可用",
    params(("id" = Uuid, Path)),
    responses((status = 200, body = KeyTestResult), crate::error::CommonErrors)
)]
pub(crate) async fn test_key(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> Result<Json<KeyTestResult>, ApiError> {
    let id = teacher_keys::parse_id(&raw_id)?;
    let cipher = teacher_keys::cipher(&state)?;
    let Some((provider_id, key)) = store::get_secret(&state.pool, cipher, id).await? else {
        return if store::exists(&state.pool, id).await? {
            Ok(Json(KeyTestResult {
                result: "connection_failed",
            }))
        } else {
            Err(ApiError::not_found())
        };
    };
    if state.key_test_limit.try_acquire(cu.user.id).is_none() {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "key_test_rate_limited",
            "測試太頻繁，請稍後再試",
        ));
    }
    let result = match crate::books::search_keys::check(&state, false, &provider_id, &key).await? {
        KeyCheck::Usable => {
            store::set_status_after(&state.pool, &key, KeyStatus::Ok, None).await?;
            "usable"
        }
        KeyCheck::ConnectionFailed => "connection_failed",
    };
    Ok(Json(KeyTestResult { result }))
}

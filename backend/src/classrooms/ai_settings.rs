use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    ai::job_store,
    ai::providers::{self, ModelCheckError, Provider},
    auth::{RequireStudent, RequireTeacher},
    classrooms::ai_store::{self as store, MAX_FALLBACKS, ModelRef, SetError},
    classrooms::store as classroom_store,
    error::ApiError,
    teacher_keys::store as keys,
};

const MAX_MODEL_CHARS: usize = 200;
pub(crate) const FALLBACK_TARGETS: [&str; 3] = ["fallback_1", "fallback_2", "fallback_3"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/classrooms/{id}/ai-settings",
            get(get_settings).put(put_settings),
        )
        .route("/api/classrooms/{id}/ai-provider", get(get_provider))
}

fn verify_scope_key(classroom: Uuid) -> String {
    format!("classroom_ai_verify:{classroom}")
}

fn parse_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| ApiError::not_found())
}

#[derive(Serialize, Deserialize, utoipa::ToSchema)]
pub(crate) struct ModelChoice {
    #[schema(example = "openai")]
    provider: String,
    /// 教師自由輸入的模型名稱
    #[schema(max_length = 200)]
    model: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AiSettings {
    /// 過渡中：NTNU 上線前已存在的教室，沿用系統 key，直到教師設定第一把 key 與教室模型
    transitional: bool,
    primary: Option<ModelChoice>,
    /// 依嘗試順序，最多 3 個
    fallbacks: Vec<ModelChoice>,
    /// 已確認過資料流的供應商
    confirmed_providers: Vec<String>,
    /// 正在背景驗證的設定（`GET /api/ai-jobs/{id}`）；驗證通過才會套用，目前生效的仍是上面的設定（S-20）
    pending_job: Option<Uuid>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct PutSettings {
    provider: String,
    #[schema(max_length = 200)]
    model: String,
    #[serde(default)]
    fallbacks: Vec<ModelChoice>,
    /// 第一次為這間教室選定某家供應商時必須為 true：教師已確認該教室的對話內容會送往該供應商
    #[serde(default)]
    data_flow_confirmed: bool,
}

fn choice(m: ModelRef) -> ModelChoice {
    ModelChoice {
        provider: m.provider,
        model: m.model,
    }
}

async fn view(state: &AppState, classroom: Uuid) -> Result<AiSettings, ApiError> {
    let setting = store::get(&state.pool, classroom).await?;
    Ok(AiSettings {
        transitional: store::is_transitional(&state.pool, classroom).await?,
        primary: setting.as_ref().map(|s| choice(s.primary.clone())),
        fallbacks: setting
            .map(|s| s.fallbacks.into_iter().map(choice).collect())
            .unwrap_or_default(),
        confirmed_providers: store::confirmed_providers(&state.pool, classroom).await?,
        pending_job: job_store::active_for(
            &state.pool,
            &verify_scope_key(classroom),
            state.config.generation_stale_secs(),
        )
        .await?,
    })
}

/// 只有建立者：管理者身分不放行；他人的教室與不存在相同 404。
async fn owned_classroom(
    state: &AppState,
    cu: &crate::auth::CurrentUser,
    raw_id: &str,
) -> Result<classroom_store::Classroom, ApiError> {
    if !cu.roles.teacher {
        return Err(ApiError::forbidden(
            "forbidden",
            "只有教室的教師可管理 AI 設定",
        ));
    }
    classroom_store::get_visible(&state.pool, parse_id(raw_id)?, cu.user.id, false)
        .await?
        .ok_or_else(ApiError::not_found)
}

#[utoipa::path(
    get,
    path = "/api/classrooms/{id}/ai-settings",
    tag = "classrooms",
    summary = "查看教室的 AI 模型設定",
    params(("id" = Uuid, Path, description = "教室 ID")),
    responses((status = 200, description = "設定", body = AiSettings), crate::error::CommonErrors)
)]
pub(crate) async fn get_settings(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> Result<Json<AiSettings>, ApiError> {
    let classroom = owned_classroom(&state, &cu, &raw_id).await?;
    Ok(Json(view(&state, classroom.id).await?))
}

fn check_code(reason: ModelCheckError) -> &'static str {
    match reason {
        ModelCheckError::AuthFailed => "model_auth_failed",
        ModelCheckError::ModelNotFound => "model_not_found",
        ModelCheckError::StreamingUnsupported => "model_streaming_unsupported",
        ModelCheckError::StructuredOutputUnsupported => "model_structured_output_unsupported",
        ModelCheckError::Other => "model_check_failed",
    }
}

pub(crate) fn check_error(reason: ModelCheckError, target: &'static str) -> ApiError {
    let (code, message) = match reason {
        ModelCheckError::AuthFailed => ("model_auth_failed", "供應商拒絕了這把 key"),
        ModelCheckError::ModelNotFound => ("model_not_found", "找不到這個模型"),
        ModelCheckError::StreamingUnsupported => {
            ("model_streaming_unsupported", "這個模型不支援串流")
        }
        ModelCheckError::StructuredOutputUnsupported => (
            "model_structured_output_unsupported",
            "這個模型不支援結構化輸出",
        ),
        ModelCheckError::Other => ("model_check_failed", "模型驗證失敗"),
    };
    ApiError::bad_request(code, message).with_target(target)
}

pub(crate) struct Entry {
    pub(crate) target: &'static str,
    pub(crate) provider: &'static Provider,
    pub(crate) model: String,
}

pub(crate) fn entry(target: &'static str, provider: &str, model: &str) -> Result<Entry, ApiError> {
    let provider = providers::find(provider)
        .ok_or(ApiError::bad_request("invalid_provider", "不支援這個供應商").with_target(target))?;
    let model = model.trim();
    if model.is_empty() || model.chars().count() > MAX_MODEL_CHARS {
        return Err(
            ApiError::bad_request("invalid_model", "模型名稱不可為空或超過 200 個字元")
                .with_target(target),
        );
    }
    Ok(Entry {
        target,
        provider,
        model: model.to_owned(),
    })
}

/// 儲存教室的主模型與備援。會對供應商送出少量請求驗證每個模型（可能產生少量費用），
/// 與「測試 key」共用每人頻率限制。
///
/// 格式、key、資料流確認與頻率限制在請求內檢查；模型驗證在背景進行（S-20）：回 `202` 與工作，
/// 驗證全部通過才套用設定，失敗則不套用（工作的 `error_code`／`error_target` 說明原因）。
/// 這間教室已有進行中的驗證時回 `200` 與那一筆。
#[utoipa::path(
    put,
    path = "/api/classrooms/{id}/ai-settings",
    tag = "classrooms",
    summary = "設定教室的 AI 模型與備援",
    params(("id" = Uuid, Path, description = "教室 ID")),
    request_body = PutSettings,
    responses(
        (status = 202, description = "已開始背景驗證；通過才套用。用 `GET /api/ai-jobs/{id}` 查詢", body = crate::ai::jobs::JobAccepted),
        (status = 200, description = "這間教室已有進行中的驗證", body = crate::ai::jobs::JobAccepted),
        (status = 400, description = "invalid_provider、invalid_model、too_many_fallbacks、no_key_for_provider、data_flow_confirmation_required、model_auth_failed、model_not_found、model_streaming_unsupported、model_structured_output_unsupported、model_check_failed；錯誤可帶 target（primary、fallback_1…3）", body = crate::error::ErrorBody),
        (status = 409, description = "classroom_archived", body = crate::error::ErrorBody),
        (status = 429, description = "key_test_rate_limited", body = crate::error::ErrorBody),
        (status = 503, description = "teacher_keys_unavailable", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn put_settings(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Json(body): Json<PutSettings>,
) -> Result<(StatusCode, Json<crate::ai::jobs::JobAccepted>), ApiError> {
    let classroom = owned_classroom(&state, &cu, &raw_id).await?;
    if classroom.is_archived {
        return Err(ApiError::classroom_archived());
    }
    if body.fallbacks.len() > MAX_FALLBACKS {
        return Err(ApiError::bad_request(
            "too_many_fallbacks",
            "備援模型最多三個",
        ));
    }
    let mut entries = vec![entry("primary", &body.provider, &body.model)?];
    for (i, f) in body.fallbacks.iter().enumerate() {
        entries.push(entry(FALLBACK_TARGETS[i], &f.provider, &f.model)?);
    }

    let cipher = state
        .config
        .teacher_key_cipher
        .as_deref()
        .ok_or(ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "teacher_keys_unavailable",
            "尚未設定 API key 的加密金鑰，暫時無法儲存 key",
        ))?;
    let mut secrets = Vec::new();
    for e in &entries {
        let mut usable = keys::keys_for(&state.pool, cipher, cu.user.id, e.provider.id).await?;
        usable.sort_by_key(|k| k.status != keys::KeyStatus::Ok);
        let key = usable.into_iter().next().ok_or(
            ApiError::bad_request("no_key_for_provider", "請先綁定這個供應商的 API key")
                .with_target(e.target),
        )?;
        secrets.push(key);
    }

    let confirmed = store::confirmed_providers(&state.pool, classroom.id).await?;
    if !body.data_flow_confirmed
        && entries
            .iter()
            .any(|e| !confirmed.iter().any(|c| c == e.provider.id))
    {
        return Err(ApiError::bad_request(
            "data_flow_confirmation_required",
            "第一次選定供應商前，必須確認教室對話會送往該供應商",
        ));
    }

    // 已有進行中的驗證：回同一筆，不再送驗證請求、不吃頻率額度
    let scope_key = verify_scope_key(classroom.id);
    let stale = state.config.generation_stale_secs();
    if let Some(existing) = job_store::active_for(&state.pool, &scope_key, stale).await? {
        return Ok((
            StatusCode::OK,
            Json(crate::ai::jobs::JobAccepted::pending(existing)),
        ));
    }
    let Some(slot) = state.key_test_limit.try_acquire(cu.user.id) else {
        return Err(ApiError::new(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "key_test_rate_limited",
            "驗證太頻繁，請稍後再試",
        ));
    };
    let scope = serde_json::json!({ "classroom_id": classroom.id });
    let job = match job_store::register(
        &state.pool,
        cu.user.id,
        "classroom_ai_verify",
        &scope_key,
        &scope,
        stale,
    )
    .await
    {
        Err(error) => {
            state.key_test_limit.refund(cu.user.id, slot);
            return Err(error.into());
        }
        Ok(job_store::Registered::New(job)) => job,
        Ok(job_store::Registered::Existing(job)) => {
            state.key_test_limit.refund(cu.user.id, slot);
            return Ok((
                StatusCode::OK,
                Json(crate::ai::jobs::JobAccepted::pending(job)),
            ));
        }
    };
    let task_state = state.clone();
    let classroom_id = classroom.id;
    let user = cu.user.id;
    tokio::spawn(crate::observability::diagnostics::inherit_request(
        crate::observability::telemetry::in_component_span(
            "background_job",
            "classroom_ai_verify",
            async move {
                let state = task_state;
                let job_metric = state.metrics.track_background_job("classroom_ai_verify");
                if !job_store::try_start(&state.pool, job).await {
                    state.key_test_limit.refund(user, slot);
                    job_metric.finish("failed");
                    return;
                }
                let checks =
                    futures_util::future::join_all(entries.iter().zip(&secrets).map(|(e, key)| {
                        state
                            .model_verifier
                            .verify_model(e.provider, &e.model, key.secret())
                    }))
                    .await;
                for (e, check) in entries.iter().zip(checks) {
                    if let Err(reason) = check {
                        let target = serde_json::json!({ "target": e.target });
                        crate::error::log_db_failure(
                            job_store::finish_failed_with(
                                &state.pool,
                                job,
                                check_code(reason),
                                &target,
                            )
                            .await,
                            "mark classroom AI check failed",
                        );
                        job_metric.finish("failed");
                        return;
                    }
                }
                let outcome = apply_verified(&state, classroom_id, user, &entries).await;
                let status = if outcome.is_ok() { "ok" } else { "failed" };
                let finished = match outcome {
                    Ok(()) => {
                        job_store::finish_ready(&state.pool, job, &serde_json::json!({})).await
                    }
                    Err(code) => job_store::finish_failed(&state.pool, job, code).await,
                };
                crate::error::log_db_failure(finished, "finish classroom AI check");
                job_metric.finish(status);
            },
        ),
    ));
    Ok((
        StatusCode::ACCEPTED,
        Json(crate::ai::jobs::JobAccepted::pending(job)),
    ))
}

/// 驗證通過後才套用：主模型與備援、資料流確認、結束過渡狀態。驗證期間教室被封存就不套用。
async fn apply_verified(
    state: &AppState,
    classroom: Uuid,
    user: Uuid,
    entries: &[Entry],
) -> Result<(), &'static str> {
    let still_open = classroom_store::get_visible(&state.pool, classroom, user, false)
        .await
        .map_err(|_| "internal")?;
    match still_open {
        Some(c) if !c.is_archived => {}
        Some(_) => return Err("classroom_archived"),
        None => return Err("internal"),
    }
    let mut it = entries.iter();
    let primary = it.next().expect("primary entry");
    let fallbacks: Vec<ModelRef> = it
        .map(|e| ModelRef {
            provider: e.provider.id.to_owned(),
            model: e.model.clone(),
        })
        .collect();
    store::set(
        &state.pool,
        classroom,
        ModelRef {
            provider: primary.provider.id.to_owned(),
            model: primary.model.clone(),
        },
        fallbacks,
    )
    .await
    .map_err(|e| match e {
        SetError::TooManyFallbacks => "too_many_fallbacks",
        SetError::Invalid => "invalid_model",
        SetError::Db(_) => "internal",
    })?;
    for e in entries {
        store::confirm(&state.pool, classroom, e.provider.id, user)
            .await
            .map_err(|_| "internal")?;
    }
    // 教師已有 key 且儲存了有效設定：之後不再退回系統 key
    store::clear_transitional(&state.pool, classroom)
        .await
        .map_err(|_| "internal")?;
    Ok(())
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ProviderName {
    id: &'static str,
    name: &'static str,
    /// 轉接供應商：對話會再轉給實際執行模型的其他公司
    gateway: bool,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ClassroomProvider {
    /// 本教室的 AI 供應商；尚未設定或過渡中（沿用系統 key）時為 null
    provider: Option<ProviderName>,
}

/// 教室成員看到的供應商名稱（「本教室的 AI 由 {供應商} 提供」）與是否會再轉給其他公司；看不到模型、備援或 key。
#[utoipa::path(
    get,
    path = "/api/classrooms/{id}/ai-provider",
    tag = "classrooms",
    summary = "查看教室的 AI 供應商（學生）",
    params(("id" = Uuid, Path, description = "教室 ID")),
    responses((status = 200, description = "供應商名稱", body = ClassroomProvider), crate::error::CommonErrors)
)]
pub(crate) async fn get_provider(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> Result<Json<ClassroomProvider>, ApiError> {
    let id = parse_id(&raw_id)?;
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM enrollments WHERE classroom_id = $1 AND user_id = $2)",
    )
    .bind(id)
    .bind(cu.user.id)
    .fetch_one(&state.pool)
    .await?;
    if !member {
        return Err(ApiError::not_found());
    }
    let provider = if store::is_transitional(&state.pool, id).await? {
        None
    } else {
        store::get(&state.pool, id)
            .await?
            .and_then(|s| providers::find(&s.primary.provider))
            .map(|p| ProviderName {
                id: p.id,
                name: p.name,
                gateway: p.is_gateway(),
            })
    };
    Ok(Json(ClassroomProvider { provider }))
}

use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    mutex::lock,
};

use super::monitor::{
    RETENTION_DAYS, ServiceView, Trigger, voice_service_name, voice_service_node_name,
};

const MANUAL_INTERVAL: Duration = Duration::from_secs(10);

/// 即時語音節點（S-19）：監控資料與周邊服務相同（狀態、回應時間、可用率、歷史），另加節點自己的欄位。
#[derive(Serialize, ToSchema)]
pub(crate) struct ServiceVoiceNode {
    #[serde(flatten)]
    service: ServiceView,
    /// `active`、`draining` 或 `disabled`
    node_status: String,
    /// 是否接新場次的路由判斷（連續 3 次探測失敗為 false），與 `status` 的判斷規則不同
    healthy: bool,
    sessions: usize,
    /// 環境節點預設不設上限
    max_sessions: Option<usize>,
}

/// 語音服務節點（S-19.1，即時語音用的 ASR／TTS）：監控資料同上，另加節點自己的欄位，管理頁可編輯。
#[derive(Serialize, ToSchema)]
pub(crate) struct ServiceVoiceServiceNode {
    #[serde(flatten)]
    service: ServiceView,
    /// 環境節點是 `env-asr`／`env-tts`；其他是節點的 UUID
    id: String,
    /// `asr` 或 `tts`
    kind: String,
    url: String,
    /// `active`、`draining` 或 `disabled`
    node_status: String,
    /// 是否接新請求的路由判斷（連續 3 次探測失敗為 false）
    healthy: bool,
    /// 目前進行中的請求數
    in_flight: usize,
    /// 環境節點由環境變數決定，不能改也不能刪
    read_only: bool,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ServicesView {
    pub(super) services: Vec<ServiceView>,
    pub(super) history_available: bool,
    period_days: i64,
    voice_nodes: Vec<ServiceVoiceNode>,
    voice_service_nodes: Vec<ServiceVoiceServiceNode>,
}

#[derive(Deserialize)]
pub(crate) struct ServicesQuery {
    period_days: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub(crate) struct CheckBody {
    name: String,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/services", get(list))
        .route("/api/admin/services/check", post(check))
}

#[utoipa::path(get, path = "/api/admin/services", tag = "admin",
    params(("period_days" = Option<i64>, Query, description = "1–30 days, defaults to 30")),
    responses((status = 200, body = ServicesView), (status = 400, body = ErrorBody),
              (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<ServicesQuery>, QueryRejection>,
) -> Result<Json<ServicesView>, ApiError> {
    let period_days = query
        .ok()
        .map(|Query(query)| query.period_days.unwrap_or(RETENTION_DAYS))
        .filter(|days| (1..=RETENTION_DAYS).contains(days))
        .ok_or_else(|| ApiError::bad_request("invalid_service_period", "期間須介於 1 至 30 天"))?;
    let monitor = &state.service_monitor;
    let nodes = state.voice_nodes.all(&state).await;
    let service_nodes = state.voice_service_nodes.all(&state.pool).await;
    monitor.sync_voice(
        &nodes,
        &service_nodes,
        state.voice_service_nodes.insecure_node_http(),
    );
    let (rows, mut voice) = tokio::join!(
        monitor.service_rows(&state.pool, period_days),
        monitor.voice_views(&state.pool, period_days)
    );
    let voice_targets: Vec<_> = voice.values().filter_map(|v| v.target.clone()).collect();
    let mut services = rows.views;
    services.retain(|s| s.target.as_ref().is_none_or(|t| !voice_targets.contains(t)));
    let counts = state.voice_sessions.counts();
    let voice_nodes = nodes
        .into_iter()
        .filter_map(|node| {
            Some(ServiceVoiceNode {
                service: voice.remove(&voice_service_name(node.id))?,
                healthy: state.voice_nodes.is_healthy(node.id),
                sessions: counts.get(&node.id).copied().unwrap_or(0),
                node_status: node.status.as_str().into(),
                max_sessions: node.max_sessions,
            })
        })
        .collect();
    let voice_service_nodes = service_nodes
        .into_iter()
        .filter_map(|node| {
            let row = crate::voice::admin_service_nodes::view(&state, &node, node.token.is_some());
            Some(ServiceVoiceServiceNode {
                service: voice.remove(&voice_service_node_name(node.kind, node.id))?,
                id: row.id,
                kind: row.kind,
                url: row.url,
                node_status: row.status,
                healthy: row.healthy,
                in_flight: row.in_flight,
                read_only: row.read_only,
            })
        })
        .collect();
    Ok(Json(ServicesView {
        services,
        history_available: rows.history_available,
        period_days,
        voice_nodes,
        voice_service_nodes,
    }))
}

#[utoipa::path(post, path = "/api/admin/services/check", tag = "admin", request_body = CheckBody,
    responses((status = 200, body = ServiceView), (status = 401, body = ErrorBody),
              (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
              (status = 429, body = ErrorBody)))]
pub(crate) async fn check(
    _: RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<CheckBody>,
) -> Result<Json<ServiceView>, ApiError> {
    let monitor = &state.service_monitor;
    monitor.sync_voice(
        &state.voice_nodes.all(&state).await,
        &state.voice_service_nodes.all(&state.pool).await,
        state.voice_service_nodes.insecure_node_http(),
    );
    let voice = monitor.voice_services();
    let service = monitor
        .services
        .iter()
        .chain(voice.iter().map(|service| &**service))
        .find(|service| service.name == body.name)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "service_not_found", "找不到服務"))?;
    {
        let mut last = lock(&service.last_manual);
        if last.is_some_and(|at| at.elapsed() < MANUAL_INTERVAL) {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "service_check_rate_limited",
                "檢查過於頻繁",
            ));
        }
        *last = Some(Instant::now());
    }
    if let Ok(_guard) = service.in_flight.try_lock() {
        monitor.check(service, &state.pool, Trigger::Manual).await;
    } else {
        let _guard = service.in_flight.lock().await;
    }
    Ok(Json(service.view()))
}

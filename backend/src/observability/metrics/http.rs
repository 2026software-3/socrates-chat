use axum::{
    Router,
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
    routing::get,
};
use sha2::{Digest, Sha256};

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
};

pub const PROMETHEUS_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// 以固定時間比對 `Authorization: Bearer <token>` 是否符合 `METRICS_TOKEN`（依 RFC 6750／9110 不區分 scheme 大小寫）。
pub(crate) fn has_valid_metrics_token(state: &AppState, headers: &HeaderMap) -> bool {
    let Some(expected) = state.config.metrics_token.as_deref() else {
        return false;
    };
    let Some(given) = extract_bearer_token(headers) else {
        return false;
    };
    constant_time_eq_sha256(given.as_bytes(), expected.as_bytes())
}

pub(super) fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return None;
    }
    Some(token)
}

pub(super) fn constant_time_eq_sha256(a: &[u8], b: &[u8]) -> bool {
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let diff = da
        .iter()
        .zip(db.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y));
    diff == 0
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/admin/metrics", get(scrape))
}

/// Prometheus 文字格式指標端點（僅系統管理者或設定了 `METRICS_TOKEN` 的 Bearer 憑證可用）。
#[utoipa::path(
    get,
    path = "/api/admin/metrics",
    tag = "admin",
    summary = "匯出 Prometheus 系統指標",
    description = "以 Prometheus 文字格式（0.0.4）匯出 HTTP、AI、背景工作、連線池與周邊服務的 Counter／Gauge／Histogram 指標。限系統管理者或設定了 `METRICS_TOKEN` 的 Bearer 憑證使用，不含任何個資或對話原文。",
    responses(
        (status = 200, description = "Prometheus 文字格式指標", content_type = "text/plain; version=0.0.4; charset=utf-8", body = String),
        (status = 401, description = "未登入或 Bearer token 無效", body = ErrorBody),
        (status = 403, description = "非系統管理者", body = ErrorBody)
    )
)]
pub(crate) async fn scrape(
    State(state): State<AppState>,
    req: Request,
) -> Result<Response, ApiError> {
    let (mut parts, _) = req.into_parts();
    if !has_valid_metrics_token(&state, &parts.headers) {
        let _admin = RequireAdmin::from_request_parts(&mut parts, &state).await?;
    }
    let body = state.metrics.render(&state);
    Ok(([(header::CONTENT_TYPE, PROMETHEUS_CONTENT_TYPE)], body).into_response())
}

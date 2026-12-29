//! 管理者發點：帳本與稽核同一交易，鎖定學生以序列化重試與購買。
use std::num::NonZeroI32;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::post,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::RequireAdmin,
    classrooms::roster::is_staff_email,
    error::{ApiError, parse_uuid_or_not_found},
    points::{self, Entry},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/admin/students/{id}/points", post(grant))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GrantPoints {
    /// 同一次發放與所有重試必須使用相同 UUID。
    request_id: Uuid,
    #[schema(minimum = 1, maximum = 2147483647)]
    points: i32,
    #[schema(min_length = 1, max_length = 500)]
    reason: String,
}

#[utoipa::path(
    post,
    path = "/api/admin/students/{id}/points",
    tag = "points",
    summary = "管理者發放學生點數",
    description = "只限管理者，對已有學生帳號發放正整數點數。帳本與稽核一起提交。相同學生與 request_id 的重試不重複入帳；同一 request_id 改了點數或原因會衝突。不回傳學生餘額。",
    params(("id" = Uuid, Path, description = "學生帳號 UUID")),
    request_body = GrantPoints,
    responses(
        (status = 204, description = "已發放，或同一筆發放已完成"),
        (status = 400, description = "invalid_body / invalid_point_grant", body = crate::error::ErrorBody),
        (status = 409, description = "not_a_student / point_grant_conflict", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn grant(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    body: Result<Json<GrantPoints>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let id = parse_uuid_or_not_found(&raw_id)?;
    let Json(body) =
        body.map_err(|_| ApiError::bad_request("invalid_body", "請求內容不符合格式"))?;
    let reason = body.reason.trim();
    let delta = NonZeroI32::new(body.points).filter(|n| n.get() > 0);
    let delta = delta
        .filter(|_| !reason.is_empty() && reason.chars().count() <= 500 && !reason.contains('\0'))
        .ok_or_else(|| {
            ApiError::bad_request(
                "invalid_point_grant",
                "請填寫正整數點數及 1 至 500 字的原因",
            )
        })?;

    let mut tx = state.pool.begin().await?;
    let account: Option<(Option<String>, Option<String>, bool)> = sqlx::query_as(
        "SELECT email, student_id, is_admin FROM users WHERE id = $1 FOR NO KEY UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (email, student_number, admin) = account.ok_or_else(ApiError::not_found)?;
    if student_number.is_none()
        || admin
        || if let Some(email) = &email {
            is_staff_email(&state, &mut tx, email).await?
        } else {
            false
        }
    {
        return Err(ApiError::conflict("not_a_student", "只能發放給學生帳號"));
    }

    let request_id = body.request_id.to_string();
    let previous: Option<(i32, String)> = sqlx::query_as(
        "SELECT delta, reason FROM point_ledger
         WHERE user_id = $1 AND source_type = 'admin_adjustment' AND source_id = $2",
    )
    .bind(id)
    .bind(&request_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((amount, previous_reason)) = previous {
        if amount != body.points || previous_reason != reason {
            return Err(ApiError::conflict(
                "point_grant_conflict",
                "同一筆發放的內容不一致",
            ));
        }
        tx.commit().await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let inserted =
        points::record(&mut tx, &Entry::adjustment(id, delta, reason, &request_id)).await?;
    if inserted {
        let target = id.to_string();
        let values = json!({"delta": body.points, "request_id": body.request_id});
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, AuditAction::PointsGranted, &target)
                .reason(Some(reason))
                .values(None, &values),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

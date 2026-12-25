use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::RequireAdmin,
    auth::store::display_name_sql,
    error::{ApiError, ErrorBody},
    pagination::{self, DbTime, Page, Pagination},
};

const PAGE_RESOURCE: &str = "admin_audit_logs";
const MAX_ACTION_CHARS: usize = 64;
const MAX_TARGET_CHARS: usize = 200;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/audit-logs", get(list))
        .route_layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
}

#[derive(Default, Deserialize, Serialize)]
struct Filters {
    from: Option<DbTime>,
    to: Option<DbTime>,
    action: Option<String>,
    actor_id: Option<Uuid>,
    target: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ListQuery {
    #[serde(flatten)]
    filters: Filters,
    #[serde(flatten)]
    pagination: Pagination,
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    created_at: DbTime,
    id: Uuid,
    filter: String,
}

#[derive(FromRow, Serialize, ToSchema)]
pub(crate) struct AdminAuditLogItem {
    id: Uuid,
    created_at: DateTime<Utc>,
    actor_id: Option<Uuid>,
    actor_email: Option<String>,
    actor_name: Option<String>,
    action: String,
    target: String,
    reason: Option<String>,
    item_count: Option<i32>,
    old_value: Option<serde_json::Value>,
    new_value: Option<serde_json::Value>,
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "audit_logs_unavailable",
        "稽核紀錄暫時無法讀取",
    )
}

fn normalize_opt(raw: Option<String>, max_chars: usize) -> Result<Option<String>, ApiError> {
    match raw.map(|s| s.trim().to_owned()) {
        None => Ok(None),
        Some(s) if s.is_empty() => Ok(None),
        Some(s) if s.chars().count() > max_chars => Err(ApiError::invalid_filter()),
        Some(s) => Ok(Some(s)),
    }
}

#[utoipa::path(
    get,
    path = "/api/admin/audit-logs",
    tag = "admin",
    summary = "管理與安全性稽核紀錄",
    description = "依時間新到舊分頁回傳稽核紀錄（登入、密碼重設、帳號停用、教室／活動／公告／系統設定異動等），不含對話原文。",
    params(
        ("from" = Option<DateTime<Utc>>, Query),
        ("to" = Option<DateTime<Utc>>, Query),
        ("action" = Option<String>, Query, description = "動作代碼，例如 password_reset、maintenance_enabled"),
        ("actor_id" = Option<Uuid>, Query, description = "操作者內部識別碼"),
        ("target" = Option<String>, Query, description = "對象（信箱或名稱）關鍵字"),
        ("limit" = Option<usize>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前一頁的 next_cursor")
    ),
    responses(
        (status = 200, body = Page<AdminAuditLogItem>),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 503, body = ErrorBody)
    )
)]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Page<AdminAuditLogItem>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_filter())?;
    let mut filters = query.filters;
    filters.action = normalize_opt(filters.action, MAX_ACTION_CHARS)?;
    filters.target = normalize_opt(filters.target, MAX_TARGET_CHARS)?;
    if filters
        .from
        .zip(filters.to)
        .is_some_and(|(from, to)| from >= to)
    {
        return Err(ApiError::invalid_filter());
    }
    let limit = query.pagination.limit()?;
    let fingerprint = pagination::fingerprint(&filters);
    let cursor = query.pagination.cursor::<Cursor>(PAGE_RESOURCE)?;
    if cursor
        .as_ref()
        .is_some_and(|cursor| cursor.filter != fingerprint)
    {
        return Err(ApiError::invalid_cursor());
    }
    let target_like = filters.target.as_deref().map(pagination::like_pattern);
    let sql = concat!(
        "SELECT a.id, a.created_at, a.actor_id, u.email AS actor_email, ",
        display_name_sql!("u"),
        " AS actor_name, a.action, a.target_email AS target, a.reason, a.item_count,
                a.old_value, a.new_value
         FROM audit_logs a
         LEFT JOIN users u ON u.id = a.actor_id
         WHERE ($1::timestamptz IS NULL OR a.created_at >= $1)
           AND ($2::timestamptz IS NULL OR a.created_at < $2)
           AND ($3::text IS NULL OR a.action = $3)
           AND ($4::uuid IS NULL OR a.actor_id = $4)
           AND ($5::text IS NULL OR a.target_email ILIKE $5 ESCAPE '\\')
           AND ($6::timestamptz IS NULL OR (a.created_at, a.id) < ($6, $7::uuid))
         ORDER BY a.created_at DESC, a.id DESC
         LIMIT $8"
    );
    let load = sqlx::query_as::<_, AdminAuditLogItem>(sql)
        .bind(filters.from)
        .bind(filters.to)
        .bind(filters.action.as_deref())
        .bind(filters.actor_id)
        .bind(target_like.as_deref())
        .bind(cursor.as_ref().map(|c| c.created_at))
        .bind(cursor.as_ref().map(|c| c.id))
        .bind((limit + 1) as i64)
        .fetch_all(&state.pool);

    let rows = match tokio::time::timeout(crate::READY_DB_TIMEOUT, load).await {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "audit log read failed");
            return Err(unavailable());
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "audit log read failed");
            return Err(unavailable());
        }
    };
    pagination::page(rows, limit, PAGE_RESOURCE, |last| Cursor {
        created_at: DbTime::trusted(last.created_at),
        id: last.id,
        filter: fingerprint,
    })
    .map(Json)
}

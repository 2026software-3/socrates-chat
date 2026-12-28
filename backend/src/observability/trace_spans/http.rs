use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::StatusCode,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, QueryBuilder};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    observability::{diagnostics::TraceIdFilter, timed_db},
    pagination::{self, DbTime, Page, Pagination},
};

const DETAIL_SPAN_LIMIT: i64 = 500;
const PAGE_RESOURCE: &str = "admin_traces";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/traces", get(list))
        .route("/api/admin/traces/{trace_id}", get(detail))
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum AdminTraceStatus {
    Ok,
    Error,
}

impl AdminTraceStatus {
    fn code(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum AdminTraceSort {
    #[default]
    Slowest,
    Newest,
}

#[derive(Default, Deserialize, Serialize)]
struct Filters {
    from: Option<DbTime>,
    to: Option<DbTime>,
    status: Option<AdminTraceStatus>,
    route: Option<String>,
    min_duration_ms: Option<String>,
    #[serde(default)]
    sort: AdminTraceSort,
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
    duration_ms: i64,
    started_at: DbTime,
    id: i64,
    filter: String,
}

#[derive(FromRow, Serialize, ToSchema)]
pub(crate) struct AdminTraceSummary {
    #[serde(skip)]
    id: i64,
    trace_id: String,
    started_at: DateTime<Utc>,
    route: String,
    http_status: i16,
    duration_ms: i64,
    /// `ok` 或 `error`（回應 5xx，或請求內發生過失敗的診斷事件，為 `error`）
    status: String,
    /// 這個請求保存了幾個 span（含請求本身）
    span_count: i32,
    /// 因超過每條 trace 的 span 上限而截斷
    truncated: bool,
}

#[derive(FromRow, Serialize, ToSchema)]
pub(crate) struct AdminTraceSpan {
    span_id: String,
    /// 請求根 span 的上層是上游服務的 span，不一定存在於這張表
    parent_span_id: Option<String>,
    /// `request`（整個請求）或 `component`（請求內的元件，例如 AI、資料庫探測）
    kind: String,
    name: String,
    component: Option<String>,
    operation: Option<String>,
    target: Option<String>,
    route: Option<String>,
    http_status: Option<i16>,
    status: String,
    failure_class: Option<String>,
    started_at: DateTime<Utc>,
    duration_ms: i64,
    truncated: bool,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct AdminTraceDetail {
    trace_id: String,
    spans: Vec<AdminTraceSpan>,
}

fn traces_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "traces_unavailable",
        "追蹤資料暫時無法讀取",
    )
}

#[utoipa::path(get, path = "/api/admin/traces", tag = "admin",
    params(("from" = Option<DateTime<Utc>>, Query), ("to" = Option<DateTime<Utc>>, Query),
        ("status" = Option<AdminTraceStatus>, Query),
        ("route" = Option<String>, Query, description = "路由模板，例如 /api/chat/{id}"),
        ("min_duration_ms" = Option<String>, Query, description = "只列耗時不少於這個毫秒數的請求"),
        ("sort" = Option<AdminTraceSort>, Query, description = "排序方式：slowest（預設）或 newest"),
        ("limit" = Option<usize>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前一頁的 next_cursor")),
    responses((status = 200, description = "依排序條件排列的追蹤清單", body = Page<AdminTraceSummary>),
              (status = 400, body = ErrorBody), (status = 401, body = ErrorBody),
              (status = 403, body = ErrorBody), (status = 503, body = ErrorBody)))]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Page<AdminTraceSummary>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_filter())?;
    let filters = query.filters;
    pagination::validate_time_range(filters.from, filters.to)?;
    if filters
        .route
        .as_ref()
        .is_some_and(|route| route.len() > 200)
    {
        return Err(ApiError::invalid_filter());
    }
    let min_duration = match filters.min_duration_ms.as_deref() {
        None => None,
        Some(raw) if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) => {
            Some(raw.parse::<i64>().map_err(|_| ApiError::invalid_filter())?)
        }
        Some(_) => return Err(ApiError::invalid_filter()),
    };
    let limit = query.pagination.limit()?;
    let fingerprint = pagination::fingerprint(&filters);
    let cursor = query
        .pagination
        .filtered_cursor::<Cursor>(PAGE_RESOURCE, &fingerprint, |c| &c.filter)?;
    let rows = timed_db(
        crate::READY_DB_TIMEOUT,
        "trace read",
        find(
            &state.pool,
            &filters,
            min_duration,
            cursor.as_ref(),
            (limit + 1) as i64,
        ),
    )
    .await
    .ok_or_else(traces_unavailable)?;
    pagination::page(rows, limit, PAGE_RESOURCE, |last| Cursor {
        duration_ms: last.duration_ms,
        started_at: DbTime::trusted(last.started_at),
        id: last.id,
        filter: fingerprint,
    })
    .map(Json)
}

async fn find(
    pool: &PgPool,
    filters: &Filters,
    min_duration: Option<i64>,
    cursor: Option<&Cursor>,
    limit: i64,
) -> Result<Vec<AdminTraceSummary>, sqlx::Error> {
    let mut query = QueryBuilder::new(
        "SELECT id, trace_id, started_at, COALESCE(route, '') AS route,
                COALESCE(http_status, 0::smallint) AS http_status, duration_ms, status,
                COALESCE(span_count, 1) AS span_count, truncated
         FROM trace_spans
         WHERE kind = 'request' AND started_at >= now() - interval '720 hours'",
    );
    if let Some(from) = filters.from {
        query.push(" AND started_at >= ").push_bind(from);
    }
    if let Some(to) = filters.to {
        query.push(" AND started_at < ").push_bind(to);
    }
    if let Some(status) = filters.status {
        query.push(" AND status = ").push_bind(status.code());
    }
    if let Some(route) = filters.route.as_deref() {
        query.push(" AND route = ").push_bind(route);
    }
    if let Some(min_duration) = min_duration {
        query.push(" AND duration_ms >= ").push_bind(min_duration);
    }
    match filters.sort {
        AdminTraceSort::Slowest => {
            if let Some(cursor) = cursor {
                query
                    .push(" AND (duration_ms, id) < (")
                    .push_bind(cursor.duration_ms)
                    .push(", ")
                    .push_bind(cursor.id)
                    .push(")");
            }
            query.push(" ORDER BY duration_ms DESC, id DESC");
        }
        AdminTraceSort::Newest => {
            if let Some(cursor) = cursor {
                query
                    .push(" AND (started_at, id) < (")
                    .push_bind(cursor.started_at)
                    .push(", ")
                    .push_bind(cursor.id)
                    .push(")");
            }
            query.push(" ORDER BY started_at DESC, id DESC");
        }
    }
    query.push(" LIMIT ").push_bind(limit);
    query.build_query_as().fetch_all(pool).await
}

#[utoipa::path(get, path = "/api/admin/traces/{trace_id}", tag = "admin",
    params(("trace_id" = String, Path, description = "W3C trace ID：32 位小寫十六進位")),
    responses((status = 200, body = AdminTraceDetail), (status = 400, body = ErrorBody),
              (status = 401, body = ErrorBody), (status = 403, body = ErrorBody),
              (status = 404, body = ErrorBody), (status = 503, body = ErrorBody)))]
pub(crate) async fn detail(
    _: RequireAdmin,
    State(state): State<AppState>,
    Path(trace_id): Path<String>,
) -> Result<Json<AdminTraceDetail>, ApiError> {
    let TraceIdFilter(trace_id) = TraceIdFilter::try_from(trace_id)
        .map_err(|_| ApiError::bad_request("invalid_trace_id", "trace ID 格式不正確"))?;
    let load = sqlx::query_as::<_, AdminTraceSpan>(
        "SELECT span_id, parent_span_id, kind, name, component, operation, target, route,
                http_status, status, failure_class, started_at, duration_ms, truncated
         FROM trace_spans
         WHERE trace_id = $1 AND started_at >= now() - interval '720 hours'
         ORDER BY started_at, id LIMIT $2",
    )
    .bind(&trace_id)
    .bind(DETAIL_SPAN_LIMIT)
    .fetch_all(&state.pool);
    let spans = timed_db(crate::READY_DB_TIMEOUT, "trace read", load)
        .await
        .ok_or_else(traces_unavailable)?;
    if spans.is_empty() {
        return Err(ApiError::not_found());
    }
    Ok(Json(AdminTraceDetail { trace_id, spans }))
}

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    observability::timed_db,
    pagination::{self, DbTime, Page, Pagination},
};

use super::writer::{Failure, Kind};

const PAGE_RESOURCE: &str = "admin_diagnostics";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/status", get(status))
        .route("/api/admin/diagnostics", get(list))
}

#[derive(Default, Clone, Copy, Deserialize, Serialize, ToSchema)]
pub(crate) enum Period {
    #[default]
    #[serde(rename = "24h")]
    Hours24,
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    Days30,
}

impl Period {
    pub(crate) fn hours(self) -> i32 {
        match self {
            Self::Hours24 => 24,
            Self::Days7 => 168,
            Self::Days30 => 720,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct StatusQuery {
    #[serde(default)]
    period: Period,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum AiStatus {
    NoData,
    Ok,
    HasFailures,
}

#[derive(FromRow)]
struct Counts {
    ai_calls: i64,
    ai_failures: i64,
    ai_invalid_outputs: i64,
    login_failures: i64,
    account_locks: i64,
}

#[derive(Serialize, ToSchema)]
struct Statistics {
    ai_status: AiStatus,
    ai_calls: i64,
    /// 供應商失敗（不含 `invalid_output`）
    ai_failures: i64,
    /// 供應商正常回應但內容無法解析的次數
    ai_invalid_outputs: i64,
    login_failures: i64,
    account_locks: i64,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct SystemStatus {
    service: &'static str,
    database: &'static str,
    period: Period,
    diagnostics_available: bool,
    statistics: Option<Statistics>,
    recent_errors: Vec<DiagnosticEvent>,
}

#[derive(FromRow, Serialize, ToSchema)]
pub(crate) struct DiagnosticEvent {
    #[serde(skip)]
    id: i64,
    occurred_at: DateTime<Utc>,
    request_id: Uuid,
    kind: String,
    failure_class: String,
    function: String,
    route: String,
    status: i16,
    error_code: String,
    user_id: Option<Uuid>,
    classroom_id: Option<Uuid>,
    duration_ms: Option<i64>,
    retry_count: Option<i32>,
    model: Option<String>,
    /// W3C Trace Context 的 trace ID（32 位小寫十六進位）；舊事件為 `null`
    trace_id: Option<String>,
}

/// 查詢用的 trace ID：32 位小寫十六進位，且不能全為 0（與 `traceparent` 的規則一致）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub(crate) struct TraceIdFilter(pub(crate) String);

impl TryFrom<String> for TraceIdFilter {
    type Error = &'static str;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        let valid = raw.len() == 32
            && raw
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && raw.bytes().any(|b| b != b'0');
        valid.then_some(Self(raw)).ok_or("invalid trace_id")
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Filters {
    // 沒指定時不寫進 fingerprint，升級前發出的分頁游標仍然有效。
    #[serde(skip_serializing_if = "Option::is_none")]
    trace_id: Option<TraceIdFilter>,
    from: Option<DbTime>,
    to: Option<DbTime>,
    kind: Option<Kind>,
    failure_class: Option<Failure>,
    request_id: Option<Uuid>,
    user_id: Option<Uuid>,
    classroom_id: Option<Uuid>,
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
    time: DbTime,
    id: i64,
    filter: String,
}

#[utoipa::path(get, path = "/api/admin/status", tag = "admin",
    params(StatusQuery),
    responses((status = 200, body = SystemStatus), (status = 400, body = ErrorBody),
              (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub(crate) async fn status(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<StatusQuery>, QueryRejection>,
) -> Result<Json<SystemStatus>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_filter())?;
    let db_ok = matches!(crate::probe_database(&state.pool).await, Ok(Ok(_)));
    let mut view = SystemStatus {
        service: "ok",
        database: if db_ok { "ok" } else { "unavailable" },
        period: query.period,
        diagnostics_available: false,
        statistics: None,
        recent_errors: Vec::new(),
    };
    if !db_ok {
        return Ok(Json(view));
    }
    let load = async {
        let from = Utc::now() - chrono::Duration::hours(i64::from(query.period.hours()));
        let counts = sqlx::query_as::<_, Counts>(
            "SELECT count(*) FILTER (WHERE kind = 'ai') AS ai_calls,
                    count(*) FILTER (WHERE kind = 'ai' AND failure_class IS NOT NULL
                                       AND failure_class <> 'invalid_output') AS ai_failures,
                    count(*) FILTER (WHERE kind = 'ai' AND failure_class = 'invalid_output') AS ai_invalid_outputs,
                    count(*) FILTER (WHERE kind = 'login' AND failure_class IS NOT NULL) AS login_failures,
                    count(*) FILTER (WHERE kind = 'account_lock') AS account_locks
             FROM diagnostic_events WHERE occurred_at >= $1 AND occurred_at <= now()
                AND occurred_at >= now() - interval '720 hours'",
        ).bind(from).fetch_one(&state.pool);
        let filters = Filters {
            from: Some(DbTime::trusted(from)),
            ..Filters::default()
        };
        tokio::try_join!(counts, find(&state.pool, &filters, None, 10))
    };
    if let Some((counts, errors)) = timed_db(crate::READY_DB_TIMEOUT, "diagnostic read", load).await
    {
        view.diagnostics_available = true;
        view.recent_errors = errors;
        let ai_status = if counts.ai_failures > 0 {
            AiStatus::HasFailures
        } else if counts.ai_calls > 0 {
            AiStatus::Ok
        } else {
            AiStatus::NoData
        };
        view.statistics = Some(Statistics {
            ai_status,
            ai_calls: counts.ai_calls,
            ai_failures: counts.ai_failures,
            ai_invalid_outputs: counts.ai_invalid_outputs,
            login_failures: counts.login_failures,
            account_locks: counts.account_locks,
        });
    }
    Ok(Json(view))
}

#[utoipa::path(get, path = "/api/admin/diagnostics", tag = "admin",
    params(("from" = Option<DateTime<Utc>>, Query), ("to" = Option<DateTime<Utc>>, Query),
        ("kind" = Option<Kind>, Query), ("failure_class" = Option<Failure>, Query),
        ("request_id" = Option<Uuid>, Query), ("user_id" = Option<Uuid>, Query), ("classroom_id" = Option<Uuid>, Query),
        ("trace_id" = Option<String>, Query, description = "W3C trace ID：32 位小寫十六進位，不可全為 0"),
        ("limit" = Option<usize>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前一頁的 next_cursor")),
    responses((status = 200, body = Page<DiagnosticEvent>), (status = 400, body = ErrorBody),
              (status = 401, body = ErrorBody), (status = 403, body = ErrorBody), (status = 503, body = ErrorBody)))]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Page<DiagnosticEvent>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_filter())?;
    let filters = query.filters;
    pagination::validate_time_range(filters.from, filters.to)?;
    let limit = query.pagination.limit()?;
    let fingerprint = pagination::fingerprint(&filters);
    let cursor = query
        .pagination
        .filtered_cursor::<Cursor>(PAGE_RESOURCE, &fingerprint, |c| &c.filter)?;
    let rows = timed_db(
        crate::READY_DB_TIMEOUT,
        "diagnostic read",
        find(&state.pool, &filters, cursor.as_ref(), (limit + 1) as i64),
    )
    .await
    .ok_or_else(diagnostics_unavailable)?;
    pagination::page(rows, limit, PAGE_RESOURCE, |last| Cursor {
        time: DbTime::trusted(last.occurred_at),
        id: last.id,
        filter: fingerprint,
    })
    .map(Json)
}

async fn find(
    pool: &PgPool,
    filters: &Filters,
    cursor: Option<&Cursor>,
    limit: i64,
) -> Result<Vec<DiagnosticEvent>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, occurred_at, request_id, kind, failure_class, function, route, status, error_code,
                user_id, classroom_id, duration_ms, retry_count, model, trace_id
         FROM diagnostic_events
         WHERE failure_class IS NOT NULL AND occurred_at >= now() - interval '720 hours' AND occurred_at <= now()
            AND ($1::timestamptz IS NULL OR occurred_at >= $1)
            AND ($2::timestamptz IS NULL OR occurred_at < $2)
            AND ($3::text IS NULL OR kind = $3) AND ($4::text IS NULL OR failure_class = $4)
            AND ($5::uuid IS NULL OR request_id = $5) AND ($6::uuid IS NULL OR user_id = $6)
            AND ($7::uuid IS NULL OR classroom_id = $7)
            AND ($8::timestamptz IS NULL OR (occurred_at, id) < ($8, $9::bigint))
            AND ($11::text IS NULL OR trace_id = $11)
         ORDER BY occurred_at DESC, id DESC LIMIT $10",
    )
    .bind(filters.from)
    .bind(filters.to)
    .bind(filters.kind.map(Kind::code))
    .bind(filters.failure_class.map(Failure::code))
    .bind(filters.request_id)
    .bind(filters.user_id)
    .bind(filters.classroom_id)
    .bind(cursor.map(|cursor| cursor.time))
    .bind(cursor.map(|cursor| cursor.id))
    .bind(limit)
    .bind(filters.trace_id.as_ref().map(|id| id.0.as_str()))
    .fetch_all(pool)
    .await
}

fn diagnostics_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "diagnostics_unavailable",
        "診斷資料暫時無法讀取",
    )
}

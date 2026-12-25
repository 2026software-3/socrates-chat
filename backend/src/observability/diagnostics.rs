use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI32, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use tokio::sync::{Notify, Semaphore};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    mutex::lock,
    pagination::{self, DbTime, Page, Pagination},
};

const MAX_PENDING_WRITES: usize = 64;
/// 沒有對應帳號的失敗事件任何人都能大量觸發，獨立計算名額：灌爆它們不能擠掉其他事件
/// （已知帳號的登入失敗、帳號鎖定、AI 呼叫）的寫入。
const MAX_PENDING_ANONYMOUS_WRITES: usize = 16;
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// 沒有對應帳號的失敗事件（對不存在的信箱嘗試登入）任何人都能觸發，每種事件每小時最多保留這麼多筆，
/// 讓資料表大小有上限；已知帳號的失敗受登入鎖定限制。
const ANONYMOUS_EVENTS_PER_HOUR: i64 = 100;
static PENDING_WRITES: Semaphore = Semaphore::const_new(MAX_PENDING_WRITES);
static PENDING_ANONYMOUS_WRITES: Semaphore = Semaphore::const_new(MAX_PENDING_ANONYMOUS_WRITES);
static IN_FLIGHT_WRITES: AtomicUsize = AtomicUsize::new(0);
static WRITES_FINISHED: Notify = Notify::const_new();

#[cfg(test)]
mod flush_tests {
    use super::*;

    #[tokio::test]
    async fn flushing_does_not_reserve_capacity_for_new_writes() {
        let first = PENDING_WRITES.try_acquire().unwrap();
        let pending = PendingWrite::new();
        let mut flushing = Box::pin(flush());
        assert!(futures_util::poll!(flushing.as_mut()).is_pending());
        let second = PENDING_WRITES
            .try_acquire()
            .expect("flushing must not discard a concurrent event by reserving capacity");
        drop(second);
        drop(first);
        drop(pending);
        flushing.await;
    }
}

struct PendingWrite;

impl PendingWrite {
    fn new() -> Self {
        IN_FLIGHT_WRITES.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        if IN_FLIGHT_WRITES.fetch_sub(1, Ordering::AcqRel) == 1 {
            WRITES_FINISHED.notify_waiters();
        }
    }
}

/// 等待進行中的診斷寫入全部結束。
pub async fn flush() {
    loop {
        let finished = WRITES_FINISHED.notified();
        tokio::pin!(finished);
        // Register before checking the counter so the last writer cannot finish
        // between the check and registration. Multiple flush callers can wait together.
        finished.as_mut().enable();
        if IN_FLIGHT_WRITES.load(Ordering::Acquire) == 0 {
            return;
        }
        finished.await;
    }
}
const PAGE_RESOURCE: &str = "admin_diagnostics";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/status", get(status))
        .route("/api/admin/diagnostics", get(list))
        .route_layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
}

#[derive(Clone)]
struct RequestContext {
    id: Uuid,
    route: crate::observability::access_log::RouteLabel,
}

tokio::task_local! {
    static CONTEXT: RequestContext;
}

#[cfg(test)]
pub(crate) fn scope_request<F: Future>(
    id: Uuid,
    route: &str,
    future: F,
) -> impl Future<Output = F::Output> {
    CONTEXT.scope(
        RequestContext {
            id,
            route: crate::observability::access_log::RouteLabel::Owned(route.to_owned()),
        },
        future,
    )
}

pub(crate) fn scope_request_label<F: Future>(
    id: Uuid,
    route: crate::observability::access_log::RouteLabel,
    future: F,
) -> impl Future<Output = F::Output> {
    CONTEXT.scope(RequestContext { id, route }, future)
}

pub(crate) fn current_route() -> Option<String> {
    CONTEXT.try_with(|ctx| ctx.route.as_str().to_owned()).ok()
}

/// Tokio tasks do not inherit task-local state. Capture the initiating request,
/// W3C trace context, and active tracing span before spawning a background task,
/// without copying any request body or PII.
pub(crate) fn inherit_request<F: Future>(future: F) -> impl Future<Output = F::Output> {
    // 先放到堆上，避免 `match` 分支內嵌多份 future 而在未最佳化的建置裡撐爆堆疊。
    let future = Box::pin(future);
    let context = CONTEXT.try_with(Clone::clone).ok();
    crate::observability::telemetry::inherit_trace(
        crate::observability::trace_spans::inherit_span_collector(async move {
            match context {
                Some(context) => CONTEXT.scope(context, future).await,
                None => future.await,
            }
        }),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    ConnectionFailed,
    Timeout,
    InvalidKey,
    QuotaExceeded,
    RateLimited,
    ServiceError,
    /// 供應商正常回應，但內容無法解析；不算供應商失敗
    InvalidOutput,
    /// 教室的 AI 服務無法使用（沒有可用的教師 key、建立者停用或不再是教師等），不退回系統 key（S-03.1）
    /// 名稱與存進資料庫、回給學生的代碼一致，管理者才能用它篩選
    #[serde(rename = "classroom_ai_unavailable")]
    ClassroomUnavailable,
    InvalidCredentials,
    AccountDisabled,
    AccountLocked,
}

impl Failure {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::ConnectionFailed => "connection_failed",
            Self::Timeout => "timeout",
            Self::InvalidKey => "invalid_key",
            Self::QuotaExceeded => "quota_exceeded",
            Self::RateLimited => "rate_limited",
            Self::ServiceError => "service_error",
            Self::InvalidOutput => "invalid_output",
            Self::ClassroomUnavailable => "classroom_ai_unavailable",
            Self::InvalidCredentials => "invalid_credentials",
            Self::AccountDisabled => "account_disabled",
            Self::AccountLocked => "account_locked",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Ai,
    BookSource,
    Login,
    AccountLock,
}

impl Kind {
    fn code(self) -> &'static str {
        match self {
            Self::Ai => "ai",
            Self::BookSource => "book_source",
            Self::Login => "login",
            Self::AccountLock => "account_lock",
        }
    }
}

struct Event {
    kind: Kind,
    failure: Option<Failure>,
    function: &'static str,
    status: u16,
    error_code: Option<&'static str>,
    user: Option<Uuid>,
    classroom: Option<Uuid>,
    ai: Option<AiDetails>,
}

struct AiDetails {
    duration_ms: i64,
    retries: i32,
    model: Option<String>,
}

#[derive(Default)]
pub(crate) struct AiTrace {
    pub(crate) capture_usage: bool,
    requests: AtomicI32,
    usage: Mutex<Option<crate::ai::genai_provider::TokenUsage>>,
    attempts: AtomicI32,
    model: Mutex<Option<String>>,
}

impl AiTrace {
    pub(crate) fn request_sent(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn usage(&self, input: Option<u64>, output: Option<u64>) {
        *lock(&self.usage) = Some(crate::ai::genai_provider::TokenUsage { input, output });
    }

    pub(crate) fn note(&self, attempts: i32, model: &str) {
        self.attempts.store(attempts, Ordering::Relaxed);
        *lock(&self.model) = Some(model.to_owned());
    }
}

#[derive(Default)]
pub(crate) struct AiSnapshot {
    pub(crate) requests: i32,
    pub(crate) attempts: i32,
    pub(crate) model: Option<String>,
    pub(crate) usage: Option<crate::ai::genai_provider::TokenUsage>,
}

tokio::task_local! {
    static TRACE: Arc<AiTrace>;
}

pub(crate) fn current_trace() -> Option<Arc<AiTrace>> {
    TRACE.try_with(Arc::clone).ok()
}

pub(crate) fn inherit_ai_trace<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let trace = current_trace();
    async move {
        match trace {
            Some(trace) => TRACE.scope(trace, future).await,
            None => future.await,
        }
    }
}

/// 執行 `future`，並回傳期間供應商回報的嘗試次數與模型。
pub(crate) async fn traced<F: Future>(future: F) -> (F::Output, AiSnapshot) {
    traced_usage(future, false).await
}

pub(crate) async fn traced_usage<F: Future>(
    future: F,
    capture_usage: bool,
) -> (F::Output, AiSnapshot) {
    let trace = Arc::new(AiTrace {
        capture_usage,
        ..AiTrace::default()
    });
    let output = TRACE.scope(trace.clone(), future).await;
    let snapshot = AiSnapshot {
        requests: trace.requests.load(Ordering::Relaxed),
        attempts: trace.attempts.load(Ordering::Relaxed),
        model: lock(&trace.model).clone(),
        usage: *lock(&trace.usage),
    };
    (output, snapshot)
}

fn safe_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && !model.starts_with("sk-")
        && !model.starts_with("AIza")
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b))
}

fn insert(state: &AppState, event: Event) {
    if let Some(failure) = event.failure {
        crate::observability::trace_spans::note_failure(failure.code());
    }
    let context = CONTEXT
        .try_with(Clone::clone)
        .unwrap_or_else(|_| RequestContext {
            id: crate::observability::telemetry::fast_uuid_v4(),
            route: crate::observability::access_log::RouteLabel::Static("<background>"),
        });
    let anonymous =
        event.user.is_none() && event.failure.is_some() && !matches!(event.kind, Kind::Ai);
    let queue = if anonymous {
        &PENDING_ANONYMOUS_WRITES
    } else {
        &PENDING_WRITES
    };
    let Ok(permit) = queue.try_acquire() else {
        state.metrics.record_diagnostic_write_dropped(anonymous);
        tracing::warn!(class = "backlog", anonymous, "diagnostic write dropped");
        return;
    };
    let pool = state.pool.clone();
    let pending = PendingWrite::new();
    let trace_id = crate::observability::telemetry::current_trace().map(|trace| trace.trace_id);
    tokio::spawn(crate::observability::telemetry::inherit_trace(async move {
        let _pending = pending;
        let _permit = permit;
        let model = event
            .ai
            .as_ref()
            .and_then(|ai| ai.model.as_deref())
            .filter(|model| safe_model(model));
        let anonymous_limit = anonymous.then_some(ANONYMOUS_EVENTS_PER_HOUR);
        let write = sqlx::query(
            "INSERT INTO diagnostic_events
                (request_id, kind, failure_class, function, route, status, error_code,
                 user_id, classroom_id, duration_ms, retry_count, model, trace_id)
             SELECT $1::uuid, $2::text, $3::text, $4::text, $5::text, $6::smallint, $7::text,
                    $8::uuid, $9::uuid, $10::bigint, $11::integer, $12::text, $14::text
             WHERE $13::bigint IS NULL OR (
                SELECT count(*) FROM diagnostic_events
                WHERE kind = $2 AND user_id IS NULL AND failure_class IS NOT NULL
                  AND occurred_at >= now() - interval '1 hour') < $13",
        )
        .bind(context.id)
        .bind(event.kind.code())
        .bind(event.failure.map(Failure::code))
        .bind(event.function)
        .bind(context.route.as_str())
        .bind(event.status as i16)
        .bind(event.error_code)
        .bind(event.user)
        .bind(event.classroom)
        .bind(event.ai.as_ref().map(|ai| ai.duration_ms))
        .bind(event.ai.as_ref().map(|ai| ai.retries))
        .bind(model)
        .bind(anonymous_limit)
        .bind(trace_id)
        .execute(&pool);
        match tokio::time::timeout(WRITE_TIMEOUT, write).await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(class = %crate::error::db_error_class(&error), "diagnostic write failed")
            }
            Err(_) => tracing::warn!(class = "timeout", "diagnostic write failed"),
        }
    }));
}

pub(crate) fn login_success(state: &AppState, function: &'static str, user: Uuid) {
    state.metrics.record_auth_event(function, "ok");
    insert(
        state,
        Event {
            kind: Kind::Login,
            failure: None,
            function,
            status: if function == "google_login" { 303 } else { 200 },
            error_code: None,
            user: Some(user),
            classroom: None,
            ai: None,
        },
    );
}

pub(crate) fn login_failure(
    state: &AppState,
    function: &'static str,
    user: Option<Uuid>,
    failure: Failure,
    status: StatusCode,
    code: &'static str,
) {
    state.metrics.record_auth_event(function, failure.code());
    insert(
        state,
        Event {
            kind: Kind::Login,
            failure: Some(failure),
            function,
            status: status.as_u16(),
            error_code: Some(code),
            user,
            classroom: None,
            ai: None,
        },
    );
}

pub(crate) fn account_lock(
    state: &AppState,
    user: Option<Uuid>,
    status: StatusCode,
    code: &'static str,
) {
    state
        .metrics
        .record_auth_event("password_login", Failure::AccountLocked.code());
    insert(
        state,
        Event {
            kind: Kind::AccountLock,
            failure: Some(Failure::AccountLocked),
            function: "password_login",
            status: status.as_u16(),
            error_code: Some(code),
            user,
            classroom: None,
            ai: None,
        },
    );
}

pub(crate) fn book_source_failure(
    state: &AppState,
    function: &'static str,
    user: Uuid,
    failure: Failure,
    status: StatusCode,
    code: &'static str,
) {
    insert(
        state,
        Event {
            kind: Kind::BookSource,
            failure: Some(failure),
            function,
            status: status.as_u16(),
            error_code: Some(code),
            user: Some(user),
            classroom: None,
            ai: None,
        },
    );
}

#[derive(Clone, Copy)]
pub(crate) struct AiActivity {
    function: &'static str,
    user: Option<Uuid>,
    classroom: Option<Uuid>,
    success_status: u16,
    failure_status: u16,
    failure_code: &'static str,
}

impl AiActivity {
    pub(crate) fn new(function: &'static str, user: Option<Uuid>, classroom: Option<Uuid>) -> Self {
        Self {
            function,
            user,
            classroom,
            success_status: 200,
            failure_status: 502,
            failure_code: "ai_unavailable",
        }
    }

    pub(crate) fn statuses(mut self, success: u16, failure: u16) -> Self {
        self.success_status = success;
        self.failure_status = failure;
        self
    }

    pub(crate) fn failure_code(mut self, code: &'static str) -> Self {
        self.failure_code = code;
        self
    }

    pub(crate) fn record_unreached(self, state: &AppState, error: &crate::ai::AiError) {
        self.record(
            state,
            None,
            0,
            Instant::now(),
            Some(error),
            &AiSnapshot::default(),
        );
    }

    pub(crate) async fn run<T>(
        self,
        state: &AppState,
        model: Option<&str>,
        caller_retries: i32,
        future: impl Future<Output = Result<T, crate::ai::AiError>>,
    ) -> Result<T, crate::ai::AiError> {
        crate::observability::telemetry::in_component_span("ai", self.function, async {
            let started = Instant::now();
            let (result, trace) = traced(future).await;
            self.record(
                state,
                model,
                caller_retries,
                started,
                result.as_ref().err(),
                &trace,
            );
            result
        })
        .await
    }

    pub(crate) fn record(
        self,
        state: &AppState,
        model: Option<&str>,
        caller_retries: i32,
        started: Instant,
        error: Option<&crate::ai::AiError>,
        trace: &AiSnapshot,
    ) {
        let elapsed = started.elapsed();
        let attempts = error
            .map(|error| error.provider_attempts)
            .filter(|attempts| *attempts > 0)
            .unwrap_or(trace.attempts);
        let retries = caller_retries + (attempts - 1).max(0);
        let resolved_model = error
            .and_then(|error| error.model.clone())
            .or_else(|| trace.model.clone())
            .or_else(|| model.map(str::to_owned));
        let duration_ms = elapsed.as_millis().min(i64::MAX as u128) as i64;
        let outcome = error.map_or("ok", |e| e.class.code());
        let logged_model = resolved_model.as_deref().filter(|m| safe_model(m));
        state
            .metrics
            .record_ai(self.function, outcome, retries, elapsed);
        if error.is_some() {
            tracing::warn!(
                function = self.function,
                outcome,
                duration_ms,
                retries,
                model = logged_model,
                "ai call completed"
            );
        } else {
            tracing::debug!(
                function = self.function,
                outcome,
                duration_ms,
                retries,
                model = logged_model,
                "ai call completed"
            );
        }
        let ai = AiDetails {
            duration_ms,
            retries,
            model: resolved_model,
        };
        insert(
            state,
            Event {
                kind: Kind::Ai,
                failure: error.map(|error| error.class),
                function: self.function,
                status: if error.is_some() {
                    self.failure_status
                } else {
                    self.success_status
                },
                error_code: error.map(|error| match error.class {
                    Failure::ClassroomUnavailable => Failure::ClassroomUnavailable.code(),
                    _ => self.failure_code,
                }),
                user: self.user,
                classroom: self.classroom,
                ai: Some(ai),
            },
        );
    }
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
    let Query(query) = query.map_err(|_| invalid_filter())?;
    let db_ok = matches!(
        tokio::time::timeout(
            crate::READY_DB_TIMEOUT,
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.pool),
        )
        .await,
        Ok(Ok(_))
    );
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
    match tokio::time::timeout(crate::READY_DB_TIMEOUT, load).await {
        Ok(Ok((counts, errors))) => {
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
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "diagnostic read failed")
        }
        Err(_) => tracing::warn!(class = "timeout", "diagnostic read failed"),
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
    let Query(query) = query.map_err(|_| invalid_filter())?;
    let filters = query.filters;
    if filters
        .from
        .zip(filters.to)
        .is_some_and(|(from, to)| from >= to)
    {
        return Err(invalid_filter());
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
    let rows = match tokio::time::timeout(
        crate::READY_DB_TIMEOUT,
        find(&state.pool, &filters, cursor.as_ref(), (limit + 1) as i64),
    )
    .await
    {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "diagnostic read failed");
            return Err(diagnostics_unavailable());
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "diagnostic read failed");
            return Err(diagnostics_unavailable());
        }
    };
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
    .bind(filters.from).bind(filters.to).bind(filters.kind.map(Kind::code))
    .bind(filters.failure_class.map(Failure::code)).bind(filters.request_id)
    .bind(filters.user_id).bind(filters.classroom_id)
    .bind(cursor.map(|cursor| cursor.time)).bind(cursor.map(|cursor| cursor.id))
    .bind(limit)
    .bind(filters.trace_id.as_ref().map(|id| id.0.as_str()))
    .fetch_all(pool).await
}

fn invalid_filter() -> ApiError {
    ApiError::invalid_filter()
}

fn diagnostics_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "diagnostics_unavailable",
        "診斷資料暫時無法讀取",
    )
}

pub async fn purge_expired(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let (diagnostics, services, requests, spans, fingerprints) = tokio::join!(
        sqlx::query(
            "DELETE FROM diagnostic_events WHERE occurred_at < now() - interval '720 hours'"
        )
        .execute(pool),
        sqlx::query(
            "DELETE FROM service_status_events WHERE occurred_at < now() - interval '720 hours'"
        )
        .execute(pool),
        sqlx::query("DELETE FROM request_stats_hourly WHERE hour < now() - interval '720 hours'")
            .execute(pool),
        crate::observability::trace_spans::purge_expired(pool),
        crate::observability::error_fingerprints::purge_expired(pool),
    );
    Ok(diagnostics?.rows_affected()
        + services?.rows_affected()
        + requests?.rows_affected()
        + spans?
        + fingerprints?)
}

pub fn spawn_retention(pool: PgPool, last_success: std::sync::Arc<std::sync::atomic::AtomicI64>) {
    spawn_retention_with_metrics(pool, last_success, std::sync::Arc::default());
}

pub(crate) fn spawn_retention_with_metrics(
    pool: PgPool,
    last_success: std::sync::Arc<std::sync::atomic::AtomicI64>,
    metrics: std::sync::Arc<crate::observability::metrics::Metrics>,
) {
    tokio::spawn(async move {
        let mut daily = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
        daily.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            daily.tick().await;
            crate::observability::telemetry::in_component_span("background_job", "diagnostic_cleanup", async {
                let job_metric = metrics.track_background_job("diagnostic_cleanup");
                match purge_expired(&pool).await {
                    Ok(deleted) => {
                        last_success.store(
                            chrono::Utc::now().timestamp(),
                            std::sync::atomic::Ordering::Relaxed,
                        );
                        tracing::info!(deleted, "diagnostic retention cleanup completed");
                        job_metric.finish("ok");
                    }
                    Err(error) => {
                        tracing::warn!(class = %crate::error::db_error_class(&error), "diagnostic retention cleanup failed");
                        job_metric.finish("failed");
                    }
                }
            })
            .await;
        }
    });
}

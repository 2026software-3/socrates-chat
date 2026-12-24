//! Span 儲存與慢請求查詢（F-42.2、S-09.3「追蹤與錯誤事件」）。
//!
//! 每個請求在入口建立一個 [`Collector`]；專案的 span 輔助函式（`telemetry::in_component_span` 系列）
//! 結束時把耗時記進去。請求結束時才決定要不要保存（tail-based）：回應 5xx、請求內發生過失敗的診斷事件、
//! 耗時達門檻，或隨機取樣。只存白名單屬性，不存請求或回應內容、SQL、URL 查詢字串、使用者識別或錯誤原文。
//!
//! 寫入在背景進行，有同時寫入上限與每小時保存上限；資料庫吃緊或超過上限時直接丟棄，不影響原請求。
//! 只有請求處理期間建立的 span 會被收錄；回應開始後才執行的工作（例如 SSE 串流本體）不在其中。

use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, QueryBuilder};
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::RequireAdmin,
    config::ConfigError,
    error::{ApiError, ErrorBody},
    mutex::lock,
    observability::diagnostics::TraceIdFilter,
    observability::telemetry::TraceContext,
    pagination::{self, DbTime, Page, Pagination},
};

/// 每條 trace 最多保存的 span 數（含請求根 span）；超過的丟棄並標記「已截斷」。
pub const MAX_SPANS_PER_TRACE: usize = 100;
/// 每小時最多保存的 trace 數；超過的丟棄，讓資料表大小有上限（暫定值，待需求方確認）。
pub const MAX_STORED_TRACES_PER_HOUR: u64 = 600;
pub const DEFAULT_SLOW_MS: u64 = 2000;
pub const DEFAULT_SAMPLE_PERCENT: u8 = 1;
const MAX_SLOW_MS: u64 = 3_600_000;
const MAX_PENDING_WRITES: usize = 8;
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const DETAIL_SPAN_LIMIT: i64 = 500;
const PAGE_RESOURCE: &str = "admin_traces";
/// 這些路由的請求量大又沒有診斷價值，連隨機取樣與慢請求都不收。
#[inline]
pub(crate) fn is_ignored_route(route: &str) -> bool {
    matches!(route, "/health" | "/ready" | "/api/admin/metrics")
}

static PENDING_WRITES: Semaphore = Semaphore::const_new(MAX_PENDING_WRITES);
static HOURLY_CAP: HourlyCap = HourlyCap::new();

/// 等待進行中的 span 寫入全部結束（測試與需要讀回剛寫入資料的情境使用）。
pub async fn flush() {
    let _ = PENDING_WRITES.acquire_many(MAX_PENDING_WRITES as u32).await;
}

/// 取樣設定：`TRACE_SLOW_MS`（慢請求門檻）與 `TRACE_SAMPLE_PERCENT`（隨機取樣百分比）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConfig {
    pub slow_threshold: Duration,
    pub sample_percent: u8,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            slow_threshold: Duration::from_millis(DEFAULT_SLOW_MS),
            sample_percent: DEFAULT_SAMPLE_PERCENT,
        }
    }
}

impl CaptureConfig {
    /// 從環境變數讀取；沒設定或空白用預設值，不是整數或超出範圍時回錯誤。
    pub fn from_env() -> Result<Self, ConfigError> {
        let read = |name: &str| match std::env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(std::env::VarError::NotPresent) => Ok(None),
            Err(std::env::VarError::NotUnicode(_)) => {
                Err(ConfigError(format!("{name} must be UTF-8")))
            }
        };
        Self::parse(
            read("TRACE_SLOW_MS")?.as_deref(),
            read("TRACE_SAMPLE_PERCENT")?.as_deref(),
        )
    }

    pub fn parse(slow_ms: Option<&str>, sample_percent: Option<&str>) -> Result<Self, ConfigError> {
        let slow = whole_number("TRACE_SLOW_MS", slow_ms, DEFAULT_SLOW_MS, MAX_SLOW_MS)?;
        let percent = whole_number(
            "TRACE_SAMPLE_PERCENT",
            sample_percent,
            u64::from(DEFAULT_SAMPLE_PERCENT),
            100,
        )?;
        Ok(Self {
            slow_threshold: Duration::from_millis(slow),
            sample_percent: u8::try_from(percent).unwrap_or(100),
        })
    }
}

fn whole_number(name: &str, raw: Option<&str>, default: u64, max: u64) -> Result<u64, ConfigError> {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(default);
    };
    raw.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| raw.parse::<u64>().ok())
        .flatten()
        .filter(|n| *n <= max)
        .ok_or_else(|| ConfigError(format!("{name} must be a whole number between 0 and {max}")))
}

/// 一個請求期間收集到的 span。
#[derive(Default)]
pub(crate) struct Collector {
    spans: Mutex<Vec<SpanRecord>>,
    truncated: AtomicBool,
    failure: AtomicBool,
}

struct SpanRecord {
    span_id: String,
    parent_span_id: Option<String>,
    component: &'static str,
    operation: &'static str,
    target: Option<String>,
    started_at: DateTime<Utc>,
    duration_ms: i64,
    failure: Option<&'static str>,
}

impl Collector {
    /// 請求內是否發生過需要保存這條 trace 的失敗（診斷失敗事件或 WARN／ERROR 日誌）。
    pub(crate) fn failure_seen(&self) -> bool {
        self.failure.load(Ordering::Relaxed)
    }

    fn is_empty(&self) -> bool {
        lock(&self.spans).is_empty()
    }

    fn push(&self, record: SpanRecord) {
        let mut spans = lock(&self.spans);
        // 根 span 另外計算，所以子 span 最多 MAX_SPANS_PER_TRACE - 1 個。
        if spans.len() + 1 >= MAX_SPANS_PER_TRACE {
            self.truncated.store(true, Ordering::Relaxed);
            return;
        }
        spans.push(record);
    }

    fn merge(&self, other: &Self) {
        if other.failure_seen() {
            self.failure.store(true, Ordering::Relaxed);
        }
        if other.truncated.load(Ordering::Relaxed) {
            self.truncated.store(true, Ordering::Relaxed);
        }
        let taken = std::mem::take(&mut *lock(&other.spans));
        for record in taken {
            self.push(record);
        }
    }
}

/// 跨過 HTTP 回應邊界（SSE 串流與背景 `tokio::spawn` 工作）的追蹤錨點，
/// 讓衍生工作能把 span 合併回進行中的請求，或在請求結束後補寫進同一條 `trace_id`。
pub(crate) struct AsyncTraceAnchor {
    state: AppState,
    root_trace: TraceContext,
    route: crate::observability::access_log::RouteLabel,
    root_started: Instant,
    root_http_status: AtomicU16,
    parent_finished: AtomicBool,
    parent_saved: AtomicBool,
    parent_collector: Arc<Collector>,
}

impl AsyncTraceAnchor {
    pub(crate) fn new(
        state: &AppState,
        root_trace: TraceContext,
        route: crate::observability::access_log::RouteLabel,
        root_started: Instant,
        parent_collector: Arc<Collector>,
    ) -> Self {
        Self {
            state: state.clone(),
            root_trace,
            route,
            root_started,
            root_http_status: AtomicU16::new(200),
            parent_finished: AtomicBool::new(false),
            parent_saved: AtomicBool::new(false),
            parent_collector,
        }
    }
}

tokio::task_local! {
    static COLLECTOR: Arc<Collector>;
    static CURRENT_SPAN: Arc<Mutex<Option<&'static str>>>;
    static ANCHOR: Arc<AsyncTraceAnchor>;
}

/// 讓 `future` 期間建立的 span 都收進 `collector`。
pub(crate) fn scope<F: Future>(
    collector: Arc<Collector>,
    future: F,
) -> impl Future<Output = F::Output> {
    COLLECTOR.scope(collector, future)
}

pub(crate) fn scope_anchor<F: Future>(
    anchor: Arc<AsyncTraceAnchor>,
    future: F,
) -> impl Future<Output = F::Output> {
    ANCHOR.scope(anchor, future)
}

/// 讓 `tokio::spawn` 出去的背景／串流工作收集子 span，並沿用同一條請求 `trace_id` 保存。
pub(crate) fn inherit_span_collector<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let future = Box::pin(future);
    let anchor = ANCHOR.try_with(Arc::clone).ok();
    async move {
        let Some(anchor) = anchor else {
            return future.await;
        };
        let task_collector = Arc::new(Collector::default());
        let started = Instant::now();
        let output = ANCHOR
            .scope(
                anchor.clone(),
                COLLECTOR.scope(task_collector.clone(), future),
            )
            .await;
        let elapsed = started.elapsed();
        if !anchor.parent_finished.load(Ordering::Acquire) {
            anchor.parent_collector.merge(&task_collector);
            return output;
        }
        let failure = task_collector.failure_seen();
        let slow = elapsed >= anchor.state.config.trace_capture.slow_threshold;
        let parent_saved = anchor.parent_saved.load(Ordering::Acquire);
        if is_ignored_route(anchor.route.as_str())
            || (!failure && !slow && (!parent_saved || task_collector.is_empty()))
        {
            return output;
        }
        if !anchor.parent_saved.swap(true, Ordering::AcqRel) {
            let hour = u64::try_from(Utc::now().timestamp() / 3600).unwrap_or(0);
            if !HOURLY_CAP.take(hour, MAX_STORED_TRACES_PER_HOUR) {
                anchor.state.metrics.record_trace_span_dropped("hourly_cap");
                tracing::warn!(class = "hourly_cap", "async trace write dropped");
                return output;
            }
        }
        let Ok(permit) = PENDING_WRITES.try_acquire() else {
            anchor.state.metrics.record_trace_span_dropped("backlog");
            tracing::warn!(class = "backlog", "async trace write dropped");
            return output;
        };
        let status = anchor.root_http_status.load(Ordering::Relaxed).max(200);
        let total_duration = anchor.root_started.elapsed().max(elapsed);
        let rows = rows_for(
            &task_collector,
            &anchor.root_trace,
            anchor.route.as_str(),
            status,
            failure,
            total_duration,
            Utc::now(),
        );
        match tokio::time::timeout(
            WRITE_TIMEOUT,
            write(&anchor.state.pool, &anchor.root_trace.trace_id, rows),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(class = %crate::error::db_error_class(&error), "async trace write failed")
            }
            Err(_) => tracing::warn!(class = "timeout", "async trace write failed"),
        }
        drop(permit);
        output
    }
}

/// 量測一個元件 span 的耗時並收進目前請求的收集器；不在請求內（背景工作）時不做任何事。
pub(crate) async fn timed<F: Future>(
    span_id: String,
    parent_span_id: Option<String>,
    component: &'static str,
    operation: &'static str,
    target: Option<String>,
    future: F,
) -> F::Output {
    // 先放到堆上，避免巢狀包裝在未最佳化的建置裡把 future 大小層層疊加而撐爆堆疊。
    let future = Box::pin(future);
    if COLLECTOR.try_with(|_| ()).is_err() {
        return future.await;
    }
    let slot = Arc::new(Mutex::new(None));
    let started_at = Utc::now();
    let started = Instant::now();
    let output = CURRENT_SPAN.scope(slot.clone(), future).await;
    let record = SpanRecord {
        span_id,
        parent_span_id,
        component,
        operation,
        target,
        started_at,
        duration_ms: millis(started.elapsed()),
        failure: *lock(&slot),
    };
    let _ = COLLECTOR.try_with(|collector| collector.push(record));
    output
}

/// 目前請求內發生了失敗的診斷事件：該請求一定保存，並把目前的 span 標成錯誤。
pub(crate) fn note_failure(class: &'static str) {
    let _ = CURRENT_SPAN.try_with(|slot| {
        lock(slot).get_or_insert(class);
    });
    let _ = COLLECTOR.try_with(|collector| collector.failure.store(true, Ordering::Relaxed));
}

fn millis(duration: Duration) -> i64 {
    duration.as_millis().min(i64::MAX as u128) as i64
}

struct HourlyCap {
    hour: AtomicU64,
    count: AtomicU64,
}

impl HourlyCap {
    const fn new() -> Self {
        Self {
            hour: AtomicU64::new(0),
            count: AtomicU64::new(0),
        }
    }

    /// 取得這個小時的一個保存名額；超過上限回 `false`。
    fn take(&self, hour: u64, cap: u64) -> bool {
        if self.hour.swap(hour, Ordering::Relaxed) != hour {
            self.count.store(0, Ordering::Relaxed);
        }
        self.count.fetch_add(1, Ordering::Relaxed) < cap
    }
}

fn should_keep(
    config: &CaptureConfig,
    status: u16,
    failure: bool,
    duration: Duration,
    roll: u8,
) -> bool {
    status >= 500 || failure || duration >= config.slow_threshold || roll < config.sample_percent
}

/// 請求結束時呼叫：決定要不要保存這條 trace，要的話在背景寫入。
pub(crate) fn finish_with_anchor(
    state: &AppState,
    anchor: &AsyncTraceAnchor,
    status: u16,
    duration: Duration,
    extra_failure: bool,
) {
    let collector = &anchor.parent_collector;
    if extra_failure {
        collector.failure.store(true, Ordering::Relaxed);
    }
    anchor.root_http_status.store(status, Ordering::Relaxed);
    if is_ignored_route(anchor.route.as_str()) {
        anchor.parent_finished.store(true, Ordering::Release);
        return;
    }
    let failure = collector.failure_seen();
    let roll = crate::observability::telemetry::fast_sample_roll();
    let keep = should_keep(&state.config.trace_capture, status, failure, duration, roll);
    anchor.parent_saved.store(keep, Ordering::Release);
    anchor.parent_finished.store(true, Ordering::Release);
    if !keep {
        return;
    }
    let now = Utc::now();
    let hour = u64::try_from(now.timestamp() / 3600).unwrap_or(0);
    if !HOURLY_CAP.take(hour, MAX_STORED_TRACES_PER_HOUR) {
        state.metrics.record_trace_span_dropped("hourly_cap");
        tracing::warn!(class = "hourly_cap", "trace write dropped");
        return;
    }
    let Ok(permit) = PENDING_WRITES.try_acquire() else {
        state.metrics.record_trace_span_dropped("backlog");
        tracing::warn!(class = "backlog", "trace write dropped");
        return;
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let rows = rows_for(
        collector,
        &anchor.root_trace,
        anchor.route.as_str(),
        status,
        failure,
        duration,
        now,
    );
    let pool = state.pool.clone();
    let trace_id = anchor.root_trace.trace_id.clone();
    handle.spawn(async move {
        let _permit = permit;
        match tokio::time::timeout(WRITE_TIMEOUT, write(&pool, &trace_id, rows)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(class = %crate::error::db_error_class(&error), "trace write failed")
            }
            Err(_) => tracing::warn!(class = "timeout", "trace write failed"),
        }
    });
}

struct Row {
    span_id: String,
    parent_span_id: Option<String>,
    kind: &'static str,
    name: String,
    component: Option<&'static str>,
    operation: Option<&'static str>,
    target: Option<String>,
    route: Option<String>,
    http_status: Option<i16>,
    status: &'static str,
    failure_class: Option<&'static str>,
    started_at: DateTime<Utc>,
    duration_ms: i64,
    span_count: Option<i32>,
    truncated: bool,
}

fn rows_for(
    collector: &Collector,
    trace: &TraceContext,
    route: &str,
    status: u16,
    failure: bool,
    duration: Duration,
    finished_at: DateTime<Utc>,
) -> Vec<Row> {
    let children = lock(&collector.spans);
    let truncated = collector.truncated.load(Ordering::Relaxed);
    let duration_ms = millis(duration);
    let mut rows = Vec::with_capacity(children.len() + 1);
    rows.push(Row {
        span_id: trace.span_id.clone(),
        parent_span_id: trace.parent_span_id.clone(),
        kind: "request",
        name: "http_request".to_owned(),
        component: None,
        operation: None,
        target: None,
        route: Some(route.chars().take(200).collect()),
        http_status: i16::try_from(status).ok(),
        status: if status >= 500 || failure {
            "error"
        } else {
            "ok"
        },
        failure_class: None,
        started_at: finished_at - chrono::Duration::milliseconds(duration_ms),
        duration_ms,
        span_count: i32::try_from(children.len() + 1).ok(),
        truncated,
    });
    rows.extend(children.iter().map(|span| Row {
        span_id: span.span_id.clone(),
        parent_span_id: span.parent_span_id.clone(),
        kind: "component",
        name: format!("{}.{}", span.component, span.operation),
        component: Some(span.component),
        operation: Some(span.operation),
        target: span.target.clone(),
        route: None,
        http_status: None,
        status: if span.failure.is_some() {
            "error"
        } else {
            "ok"
        },
        failure_class: span.failure,
        started_at: span.started_at,
        duration_ms: span.duration_ms,
        span_count: None,
        truncated: false,
    }));
    rows
}

async fn write(pool: &PgPool, trace_id: &str, rows: Vec<Row>) -> Result<(), sqlx::Error> {
    let mut query = QueryBuilder::new(
        "INSERT INTO trace_spans
            (trace_id, span_id, parent_span_id, kind, name, component, operation, target, route,
             http_status, status, failure_class, started_at, duration_ms, span_count, truncated) ",
    );
    query.push_values(rows, |mut row, span| {
        row.push_bind(trace_id.to_owned())
            .push_bind(span.span_id)
            .push_bind(span.parent_span_id)
            .push_bind(span.kind)
            .push_bind(span.name)
            .push_bind(span.component)
            .push_bind(span.operation)
            .push_bind(span.target)
            .push_bind(span.route)
            .push_bind(span.http_status)
            .push_bind(span.status)
            .push_bind(span.failure_class)
            .push_bind(span.started_at)
            .push_bind(span.duration_ms)
            .push_bind(span.span_count)
            .push_bind(span.truncated);
    });
    query.push(
        " ON CONFLICT (trace_id, span_id) DO UPDATE SET \
         status = CASE WHEN EXCLUDED.status = 'error' THEN 'error' ELSE trace_spans.status END, \
         duration_ms = CASE WHEN trace_spans.kind = 'request' \
            THEN GREATEST(trace_spans.duration_ms, EXCLUDED.duration_ms) \
            ELSE trace_spans.duration_ms END, \
         span_count = CASE WHEN trace_spans.kind = 'request' \
            THEN GREATEST(COALESCE(trace_spans.span_count, 1), \
                          COALESCE(trace_spans.span_count, 1) + COALESCE(EXCLUDED.span_count, 1) - 1) \
            ELSE trace_spans.span_count END, \
         truncated = trace_spans.truncated OR EXCLUDED.truncated",
    );
    query.build().execute(pool).await.map(|_| ())
}

pub(crate) async fn purge_expired(pool: &PgPool) -> Result<u64, sqlx::Error> {
    sqlx::query("DELETE FROM trace_spans WHERE started_at < now() - interval '720 hours'")
        .execute(pool)
        .await
        .map(|done| done.rows_affected())
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/traces", get(list))
        .route("/api/admin/traces/{trace_id}", get(detail))
        .route_layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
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
    if filters
        .from
        .zip(filters.to)
        .is_some_and(|(from, to)| from >= to)
    {
        return Err(ApiError::invalid_filter());
    }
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
    let cursor = query.pagination.cursor::<Cursor>(PAGE_RESOURCE)?;
    if cursor
        .as_ref()
        .is_some_and(|cursor| cursor.filter != fingerprint)
    {
        return Err(ApiError::invalid_cursor());
    }
    let rows = match tokio::time::timeout(
        crate::READY_DB_TIMEOUT,
        find(
            &state.pool,
            &filters,
            min_duration,
            cursor.as_ref(),
            (limit + 1) as i64,
        ),
    )
    .await
    {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "trace read failed");
            return Err(traces_unavailable());
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "trace read failed");
            return Err(traces_unavailable());
        }
    };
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
    match filters.sort {
        AdminTraceSort::Slowest => {
            sqlx::query_as(
                "SELECT id, trace_id, started_at, COALESCE(route, '') AS route,
                        COALESCE(http_status, 0::smallint) AS http_status, duration_ms, status,
                        COALESCE(span_count, 1) AS span_count, truncated
                 FROM trace_spans
                 WHERE kind = 'request' AND started_at >= now() - interval '720 hours'
                    AND ($1::timestamptz IS NULL OR started_at >= $1)
                    AND ($2::timestamptz IS NULL OR started_at < $2)
                    AND ($3::text IS NULL OR status = $3)
                    AND ($4::text IS NULL OR route = $4)
                    AND ($5::bigint IS NULL OR duration_ms >= $5)
                    AND ($6::bigint IS NULL OR (duration_ms, id) < ($6, $7::bigint))
                 ORDER BY duration_ms DESC, id DESC LIMIT $8",
            )
            .bind(filters.from)
            .bind(filters.to)
            .bind(filters.status.map(AdminTraceStatus::code))
            .bind(filters.route.as_deref())
            .bind(min_duration)
            .bind(cursor.map(|cursor| cursor.duration_ms))
            .bind(cursor.map(|cursor| cursor.id))
            .bind(limit)
            .fetch_all(pool)
            .await
        }
        AdminTraceSort::Newest => {
            sqlx::query_as(
                "SELECT id, trace_id, started_at, COALESCE(route, '') AS route,
                        COALESCE(http_status, 0::smallint) AS http_status, duration_ms, status,
                        COALESCE(span_count, 1) AS span_count, truncated
                 FROM trace_spans
                 WHERE kind = 'request' AND started_at >= now() - interval '720 hours'
                    AND ($1::timestamptz IS NULL OR started_at >= $1)
                    AND ($2::timestamptz IS NULL OR started_at < $2)
                    AND ($3::text IS NULL OR status = $3)
                    AND ($4::text IS NULL OR route = $4)
                    AND ($5::bigint IS NULL OR duration_ms >= $5)
                    AND ($6::timestamptz IS NULL OR (started_at, id) < ($6, $7::bigint))
                 ORDER BY started_at DESC, id DESC LIMIT $8",
            )
            .bind(filters.from)
            .bind(filters.to)
            .bind(filters.status.map(AdminTraceStatus::code))
            .bind(filters.route.as_deref())
            .bind(min_duration)
            .bind(cursor.map(|cursor| cursor.started_at))
            .bind(cursor.map(|cursor| cursor.id))
            .bind(limit)
            .fetch_all(pool)
            .await
        }
    }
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
    let spans = match tokio::time::timeout(crate::READY_DB_TIMEOUT, load).await {
        Ok(Ok(spans)) => spans,
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "trace read failed");
            return Err(traces_unavailable());
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "trace read failed");
            return Err(traces_unavailable());
        }
    };
    if spans.is_empty() {
        return Err(ApiError::not_found());
    }
    Ok(Json(AdminTraceDetail { trace_id, spans }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(n: usize) -> SpanRecord {
        SpanRecord {
            span_id: format!("{n:016x}"),
            parent_span_id: None,
            component: "ai",
            operation: "reply",
            target: None,
            started_at: Utc::now(),
            duration_ms: 1,
            failure: None,
        }
    }

    #[test]
    fn collector_keeps_at_most_the_limit_including_the_request_root() {
        let collector = Collector::default();
        for n in 0..150 {
            collector.push(record(n));
        }
        assert_eq!(lock(&collector.spans).len(), MAX_SPANS_PER_TRACE - 1);
        assert!(collector.truncated.load(Ordering::Relaxed));
        let trace = TraceContext::new_root();
        let rows = rows_for(
            &collector,
            &trace,
            "/api/x",
            200,
            false,
            Duration::from_millis(5),
            Utc::now(),
        );
        assert_eq!(rows.len(), MAX_SPANS_PER_TRACE);
        assert!(rows[0].truncated);
        assert_eq!(rows[0].span_count, Some(MAX_SPANS_PER_TRACE as i32));
    }

    #[test]
    fn keep_rules_match_the_spec() {
        let config = CaptureConfig {
            slow_threshold: Duration::from_millis(2000),
            sample_percent: 1,
        };
        let fast = Duration::from_millis(30);
        assert!(!should_keep(&config, 200, false, fast, 50));
        assert!(should_keep(&config, 500, false, fast, 50), "5xx");
        assert!(should_keep(&config, 200, true, fast, 50), "診斷失敗事件");
        assert!(
            should_keep(&config, 200, false, Duration::from_millis(2000), 50),
            "慢請求"
        );
        assert!(!should_keep(
            &config,
            200,
            false,
            Duration::from_millis(1999),
            50
        ));
        assert!(should_keep(&config, 200, false, fast, 0), "隨機 1%");
        assert!(!should_keep(&config, 200, false, fast, 1));
    }

    #[test]
    fn hourly_cap_resets_each_hour() {
        let cap = HourlyCap::new();
        assert!((0..3).all(|_| cap.take(10, 3)));
        assert!(!cap.take(10, 3));
        assert!(cap.take(11, 3));
    }

    #[test]
    fn capture_config_parses_and_rejects_bad_values() {
        let default = CaptureConfig::parse(None, Some("  ")).unwrap();
        assert_eq!(default, CaptureConfig::default());
        let custom = CaptureConfig::parse(Some("0"), Some("100")).unwrap();
        assert_eq!(custom.slow_threshold, Duration::ZERO);
        assert_eq!(custom.sample_percent, 100);
        for bad in ["-1", "1.5", "abc", "3600001"] {
            assert!(CaptureConfig::parse(Some(bad), None).is_err(), "{bad}");
        }
        for bad in ["101", "-1", "x"] {
            assert!(CaptureConfig::parse(None, Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn ignored_route_matcher_matches_expected_routes() {
        for route in ["/health", "/ready", "/api/admin/metrics"] {
            assert!(is_ignored_route(route), "{route}");
        }
        assert!(!is_ignored_route("/api/conversations"));
        assert!(!is_ignored_route("/api/me"));
    }
}

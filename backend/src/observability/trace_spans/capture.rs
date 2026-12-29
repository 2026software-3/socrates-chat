use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use sqlx::{PgPool, QueryBuilder};
use tokio::sync::Semaphore;

use crate::{
    AppState,
    config::{ConfigError, utf8_env},
    mutex::lock,
    observability::{telemetry::TraceContext, timed_db},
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

/// 這些路由的請求量大又沒有診斷價值，連隨機取樣與慢請求都不收。
#[doc(hidden)]
#[inline]
pub fn is_ignored_route(route: &str) -> bool {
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
        Self::parse(
            utf8_env("TRACE_SLOW_MS")?.as_deref(),
            utf8_env("TRACE_SAMPLE_PERCENT")?.as_deref(),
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
#[doc(hidden)]
#[derive(Default)]
pub struct Collector {
    pub(super) spans: Mutex<Vec<SpanRecord>>,
    pub(super) truncated: AtomicBool,
    failure: AtomicBool,
}

#[doc(hidden)]
pub struct SpanRecord {
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub component: &'static str,
    pub operation: &'static str,
    pub target: Option<String>,
    pub started_at: DateTime<Utc>,
    pub duration_ms: i64,
    pub failure: Option<&'static str>,
}

impl Collector {
    /// 請求內是否發生過需要保存這條 trace 的失敗（診斷失敗事件或 WARN／ERROR 日誌）。
    #[doc(hidden)]
    pub fn failure_seen(&self) -> bool {
        self.failure.load(Ordering::Relaxed)
    }

    #[doc(hidden)]
    pub fn spans_len(&self) -> usize {
        lock(&self.spans).len()
    }

    #[doc(hidden)]
    pub fn is_truncated(&self) -> bool {
        self.truncated.load(Ordering::Relaxed)
    }

    fn is_empty(&self) -> bool {
        lock(&self.spans).is_empty()
    }

    #[doc(hidden)]
    pub fn push(&self, record: SpanRecord) {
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
#[doc(hidden)]
pub fn scope<F: Future>(collector: Arc<Collector>, future: F) -> impl Future<Output = F::Output> {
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
        timed_db(
            WRITE_TIMEOUT,
            "async trace write",
            write(&anchor.state.pool, &anchor.root_trace.trace_id, rows),
        )
        .await;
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

#[doc(hidden)]
pub struct HourlyCap {
    hour: AtomicU64,
    count: AtomicU64,
}

impl HourlyCap {
    #[doc(hidden)]
    pub const fn new() -> Self {
        Self {
            hour: AtomicU64::new(0),
            count: AtomicU64::new(0),
        }
    }

    /// 取得這個小時的一個保存名額；超過上限回 `false`。
    #[doc(hidden)]
    pub fn take(&self, hour: u64, cap: u64) -> bool {
        if self.hour.swap(hour, Ordering::Relaxed) != hour {
            self.count.store(0, Ordering::Relaxed);
        }
        self.count.fetch_add(1, Ordering::Relaxed) < cap
    }
}

#[doc(hidden)]
pub fn should_keep(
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
        timed_db(WRITE_TIMEOUT, "trace write", write(&pool, &trace_id, rows)).await;
    });
}

#[doc(hidden)]
pub struct Row {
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
    pub span_count: Option<i32>,
    pub truncated: bool,
}

#[doc(hidden)]
pub fn rows_for(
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

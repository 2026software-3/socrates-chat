//! WARN／ERROR 事件指紋（F-42.3、S-09.3「追蹤與錯誤事件」）。
//!
//! 取代通用日誌中心：日誌文字無法保證不含個資，所以這裡**不存訊息文字與任何欄位值**。
//! 後端的 `WARN`、`ERROR` 事件只依程式位置（`target` 與來源檔案、行號）歸成指紋，
//! 每分鐘合併寫入資料庫；只存次數、首次與最近出現時間、最近一次的 `trace_id`，
//! 以及白名單欄位 `class` 與 `error_code`（且必須是簡短的識別字）。
//! 只收錄本專案的事件（`target` 以 `socrates_chat_backend` 開頭），第三方套件的事件不收。

use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    routing::get,
};
use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::layer::Context;
use utoipa::{IntoParams, ToSchema};

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    mutex::lock,
    observability::diagnostics::Period,
};

const APP_TARGET_PREFIX: &str = "socrates_chat_backend";
pub(crate) const FLUSH_INTERVAL: Duration = Duration::from_secs(60);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
/// 兩次寫入之間最多暫存的（指紋，小時）組數；超過的丟棄。實際上受程式裡的日誌位置數限制。
const MAX_PENDING_ENTRIES: usize = 2000;
const MAX_UNWRITTEN_ENTRIES_KEPT: usize = 2000;
const ITEM_LIMIT: i64 = 50;
const MAX_LABEL_LEN: usize = 64;

static GLOBAL: LazyLock<Arc<ErrorFingerprints>> = LazyLock::new(Arc::default);

/// 行程共用的聚合器：`logging::init_from_env` 安裝的 Layer 寫入，背景工作定期寫進資料庫。
pub fn global() -> Arc<ErrorFingerprints> {
    GLOBAL.clone()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    level: &'static str,
    target: &'static str,
    file: &'static str,
    line: u32,
}

impl Key {
    fn fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        for part in [self.level, self.target, self.file] {
            hasher.update(part.as_bytes());
            hasher.update([0]);
        }
        hasher.update(self.line.to_be_bytes());
        hasher
            .finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn location(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

struct Entry {
    count: i64,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    last_trace_id: Option<String>,
    class: Option<String>,
    error_code: Option<String>,
}

impl Entry {
    fn merge(&mut self, other: Entry) {
        self.count += other.count;
        self.first_seen = self.first_seen.min(other.first_seen);
        if other.last_seen >= self.last_seen {
            self.last_seen = other.last_seen;
            self.last_trace_id = other.last_trace_id.or(self.last_trace_id.take());
        }
        self.class = other.class.or(self.class.take());
        self.error_code = other.error_code.or(self.error_code.take());
    }
}

#[derive(Default)]
pub struct ErrorFingerprints {
    pending: Mutex<HashMap<(Key, i64), Entry>>,
    dropped_pending: AtomicU64,
    dropped_unwritten: AtomicU64,
}

#[derive(Default)]
struct Fields {
    class: Option<String>,
    error_code: Option<String>,
}

fn safe_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_LABEL_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
}

impl Fields {
    fn take(&mut self, name: &str, value: &str) {
        let slot = match name {
            "class" => &mut self.class,
            "error_code" => &mut self.error_code,
            _ => return,
        };
        if safe_label(value) {
            *slot = Some(value.to_owned());
        }
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.take(field.name(), value);
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if matches!(field.name(), "class" | "error_code") {
            self.take(field.name(), &format!("{value:?}"));
        }
    }
}

impl ErrorFingerprints {
    fn record(&self, key: Key, fields: Fields, trace_id: Option<String>, now: DateTime<Utc>) {
        let hour = now.timestamp().div_euclid(3600);
        let mut pending = lock(&self.pending);
        if pending.len() >= MAX_PENDING_ENTRIES && !pending.contains_key(&(key, hour)) {
            self.dropped_pending.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let entry = pending.entry((key, hour)).or_insert_with(|| Entry {
            count: 0,
            first_seen: now,
            last_seen: now,
            last_trace_id: None,
            class: None,
            error_code: None,
        });
        entry.count += 1;
        entry.last_seen = now;
        entry.last_trace_id = trace_id.or(entry.last_trace_id.take());
        entry.class = fields.class.or(entry.class.take());
        entry.error_code = fields.error_code.or(entry.error_code.take());
    }

    /// 把暫存的計數寫進資料庫；寫入失敗的留在記憶體，下次再寫。全部成功回 `true`。
    pub async fn flush(&self, pool: &PgPool) -> bool {
        self.flush_with_metrics(pool, None).await
    }

    pub(crate) async fn flush_with_metrics(
        &self,
        pool: &PgPool,
        metrics: Option<&crate::observability::metrics::Metrics>,
    ) -> bool {
        if let Some(metrics) = metrics {
            let pending_drops = self.dropped_pending.swap(0, Ordering::Relaxed);
            if pending_drops > 0 {
                metrics.record_error_fingerprint_dropped("pending_overflow", pending_drops);
            }
        }
        let taken = std::mem::take(&mut *lock(&self.pending));
        let mut failed = Vec::new();
        for ((key, hour), entry) in taken {
            match tokio::time::timeout(FLUSH_TIMEOUT, write(pool, &key, hour, &entry)).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(class = %crate::error::db_error_class(&error), "error fingerprint write failed");
                    failed.push(((key, hour), entry));
                }
                Err(_) => {
                    tracing::warn!(class = "timeout", "error fingerprint write failed");
                    failed.push(((key, hour), entry));
                }
            }
        }
        let all_ok = failed.is_empty();
        if !all_ok {
            let mut pending = lock(&self.pending);
            for (slot, entry) in failed {
                if let Some(existing) = pending.get_mut(&slot) {
                    existing.merge(entry);
                    continue;
                }
                if pending.len() < MAX_UNWRITTEN_ENTRIES_KEPT {
                    pending.insert(slot, entry);
                } else {
                    self.dropped_unwritten.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        if let Some(metrics) = metrics {
            let unwritten_drops = self.dropped_unwritten.swap(0, Ordering::Relaxed);
            if unwritten_drops > 0 {
                metrics.record_error_fingerprint_dropped("unwritten_overflow", unwritten_drops);
            }
        }
        all_ok
    }
}

async fn write(pool: &PgPool, key: &Key, hour: i64, entry: &Entry) -> Result<(), sqlx::Error> {
    let Some(hour_start) = DateTime::from_timestamp(hour * 3600, 0) else {
        return Ok(());
    };
    let fingerprint = key.fingerprint();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO error_fingerprints
            (fingerprint, level, target, location, class, error_code, first_seen, last_seen)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (fingerprint) DO UPDATE SET
            first_seen = LEAST(error_fingerprints.first_seen, EXCLUDED.first_seen),
            last_seen = GREATEST(error_fingerprints.last_seen, EXCLUDED.last_seen),
            class = COALESCE(EXCLUDED.class, error_fingerprints.class),
            error_code = COALESCE(EXCLUDED.error_code, error_fingerprints.error_code)",
    )
    .bind(&fingerprint)
    .bind(key.level)
    .bind(key.target.chars().take(200).collect::<String>())
    .bind(key.location().chars().take(200).collect::<String>())
    .bind(entry.class.as_deref())
    .bind(entry.error_code.as_deref())
    .bind(entry.first_seen)
    .bind(entry.last_seen)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO error_fingerprint_hourly (fingerprint, hour, count, last_trace_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (fingerprint, hour) DO UPDATE SET
            count = error_fingerprint_hourly.count + EXCLUDED.count,
            last_trace_id = COALESCE(EXCLUDED.last_trace_id, error_fingerprint_hourly.last_trace_id)",
    )
    .bind(&fingerprint)
    .bind(hour_start)
    .bind(entry.count)
    .bind(entry.last_trace_id.as_deref())
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// 安裝在 `tracing` 訂閱者上，把本專案的 `WARN`、`ERROR` 事件交給聚合器。
pub struct FingerprintLayer {
    fingerprints: Arc<ErrorFingerprints>,
}

impl FingerprintLayer {
    pub fn new(fingerprints: Arc<ErrorFingerprints>) -> Self {
        Self { fingerprints }
    }
}

impl<S: Subscriber> tracing_subscriber::Layer<S> for FingerprintLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let metadata = event.metadata();
        let (level, failure) = match *metadata.level() {
            Level::ERROR => ("error", "log_error"),
            Level::WARN => ("warn", "log_warn"),
            _ => return,
        };
        if !metadata.target().starts_with(APP_TARGET_PREFIX) {
            return;
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        let key = Key {
            level,
            target: metadata.target(),
            file: metadata.file().unwrap_or("unknown"),
            line: metadata.line().unwrap_or(0),
        };
        let trace_id = crate::observability::telemetry::current_trace().map(|trace| trace.trace_id);
        self.fingerprints.record(key, fields, trace_id, Utc::now());
        // 請求內出現 WARN／ERROR：一定保存這條 trace，指紋上的「最近一次 trace」才點得開。
        crate::observability::trace_spans::note_failure(failure);
    }
}

pub(crate) fn spawn(state: &AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(FLUSH_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            crate::observability::telemetry::in_component_span(
                "background_job",
                "error_fingerprint_flush",
                async {
                    let job_metric = state
                        .metrics
                        .track_background_job("error_fingerprint_flush");
                    let ok = global()
                        .flush_with_metrics(&state.pool, Some(&state.metrics))
                        .await;
                    job_metric.finish(if ok { "ok" } else { "failed" });
                },
            )
            .await;
        }
    });
}

pub(crate) async fn purge_expired(pool: &PgPool) -> Result<u64, sqlx::Error> {
    // 過期的指紋連同它的每小時資料一起刪（ON DELETE CASCADE）；還在出現的指紋只刪過期的小時。
    let fingerprints = sqlx::query(
        "DELETE FROM error_fingerprints WHERE last_seen < now() - interval '720 hours'",
    )
    .execute(pool)
    .await?;
    let hours = sqlx::query(
        "DELETE FROM error_fingerprint_hourly WHERE hour < now() - interval '720 hours'",
    )
    .execute(pool)
    .await?;
    Ok(fingerprints.rows_affected() + hours.rows_affected())
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/error-fingerprints", get(list))
        .route_layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FingerprintLevel {
    Warn,
    Error,
}

impl FingerprintLevel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ListQuery {
    #[serde(default)]
    period: Period,
    /// 可選的嚴重度篩選：`warn` 或 `error`
    level: Option<FingerprintLevel>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorFingerprintPoint {
    /// 該小時（或該日，視 `bucket`）的開始時間
    bucket: DateTime<Utc>,
    count: i64,
}

#[derive(FromRow, Serialize, ToSchema)]
pub(crate) struct ErrorFingerprintItem {
    fingerprint: String,
    /// `warn` 或 `error`
    level: String,
    target: String,
    /// 來源檔案與行號
    location: String,
    class: Option<String>,
    error_code: Option<String>,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    /// 所選期間內的次數
    total: i64,
    /// 期間內最近一次出現時所在請求的 trace；該 trace 不一定仍有保存的 span
    last_trace_id: Option<String>,
    #[sqlx(skip)]
    trend: Vec<ErrorFingerprintPoint>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorFingerprintList {
    period: Period,
    /// `trend` 的時間粒度：24 小時與 7 天為 `hour`，30 天為 `day`
    bucket: &'static str,
    items: Vec<ErrorFingerprintItem>,
}

#[derive(FromRow)]
struct TrendRow {
    fingerprint: String,
    bucket: DateTime<Utc>,
    count: i64,
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "error_fingerprints_unavailable",
        "錯誤指紋資料暫時無法讀取",
    )
}

fn zero_fill_trend(
    sparse: &[TrendRow],
    from: DateTime<Utc>,
    now: DateTime<Utc>,
    daily: bool,
) -> Vec<ErrorFingerprintPoint> {
    let trunc = |dt: DateTime<Utc>| -> DateTime<Utc> {
        if daily {
            dt.date_naive()
                .and_hms_opt(0, 0, 0)
                .map_or(dt, |naive| naive.and_utc())
        } else {
            dt.duration_trunc(TimeDelta::hours(1)).unwrap_or(dt)
        }
    };
    let step = if daily {
        TimeDelta::days(1)
    } else {
        TimeDelta::hours(1)
    };
    let start = trunc(from.duration_trunc(TimeDelta::hours(1)).unwrap_or(from));
    let end = trunc(now);
    let counts: HashMap<i64, i64> = sparse
        .iter()
        .map(|row| (trunc(row.bucket).timestamp(), row.count))
        .collect();
    let mut out = Vec::new();
    let mut cursor = start;
    while cursor <= end {
        let ts = cursor.timestamp();
        out.push(ErrorFingerprintPoint {
            bucket: cursor,
            count: counts.get(&ts).copied().unwrap_or(0),
        });
        cursor += step;
    }
    out
}

#[utoipa::path(get, path = "/api/admin/error-fingerprints", tag = "admin",
    params(ListQuery),
    responses((status = 200, description = "依期間內次數由多到少，最多 50 筆", body = ErrorFingerprintList),
              (status = 400, body = ErrorBody), (status = 401, body = ErrorBody),
              (status = 403, body = ErrorBody), (status = 503, body = ErrorBody)))]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<ErrorFingerprintList>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_filter())?;
    let period = query.period;
    let level = query.level.map(FingerprintLevel::as_str);
    let daily = matches!(period, Period::Days30);
    let bucket = if daily { "day" } else { "hour" };
    let now = Utc::now();
    let from = now - chrono::Duration::hours(i64::from(period.hours()));
    let load = async {
        let mut items = sqlx::query_as::<_, ErrorFingerprintItem>(
            "WITH agg AS (
                SELECT h.fingerprint, sum(h.count)::bigint AS total,
                       (array_agg(h.last_trace_id ORDER BY h.hour DESC)
                            FILTER (WHERE h.last_trace_id IS NOT NULL))[1] AS last_trace_id
                FROM error_fingerprint_hourly h
                JOIN error_fingerprints f ON f.fingerprint = h.fingerprint
                WHERE h.hour >= date_trunc('hour', $1::timestamptz)
                  AND h.hour >= now() - interval '720 hours'
                  AND ($3::text IS NULL OR f.level = $3)
                GROUP BY h.fingerprint
                ORDER BY total DESC, h.fingerprint
                LIMIT $2)
             SELECT f.fingerprint, f.level, f.target, f.location, f.class, f.error_code,
                    f.first_seen, f.last_seen, a.total, a.last_trace_id
             FROM agg a JOIN error_fingerprints f USING (fingerprint)
             ORDER BY a.total DESC, f.fingerprint",
        )
        .bind(from)
        .bind(ITEM_LIMIT)
        .bind(level)
        .fetch_all(&state.pool)
        .await?;
        let ids: Vec<String> = items.iter().map(|item| item.fingerprint.clone()).collect();
        let trend = sqlx::query_as::<_, TrendRow>(
            "SELECT fingerprint, date_trunc($2::text, hour) AS bucket, sum(count)::bigint AS count
             FROM error_fingerprint_hourly
             WHERE fingerprint = ANY($1) AND hour >= date_trunc('hour', $3::timestamptz)
               AND hour >= now() - interval '720 hours'
             GROUP BY fingerprint, bucket
             ORDER BY fingerprint, bucket",
        )
        .bind(&ids)
        .bind(bucket)
        .bind(from)
        .fetch_all(&state.pool)
        .await?;
        let mut by_fingerprint: HashMap<String, Vec<TrendRow>> = HashMap::new();
        for row in trend {
            by_fingerprint
                .entry(row.fingerprint.clone())
                .or_default()
                .push(row);
        }
        for item in &mut items {
            let sparse = by_fingerprint.remove(&item.fingerprint).unwrap_or_default();
            item.trend = zero_fill_trend(&sparse, from, now, daily);
        }
        Ok::<_, sqlx::Error>(items)
    };
    let items = match tokio::time::timeout(crate::READY_DB_TIMEOUT, load).await {
        Ok(Ok(items)) => items,
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "error fingerprint read failed");
            return Err(unavailable());
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "error fingerprint read failed");
            return Err(unavailable());
        }
    };
    Ok(Json(ErrorFingerprintList {
        period,
        bucket,
        items,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    fn with_layer<T>(fingerprints: &Arc<ErrorFingerprints>, run: impl FnOnce() -> T) -> T {
        // 在單元測試安裝無輸出的全域訂閱者，避免 callsite 的 interest 被快取成 never（見 logging.rs）。
        let _ = crate::observability::logging::json_subscriber();
        let subscriber =
            tracing_subscriber::registry().with(FingerprintLayer::new(fingerprints.clone()));
        tracing::subscriber::with_default(subscriber, run)
    }

    fn snapshot(
        fingerprints: &ErrorFingerprints,
    ) -> Vec<(Key, i64, Option<String>, Option<String>)> {
        lock(&fingerprints.pending)
            .iter()
            .map(|((key, _), entry)| {
                (
                    *key,
                    entry.count,
                    entry.class.clone(),
                    entry.error_code.clone(),
                )
            })
            .collect()
    }

    #[test]
    fn same_location_is_one_fingerprint_with_a_count() {
        let fingerprints = Arc::new(ErrorFingerprints::default());
        with_layer(&fingerprints, || {
            for _ in 0..1000 {
                tracing::error!(class = "timeout", error_code = "ai_unavailable", "boom");
            }
        });
        let rows = snapshot(&fingerprints);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, 1000);
        assert_eq!(rows[0].2.as_deref(), Some("timeout"));
        assert_eq!(rows[0].3.as_deref(), Some("ai_unavailable"));
        assert_eq!(rows[0].0.level, "error");
    }

    #[test]
    fn only_warn_and_error_events_from_this_crate_are_counted() {
        let fingerprints = Arc::new(ErrorFingerprints::default());
        with_layer(&fingerprints, || {
            tracing::info!("not counted");
            tracing::debug!("not counted");
            tracing::warn!(target: "hyper::proto", "third party");
            tracing::warn!("counted");
        });
        let rows = snapshot(&fingerprints);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.level, "warn");
    }

    #[test]
    fn free_text_never_becomes_a_label() {
        let fingerprints = Arc::new(ErrorFingerprints::default());
        with_layer(&fingerprints, || {
            tracing::warn!(class = "student@example.com", error_code = "has space", "x");
            tracing::warn!(class = %"timeout", "y");
        });
        let mut rows = snapshot(&fingerprints);
        rows.sort_by_key(|row| row.0.line);
        assert_eq!(rows[0].2, None, "含 @ 的值不是識別字");
        assert_eq!(rows[0].3, None, "含空白的值不是識別字");
        assert_eq!(
            rows[1].2.as_deref(),
            Some("timeout"),
            "Display 寫法也要認得"
        );
    }

    #[test]
    fn fingerprint_is_stable_and_distinguishes_location_and_level() {
        let key = Key {
            level: "error",
            target: "socrates_chat_backend::x",
            file: "src/x.rs",
            line: 10,
        };
        assert_eq!(key.fingerprint(), key.fingerprint());
        assert_eq!(key.fingerprint().len(), 16);
        for other in [
            Key { line: 11, ..key },
            Key {
                level: "warn",
                ..key
            },
            Key {
                file: "src/y.rs",
                ..key
            },
        ] {
            assert_ne!(key.fingerprint(), other.fingerprint());
        }
    }

    #[tokio::test]
    async fn an_event_inside_a_request_marks_the_trace_for_keeping() {
        let fingerprints = Arc::new(ErrorFingerprints::default());
        let collector = Arc::new(crate::observability::trace_spans::Collector::default());
        let seen = collector.clone();
        crate::observability::trace_spans::scope(collector, async {
            with_layer(&fingerprints, || tracing::warn!("slow dependency"));
        })
        .await;
        assert!(seen.failure_seen());
    }

    #[test]
    fn zero_fill_trend_produces_dense_hourly_and_daily_buckets() {
        let now = DateTime::parse_from_rfc3339("2026-12-06T12:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let from_24h = now - TimeDelta::hours(24);
        let sparse = vec![TrendRow {
            fingerprint: "fp".into(),
            bucket: DateTime::parse_from_rfc3339("2026-12-05T12:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
            count: 5,
        }];
        let hourly = zero_fill_trend(&sparse, from_24h, now, false);
        assert_eq!(hourly.len(), 25);
        assert_eq!(hourly[0].count, 5);
        assert!(hourly[1..].iter().all(|p| p.count == 0));

        let from_30d = now - TimeDelta::hours(720);
        let daily = zero_fill_trend(&sparse, from_30d, now, true);
        assert_eq!(daily.len(), 31);
        assert_eq!(daily.iter().map(|p| p.count).sum::<i64>(), 5);
    }
}

use std::{
    collections::{BTreeMap, HashMap},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use sqlx::PgPool;

use crate::mutex::lock;

pub(crate) const BUCKET_UPPER_MS: [u64; 9] = [50, 100, 250, 500, 1000, 2000, 3000, 5000, 10000];
const BUCKETS: usize = BUCKET_UPPER_MS.len() + 1;
pub(crate) const FLUSH_INTERVAL: Duration = Duration::from_secs(60);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_UNWRITTEN_HOURS_KEPT: usize = 48;
const SHARDS: usize = 32;

static NEXT_SHARD: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static SHARD_IDX: usize = NEXT_SHARD.fetch_add(1, Ordering::Relaxed) & (SHARDS - 1);
}

#[inline]
fn shard_idx() -> usize {
    SHARD_IDX.with(|&idx| idx)
}

#[derive(Clone, Copy, Default)]
struct Counts {
    total: i64,
    classes: [i64; 4],
    buckets: [i64; BUCKETS],
}

impl Counts {
    fn add(&mut self, other: &Counts) {
        self.total += other.total;
        for (a, b) in self.classes.iter_mut().zip(other.classes) {
            *a += b;
        }
        for (a, b) in self.buckets.iter_mut().zip(other.buckets) {
            *a += b;
        }
    }
}

#[derive(Default)]
struct ShardState {
    hour_secs: i64,
    counts: Counts,
    older: BTreeMap<i64, Counts>,
}

#[repr(align(64))]
#[derive(Default)]
struct CachePaddedShard(std::sync::Mutex<ShardState>);

pub(crate) struct RequestStats {
    shards: Box<[CachePaddedShard]>,
    pending: std::sync::Mutex<BTreeMap<DateTime<Utc>, Counts>>,
}

impl Default for RequestStats {
    fn default() -> Self {
        let mut shards = Vec::with_capacity(SHARDS);
        for _ in 0..SHARDS {
            shards.push(CachePaddedShard::default());
        }
        Self {
            shards: shards.into_boxed_slice(),
            pending: std::sync::Mutex::default(),
        }
    }
}

#[inline]
fn current_hour_secs() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    secs.div_euclid(3600) * 3600
}

#[inline]
fn bucket_index(duration_ms: u64) -> usize {
    if duration_ms <= 50 {
        return 0;
    }
    if duration_ms <= 100 {
        return 1;
    }
    if duration_ms <= 250 {
        return 2;
    }
    if duration_ms <= 500 {
        return 3;
    }
    if duration_ms <= 1000 {
        return 4;
    }
    if duration_ms <= 2000 {
        return 5;
    }
    if duration_ms <= 3000 {
        return 6;
    }
    if duration_ms <= 5000 {
        return 7;
    }
    if duration_ms <= 10000 {
        return 8;
    }
    9
}

impl RequestStats {
    pub(crate) fn record(&self, status: u16, duration_ms: u64) {
        let hour = current_hour_secs();
        let bucket = bucket_index(duration_ms);
        let class = if (200..=599).contains(&status) {
            usize::from(status / 100).checked_sub(2)
        } else {
            None
        };
        let mut shard = lock(&self.shards[shard_idx()].0);
        if shard.hour_secs != hour {
            if shard.counts.total > 0 {
                let prev_hour = shard.hour_secs;
                let prev = std::mem::take(&mut shard.counts);
                shard.older.entry(prev_hour).or_default().add(&prev);
            }
            shard.hour_secs = hour;
        }
        shard.counts.total += 1;
        if let Some(c) = class {
            shard.counts.classes[c] += 1;
        }
        shard.counts.buckets[bucket] += 1;
    }

    fn drain_shards_into(&self, dst: &mut BTreeMap<DateTime<Utc>, Counts>) {
        for padded in &self.shards {
            let mut shard = lock(&padded.0);
            if shard.counts.total > 0 {
                let hour_secs = shard.hour_secs;
                let counts = std::mem::take(&mut shard.counts);
                if let Some(hour) = DateTime::from_timestamp(hour_secs, 0) {
                    dst.entry(hour).or_default().add(&counts);
                }
            }
            if !shard.older.is_empty() {
                let older = std::mem::take(&mut shard.older);
                for (hour_secs, counts) in older {
                    if let Some(hour) = DateTime::from_timestamp(hour_secs, 0) {
                        dst.entry(hour).or_default().add(&counts);
                    }
                }
            }
        }
    }

    pub(crate) async fn flush(&self, pool: &PgPool) -> bool {
        let taken = {
            let mut pending = lock(&self.pending);
            self.drain_shards_into(&mut pending);
            std::mem::take(&mut *pending)
        };
        let mut failed = BTreeMap::new();
        for (hour, counts) in taken {
            match tokio::time::timeout(FLUSH_TIMEOUT, write_hour(pool, hour, &counts)).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(class = %crate::error::db_error_class(&error), "request stats write failed");
                    failed.insert(hour, counts);
                }
                Err(_) => {
                    tracing::warn!("request stats write timed out");
                    failed.insert(hour, counts);
                }
            }
        }
        let all_ok = failed.is_empty();
        if !all_ok {
            let mut pending = lock(&self.pending);
            for (hour, counts) in failed {
                pending.entry(hour).or_default().add(&counts);
            }
            while pending.len() > MAX_UNWRITTEN_HOURS_KEPT {
                pending.pop_first();
            }
        }
        all_ok
    }
}

async fn write_hour(
    pool: &PgPool,
    hour: DateTime<Utc>,
    counts: &Counts,
) -> Result<(), sqlx::Error> {
    let mut query = sqlx::query(
        "INSERT INTO request_stats_hourly (
            hour,
            total,
            status_2xx,
            status_3xx,
            status_4xx,
            status_5xx,
            lat_50ms,
            lat_100ms,
            lat_250ms,
            lat_500ms,
            lat_1000ms,
            lat_2000ms,
            lat_3000ms,
            lat_5000ms,
            lat_10000ms,
            lat_over
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
         ON CONFLICT (hour) DO UPDATE SET
            total = request_stats_hourly.total + EXCLUDED.total,
            status_2xx = request_stats_hourly.status_2xx + EXCLUDED.status_2xx,
            status_3xx = request_stats_hourly.status_3xx + EXCLUDED.status_3xx,
            status_4xx = request_stats_hourly.status_4xx + EXCLUDED.status_4xx,
            status_5xx = request_stats_hourly.status_5xx + EXCLUDED.status_5xx,
            lat_50ms = request_stats_hourly.lat_50ms + EXCLUDED.lat_50ms,
            lat_100ms = request_stats_hourly.lat_100ms + EXCLUDED.lat_100ms,
            lat_250ms = request_stats_hourly.lat_250ms + EXCLUDED.lat_250ms,
            lat_500ms = request_stats_hourly.lat_500ms + EXCLUDED.lat_500ms,
            lat_1000ms = request_stats_hourly.lat_1000ms + EXCLUDED.lat_1000ms,
            lat_2000ms = request_stats_hourly.lat_2000ms + EXCLUDED.lat_2000ms,
            lat_3000ms = request_stats_hourly.lat_3000ms + EXCLUDED.lat_3000ms,
            lat_5000ms = request_stats_hourly.lat_5000ms + EXCLUDED.lat_5000ms,
            lat_10000ms = request_stats_hourly.lat_10000ms + EXCLUDED.lat_10000ms,
            lat_over = request_stats_hourly.lat_over + EXCLUDED.lat_over",
    )
    .bind(hour)
    .bind(counts.total);
    for value in counts.classes.iter().chain(&counts.buckets) {
        query = query.bind(*value);
    }
    query.execute(pool).await.map(|_| ())
}

pub(crate) struct Summary {
    pub total: i64,
    pub server_errors: i64,
    pub p95_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HourlyPoint {
    pub bucket: DateTime<Utc>,
    pub total: i64,
    pub status_2xx: i64,
    pub status_3xx: i64,
    pub status_4xx: i64,
    pub status_5xx: i64,
    pub p95_ms: u64,
}

fn p95_from_buckets(total: i64, buckets: &[i64]) -> u64 {
    if total <= 0 {
        return 0;
    }
    let target = (total * 95 + 99) / 100;
    let mut cumulative = 0;
    for (index, upper) in BUCKET_UPPER_MS.iter().enumerate() {
        cumulative += buckets.get(index).copied().unwrap_or(0);
        if cumulative >= target {
            return *upper;
        }
    }
    *BUCKET_UPPER_MS.last().unwrap_or(&10000)
}

pub(crate) async fn summarize(
    pool: &PgPool,
    period_days: i64,
) -> Result<Option<Summary>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT COALESCE(sum(total), 0)::bigint, COALESCE(sum(status_5xx), 0)::bigint,
                COALESCE(sum(lat_50ms), 0)::bigint,
                COALESCE(sum(lat_100ms), 0)::bigint,
                COALESCE(sum(lat_250ms), 0)::bigint,
                COALESCE(sum(lat_500ms), 0)::bigint,
                COALESCE(sum(lat_1000ms), 0)::bigint,
                COALESCE(sum(lat_2000ms), 0)::bigint,
                COALESCE(sum(lat_3000ms), 0)::bigint,
                COALESCE(sum(lat_5000ms), 0)::bigint,
                COALESCE(sum(lat_10000ms), 0)::bigint
         FROM request_stats_hourly
         WHERE hour >= date_trunc('hour', now() - make_interval(days => $1::int))
           AND hour >= now() - interval '720 hours'",
    )
    .bind(period_days)
    .fetch_one(pool)
    .await?;
    use sqlx::Row;
    let total: i64 = row.try_get(0)?;
    if total == 0 {
        return Ok(None);
    }
    let server_errors: i64 = row.try_get(1)?;
    let mut buckets = Vec::with_capacity(BUCKET_UPPER_MS.len());
    for index in 0..BUCKET_UPPER_MS.len() {
        buckets.push(row.try_get::<i64, _>(index + 2)?);
    }
    let p95_ms = p95_from_buckets(total, &buckets);
    Ok(Some(Summary {
        total,
        server_errors,
        p95_ms,
    }))
}

fn zero_fill_series(
    rows: Vec<HourlyPoint>,
    now: DateTime<Utc>,
    period_days: i64,
    daily: bool,
) -> Vec<HourlyPoint> {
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
    let from = (now - TimeDelta::days(period_days))
        .duration_trunc(TimeDelta::hours(1))
        .unwrap_or(now - TimeDelta::days(period_days));
    let start = trunc(from);
    let end = trunc(now);
    let mut by_ts: HashMap<i64, HourlyPoint> = rows
        .into_iter()
        .map(|point| (trunc(point.bucket).timestamp(), point))
        .collect();
    let mut out = Vec::new();
    let mut cursor = start;
    while cursor <= end {
        let ts = cursor.timestamp();
        out.push(by_ts.remove(&ts).unwrap_or(HourlyPoint {
            bucket: cursor,
            total: 0,
            status_2xx: 0,
            status_3xx: 0,
            status_4xx: 0,
            status_5xx: 0,
            p95_ms: 0,
        }));
        cursor += step;
    }
    out
}

pub(crate) async fn timeseries(
    pool: &PgPool,
    period_days: i64,
) -> Result<(&'static str, Vec<HourlyPoint>), sqlx::Error> {
    let daily = period_days > 7;
    let bucket_unit = if daily { "day" } else { "hour" };
    let now = Utc::now();
    let rows = sqlx::query(
        "SELECT date_trunc($2::text, hour) AS bucket,
                COALESCE(sum(total), 0)::bigint,
                COALESCE(sum(status_2xx), 0)::bigint,
                COALESCE(sum(status_3xx), 0)::bigint,
                COALESCE(sum(status_4xx), 0)::bigint,
                COALESCE(sum(status_5xx), 0)::bigint,
                COALESCE(sum(lat_50ms), 0)::bigint,
                COALESCE(sum(lat_100ms), 0)::bigint,
                COALESCE(sum(lat_250ms), 0)::bigint,
                COALESCE(sum(lat_500ms), 0)::bigint,
                COALESCE(sum(lat_1000ms), 0)::bigint,
                COALESCE(sum(lat_2000ms), 0)::bigint,
                COALESCE(sum(lat_3000ms), 0)::bigint,
                COALESCE(sum(lat_5000ms), 0)::bigint,
                COALESCE(sum(lat_10000ms), 0)::bigint
         FROM request_stats_hourly
         WHERE hour >= date_trunc('hour', now() - make_interval(days => $1::int))
           AND hour >= now() - interval '720 hours'
         GROUP BY bucket
         ORDER BY bucket",
    )
    .bind(period_days)
    .bind(bucket_unit)
    .fetch_all(pool)
    .await?;
    use sqlx::Row;
    let mut sparse = Vec::with_capacity(rows.len());
    for row in rows {
        let bucket: DateTime<Utc> = row.try_get(0)?;
        let total: i64 = row.try_get(1)?;
        let status_2xx: i64 = row.try_get(2)?;
        let status_3xx: i64 = row.try_get(3)?;
        let status_4xx: i64 = row.try_get(4)?;
        let status_5xx: i64 = row.try_get(5)?;
        let mut buckets = Vec::with_capacity(BUCKET_UPPER_MS.len());
        for index in 0..BUCKET_UPPER_MS.len() {
            buckets.push(row.try_get::<i64, _>(index + 6)?);
        }
        sparse.push(HourlyPoint {
            bucket,
            total,
            status_2xx,
            status_3xx,
            status_4xx,
            status_5xx,
            p95_ms: p95_from_buckets(total, &buckets),
        });
    }
    Ok((
        bucket_unit,
        zero_fill_series(sparse, now, period_days, daily),
    ))
}

pub(crate) fn spawn(state: &crate::AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(FLUSH_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            crate::observability::telemetry::in_component_span(
                "background_job",
                "request_stats_flush",
                async {
                    let job_metric = state.metrics.track_background_job("request_stats_flush");
                    let ok = state.request_stats.flush(&state.pool).await;
                    job_metric.finish(if ok { "ok" } else { "failed" });
                },
            )
            .await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_class_and_bucket() {
        let stats = RequestStats::default();
        stats.record(200, 10);
        stats.record(503, 6000);
        stats.record(404, 20000);
        let mut pending = lock(&stats.pending);
        stats.drain_shards_into(&mut pending);
        let counts = pending.values().next().unwrap();
        assert_eq!(counts.total, 3);
        assert_eq!(counts.classes, [1, 0, 1, 1]);
        assert_eq!(counts.buckets[0], 1);
        assert_eq!(counts.buckets[8], 1);
        assert_eq!(counts.buckets[9], 1);
    }

    #[test]
    fn concurrent_sharded_records_aggregate_exact_totals() {
        use std::sync::Arc;
        let stats = Arc::new(RequestStats::default());
        let threads = 8usize;
        let per_thread = 500usize;
        let mut handles = Vec::with_capacity(threads);
        for _ in 0..threads {
            let s = Arc::clone(&stats);
            handles.push(std::thread::spawn(move || {
                for i in 0..per_thread {
                    s.record(if i % 5 == 0 { 500 } else { 200 }, 10);
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let mut pending = lock(&stats.pending);
        stats.drain_shards_into(&mut pending);
        let total: i64 = pending.values().map(|c| c.total).sum();
        let c2xx: i64 = pending.values().map(|c| c.classes[0]).sum();
        let c5xx: i64 = pending.values().map(|c| c.classes[3]).sum();
        assert_eq!(total, (threads * per_thread) as i64);
        assert_eq!(c2xx, (threads * (per_thread - per_thread / 5)) as i64);
        assert_eq!(c5xx, (threads * (per_thread / 5)) as i64);
    }

    #[test]
    fn p95_and_zero_fill_series_work_as_expected() {
        assert_eq!(p95_from_buckets(0, &[0; 9]), 0);
        assert_eq!(p95_from_buckets(100, &[95, 5, 0, 0, 0, 0, 0, 0, 0]), 50);
        assert_eq!(p95_from_buckets(100, &[94, 6, 0, 0, 0, 0, 0, 0, 0]), 100);
        assert_eq!(p95_from_buckets(100, &[0; 9]), 10000);

        let now = DateTime::parse_from_rfc3339("2026-12-06T12:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let point = HourlyPoint {
            bucket: DateTime::parse_from_rfc3339("2026-12-06T10:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
            total: 42,
            status_2xx: 40,
            status_3xx: 0,
            status_4xx: 1,
            status_5xx: 1,
            p95_ms: 250,
        };
        let hourly = zero_fill_series(vec![point.clone()], now, 1, false);
        assert_eq!(hourly.len(), 25);
        assert_eq!(
            hourly
                .iter()
                .find(|p| p.bucket == point.bucket)
                .map(|p| p.total),
            Some(42)
        );
        assert_eq!(hourly.iter().map(|p| p.total).sum::<i64>(), 42);

        let daily = zero_fill_series(vec![point], now, 30, true);
        assert_eq!(daily.len(), 31);
        assert_eq!(daily.iter().map(|p| p.total).sum::<i64>(), 42);
    }
}

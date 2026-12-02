use std::{collections::BTreeMap, time::Duration};

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use sqlx::PgPool;

use crate::mutex::lock;

pub(crate) const BUCKET_UPPER_MS: [u64; 9] = [50, 100, 250, 500, 1000, 2000, 3000, 5000, 10000];
const BUCKETS: usize = BUCKET_UPPER_MS.len() + 1;
pub(crate) const FLUSH_INTERVAL: Duration = Duration::from_secs(60);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_UNWRITTEN_HOURS_KEPT: usize = 48;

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
pub(crate) struct RequestStats {
    pending: std::sync::Mutex<BTreeMap<DateTime<Utc>, Counts>>,
}

fn current_hour() -> DateTime<Utc> {
    Utc::now()
        .duration_trunc(TimeDelta::hours(1))
        .unwrap_or_else(|_| Utc::now())
}

impl RequestStats {
    pub(crate) fn record(&self, status: u16, duration_ms: u64) {
        let mut counts = Counts {
            total: 1,
            ..Counts::default()
        };
        if let 200..=599 = status
            && let Some(class) = usize::from(status / 100).checked_sub(2)
        {
            counts.classes[class] = 1;
        }
        let bucket = BUCKET_UPPER_MS
            .iter()
            .position(|&upper| duration_ms <= upper)
            .unwrap_or(BUCKETS - 1);
        counts.buckets[bucket] = 1;
        lock(&self.pending)
            .entry(current_hour())
            .or_default()
            .add(&counts);
    }

    pub(crate) async fn flush(&self, pool: &PgPool) -> bool {
        let taken = std::mem::take(&mut *lock(&self.pending));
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
                COALESCE(sum(lat_10000ms), 0)::bigint,
                COALESCE(sum(lat_over), 0)::bigint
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
    let target = (total * 95 + 99) / 100;
    let mut cumulative = 0;
    let mut p95_ms = *BUCKET_UPPER_MS.last().expect("buckets");
    for (index, upper) in BUCKET_UPPER_MS.iter().enumerate() {
        cumulative += row.try_get::<i64, _>(index + 2)?;
        if cumulative >= target {
            p95_ms = *upper;
            break;
        }
    }
    Ok(Some(Summary {
        total,
        server_errors,
        p95_ms,
    }))
}

pub(crate) fn spawn(state: &crate::AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(FLUSH_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            crate::telemetry::in_component_span("background_job", "request_stats_flush", async {
                let job_metric = state.metrics.track_background_job("request_stats_flush");
                let ok = state.request_stats.flush(&state.pool).await;
                job_metric.finish(if ok { "ok" } else { "failed" });
            })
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
        let pending = lock(&stats.pending);
        let counts = pending.values().next().unwrap();
        assert_eq!(counts.total, 3);
        assert_eq!(counts.classes, [1, 0, 1, 1]);
        assert_eq!(counts.buckets[0], 1);
        assert_eq!(counts.buckets[8], 1);
        assert_eq!(counts.buckets[9], 1);
    }
}

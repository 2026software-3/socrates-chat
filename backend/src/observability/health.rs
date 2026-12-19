use std::{sync::atomic::Ordering, time::Instant};

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderValue, header},
    routing::get,
};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    observability::request_stats,
};

const DEFAULT_PERIOD_DAYS: i64 = 1;
const MAX_PERIOD_DAYS: i64 = 30;
const STATS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const CLEANUP_STALE_AFTER: TimeDelta = TimeDelta::hours(48);
/// p95 超過這個值（毫秒）算降級；分桶的上限是 3000 的下一格是 5000，所以 > 3000 等於「p95 ≥ 3 秒」。
const SLOW_P95_MS: u64 = 3000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Overall {
    Healthy,
    Degraded,
    Unhealthy,
}

#[derive(Serialize, ToSchema)]
struct DatabaseHealth {
    /// `healthy` 或 `unhealthy`
    status: &'static str,
    response_time_ms: Option<u64>,
}

#[derive(Serialize, ToSchema)]
struct PoolHealth {
    size: u32,
    idle: u32,
    max: u32,
}

#[derive(Serialize, ToSchema)]
struct ProcessHealth {
    started_at: DateTime<Utc>,
    uptime_seconds: i64,
    version: String,
}

#[derive(Serialize, ToSchema)]
struct CleanupHealth {
    last_success_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, ToSchema)]
struct RequestHealth {
    total: i64,
    /// 5xx 佔全部請求的比例（0–1）
    error_5xx_ratio: f64,
    /// 耗時分桶估算的 p95（毫秒，分桶上限；超過 10 秒時為 10000）
    p95_ms: u64,
}

#[derive(Serialize, ToSchema)]
struct HealthView {
    status: Overall,
    period_days: i64,
    database: DatabaseHealth,
    services: crate::observability::service_monitor::ServiceSummary,
    pool: PoolHealth,
    process: ProcessHealth,
    maintenance: bool,
    cleanup: CleanupHealth,
    /// 統計讀取失敗時為 `false`，`requests` 為 `null`
    stats_available: bool,
    /// 期間內沒有請求，或統計讀取失敗時為 `null`
    requests: Option<RequestHealth>,
    /// 尚未處理的客訴數（讀取失敗或資料庫不可用時為 `null`）
    open_complaints: Option<i64>,
    /// 期間內出現過 `error` 級別的錯誤指紋數（讀取失敗或資料庫不可用時為 `null`）
    active_error_fingerprints: Option<i64>,
}

#[derive(Serialize, ToSchema)]
struct HourlyRequestPoint {
    bucket: DateTime<Utc>,
    total: i64,
    status_2xx: i64,
    status_3xx: i64,
    status_4xx: i64,
    status_5xx: i64,
    p95_ms: u64,
}

#[derive(FromRow, Serialize, ToSchema)]
struct DiagnosticBreakdownItem {
    kind: String,
    failure_class: String,
    count: i64,
}

#[derive(Serialize, ToSchema)]
struct HealthTimeseriesView {
    period_days: i64,
    /// `hour`（1 天、7 天）或 `day`（30 天）
    bucket: &'static str,
    requests_available: bool,
    requests: Vec<HourlyRequestPoint>,
    diagnostics_available: bool,
    diagnostic_breakdown: Vec<DiagnosticBreakdownItem>,
}

#[derive(Deserialize)]
struct HealthQuery {
    period_days: Option<i64>,
}

pub(crate) struct Inputs {
    pub database_up: bool,
    pub peripheral_unhealthy: bool,
    pub requests: Option<(i64, i64, u64)>,
    pub cleanup_stale: bool,
}

pub(crate) fn overall(input: &Inputs) -> Overall {
    let (total, errors, p95) = input.requests.unwrap_or((0, 0, 0));
    if !input.database_up || errors * 20 >= total.max(1) && total > 0 {
        return Overall::Unhealthy;
    }
    if input.peripheral_unhealthy
        || (total > 0 && errors * 100 >= total)
        || p95 > SLOW_P95_MS
        || input.cleanup_stale
    {
        return Overall::Degraded;
    }
    Overall::Healthy
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/health", get(health))
        .route("/api/admin/health/timeseries", get(timeseries))
        .route_layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
}

fn parse_period_days(query: Result<Query<HealthQuery>, QueryRejection>) -> Result<i64, ApiError> {
    query
        .ok()
        .map(|Query(query)| query.period_days.unwrap_or(DEFAULT_PERIOD_DAYS))
        .filter(|days| (1..=MAX_PERIOD_DAYS).contains(days))
        .ok_or_else(|| ApiError::bad_request("invalid_health_period", "期間須介於 1 至 30 天"))
}

#[utoipa::path(get, path = "/api/admin/health", tag = "admin",
    params(("period_days" = Option<i64>, Query, description = "1–30 days, defaults to 1")),
    responses((status = 200, body = HealthView), (status = 400, body = ErrorBody),
              (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
async fn health(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<HealthQuery>, QueryRejection>,
) -> Result<Json<HealthView>, ApiError> {
    let period_days = parse_period_days(query)?;

    let started = Instant::now();
    let database_up = matches!(crate::probe_database(&state.pool).await, Ok(Ok(_)));
    let database = DatabaseHealth {
        status: if database_up { "healthy" } else { "unhealthy" },
        response_time_ms: database_up
            .then(|| u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)),
    };

    let (stats, maintenance, open_complaints, active_error_fingerprints, _) = tokio::join!(
        async {
            if !database_up {
                return Err(());
            }
            match tokio::time::timeout(
                STATS_TIMEOUT,
                request_stats::summarize(&state.pool, period_days),
            )
            .await
            {
                Ok(Ok(summary)) => Ok(summary),
                Ok(Err(error)) => {
                    tracing::warn!(class = %crate::error::db_error_class(&error), "request stats read failed");
                    Err(())
                }
                Err(_) => {
                    tracing::warn!("request stats read timed out");
                    Err(())
                }
            }
        },
        async { database_up && state.maintenance.is_on(&state.pool).await },
        async {
            if !database_up {
                return None;
            }
            tokio::time::timeout(
                STATS_TIMEOUT,
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*)::bigint FROM complaints WHERE status = 'open'",
                )
                .fetch_one(&state.pool),
            )
            .await
            .ok()
            .and_then(Result::ok)
        },
        async {
            if !database_up {
                return None;
            }
            tokio::time::timeout(
                STATS_TIMEOUT,
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(DISTINCT h.fingerprint)::bigint
                     FROM error_fingerprint_hourly h
                     JOIN error_fingerprints f USING (fingerprint)
                     WHERE f.level = 'error'
                       AND h.hour >= date_trunc('hour', now() - make_interval(days => $1::int))
                       AND h.hour >= now() - interval '720 hours'",
                )
                .bind(period_days)
                .fetch_one(&state.pool),
            )
            .await
            .ok()
            .and_then(Result::ok)
        },
        async {
            if database_up {
                let (nodes, service_nodes) = tokio::join!(
                    state.voice_nodes.all(&state),
                    state.voice_service_nodes.all(&state.pool),
                );
                state.service_monitor.sync_voice(
                    &nodes,
                    &service_nodes,
                    state.voice_service_nodes.insecure_node_http(),
                );
            }
        },
    );
    let stats_available = stats.is_ok();
    let summary = stats.ok().flatten();

    let services = state.service_monitor.summary();
    let now = Utc::now();
    let started_at = state.process_started_at;
    let last_cleanup = match state.last_cleanup.load(Ordering::Relaxed) {
        0 => None,
        seconds => DateTime::from_timestamp(seconds, 0),
    };
    let cleanup_stale = now - last_cleanup.unwrap_or(started_at) > CLEANUP_STALE_AFTER;

    let status = overall(&Inputs {
        database_up,
        peripheral_unhealthy: services.unhealthy > 0,
        requests: summary
            .as_ref()
            .map(|s| (s.total, s.server_errors, s.p95_ms)),
        cleanup_stale,
    });

    Ok(Json(HealthView {
        status,
        period_days,
        database,
        services,
        pool: PoolHealth {
            size: state.pool.size(),
            idle: u32::try_from(state.pool.num_idle()).unwrap_or(u32::MAX),
            max: state.pool.options().get_max_connections(),
        },
        process: ProcessHealth {
            started_at,
            uptime_seconds: (now - started_at).num_seconds().max(0),
            version: state.version.clone(),
        },
        maintenance,
        cleanup: CleanupHealth {
            last_success_at: last_cleanup,
        },
        stats_available,
        requests: summary.map(|s| RequestHealth {
            total: s.total,
            error_5xx_ratio: s.server_errors as f64 / s.total as f64,
            p95_ms: s.p95_ms,
        }),
        open_complaints,
        active_error_fingerprints,
    }))
}

#[utoipa::path(get, path = "/api/admin/health/timeseries", tag = "admin",
    params(("period_days" = Option<i64>, Query, description = "1–30 days, defaults to 1")),
    responses((status = 200, body = HealthTimeseriesView), (status = 400, body = ErrorBody),
              (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
async fn timeseries(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<HealthQuery>, QueryRejection>,
) -> Result<Json<HealthTimeseriesView>, ApiError> {
    let period_days = parse_period_days(query)?;
    let default_bucket = if period_days > 7 { "day" } else { "hour" };
    let (req_res, diag_res) = tokio::join!(
        tokio::time::timeout(
            STATS_TIMEOUT,
            request_stats::timeseries(&state.pool, period_days)
        ),
        tokio::time::timeout(
            STATS_TIMEOUT,
            sqlx::query_as::<_, DiagnosticBreakdownItem>(
                "SELECT kind, failure_class, count(*)::bigint AS count
                 FROM diagnostic_events
                 WHERE failure_class IS NOT NULL
                   AND occurred_at >= now() - make_interval(days => $1::int)
                   AND occurred_at >= now() - interval '720 hours'
                 GROUP BY kind, failure_class
                 ORDER BY count DESC, kind, failure_class",
            )
            .bind(period_days)
            .fetch_all(&state.pool),
        ),
    );
    let (requests_available, bucket, requests) = match req_res {
        Ok(Ok((bucket, points))) => (
            true,
            bucket,
            points
                .into_iter()
                .map(|p| HourlyRequestPoint {
                    bucket: p.bucket,
                    total: p.total,
                    status_2xx: p.status_2xx,
                    status_3xx: p.status_3xx,
                    status_4xx: p.status_4xx,
                    status_5xx: p.status_5xx,
                    p95_ms: p.p95_ms,
                })
                .collect(),
        ),
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "request timeseries read failed");
            (false, default_bucket, Vec::new())
        }
        Err(_) => {
            tracing::warn!("request timeseries read timed out");
            (false, default_bucket, Vec::new())
        }
    };
    let (diagnostics_available, diagnostic_breakdown) = match diag_res {
        Ok(Ok(rows)) => (true, rows),
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "diagnostic breakdown read failed");
            (false, Vec::new())
        }
        Err(_) => {
            tracing::warn!("diagnostic breakdown read timed out");
            (false, Vec::new())
        }
    };
    Ok(Json(HealthTimeseriesView {
        period_days,
        bucket,
        requests_available,
        requests,
        diagnostics_available,
        diagnostic_breakdown,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> Inputs {
        Inputs {
            database_up: true,
            peripheral_unhealthy: false,
            requests: Some((1000, 0, 100)),
            cleanup_stale: false,
        }
    }

    #[test]
    fn thresholds() {
        assert_eq!(overall(&inputs()), Overall::Healthy);
        let with = |f: &dyn Fn(&mut Inputs)| {
            let mut i = inputs();
            f(&mut i);
            overall(&i)
        };
        assert_eq!(with(&|i| i.database_up = false), Overall::Unhealthy);
        assert_eq!(
            with(&|i| i.requests = Some((100, 5, 100))),
            Overall::Unhealthy
        );
        assert_eq!(
            with(&|i| i.requests = Some((100, 4, 100))),
            Overall::Degraded
        );
        assert_eq!(
            with(&|i| i.requests = Some((100, 1, 100))),
            Overall::Degraded
        );
        assert_eq!(
            with(&|i| i.requests = Some((1000, 9, 100))),
            Overall::Healthy
        );
        assert_eq!(
            with(&|i| i.requests = Some((100, 0, 3000))),
            Overall::Healthy
        );
        assert_eq!(
            with(&|i| i.requests = Some((100, 0, 5000))),
            Overall::Degraded
        );
        assert_eq!(with(&|i| i.peripheral_unhealthy = true), Overall::Degraded);
        assert_eq!(with(&|i| i.cleanup_stale = true), Overall::Degraded);
        assert_eq!(with(&|i| i.requests = None), Overall::Healthy);
    }
}

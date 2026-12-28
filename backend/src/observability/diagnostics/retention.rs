use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use sqlx::PgPool;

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

pub fn spawn_retention(pool: PgPool, last_success: Arc<AtomicI64>) {
    spawn_retention_with_metrics(pool, last_success, Arc::default());
}

pub(crate) fn spawn_retention_with_metrics(
    pool: PgPool,
    last_success: Arc<AtomicI64>,
    metrics: Arc<crate::observability::metrics::Metrics>,
) {
    tokio::spawn(async move {
        let mut daily = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
        daily.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            daily.tick().await;
            crate::observability::telemetry::in_component_span(
                "background_job",
                "diagnostic_cleanup",
                async {
                    let job_metric = metrics.track_background_job("diagnostic_cleanup");
                    match purge_expired(&pool).await {
                        Ok(deleted) => {
                            last_success.store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
                            tracing::info!(deleted, "diagnostic retention cleanup completed");
                            job_metric.finish("ok");
                        }
                        Err(error) => {
                            tracing::warn!(
                                class = %crate::error::db_error_class(&error),
                                "diagnostic retention cleanup failed"
                            );
                            job_metric.finish("failed");
                        }
                    }
                },
            )
            .await;
        }
    });
}

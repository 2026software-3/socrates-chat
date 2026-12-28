//! 可觀測性：日誌、追蹤、指標、錯誤指紋、請求統計、診斷、健康檢查與稽核紀錄。

use std::{collections::HashMap, future::Future, time::Duration};

use chrono::{DateTime, DurationRound, TimeDelta, Utc};

#[doc(hidden)]
pub mod access_log;
pub mod audit;
pub mod diagnostics;
pub mod error_fingerprints;
pub mod health;
pub mod logging;
pub mod metrics;
pub mod request_stats;
pub mod service_monitor;
pub mod telemetry;
pub mod trace_spans;

/// 執行具逾時上限的資料庫操作；失敗或逾時時記錄固定錯誤分類的 `WARN` 並回傳 `None`。
pub(crate) async fn timed_db<T>(
    timeout: Duration,
    op_name: &'static str,
    fut: impl Future<Output = Result<T, sqlx::Error>>,
) -> Option<T> {
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(value)) => Some(value),
        Ok(Err(error)) => {
            tracing::warn!(
                class = %crate::error::db_error_class(&error),
                operation = op_name,
                "{op_name} failed"
            );
            None
        }
        Err(_) => {
            tracing::warn!(class = "timeout", operation = op_name, "{op_name} failed");
            None
        }
    }
}

/// 以小時或日為單位補齊時間序列的空白區間（`from` 至 `now`，含頭尾）。
pub(crate) fn zero_fill_buckets<T>(
    items: impl IntoIterator<Item = T>,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
    daily: bool,
    bucket_of: impl Fn(&T) -> DateTime<Utc>,
    zero: impl Fn(DateTime<Utc>) -> T,
) -> Vec<T> {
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
    let mut by_ts: HashMap<i64, T> = items
        .into_iter()
        .map(|item| (trunc(bucket_of(&item)).timestamp(), item))
        .collect();
    let mut out = Vec::new();
    let mut cursor = start;
    while cursor <= end {
        let ts = cursor.timestamp();
        out.push(by_ts.remove(&ts).unwrap_or_else(|| zero(cursor)));
        cursor += step;
    }
    out
}

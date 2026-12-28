//! 啟動時對外部依賴（資料庫）的有上限重試。
//!
//! 主機重開機時網路與 DNS 可能還沒就緒，第一次連線失敗不代表之後也會失敗。這裡以指數退避重試，
//! 每次失敗記一筆 WARN（只帶分類，不帶錯誤內容）；從第一次嘗試起算的真實時間
//! 超過預算就放棄，由呼叫端以錯誤結束程序，交給容器的重啟策略處理。
//! 不可能靠重試解決的錯誤（例如 migration 的 SQL 錯誤、版本不符）會立即失敗。

use std::{future::Future, time::Duration};

use sqlx::{PgPool, migrate::MigrateError, postgres::PgPoolOptions};
use tokio::time::{Instant, sleep, timeout};

use crate::error::db_error_class;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// 第一次失敗後等待的時間，之後每次加倍，直到 `max_backoff`。
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    /// 單次嘗試的逾時。`None` 表示不逾時。
    pub attempt_timeout: Option<Duration>,
    /// 從第一次嘗試起算的總時間上限，超過後不再開始新的嘗試。
    /// 有逾時的嘗試會截在這個時間內；沒有逾時的嘗試只受「不再開始新嘗試」的限制。
    pub budget: Duration,
}

/// 啟動時連資料庫：單次最多 10 秒，從第一次嘗試起算約 2 分鐘內放棄。
pub const DATABASE_CONNECT: RetryPolicy = RetryPolicy {
    initial_backoff: Duration::from_secs(1),
    max_backoff: Duration::from_secs(16),
    attempt_timeout: Some(Duration::from_secs(10)),
    budget: Duration::from_secs(120),
};

/// 啟動時執行 migration：只在連線類錯誤時重試，且不設單次逾時。
pub const MIGRATIONS: RetryPolicy = RetryPolicy {
    initial_backoff: Duration::from_secs(1),
    max_backoff: Duration::from_secs(16),
    attempt_timeout: None,
    budget: Duration::from_secs(120),
};

/// 依 `policy` 重試 `attempt`，直到成功、遇到不可重試的錯誤，或超過總時間預算。
///
/// `classify` 與 `retryable` 只看錯誤，失敗時回傳最後一次失敗的分類（逾時為 `timeout`），
/// 不回傳錯誤本身。
pub async fn retry_with_backoff<T, E, F, Fut>(
    policy: RetryPolicy,
    label: &'static str,
    classify: impl Fn(&E) -> String,
    retryable: impl Fn(&E) -> bool,
    mut attempt: F,
) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let started = Instant::now();
    let mut backoff = policy.initial_backoff;
    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        let remaining = policy.budget.saturating_sub(started.elapsed());
        // `None` 是逾時，`Some` 是嘗試的結果
        let outcome = match policy.attempt_timeout {
            Some(per_attempt) => timeout(per_attempt.min(remaining), attempt()).await.ok(),
            None => Some(attempt().await),
        };
        let (class, may_retry) = match outcome {
            Some(Ok(value)) => return Ok(value),
            Some(Err(error)) => (classify(&error), retryable(&error)),
            None => ("timeout".to_owned(), true),
        };
        let wait = backoff;
        if !may_retry || started.elapsed() + wait >= policy.budget {
            tracing::error!(
                dependency = label,
                attempts,
                class = %class,
                retryable = may_retry,
                "startup dependency failed, giving up"
            );
            return Err(class);
        }
        tracing::warn!(
            dependency = label,
            attempt = attempts,
            class = %class,
            retry_in_secs = wait.as_secs(),
            "dependency unavailable during startup, retrying"
        );
        sleep(wait).await;
        backoff = (backoff * 2).min(policy.max_backoff);
    }
}

/// 連線類錯誤：連不上、連線被切斷、連線池逾時。SQL 錯誤與認證錯誤不算。
pub fn is_connection_error(error: &sqlx::Error) -> bool {
    matches!(
        error,
        sqlx::Error::Io(_)
            | sqlx::Error::Tls(_)
            | sqlx::Error::PoolTimedOut
            | sqlx::Error::PoolClosed
            | sqlx::Error::WorkerCrashed
    )
}

/// 建立資料庫連線池（啟動用）。連線池的其餘設定與原本的 `PgPoolOptions::connect` 相同。
pub async fn connect_database(url: &str, max_connections: u32) -> Result<PgPool, String> {
    retry_with_backoff(
        DATABASE_CONNECT,
        "database",
        db_error_class,
        |_| true,
        || async {
            PgPoolOptions::new()
                .max_connections(max_connections)
                .connect(url)
                .await
        },
    )
    .await
}

/// 執行內嵌的 migration（`RUN_MIGRATIONS=true`）。每個 migration 在交易中執行，連線中斷時交易回滾，
/// 重試時會從尚未記錄的 migration 繼續。repo 內的 migration 都在交易中，沒有 `CONCURRENTLY` 這類不能重跑的語句。
pub async fn run_migrations(pool: &PgPool) -> Result<(), String> {
    retry_with_backoff(
        MIGRATIONS,
        "migrations",
        migration_class,
        migration_is_retryable,
        || async { sqlx::migrate!().run(pool).await },
    )
    .await
}

#[doc(hidden)]
pub fn migration_class(error: &MigrateError) -> String {
    match migration_sql_error(error) {
        Some(inner) => db_error_class(inner),
        None => "migration".to_owned(),
    }
}

#[doc(hidden)]
pub fn migration_is_retryable(error: &MigrateError) -> bool {
    migration_sql_error(error).is_some_and(is_connection_error)
}

fn migration_sql_error(error: &MigrateError) -> Option<&sqlx::Error> {
    match error {
        MigrateError::Execute(inner) | MigrateError::ExecuteMigration(inner, _) => Some(inner),
        _ => None,
    }
}

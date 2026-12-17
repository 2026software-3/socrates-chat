//! 啟動時對外部依賴（資料庫）的有上限重試。
//!
//! 主機重開機時網路與 DNS 可能還沒就緒，第一次連線失敗不代表之後也會失敗。這裡以指數退避重試，
//! 每次失敗記一筆 WARN（只帶分類，不帶錯誤內容，避免連線字串進日誌）；從第一次嘗試起算的真實時間
//! 超過預算就放棄，由呼叫端以錯誤結束程序，交給容器的重啟策略處理。

use std::{future::Future, time::Duration};

use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::time::{Instant, sleep, timeout};

use crate::error::db_error_class;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// 第一次失敗後等待的時間，之後每次加倍，直到 `max_backoff`。
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    /// 單次嘗試的逾時。嘗試卡住時（例如防火牆丟棄封包）不會無限等。
    pub attempt_timeout: Duration,
    /// 從第一次嘗試起算的總時間上限。不再開始新的嘗試，進行中的嘗試也會截在這個時間內。
    pub budget: Duration,
}

/// 啟動時連資料庫：單次最多 10 秒，從第一次嘗試起算約 2 分鐘內放棄。
pub const DATABASE_CONNECT: RetryPolicy = RetryPolicy {
    initial_backoff: Duration::from_secs(1),
    max_backoff: Duration::from_secs(16),
    attempt_timeout: Duration::from_secs(10),
    budget: Duration::from_secs(120),
};

/// 依 `policy` 重試 `attempt`，直到成功或超過總時間預算。
///
/// 失敗時回傳最後一次失敗的分類（`classify` 的結果，或逾時的 `timeout`），不回傳錯誤本身，
/// 讓呼叫端不會把上游的訊息（可能含連線字串）帶進日誌。
pub async fn retry_with_backoff<T, E, F, Fut>(
    policy: RetryPolicy,
    label: &'static str,
    classify: impl Fn(&E) -> String,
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
        let limit = policy.attempt_timeout.min(remaining);
        let class = match timeout(limit, attempt()).await {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(error)) => classify(&error),
            Err(_) => "timeout".to_owned(),
        };
        let wait = backoff;
        if started.elapsed() + wait >= policy.budget {
            tracing::error!(
                dependency = label,
                attempts,
                class = %class,
                "dependency still unavailable, giving up on startup"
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

/// 建立資料庫連線池（啟動用）。連線池的其餘設定與原本的 `PgPoolOptions::connect` 相同。
pub async fn connect_database(url: &str, max_connections: u32) -> Result<PgPool, String> {
    retry_with_backoff(DATABASE_CONNECT, "database", db_error_class, || async {
        PgPoolOptions::new()
            .max_connections(max_connections)
            .connect(url)
            .await
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    use super::*;

    /// 測試使用虛擬時鐘（`start_paused`），等待與逾時都是確定性的，數字可以精確斷言。
    const POLICY: RetryPolicy = RetryPolicy {
        initial_backoff: Duration::from_secs(1),
        max_backoff: Duration::from_secs(4),
        attempt_timeout: Duration::from_secs(10),
        budget: Duration::from_secs(40),
    };

    fn classify(e: &&'static str) -> String {
        (*e).to_owned()
    }

    #[tokio::test(start_paused = true)]
    async fn returns_first_success_without_retrying() {
        let calls = Arc::new(AtomicU32::new(0));
        let counter = calls.clone();
        let result = retry_with_backoff(POLICY, "test", classify, move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok::<_, &'static str>(7)
            }
        })
        .await;
        assert_eq!(result, Ok(7));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn recovers_after_transient_failures() {
        let calls = Arc::new(AtomicU32::new(0));
        let counter = calls.clone();
        let result = retry_with_backoff(POLICY, "test", classify, move || {
            let counter = counter.clone();
            async move {
                let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
                if n < 3 { Err("name resolution") } else { Ok(n) }
            }
        })
        .await;
        assert_eq!(result, Ok(3));
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_after_budget_and_reports_last_class() {
        let calls = Arc::new(AtomicU32::new(0));
        let counter = calls.clone();
        let result: Result<(), String> = retry_with_backoff(POLICY, "test", classify, move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>("network unreachable")
            }
        })
        .await;
        assert_eq!(result, Err("network unreachable".to_owned()));
        // 嘗試發生在 t = 0,1,3,7,11,…,35,39 秒（等待 1、2、4，之後上限 4）。
        // t = 39 時再等 4 秒就到 43 秒，超過 40 秒預算，所以共 12 次。
        assert_eq!(calls.load(Ordering::SeqCst), 12);
    }

    #[tokio::test(start_paused = true)]
    async fn hung_attempt_is_cut_off_and_classified_as_timeout() {
        let calls = Arc::new(AtomicU32::new(0));
        let counter = calls.clone();
        let result: Result<(), String> = retry_with_backoff(POLICY, "test", classify, move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<Result<(), &'static str>>().await
            }
        })
        .await;
        assert_eq!(result, Err("timeout".to_owned()));
        // 嘗試各佔 10 秒：0–10、等 1、11–21、等 2、23–33、等 4、37–40（截在預算內）後放棄
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn backoff_doubles_and_is_capped() {
        let policy = RetryPolicy {
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(2),
            attempt_timeout: Duration::from_secs(1),
            budget: Duration::from_secs(10),
        };
        // 等待序列為 1、2、2（上限 2）：嘗試在 t = 0,1,3,5,7,9 秒，t = 9 再等 2 秒就到預算。
        // 若沒有上限（1、2、4）只有 4 次；若不加倍（恆為 1）次數會更多。
        let calls = Arc::new(AtomicU32::new(0));
        let counter = calls.clone();
        let result: Result<(), String> = retry_with_backoff(policy, "test", classify, move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>("refused")
            }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 6);
    }
}

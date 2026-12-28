use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use socrates_chat_backend::startup_retry::{
    RetryPolicy, is_connection_error, migration_class, migration_is_retryable, retry_with_backoff,
};
use sqlx::migrate::MigrateError;

/// 測試使用虛擬時鐘（`start_paused`），等待與逾時都是確定性的，數字可以精確斷言。
const POLICY: RetryPolicy = RetryPolicy {
    initial_backoff: Duration::from_secs(1),
    max_backoff: Duration::from_secs(4),
    attempt_timeout: Some(Duration::from_secs(10)),
    budget: Duration::from_secs(40),
};

fn classify(e: &&'static str) -> String {
    (*e).to_owned()
}

fn always(_: &&'static str) -> bool {
    true
}

#[tokio::test(start_paused = true)]
async fn returns_first_success_without_retrying() {
    let calls = Arc::new(AtomicU32::new(0));
    let counter = calls.clone();
    let result = retry_with_backoff(POLICY, "test", classify, always, move || {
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
    let result = retry_with_backoff(POLICY, "test", classify, always, move || {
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
async fn non_retryable_error_fails_on_the_first_attempt() {
    let calls = Arc::new(AtomicU32::new(0));
    let counter = calls.clone();
    let result: Result<(), String> = retry_with_backoff(
        POLICY,
        "test",
        classify,
        |_: &&'static str| false,
        move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>("syntax error")
            }
        },
    )
    .await;
    assert_eq!(result, Err("syntax error".to_owned()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn gives_up_after_budget_and_reports_last_class() {
    let calls = Arc::new(AtomicU32::new(0));
    let counter = calls.clone();
    let result: Result<(), String> =
        retry_with_backoff(POLICY, "test", classify, always, move || {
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
    let result: Result<(), String> =
        retry_with_backoff(POLICY, "test", classify, always, move || {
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
        attempt_timeout: Some(Duration::from_secs(1)),
        budget: Duration::from_secs(10),
    };
    // 等待序列為 1、2、2（上限 2）：嘗試在 t = 0,1,3,5,7,9 秒，t = 9 再等 2 秒就到預算。
    // 若沒有上限（1、2、4）只有 4 次；若不加倍（恆為 1）次數會更多。
    let calls = Arc::new(AtomicU32::new(0));
    let counter = calls.clone();
    let result: Result<(), String> =
        retry_with_backoff(policy, "test", classify, always, move || {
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

#[test]
fn only_connection_level_sql_errors_are_retryable() {
    assert!(is_connection_error(&sqlx::Error::PoolTimedOut));
    assert!(is_connection_error(&sqlx::Error::Io(
        std::io::Error::other("connection reset")
    )));
    assert!(!is_connection_error(&sqlx::Error::RowNotFound));
    assert!(!is_connection_error(&sqlx::Error::Protocol(
        "unexpected message".to_owned()
    )));
}

#[test]
fn migration_errors_are_retryable_only_when_the_connection_failed() {
    let connection = MigrateError::Execute(sqlx::Error::PoolTimedOut);
    assert!(migration_is_retryable(&connection));
    let mid_migration = MigrateError::ExecuteMigration(
        sqlx::Error::Io(std::io::Error::other("broken pipe")),
        20261001000000,
    );
    assert!(migration_is_retryable(&mid_migration));
    let sql = MigrateError::ExecuteMigration(sqlx::Error::RowNotFound, 20261001000000);
    assert!(!migration_is_retryable(&sql));
    assert!(!migration_is_retryable(&MigrateError::VersionMismatch(1)));
    assert_eq!(
        migration_class(&MigrateError::VersionMismatch(1)),
        "migration"
    );
}

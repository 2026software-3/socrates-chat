use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use sqlx::{PgPool, postgres::PgPoolOptions};
use uuid::Uuid;

use super::initialize_language;

/// 只有一條連線的連線池，每次從池裡取連線就記一次。直接用 `&PgPool` 執行的每條語句
/// 取一次連線，所以次數就是登入熱路徑的資料庫往返次數。
async fn counting_pool(pool: &PgPool) -> (PgPool, Arc<AtomicUsize>) {
    let acquires = Arc::new(AtomicUsize::new(0));
    let counter = acquires.clone();
    let counting = PgPoolOptions::new()
        .max_connections(1)
        // flaky-ok: 只給這個測試用的獨立單連線池（不與背景任務共用），取用次數只來自這裡的語句，與機器快慢無關
        .before_acquire(move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(true) })
        })
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    acquires.store(0, Ordering::SeqCst);
    (counting, acquires)
}

async fn seed_user(pool: &PgPool) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (email) VALUES ('lang@example.com') RETURNING id")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// 等到至少一條連線卡在列鎖上（輸家已開始等贏家 commit）。與 tests/common 的同名輔助函式相同。
async fn wait_until_blocked_on_lock(pool: &PgPool) {
    for _ in 0..1000 {
        let blocked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if blocked > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("沒有任何連線卡在鎖上");
}

#[sqlx::test]
async fn initialize_language_costs_one_round_trip_after_the_first_login(pool: PgPool) {
    let user = seed_user(&pool).await;
    let (counting, acquires) = counting_pool(&pool).await;

    let first = initialize_language(&counting, user, "es").await.unwrap();
    assert_eq!(first, "es");
    assert_eq!(
        acquires.swap(0, Ordering::SeqCst),
        2,
        "first login: read + set"
    );

    let later = initialize_language(&counting, user, "en").await.unwrap();
    assert_eq!(later, "es");
    assert_eq!(acquires.swap(0, Ordering::SeqCst), 1, "later logins");
}

#[sqlx::test]
async fn racing_first_logins_both_return_the_committed_language(pool: PgPool) {
    let user = seed_user(&pool).await;
    // 贏家已更新但還沒 commit；輸家的語句會卡在列鎖上，等贏家 commit 後必須回傳贏家寫入的值
    let mut winner = pool.begin().await.unwrap();
    sqlx::query("UPDATE users SET language = 'es', language_initialized = true WHERE id = $1")
        .bind(user)
        .execute(&mut *winner)
        .await
        .unwrap();
    let loser = tokio::spawn({
        let pool = pool.clone();
        async move { initialize_language(&pool, user, "en").await }
    });
    wait_until_blocked_on_lock(&pool).await;
    winner.commit().await.unwrap();
    assert_eq!(loser.await.unwrap().unwrap(), "es");
}

#[sqlx::test]
async fn initialize_language_for_a_missing_user_is_row_not_found(pool: PgPool) {
    let err = initialize_language(&pool, Uuid::new_v4(), "es")
        .await
        .unwrap_err();
    assert!(matches!(err, sqlx::Error::RowNotFound));
}

use chrono::{Duration, Utc};
use socrates_chat_backend::auth::store::{
    SESSION_TOUCH_INTERVAL, create_session, delete_session, find_active_session, save_login_state,
    take_login_state, upsert_user,
};
use sqlx::PgPool;
use uuid::Uuid;

const HASH_A: [u8; 32] = [1; 32];
const HASH_B: [u8; 32] = [2; 32];

fn random_value() -> String {
    format!("test-{}", Uuid::new_v4())
}

#[sqlx::test]
async fn upsert_creates_user_with_lowercased_email(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "Alice@Example.COM", Some("Alice"), false)
        .await
        .unwrap();
    assert_eq!(u.google_sub.as_deref(), Some("sub-1"));
    assert_eq!(u.email.as_deref(), Some("alice@example.com"));
    assert_eq!(u.display_name.as_deref(), Some("Alice"));
    assert!(!u.is_admin);
}

#[sqlx::test]
async fn second_login_reuses_user_and_updates_email(pool: PgPool) {
    let first = upsert_user(&pool, "sub-1", "old@example.com", Some("Alice"), false)
        .await
        .unwrap();
    let second = upsert_user(&pool, "sub-1", "New@example.com", Some("Alice"), false)
        .await
        .unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(second.email.as_deref(), Some("new@example.com"));
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test]
async fn admin_is_granted_only_on_first_login(pool: PgPool) {
    let admin = upsert_user(&pool, "sub-a", "a@example.com", None, true)
        .await
        .unwrap();
    assert!(admin.is_admin);
    let again = upsert_user(&pool, "sub-a", "a@example.com", None, false)
        .await
        .unwrap();
    assert!(again.is_admin);
    upsert_user(&pool, "sub-b", "b@example.com", None, false)
        .await
        .unwrap();
    let b = upsert_user(&pool, "sub-b", "b@example.com", None, true)
        .await
        .unwrap();
    assert!(!b.is_admin);
}

#[sqlx::test]
async fn session_lookup_returns_user_and_touches_last_seen(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    let now = Utc::now() + Duration::days(1);
    let found = find_active_session(&pool, &HASH_A, now)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.user.id, u.id);
    assert_eq!(found.session.user_id, u.id);
    let again = find_active_session(&pool, &HASH_A, now)
        .await
        .unwrap()
        .unwrap();
    assert!(again.session.last_seen_at >= now - Duration::seconds(1));
}

#[sqlx::test]
async fn last_seen_is_written_at_most_once_per_interval(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    let stored = || async {
        sqlx::query_scalar::<_, chrono::DateTime<Utc>>(
            "SELECT last_seen_at FROM sessions WHERE token_hash = $1",
        )
        .bind(&HASH_A[..])
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let created = stored().await;

    let soon = created + SESSION_TOUCH_INTERVAL - Duration::seconds(1);
    let found = find_active_session(&pool, &HASH_A, soon)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.user.id, u.id);
    assert_eq!(found.session.last_seen_at, created);
    assert_eq!(stored().await, created);

    let later = created + SESSION_TOUCH_INTERVAL;
    let found = find_active_session(&pool, &HASH_A, later)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored().await, found.session.last_seen_at);
    assert!(found.session.last_seen_at > created);

    let found = find_active_session(&pool, &HASH_A, later + Duration::seconds(30))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored().await, found.session.last_seen_at);
    assert!(found.session.last_seen_at < later + Duration::seconds(1));
}

#[sqlx::test]
async fn unknown_token_finds_nothing(pool: PgPool) {
    assert!(
        find_active_session(&pool, &HASH_B, Utc::now())
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn idle_session_expires_after_7_days(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    let now = Utc::now() + Duration::days(7) + Duration::minutes(1);
    assert!(
        find_active_session(&pool, &HASH_A, now)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn session_expires_at_absolute_30_days_even_if_active(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    let start = Utc::now();
    for d in [5, 10, 15, 20, 25] {
        let now = start + Duration::days(d);
        assert!(
            find_active_session(&pool, &HASH_A, now)
                .await
                .unwrap()
                .is_some()
        );
    }
    let now = start + Duration::days(30) + Duration::minutes(1);
    assert!(
        find_active_session(&pool, &HASH_A, now)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn deleted_session_is_gone(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    assert!(delete_session(&pool, &HASH_A).await.unwrap());
    assert!(
        find_active_session(&pool, &HASH_A, Utc::now())
            .await
            .unwrap()
            .is_none()
    );
    assert!(!delete_session(&pool, &HASH_A).await.unwrap());
}

#[sqlx::test]
async fn duplicate_token_hash_is_rejected(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    assert!(create_session(&pool, u.id, &HASH_A).await.is_err());
}

#[sqlx::test]
async fn each_login_creates_a_new_session(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    let s1 = create_session(&pool, u.id, &HASH_A).await.unwrap();
    let s2 = create_session(&pool, u.id, &HASH_B).await.unwrap();
    assert_ne!(s1.id, s2.id);
}

#[sqlx::test]
async fn login_state_is_single_use(pool: PgPool) {
    let nonce = random_value();
    save_login_state(&pool, "st", &nonce, "verifier")
        .await
        .unwrap();
    let got = take_login_state(&pool, "st", Utc::now())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.nonce, nonce);
    assert_eq!(got.pkce_verifier, "verifier");
    assert!(
        take_login_state(&pool, "st", Utc::now())
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn unknown_login_state_is_rejected(pool: PgPool) {
    assert!(
        take_login_state(&pool, "nope", Utc::now())
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn expired_login_state_is_rejected_and_consumed(pool: PgPool) {
    save_login_state(&pool, "st", &random_value(), "v")
        .await
        .unwrap();
    let late = Utc::now() + Duration::minutes(11);
    assert!(take_login_state(&pool, "st", late).await.unwrap().is_none());
    assert!(
        take_login_state(&pool, "st", Utc::now())
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn deleting_user_cascades_to_sessions(pool: PgPool) {
    let u = upsert_user(&pool, "sub-1", "a@example.com", None, false)
        .await
        .unwrap();
    create_session(&pool, u.id, &HASH_A).await.unwrap();
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(u.id)
        .execute(&pool)
        .await
        .unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test]
async fn migrations_are_rerunnable(pool: PgPool) {
    // sqlx::test 已套用一次；再執行應為 no-op
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
}

/// 只有一條連線的連線池，每次從池裡取連線就記一次。直接用 `&PgPool` 執行的每條語句
/// 取一次連線，所以次數就是登入熱路徑的資料庫往返次數。
async fn counting_pool(pool: &PgPool) -> (PgPool, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use sqlx::postgres::PgPoolOptions;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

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

async fn seed_language_user(pool: &PgPool) -> Uuid {
    sqlx::query_scalar("INSERT INTO users (email) VALUES ('lang@example.com') RETURNING id")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn initialize_language_costs_one_round_trip_after_the_first_login(pool: PgPool) {
    use socrates_chat_backend::auth::store::initialize_language;
    use std::sync::atomic::Ordering;

    let user = seed_language_user(&pool).await;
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
    use socrates_chat_backend::auth::store::initialize_language;

    let user = seed_language_user(&pool).await;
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
    crate::common::wait_until_blocked_on_lock(&pool).await;
    winner.commit().await.unwrap();
    assert_eq!(loser.await.unwrap().unwrap(), "es");
}

#[sqlx::test]
async fn initialize_language_for_a_missing_user_is_row_not_found(pool: PgPool) {
    use socrates_chat_backend::auth::store::initialize_language;

    let err = initialize_language(&pool, Uuid::new_v4(), "es")
        .await
        .unwrap_err();
    assert!(matches!(err, sqlx::Error::RowNotFound));
}

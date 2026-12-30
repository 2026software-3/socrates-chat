use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::{SESSION_ABSOLUTE_TTL, SESSION_IDLE_TTL, SESSION_TOUCH_INTERVAL, User};

#[derive(Debug, Clone, FromRow)]
pub struct Session {
    pub id: Uuid,
    pub user_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub must_change_password: bool,
}

#[derive(Debug, Clone)]
pub struct SessionUser {
    pub session: Session,
    pub user: User,
    pub teacher: bool,
    pub student: bool,
}

pub async fn create_session(
    conn: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    token_hash: &[u8],
) -> Result<Session, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO sessions (user_id, token_hash) VALUES ($1, $2)
         RETURNING id, user_id, created_at, last_seen_at, must_change_password",
    )
    .bind(user_id)
    .bind(token_hash)
    .fetch_one(conn)
    .await
}

pub async fn create_password_session(
    conn: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    token_hash: &[u8],
) -> Result<Session, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO sessions (user_id, token_hash, must_change_password)
         SELECT id, $2, must_change_password FROM users WHERE id = $1
         RETURNING id, user_id, created_at, last_seen_at, must_change_password",
    )
    .bind(user_id)
    .bind(token_hash)
    .fetch_one(conn)
    .await
}

#[derive(FromRow)]
struct SessionUserRow {
    session_id: Uuid,
    session_created_at: DateTime<Utc>,
    last_seen_at: DateTime<Utc>,
    session_must_change_password: bool,
    #[sqlx(flatten)]
    user: User,
    teacher: bool,
    student: bool,
}

/// 查詢有效的 session，連同使用者與角色一起查回；`last_seen_at` 距上次寫入已滿
/// `SESSION_TOUCH_INTERVAL` 才更新（回傳的 `last_seen_at` 是資料庫裡的值）。
///
/// 閒置超過 7 天或建立超過 30 天視為失效（回傳 `None`）。每個需要登入的請求都會呼叫，
/// 所以合成一個語句，只需一次資料庫往返。
pub async fn find_active_session(
    pool: &PgPool,
    token_hash: &[u8],
    now: DateTime<Utc>,
) -> Result<Option<SessionUser>, sqlx::Error> {
    let row: Option<SessionUserRow> = sqlx::query_as(concat!(
        "WITH s AS (
             SELECT id, user_id, created_at, last_seen_at, must_change_password FROM sessions
             WHERE token_hash = $1 AND last_seen_at > $3 AND created_at > $4
         ), touched AS (
             UPDATE sessions SET last_seen_at = $2 FROM s
             WHERE sessions.id = s.id AND s.last_seen_at <= $5
             RETURNING sessions.last_seen_at
         )
         SELECT s.id AS session_id, s.created_at AS session_created_at,
                COALESCE((SELECT last_seen_at FROM touched), s.last_seen_at) AS last_seen_at,
                s.must_change_password AS session_must_change_password,
                u.id, u.google_sub, u.email, u.student_id AS student_number, ",
        display_name_sql!("u"),
        " AS display_name, u.language, u.is_admin,
                u.must_change_password,
                u.created_at, u.disabled_at IS NOT NULL AS disabled,
                EXISTS (SELECT 1 FROM teachers t WHERE t.email = u.email) AS teacher,
                EXISTS (SELECT 1 FROM enrollments e WHERE e.user_id = u.id) AS student
         FROM s JOIN users u ON u.id = s.user_id"
    ))
    .bind(token_hash)
    .bind(now)
    .bind(now - SESSION_IDLE_TTL)
    .bind(now - SESSION_ABSOLUTE_TTL)
    .bind(now - SESSION_TOUCH_INTERVAL)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| SessionUser {
        session: Session {
            id: r.session_id,
            user_id: r.user.id,
            created_at: r.session_created_at,
            last_seen_at: r.last_seen_at,
            must_change_password: r.session_must_change_password,
        },
        user: r.user,
        teacher: r.teacher,
        student: r.student,
    }))
}

pub async fn delete_session(pool: &PgPool, token_hash: &[u8]) -> Result<bool, sqlx::Error> {
    let r = sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
        .bind(token_hash)
        .execute(pool)
        .await?;
    Ok(r.rows_affected() > 0)
}

/// 刪除使用者的 session；`keep` 指定要保留的那一個（改密碼時保留目前登入）。
pub async fn delete_sessions_except(
    conn: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    keep: Option<&[u8]>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM sessions WHERE user_id = $1 AND ($2::bytea IS NULL OR token_hash <> $2)",
    )
    .bind(user_id)
    .bind(keep)
    .execute(conn)
    .await?;
    Ok(())
}

/// 只保留 `keep` 這個 session，使用者的其他登入全部失效。
pub async fn delete_other_sessions(
    conn: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
    keep: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id <> $2")
        .bind(user_id)
        .bind(keep)
        .execute(conn)
        .await?;
    Ok(())
}

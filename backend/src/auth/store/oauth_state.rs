use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::LOGIN_STATE_TTL;

#[derive(Debug, Clone, FromRow)]
pub struct LoginState {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
    pub created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct LinkState {
    link_session_id: Option<Uuid>,
    #[sqlx(flatten)]
    login: LoginState,
}

pub async fn save_login_state(
    pool: &PgPool,
    state: &str,
    nonce: &str,
    pkce_verifier: &str,
) -> Result<(), sqlx::Error> {
    delete_abandoned(pool).await?;
    sqlx::query("INSERT INTO oauth_login_states (state, nonce, pkce_verifier) VALUES ($1, $2, $3)")
        .bind(state)
        .bind(nonce)
        .bind(pkce_verifier)
        .execute(pool)
        .await?;
    Ok(())
}

async fn delete_abandoned(pool: &PgPool) -> Result<(), sqlx::Error> {
    // 避免資料表無限成長
    sqlx::query("DELETE FROM oauth_login_states WHERE created_at < now() - interval '10 minutes'")
        .execute(pool)
        .await?;
    Ok(())
}

/// 已登入學生開始連結 Google 帳號：state 記下發起者與當時的 session，回呼時才能確認是同一次登入。
pub async fn save_link_state(
    pool: &PgPool,
    state: &str,
    nonce: &str,
    pkce_verifier: &str,
    user_id: Uuid,
    session_id: Uuid,
) -> Result<(), sqlx::Error> {
    delete_abandoned(pool).await?;
    sqlx::query(
        "INSERT INTO oauth_login_states (state, nonce, pkce_verifier, link_user_id, link_session_id)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(state)
    .bind(nonce)
    .bind(pkce_verifier)
    .bind(user_id)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 只看 state 是不是連結流程，不刪除；回呼用它決定走連結還是一般登入。
pub async fn peek_link_user(pool: &PgPool, state: &str) -> Result<Option<Uuid>, sqlx::Error> {
    Ok(
        sqlx::query_scalar("SELECT link_user_id FROM oauth_login_states WHERE state = $1")
            .bind(state)
            .fetch_optional(pool)
            .await?
            .flatten(),
    )
}

/// 取出並刪除 state 紀錄（單次使用）；不存在或超過 10 分鐘回傳 `None`（過期的紀錄仍會被刪除）。
pub async fn take_login_state(
    pool: &PgPool,
    state: &str,
    now: DateTime<Utc>,
) -> Result<Option<LoginState>, sqlx::Error> {
    let row: Option<LoginState> = sqlx::query_as(
        "DELETE FROM oauth_login_states WHERE state = $1
         RETURNING state, nonce, pkce_verifier, created_at",
    )
    .bind(state)
    .fetch_optional(pool)
    .await?;
    Ok(row.filter(|s| s.created_at > now - LOGIN_STATE_TTL))
}

/// 同 [`take_login_state`]，但只有發起連結的那個 session 拿得到；其他 session 帶來的 state 照樣用掉。
pub async fn take_link_state(
    pool: &PgPool,
    state: &str,
    session_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<Option<LoginState>, sqlx::Error> {
    let row: Option<LinkState> = sqlx::query_as(
        "DELETE FROM oauth_login_states WHERE state = $1
         RETURNING state, nonce, pkce_verifier, link_session_id, created_at",
    )
    .bind(state)
    .fetch_optional(pool)
    .await?;
    Ok(row
        .filter(|s| s.link_session_id.is_some() && s.link_session_id == session_id)
        .map(|s| s.login)
        .filter(|s| s.created_at > now - LOGIN_STATE_TTL))
}

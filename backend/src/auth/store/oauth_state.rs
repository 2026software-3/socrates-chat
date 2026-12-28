use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::LOGIN_STATE_TTL;

#[derive(Debug, Clone, FromRow)]
pub struct LoginState {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
    /// 連結 Google 帳號的流程帶著發起者；一般登入為 `None`。
    pub link_user_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

pub async fn save_login_state(
    pool: &PgPool,
    state: &str,
    nonce: &str,
    pkce_verifier: &str,
) -> Result<(), sqlx::Error> {
    save_state(pool, state, nonce, pkce_verifier, None).await
}

/// 已登入學生開始連結 Google 帳號：state 記下發起者，回呼時才能確認是同一個人。
pub async fn save_link_state(
    pool: &PgPool,
    state: &str,
    nonce: &str,
    pkce_verifier: &str,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    save_state(pool, state, nonce, pkce_verifier, Some(user_id)).await
}

async fn save_state(
    pool: &PgPool,
    state: &str,
    nonce: &str,
    pkce_verifier: &str,
    link_user_id: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    // 順便清掉放棄的登入流程，避免資料表無限成長
    sqlx::query("DELETE FROM oauth_login_states WHERE created_at < now() - interval '10 minutes'")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO oauth_login_states (state, nonce, pkce_verifier, link_user_id)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(state)
    .bind(nonce)
    .bind(pkce_verifier)
    .bind(link_user_id)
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
         RETURNING state, nonce, pkce_verifier, link_user_id, created_at",
    )
    .bind(state)
    .fetch_optional(pool)
    .await?;
    Ok(row.filter(|s| s.created_at > now - LOGIN_STATE_TTL))
}

use chrono::{DateTime, Duration, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::{
    LOGIN_LOCK_DURATION, MAX_EMAIL_LOGIN_FAILURES, MAX_LOGIN_FAILURES, delete_sessions_except,
};

#[derive(Debug, Clone, FromRow)]
pub struct PasswordAccount {
    pub id: Uuid,
    pub email: Option<String>,
    pub password_hash: Option<String>,
    pub disabled: bool,
}

/// 登入帳號輸入正規化：去前後空白；含 `@` 者轉小寫（電子郵件），否則轉大寫（學號）。
/// 限流與帳號比對都用正規化後的值，大小寫與空白的變化不能繞過計數（S-08.2）。
pub fn normalize_login_input(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('@') {
        trimmed.to_lowercase()
    } else {
        trimmed.to_uppercase()
    }
}

/// 限流用的鍵：正規化後的登入帳號輸入的 SHA-256 十六進位，不存學號或電子郵件明文。
pub fn login_key(raw: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(normalize_login_input(raw).as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub async fn find_password_account(
    pool: &PgPool,
    account: &str,
) -> Result<Option<PasswordAccount>, sqlx::Error> {
    let normalized = normalize_login_input(account);
    if normalized.contains('@') {
        sqlx::query_as(
            "SELECT id, email, password_hash, disabled_at IS NOT NULL AS disabled
             FROM users WHERE email = $1",
        )
        .bind(normalized)
        .fetch_optional(pool)
        .await
    } else if crate::classrooms::roster::is_valid_student_number(&normalized) {
        sqlx::query_as(
            "SELECT id, email, password_hash, disabled_at IS NOT NULL AS disabled
             FROM users WHERE student_id = $1",
        )
        .bind(normalized)
        .fetch_optional(pool)
        .await
    } else {
        Ok(None)
    }
}

pub async fn password_hash_of(pool: &PgPool, user_id: Uuid) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(h,)| h))
}

/// 這個使用者有沒有內建密碼（只用 Google 登入的帳號沒有）；`GET /api/me` 的 `can_change_password` 用，
/// 不把雜湊讀出來。
pub async fn has_password(pool: &PgPool, user_id: Uuid) -> Result<bool, sqlx::Error> {
    let found: Option<(bool,)> =
        sqlx::query_as("SELECT password_hash IS NOT NULL FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some_and(|(has,)| has))
}

/// `login_failures` 裡代表「這個登入帳號輸入在所有 IP 的累計」的列（不會是任何真實的 `rate_limit_key`）。
const ACCOUNT_TOTAL_KEY: &str = "*";

/// 這個（登入帳號輸入, 來源 IP）或這個登入帳號輸入的跨 IP 總量目前是否被鎖定。`ip_key` 是
/// `client_ip::rate_limit_key` 的結果，沒有連線資訊時傳空字串。
pub async fn is_locked(
    pool: &PgPool,
    account: &str,
    ip_key: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let (locked,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM login_failures
                        WHERE login_key = $1 AND ip IN ($2, $3) AND locked_until > $4)",
    )
    .bind(login_key(account))
    .bind(ip_key)
    .bind(ACCOUNT_TOTAL_KEY)
    .bind(now)
    .fetch_one(pool)
    .await?;
    Ok(locked)
}

/// 記錄一次登入失敗：（登入帳號輸入, 來源 IP）累計達 `MAX_LOGIN_FAILURES` 次就鎖定 `LOGIN_LOCK_DURATION`；
/// 同時累計這個登入帳號輸入在所有 IP 的總數，達 `MAX_EMAIL_LOGIN_FAILURES` 次就在所有 IP 鎖定。
/// 鎖定已過期的紀錄會從 0 重新計。回傳這一次失敗剛觸發了哪一層鎖定。
pub async fn record_login_failure(
    pool: &PgPool,
    account: &str,
    ip_key: &str,
    now: DateTime<Utc>,
) -> Result<NewLocks, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // 順便清掉很久以前的紀錄，避免用大量不存在的信箱讓資料表無限成長
    sqlx::query("DELETE FROM login_failures WHERE last_failed_at < $1")
        .bind(now - Duration::days(1))
        .execute(&mut *tx)
        .await?;
    let key = login_key(account);
    let ip = bump_failures(&mut *tx, &key, ip_key, MAX_LOGIN_FAILURES, now).await?;
    let account = bump_failures(
        &mut *tx,
        &key,
        ACCOUNT_TOTAL_KEY,
        MAX_EMAIL_LOGIN_FAILURES,
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(NewLocks { ip, account })
}

/// 一次登入失敗剛觸發的鎖定。校園共用 IP 下 IP 層級的鎖定不代表針對某個帳號，要分開看。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewLocks {
    /// 這個（登入帳號輸入, 來源 IP）剛達到鎖定門檻
    pub ip: bool,
    /// 這個登入帳號輸入在所有 IP 的總數剛達到鎖定門檻
    pub account: bool,
}

async fn bump_failures(
    conn: impl sqlx::PgExecutor<'_>,
    login_key: &str,
    key: &str,
    max_failures: i32,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO login_failures (login_key, ip, failures, locked_until, last_failed_at)
         VALUES ($1, $2, 1, NULL, $3)
         ON CONFLICT (login_key, ip) DO UPDATE SET
            failures = CASE WHEN login_failures.locked_until IS NOT NULL
                                 AND login_failures.locked_until <= $3
                            THEN 1 ELSE login_failures.failures + 1 END,
            locked_until = CASE
                WHEN login_failures.locked_until IS NOT NULL AND login_failures.locked_until <= $3
                    THEN NULL
                WHEN login_failures.failures + 1 >= $4 THEN $5
                ELSE login_failures.locked_until END,
            last_failed_at = $3
         RETURNING failures = $4 AND locked_until IS NOT NULL",
    )
    .bind(login_key)
    .bind(key)
    .bind(now)
    .bind(max_failures)
    .bind(now + LOGIN_LOCK_DURATION)
    .fetch_one(conn)
    .await
}

/// 成功登入：清掉這個（登入帳號輸入, 來源 IP）的計數與這個登入帳號輸入的跨 IP 總量；別的 IP
/// （可能是攻擊者）各自的計數不動。
pub async fn clear_login_failures_for(
    conn: impl sqlx::PgExecutor<'_>,
    account: &str,
    ip_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE login_key = $1 AND ip IN ($2, $3)")
        .bind(login_key(account))
        .bind(ip_key)
        .bind(ACCOUNT_TOTAL_KEY)
        .execute(conn)
        .await?;
    Ok(())
}

/// 清掉這個帳號所有登入帳號輸入（學號與電子郵件）在所有來源 IP 的計數
/// （管理者重設密碼、使用者改密碼、刪除帳號時）。
pub async fn clear_login_failures_of_user(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT email, student_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&mut *conn)
            .await?;
    let mut keys: Vec<String> = row
        .into_iter()
        .flat_map(|(email, student_id)| [email, student_id])
        .flatten()
        .map(|account| login_key(&account))
        .collect();
    keys.push(change_password_key(user_id));
    sqlx::query("DELETE FROM login_failures WHERE login_key = ANY($1)")
        .bind(keys)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// 確認目前密碼時「輸入錯誤」的限流鍵：以使用者為單位（S-18），與登入共用 `login_failures`。
///
/// 登入的鍵是「正規化後的帳號輸入」的雜湊，而帳號輸入由未驗證的人控制，所以這裡**不能**用
/// `login_key`：否則有人送出 `change-password:<使用者 ID>` 當帳號，就會落在同一列，不登入也能把對方
/// 的更改密碼鎖住。這裡的原文含小寫字母卻沒有 `@`，而正規化後的登入輸入不含 `@` 時一定全大寫、
/// 含 `@` 時一定有 `@`，兩者的雜湊原文不可能相同。
fn change_password_key(user_id: Uuid) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("change-password\0{user_id}").as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 確認目前密碼前先「預扣」一次嘗試（S-18）：這個使用者目前被鎖定就回 `false`；否則累計一次，
/// 連續 `MAX_LOGIN_FAILURES` 次就鎖定 `LOGIN_LOCK_DURATION`，並回 `true` 讓這次嘗試繼續驗證。
/// 密碼正確時由 [`clear_password_attempts`] 清掉，所以只有輸錯才會累積。
///
/// 檢查與累計在同一個交易內，並以使用者為單位的 advisory lock 序列化：並行送出的猜測沒辦法
/// 在鎖定生效前一起通過檢查，之後才各自驗證（先檢查、驗證完才記失敗會有這個競態）。
pub async fn try_charge_password_attempt(
    pool: &PgPool,
    user_id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let key = change_password_key(user_id);
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    let (locked,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM login_failures
                        WHERE login_key = $1 AND ip = $2 AND locked_until > $3)",
    )
    .bind(&key)
    .bind(ACCOUNT_TOTAL_KEY)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    if locked {
        return Ok(false);
    }
    bump_failures(&mut *tx, &key, ACCOUNT_TOTAL_KEY, MAX_LOGIN_FAILURES, now).await?;
    tx.commit().await?;
    Ok(true)
}

/// 目前密碼正確：清掉 [`try_charge_password_attempt`] 累計的次數。
pub async fn clear_password_attempts(
    conn: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE login_key = $1")
        .bind(change_password_key(user_id))
        .execute(conn)
        .await?;
    Ok(())
}

/// 設定密碼：同時清除鎖定。`must_change` 為 true 表示這是臨時密碼。
pub async fn set_password(
    pool: &PgPool,
    user_id: Uuid,
    password_hash: &str,
    must_change: bool,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_password_in(&mut tx, user_id, password_hash, must_change).await?;
    tx.commit().await
}

/// 同 [`set_password`]，用呼叫端的交易，讓稽核紀錄一起提交。
pub async fn set_password_in(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    password_hash: &str,
    must_change: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE users SET password_hash = $2, must_change_password = $3, updated_at = now()
         WHERE id = $1",
    )
    .bind(user_id)
    .bind(password_hash)
    .bind(must_change)
    .execute(&mut *conn)
    .await?;
    if !must_change {
        sqlx::query("UPDATE sessions SET must_change_password = false WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *conn)
            .await?;
    }
    clear_login_failures_of_user(&mut *conn, user_id).await
}

/// 管理者重設密碼：沒有帳號就建立（不是管理者、沒有 Google 綁定）；有就更新。
/// 設定臨時密碼、清除所有 session 與鎖定。回傳使用者 id。
/// 呼叫端須傳入交易中的連線，並與稽核紀錄一起提交。
pub async fn reset_password(
    conn: &mut sqlx::PgConnection,
    email: &str,
    password_hash: &str,
) -> Result<Uuid, sqlx::Error> {
    let (id,): (Uuid,) = sqlx::query_as(
        "INSERT INTO users (email, password_hash, must_change_password)
         VALUES (lower($1), $2, true)
         ON CONFLICT (email) DO UPDATE SET
            password_hash = EXCLUDED.password_hash, must_change_password = true, updated_at = now()
         RETURNING id",
    )
    .bind(email)
    .bind(password_hash)
    .fetch_one(&mut *conn)
    .await?;
    invalidate_credentials(&mut *conn, id).await?;
    Ok(id)
}

async fn invalidate_credentials(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
) -> Result<(), sqlx::Error> {
    delete_sessions_except(&mut *conn, user_id, None).await?;
    clear_login_failures_of_user(&mut *conn, user_id).await
}

/// 管理者以學號重設密碼（#413）：只針對已有帳號的學生，不建立帳號。找不到學號回 `None`。
/// 找到時的處理與 `reset_password` 相同；回傳使用者 id 與電子郵件（沒有則為 `None`）。
/// 學號須已是大寫（呼叫端正規化）。呼叫端須與稽核紀錄一起提交。
pub async fn reset_password_by_student_number(
    conn: &mut sqlx::PgConnection,
    student_number: &str,
    password_hash: &str,
) -> Result<Option<(Uuid, Option<String>)>, sqlx::Error> {
    let row: Option<(Uuid, Option<String>)> = sqlx::query_as(
        "UPDATE users SET password_hash = $2, must_change_password = true, updated_at = now()
         WHERE student_id = $1
         RETURNING id, email",
    )
    .bind(student_number)
    .bind(password_hash)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((id, _)) = &row {
        invalidate_credentials(&mut *conn, *id).await?;
    }
    Ok(row)
}

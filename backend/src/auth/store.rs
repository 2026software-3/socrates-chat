use chrono::{DateTime, Duration, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

/// 有效顯示名稱的唯一解析點（#548）：自訂名稱優先，沒有就用名單匯入的姓名。
/// `display_name` 只存使用者自訂（教師、管理者則包含 Google 提供）的名稱，寫入時不複製匯入姓名；
/// 所有讀取顯示名稱的查詢都用這個巨集，不要直接選 `display_name`。
/// 用法：`concat!("SELECT ", display_name_sql!("u"), " AS display_name FROM users u")`；
/// 不帶參數時不加資料表前綴。
macro_rules! display_name_sql {
    () => {
        "COALESCE(display_name, imported_name)"
    };
    ($table:literal) => {
        concat!(
            "COALESCE(",
            $table,
            ".display_name, ",
            $table,
            ".imported_name)"
        )
    };
}
pub(crate) use display_name_sql;

/// 寫入 Google 提供的名稱時的 `display_name` 值運算式（綁定參數固定為 `$3`）：
/// 只補給沒有匯入姓名的帳號（教師、管理者）；學生保持原值，由 `display_name_sql!` 解析成匯入姓名。
macro_rules! google_display_name_sql {
    () => {
        "CASE WHEN imported_name IS NULL THEN COALESCE(display_name, $3) ELSE display_name END"
    };
}

pub const SESSION_IDLE_TTL: Duration = Duration::days(7);
/// `last_seen_at` 距上次寫入未滿這段時間時不再寫入（S-08.2）：每個已登入的請求都會查 session，
/// 不必每次都多一筆寫入。閒置期限因此最多提早這麼久到期。
pub const SESSION_TOUCH_INTERVAL: Duration = Duration::minutes(1);
pub const SESSION_ABSOLUTE_TTL: Duration = Duration::days(30);
pub const LOGIN_STATE_TTL: Duration = Duration::minutes(10);
pub const MAX_LOGIN_FAILURES: i32 = 5;
/// 同一信箱不論來源 IP，累計失敗幾次後在所有 IP 鎖定（分散式猜密碼的上限）。
pub const MAX_EMAIL_LOGIN_FAILURES: i32 = 30;
pub const LOGIN_LOCK_DURATION: Duration = Duration::minutes(15);

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: Uuid,
    pub google_sub: Option<String>,
    pub email: Option<String>,
    /// 學號（S-01.4，大寫），只有學生帳號有；資料庫欄位是 `users.student_id`。
    /// 每個回傳 `User` 的查詢都要選出 `student_id AS student_number`。
    pub student_number: Option<String>,
    /// 有效顯示名稱（自訂名稱優先，否則是匯入姓名）；查詢要用 `display_name_sql!` 選出。
    pub display_name: Option<String>,
    pub language: String,
    pub is_admin: bool,
    pub must_change_password: bool,
    pub created_at: DateTime<Utc>,
    pub disabled: bool,
}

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

#[derive(Debug, Clone, FromRow)]
pub struct LoginState {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
    /// 連結 Google 帳號的流程帶著發起者；一般登入為 `None`。
    pub link_user_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

/// 依 Google 帳號建立、更新或綁定使用者。
///
/// 1. 已有相同 `sub` 的使用者：更新電子郵件（轉小寫）；顯示名稱未設定時，優先使用匯入姓名，
///    其次使用 Google 名稱。首次綁定時也使用相同順序。
/// 2. 否則，電子郵件已有尚未綁定 Google 的內建帳號：綁定 `sub`（呼叫端須確認 `email_verified`）。
///    信箱的擁有者本人登入了，所以：仍是臨時密碼（從未更改）的帳號會清掉密碼，建立者知道的臨時密碼
///    不能繼續用；`admin_on_create`（信箱在 ADMIN_EMAILS）時授予管理者。使用者自己改過的密碼不受影響。
/// 3. 否則建立新使用者。
///
/// Google 名稱不由使用者在本系統輸入，超過上限時截斷而不拒絕，登入不會因此失敗（S-22）。
///
/// 已綁定的使用者**不會**被改動 `is_admin`；`admin_on_create` 只在首次建立或首次綁定時生效（S-08.2）。
pub async fn upsert_user(
    pool: &PgPool,
    google_sub: &str,
    email: &str,
    display_name: Option<&str>,
    admin_on_create: bool,
) -> Result<User, sqlx::Error> {
    let display_name = display_name.and_then(crate::input_text::truncate_name);
    let mut tx = pool.begin().await?;
    let existing: Option<User> = sqlx::query_as(concat!(
        "UPDATE users SET email = lower($2),
                display_name = ",
        google_display_name_sql!(),
        ",
                updated_at = now()
         WHERE google_sub = $1
         RETURNING id, google_sub, email, student_id AS student_number, ",
        display_name_sql!(),
        " AS display_name, language, is_admin, must_change_password, created_at,
                   disabled_at IS NOT NULL AS disabled"
    ))
    .bind(google_sub)
    .bind(email)
    .bind(&display_name)
    .fetch_optional(&mut *tx)
    .await?;
    let user = match existing {
        Some(u) => u,
        None => {
            let bound: Option<User> = sqlx::query_as(concat!(
                "UPDATE users SET google_sub = $1,
                        display_name = ",
                google_display_name_sql!(),
                ",
                        is_admin = is_admin OR $4,
                        password_hash = CASE WHEN must_change_password THEN NULL
                                             ELSE password_hash END,
                        must_change_password = false,
                        updated_at = now()
                 WHERE email = lower($2) AND google_sub IS NULL
                 RETURNING id, google_sub, email, student_id AS student_number, ",
                display_name_sql!(),
                " AS display_name, language, is_admin,
                           must_change_password, created_at, disabled_at IS NOT NULL AS disabled"
            ))
            .bind(google_sub)
            .bind(email)
            .bind(&display_name)
            .bind(admin_on_create)
            .fetch_optional(&mut *tx)
            .await?;
            match bound {
                Some(u) => u,
                None => {
                    sqlx::query_as(concat!(
                        "INSERT INTO users (google_sub, email, display_name, is_admin)
                         VALUES ($1, lower($2), $3, $4)
                         RETURNING id, google_sub, email, student_id AS student_number, ",
                        display_name_sql!(),
                        " AS display_name, language, is_admin,
                                   must_change_password, created_at,
                                   disabled_at IS NOT NULL AS disabled"
                    ))
                    .bind(google_sub)
                    .bind(email)
                    .bind(&display_name)
                    .bind(admin_on_create)
                    .fetch_one(&mut *tx)
                    .await?
                }
            }
        }
    };
    tx.commit().await?;
    Ok(user)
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

/// 首次成功登入時，以瀏覽器偏好初始化帳號語言；之後登入不覆蓋使用者的設定。
pub async fn initialize_language(
    pool: &PgPool,
    user_id: Uuid,
    preferred: &str,
) -> Result<String, sqlx::Error> {
    // 先讀：第一次之後的每次登入只花這一次往返，而且不寫入。
    let (language, initialized): (String, bool) =
        sqlx::query_as("SELECT language, language_initialized FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;
    if initialized {
        return Ok(language);
    }
    let set: Option<String> = sqlx::query_scalar(
        "UPDATE users SET language = $2, language_initialized = true, updated_at = now()
         WHERE id = $1 AND NOT language_initialized
         RETURNING language",
    )
    .bind(user_id)
    .bind(preferred)
    .fetch_optional(pool)
    .await?;
    match set {
        Some(language) => Ok(language),
        // 兩個首次登入同時進來，另一個先寫入了：重新讀已提交的值。
        // （單一語句的 CTE 做不到：同一語句內的 SELECT 讀的是語句開始時的快照，會回傳舊值。）
        None => {
            sqlx::query_scalar("SELECT language FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_one(pool)
                .await
        }
    }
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

#[derive(Debug, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    /// 信箱或 Google 帳號已屬於另一個帳號，或信箱是教師／管理者的；不揭露是哪一種。
    InUse,
    NotStudent,
}

/// 把已由 Google 證明的信箱與 Google 帳號寫進學號帳號；再次連結會取代原本的。
/// 信箱已屬於別的帳號、是教師名單或 `ADMIN_EMAILS` 的信箱時一律拒絕：
/// 否則之後用 Google 登入會讓學號帳號多出教師或管理者權限，或搶走別人的帳號。
pub async fn link_google(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    google_sub: &str,
    email: &str,
    admin_emails: &[String],
) -> Result<LinkOutcome, sqlx::Error> {
    let email = email.to_lowercase();
    if admin_emails.contains(&email) {
        return Ok(LinkOutcome::InUse);
    }
    let is_student: Option<bool> =
        sqlx::query_scalar("SELECT student_id IS NOT NULL FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .fetch_optional(&mut *conn)
            .await?;
    if is_student != Some(true) {
        return Ok(LinkOutcome::NotStudent);
    }
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id <> $1 AND (email = $2 OR google_sub = $3))
             OR EXISTS (SELECT 1 FROM teachers WHERE email = $2)",
    )
    .bind(user_id)
    .bind(&email)
    .bind(google_sub)
    .fetch_one(&mut *conn)
    .await?;
    if taken {
        return Ok(LinkOutcome::InUse);
    }
    sqlx::query("UPDATE users SET email = $2, google_sub = $3, updated_at = now() WHERE id = $1")
        .bind(user_id)
        .bind(&email)
        .bind(google_sub)
        .execute(&mut *conn)
        .await?;
    Ok(LinkOutcome::Linked)
}

/// 取消連結：清除信箱與 Google 帳號，學號與密碼照舊可登入。回傳是否為學號帳號。
pub async fn unlink_google(
    conn: impl sqlx::PgExecutor<'_>,
    user_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "UPDATE users SET email = NULL, google_sub = NULL, updated_at = now()
         WHERE id = $1 AND student_id IS NOT NULL",
    )
    .bind(user_id)
    .execute(conn)
    .await?;
    Ok(r.rows_affected() == 1)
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

/// 更改密碼時「目前密碼錯誤」的限流鍵：以使用者為單位（S-18），與登入共用 `login_failures`。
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

/// 更改密碼前先「預扣」一次嘗試（S-18）：這個使用者目前被鎖定就回 `false`；否則累計一次，
/// 連續 `MAX_LOGIN_FAILURES` 次就鎖定 `LOGIN_LOCK_DURATION`，並回 `true` 讓這次嘗試繼續驗證。
/// 成功更改或管理者重設密碼時由 `clear_login_failures_of_user` 清掉，所以只有輸錯才會累積。
///
/// 檢查與累計在同一個交易內，並以使用者為單位的 advisory lock 序列化：並行送出的猜測沒辦法
/// 在鎖定生效前一起通過檢查，之後才各自驗證（先檢查、驗證完才記失敗會有這個競態）。
pub async fn try_charge_change_password_attempt(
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

/// 部署時依 `ADMIN_EMAILS` 建立首位管理者的內建帳號（初始密碼來自環境變數，首次登入須更改）。
/// 已有帳號的信箱不會被改動（重啟不會重設密碼）；回傳新建立的數量。
pub async fn bootstrap_admins(
    pool: &PgPool,
    emails: &[String],
    password_hash: &str,
) -> Result<u64, sqlx::Error> {
    let mut created = 0;
    for email in emails {
        let r = sqlx::query(
            "INSERT INTO users (email, password_hash, must_change_password, is_admin)
             VALUES (lower($1), $2, true, true) ON CONFLICT (email) DO NOTHING",
        )
        .bind(email)
        .bind(password_hash)
        .execute(pool)
        .await?;
        created += r.rows_affected();
    }
    Ok(created)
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

#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow, utoipa::ToSchema)]
pub struct EnrolledClassroom {
    pub id: Uuid,
    pub name: String,
    pub is_archived: bool,
}

pub async fn enrolled_classrooms(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<EnrolledClassroom>, sqlx::Error> {
    sqlx::query_as(
        "SELECT c.id, c.name, c.is_archived
         FROM enrollments e
         JOIN classrooms c ON c.id = e.classroom_id
         WHERE e.user_id = $1
         ORDER BY lower(c.name), c.id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use sqlx::postgres::PgPoolOptions;

    use super::*;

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
}

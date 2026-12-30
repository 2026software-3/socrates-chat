use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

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

#[derive(Debug, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    /// 信箱或 Google 帳號已屬於另一個帳號，或信箱是教師／管理者的；不揭露是哪一種。
    InUse,
    NotStudent,
    /// 發起連結的 session 已失效（登出、重設密碼）。
    SessionEnded,
}

/// 把已由 Google 證明的信箱與 Google 帳號寫進學號帳號；再次連結會取代原本的。
/// 信箱已屬於別的帳號、是教師名單或 `ADMIN_EMAILS` 的信箱時一律拒絕：
/// 否則之後用 Google 登入會讓學號帳號多出教師或管理者權限，或搶走別人的帳號。
pub async fn link_google(
    conn: &mut sqlx::PgConnection,
    user_id: Uuid,
    session_id: Uuid,
    google_sub: &str,
    email: &str,
    admin_emails: &[String],
) -> Result<LinkOutcome, sqlx::Error> {
    let email = email.to_lowercase();
    if admin_emails.contains(&email) {
        return Ok(LinkOutcome::InUse);
    }
    let is_student: Option<bool> =
        // pattern-ok(user-row-lock): 接著會改 email 與 google_sub
        sqlx::query_scalar("SELECT student_id IS NOT NULL FROM users WHERE id = $1 FOR UPDATE")
            .bind(user_id)
            .fetch_optional(&mut *conn)
            .await?;
    if is_student != Some(true) {
        return Ok(LinkOutcome::NotStudent);
    }
    // 重設密碼會先改 users 再刪 session：取得列鎖後才看，等待 Google 期間失效的 session 不能完成連結
    let signed_in: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sessions WHERE id = $1 AND user_id = $2)")
            .bind(session_id)
            .bind(user_id)
            .fetch_one(&mut *conn)
            .await?;
    if !signed_in {
        return Ok(LinkOutcome::SessionEnded);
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

/// 有學號的帳號才能連結與取消連結 Google 帳號。
pub async fn has_student_number(pool: &PgPool, user_id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT student_id IS NOT NULL FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await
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

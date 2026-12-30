use std::net::SocketAddr;

use axum::{
    Extension, Json,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ACCOUNT_DISABLED, AnyCurrentUser, RequireAdmin, hash_token, login_rate_limit, new_token,
    password, preferred_language,
    profile::is_locked_demo_account,
    session_cookie,
    store::{self, SESSION_ABSOLUTE_TTL},
    token_from_headers,
};
use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    client_ip,
    error::ApiError,
    observability::diagnostics::{self, Failure},
};

/// 帳號不存在時也做一次雜湊比對，讓回應時間不洩漏帳號是否存在。
fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| password::hash(&password::generate_temporary()).unwrap_or_default())
}

/// `hash` 為 `None` 時改比對 `dummy_hash`（第一次呼叫時的雜湊也在雜湊執行緒上完成）。
async fn verify_blocking(password: String, hash: Option<String>) -> bool {
    password::run_hashing(move || {
        password::verify(&password, hash.as_deref().unwrap_or_else(|| dummy_hash()))
    })
    .await
    .unwrap_or(false)
}

pub async fn hash_blocking(password: String) -> Result<String, ApiError> {
    password::run_hashing(move || password::hash(&password))
        .await
        .and_then(Result::ok)
        .ok_or_else(ApiError::internal)
}

const INVALID_CREDENTIALS: ApiError = ApiError::new(
    StatusCode::UNAUTHORIZED,
    "invalid_credentials",
    "電子郵件或密碼不正確",
);

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct LoginBody {
    /// 學號或電子郵件（含 `@` 以電子郵件比對，否則以學號比對）；舊欄位名稱 `email` 仍可使用。
    #[serde(alias = "email")]
    account: String,
    password: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct LoginResponse {
    must_change_password: bool,
}

#[utoipa::path(
    post,
    path = "/api/auth/login",
    tag = "auth",
    summary = "內建帳號登入（學號或電子郵件加密碼）",
    request_body = LoginBody,
    security(()),
    responses((status = 200, description = "成功並設定 sid cookie", body = LoginResponse), (status = 401, description = "invalid_credentials", body = crate::error::ErrorBody), (status = 403, description = "account_disabled", body = crate::error::ErrorBody), (status = 429, description = "too_many_attempts", body = crate::error::ErrorBody), (status = 503, description = "maintenance：維護模式中只有管理者能登入", body = crate::error::ErrorBody))
)]
pub(crate) async fn password_login(
    State(state): State<AppState>,
    connect_info: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> Result<Response, ApiError> {
    let login_account = body.account;
    let now = Utc::now();
    // 沒有連線資訊（例如測試）時 ip_key 為空字串：退回只以登入帳號輸入計
    let ip_key = client_ip::client_key(
        connect_info.map(|Extension(ConnectInfo(addr))| addr.ip()),
        headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()),
        &state.config.trusted_proxies,
    );
    // 已鎖定時的嘗試不寫診斷事件：鎖定只限制猜密碼的次數，不該讓資料列數量跟著無限成長
    if store::is_locked(&state.pool, &login_account, &ip_key, now).await? {
        return Err(login_rate_limit::TOO_MANY_ATTEMPTS);
    }
    let account = store::find_password_account(&state.pool, &login_account).await?;
    let real_hash = account.as_ref().and_then(|a| a.password_hash.clone());
    let has_password = real_hash.is_some();
    let ok = verify_blocking(body.password, real_hash).await && has_password;
    let user = account.as_ref().map(|account| account.id);
    let (Some(account), true) = (account, ok) else {
        let locks = store::record_login_failure(&state.pool, &login_account, &ip_key, now).await?;
        diagnostics::login_failure(
            &state,
            "password_login",
            user,
            Failure::InvalidCredentials,
            INVALID_CREDENTIALS.status,
            INVALID_CREDENTIALS.code,
        );
        // 只有帳號層級的鎖定才記 account_lock；只觸發 IP 層級鎖定的不算針對帳號
        if locks.account {
            diagnostics::account_lock(
                &state,
                user,
                INVALID_CREDENTIALS.status,
                INVALID_CREDENTIALS.code,
            );
        }
        return Err(INVALID_CREDENTIALS);
    };
    store::clear_login_failures_for(&state.pool, &login_account, &ip_key).await?;
    // 密碼正確才揭露帳號已停用，不讓人用來探測帳號狀態
    if account.disabled {
        diagnostics::login_failure(
            &state,
            "password_login",
            Some(account.id),
            Failure::AccountDisabled,
            ACCOUNT_DISABLED.status,
            ACCOUNT_DISABLED.code,
        );
        return Err(ACCOUNT_DISABLED);
    }
    // 維護模式中只有管理者能登入（S-15.2）：密碼正確之後、核發 session 之前拒絕
    if crate::announcements::blocks_login(&state, account.id).await? {
        return Err(crate::announcements::MAINTENANCE_ERROR);
    }
    store::initialize_language(&state.pool, account.id, preferred_language(&headers)).await?;
    // 登入一律建立新 session（防止 session fixation）
    let token = new_token();
    let mut tx = state.pool.begin().await?;
    let session = store::create_password_session(&mut *tx, account.id, &hash_token(&token)).await?;
    // 稽核對象沒有電子郵件時（只用學號的學生）以帳號 UUID 識別，不記學號
    let target = account
        .email
        .clone()
        .unwrap_or_else(|| account.id.to_string());
    audit::record(
        &mut tx,
        AuditEntry::new(account.id, AuditAction::Login, &target),
    )
    .await?;
    tx.commit().await?;
    diagnostics::login_success(&state, "password_login", account.id);
    Ok((
        [(
            header::SET_COOKIE,
            session_cookie(&state, &token, SESSION_ABSOLUTE_TTL.num_seconds()),
        )],
        Json(LoginResponse {
            must_change_password: session.must_change_password,
        }),
    )
        .into_response())
}

/// 確認操作者知道目前密碼（更改密碼、連結與取消連結 Google 帳號共用）。
///
/// 連續輸錯會鎖定（S-18）：驗證前先原子地預扣一次嘗試，鎖定期間即使密碼正確也拒絕；密碼正確就清掉計數。
pub(super) async fn confirm_password(
    state: &AppState,
    user_id: Uuid,
    current_password: String,
) -> Result<(), ApiError> {
    if !store::try_charge_password_attempt(&state.pool, user_id, Utc::now()).await? {
        return Err(login_rate_limit::TOO_MANY_ATTEMPTS);
    }
    let hash = store::password_hash_of(&state.pool, user_id).await?;
    if hash.is_none() || !verify_blocking(current_password, hash).await {
        return Err(ApiError::bad_request(
            "invalid_current_password",
            "目前密碼不正確",
        ));
    }
    store::clear_password_attempts(&state.pool, user_id).await?;
    Ok(())
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ConfirmPasswordBody {
    pub(super) current_password: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ChangePasswordBody {
    current_password: String,
    new_password: String,
}

#[utoipa::path(
    post,
    path = "/api/auth/change-password",
    tag = "auth",
    summary = "更改自己的密碼",
    request_body = ChangePasswordBody,
    responses(
        (status = 204, description = "已更改，其他 session 失效"),
        (status = 400, description = "invalid_current_password / invalid_new_password / password_unchanged", body = crate::error::ErrorBody),
        (status = 403, description = "demo_account：示範模式的示範帳號不能改密碼", body = crate::error::ErrorBody),
        (status = 429, description = "too_many_attempts：目前密碼連續輸錯 5 次，鎖定 15 分鐘", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn change_password(
    AnyCurrentUser(cu): AnyCurrentUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> Result<StatusCode, ApiError> {
    if is_locked_demo_account(&state, &cu.user) {
        return Err(ApiError::forbidden(
            "demo_account",
            "示範帳號的密碼不能更改",
        ));
    }
    if !password::is_acceptable(&body.new_password) {
        return Err(ApiError::bad_request(
            "invalid_new_password",
            "新密碼長度需為 8 到 128 個字元",
        ));
    }
    if body.new_password == body.current_password {
        return Err(ApiError::bad_request(
            "password_unchanged",
            "新密碼不能與目前密碼相同",
        ));
    }
    confirm_password(&state, cu.user.id, body.current_password).await?;
    let new_hash = hash_blocking(body.new_password).await?;
    // 同時清除這個使用者的失敗計數（含更改密碼的計數）
    let mut tx = state.pool.begin().await?;
    store::set_password_in(&mut tx, cu.user.id, &new_hash, false).await?;
    let keep = token_from_headers(&headers).map(hash_token);
    store::delete_sessions_except(&mut *tx, cu.user.id, keep.as_ref().map(|h| &h[..])).await?;
    // 稽核只記帳號 ID，不記任何密碼內容（S-18）
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::ChangePassword,
            &cu.user.id.to_string(),
        ),
    )
    .await?;
    tx.commit().await?;
    state.api_limiter.forget_user(cu.user.id, keep.as_ref());
    Ok(StatusCode::NO_CONTENT)
}

/// 重設密碼的目標：`email`（沒有帳號就建立）與 `student_number`（只針對已有帳號的學生）二選一。
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ResetBody {
    /// 電子郵件；與 `student_number` 擇一。
    email: Option<String>,
    /// 學號（不分大小寫）；與 `email` 擇一，學號必須屬於已有帳號的學生。
    student_number: Option<String>,
    /// 一併取消連結 Google 帳號並清除信箱；只能用在有學號的帳號。
    #[serde(default)]
    unlink_google: bool,
}

enum ResetTarget {
    Email(String),
    StudentNumber(String),
}

impl ResetBody {
    fn into_target(self) -> Result<ResetTarget, ApiError> {
        match (self.email, self.student_number) {
            (Some(email), None) => crate::classrooms::roster::normalize_email(&email)
                .map(ResetTarget::Email)
                .ok_or(ApiError::invalid_email()),
            (None, Some(student_number)) => Some(store::normalize_login_input(&student_number))
                .filter(|id| crate::classrooms::roster::is_valid_student_number(id))
                .map(ResetTarget::StudentNumber)
                .ok_or(ApiError::bad_request(
                    "invalid_student_number",
                    "學號格式不正確",
                )),
            _ => Err(ApiError::bad_request(
                "invalid_target",
                "請只提供電子郵件或學號其中一個",
            )),
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ResetResponse {
    /// 帳號的電子郵件；沒有電子郵件的學生，或這次一併取消連結 Google 帳號時為 `null`。
    email: Option<String>,
    /// 只在這次回應出現，之後無法再查詢。
    temporary_password: String,
}

pub(super) fn ensure_can_reset_email(
    primary_admin: Option<&str>,
    actor_email: Option<&str>,
    target_email: &str,
) -> Result<(), ApiError> {
    if primary_admin.is_some_and(|primary| primary.eq_ignore_ascii_case(target_email))
        && !actor_email.is_some_and(|actor| actor.eq_ignore_ascii_case(target_email))
    {
        return Err(ApiError::forbidden(
            "protected_admin",
            "無法重設主要管理者的密碼，只能由本人重設",
        ));
    }
    Ok(())
}

/// 管理者重設密碼（產生臨時密碼）。以 `email` 指定時信箱沒有帳號就建立；以 `student_number` 指定時只能是已有帳號的學生，找不到回 404。
/// 環境變數 `ADMIN_EMAILS` 的第一個管理者帳號受保護，只有本人可重設自己的密碼，其他管理者呼叫回 403 `protected_admin`。
#[utoipa::path(
    post,
    path = "/api/admin/users/reset-password",
    tag = "admin",
    summary = "重設密碼（僅管理者；以信箱沒有帳號就建立，以學號只重設既有學生；第一個管理者只能由本人重設）",
    request_body = ResetBody,
    responses(
        (status = 200, description = "臨時密碼只出現這一次", body = ResetResponse),
        (status = 400, description = "invalid_target（email 與 student_number 必須恰好一個）、invalid_email、invalid_student_number、not_a_student（只有學號帳號能一併取消連結 Google）", body = crate::error::ErrorBody),
        (status = 403, description = "角色不符、帳號停用、須先改密碼、CSRF 或試圖重設主要管理者密碼（`protected_admin`）", body = crate::error::ErrorBody),
        (status = 404, description = "學號不屬於任何已有帳號的學生", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn reset_password(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<ResetBody>,
) -> Result<Json<ResetResponse>, ApiError> {
    let unlink_google = body.unlink_google;
    let target = body.into_target()?;
    let primary_admin = state.config.primary_admin_email();
    if let ResetTarget::Email(ref email) = target {
        ensure_can_reset_email(primary_admin, cu.user.email.as_deref(), email)?;
    }
    let temporary_password = password::generate_temporary();
    let hash = hash_blocking(temporary_password.clone()).await?;
    let mut tx = state.pool.begin().await?;
    // 稽核對象：有電子郵件用信箱，沒有則用內部識別碼（不記學號，S-01.4）
    let (user_id, email, audit_target) = match target {
        ResetTarget::Email(email) => {
            let user_id = store::reset_password(&mut tx, &email, &hash).await?;
            (user_id, Some(email.clone()), email)
        }
        ResetTarget::StudentNumber(student_number) => {
            let (user_id, email) =
                store::reset_password_by_student_number(&mut tx, &student_number, &hash)
                    .await?
                    .ok_or(ApiError::not_found())?;
            if let Some(ref resolved_email) = email {
                ensure_can_reset_email(primary_admin, cu.user.email.as_deref(), resolved_email)?;
            }
            let audit_target = email.clone().unwrap_or_else(|| user_id.to_string());
            (user_id, email, audit_target)
        }
    };
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::PasswordReset, &audit_target),
    )
    .await?;
    if unlink_google {
        if !store::unlink_google(&mut *tx, user_id).await? {
            return Err(ApiError::bad_request(
                "not_a_student",
                "只有學號帳號能一併取消連結 Google 帳號",
            ));
        }
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, AuditAction::UnlinkGoogle, &user_id.to_string()),
        )
        .await?;
    }
    tx.commit().await?;
    state.api_limiter.forget_user(user_id, None);
    Ok(Json(ResetResponse {
        email: email.filter(|_| !unlink_google),
        temporary_password,
    }))
}

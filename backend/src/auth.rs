pub mod identity;
pub mod login_rate_limit;
pub mod password;
pub mod store;

use std::net::SocketAddr;

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, FromRequestParts, Query, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::store::{SESSION_ABSOLUTE_TTL, SessionUser, display_name_sql},
    catalog::nullable,
    client_ip,
    error::ApiError,
};

use crate::observability::diagnostics::{self, Failure};

const COOKIE_NAME: &str = "sid";

const ACCOUNT_DISABLED: ApiError = ApiError::forbidden("account_disabled", "帳號已停用");

pub fn routes(
    trusted_proxies: Vec<client_ip::Cidr>,
    login_burst: u32,
    login_replenish: std::time::Duration,
) -> Router<AppState> {
    Router::new()
        .route("/api/auth/google/login", get(login))
        .route("/api/auth/google/link", get(link_start))
        .route("/api/auth/google/callback", get(callback))
        .route(
            "/api/auth/login",
            login_rate_limit::apply(
                post(password_login),
                trusted_proxies,
                login_burst,
                login_replenish,
            ),
        )
        .route("/api/auth/change-password", post(change_password))
        .route("/api/admin/users/reset-password", post(reset_password))
        .route("/api/auth/logout", post(logout))
        .route("/api/me", get(me).patch(update_me))
        .route("/api/me/google-link", delete(unlink_google))
}

fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn session_cookie(state: &AppState, token: &str, max_age_secs: i64) -> String {
    let secure = if state.config.cookie_secure {
        "; Secure"
    } else {
        ""
    };
    format!("{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{secure}")
}

/// 把 Google 登入的 state 綁在發起登入的瀏覽器上（RFC 6749 §10.12）。
/// 存活時間與資料庫裡的 state 相同。
const STATE_COOKIE_NAME: &str = "oauth_state";
/// 開始登入的網址帶這個參數，表示已經導到 `GOOGLE_REDIRECT_URL` 的主機，不再導一次。
const CANONICAL_HOST_PARAM: &str = "canonical";

/// `GOOGLE_REDIRECT_URL` 的路徑。啟動時已驗證可解析（`config::validate_google_redirect_url`）；
/// 解析失敗只會發生在測試直接組的設定，退回預設路徑。
fn google_callback_path(state: &AppState) -> String {
    reqwest::Url::parse(&state.config.google_redirect_url).map_or_else(
        |_| "/api/auth/google/callback".to_owned(),
        |u| u.path().to_owned(),
    )
}

/// cookie 只送往 Google 會導回的 callback 路徑（取自 `GOOGLE_REDIRECT_URL`，含代理加的前綴）。
fn state_cookie(state: &AppState, value: &str, max_age_secs: i64) -> String {
    let secure = if state.config.cookie_secure {
        "; Secure"
    } else {
        ""
    };
    let path = google_callback_path(state);
    format!(
        "{STATE_COOKIE_NAME}={value}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{secure}"
    )
}

/// HTTP/2 可能把 cookie 拆成好幾個 `Cookie` header（RFC 9113 §8.2.3），每個都要看。
fn cookie_from_headers<'h>(headers: &'h HeaderMap, name: &str) -> Option<&'h str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

fn token_from_headers(headers: &HeaderMap) -> Option<&str> {
    cookie_from_headers(headers, COOKIE_NAME)
}

pub(crate) fn session_token_hash(headers: &HeaderMap) -> Option<[u8; 32]> {
    token_from_headers(headers).map(hash_token)
}

/// `Accept-Language` 中權重（q）最高的支援語言，同分取先出現的；`q=0` 代表瀏覽器不接受，
/// 一律略過。沒有可接受的支援語言時使用繁體中文。
fn preferred_language(headers: &HeaderMap) -> &'static str {
    let mut best: Option<(&'static str, f32)> = None;
    let value = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    for part in value.split(',') {
        let mut fields = part.split(';');
        let tag = fields
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let language = if tag.starts_with("zh") {
            "zh-TW"
        } else if tag.starts_with("en") {
            "en"
        } else if tag.starts_with("es") {
            "es"
        } else {
            continue;
        };
        // 沒有 q（或 q 無法解析）視為 1
        let q = fields
            .find_map(|f| {
                let (name, v) = f.split_once('=')?;
                name.trim().eq_ignore_ascii_case("q").then(|| v.trim())
            })
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(1.0);
        if q > 0.0 && best.is_none_or(|(_, b)| q > b) {
            best = Some((language, q));
        }
    }
    best.map_or("zh-TW", |(language, _)| language)
}

/// 使用者的角色；每次請求由資料庫載入，不存在 cookie 裡（S-08.2）。
#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct Roles {
    pub admin: bool,
    pub teacher: bool,
    pub student: bool,
}

impl Roles {
    pub fn can_teach(&self) -> bool {
        self.admin || self.teacher
    }

    /// 能使用學生功能（選題、對話、語音、個人儀表板）：只有修課名單內的學生。
    /// 教師與管理者不參與討論，即使有教師或管理者身分也不行。
    pub fn is_participant(&self) -> bool {
        self.student
    }
}

/// 目前登入的使用者；沒有有效 session 時回 401，
/// 用臨時密碼登入、尚未更改密碼時回 403 `password_change_required`。
#[derive(Clone)]
pub struct CurrentUser {
    pub user: store::User,
    pub roles: Roles,
    pub must_change_password: bool,
}

/// 同 `CurrentUser`，但不要求已更改臨時密碼；只給 `/api/me` 與改密碼使用。
#[derive(Clone)]
pub struct AnyCurrentUser(pub CurrentUser);

#[derive(Clone)]
pub(crate) struct MaintenanceAuthenticatedUser(pub AnyCurrentUser);

fn cached_maintenance_user(parts: &Parts) -> Option<AnyCurrentUser> {
    parts
        .extensions
        .get::<MaintenanceAuthenticatedUser>()
        .map(|cached| cached.0.clone())
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let AnyCurrentUser(cu) = AnyCurrentUser::from_request_parts(parts, state).await?;
        if cu.must_change_password {
            return Err(ApiError::forbidden(
                "password_change_required",
                "請先更改密碼",
            ));
        }
        Ok(cu)
    }
}

impl FromRequestParts<AppState> for AnyCurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(user) = cached_maintenance_user(parts) {
            return Ok(user);
        }

        let token_hash = session_token_hash(&parts.headers).ok_or_else(ApiError::unauthorized)?;
        let SessionUser {
            user,
            session,
            teacher,
            student,
        } = store::find_active_session(&state.pool, &token_hash, Utc::now())
            .await?
            .ok_or_else(ApiError::unauthorized)?;
        // 停用的帳號即使還有 session 也不能使用（停用時雖已清除 session，這裡再擋一次）
        if user.disabled {
            return Err(ACCOUNT_DISABLED);
        }
        state.api_limiter.remember(token_hash, user.id);
        let roles = Roles {
            admin: user.is_admin,
            teacher,
            student,
        };
        Ok(AnyCurrentUser(CurrentUser {
            user,
            roles,
            must_change_password: session.must_change_password,
        }))
    }
}

pub struct RequireAdmin(pub CurrentUser);

impl FromRequestParts<AppState> for RequireAdmin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let cu = CurrentUser::from_request_parts(parts, state).await?;
        if !cu.roles.admin {
            return Err(ApiError::no_permission());
        }
        Ok(RequireAdmin(cu))
    }
}

pub struct RequireTeacher(pub CurrentUser);

impl FromRequestParts<AppState> for RequireTeacher {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let cu = CurrentUser::from_request_parts(parts, state).await?;
        if !cu.roles.can_teach() {
            return Err(ApiError::no_permission());
        }
        Ok(RequireTeacher(cu))
    }
}

/// 學生功能的守門：只有修課名單內的學生可通過。
/// 教師與管理者（不在名單內）回 403 `forbidden`，名單外帳號回 403 `not_enrolled`。
pub struct RequireStudent(pub CurrentUser);

impl FromRequestParts<AppState> for RequireStudent {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let cu = CurrentUser::from_request_parts(parts, state).await?;
        if !cu.roles.is_participant() {
            return Err(if cu.roles.can_teach() {
                ApiError::forbidden("forbidden", "教師與管理者不參與討論")
            } else {
                ApiError::forbidden("not_enrolled", "尚未開通")
            });
        }
        Ok(RequireStudent(cu))
    }
}

#[utoipa::path(
    get,
    path = "/api/auth/google/login",
    tag = "auth",
    summary = "導向 Google 授權頁（設定 oauth_state cookie，把 state 綁在這個瀏覽器）",
    params(LoginParams),
    security(()),
    responses((
        status = 303,
        description = "重新導向到 Google；從 GOOGLE_REDIRECT_URL 以外的主機開始時，先導到該主機的這個端點"
    ))
)]
pub(crate) async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(p): Query<LoginParams>,
) -> Result<Response, ApiError> {
    // 綁定 cookie 只能設在瀏覽器目前的主機。從別名網域（或 localhost／127.0.0.1 混用）開始時，
    // 先導到 Google 會導回的那個主機再開始，否則 callback 收不到 cookie。只導一次，
    // 代理改寫 Host 時也不會無限導向。
    if p.canonical.is_none()
        && let Some(url) = canonical_login_url(&state, &headers)
    {
        return Ok(Redirect::to(&url).into_response());
    }
    let Ok(req) = state.identity.start().await else {
        return Ok(login_error(&state, "login_failed"));
    };
    store::save_login_state(&state.pool, &req.state, &req.nonce, &req.pkce_verifier).await?;
    let bind = state_cookie(&state, &req.state, store::LOGIN_STATE_TTL.num_seconds());
    Ok(([(header::SET_COOKIE, bind)], Redirect::to(&req.url)).into_response())
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct LoginParams {
    /// 已導到 `GOOGLE_REDIRECT_URL` 的主機（由本端點自己加上，前端不用帶）
    canonical: Option<String>,
}

/// 請求的主機（`Host`）與 `GOOGLE_REDIRECT_URL` 的主機不同時，回傳該主機上開始登入的網址。
/// 沒有 `Host`（例如測試直接呼叫 router）或比對不出來時不導。
fn canonical_login_url(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let host = headers
        .get(header::HOST)?
        .to_str()
        .ok()?
        .parse::<axum::http::uri::Authority>()
        .ok()?;
    let mut url = reqwest::Url::parse(&state.config.google_redirect_url).ok()?;
    let target = url.host_str()?;
    // cookie 不分連接埠，只比主機名稱；IPv6 的 Host 帶中括號
    let requested = host.host().trim_start_matches('[').trim_end_matches(']');
    let target_bare = target.trim_start_matches('[').trim_end_matches(']');
    if requested.eq_ignore_ascii_case(target_bare) {
        return None;
    }
    let path = url.path().strip_suffix("/callback").map_or_else(
        || "/api/auth/google/login".to_owned(),
        |p| format!("{p}/login"),
    );
    url.set_path(&path);
    url.set_query(Some(&format!("{CANONICAL_HOST_PARAM}=1")));
    url.set_fragment(None);
    Some(url.into())
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn login_error(state: &AppState, code: &str) -> Response {
    Redirect::to(&format!("{}/login?error={code}", state.config.app_base_url)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/auth/google/callback",
    tag = "auth",
    summary = "Google 回呼（成功設定 sid cookie 並導回；失敗導回 /login?error=code）",
    params(CallbackParams),
    security(()),
    responses((status = 303, description = "重新導向"))
)]
pub(crate) async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(p): Query<CallbackParams>,
) -> Response {
    // 一般登入：state 必須是這個瀏覽器自己開始的那一次（登入 CSRF，S-08.2）
    let bound =
        p.state.is_some() && cookie_from_headers(&headers, STATE_COOKIE_NAME) == p.state.as_deref();
    let mut res = callback_response(&state, &headers, p, bound).await;
    // 綁定用的 cookie 只用一次，但只在它屬於這次 callback 時才清：否則別的網站把人導到
    // `callback?state=亂填` 就能讓進行中的登入失敗
    if bound && let Ok(clear) = header::HeaderValue::from_str(&state_cookie(&state, "", 0)) {
        res.headers_mut().append(header::SET_COOKIE, clear);
    }
    res
}

async fn callback_response(
    state: &AppState,
    headers: &HeaderMap,
    p: CallbackParams,
    bound: bool,
) -> Response {
    // 連結流程的 state 帶著發起者；先取出判斷，避免走一般登入建立新 session
    let link = match p.state.as_deref() {
        Some(s) => store::peek_link_user(&state.pool, s).await.unwrap_or(None),
        None => None,
    };
    // 連結流程不看綁定 cookie：它已要求目前的 session 就是發起連結的人。
    if link.is_some() {
        return finish_link(state, headers, p).await;
    }
    match finish_login(state, p, bound, preferred_language(headers)).await {
        Ok((token, user)) => {
            diagnostics::login_success(state, "google_login", user);
            (
                [(
                    header::SET_COOKIE,
                    session_cookie(state, &token, SESSION_ABSOLUTE_TTL.num_seconds()),
                )],
                Redirect::to(&state.config.app_base_url),
            )
                .into_response()
        }
        Err(error) => {
            // 只記錄有明確分類的拒絕（停用帳號）。使用者取消授權、state 過期、驗證信箱未通過或
            // 暫時性錯誤不是憑證錯誤，記進 invalid_credentials 會灌水統計、也讓暴力破解排查失準。
            if error.code == "account_disabled" {
                diagnostics::login_failure(
                    state,
                    "google_login",
                    error.user,
                    Failure::AccountDisabled,
                    StatusCode::SEE_OTHER,
                    error.code,
                );
            }
            login_error(state, error.code)
        }
    }
}

fn link_redirect(state: &AppState, query: &str) -> Response {
    Redirect::to(&format!("{}/account?{query}", state.config.app_base_url)).into_response()
}

#[utoipa::path(
    get,
    path = "/api/auth/google/link",
    tag = "auth",
    summary = "學生連結 Google 帳號：導向 Google 授權頁（回呼後導回 /account?link=ok 或 ?link_error=code）",
    responses(
        (status = 303, description = "重新導向到 Google"),
        (status = 403, description = "沒有學號的帳號不能連結")
    )
)]
pub(crate) async fn link_start(
    State(state): State<AppState>,
    CurrentUser { user, .. }: CurrentUser,
) -> Result<Response, ApiError> {
    let is_student: bool =
        sqlx::query_scalar("SELECT student_id IS NOT NULL FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&state.pool)
            .await?;
    if !is_student {
        return Err(ApiError::no_permission());
    }
    let Ok(req) = state.identity.start().await else {
        return Ok(link_redirect(&state, "link_error=link_failed"));
    };
    store::save_link_state(
        &state.pool,
        &req.state,
        &req.nonce,
        &req.pkce_verifier,
        user.id,
    )
    .await?;
    Ok(Redirect::to(&req.url).into_response())
}

/// 連結流程的回呼：必須仍是發起連結的那位學生（同一個 session），信箱必須由 Google 驗證過。
async fn finish_link(state: &AppState, headers: &HeaderMap, p: CallbackParams) -> Response {
    let fail = |code: &str| link_redirect(state, &format!("link_error={code}"));
    // state 一律取出並刪除（單次使用），即使 Google 回報了錯誤
    let stored = match p.state.as_deref() {
        Some(s) => store::take_login_state(&state.pool, s, Utc::now())
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let current = match token_from_headers(headers) {
        Some(t) => store::find_active_session(&state.pool, &hash_token(t), Utc::now())
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let (Some(stored), Some(current)) = (stored, current) else {
        return fail("invalid_state");
    };
    if stored.link_user_id != Some(current.user.id) {
        return fail("invalid_state");
    }
    if let Some(err) = p.error {
        return fail(if err == "access_denied" {
            "access_denied"
        } else {
            "link_failed"
        });
    }
    let Some(code) = p.code else {
        return fail("invalid_state");
    };
    let Ok(identity) = state
        .identity
        .finish(&code, &stored.nonce, &stored.pkce_verifier)
        .await
    else {
        return fail("link_failed");
    };
    if !identity.email_verified {
        return fail("email_not_verified");
    }
    let linked = async {
        let mut tx = state.pool.begin().await?;
        let outcome = store::link_google(
            &mut tx,
            current.user.id,
            &identity.sub,
            &identity.email,
            &state.config.admin_emails,
        )
        .await?;
        if matches!(outcome, store::LinkOutcome::Linked) {
            // 稽核只記帳號 ID，不記信箱
            audit::record(
                &mut tx,
                AuditEntry::new(
                    current.user.id,
                    AuditAction::LinkGoogle,
                    &current.user.id.to_string(),
                ),
            )
            .await?;
        }
        tx.commit().await?;
        Ok::<_, sqlx::Error>(outcome)
    }
    .await;
    match linked {
        Ok(store::LinkOutcome::Linked) => link_redirect(state, "link=ok"),
        Ok(store::LinkOutcome::InUse) => fail("email_in_use"),
        Ok(store::LinkOutcome::NotStudent) => fail("link_failed"),
        Err(_) => fail("link_failed"),
    }
}

#[utoipa::path(
    delete,
    path = "/api/me/google-link",
    tag = "auth",
    summary = "取消連結 Google 帳號（清除信箱；學號與密碼照舊可登入）",
    responses(
        (status = 204, description = "已取消"),
        (status = 403, description = "沒有學號的帳號不能操作")
    )
)]
pub(crate) async fn unlink_google(
    State(state): State<AppState>,
    CurrentUser { user, .. }: CurrentUser,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.pool.begin().await?;
    if !store::unlink_google(&mut *tx, user.id).await? {
        return Err(ApiError::no_permission());
    }
    audit::record(
        &mut tx,
        AuditEntry::new(user.id, AuditAction::UnlinkGoogle, &user.id.to_string()),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

struct LoginRejection {
    code: &'static str,
    user: Option<Uuid>,
}

impl From<&'static str> for LoginRejection {
    fn from(code: &'static str) -> Self {
        Self { code, user: None }
    }
}

/// `bound`：callback 帶回的綁定 cookie 與 state 相符，即由同一個瀏覽器發起。
async fn finish_login(
    state: &AppState,
    p: CallbackParams,
    bound: bool,
    preferred_language: &str,
) -> Result<(String, Uuid), LoginRejection> {
    // state 一律取出並刪除（單次使用），即使 Google 回報了錯誤
    let stored = match p.state.as_deref() {
        Some(s) => store::take_login_state(&state.pool, s, Utc::now())
            .await
            .map_err(|_| "login_failed")?,
        None => None,
    };
    if let Some(err) = p.error {
        return Err((if err == "access_denied" {
            "access_denied"
        } else {
            "login_failed"
        })
        .into());
    }
    let (Some(stored), Some(code)) = (stored, p.code) else {
        return Err("invalid_state".into());
    };
    // 別的瀏覽器開始的登入（例如被傳來的 callback 網址）：state 已在上面用掉，不兌換 code
    if !bound {
        return Err("invalid_state".into());
    }
    let identity = state
        .identity
        .finish(&code, &stored.nonce, &stored.pkce_verifier)
        .await
        .map_err(|_| "login_failed")?;
    if !identity.email_verified {
        return Err("email_not_verified".into());
    }
    let is_admin = state
        .config
        .admin_emails
        .contains(&identity.email.to_lowercase());
    let mut user = store::upsert_user(
        &state.pool,
        &identity.sub,
        &identity.email,
        identity.name.as_deref(),
        is_admin,
    )
    .await
    .map_err(|_| "login_failed")?;
    if user.disabled {
        return Err(LoginRejection {
            code: "account_disabled",
            user: Some(user.id),
        });
    }
    // 維護模式中只有管理者能登入（S-15.2）：在核發 session 前拒絕
    if crate::announcements::blocks_login(state, user.id)
        .await
        .map_err(|_| "login_failed")?
    {
        return Err("maintenance".into());
    }
    user.language = store::initialize_language(&state.pool, user.id, preferred_language)
        .await
        .map_err(|_| "login_failed")?;
    // 登入一律建立新 session（防止 session fixation）
    let token = new_token();
    let mut tx = state.pool.begin().await.map_err(|_| "login_failed")?;
    store::create_session(&mut *tx, user.id, &hash_token(&token))
        .await
        .map_err(|_| "login_failed")?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            user.id,
            AuditAction::Login,
            user.email.as_deref().unwrap_or(""),
        ),
    )
    .await
    .map_err(|_| "login_failed")?;
    tx.commit().await.map_err(|_| "login_failed")?;
    Ok((token, user.id))
}

#[utoipa::path(
    post,
    path = "/api/auth/logout",
    tag = "auth",
    summary = "登出",
    security(()),
    responses((status = 204, description = "已登出"))
)]
pub(crate) async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(token) = token_from_headers(&headers) {
        store::delete_session(&state.pool, &hash_token(token)).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session_cookie(&state, "", 0))],
    )
        .into_response())
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct MeResponse {
    id: Uuid,
    email: Option<String>,
    /// 自己的學號（大寫）。帳號本身有學號就回傳，與角色無關（同時具備教師身分的學生也看得到自己的）；
    /// 沒有學號的帳號（教師、管理者等）為 `null`（S-01.4）
    student_number: Option<String>,
    display_name: Option<String>,
    language: String,
    is_admin: bool,
    must_change_password: bool,
    /// 能否在個人設定更改密碼（S-18）：有內建密碼，且不是示範模式的示範帳號。
    /// 只用 Google 登入、沒有密碼的帳號為 `false`，前端不顯示更改密碼。
    can_change_password: bool,
    roles: Roles,
    classrooms: Vec<store::EnrolledClassroom>,
}

/// 示範模式下的示範帳號不能改密碼：密碼是公開的固定值，被改掉其他人就登不進去（S-18）。
fn is_locked_demo_account(state: &AppState, user: &store::User) -> bool {
    state.config.demo_mode
        && crate::demo::is_demo_account(user.email.as_deref(), user.student_number.as_deref())
}

impl MeResponse {
    async fn build(state: &AppState, cu: CurrentUser) -> Result<Self, ApiError> {
        let can_change_password = !is_locked_demo_account(state, &cu.user)
            && store::has_password(&state.pool, cu.user.id).await?;
        let classrooms = store::enrolled_classrooms(&state.pool, cu.user.id).await?;
        Ok(Self::new(cu, can_change_password, classrooms))
    }

    fn new(
        cu: CurrentUser,
        can_change_password: bool,
        classrooms: Vec<store::EnrolledClassroom>,
    ) -> Self {
        let u = cu.user;
        Self {
            id: u.id,
            email: u.email,
            student_number: u.student_number,
            display_name: u.display_name,
            language: u.language,
            is_admin: u.is_admin,
            must_change_password: cu.must_change_password,
            can_change_password,
            roles: cu.roles,
            classrooms,
        }
    }
}

#[utoipa::path(
    get,
    path = "/api/me",
    tag = "auth",
    summary = "目前登入者與角色",
    responses((status = 200, description = "目前使用者（含 `can_change_password`）", body = MeResponse))
)]
pub(crate) async fn me(
    AnyCurrentUser(cu): AnyCurrentUser,
    State(state): State<AppState>,
) -> Result<Json<MeResponse>, ApiError> {
    Ok(Json(MeResponse::build(&state, cu).await?))
}

const DISPLAY_NAME_MAX_CHARS: usize = 30;

/// U+2028／U+2029（行／段落分隔，類別 Zl／Zp）不屬於 `is_control`，但同樣會破壞清單排版，一併拒絕。
fn valid_display_name(name: &str) -> bool {
    let breaks_layout = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    name.chars().count() <= DISPLAY_NAME_MAX_CHARS && !name.chars().any(breaks_layout)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct MePatch {
    /// 沒帶＝保留；`null` 或空白字串＝清除（學生恢復匯入姓名，教師與管理者顯示電子郵件）；上限 30 個字元，不可含控制字元。
    #[serde(default, deserialize_with = "nullable")]
    display_name: Option<Option<String>>,
    /// 介面與之後建立之對話的語言；僅接受 `zh-TW`、`en`、`es`。
    language: Option<String>,
}

#[utoipa::path(
    patch,
    path = "/api/me",
    tag = "auth",
    summary = "修改自己的語言與顯示名稱",
    request_body = MePatch,
    responses(
        (status = 200, description = "更新後的使用者", body = MeResponse),
        (status = 400, description = "顯示名稱無效（invalid_display_name）或語言不受支援（invalid_language）"),
        (status = 403, description = "沒有任何角色的帳號嘗試修改顯示名稱（所有登入者皆可修改語言）"),
    )
)]
pub(crate) async fn update_me(
    AnyCurrentUser(mut cu): AnyCurrentUser,
    State(state): State<AppState>,
    Json(p): Json<MePatch>,
) -> Result<Json<MeResponse>, ApiError> {
    if p.display_name.is_some() && !(cu.roles.student || cu.roles.teacher || cu.roles.admin) {
        return Err(ApiError::forbidden(
            "forbidden",
            "尚未開通的帳號不能修改顯示名稱",
        ));
    }
    if p.language
        .as_deref()
        .is_some_and(|language| !matches!(language, "zh-TW" | "en" | "es"))
    {
        return Err(ApiError::invalid_language());
    }
    let name = p
        .display_name
        .map(|n| n.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()));
    if name.iter().flatten().any(|n| !valid_display_name(n)) {
        return Err(ApiError::bad_request(
            "invalid_display_name",
            "顯示名稱最多 30 個字元，且不可包含控制字元",
        ));
    }
    if name.is_none() && p.language.is_none() {
        return Ok(Json(MeResponse::build(&state, cu).await?));
    }
    // 兩個欄位用同一條 UPDATE 寫入，一個 PATCH 不會只套用一半
    let (display_name, language): (Option<String>, String) = sqlx::query_as(concat!(
        "UPDATE users SET
             display_name = CASE WHEN $2 THEN $3 ELSE display_name END,
             language = COALESCE($4::text, language),
             language_initialized = language_initialized OR $4::text IS NOT NULL,
             updated_at = now()
         WHERE id = $1 RETURNING ",
        display_name_sql!(),
        ", language"
    ))
    .bind(cu.user.id)
    .bind(name.is_some())
    .bind(name.flatten())
    .bind(p.language)
    .fetch_one(&state.pool)
    .await?;
    cu.user.display_name = display_name;
    cu.user.language = language;
    Ok(Json(MeResponse::build(&state, cu).await?))
}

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
    // 連續輸錯目前密碼的鎖定（S-18）：驗證前先原子地預扣一次嘗試，鎖定期間即使目前密碼正確也拒絕；
    // 成功更改時計數會被清掉，所以只有輸錯才會累積
    if !store::try_charge_change_password_attempt(&state.pool, cu.user.id, Utc::now()).await? {
        return Err(login_rate_limit::TOO_MANY_ATTEMPTS);
    }
    let wrong_current = ApiError::bad_request("invalid_current_password", "目前密碼不正確");
    let Some(current_hash) = store::password_hash_of(&state.pool, cu.user.id).await? else {
        return Err(wrong_current);
    };
    if !verify_blocking(body.current_password, Some(current_hash)).await {
        return Err(wrong_current);
    }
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
    Ok(StatusCode::NO_CONTENT)
}

/// 重設密碼的目標：`email`（沒有帳號就建立）與 `student_number`（只針對已有帳號的學生）二選一。
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ResetBody {
    /// 電子郵件；與 `student_number` 擇一。
    email: Option<String>,
    /// 學號（不分大小寫）；與 `email` 擇一，學號必須屬於已有帳號的學生。
    student_number: Option<String>,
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
    /// 帳號的電子郵件；沒有電子郵件的學生為 `null`。
    email: Option<String>,
    /// 只在這次回應出現，之後無法再查詢。
    temporary_password: String,
}

fn ensure_can_reset_email(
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
        (status = 400, description = "invalid_target（email 與 student_number 必須恰好一個）、invalid_email、invalid_student_number", body = crate::error::ErrorBody),
        (status = 403, description = "角色不符、帳號停用、須先改密碼、CSRF 或試圖重設主要管理者密碼（`protected_admin`）", body = crate::error::ErrorBody),
        (status = 404, description = "學號不屬於任何已有帳號的學生", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn reset_password(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<ResetBody>,
) -> Result<Json<ResetResponse>, ApiError> {
    let target = body.into_target()?;
    let primary_admin = state.config.primary_admin_email();
    if let ResetTarget::Email(ref email) = target {
        ensure_can_reset_email(primary_admin, cu.user.email.as_deref(), email)?;
    }
    let temporary_password = password::generate_temporary();
    let hash = hash_blocking(temporary_password.clone()).await?;
    let mut tx = state.pool.begin().await?;
    // 稽核對象：有電子郵件用信箱，沒有則用內部識別碼（不記學號，S-01.4）
    let (email, audit_target) = match target {
        ResetTarget::Email(email) => {
            store::reset_password(&mut tx, &email, &hash).await?;
            (Some(email.clone()), email)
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
            (email, audit_target)
        }
    };
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::PasswordReset, &audit_target),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(ResetResponse {
        email,
        temporary_password,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;

    fn pick(value: &str) -> &'static str {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_LANGUAGE, value.parse().unwrap());
        preferred_language(&headers)
    }

    #[test]
    fn accept_language_picks_the_highest_q_supported_language() {
        assert_eq!(pick("en, es"), "en");
        assert_eq!(pick("fr-FR, es-MX;q=0.9, en;q=0.8"), "es");
        assert_eq!(pick("en;q=0.1, es;q=0.9"), "es");
        assert_eq!(pick("en; q=0.2, zh-TW; q=0.7"), "zh-TW");
        assert_eq!(pick("zh-TW"), "zh-TW");
    }

    #[test]
    fn accept_language_ignores_languages_the_browser_refuses() {
        assert_eq!(pick("es;q=0, en"), "en");
        assert_eq!(pick("en;q=0.000, es;q=0.1"), "es");
        assert_eq!(pick("es;q=0"), "zh-TW");
        assert_eq!(pick("fr, *;q=0.5"), "zh-TW");
    }

    #[test]
    fn maintenance_user_is_reused_from_request_extensions() {
        let expected = AnyCurrentUser(CurrentUser {
            user: store::User {
                id: Uuid::nil(),
                google_sub: None,
                email: Some("admin@example.com".to_string()),
                student_number: None,
                display_name: None,
                language: "zh-TW".to_string(),
                is_admin: true,
                must_change_password: false,
                created_at: Utc::now(),
                disabled: false,
            },
            roles: Roles {
                admin: true,
                teacher: false,
                student: false,
            },
            must_change_password: false,
        });
        let mut parts = axum::http::Request::new(Body::empty()).into_parts().0;
        parts
            .extensions
            .insert(MaintenanceAuthenticatedUser(expected));

        let first = cached_maintenance_user(&parts).unwrap();
        let second = cached_maintenance_user(&parts).unwrap();
        assert!(first.0.roles.admin);
        assert!(second.0.roles.admin);
    }

    #[test]
    fn ensure_can_reset_email_protects_only_first_env_admin_from_others() {
        let primary = Some("first@example.com");

        assert!(
            ensure_can_reset_email(primary, Some("first@example.com"), "first@example.com").is_ok()
        );
        assert!(
            ensure_can_reset_email(primary, Some("FIRST@example.com"), "first@example.com").is_ok()
        );
        let err = ensure_can_reset_email(primary, Some("second@example.com"), "first@example.com")
            .unwrap_err();
        assert_eq!(err.code, "protected_admin");
        let err = ensure_can_reset_email(primary, Some("third@example.com"), "FIRST@example.com")
            .unwrap_err();
        assert_eq!(err.code, "protected_admin");
        let err = ensure_can_reset_email(primary, None, "first@example.com").unwrap_err();
        assert_eq!(err.code, "protected_admin");
        assert!(
            ensure_can_reset_email(primary, Some("third@example.com"), "second@example.com")
                .is_ok()
        );
        assert!(
            ensure_can_reset_email(None, Some("second@example.com"), "first@example.com").is_ok()
        );
    }
}

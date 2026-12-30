use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    CurrentUser, cookie_from_headers, hash_token, new_token,
    password_handlers::{ConfirmPasswordBody, confirm_password},
    preferred_language, session_cookie,
    store::{self, SESSION_ABSOLUTE_TTL},
    token_from_headers,
};
use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    error::ApiError,
    observability::diagnostics::{self, Failure},
};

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

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct LinkStartResponse {
    /// Google 授權頁；前端以整頁導向前往。
    authorize_url: String,
}

#[utoipa::path(
    post,
    path = "/api/auth/google/link",
    tag = "auth",
    summary = "學生連結 Google 帳號：確認目前密碼後回傳 Google 授權頁（回呼後導回 /account?link=ok 或 ?link_error=code）",
    request_body = ConfirmPasswordBody,
    responses(
        (status = 200, description = "只能在這次登入中完成", body = LinkStartResponse),
        (status = 400, description = "invalid_current_password", body = crate::error::ErrorBody),
        (status = 403, description = "沒有學號的帳號不能連結", body = crate::error::ErrorBody),
        (status = 429, description = "too_many_attempts：與更改密碼共用錯誤次數", body = crate::error::ErrorBody),
        (status = 502, description = "google_unavailable", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn link_start(
    State(state): State<AppState>,
    CurrentUser {
        user, session_id, ..
    }: CurrentUser,
    Json(body): Json<ConfirmPasswordBody>,
) -> Result<Json<LinkStartResponse>, ApiError> {
    if !store::has_student_number(&state.pool, user.id).await? {
        return Err(ApiError::no_permission());
    }
    confirm_password(&state, user.id, body.current_password).await?;
    let Ok(req) = state.identity.start().await else {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "google_unavailable",
            "暫時無法連線到 Google",
        ));
    };
    store::save_link_state(
        &state.pool,
        &req.state,
        &req.nonce,
        &req.pkce_verifier,
        user.id,
        session_id,
    )
    .await?;
    Ok(Json(LinkStartResponse {
        authorize_url: req.url,
    }))
}

/// 連結流程的回呼：必須仍是發起連結的那次登入（同一個 session），信箱必須由 Google 驗證過。
async fn finish_link(state: &AppState, headers: &HeaderMap, p: CallbackParams) -> Response {
    let fail = |code: &str| link_redirect(state, &format!("link_error={code}"));
    let current = match token_from_headers(headers) {
        Some(t) => store::find_active_session(&state.pool, &hash_token(t), Utc::now())
            .await
            .ok()
            .flatten(),
        None => None,
    };
    // state 一律取出並刪除（單次使用），即使 Google 回報了錯誤
    let stored = match p.state.as_deref() {
        Some(s) => {
            let session = current.as_ref().map(|c| c.session.id);
            store::take_link_state(&state.pool, s, session, Utc::now())
                .await
                .ok()
                .flatten()
        }
        None => None,
    };
    let (Some(stored), Some(current)) = (stored, current) else {
        return fail("invalid_state");
    };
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
            current.session.id,
            &identity.sub,
            &identity.email,
            &state.config.admin_emails,
        )
        .await?;
        if matches!(outcome, store::LinkOutcome::Linked) {
            // 登入方式改變：其他裝置要重新登入
            store::delete_other_sessions(&mut *tx, current.user.id, current.session.id).await?;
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
        Ok(store::LinkOutcome::SessionEnded) => fail("invalid_state"),
        Ok(store::LinkOutcome::NotStudent) => fail("link_failed"),
        Err(_) => fail("link_failed"),
    }
}

#[utoipa::path(
    delete,
    path = "/api/me/google-link",
    tag = "auth",
    summary = "確認目前密碼後取消連結 Google 帳號（清除信箱；學號與密碼照舊可登入）",
    request_body = ConfirmPasswordBody,
    responses(
        (status = 204, description = "已取消，其他 session 失效"),
        (status = 400, description = "invalid_current_password", body = crate::error::ErrorBody),
        (status = 403, description = "沒有學號的帳號不能操作", body = crate::error::ErrorBody),
        (status = 429, description = "too_many_attempts：與更改密碼共用錯誤次數", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn unlink_google(
    State(state): State<AppState>,
    CurrentUser {
        user, session_id, ..
    }: CurrentUser,
    Json(body): Json<ConfirmPasswordBody>,
) -> Result<StatusCode, ApiError> {
    if !store::has_student_number(&state.pool, user.id).await? {
        return Err(ApiError::no_permission());
    }
    confirm_password(&state, user.id, body.current_password).await?;
    let mut tx = state.pool.begin().await?;
    if !store::unlink_google(&mut *tx, user.id).await? {
        return Err(ApiError::no_permission());
    }
    store::delete_other_sessions(&mut *tx, user.id, session_id).await?;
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

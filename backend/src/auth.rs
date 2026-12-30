pub mod identity;
pub mod login_rate_limit;
pub mod password;
pub mod store;

mod extractors;
mod oauth;
mod password_handlers;
mod profile;

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::{AppState, client_ip, error::ApiError};

pub(crate) use extractors::MaintenanceAuthenticatedUser;
pub use extractors::{
    AnyCurrentUser, CurrentUser, RequireAdmin, RequireStudent, RequireTeacher, Roles,
};
pub(crate) use oauth::{
    __path_callback, __path_link_start, __path_login, __path_unlink_google, callback, link_start,
    login, unlink_google,
};
pub use password_handlers::hash_blocking;
pub(crate) use password_handlers::{
    __path_change_password, __path_password_login, __path_reset_password, change_password,
    password_login, reset_password,
};
pub(crate) use profile::{__path_me, __path_update_me, me, update_me};

const COOKIE_NAME: &str = "sid";

const ACCOUNT_DISABLED: ApiError = ApiError::forbidden("account_disabled", "帳號已停用");

pub fn routes(
    trusted_proxies: Vec<client_ip::Cidr>,
    login_burst: u32,
    login_replenish: std::time::Duration,
) -> Router<AppState> {
    Router::new()
        .route("/api/auth/google/login", get(login))
        .route("/api/auth/google/link", post(link_start))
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
#[doc(hidden)]
pub fn preferred_language(headers: &HeaderMap) -> &'static str {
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
        let token_hash = hash_token(token);
        store::delete_session(&state.pool, &token_hash).await?;
        state.api_limiter.forget(&token_hash);
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session_cookie(&state, "", 0))],
    )
        .into_response())
}

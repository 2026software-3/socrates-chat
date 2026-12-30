use axum::{extract::FromRequestParts, http::request::Parts};
use chrono::Utc;
use serde::Serialize;
use uuid::Uuid;

use super::{
    ACCOUNT_DISABLED, session_token_hash,
    store::{self, SessionUser},
};
use crate::{AppState, error::ApiError};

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
    pub session_id: Uuid,
    pub roles: Roles,
    pub must_change_password: bool,
}

/// 同 `CurrentUser`，但不要求已更改臨時密碼；只給 `/api/me` 與改密碼使用。
#[derive(Clone)]
pub struct AnyCurrentUser(pub CurrentUser);

#[derive(Clone)]
pub(crate) struct MaintenanceAuthenticatedUser(pub AnyCurrentUser);

pub(super) fn cached_maintenance_user(parts: &Parts) -> Option<AnyCurrentUser> {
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
        let Some(SessionUser {
            user,
            session,
            teacher,
            student,
        }) = store::find_active_session(&state.pool, &token_hash, Utc::now()).await?
        else {
            state.api_limiter.forget(&token_hash);
            return Err(ApiError::unauthorized());
        };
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
            session_id: session.id,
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

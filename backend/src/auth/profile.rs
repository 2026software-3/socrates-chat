use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    AnyCurrentUser, CurrentUser, Roles,
    store::{self, display_name_sql},
};
use crate::{AppState, catalog::nullable, error::ApiError};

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
pub(super) fn is_locked_demo_account(state: &AppState, user: &store::User) -> bool {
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

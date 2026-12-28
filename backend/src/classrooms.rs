pub mod ai_settings;
pub mod ai_store;
pub mod roster;
pub mod roster_store;
pub mod store;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::get,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    accounts::{DeleteSpec, clean_reason, confirmation, delete_with_audit, ensure_confirmed},
    audit::{self, AuditAction, AuditEntry},
    auth::{CurrentUser, RequireTeacher},
    catalog::nullable,
    classrooms::store::{Classroom, ClassroomChanges, ClassroomStoreError, ListedClassroom},
    error::ApiError,
    input_text::{Lines, MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS, clean},
};

const MAX_CLASSROOM_YEAR_LABEL_CHARS: usize = 30;

/// 教室與學生人數統計；建立、查看、編輯教室都回這個形狀。
#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ClassroomDetail {
    #[serde(flatten)]
    classroom: Classroom,
    student_count: i64,
    joined_count: i64,
    never_logged_in_count: i64,
}

async fn with_statistics(
    state: &AppState,
    classroom: Classroom,
) -> Result<ClassroomDetail, ApiError> {
    let stats = store::student_statistics(&state.pool, classroom.id).await?;
    Ok(ClassroomDetail {
        classroom,
        student_count: stats.student_count,
        joined_count: stats.joined_count,
        never_logged_in_count: stats.student_count - stats.joined_count,
    })
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/classrooms",
            get(list_classrooms).post(create_classroom),
        )
        .route(
            "/api/classrooms/{id}",
            get(get_classroom)
                .patch(update_classroom)
                .delete(delete_classroom),
        )
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewClassroom {
    #[schema(max_length = 100)]
    name: Option<String>,
    #[serde(default)]
    #[schema(max_length = 30)]
    year_label: Option<String>,
    #[serde(default)]
    #[schema(max_length = 2000)]
    description: Option<String>,
}

/// PATCH 欄位：未提供時保留原值，`null` 可清除選填欄位。
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ClassroomPatch {
    is_archived: Option<bool>,
    /// 封存或復原的選填原因，寫入稽核日誌
    #[schema(max_length = 500)]
    reason: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(max_length = 100)]
    name: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(max_length = 30)]
    year_label: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    #[schema(max_length = 2000)]
    description: Option<Option<String>>,
}

/// `current` 是修改前的值：沒改動就照舊收下，在上限調低之前建立的教室仍能修改其他欄位（S-22）。
fn checked_name(name: Option<String>, current: Option<&str>) -> Result<String, ApiError> {
    let name = name.unwrap_or_default();
    if current == Some(name.trim()) {
        return Ok(name.trim().to_owned());
    }
    clean(&name, MAX_TITLE_CHARS, Lines::Single).ok_or(ApiError::bad_request(
        "invalid_classroom_name",
        "教室名稱不可為空或超過 100 個字元",
    ))
}

/// 選填欄位：空白視為清除；沒改動時同樣不檢查。
fn checked_optional(
    value: Option<String>,
    current: Option<&str>,
    (max_chars, lines): (usize, Lines),
    error: ApiError,
) -> Result<Option<String>, ApiError> {
    let value = value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    match value {
        Some(value) if current != Some(value.as_str()) => {
            clean(&value, max_chars, lines).map(Some).ok_or(error)
        }
        unchanged => Ok(unchanged),
    }
}

fn checked_year_label(
    value: Option<String>,
    current: Option<&str>,
) -> Result<Option<String>, ApiError> {
    checked_optional(
        value,
        current,
        (MAX_CLASSROOM_YEAR_LABEL_CHARS, Lines::Single),
        ApiError::bad_request("invalid_classroom_year_label", "年度標籤不可超過 30 個字元"),
    )
}

fn checked_description(
    value: Option<String>,
    current: Option<&str>,
) -> Result<Option<String>, ApiError> {
    checked_optional(
        value,
        current,
        (MAX_DESCRIPTION_CHARS, Lines::Multi),
        ApiError::bad_request("invalid_classroom_description", "說明不可超過 2,000 個字元"),
    )
}

fn map_store_error(error: ClassroomStoreError) -> ApiError {
    match error {
        ClassroomStoreError::NameTaken => {
            ApiError::conflict("classroom_name_taken", "教室名稱已被使用")
        }
        ClassroomStoreError::Database(error) => error.into(),
    }
}

fn parse_id(raw: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(raw).map_err(|_| ApiError::not_found())
}

#[derive(Deserialize)]
pub(crate) struct ClassroomFilter {
    classroom_id: Option<String>,
}

/// 解析 `?classroom_id=`：有帶時必須是操作者可管理的教室（否則與不存在相同的 404）。
pub(crate) async fn filtered_classroom(
    state: &AppState,
    cu: &CurrentUser,
    filter: &ClassroomFilter,
) -> Result<Option<Uuid>, ApiError> {
    match &filter.classroom_id {
        Some(raw) => Ok(Some(visible_classroom(state, cu, raw).await?.id)),
        None => Ok(None),
    }
}

/// 路徑上的教室，必須是操作者可管理的（建立者或管理者）；
/// 格式不正確、不存在與他人的教室都回相同的 404，不外露教室是否存在。
pub(crate) async fn visible_classroom(
    state: &AppState,
    cu: &CurrentUser,
    raw_id: &str,
) -> Result<Classroom, ApiError> {
    store::get_visible(&state.pool, parse_id(raw_id)?, cu.user.id, cu.roles.admin)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// 列出可管理的教室：教師只看自己建立的，管理者看全部。
#[utoipa::path(
    get,
    path = "/api/classrooms",
    tag = "classrooms",
    summary = "列出可管理的教室",
    responses((status = 200, description = "含學生數、進行中活動數與下個截止時間的教室列表，封存教室仍提供統計", body = Vec<ListedClassroom>), crate::error::CommonErrors)
)]
pub(crate) async fn list_classrooms(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
) -> Result<Json<Vec<ListedClassroom>>, ApiError> {
    Ok(Json(
        store::list(&state.pool, cu.user.id, cu.roles.admin).await?,
    ))
}

/// 教師建立教室；管理者可管理所有教室，但教室建立者需為教師。
#[utoipa::path(
    post,
    path = "/api/classrooms",
    tag = "classrooms",
    summary = "建立教室",
    request_body = NewClassroom,
    responses((status = 201, description = "已建立", body = ClassroomDetail), (status = 400, description = "invalid_classroom_name、invalid_classroom_year_label、invalid_classroom_description", body = crate::error::ErrorBody), (status = 409, description = "classroom_name_taken", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn create_classroom(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Json(body): Json<NewClassroom>,
) -> Result<(StatusCode, Json<ClassroomDetail>), ApiError> {
    if !cu.roles.teacher {
        return Err(ApiError::forbidden("forbidden", "只有教師可建立教室"));
    }
    let name = checked_name(body.name, None)?;
    let year_label = checked_year_label(body.year_label, None)?;
    let description = checked_description(body.description, None)?;
    let classroom = store::create(
        &state.pool,
        cu.user.id,
        &name,
        year_label.as_deref(),
        description.as_deref(),
    )
    .await
    .map_err(map_store_error)?;
    Ok((
        StatusCode::CREATED,
        Json(with_statistics(&state, classroom).await?),
    ))
}

/// 查看教室；不存在與其他教師建立的教室都回相同 404。
#[utoipa::path(
    get,
    path = "/api/classrooms/{id}",
    tag = "classrooms",
    summary = "查看教室",
    params(("id" = Uuid, Path, description = "教室 ID")),
    responses((status = 200, description = "教室", body = ClassroomDetail), crate::error::CommonErrors)
)]
pub(crate) async fn get_classroom(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
) -> Result<Json<ClassroomDetail>, ApiError> {
    let classroom = visible_classroom(&state, &cu, &raw_id).await?;
    with_statistics(&state, classroom).await.map(Json)
}

/// 編輯教室；管理者可編輯任一教室，教師只能編輯自己建立的教室。
#[utoipa::path(
    patch,
    path = "/api/classrooms/{id}",
    tag = "classrooms",
    summary = "編輯教室",
    params(("id" = Uuid, Path, description = "教室 ID")),
    request_body = ClassroomPatch,
    responses((status = 200, description = "已更新", body = ClassroomDetail), (status = 400, description = "invalid_classroom_name、invalid_classroom_year_label、invalid_classroom_description", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived / classroom_name_taken", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn update_classroom(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Json(body): Json<ClassroomPatch>,
) -> Result<Json<ClassroomDetail>, ApiError> {
    let id = parse_id(&raw_id)?;
    let current = visible_classroom(&state, &cu, &raw_id).await?;
    let name = body
        .name
        .map(|value| checked_name(value, Some(&current.name)))
        .transpose()?;
    let year_label = body
        .year_label
        .map(|value| checked_year_label(value, current.year_label.as_deref()))
        .transpose()?;
    let description = body
        .description
        .map(|value| checked_description(value, current.description.as_deref()))
        .transpose()?;
    let reason = body.reason;
    let changes = ClassroomChanges {
        is_archived: body.is_archived,
        name,
        year_label,
        description,
    };
    // 鎖住教室列後在同一個交易內更新並寫稽核，封存狀態是否改變以鎖定後的值為準
    let mut tx = state.pool.begin().await?;
    let was_archived: bool =
        sqlx::query_scalar("SELECT is_archived FROM classrooms WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(ApiError::not_found)?;
    if was_archived
        && (changes.name.is_some() || changes.year_label.is_some() || changes.description.is_some())
    {
        return Err(ApiError::classroom_archived());
    }
    let updated = store::update_visible(&mut *tx, id, cu.user.id, cu.roles.admin, changes)
        .await
        .map_err(map_store_error)?
        .ok_or_else(ApiError::not_found)?;
    if updated.is_archived != was_archived {
        let action = if updated.is_archived {
            AuditAction::ClassroomArchived
        } else {
            AuditAction::ClassroomRestored
        };
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, action, &updated.name)
                .reason(clean_reason(reason).as_deref()),
        )
        .await?;
    }
    tx.commit().await?;
    with_statistics(&state, updated).await.map(Json)
}

/// 刪除教室的確認：必須與教室名稱相同（S-14）。
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct DeleteClassroomBody {
    confirm_name: String,
    /// 選填原因，寫入稽核日誌
    #[schema(max_length = 500)]
    reason: Option<String>,
}

/// 永久刪除教室；封存的教室可直接刪除，不必先復原。
#[utoipa::path(
    delete,
    path = "/api/classrooms/{id}",
    tag = "classrooms",
    summary = "永久刪除教室，連同活動、修課名單、活動對話與總結（不可復原）",
    params(("id" = Uuid, Path, description = "教室 ID")),
    request_body = DeleteClassroomBody,
    responses((status = 204, description = "已刪除"), (status = 400, description = "confirmation_mismatch", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn delete_classroom(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    body: Result<Json<DeleteClassroomBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    // 先確認教室存在且可管理（否則 404），再檢查確認欄位
    let classroom = visible_classroom(&state, &cu, &raw_id).await?;
    let body = confirmation(body)?;
    ensure_confirmed(&body.confirm_name, &classroom.name)?;
    // 名單、活動與其中的對話、總結由外鍵連動刪除；個人練習、點數與成就不受影響
    delete_with_audit(
        &state.pool,
        &DeleteSpec {
            lock: "SELECT id FROM classrooms WHERE id = $1 FOR UPDATE",
            count_conversations: "SELECT count(*) FROM conversations WHERE classroom_id = $1",
            delete: "DELETE FROM classrooms WHERE id = $1",
            action: AuditAction::ClassroomDeleted,
        },
        classroom.id,
        cu.user.id,
        &classroom.name,
        body.reason,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Archived classrooms are read-only. Personal practice has no classroom.
pub(crate) async fn ensure_writable<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Postgres>,
    id: Uuid,
) -> Result<(), ApiError> {
    let archived: bool =
        sqlx::query_scalar("SELECT is_archived FROM classrooms WHERE id = $1 FOR SHARE")
            .bind(id)
            .fetch_one(executor)
            .await?;
    if archived {
        Err(ApiError::classroom_archived())
    } else {
        Ok(())
    }
}

/// 取得「自己的」對話，並確認學生仍在它所在教室的名單內、教室未封存，只查一次對話。
/// 已移出該教室名單的學生即使還在別班名單內，也立即失去這間教室的權限（S-01.4），
/// 比照從不在名單內的教室開始對話，回 404。
/// 呼叫端應傳入交易中的連線：名單列與教室列的 `FOR SHARE` 鎖會持續到交易結束，
/// 移出名單（`DELETE`）與封存教室（`FOR UPDATE`）因此不會在檢查與寫入之間插進來。
pub(crate) async fn writable_conversation(
    conn: &mut sqlx::PgConnection,
    user: Uuid,
    id: Uuid,
) -> Result<crate::chat::Conversation, ApiError> {
    let conversation = crate::chat::owned_conversation_in(&mut *conn, user, id).await?;
    if let Some(room) = conversation.classroom_id {
        let enrolled: Option<bool> = sqlx::query_scalar(
            "SELECT true FROM enrollments WHERE classroom_id = $1 AND user_id = $2 FOR SHARE",
        )
        .bind(room)
        .bind(user)
        .fetch_optional(&mut *conn)
        .await?;
        if enrolled.is_none() {
            return Err(ApiError::not_found());
        }
        ensure_writable(&mut *conn, room).await?;
    }
    Ok(conversation)
}

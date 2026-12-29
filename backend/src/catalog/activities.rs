use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

use super::{
    Activity,
    activity_store::{self, ActivityFilter, ActivityStatus, ListedActivity},
    check_description, checked_title, nullable,
};
use crate::{
    AppState,
    accounts::{DeleteSpec, clean_reason, confirmation, delete_with_audit, ensure_confirmed},
    audit::{self, AuditAction, AuditEntry},
    auth::{CurrentUser, RequireTeacher},
    classrooms::{ClassroomFilter, filtered_classroom, visible_classroom},
    error::ApiError,
    pagination::{self, DbTime, Page, Pagination},
};

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewActivity {
    #[schema(max_length = 100)]
    title: String,
    #[serde(default)]
    #[schema(max_length = 2000)]
    description: String,
    /// 題目清單（S-04.7、F-29.1）：必填且至少一個；沒帶、為空、題目不存在或已停用都回 `invalid_topic`
    topic_ids: Option<Vec<Uuid>>,
    /// 相容舊欄位（單一題目）
    topic_id: Option<Uuid>,
    /// 活動所屬的教室（必填、建立後不可更改）；沒帶回 `invalid_classroom`，
    /// 教室不存在或不是自己管理的教室一律回 `404 not_found`
    classroom_id: Option<Uuid>,
    opens_at: Option<DateTime<Utc>>,
    closes_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ActivityPatch {
    #[schema(max_length = 100)]
    title: Option<String>,
    #[schema(max_length = 2000)]
    description: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    topic_ids: Option<Option<Vec<Uuid>>>,
    #[serde(default, deserialize_with = "nullable")]
    topic_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "nullable")]
    opens_at: Option<Option<DateTime<Utc>>>,
    #[serde(default, deserialize_with = "nullable")]
    closes_at: Option<Option<DateTime<Utc>>>,
}

fn validate_schedule(
    opens: Option<DateTime<Utc>>,
    closes: Option<DateTime<Utc>>,
) -> Result<(), ApiError> {
    if matches!((opens, closes), (Some(o), Some(c)) if c <= o) {
        return Err(ApiError::bad_request(
            "invalid_schedule",
            "結束時間必須晚於開始時間",
        ));
    }
    Ok(())
}

/// 新設定的開始／結束時間不可早於現在。比較基準取到分鐘（表單只到分鐘，送達時已過數秒），
/// 只檢查被改動的值：既有的過去時間（例如已結束的活動）沒改動就不受影響。
fn validate_not_past(
    new: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
    old: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
) -> Result<(), ApiError> {
    let now = Utc::now().timestamp();
    let floor = now - now.rem_euclid(60);
    let past = |new: Option<DateTime<Utc>>, old: Option<DateTime<Utc>>| {
        new != old && matches!(new, Some(t) if t.timestamp() < floor)
    };
    if past(new.0, old.0) || past(new.1, old.1) {
        return Err(ApiError::bad_request(
            "schedule_in_past",
            "開始與結束時間不可早於現在",
        ));
    }
    Ok(())
}

/// 活動最多可含的題目數（資料表 `activity_topics.position` 的 CHECK 為同一個數字）。
const MAX_TOPICS_PER_ACTIVITY: usize = 5;

fn validate_topic_list(ids: &[Uuid]) -> Result<(), ApiError> {
    if ids.is_empty() {
        return Err(ApiError::bad_request("invalid_topic", "請選擇題目"));
    }
    if ids.len() > MAX_TOPICS_PER_ACTIVITY {
        return Err(ApiError::bad_request("invalid_topic", "題目數量最多 5 個"));
    }
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    if unique.len() != ids.len() {
        return Err(ApiError::bad_request("invalid_topic", "題目不可重複"));
    }
    Ok(())
}

/// 活動已有對話時，題目清單的變更是否違反鎖定：第一個題目不能換（它決定新學生拿到哪一題）、
/// 已有對話的題目不能移除，且與其他既有題目的相對順序不能改變。`locked` 為空表示沒有對話。
fn topic_change_locked(current: &[Uuid], new: &[Uuid], locked: &[Uuid]) -> bool {
    if locked.is_empty() {
        return false;
    }
    if new.first() != current.first() {
        return true;
    }
    let pos = |list: &[Uuid], t: &Uuid| list.iter().position(|x| x == t);
    locked.iter().any(|l| {
        let (Some(cur_l), Some(new_l)) = (pos(current, l), pos(new, l)) else {
            return true;
        };
        current.iter().enumerate().any(|(cur_o, other)| {
            other != l && pos(new, other).is_some_and(|new_o| (cur_o < cur_l) != (new_o < new_l))
        })
    })
}

/// 一次查詢確認所有題目都存在，且新選用的題目都已啟用（F-03.2、Issue #43）；
/// `ids` 須已通過 `validate_topic_list`（不重複）。`already_selected` 是活動目前已有的題目：
/// 它們之後才被停用也照舊沿用，不因此讓整個更新失敗，只有新加入的題目要求啟用。建立活動時傳空陣列。
async fn ensure_topics_selectable<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    ids: &[Uuid],
    already_selected: &[Uuid],
) -> Result<(), ApiError> {
    let found: Vec<(Uuid, bool)> =
        sqlx::query_as("SELECT id, is_active FROM topics WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(executor)
            .await?;
    if found.len() != ids.len() {
        return Err(ApiError::bad_request("invalid_topic", "題目不存在"));
    }
    if found
        .iter()
        .any(|(id, active)| !active && !already_selected.contains(id))
    {
        return Err(ApiError::bad_request("invalid_topic", "題目已停用"));
    }
    Ok(())
}

/// 活動分頁；只給 OpenAPI 描述（泛型的 `Page<T>` 會把項目欄位展開，無法 `$ref`）。
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(crate) struct ActivityPage {
    items: Vec<ListedActivity>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ActivityQuery {
    #[serde(flatten)]
    page: Pagination,
    #[serde(flatten)]
    classroom: ClassroomFilter,
    archived: Option<String>,
    status: Option<ActivityStatus>,
    closes_before: Option<DbTime>,
}

#[utoipa::path(
    get,
    path = "/api/activities",
    tag = "activities",
    summary = "列出活動（自己管理的教室內的活動；管理者為全部；預設列出所有狀態）",
    params(
        ("limit" = Option<u16>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前頁 next_cursor"),
        ("classroom_id" = Option<Uuid>, Query, description = "只看這間教室；不是自己管理的教室回 404"),
        ("archived" = Option<bool>, Query, description = "true 只列已封存的活動；預設只列未封存的"),
        ("status" = Option<ActivityStatus>, Query, description = "依活動狀態篩選，與開放時間無關"),
        ("closes_before" = Option<DateTime<Utc>>, Query, description = "只列進行中（已發布、已開放、未截止，活動與教室都未封存）且在這個時間之前截止的活動，改依 closes_at ASC, id ASC 排序"),
    ),
    responses((status = 200, description = "活動分頁，依 created_at DESC, id ASC；有 closes_before 時依 closes_at ASC, id ASC", body = ActivityPage), (status = 400, description = "invalid_limit / invalid_cursor / invalid_archived / validation（不合法的 status 或 closes_before）", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn list_activities(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    query: Result<Query<ActivityQuery>, QueryRejection>,
) -> Result<Json<Page<ListedActivity>>, ApiError> {
    let Query(query) =
        query.map_err(|_| ApiError::bad_request("validation", "活動篩選條件不正確"))?;
    let limit = query.page.limit()?;
    // 兩種排序的游標時間意義不同，用不同的資源名稱避免混用
    let resource = match query.closes_before {
        Some(_) => "activities-closing",
        None => "activities",
    };
    let after: Option<(DbTime, Uuid)> = query.page.cursor(resource)?;
    let classroom = filtered_classroom(&state, &cu, &query.classroom).await?;
    let rows = activity_store::list(
        &state.pool,
        cu.user.id,
        cu.roles.admin,
        ActivityFilter {
            classroom,
            archived: pagination::parse_archived(query.archived.as_deref())?,
            status: query.status,
            closes_before: query.closes_before,
        },
        after,
        (limit + 1) as i64,
    )
    .await?;
    Ok(Json(pagination::page(rows, limit, resource, |row| {
        let activity = &row.activity;
        let time = match query.closes_before {
            Some(_) => activity.closes_at,
            None => Some(activity.created_at),
        };
        (time, activity.id)
    })?))
}

#[utoipa::path(
    get,
    path = "/api/activities/{id}",
    tag = "activities",
    summary = "讀取活動",
    params(("id" = Uuid, Path, description = "活動 ID")),
    responses((status = 200, description = "活動", body = Activity), crate::error::CommonErrors)
)]
pub(crate) async fn get_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Activity>, ApiError> {
    activity_store::get_visible(&state.pool, id, cu.user.id, cu.roles.admin)
        .await?
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

#[utoipa::path(
    post,
    path = "/api/activities",
    tag = "activities",
    summary = "在教室內建立活動（草稿）",
    request_body = NewActivity,
    responses((status = 201, description = "已建立", body = Activity), (status = 400, description = "invalid_schedule / schedule_in_past / invalid_title / invalid_activity_description / invalid_topic（題目不存在或已停用）/ invalid_classroom", body = crate::error::ErrorBody), (status = 404, description = "not_found：教室不存在或不是自己管理的教室", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn create_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Json(b): Json<NewActivity>,
) -> Result<(StatusCode, Json<Activity>), ApiError> {
    let title = checked_title(&b.title, None)?;
    check_description(&b.description, None)?;
    let topic_ids = b
        .topic_ids
        .or(b.topic_id.map(|t| vec![t]))
        .unwrap_or_default();
    validate_topic_list(&topic_ids)?;
    let Some(classroom_id) = b.classroom_id else {
        return Err(ApiError::bad_request("invalid_classroom", "請選擇教室"));
    };
    // 不是自己管理的教室與不存在的教室回應相同
    let classroom = visible_classroom(&state, &cu, &classroom_id.to_string()).await?;
    ensure_topics_selectable(&state.pool, &topic_ids, &[]).await?;
    validate_not_past((b.opens_at, b.closes_at), (None, None))?;
    validate_schedule(b.opens_at, b.closes_at)?;
    let mut tx = state.pool.begin().await?;
    crate::books::store::lock_catalog(&mut tx).await?;
    crate::classrooms::ensure_writable(&mut *tx, classroom.id).await?;
    let a = activity_store::create_with_schedule(
        &mut *tx,
        classroom.id,
        cu.user.id,
        &title,
        &b.description,
        &topic_ids,
        (b.opens_at, b.closes_at),
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(a)))
}

async fn apply_activity_topics(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    activity_id: Uuid,
    new_topics: Option<Vec<Uuid>>,
    legacy_topic: Option<Uuid>,
) -> Result<(), ApiError> {
    if new_topics.is_none() && legacy_topic.is_none() {
        return Ok(());
    }
    let current_topics: Vec<Uuid> = sqlx::query_scalar(
        "SELECT topic_id FROM activity_topics WHERE activity_id = $1 ORDER BY position ASC",
    )
    .bind(activity_id)
    .fetch_all(&mut **tx)
    .await?;
    let new_ids: Vec<Uuid> = match (new_topics, legacy_topic) {
        (Some(ids), _) => ids,
        (None, first) => first
            .into_iter()
            .chain(
                current_topics
                    .iter()
                    .copied()
                    .skip(1)
                    .filter(|t| Some(*t) != first),
            )
            .collect(),
    };
    if new_ids == current_topics {
        return Ok(());
    }
    ensure_topics_selectable(&mut **tx, &new_ids, &current_topics).await?;

    // 對話的 topic_id 為 NULL（題目已被刪除）時不知道鎖的是哪一題，整份清單都視為已鎖
    let conv_topics: Vec<Option<Uuid>> =
        sqlx::query_scalar("SELECT DISTINCT topic_id FROM conversations WHERE activity_id = $1")
            .bind(activity_id)
            .fetch_all(&mut **tx)
            .await?;
    let locked: Vec<Uuid> = if conv_topics.contains(&None) {
        current_topics.clone()
    } else {
        conv_topics.into_iter().flatten().collect()
    };
    if topic_change_locked(&current_topics, &new_ids, &locked) {
        return Err(ApiError::conflict(
            "activity_topic_locked",
            "已有學生開始對話，不能更換題目",
        ));
    }

    // 保留未移除的題目列及其獨立書單；新增題目由資料庫 trigger 複製預設書單。
    crate::books::store::sync_activity_topics(tx, activity_id, &new_ids).await?;
    Ok(())
}

#[utoipa::path(
    patch,
    path = "/api/activities/{id}",
    tag = "activities",
    summary = "修改活動（merge-patch）",
    params(("id" = Uuid, Path, description = "活動 ID")),
    request_body = ActivityPatch,
    responses((status = 200, description = "更新後的活動", body = Activity), (status = 400, description = "invalid_schedule / schedule_in_past / invalid_title / invalid_activity_description / invalid_topic（新加入的題目不存在或已停用；活動本來就有的題目不受影響）", body = crate::error::ErrorBody), (status = 409, description = "activity_topic_locked / classroom_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn update_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(p): Json<ActivityPatch>,
) -> Result<Json<Activity>, ApiError> {
    // 活動必須有題目：不能清除，若有傳入必須包含至少一個存在且不重複的題目（最多 5 個）
    // 舊欄位 `topic_id` 只換掉第一個題目，其餘題目與順序不變。
    let (new_topics, legacy_topic) = match (p.topic_ids, p.topic_id) {
        (Some(None), _) | (_, Some(None)) => {
            return Err(ApiError::bad_request("invalid_topic", "請選擇題目"));
        }
        (Some(Some(ids)), _) => {
            validate_topic_list(&ids)?;
            (Some(ids), None)
        }
        (None, Some(Some(t))) => (None, Some(t)),
        (None, None) => (None, None),
    };
    // 鎖住活動列再檢查對話：開始對話時會以 FOR SHARE 鎖同一列，
    // 所以「檢查沒有對話」與「更換題目」之間不會有新對話插進來。
    let mut tx = state.pool.begin().await?;
    crate::books::store::lock_catalog(&mut tx).await?;
    type Current = (
        Uuid,
        String,
        String,
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
    );
    let current: Option<Current> = sqlx::query_as(
        "SELECT a.classroom_id, a.title, a.description, a.opens_at, a.closes_at FROM activities a JOIN classrooms cl ON cl.id = a.classroom_id
         WHERE a.id = $1 AND ($2 OR cl.created_by = $3) FOR UPDATE OF a",
    )
    .bind(id)
    .bind(cu.roles.admin)
    .bind(cu.user.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((classroom, old_title, old_description, old_opens, old_closes)) = current else {
        return Err(ApiError::not_found());
    };
    let title = p
        .title
        .as_deref()
        .map(|t| checked_title(t, Some(&old_title)))
        .transpose()?;
    if let Some(description) = &p.description {
        check_description(description, Some(&old_description))?;
    }
    crate::classrooms::ensure_writable(&mut *tx, classroom).await?;
    let opens_at = p.opens_at.unwrap_or(old_opens);
    let closes_at = p.closes_at.unwrap_or(old_closes);
    validate_not_past((opens_at, closes_at), (old_opens, old_closes))?;
    validate_schedule(opens_at, closes_at)?;

    apply_activity_topics(&mut tx, id, new_topics, legacy_topic).await?;

    sqlx::query(
        "UPDATE activities SET title = COALESCE($2, title), description = COALESCE($3, description),
                translations = CASE
                    WHEN ($2::text IS NOT NULL AND $2 <> title)
                      OR ($3::text IS NOT NULL AND $3 <> description)
                    THEN (
                        SELECT COALESCE(jsonb_object_agg(lang, fields
                            - CASE WHEN $2 IS NOT NULL AND $2 <> title THEN 'title' ELSE '' END
                            - CASE WHEN $3 IS NOT NULL AND $3 <> description THEN 'description' ELSE '' END), '{}')
                        FROM jsonb_each(translations) AS entries(lang, fields)
                    )
                    ELSE translations END,
                opens_at = $4, closes_at = $5, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(title)
    .bind(p.description)
    .bind(opens_at)
    .bind(closes_at)
    .execute(&mut *tx)
    .await?;

    let activity = activity_store::find_by_id(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(Json(activity))
}

async fn set_status(
    state: &AppState,
    cu: &CurrentUser,
    id: Uuid,
    status: &'static str,
) -> Result<Json<Activity>, ApiError> {
    // 一個語句同時檢查可見性、教室與活動未封存並更新；沒有命中時才查原因（404 或 409）
    if let Some(activity) =
        activity_store::set_status_writable(&state.pool, id, cu.user.id, cu.roles.admin, status)
            .await?
    {
        return Ok(Json(activity));
    }
    let activity = activity_store::get_visible(&state.pool, id, cu.user.id, cu.roles.admin)
        .await?
        .ok_or_else(ApiError::not_found)?;
    crate::classrooms::ensure_writable(&state.pool, activity.classroom_id).await?;
    Err(ApiError::conflict("activity_archived", "活動已封存"))
}

#[utoipa::path(
    post,
    path = "/api/activities/{id}/publish",
    tag = "activities",
    summary = "發布（或重新開放）活動",
    params(("id" = Uuid, Path, description = "活動 ID")),
    responses((status = 200, description = "活動", body = Activity), (status = 409, description = "classroom_archived / activity_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn publish_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Activity>, ApiError> {
    set_status(&state, &cu, id, "published").await
}

#[utoipa::path(
    post,
    path = "/api/activities/{id}/close",
    tag = "activities",
    summary = "停止開放活動",
    params(("id" = Uuid, Path, description = "活動 ID")),
    responses((status = 200, description = "活動", body = Activity), (status = 409, description = "classroom_archived / activity_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn close_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Activity>, ApiError> {
    set_status(&state, &cu, id, "closed").await
}

#[derive(Deserialize)]
pub(crate) struct ReasonQuery {
    reason: Option<String>,
}

async fn set_archived(
    state: &AppState,
    cu: &CurrentUser,
    id: Uuid,
    archived: bool,
    reason: Option<String>,
) -> Result<Json<Activity>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let current: Option<(bool, bool)> = sqlx::query_as(
        "SELECT a.is_archived, cl.is_archived FROM activities a JOIN classrooms cl ON cl.id = a.classroom_id
         WHERE a.id = $1 AND ($2 OR cl.created_by = $3) FOR UPDATE OF a",
    )
    .bind(id)
    .bind(cu.roles.admin)
    .bind(cu.user.id)
    .fetch_optional(&mut *tx)
    .await?;
    let (was_archived, classroom_archived) = current.ok_or_else(ApiError::not_found)?;
    if classroom_archived {
        return Err(ApiError::classroom_archived());
    }
    let updated = activity_store::set_archived(&mut *tx, id, archived).await?;
    if was_archived != archived {
        let action = if archived {
            AuditAction::ActivityArchived
        } else {
            AuditAction::ActivityRestored
        };
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, action, &updated.title)
                .reason(clean_reason(reason).as_deref()),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(updated))
}

#[utoipa::path(
    post,
    path = "/api/activities/{id}/archive",
    tag = "activities",
    summary = "封存活動（學生看不到、不能開新對話，既有對話照舊；可復原）",
    params(("id" = Uuid, Path, description = "活動 ID"), ("reason" = Option<String>, Query, description = "選填原因，寫入稽核日誌")),
    responses((status = 200, description = "活動", body = Activity), (status = 409, description = "classroom_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn archive_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(q): Query<ReasonQuery>,
) -> Result<Json<Activity>, ApiError> {
    set_archived(&state, &cu, id, true, q.reason).await
}

#[utoipa::path(
    post,
    path = "/api/activities/{id}/unarchive",
    tag = "activities",
    summary = "復原已封存的活動",
    params(("id" = Uuid, Path, description = "活動 ID"), ("reason" = Option<String>, Query, description = "選填原因，寫入稽核日誌")),
    responses((status = 200, description = "活動", body = Activity), (status = 409, description = "classroom_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn unarchive_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(q): Query<ReasonQuery>,
) -> Result<Json<Activity>, ApiError> {
    set_archived(&state, &cu, id, false, q.reason).await
}

/// 刪除活動的確認：必須與活動標題相同（S-14）。
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct DeleteActivityBody {
    confirm_title: String,
    /// 選填原因，寫入稽核日誌
    #[schema(max_length = 500)]
    reason: Option<String>,
}

#[utoipa::path(
    delete,
    path = "/api/activities/{id}",
    tag = "activities",
    summary = "永久刪除活動，連同該活動的所有對話與總結（不可復原）",
    params(("id" = Uuid, Path, description = "活動 ID")),
    request_body = DeleteActivityBody,
    responses((status = 204, description = "已刪除"), (status = 400, description = "confirmation_mismatch", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn delete_activity(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<DeleteActivityBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    // 先確認活動存在且可管理（否則 404），再檢查確認欄位
    let activity = activity_store::get_visible(&state.pool, id, cu.user.id, cu.roles.admin)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let body = confirmation(body)?;
    ensure_confirmed(&body.confirm_title, &activity.title)?;
    // 對話、訊息、總結與主張分組由外鍵連動刪除；封存的教室也可以刪除其中的活動
    delete_with_audit(
        &state.pool,
        &DeleteSpec {
            lock: "SELECT id FROM activities WHERE id = $1 FOR UPDATE",
            count_conversations: "SELECT count(*) FROM conversations WHERE activity_id = $1",
            delete: "DELETE FROM activities WHERE id = $1",
            action: AuditAction::ActivityDeleted,
        },
        id,
        cu.user.id,
        &activity.title,
        body.reason,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

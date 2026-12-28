pub mod activity_store;
pub mod topic_dimensions;
pub mod topic_translations;

use crate::catalog::activity_store::{ActivityFilter, ActivityStatus, ListedActivity};
use crate::catalog::topic_translations::{Translations, prepare};
use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
    routing::{get, patch, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    AppState,
    accounts::{DeleteSpec, clean_reason, confirmation, delete_with_audit, ensure_confirmed},
    audit::{self, AuditAction, AuditEntry},
    auth::{RequireStudent, RequireTeacher},
    classrooms::{ClassroomFilter, filtered_classroom, visible_classroom},
    error::ApiError,
    input_text::{Lines, MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS, clean},
    pagination::{self, DbTime, Page, Pagination},
};

pub use crate::catalog::activity_store::Activity;

/// PATCH 的三態欄位：沒帶＝`None`（保留）、`null`＝`Some(None)`（清除）、有值＝`Some(Some(v))`。
pub(crate) fn nullable<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/topics",
            get(list_topics_for_teacher).post(create_topic_for_teacher),
        )
        .route("/api/topics/{id}", patch(update_topic_for_teacher))
        .route(
            "/api/activities",
            get(list_activities).post(create_activity),
        )
        .route(
            "/api/activities/{id}",
            get(get_activity)
                .patch(update_activity)
                .delete(delete_activity),
        )
        .route("/api/activities/{id}/archive", post(archive_activity))
        .route("/api/activities/{id}/unarchive", post(unarchive_activity))
        .route("/api/activities/{id}/publish", post(publish_activity))
        .route("/api/activities/{id}/close", post(close_activity))
        .route("/api/catalog", get(available))
}

/// 單一引導問題的字數上限（S-04.8）。
pub(crate) const MAX_GUIDING_QUESTION_CHARS: usize = 200;

/// 檢查題目或活動的標題，回傳去頭尾空白後的內容。`current` 是修改前的標題：
/// 沒改動就照舊收下，在上限訂定之前建立的長標題不會擋住其他欄位的修改（S-22）。
fn checked_title(raw: &str, current: Option<&str>) -> Result<String, ApiError> {
    if current == Some(raw.trim()) {
        return Ok(raw.trim().to_owned());
    }
    clean(raw, MAX_TITLE_CHARS, Lines::Single).ok_or_else(ApiError::invalid_title)
}

/// 說明是選填，可以留空；沒改動時同樣不檢查。
fn check_description(raw: &str, current: Option<&str>) -> Result<(), ApiError> {
    if raw.trim().is_empty()
        || current == Some(raw)
        || clean(raw, MAX_DESCRIPTION_CHARS, Lines::Multi).is_some()
    {
        return Ok(());
    }
    Err(ApiError::bad_request(
        "invalid_activity_description",
        "說明最多 2,000 個字元",
    ))
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct Topic {
    pub id: Uuid,
    pub title: String,
    /// Deprecated：引導問題取代題目內容（S-04.8 修訂），之後另案移除。
    #[schema(deprecated)]
    pub description: String,
    pub is_active: bool,
    #[serde(default)]
    pub guiding_questions: Vec<String>,
    #[sqlx(json)]
    #[serde(skip_serializing_if = "Translations::is_empty")]
    pub translations: Translations,
    #[sqlx(default)]
    pub title_pending: bool,
    #[sqlx(default)]
    pub pending_questions: Vec<i32>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewTopic {
    #[schema(max_length = 100)]
    title: String,
    #[serde(default)]
    #[schema(max_length = 2000)]
    description: String,
    #[serde(default)]
    guiding_questions: Vec<String>,
    #[serde(default)]
    translations: Translations,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct TopicPatch {
    #[schema(max_length = 100)]
    title: Option<String>,
    #[schema(max_length = 2000)]
    description: Option<String>,
    is_active: Option<bool>,
    guiding_questions: Option<Vec<String>>,
    #[serde(default)]
    translations: Translations,
}

/// 驗證引導問題並回傳去除前後空白後的內容；長度與空白判斷都以去空白後為準，
/// 寫入資料庫的也是這份結果，避免前後空白讓單題超過 200 字的上限。
fn validate_guiding_questions(qs: &[String]) -> Result<Vec<String>, ApiError> {
    if qs.len() > 5 {
        return Err(ApiError::bad_request(
            "invalid_guiding_questions",
            "引導問題最多 5 個",
        ));
    }
    qs.iter()
        .map(|q| {
            let trimmed = q.trim();
            if trimmed.chars().count() > MAX_GUIDING_QUESTION_CHARS {
                return Err(ApiError::bad_request(
                    "invalid_guiding_questions",
                    "引導問題單一最多 200 字",
                ));
            }
            clean(trimmed, MAX_GUIDING_QUESTION_CHARS, Lines::Multi).ok_or(ApiError::bad_request(
                "invalid_guiding_questions",
                "單一引導問題不可為空白",
            ))
        })
        .collect()
}

#[utoipa::path(
    get,
    path = "/api/topics",
    tag = "topics",
    summary = "列出全部題目",
    responses((status = 200, description = "題目", body = Vec<Topic>))
)]
pub(crate) async fn list_topics_for_teacher(
    _: RequireTeacher,
    State(state): State<AppState>,
) -> Result<Json<Vec<Topic>>, ApiError> {
    list_topics(&state).await
}

async fn list_topics(state: &AppState) -> Result<Json<Vec<Topic>>, ApiError> {
    let rows = sqlx::query_as(
        "SELECT id, title, description, is_active, guiding_questions, translations FROM topics ORDER BY created_at, id",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

#[utoipa::path(
    post,
    path = "/api/topics",
    tag = "topics",
    summary = "新增題目",
    request_body = NewTopic,
    responses((status = 201, description = "已建立", body = Topic), (status = 400, description = "invalid_title / invalid_activity_description / invalid_guiding_questions / invalid_translation", body = crate::error::ErrorBody))
)]
pub(crate) async fn create_topic_for_teacher(
    RequireTeacher(user): RequireTeacher,
    State(state): State<AppState>,
    Json(b): Json<NewTopic>,
) -> Result<(StatusCode, Json<Topic>), ApiError> {
    let created = insert_topic(&state, b).await?;
    crate::catalog::topic_dimensions::spawn(&state, created.1.0.id, &user.user.language);
    Ok(created)
}

async fn insert_topic(
    state: &AppState,
    b: NewTopic,
) -> Result<(StatusCode, Json<Topic>), ApiError> {
    let title = checked_title(&b.title, None)?;
    check_description(&b.description, None)?;
    let guiding_questions = validate_guiding_questions(&b.guiding_questions)?;
    let translations = prepare(state, None, &title, &guiding_questions, b.translations).await?;
    let t = sqlx::query_as(
        "INSERT INTO topics (title, description, guiding_questions, translations, radar_scale) VALUES ($1, $2, $3, $4, 'stance')
         RETURNING id, title, description, is_active, guiding_questions, translations",
    )
    .bind(title)
    .bind(b.description)
    .bind(guiding_questions)
    .bind(sqlx::types::Json(translations))
    .fetch_one(&state.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(t)))
}

#[utoipa::path(
    patch,
    path = "/api/topics/{id}",
    tag = "topics",
    summary = "修改題目（merge-patch）",
    params(("id" = Uuid, Path, description = "題目 ID")),
    request_body = TopicPatch,
    responses((status = 200, description = "更新後的題目", body = Topic), (status = 400, description = "invalid_title / invalid_activity_description / invalid_guiding_questions / invalid_translation", body = crate::error::ErrorBody))
)]
pub(crate) async fn update_topic_for_teacher(
    RequireTeacher(user): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(p): Json<TopicPatch>,
) -> Result<Json<Topic>, ApiError> {
    let text_changed = p.title.is_some() || p.guiding_questions.is_some();
    let updated = patch_topic(&state, id, p).await?;
    if text_changed {
        // 題目文字改了而維度還沒鎖定時，舊維度已被清掉，重新產生。
        crate::catalog::topic_dimensions::spawn(&state, id, &user.user.language);
    }
    Ok(updated)
}

async fn patch_topic(state: &AppState, id: Uuid, p: TopicPatch) -> Result<Json<Topic>, ApiError> {
    let guiding_questions = match p.guiding_questions {
        Some(ref qs) => Some(validate_guiding_questions(qs)?),
        None => None,
    };
    let first = fetch_topic(&state.pool, id, false).await?;
    let title = p
        .title
        .as_deref()
        .map(|t| checked_title(t, Some(&first.title)))
        .transpose()?;
    if let Some(description) = &p.description {
        check_description(description, Some(&first.description))?;
    }
    let mut translations = prepare(
        state,
        Some(&first),
        title.as_deref().unwrap_or(&first.title),
        guiding_questions
            .as_deref()
            .unwrap_or(&first.guiding_questions),
        p.translations.clone(),
    )
    .await?;
    // 翻譯可能很久，所以在鎖外進行；寫入前才鎖列重讀，若期間文字或翻譯被改過，
    // 只補翻譯新增或變動的欄位。
    let mut tx = state.pool.begin().await?;
    let locked = fetch_topic(&mut *tx, id, true).await?;
    if locked.title != first.title
        || locked.guiding_questions != first.guiding_questions
        || locked.translations != first.translations
    {
        translations = prepare(
            state,
            Some(&locked),
            title.as_deref().unwrap_or(&locked.title),
            guiding_questions
                .as_deref()
                .unwrap_or(&locked.guiding_questions),
            p.translations,
        )
        .await?;
    }
    let updated = sqlx::query_as(
        "UPDATE topics SET translations = $6, title = COALESCE($2, title), description = COALESCE($3, description),
                is_active = COALESCE($4, is_active),
                guiding_questions = COALESCE($5::text[], guiding_questions),
                -- 還沒有對話時，題目文字一變就丟掉舊維度；已有對話則維持不變（評分準則已鎖定）。
                dimensions = CASE WHEN has_had_conversation
                        OR (($2::text IS NULL OR $2 = title) AND ($5::text[] IS NULL OR $5 = guiding_questions))
                    THEN dimensions END,
                dimensions_prompt_version = CASE WHEN has_had_conversation
                        OR (($2::text IS NULL OR $2 = title) AND ($5::text[] IS NULL OR $5 = guiding_questions))
                    THEN dimensions_prompt_version END,
                dimensions_language = CASE WHEN has_had_conversation
                        OR (($2::text IS NULL OR $2 = title) AND ($5::text[] IS NULL OR $5 = guiding_questions))
                    THEN dimensions_language END,
                dimensions_pending_languages = CASE WHEN has_had_conversation
                        OR (($2::text IS NULL OR $2 = title) AND ($5::text[] IS NULL OR $5 = guiding_questions))
                    THEN dimensions_pending_languages ELSE '{}' END,
                updated_at = now()
         WHERE id = $1
         RETURNING id, title, description, is_active, guiding_questions, translations",
    )
    .bind(id)
    .bind(title)
    .bind(p.description)
    .bind(p.is_active)
    .bind(guiding_questions)
    .bind(sqlx::types::Json(translations))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(updated))
}

async fn fetch_topic<'e>(
    conn: impl sqlx::PgExecutor<'e>,
    id: Uuid,
    lock: bool,
) -> Result<Topic, ApiError> {
    sqlx::query_as(if lock {
        "SELECT id, title, description, is_active, guiding_questions, translations FROM topics WHERE id = $1 FOR UPDATE"
    } else {
        "SELECT id, title, description, is_active, guiding_questions, translations FROM topics WHERE id = $1"
    })
    .bind(id)
    .fetch_optional(conn)
    .await?
    .ok_or_else(ApiError::not_found)
}

/// 內建題目的固定 ID：重複啟動時不會重複建立，教師改動或停用後也不會被覆寫。
pub const TROLLEY_TOPIC_ID: Uuid = Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0001);

/// 補上內建題目「電車難題」；已存在（含被教師修改或停用）時不動它。
pub async fn seed_builtin_topics(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO topics (id, title, guiding_questions, radar_scale) VALUES ($1, $2, $3, 'stance')
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(TROLLEY_TOPIC_ID)
    .bind("電車難題")
    .bind(vec![
        "一輛失控的電車正衝向軌道上的五個人。你站在轉轍器旁，只要拉下拉桿，電車就會轉向另一條軌道，\
         但那條軌道上有一個人。你會拉下拉桿嗎？請說明你的理由。"
            .to_string(),
    ])
    .execute(pool)
    .await?;
    Ok(())
}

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
    ),
    responses((status = 200, description = "活動分頁，依 created_at DESC, id ASC", body = ActivityPage), (status = 400, description = "invalid_limit / invalid_cursor / invalid_archived / validation（不合法的 status）", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn list_activities(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    query: Result<Query<ActivityQuery>, QueryRejection>,
) -> Result<Json<Page<ListedActivity>>, ApiError> {
    let Query(query) =
        query.map_err(|_| ApiError::bad_request("validation", "活動篩選條件不正確"))?;
    let limit = query.page.limit()?;
    let after: Option<(DbTime, Uuid)> = query.page.cursor("activities")?;
    let classroom = filtered_classroom(&state, &cu, &query.classroom).await?;
    let rows = activity_store::list(
        &state.pool,
        cu.user.id,
        cu.roles.admin,
        ActivityFilter {
            classroom,
            archived: pagination::parse_archived(query.archived.as_deref())?,
            status: query.status,
        },
        after,
        (limit + 1) as i64,
    )
    .await?;
    Ok(Json(pagination::page(rows, limit, "activities", |row| {
        (row.activity.created_at, row.activity.id)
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

    if new_topics.is_some() || legacy_topic.is_some() {
        let current_topics: Vec<Uuid> = sqlx::query_scalar(
            "SELECT topic_id FROM activity_topics WHERE activity_id = $1 ORDER BY position ASC",
        )
        .bind(id)
        .fetch_all(&mut *tx)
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

        if new_ids != current_topics {
            ensure_topics_selectable(&mut *tx, &new_ids, &current_topics).await?;

            // 對話的 topic_id 為 NULL（題目已被刪除）時不知道鎖的是哪一題，整份清單都視為已鎖
            let conv_topics: Vec<Option<Uuid>> = sqlx::query_scalar(
                "SELECT DISTINCT topic_id FROM conversations WHERE activity_id = $1",
            )
            .bind(id)
            .fetch_all(&mut *tx)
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
            crate::books::store::sync_activity_topics(&mut tx, id, &new_ids).await?;
        }
    }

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
    cu: &crate::auth::CurrentUser,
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
    cu: &crate::auth::CurrentUser,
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

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Available {
    /// 教師指定的活動：已發布，且在學生所屬教室的名單內
    activities: Vec<activity_store::StudentActivity>,
    /// 題目庫中已啟用的題目
    topics: Vec<CatalogTopic>,
}

/// 學生看到的題目：題目本身加上個人練習題目列的兩個數字（#858）；教師題目庫不回傳。
#[derive(Serialize, FromRow, utoipa::ToSchema)]
pub(crate) struct CatalogTopic {
    #[serde(flatten)]
    #[sqlx(flatten)]
    topic: Topic,
    /// 預設書單中可用的作品數：作品啟用，且至少有一個啟用的版本
    book_count: i64,
    /// 本人對這題的個人練習場數，含已封存；活動對話與已刪除的對話不算
    practice_count: i64,
}

#[derive(Deserialize)]
pub(crate) struct CatalogLanguage {
    pub(crate) language: Option<String>,
}

pub(crate) fn display_language<'a>(
    requested: Option<&'a str>,
    account: &'a str,
) -> Result<&'a str, ApiError> {
    match requested.unwrap_or(account) {
        lang @ ("en" | "es" | "zh-TW") => Ok(lang),
        _ => Err(ApiError::bad_request("invalid_language", "不支援的語言")),
    }
}

#[utoipa::path(
    get,
    path = "/api/catalog",
    tag = "catalog",
    summary = "學生可選的活動與題目（活動須已發布且在開放期間內；教室未封存）",
    params(("language" = Option<String>, Query, description = "介面語言，預設採用帳號語言")),
    responses((status = 200, description = "可選項目", body = Available))
)]
pub(crate) async fn available(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Query(query): Query<CatalogLanguage>,
) -> Result<Json<Available>, ApiError> {
    let language = display_language(query.language.as_deref(), &cu.user.language)?;
    let (mut activities, mut topics) = tokio::try_join!(
        activity_store::list_published_with_progress(&state.pool, cu.user.id),
        sqlx::query_as::<_, CatalogTopic>(
            "SELECT t.id, t.title, t.description, t.is_active, t.guiding_questions, t.translations,
                    COALESCE(b.n, 0) AS book_count, COALESCE(p.n, 0) AS practice_count
             FROM topics t
             LEFT JOIN (
                 SELECT tb.topic_id, count(*) AS n
                 FROM topic_books tb JOIN book_works w ON w.id = tb.book_id
                 WHERE w.is_active
                   AND EXISTS (SELECT 1 FROM books e WHERE e.work_id = w.id AND e.is_active)
                 GROUP BY tb.topic_id
             ) b ON b.topic_id = t.id
             LEFT JOIN (
                 SELECT topic_id, count(*) AS n FROM conversations
                 WHERE user_id = $1 AND activity_id IS NULL
                 GROUP BY topic_id
             ) p ON p.topic_id = t.id
             WHERE t.is_active ORDER BY t.created_at, t.id",
        )
        .bind(cu.user.id)
        .fetch_all(&state.pool),
    )?;
    for CatalogTopic { topic, .. } in &mut topics {
        let all = std::mem::take(&mut topic.translations);
        if language == "zh-TW" {
            continue;
        }
        let values = all.get(language);
        if let Some(title) = values.and_then(|v| v.get("title")) {
            topic.title.clone_from(title);
        } else {
            topic.title_pending = true;
        }
        for (i, question) in topic.guiding_questions.iter_mut().enumerate() {
            if let Some(text) = values.and_then(|v| v.get(&format!("q:{question}"))) {
                question.clone_from(text);
            } else {
                topic.pending_questions.push(i as i32);
            }
        }
    }
    let by_id: std::collections::HashMap<_, _> =
        topics.iter().map(|t| (t.topic.id, &t.topic)).collect();
    for activity in &mut activities {
        let all = std::mem::take(&mut activity.activity.translations);
        if language != "zh-TW" {
            let translations = all.get(language);
            if let Some(title) = translations.and_then(|fields| fields.get("title")) {
                activity.activity.title.clone_from(title);
            } else {
                activity.title_pending = true;
            }
            if !activity.activity.description.trim().is_empty() {
                if let Some(description) = translations.and_then(|fields| fields.get("description"))
                {
                    activity.activity.description.clone_from(description);
                } else {
                    activity.description_pending = true;
                }
            }
        }
        for progress in &mut activity.topics {
            if let Some(topic) = by_id.get(&progress.topic_id) {
                progress.title.clone_from(&topic.title);
                progress.title_pending = topic.title_pending;
            }
        }
    }
    Ok(Json(Available { activities, topics }))
}

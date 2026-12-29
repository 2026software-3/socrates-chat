use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use super::{MAX_GUIDING_QUESTION_CHARS, check_description, checked_title};
use crate::{
    AppState,
    auth::RequireTeacher,
    catalog::topic_translations::{Translations, prepare},
    error::ApiError,
    input_text::{Lines, clean},
};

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
    .bind(&title)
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

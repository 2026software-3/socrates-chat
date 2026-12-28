mod generation;
mod prompts;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, types::Json as SqlJson};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{AppState, ai::job_store, auth::RequireTeacher, error::ApiError};

pub use generation::{Jobs, generate, spawn};
pub use prompts::{
    Draft, PROMPT_VERSION, STANCE_VERSION, build_request, build_translation_request,
    parse_generation, parse_translation, translation_text,
};

const LANGUAGES: [&str; 3] = ["zh-TW", "en", "es"];
const IDS: [&str; 6] = ["d1", "d2", "d3", "d4", "d5", "d6"];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/topics/{id}/dimensions", get(read).patch(update))
        .route("/api/topics/{id}/dimensions/retry", post(retry))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub(crate) struct Localized {
    zh_tw: String,
    en: String,
    es: String,
}

impl Localized {
    pub(crate) fn get(&self, language: &str) -> &str {
        match language {
            "en" => &self.en,
            "es" => &self.es,
            _ => &self.zh_tw,
        }
    }

    fn set(&mut self, language: usize, value: String) {
        *match language {
            0 => &mut self.zh_tw,
            1 => &mut self.en,
            _ => &mut self.es,
        } = value;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub(crate) struct Dimension {
    pub(crate) id: String,
    pub(crate) name: Localized,
    pub(crate) description: Localized,
    /// Legacy: 1..5; stance: -2,-1,0,1,2. Preserve existing rubrics unchanged.
    pub(crate) rubric: [String; 5],
}

#[derive(Serialize, ToSchema)]
pub(crate) struct DimensionsView {
    scale: String,
    dimensions: Option<[Dimension; 6]>,
    locked: bool,
    prompt_version: Option<String>,
    /// The only language in which the rubric is written and may be edited.
    rubric_language: Option<String>,
    pending_languages: Vec<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct DimensionEdit {
    id: String,
    name: String,
    description: String,
    rubric: Option<[String; 5]>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DimensionsEdit {
    language: String,
    dimensions: [DimensionEdit; 6],
}

#[derive(FromRow)]
struct TopicDimensions {
    radar_scale: String,
    title: String,
    guiding_questions: Vec<String>,
    dimensions: Option<SqlJson<[Dimension; 6]>>,
    dimensions_prompt_version: Option<String>,
    dimensions_language: Option<String>,
    dimensions_pending_languages: Vec<String>,
    has_had_conversation: bool,
}

impl TopicDimensions {
    fn view(self) -> DimensionsView {
        DimensionsView {
            scale: self.radar_scale,
            locked: self.has_had_conversation && self.dimensions.is_some(),
            dimensions: self.dimensions.map(|value| value.0),
            prompt_version: self.dimensions_prompt_version,
            rubric_language: self.dimensions_language,
            pending_languages: self.dimensions_pending_languages,
        }
    }
}

const SELECT: &str = "SELECT radar_scale, title, guiding_questions, dimensions, dimensions_prompt_version,
    dimensions_language, dimensions_pending_languages, has_had_conversation FROM topics WHERE id = $1";

async fn load(conn: &mut PgConnection, id: Uuid) -> Result<TopicDimensions, ApiError> {
    sqlx::query_as(SELECT)
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(ApiError::not_found)
}

#[utoipa::path(get, path = "/api/topics/{id}/dimensions", tag = "topics",
    params(("id" = Uuid, Path, description = "題目 ID")),
    responses((status = 200, body = DimensionsView), (status = 401, body = crate::error::ErrorBody),
              (status = 403, body = crate::error::ErrorBody), (status = 404, body = crate::error::ErrorBody)))]
pub(crate) async fn read(
    _: RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<DimensionsView>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    Ok(Json(load(&mut conn, id).await?.view()))
}

/// 重新產生維度是背景工作（S-20）：登記後回 `202`，產生與翻譯在背景完成，切頁不中斷；
/// 這個題目已有進行中的工作時回 `200` 與那一筆。完成後讀 `GET /api/topics/{id}/dimensions`。
#[utoipa::path(post, path = "/api/topics/{id}/dimensions/retry", tag = "topics",
    params(("id" = Uuid, Path, description = "題目 ID")),
    responses((status = 202, description = "已開始背景產生；用 `GET /api/ai-jobs/{id}` 查詢", body = crate::ai::jobs::JobAccepted),
              (status = 200, description = "這個題目已有進行中的工作", body = crate::ai::jobs::JobAccepted),
              (status = 401, body = crate::error::ErrorBody),
              (status = 403, body = crate::error::ErrorBody), (status = 404, body = crate::error::ErrorBody)))]
pub(crate) async fn retry(
    RequireTeacher(user): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<crate::ai::jobs::JobAccepted>), ApiError> {
    {
        let mut conn = state.pool.acquire().await?;
        load(&mut conn, id).await?;
    }
    let scope = serde_json::json!({ "topic_id": id });
    let registered = job_store::register(
        &state.pool,
        user.user.id,
        "topic_dimensions",
        &format!("topic_dimensions:{id}"),
        &scope,
        state.config.generation_stale_secs(),
    )
    .await?;
    match registered {
        job_store::Registered::Existing(job) => Ok((
            StatusCode::OK,
            Json(crate::ai::jobs::JobAccepted::pending(job)),
        )),
        job_store::Registered::New(job) => {
            let language = user.user.language;
            tokio::spawn(crate::observability::diagnostics::inherit_request(
                generation::run_generation(state, job, id, language),
            ));
            Ok((
                StatusCode::ACCEPTED,
                Json(crate::ai::jobs::JobAccepted::pending(job)),
            ))
        }
    }
}

#[utoipa::path(patch, path = "/api/topics/{id}/dimensions", tag = "topics",
    params(("id" = Uuid, Path, description = "題目 ID")), request_body = DimensionsEdit,
    responses((status = 200, body = DimensionsView), (status = 400, body = crate::error::ErrorBody),
              (status = 401, body = crate::error::ErrorBody), (status = 403, body = crate::error::ErrorBody),
              (status = 404, body = crate::error::ErrorBody), (status = 409, body = crate::error::ErrorBody)))]
pub(crate) async fn update(
    _: RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<DimensionsEdit>, JsonRejection>,
) -> Result<Json<DimensionsView>, ApiError> {
    let invalid = || ApiError::bad_request("invalid_dimensions", "維度資料無效");
    let Json(body) = body.map_err(|_| invalid())?;
    let language = LANGUAGES
        .iter()
        .position(|lang| *lang == body.language)
        .ok_or_else(invalid)?;
    let mut tx = state.pool.begin().await?;
    let mut topic: TopicDimensions = sqlx::query_as(
        "SELECT radar_scale, title, guiding_questions, dimensions, dimensions_prompt_version,
                dimensions_language, dimensions_pending_languages, has_had_conversation FROM topics
         WHERE id = $1 FOR NO KEY UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let rubric_language = topic.dimensions_language.clone();
    let dimensions = topic
        .dimensions
        .as_mut()
        .ok_or_else(|| ApiError::conflict("dimensions_pending", "維度尚未完成"))?;
    let mut changed = false;
    for (stored, edit) in dimensions.iter_mut().zip(body.dimensions) {
        if stored.id != edit.id {
            return Err(invalid());
        }
        let name = clean(edit.name, 100).ok_or_else(invalid)?;
        let description = clean(edit.description, 500).ok_or_else(invalid)?;
        let slot = |text: &Localized| match language {
            0 => text.zh_tw.clone(),
            1 => text.en.clone(),
            _ => text.es.clone(),
        };
        changed |= slot(&stored.name) != name || slot(&stored.description) != description;
        stored.name.set(language, name);
        stored.description.set(language, description);
        if let Some(rubric) = edit.rubric {
            let rubric = clean_rubric(rubric).ok_or_else(invalid)?;
            if rubric != stored.rubric && rubric_language.as_deref() != Some(&body.language) {
                return Err(invalid());
            }
            if topic.has_had_conversation && rubric != stored.rubric {
                return Err(ApiError::conflict(
                    "dimensions_locked",
                    "已有對話，評分準則已鎖定",
                ));
            }
            stored.rubric = rubric;
        }
    }
    if changed {
        topic
            .dimensions_pending_languages
            .retain(|lang| lang != &body.language);
    }
    sqlx::query(
        "UPDATE topics SET dimensions = $2, dimensions_pending_languages = $3 WHERE id = $1",
    )
    .bind(id)
    .bind(&topic.dimensions)
    .bind(&topic.dimensions_pending_languages)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(topic.view()))
}

fn clean(value: String, max: usize) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value.chars().count() <= max).then(|| value.to_owned())
}

fn clean_rubric(mut rubric: [String; 5]) -> Option<[String; 5]> {
    for text in &mut rubric {
        *text = clean(std::mem::take(text), 500)?;
    }
    Some(rubric)
}

#[cfg(test)]
mod tests {
    use super::generation::source_language;

    #[test]
    fn unsupported_account_languages_fall_back_to_traditional_chinese() {
        assert_eq!(source_language("en"), "en");
        assert_eq!(source_language("es"), "es");
        assert_eq!(source_language("ja"), "zh-TW");
        assert_eq!(source_language(""), "zh-TW");
    }
}

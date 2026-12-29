use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{Topic, activity_store};
use crate::{AppState, auth::RequireStudent, error::ApiError};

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
        _ => Err(ApiError::invalid_language()),
    }
}

fn localize_catalog(
    language: &str,
    activities: &mut [activity_store::StudentActivity],
    topics: &mut [CatalogTopic],
) {
    for CatalogTopic { topic, .. } in topics.iter_mut() {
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
    for activity in activities {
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
    localize_catalog(language, &mut activities, &mut topics);
    Ok(Json(Available { activities, topics }))
}

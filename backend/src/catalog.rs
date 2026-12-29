pub mod activity_store;
pub mod topic_dimensions;
pub mod topic_translations;

mod activities;
mod student_catalog;
mod topics;

use axum::{
    Router,
    routing::{get, patch, post},
};
use serde::{Deserialize, Deserializer};

use crate::{
    AppState,
    error::ApiError,
    input_text::{Lines, MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS, clean},
};

pub use crate::catalog::activity_store::Activity;
pub(crate) use activities::{
    __path_archive_activity, __path_close_activity, __path_create_activity, __path_delete_activity,
    __path_get_activity, __path_list_activities, __path_publish_activity,
    __path_unarchive_activity, __path_update_activity, archive_activity, close_activity,
    create_activity, delete_activity, get_activity, list_activities, publish_activity,
    unarchive_activity, update_activity,
};
pub(crate) use student_catalog::{__path_available, CatalogLanguage, available, display_language};
pub(crate) use topics::{
    __path_create_topic_for_teacher, __path_list_topics_for_teacher,
    __path_update_topic_for_teacher, create_topic_for_teacher, list_topics_for_teacher,
    update_topic_for_teacher,
};
pub use topics::{TROLLEY_TOPIC_ID, Topic, seed_builtin_topics};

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
pub(super) fn checked_title(raw: &str, current: Option<&str>) -> Result<String, ApiError> {
    if current == Some(raw.trim()) {
        return Ok(raw.trim().to_owned());
    }
    clean(raw, MAX_TITLE_CHARS, Lines::Single).ok_or_else(ApiError::invalid_title)
}

/// 說明是選填，可以留空；沒改動時同樣不檢查。
pub(super) fn check_description(raw: &str, current: Option<&str>) -> Result<(), ApiError> {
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

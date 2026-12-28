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

use crate::AppState;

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

fn valid_text(s: &str) -> bool {
    !s.trim().is_empty()
}

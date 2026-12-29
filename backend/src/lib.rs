#![warn(clippy::print_stdout, clippy::print_stderr, clippy::unwrap_used)]

/// SQL 條件：這場對話沒有進行中的回覆（未 claim，或 claim 已超過 `$2` 秒的逾時上限而視為過期）。
/// 定義在所有模組之前才能被它們使用。
macro_rules! generation_unclaimed {
    () => {
        "(generating_since IS NULL OR generating_since < now() - make_interval(secs => $2))"
    };
}

pub mod accounts;
pub mod achievements;
pub mod ai;
pub mod announcements;
pub mod api_limit;
pub mod argument_registry;
pub mod audit;
pub mod auth;
pub mod books;
mod care;
pub mod catalog;
pub mod chat;
pub mod classrooms;
pub mod client_ip;
pub mod complaints;
mod concepts;
pub mod config;
pub mod dashboard;
pub mod demo;
pub mod dialogue_scoring;
pub mod error;
pub mod exploration;
pub mod exploration_debug;
pub mod exploration_events;
pub mod exploration_references;
pub mod exploration_socratic;
pub mod exploration_store;
pub mod exploration_strategy;
pub mod exploration_structured;
pub mod healthcheck;
pub mod input_text;
pub mod mail;
pub(crate) mod mutex;
pub mod observability;
pub mod off_topic;
pub mod openapi;
pub mod outfits;
pub mod pagination;
mod pipeline;
pub mod points;
pub mod purchase;
pub mod radar;
mod router;
pub mod startup_retry;
mod state;
pub mod student_notifications;
pub mod summary;
pub mod system_ai;
pub mod tasks;
pub mod teacher_keys;
pub(crate) mod user_limit;
pub mod voice;

pub(crate) use pipeline::is_api_path;
pub use pipeline::{LONG_RUNNING_ROUTES, MAX_BODY_BYTES};
pub(crate) use router::{__path_ready, READY_DB_TIMEOUT, probe_database};
pub use router::{app, internal_app};
pub use state::{AppState, AppStateInner};

#[path = "../common/mod.rs"]
mod common;
#[path = "../common/logs.rs"]
mod logs;

mod ai_jobs_active;
mod announcements;
mod api_rate_limit;
mod argument_tree_provider;
mod authz_matrix;
mod book_works;
mod classroom_ai_routing;
mod conversation_activity_title;
mod demo_mode;
mod diagnostics;
mod error_fingerprints;
mod list_pagination;
mod login_ip_limit;
mod message_claims;
mod observability_logs;
mod off_topic;
mod roster_import_format;
mod summary_pagination;
mod tasks_contract;
mod teacher_key_store;
mod teacher_key_usage_log;

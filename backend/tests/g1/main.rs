#[path = "../common/mod.rs"]
mod common;
#[path = "../common/logs.rs"]
mod logs;

mod achievement_history;
mod ai_jobs_background;
mod archive_delete;
mod argument_tree;
mod auth_store;
mod book_field_validation;
mod book_verifications;
mod log_hygiene;
mod migration_versions;
mod observability;
mod openai;
mod request_rejections;
mod response_transfer;
mod roster_classroom;
mod static_files;
mod student_number_logs;
mod voice_audio_relay_discard;
mod voice_orchestrator;

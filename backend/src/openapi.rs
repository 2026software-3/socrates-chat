use utoipa::{
    Modify, OpenApi,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};

use crate::{
    accounts, achievement_admin, ai_jobs, ai_usage, announcements, argument_tree, auth, cascade,
    catalog, chat, claims, classroom_ai_settings, classroom_store, classrooms, complaints,
    dashboard, demo, error::ErrorBody, points, purchase, reply, roster, roster_store, summary,
    tasks, teacher_keys, usage_api, voice,
};

struct SessionCookie;

struct CommonErrorResponses;

impl Modify for CommonErrorResponses {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::{
            PathItem, Ref, RefOr, content::ContentBuilder, path::HttpMethod,
            response::ResponseBuilder,
        };
        let response = |description: &str| {
            RefOr::T(
                ResponseBuilder::new()
                    .description(description)
                    .content(
                        "application/json",
                        ContentBuilder::new()
                            .schema(Some(Ref::from_schema_name("ErrorBody")))
                            .build(),
                    )
                    .build(),
            )
        };
        for item in openapi.paths.paths.values_mut() {
            let has_path_params = |op: &utoipa::openapi::path::Operation| {
                op.parameters.iter().flatten().any(|p| {
                    matches!(
                        p,
                        RefOr::T(p) if matches!(p.parameter_in, utoipa::openapi::path::ParameterIn::Path)
                    )
                })
            };
            let PathItem {
                get,
                put,
                post,
                delete,
                patch,
                ..
            } = item;
            for (method, op) in [
                (HttpMethod::Get, get),
                (HttpMethod::Put, put),
                (HttpMethod::Post, post),
                (HttpMethod::Delete, delete),
                (HttpMethod::Patch, patch),
            ] {
                let Some(op) = op else { continue };
                // `security(())` 代表公開端點
                let public = op.security.as_ref().is_some_and(|s| {
                    s.iter()
                        .any(|r| r == &utoipa::openapi::security::SecurityRequirement::default())
                });
                let path_param = has_path_params(op);
                let mut add = |code: &str, description: &str| {
                    op.responses
                        .responses
                        .entry(code.to_string())
                        .or_insert_with(|| response(description));
                };
                if !public {
                    add("401", "未登入（`unauthorized`）");
                }
                if !public || method != HttpMethod::Get {
                    add(
                        "403",
                        "角色不符、名單外、帳號停用、須先改密碼或 CSRF（`forbidden`／`not_enrolled`／`account_disabled`／`password_change_required`／`csrf`）",
                    );
                }
                if path_param {
                    add("404", "資源不存在或不屬於你（`not_found`）");
                }
                add("500", "系統錯誤（`internal`）");
            }
        }
    }
}

impl Modify for SessionCookie {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new("sid"))),
        );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Socrates Chat API",
        description = "蘇格拉底式對話學習系統的後端 API。所有路徑在同一網域的 /api 之下；認證靠 sid HttpOnly cookie；\
                       會改變狀態的請求必須帶等於 APP_BASE_URL 的 Origin 標頭，否則 403 csrf。\
                       錯誤格式為 { error: { code, request_id } }。"
    ),
    paths(
        auth::login, auth::link_start, auth::unlink_google, auth::callback, auth::password_login, auth::change_password, auth::logout,
        auth::me, auth::update_me, auth::reset_password, ai_usage::usage, ai_jobs::active, ai_jobs::get_job, ai_jobs::admin_list,
        teacher_keys::list_providers, teacher_keys::list_keys, teacher_keys::add_key,
        teacher_keys::replace_key, teacher_keys::delete_key, teacher_keys::test_key, teacher_keys::list_models,
        usage_api::key_usage, usage_api::classroom_usage,
        classroom_ai_settings::get_settings, classroom_ai_settings::put_settings, classroom_ai_settings::get_provider,
        classrooms::list_classrooms, classrooms::create_classroom,
        classrooms::get_classroom, classrooms::update_classroom, classrooms::delete_classroom,
        roster::list_admins, roster::add_admin, roster::list_teachers, roster::add_teacher, roster::remove_teacher, roster::list_roster,
        roster::import_roster, roster::remove_from_roster,
        accounts::list_students, accounts::set_status,
        accounts::delete_student, accounts::correct_student_number,
        crate::book_works::rename, crate::book_works::list, crate::book_works::impact, crate::book_works::edition_work_impact,
        crate::book_works::merge, crate::book_works::move_edition, crate::book_works::set_status, crate::book_works::remove,
        crate::book_editions::related, crate::book_editions::import,
        crate::books::list, crate::books::read, crate::books::create, crate::books::update,
        crate::books::set_status, crate::books::deletion_impact, crate::books::remove, crate::books::search,
        crate::books::topic_list, crate::books::replace_topic_list,
        crate::books::activity_list, crate::books::replace_activity_list,
        catalog::list_topics_for_teacher,
        catalog::create_topic_for_teacher,
        crate::topic_dimensions::read,
        crate::topic_dimensions::retry,
        crate::topic_dimensions::update,
        catalog::update_topic_for_teacher, catalog::list_activities, catalog::create_activity,
        catalog::get_activity, catalog::update_activity, catalog::publish_activity,
        catalog::close_activity, catalog::archive_activity, catalog::unarchive_activity,
        catalog::delete_activity, catalog::available,
        chat::create, chat::list, chat::detail, chat::remove, chat::archive, chat::unarchive, chat::send_message,
        chat::edit_message,
        reply::stream,
        crate::diagnostics::status,
        crate::diagnostics::list,
        crate::trace_spans::list,
        crate::trace_spans::detail,
        crate::error_fingerprints::list,
        crate::service_monitor::list,
        crate::service_monitor::check,
        crate::admin_health::health,
        crate::admin_health::timeseries,
        crate::admin_audit::list,
        crate::metrics::scrape,
        summary::end, summary::get_summary, summary::retry, summary::list, summary::transcript, summary::translate,
        crate::radar::read, crate::radar::retry,
        crate::exploration::read,
        crate::exploration_debug::read,
        crate::book_recommendations::read, crate::book_recommendations::retry,
        dashboard::personal, dashboard::class, claims::regroup,
        voice::transcribe, voice::speech, cascade::socket,
        points::mine, demo::accounts, crate::ready,
        tasks::list, tasks::claim, tasks::admin_list, tasks::update,
        purchase::list, purchase::buy, purchase::admin_list, purchase::update,
        achievement_admin::list, achievement_admin::create, achievement_admin::update,
        crate::achievements::list,
        announcements::public_list, announcements::list, announcements::create, announcements::update, announcements::retranslate,
        announcements::remove, announcements::get_maintenance, announcements::set_maintenance,
        crate::admin_teacher_keys::list_keys, crate::admin_teacher_keys::delete_key,
        crate::admin_voice_nodes::list, crate::admin_voice_nodes::create, crate::admin_voice_nodes::update,
        crate::admin_voice_nodes::rotate_token, crate::admin_voice_nodes::remove,
        crate::admin_voice_service_nodes::list, crate::admin_voice_service_nodes::create,
        crate::admin_voice_service_nodes::update, crate::admin_voice_service_nodes::remove,
        crate::system_ai::overview, crate::system_ai::list_models, crate::system_ai::usage, crate::system_ai::set_model, crate::system_ai::clear_model,
        crate::system_ai::add_key, crate::system_ai::replace_key, crate::system_ai::delete_key,
        crate::system_ai::test_key,
        crate::student_notifications::list_unread, crate::student_notifications::mark_read,
        complaints::submit, complaints::list, complaints::update, complaints::resend,
        argument_tree::read,
        argument_tree::create,
        crate::books::student_activity_list,
    ),
    components(schemas(ErrorBody, classroom_store::Classroom, roster_store::StudentRow, crate::auth_store::EnrolledClassroom)),
    modifiers(&SessionCookie, &CommonErrorResponses),
    security(("session" = []))
)]
pub struct ApiDoc;

pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

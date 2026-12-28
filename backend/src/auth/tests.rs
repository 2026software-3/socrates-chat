use axum::{
    body::Body,
    http::{HeaderMap, header},
};
use chrono::Utc;
use uuid::Uuid;

use super::{
    AnyCurrentUser, CurrentUser, MaintenanceAuthenticatedUser, Roles,
    extractors::cached_maintenance_user, password_handlers::ensure_can_reset_email,
    preferred_language, store,
};

fn pick(value: &str) -> &'static str {
    let mut headers = HeaderMap::new();
    headers.insert(header::ACCEPT_LANGUAGE, value.parse().unwrap());
    preferred_language(&headers)
}

#[test]
fn accept_language_picks_the_highest_q_supported_language() {
    assert_eq!(pick("en, es"), "en");
    assert_eq!(pick("fr-FR, es-MX;q=0.9, en;q=0.8"), "es");
    assert_eq!(pick("en;q=0.1, es;q=0.9"), "es");
    assert_eq!(pick("en; q=0.2, zh-TW; q=0.7"), "zh-TW");
    assert_eq!(pick("zh-TW"), "zh-TW");
}

#[test]
fn accept_language_ignores_languages_the_browser_refuses() {
    assert_eq!(pick("es;q=0, en"), "en");
    assert_eq!(pick("en;q=0.000, es;q=0.1"), "es");
    assert_eq!(pick("es;q=0"), "zh-TW");
    assert_eq!(pick("fr, *;q=0.5"), "zh-TW");
}

#[test]
fn maintenance_user_is_reused_from_request_extensions() {
    let expected = AnyCurrentUser(CurrentUser {
        user: store::User {
            id: Uuid::nil(),
            google_sub: None,
            email: Some("admin@example.com".to_string()),
            student_number: None,
            display_name: None,
            language: "zh-TW".to_string(),
            is_admin: true,
            must_change_password: false,
            created_at: Utc::now(),
            disabled: false,
        },
        roles: Roles {
            admin: true,
            teacher: false,
            student: false,
        },
        must_change_password: false,
    });
    let mut parts = axum::http::Request::new(Body::empty()).into_parts().0;
    parts
        .extensions
        .insert(MaintenanceAuthenticatedUser(expected));

    let first = cached_maintenance_user(&parts).unwrap();
    let second = cached_maintenance_user(&parts).unwrap();
    assert!(first.0.roles.admin);
    assert!(second.0.roles.admin);
}

#[test]
fn ensure_can_reset_email_protects_only_first_env_admin_from_others() {
    let primary = Some("first@example.com");

    assert!(
        ensure_can_reset_email(primary, Some("first@example.com"), "first@example.com").is_ok()
    );
    assert!(
        ensure_can_reset_email(primary, Some("FIRST@example.com"), "first@example.com").is_ok()
    );
    let err = ensure_can_reset_email(primary, Some("second@example.com"), "first@example.com")
        .unwrap_err();
    assert_eq!(err.code, "protected_admin");
    let err = ensure_can_reset_email(primary, Some("third@example.com"), "FIRST@example.com")
        .unwrap_err();
    assert_eq!(err.code, "protected_admin");
    let err = ensure_can_reset_email(primary, None, "first@example.com").unwrap_err();
    assert_eq!(err.code, "protected_admin");
    assert!(
        ensure_can_reset_email(primary, Some("third@example.com"), "second@example.com").is_ok()
    );
    assert!(ensure_can_reset_email(None, Some("second@example.com"), "first@example.com").is_ok());
}

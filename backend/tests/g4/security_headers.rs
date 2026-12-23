use crate::common;

use axum::{
    Router,
    body::Body,
    http::{Request, Response},
};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

fn app_with_base_url(base_url: &str) -> Router {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://unused@127.0.0.1:1/unused")
        .unwrap();
    let mut config = common::test_config();
    config.app_base_url = base_url.to_string();
    common::test_app_with_config(pool, common::FakeAi::with(vec![]), config)
}

async fn get(app: Router, path: &str) -> Response<Body> {
    app.oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap()
}

fn header_str<'a>(res: &'a Response<Body>, name: &str) -> &'a str {
    res.headers()
        .get(name)
        .unwrap_or_else(|| panic!("缺少標頭 {name}"))
        .to_str()
        .unwrap()
}

#[tokio::test]
async fn ordinary_responses_carry_strict_security_headers() {
    let res = get(app_with_base_url("https://app.test"), "/health").await;

    assert_eq!(header_str(&res, "x-content-type-options"), "nosniff");
    assert_eq!(header_str(&res, "x-frame-options"), "DENY");
    assert_eq!(header_str(&res, "referrer-policy"), "no-referrer");
    let csp = header_str(&res, "content-security-policy");
    assert!(csp.contains("default-src 'self'"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(csp.contains("object-src 'none'"), "{csp}");
    assert!(csp.contains("base-uri 'self'"), "{csp}");
    assert!(csp.contains("form-action 'self'"), "{csp}");
    assert!(
        !csp.contains("script-src 'self' 'unsafe-inline'"),
        "一般頁面不可放行行內 script：{csp}"
    );
}

#[tokio::test]
async fn responses_are_isolated_from_other_origins_and_unused_browser_features() {
    let res = get(app_with_base_url("https://app.test"), "/health").await;

    assert_eq!(
        header_str(&res, "cross-origin-resource-policy"),
        "same-origin"
    );
    assert_eq!(
        header_str(&res, "cross-origin-opener-policy"),
        "same-origin"
    );
    let features = header_str(&res, "permissions-policy");
    let features: Vec<_> = features.split(',').map(str::trim).collect();
    assert!(
        features.contains(&"microphone=(self)"),
        "語音對話需要麥克風：{features:?}"
    );
    for feature in ["camera", "geolocation", "payment", "usb"] {
        assert!(
            features.contains(&format!("{feature}=()").as_str()),
            "{feature} 應關閉：{features:?}"
        );
    }
    assert!(
        !res.headers().contains_key("cross-origin-embedder-policy"),
        "COEP 會擋掉外部書封（S-06.3 §7.1）"
    );
}

/// 未登入的 401 也在內：標頭由路徑決定，不依賴各個 handler 自己加。
#[tokio::test]
async fn admin_api_responses_are_never_stored() {
    for path in [
        "/api/admin/teachers",
        "/api/admin/complaints",
        "/api/admin/does-not-exist",
    ] {
        let res = get(app_with_base_url("https://app.test"), path).await;
        assert_eq!(header_str(&res, "cache-control"), "no-store", "{path}");
    }
}

/// 推薦書封由瀏覽器直接載入（S-06.3 §7.1）。CSP 也檢查轉址後的網域，
/// Open Library 的部分書封會轉到 archive.org，再轉到 `*.us.archive.org`。
#[tokio::test]
async fn images_may_load_only_from_this_origin_and_the_book_cover_hosts() {
    let res = get(app_with_base_url("https://app.test"), "/health").await;

    let csp = header_str(&res, "content-security-policy");
    let img_src = csp
        .split(';')
        .map(str::trim)
        .find_map(|directive| directive.strip_prefix("img-src "))
        .unwrap_or_else(|| panic!("缺少 img-src：{csp}"));
    assert_eq!(
        img_src.split_whitespace().collect::<Vec<_>>(),
        [
            "'self'",
            "data:",
            "blob:",
            "https://books.google.com",
            "https://covers.openlibrary.org",
            "https://archive.org",
            "https://*.us.archive.org",
        ]
    );
}

#[tokio::test]
async fn error_responses_also_carry_security_headers() {
    let res = get(app_with_base_url("https://app.test"), "/api/does-not-exist").await;

    assert_eq!(res.status(), 404);
    assert_eq!(header_str(&res, "x-content-type-options"), "nosniff");
    assert_eq!(header_str(&res, "x-frame-options"), "DENY");
    assert!(res.headers().contains_key("content-security-policy"));
}

#[tokio::test]
async fn hsts_is_sent_only_when_served_over_https() {
    let https = get(app_with_base_url("https://app.test"), "/health").await;
    assert_eq!(
        header_str(&https, "strict-transport-security"),
        "max-age=31536000"
    );

    let http = get(app_with_base_url("http://localhost:3000"), "/health").await;
    assert!(
        !http.headers().contains_key("strict-transport-security"),
        "http 部署不可送 HSTS"
    );
}

#[tokio::test]
async fn api_docs_page_gets_relaxed_script_policy_for_redoc() {
    let res = get(app_with_base_url("https://app.test"), "/api/docs").await;

    let csp = header_str(&res, "content-security-policy");
    assert!(csp.contains("script-src 'self' 'unsafe-inline'"), "{csp}");
    assert!(csp.contains("worker-src blob:"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(csp.contains("form-action 'self'"), "{csp}");
    assert_eq!(header_str(&res, "x-frame-options"), "DENY");
}

#[tokio::test]
async fn other_api_paths_keep_the_strict_script_policy() {
    let res = get(app_with_base_url("https://app.test"), "/api/openapi.json").await;

    let csp = header_str(&res, "content-security-policy");
    assert!(
        !csp.contains("script-src 'self' 'unsafe-inline'"),
        "只有 /api/docs 可放寬：{csp}"
    );
}

use std::{sync::LazyLock, time::Duration};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use sqlx::PgPool;
use tower::ServiceExt;
use utoipa_redoc::Redoc;

use crate::{
    AppState, accounts, achievements, ai, announcements, auth, books, catalog, chat, classrooms,
    complaints, dashboard, demo,
    error::{self, ApiError, ErrorBody},
    exploration, observability, openapi, outfits,
    pipeline::{is_api_path, with_layers},
    points, purchase, radar, student_notifications, summary, system_ai, tasks, teacher_keys, voice,
};

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Health {
    #[schema(example = "ok")]
    status: &'static str,
}

/// 就緒檢查等資料庫回應的時間上限。資料庫卡住（連線被占滿、網路黑洞）時探針不能跟著卡住：
/// 它比 pool 預設的取連線逾時（30 秒）與全域請求逾時（10 秒）都短。
/// 探針端的逾時設定必須大於這個值，才收得到結構化的 503 而不是探針自己逾時。
pub(crate) const READY_DB_TIMEOUT: Duration = Duration::from_secs(3);

pub fn app(state: AppState) -> Router {
    let mut router = public_routes(&state);
    if state.config.internal_listen_addr.is_none() {
        router = router.merge(voice::cascade::internal_routes());
    }
    with_layers(router, state)
}

/// 內部端點專用的 router（`INTERNAL_LISTEN_ADDR` 的監聽器）：同樣的中介層，只有 `/internal/cascade/*`。
pub fn internal_app(state: AppState) -> Router {
    with_layers(voice::cascade::internal_routes(), state)
}

fn public_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/api/openapi.json", get(openapi_json))
        .merge(auth::routes(
            state.config.trusted_proxies.clone(),
            state.config.login_rate_burst,
            state.config.login_rate_replenish,
        ))
        .merge(classrooms::roster::routes())
        .merge(classrooms::routes())
        .merge(classrooms::ai_settings::routes())
        .merge(accounts::routes())
        .merge(dashboard::routes())
        .merge(summary::claims::routes())
        .merge(catalog::routes())
        .merge(books::routes())
        .merge(books::editions::routes())
        .merge(books::works::routes())
        .merge(catalog::topic_dimensions::routes())
        .merge(radar::routes())
        .merge(exploration::routes())
        .merge(chat::routes())
        .merge(chat::reply::routes())
        .merge(observability::diagnostics::routes())
        .merge(observability::trace_spans::routes())
        .merge(observability::error_fingerprints::routes())
        .merge(observability::service_monitor::routes())
        .merge(observability::health::routes())
        .merge(observability::audit::routes())
        .merge(observability::metrics::routes())
        .merge(voice::admin_nodes::routes())
        .merge(voice::admin_service_nodes::routes())
        .merge(summary::routes())
        .merge(books::recommendations::routes())
        .merge(summary::argument_tree::routes())
        .merge(voice::routes())
        .merge(voice::cascade::routes())
        .merge(points::routes())
        .merge(tasks::routes())
        .merge(purchase::routes())
        .merge(outfits::routes())
        .merge(achievements::admin::routes())
        .merge(achievements::routes())
        .merge(complaints::routes())
        .merge(demo::routes())
        .merge(ai::usage::routes())
        .merge(ai::jobs::routes())
        .merge(teacher_keys::routes())
        .merge(teacher_keys::admin::routes())
        .merge(system_ai::routes())
        .merge(ai::usage_api::routes())
        .merge(announcements::routes())
        .merge(student_notifications::routes())
        .route("/api/docs/redoc.standalone.js", get(redoc_js))
        .route("/api/docs", get(redoc_html))
}

/// Redoc HTML 以 `LazyLock` 延遲組裝，避免每個測試建立 `app()` 時重複建構與序列化整份 OpenAPI 文件。
async fn redoc_html() -> impl IntoResponse {
    static HTML: LazyLock<String> = LazyLock::new(|| {
        Redoc::new(openapi::document())
            .custom_html(include_str!("redoc/redoc.html"))
            .to_html()
    });
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        HTML.as_str(),
    )
}

/// Redoc 2.5.4 的 bundle（MIT，來源與授權見 `src/redoc/` 與 docs/THIRD-PARTY-NOTICES.md），
/// 由後端自己提供，讓 API reference 不依賴外部 CDN。
async fn redoc_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        include_str!("redoc/redoc.standalone.js"),
    )
}

async fn openapi_json() -> impl IntoResponse {
    static DOC: LazyLock<String> = LazyLock::new(|| {
        serde_json::to_string(&openapi::document()).expect("openapi document serializes")
    });
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        DOC.as_str(),
    )
}

pub(crate) async fn health() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        r#"{"status":"ok"}"#,
    )
}

/// 就緒檢查（S-09.3）：以 `SELECT 1` 確認資料庫連得上，失敗或逾時回 503。
/// 與 `/health`（只表示程序存活）不同；探針不需登入。日誌與回應只帶固定的錯誤種類，
/// 不含連線字串、主機或資料庫的錯誤訊息。失敗的紀錄看 stdout 的 tracing 輸出。
#[utoipa::path(
    get,
    path = "/ready",
    tag = "ops",
    summary = "就緒檢查",
    description = "檢查資料庫連線（`SELECT 1`，最多等 3 秒）。公開，供探針與告警使用；`/health` 則只表示程序存活。",
    security(()),
    responses(
        (status = 200, description = "資料庫可連線", body = Health),
        (status = 503, description = "資料庫無法連線或逾時（`database_unavailable`）", body = ErrorBody)
    )
)]
pub(crate) async fn ready(State(state): State<AppState>) -> Response {
    match probe_database(&state.pool).await {
        Ok(Ok(_)) => Json(Health { status: "ok" }).into_response(),
        Ok(Err(e)) => {
            tracing::warn!(class = %error::db_error_class(&e), "readiness check failed");
            database_unavailable()
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "readiness check failed");
            database_unavailable()
        }
    }
}

pub(crate) async fn probe_database(
    pool: &PgPool,
) -> Result<Result<i32, sqlx::Error>, tokio::time::error::Elapsed> {
    observability::telemetry::in_component_span(
        "database",
        "readiness_probe",
        tokio::time::timeout(
            READY_DB_TIMEOUT,
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool),
        ),
    )
    .await
}

fn database_unavailable() -> Response {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "database_unavailable",
        "資料庫暫時無法使用",
    )
    .into_response()
}

/// `/assets/` 底下是檔名帶內容雜湊的建置產物：可以長期快取，找不到就是 404（重新部署後舊分頁要的 chunk
/// 已不存在，不能拿 `index.html` 充數）。其餘（`index.html`、前端路由）每次重新驗證，部署後才拿得到新的檔名。
pub(crate) async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    let path = req.uri().path();
    let is_api = is_api_path(path);
    let Some((hashed_files, spa_files)) = state.static_files.as_ref().filter(|_| !is_api) else {
        return ApiError::not_found().into_response();
    };
    let hashed = path.starts_with("/assets/");
    let served = if hashed {
        hashed_files
            .clone()
            .oneshot(req)
            .await
            .map(IntoResponse::into_response)
    } else {
        spa_files
            .clone()
            .oneshot(req)
            .await
            .map(IntoResponse::into_response)
    };
    let mut res = match served {
        Ok(res) => res,
        Err(never) => match never {},
    };
    let found = res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED;
    let cache = if hashed && found {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

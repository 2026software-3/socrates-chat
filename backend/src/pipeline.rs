use std::{sync::Arc, time::Instant};

use axum::{
    Router,
    body::Body,
    extract::{DefaultBodyLimit, MatchedPath, Request, State},
    http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, Version, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use tower_http::{
    CompressionLevel,
    compression::{
        CompressionLayer,
        predicate::{Predicate, SizeAbove},
    },
};
use tracing::Instrument;

use crate::{
    AppState, announcements, auth,
    error::{self, ApiError},
    observability, router, voice,
};

pub const MAX_BODY_BYTES: usize = 1024 * 1024;

/// 改用 `Config::long_request_timeout` 的路由。SSE 路由不在此列：AI 回覆在背景工作產生，
/// 標頭之前只有讀取 JSON body 與資料庫查詢，標頭送出後串流不受逾時影響。
pub const LONG_RUNNING_ROUTES: [&str; 14] = [
    "/api/books/search",
    "/api/books/{id}/editions",
    "/api/admin/announcements",
    "/api/admin/announcements/{id}",
    "/api/admin/announcements/{id}/retranslate",
    "/api/summaries/{id}/translation",
    "/api/voice/transcribe",
    "/api/voice/speech",
    "/api/classrooms/{id}/roster/import",
    "/api/teacher/keys/{id}/test",
    "/api/teacher/keys/models",
    "/api/admin/system-ai/model",
    "/api/admin/system-ai/models",
    "/api/admin/system-ai/keys/{id}/test",
];

/// 比一個 TCP 封包還小的回應，壓縮省不到往返。
const COMPRESS_MIN_BYTES: u64 = 1024;

/// 一般頁面（SPA 與 API）的 CSP：只允許同源資源。樣式需 `'unsafe-inline'`（sonner、Radix 在執行期插入 `<style>`，
/// 評估與接受風險見 docs/ops/security-scan.md）；
/// `blob:` 給語音播放與圖片預覽。圖片另外放行推薦書封的來源（S-06.3 §7.1）：Google Books、Open Library，
/// 以及 Open Library 轉址後的 archive.org（CSP 也檢查轉址後的網域）。
const CSP_DEFAULT: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob: https://books.google.com https://covers.openlibrary.org \
https://archive.org https://*.us.archive.org; media-src 'self' blob:; font-src 'self' data:; connect-src 'self'; \
object-src 'none'; base-uri 'self'; frame-ancestors 'none'; form-action 'self'";

/// `/api/docs` 的 Redoc 頁面有行內初始化 script，且用 blob worker，只有這個路徑放寬。
const CSP_API_DOCS: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
connect-src 'self'; worker-src blob:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; \
form-action 'self'";

/// 只開語音對話要用的麥克風，其餘用不到的強大功能一律關閉（未列出的沿用瀏覽器預設，例如剪貼簿與自動播放）。
const PERMISSIONS_POLICY: &str = "microphone=(self), camera=(), geolocation=(), payment=(), usb=(), \
serial=(), hid=(), midi=(), display-capture=(), accelerometer=(), gyroscope=(), magnetometer=()";

/// HSTS 一年。不加 `includeSubDomains`／`preload`：網域可能是共用的（例如 Tailscale 的 ts.net）。
const HSTS: &str = "max-age=31536000";

/// 只壓縮列出的文字類型：SSE 壓縮後會被緩衝，逐字輸出就不即時。
/// `no-store` 的回應可能含一次性密碼等機密，不壓縮，避免由壓縮後的長度推測內容（BREACH）。
fn is_compressible(_: StatusCode, _: Version, headers: &HeaderMap, _: &Extensions) -> bool {
    let is_text = headers.get(header::CONTENT_TYPE).is_some_and(|value| {
        ["application/json", "text/html", "text/javascript"]
            .iter()
            .any(|kind| value.as_bytes().starts_with(kind.as_bytes()))
    });
    let no_store = headers
        .get(header::CACHE_CONTROL)
        .is_some_and(|value| value == "no-store");
    is_text && !no_store
}

pub(crate) fn with_layers(router: Router<AppState>, state: AppState) -> Router {
    router
        .fallback(router::fallback)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Fastest)
                .compress_when(SizeAbove::new(COMPRESS_MIN_BYTES).and(is_compressible)),
        )
        // 合併所有請求中介層為單一層：避免每請求 6 次 Box::pin、6 次 state clone 與重複路由解析，
        // 同時保持完全一致的執行順序（安全標頭 → request_id/追蹤 → 逾時 → 頻率與並發上限 → CSRF → 維護模式 → 本文上限/handler → 框架拒絕轉換）。
        .layer(middleware::from_fn_with_state(state.clone(), http_pipeline))
        .with_state(state)
}

#[inline]
fn is_long_running_route(route: &str) -> bool {
    LONG_RUNNING_ROUTES.contains(&route)
}

#[inline]
fn apply_security_headers(res: &mut Response, csp: &'static str, enable_hsts: bool) {
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "cross-origin-opener-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    if enable_hsts {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static(HSTS),
        );
    }
}

/// PostgreSQL 的 text 不能含空字元，放行就會在查詢時變成 500。URI 不能直接放空字元，只會以 `%00` 出現。
#[inline]
fn has_nul_in_query(query: Option<&str>) -> bool {
    query.is_some_and(|q| q.contains("%00"))
}

#[inline]
fn normalize_api_rejection(res: Response) -> Response {
    if res.extensions().get::<error::ErrorCode>().is_some() {
        return res;
    }
    let (code, message) = match res.status() {
        StatusCode::BAD_REQUEST => ("bad_request", "請求格式不正確"),
        StatusCode::METHOD_NOT_ALLOWED => ("method_not_allowed", "不支援此方法"),
        StatusCode::PAYLOAD_TOO_LARGE => ("payload_too_large", "請求內容過大"),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ("unsupported_media_type", "不支援的內容類型"),
        StatusCode::UNPROCESSABLE_ENTITY => ("invalid_body", "請求內容不符合格式"),
        _ => return res,
    };
    let (original, _) = res.into_parts();
    let mut replaced = ApiError::new(original.status, code, message).into_response();
    for (name, value) in &original.headers {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            replaced.headers_mut().append(name.clone(), value.clone());
        }
    }
    replaced.extensions_mut().extend(original.extensions);
    replaced
}

async fn run_guarded(
    state: &AppState,
    req: Request,
    next: Next,
    route: &str,
    is_api: bool,
) -> Response {
    use axum::extract::FromRequestParts;

    // 頻率與並發上限最先檢查：被擋下的請求不查資料庫。名額持有到 handler 回應為止
    let _slot = match state.api_limiter.admit(&req) {
        Ok(slot) => slot,
        Err(rejected) => return *rejected,
    };

    if is_api && has_nul_in_query(req.uri().query()) {
        return ApiError::invalid_filter().into_response();
    }

    // 1. CSRF 來源檢查（安全方法與內部端點免檢）
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe
        && !req
            .uri()
            .path()
            .starts_with(voice::cascade::INTERNAL_PREFIX)
    {
        let origin = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok());
        if origin != Some(state.config.app_base_url.as_str()) {
            tracing::warn!(method = %req.method(), route, "csrf origin rejected");
            return ApiError::forbidden("csrf", "請求來源不被允許").into_response();
        }
    }

    // 2. 維護模式閘門（熱路徑為無鎖 AtomicU64 讀取）
    let path = req.uri().path();
    let gated = is_api || path.starts_with("/internal/");
    let req = if !gated
        || maintenance_exempt(path)
        || (path == "/api/admin/metrics"
            && observability::metrics::has_valid_metrics_token(state, req.headers()))
        || !state.maintenance.is_on(&state.pool).await
    {
        req
    } else {
        let (mut parts, body) = req.into_parts();
        match auth::AnyCurrentUser::from_request_parts(&mut parts, state).await {
            Ok(user) if user.0.roles.admin => {
                parts
                    .extensions
                    .insert(auth::MaintenanceAuthenticatedUser(user));
                Request::from_parts(parts, body)
            }
            Ok(_) => return announcements::MAINTENANCE_ERROR.into_response(),
            Err(e) => {
                tracing::debug!(
                    code = e.code,
                    "maintenance gate could not resolve the session"
                );
                return announcements::MAINTENANCE_ERROR.into_response();
            }
        }
    };

    // 3. 執行 handler 並在需要時將框架純文字拒絕轉為結構化 API 錯誤
    let res = next.run(req).await;
    if is_api {
        normalize_api_rejection(res)
    } else {
        res
    }
}

async fn http_pipeline(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let request_uuid = observability::telemetry::fast_uuid_v4();
    let id = request_uuid.to_string();
    let trace = observability::telemetry::TraceContext::from_traceparent(
        req.headers()
            .get(observability::telemetry::TRACEPARENT_HEADER)
            .and_then(|v| v.to_str().ok()),
    );
    let traceparent_hdr = trace.traceparent_header();
    let request_id_hdr = HeaderValue::from_bytes(id.as_bytes()).ok();
    let method = req.method().clone();
    let route_label =
        observability::access_log::RouteLabel::from_matched(req.extensions().get::<MatchedPath>());
    let route_str = route_label.as_str();
    let path = req.uri().path();
    let is_api = is_api_path(path);
    let is_admin_api = path.starts_with("/api/admin/");
    let csp = if path == "/api/docs" || path.starts_with("/api/docs/") {
        CSP_API_DOCS
    } else {
        CSP_DEFAULT
    };
    if is_admin_api {
        // 下方才加上的 `no-store` 在壓縮層外面，`is_compressible` 看不到，所以直接不接受壓縮
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    let limit = if is_long_running_route(route_str) {
        state.config.long_request_timeout()
    } else {
        state.config.request_timeout
    };
    let span = tracing::info_span!(
        "http_request",
        request_id = %id,
        trace_id = %trace.trace_id,
        span_id = %trace.span_id,
        parent_span_id = trace.parent_span_id.as_deref(),
        method = method.as_str(),
        route = route_str
    );
    let started = Instant::now();
    let guard = observability::access_log::RequestGuard::new(
        span.clone(),
        started,
        observability::access_log::RequestLogEntry {
            request_id: id.clone(),
            trace_id: trace.trace_id.clone(),
            span_id: trace.span_id.clone(),
            method,
            route: route_label.clone(),
            status: 0,
            duration_ms: 0,
            error_code: None,
            dynamic_error_code: None,
        },
        &state.metrics,
    );
    let ignored_trace = observability::trace_spans::is_ignored_route(route_str);
    let anchor = if ignored_trace {
        None
    } else {
        let spans = Arc::new(observability::trace_spans::Collector::default());
        Some((
            spans.clone(),
            Arc::new(observability::trace_spans::AsyncTraceAnchor::new(
                &state,
                trace.clone(),
                route_label.clone(),
                started,
                spans,
            )),
        ))
    };

    let state_ref = &state;
    let timed_fut = async {
        match tokio::time::timeout(limit, run_guarded(state_ref, req, next, route_str, is_api))
            .await
        {
            Ok(res) => res,
            Err(_) => {
                state_ref.metrics.record_http_timeout(route_str);
                tracing::warn!(
                    route = %route_str,
                    timeout_ms = limit.as_millis() as u64,
                    "request timed out"
                );
                ApiError::new(StatusCode::REQUEST_TIMEOUT, "request_timeout", "請求逾時")
                    .into_response()
            }
        }
    };

    let mut res = if let Some((spans, anchor_ref)) = anchor.as_ref() {
        error::REQUEST_ID
            .scope(
                id,
                observability::telemetry::scope_trace(
                    trace,
                    observability::trace_spans::scope_anchor(
                        anchor_ref.clone(),
                        observability::trace_spans::scope(
                            spans.clone(),
                            observability::diagnostics::scope_request_label(
                                request_uuid,
                                route_label.clone(),
                                timed_fut.instrument(span.clone()),
                            ),
                        ),
                    ),
                ),
            )
            .await
    } else {
        error::REQUEST_ID
            .scope(
                id,
                observability::telemetry::scope_trace(
                    trace,
                    observability::diagnostics::scope_request_label(
                        request_uuid,
                        route_label.clone(),
                        timed_fut.instrument(span.clone()),
                    ),
                ),
            )
            .await
    };

    let (in_flight, mut entry) = guard.disarm();
    if let Some(v) = request_id_hdr {
        res.headers_mut()
            .insert(observability::telemetry::REQUEST_ID_HEADER, v);
    }
    if let Some(v) = traceparent_hdr {
        res.headers_mut()
            .insert(observability::telemetry::TRACEPARENT_HEADER, v);
    }
    apply_security_headers(&mut res, csp, state.enable_hsts);
    if is_admin_api {
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }

    let status = res.status().as_u16();
    let elapsed = started.elapsed();
    let duration_ms = elapsed.as_millis() as u64;
    let error_code = res
        .extensions()
        .get::<error::ErrorCode>()
        .map(|code| code.0);
    entry.status = status;
    entry.duration_ms = duration_ms;
    entry.error_code = error_code;
    let anchor = anchor.map(|(_, a)| a);
    if is_event_stream(&res) {
        let (parts, body) = res.into_parts();
        let in_flight = in_flight.into_owned();
        let mut log = observability::access_log::StreamLog::new(
            span,
            started,
            entry,
            state.clone(),
            anchor,
            in_flight,
        );
        let body = Body::from_stream(body.into_data_stream().map(move |chunk| {
            if let Ok(bytes) = &chunk {
                log.observe(bytes);
            }
            chunk
        }));
        return Response::from_parts(parts, body);
    }
    observability::access_log::finish_request(
        &state,
        &span,
        &entry,
        anchor.as_deref(),
        elapsed,
        false,
    );
    drop(in_flight);
    res
}

fn is_event_stream(res: &Response) -> bool {
    res.headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"))
}

pub(crate) fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

fn maintenance_exempt(path: &str) -> bool {
    matches!(
        path,
        "/api/announcements"
            | "/api/openapi.json"
            | "/api/auth/login"
            | "/api/auth/logout"
            | "/api/auth/google/login"
            | "/api/auth/google/callback"
    ) || path.starts_with("/api/docs")
}

#[cfg(test)]
mod tests;

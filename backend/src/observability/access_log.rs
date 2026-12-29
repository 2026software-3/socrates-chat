use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{extract::MatchedPath, http::Method};
use tracing::Span;

use crate::{
    AppState,
    observability::metrics::{InFlightGuard, InFlightRef, Metrics},
    observability::trace_spans::{self, AsyncTraceAnchor},
};

pub(crate) const FALLBACK_ROUTE: &str = "<fallback>";

/// 路由模板標籤：命中路由時直接沿用 Axum 的 `MatchedPath`（底層是 `Arc<str>`，clone 零堆積配置）。
#[doc(hidden)]
#[derive(Clone)]
pub enum RouteLabel {
    Matched(MatchedPath),
    Static(&'static str),
}

impl RouteLabel {
    #[inline]
    pub(crate) fn from_matched(matched: Option<&MatchedPath>) -> Self {
        match matched {
            Some(path) => Self::Matched(path.clone()),
            None => Self::Static(FALLBACK_ROUTE),
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Matched(path) => path.as_str(),
            Self::Static(s) => s,
        }
    }
}

impl From<&'static str> for RouteLabel {
    fn from(s: &'static str) -> Self {
        Self::Static(s)
    }
}

/// 一個已完成的請求；只含路由模板與固定的 error code，不含原始 URL、header 或 body。
#[doc(hidden)]
pub struct RequestLogEntry {
    pub request_id: String,
    pub trace_id: String,
    pub span_id: String,
    pub method: Method,
    pub route: RouteLabel,
    pub status: u16,
    pub duration_ms: u64,
    pub error_code: Option<&'static str>,
    pub dynamic_error_code: Option<String>,
}

impl RequestLogEntry {
    #[inline]
    pub(crate) fn error_code_str(&self) -> Option<&str> {
        self.error_code.or(self.dynamic_error_code.as_deref())
    }
}

/// `/ready` 的成功探測（容器健康檢查每 30 秒一次）不寫 access log。
/// 失敗的探測仍照常記錄，方便排查。
#[doc(hidden)]
pub fn is_quiet_probe(route: &str, status: u16) -> bool {
    route == "/ready" && (200..300).contains(&status)
}

/// 統一一般回應與 SSE 串流結束時的 4 步收尾：統計、追蹤錨點、Prometheus 指標與 access log。
pub(crate) fn finish_request(
    state: &AppState,
    span: &Span,
    entry: &RequestLogEntry,
    anchor: Option<&AsyncTraceAnchor>,
    elapsed: Duration,
    extra_trace_failure: bool,
) {
    state.request_stats.record(entry.status, entry.duration_ms);
    if let Some(anchor) = anchor {
        trace_spans::finish_with_anchor(state, anchor, entry.status, elapsed, extra_trace_failure);
    }
    state.metrics.record_http_request(
        entry.method.as_str(),
        entry.route.as_str(),
        entry.status,
        elapsed,
        entry.error_code_str(),
    );
    record(span, entry);
}

#[doc(hidden)]
pub fn record(span: &Span, entry: &RequestLogEntry) {
    let route = entry.route.as_str();
    if is_quiet_probe(route, entry.status) {
        return;
    }
    let method = entry.method.as_str();
    let error_code = entry.error_code_str();
    span.in_scope(|| {
        if entry.status >= 500 {
            tracing::error!(
                request_id = %entry.request_id,
                trace_id = %entry.trace_id,
                span_id = %entry.span_id,
                method,
                route,
                status = entry.status,
                duration_ms = entry.duration_ms,
                error_code,
                "request completed"
            );
        } else if entry.status >= 400 || error_code.is_some() {
            tracing::warn!(
                request_id = %entry.request_id,
                trace_id = %entry.trace_id,
                span_id = %entry.span_id,
                method,
                route,
                status = entry.status,
                duration_ms = entry.duration_ms,
                error_code,
                "request completed"
            );
        } else {
            tracing::info!(
                request_id = %entry.request_id,
                trace_id = %entry.trace_id,
                span_id = %entry.span_id,
                method,
                route,
                status = entry.status,
                duration_ms = entry.duration_ms,
                // None 時不輸出這個欄位，與 API 的 null 一致
                error_code,
                "request completed"
            );
        }
    });
}

const MAX_PENDING: usize = 64 * 1024;

#[derive(Default)]
pub(crate) struct SseOutcome {
    pending: Vec<u8>,
    scanned: usize,
    error_code: Option<String>,
}

impl SseOutcome {
    pub fn observe(&mut self, chunk: &[u8]) {
        self.pending.extend_from_slice(chunk);
        // 空行可能跨在兩個片段之間，所以從上次掃描位置的前一個位元組開始找
        while let Some(i) = self.pending[self.scanned.saturating_sub(1)..]
            .windows(2)
            .position(|w| w == b"\n\n")
        {
            let end = self.scanned.saturating_sub(1) + i;
            if let Some(code) = error_code_of(&String::from_utf8_lossy(&self.pending[..end])) {
                self.error_code = Some(code);
            }
            self.pending.drain(..end + 2);
            self.scanned = 0;
        }
        self.scanned = self.pending.len();
        if self.pending.len() > MAX_PENDING {
            self.pending.clear();
            self.scanned = 0;
        }
    }

    pub fn error_code(&self) -> Option<&str> {
        self.error_code.as_deref()
    }
}

fn error_code_of(event: &str) -> Option<String> {
    let mut name = None;
    let mut data = None;
    for line in event.lines() {
        if let Some(v) = line.strip_prefix("event:") {
            name = Some(v.trim());
        } else if let Some(v) = line.strip_prefix("data:") {
            data = Some(v.trim());
        }
    }
    if name != Some("error") {
        return None;
    }
    Some(
        data.and_then(|d| serde_json::from_str::<serde_json::Value>(d).ok())
            .and_then(|v| v["code"].as_str().map(str::to_string))
            .unwrap_or_else(|| "error".to_string()),
    )
}

/// 串流回應的 request log 與指標：耗時與 error code 只有在本文結束（或連線中斷、本文被丟棄）時才確定，
/// 因此在 `Drop` 時才輸出日誌、寫入指標並釋放 `in_flight` 守衛；傳入的 entry 其中的 `duration_ms`、`error_code` 會被覆寫。
pub(crate) struct StreamLog {
    span: Span,
    started: Instant,
    entry: Option<RequestLogEntry>,
    outcome: SseOutcome,
    state: AppState,
    anchor: Option<Arc<AsyncTraceAnchor>>,
    _in_flight: InFlightGuard,
}

impl StreamLog {
    pub fn new(
        span: Span,
        started: Instant,
        entry: RequestLogEntry,
        state: AppState,
        anchor: Option<Arc<AsyncTraceAnchor>>,
        in_flight: InFlightGuard,
    ) -> Self {
        Self {
            span,
            started,
            entry: Some(entry),
            outcome: SseOutcome::default(),
            state,
            anchor,
            _in_flight: in_flight,
        }
    }

    pub fn observe(&mut self, chunk: &[u8]) {
        self.outcome.observe(chunk);
    }
}

impl Drop for StreamLog {
    fn drop(&mut self) {
        let Some(mut entry) = self.entry.take() else {
            return;
        };
        let elapsed = self.started.elapsed();
        entry.duration_ms = elapsed.as_millis() as u64;
        entry.error_code = None;
        entry.dynamic_error_code = self.outcome.error_code().map(str::to_string);
        finish_request(
            &self.state,
            &self.span,
            &entry,
            self.anchor.as_deref(),
            elapsed,
            entry.error_code_str().is_some(),
        );
    }
}

/// 非 SSE 請求處理期間的 RAII 守衛：借用 `Metrics` 並在建立時對分片 in-flight 加一、
/// 正常完成或交棒給 `StreamLog` 時透過 [`Self::disarm`] 解除武裝（零 `Arc` clone）；
/// 若用戶端在回應產生前斷線或發生 panic 導致 future 被丟棄，會在 `Drop` 時寫出結構化的
/// `request aborted` 警告日誌、累加 `socrates_http_requests_aborted_total` 並釋放 `in_flight`。
#[doc(hidden)]
pub struct RequestGuard<'a> {
    span: Span,
    started: Instant,
    entry: Option<RequestLogEntry>,
    metrics: &'a Metrics,
    armed: bool,
}

impl<'a> RequestGuard<'a> {
    #[doc(hidden)]
    pub fn new(span: Span, started: Instant, entry: RequestLogEntry, metrics: &'a Metrics) -> Self {
        metrics.inc_http_in_flight();
        Self {
            span,
            started,
            entry: Some(entry),
            metrics,
            armed: true,
        }
    }

    #[doc(hidden)]
    pub fn disarm(mut self) -> (InFlightRef<'a>, RequestLogEntry) {
        self.armed = false;
        let entry = self
            .entry
            .take()
            .expect("RequestGuard disarmed at most once");
        (InFlightRef::adopt(self.metrics), entry)
    }
}

impl Drop for RequestGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.metrics.dec_http_in_flight();
        let Some(entry) = self.entry.take() else {
            return;
        };
        let duration_ms = self.started.elapsed().as_millis() as u64;
        let method = entry.method.as_str();
        let route = entry.route.as_str();
        self.metrics.record_http_aborted(method, route);
        let panicking = std::thread::panicking();
        let reason = if panicking {
            "panic"
        } else {
            "client_disconnected"
        };
        self.span.in_scope(|| {
            if panicking {
                tracing::error!(
                    request_id = %entry.request_id,
                    trace_id = %entry.trace_id,
                    span_id = %entry.span_id,
                    method,
                    route,
                    duration_ms,
                    reason,
                    "request aborted"
                );
            } else {
                tracing::warn!(
                    request_id = %entry.request_id,
                    trace_id = %entry.trace_id,
                    span_id = %entry.span_id,
                    method,
                    route,
                    duration_ms,
                    reason,
                    "request aborted"
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_outcome_reads_the_error_code_across_chunk_boundaries() {
        let mut outcome = SseOutcome::default();
        for chunk in [
            &b"event: delta\ndata: {\"text\":\"x\"}\n\n"[..],
            b"event: error\nda",
            b"ta: {\"code\":\"ai_unavailable\"}\n\n",
        ] {
            outcome.observe(chunk);
        }
        assert_eq!(outcome.error_code(), Some("ai_unavailable"));
    }

    #[test]
    fn stream_outcome_does_not_buffer_an_event_that_never_ends() {
        let mut outcome = SseOutcome::default();
        for _ in 0..100 {
            outcome.observe(&[b'x'; 4096]);
        }
        assert!(outcome.pending.len() <= 64 * 1024);
        outcome.observe(b"\n\nevent: error\ndata: {\"code\":\"internal\"}\n\n");
        assert_eq!(outcome.error_code(), Some("internal"));
    }

    #[test]
    fn stream_without_an_error_event_has_no_error_code() {
        let mut outcome = SseOutcome::default();
        outcome.observe(b": keep-alive\n\n");
        outcome.observe(b"event: done\ndata: {}\n\n");
        assert_eq!(outcome.error_code(), None);
    }
}

use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI32, Ordering},
    },
};

use uuid::Uuid;

use crate::{mutex::lock, observability::access_log::RouteLabel};

#[derive(Clone)]
pub(super) struct RequestContext {
    pub(super) id: Uuid,
    pub(super) route: RouteLabel,
}

tokio::task_local! {
    static CONTEXT: RequestContext;
    static TRACE: Arc<AiTrace>;
}

pub(super) fn current_request_context() -> RequestContext {
    CONTEXT
        .try_with(Clone::clone)
        .unwrap_or_else(|_| RequestContext {
            id: crate::observability::telemetry::fast_uuid_v4(),
            route: RouteLabel::Static("<background>"),
        })
}

#[cfg(test)]
pub(crate) fn scope_request<F: Future>(
    id: Uuid,
    route: &str,
    future: F,
) -> impl Future<Output = F::Output> {
    CONTEXT.scope(
        RequestContext {
            id,
            route: RouteLabel::Owned(route.to_owned()),
        },
        future,
    )
}

pub(crate) fn scope_request_label<F: Future>(
    id: Uuid,
    route: RouteLabel,
    future: F,
) -> impl Future<Output = F::Output> {
    CONTEXT.scope(RequestContext { id, route }, future)
}

pub(crate) fn current_route() -> Option<String> {
    CONTEXT.try_with(|ctx| ctx.route.as_str().to_owned()).ok()
}

/// Tokio tasks do not inherit task-local state. Capture the initiating request,
/// W3C trace context, and active tracing span before spawning a background task,
/// without copying any request body or PII.
pub(crate) fn inherit_request<F: Future>(future: F) -> impl Future<Output = F::Output> {
    // 先放到堆上，避免 `match` 分支內嵌多份 future 而在未最佳化的建置裡撐爆堆疊。
    let future = Box::pin(future);
    let context = CONTEXT.try_with(Clone::clone).ok();
    crate::observability::telemetry::inherit_trace(
        crate::observability::trace_spans::inherit_span_collector(async move {
            match context {
                Some(context) => CONTEXT.scope(context, future).await,
                None => future.await,
            }
        }),
    )
}

#[derive(Default)]
pub(crate) struct AiTrace {
    pub(crate) capture_usage: bool,
    requests: AtomicI32,
    usage: Mutex<Option<crate::ai::genai_provider::TokenUsage>>,
    attempts: AtomicI32,
    model: Mutex<Option<String>>,
}

impl AiTrace {
    pub(crate) fn request_sent(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn usage(&self, input: Option<u64>, output: Option<u64>) {
        *lock(&self.usage) = Some(crate::ai::genai_provider::TokenUsage { input, output });
    }

    pub(crate) fn note(&self, attempts: i32, model: &str) {
        self.attempts.store(attempts, Ordering::Relaxed);
        *lock(&self.model) = Some(model.to_owned());
    }
}

#[derive(Default)]
pub(crate) struct AiSnapshot {
    pub(crate) requests: i32,
    pub(crate) attempts: i32,
    pub(crate) model: Option<String>,
    pub(crate) usage: Option<crate::ai::genai_provider::TokenUsage>,
}

pub(crate) fn current_trace() -> Option<Arc<AiTrace>> {
    TRACE.try_with(Arc::clone).ok()
}

pub(crate) fn inherit_ai_trace<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let trace = current_trace();
    async move {
        match trace {
            Some(trace) => TRACE.scope(trace, future).await,
            None => future.await,
        }
    }
}

/// 執行 `future`，並回傳期間供應商回報的嘗試次數與模型。
pub(crate) async fn traced<F: Future>(future: F) -> (F::Output, AiSnapshot) {
    traced_usage(future, false).await
}

pub(crate) async fn traced_usage<F: Future>(
    future: F,
    capture_usage: bool,
) -> (F::Output, AiSnapshot) {
    let trace = Arc::new(AiTrace {
        capture_usage,
        ..AiTrace::default()
    });
    let output = TRACE.scope(trace.clone(), future).await;
    let snapshot = AiSnapshot {
        requests: trace.requests.load(Ordering::Relaxed),
        attempts: trace.attempts.load(Ordering::Relaxed),
        model: lock(&trace.model).clone(),
        usage: *lock(&trace.usage),
    };
    (output, snapshot)
}

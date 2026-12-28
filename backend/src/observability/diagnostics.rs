mod context;
mod http;
mod retention;
mod writer;

#[doc(hidden)]
pub use context::inherit_request;
pub(crate) use context::{
    AiSnapshot, AiTrace, current_route, current_trace, inherit_ai_trace, scope_request_label,
    traced, traced_usage,
};
pub use http::routes;
pub(crate) use http::{__path_list, __path_status, Period, TraceIdFilter};
pub(crate) use retention::spawn_retention_with_metrics;
pub use retention::{purge_expired, spawn_retention};
pub(crate) use writer::{
    AiActivity, account_lock, book_source_failure, login_failure, login_success,
};
pub use writer::{Failure, flush};
#[doc(hidden)]
pub use writer::{
    PendingWriteGuard, begin_pending_write_for_test, try_acquire_pending_write_for_test,
};

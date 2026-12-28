use std::{
    future::Future,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, Semaphore};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{AppState, observability::timed_db};

use super::context::{AiSnapshot, current_request_context, traced};

const MAX_PENDING_WRITES: usize = 64;
/// 沒有對應帳號的失敗事件任何人都能大量觸發，獨立計算名額：灌爆它們不能擠掉其他事件
/// （已知帳號的登入失敗、帳號鎖定、AI 呼叫）的寫入。
const MAX_PENDING_ANONYMOUS_WRITES: usize = 16;
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// 沒有對應帳號的失敗事件（對不存在的信箱嘗試登入）任何人都能觸發，每種事件每小時最多保留這麼多筆，
/// 讓資料表大小有上限；已知帳號的失敗受登入鎖定限制。
const ANONYMOUS_EVENTS_PER_HOUR: i64 = 100;

static PENDING_WRITES: Semaphore = Semaphore::const_new(MAX_PENDING_WRITES);
static PENDING_ANONYMOUS_WRITES: Semaphore = Semaphore::const_new(MAX_PENDING_ANONYMOUS_WRITES);
static IN_FLIGHT_WRITES: AtomicUsize = AtomicUsize::new(0);
static WRITES_FINISHED: Notify = Notify::const_new();

struct PendingWrite;

impl PendingWrite {
    fn new() -> Self {
        IN_FLIGHT_WRITES.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        if IN_FLIGHT_WRITES.fetch_sub(1, Ordering::AcqRel) == 1 {
            WRITES_FINISHED.notify_waiters();
        }
    }
}

/// 等待進行中的診斷寫入全部結束。
pub async fn flush() {
    loop {
        let finished = WRITES_FINISHED.notified();
        tokio::pin!(finished);
        // Register before checking the counter so the last writer cannot finish
        // between the check and registration. Multiple flush callers can wait together.
        finished.as_mut().enable();
        if IN_FLIGHT_WRITES.load(Ordering::Acquire) == 0 {
            return;
        }
        finished.await;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    ConnectionFailed,
    Timeout,
    InvalidKey,
    QuotaExceeded,
    RateLimited,
    ServiceError,
    /// 供應商正常回應，但內容無法解析；不算供應商失敗
    InvalidOutput,
    /// 教室的 AI 服務無法使用（沒有可用的教師 key、建立者停用或不再是教師等），不退回系統 key（S-03.1）
    /// 名稱與存進資料庫、回給學生的代碼一致，管理者才能用它篩選
    #[serde(rename = "classroom_ai_unavailable")]
    ClassroomUnavailable,
    InvalidCredentials,
    AccountDisabled,
    AccountLocked,
}

impl Failure {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::ConnectionFailed => "connection_failed",
            Self::Timeout => "timeout",
            Self::InvalidKey => "invalid_key",
            Self::QuotaExceeded => "quota_exceeded",
            Self::RateLimited => "rate_limited",
            Self::ServiceError => "service_error",
            Self::InvalidOutput => "invalid_output",
            Self::ClassroomUnavailable => "classroom_ai_unavailable",
            Self::InvalidCredentials => "invalid_credentials",
            Self::AccountDisabled => "account_disabled",
            Self::AccountLocked => "account_locked",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Ai,
    BookSource,
    Login,
    AccountLock,
}

impl Kind {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Ai => "ai",
            Self::BookSource => "book_source",
            Self::Login => "login",
            Self::AccountLock => "account_lock",
        }
    }
}

struct Event {
    kind: Kind,
    failure: Option<Failure>,
    function: &'static str,
    status: u16,
    error_code: Option<&'static str>,
    user: Option<Uuid>,
    classroom: Option<Uuid>,
    ai: Option<AiDetails>,
}

struct AiDetails {
    duration_ms: i64,
    retries: i32,
    model: Option<String>,
}

fn safe_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && !model.starts_with("sk-")
        && !model.starts_with("AIza")
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b))
}

fn insert(state: &AppState, event: Event) {
    if let Some(failure) = event.failure {
        crate::observability::trace_spans::note_failure(failure.code());
    }
    let context = current_request_context();
    let anonymous =
        event.user.is_none() && event.failure.is_some() && !matches!(event.kind, Kind::Ai);
    let queue = if anonymous {
        &PENDING_ANONYMOUS_WRITES
    } else {
        &PENDING_WRITES
    };
    let Ok(permit) = queue.try_acquire() else {
        state.metrics.record_diagnostic_write_dropped(anonymous);
        tracing::warn!(class = "backlog", anonymous, "diagnostic write dropped");
        return;
    };
    let pool = state.pool.clone();
    let pending = PendingWrite::new();
    let trace_id = crate::observability::telemetry::current_trace().map(|trace| trace.trace_id);
    tokio::spawn(crate::observability::telemetry::inherit_trace(async move {
        let _pending = pending;
        let _permit = permit;
        let model = event
            .ai
            .as_ref()
            .and_then(|ai| ai.model.as_deref())
            .filter(|model| safe_model(model));
        let anonymous_limit = anonymous.then_some(ANONYMOUS_EVENTS_PER_HOUR);
        let write = sqlx::query(
            "INSERT INTO diagnostic_events
                (request_id, kind, failure_class, function, route, status, error_code,
                 user_id, classroom_id, duration_ms, retry_count, model, trace_id)
             SELECT $1::uuid, $2::text, $3::text, $4::text, $5::text, $6::smallint, $7::text,
                    $8::uuid, $9::uuid, $10::bigint, $11::integer, $12::text, $14::text
             WHERE $13::bigint IS NULL OR (
                SELECT count(*) FROM diagnostic_events
                WHERE kind = $2 AND user_id IS NULL AND failure_class IS NOT NULL
                  AND occurred_at >= now() - interval '1 hour') < $13",
        )
        .bind(context.id)
        .bind(event.kind.code())
        .bind(event.failure.map(Failure::code))
        .bind(event.function)
        .bind(context.route.as_str())
        .bind(event.status as i16)
        .bind(event.error_code)
        .bind(event.user)
        .bind(event.classroom)
        .bind(event.ai.as_ref().map(|ai| ai.duration_ms))
        .bind(event.ai.as_ref().map(|ai| ai.retries))
        .bind(model)
        .bind(anonymous_limit)
        .bind(trace_id)
        .execute(&pool);
        timed_db(WRITE_TIMEOUT, "diagnostic write", write).await;
    }));
}

pub(crate) fn login_success(state: &AppState, function: &'static str, user: Uuid) {
    state.metrics.record_auth_event(function, "ok");
    insert(
        state,
        Event {
            kind: Kind::Login,
            failure: None,
            function,
            status: if function == "google_login" { 303 } else { 200 },
            error_code: None,
            user: Some(user),
            classroom: None,
            ai: None,
        },
    );
}

pub(crate) fn login_failure(
    state: &AppState,
    function: &'static str,
    user: Option<Uuid>,
    failure: Failure,
    status: StatusCode,
    code: &'static str,
) {
    state.metrics.record_auth_event(function, failure.code());
    insert(
        state,
        Event {
            kind: Kind::Login,
            failure: Some(failure),
            function,
            status: status.as_u16(),
            error_code: Some(code),
            user,
            classroom: None,
            ai: None,
        },
    );
}

pub(crate) fn account_lock(
    state: &AppState,
    user: Option<Uuid>,
    status: StatusCode,
    code: &'static str,
) {
    state
        .metrics
        .record_auth_event("password_login", Failure::AccountLocked.code());
    insert(
        state,
        Event {
            kind: Kind::AccountLock,
            failure: Some(Failure::AccountLocked),
            function: "password_login",
            status: status.as_u16(),
            error_code: Some(code),
            user,
            classroom: None,
            ai: None,
        },
    );
}

pub(crate) fn book_source_failure(
    state: &AppState,
    function: &'static str,
    user: Uuid,
    failure: Failure,
    status: StatusCode,
    code: &'static str,
) {
    insert(
        state,
        Event {
            kind: Kind::BookSource,
            failure: Some(failure),
            function,
            status: status.as_u16(),
            error_code: Some(code),
            user: Some(user),
            classroom: None,
            ai: None,
        },
    );
}

#[derive(Clone, Copy)]
pub(crate) struct AiActivity {
    function: &'static str,
    user: Option<Uuid>,
    classroom: Option<Uuid>,
    success_status: u16,
    failure_status: u16,
    failure_code: &'static str,
}

impl AiActivity {
    pub(crate) fn new(function: &'static str, user: Option<Uuid>, classroom: Option<Uuid>) -> Self {
        Self {
            function,
            user,
            classroom,
            success_status: 200,
            failure_status: 502,
            failure_code: "ai_unavailable",
        }
    }

    pub(crate) fn statuses(mut self, success: u16, failure: u16) -> Self {
        self.success_status = success;
        self.failure_status = failure;
        self
    }

    pub(crate) fn failure_code(mut self, code: &'static str) -> Self {
        self.failure_code = code;
        self
    }

    pub(crate) fn record_unreached(self, state: &AppState, error: &crate::ai::AiError) {
        self.record(
            state,
            None,
            0,
            Instant::now(),
            Some(error),
            &AiSnapshot::default(),
        );
    }

    pub(crate) async fn run<T>(
        self,
        state: &AppState,
        model: Option<&str>,
        caller_retries: i32,
        future: impl Future<Output = Result<T, crate::ai::AiError>>,
    ) -> Result<T, crate::ai::AiError> {
        crate::observability::telemetry::in_component_span("ai", self.function, async {
            let started = Instant::now();
            let (result, trace) = traced(future).await;
            self.record(
                state,
                model,
                caller_retries,
                started,
                result.as_ref().err(),
                &trace,
            );
            result
        })
        .await
    }

    pub(crate) fn record(
        self,
        state: &AppState,
        model: Option<&str>,
        caller_retries: i32,
        started: Instant,
        error: Option<&crate::ai::AiError>,
        trace: &AiSnapshot,
    ) {
        let elapsed = started.elapsed();
        let attempts = error
            .map(|error| error.provider_attempts)
            .filter(|attempts| *attempts > 0)
            .unwrap_or(trace.attempts);
        let retries = caller_retries + (attempts - 1).max(0);
        let resolved_model = error
            .and_then(|error| error.model.clone())
            .or_else(|| trace.model.clone())
            .or_else(|| model.map(str::to_owned));
        let duration_ms = elapsed.as_millis().min(i64::MAX as u128) as i64;
        let outcome = error.map_or("ok", |e| e.class.code());
        let logged_model = resolved_model.as_deref().filter(|m| safe_model(m));
        state
            .metrics
            .record_ai(self.function, outcome, retries, elapsed);
        if error.is_some() {
            tracing::warn!(
                function = self.function,
                outcome,
                duration_ms,
                retries,
                model = logged_model,
                "ai call completed"
            );
        } else {
            tracing::debug!(
                function = self.function,
                outcome,
                duration_ms,
                retries,
                model = logged_model,
                "ai call completed"
            );
        }
        let ai = AiDetails {
            duration_ms,
            retries,
            model: resolved_model,
        };
        insert(
            state,
            Event {
                kind: Kind::Ai,
                failure: error.map(|error| error.class),
                function: self.function,
                status: if error.is_some() {
                    self.failure_status
                } else {
                    self.success_status
                },
                error_code: error.map(|error| match error.class {
                    Failure::ClassroomUnavailable => Failure::ClassroomUnavailable.code(),
                    _ => self.failure_code,
                }),
                user: self.user,
                classroom: self.classroom,
                ai: Some(ai),
            },
        );
    }
}

#[cfg(test)]
mod flush_tests {
    use super::*;

    #[tokio::test]
    async fn flushing_does_not_reserve_capacity_for_new_writes() {
        let first = PENDING_WRITES.try_acquire().unwrap();
        let pending = PendingWrite::new();
        let mut flushing = Box::pin(flush());
        assert!(futures_util::poll!(flushing.as_mut()).is_pending());
        let second = PENDING_WRITES
            .try_acquire()
            .expect("flushing must not discard a concurrent event by reserving capacity");
        drop(second);
        drop(first);
        drop(pending);
        flushing.await;
    }
}

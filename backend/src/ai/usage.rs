use std::time::{Duration, Instant};

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::Serialize;
use uuid::Uuid;

use crate::{AppState, auth::AnyCurrentUser, error::ApiError};

pub const DEFAULT_MAX: usize = 200;
pub const DEFAULT_WINDOW: Duration = Duration::from_secs(86_400);

pub const EXCEEDED_CODE: &str = "ai_usage_exceeded";

pub(crate) const EXCEEDED: ApiError = ApiError::new(
    StatusCode::TOO_MANY_REQUESTS,
    EXCEEDED_CODE,
    "AI 用量已達上限，請稍後再試",
);

impl AppState {
    /// 為這位使用者的一次 AI 呼叫扣一個額度；用完回傳 429 `ai_usage_exceeded`。
    /// 回傳的記錄在呼叫沒有得到結果時交給 `refund_ai`。
    pub(crate) fn charge_ai(&self, user: Uuid) -> Result<Instant, ApiError> {
        self.ai_usage.try_acquire(user).ok_or(EXCEEDED)
    }

    pub(crate) fn refund_ai(&self, user: Uuid, slot: Instant) {
        self.ai_usage.refund(user, slot);
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/me/usage", get(usage))
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Usage {
    /// 目前時間窗內已用的 AI 呼叫次數。
    used: usize,
    /// 時間窗內的上限。
    limit: usize,
    /// 滑動時間窗的長度（秒）。
    window_secs: u64,
    /// 最早那一次呼叫還要幾秒才滑出時間窗（也就是多久後會空出一個額度）；尚未使用時為 `null`。
    resets_in_secs: Option<u64>,
}

/// 目前登入者自己的 AI 用量。
#[utoipa::path(
    get,
    path = "/api/me/usage",
    tag = "auth",
    summary = "自己的 AI 用量",
    description = "滑動時間窗內已用的 AI 呼叫次數與上限。用完時，對話回覆的 SSE 會以 error 事件 `ai_usage_exceeded` 結束，編輯訊息、語音與教師功能回 429 `ai_usage_exceeded`。",
    responses((status = 200, description = "用量", body = Usage), crate::error::CommonErrors)
)]
pub(crate) async fn usage(
    AnyCurrentUser(cu): AnyCurrentUser,
    State(state): State<AppState>,
) -> Json<Usage> {
    let s = state.ai_usage.snapshot(cu.user.id);
    Json(Usage {
        used: s.used,
        limit: s.max,
        window_secs: s.window.as_secs(),
        resets_in_secs: s
            .resets_in
            .map(|d| d.as_secs() + u64::from(d.subsec_nanos() > 0)),
    })
}

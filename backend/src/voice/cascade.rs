//! cascade 沒有逐會話傳身分的管道，所以用 `instructions` 帶一次性代號：它會原樣成為
//! system message 的開頭。這個值只有後端知道，瀏覽器不能送 `session.update`，
//! 也看不到回傳的 `session.*`。
//!
//! 音訊只轉送、不保存，也不寫日誌（S-05.4）。

mod heard;
mod internal;
mod relay;
mod sessions;

use axum::{
    Router,
    extract::{
        Path, Query, State,
        ws::{WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    AppState, auth::RequireStudent, error::ApiError, voice::orchestrator::SessionLanguage,
};

pub use heard::{HeardTracker, heard_chars, record_heard};
pub use internal::{INTERNAL_PREFIX, internal_routes};
pub use relay::{VoiceTrace, allow_client_event, allow_server_event, voice_trace};
pub use sessions::{OpenError, VoiceSession, VoiceSessions, voice_session_prompt};

/// 一幀 100 ms 的 16 kHz 音訊約 5 KB；上限只是擋住異常的訊息。
const MAX_FRAME_BYTES: usize = 256 * 1024;
const UNAVAILABLE: ApiError = ApiError::new(
    StatusCode::SERVICE_UNAVAILABLE,
    "voice_unavailable",
    "語音服務尚未啟用",
);

/// 升級前被拒絕時瀏覽器讀不到原因（只看到連線失敗），後端日誌是唯一的線索；不記使用者與對話。
fn reject(error: ApiError, reason: &'static str) -> ApiError {
    tracing::warn!(reason, "voice connection rejected");
    error
}

fn map_open_error(error: OpenError) -> ApiError {
    match error {
        OpenError::UserBusy => reject(
            ApiError::conflict("voice_session_active", "已有進行中的語音對話"),
            "session_active",
        ),
        OpenError::NoNode => reject(UNAVAILABLE, "at_capacity"),
    }
}

fn session_language(requested: Option<String>, conversation: String) -> SessionLanguage {
    match requested {
        Some(l) => SessionLanguage::Requested(l),
        None => SessionLanguage::Conversation(conversation),
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/conversations/{id}/voice", get(socket))
}

#[derive(Deserialize)]
pub(crate) struct VoiceQuery {
    language: Option<String>,
}

/// 建立語音對話的 WebSocket；訊息格式是 cascade 的 realtime 事件，只放行音訊相關事件。
#[utoipa::path(
    get,
    path = "/api/conversations/{id}/voice",
    tag = "conversations",
    summary = "語音對話 WebSocket（實驗，預設關閉）",
    description = "升級後只放行音訊相關的 realtime 事件。一輪語音回合失敗時，伺服器送出 `socrates.turn.failed`，`code` 是原因碼：`vad_failed`（語音活動偵測出錯）、`asr_failed`（辨識失敗，已重試仍失敗）、`submit_failed`（辨識後送出訊息失敗，例如維護模式）、`ai_failed`（AI 回覆失敗）、`tts_failed`（語音合成失敗）、`classroom_ai_unavailable`（教室的 AI 服務無法使用）。`vad_failed`、`asr_failed`、`ai_failed`、`tts_failed` 帶 `\"recoverable\": true`：只是這一輪失敗，會話還在，可以直接再說一次（連續多次語音活動偵測失敗仍會結束會話）；其餘原因結束會話。辨識結果沒有內容時伺服器送 `socrates.turn.discarded`（`reason: empty_transcript`），不結束會話。舊版節點（`/api/admin/voice-nodes`）送出的 `socrates.turn.failed` 可能不帶 `code`。每次失敗都會計入 `socrates_voice_turn_failures_total{reason}`，每句話走到漏斗的哪一關計入 `socrates_voice_turn_funnel_total{stage}`（`GET /api/admin/metrics`）。",
    params(
        ("id" = Uuid, Path, description = "對話 ID"),
        ("language" = Option<String>, Query, description = "學生目前的介面語言（`zh-TW`／`en`／`es`）。伺服器直接協調的語音以它辨識、合成，這場語音送出的每則訊息也以它為這一回合的對話語言；省略時沿用對話目前的語言")
    ),
    responses(
        (status = 101, description = "升級為 WebSocket"),
        (status = 400, description = "invalid_language", body = crate::error::ErrorBody),
        (status = 403, description = "csrf：Origin 不是本站", body = crate::error::ErrorBody),
        (status = 409, description = "conversation_ended / voice_session_active：已有進行中的語音對話", body = crate::error::ErrorBody),
        (status = 503, description = "voice_unavailable", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn socket(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<VoiceQuery>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    let language = match query.language {
        None => None,
        Some(l) if matches!(l.as_str(), "zh-TW" | "en" | "es") => Some(l),
        Some(_) => return Err(ApiError::invalid_language()),
    };
    // 有健康的獨立語音節點（S-21）就用它；沒有才退回內建協調器或舊的 cascade 節點
    let use_session_node = state
        .voice_service_nodes
        .session_available(&state.pool)
        .await;
    let direct_engine = state.voice_engine.clone();
    if !use_session_node
        && direct_engine.as_ref().is_some_and(|e| e.is_pooled())
        && !state.voice_service_nodes.available(&state.pool).await
    {
        return Err(reject(UNAVAILABLE, "no_healthy_service_node"));
    }
    let candidates = if use_session_node || direct_engine.is_some() {
        Vec::new()
    } else {
        let c = state.voice_nodes.candidates(&state, &[]).await;
        if c.is_empty() {
            return Err(reject(UNAVAILABLE, "no_cascade_node"));
        }
        c
    };
    let conversation = {
        let mut conn = state.pool.acquire().await?;
        crate::classrooms::writable_conversation(&mut conn, cu.user.id, id).await?
    };
    if conversation.status != "active" {
        return Err(ApiError::conversation_ended());
    }
    // WebSocket 升級是 GET，全站的 Origin 檢查不會擋，這裡自己擋跨站連線
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if origin != Some(state.config.app_base_url.as_str()) {
        return Err(ApiError::forbidden("csrf", "請求來源不被允許"));
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return Ok(rejection.into_response()),
    };
    if use_session_node {
        // 場次上限由節點自己管（503 `at_capacity`）；這裡只擋「一位學生同時一場」。
        // 這個場次計在 `open_direct` 的 Env 計數上，與它的 Drop 對稱，不會洩漏。
        let session = state
            .voice_sessions
            .open_direct(cu.user.id, id, None)
            .map_err(map_open_error)?;
        let claim = state
            .voice_service_nodes
            .claim_session(&state.pool, &[])
            .await
            .ok_or_else(|| reject(UNAVAILABLE, "no_healthy_service_node"))?;
        let language = session_language(language, conversation.language);
        return Ok(upgrade
            .max_message_size(MAX_FRAME_BYTES)
            .on_upgrade(move |client| {
                crate::voice::node_relay::run(client, session, Some(claim), language, state)
            }));
    }
    if let Some(engine) = direct_engine {
        let session = state
            .voice_sessions
            .open_direct(cu.user.id, id, engine.max_sessions)
            .map_err(map_open_error)?;
        let language = session_language(language, conversation.language);
        return Ok(upgrade
            .max_message_size(MAX_FRAME_BYTES)
            .on_upgrade(move |client| {
                crate::voice::orchestrator::run_session(client, session, language, engine, state)
            }));
    }
    let session = state
        .voice_sessions
        .open_balanced(cu.user.id, id, &candidates)
        .map_err(map_open_error)?;
    Ok(upgrade
        .max_message_size(MAX_FRAME_BYTES)
        .on_upgrade(move |client| relay::relay(client, session, state)))
}

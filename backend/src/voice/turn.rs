//! 語音對話共用的回合送出與回覆串流啟動流程（`orchestrator`、`node_relay`、`cascade` 共用）。

use std::time::Duration;

use axum::response::sse::Event;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    AppState,
    chat::{
        Conversation, MAX_MESSAGE_CHARS, Submitted, rejoin_message,
        reply::{Abandoned, ReplyText, begin_text_stream},
        save_unsent_message, submit_message,
    },
    error::ApiError,
    voice::orchestrator::{AI_FAILED, MIN_REPLY_WAIT_ATTEMPTS, REPLY_WAIT_STEP, SUBMIT_FAILED},
};

pub(crate) const VOICE_SOURCE: &str = "speech-cascade";
pub(crate) const CLASSROOM_UNAVAILABLE: &str = "classroom_ai_unavailable";

pub(crate) fn is_valid_turn_text(content: &str) -> bool {
    !content.is_empty() && content.chars().count() <= MAX_MESSAGE_CHARS
}

pub(crate) enum SubmitFailure {
    Maintenance,
    Failed(ApiError),
}

#[expect(
    clippy::too_many_arguments,
    reason = "集中三個語音路徑的送出與重試邏輯，避免再引入過渡型別"
)]
pub(crate) async fn submit_retry(
    state: &AppState,
    user: Uuid,
    conv_id: Uuid,
    content: &str,
    rejoin: bool,
    turn_lang: Option<&str>,
    max_attempts: u32,
    wait_step: Duration,
    check_maintenance: bool,
) -> Result<Submitted, SubmitFailure> {
    let mut attempts = 0;
    loop {
        if check_maintenance && state.maintenance.is_on(&state.pool).await {
            return Err(SubmitFailure::Maintenance);
        }
        // 回覆沒被聽到又接著說：存成獨立的一則（畫面是兩個泡泡），但不多算一回合
        let rejoined = if rejoin {
            rejoin_message(state, user, conv_id, content, VOICE_SOURCE).await
        } else {
            Ok(None)
        };
        let result = match rejoined {
            Ok(Some(submitted)) => Ok(submitted),
            Ok(None) => {
                submit_message(state, user, conv_id, content, VOICE_SOURCE, turn_lang, true).await
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(submitted) => return Ok(submitted),
            Err(e) if e.code == "reply_in_progress" && attempts < max_attempts => {
                attempts += 1;
                tokio::time::sleep(wait_step).await;
            }
            Err(e) => return Err(SubmitFailure::Failed(e)),
        }
    }
}

/// 已經送到瀏覽器畫面上、卻沒能開始這一輪的發言：存下來，重整後還在，學生可以按「重試」。
/// 存不起來也不影響結束流程；日誌只記錯誤碼，不記內容。
pub(crate) async fn save_unsent(
    state: &AppState,
    user: Uuid,
    conv_id: Uuid,
    text: &str,
    turn_lang: Option<&str>,
) {
    if let Err(e) = save_unsent_message(state, user, conv_id, text, VOICE_SOURCE, turn_lang).await {
        tracing::warn!(code = e.code, "could not save an unsent voice utterance");
    }
}

/// 檢查字數、維護模式，並重試送出一輪學生語音訊息；失敗時（非維護模式）改存為未送出訊息。
pub(crate) async fn submit_voice_turn(
    state: &AppState,
    user: Uuid,
    conv_id: Uuid,
    raw_text: &str,
    rejoin: bool,
    turn_lang: Option<&str>,
) -> Result<Submitted, &'static str> {
    let content = raw_text.trim();
    if !is_valid_turn_text(content) {
        return Err(SUBMIT_FAILED);
    }
    let max_attempts =
        ((state.config.ai_total_timeout.as_millis() as u32) / 25).max(MIN_REPLY_WAIT_ATTEMPTS);
    match submit_retry(
        state,
        user,
        conv_id,
        content,
        rejoin,
        turn_lang,
        max_attempts,
        REPLY_WAIT_STEP,
        true,
    )
    .await
    {
        Ok(submitted) => Ok(submitted),
        Err(SubmitFailure::Maintenance) => Err(SUBMIT_FAILED),
        Err(SubmitFailure::Failed(_)) => {
            save_unsent(state, user, conv_id, content, turn_lang).await;
            Err(SUBMIT_FAILED)
        }
    }
}

/// 啟動文字回覆串流，並將錯誤對應成語音前端可理解的原因碼。
pub(crate) async fn begin_reply_stream(
    state: AppState,
    user: Uuid,
    conversation: Conversation,
    first: Event,
) -> Result<(mpsc::UnboundedReceiver<ReplyText>, Abandoned), &'static str> {
    begin_text_stream(state, user, conversation, first)
        .await
        .map_err(|e| {
            if e.code == CLASSROOM_UNAVAILABLE {
                CLASSROOM_UNAVAILABLE
            } else {
                AI_FAILED
            }
        })
}

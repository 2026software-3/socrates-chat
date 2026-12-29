use std::time::Duration;

use axum::extract::ws::Message as ClientFrame;
use futures_util::SinkExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::{AppState, voice::parse_iso_language};

pub(crate) const REPLY_WAIT_STEP: Duration = Duration::from_millis(25);
/// 瀏覽器每 100 ms 就會上傳一幀音訊（沒說話也送靜音），這麼久沒收到任何訊框就是對方已經不在了
/// （網路切換、休眠、分頁被殺掉而連線沒正常關閉）。不收掉的話，這一場會一直占著「一位學生一場」的名額，
/// 學生重新連線只會收到 409 `voice_session_active`。
pub(crate) const CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(20);
pub(crate) const MIN_REPLY_WAIT_ATTEMPTS: u32 = 400;

// `socrates.turn.failed` 的原因碼：瀏覽器與後台指標（`socrates_voice_turn_failures_total{reason}`）共用。
/// 語音活動偵測（VAD）模型推論出錯。
pub const VAD_FAILED: &str = "vad_failed";
/// 辨識（ASR）失敗：已重試仍失敗，這一句丟掉，會話繼續（`recoverable`）。
pub const ASR_FAILED: &str = "asr_failed";
/// 辨識完成後送出訊息失敗：維護模式、字數不合、同場對話已有進行中的回覆等。
pub const SUBMIT_FAILED: &str = "submit_failed";
/// AI 回覆失敗（已用完重試）。
pub const AI_FAILED: &str = "ai_failed";
/// 語音合成（TTS）失敗。
pub const TTS_FAILED: &str = "tts_failed";

/// 語音回合漏斗的階段（`socrates_voice_turn_funnel_total{stage}`）：每次說話走到哪一關。
/// 失敗的原因另見 `socrates_voice_turn_failures_total{reason}`。
pub mod funnel {
    /// 偵測到開口。
    pub const SPEECH_DETECTED: &str = "speech_detected";
    /// 說話太短（不到最短語音長度），沒有送辨識。
    pub const TOO_SHORT: &str = "too_short";
    /// 送去辨識。
    pub const ASR_REQUESTED: &str = "asr_requested";
    /// 辨識完成但沒有內容（雜音、被幻聽過濾掉）。
    pub const EMPTY_TRANSCRIPT: &str = "empty_transcript";
    /// 辨識出文字。
    pub const TRANSCRIBED: &str = "transcribed";
    /// 文字已存成學生訊息並交給 AI（這句話確實傳到 LLM）。
    pub const DELIVERED: &str = "delivered";
}

pub fn iso_language(lang: &str) -> &'static str {
    parse_iso_language(lang).unwrap_or("zh")
}

pub fn ended_reply(lang: &str) -> &'static str {
    match lang {
        "en" => "Thank you for this discussion. We can wrap up here for now.",
        "es" => "Gracias por esta conversación. Podemos terminar aquí por ahora.",
        _ => "這次的討論到這裡告一段落，謝謝你。",
    }
}

pub fn failed_reply(lang: &str) -> &'static str {
    match lang {
        "en" => "Sorry, I ran into a problem on my end. Let's pause the voice chat here.",
        "es" => "Lo siento, tuve un problema técnico. Vamos a pausar el chat de voz aquí.",
        _ => "抱歉，我這邊出了點問題，語音對話先停在這裡。",
    }
}

pub(crate) struct AbortOnDrop<T>(Option<JoinHandle<T>>);

impl<T> AbortOnDrop<T> {
    pub(crate) fn new(handle: JoinHandle<T>) -> Self {
        Self(Some(handle))
    }

    pub(super) fn disarm(mut self) -> Option<JoinHandle<T>> {
        self.0.take()
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

/// 語音會話的語言。學生開始語音時帶了介面語言，這場語音就用它辨識、合成，
/// 送出的每則訊息也把對話語言換成它；沒帶（舊版前端）就沿用對話目前的語言、不改動。
pub enum SessionLanguage {
    Requested(String),
    Conversation(String),
}

impl SessionLanguage {
    pub(crate) fn code(&self) -> &str {
        match self {
            Self::Requested(l) | Self::Conversation(l) => l,
        }
    }

    pub(crate) fn for_turn(&self) -> Option<&str> {
        match self {
            Self::Requested(l) => Some(l),
            Self::Conversation(_) => None,
        }
    }
}

pub(crate) async fn send_json<S>(tx: &mut S, value: Value) -> Result<(), ()>
where
    S: SinkExt<ClientFrame> + Unpin,
{
    tx.send(ClientFrame::Text(value.to_string().into()))
        .await
        .map_err(|_| ())
}

/// 通知瀏覽器這一輪失敗並計入指標。
pub(crate) async fn send_turn_failed<S>(tx: &mut S, state: &AppState, code: &str)
where
    S: SinkExt<ClientFrame> + Unpin,
{
    state.metrics.record_voice_turn_failure(code);
    let _ = send_json(tx, json!({"type": "socrates.turn.failed", "code": code})).await;
}

/// 通知瀏覽器這一輪失敗，但會話還在、可以直接再說一次（`recoverable: true`），並計入指標。
/// 舊版瀏覽器不認得 `recoverable`，會當成一般失敗而結束語音，行為與以前相同。
pub(crate) async fn send_turn_failed_recoverable<S>(
    tx: &mut S,
    state: &AppState,
    code: &str,
) -> bool
where
    S: SinkExt<ClientFrame> + Unpin,
{
    state.metrics.record_voice_turn_failure(code);
    send_json(
        tx,
        json!({"type": "socrates.turn.failed", "code": code, "recoverable": true}),
    )
    .await
    .is_ok()
}

/// 這一句沒有可用的內容（辨識結果為空），通知瀏覽器回到聆聽並提示再說一次。
pub(crate) async fn send_turn_discarded<S>(tx: &mut S, state: &AppState, reason: &str) -> bool
where
    S: SinkExt<ClientFrame> + Unpin,
{
    state
        .metrics
        .record_voice_turn_stage(funnel::EMPTY_TRANSCRIPT);
    send_json(
        tx,
        json!({"type": "socrates.turn.discarded", "reason": reason}),
    )
    .await
    .is_ok()
}

pub(crate) fn new_id() -> String {
    Uuid::new_v4().simple().to_string()
}

/// 對話最後一則是還沒有回覆的學生訊息（上一輪 AI 失敗、或連線在回覆前中斷）。
/// 查不到就當作沒有：多一次併句嘗試不會壞事，少一次才會被 `unanswered_message` 擋下，
/// 但查詢本身失敗時不該讓會話開不起來。
pub(crate) async fn ends_with_unanswered_student(pool: &PgPool, conv_id: Uuid) -> bool {
    sqlx::query_scalar::<_, String>(
        "SELECT role FROM messages WHERE conversation_id = $1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(conv_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .is_some_and(|role| role == "student")
}

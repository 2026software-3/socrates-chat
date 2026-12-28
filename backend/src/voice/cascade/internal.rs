use std::{
    convert::Infallible,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    AppState,
    chat::{
        Submitted,
        reply::{Abandoned, ReplyText, begin_text_stream},
    },
    error::ApiError,
    voice::{
        nodes::NodeId,
        turn::{SubmitFailure, is_valid_turn_text, submit_retry},
    },
};

use super::sessions::SESSION_PREFIX;

pub const INTERNAL_PREFIX: &str = "/internal/cascade/";
/// 學生打斷時上一則回覆可能還在產生，等它存好才能收下一句。
const REPLY_WAIT_ATTEMPTS: u32 = 50;
const REPLY_WAIT_STEP: Duration = Duration::from_millis(200);
const ENDED_REPLY: &str = "這次的討論到這裡告一段落，謝謝你。";
const FAILED_REPLY: &str = "抱歉，我這邊出了點問題，語音對話先停在這裡。";
const END_OF_REPLY: &str =
    "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";

/// cascade 回呼的內部端點。設了 `INTERNAL_LISTEN_ADDR` 時由獨立的監聽器提供，不在公開 router（S-19）。
pub fn internal_routes() -> Router<AppState> {
    Router::new()
        .route("/internal/cascade/v1/models", get(models))
        .route("/internal/cascade/v1/chat/completions", post(chat))
}

/// 驗證內部端點的 Bearer，回傳這把密鑰屬於哪個節點。環境節點的密鑰比對雜湊（時間與內容無關）；
/// 其他節點每次直接以雜湊查資料庫，所以輪換與停用立即生效，不經過快取（S-19 7.3）。
async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<NodeId, ApiError> {
    let env_secret = state.config.cascade_llm_token.as_deref();
    // 沒有任何節點時行為等同未啟用
    let rejected = || async {
        if env_secret.is_none() && state.voice_nodes.registered(&state.pool).await.is_empty() {
            ApiError::not_found()
        } else {
            ApiError::unauthorized()
        }
    };
    let Some(given) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return Err(rejected().await);
    };
    let digest = Sha256::digest(given.as_bytes());
    if env_secret.is_some_and(|secret| digest == Sha256::digest(secret.as_bytes())) {
        return Ok(NodeId::Env);
    }
    let node: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM voice_nodes WHERE token_hash = $1 AND status <> 'disabled'",
    )
    .bind(digest.as_slice())
    .fetch_optional(&state.pool)
    .await?;
    match node {
        Some(id) => Ok(NodeId::Db(id)),
        None => Err(rejected().await),
    }
}

async fn models(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    authenticate(&state, &headers).await?;
    Ok(
        Json(json!({"object": "list", "data": [{"id": "socrates", "object": "model"}]}))
            .into_response(),
    )
}

#[derive(Deserialize)]
struct ChatBody {
    messages: Vec<ChatMessage>,
}

#[derive(Deserialize)]
struct ChatMessage {
    role: String,
    content: String,
}

fn delta_chunk(text: &str) -> Bytes {
    let chunk = json!({"choices": [{"delta": {"content": text}, "finish_reason": null}]});
    Bytes::from(format!("data: {chunk}\n\n"))
}

fn sse(body: Body) -> Response {
    ([(header::CONTENT_TYPE, "text/event-stream")], body).into_response()
}

fn fixed_reply(text: &'static str) -> Response {
    let chunks = [
        delta_chunk(text),
        Bytes::from_static(END_OF_REPLY.as_bytes()),
    ];
    sse(Body::from_stream(stream::iter(
        chunks.map(Ok::<_, Infallible>),
    )))
}

/// 把回覆文字轉成 OpenAI 串流，失敗時通知瀏覽器；一個字都沒有時改唸固定句子，cascade 才不會
/// 等到逾時。cascade 中途放棄這個串流時（打斷）不會有通知，下一輪保存學生訊息時會發現。
fn streamed_reply(
    text: mpsc::UnboundedReceiver<ReplyText>,
    abandoned: Abandoned,
    state: AppState,
    token: String,
) -> Response {
    let begin = (text, state, token, ReplyWatch::new(abandoned));
    let chunks = stream::unfold(begin, |(mut text, state, token, mut watch)| async move {
        if watch.finished {
            return None;
        }
        loop {
            match text.recv().await {
                Some(ReplyText::Delta(delta)) => {
                    watch.sent_any = true;
                    return Some((delta_chunk(&delta), (text, state, token, watch)));
                }
                Some(ReplyText::Failed(code)) => state.voice_sessions.turn_failed(&token, code),
                None if watch.sent_any => {
                    watch.finished = true;
                    let end = Bytes::from_static(END_OF_REPLY.as_bytes());
                    return Some((end, (text, state, token, watch)));
                }
                None => {
                    watch.sent_any = true;
                    return Some((delta_chunk(FAILED_REPLY), (text, state, token, watch)));
                }
            }
        }
    });
    sse(Body::from_stream(chunks.map(Ok::<_, Infallible>)))
}

/// 回覆串流的進度。串流被丟棄時還沒結束，代表 cascade 放棄了它（打斷或逾時）：留一行診斷日誌，
/// 分辨是一開始就被掐斷，還是說到一半。只記時間與是否已送出內容，不含任何原文。
struct ReplyWatch {
    started: Instant,
    sent_any: bool,
    finished: bool,
    abandoned: Abandoned,
}

impl ReplyWatch {
    fn new(abandoned: Abandoned) -> Self {
        Self {
            started: Instant::now(),
            sent_any: false,
            finished: false,
            abandoned,
        }
    }
}

impl Drop for ReplyWatch {
    fn drop(&mut self) {
        if !self.finished {
            tracing::info!(
                sent_any = self.sent_any,
                elapsed_ms = self.started.elapsed().as_millis() as u64,
                "voice reply stream dropped before it finished"
            );
            // 一個字都沒送出就被放棄：學生不會聽到這次的回覆，不必再等 AI，也別擋住接著說的下一句
            if !self.sent_any {
                self.abandoned.notify_one();
            }
        }
    }
}

async fn chat(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<ChatBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let caller = authenticate(&state, &headers).await?;
    let Json(body) = body.map_err(|_| ApiError::invalid_message())?;
    let token = body
        .messages
        .iter()
        .find(|m| m.role == "system")
        .and_then(|m| m.content.strip_prefix(SESSION_PREFIX))
        .and_then(|rest| rest.split_whitespace().next());
    // cascade 啟動時會試送一次，那時還沒有會話
    let Some(token) = token else {
        return Ok(fixed_reply("好"));
    };
    let token = token.to_string();
    let (user, id) = state
        .voice_sessions
        .lookup(&token)
        .ok_or(ApiError::not_found())?;
    // 一個被入侵的節點不能代操其他節點的場次
    if state.voice_sessions.node_of(&token) != Some(caller) {
        return Err(ApiError::unauthorized());
    }
    let turn = spoken_turn(&state, &token, user, id, &body.messages).await;
    if turn.is_err() {
        state.voice_sessions.turn_failed(&token, None);
    }
    turn
}

async fn spoken_turn(
    state: &AppState,
    token: &str,
    user: Uuid,
    id: Uuid,
    messages: &[ChatMessage],
) -> Result<Response, ApiError> {
    let content = messages
        .iter()
        .rfind(|m| m.role == "user")
        .map(|m| m.content.trim())
        .unwrap_or_default();
    if !is_valid_turn_text(content) {
        return Err(ApiError::invalid_message());
    }
    let user_turns = messages.iter().filter(|m| m.role == "user").count();
    let turn_lock = state
        .voice_sessions
        .turn_lock(token)
        .ok_or(ApiError::not_found())?;
    let _turn = turn_lock.lock().await;
    let fresh = state.voice_sessions.new_speech(token, content, user_turns);
    let joined = fresh != content;
    // 診斷：cascade 把學生這句話送來了（只記回合數與是否併入前一句，不含內容）
    tracing::info!(conversation = %id, user_turns, joined, "voice turn received");
    let submit = |rejoin| {
        submit_retry(
            state,
            user,
            id,
            &fresh,
            rejoin,
            None,
            REPLY_WAIT_ATTEMPTS,
            REPLY_WAIT_STEP,
            false,
        )
    };
    let result = match submit(joined).await {
        // 最後一則是沒有回覆的學生訊息（例如回覆沒產生、瀏覽器逾時後重連，新會話沒有記憶）：
        // 不擋下，接著說的話存成獨立的一則、回合數不變，AI 一次回答兩句
        Err(SubmitFailure::Failed(e)) if e.code == "unanswered_message" && !joined => {
            submit(true).await
        }
        other => other,
    };
    let submitted = result.map_err(|err| match err {
        SubmitFailure::Failed(e) => e,
        SubmitFailure::Maintenance => unreachable!("check_maintenance is false"),
    })?;
    state.voice_sessions.remember(token, content, user_turns);
    match submitted {
        Submitted::Ended(_) => Ok(fixed_reply(ENDED_REPLY)),
        Submitted::Reply {
            conversation,
            first,
        } => {
            let (text, abandoned) =
                begin_text_stream(state.clone(), user, *conversation, first).await?;
            Ok(streamed_reply(
                text,
                abandoned,
                state.clone(),
                token.to_string(),
            ))
        }
    }
}

//! 同一場對話同時間只允許一條回覆串流：開始前在資料庫原子 claim（`generating_since`），
//! 結束時釋放；服務異常中斷造成的殘留 claim 會在逾時上限後視為過期。
use crate::off_topic_runtime::GuardDecision;
use chrono::{DateTime, Utc};
use std::{
    collections::HashMap,
    convert::Infallible,
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    extract::{Path, State},
    response::sse::{Event, KeepAlive, KeepAliveStream, Sse},
    routing::get,
};
use futures_util::{FutureExt, StreamExt, stream::BoxStream};
use serde::Serialize;
use serde_json::json;
use tokio::{
    sync::{Notify, mpsc},
    time::{Instant, timeout_at},
};
use tokio_stream::wrappers::UnboundedReceiverStream;
use uuid::Uuid;

use crate::{
    AppState,
    ai::json_reply::ReplySplitter,
    ai::{
        AiChunk, AiError, AiProvider, AiRequest, ChatRole, ChatTurn, PromptContext, TurnMeta,
        build_system_prompt, closing_instruction, continuation_instruction,
        continuation_instruction_structured, language_instruction, language_retry_instruction,
        rules_version,
    },
    auth::RequireStudent,
    chat::{Conversation, Message, heard_only, load_messages},
    error::ApiError,
    mutex::lock,
    observability::diagnostics::{self, AiActivity, Failure},
};

const CLASSROOM_UNAVAILABLE: &str = "classroom_ai_unavailable";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/conversations/{id}/stream", get(stream))
}

type EventTx = mpsc::UnboundedSender<Event>;

pub(crate) enum ReplyText {
    Delta(String),
    Failed(Option<&'static str>),
}

/// 鎖的順序一律先這裡再 `Live`。
#[derive(Default)]
pub struct LiveReplies(Mutex<HashMap<Uuid, Arc<Mutex<Live>>>>);

struct Live {
    text: String,
    watchers: Vec<EventTx>,
    tap: Option<mpsc::UnboundedSender<ReplyText>>,
    heard: Option<usize>,
    sealed: bool,
    failure: Option<&'static str>,
}

pub(crate) struct LiveReply {
    id: Uuid,
    live: Arc<Mutex<Live>>,
}

impl LiveReply {
    fn delta(&self, text: &str) {
        let mut live = lock(&self.live);
        live.text.push_str(text);
        if let Some(tap) = &live.tap {
            let _ = tap.send(ReplyText::Delta(text.to_string()));
        }
        let ev = delta_event(text);
        live.watchers.retain(|w| w.send(ev.clone()).is_ok());
    }

    fn is_voice(&self) -> bool {
        lock(&self.live).tap.is_some()
    }

    fn fail_with(&self, code: &'static str) {
        lock(&self.live).failure = Some(code);
    }

    fn seal(&self) -> Option<usize> {
        let mut live = lock(&self.live);
        live.sealed = true;
        live.heard.take()
    }
}

impl LiveReplies {
    pub(crate) fn active_count(&self) -> usize {
        lock(&self.0).len()
    }

    /// 這場對話的回覆是否正在產生（可以接上）。
    pub fn is_live(&self, id: Uuid) -> bool {
        lock(&self.0).contains_key(&id)
    }

    fn start(
        &self,
        id: Uuid,
        watcher: EventTx,
        tap: Option<mpsc::UnboundedSender<ReplyText>>,
    ) -> LiveReply {
        let live = Arc::new(Mutex::new(Live {
            text: String::new(),
            watchers: vec![watcher],
            tap,
            heard: None,
            sealed: false,
            failure: None,
        }));
        lock(&self.0).insert(id, live.clone());
        LiveReply { id, live }
    }

    fn finish(&self, reply: LiveReply, last: Event, failed: bool) {
        let mut replies = lock(&self.0);
        if replies
            .get(&reply.id)
            .is_some_and(|l| Arc::ptr_eq(l, &reply.live))
        {
            replies.remove(&reply.id);
        }
        let mut live = lock(&reply.live);
        if let Some(tap) = live.tap.take()
            && failed
        {
            let _ = tap.send(ReplyText::Failed(live.failure));
        }
        for w in live.watchers.drain(..) {
            let _ = w.send(last.clone());
        }
    }

    pub(crate) fn cut(&self, id: Uuid, chars: usize) -> bool {
        let replies = lock(&self.0);
        let Some(live) = replies.get(&id) else {
            return false;
        };
        let mut live = lock(live);
        if live.sealed {
            return false;
        }
        live.heard = Some(chars);
        true
    }

    fn join(&self, id: Uuid) -> Option<mpsc::UnboundedReceiver<Event>> {
        let replies = lock(&self.0);
        let mut live = lock(replies.get(&id)?);
        let (tx, rx) = mpsc::unbounded_channel();
        if !live.text.is_empty() {
            let _ = tx.send(delta_event(&live.text));
        }
        live.watchers.push(tx);
        Some(rx)
    }
}

/// 嘗試取得這場對話的「正在產生回覆」權利；已有進行中的回覆時回傳 `false`。
pub async fn claim_generation(
    state: &AppState,
    id: Uuid,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar(concat!(
        "UPDATE conversations SET generating_since = now()
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
        " RETURNING generating_since",
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .fetch_optional(&state.pool)
    .await
}

pub(crate) async fn release_generation(state: &AppState, id: Uuid, owner: Option<DateTime<Utc>>) {
    if let Err(e) = sqlx::query(
        "UPDATE conversations SET generating_since = NULL WHERE id = $1 AND generating_since = $2",
    )
    .bind(id)
    .bind(owner)
    .execute(&state.pool)
    .await
    {
        tracing::error!(class = %crate::error::db_error_class(&e), "failed to release generation claim");
    }
}

pub(crate) async fn save_heard(state: &AppState, id: Uuid, chars: usize) {
    if let Err(e) = sqlx::query(
        "UPDATE messages SET heard_chars = $2
         WHERE role = 'ai' AND id = (
             SELECT id FROM messages WHERE conversation_id = $1 ORDER BY seq DESC LIMIT 1
         )",
    )
    .bind(id)
    .bind(i32::try_from(chars).unwrap_or(i32::MAX))
    .execute(&state.pool)
    .await
    {
        tracing::error!(class = %crate::error::db_error_class(&e), "failed to save what was heard");
    }
}

pub type EventStream = Sse<KeepAliveStream<BoxStream<'static, Result<Event, Infallible>>>>;

/// 重試：學生訊息已保存但還沒有 AI 回覆時，再開一次串流。
#[utoipa::path(
    get,
    path = "/api/conversations/{id}/stream",
    tag = "conversations",
    summary = "重試或接回 AI 回覆（SSE）",
    description = "最後一則是學生訊息、還沒有 AI 回覆時重新產生；回覆正在產生時接上同一個回覆，第一個 delta 是目前已產生的全部文字。",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 200, description = "text/event-stream：delta {text}* 後接 done 或 error {code}", content_type = "text/event-stream", body = String), (status = 409, description = "classroom_archived / conversation_ended / reply_in_progress（回覆正在其他服務程序產生，無法接上）/ nothing_to_reply", body = crate::error::ErrorBody))
)]
pub(crate) async fn stream(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<EventStream, ApiError> {
    let mut conversation = {
        let mut conn = state.pool.acquire().await?;
        crate::classrooms::writable_conversation(&mut conn, cu.user.id, id).await?
    };
    if conversation.status != "active" {
        return Err(ApiError::conversation_ended());
    }
    conversation.generation_claim = claim_generation(&state, id).await?;
    if conversation.generation_claim.is_none() {
        if let Some(rx) = state.live.join(id) {
            return Ok(event_stream(rx));
        }
        conversation.generation_claim = claim_generation(&state, id).await?;
        if conversation.generation_claim.is_none() {
            return Err(ApiError::reply_in_progress());
        }
    }
    let messages = match load_messages(&state, id).await {
        Ok(m) => m,
        Err(e) => {
            release_generation(&state, id, conversation.generation_claim).await;
            return Err(e);
        }
    };
    if messages.last().is_none_or(|m| m.role != "student") {
        release_generation(&state, id, conversation.generation_claim).await;
        return Err(ApiError::conflict("nothing_to_reply", "沒有待回覆的訊息"));
    }
    Ok(spawn_stream(
        state,
        cu.user.id,
        conversation,
        messages,
        None,
        None,
        None,
    ))
}

/// 學生訊息剛保存、且呼叫端已取得產生權利（`generating_since`）時，開始串流 AI 回覆。
/// `conversation` 須已反映這一輪的回合數與階段；`first` 是串流的第一個事件（保存好的學生訊息）。
/// 載入失敗時釋放 claim 並回傳錯誤。
pub async fn begin_stream(
    state: AppState,
    user: Uuid,
    conversation: Conversation,
    first: Event,
) -> Result<EventStream, ApiError> {
    match load_messages(&state, conversation.id).await {
        Ok(messages) => Ok(spawn_stream(
            state,
            user,
            conversation,
            messages,
            Some(first),
            None,
            None,
        )),
        Err(e) => {
            release_generation(&state, conversation.id, conversation.generation_claim).await;
            Err(e)
        }
    }
}

pub(crate) type Abandoned = Arc<Notify>;

pub(crate) async fn begin_text_stream(
    state: AppState,
    user: Uuid,
    conversation: Conversation,
    first: Event,
) -> Result<(mpsc::UnboundedReceiver<ReplyText>, Abandoned), ApiError> {
    let messages = match load_messages(&state, conversation.id).await {
        Ok(messages) => messages,
        Err(e) => {
            release_generation(&state, conversation.id, conversation.generation_claim).await;
            return Err(e);
        }
    };
    let (tap, text) = mpsc::unbounded_channel();
    let abandoned = Abandoned::default();
    drop(spawn_stream(
        state,
        user,
        conversation,
        messages,
        Some(first),
        Some(tap),
        Some(abandoned.clone()),
    ));
    Ok((text, abandoned))
}

/// 只送出一個事件就結束的串流（例如達回合上限、沒有 AI 回覆時）。
pub fn single_event(first: Event) -> EventStream {
    Sse::new(futures_util::stream::once(async move { Ok(first) }).boxed())
        .keep_alive(KeepAlive::default())
}

fn spawn_stream(
    state: AppState,
    user: Uuid,
    conversation: Conversation,
    messages: Vec<Message>,
    first: Option<Event>,
    tap: Option<mpsc::UnboundedSender<ReplyText>>,
    abandoned: Option<Abandoned>,
) -> EventStream {
    let (tx, rx) = mpsc::unbounded_channel();
    if let Some(first) = first {
        let _ = tx.send(first);
    }
    let id = conversation.id;
    let reply = state.live.start(id, tx, tap);
    tokio::spawn(diagnostics::inherit_request(
        crate::observability::telemetry::in_component_span("background_job", "reply", async move {
            let job_metric = state.metrics.track_background_job("reply");
            let mut failed = true;
            let mut job_outcome = "failed";
            let mut released = false;
            let mut saved_message_id = None;
            let student_message_id = messages
                .last()
                .filter(|message| message.role == "student")
                .map(|message| message.id);
            let detection = AssertUnwindSafe(async {
                match student_message_id {
                    Some(message_id) => {
                        crate::off_topic_runtime::check_current_message(
                            &state,
                            id,
                            message_id,
                            conversation.generation_claim,
                        )
                        .await
                    }
                    None => GuardDecision::Allow,
                }
            })
            .catch_unwind();

            let detection_result = match &abandoned {
                Some(abandoned) => tokio::select! {
                    biased;

                    () = abandoned.notified() => None,
                    result = detection => Some(result),
                },
                None => Some(detection.await),
            };

            let last = if detection_result.is_none() {
                job_outcome = "abandoned";
                event("error", json!({"code": "abandoned"}))
            } else if matches!(&detection_result, Some(Err(_))) {
                job_outcome = "panicked";

                tracing::error!(
                    conversation_id = %id,
                    "off-topic detection task panicked"
                );

                event("error", json!({"code": "internal"}))
            } else if matches!(&detection_result, Some(Ok(GuardDecision::Stale))) {
                job_outcome = "failed";
                event("error", json!({"code": "conflict"}))
            } else if matches!(&detection_result, Some(Ok(GuardDecision::Block))) {
                let text = off_topic_warning(&conversation.language);

                let claim = if reply.is_voice() {
                    GenerationClaim::ReleaseAfterHeardSaved
                } else {
                    GenerationClaim::ReleaseWithReply
                };

                let saved = match student_message_id {
                    Some(message_id) => {
                        save_off_topic_reply(&state, &conversation, message_id, text, claim).await
                    }
                    None => Ok(None),
                };

                match saved {
                    Ok(Some(saved)) => {
                        reply.delta(text);

                        failed = false;
                        job_outcome = "ok";
                        released = saved.released;
                        saved_message_id = Some(saved.message_id);

                        event(
                            "done",
                            json!({
                                "message_id": saved.message_id,
                                "question_type": null,
                                "stage": saved.stage,
                                "suggest_end": false,
                                "ended": false,
                            }),
                        )
                    }

                    Ok(None) => event("error", json!({"code": "conflict"})),

                    Err(e) => {
                        tracing::error!(
                            class = %crate::error::db_error_class(&e),
                            "failed to save off-topic warning"
                        );

                        event("error", json!({"code": "internal"}))
                    }
                }
            } else {
                match state.charge_ai(user) {
                    Err(_) => event("error", json!({"code": crate::ai::usage::EXCEEDED_CODE})),
                    Ok(slot) => {
                        let run = AssertUnwindSafe(generate(
                            &state,
                            user,
                            &conversation,
                            messages,
                            &reply,
                        ))
                        .catch_unwind();
                        let result = match &abandoned {
                            Some(abandoned) => tokio::select! {
                                result = run => Some(result),
                                () = abandoned.notified() => None,
                            },
                            None => Some(run.await),
                        };
                        match result {
                            Some(Ok(Ok(done))) => {
                                failed = false;
                                job_outcome = "ok";
                                released = done.released;
                                saved_message_id = Some(done.message_id);
                                done.event
                            }
                            // 沒有得到回覆：不扣額度，AI 當機時的重試不該把學生鎖在外面
                            Some(Ok(Err(error))) => {
                                state.refund_ai(user, slot);
                                error
                            }
                            Some(Err(_)) => {
                                state.refund_ai(user, slot);
                                job_outcome = "panicked";
                                tracing::error!(conversation_id = %id, "reply generation task panicked");
                                event("error", json!({"code": "internal"}))
                            }
                            None => {
                                state.refund_ai(user, slot);
                                job_outcome = "abandoned";
                                event("error", json!({"code": "abandoned"}))
                            }
                        }
                    }
                }
            };
            if let (Some(chars), Some(message_id)) = (reply.seal(), saved_message_id)
                && let Err(e) = sqlx::query(
                    "UPDATE messages SET heard_chars = $2 WHERE id = $1 AND role = 'ai'",
                )
                .bind(message_id)
                .bind(i32::try_from(chars).unwrap_or(i32::MAX))
                .execute(&state.pool)
                .await
            {
                tracing::error!(
                    class = %crate::error::db_error_class(&e),
                    "failed to save what was heard"
                );
            }
            if !released {
                release_generation(&state, id, conversation.generation_claim).await;
            }
            state.live.finish(reply, last, failed);
            job_metric.finish(job_outcome);
        }),
    ));
    event_stream(rx)
}

fn event_stream(rx: mpsc::UnboundedReceiver<Event>) -> EventStream {
    Sse::new(UnboundedReceiverStream::new(rx).map(Ok).boxed()).keep_alive(KeepAlive::default())
}

pub fn event(name: &str, data: serde_json::Value) -> Event {
    Event::default().event(name).data(data.to_string())
}

fn delta_event(text: &str) -> Event {
    #[derive(Serialize)]
    struct Delta<'a> {
        text: &'a str,
    }
    Event::default()
        .event("delta")
        .json_data(Delta { text })
        .expect("a string always serializes")
}
fn off_topic_warning(language: &str) -> &'static str {
    match language {
        "en" => {
            "Your response appears to be off-topic. Please return to the original question and try again."
        }
        "es" => {
            "Tu respuesta parece desviarse del tema. Por favor, vuelve a la pregunta original e inténtalo de nuevo."
        }
        _ => "你的回答似乎偏離了目前的討論主題，請回到原本的問題並重新回答。",
    }
}
struct Done {
    message_id: Uuid,
    event: Event,
    released: bool,
}
async fn generate(
    state: &AppState,
    user: Uuid,
    conv: &Conversation,
    mut messages: Vec<Message>,
    reply: &LiveReply,
) -> Result<Done, Event> {
    let excluded = crate::off_topic_runtime::excluded_message_ids(&state.pool, conv.id)
        .await
        .map_err(|_| {
            tracing::warn!("off-topic history filtering failed");
            event("error", json!({"code": "internal"}))
        })?;

    let excluded: std::collections::HashSet<Uuid> = excluded.into_iter().collect();

    messages.retain(|message| !excluded.contains(&message.id));
    let effective_turn = crate::off_topic_runtime::effective_turn_count(&state.pool, conv.id)
        .await
        .map_err(|_| {
            tracing::warn!("effective turn count lookup failed");
            event("error", json!({"code": "internal"}))
        })?;
    let dimension_context = if conv.dimension_rules {
        Some(
            dimension_context(&state.pool, conv.id)
                .await
                .map_err(|_| event("error", json!({"code":"internal"})))?,
        )
    } else {
        None
    };
    let activity = AiActivity::new("chat_reply", Some(user), conv.classroom_id).statuses(200, 200);
    let route = match state
        .ai_for_conversation(conv.classroom_id, Some(conv.id))
        .await
    {
        Ok(route) => route,
        Err(error) => {
            activity.record_unreached(state, &error);
            reply.fail_with(CLASSROOM_UNAVAILABLE);
            return Err(event("error", json!({"code": CLASSROOM_UNAVAILABLE})));
        }
    };
    // 維度對話且供應商能用 JSON schema 強制格式時，回覆是一個 JSON 物件，不靠提示詞要求模型寫分隔標記
    // （staging 實測約四分之一的回覆漏寫，那一回合就記不到題型與提問維度）。其餘情況沿用分隔標記格式。
    let mut structured = conv.dimension_rules && route.ai.supports_structured_chat();
    // 下面組請求時會移走 `messages`，所以先算：上一則 AI 回覆或學生這一則是另一種語言時，模型容易跟著回覆
    let settings = state.config.language_guard;
    let foreign = |m: &Message| {
        crate::ai::lang_check::foreign_share(&conv.language, &m.content)
            .exceeds(settings.max_foreign_share)
    };
    let risky = messages
        .last()
        .filter(|m| m.role == "student")
        .is_some_and(foreign)
        || messages
            .iter()
            .rev()
            .find(|m| m.role == "ai")
            .is_some_and(foreign);
    let vague_note = conv.dimension_rules.then_some(()).and_then(|()| {
        let student = messages.last().filter(|m| m.role == "student")?;
        // 第 1 回合沒有上一則 AI 訊息，含糊或附和的回答仍要附提醒（只是沒有上一個問題可以引）
        let previous = messages
            .iter()
            .rev()
            .find(|m| m.role == "ai")
            .map_or("", |m| m.content.as_str());
        crate::chat::dimension_dialogue::vague_reply_note(
            &conv.language,
            &student.content,
            previous,
        )
    });
    let history: Vec<ChatTurn> = messages
        .into_iter()
        .map(|m| ChatTurn {
            role: ChatRole::from_db_role(&m.role),
            content: m.content,
        })
        .collect();
    // 供應商拒絕 schema 時要能退回分隔標記格式，所以請求依格式各組一次
    let build_request = |structured: bool| -> AiRequest {
        let turn_note = dimension_context
            .as_ref()
            .and_then(|(dimensions, covered, _)| {
                let reminders: Vec<String> = [
                    crate::chat::dimension_dialogue::turn_note_for(
                        &conv.language,
                        dimensions,
                        covered,
                        conv.converge_ready,
                        structured,
                    ),
                    vague_note.clone(),
                ]
                .into_iter()
                .flatten()
                .collect();
                (!reminders.is_empty()).then(|| {
                    (
                        crate::chat::dimension_dialogue::new_note_tag(),
                        reminders.join("\n"),
                    )
                })
            });
        let mut req = AiRequest {
            system: if let Some((dimensions, covered, asked)) = &dimension_context {
                crate::chat::dimension_dialogue::prompt_for(
                    conv,
                    dimensions,
                    covered,
                    asked,
                    turn_note.as_ref().map(|(tag, _)| tag.as_str()),
                    structured,
                )
            } else {
                build_system_prompt(&PromptContext {
                    title: &conv.title,
                    guiding_questions: &conv.guiding_questions,
                    stage: conv.stage,
                    turn: effective_turn,
                    wrap_up_turn: state.config.wrap_up_turn,
                    language: &conv.language,
                })
            },
            messages: history.clone(),
        };
        // 歷史裡一長串追問會蓋過系統提示，所以收尾指令也放在模型最後讀到的地方；只在請求裡，不寫進紀錄
        if !conv.dimension_rules
            && effective_turn >= state.config.wrap_up_turn as i32
            && let Some(last) = req.messages.last_mut()
        {
            last.content.push_str("\n\n");
            last.content.push_str(closing_instruction(&conv.language));
        }
        if let Some((tag, reminder)) = &turn_note
            && let Some(last) = req.messages.last_mut()
        {
            last.content.push_str("\n\n");
            last.content
                .push_str(&crate::chat::dimension_dialogue::wrap_note(tag, reminder));
        }
        if risky && let Some(last) = req.messages.last_mut() {
            last.content.push_str("\n\n");
            last.content.push_str(language_instruction(&conv.language));
        }
        req
    };
    let mut req = build_request(structured);
    let guard = Guard {
        language: &conv.language,
        settings,
    };

    let mut outcome = None;
    let mut classroom_unavailable = false;
    let mut retry = 0;
    while retry < 2 {
        let started = Instant::now();
        let (result, trace) = crate::observability::telemetry::in_component_span(
            "ai",
            "chat_reply",
            diagnostics::traced(attempt(
                route.ai.as_ref(),
                state,
                reply,
                &req,
                guard,
                conv.dimension_rules,
                structured,
            )),
        )
        .await;
        activity.record(
            state,
            Some(&route.model),
            retry,
            started.into_std(),
            result.as_ref().err().map(|(error, _)| error),
            &trace,
        );
        match result {
            Ok(r) => {
                outcome = Some(r);
                break;
            }
            Err((error, _)) if error.class == Failure::ClassroomUnavailable => {
                classroom_unavailable = true;
                break;
            }
            // 供應商（或這個模型）不接受或不照 JSON schema：還沒送出任何內容，改用分隔標記格式再試，不算一次重試
            Err((error, false)) if structured && schema_rejected(&error) => {
                tracing::warn!(
                    http_status = ?error.http_status,
                    schema_ignored = error.is_schema_ignored(),
                    "provider rejected the structured reply schema; falling back to the delimited format"
                );
                structured = false;
                req = build_request(false);
            }
            Err((_, true)) => break,
            Err(_) => retry += 1,
        }
    }
    let Some((text, meta)) = outcome else {
        if classroom_unavailable {
            reply.fail_with(CLASSROOM_UNAVAILABLE);
            return Err(event("error", json!({"code": CLASSROOM_UNAVAILABLE})));
        }
        return Err(event("error", json!({"code": "ai_unavailable"})));
    };

    let claim = if reply.is_voice() {
        GenerationClaim::ReleaseAfterHeardSaved
    } else {
        GenerationClaim::ReleaseWithReply
    };
    match save_reply(state, conv, &text, &meta, claim, structured).await {
        Ok(Some(saved)) => Ok(Done {
            message_id: saved.message_id,
            event: event(
                "done",
                json!({
                    "message_id": saved.message_id,
                    "question_type": meta.question_type,
                    "stage": saved.stage,
                    "suggest_end": saved.suggest_end,
                    "ended": saved.ended,
                }),
            ),
            released: saved.released,
        }),
        Ok(None) => Err(event("error", json!({"code": "conflict"}))),
        Err(e) => {
            tracing::error!(class = %crate::error::db_error_class(&e), "failed to save AI reply");
            Err(event("error", json!({"code": "internal"})))
        }
    }
}

#[derive(Clone, Copy)]
struct Guard<'a> {
    language: &'a str,
    settings: crate::ai::lang_check::GuardSettings,
}

/// 供應商不接受 JSON schema：請求本身被拒絕，或收下了卻沒照格式回。
/// 其他 4xx 是金鑰、額度或限流，不是格式問題。
fn schema_rejected(error: &AiError) -> bool {
    matches!(error.http_status, Some(400 | 422)) || error.is_schema_ignored()
}

fn continuation_request(
    req: &AiRequest,
    sent: &str,
    language: &str,
    structured: bool,
) -> AiRequest {
    let mut next = req.clone();
    if sent.trim().is_empty() {
        if let Some(last) = next.messages.last_mut() {
            last.content.push_str("\n\n");
            last.content.push_str(language_retry_instruction(language));
        }
    } else {
        next.messages.push(ChatTurn {
            role: ChatRole::Assistant,
            content: sent.to_string(),
        });
        next.messages.push(ChatTurn {
            role: ChatRole::User,
            content: if structured {
                continuation_instruction_structured(language)
            } else {
                continuation_instruction(language)
            }
            .to_string(),
        });
    }
    next
}

fn emit(reply: &LiveReply, sent: &mut String, emitted: &mut bool, piece: &str) {
    if !piece.is_empty() {
        *emitted = true;
        sent.push_str(piece);
        reply.delta(piece);
    }
}

/// 一次 AI 呼叫。失敗時回傳「是否已經送出內容給學生」，決定能不能自動重試。
/// 語言檢驗攔下時從已送出的地方接續；接續共用同一個完整回覆期限，不會延長一則回覆的總時間。
async fn attempt(
    ai: &dyn AiProvider,
    state: &AppState,
    reply: &LiveReply,
    req: &AiRequest,
    guard: Guard<'_>,
    scrub: bool,
    structured: bool,
) -> Result<(String, TurnMeta), (AiError, bool)> {
    let start = Instant::now();
    let total_deadline = start + state.config.ai_total_timeout;
    let mut monitor = crate::ai::lang_check::Monitor::new(guard.language, guard.settings);
    let mut request = req.clone();
    let mut sent = String::new();
    let mut emitted = false;
    let mut continuations = 0u32;
    loop {
        let first_token_deadline =
            (Instant::now() + state.config.ai_first_token_timeout).min(total_deadline);
        let opened = timeout_at(first_token_deadline, async {
            if structured {
                ai.stream_chat_structured(
                    request.clone(),
                    crate::chat::dimension_dialogue::reply_schema(),
                )
                .await
            } else {
                ai.stream_chat(request.clone()).await
            }
        })
        .await;
        let mut stream = match opened {
            Ok(Ok(s)) => s,
            Ok(Err(error)) => return Err((error, emitted)),
            Err(_) => return Err((AiError::classified(Failure::Timeout), emitted)),
        };
        let mut got_chunk = false;
        let mut got_text = false;
        let mut splitter = ReplySplitter::new(structured);
        // 維度規則的對話：拿掉給學生看的文字裡的內部代號與「（關鍵詞：…）」標註（只在這裡，存檔與串流一致）
        let mut filter = scrub.then(crate::chat::dimension_dialogue::ReplyFilter::default);
        let mut rejected = None;
        loop {
            let limit = if got_chunk {
                total_deadline
            } else {
                first_token_deadline
            };
            match timeout_at(limit, stream.next()).await {
                Err(_) => return Err((AiError::classified(Failure::Timeout), emitted)),
                Ok(Some(Err(error))) => return Err((error, emitted)),
                Ok(None) => break,
                Ok(Some(Ok(AiChunk::ReasoningStarted))) => got_chunk = true,
                Ok(Some(Ok(AiChunk::Text(chunk)))) => {
                    got_chunk = true;
                    got_text |= !chunk.is_empty();
                    let mut out = splitter.push(&chunk);
                    if let Some(filter) = filter.as_mut() {
                        out = filter.push(&out);
                    }
                    if out.is_empty() {
                        continue;
                    }
                    let pushed = monitor.push(&out);
                    emit(reply, &mut sent, &mut emitted, &pushed.passed);
                    if pushed.rejected.is_some() {
                        rejected = pushed.rejected;
                        break;
                    }
                }
            }
        }
        if rejected.is_none() {
            let delimited = splitter.has_meta();
            let (mut rest, meta_raw) = splitter.finish();
            if let Some(mut filter) = filter {
                rest = filter.push(&rest);
                rest.push_str(&filter.finish());
            }
            let pushed = monitor.push(&rest);
            emit(reply, &mut sent, &mut emitted, &pushed.passed);
            let tail = match pushed.rejected {
                Some(r) => Err(r),
                None => {
                    let last = monitor.finish();
                    last.rejected.map_or(Ok(last.passed), Err)
                }
            };
            match tail {
                Ok(tail) => {
                    emit(reply, &mut sent, &mut emitted, &tail);
                    if monitor.gave_up() {
                        tracing::warn!(
                            language = guard.language,
                            continuations,
                            "AI reply kept switching language; passed through after the retry limit"
                        );
                    }
                    if sent.trim().is_empty() {
                        // 結構化模式下收到了文字卻解不出回覆：供應商沒照 schema 回，不是模型沒產出
                        let error = if structured && got_text {
                            AiError::schema_ignored()
                        } else {
                            AiError::invalid_output()
                        };
                        return Err((error, emitted));
                    }
                    let text = sent.trim().to_string();
                    let meta =
                        crate::ai::parse_turn_meta(delimited, &meta_raw, text.chars().count());
                    return Ok((text, meta));
                }
                Err(r) => rejected = Some(r),
            }
        }
        // 丟掉串流就會關閉上游連線，不再等它或花 token
        drop(stream);
        let Some(r) = rejected else {
            unreachable!("only the language monitor rejects a reply");
        };
        continuations += 1;
        tracing::warn!(
            language = guard.language,
            foreign_share = r.share.ratio(),
            continuation = continuations,
            sent_chars = sent.chars().count(),
            "AI reply switched language; continuing from what was sent"
        );
        request = continuation_request(req, &sent, guard.language, structured);
        monitor.begin_continuation(&sent);
    }
}

struct Saved {
    message_id: Uuid,
    stage: i16,
    suggest_end: bool,
    ended: bool,
    released: bool,
}

/// 何時請學生考慮按「結束討論」：
/// - 對話已達 AI 可以收尾的條件（收斂；維度對話還要六維都覆蓋），只是模型這回合還沒收尾；
/// - 或 AI 已經道別（標 `wrap_up`、不以問號結尾），對話卻因條件未達而沒有結束，例如學生要求提早結束。
///   學生隨時可主動結束（S-03.3），這時不給結束按鈕，畫面就卡在 AI 道別之後（staging 2026-12-08 敷衍 C）。
///
/// 維度對話只看收斂時，第 3、4 回合就跳出提示，AI 卻還要再問十回合的維度（同日認真組）。
pub(crate) fn suggest_end(
    converge_ready: bool,
    coverage_ready: bool,
    last_ai: Option<(&str, Option<&str>)>,
) -> bool {
    let farewell = last_ai.is_some_and(|(text, question_type)| {
        question_type == Some("wrap_up") && !ends_with_question(text)
    });
    (converge_ready && coverage_ready) || farewell
}

/// 題目維度、已覆蓋維度、上一則 AI 回覆問過的維度，以及這場對話裡 AI 問過的所有維度。AI 回覆一律算問過，
/// 不看語音聽了多少：前端文字已完整顯示，學生看得到問題，被打斷不該讓他的回答作廢（否則覆蓋永遠補不上，AI 會反覆重問）。
/// 覆蓋看「問過的所有維度」：維度問過、學生當下談別的、幾回合後才回答，仍是一輪追問與回應（S-03.3）；
/// 只看上一則時，學生晚一步的回答不算，AI 會一直繞回同一個問題（staging 2026-12-08 認真 B 第 6、7、12 回合）。
const DIMENSION_STATE_SQL: &str = "SELECT t.dimensions, c.covered_dimensions,
        COALESCE((SELECT question_dimensions FROM messages
                  WHERE conversation_id=c.id AND role='ai'
AND rules_version IS DISTINCT FROM 'off-topic-guard-v1'
ORDER BY seq DESC LIMIT 1), '{}'),
        COALESCE((SELECT array_agg(DISTINCT d) FROM messages m, unnest(m.question_dimensions) d
                  WHERE m.conversation_id=c.id AND m.role='ai'), '{}')
     FROM conversations c LEFT JOIN topics t ON t.id=c.topic_id WHERE c.id=$1";

type DimensionState = (
    Option<serde_json::Value>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
);

async fn dimension_context(
    pool: &sqlx::PgPool,
    id: Uuid,
) -> Result<(serde_json::Value, Vec<String>, Vec<String>), sqlx::Error> {
    let (dimensions, covered, asked, _): DimensionState = sqlx::query_as(DIMENSION_STATE_SQL)
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok((
        dimensions.unwrap_or(serde_json::Value::Null),
        covered,
        asked,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GenerationClaim {
    ReleaseWithReply,
    ReleaseAfterHeardSaved,
}

async fn dimension_coverage(
    tx: &mut sqlx::PgConnection,
    conv: &Conversation,
    meta: &TurnMeta,
) -> Result<(Vec<String>, bool), sqlx::Error> {
    if !conv.dimension_rules {
        return Ok((Vec::new(), true));
    }
    // Same row lock as stage/closing, so a retry or concurrent request cannot overwrite progress.
    let (dimensions, previous, _, ever_asked): DimensionState = sqlx::query_as(DIMENSION_STATE_SQL)
        .bind(conv.id)
        .fetch_one(&mut *tx)
        .await?;
    let covered = meta.dimensions.covered(&previous, &ever_asked);
    let complete = coverage_complete(dimensions.as_ref(), &covered);
    Ok((covered, complete))
}

/// 題目沒有維度時免除覆蓋要求（S-03.3）。
fn coverage_complete(dimensions: Option<&serde_json::Value>, covered: &[String]) -> bool {
    dimensions.is_none()
        || crate::chat::dimension_dialogue::IDS
            .iter()
            .all(|id| covered.iter().any(|c| c == id))
}

/// 對話目前是否該顯示「可以結束了」：給重新載入的詳情用，判斷與 SSE `done` 的 `suggest_end` 相同。
pub(crate) async fn current_suggest_end(
    pool: &sqlx::PgPool,
    conv: &Conversation,
    last: Option<&Message>,
) -> Result<bool, sqlx::Error> {
    let coverage_ready = if conv.dimension_rules {
        let (dimensions, covered, _, _): DimensionState = sqlx::query_as(DIMENSION_STATE_SQL)
            .bind(conv.id)
            .fetch_one(pool)
            .await?;
        coverage_complete(dimensions.as_ref(), &covered)
    } else {
        true
    };
    let last_ai = last
        .filter(|m| m.role == "ai")
        .map(|m| (m.content.as_str(), m.question_type.as_deref()));
    Ok(suggest_end(conv.converge_ready, coverage_ready, last_ai))
}

/// 回覆是否以問號結尾（全形或半形；結尾可再跟引號、括號與空白）。
pub(crate) fn ends_with_question(text: &str) -> bool {
    text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | '」' | '』' | ')' | '）' | '”' | '’')
    })
    .ends_with(['?', '？'])
}
async fn save_off_topic_reply(
    state: &AppState,
    conv: &Conversation,
    student_message_id: Uuid,
    text: &str,
    claim: GenerationClaim,
) -> Result<Option<Saved>, sqlx::Error> {
    let mut tx = state.pool.begin().await?;

    let (status, stage, owner): (String, i16, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT status, stage, generating_since
         FROM conversations
         WHERE id = $1
         FOR UPDATE",
    )
    .bind(conv.id)
    .fetch_one(&mut *tx)
    .await?;

    if status != "active" || owner.is_none() || owner != conv.generation_claim {
        return Ok(None);
    }

    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1
            FROM conversations c
            JOIN off_topic_detections d
              ON d.conversation_id = c.id
            WHERE c.id = $1
              AND c.generating_since IS NOT NULL
              AND d.message_id = $2
              AND d.context_version = c.context_version
              AND d.turn_number = c.turn_count
              AND d.status = 'off_topic'
              AND d.message_id = (
                  SELECT m.id
                  FROM messages m
                  WHERE m.conversation_id = c.id
                  ORDER BY m.seq DESC
                  LIMIT 1
              )
        )",
    )
    .bind(conv.id)
    .bind(student_message_id)
    .fetch_one(&mut *tx)
    .await?;

    if !valid {
        return Ok(None);
    }
    let release = claim == GenerationClaim::ReleaseWithReply;

    let message_id: Option<Uuid> = sqlx::query_scalar(concat!(
        "WITH m AS (
            INSERT INTO messages (
                conversation_id,
                role,
                content,
                rules_version
            )
            SELECT $1, 'ai', $2, 'off-topic-guard-v1'
            WHERE (
                SELECT role FROM messages
                WHERE conversation_id = $1 AND ",
        heard_only!(),
        " ORDER BY seq DESC LIMIT 1
            ) = 'student'
            RETURNING id
        ), c AS (
            UPDATE conversations
            SET generating_since =
                CASE WHEN $3 THEN NULL ELSE generating_since END
            WHERE id = $1
              AND EXISTS (SELECT 1 FROM m)
        )
        SELECT id FROM m",
    ))
    .bind(conv.id)
    .bind(text)
    .bind(release)
    .fetch_optional(&mut *tx)
    .await?;

    let Some(message_id) = message_id else {
        return Ok(None);
    };

    tx.commit().await?;

    Ok(Some(Saved {
        message_id,
        stage,
        suggest_end: false,
        ended: false,
        released: release,
    }))
}
async fn save_reply(
    state: &AppState,
    conv: &Conversation,
    text: &str,
    meta: &TurnMeta,
    claim: GenerationClaim,
    structured: bool,
) -> Result<Option<Saved>, sqlx::Error> {
    let mut tx = state.pool.begin().await?;
    let (status, stage, ready, owner): (String, i16, bool, Option<DateTime<Utc>>) = sqlx::query_as(
        "SELECT status, stage, converge_ready, generating_since FROM conversations WHERE id = $1 FOR UPDATE",
    )
    .bind(conv.id)
    .fetch_one(&mut *tx)
    .await?;
    if status != "active" || owner.is_none() || owner != conv.generation_claim {
        return Ok(None);
    }
    let effective_turn = crate::off_topic_runtime::effective_turn_count(&mut *tx, conv.id).await?;
    let new_stage = if meta.advance && stage < 3 {
        stage + 1
    } else {
        stage
    };
    let converge_ready = ready || (stage == 3 && meta.advance);
    let (covered, coverage_ready) = dimension_coverage(&mut tx, conv, meta).await?;
    // 收尾是結束語，不是問句：模型把仍以問號結尾的訊息標成 `wrap_up` 時不結束對話（staging d05d6e43）。
    let closing = meta.question_type.as_deref() == Some("wrap_up")
        && !ends_with_question(text)
        && coverage_ready
        && (converge_ready
            || (!conv.dimension_rules && effective_turn >= state.config.wrap_up_turn as i32));
    let release = claim == GenerationClaim::ReleaseWithReply && !closing;
    // 對話列已在上面鎖住，這個語句的快照在拿到鎖之後，與另開語句檢查相同。
    let saved: Option<(Uuid,)> = sqlx::query_as(concat!(
        "WITH m AS (
             INSERT INTO messages (conversation_id, role, content, rules_version, question_type,
                                   advance_reason, question_dimensions)
             SELECT $1, 'ai', $2, $3, $4, $5, $9
             WHERE (SELECT role FROM messages WHERE conversation_id = $1 AND ",
        heard_only!(),
        "       ORDER BY seq DESC LIMIT 1) = 'student'
             RETURNING id
         ), c AS (
             UPDATE conversations SET stage = $6, converge_ready = $7,
                    covered_dimensions = CASE WHEN dimension_rules THEN $10 ELSE covered_dimensions END,
                    generating_since = CASE WHEN $8 THEN NULL ELSE generating_since END
             WHERE id = $1 AND EXISTS (SELECT 1 FROM m)
         )
         SELECT id FROM m",
    ))
    .bind(conv.id)
    .bind(text)
    .bind(if conv.dimension_rules { crate::chat::dimension_dialogue::version(structured) } else { rules_version(&conv.language) })
    .bind(&meta.question_type)
    .bind(&meta.reason)
    .bind(new_stage)
    .bind(converge_ready)
    .bind(release)
    .bind(meta.dimensions.question())
    .bind(covered)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((message_id,)) = saved else {
        return Ok(None);
    };
    let writable = match conv.classroom_id {
        Some(room) if closing => crate::classrooms::ensure_writable(&mut *tx, room)
            .await
            .is_ok(),
        _ => true,
    };
    let ended = if closing && writable {
        sqlx::query("UPDATE conversations SET generating_since = NULL WHERE id = $1")
            .bind(conv.id)
            .execute(&mut *tx)
            .await?;
        crate::summary::end_conversation(&mut tx, conv.id, state.config.generation_stale_secs())
            .await?
    } else {
        false
    };
    tx.commit().await?;
    if ended {
        crate::summary::spawn_generation(state.clone(), conv.id, 1);
    }
    Ok(Some(Saved {
        message_id,
        stage: new_stage,
        suggest_end: suggest_end(
            converge_ready,
            coverage_ready,
            Some((text, meta.question_type.as_deref())),
        ),
        ended,
        released: release,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::error::TryRecvError;
    #[test]
    fn off_topic_warning_supports_all_languages() {
        assert_eq!(
            off_topic_warning("zh-TW"),
            "你的回答似乎偏離了目前的討論主題，請回到原本的問題並重新回答。"
        );

        assert_eq!(
            off_topic_warning("en"),
            "Your response appears to be off-topic. Please return to the original question and try again."
        );

        assert_eq!(
            off_topic_warning("es"),
            "Tu respuesta parece desviarse del tema. Por favor, vuelve a la pregunta original e inténtalo de nuevo."
        );
    }
    #[test]
    fn a_reply_ending_in_a_question_mark_is_not_a_closing() {
        for question in [
            "你還有什麼想補充的嗎？",
            "Anything to add?",
            "你覺得呢？\n",
            "你怎麼看「這個立場」？」",
            "（你同意嗎？）",
            "She asked: \"really?\"",
        ] {
            assert!(ends_with_question(question), "{question}");
        }
        for closing in [
            "謝謝你的思考，討論到此結束。",
            "Thank you; we are done.",
            "你問「為什麼？」，我們整理了答案，到此結束。",
            "",
        ] {
            assert!(!ends_with_question(closing), "{closing}");
        }
    }

    #[test]
    fn the_end_suggestion_waits_for_coverage_and_follows_a_farewell() {
        let question = Some(("那如果只是潤飾呢？", Some("perspective")));
        // 收斂但六維還沒問完：AI 還要繼續問，不催學生結束
        assert!(!suggest_end(true, false, question));
        assert!(suggest_end(true, true, question));
        assert!(!suggest_end(false, true, question));
        // AI 已道別但條件未達、對話沒結束：要給學生結束按鈕
        let farewell = Some(("是的，對話就先到這裡，謝謝你。", Some("wrap_up")));
        assert!(suggest_end(false, false, farewell));
        // 標 wrap_up 卻仍在提問，不算道別
        assert!(!suggest_end(
            false,
            false,
            Some(("你還有什麼想補充的嗎？", Some("wrap_up")))
        ));
        assert!(!suggest_end(false, false, None));
    }

    #[test]
    fn a_replaced_reply_finishes_only_itself() {
        let replies = LiveReplies::default();
        let id = Uuid::new_v4();
        let (old_tx, mut old_rx) = mpsc::unbounded_channel();
        let (new_tx, mut new_rx) = mpsc::unbounded_channel();
        let old = replies.start(id, old_tx, None);
        let new = replies.start(id, new_tx, None);

        replies.finish(old, event("error", json!({"code": "ai_unavailable"})), true);
        assert!(old_rx.try_recv().is_ok());
        assert_eq!(old_rx.try_recv().unwrap_err(), TryRecvError::Disconnected);
        assert!(replies.is_live(id));
        assert_eq!(new_rx.try_recv().unwrap_err(), TryRecvError::Empty);

        new.delta("嗨");
        assert!(new_rx.try_recv().is_ok());
        let mut joined = replies.join(id).expect("the new reply is still joinable");
        assert!(joined.try_recv().is_ok());
        replies.finish(new, event("done", json!({})), false);
        assert!(!replies.is_live(id));
        assert!(new_rx.try_recv().is_ok());
        assert!(joined.try_recv().is_ok());
    }
}

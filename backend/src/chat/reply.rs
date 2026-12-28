//! 同一場對話同時間只允許一條回覆串流：開始前在資料庫原子 claim（`generating_since`），
//! 結束時釋放；服務異常中斷造成的殘留 claim 會在逾時上限後視為過期。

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
        AiChunk, AiError, AiProvider, AiRequest, ChatRole, ChatTurn, MetaSplitter, PromptContext,
        TurnMeta, build_system_prompt, closing_instruction, continuation_instruction,
        continuation_instruction_structured, language_instruction, language_retry_instruction,
        rules_version,
    },
    auth::RequireStudent,
    chat::{Conversation, Message, heard_only, load_ai_history},
    error::ApiError,
    mutex::lock,
    observability::diagnostics::{self, AiActivity, Failure},
};

use crate::exploration_store::repair::control::{self, Decision};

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
pub async fn claim_generation(state: &AppState, id: Uuid) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(concat!(
        "UPDATE conversations SET generating_since = now()
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .execute(&state.pool)
    .await?;
    Ok(r.rows_affected() > 0)
}

pub(crate) async fn release_generation(state: &AppState, id: Uuid) {
    if let Err(e) = sqlx::query("UPDATE conversations SET generating_since = NULL WHERE id = $1")
        .bind(id)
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
    let conversation = {
        let mut conn = state.pool.acquire().await?;
        crate::classrooms::writable_conversation(&mut conn, cu.user.id, id).await?
    };
    if conversation.status != "active" {
        return Err(ApiError::conversation_ended());
    }
    if !claim_generation(&state, id).await? {
        if let Some(rx) = state.live.join(id) {
            return Ok(event_stream(rx));
        }
        if !claim_generation(&state, id).await? {
            return Err(ApiError::reply_in_progress());
        }
    }
    let messages = match load_ai_history(&state, id).await {
        Ok(m) => m,
        Err(e) => {
            release_generation(&state, id).await;
            return Err(e);
        }
    };
    if messages.last().is_none_or(|m| m.role != "student") {
        release_generation(&state, id).await;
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
    match load_ai_history(&state, conversation.id).await {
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
            release_generation(&state, conversation.id).await;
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
    let messages = match load_ai_history(&state, conversation.id).await {
        Ok(messages) => messages,
        Err(e) => {
            release_generation(&state, conversation.id).await;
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
            let last = match state.charge_ai(user) {
                Err(_) => event("error", json!({"code": crate::ai::usage::EXCEEDED_CODE})),
                Ok(slot) => {
                    let run =
                        AssertUnwindSafe(generate(&state, user, &conversation, messages, &reply))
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
            };
            if let Some(chars) = reply.seal() {
                save_heard(&state, id, chars).await;
            }
            if !released {
                release_generation(&state, id).await;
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

struct Done {
    event: Event,
    released: bool,
}

async fn generate(
    state: &AppState,
    user: Uuid,
    conv: &Conversation,
    messages: Vec<Message>,
    reply: &LiveReply,
) -> Result<Done, Event> {
    let exploration = crate::exploration_store::context(&state.pool, conv.id)
        .await
        .map_err(|_| event("error", json!({"code":"internal"})))?;
    let local = exploration
        .as_ref()
        .is_some_and(|c| c.registry.local_autonomy);
    let repair_mode =
        crate::exploration_store::repair::mode(&state.pool, conv.id, exploration.as_ref())
            .await
            .map_err(|_| event("error", json!({"code":"internal"})))?;
    let exploration_structured = exploration
        .as_ref()
        .and_then(|c| c.registry.strategy.as_ref())
        .is_some_and(|s| s.policy.structured_output);
    if local && !state.config.exploration_dynamic_available() {
        return Err(event("error", json!({"code":"local_experiment_disabled"})));
    }
    let decision = if !matches!(
        repair_mode,
        crate::exploration_store::repair::Mode::Original
    ) {
        control::decide(
            messages
                .iter()
                .map(|m| (m.role.as_str(), m.content.as_str())),
        )
    } else {
        Decision::Continue
    };
    if let Some(text) = decision.reply(&conv.language) {
        let meta = TurnMeta {
            exploration: None,
            question_type: Some("wrap_up".into()),
            advance: false,
            reason: None,
            dimensions: Default::default(),
            off_topic: false,
        };
        // No model call, even if scoring or the repair worker is unavailable.
        return persist_generated(
            state,
            conv,
            reply,
            text,
            &meta,
            false,
            exploration.as_ref(),
            decision,
            true,
        )
        .await;
    }
    if crate::off_topic::blocks_reply(state, user, conv, &messages).await {
        let student = messages.last().map(|m| m.id);
        let text = crate::off_topic::warning(&conv.language);
        return reply_off_topic(state, conv, student, text, reply).await;
    }
    let activity = AiActivity::new("chat_reply", Some(user), conv.classroom_id).statuses(200, 200);
    let dim_fut = async {
        if conv.dimension_rules && !local {
            dimension_context(&state.pool, conv.id).await.map(Some)
        } else {
            Ok(None)
        }
    };
    let route_fut = state.ai_for_conversation(conv.classroom_id, Some(conv.id));
    let (dim_res, route_res) = tokio::join!(dim_fut, route_fut);
    let dimension_context = dim_res.map_err(|_| event("error", json!({"code":"internal"})))?;
    let route = match route_res {
        Ok(route) => route,
        Err(error) => {
            activity.record_unreached(state, &error);
            reply.fail_with(CLASSROOM_UNAVAILABLE);
            return Err(event("error", json!({"code": CLASSROOM_UNAVAILABLE})));
        }
    };
    // 維度對話且供應商能用 JSON schema 強制格式時，回覆是一個 JSON 物件，不靠提示詞要求模型寫分隔標記
    // （staging 實測約四分之一的回覆漏寫，那一回合就記不到題型與提問維度）。其餘情況沿用分隔標記格式。
    // 動態維度對話也一樣：回覆是 `reply` 排第一的 JSON 物件，邊收邊顯示（策略模式另有自己的緩衝結構化輸出，不在此列）。
    let mut structured = route.ai.supports_structured_chat()
        && if exploration.is_some() {
            local && !exploration_structured
        } else {
            conv.dimension_rules
        };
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
    let vague_note = (conv.dimension_rules && !local)
        .then_some(())
        .and_then(|()| {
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
    let student_message = messages.last().map(|m| m.id);
    let history: Vec<ChatTurn> = messages
        .into_iter()
        .map(|m| ChatTurn {
            role: ChatRole::from_db_role(&m.role),
            content: m.content,
        })
        .collect();
    // 同一場對話每回合用同一個標籤：系統提示不變，供應商才能快取提示與歷史
    let note_tag = crate::chat::dimension_dialogue::note_tag(conv.id, &history);
    // 供應商拒絕 schema 時要能退回分隔標記格式，所以請求依格式各組一次
    let build_request = |structured: bool| -> AiRequest {
        let turn_note = dimension_context
            .as_ref()
            .map(|(dimensions, covered, asked)| {
                [
                    Some(crate::chat::dimension_dialogue::turn_state(
                        conv, covered, asked,
                    )),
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
                .collect::<Vec<String>>()
                .join("\n")
            });
        let mut req = AiRequest {
            system: if let Some((dimensions, _, _)) = &dimension_context {
                crate::chat::dimension_dialogue::prompt_for(conv, dimensions, &note_tag, structured)
            } else {
                build_system_prompt(&PromptContext {
                    title: &conv.title,
                    guiding_questions: &conv.guiding_questions,
                    stage: conv.stage,
                    turn: conv.turn_count,
                    wrap_up_turn: state.config.wrap_up_turn,
                    language: &conv.language,
                })
            },
            messages: history.clone(),
        };
        // 歷史裡一長串追問會蓋過系統提示，所以收尾指令也放在模型最後讀到的地方；只在請求裡，不寫進紀錄
        if !local
            && !conv.dimension_rules
            && conv.turn_count >= state.config.wrap_up_turn as i32
            && let Some(last) = req.messages.last_mut()
        {
            last.content.push_str("\n\n");
            last.content.push_str(closing_instruction(&conv.language));
        }
        if let Some(note) = &turn_note
            && let Some(last) = req.messages.last_mut()
        {
            last.content.push_str("\n\n");
            last.content
                .push_str(&crate::chat::dimension_dialogue::wrap_note(&note_tag, note));
        }
        if risky
            && !local
            && let Some(last) = req.messages.last_mut()
        {
            last.content.push_str("\n\n");
            last.content.push_str(language_instruction(&conv.language));
        }
        if let Some(context) = &exploration {
            if local {
                let mut parts = crate::exploration_store::local_prompt_parts(
                    context,
                    &conv.title,
                    &conv.language,
                );
                repair_mode.adjust(&mut parts, context, &conv.title, &conv.language);
                req.system = parts.system;
                if let Some(guard) = crate::exploration_store::loop_guard(context) {
                    req.system.push_str(&guard);
                }
                if let Some(aspect) = crate::exploration_store::aspect_guard(context) {
                    req.system.push_str(&aspect);
                }
                if let Some(closing) = crate::exploration_store::closing_guard(context) {
                    req.system.push_str(&closing);
                }
                // v2 以前的提示建立的對話照原文字
                if crate::exploration_store::has_turn_state(context)
                    && let Some(note) = crate::chat::opening::note(conv.id, &conv.guiding_questions)
                {
                    req.system.push_str(&note);
                }
                if structured {
                    req.system = crate::exploration_store::structured_transport(&req.system);
                }
                if let Some(turn_state) = &parts.turn_state {
                    // AI 還沒回覆過：學生這一則是在回答開場白
                    let first_answer = !conv.guiding_questions.is_empty()
                        && !history.iter().any(|m| m.role == ChatRole::Assistant);
                    let managed = !matches!(
                        repair_mode,
                        crate::exploration_store::repair::Mode::Original
                    );
                    let asked = managed
                        .then(|| crate::exploration_socratic::asked_before(ai_replies(&history)))
                        .flatten();
                    let turn_state = if let Some(asked) = asked {
                        format!("{turn_state}\n\n{asked}")
                    } else if first_answer {
                        let reminder =
                            crate::exploration_socratic::first_answer_reminder(&context.prompts);
                        format!("{turn_state}\n\n{reminder}")
                    } else {
                        turn_state.clone()
                    };
                    let turn_state = if managed {
                        let opening = crate::chat::opening::pick(conv.id, &conv.guiding_questions);
                        let topic =
                            crate::exploration_socratic::topic_reminder(&conv.title, opening);
                        format!("{turn_state}\n\n{topic}")
                    } else {
                        turn_state
                    };
                    crate::exploration_store::attach_turn_state(&mut req, &turn_state, &note_tag);
                }
            } else {
                req.system
                    .push_str(&crate::exploration_store::prompt(context, &conv.language));
            }
            if context.registry.strategy.is_some() {
                if crate::exploration_strategy::bounds_history(&context.prompt_version) {
                    crate::exploration_strategy::bound_messages(&mut req.messages);
                }
                if !exploration_structured && !structured {
                    crate::exploration_strategy::append_protocol_note(&mut req, &note_tag);
                }
            }
        }
        req
    };
    let mut req = build_request(structured);
    let guard = Guard {
        language: &conv.language,
        settings,
    };

    let mut measurements = Vec::new();
    let mut outcome = None;
    let mut classroom_unavailable = false;
    let mut retry = 0;
    while retry < 2 {
        let started = Instant::now();
        let (result, trace) = crate::observability::telemetry::in_component_span(
            "ai",
            "chat_reply",
            diagnostics::traced_usage(
                async {
                    if exploration.is_some() && !structured {
                        attempt_exploration(
                            route.ai.as_ref(),
                            state,
                            reply,
                            &req,
                            exploration_structured,
                        )
                        .await
                    } else {
                        attempt(
                            route.ai.as_ref(),
                            state,
                            reply,
                            &req,
                            guard,
                            conv.dimension_rules && !local,
                            structured.then(|| {
                                if local {
                                    repair_mode.reply_schema(exploration.as_ref())
                                } else {
                                    crate::chat::dimension_dialogue::reply_schema()
                                }
                            }),
                        )
                        .await
                    }
                },
                local,
            ),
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
        if local {
            measurements.push(crate::exploration_debug::measurement(
                "chat_reply",
                retry,
                started.elapsed().as_secs_f64() * 1000.,
                &trace,
                result.is_ok(),
            ));
            if exploration
                .as_ref()
                .is_some_and(|c| c.registry.strategy.is_some())
                && let Some(m) = measurements.last_mut()
            {
                m["prompt_window"] = json!({"messages":req.messages.len(),
                    "message_characters":req.messages.iter().map(|m|m.content.chars().count()).sum::<usize>(),
                    "system_characters":req.system.chars().count(),"semantic_analysis":"shared_chat_call"});
                m["structured_output"] = json!(exploration_structured);
                m["streamed_structured"] = json!(structured);
                if exploration_structured {
                    m["structured_schema_version"] = json!(crate::exploration_structured::VERSION);
                    m["response_delivery"] = json!("buffered_after_shape_validation");
                    m["schema_characters"] = json!(
                        crate::exploration_structured::schema()
                            .to_string()
                            .chars()
                            .count()
                    );
                    m["prompt_window"]["scope"] =
                        json!("context_before_structured_transport_wrapper");
                }
            }
        }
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
            Err((error, false)) if structured && error.rejects_schema() => {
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
    if local && let Some(context) = &exploration {
        crate::exploration_debug::record_calls(
            state,
            conv.id,
            context.student_id,
            "chat_reply",
            &measurements,
        )
        .await;
    }
    let Some((text, meta)) = outcome else {
        if classroom_unavailable {
            reply.fail_with(CLASSROOM_UNAVAILABLE);
            return Err(event("error", json!({"code": CLASSROOM_UNAVAILABLE})));
        }
        return Err(event("error", json!({"code": "ai_unavailable"})));
    };

    if meta.off_topic {
        let last_question = crate::exploration_socratic::last_question(ai_replies(&history))
            .or_else(|| crate::chat::opening::pick(conv.id, &conv.guiding_questions));
        // 查不到時當成第一次；只影響用哪一句話
        let again: Option<bool> = sqlx::query_scalar(
            "SELECT rules_version = $2 FROM messages WHERE conversation_id = $1 AND role = 'ai'
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(conv.id)
        .bind(crate::off_topic::warning_version!())
        .fetch_optional(&state.pool)
        .await
        .ok()
        .flatten()
        .flatten();
        let text = crate::off_topic::back_to(&conv.language, last_question, again.unwrap_or(false));
        return reply_off_topic(state, conv, student_message, &text, reply).await;
    }

    persist_generated(
        state,
        conv,
        reply,
        &text,
        &meta,
        structured,
        exploration.as_ref(),
        decision,
        false,
    )
    .await
}

// Deterministic control replies are saved before display, just like the fixed
// off-topic warning. Ordinary model output has already streamed.
#[expect(
    clippy::too_many_arguments,
    reason = "保存回覆需要這一回合的完整資料，兩個呼叫端都在本檔"
)]
async fn persist_generated(
    state: &AppState,
    conv: &Conversation,
    reply: &LiveReply,
    text: &str,
    meta: &TurnMeta,
    structured: bool,
    exploration: Option<&crate::exploration_store::Context>,
    decision: Decision,
    show_after_save: bool,
) -> Result<Done, Event> {
    let claim = if reply.is_voice() {
        GenerationClaim::ReleaseAfterHeardSaved
    } else {
        GenerationClaim::ReleaseWithReply
    };
    match save_reply(
        state,
        conv,
        text,
        meta,
        claim,
        structured,
        exploration,
        decision,
    )
    .await
    {
        Ok(Some(saved)) => {
            if show_after_save {
                reply.delta(text);
            }
            Ok(Done {
                event: event(
                    "done",
                    json!({
                        "message_id": saved.message_id,
                        "question_type": saved.question_type,
                        "stage": saved.stage,
                        "suggest_end": saved.suggest_end,
                        "ended": saved.ended,
                    }),
                ),
                released: saved.released,
            })
        }
        Ok(None) => Err(event("error", json!({"code": "conflict"}))),
        Err(e) => {
            tracing::error!(class = %crate::error::db_error_class(&e), "failed to save AI reply");
            Err(event("error", json!({"code": "internal"})))
        }
    }
}

fn ai_replies(history: &[ChatTurn]) -> impl DoubleEndedIterator<Item = &str> {
    history
        .iter()
        .filter(|m| m.role == ChatRole::Assistant)
        .map(|m| m.content.as_str())
}

/// 判定離題：回固定提示，不顯示也不使用教學 LLM 的回覆。先存再顯示，存不成就不讓學生看到。
async fn reply_off_topic(
    state: &AppState,
    conv: &Conversation,
    student: Option<Uuid>,
    text: &str,
    reply: &LiveReply,
) -> Result<Done, Event> {
    let release = !reply.is_voice();
    let message_id = match save_off_topic_reply(state, conv.id, student, text, release).await {
        Ok(Some(id)) => id,
        Ok(None) => return Err(event("error", json!({"code": "conflict"}))),
        Err(e) => {
            tracing::error!(class = %crate::error::db_error_class(&e), "failed to save off-topic reply");
            return Err(event("error", json!({"code": "internal"})));
        }
    };
    reply.delta(text);
    // 提示不改變收斂狀態：之前已可以結束的對話，結束按鈕要留著
    let suggest_end = current_suggest_end(&state.pool, conv, None)
        .await
        .unwrap_or(false);
    Ok(Done {
        event: event(
            "done",
            json!({
                "message_id": message_id,
                "question_type": null,
                "stage": conv.stage,
                "suggest_end": suggest_end,
                "ended": false,
            }),
        ),
        released: release,
    })
}

/// 存固定提示並退回這一回合：回合數恢復成這次未回覆的第一則學生訊息送出之前。
/// 對話已結束，或判斷的訊息已不是最後一則時不寫入，回傳 `None`。
async fn save_off_topic_reply(
    state: &AppState,
    id: Uuid,
    student: Option<Uuid>,
    text: &str,
    release: bool,
) -> Result<Option<Uuid>, sqlx::Error> {
    let mut tx = state.pool.begin().await?;
    let active: Option<bool> =
        sqlx::query_scalar("SELECT status = 'active' FROM conversations WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let last: Option<Uuid> = sqlx::query_scalar(concat!(
        "SELECT id FROM messages WHERE conversation_id = $1 AND ",
        heard_only!(),
        " ORDER BY seq DESC LIMIT 1",
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if active != Some(true) || last.is_none() || last != student {
        return Ok(None);
    }
    sqlx::query(
        "UPDATE conversations c
         SET turn_count = GREATEST(0, COALESCE((
                 SELECT min(m.rewind_turn_count) FROM messages m
                 WHERE m.conversation_id = c.id AND m.role = 'student'
                   AND m.seq > COALESCE((SELECT max(a.seq) FROM messages a
                                         WHERE a.conversation_id = c.id AND a.role = 'ai'), 0)
             ), c.turn_count) - 1),
             generating_since = CASE WHEN $2 THEN NULL ELSE generating_since END
         WHERE id = $1",
    )
    .bind(id)
    .bind(release)
    .execute(&mut *tx)
    .await?;
    let message = sqlx::query_scalar(
        "INSERT INTO messages (conversation_id, role, content, rules_version)
         VALUES ($1, 'ai', $2, $3) RETURNING id",
    )
    .bind(id)
    .bind(text)
    .bind(crate::off_topic::warning_version!())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(message))
}

#[derive(Clone, Copy)]
struct Guard<'a> {
    language: &'a str,
    settings: crate::ai::lang_check::GuardSettings,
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
async fn attempt_exploration(
    ai: &dyn AiProvider,
    state: &AppState,
    reply: &LiveReply,
    req: &AiRequest,
    structured: bool,
) -> Result<(String, TurnMeta), (AiError, bool)> {
    if structured {
        // Local experiment: one buffered structured completion, under the total
        // response deadline. No JSON or unvalidated reply is streamed to students.
        let completion = tokio::time::timeout(
            state.config.ai_total_timeout,
            ai.complete_json(crate::exploration_structured::request(req)),
        )
        .await
        .map_err(|_| (AiError::classified(Failure::Timeout), false))?
        .map_err(|e| (e, false))?;
        let (text, meta) =
            crate::exploration_structured::decode(&completion.content).map_err(|e| (e, false))?;
        reply.delta(&text);
        return Ok((text, meta));
    }
    let start = Instant::now();
    // 建立連線與等待第一個片段共用同一個首 token 期限（S-03.5）
    let first_token_deadline = start + state.config.ai_first_token_timeout;
    let total_deadline = start + state.config.ai_total_timeout;

    let mut stream = match timeout_at(first_token_deadline, ai.stream_chat(req.clone())).await {
        Ok(Ok(s)) => s,
        Ok(Err(error)) => return Err((error, false)),
        Err(_) => return Err((AiError::classified(Failure::Timeout), false)),
    };
    let mut got_chunk = false;
    let mut emitted = false;
    let mut splitter = MetaSplitter::default();
    let mut text = String::new();
    loop {
        let limit = if got_chunk {
            total_deadline
        } else {
            first_token_deadline.min(total_deadline)
        };
        let failure = match timeout_at(limit, stream.next()).await {
            Err(_) => AiError::classified(Failure::Timeout),
            Ok(Some(Err(error))) => error,
            Ok(None) => break,
            Ok(Some(Ok(AiChunk::ReasoningStarted))) => {
                got_chunk = true;
                continue;
            }
            Ok(Some(Ok(AiChunk::Text(chunk)))) => {
                // 空片段（模型開始推理）也算首個 token，但沒有文字可送
                got_chunk = true;
                let out = splitter.push(&chunk);
                if !out.is_empty() {
                    emitted = true;
                    text.push_str(&out);
                    reply.delta(&out);
                }
                continue;
            }
        };
        // 分隔標記已出現：回覆已完整，缺的只有 META，照常保存（同 `attempt`）
        if splitter.has_meta() {
            tracing::warn!(
                class = ?failure.class,
                "AI reply was complete; its metadata failed, keeping the reply"
            );
            break;
        }
        return Err((failure, emitted));
    }
    let delimited = splitter.has_meta();
    let (rest, meta_raw) = splitter.finish();
    if !rest.is_empty() {
        emitted = true;
        text.push_str(&rest);
        reply.delta(&rest);
    }
    if text.trim().is_empty() {
        return Err((AiError::invalid_output(), emitted));
    }
    let text = text.trim().to_string();
    let meta = crate::ai::parse_turn_meta(delimited, &meta_raw, text.chars().count());
    Ok((text, meta))
}

async fn attempt(
    ai: &dyn AiProvider,
    state: &AppState,
    reply: &LiveReply,
    req: &AiRequest,
    guard: Guard<'_>,
    scrub: bool,
    schema: Option<crate::ai::ReplySchema>,
) -> Result<(String, TurnMeta), (AiError, bool)> {
    let structured = schema.is_some();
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
            if let Some(schema) = &schema {
                ai.stream_chat_structured(request.clone(), schema.clone())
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
            let failure = match timeout_at(limit, stream.next()).await {
                Err(_) => AiError::classified(Failure::Timeout),
                Ok(Some(Err(error))) => error,
                Ok(None) => break,
                Ok(Some(Ok(AiChunk::ReasoningStarted))) => {
                    got_chunk = true;
                    continue;
                }
                Ok(Some(Ok(AiChunk::Text(chunk)))) => {
                    got_chunk = true;
                    got_text |= !chunk.is_empty();
                    let mut out = splitter.push(&chunk);
                    // 判斷在回覆之前就到了：不必等回覆寫完，學生也不會看到
                    if sent.is_empty() && splitter.off_topic() {
                        let mut meta = crate::ai::parse_turn_meta(true, "{}", 0);
                        meta.off_topic = true;
                        return Ok((String::new(), meta));
                    }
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
                    continue;
                }
            };
            // 回覆已完整送出，之後產生 META（例如探索 JSON）時逾時或斷線：學生已讀到整段回覆，
            // 照常保存，只讓 META 缺漏（解析失敗的處理同一般的壞 META）。staging 2026-12-10。
            if splitter.reply_complete() {
                tracing::warn!(
                    class = ?failure.class,
                    "AI reply was complete; its metadata failed, keeping the reply"
                );
                break;
            }
            return Err((failure, emitted));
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
    /// 存下的題型；學生要求結束、AI 沒再提問的動態回合一律是 `wrap_up`（見 `farewell_to_stop`）
    question_type: Option<String>,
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
const DIMENSION_STATE_SQL: &str = concat!(
    "SELECT t.dimensions, c.covered_dimensions,
        COALESCE((SELECT question_dimensions FROM messages
                  WHERE conversation_id=c.id AND role='ai' AND rules_version IS DISTINCT FROM '",
    crate::off_topic::warning_version!(),
    "' ORDER BY seq DESC LIMIT 1), '{}'),
        COALESCE((SELECT array_agg(DISTINCT d) FROM messages m, unnest(m.question_dimensions) d
                  WHERE m.conversation_id=c.id AND m.role='ai'), '{}')
     FROM conversations c LEFT JOIN topics t ON t.id=c.topic_id WHERE c.id=$1",
);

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
    let last_ai = last
        .filter(|m| m.role == "ai")
        .map(|m| (m.content.as_str(), m.question_type.as_deref()));
    // 先檢查不需查詢資料庫的捷徑：AI 已道別直接為 true，尚未達到收斂條件則必為 false
    if suggest_end(false, false, last_ai) {
        return Ok(true);
    }
    if !conv.converge_ready {
        return Ok(false);
    }
    let coverage_ready = if conv.dimension_rules {
        // 詳情頁只需要題目維度與已覆蓋維度，不必掃描 messages 做 unnest 聚合
        let (dimensions, covered): (Option<serde_json::Value>, Vec<String>) = sqlx::query_as(
            "SELECT t.dimensions, c.covered_dimensions
               FROM conversations c LEFT JOIN topics t ON t.id = c.topic_id
              WHERE c.id = $1",
        )
        .bind(conv.id)
        .fetch_one(pool)
        .await?;
        coverage_complete(dimensions.as_ref(), &covered)
    } else {
        true
    };
    Ok(suggest_end(conv.converge_ready, coverage_ready, last_ai))
}

/// 動態維度的這回合是否是對「學生要求結束」的道別：分析標學生 `engagement: end`，而 AI 回覆沒有以問號結尾。
/// 只決定是否給結束按鈕，不結束對話，所以分析即使之後被伺服器拒收也照用。
fn farewell_to_stop(exploration: Option<&serde_json::Value>, text: &str) -> bool {
    exploration
        .and_then(|e| e.get("engagement"))
        .and_then(serde_json::Value::as_str)
        == Some("end")
        && !ends_with_question(text)
}

/// 回覆是否以問號結尾（全形或半形；結尾可再跟引號、括號與空白）。
pub(crate) fn ends_with_question(text: &str) -> bool {
    text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | '」' | '』' | ')' | '）' | '”' | '’')
    })
    .ends_with(['?', '？'])
}

#[expect(clippy::too_many_arguments, reason = "保存回覆需要這一回合的完整資料")]
async fn save_reply(
    state: &AppState,
    conv: &Conversation,
    text: &str,
    meta: &TurnMeta,
    claim: GenerationClaim,
    structured: bool,
    exploration: Option<&crate::exploration_store::Context>,
    decision: Decision,
) -> Result<Option<Saved>, sqlx::Error> {
    let mut tx = state.pool.begin().await?;
    let (status, stage, ready): (String, i16, bool) = sqlx::query_as(
        "SELECT status, stage, converge_ready FROM conversations WHERE id = $1 FOR UPDATE",
    )
    .bind(conv.id)
    .fetch_one(&mut *tx)
    .await?;
    if status != "active" {
        return Ok(None);
    }
    let new_stage = if meta.advance && stage < 3 {
        stage + 1
    } else {
        stage
    };
    let local = exploration.is_some_and(|c| c.registry.local_autonomy);
    // 學生明確要求結束整個討論、AI 這回合沒有再提問：這則回覆就是道別，記成 wrap_up，畫面才會給結束按鈕
    // （2026-12-08 規則，2026-12-11 需求方決定動態維度也維持請學生按「結束討論」、不自動結束）。
    // staging 2026-12-09～10 學生要求結束的 21 個動態回合裡，9 個 AI 道別卻沒標 wrap_up，學生看不到按鈕。
    let question_type = if decision.reply(&conv.language).is_some()
        || (local && farewell_to_stop(meta.exploration.as_ref(), text))
    {
        Some("wrap_up".to_owned())
    } else {
        meta.question_type.clone()
    };
    let field = |key: &str| {
        meta.exploration
            .as_ref()
            .and_then(|v| v.get(key))
            .and_then(serde_json::Value::as_str)
    };
    let audit = decision.audit(
        field("engagement"),
        field("wrapup_intent"),
        question_type.as_deref() == Some("wrap_up"),
        ends_with_question(text),
    );
    let managed_dialogue = decision != Decision::Continue;
    let control_only = audit.is_some_and(control::unscored);
    let mut converge_ready = !local && (ready || (stage == 3 && meta.advance));
    let (covered, coverage_ready) = if local {
        (Vec::new(), true)
    } else {
        dimension_coverage(&mut tx, conv, meta).await?
    };
    let mut closing = !local
        && meta.question_type.as_deref() == Some("wrap_up")
        && !ends_with_question(text)
        && coverage_ready
        && (converge_ready
            || (!conv.dimension_rules && conv.turn_count >= state.config.wrap_up_turn as i32));
    let mut release = claim == GenerationClaim::ReleaseWithReply && !closing;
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
    .bind(if let Some(context) = exploration.filter(|c| c.registry.local_autonomy) {
        let mut version = crate::exploration_store::local_rule_version(&context.registry).to_owned();
        // 結構化串流的回覆記下傳輸方式，日後比較兩種格式時分得出來
        if structured {
            version = format!("{version}+{}", crate::exploration_structured::STREAM_SCHEMA_NAME);
        }
        // 提示有沒有帶開場白也記下來
        if crate::exploration_store::has_turn_state(context) && !conv.guiding_questions.is_empty() {
            version = format!("{version}+{}", crate::chat::opening::VERSION);
        }
        // 測試環境用外部提示詞檔案時，記下這則回覆實際用的內容
        if !context.prompts.is_built_in() {
            version = format!("{version}+prompts-{}", context.prompts.version());
        }
        version
    } else if conv.dimension_rules { crate::chat::dimension_dialogue::version(structured).to_owned() } else { rules_version(&conv.language).to_owned() })
    .bind(&question_type)
    .bind(audit.or_else(|| meta.reason.as_deref().filter(|r| !control::reserved(r))))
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
    if let Some(context) = exploration {
        let applied = crate::exploration_store::save(
            &mut tx,
            conv.id,
            message_id,
            context,
            if control_only {
                None
            } else {
                meta.exploration.as_ref()
            },
            text,
        )
        .await?;
        if local {
            // The server's freshly evaluated scores decide, not legacy sticky readiness
            // or the model's question_type/closing flag. Never end a rejected/replayed turn.
            closing = !managed_dialogue
                && applied.as_ref().is_some_and(|r| {
                    r.candidate == crate::argument_registry::Candidate::WrappingUp
                });
            converge_ready = !managed_dialogue
                && applied
                    .as_ref()
                    .is_some_and(|r| r.candidate != crate::argument_registry::Candidate::Exploring);
            release = release && !closing;
            sqlx::query("UPDATE conversations SET converge_ready=$2 WHERE id=$1")
                .bind(conv.id)
                .bind(converge_ready)
                .execute(&mut *tx)
                .await?;
        }
    }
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
    if local && let Some(context) = exploration {
        sqlx::query("UPDATE exploration_evaluations SET debug=jsonb_set(debug,'{actual_ended}',$3::jsonb) WHERE conversation_id=$1 AND student_message_id=$2 AND debug IS NOT NULL")
            .bind(conv.id).bind(context.student_id).bind(json!(ended)).execute(&mut *tx).await?;
    }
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
            Some((text, question_type.as_deref())),
        ),
        question_type,
        ended,
        released: release,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::error::TryRecvError;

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

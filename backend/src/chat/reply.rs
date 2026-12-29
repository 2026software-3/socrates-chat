//! 同一場對話同時間只允許一條回覆串流：開始前在資料庫原子 claim（`generating_since`），
//! 結束時釋放；服務異常中斷造成的殘留 claim 會在逾時上限後視為過期。

mod live;
mod persistence;
mod stream;

use std::panic::AssertUnwindSafe;

use axum::{
    Router,
    extract::{Path, State},
    response::sse::Event,
    routing::get,
};
use futures_util::FutureExt;
use serde_json::json;
use tokio::{sync::mpsc, time::Instant};
use uuid::Uuid;

use crate::{
    AppState,
    ai::{
        AiRequest, ChatRole, ChatTurn, PromptContext, TurnMeta, build_system_prompt,
        closing_instruction, json_reply::Subject, language_instruction,
    },
    auth::RequireStudent,
    chat::{Conversation, Message, load_ai_history},
    error::ApiError,
    exploration_store::repair::{
        self,
        control::{self, Decision},
        guidance,
    },
    observability::diagnostics::{self, AiActivity, AiSnapshot, Failure},
};

pub(crate) use live::Abandoned;
pub use live::{EventStream, LiveReplies, event, single_event};
#[doc(hidden)]
pub use live::{LiveReply, ReplyText};
pub use persistence::claim_generation;
pub(crate) use persistence::{current_suggest_end, release_generation, save_heard};

use live::event_stream;
use persistence::{GenerationClaim, dimension_context, save_off_topic_reply, save_reply};
use stream::{Guard, attempt, attempt_exploration_buffered, log_attempt_failure};

const CLASSROOM_UNAVAILABLE: &str = "classroom_ai_unavailable";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/conversations/{id}/stream", get(stream))
}

async fn load_history_or_release(state: &AppState, id: Uuid) -> Result<Vec<Message>, ApiError> {
    match load_ai_history(state, id).await {
        Ok(messages) => Ok(messages),
        Err(e) => {
            release_generation(state, id).await;
            Err(e)
        }
    }
}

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
    let messages = load_history_or_release(&state, id).await?;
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
    let messages = load_history_or_release(&state, conversation.id).await?;
    Ok(spawn_stream(
        state,
        user,
        conversation,
        messages,
        Some(first),
        None,
        None,
    ))
}

pub(crate) async fn begin_text_stream(
    state: AppState,
    user: Uuid,
    conversation: Conversation,
    first: Event,
) -> Result<(mpsc::UnboundedReceiver<ReplyText>, Abandoned), ApiError> {
    let messages = load_history_or_release(&state, conversation.id).await?;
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
                        // 沒有得到回覆：不扣額度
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

struct Done {
    event: Event,
    released: bool,
}

/// 上一則 AI 回覆或學生這一則是另一種語言時，模型容易跟著切換語言。
fn is_risky_language(
    conv: &Conversation,
    messages: &[Message],
    settings: crate::ai::lang_check::GuardSettings,
) -> bool {
    let foreign = |m: &Message| {
        crate::ai::lang_check::foreign_share(&conv.language, &m.content)
            .exceeds(settings.max_foreign_share)
    };
    messages
        .last()
        .filter(|m| m.role == "student")
        .is_some_and(foreign)
        || messages
            .iter()
            .rev()
            .find(|m| m.role == "ai")
            .is_some_and(foreign)
}

fn compute_vague_note(conv: &Conversation, local: bool, messages: &[Message]) -> Option<String> {
    if !conv.dimension_rules || local {
        return None;
    }
    let student = messages.last().filter(|m| m.role == "student")?;
    // 第 1 回合沒有上一則 AI 訊息，含糊或附和的回答仍要附提醒（只是沒有上一個問題可以引）
    let previous = messages
        .iter()
        .rev()
        .find(|m| m.role == "ai")
        .map_or("", |m| m.content.as_str());
    crate::chat::dimension_dialogue::vague_reply_note(&conv.language, &student.content, previous)
}

struct RequestInputs<'a> {
    state: &'a AppState,
    conv: &'a Conversation,
    history: &'a [ChatTurn],
    /// 先前的回覆裡已經有總結或收尾
    summed_up: bool,
    note_tag: &'a str,
    dimension_context: Option<&'a (serde_json::Value, Vec<String>, Vec<String>)>,
    exploration: Option<&'a crate::exploration_store::Context>,
    repair_mode: &'a repair::Mode,
    vague_note: Option<&'a str>,
    local: bool,
    exploration_structured: bool,
    risky: bool,
}

fn turn_hints(
    state: &AppState,
    context: &crate::exploration_store::Context,
    summed_up: bool,
) -> guidance::Hints {
    guidance::hints(
        &state.config.exploration_parameters,
        &context.registry,
        summed_up,
    )
}

/// 這回合由伺服器請模型收尾。帳本還沒更新完（Delayed）時不收尾。
fn closes_now(repair_mode: &repair::Mode, hints: guidance::Hints) -> bool {
    hints == guidance::Hints::Close && matches!(repair_mode, repair::Mode::Current)
}

/// 收尾是伺服器決定的，模型常因此把學生標成要結束；照收的話，學生這回合的回答會整筆不記。
fn answers_while_closing(meta: &mut TurnMeta) {
    if let Some(engagement) = meta
        .exploration
        .as_mut()
        .and_then(|e| e.get_mut("engagement"))
        && engagement == "end"
    {
        *engagement = json!("answer");
    }
}

/// 補上的問句最多幾個字；再長就不像一句問句，寧可不補。
const LEFT_OUT_QUESTION_CHARS: usize = 120;

/// 模型在 `next_question` 寫了問題，回覆裡卻沒有任何問題：學生看不到，帳本也會因為對不上而整回合重記，
/// 連學生的回答都弄丟（2026-12-29 實測）。伺服器把那句接在回覆後面。學生要結束時不接。
fn left_out_question(meta: &TurnMeta, text: &str, guard: Guard<'_>) -> Option<String> {
    let exploration = meta.exploration.as_ref()?;
    let question = exploration["next_question"]["text"].as_str()?.trim();
    let asked = text.contains(['?', '？']);
    if text.trim().is_empty()
        || asked
        || repair::asks_without_a_mark(text)
        || exploration["engagement"] == "end"
        || !question.ends_with(['?', '？'])
        || question.chars().count() > LEFT_OUT_QUESTION_CHARS
    {
        return None;
    }
    // 回覆會過語言檢驗，這一句也要
    let mut monitor = crate::ai::lang_check::Monitor::new(guard.language, guard.settings);
    let rejected = monitor.push(question).rejected.is_some() || monitor.finish().rejected.is_some();
    (!rejected).then(|| question.to_owned())
}

/// 這回合的狀態後面再接已問過的問題、第一次回答的提醒與題目，離模型寫回覆的地方最近。
fn with_reminders(
    inputs: &RequestInputs<'_>,
    context: &crate::exploration_store::Context,
    hints: guidance::Hints,
    turn_state: &str,
) -> String {
    let conv = inputs.conv;
    // AI 還沒回覆過：學生這一則是在回答開場白
    let first_answer = !conv.guiding_questions.is_empty()
        && !inputs.history.iter().any(|m| m.role == ChatRole::Assistant);
    let managed = !matches!(inputs.repair_mode, repair::Mode::Original);
    let closing = closes_now(inputs.repair_mode, hints);
    let asked = (managed && !closing)
        .then(|| crate::exploration_socratic::asked_before(answered(inputs.history)))
        .flatten();
    let turn_state = if let Some(asked) = asked {
        format!("{turn_state}\n\n{asked}")
    } else if first_answer {
        let reminder = crate::exploration_socratic::first_answer_reminder(&context.prompts);
        format!("{turn_state}\n\n{reminder}")
    } else {
        turn_state.to_owned()
    };
    if !managed {
        return turn_state;
    }
    // 收尾的回覆不再開新的話題
    let concept = (inputs.state.config.exploration_concepts && !closing)
        .then(|| crate::concepts::named_in(&context.student_text))
        .flatten();
    let turn_state = match concept {
        Some(concept) => format!(
            "{turn_state}\n\n{}",
            crate::exploration_socratic::concept_note(&context.prompts, concept)
        ),
        None => turn_state,
    };
    let opening = crate::chat::opening::pick(conv.id, &conv.guiding_questions);
    let topic = crate::exploration_socratic::topic_reminder(&conv.title, opening, closing);
    let check = (!closing)
        .then(|| {
            crate::exploration_socratic::last_check(answered(inputs.history), &context.student_text)
        })
        .flatten();
    match check {
        Some(check) => format!("{turn_state}\n\n{topic}\n\n{check}"),
        None => format!("{turn_state}\n\n{topic}"),
    }
}

fn build_reply_request(inputs: &RequestInputs<'_>, structured: bool) -> AiRequest {
    let conv = inputs.conv;
    let turn_note = inputs
        .dimension_context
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
                inputs.vague_note.map(str::to_owned),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<String>>()
            .join("\n")
        });
    let mut req = AiRequest {
        system: if let Some((dimensions, _, _)) = inputs.dimension_context {
            crate::chat::dimension_dialogue::prompt_for(
                conv,
                dimensions,
                inputs.note_tag,
                structured,
            )
        } else {
            build_system_prompt(&PromptContext {
                title: &conv.title,
                guiding_questions: &conv.guiding_questions,
                stage: conv.stage,
                turn: conv.turn_count,
                wrap_up_turn: inputs.state.config.wrap_up_turn,
                language: &conv.language,
            })
        },
        messages: inputs.history.to_vec(),
    };
    // 歷史裡一長串追問會蓋過系統提示，所以收尾指令也放在模型最後讀到的地方；只在請求裡，不寫進紀錄
    if !inputs.local
        && !conv.dimension_rules
        && conv.turn_count >= inputs.state.config.wrap_up_turn as i32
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
            .push_str(&crate::chat::dimension_dialogue::wrap_note(
                inputs.note_tag,
                note,
            ));
    }
    if inputs.risky
        && !inputs.local
        && let Some(last) = req.messages.last_mut()
    {
        last.content.push_str("\n\n");
        last.content.push_str(language_instruction(&conv.language));
    }
    if let Some(context) = inputs.exploration {
        if inputs.local {
            let mut parts =
                crate::exploration_store::local_prompt_parts(context, &conv.title, &conv.language);
            let hints = turn_hints(inputs.state, context, inputs.summed_up);
            inputs
                .repair_mode
                .adjust(&mut parts, context, &conv.title, &conv.language, hints);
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
                let turn_state = with_reminders(inputs, context, hints, turn_state);
                crate::exploration_store::attach_turn_state(&mut req, &turn_state, inputs.note_tag);
            }
        } else {
            req.system
                .push_str(&crate::exploration_store::prompt(context, &conv.language));
        }
        if context.registry.strategy.is_some() {
            if crate::exploration_strategy::bounds_history(&context.prompt_version) {
                crate::exploration_strategy::bound_messages(&mut req.messages);
            }
            if !inputs.exploration_structured && !structured {
                crate::exploration_strategy::append_protocol_note(&mut req, inputs.note_tag);
            }
        }
    }
    req
}

#[expect(
    clippy::too_many_arguments,
    reason = "記錄單次本地實驗 AI 呼叫的各項量測指標"
)]
fn record_local_measurements(
    measurements: &mut Vec<serde_json::Value>,
    exploration: Option<&crate::exploration_store::Context>,
    req: &AiRequest,
    retry: i32,
    elapsed_ms: f64,
    trace: &AiSnapshot,
    ok: bool,
    exploration_structured: bool,
    structured: bool,
) {
    measurements.push(crate::exploration_debug::measurement(
        "chat_reply",
        retry,
        elapsed_ms,
        trace,
        ok,
    ));
    if exploration.is_some_and(|c| c.registry.strategy.is_some())
        && let Some(m) = measurements.last_mut()
    {
        m["prompt_window"] = json!({
            "messages": req.messages.len(),
            "message_characters": req.messages.iter().map(|m| m.content.chars().count()).sum::<usize>(),
            "system_characters": req.system.chars().count(),
            "semantic_analysis": "shared_chat_call"
        });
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
            m["prompt_window"]["scope"] = json!("context_before_structured_transport_wrapper");
        }
    }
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
    let repair_mode = repair::mode(&state.pool, conv.id, exploration.as_ref())
        .await
        .map_err(|_| event("error", json!({"code":"internal"})))?;
    let exploration_structured = exploration
        .as_ref()
        .and_then(|c| c.registry.strategy.as_ref())
        .is_some_and(|s| s.policy.structured_output);
    if local && !state.config.exploration_dynamic_available() {
        return Err(event("error", json!({"code":"local_experiment_disabled"})));
    }
    let decision = if matches!(repair_mode, repair::Mode::Original) {
        Decision::Continue
    } else {
        control::decide(
            messages
                .iter()
                .map(|m| (m.role.as_str(), m.content.as_str())),
        )
    };
    if let Some(text) = decision.reply(&conv.language) {
        let meta = TurnMeta {
            exploration: None,
            question_type: Some("wrap_up".into()),
            advance: false,
            reason: None,
            dimensions: Default::default(),
            subject: Subject::default(),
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
    // 維度對話且供應商能用 JSON schema 強制格式時，回覆是一個 JSON 物件。其餘情況沿用分隔標記格式。
    // 動態維度對話也一樣：回覆是 `reply` 排第一的 JSON 物件，邊收邊顯示（策略模式另有自己的緩衝結構化輸出，不在此列）。
    let mut structured = route.ai.supports_structured_chat()
        && if exploration.is_some() {
            local && !exploration_structured
        } else {
            conv.dimension_rules
        };
    // 下面組請求時會移走 `messages`，所以先算語言風險與敷衍提醒
    let settings = state.config.language_guard;
    let risky = is_risky_language(conv, &messages, settings);
    let vague_note = compute_vague_note(conv, local, &messages);
    let student_message = messages.last().map(|m| m.id);
    let previous_reply = messages.iter().rev().find(|m| m.role == "ai");
    let after_care = previous_reply.is_some_and(|m| crate::care::is_care(&m.content));
    let helpline_shown = previous_reply.is_some_and(|m| crate::care::names_helpline(&m.content));
    let summed_up = crate::exploration_socratic::closed_before(
        messages
            .iter()
            .filter(|m| m.role == "ai" && !crate::care::is_care(&m.content))
            .map(|m| (m.content.as_str(), m.question_type.as_deref())),
        control::button_label(&conv.language),
    );
    let history: Vec<ChatTurn> = messages
        .into_iter()
        .map(|m| ChatTurn {
            role: ChatRole::from_db_role(&m.role),
            content: m.content,
        })
        .collect();
    // 同一場對話每回合用同一個標籤：系統提示不變，供應商才能快取提示與歷史
    let note_tag = crate::chat::dimension_dialogue::note_tag(conv.id, &history);
    let request_inputs = RequestInputs {
        state,
        conv,
        history: &history,
        summed_up,
        note_tag: &note_tag,
        dimension_context: dimension_context.as_ref(),
        exploration: exploration.as_ref(),
        repair_mode: &repair_mode,
        vague_note: vague_note.as_deref(),
        local,
        exploration_structured,
        risky,
    };
    // 供應商拒絕 schema 時要能退回分隔標記格式，所以請求依格式各組一次
    let mut req = build_reply_request(&request_inputs, structured);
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
                    if exploration_structured {
                        attempt_exploration_buffered(route.ai.as_ref(), state, reply, &req).await
                    } else {
                        let use_guard = exploration.is_none() || structured;
                        let schema = structured.then(|| {
                            if local {
                                repair_mode.reply_schema(exploration.as_ref())
                            } else {
                                crate::chat::dimension_dialogue::reply_schema()
                            }
                        });
                        attempt(
                            route.ai.as_ref(),
                            state,
                            reply,
                            &req,
                            use_guard.then_some(guard),
                            use_guard && conv.dimension_rules && !local,
                            schema,
                            after_care,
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
            result.as_ref().err().map(|(error, ..)| error),
            &trace,
        );
        if let Err((error, emitted, stage)) = &result {
            log_attempt_failure(
                error,
                &route.model,
                retry,
                *emitted,
                *stage,
                started.elapsed(),
            );
        }
        if local {
            record_local_measurements(
                &mut measurements,
                exploration.as_ref(),
                &req,
                retry,
                started.elapsed().as_secs_f64() * 1000.,
                &trace,
                result.is_ok(),
                exploration_structured,
                structured,
            );
        }
        match result {
            Ok(r) => {
                outcome = Some(r);
                break;
            }
            // 沒有可用的教師 key：重試沒有意義
            Err((error, ..)) if error.class == Failure::ClassroomUnavailable => {
                classroom_unavailable = true;
                break;
            }
            // 供應商（或這個模型）不接受或不照 JSON schema：還沒送出任何內容，改用分隔標記格式再試，不算一次重試
            Err((error, false, _)) if structured && error.rejects_schema() => {
                tracing::warn!(
                    http_status = ?error.http_status,
                    schema_ignored = error.is_schema_ignored(),
                    "provider rejected the structured reply schema; falling back to the delimited format"
                );
                structured = false;
                req = build_reply_request(&request_inputs, false);
            }
            Err((_, true, _)) => break,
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
    let Some((mut text, mut meta)) = outcome else {
        if classroom_unavailable {
            reply.fail_with(CLASSROOM_UNAVAILABLE);
            return Err(event("error", json!({"code": CLASSROOM_UNAVAILABLE})));
        }
        return Err(event("error", json!({"code": "ai_unavailable"})));
    };

    // 沒有回覆文字，表示判斷一到就停下、改由程式回固定的話
    if meta.subject == Subject::UnclearSafety && text.is_empty() {
        return persist_generated(
            state,
            conv,
            reply,
            crate::care::ask(&conv.language),
            &meta,
            false,
            exploration.as_ref(),
            decision,
            true,
        )
        .await;
    }
    let closing = exploration
        .as_ref()
        .filter(|_| local)
        .is_some_and(|c| closes_now(&repair_mode, turn_hints(state, c, summed_up)));
    if !closing
        && !matches!(repair_mode, repair::Mode::Original)
        && meta.subject == Subject::Discussion
        && let Some(question) = left_out_question(&meta, &text, guard)
    {
        tracing::info!(conversation_id = %conv.id, "added the question the reply left out");
        let question = format!("\n\n{question}");
        reply.delta(&question);
        text.push_str(&question);
    }
    if closing {
        answers_while_closing(&mut meta);
        if !meta.subject.is_care()
            && let Some(line) = control::how_to_end(&conv.language, &text)
        {
            let line = format!("\n\n{line}");
            reply.delta(&line);
            text.push_str(&line);
        }
    }
    // 求助電話不能只靠模型記得寫
    if meta.subject == Subject::OwnSafety && !helpline_shown && !crate::care::names_helpline(&text)
    {
        let line = format!("\n\n{}", crate::care::helpline(&conv.language));
        reply.delta(&line);
        text.push_str(&line);
    }
    if meta.subject == Subject::OffTopic && text.is_empty() {
        let last_question = crate::exploration_socratic::last_question(ai_replies(&history))
            .or_else(|| crate::chat::opening::pick(conv.id, &conv.guiding_questions));
        let text = crate::off_topic::back_to(&conv.language, last_question);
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

/// 討論用的每則 AI 回覆，和學生緊接著的回答。
fn answered(history: &[ChatTurn]) -> impl Iterator<Item = (&str, &str)> {
    history
        .windows(2)
        .filter(|pair| pair[0].role == ChatRole::Assistant && pair[1].role != ChatRole::Assistant)
        .map(|pair| (pair[0].content.as_str(), pair[1].content.as_str()))
        .filter(|(reply, _)| !crate::care::is_care(reply))
}

/// 討論用的 AI 回覆；關心學生安危的那幾則不是題目，不拿來重問，也不算總結過。
fn ai_replies(history: &[ChatTurn]) -> impl DoubleEndedIterator<Item = &str> {
    history
        .iter()
        .filter(|m| m.role == ChatRole::Assistant)
        .map(|m| m.content.as_str())
        .filter(|text| !crate::care::is_care(text))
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
                "suggest_end": suggest_end,
                "ended": false,
            }),
        ),
        released: release,
    })
}

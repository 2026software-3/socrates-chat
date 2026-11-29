//! AI 回覆串流（F-06.2、F-06.4、F-07；規格見 S-03.2、S-03.5、S-08.1、S-08.4）。
//!
//! `POST /api/conversations/{id}/messages` 保存學生訊息後，直接以 SSE 串流 AI 回覆
//! （`chat::send_message` 呼叫 `begin_stream`）。`GET /api/conversations/{id}/stream` 用於：
//! - 重試：最後一則是學生訊息、還沒有 AI 回覆時，再開一次串流；
//! - 接回：回覆還在產生（例如學生離開對話頁又回來），接上同一個回覆，先補上已產生的文字。
//!
//! 即使前端中途斷線，後端仍會把完整回覆存下來。
//!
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
    ai::{
        AiError, AiProvider, AiRequest, ChatRole, ChatTurn, MetaSplitter, PromptContext, TurnMeta,
        build_system_prompt, closing_instruction, rules_version,
    },
    auth::RequireStudent,
    chat::{Conversation, Message, heard_only, load_messages},
    diagnostics::{self, AiActivity, Failure},
    error::ApiError,
    mutex::lock,
};

/// 教室沒有可用的教師 key 時，學生端與語音通知的錯誤代碼（F-40.5）
const CLASSROOM_UNAVAILABLE: &str = "classroom_ai_unavailable";

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/conversations/{id}/stream", get(stream))
}

/// 事件通道不設上限：一則回覆很小，且這樣慢速客戶端不會拖住 AI 的逾時計時。
type EventTx = mpsc::UnboundedSender<Event>;

/// 語音對話收到的回覆：文字片段，最後若沒有存成回覆再加一個 `Failed`。
pub(crate) enum ReplyText {
    Delta(String),
    /// 沒有存成回覆；附上學生端要顯示的原因代碼（目前只有教室的 AI 不可用，其餘為 `None`）
    Failed(Option<&'static str>),
}

/// 這個服務程序內正在產生的回覆：已送出的文字與正在收看的連線。
/// 學生離開對話頁再回來時，`GET /stream` 從這裡接上同一個回覆，而不是被擋下或重新產生。
///
/// 每次產生各有自己的紀錄（`LiveReply`），這裡只指向每場對話目前的那一個：舊回覆釋放 claim 後、
/// 送出最後事件前，新回覆可能已經開始並取代它，舊回覆結束時不能動到新回覆的紀錄。
/// 鎖的順序一律先這裡再 `Live`。
#[derive(Default)]
pub struct LiveReplies(Mutex<HashMap<Uuid, Arc<Mutex<Live>>>>);

struct Live {
    /// 已送出的回覆文字；新接上的連線先收到這一段
    text: String,
    watchers: Vec<EventTx>,
    /// 語音對話收回覆文字的通道；回覆結束時關閉。
    tap: Option<mpsc::UnboundedSender<ReplyText>>,
    /// 產生途中被打斷時學生聽到的字元數，等回覆存好才寫入
    heard: Option<usize>,
    /// 回覆已存好或已失敗，之後的打斷直接寫資料庫
    sealed: bool,
    /// 失敗原因代碼，語音對話的通知用
    failure: Option<&'static str>,
}

/// 一次回覆產生的紀錄，由產生回覆的工作持有。
pub(crate) struct LiveReply {
    id: Uuid,
    live: Arc<Mutex<Live>>,
}

impl LiveReply {
    /// 送出一段回覆給這次回覆的所有連線；已斷線的連線順便移除。
    fn delta(&self, text: &str) {
        let mut live = lock(&self.live);
        live.text.push_str(text);
        if let Some(tap) = &live.tap {
            let _ = tap.send(ReplyText::Delta(text.to_string()));
        }
        let ev = delta_event(text);
        live.watchers.retain(|w| w.send(ev.clone()).is_ok());
    }

    /// 語音對話的回覆（有收回覆文字的通道）：可能有暫存的打斷位置要在釋放 claim 前寫入。
    fn is_voice(&self) -> bool {
        lock(&self.live).tap.is_some()
    }

    /// 記下這次失敗的原因代碼，語音對話的通知會帶上。
    fn fail_with(&self, code: &'static str) {
        lock(&self.live).failure = Some(code);
    }

    /// 收尾：之後的 `cut` 不再暫存，回傳已暫存的聽到字元數。
    fn seal(&self) -> Option<usize> {
        let mut live = lock(&self.live);
        live.sealed = true;
        live.heard.take()
    }
}

impl LiveReplies {
    /// 目前進行中的串流回覆數（供指標使用）。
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

    /// 送出最後一個事件（done／error）並結束；之後的 `join` 不會再接上這次回覆。
    /// 只移除自己的紀錄：已被同一場對話的新回覆取代時，新回覆照常進行。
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

    /// 回覆還在產生時暫存打斷的位置；已收尾或沒有回覆時回傳 `false`。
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

    /// 接上進行中的回覆：先收到已產生的文字（一個 delta），之後與其他連線收到相同的事件。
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

async fn release_generation(state: &AppState, id: Uuid) {
    if let Err(e) = sqlx::query("UPDATE conversations SET generating_since = NULL WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await
    {
        tracing::error!(class = %crate::error::db_error_class(&e), "failed to release generation claim");
    }
}

/// 記下學生聽到最後一則 AI 回覆的多少；最後一則不是 AI 訊息時（回覆沒有存成）不做事。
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
        // 回覆正在產生：接上同一個回覆
        if let Some(rx) = state.live.join(id) {
            return Ok(event_stream(rx));
        }
        // 回覆可能剛好在 claim 與 join 之間結束：再 claim 一次，由下面決定重新產生或 nothing_to_reply
        if !claim_generation(&state, id).await? {
            return Err(ApiError::reply_in_progress());
        }
    }
    // claim 之後再檢查，確保檢查與產生之間不會有另一條串流插入
    let messages = match load_messages(&state, id).await {
        Ok(m) => m,
        Err(e) => {
            release_generation(&state, id).await;
            return Err(e);
        }
    };
    // 只有在最後一則是學生訊息、還沒有 AI 回覆時才需要產生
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
            release_generation(&state, conversation.id).await;
            Err(e)
        }
    }
}

/// 語音回覆被收聽方放棄（打斷）的信號：收聽方在一個字都沒收到就放棄時通知，產生回覆的工作隨即中止，
/// 才不會讓接著說的下一句等這一輪的 AI 回覆。
pub(crate) type Abandoned = Arc<Notify>;

/// 與 `begin_stream` 相同，但回覆文字走回傳的通道（語音對話用）；通道關閉表示回覆結束，
/// 沒有存成回覆時最後一個是 `ReplyText::Failed`。
pub(crate) async fn begin_text_stream(
    state: AppState,
    user: Uuid,
    conversation: Conversation,
    first: Event,
) -> Result<(mpsc::UnboundedReceiver<ReplyText>, Abandoned), ApiError> {
    let messages = match load_messages(&state, conversation.id).await {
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
        crate::telemetry::in_component_span("background_job", "reply", async move {
            let job_metric = state.metrics.track_background_job("reply");
            // 每位使用者的 AI 用量上限：用完時學生訊息已保存，但不呼叫 AI，以 error 事件結束（之後可重試）
            let mut failed = true;
            let mut job_outcome = "failed";
            // 保存回覆的語句已一併釋放 claim
            let mut released = false;
            let last = match state.charge_ai(user) {
                Err(_) => event("error", json!({"code": crate::ai_usage::EXCEEDED_CODE})),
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
                        // 收聽方在一個字都沒收到時放棄：學生已經接著說了，不必再等這次的回覆
                        None => {
                            state.refund_ai(user, slot);
                            job_outcome = "abandoned";
                            event("error", json!({"code": "abandoned"}))
                        }
                    }
                }
            };
            // 釋放前寫入：下一輪一開始載入的歷史就要是學生聽到的版本
            if let Some(chars) = reply.seal() {
                save_heard(&state, id, chars).await;
            }
            // 先釋放再送出最後一個事件：收到 done 後立刻送下一則訊息時，不會撞上還沒釋放的 claim。
            // 回覆已保存且同一個語句已釋放時不必再釋放（少一次往返）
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

/// 每個片段都會送一次：直接序列化進事件，不經過 `serde_json::Value`。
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

/// 回覆已保存：`event` 是 done 事件，`released` 表示保存的語句已釋放 claim。
struct Done {
    event: Event,
    released: bool,
}

/// 產生並保存回覆，片段經 `reply` 送給所有連線；回傳最後一個事件（done／error）。
async fn generate(
    state: &AppState,
    user: Uuid,
    conv: &Conversation,
    messages: Vec<Message>,
    reply: &LiveReply,
) -> Result<Done, Event> {
    let dimension_context = if conv.dimension_rules {
        Some(
            dimension_context(&state.pool, conv.id)
                .await
                .map_err(|_| event("error", json!({"code":"internal"})))?,
        )
    } else {
        None
    };
    // 維度規則：每回合在模型最後讀到的地方提醒 META 格式（歷史裡的 AI 訊息都沒有 META，模型會跟著
    // 不寫）；已收斂但覆蓋未完成時再列出缺少的維度並要求改問（否則模型直接收尾而被擋下）。
    // 提醒包在這次請求的隨機標籤裡，系統提示只信任這個標籤，學生無法在自己的訊息裡假冒；
    // 只在請求裡，不寫進紀錄
    let turn_note = dimension_context.as_ref().map(|(dimensions, covered, _)| {
        (
            crate::dimension_dialogue::new_note_tag(),
            crate::dimension_dialogue::turn_note(
                &conv.language,
                dimensions,
                covered,
                conv.converge_ready,
            ),
        )
    });
    let mut req = AiRequest {
        system: if let Some((dimensions, covered, asked)) = &dimension_context {
            crate::dimension_dialogue::prompt_with_note(
                conv,
                dimensions,
                covered,
                asked,
                turn_note.as_ref().map(|(tag, _)| tag.as_str()),
            )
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
        messages: messages
            .into_iter()
            .map(|m| ChatTurn {
                role: ChatRole::from_db_role(&m.role),
                content: m.content,
            })
            .collect(),
    };
    // 歷史裡一長串追問會蓋過系統提示，所以收尾指令也放在模型最後讀到的地方；只在請求裡，不寫進紀錄
    if !conv.dimension_rules
        && conv.turn_count >= state.config.wrap_up_turn as i32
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
            .push_str(&crate::dimension_dialogue::wrap_note(tag, reminder));
    }

    // 自動重試 1 次，但只在尚未串流出任何內容給學生時（S-03.5）
    let mut outcome = None;
    let activity = AiActivity::new("chat_reply", Some(user), conv.classroom_id).statuses(200, 200);
    // 教室內的對話只用教室建立者的 key，不退回系統 key（F-40.5）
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
    let mut classroom_unavailable = false;
    for retry in 0..2 {
        let started = Instant::now();
        let (result, trace) = crate::telemetry::in_component_span(
            "ai",
            "chat_reply",
            diagnostics::traced(attempt(route.ai.as_ref(), state, reply, &req)),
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
            Err((_, true, _)) => break,
            Err(_) => {}
        }
    }
    let Some((text, meta)) = outcome else {
        if classroom_unavailable {
            reply.fail_with(CLASSROOM_UNAVAILABLE);
            return Err(event("error", json!({"code": CLASSROOM_UNAVAILABLE})));
        }
        return Err(event("error", json!({"code": "ai_unavailable"})));
    };

    // 語音對話可能有暫存的打斷位置，要等寫入後才釋放，所以不在保存時釋放
    match save_reply(state, conv, &text, &meta, !reply.is_voice()).await {
        Ok(Some(saved)) => Ok(Done {
            event: event(
                "done",
                json!({
                    "message_id": saved.message_id,
                    "question_type": meta.question_type,
                    "stage": saved.stage,
                    "suggest_end": saved.converge_ready,
                    "ended": saved.ended,
                }),
            ),
            released: saved.released,
        }),
        // 對話在串流期間已結束或已有回覆
        Ok(None) => Err(event("error", json!({"code": "conflict"}))),
        Err(e) => {
            tracing::error!(class = %crate::error::db_error_class(&e), "failed to save AI reply");
            Err(event("error", json!({"code": "internal"})))
        }
    }
}

/// 一次 AI 呼叫。失敗時回傳「是否已經送出內容給學生」（決定能不能自動重試）與失敗的階段：
/// `request`（還沒開始串流）、`first_chunk`（等第一段時）、`mid_stream`（收到片段之後）、
/// `empty_reply`（串流正常結束但沒有文字）。
async fn attempt(
    ai: &dyn AiProvider,
    state: &AppState,
    reply: &LiveReply,
    req: &AiRequest,
) -> Result<(String, TurnMeta), (AiError, bool, Stage)> {
    let start = Instant::now();
    // 建立連線與等待第一個片段共用同一個首 token 期限（S-03.5）
    let first_token_deadline = start + state.config.ai_first_token_timeout;
    let total_deadline = start + state.config.ai_total_timeout;

    let mut stream = match timeout_at(first_token_deadline, ai.stream_chat(req.clone())).await {
        Ok(Ok(s)) => s,
        Ok(Err(error)) => return Err((error, false, Stage::Request)),
        Err(_) => return Err((deadline(), false, Stage::Request)),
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
        match timeout_at(limit, stream.next()).await {
            Err(_) => return Err((deadline(), emitted, stream_stage(got_chunk))),
            Ok(Some(Err(error))) => return Err((error, emitted, stream_stage(got_chunk))),
            Ok(None) => break,
            Ok(Some(Ok(chunk))) => {
                // 空片段（模型開始推理）也算首個 token，但沒有文字可送
                got_chunk = true;
                let out = splitter.push(&chunk);
                if !out.is_empty() {
                    emitted = true;
                    text.push_str(&out);
                    reply.delta(&out);
                }
            }
        }
    }
    let delimited = splitter.has_meta();
    let (rest, meta_raw) = splitter.finish();
    if !rest.is_empty() {
        emitted = true;
        text.push_str(&rest);
        reply.delta(&rest);
    }
    if text.trim().is_empty() {
        return Err((AiError::invalid_output(), emitted, Stage::EmptyReply));
    }
    let text = text.trim().to_string();
    let meta = crate::ai::parse_turn_meta(delimited, &meta_raw, text.chars().count());
    Ok((text, meta))
}

/// 我們自己的期限到了（首 token 或總時間，S-03.5），不是供應商回報的逾時。
fn deadline() -> AiError {
    AiError::classified(Failure::Timeout).with_kind(crate::ai::ErrorKind::Deadline)
}

/// 一次 AI 呼叫失敗在哪個階段；用列舉（一個位元組），失敗結果才不會超過 clippy `result_large_err`。
#[derive(Clone, Copy)]
enum Stage {
    Request,
    FirstChunk,
    MidStream,
    EmptyReply,
}

impl Stage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::FirstChunk => "first_chunk",
            Self::MidStream => "mid_stream",
            Self::EmptyReply => "empty_reply",
        }
    }
}

fn stream_stage(got_chunk: bool) -> Stage {
    if got_chunk {
        Stage::MidStream
    } else {
        Stage::FirstChunk
    }
}

/// 對話回覆的一次 AI 呼叫失敗：只記分類、HTTP 狀態、錯誤種類與代碼、階段與時間，
/// 不含 key、提示或對話原文；用來分辨供應商是一開始就回錯誤，還是串流中途出錯。
fn log_attempt_failure(
    error: &AiError,
    model: &str,
    retry: i32,
    emitted: bool,
    stage: Stage,
    elapsed: std::time::Duration,
) {
    tracing::warn!(
        class = error.class.code(),
        model,
        retry,
        stage = stage.as_str(),
        emitted,
        http_status = error.http_status(),
        error_kind = error.kind(),
        provider_status = error.provider_status(),
        event_code = error.event_code(),
        elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "chat reply attempt failed"
    );
}

struct Saved {
    message_id: Uuid,
    stage: i16,
    converge_ready: bool,
    ended: bool,
    /// 保存的語句已釋放 claim
    released: bool,
}

/// 保存 AI 回覆並更新階段；對話已結束或最後一則已不是學生訊息時不保存。
/// 模型判斷可以收尾、且確實符合收斂條件或到了收尾回合時，這則回覆就是結束語：直接結束討論
/// 並產生總結，不再等學生回應（S-03.3）。封存教室中的對話一律不收尾（S-14）。
///
/// `release` 時（且不是收尾），保存回覆的同一個語句一併釋放 claim。收尾的路徑不變：可寫入時先
/// 釋放再結束對話，否則由呼叫端釋放。
/// 資料庫往返（不收尾）：`BEGIN`、鎖對話列、保存（一個語句）、`COMMIT`。
async fn dimension_context(
    pool: &sqlx::PgPool,
    id: Uuid,
) -> Result<(serde_json::Value, Vec<String>, Vec<String>), sqlx::Error> {
    let (dimensions, covered, asked): (Option<serde_json::Value>, Vec<String>, Vec<String>) = sqlx::query_as(
        "SELECT t.dimensions, c.covered_dimensions,
            COALESCE((SELECT CASE WHEN heard_chars IS NULL OR heard_chars >= char_length(content)
                          THEN question_dimensions ELSE '{}'::text[] END FROM messages WHERE conversation_id=c.id
                      AND role='ai' AND heard_chars IS DISTINCT FROM 0 ORDER BY seq DESC LIMIT 1), '{}')
         FROM conversations c LEFT JOIN topics t ON t.id=c.topic_id WHERE c.id=$1")
        .bind(id).fetch_one(pool).await?;
    Ok((
        dimensions.unwrap_or(serde_json::Value::Null),
        covered,
        asked,
    ))
}

async fn save_reply(
    state: &AppState,
    conv: &Conversation,
    text: &str,
    meta: &TurnMeta,
    release: bool,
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
    // 階段只進不退；第 3 階段達成條件即符合收斂條件（S-03.2、S-03.3）
    let new_stage = if meta.advance && stage < 3 {
        stage + 1
    } else {
        stage
    };
    let converge_ready = ready || (stage == 3 && meta.advance);
    let (covered, coverage_ready) = if conv.dimension_rules {
        // Same row lock as stage/closing, so a retry or concurrent request cannot overwrite progress.
        let (dimensions, previous, asked): (Option<serde_json::Value>, Vec<String>, Vec<String>) = sqlx::query_as(
            "SELECT t.dimensions, c.covered_dimensions,
                COALESCE((SELECT CASE WHEN heard_chars IS NULL OR heard_chars >= char_length(content)
                              THEN question_dimensions ELSE '{}'::text[] END FROM messages WHERE conversation_id=c.id
                          AND role='ai' AND heard_chars IS DISTINCT FROM 0 ORDER BY seq DESC LIMIT 1), '{}')
             FROM conversations c LEFT JOIN topics t ON t.id=c.topic_id WHERE c.id=$1")
            .bind(conv.id).fetch_one(&mut *tx).await?;
        let covered = meta.dimensions.covered(&previous, &asked);
        let complete = dimensions.is_none()
            || crate::dimension_dialogue::IDS
                .iter()
                .all(|id| covered.iter().any(|c| c == id));
        (covered, complete)
    } else {
        (Vec::new(), true)
    };
    let closing = meta.question_type.as_deref() == Some("wrap_up")
        && coverage_ready
        && (converge_ready
            || (!conv.dimension_rules && conv.turn_count >= state.config.wrap_up_turn as i32));
    let release = release && !closing;
    // 保存回覆、更新階段（與釋放 claim）合成一個語句。最後一則（聽到的）訊息必須是學生的：
    // 對話列已在上面鎖住，這個語句的快照在拿到鎖之後，與另開語句檢查相同。沒有寫入時不更新對話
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
    .bind(if conv.dimension_rules { crate::dimension_dialogue::VERSION } else { rules_version(&conv.language) })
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
        // 這次產生已完成：先放掉自己的 claim，否則會被當成 AI 還在回覆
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
        converge_ready,
        ended,
        released: release,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::error::TryRecvError;

    #[test]
    fn a_replaced_reply_finishes_only_itself() {
        let replies = LiveReplies::default();
        let id = Uuid::new_v4();
        let (old_tx, mut old_rx) = mpsc::unbounded_channel();
        let (new_tx, mut new_rx) = mpsc::unbounded_channel();
        let old = replies.start(id, old_tx, None);
        // 舊回覆釋放 claim 之後、送出最後事件之前，新回覆已開始
        let new = replies.start(id, new_tx, None);

        replies.finish(old, event("error", json!({"code": "ai_unavailable"})), true);
        // 舊回覆的連線收到自己的最後事件後結束
        assert!(old_rx.try_recv().is_ok());
        assert_eq!(old_rx.try_recv().unwrap_err(), TryRecvError::Disconnected);
        // 新回覆不受影響：仍可接上，自己的連線也還開著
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

use axum::{
    Json,
    extract::{Path, State},
    response::sse::Event,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    auth::RequireStudent,
    chat::{
        Conversation, MAX_MESSAGE_CHARS, Message, heard_only,
        reply::{self, EventStream},
    },
    error::ApiError,
    off_topic::warning_version,
    summary,
};

/// 還沒有回覆的學生訊息最多疊幾則（語音併句或沒能開始這一輪、先存下來的那種）。
const MAX_UNANSWERED_STACK: i64 = 5;

/// 該對話是否為動態維度模式（無回合上限）。
macro_rules! is_local_exploration {
    () => {
        "EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='dynamic')"
    };
}

/// 該對話受回合上限限制（非維度規則且非本地動態維度）。
macro_rules! has_turn_limit {
    () => {
        concat!("NOT dimension_rules AND NOT ", is_local_exploration!())
    };
}

/// [`TurnState`] 的欄位，接在 `RETURNING` 後面。
macro_rules! turn_state_columns {
    () => {
        concat!(
            "turn_count, stage, (dimension_rules OR ",
            is_local_exploration!(),
            ") AS dimension_rules, converge_ready, covered_dimensions, language"
        )
    };
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewMessage {
    content: String,
    #[serde(default)]
    source: Option<String>,
    /// 這一回合的對話語言（`zh-TW`／`en`／`es`），通常是學生目前的介面語言；AI 從這一回合起改用它回覆，
    /// 前面的訊息不翻譯。省略時沿用對話目前的語言。
    #[serde(default)]
    language: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/conversations/{id}/messages",
    tag = "conversations",
    summary = "送出學生訊息並以 SSE 串流 AI 回覆",
    params(("id" = Uuid, Path, description = "對話 ID")),
    request_body = NewMessage,
    responses((status = 200, description = "text/event-stream。事件依序：message（保存好的學生訊息，含 auto_ended）；若未達回合上限再接 delta {text}* 與 done {message_id, question_type, suggest_end} 或 error {code}", content_type = "text/event-stream", body = String), (status = 400, description = "invalid_message / invalid_source / invalid_language", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived / conversation_ended / reply_in_progress", body = crate::error::ErrorBody))
)]
pub(crate) async fn send_message(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(b): Json<NewMessage>,
) -> Result<EventStream, ApiError> {
    let content = checked_content(&b.content)?;
    let source = match b.source.as_deref() {
        None | Some("text") => "text",
        Some("speech-browser") => "speech-browser",
        Some("speech-openai") => "speech-openai",
        Some(_) => return Err(ApiError::bad_request("invalid_source", "訊息來源不正確")),
    };
    let language = checked_language(b.language.as_deref())?;
    match submit_message(&state, cu.user.id, id, content, source, language, false).await? {
        Submitted::Ended(first) => Ok(reply::single_event(first)),
        Submitted::Reply {
            conversation,
            first,
        } => reply::begin_stream(state, cu.user.id, *conversation, first).await,
    }
}

/// 學生訊息的內容限制：去掉前後空白後不可空白、最多 [`MAX_MESSAGE_CHARS`] 字。
fn checked_content(content: &str) -> Result<&str, ApiError> {
    let content = content.trim();
    if content.is_empty() || content.chars().count() > MAX_MESSAGE_CHARS {
        return Err(ApiError::invalid_message());
    }
    Ok(content)
}

/// 這一回合的對話語言；省略時沿用對話目前的語言。
fn checked_language(language: Option<&str>) -> Result<Option<&str>, ApiError> {
    match language {
        None => Ok(None),
        Some(l @ ("zh-TW" | "en" | "es")) => Ok(Some(l)),
        Some(_) => Err(ApiError::invalid_language()),
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct EditedMessage {
    /// 修改後的內容；限制與一般送出相同
    content: String,
    /// 前端畫面上最後一則訊息的 ID。與資料庫不同時拒絕：另一個分頁已經送出或編輯過，畫面已過期
    last_message_id: Uuid,
    /// 同一般送出：這一回合的對話語言，省略時沿用對話目前的語言
    #[serde(default)]
    language: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/conversations/{id}/messages/{message_id}/edit",
    tag = "conversations",
    summary = "編輯先前的學生訊息並以 SSE 串流新的 AI 回覆（回退＝編輯）",
    description = "刪除所選訊息之後的所有訊息，對話狀態與回合數恢復成送出所選訊息當時，所選訊息改為修改後的內容（時間改為現在、來源改為 text），再串流新的回覆。任何檢查失敗（含 AI 用量已達上限）都不刪除訊息。回覆失敗時回退已完成，可用 `POST /api/conversations/{id}/stream` 重試。",
    params(
        ("id" = Uuid, Path, description = "對話 ID"),
        ("message_id" = Uuid, Path, description = "所選的學生訊息 ID")
    ),
    request_body = EditedMessage,
    responses(
        (status = 200, description = "text/event-stream。事件依序：message（改寫好的學生訊息，auto_ended 一律為 false）、delta {text}* 與 done {message_id, question_type, suggest_end} 或 error {code}", content_type = "text/event-stream", body = String),
        (status = 400, description = "invalid_message / invalid_language", body = crate::error::ErrorBody),
        (status = 404, description = "not_found：對話或訊息不存在，或不屬於自己", body = crate::error::ErrorBody),
        (status = 409, description = "classroom_archived / conversation_ended / reply_in_progress / message_not_editable（AI 訊息或功能上線前的訊息）/ conversation_changed（畫面已過期，請重新載入）", body = crate::error::ErrorBody),
        (status = 429, description = "ai_usage_exceeded：AI 用量已達上限", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn edit_message(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path((id, message_id)): Path<(Uuid, Uuid)>,
    Json(b): Json<EditedMessage>,
) -> Result<EventStream, ApiError> {
    let content = checked_content(&b.content)?;
    let language = checked_language(b.language.as_deref())?;
    let edit = Edit {
        message_id,
        last_seen: b.last_message_id,
        content,
        language,
    };
    let Rewound {
        conversation,
        first,
        slot,
    } = rewind(&state, cu.user.id, id, edit).await?;
    reply::begin_charged_stream(state, cu.user.id, slot, conversation, first).await
}

struct Edit<'a> {
    message_id: Uuid,
    last_seen: Uuid,
    content: &'a str,
    language: Option<&'a str>,
}

/// 所選訊息的位置與送出它當時的對話狀態（F-43.1）。狀態為空值即功能上線前送出，或是 AI 訊息
/// （資料庫限制只有學生訊息能存狀態，且四欄一起存）。
#[derive(FromRow)]
struct RewindTarget {
    seq: i64,
    rewind_stage: Option<i16>,
    rewind_converge_ready: Option<bool>,
    rewind_covered_dimensions: Option<Vec<String>>,
    rewind_turn_count: Option<i32>,
}

/// 回退完成、可以開始產生新的回覆。
struct Rewound {
    /// 已反映恢復後狀態的對話
    conversation: Conversation,
    /// 串流的第一個事件：改寫好的學生訊息
    first: Event,
    /// 已經扣好的 AI 額度，由回覆流程接手；沒有得到回覆時退回
    slot: std::time::Instant,
}

/// 回退＝編輯（S-02.5）：在同一個交易內取得產生回覆的權利、刪除所選訊息之後的所有訊息、
/// 恢復送出所選訊息當時的對話狀態與回合數，並改寫所選訊息。
/// 任何檢查失敗（含 AI 額度用完）都整個回滾，不刪除訊息、也不佔住回覆。
async fn rewind(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    edit: Edit<'_>,
) -> Result<Rewound, ApiError> {
    let mut tx = state.pool.begin().await?;
    let mut conversation = crate::classrooms::writable_conversation(&mut tx, user, id).await?;
    if conversation.status != "active" {
        return Err(ApiError::conversation_ended());
    }
    // 與一般送出共用「同一時間只有一條回覆」；這個 UPDATE 也鎖住對話列，之後的檢查不會被別的送出插隊
    let claimed = sqlx::query(concat!(
        "UPDATE conversations SET generating_since = now()
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .execute(&mut *tx)
    .await?;
    if claimed.rows_affected() == 0 {
        return Err(ApiError::reply_in_progress());
    }
    let target: RewindTarget = sqlx::query_as(
        "SELECT seq, rewind_stage, rewind_converge_ready, rewind_covered_dimensions, rewind_turn_count
         FROM messages WHERE id = $1 AND conversation_id = $2",
    )
    .bind(edit.message_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let (Some(stage), Some(converge_ready), Some(covered), Some(turn)) = (
        target.rewind_stage,
        target.rewind_converge_ready,
        target.rewind_covered_dimensions,
        target.rewind_turn_count,
    ) else {
        return Err(ApiError::conflict(
            "message_not_editable",
            "這則訊息不能編輯",
        ));
    };
    // 前端只看得到畫面上顯示的訊息，所以和最後一則「會顯示的」訊息比對
    let last: Option<Uuid> = sqlx::query_scalar(concat!(
        "SELECT id FROM messages WHERE conversation_id = $1 AND ",
        heard_only!(),
        " ORDER BY seq DESC LIMIT 1",
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if last != Some(edit.last_seen) {
        return Err(ApiError::conflict(
            "conversation_changed",
            "對話已更新，請重新載入",
        ));
    }
    // 之後的訊息以順序判斷，包含畫面上不顯示的列，才不會留下看不到、卻進入 AI 上下文的內容
    sqlx::query("DELETE FROM messages WHERE conversation_id = $1 AND seq > $2")
        .bind(id)
        .bind(target.seq)
        .execute(&mut *tx)
        .await?;
    crate::exploration_store::repair::rewind(&mut tx, id, target.seq).await?;
    let message: Message = sqlx::query_as(
        "UPDATE messages SET content = $2, source = 'text', created_at = now() WHERE id = $1
         RETURNING id, role, content, source, question_type, created_at",
    )
    .bind(edit.message_id)
    .bind(edit.content)
    .fetch_one(&mut *tx)
    .await?;
    // 同一則訊息換了內容，之前的離題判斷不再適用
    sqlx::query("DELETE FROM off_topic_detections WHERE message_id = $1")
        .bind(edit.message_id)
        .execute(&mut *tx)
        .await?;
    // 回合數取自訊息上存下的值：修改後的訊息就是那一回合，不加 1，也就不會觸發舊規則的回合上限
    let language: String = sqlx::query_scalar(
        "UPDATE conversations SET stage = $2, converge_ready = $3, covered_dimensions = $4,
                turn_count = $5, language = COALESCE($6, language)
         WHERE id = $1 RETURNING language",
    )
    .bind(id)
    .bind(stage)
    .bind(converge_ready)
    .bind(&covered)
    .bind(turn)
    .bind(edit.language)
    .fetch_one(&mut *tx)
    .await?;
    let first = reply::event(
        "message",
        serde_json::to_value(SentMessage {
            message,
            auto_ended: false,
        })
        .map_err(|_| ApiError::internal())?,
    );
    conversation.stage = stage;
    conversation.converge_ready = converge_ready;
    conversation.turn_count = turn;
    conversation.language = language;
    // 提交前才扣額度：用完時上面的刪除全部回滾，學生不會少了後面的對話又得不到新回覆
    let slot = state.charge_ai(user)?;
    if let Err(e) = tx.commit().await {
        state.refund_ai(user, slot);
        return Err(e.into());
    }
    Ok(Rewound {
        conversation,
        first,
        slot,
    })
}

pub(crate) enum Submitted {
    /// 達回合上限：對話已結束，不產生回覆。
    Ended(Event),
    /// 已保存並取得產生回覆的權利；`first` 是保存好的學生訊息事件。
    Reply {
        conversation: Box<Conversation>,
        first: Event,
    },
}

/// 保存學生訊息並更新回合數；文字與語音對話共用。`language` 為 `None` 時沿用對話目前的語言。
/// `answered_only` 時，上一則學生訊息還沒有回覆就拒絕：語音對話沒有重試的畫面，不能把新的發言疊上去。
pub(crate) async fn submit_message(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    content: &str,
    source: &str,
    language: Option<&str>,
    answered_only: bool,
) -> Result<Submitted, ApiError> {
    let off_topic = crate::off_topic::check_at_turn_limit(state, user, id, content).await?;
    // 離題的回答不算回合，所以也不觸發回合上限；接著的回覆流程會回固定提示並把回合數退回
    let max_turns = if off_topic.as_ref().is_some_and(|(d, _)| d.blocks()) {
        i32::MAX
    } else {
        state.config.max_turns as i32
    };
    // 封存檢查與寫入在同一個交易內，教室列的共享鎖持續到提交
    let mut tx = state.pool.begin().await?;
    let mut conversation = crate::classrooms::writable_conversation(&mut tx, user, id).await?;
    if conversation.status != "active" {
        return Err(ApiError::conversation_ended());
    }
    let turn = NewTurn {
        content,
        source,
        language,
        max_turns,
    };
    let claimed = if answered_only {
        claim_answered_turn(&mut tx, state, id, turn).await?
    } else {
        claim_turn(&mut tx, state, id, turn).await?
    };
    let Some(Claimed {
        turn_count: turn,
        stage,
        language,
        message: m,
        auto_ended,
    }) = claimed
    else {
        return Err(ApiError::reply_in_progress());
    };
    if let Some((detection, _)) = &off_topic {
        crate::off_topic::record(&mut tx, id, m.id, detection).await?;
    }
    tx.commit().await?;
    // 被攔下時由接著的回覆流程計一次；結束對話原本就不計
    if let Some((_, slot)) = off_topic {
        state.refund_ai(user, slot);
    }
    // 第一個事件是保存好的學生訊息；之後才是 AI 回覆的 delta／done／error
    let first = reply::event(
        "message",
        serde_json::to_value(SentMessage {
            message: m,
            auto_ended,
        })
        .map_err(|_| ApiError::internal())?,
    );
    if auto_ended {
        summary::spawn_generation(state.clone(), id, 1);
        return Ok(Submitted::Ended(first));
    }
    // 回合數、階段與這一回合的語言取自上面鎖住該列的 UPDATE
    conversation.turn_count = turn;
    conversation.stage = stage;
    conversation.language = language;
    Ok(Submitted::Reply {
        conversation: Box::new(conversation),
        first,
    })
}

/// 送出學生訊息時對話的狀態，取自 claim 這一輪時鎖住對話列的 `UPDATE`；
/// 存進該則訊息，回退到這則時恢復成這些值（S-02.5）。
#[derive(FromRow)]
struct TurnState {
    turn_count: i32,
    stage: i16,
    dimension_rules: bool,
    converge_ready: bool,
    covered_dimensions: Vec<String>,
    language: String,
}

struct NewTurn<'a> {
    content: &'a str,
    source: &'a str,
    language: Option<&'a str>,
    /// 這一回合達到這個數字就直接結束對話
    max_turns: i32,
}

#[derive(FromRow)]
struct Claimed {
    turn_count: i32,
    stage: i16,
    language: String,
    #[sqlx(flatten)]
    message: Message,
    /// 到達回合上限，對話已在同一個交易內結束並建立總結列
    auto_ended: bool,
}

/// 一個語句完成：claim 這一輪、回合數加一、存學生訊息；到達回合上限時不 claim，直接結束對話並
/// 建立產生中的總結（S-03.3），寫入與 `summary::end_conversation` 相同。claim 失敗時沒有列、什麼都不寫。
///
/// 先存學生訊息，再呼叫 AI（S-03.5）。AI 正在回覆時不接受新訊息，避免回覆對不上提問。
/// 並行的請求在 `UPDATE` 等同一列的鎖，拿到鎖後以最新的列重新檢查條件，只有一個成功。
async fn claim_turn(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Uuid,
    new: NewTurn<'_>,
) -> Result<Option<Claimed>, sqlx::Error> {
    sqlx::query_as(concat!(
        "WITH c AS (
             UPDATE conversations SET turn_count = turn_count + 1,
                    language = COALESCE($6, language),
                    generating_since = CASE WHEN ",
        has_turn_limit!(),
        " AND turn_count + 1 >= $3 THEN NULL ELSE now() END,
                    status = CASE WHEN ",
        has_turn_limit!(),
        " AND turn_count + 1 >= $3 THEN 'ended' ELSE status END,
                    ended_at = CASE WHEN ",
        has_turn_limit!(),
        " AND turn_count + 1 >= $3 THEN now() ELSE ended_at END
             WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
        "    RETURNING ",
        turn_state_columns!(),
        "
         ), s AS (
             INSERT INTO summaries (conversation_id) SELECT $1 FROM c WHERE NOT c.dimension_rules AND c.turn_count >= $3
         ), m AS (
             INSERT INTO messages (conversation_id, role, content, source, rewind_stage,
                                   rewind_converge_ready, rewind_covered_dimensions, rewind_turn_count)
             SELECT $1, 'student', $4, $5, c.stage, c.converge_ready, c.covered_dimensions, c.turn_count FROM c
             RETURNING id, role, content, source, question_type, created_at
         )
         SELECT c.turn_count, c.stage, c.language, NOT c.dimension_rules AND c.turn_count >= $3 AS auto_ended,
                m.id, m.role, m.content, m.source, m.question_type, m.created_at
         FROM c, m",
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .bind(new.max_turns)
    .bind(new.content)
    .bind(new.source)
    .bind(new.language)
    .fetch_optional(&mut *conn)
    .await
}

/// 與 [`claim_turn`] 相同，但上一則學生訊息還沒有回覆就拒絕（語音對話用）。
/// 檢查要在 claim 拿到對話列的鎖之後另開語句：同一個語句的子查詢看不到等鎖期間別人提交的訊息。
async fn claim_answered_turn(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Uuid,
    new: NewTurn<'_>,
) -> Result<Option<Claimed>, ApiError> {
    // 達回合上限時不 claim
    let turn: Option<TurnState> = sqlx::query_as(concat!(
        "UPDATE conversations SET turn_count = turn_count + 1,
                language = COALESCE($4, language),
                generating_since = CASE WHEN ",
        has_turn_limit!(),
        " AND turn_count + 1 >= $3 THEN NULL ELSE now() END
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
        " RETURNING ",
        turn_state_columns!(),
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .bind(new.max_turns)
    .bind(new.language)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(turn) = turn else {
        return Ok(None);
    };
    // 上面的 UPDATE 鎖住對話列，檢查與寫入之間不會有別的訊息。沒被聽到的回覆也算回覆過
    let last: Option<(String,)> = sqlx::query_as(
        "SELECT role FROM messages WHERE conversation_id = $1 ORDER BY seq DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    if last.is_some_and(|(role,)| role == "student") {
        return Err(ApiError::conflict(
            "unanswered_message",
            "上一則訊息還沒有回覆",
        ));
    }
    let message = insert_student_message(conn, id, new.content, new.source, &turn).await?;
    let auto_ended = !turn.dimension_rules
        && turn.turn_count >= new.max_turns
        && summary::end_conversation(conn, id, state.config.generation_stale_secs()).await?;
    Ok(Some(Claimed {
        turn_count: turn.turn_count,
        stage: turn.stage,
        language: turn.language,
        message,
        auto_ended,
    }))
}

async fn insert_student_message(
    conn: &mut sqlx::PgConnection,
    id: Uuid,
    content: &str,
    source: &str,
    turn: &TurnState,
) -> Result<Message, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO messages (conversation_id, role, content, source, rewind_stage,
                               rewind_converge_ready, rewind_covered_dimensions, rewind_turn_count)
         VALUES ($1, 'student', $2, $3, $4, $5, $6, $7)
         RETURNING id, role, content, source, question_type, created_at",
    )
    .bind(id)
    .bind(content)
    .bind(source)
    .bind(turn.stage)
    .bind(turn.converge_ready)
    .bind(&turn.covered_dimensions)
    .bind(turn.turn_count)
    .fetch_one(&mut *conn)
    .await
}

/// 學生在上一則回覆沒被聽到時接著說的話：存成獨立的一則學生訊息，回合數不變，並取得產生回覆的權利。
/// 上一則 AI 回覆確定有被聽到（`heard_chars` 大於 0）時回傳 `None`：那是新的一輪。
/// 還沒有紀錄不算聽到：cascade 併句代表它已移除回覆，回報可能還在路上。
pub(crate) async fn rejoin_message(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    content: &str,
    source: &str,
) -> Result<Option<Submitted>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let mut conversation = crate::classrooms::writable_conversation(&mut tx, user, id).await?;
    if conversation.status != "active" {
        return Err(ApiError::conversation_ended());
    }
    let turn: Option<TurnState> = sqlx::query_as(concat!(
        "UPDATE conversations SET generating_since = now()
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
        " RETURNING ",
        turn_state_columns!(),
    ))
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .fetch_optional(&mut *tx)
    .await?;
    let Some(turn) = turn else {
        return Err(ApiError::reply_in_progress());
    };
    // 離題提示就算沒被聽到，上一句也已經判斷完並退回回合數，接著說的是新的一輪
    let last: Option<(String, Option<i32>, bool)> = sqlx::query_as(concat!(
        "SELECT role, heard_chars, rules_version IS NOT DISTINCT FROM '",
        warning_version!(),
        "' FROM messages
         WHERE conversation_id = $1 ORDER BY seq DESC LIMIT 1",
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if last.is_some_and(|(role, heard, warning)| {
        role == "ai" && (warning || heard.is_some_and(|h| h > 0))
    }) {
        return Ok(None);
    }
    // 疊在未回覆訊息後面的學生訊息要有上限，避免靠反覆失敗無限累積
    let unanswered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM messages
         WHERE conversation_id = $1 AND role = 'student'
           AND seq > COALESCE((SELECT max(seq) FROM messages
                               WHERE conversation_id = $1 AND role <> 'student'), 0)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if unanswered >= MAX_UNANSWERED_STACK {
        return Err(ApiError::conflict(
            "unanswered_message",
            "上一則訊息還沒有回覆",
        ));
    }
    // 回合數不變：接著說的這則與上一則同一回合
    let m = insert_student_message(&mut tx, id, content, source, &turn).await?;
    tx.commit().await?;
    let first = reply::event(
        "message",
        serde_json::to_value(SentMessage {
            message: m,
            auto_ended: false,
        })
        .map_err(|_| ApiError::internal())?,
    );
    conversation.turn_count = turn.turn_count;
    conversation.stage = turn.stage;
    Ok(Some(Submitted::Reply {
        conversation: Box::new(conversation),
        first,
    }))
}

/// 語音辨識出來、這一輪卻沒能開始（送出被拒、辨識失敗、連線結束）的發言：存成沒有回覆的學生訊息，
/// 不產生回覆。這句話已經顯示在學生的畫面上，不存的話重整頁面就消失；存下來之後，學生可以在對話裡按「重試」。
/// 上一則學生訊息還沒有回覆時疊在後面，回合數不變（同 [`rejoin_message`]）。
pub(crate) async fn save_unsent_message(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    content: &str,
    source: &str,
    language: Option<&str>,
) -> Result<(), ApiError> {
    // 與送出訊息同樣的長度規則；呼叫端不必各自檢查
    let content = checked_content(content)?;
    let saved = match submit_message(state, user, id, content, source, language, true).await {
        Err(e) if e.code == "unanswered_message" => {
            rejoin_message(state, user, id, content, source).await?
        }
        other => Some(other?),
    };
    // 兩條路徑都順便取得了產生回覆的權利；這裡只存訊息，馬上還回去，重試才拿得到
    if let Some(Submitted::Reply { conversation, .. }) = saved {
        reply::release_generation(state, conversation.id).await;
    }
    Ok(())
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct SentMessage {
    #[serde(flatten)]
    message: Message,
    /// 這則訊息達到回合上限，對話已自動結束、總結產生中。
    auto_ended: bool,
}

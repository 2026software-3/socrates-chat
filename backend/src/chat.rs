pub mod dimension_dialogue;
pub mod reply;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::sse::Event,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    auth::RequireStudent,
    catalog::activity_store,
    chat::reply::EventStream,
    error::ApiError,
    off_topic::warning_version,
    pagination::{self, DbTime, Page, Pagination},
    summary,
};

pub const MAX_MESSAGE_CHARS: usize = 4000;
/// 還沒有回覆的學生訊息最多疊幾則（語音併句或沒能開始這一輪、先存下來的那種）。
const MAX_UNANSWERED_STACK: i64 = 5;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/conversations", get(list).post(create))
        .route("/api/conversations/{id}", get(detail).delete(remove))
        .route("/api/conversations/{id}/archive", post(archive))
        .route("/api/conversations/{id}/unarchive", post(unarchive))
        .route("/api/conversations/{id}/messages", post(send_message))
        .route(
            "/api/conversations/{id}/messages/{message_id}/edit",
            post(edit_message),
        )
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct Conversation {
    pub id: Uuid,
    /// 這位學生的第幾場對話（「TAV.」版號），從 1 起算；建立時由資料庫編號，之後不變，號碼可能不連續
    pub conversation_number: i32,
    pub activity_id: Option<Uuid>,
    pub topic_id: Option<Uuid>,
    /// 活動對話所屬的教室（取自活動，建立後不變）；從題目庫開始的個人練習為 null
    pub classroom_id: Option<Uuid>,
    /// 活動對話所屬活動目前的名稱；個人練習為 null
    pub activity_title: Option<String>,
    #[sqlx(default)]
    pub title_pending: bool,
    pub title: String,
    pub description: String,
    pub language: String,
    pub status: String,
    pub stage: i16,
    pub turn_count: i32,
    pub converge_ready: bool,
    #[serde(skip)]
    #[schema(ignore)]
    #[sqlx(default)]
    pub dimension_rules: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    /// 學生已封存：只從自己的清單隱藏（S-14）
    pub is_archived: bool,
    /// 來源教室名稱；個人練習為 null。學生看得到的教室資訊只有名稱（S-14）
    pub classroom_name: Option<String>,
    /// 來源教室已封存（顯示「已封存」）；個人練習為 false（S-14）
    pub classroom_archived: bool,
    /// 該題目目前的引導問題（S-04.8）：給 AI 提示、總結、論證樹、雷達評分用，也供詳情 API 回傳；
    /// 不隨對話列表輸出；只有單場與 AI 路徑會讀取，其他查詢不含此欄時為空。
    #[serde(skip)]
    #[schema(ignore)]
    #[sqlx(default)]
    pub guiding_questions: Vec<String>,
}

/// 來源教室名稱與封存旗標：以一次 LATERAL JOIN 取同一列教室。子查詢只輸出這兩欄，
/// 所以各處 `$tail` 裡未加表名的欄位（`id`、`created_at` 等）不會有歧義；個人練習沒有教室，
/// 名稱為 NULL、封存為 false。
macro_rules! classroom_join {
    () => {
        " LEFT JOIN LATERAL (SELECT cl.name AS classroom_name, cl.is_archived AS classroom_archived
                             FROM classrooms cl WHERE cl.id = conversations.classroom_id) src ON true "
    };
}

macro_rules! conversation_columns {
    ($title:literal) => {
        conversation_columns!(
            $title,
            "(SELECT a.title FROM activities a WHERE a.id = conversations.activity_id)"
        )
    };
    ($title:literal, $activity_title:literal) => {
        concat!(
        "SELECT id, conversation_number, activity_id, topic_id, classroom_id, ", $activity_title, " AS activity_title, ",
                $title, ", description, language, status, stage,
                turn_count, converge_ready, dimension_rules, created_at,
                COALESCE((SELECT MAX(created_at) FROM messages WHERE conversation_id = conversations.id), conversations.created_at) AS updated_at,
                ended_at,
                archived_at IS NOT NULL AS is_archived,
                src.classroom_name, src.classroom_archived IS TRUE AS classroom_archived")
    };
}

/// 列表與單場共用的欄位；不讀題目的引導問題（列表不輸出，省掉每列一次子查詢）。
macro_rules! conversation_select {
    ($tail:literal) => {
        concat!(
            conversation_columns!("title"),
            " FROM conversations",
            classroom_join!(),
            $tail
        )
    };
}

/// 同 [`conversation_select`]，另外取出題目給 AI 用的引導問題（S-04.8，含無引導問題時的說明回退）。
/// 只給 AI 路徑與單場讀取用。
macro_rules! conversation_select_with_guiding {
    ($tail:literal) => {
        concat!(
            conversation_columns!("title"),
            ", COALESCE((SELECT ARRAY(SELECT COALESCE(t.translations -> conversations.language ->> ('q:' || question), question) FROM unnest(t.guiding_questions) WITH ORDINALITY AS q(question, pos) ORDER BY pos) FROM topics t WHERE t.id = conversations.topic_id), '{}') AS guiding_questions FROM conversations",
            classroom_join!(),
            $tail
        )
    };
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct Message {
    pub id: Uuid,
    pub role: String,
    pub content: String,
    pub source: String,
    pub question_type: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// 對話分頁；只給 OpenAPI 描述（泛型的 `Page<T>` 會把項目欄位展開，無法 `$ref`）。
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(crate) struct ConversationPage {
    items: Vec<Conversation>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ConversationQuery {
    language: Option<String>,
    #[serde(flatten)]
    page: Pagination,
    archived: Option<String>,
    activity_id: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewConversation {
    /// 活動對話的來源；只提供題目時建立個人練習。
    activity_id: Option<Uuid>,
    /// 活動中的題目，必須屬於該活動；不帶活動時為個人練習題目。舊客戶端只帶活動時暫用第一題。
    topic_id: Option<Uuid>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Detail {
    #[serde(flatten)]
    conversation: Conversation,
    messages: Vec<Message>,
    /// AI 回覆正在產生；可用 `GET /api/conversations/{id}/stream` 接上
    generating: bool,
    /// 伺服器端語音對話已啟用，可連 `GET /api/conversations/{id}/voice`
    voice_realtime: bool,
    /// 該題目目前的引導問題（S-04.8）；題目已不存在或沒有引導問題時為空
    guiding_questions: Vec<String>,
    /// 請學生考慮結束討論（與 SSE `done` 的 `suggest_end` 相同）：已達 AI 可收尾的條件（維度對話含六維覆蓋），或 AI 已道別但對話未結束
    suggest_end: bool,
}

#[utoipa::path(
    post,
    path = "/api/conversations",
    tag = "conversations",
    summary = "開始對話（活動或題目）",
    request_body = NewConversation,
    responses((status = 201, description = "對話", body = Conversation), (status = 400, description = "invalid_conversation_source：來源不可用，含題目不屬於活動、活動不存在、未發布、已封存、不在開放期間、所在教室已封存，或學生不在活動所屬教室的名單內（不區分原因）", body = crate::error::ErrorBody), (status = 409, description = "activity_already_started", body = crate::error::ErrorBody))
)]
pub(crate) async fn create(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Json(b): Json<NewConversation>,
) -> Result<(StatusCode, Json<Conversation>), ApiError> {
    // 活動列以 FOR SHARE 鎖住到交易結束：教師修改活動題目清單時會鎖同一列再檢查有沒有對話，
    // 所以新對話與題目變更不會同時成立（S-04.7）。
    let mut tx = state.pool.begin().await?;
    // 活動必須在學生所屬教室的名單內；不在名單內與不存在的活動回應相同（不外露資源是否存在，S-14）。
    type Source = (Option<Uuid>, Option<Uuid>, Option<Uuid>, String, String);
    let source: Option<Source> =
        match (b.activity_id, b.topic_id) {
            (Some(a), topic_id) => {
                activity_store::find_startable_topic(&mut tx, a, cu.user.id, topic_id)
                    .await?
                    .map(|s| {
                        (
                            Some(s.id),
                            Some(s.topic_id),
                            Some(s.classroom_id),
                            s.title,
                            s.description,
                        )
                    })
            }
            (None, Some(t)) => sqlx::query_as(
                "SELECT id, title, description FROM topics WHERE id = $1 AND is_active",
            )
            .bind(t)
            .fetch_optional(&mut *tx)
            .await?
            .map(|(id, title, desc): (Uuid, String, String)| (None, Some(id), None, title, desc)),
            (None, None) => {
                return Err(ApiError::bad_request(
                    "invalid_conversation_source",
                    "請選擇活動或題目",
                ));
            }
        };
    let Some((activity_id, topic_id, classroom_id, title, description)) = source else {
        return Err(ApiError::bad_request(
            "invalid_conversation_source",
            "活動或題目不可用",
        ));
    };
    // 每位學生在每個活動的每個題目至多一場對話；唯一索引也涵蓋並行請求。
    // 新列經由與列表、單場相同的 SELECT 讀回，輸出欄位只有一份定義。
    let created = sqlx::query_as(concat!(
        "WITH conversations AS (
            INSERT INTO conversations (user_id, activity_id, topic_id, classroom_id, title, description, language, dimension_rules)
            VALUES ($1, $2, $3, $4, $5, $6, $7, COALESCE((SELECT radar_scale = 'stance' FROM topics WHERE id=$3),false))
            RETURNING *
         ) ",
        conversation_select!("")
    ))
    .bind(cu.user.id)
    .bind(activity_id)
    .bind(topic_id)
    .bind(classroom_id)
    .bind(title)
    .bind(description)
    .bind(&cu.user.language)
    .fetch_one(&mut *tx)
    .await;
    let c: Conversation = match created {
        Ok(c) => c,
        Err(sqlx::Error::Database(e))
            if e.constraint() == Some("conversations_user_activity_uniq") =>
        {
            return Err(ApiError::conflict(
                "activity_already_started",
                "這個活動的題目你已經開始過了",
            ));
        }
        Err(e) => return Err(e.into()),
    };
    let dynamic = state.config.exploration_dynamic_for(classroom_id);
    if state.config.exploration_shadow || dynamic {
        // staging A/B：分組在建立時決定並寫進狀態，之後的回合照紀錄走，不再看設定
        let (strategy, assignment) = state.config.strategy_for_new_conversation(c.id);
        crate::exploration_store::initialize_assigned(
            &mut tx,
            c.id,
            &state.config.exploration_parameters,
            dynamic,
            strategy,
            assignment,
        )
        .await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(c)))
}

#[utoipa::path(
    get,
    path = "/api/conversations",
    tag = "conversations",
    summary = "我的對話列表（不含訊息）",
    params(("language" = Option<String>, Query, description = "題名顯示語言"), ("limit" = Option<u16>, Query, description = "1–200，預設 50"), ("cursor" = Option<String>, Query, description = "前頁 next_cursor"), ("archived" = Option<bool>, Query, description = "true 只列已封存的對話；預設只列未封存的"), ("activity_id" = Option<Uuid>, Query, description = "只列這個活動的對話")),
    responses((status = 200, description = "對話分頁，依 updated_at DESC, id ASC（無訊息時以 created_at 代替）", body = ConversationPage), (status = 400, description = "invalid_limit / invalid_cursor / invalid_archived / invalid_activity_id", body = crate::error::ErrorBody))
)]
pub(crate) async fn list(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Query(query): Query<ConversationQuery>,
) -> Result<Json<Page<Conversation>>, ApiError> {
    let archived = pagination::parse_archived(query.archived.as_deref())?;
    let language = crate::catalog::display_language(query.language.as_deref(), &cu.user.language)?;
    let query_activity = query.activity_id;
    let query = query.page;
    let limit = query.limit()?;
    let cursor: Option<(DbTime, Uuid)> = query.cursor("conversations")?;
    let (after_time, after_id) = cursor.unzip();
    let activity =
        match query_activity.as_deref() {
            Some(raw) => Some(Uuid::parse_str(raw).map_err(|_| {
                ApiError::bad_request("invalid_activity_id", "activity_id 格式不正確")
            })?),
            None => None,
        };
    let rows = sqlx::query_as(concat!(
        "SELECT id, conversation_number, activity_id, topic_id, classroom_id,
                (SELECT COALESCE(a.translations -> ($7::text) ->> 'title', a.title)
                 FROM activities a WHERE a.id = conversations.activity_id) AS activity_title,
                COALESCE(topic.translated, conversations.title) AS title,
                description, language, status, stage,
                turn_count, converge_ready, dimension_rules, conversations.created_at,
                COALESCE(last_msg.last_created_at, conversations.created_at) AS updated_at,
                ended_at,
                archived_at IS NOT NULL AS is_archived,
                src.classroom_name, src.classroom_archived IS TRUE AS classroom_archived,
                ($7 <> 'zh-TW' AND topic.original IS NOT NULL AND topic.translated IS NULL) AS title_pending
         FROM conversations
         LEFT JOIN LATERAL (SELECT m.created_at AS last_created_at FROM messages m WHERE m.conversation_id = conversations.id ORDER BY m.created_at DESC LIMIT 1) last_msg ON true
         LEFT JOIN LATERAL (SELECT t.title AS original, t.translations -> ($7::text) ->> 'title' AS translated FROM topics t WHERE t.id = conversations.topic_id) topic ON true ",
        classroom_join!(),
        "WHERE user_id = $1 AND (archived_at IS NOT NULL) = $2
           AND ($3::uuid IS NULL OR activity_id = $3)
           AND (
                $4::timestamptz IS NULL OR
                COALESCE(last_msg.last_created_at, conversations.created_at) < $4 OR
                (COALESCE(last_msg.last_created_at, conversations.created_at) = $4 AND id > $5)
           )
         ORDER BY updated_at DESC, id ASC LIMIT $6"
    ))
    .bind(cu.user.id)
    .bind(archived)
    .bind(activity)
    .bind(after_time)
    .bind(after_id)
    .bind((limit + 1) as i64)
    .bind(language)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(pagination::page(
        rows,
        limit,
        "conversations",
        |row: &Conversation| (row.updated_at, row.id),
    )?))
}

/// 取得「自己的」對話；別人的或不存在的一律 404。
pub async fn owned_conversation(
    state: &AppState,
    user_id: Uuid,
    id: Uuid,
) -> Result<Conversation, ApiError> {
    owned_conversation_in(&state.pool, user_id, id).await
}

pub(crate) async fn owned_conversation_in<'e>(
    conn: impl sqlx::PgExecutor<'e>,
    user_id: Uuid,
    id: Uuid,
) -> Result<Conversation, ApiError> {
    sqlx::query_as(conversation_select_with_guiding!(
        "WHERE id = $1 AND user_id = $2"
    ))
    .bind(id)
    .bind(user_id)
    .fetch_optional(conn)
    .await?
    .ok_or_else(ApiError::not_found)
}

/// 學生實際聽到的訊息內容與條件：被打斷的語音回覆只算聽到的部分，一個字都沒聽到就不算存在。
/// 給學生看的、給 AI 的上下文與總結都要用這一組，才會是同一份歷史。
macro_rules! heard_content {
    () => {
        "CASE WHEN heard_chars IS NULL THEN content
              ELSE rtrim(left(content, heard_chars)) END"
    };
}
macro_rules! heard_only {
    () => {
        "heard_chars IS DISTINCT FROM 0"
    };
}
pub(crate) use {heard_content, heard_only};

pub async fn load_messages(
    state: &AppState,
    conversation_id: Uuid,
) -> Result<Vec<Message>, ApiError> {
    Ok(sqlx::query_as(concat!(
        "SELECT id, role, ",
        heard_content!(),
        " AS content, source, question_type, created_at FROM messages
         WHERE conversation_id = $1 AND ",
        heard_only!(),
        " ORDER BY seq",
    ))
    .bind(conversation_id)
    .fetch_all(&state.pool)
    .await?)
}

/// 給 AI 產生回覆用的歷史：被打斷的語音回覆保留完整內容，一個字都沒聽到的也算 AI 問過，
/// 不然 AI 會忘記自己問過什麼而反覆重問（2026-12-10 需求方決定，取代原本 AI 只看聽到的部分）。
/// 例外是結尾、後面沒有學生訊息的沒聽到回覆：它會被重新產生取代，不算 AI 說過的話。
/// 畫面、API 與總結仍只用聽到的部分（`load_messages`）。
pub async fn load_ai_history(
    state: &AppState,
    conversation_id: Uuid,
) -> Result<Vec<Message>, ApiError> {
    Ok(sqlx::query_as(concat!(
        "SELECT id, role, content, source, question_type, created_at FROM (
             SELECT *, lead(role) OVER (ORDER BY seq) AS next_role
             FROM messages s WHERE conversation_id = $1
               AND rules_version IS DISTINCT FROM '",
        warning_version!(),
        "'
               AND (role <> 'student' OR (
                   SELECT a.rules_version FROM messages a
                   WHERE a.conversation_id = $1 AND a.role = 'ai' AND a.seq > s.seq
                   ORDER BY a.seq LIMIT 1
               ) IS DISTINCT FROM '",
        warning_version!(),
        "')
         ) m
         WHERE ",
        heard_only!(),
        " OR next_role = 'student' ORDER BY seq",
    ))
    .bind(conversation_id)
    .fetch_all(&state.pool)
    .await?)
}

/// 單場詳情專用查詢：單次 LATERAL JOIN 同時取出題名翻譯與引導問題，避免 `detail` 再多跑一趟 `topics` 查詢。
async fn owned_conversation_for_display(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    id: Uuid,
    language: &str,
) -> Result<Conversation, ApiError> {
    sqlx::query_as(concat!(
        conversation_columns!(
            "CASE WHEN $3 <> 'zh-TW' AND topic.topic_exists IS NOT NULL
                  THEN COALESCE(topic.translations -> ($3::text) ->> 'title', conversations.title)
                  ELSE conversations.title END AS title"
        ),
        ", ($3 <> 'zh-TW' AND topic.topic_exists IS NOT NULL
            AND topic.translations -> ($3::text) ->> 'title' IS NULL) AS title_pending,
           COALESCE(
               ARRAY(
                   SELECT COALESCE(topic.translations -> conversations.language ->> ('q:' || question), question)
                   FROM unnest(topic.guiding_questions) WITH ORDINALITY AS q(question, pos)
                   ORDER BY pos
               ),
               '{}'
           ) AS guiding_questions
         FROM conversations
         LEFT JOIN LATERAL (
             SELECT t.id AS topic_exists, t.translations, t.guiding_questions
             FROM topics t WHERE t.id = conversations.topic_id
         ) topic ON true ",
        classroom_join!(),
        "WHERE id = $1 AND user_id = $2",
    ))
    .bind(id)
    .bind(user_id)
    .bind(language)
    .fetch_optional(pool)
    .await?
    .ok_or_else(ApiError::not_found)
}
#[utoipa::path(
    get,
    path = "/api/conversations/{id}",
    tag = "conversations",
    summary = "對話與全部訊息",
    params(("id" = Uuid, Path, description = "對話 ID"), ("language" = Option<String>, Query, description = "題名顯示語言")),
    responses((status = 200, description = "對話與訊息", body = Detail))
)]
pub(crate) async fn detail(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<crate::catalog::CatalogLanguage>,
) -> Result<Json<Detail>, ApiError> {
    let language = crate::catalog::display_language(query.language.as_deref(), &cu.user.language)?;
    // 依序讀取對話、是否正在產生、訊息：對話列（收斂狀態等）一定不比訊息新，
    // 回覆若在讀取之間完成，訊息裡已有它，前端就不會誤判成還沒回覆或提早顯示可以結束。
    let mut conversation =
        owned_conversation_for_display(&state.pool, cu.user.id, id, language).await?;
    let generating = state.live.is_live(id);
    let (messages, voice_realtime) =
        tokio::join!(load_messages(&state, id), voice_realtime_available(&state));
    let messages = messages?;
    let suggest_end =
        crate::chat::reply::current_suggest_end(&state.pool, &conversation, messages.last())
            .await?;
    let guiding_questions = std::mem::take(&mut conversation.guiding_questions);
    Ok(Json(Detail {
        conversation,
        messages,
        generating,
        voice_realtime,
        guiding_questions,
        suggest_end,
    }))
}

/// 即時語音可不可用：有健康的獨立語音節點（S-21），或內建引擎／舊 cascade 節點可用。
async fn voice_realtime_available(state: &AppState) -> bool {
    if state
        .voice_service_nodes
        .session_available(&state.pool)
        .await
    {
        return true;
    }
    match &state.voice_engine {
        // 池化的引擎要 ASR 與 TTS 各有健康節點；注入的假實作（測試）沒有池，視為可用
        Some(engine) => {
            !engine.is_pooled() || state.voice_service_nodes.available(&state.pool).await
        }
        None => state.voice_nodes.any_available(state).await,
    }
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
    responses((status = 200, description = "text/event-stream。事件依序：message（保存好的學生訊息，含 auto_ended）；若未達回合上限再接 delta {text}* 與 done {message_id, question_type, stage, suggest_end} 或 error {code}", content_type = "text/event-stream", body = String), (status = 400, description = "invalid_message / invalid_source / invalid_language", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived / conversation_ended / reply_in_progress", body = crate::error::ErrorBody))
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
    description = "刪除所選訊息之後的所有訊息，對話狀態與回合數恢復成送出所選訊息當時，所選訊息改為修改後的內容（時間改為現在、來源改為 text），再串流新的回覆。任何檢查失敗都不刪除訊息。回覆失敗時回退已完成，可用 `GET /api/conversations/{id}/stream` 重試。",
    params(
        ("id" = Uuid, Path, description = "對話 ID"),
        ("message_id" = Uuid, Path, description = "所選的學生訊息 ID")
    ),
    request_body = EditedMessage,
    responses(
        (status = 200, description = "text/event-stream。事件依序：message（改寫好的學生訊息，auto_ended 一律為 false）、delta {text}* 與 done {message_id, question_type, stage, suggest_end} 或 error {code}", content_type = "text/event-stream", body = String),
        (status = 400, description = "invalid_message / invalid_language", body = crate::error::ErrorBody),
        (status = 404, description = "not_found：對話或訊息不存在，或不屬於自己", body = crate::error::ErrorBody),
        (status = 409, description = "classroom_archived / conversation_ended / reply_in_progress / message_not_editable（AI 訊息或功能上線前的訊息）/ conversation_changed（畫面已過期，請重新載入）", body = crate::error::ErrorBody)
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
    let (conversation, first) = rewind(&state, cu.user.id, id, edit).await?;
    reply::begin_stream(state, cu.user.id, conversation, first).await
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

/// 回退＝編輯（S-02.5）：在同一個交易內取得產生回覆的權利、刪除所選訊息之後的所有訊息、
/// 恢復送出所選訊息當時的對話狀態與回合數，並改寫所選訊息。回傳已反映恢復後狀態的對話，
/// 與串流的第一個事件（改寫好的學生訊息）。任何檢查失敗都整個回滾，不刪除訊息、也不佔住回覆。
async fn rewind(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    edit: Edit<'_>,
) -> Result<(Conversation, Event), ApiError> {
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
    // Cascade deletes remove the discarded evaluations and jobs, not the registry.
    crate::exploration_store::repair::reset_first_edit(&mut tx, id, target.seq).await?;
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
    tx.commit().await?;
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
    Ok((conversation, first))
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
    // 回合數、階段與這一回合的語言取自上面鎖住該列的 UPDATE；其餘欄位建立後不變，不必重新查詢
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

/// [`TurnState`] 的欄位，接在 `RETURNING` 後面。
macro_rules! turn_state_columns {
    () => {
        "turn_count, stage, (dimension_rules OR EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active')) AS dimension_rules, converge_ready, covered_dimensions, language"
    };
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
                    generating_since = CASE WHEN NOT dimension_rules AND NOT EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active') AND turn_count + 1 >= $3 THEN NULL ELSE now() END,
                    status = CASE WHEN NOT dimension_rules AND NOT EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active') AND turn_count + 1 >= $3 THEN 'ended' ELSE status END,
                    ended_at = CASE WHEN NOT dimension_rules AND NOT EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active') AND turn_count + 1 >= $3 THEN now() ELSE ended_at END
             WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
        "    RETURNING turn_count, stage, (dimension_rules OR EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active')) AS dimension_rules, converge_ready, covered_dimensions, language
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
    // 達回合上限時不產生回覆，所以不 claim，讓後面的結束對話可以進行
    let turn: Option<TurnState> = sqlx::query_as(concat!(
        "UPDATE conversations SET turn_count = turn_count + 1,
                language = COALESCE($4, language),
                generating_since = CASE WHEN NOT dimension_rules AND NOT EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active') AND turn_count + 1 >= $3 THEN NULL ELSE now() END
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
        " RETURNING turn_count, stage, (dimension_rules OR EXISTS (SELECT 1 FROM exploration_states x WHERE x.conversation_id=$1 AND x.mode='local_active')) AS dimension_rules, converge_ready, covered_dimensions, language",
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
    let content = content.trim();
    if content.is_empty() || content.chars().count() > MAX_MESSAGE_CHARS {
        return Err(ApiError::invalid_message());
    }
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

#[utoipa::path(
    delete,
    path = "/api/conversations/{id}",
    tag = "conversations",
    summary = "刪除我的對話",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 204, description = "已刪除"))
)]
pub(crate) async fn remove(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    // 刪除自己的對話不受教室封存限制（S-14）
    let r = sqlx::query("DELETE FROM conversations WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(cu.user.id)
        .execute(&state.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn set_archived(
    state: &AppState,
    user: Uuid,
    id: Uuid,
    archived: bool,
) -> Result<StatusCode, ApiError> {
    // 封存只是自己清單的顯示狀態，不受教室封存限制，也不影響教師端與點數
    let r = sqlx::query(
        "UPDATE conversations SET archived_at = CASE WHEN $3 THEN COALESCE(archived_at, now()) END
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .bind(archived)
    .execute(&state.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/api/conversations/{id}/archive",
    tag = "conversations",
    summary = "封存我的對話（只從我的清單隱藏，可復原）",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 204, description = "已封存"), (status = 404, description = "not_found", body = crate::error::ErrorBody))
)]
pub(crate) async fn archive(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    set_archived(&state, cu.user.id, id, true).await
}

#[utoipa::path(
    post,
    path = "/api/conversations/{id}/unarchive",
    tag = "conversations",
    summary = "復原已封存的對話",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 204, description = "已復原"), (status = 404, description = "not_found", body = crate::error::ErrorBody))
)]
pub(crate) async fn unarchive(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    set_archived(&state, cu.user.id, id, false).await
}

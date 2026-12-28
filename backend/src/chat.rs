pub mod dimension_dialogue;
pub mod opening;
pub mod reply;
mod turns;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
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
    error::{ApiError, is_unique_violation},
    off_topic::warning_version,
    pagination::{self, DbTime, Page, Pagination},
};

pub(crate) use turns::{
    __path_edit_message, __path_send_message, Submitted, edit_message, rejoin_message,
    save_unsent_message, send_message, submit_message,
};

pub const MAX_MESSAGE_CHARS: usize = 4000;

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
    /// 三階段對話目前的追問階段：給 AI 提示與回退用，不隨 API 輸出
    #[serde(skip)]
    #[schema(ignore)]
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
            "(SELECT a.title FROM activities a WHERE a.id = conversations.activity_id)",
            "COALESCE((SELECT MAX(created_at) FROM messages WHERE conversation_id = conversations.id), conversations.created_at)"
        )
    };
    ($title:literal, $activity_title:literal, $updated_at:literal) => {
        concat!(
            "SELECT id, conversation_number, activity_id, topic_id, classroom_id, ",
            $activity_title,
            " AS activity_title, ",
            $title,
            ", description, language, status, stage,
                turn_count, converge_ready, dimension_rules, conversations.created_at, ",
            $updated_at,
            " AS updated_at,
                ended_at,
                archived_at IS NOT NULL AS is_archived,
                src.classroom_name, src.classroom_archived IS TRUE AS classroom_archived"
        )
    };
}

/// 列表與單場共用的欄位；不讀題目的引導問題。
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
        Err(ref e) if is_unique_violation(e, Some("conversations_user_activity_uniq")) => {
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
        conversation_columns!(
            "COALESCE(topic.translated, conversations.title) AS title",
            "(SELECT COALESCE(a.translations -> ($7::text) ->> 'title', a.title)
              FROM activities a WHERE a.id = conversations.activity_id)",
            "COALESCE(last_msg.last_created_at, conversations.created_at)"
        ),
        ", ($7 <> 'zh-TW' AND topic.original IS NOT NULL AND topic.translated IS NULL) AS title_pending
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

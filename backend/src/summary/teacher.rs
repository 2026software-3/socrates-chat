use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    ai::job_store,
    auth::{RequireTeacher, store::display_name_sql},
    chat::{Message, load_messages},
    classrooms::{ClassroomFilter, filtered_classroom},
    error::{ApiError, db_error_class},
    observability::diagnostics::{self, AiActivity},
    pagination::{self, DbTime, Page, Pagination},
    summary::{
        MASKED,
        translation::{via_ai, via_google},
    },
};

#[derive(Serialize, FromRow, utoipa::ToSchema)]
pub(crate) struct TeacherInsights {
    conversation_id: Uuid,
    /// missing、pending、failed 或 ready。只有 ready 有總結內容。
    status: String,
    /// 學生的主要立場
    stance: Option<String>,
    /// 支持立場的核心理由
    reasons: Option<String>,
    /// 最終主張，舊總結可能沒有
    claim: Option<String>,
}

/// 教師只讀自己教室的已結束活動對話。總結與原文分開讀取，互不影響。
#[utoipa::path(
    get,
    path = "/api/summaries/{id}/insights",
    tag = "summaries",
    summary = "讀取單場已結束活動對話的立場、理由與主張",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses(
        (status = 200, description = "已保存的總結，管理者的敏感欄位以 message 遮蔽", body = TeacherInsights),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn teacher_insights(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    // 只取教師總結列表已有的欄位。管理者（含兼任教師）在資料庫端即遮蔽。
    let summary: TeacherInsights = sqlx::query_as(
        "SELECT c.id AS conversation_id, COALESCE(s.status, 'missing') AS status,
                CASE WHEN s.status IS DISTINCT FROM 'ready' THEN NULL
                     WHEN $2 THEN $4 ELSE s.stance END AS stance,
                CASE WHEN s.status IS DISTINCT FROM 'ready' THEN NULL
                     WHEN $2 THEN $4 ELSE s.reasons END AS reasons,
                CASE WHEN s.status IS DISTINCT FROM 'ready' THEN NULL
                     WHEN $2 THEN $4 ELSE s.claim END AS claim
         FROM conversations c
         JOIN classrooms cl ON cl.id = c.classroom_id AND ($2 OR cl.created_by = $3)
         LEFT JOIN summaries s ON s.conversation_id = c.id
         WHERE c.id = $1 AND c.activity_id IS NOT NULL
           AND c.status = 'ended' AND c.ended_at IS NOT NULL",
    )
    .bind(id)
    .bind(cu.roles.admin)
    .bind(cu.user.id)
    .bind(MASKED)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(summary),
    ))
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub(crate) struct SummaryRow {
    conversation_id: Uuid,
    /// 對話所屬的教室
    classroom_id: Uuid,
    /// 對話所屬的活動 ID（個人練習為 None）
    activity_id: Option<Uuid>,
    /// 對話所屬的題目 ID；個人練習為 None，題目被刪除後也會變成 None
    topic_id: Option<Uuid>,
    /// 該學生是否已完成該活動內的全部題目（S-04.7、F-29.3）；非活動對話為 false
    activity_completed: bool,
    title: String,
    ended_at: DateTime<Utc>,
    /// 排序與游標用，不輸出
    #[serde(skip)]
    completed_at: DateTime<Utc>,
    /// 學生的使用者 UUID（`?student=` 篩選與學生頁連結用這個），不是學號
    student_user_id: Uuid,
    /// 學號（大寫）；管理者不遮蔽（S-01.4、S-02.2）
    student_number: Option<String>,
    student_name: Option<String>,
    student_email: Option<String>,
    /// 對話建立時快照的原文語言。
    language: String,
    stance: Option<String>,
    reasons: Option<String>,
    claim: Option<String>,
    #[sqlx(json(nullable))]
    translation: Option<SummaryTranslation>,
    translation_pending: bool,
}

#[derive(Debug, Deserialize, Serialize, FromRow, utoipa::ToSchema)]
pub struct SummaryTranslation {
    language: String,
    stance: String,
    reasons: String,
}

/// 教師明確要求時，僅把自己教室內既有總結的兩個欄位翻成教師目前的介面語言。
/// 不讀取也不送出對話原文、學生姓名或電子郵件；管理者介面維持敏感欄位遮蔽，不提供翻譯。
///
/// 翻譯是背景工作（S-20）：同語言與已保存的譯文立即回 200；否則登記工作回 202，翻譯與保存在背景完成，
/// 切頁不會中斷。完成後再呼叫一次同一個端點，就會以 200 拿到保存的譯文。
/// 已有進行中的同一翻譯時回 202 與那一筆工作。
#[utoipa::path(
    post,
    path = "/api/summaries/{id}/translation",
    tag = "summaries",
    summary = "按需翻譯一筆學生總結（不含對話原文，背景工作）",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses(
        (status = 200, description = "翻譯結果（同語言或已保存）", body = SummaryTranslation),
        (status = 202, description = "已開始背景翻譯；用 `GET /api/ai-jobs/{id}` 查詢", body = crate::ai::jobs::JobAccepted),
        (status = 429, description = "翻譯太頻繁（too_many_translations）", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn translate(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<axum::response::Response, ApiError> {
    if cu.roles.admin {
        return Err(ApiError::no_permission());
    }
    let source: Option<(String, String, String, Uuid)> = sqlx::query_as(
        "SELECT s.stance, s.reasons, c.language, cl.id
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         JOIN classrooms cl ON cl.id = c.classroom_id AND cl.created_by = $2
         WHERE s.conversation_id = $1 AND s.status = 'ready'",
    )
    .bind(id)
    .bind(cu.user.id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((stance, reasons, source_language, classroom)) = source else {
        return Err(ApiError::not_found());
    };
    let language = cu.user.language;
    if language == source_language {
        return Ok(Json(SummaryTranslation {
            language,
            stance,
            reasons,
        })
        .into_response());
    }
    if let Some(stored) = stored_translation(&state.pool, id, &language).await? {
        return Ok(Json(stored).into_response());
    }
    let Some(slot) = state.translation_limit.try_acquire(cu.user.id) else {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_translations",
            "翻譯太頻繁，請稍後再試",
        ));
    };
    let scope_key = format!("summary_translation_view:{}:{id}:{language}", cu.user.id);
    let scope = serde_json::json!({ "conversation_id": id, "classroom_id": classroom });
    let registered = job_store::register(
        &state.pool,
        cu.user.id,
        "summary_translation_view",
        &scope_key,
        &scope,
        state.config.generation_stale_secs(),
    )
    .await;
    let job = match registered {
        Ok(job_store::Registered::New(job)) => job,
        Ok(job_store::Registered::Existing(job)) => {
            state.translation_limit.refund(cu.user.id, slot);
            return Ok((
                StatusCode::ACCEPTED,
                Json(crate::ai::jobs::JobAccepted::pending(job)),
            )
                .into_response());
        }
        Err(e) => {
            state.translation_limit.refund(cu.user.id, slot);
            return Err(e.into());
        }
    };
    let task = TranslateTask {
        job,
        user: cu.user.id,
        classroom,
        conversation: id,
        source_language,
        language,
        stance,
        reasons,
        slot,
    };
    tokio::spawn(diagnostics::inherit_request(run_translation(state, task)));
    Ok((
        StatusCode::ACCEPTED,
        Json(crate::ai::jobs::JobAccepted::pending(job)),
    )
        .into_response())
}

async fn stored_translation(
    pool: &sqlx::PgPool,
    id: Uuid,
    language: &str,
) -> Result<Option<SummaryTranslation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT language, stance, reasons FROM summary_translations
         WHERE conversation_id = $1 AND language = $2 AND stance IS NOT NULL",
    )
    .bind(id)
    .bind(language)
    .fetch_optional(pool)
    .await
}

struct TranslateTask {
    job: Uuid,
    user: Uuid,
    classroom: Uuid,
    conversation: Uuid,
    source_language: String,
    language: String,
    stance: String,
    reasons: String,
    slot: std::time::Instant,
}

async fn run_translation(state: AppState, task: TranslateTask) {
    crate::observability::telemetry::in_component_span(
        "background_job",
        "summary_translation",
        async {
            let job_metric = state.metrics.track_background_job("summary_translation");
            if !job_store::try_start(&state.pool, task.job).await {
                state.translation_limit.refund(task.user, task.slot);
                job_metric.finish("failed");
                return;
            }
            let outcome = translate_and_store(&state, &task).await;
            let status = if outcome.is_ok() { "ok" } else { "failed" };
            let finished = match outcome {
                Ok(()) => {
                    job_store::finish_ready(&state.pool, task.job, &serde_json::json!({})).await
                }
                Err(code) => {
                    state.translation_limit.refund(task.user, task.slot);
                    job_store::finish_failed(&state.pool, task.job, code).await
                }
            };
            if let Err(e) = finished {
                tracing::error!(class = %db_error_class(&e), "translation job bookkeeping failed");
            }
            job_metric.finish(status);
        },
    )
    .await;
}

async fn translate_and_store(state: &AppState, task: &TranslateTask) -> Result<(), &'static str> {
    let [stance, reasons] = [task.stance.clone(), task.reasons.clone()].map(crate::ai::pii::mask);
    let fields = [&*stance, &*reasons];
    let language = task.language.as_str();
    let translated = if let Some(translation) =
        via_google(state, &task.source_language, language, fields).await
    {
        translation
    } else {
        let usage_slot = state
            .charge_ai(task.user)
            .map_err(|_| "ai_usage_exceeded")?;
        let translation =
            AiActivity::new("summary_translation", Some(task.user), Some(task.classroom))
                .run(
                    state,
                    (!state.config.openai_model.is_empty())
                        .then_some(state.config.openai_model.as_str()),
                    0,
                    async { via_ai(state, language, fields).await },
                )
                .await;
        let Ok(translation) = translation else {
            state.refund_ai(task.user, usage_slot);
            return Err("ai_unavailable");
        };
        translation
    };
    sqlx::query(
        "INSERT INTO summary_translations (conversation_id, language, stance, reasons, completed_at)
         SELECT conversation_id, $2, $3, $4, clock_timestamp() FROM summaries
         WHERE conversation_id = $1 AND status = 'ready'
         ON CONFLICT (conversation_id, language) DO UPDATE
         SET stance = EXCLUDED.stance, reasons = EXCLUDED.reasons, attempt_token = NULL,
             completed_at = EXCLUDED.completed_at
         WHERE summary_translations.stance IS NULL",
    )
    .bind(task.conversation)
    .bind(language)
    .bind(translated.stance)
    .bind(translated.reasons)
    .execute(&state.pool)
    .await
    .map_err(|e| {
        tracing::error!(class = %db_error_class(&e), "translation write failed");
        "internal"
    })?;
    Ok(())
}

/// 教師唯讀檢視的對話原文：對話本身的識別資訊加上全部訊息。
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub(crate) struct ConversationTranscript {
    conversation_id: Uuid,
    classroom_id: Uuid,
    title: String,
    language: String,
    ended_at: DateTime<Utc>,
    /// 對話實際回合數，語音接話可能同一回合有多則學生訊息。
    turn_count: i32,
    /// 學生的使用者 UUID，不是學號
    student_user_id: Uuid,
    student_name: Option<String>,
    messages: Vec<Message>,
}

#[derive(FromRow)]
struct TranscriptHead {
    classroom_id: Uuid,
    title: String,
    language: String,
    ended_at: DateTime<Utc>,
    turn_count: i32,
    student_user_id: Uuid,
    student_name: Option<String>,
}

/// 自己管理的教室內、已結束的活動對話的完整訊息（唯讀）。
/// 個人練習、進行中的對話、他人教室的對話與不存在的 ID 一律 404，不區分原因（S-02.1、S-14）。
/// 管理者看到的訊息內容一律是 `message`（S-02.2）。此處不呼叫 AI，也不記錄訊息內容。
#[utoipa::path(
    get,
    path = "/api/summaries/{id}/messages",
    tag = "summaries",
    summary = "教室內學生已結束對話的完整訊息（唯讀；不含個人練習）",
    params(("id" = Uuid, Path, description = "對話 ID"), ("language" = Option<String>, Query, description = "題名顯示語言")),
    responses((status = 200, description = "對話與全部訊息；管理者的 content 一律是 message", body = ConversationTranscript), crate::error::CommonErrors)
)]
pub(crate) async fn transcript(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<crate::catalog::CatalogLanguage>,
) -> Result<Json<ConversationTranscript>, ApiError> {
    let language = crate::catalog::display_language(query.language.as_deref(), &cu.user.language)?;
    // 內連接教室：classroom_id 為空的個人練習無法被比對到
    let head: TranscriptHead = sqlx::query_as(concat!(
        "SELECT c.classroom_id,
                COALESCE(topic.translations -> ($4::text) ->> 'title', c.title) AS title,
                c.language, c.ended_at, c.turn_count,
                u.id AS student_user_id, ",
        display_name_sql!("u"),
        " AS student_name
         FROM conversations c
         JOIN classrooms cl ON cl.id = c.classroom_id AND ($2 OR cl.created_by = $3)
         JOIN users u ON u.id = c.user_id
         LEFT JOIN topics topic ON topic.id = c.topic_id
         WHERE c.id = $1 AND c.ended_at IS NOT NULL"
    ))
    .bind(id)
    .bind(cu.roles.admin)
    .bind(cu.user.id)
    .bind(language)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let mut messages = load_messages(&state, id).await?;
    // 管理者身分優先：訊息屬敏感欄位，即使同一帳號也是教師（S-02.2）
    if cu.roles.admin {
        for m in &mut messages {
            m.content = MASKED.into();
        }
    }
    Ok(Json(ConversationTranscript {
        conversation_id: id,
        classroom_id: head.classroom_id,
        title: head.title,
        language: head.language,
        ended_at: head.ended_at,
        turn_count: head.turn_count,
        student_user_id: head.student_user_id,
        student_name: head.student_name,
        messages,
    }))
}

/// 總結分頁；只給 OpenAPI 描述（泛型的 `Page<T>` 會把項目欄位展開，無法 `$ref`）。
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(crate) struct SummaryPage {
    items: Vec<SummaryRow>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct SummaryQuery {
    language: Option<String>,
    #[serde(flatten)]
    page: Pagination,
    #[serde(flatten)]
    classroom: ClassroomFilter,
    student: Option<String>,
    activity: Option<String>,
    topic: Option<String>,
    q: Option<String>,
}

const CURSOR_KIND: &str = "summaries_by_completion";

struct Filters<'a> {
    student: Option<Uuid>,
    activity: Option<Uuid>,
    topic: Option<&'a str>,
    search: Option<String>,
    fingerprint: String,
}

impl SummaryQuery {
    fn filters(&self, classroom: Option<Uuid>) -> Result<Filters<'_>, ApiError> {
        let invalid = || ApiError::invalid_filter();
        let student = self
            .student
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|_| invalid())?;
        let activity = self
            .activity
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|_| invalid())?;
        let topic = match self.topic.as_deref() {
            None => None,
            Some(t) if t.trim().is_empty() => return Err(invalid()),
            Some(t) => Some(t),
        };
        let q = pagination::search_term(self.q.as_deref())?;
        let normalized = (
            classroom,
            student,
            activity,
            topic.map(str::to_lowercase),
            q.map(str::to_lowercase),
        );
        Ok(Filters {
            student,
            activity,
            topic,
            search: q.map(pagination::like_pattern),
            fingerprint: pagination::fingerprint(&normalized),
        })
    }
}

/// 自己管理的教室內，學生已完成活動對話的總結（管理者為全部教室），每筆連到學生與該場對話；不含對話原文。
/// 個人練習（不屬於任何教室）一律不在其中（S-02.1、S-14）。管理者看到的敏感欄位一律是 `message`（S-02.2）。
#[utoipa::path(
    get,
    path = "/api/summaries",
    tag = "summaries",
    summary = "教室內學生已完成對話的總結（不含原文；不含個人練習）",
    params(
        ("limit" = Option<u16>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前頁 next_cursor；只對產生它時的 classroom_id／student／activity／topic／q 有效，換條件要從第一頁開始"),
        ("classroom_id" = Option<Uuid>, Query, description = "只看這間教室；不是自己管理的教室回 404"),
        ("student" = Option<Uuid>, Query, description = "只看這位學生（使用者 UUID，即列表項目的 student_user_id；不是學號）"),
        ("activity" = Option<Uuid>, Query, description = "只看這個討論活動的對話（活動 ID）"),
        ("topic" = Option<String>, Query, description = "只看這個題目標題（完全相符，不分大小寫）"),
        ("q" = Option<String>, Query, description = "搜尋學生姓名、學號、電子郵件或題目標題與譯名（不分大小寫的子字串，最多 100 字元），涵蓋所有頁"),
        ("language" = Option<String>, Query, description = "題名顯示語言，省略時使用保存的題名"),
    ),
    responses((status = 200, description = "總結分頁，依總結完成時間新到舊（completed_at DESC, conversation_id ASC）", body = SummaryPage), (status = 400, description = "invalid_limit / invalid_cursor / invalid_filter", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn list(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<Page<SummaryRow>>, ApiError> {
    let language = crate::catalog::display_language(query.language.as_deref(), "zh-TW")?;
    let limit = query.page.limit()?;
    let classroom = filtered_classroom(&state, &cu, &query.classroom).await?;
    let Filters {
        student,
        activity,
        topic,
        search,
        fingerprint,
    } = query.filters(classroom)?;
    let cursor: Option<(DbTime, Uuid, String)> =
        query
            .page
            .filtered_cursor(CURSOR_KIND, &fingerprint, |c: &(DbTime, Uuid, String)| &c.2)?;
    let (after_time, after_id) = cursor.map(|c| (c.0, c.1)).unzip();
    // 內連接教室：classroom_id 為空的個人練習無法被比對到
    let mut rows: Vec<SummaryRow> = sqlx::query_as(concat!(
        "SELECT s.conversation_id, c.classroom_id, c.activity_id, c.topic_id,
                (
                    c.activity_id IS NOT NULL
                    AND EXISTS (
                        SELECT 1 FROM activity_topics at
                        WHERE at.activity_id = c.activity_id
                    )
                    AND NOT EXISTS (
                        SELECT 1 FROM activity_topics at
                        WHERE at.activity_id = c.activity_id
                          AND NOT EXISTS (
                              SELECT 1
                              FROM conversations conv
                              JOIN summaries sm
                                ON sm.conversation_id = conv.id
                               AND sm.status = 'ready'
                              WHERE conv.activity_id = at.activity_id
                                AND conv.topic_id = at.topic_id
                                AND conv.user_id = c.user_id
                          )
                    )
                ) AS activity_completed,
                COALESCE(topic.translations -> ($12::text) ->> 'title', c.title) AS title, c.ended_at, s.completed_at,
                u.id AS student_user_id, u.student_id AS student_number, ",
        display_name_sql!("u"),
        " AS student_name, u.email AS student_email,
                c.language,
                s.stance, s.reasons, s.claim,
                CASE WHEN t.stance IS NOT NULL THEN
                    jsonb_build_object('language', t.language, 'stance', t.stance, 'reasons', t.reasons)
                END AS translation,
                ($13 AND NOT $1 AND c.language <> $11 AND t.stance IS NULL) AS translation_pending
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         JOIN classrooms cl ON cl.id = c.classroom_id AND ($1 OR cl.created_by = $2)
         JOIN users u ON u.id = c.user_id
         LEFT JOIN topics topic ON topic.id = c.topic_id
         LEFT JOIN summary_translations t ON NOT $1 AND t.conversation_id = s.conversation_id
                                         AND t.language = $11
         WHERE s.status = 'ready' AND c.ended_at IS NOT NULL
           AND ($3::uuid IS NULL OR c.classroom_id = $3)
           AND ($4::uuid IS NULL OR u.id = $4)
           AND ($5::text IS NULL OR lower(c.title) = lower($5))
           AND ($6::text IS NULL
                OR ",
        display_name_sql!("u"),
        " ILIKE $6 ESCAPE '\\'
                OR u.email ILIKE $6 ESCAPE '\\'
                OR u.student_id ILIKE $6 ESCAPE '\\'
                OR c.title ILIKE $6 ESCAPE '\\'
                OR EXISTS (
                    SELECT 1 FROM jsonb_each(topic.translations) AS translation(lang, fields)
                    WHERE fields ->> 'title' ILIKE $6 ESCAPE '\\'
                ))
           AND ($7::timestamptz IS NULL
                OR s.completed_at < $7 OR (s.completed_at = $7 AND s.conversation_id > $8))
           AND ($9::uuid IS NULL OR c.activity_id = $9)
         ORDER BY s.completed_at DESC, s.conversation_id ASC
         LIMIT $10"
    ))
    .bind(cu.roles.admin)
    .bind(cu.user.id)
    .bind(classroom)
    .bind(student)
    .bind(topic)
    .bind(search)
    .bind(after_time)
    .bind(after_id)
    .bind(activity)
    .bind((limit + 1) as i64)
    .bind(&cu.user.language)
    .bind(language)
    .bind(state.config.summary_translation_retry_secs.is_some())
    .fetch_all(&state.pool)
    .await?;
    // 管理者身分優先：總結屬敏感欄位，管理者一律看到遮蔽內容（S-02.2），
    // 即使同一帳號也是教師。
    if cu.roles.admin {
        for r in &mut rows {
            r.stance = Some(MASKED.into());
            r.reasons = Some(MASKED.into());
            r.claim = Some(MASKED.into());
        }
    }
    Ok(Json(pagination::page(
        rows,
        limit,
        CURSOR_KIND,
        |row: &SummaryRow| (row.completed_at, row.conversation_id, fingerprint),
    )?))
}

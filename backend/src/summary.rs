pub mod argument_tree;
pub mod claims;
pub(crate) mod google_translation;
pub mod main_argument_tree;
mod teacher;
pub mod translation;

use std::num::NonZeroU32;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    AppState,
    ai::{
        AiError, AiProvider, AiRequest, ChatRole, ChatTurn, Summary, build_summary_prompt,
        collect_background, format_transcript, parse_summary, rules_version,
    },
    auth::RequireStudent,
    chat::owned_conversation,
    error::{ApiError, db_error_class, log_db_failure},
    observability::diagnostics::{self, AiActivity},
    points,
};

pub use teacher::SummaryTranslation;
pub(crate) use teacher::{
    __path_list, __path_teacher_insights, __path_transcript, __path_translate, list,
    teacher_insights, transcript, translate,
};

pub const MASKED: &str = "message";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/conversations/{id}/end", post(end))
        .route("/api/conversations/{id}/summary", get(get_summary))
        .route("/api/conversations/{id}/summary/retry", post(retry))
        .route("/api/summaries", get(list))
        .route("/api/summaries/{id}/insights", get(teacher_insights))
        .route("/api/summaries/{id}/messages", get(transcript))
        .route("/api/summaries/{id}/translation", post(translate))
}

/// 結束對話並建立「產生中」的總結；回傳是否真的由這次呼叫結束。
///
/// 已結束，或 AI 正在回覆中（要等回覆完成，總結才包含學生看到的全部內容）時回傳 `false`。
pub async fn end_conversation(
    conn: &mut PgConnection,
    id: Uuid,
    stale_secs: f64,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(concat!(
        "UPDATE conversations SET status = 'ended', ended_at = now()
         WHERE id = $1 AND status = 'active' AND ",
        generation_unclaimed!(),
    ))
    .bind(id)
    .bind(stale_secs)
    .execute(&mut *conn)
    .await?;
    if r.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query("INSERT INTO summaries (conversation_id) VALUES ($1)")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(true)
}

/// 服務啟動時呼叫：背景任務不會跨重啟存活，所以此時還是 pending 的總結都是孤兒，
/// 標記為 failed 讓學生可以重試。
pub async fn recover_orphaned(pool: &sqlx::PgPool) -> Result<u64, sqlx::Error> {
    let r = sqlx::query(
        "UPDATE summaries SET status = 'failed', completed_at = now() WHERE status = 'pending'",
    )
    .execute(pool)
    .await?;
    Ok(r.rows_affected())
}

/// 在背景產生第 `attempt` 代的總結（呼叫端已把總結列設為 pending）。
pub fn spawn_generation(state: AppState, id: Uuid, attempt: i32) {
    tokio::spawn(diagnostics::inherit_request(
        crate::observability::telemetry::in_component_span(
            "background_job",
            "summary",
            async move {
                let job_metric = state.metrics.track_background_job("summary");
                match generate(&state, id, attempt).await {
                    Ok(true) => job_metric.finish("ok"),
                    Ok(false) => job_metric.finish("failed"),
                    Err(e) => {
                        tracing::error!(class = %db_error_class(&e), "summary generation bookkeeping failed");
                        log_db_failure(
                            mark_summary_failed(&state.pool, id, attempt).await,
                            "mark summary failed",
                        );
                        job_metric.finish("failed");
                    }
                }
            },
        ),
    ));
}

const COMPLETION_POINTS: NonZeroU32 = NonZeroU32::new(10).expect("10 is non-zero");

async fn on_conversation_completed(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    owner: Uuid,
) -> Result<(), sqlx::Error> {
    let source_id = id.to_string();
    let entry = points::Entry::award(
        owner,
        COMPLETION_POINTS,
        "conversation_completed",
        points::Source::Conversation,
        &source_id,
    );
    // 入帳會鎖學生，要先鎖成就目錄，與成就回溯的順序一致。
    crate::achievements::lock_catalog_for_event(tx).await?;
    points::record(tx, &entry).await?;
    crate::achievements::record_completed_conversation_in_tx(tx, owner, id, Utc::now()).await?;
    Ok(())
}

#[derive(FromRow)]
struct SummarySource {
    owner: Uuid,
    title: String,
    guiding_questions: Vec<String>,
    activity_id: Option<Uuid>,
    language: String,
    classroom: Option<Uuid>,
}

async fn fetch_and_parse_summary(
    ai: &dyn AiProvider,
    req: AiRequest,
    timeout: std::time::Duration,
) -> Result<Summary, AiError> {
    let raw = collect_background(ai, req, timeout).await?;
    parse_summary(&raw).ok_or_else(AiError::invalid_output)
}

async fn run_summary_attempts(
    state: &AppState,
    id: Uuid,
    src: &SummarySource,
    turns: &[ChatTurn],
    local_context: Option<&crate::exploration_store::Context>,
) -> Option<Summary> {
    let mut req = AiRequest {
        system: build_summary_prompt(&src.title, &src.guiding_questions, &src.language),
        messages: vec![ChatTurn {
            role: ChatRole::User,
            content: format_transcript(turns, &src.language),
        }],
    };
    if local_context.is_some() {
        req.system.push_str("\nThis is a dynamic exploration conversation. Do not infer fixed dimension coverage or claim unresolved questions were answered. Report remaining uncertainty honestly.");
    }
    let measure_local = local_context.is_some() && state.config.exploration_dynamic_available();
    let mut measurements = Vec::new();
    let mut summary = None;
    let activity = AiActivity::new("summary", Some(src.owner), src.classroom).statuses(202, 202);
    let route = state.ai_for_conversation(src.classroom, Some(id)).await;
    if let Err(error) = &route {
        activity.record_unreached(state, error);
    }
    // 逾時或結果不完整時自動重試 1 次（S-03.5）；仍失敗就標記 failed
    for retry in 0..2 {
        let Ok(route) = &route else { break };
        let call = fetch_and_parse_summary(
            route.ai.as_ref(),
            req.clone(),
            state.config.ai_total_timeout,
        );
        let generated = if measure_local {
            let started = std::time::Instant::now();
            let (result, trace) = diagnostics::traced_usage(call, true).await;
            activity.record(
                state,
                Some(&route.model),
                retry,
                started,
                result.as_ref().err(),
                &trace,
            );
            measurements.push(crate::exploration_debug::measurement(
                "summary",
                retry,
                started.elapsed().as_secs_f64() * 1000.,
                &trace,
                result.is_ok(),
            ));
            result
        } else {
            activity.run(state, Some(&route.model), retry, call).await
        };
        if let Ok(s) = generated {
            summary = Some(s.check_questions(turns));
            break;
        }
    }
    if measure_local && let Some(context) = local_context {
        crate::exploration_debug::record_calls(
            state,
            id,
            context.student_id,
            "summary",
            &measurements,
        )
        .await;
    }
    summary
}

fn append_unresolved_debts(
    s: &mut Summary,
    context: &crate::exploration_store::Context,
    language: &str,
) {
    let remaining: Vec<_> = context
        .registry
        .debts
        .iter()
        .filter(|d| d.status == "open")
        .map(|d| format!("- {}", d.question))
        .collect();
    if remaining.is_empty() {
        return;
    }
    let heading = match language {
        "en" => "Unresolved questions (not resolved by ending)",
        "es" => "Preguntas pendientes (el cierre no las resuelve)",
        _ => "未解問題（對話結束不代表已解決）",
    };
    s.reasons
        .push_str(&format!("\n\n{heading}:\n{}", remaining.join("\n")));
}

async fn persist_summary(
    state: &AppState,
    id: Uuid,
    attempt: i32,
    src: &SummarySource,
    local_context: Option<&crate::exploration_store::Context>,
    mut s: Summary,
) -> Result<(), sqlx::Error> {
    if let Some(context) = local_context {
        append_unresolved_debts(&mut s, context, &src.language);
    }
    // 總結、對話點數與成就判定在同一個交易內。
    let mut tx = state.pool.begin().await?;
    let updated = sqlx::query(
        "UPDATE summaries SET status = 'ready', stance = $2, reasons = $3,
                rules_version = $4, completed_at = now(), claim = $6,
                starting_point = $7, key_question = $8, take_away_question = $9
         WHERE conversation_id = $1 AND attempt = $5 AND status = 'pending'",
    )
    .bind(id)
    .bind(s.stance)
    .bind(s.reasons)
    .bind(if let Some(context) = local_context {
        crate::exploration_store::local_rule_version(&context.registry)
    } else {
        rules_version(&src.language)
    })
    .bind(attempt)
    .bind(s.claim.as_deref())
    .bind(s.starting_point)
    .bind(s.key_question)
    .bind(s.take_away_question)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let mut radar = None;
    if updated > 0 {
        on_conversation_completed(&mut tx, id, src.owner).await?;
        if local_context.is_none() {
            radar = crate::radar::claim_after_summary_best_effort(
                &mut tx,
                id,
                state.config.generation_stale_secs(),
            )
            .await;
        }
    }
    tx.commit().await?;
    if updated > 0 {
        state.summary_translation_wake.notify_one();
    }
    // 計算在背景進行，失敗不影響總結
    if let Some(claimed) = radar {
        crate::radar::spawn_claimed(state.clone(), id, claimed);
    }
    // 主張分組以活動內的題目為單位（S-04.7）：個人練習沒有活動，不分組。盡力而為，失敗不影響總結。
    // 動態維度對話與舊對話用同一份總結提示與 `claim` 欄位，要和同活動的舊對話分進同一組群。
    if let (Some(claim), Some(activity)) = (s.claim.as_deref(), src.activity_id) {
        crate::summary::claims::assign_group(state, id, activity, &src.title, claim).await;
    }
    Ok(())
}

async fn mark_summary_failed(
    pool: &sqlx::PgPool,
    id: Uuid,
    attempt: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE summaries SET status = 'failed', completed_at = now()
         WHERE conversation_id = $1 AND attempt = $2 AND status = 'pending'",
    )
    .bind(id)
    .bind(attempt)
    .execute(pool)
    .await?;
    Ok(())
}

async fn generate(state: &AppState, id: Uuid, attempt: i32) -> Result<bool, sqlx::Error> {
    let (src, turns) = tokio::try_join!(
        sqlx::query_as::<_, SummarySource>(
            "SELECT user_id AS owner, title, COALESCE((SELECT t.guiding_questions FROM topics t WHERE t.id = conversations.topic_id), '{}') AS guiding_questions, activity_id, language, classroom_id AS classroom
             FROM conversations WHERE id = $1"
        )
        .bind(id)
        .fetch_one(&state.pool),
        load_messages_for(state, id),
    )?;
    let local_context = crate::exploration_store::context(&state.pool, id)
        .await?
        .filter(|c| c.registry.local_autonomy);
    match run_summary_attempts(state, id, &src, &turns, local_context.as_ref()).await {
        Some(summary) => {
            persist_summary(state, id, attempt, &src, local_context.as_ref(), summary).await?;
            Ok(true)
        }
        None => {
            mark_summary_failed(&state.pool, id, attempt).await?;
            Ok(false)
        }
    }
}

pub(crate) async fn load_messages_for(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<ChatTurn>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(concat!(
        "SELECT role, ",
        crate::chat::heard_content!(),
        " FROM messages WHERE conversation_id = $1 AND ",
        crate::chat::heard_only!(),
        " ORDER BY seq",
    ))
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(role, content)| ChatTurn {
            role: ChatRole::from_db_role(&role),
            content,
        })
        .collect())
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct SummaryView {
    pub status: String,
    pub stance: Option<String>,
    pub reasons: Option<String>,
    /// 學生最終主張的一句短句（暫定）
    pub claim: Option<String>,
    /// 思考軌跡的起點：學生最初的想法（AI 改寫）。舊總結、AI 沒給或對話太短時為 null。
    /// 維持對話語言、不翻譯（S-12.1），`translation` 不含此欄
    pub starting_point: Option<String>,
    /// 思考軌跡的關鍵追問：這場對話裡蘇格拉底真的問過的一句，對話原句。為 null 的情況同 `starting_point`。
    /// 維持對話語言、不翻譯（S-12.1），`translation` 不含此欄
    pub key_question: Option<String>,
    /// 留給學生繼續想的問題，沒有答案。為 null 的情況同 `starting_point`。
    /// 維持對話語言、不翻譯（S-12.1），`translation` 不含此欄
    pub take_away_question: Option<String>,
    pub completed_at: Option<DateTime<Utc>>,
    #[sqlx(json(nullable))]
    pub translation: Option<SummaryTranslation>,
    pub translation_pending: bool,
}

async fn view(state: &AppState, id: Uuid, language: &str) -> Result<SummaryView, ApiError> {
    sqlx::query_as(
        "SELECT s.status, s.stance, s.reasons, s.claim, s.starting_point, s.key_question,
                s.take_away_question, s.completed_at,
                CASE WHEN t.stance IS NOT NULL THEN
                    jsonb_build_object('language', t.language, 'stance', t.stance, 'reasons', t.reasons)
                END AS translation,
                ($3 AND s.status = 'ready' AND c.language <> $2 AND t.stance IS NULL) AS translation_pending
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         LEFT JOIN summary_translations t ON t.conversation_id = s.conversation_id AND t.language = $2
         WHERE s.conversation_id = $1",
    )
    .bind(id)
    .bind(language)
    .bind(state.config.summary_translation_retry_secs.is_some())
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)
}

#[utoipa::path(
    post,
    path = "/api/conversations/{id}/end",
    tag = "conversations",
    summary = "結束對話並在背景產生總結",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 202, description = "已開始產生", body = SummaryView), (status = 200, description = "已結束，回傳目前總結", body = SummaryView), (status = 409, description = "classroom_archived / empty_conversation / reply_in_progress", body = crate::error::ErrorBody))
)]
pub(crate) async fn end(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<SummaryView>), ApiError> {
    let mut tx = state.pool.begin().await?;
    let conv = crate::classrooms::writable_conversation(&mut tx, cu.user.id, id).await?;
    if conv.status == "ended" {
        return Ok((
            StatusCode::OK,
            Json(view(&state, id, &cu.user.language).await?),
        ));
    }
    if conv.turn_count == 0 {
        return Err(ApiError::conflict("empty_conversation", "還沒有討論內容"));
    }
    let ended = end_conversation(&mut tx, id, state.config.generation_stale_secs()).await?;
    tx.commit().await?;
    if !ended {
        // 沒有結束成功：若對話其實已被結束（競態）就回傳目前狀態，否則是 AI 還在回覆
        let now = owned_conversation(&state, cu.user.id, id).await?;
        if now.status == "active" {
            return Err(ApiError::reply_in_progress());
        }
        return Ok((
            StatusCode::OK,
            Json(view(&state, id, &cu.user.language).await?),
        ));
    }
    let pending = view(&state, id, &cu.user.language).await?;
    spawn_generation(state.clone(), id, 1);
    Ok((StatusCode::ACCEPTED, Json(pending)))
}

#[utoipa::path(
    get,
    path = "/api/conversations/{id}/summary",
    tag = "conversations",
    summary = "讀取總結（pending 時請輪詢）",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 200, description = "總結", body = SummaryView))
)]
pub(crate) async fn get_summary(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<SummaryView>, ApiError> {
    owned_conversation(&state, cu.user.id, id).await?;
    Ok(Json(view(&state, id, &cu.user.language).await?))
}

#[utoipa::path(
    post,
    path = "/api/conversations/{id}/summary/retry",
    tag = "conversations",
    summary = "總結失敗後重試",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses((status = 202, description = "已重新開始", body = SummaryView), (status = 409, description = "classroom_archived / summary_not_retryable", body = crate::error::ErrorBody))
)]
pub(crate) async fn retry(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<SummaryView>), ApiError> {
    let mut tx = state.pool.begin().await?;
    crate::classrooms::writable_conversation(&mut tx, cu.user.id, id).await?;
    let next: Option<(i32,)> = sqlx::query_as(
        "UPDATE summaries SET status = 'pending', attempt = attempt + 1, started_at = now(),
                completed_at = NULL
         WHERE conversation_id = $1
           AND (status = 'failed'
                OR (status = 'pending' AND started_at < now() - make_interval(secs => $2)))
         RETURNING attempt",
    )
    .bind(id)
    .bind(state.config.generation_stale_secs())
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let Some((attempt,)) = next else {
        view(&state, id, &cu.user.language).await?;
        return Err(ApiError::conflict(
            "summary_not_retryable",
            "目前無法重新產生總結",
        ));
    };
    spawn_generation(state.clone(), id, attempt);
    Ok((
        StatusCode::ACCEPTED,
        Json(view(&state, id, &cu.user.language).await?),
    ))
}

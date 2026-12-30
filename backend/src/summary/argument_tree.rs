use std::time::Instant;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{
        StatusCode,
        header::{CACHE_CONTROL, HeaderValue},
    },
    middleware,
    response::Response,
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    ai::{AiError, StructuredRequest},
    auth::{RequireStudent, RequireTeacher},
    chat::{load_messages, owned_conversation},
    error::{ApiError, db_error_class},
    observability::diagnostics::{self, AiActivity, Failure},
    summary::main_argument_tree::{
        OUTPUT_SCHEMA, Transcript, model_input, parse_and_build, parse_transcript, prompt_for,
        prompt_version_for, sanitized_transcript,
    },
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/conversations/{id}/argument-tree",
            get(read).post(create),
        )
        .route("/api/summaries/{id}/argument-tree", get(read_for_teacher))
        .layer(middleware::map_response(
            |mut response: Response| async move {
                response
                    .headers_mut()
                    .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct ArgumentTreeView {
    /// missing, pending, ready, or failed.
    pub status: String,
    /// Validated DisplayTree JSON; null unless ready. Never includes the raw provider response.
    pub tree: Option<Value>,
    pub prompt_version: Option<String>,
    pub completed_at: Option<DateTime<Utc>>,
}

async fn view(state: &AppState, id: Uuid) -> Result<ArgumentTreeView, ApiError> {
    // A process may have restarted while a job was pending. Expire only after its full deadline + grace.
    let stale_secs = state.config.argument_tree_timeout.as_secs_f64() + 30.0;
    sqlx::query("UPDATE conversation_argument_trees SET status = 'failed', completed_at = now(), updated_at = now()
                 WHERE conversation_id = $1 AND status = 'pending'
                   AND updated_at < now() - make_interval(secs => $2)")
        .bind(id).bind(stale_secs).execute(&state.pool).await?;
    Ok(sqlx::query_as::<_, ArgumentTreeView>(
        "SELECT status, tree, prompt_version, completed_at FROM conversation_argument_trees WHERE conversation_id = $1")
        .bind(id).fetch_optional(&state.pool).await?
        .unwrap_or(ArgumentTreeView { status: "missing".into(), tree: None, prompt_version: None, completed_at: None }))
}

/// 唯讀查詢不觸發生成，也不更新逾時工作的狀態。
#[utoipa::path(
    get, path = "/api/summaries/{id}/argument-tree", tag = "summaries",
    summary = "教師唯讀查看自己教室已結束活動對話的邏輯樹",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses(
        (status = 200, description = "只回傳已保存的結果；只有 ready 包含 tree", body = ArgumentTreeView),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn read_for_teacher(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ArgumentTreeView>, ApiError> {
    if cu.roles.admin {
        return Err(ApiError::no_permission());
    }
    let saved = sqlx::query_as::<_, ArgumentTreeView>(
        "SELECT COALESCE(t.status, 'missing') AS status, t.tree, t.prompt_version, t.completed_at
         FROM conversations c
         JOIN classrooms cl ON cl.id = c.classroom_id AND cl.created_by = $2
         LEFT JOIN conversation_argument_trees t ON t.conversation_id = c.id
         WHERE c.id = $1 AND c.activity_id IS NOT NULL
           AND c.status = 'ended' AND c.ended_at IS NOT NULL",
    )
    .bind(id)
    .bind(cu.user.id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(Json(saved))
}

async fn check_owner(
    state: &AppState,
    cu: &crate::auth::CurrentUser,
    id: Uuid,
) -> Result<crate::chat::Conversation, ApiError> {
    if cu.roles.admin {
        return Err(ApiError::no_permission());
    }
    let conversation = owned_conversation(state, cu.user.id, id).await?;
    if conversation.status != "ended" {
        return Err(ApiError::conflict("conversation_not_ended", "請先結束對話"));
    }
    Ok(conversation)
}

#[utoipa::path(
    get, path = "/api/conversations/{id}/argument-tree", tag = "conversations",
    summary = "學生讀取自己已結束對話的摘要論證樹",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses(
        (status = 200, description = "missing/pending/ready/failed；只有 ready 包含 tree", body = ArgumentTreeView),
        (status = 409, description = "conversation_not_ended", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn read(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ArgumentTreeView>, ApiError> {
    check_owner(&state, &cu, id).await?;
    Ok(Json(view(&state, id).await?))
}

#[utoipa::path(
    post, path = "/api/conversations/{id}/argument-tree", tag = "conversations",
    summary = "按需產生並保存摘要論證樹；已完成或產生中時重用結果",
    description = "只讀取伺服器保存的對話；不接受前端逐字稿。回 202 後輪詢 GET 同一路徑。失敗可再 POST；已完成結果不重算。計入 AI 額度，失敗退回。",
    params(("id" = Uuid, Path, description = "對話 ID")),
    responses(
        (status = 200, description = "重用已保存的結果", body = ArgumentTreeView),
        (status = 202, description = "背景產生中", body = ArgumentTreeView),
        (status = 409, description = "conversation_not_ended / classroom_archived / empty_conversation / argument_tree_input_invalid", body = crate::error::ErrorBody),
        (status = 429, description = "ai_usage_exceeded", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn create(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<ArgumentTreeView>), ApiError> {
    let conversation = check_owner(&state, &cu, id).await?;
    let current = view(&state, id).await?;
    if current.status == "ready" || current.status == "pending" {
        return Ok(response(current));
    }
    let messages = load_messages(&state, id).await?;
    if !messages.iter().any(|m| m.role == "student") {
        return Err(ApiError::conflict("empty_conversation", "沒有學生發言"));
    }
    // Node IDs are scoped to the result; conversation identity stays in the authenticated URL.
    let input = parse_transcript(
        &json!({
            "topic_id":"TREE", "title":conversation.title, "messages":messages
        })
        .to_string(),
    )
    .map_err(|_| ApiError::conflict("argument_tree_input_invalid", "對話格式無法分析"))?;
    let input = sanitized_transcript(&input).map_err(|_| ApiError::internal())?;
    let mut tx = state.pool.begin().await?;
    crate::classrooms::writable_conversation(&mut tx, cu.user.id, id).await?;
    let language = cu.user.language.clone();
    let prompt_version = prompt_version_for(&language);
    let attempt: Option<i32> = sqlx::query_scalar(
        "INSERT INTO conversation_argument_trees (conversation_id, status, attempt, prompt_version)
         VALUES ($1, 'pending', 1, $2)
         ON CONFLICT (conversation_id) DO UPDATE
           SET status = 'pending', attempt = conversation_argument_trees.attempt + 1,
               prompt_version = EXCLUDED.prompt_version, tree = NULL, model = NULL,
               updated_at = now(), completed_at = NULL
           WHERE conversation_argument_trees.status = 'failed'
         RETURNING attempt",
    )
    .bind(id)
    .bind(prompt_version)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(attempt) = attempt else {
        tx.commit().await?;
        return Ok(response(view(&state, id).await?));
    };
    // Only the winning request pays. A quota error rolls back the pending claim.
    let slot = state.charge_ai(cu.user.id)?;
    let mut charge = AiCharge {
        state: state.clone(),
        user: cu.user.id,
        slot: Some(slot),
    };
    tx.commit().await?;
    let classroom = conversation.classroom_id;
    tokio::spawn(crate::observability::diagnostics::inherit_request(
        crate::observability::telemetry::in_component_span(
            "background_job",
            "argument_tree",
            async move {
                let job_metric = state.metrics.track_background_job("argument_tree");
                match generate(&state, id, attempt, input, language, classroom, &mut charge).await {
                    Ok(true) => job_metric.finish("ok"),
                    Ok(false) => job_metric.finish("failed"),
                    Err(error) => {
                        charge.refund();
                        tracing::error!(class = %db_error_class(&error), "argument tree generation bookkeeping failed");
                        crate::error::log_db_failure(sqlx::query("UPDATE conversation_argument_trees SET status = 'failed', updated_at = now(), completed_at = now()
                                        WHERE conversation_id = $1 AND attempt = $2 AND status = 'pending'")
                        .bind(id).bind(attempt).execute(&state.pool).await, "mark argument tree failed");
                        job_metric.finish("failed");
                    }
                }
            },
        ),
    ));
    Ok((
        StatusCode::ACCEPTED,
        Json(ArgumentTreeView {
            status: "pending".into(),
            tree: None,
            prompt_version: Some(prompt_version.into()),
            completed_at: None,
        }),
    ))
}

fn response(value: ArgumentTreeView) -> (StatusCode, Json<ArgumentTreeView>) {
    (
        if value.status == "pending" {
            StatusCode::ACCEPTED
        } else {
            StatusCode::OK
        },
        Json(value),
    )
}

/// Refund on timeout, provider/validation/database failure, cancellation or a superseded attempt.
struct AiCharge {
    state: AppState,
    user: Uuid,
    slot: Option<Instant>,
}
impl AiCharge {
    fn refund(&mut self) {
        if let Some(slot) = self.slot.take() {
            self.state.refund_ai(self.user, slot);
        }
    }
}

impl Drop for AiCharge {
    fn drop(&mut self) {
        self.refund();
    }
}

/// 失敗發生在哪一步；寫進診斷事件的 `error_code`，不含任何對話內容。
#[derive(Clone, Copy)]
enum Stage {
    Input,
    Provider,
    Validation,
}

impl Stage {
    fn error_code(self) -> &'static str {
        match self {
            Self::Input => "argument_tree_input_failed",
            Self::Provider => "argument_tree_ai_failed",
            Self::Validation => "argument_tree_validation_failed",
        }
    }
}

struct GenerationFailure {
    stage: Stage,
    error: AiError,
    /// 驗證沒過時是哪一條規則（固定字串，不含任何對話或模型輸出的內容）
    rule: Option<&'static str>,
}

async fn produce(
    state: &AppState,
    conversation: Uuid,
    input: &Transcript,
    language: &str,
    classroom: Option<Uuid>,
) -> Result<(String, Value), Box<GenerationFailure>> {
    let fail = |stage, error| {
        Box::new(GenerationFailure {
            stage,
            error,
            rule: None,
        })
    };
    let model_input =
        model_input(input).map_err(|_| fail(Stage::Input, AiError::unclassified()))?;
    let schema = serde_json::from_str(OUTPUT_SCHEMA)
        .map_err(|_| fail(Stage::Input, AiError::unclassified()))?;
    let request = StructuredRequest {
        system: prompt_for(language).into(),
        input: model_input,
        schema,
        name: "main_argument_tree".into(),
    };
    let route = state
        .ai_for_conversation(classroom, Some(conversation))
        .await
        .map_err(|error| fail(Stage::Provider, error))?;
    let completion = tokio::time::timeout(
        state.config.argument_tree_timeout,
        route.ai.complete_json(request),
    )
    .await
    .map_err(|_| fail(Stage::Provider, AiError::classified(Failure::Timeout)))?
    .map_err(|error| fail(Stage::Provider, error))?;
    let invalid = |rule: &'static str| {
        Box::new(GenerationFailure {
            rule: Some(rule),
            ..*fail(
                Stage::Validation,
                AiError::invalid_output().with_model(&completion.model),
            )
        })
    };
    let (_, tree) =
        parse_and_build(input, &completion.content).map_err(|error| invalid(error.rule_code()))?;
    let tree = serde_json::to_value(tree).map_err(|_| invalid("tree_serialization"))?;
    Ok((completion.model, tree))
}

fn log_failure(failure: &GenerationFailure) {
    tracing::warn!(
        class = failure.error.class.code(),
        code = failure.stage.error_code(),
        http_status = failure.error.http_status(),
        rule = failure.rule,
        "argument tree generation failed"
    );
}

async fn generate(
    state: &AppState,
    id: Uuid,
    attempt: i32,
    input: Transcript,
    language: String,
    classroom: Option<Uuid>,
    charge: &mut AiCharge,
) -> Result<bool, sqlx::Error> {
    let activity = AiActivity::new("argument_tree", Some(charge.user), classroom);
    let started = Instant::now();
    let (outcome, trace) = crate::observability::telemetry::in_component_span(
        "ai",
        "argument_tree",
        diagnostics::traced(produce(state, id, &input, &language, classroom)),
    )
    .await;
    match outcome {
        Ok((model, tree)) => {
            activity.record(state, Some(&model), 0, started, None, &trace);
            let updated = sqlx::query(
                "UPDATE conversation_argument_trees SET status = 'ready', tree = $3, model = $4, updated_at = now(), completed_at = now()
                 WHERE conversation_id = $1 AND attempt = $2 AND status = 'pending'")
                .bind(id).bind(attempt).bind(tree).bind(model).execute(&state.pool).await?;
            if updated.rows_affected() > 0 {
                charge.slot = None;
            }
            Ok(true)
        }
        Err(failure) => {
            // A visible failure must already have its quota returned for immediate retries.
            charge.refund();
            log_failure(&failure);
            activity.failure_code(failure.stage.error_code()).record(
                state,
                None,
                0,
                started,
                Some(&failure.error),
                &trace,
            );
            sqlx::query("UPDATE conversation_argument_trees SET status = 'failed', updated_at = now(), completed_at = now()
                         WHERE conversation_id = $1 AND attempt = $2 AND status = 'pending'")
                .bind(id).bind(attempt).execute(&state.pool).await?;
            Ok(false)
        }
    }
}

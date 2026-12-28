use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderValue, StatusCode, header},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{AnyCurrentUser, RequireAdmin},
    error::{ApiError, ErrorBody},
};

const RECENT_SECS: i64 = 600;
/// AI 回覆「產生中」標記超過這段時間視為過期（服務重啟留下的殘值），不列出。
const REPLY_STALE_SECS: i64 = 900;
const LIMIT: i64 = 50;
const ADMIN_DEFAULT_LIMIT: usize = 50;
const ADMIN_MAX_LIMIT: usize = 200;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ai-jobs/active", get(active))
        .route("/api/ai-jobs/{id}", get(get_job))
        .merge(
            Router::new()
                .route("/api/admin/ai-jobs", get(admin_list))
                .route_layer(axum::middleware::map_response(
                    |mut response: axum::response::Response| async move {
                        response
                            .headers_mut()
                            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                        response
                    },
                )),
        )
}

/// 工作的來源識別碼，只有識別碼；前端用它連回來源頁。
#[derive(Serialize, Deserialize, Default, utoipa::ToSchema)]
pub(crate) struct JobScope {
    #[serde(skip_serializing_if = "Option::is_none")]
    conversation_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    activity_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    topic_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    classroom_id: Option<Uuid>,
    /// 成就識別碼是文字（不是 UUID）。
    #[serde(skip_serializing_if = "Option::is_none")]
    achievement_id: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AiJob {
    /// 對話相關的工作是 `{kind}:{conversation_id}`（同一個對話同一種工作只會有一筆）；
    /// 背景工作（`ai_jobs`）是工作的 UUID，可用 `GET /api/ai-jobs/{id}` 查詢。
    id: String,
    /// `reply`、`summary`、`radar`、`argument_tree`、`summary_translation`、`regroup`、`summary_translation_view`（教師按需翻譯）、`topic_dimensions`、`achievement_translation`。
    kind: String,
    /// `pending`、`ready`、`failed`。
    status: String,
    /// 前端 i18n 鍵，由前端翻譯。
    label_key: String,
    scope: JobScope,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    /// 失敗後可由使用者重試。
    retryable: bool,
}

/// 背景工作登記成功的回應。
#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct JobAccepted {
    /// 用 `GET /api/ai-jobs/{id}` 查詢。
    job_id: Uuid,
    status: &'static str,
}

impl JobAccepted {
    pub(crate) fn pending(job_id: Uuid) -> Self {
        JobAccepted {
            job_id,
            status: "pending",
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ActiveJobs {
    jobs: Vec<AiJob>,
}

#[derive(FromRow)]
struct Row {
    kind: String,
    status: String,
    conversation_id: Uuid,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    retryable: bool,
}

impl From<Row> for AiJob {
    fn from(r: Row) -> Self {
        AiJob {
            id: format!("{}:{}", r.kind, r.conversation_id),
            label_key: format!("jobs.{}", r.kind),
            kind: r.kind,
            status: r.status,
            scope: JobScope {
                conversation_id: Some(r.conversation_id),
                ..JobScope::default()
            },
            started_at: r.started_at,
            finished_at: r.finished_at,
            retryable: r.retryable,
        }
    }
}

/// 目前登入者進行中，以及最近 10 分鐘內剛結束的 AI 工作。
#[utoipa::path(
    get,
    path = "/api/ai-jobs/active",
    tag = "conversations",
    summary = "進行中與剛結束的 AI 工作",
    description = "彙總自己的對話回覆中、總結、單場雷達、論證樹與總結翻譯的狀態，最新的在前，最多 50 筆。\
                   只含識別碼與狀態，不含任何內容。前端用它在重新整理後還原進度顯示（S-20）。",
    responses((status = 200, description = "工作清單", body = ActiveJobs), crate::error::CommonErrors)
)]
pub(crate) async fn active(
    AnyCurrentUser(cu): AnyCurrentUser,
    State(state): State<AppState>,
) -> Result<Json<ActiveJobs>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT kind, status, conversation_id, started_at, finished_at, retryable FROM (
            SELECT 'summary' AS kind, s.status, c.id AS conversation_id,
                   s.started_at, s.completed_at AS finished_at, (s.status = 'failed') AS retryable,
                   COALESCE(s.completed_at, s.started_at) AS touched
              FROM summaries s JOIN conversations c ON c.id = s.conversation_id
             WHERE c.user_id = $1
            UNION ALL
            SELECT 'radar', r.status, c.id,
                   r.started_at, r.completed_at, (r.status = 'failed'),
                   COALESCE(r.completed_at, r.started_at)
              FROM conversation_radar_results r JOIN conversations c ON c.id = r.conversation_id
             WHERE c.user_id = $1
            UNION ALL
            SELECT 'argument_tree', t.status, c.id,
                   t.updated_at, t.completed_at, (t.status = 'failed'),
                   COALESCE(t.completed_at, t.updated_at)
              FROM conversation_argument_trees t JOIN conversations c ON c.id = t.conversation_id
             WHERE c.user_id = $1
            UNION ALL
            SELECT 'reply', 'pending', c.id,
                   c.generating_since, NULL, false, c.generating_since
              FROM conversations c
             WHERE c.user_id = $1
               AND c.generating_since > now() - make_interval(secs => $4)
            UNION ALL
            SELECT 'summary_translation', CASE WHEN t.stance IS NULL THEN 'pending' ELSE 'ready' END,
                   c.id, COALESCE(t.started_at, t.completed_at), t.completed_at, false, t.completed_at
              FROM summaries s JOIN conversations c ON c.id = s.conversation_id
              JOIN summary_translations t ON t.conversation_id = s.conversation_id AND t.language = $2
             WHERE c.user_id = $1 AND s.status = 'ready' AND c.language <> $2
               AND (t.stance IS NOT NULL OR ($6 AND t.started_at IS NOT NULL))
         ) j
         WHERE status = 'pending' OR touched > now() - make_interval(secs => $3)
         ORDER BY started_at DESC, kind, conversation_id
         LIMIT $5",
    )
    .bind(cu.user.id)
    .bind(&cu.user.language)
    .bind(RECENT_SECS as f64)
    .bind(REPLY_STALE_SECS as f64)
    .bind(LIMIT)
    .bind(state.config.summary_translation_retry_secs.is_some())
    .fetch_all(&state.pool)
    .await?;
    let background: Vec<BackgroundRow> = sqlx::query_as(
        "SELECT id, kind, status, scope, created_at, finished_at, error_code
           FROM ai_jobs
          WHERE owner_user_id = $1
            AND (status IN ('pending', 'running')
                 OR finished_at > now() - make_interval(secs => $2))
          ORDER BY created_at DESC
          LIMIT $3",
    )
    .bind(cu.user.id)
    .bind(RECENT_SECS as f64)
    .bind(LIMIT)
    .fetch_all(&state.pool)
    .await?;
    let mut jobs: Vec<AiJob> = rows.into_iter().map(AiJob::from).collect();
    jobs.extend(background.into_iter().map(|r| background_job(r).0));
    jobs.sort_by_key(|j| std::cmp::Reverse(j.started_at));
    jobs.truncate(LIMIT as usize);
    Ok(Json(ActiveJobs { jobs }))
}

#[derive(FromRow)]
struct BackgroundRow {
    id: Uuid,
    kind: String,
    status: String,
    scope: sqlx::types::Json<JobScope>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
    error_code: Option<String>,
}

fn background_job(r: BackgroundRow) -> (AiJob, Option<String>) {
    let status = if r.status == "running" {
        "pending".to_string()
    } else {
        r.status
    };
    (
        AiJob {
            id: r.id.to_string(),
            label_key: format!("jobs.{}", r.kind),
            kind: r.kind,
            retryable: status == "failed",
            status,
            scope: r.scope.0,
            started_at: r.created_at,
            finished_at: r.finished_at,
        },
        r.error_code,
    )
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AiJobDetail {
    #[serde(flatten)]
    job: AiJob,
    /// 失敗時的固定錯誤代碼（例如 `ai_unavailable`、`interrupted`），不含任何診斷內容。
    error_code: Option<String>,
    /// 與錯誤有關的欄位（例如教室 AI 設定的 `primary`、`fallback_2`），沒有就是 null。
    error_target: Option<String>,
}

/// 查詢自己的一個背景工作。
#[utoipa::path(
    get,
    path = "/api/ai-jobs/{id}",
    tag = "conversations",
    summary = "查詢一個背景 AI 工作",
    description = "只有發起者能查；他人的與不存在的工作一律 404。回傳工作狀態與固定錯誤代碼，不含任何內容（S-20）。",
    params(("id" = Uuid, Path, description = "工作 ID")),
    responses((status = 200, description = "工作", body = AiJobDetail), (status = 404, description = "not_found", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn get_job(
    AnyCurrentUser(cu): AnyCurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<AiJobDetail>, ApiError> {
    let row: BackgroundRow = sqlx::query_as(
        "SELECT id, kind, status, scope, created_at, finished_at, error_code
           FROM ai_jobs WHERE id = $1 AND owner_user_id = $2",
    )
    .bind(id)
    .bind(cu.user.id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let error_target: Option<String> =
        sqlx::query_scalar("SELECT result ->> 'target' FROM ai_jobs WHERE id = $1")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    let (job, error_code) = background_job(row);
    Ok(Json(AiJobDetail {
        job,
        error_code,
        error_target,
    }))
}

#[derive(Deserialize)]
pub(crate) struct AdminJobsQuery {
    status: Option<String>,
    kind: Option<String>,
    limit: Option<String>,
}

#[derive(Default, FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct AdminAiJobSummary {
    pending: i64,
    stale: i64,
    failed_24h: i64,
    ready_24h: i64,
}

#[derive(FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct AdminAiJobItem {
    id: String,
    kind: String,
    /// `pending`、`ready`、`failed`
    status: String,
    /// 進行中超過 5 分鐘尚未結束
    stale: bool,
    error_code: Option<String>,
    error_target: Option<String>,
    user_id: Option<Uuid>,
    classroom_id: Option<Uuid>,
    conversation_id: Option<Uuid>,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AdminAiJobsView {
    summary: AdminAiJobSummary,
    items: Vec<AdminAiJobItem>,
}

const ADMIN_JOBS_CTE: &str = "
    WITH all_jobs AS (
        SELECT id::text AS id,
               kind,
               CASE WHEN status = 'running' THEN 'pending' ELSE status END AS status,
               error_code,
               result ->> 'target' AS error_target,
               owner_user_id AS user_id,
               CASE WHEN (scope ->> 'classroom_id') ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
                    THEN (scope ->> 'classroom_id')::uuid END AS classroom_id,
               CASE WHEN (scope ->> 'conversation_id') ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
                    THEN (scope ->> 'conversation_id')::uuid END AS conversation_id,
               created_at AS started_at,
               finished_at
          FROM ai_jobs
        UNION ALL
        SELECT 'summary:' || s.conversation_id::text,
               'summary',
               s.status,
               NULL::text,
               NULL::text,
               c.user_id,
               c.classroom_id,
               s.conversation_id,
               s.started_at,
               s.completed_at
          FROM summaries s JOIN conversations c ON c.id = s.conversation_id
        UNION ALL
        SELECT 'radar:' || r.conversation_id::text,
               'radar',
               r.status,
               NULL::text,
               NULL::text,
               c.user_id,
               c.classroom_id,
               r.conversation_id,
               r.started_at,
               r.completed_at
          FROM conversation_radar_results r JOIN conversations c ON c.id = r.conversation_id
        UNION ALL
        SELECT 'argument_tree:' || t.conversation_id::text,
               'argument_tree',
               t.status,
               NULL::text,
               NULL::text,
               c.user_id,
               c.classroom_id,
               t.conversation_id,
               t.updated_at,
               t.completed_at
          FROM conversation_argument_trees t JOIN conversations c ON c.id = t.conversation_id
        UNION ALL
        SELECT 'reply:' || c.id::text,
               'reply',
               'pending',
               NULL::text,
               NULL::text,
               c.user_id,
               c.classroom_id,
               c.id,
               c.generating_since,
               NULL::timestamptz
          FROM conversations c
         WHERE c.generating_since IS NOT NULL
           AND c.generating_since > now() - make_interval(secs => $1)
    ),
    recent_jobs AS (
        SELECT id, kind, status,
               (status = 'pending' AND started_at < now() - interval '5 minutes') AS stale,
               error_code, error_target, user_id, classroom_id, conversation_id,
               started_at, finished_at
          FROM all_jobs
         WHERE status = 'pending'
            OR started_at >= now() - interval '24 hours'
            OR finished_at >= now() - interval '24 hours'
    )
";

fn parse_admin_limit(raw: Option<&str>) -> Result<usize, ApiError> {
    match raw {
        None => Ok(ADMIN_DEFAULT_LIMIT),
        Some(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=ADMIN_MAX_LIMIT).contains(n))
            .ok_or_else(|| ApiError::bad_request("invalid_limit", "分頁大小不正確")),
        Some(_) => Err(ApiError::bad_request("invalid_limit", "分頁大小不正確")),
    }
}

/// 管理者全站背景 AI 工作監控：彙總進行中、逾時滯留與最近 24 小時內的背景 AI 工作。
#[utoipa::path(
    get,
    path = "/api/admin/ai-jobs",
    tag = "admin",
    summary = "全站背景 AI 工作監控（管理者）",
    description = "顯示進行中、滯留超過 5 分鐘，以及最近 24 小時內結束的 AI 背景工作（總結、雷達、論證樹、對話回覆、重新分組等），不含內容原文。",
    params(
        ("status" = Option<String>, Query, description = "pending、failed 或 ready"),
        ("kind" = Option<String>, Query, description = "工作種類，例如 summary、radar、argument_tree、reply、regroup"),
        ("limit" = Option<usize>, Query, description = "1–200，預設 50")
    ),
    responses(
        (status = 200, body = AdminAiJobsView),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 503, body = ErrorBody)
    )
)]
pub(crate) async fn admin_list(
    _: RequireAdmin,
    State(state): State<AppState>,
    query: Result<Query<AdminJobsQuery>, QueryRejection>,
) -> Result<Json<AdminAiJobsView>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_filter())?;
    let status = match query.status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s @ ("pending" | "failed" | "ready")) => Some(s.to_owned()),
        Some(_) => return Err(ApiError::invalid_filter()),
    };
    let kind = match query.kind.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(k) if k.chars().count() <= 64 => Some(k.to_owned()),
        Some(_) => return Err(ApiError::invalid_filter()),
    };
    let limit = parse_admin_limit(query.limit.as_deref())?;

    let summary_sql = format!(
        "{ADMIN_JOBS_CTE}
         SELECT count(*) FILTER (WHERE status = 'pending')::bigint AS pending,
                count(*) FILTER (WHERE stale)::bigint AS stale,
                count(*) FILTER (WHERE status = 'failed')::bigint AS failed_24h,
                count(*) FILTER (WHERE status = 'ready')::bigint AS ready_24h
           FROM recent_jobs"
    );
    let items_sql = format!(
        "{ADMIN_JOBS_CTE}
         SELECT id, kind, status, stale, error_code, error_target, user_id, classroom_id,
                conversation_id, started_at, finished_at
           FROM recent_jobs
          WHERE ($2::text IS NULL OR status = $2)
            AND ($3::text IS NULL OR kind = $3)
          ORDER BY (status = 'pending') DESC, stale DESC, started_at DESC
          LIMIT $4"
    );

    let load = async {
        let summary = sqlx::query_as::<_, AdminAiJobSummary>(sqlx::AssertSqlSafe(summary_sql))
            .bind(REPLY_STALE_SECS as f64)
            .fetch_one(&state.pool);
        let items = sqlx::query_as::<_, AdminAiJobItem>(sqlx::AssertSqlSafe(items_sql))
            .bind(REPLY_STALE_SECS as f64)
            .bind(status.as_deref())
            .bind(kind.as_deref())
            .bind(limit as i64)
            .fetch_all(&state.pool);
        tokio::try_join!(summary, items)
    };

    let (summary, items) = match tokio::time::timeout(crate::READY_DB_TIMEOUT, load).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(error)) => {
            tracing::warn!(class = %crate::error::db_error_class(&error), "admin ai jobs read failed");
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "ai_jobs_unavailable",
                "AI 背景工作狀態暫時無法讀取",
            ));
        }
        Err(_) => {
            tracing::warn!(class = "timeout", "admin ai jobs read failed");
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "ai_jobs_unavailable",
                "AI 背景工作狀態暫時無法讀取",
            ));
        }
    };

    Ok(Json(AdminAiJobsView { summary, items }))
}

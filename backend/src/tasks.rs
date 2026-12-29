use std::num::NonZeroU32;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, patch, post},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use crate::{
    AppState, achievements,
    audit::{self, AuditAction, AuditEntry},
    auth::{RequireAdmin, RequireStudent},
    error::ApiError,
    points::{self, Entry, Source},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/tasks", get(list))
        .route("/api/tasks/{id}/claim", post(claim))
        .route("/api/admin/tasks", get(admin_list))
        .route("/api/admin/tasks/{id}", patch(update))
}

/// What a task counts within its period (S-07.4 3.2).
#[derive(Clone, Copy, Debug, sqlx::Type, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub(crate) enum TaskCondition {
    Conversations,
    Practices,
    ActiveDays,
    Topics,
    DailyTaskClaims,
}

#[derive(Clone, Debug, FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct Task {
    id: String,
    period: String,
    condition: TaskCondition,
    goal: i32,
    reward: i32,
}

#[derive(FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct TaskView {
    id: String,
    period: String,
    condition: TaskCondition,
    goal: i32,
    reward: i32,
    period_start: NaiveDate,
    progress: i64,
    claimed: bool,
}

impl TaskView {
    fn new(task: Task, period_start: NaiveDate, progress: i64, claimed: bool) -> Self {
        Self {
            id: task.id,
            period: task.period,
            condition: task.condition,
            goal: task.goal,
            reward: task.reward,
            period_start,
            progress,
            claimed,
        }
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Claim {
    period_start: NaiveDate,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TaskUpdate {
    /// 1–100；每週對話天數最多 7
    #[schema(minimum = 1, maximum = 100)]
    goal: i32,
    #[schema(minimum = 1, maximum = 10000)]
    reward: i32,
}

const MAX_GOAL: i32 = 100;
/// 一週只有 7 天，天數目標再高就永遠完成不了。
const MAX_ACTIVE_DAYS_GOAL: i32 = 7;
const MAX_REWARD: i32 = 10_000;

async fn period_start(conn: &mut PgConnection, period: &str) -> Result<NaiveDate, sqlx::Error> {
    sqlx::query_scalar("SELECT CASE WHEN $1 = 'weekly' THEN date_trunc('week', clock_timestamp() AT TIME ZONE 'Asia/Taipei')::date ELSE (clock_timestamp() AT TIME ZONE 'Asia/Taipei')::date END")
        .bind(period).fetch_one(conn).await
}

async fn progress(
    conn: &mut PgConnection,
    user_id: Uuid,
    task: &Task,
    start: NaiveDate,
) -> Result<i64, sqlx::Error> {
    let counted = match task.condition {
        TaskCondition::Conversations => "count(*)",
        TaskCondition::Practices => "count(*) FILTER (WHERE is_practice)",
        TaskCondition::ActiveDays => {
            "count(DISTINCT (completed_at AT TIME ZONE 'Asia/Taipei')::date)"
        }
        TaskCondition::Topics => "count(DISTINCT topic_id)",
        TaskCondition::DailyTaskClaims => return daily_task_claims(conn, user_id, start).await,
    };
    // `counted` is one of the fixed expressions above, never request data.
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {counted} FROM achievement_completion_events
         WHERE user_id = $1
           AND completed_at >= ($2::date::timestamp AT TIME ZONE 'Asia/Taipei')
           AND completed_at < (($2::date + CASE WHEN $3 = 'weekly' THEN 7 ELSE 1 END)::timestamp AT TIME ZONE 'Asia/Taipei')"
    )))
    .bind(user_id)
    .bind(start)
    .bind(&task.period)
    .fetch_one(conn)
    .await
}

/// Daily tasks claimed for a day of the week that starts on `week_start`. The day comes from the
/// ledger `source_id` (see [`source_id`]), not from when the reward was paid.
async fn daily_task_claims(
    conn: &mut PgConnection,
    user_id: Uuid,
    week_start: NaiveDate,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger l
         JOIN tasks t ON t.period = 'daily'
         CROSS JOIN generate_series(0, 6) AS day
         WHERE l.user_id = $1 AND l.source_type = 'task'
           AND l.source_id = t.id || ':' || ($2::date + day)",
    )
    .bind(user_id)
    .bind(week_start)
    .fetch_one(conn)
    .await
}

fn source_id(id: &str, start: NaiveDate) -> String {
    format!("{id}:{start}")
}

async fn claimed(
    conn: &mut PgConnection,
    user_id: Uuid,
    source_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM point_ledger
                        WHERE user_id = $1 AND source_type = 'task' AND source_id = $2)",
    )
    .bind(user_id)
    .bind(source_id)
    .fetch_one(conn)
    .await
}

#[utoipa::path(get, path = "/api/tasks", tag = "tasks", summary = "我的任務", responses((status = 200, body = [TaskView])))]
pub(crate) async fn list(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
) -> Result<Json<Vec<TaskView>>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let tasks: Vec<Task> =
        sqlx::query_as("SELECT id, period, condition, goal, reward FROM tasks ORDER BY sort_order")
            .fetch_all(&mut *conn)
            .await?;
    let mut views = Vec::with_capacity(tasks.len());
    for task in tasks {
        let start = period_start(&mut conn, &task.period).await?;
        let progress = progress(&mut conn, cu.user.id, &task, start).await?;
        let claimed = claimed(&mut conn, cu.user.id, &source_id(&task.id, start)).await?;
        views.push(TaskView::new(task, start, progress, claimed));
    }
    Ok(Json(views))
}

#[utoipa::path(post, path = "/api/tasks/{id}/claim", tag = "tasks", summary = "領取任務獎勵", params(("id" = String, Path)), request_body = Claim, responses((status = 200, body = TaskView), (status = 409, body = crate::error::ErrorBody)))]
pub(crate) async fn claim(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Claim>,
) -> Result<Json<TaskView>, ApiError> {
    let mut tx = state.pool.begin().await?;
    achievements::lock_catalog_for_event(&mut tx).await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR NO KEY UPDATE")
        .bind(cu.user.id)
        .execute(&mut *tx)
        .await?;
    let task: Task = sqlx::query_as(
        "SELECT id, period, condition, goal, reward FROM tasks WHERE id=$1 FOR SHARE",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let start = period_start(&mut tx, &task.period).await?;
    if body.period_start != start {
        return Err(ApiError::conflict("conflict", "任務週期已結束"));
    }
    let progress = progress(&mut tx, cu.user.id, &task, start).await?;
    if progress < i64::from(task.goal) {
        return Err(ApiError::conflict("conflict", "尚未完成任務"));
    }
    let source_id = source_id(&task.id, start);
    let points = NonZeroU32::new(task.reward as u32).ok_or_else(ApiError::internal)?;
    let entry = Entry::award(cu.user.id, points, "task_reward", Source::Task, &source_id);
    if !points::record(&mut tx, &entry).await? {
        return Err(ApiError::conflict("conflict", "任務獎勵已領取"));
    }
    achievements::record_task_reward_in_tx(&mut tx, cu.user.id).await?;
    tx.commit().await?;
    Ok(Json(TaskView::new(task, start, progress, true)))
}

#[utoipa::path(get, path = "/api/admin/tasks", tag = "tasks", summary = "任務設定（管理者）", responses((status = 200, body = [Task])))]
pub(crate) async fn admin_list(
    RequireAdmin(_): RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<Vec<Task>>, ApiError> {
    Ok(Json(
        sqlx::query_as("SELECT id, period, condition, goal, reward FROM tasks ORDER BY sort_order")
            .fetch_all(&state.pool)
            .await?,
    ))
}

#[utoipa::path(patch, path = "/api/admin/tasks/{id}", tag = "tasks", summary = "修改任務設定（管理者）", params(("id" = String, Path)), request_body = TaskUpdate, responses((status = 200, body = Task), (status = 400, body = crate::error::ErrorBody)))]
pub(crate) async fn update(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<TaskUpdate>,
) -> Result<Json<Task>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let old: Task = sqlx::query_as(
        "SELECT id, period, condition, goal, reward FROM tasks WHERE id=$1 FOR UPDATE",
    )
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let max_goal = if matches!(old.condition, TaskCondition::ActiveDays) {
        MAX_ACTIVE_DAYS_GOAL
    } else {
        MAX_GOAL
    };
    // 沒改動的欄位不檢查：上限訂定之前的設定仍能只改另一欄（S-22）
    if body.goal != old.goal && !(1..=max_goal).contains(&body.goal) {
        return Err(ApiError::bad_request(
            "invalid_task_goal",
            "任務目標必須介於 1 到 100，對話天數最多 7",
        ));
    }
    if body.reward != old.reward && !(1..=MAX_REWARD).contains(&body.reward) {
        return Err(ApiError::bad_request(
            "invalid_task_reward",
            "任務獎勵必須介於 1 到 10,000",
        ));
    }
    let new: Task = sqlx::query_as(
        "UPDATE tasks SET goal=$2, reward=$3 WHERE id=$1 RETURNING id, period, condition, goal, reward",
    )
    .bind(&id)
    .bind(body.goal)
    .bind(body.reward)
    .fetch_one(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::TaskUpdated, &id).values(Some(&old), &new),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(new))
}

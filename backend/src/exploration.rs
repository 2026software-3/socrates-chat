//! Student-only opt-in experimental exploration preview. Raw analysis is never returned.
use crate::{
    AppState, argument_registry::Registry, auth::RequireStudent, chat::owned_conversation,
    error::ApiError,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use serde::Serialize;
use sqlx::types::Json as SqlJson;
use utoipa::ToSchema;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/conversations/{id}/exploration", get(read))
        .route(
            "/api/conversations/{id}/exploration/debug",
            get(crate::exploration_debug::read),
        )
}

#[derive(Serialize, ToSchema)]
pub struct Axis {
    branch_id: String,
    label: String,
    score: f64,
    debt: f64,
    stance_summary: String,
    evidence_refs: Vec<Uuid>,
    /// `active`：仍在討論的立場；`superseded`：學生已改採新立場，這條線保留作紀錄（已修正）。
    status: String,
}
#[derive(Serialize, ToSchema)]
pub struct RemainingQuestion {
    id: String,
    branch_id: String,
    question: String,
    critical: bool,
}
#[derive(Serialize, ToSchema)]
pub struct ExplorationView {
    schema_version: String,
    parameter_version: Option<String>,
    pub(crate) status: String,
    experimental: bool,
    /// None denotes uncapped raw axis scores; historical snapshots retain their cap.
    axis_cap: Option<f64>,
    axes: Vec<Axis>,
    remaining_questions: Vec<RemainingQuestion>,
    termination_reason: Option<String>,
}

#[utoipa::path(get,path="/api/conversations/{id}/exploration",tag="conversations",
    params(("id"=Uuid,Path,description="Owned conversation ID")),
    responses((status=200,description="Experimental exploration preview; unavailable when disabled",body=ExplorationView)))]
pub(crate) async fn read(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ExplorationView>, ApiError> {
    owned_conversation(&state, cu.user.id, id).await?;
    Ok(Json(view(&state, id).await?))
}

pub(crate) async fn view(state: &AppState, id: Uuid) -> Result<ExplorationView, ApiError> {
    let mut view = ExplorationView {
        schema_version: "addc-exploration-v0.2".into(),
        parameter_version: None,
        status: "unavailable".into(),
        experimental: true,
        axis_cap: Some(100.),
        axes: vec![],
        remaining_questions: vec![],
        termination_reason: None,
    };
    if !state.config.exploration_view_enabled {
        return Ok(view);
    }
    let registry: Option<SqlJson<Registry>> =
        sqlx::query_scalar("SELECT state FROM exploration_states WHERE conversation_id=$1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    if let Some(SqlJson(r)) = registry {
        let status: String = sqlx::query_scalar("SELECT status FROM conversations WHERE id=$1")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
        let latest: Option<Uuid> = sqlx::query_scalar("SELECT id FROM messages WHERE conversation_id=$1 AND role='student' ORDER BY seq DESC LIMIT 1").bind(id).fetch_optional(&state.pool).await?;
        view.parameter_version = Some(r.parameters.version.clone());
        view.axis_cap = if r.parameters.uncapped_axes {
            None
        } else {
            Some(r.parameters.branch_max)
        };
        view.status = if status == "ended"
            && !r.partial
            && r.rejected_turns == 0
            && latest == r.last_evaluated_student_message_id
        {
            "complete"
        } else {
            "partial"
        }
        .into();
        view.axes = r
            .branches
            .into_iter()
            .filter(|b| b.status == "active" || b.status == crate::argument_registry::SUPERSEDED)
            .map(|b| Axis {
                branch_id: b.id,
                label: b.label,
                score: b.score,
                debt: b.debt,
                stance_summary: b.proposition,
                evidence_refs: b.evidence_refs,
                status: b.status,
            })
            .collect();
        view.remaining_questions = r
            .debts
            .into_iter()
            .filter(|d| d.status == "open")
            .map(|d| RemainingQuestion {
                id: d.id,
                branch_id: d.branch,
                question: d.question,
                critical: d.critical,
            })
            .collect();
        view.termination_reason = if status == "ended" && r.local_autonomy {
            Some(sqlx::query_scalar::<_,String>("SELECT reason FROM exploration_evaluations WHERE conversation_id=$1 AND debug->>'actual_ended'='true' ORDER BY revision DESC LIMIT 1")
                .bind(id).fetch_optional(&state.pool).await?.unwrap_or_else(||"USER_OR_EXTERNAL_END".into()))
        } else if status == "ended" {
            Some("LEGACY_OR_USER_END".into())
        } else {
            None
        };
    }
    Ok(view)
}

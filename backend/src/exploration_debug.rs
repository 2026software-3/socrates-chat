//! Local owner-only inspection. Sensitive analysis stays out of tracing/admin interfaces.
use crate::{
    AppState, argument_registry::Registry, auth::RequireStudent, chat::owned_conversation,
    error::ApiError,
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use sqlx::types::Json as DbJson;
use uuid::Uuid;

/// Separates recorded evidence from the unchanged baseline decision input.
pub fn mathematics(registry: &Registry) -> Value {
    let raw = registry.raw_axis_scores();
    json!({"p_raw":raw.values().sum::<f64>(),"p_total":registry.scores.p,
        "p_effective":-(-registry.scores.p/registry.parameters.tau_p).exp_m1(),
        "theta_p":registry.parameters.theta_p,"tau_p":registry.parameters.tau_p,
        "axis_cap":if registry.parameters.uncapped_axes {None} else {Some(registry.parameters.branch_max)},"global_cap":null,
        "axes":registry.branches.iter().filter(|b|b.status=="active"||b.status==crate::argument_registry::SUPERSEDED).map(|b|
            json!({"id":b.id,"p_raw":raw.get(&b.id),"p_axis":b.score,"status":b.status})).collect::<Vec<_>>(),
        "interpretation":"active unique ledger evidence; p_total follows this conversation's axis-cap snapshot; not lifetime earned points"})
}

fn historical_mathematics(debug: &Value) -> Option<Value> {
    let mut registry =
        Registry::new(serde_json::from_value(debug["parameters"].clone()).ok()?).ok()?;
    registry.scores = serde_json::from_value(debug["after"].clone()).ok()?;
    registry.branches = serde_json::from_value(debug["branches"].clone()).ok()?;
    registry.events = serde_json::from_value(debug["events"].clone()).ok()?;
    Some(mathematics(&registry))
}

pub fn evaluation(
    before: &Registry,
    after: &Registry,
    raw: Option<&Value>,
    accepted: bool,
    reason: &str,
) -> Value {
    let p = &after.parameters;
    let normal_p = -(-after.scores.p / p.tau_p).exp_m1();
    let normal_d = -(-after.scores.d / p.tau_d).exp_m1();
    let gain = raw
        .and_then(|v| v.get("progress_class"))
        .and_then(Value::as_str);
    let events: Vec<_> = after.events.iter().map(|e| json!({"id":e.id,"branch":e.branch,"kind":e.kind,"active":e.active,"raw_weight":if e.active {p.event_weights[e.kind.index()]} else {0.}})).collect();
    let debts: Vec<_> = after.debts.iter().map(|d| json!({"id":d.id,"branch":d.branch,"kind":d.kind,"status":d.status,"weight":if d.status=="open" {p.debt_weights[d.kind.index()]} else {0.},"critical":d.critical})).collect();
    json!({"version":"addc-local-debug-v1","accepted":accepted,"reason":reason,
        "strategy_protocol_patch": after.strategy.as_ref().map(|_| crate::exploration_strategy::PROTOCOL_PATCH_VERSION),
        "delivered_reply": after.delivered_replies.last(),
        "parameters":p,"before":before.scores,"after":after.scores,
        "math_before":mathematics(before),"math_after":mathematics(after),
        "delta":{"p":after.scores.p-before.scores.p,"d":after.scores.d-before.scores.d,"h":after.scores.h-before.scores.h,"f":after.scores.f-before.scores.f},
        "h":{"previous":before.scores.h,"progress_class_proposed":gain,"beta":p.beta,"threshold":p.stagnation_threshold,"changed":accepted && before.scores.h!=after.scores.h},
        "f":{"p":after.scores.p,"d":after.scores.d,"h":after.scores.h,"normalized_p":normal_p,"normalized_d":normal_d,"z":p.theta_p*normal_p-p.theta_d*normal_d+p.theta_h*after.scores.h+p.bias,"threshold":p.ready_threshold},
        "candidate_before":before.candidate,"candidate_after":after.candidate,"ready_since_turn":after.ready_since_turn,
        "thresholds_met":{"f":after.scores.f>=p.ready_threshold,"h":after.scores.h>=p.stagnation_threshold},
        "event_contributions":events,"debt_contributions":debts,
        "actual_ended":false,"branches":after.branches,"debts":after.debts,"events":after.events,
        "strategy_before":before.strategy,"strategy_after":after.strategy,
        "proposed_operations":raw.filter(|r|r.to_string().len()<=24000)})
}

/// Read-time presentation only: rejected turns are gaps, not zero-valued measurements.
fn scoring_row(mut row: Value) -> Value {
    let accepted = row["accepted"].as_bool() == Some(true);
    let partial = accepted && row["debug"]["progress_observed"] == false;
    if let Some(math) = historical_mathematics(&row["debug"]) {
        row["debug"]["math_after"] = math;
    }
    row["scoring_status"] = json!(if partial {
        "partial"
    } else if accepted {
        "scored"
    } else {
        "not_scored"
    });
    row["score_sample"] = if accepted {
        row["debug"]["after"].clone()
    } else {
        Value::Null
    };
    if accepted && row["debug"]["math_after"].is_object() {
        row["score_sample"]["p_raw"] = row["debug"]["math_after"]["p_raw"].clone();
        row["score_sample"]["p_effective"] = row["debug"]["math_after"]["p_effective"].clone();
    }
    if partial {
        row["score_sample"]["h"] = Value::Null;
        row["score_sample"]["f"] = Value::Null;
    }
    row["metadata_issue"] = if partial {
        json!("H_AND_F_UNOBSERVED")
    } else if accepted {
        Value::Null
    } else if row["reason"] == "invalid_schema" && !row["debug"]["proposed_operations"].is_object()
    {
        json!("exploration_must_be_object")
    } else {
        row["reason"].clone()
    };
    row
}

pub(crate) async fn record_calls_data(
    state: &AppState,
    id: Uuid,
    student: Uuid,
    outcome: &str,
    measurements: &Value,
) {
    if let Err(e)=sqlx::query("INSERT INTO exploration_call_traces(id,conversation_id,student_message_id,outcome,measurements) VALUES ($1,$2,$3,$4,$5)")
        .bind(Uuid::new_v4()).bind(id).bind(student).bind(outcome).bind(DbJson(measurements)).execute(&state.pool).await {
        tracing::warn!(class=%crate::error::db_error_class(&e),"failed to save local exploration measurements");
    }
}

#[utoipa::path(get,path="/api/conversations/{id}/exploration/debug",tag="conversations",
 params(("id"=Uuid,Path,description="Owned local experiment conversation")),
 responses((status=200,description="Local developer inspection; sensitive owner-only analysis, never admin",body=Value),(status=404,description="Local mode disabled or not a local experiment")))]
pub(crate) async fn read(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    if !state.config.exploration_local_active {
        return Err(ApiError::not_found());
    }
    let conversation = owned_conversation(&state, cu.user.id, id).await?;
    let snapshot: Option<(DbJson<Registry>,String,String)> = sqlx::query_as(
        "SELECT state,prompt_version,rule_version FROM exploration_states WHERE conversation_id=$1 AND mode='local_active'",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((DbJson(snapshot), prompt_version, rule_version)) = snapshot else {
        return Err(ApiError::not_found());
    };
    let evaluations:Vec<Value>=sqlx::query_scalar::<_,DbJson<Value>>("SELECT jsonb_build_object('student_message_id',student_message_id,'ai_message_id',ai_message_id,'revision',revision,'accepted',accepted,'reason',reason,'debug',debug) FROM exploration_evaluations WHERE conversation_id=$1 ORDER BY revision").bind(id).fetch_all(&state.pool).await?.into_iter().map(|v|scoring_row(v.0)).collect();
    let calls:Vec<Value>=sqlx::query_scalar::<_,DbJson<Value>>("SELECT jsonb_build_object('student_message_id',student_message_id,'outcome',outcome,'measurements',measurements) FROM exploration_call_traces WHERE conversation_id=$1 ORDER BY created_at,id").bind(id).fetch_all(&state.pool).await?.into_iter().map(|v|v.0).collect();
    let score_series:Vec<_>=evaluations.iter().map(|e|json!({"revision":e["revision"],"scores":e["score_sample"],"status":e["scoring_status"],"reason":e["metadata_issue"]})).collect();
    let unscored_turns = evaluations.iter().filter(|e| e["accepted"] != true).count();
    let actual_reason = if conversation.status == "ended" {
        evaluations
            .iter()
            .rev()
            .find(|e| e["debug"]["actual_ended"] == true)
            .map(|e| e["reason"].clone())
            .unwrap_or(json!("USER_OR_EXTERNAL_END"))
    } else {
        Value::Null
    };
    let mut response=Json(json!({"conversation_status":conversation.status,"actual_termination_reason":actual_reason,"mode":"local_active","prompt_version":prompt_version,"rule_version":rule_version,"unscored_turns":unscored_turns,"score_series":score_series,"mathematics":mathematics(&snapshot),"strategy":snapshot.strategy,"snapshot":snapshot,"evaluations":evaluations,"calls":calls,"token_note":"Provider-reported values only. Missing usage remains null; retries with unreported usage are not zero. Chat and summary calls are separate; semantic analysis shares the chat call, not a separately measured call."})).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

pub(crate) fn measurement(
    kind: &str,
    retry: i32,
    elapsed_ms: f64,
    trace: &crate::observability::diagnostics::AiSnapshot,
    success: bool,
) -> Value {
    json!({"kind":kind,"retry":retry,"success":success,"latency_ms":elapsed_ms,
        "model":trace.model,"provider_http_requests":trace.requests,"model_invocations":1,
        "reported_input_tokens":trace.usage.and_then(|u|u.input),"reported_output_tokens":trace.usage.and_then(|u|u.output),
        "token_source":if trace.usage.is_some(){"provider"}else{"unavailable"},
        "usage_coverage":if trace.requests>1{"final_response_only; earlier attempts may be unreported"}else{"reported_response"}})
}

pub(crate) async fn record_calls(
    state: &AppState,
    id: Uuid,
    student: Uuid,
    kind: &str,
    calls: &[Value],
) {
    let requests: i64 = calls
        .iter()
        .filter_map(|v| v["provider_http_requests"].as_i64())
        .sum();
    record_calls_data(state,id,student,kind,&json!({"kind":kind,"model_invocations":calls.len(),"provider_http_requests":requests,"attempts":calls})).await;
}

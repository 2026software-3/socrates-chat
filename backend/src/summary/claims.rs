//! 送給 AI 的只有主張短句與題目標題，不含姓名、電子郵件或對話原文。分組失敗不影響總結本身，
//! 該場只是暫時沒有群組。

use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    ai::job_store,
    ai::{
        AiError, AiRequest, ChatRole, ChatTurn, build_group_assign_prompt, build_regroup_prompt,
        collect_background, is_no_clear_claim, no_clear_claim, parse_group_name, parse_regroup,
        regroup_user_message,
    },
    auth::RequireTeacher,
    catalog::activity_store,
    error::{ApiError, db_error_class},
    observability::diagnostics::{self, AiActivity},
};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/dashboard/class/regroup", post(regroup))
}

/// 把一場對話的主張歸入群組（背景呼叫，盡力而為）。
///
/// 群組名稱是給教師看的，而且同一活動的學生可能各用不同語言，所以名稱一律用教室擁有者
/// （建立教室的教師）的語言，不用學生自己的對話語言；重新分組用的是按下按鈕的教師的語言，
/// 兩者在同一間教室內是同一個人。
pub async fn assign_group(
    state: &AppState,
    conversation: Uuid,
    activity: Uuid,
    topic: &str,
    claim: &str,
) {
    if let Err(e) = try_assign(state, conversation, activity, topic, claim).await {
        tracing::warn!(class = %db_error_class(&e), "claim grouping bookkeeping failed");
    }
}

#[derive(sqlx::FromRow)]
struct AssignSource {
    language: String,
    user_id: Option<Uuid>,
    classroom_id: Uuid,
}

async fn try_assign(
    state: &AppState,
    conversation: Uuid,
    activity: Uuid,
    topic: &str,
    claim: &str,
) -> Result<(), sqlx::Error> {
    let topic_id: Option<Uuid> =
        sqlx::query_scalar("SELECT topic_id FROM conversations WHERE id = $1 AND activity_id = $2")
            .bind(conversation)
            .bind(activity)
            .fetch_optional(&state.pool)
            .await?
            .flatten();
    let Some(topic_id) = topic_id else {
        return Ok(());
    };
    let (source, existing): (Option<AssignSource>, Vec<(String,)>) = tokio::try_join!(
        sqlx::query_as(
            "SELECT u.language, c.user_id, a.classroom_id
             FROM activities a
             JOIN classrooms cl ON cl.id = a.classroom_id
             JOIN users u ON u.id = cl.created_by
             LEFT JOIN conversations c ON c.activity_id = a.id AND c.id = $2
             WHERE a.id = $1",
        )
        .bind(activity)
        .bind(conversation)
        .fetch_optional(&state.pool),
        sqlx::query_as(
            "SELECT name FROM claim_groups WHERE activity_id = $1 AND topic_id = $2 ORDER BY created_at, name",
        )
        .bind(activity)
        .bind(topic_id)
        .fetch_all(&state.pool),
    )?;
    let (language, user, classroom) = match source {
        Some(source) => (source.language, source.user_id, Some(source.classroom_id)),
        None => ("zh-TW".to_owned(), None, None),
    };
    // 沒有表態的學生不交給 AI 分：直接進「未明確表態」群，不混進實質主張
    if is_no_clear_claim(claim) {
        let group =
            upsert_group(&state.pool, activity, topic_id, no_clear_claim(&language)).await?;
        sqlx::query("UPDATE summaries SET claim_group_id = $2 WHERE conversation_id = $1")
            .bind(conversation)
            .bind(group)
            .execute(&state.pool)
            .await?;
        return Ok(());
    }
    let existing: Vec<String> = existing
        .into_iter()
        .map(|(n,)| n)
        .filter(|n| !is_no_clear_claim(n))
        .collect();
    let req = AiRequest {
        system: build_group_assign_prompt(topic, &existing, &language),
        messages: vec![ChatTurn {
            role: ChatRole::User,
            content: claim.to_string(),
        }],
    };
    let system = state.system_route().await;
    let grouped = AiActivity::new("claim_group", user, classroom)
        .statuses(202, 202)
        .run(state, Some(&system.model), 0, async {
            let raw =
                collect_background(system.ai.as_ref(), req, state.config.ai_total_timeout).await?;
            parse_group_name(&raw, &existing).ok_or(AiError::invalid_output())
        })
        .await;
    let Ok(name) = grouped else {
        return Ok(());
    };
    let group = upsert_group(&state.pool, activity, topic_id, &name).await?;
    sqlx::query("UPDATE summaries SET claim_group_id = $2 WHERE conversation_id = $1")
        .bind(conversation)
        .bind(group)
        .execute(&state.pool)
        .await?;
    Ok(())
}

async fn upsert_group(
    pool: &PgPool,
    activity: Uuid,
    topic_id: Uuid,
    name: &str,
) -> Result<Uuid, sqlx::Error> {
    // 同時進來的兩場對話可能搶著建立同名群組：靠唯一約束，輸的人改讀現有的
    sqlx::query(
        "INSERT INTO claim_groups (activity_id, topic_id, name) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(activity)
    .bind(topic_id)
    .bind(name)
    .execute(pool)
    .await?;
    let (id,): (Uuid,) = sqlx::query_as(
        "SELECT id FROM claim_groups WHERE activity_id = $1 AND topic_id = $2 AND name = $3",
    )
    .bind(activity)
    .bind(topic_id)
    .bind(name)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct RegroupBody {
    /// 要重新分組的活動（儀表板上顯示的那個）
    activity_id: Uuid,
    /// 活動內要重新分組的題目
    topic_id: Uuid,
}

/// 教師按「重新分組」：由 AI 把該活動指定題目的全部主張重新分一次。管理者看不到分析結果（S-02.2），不能操作。
///
/// 背景工作（S-20）：這裡只檢查權限、登記工作並回 202，AI 呼叫與寫入在背景完成，切頁或斷線都不會中斷。
/// 同一位教師對同一活動題目已有進行中的重新分組時，回傳那一筆（200），不重複啟動、不重複扣額度。
#[utoipa::path(
    post,
    path = "/api/dashboard/class/regroup",
    tag = "dashboard",
    summary = "請 AI 重新分組某活動題目的主張（背景工作）",
    description = "回 202 與工作 ID；用 `GET /api/ai-jobs/{id}` 查詢結果。同一題目已有進行中的重新分組時回 200 與那一筆工作。",
    request_body = RegroupBody,
    responses((status = 202, description = "已開始", body = crate::ai::jobs::JobAccepted), (status = 200, description = "已有進行中的重新分組", body = crate::ai::jobs::JobAccepted), (status = 404, description = "not_found：活動不存在、不在自己管理的教室，或題目不屬於活動", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived / no_claims", body = crate::error::ErrorBody), (status = 429, description = "ai_usage_exceeded", body = crate::error::ErrorBody))
)]
pub(crate) async fn regroup(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Json(body): Json<RegroupBody>,
) -> Result<(StatusCode, Json<crate::ai::jobs::JobAccepted>), ApiError> {
    if cu.roles.admin {
        return Err(ApiError::no_permission());
    }
    // 只能重新分組自己教室內的活動；他人的與不存在的活動回應相同
    let activity = activity_store::get_visible(&state.pool, body.activity_id, cu.user.id, false)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !activity.topic_ids.contains(&body.topic_id) {
        return Err(ApiError::not_found());
    }
    crate::classrooms::ensure_writable(&state.pool, activity.classroom_id).await?;
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT s.conversation_id, s.claim, t.title
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         JOIN topics t ON t.id = c.topic_id
         WHERE s.status = 'ready' AND c.activity_id = $1 AND c.topic_id = $2 AND s.claim IS NOT NULL
         ORDER BY c.ended_at, s.conversation_id",
    )
    .bind(body.activity_id)
    .bind(body.topic_id)
    .fetch_all(&state.pool)
    .await?;
    let Some((_, _, title)) = rows.first() else {
        return Err(ApiError::conflict(
            "no_claims",
            "這道題目還沒有可分組的主張",
        ));
    };
    let title = title.clone();
    // 教師按下「重新分組」才發生的 AI 呼叫，計入每位使用者的 AI 用量；沒有得到分組就退回
    let usage_slot = state.charge_ai(cu.user.id)?;
    let scope_key = format!(
        "regroup:{}:{}:{}",
        cu.user.id, body.activity_id, body.topic_id
    );
    let scope = serde_json::json!({
        "classroom_id": activity.classroom_id,
        "activity_id": body.activity_id,
        "topic_id": body.topic_id,
    });
    let registered = job_store::register(
        &state.pool,
        cu.user.id,
        "regroup",
        &scope_key,
        &scope,
        state.config.generation_stale_secs(),
    )
    .await;
    let job = match registered {
        Ok(job_store::Registered::New(id)) => id,
        Ok(job_store::Registered::Existing(id)) => {
            state.refund_ai(cu.user.id, usage_slot);
            return Ok((
                StatusCode::OK,
                Json(crate::ai::jobs::JobAccepted::pending(id)),
            ));
        }
        Err(e) => {
            state.refund_ai(cu.user.id, usage_slot);
            return Err(e.into());
        }
    };
    let task = RegroupTask {
        job,
        user: cu.user.id,
        language: cu.user.language.clone(),
        classroom: activity.classroom_id,
        activity: body.activity_id,
        topic: body.topic_id,
        title,
        rows,
        usage_slot,
    };
    tokio::spawn(diagnostics::inherit_request(run_regroup(state, task)));
    Ok((
        StatusCode::ACCEPTED,
        Json(crate::ai::jobs::JobAccepted::pending(job)),
    ))
}

struct RegroupTask {
    job: Uuid,
    user: Uuid,
    language: String,
    classroom: Uuid,
    activity: Uuid,
    topic: Uuid,
    title: String,
    rows: Vec<(Uuid, String, String)>,
    usage_slot: std::time::Instant,
}

/// 背景執行重新分組；結果寫進資料庫與 `ai_jobs`。失敗時退回 AI 額度。
async fn run_regroup(state: AppState, task: RegroupTask) {
    crate::observability::telemetry::in_component_span("background_job", "claims_regroup", async {
        let job_metric = state.metrics.track_background_job("claims_regroup");
        if !job_store::try_start(&state.pool, task.job).await {
            state.refund_ai(task.user, task.usage_slot);
            job_metric.finish("failed");
            return;
        }
        let outcome = regroup_groups(&state, &task).await;
        let status = if outcome.is_ok() { "ok" } else { "failed" };
        let finished = match &outcome {
            Ok(count) => {
                job_store::finish_ready(
                    &state.pool,
                    task.job,
                    &serde_json::json!({ "groups": count }),
                )
                .await
            }
            Err(code) => {
                state.refund_ai(task.user, task.usage_slot);
                job_store::finish_failed(&state.pool, task.job, code).await
            }
        };
        if let Err(e) = finished {
            tracing::error!(class = %db_error_class(&e), "regroup job bookkeeping failed");
        }
        job_metric.finish(status);
    })
    .await;
}

async fn regroup_groups(state: &AppState, task: &RegroupTask) -> Result<usize, &'static str> {
    let language = task.language.as_str();
    // 「未明確表態」的主張自成一群，不交給 AI；其餘主張的編號要對回 `task.rows`
    let (unclear, stated): (Vec<usize>, Vec<usize>) =
        (0..task.rows.len()).partition(|&i| is_no_clear_claim(&task.rows[i].1));
    let mut groups = if stated.is_empty() {
        // 沒有呼叫 AI：按下時扣的額度退回
        state.refund_ai(task.user, task.usage_slot);
        Vec::new()
    } else {
        ask_regroup(state, task, &stated).await?
    };
    if !unclear.is_empty() {
        // 群組名稱有唯一約束：AI 自己也取了同名群組時併在一起
        let name = no_clear_claim(language);
        match groups.iter_mut().find(|(n, _)| n == name) {
            Some((_, members)) => members.extend(unclear),
            None => groups.push((name.to_owned(), unclear)),
        }
    }
    let count = groups.len();
    apply_groups(state, task, groups)
        .await
        .map_err(|e| match e {
            ApplyError::Archived => "classroom_archived",
            ApplyError::Db(e) => {
                tracing::error!(class = %db_error_class(&e), "regroup write failed");
                "internal"
            }
        })?;
    Ok(count)
}

/// 請 AI 分組 `rows` 中這些索引的主張；回傳的成員是 `task.rows` 的索引。
async fn ask_regroup(
    state: &AppState,
    task: &RegroupTask,
    rows: &[usize],
) -> Result<Vec<(String, Vec<usize>)>, &'static str> {
    let language = task.language.as_str();
    let claims: Vec<String> = rows.iter().map(|&i| task.rows[i].1.clone()).collect();
    let req = AiRequest {
        system: build_regroup_prompt(&task.title, &claims, language),
        messages: vec![ChatTurn {
            role: ChatRole::User,
            content: regroup_user_message(language).into(),
        }],
    };
    let system = state.system_route().await;
    let groups = AiActivity::new("claim_regroup", Some(task.user), Some(task.classroom))
        .statuses(204, 502)
        .run(state, Some(&system.model), 0, async {
            let raw =
                collect_background(system.ai.as_ref(), req, state.config.ai_total_timeout).await?;
            parse_regroup(&raw, claims.len()).ok_or(AiError::invalid_output())
        })
        .await
        .map_err(|_| "ai_unavailable")?;
    Ok(groups
        .into_iter()
        .map(|(name, members)| (name, members.into_iter().map(|i| rows[i]).collect()))
        .collect())
}

enum ApplyError {
    Archived,
    Db(sqlx::Error),
}

impl From<sqlx::Error> for ApplyError {
    fn from(e: sqlx::Error) -> Self {
        ApplyError::Db(e)
    }
}

async fn apply_groups(
    state: &AppState,
    task: &RegroupTask,
    groups: Vec<(String, Vec<usize>)>,
) -> Result<(), ApplyError> {
    let mut tx = state.pool.begin().await?;
    // AI 呼叫期間教室可能被封存：寫入前在交易內再確認一次
    if crate::classrooms::ensure_writable(&mut *tx, task.classroom)
        .await
        .is_err()
    {
        return Err(ApplyError::Archived);
    }
    // 舊群組刪除後，成員的 claim_group_id 會回到空，再依新結果指定
    sqlx::query("DELETE FROM claim_groups WHERE activity_id = $1 AND topic_id = $2")
        .bind(task.activity)
        .bind(task.topic)
        .execute(&mut *tx)
        .await?;
    for (name, members) in groups {
        let (gid,): (Uuid,) = sqlx::query_as(
            "INSERT INTO claim_groups (activity_id, topic_id, name) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(task.activity)
        .bind(task.topic)
        .bind(&name)
        .fetch_one(&mut *tx)
        .await?;
        let ids: Vec<Uuid> = members.into_iter().map(|i| task.rows[i].0).collect();
        sqlx::query("UPDATE summaries SET claim_group_id = $1 WHERE conversation_id = ANY($2)")
            .bind(gid)
            .bind(&ids)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

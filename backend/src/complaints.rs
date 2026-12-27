//! 描述是使用者自己輸入、要給管理者閱讀的文字（S-02.2 的例外）：管理介面顯示原文，
//! 但日誌、稽核日誌與送往 AI 的請求都不得包含；信件不含學號、電子郵件與對話原文。

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::store::display_name_sql,
    auth::{CurrentUser, RequireAdmin},
    error::ApiError,
    mail::{self, ComplaintMail},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/complaints", post(submit))
        .route("/api/admin/complaints", get(list))
        .route("/api/admin/complaints/{id}", patch(update))
        .route("/api/admin/complaints/{id}/resend", post(resend))
}

const CATEGORIES: [&str; 4] = ["connection", "voice", "content", "other"];
const STATUSES: [&str; 2] = ["open", "resolved"];
const MAX_DESCRIPTION_CHARS: usize = 2000;
const MAX_PER_HOUR: i64 = 3;
const MAX_PER_DAY: i64 = 10;
/// 管理者清單一次最多回幾則（新的在前）；客訴量很小，不做分頁。
const LIST_LIMIT: i64 = 200;

const RATE_LIMITED: ApiError = ApiError::new(
    StatusCode::TOO_MANY_REQUESTS,
    "complaint_rate_limited",
    "送出太頻繁，請稍後再試",
);

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewComplaint {
    /// `connection` 連不上、`voice` 語音、`content` 內容、`other` 其他
    category: String,
    /// 必填，去掉前後空白，最多 2000 字
    description: String,
    /// 只在從對話頁開啟表單時帶入；必須是自己的對話。不送對話原文，只送編號
    conversation_id: Option<Uuid>,
}

#[utoipa::path(
    post,
    path = "/api/complaints",
    tag = "complaints",
    summary = "送出客訴（學生與教師）",
    description = "內容會以 email 寄給管理者，並保存在資料庫。每人每小時 3 則、每日 10 則，超過回 429 `complaint_rate_limited`。提交者看不到、也無法追蹤已送出的客訴；寄信失敗不會回錯。",
    request_body = NewComplaint,
    responses(
        (status = 204, description = "已收到"),
        (status = 400, description = "invalid_category、invalid_description", body = crate::error::ErrorBody),
        (status = 404, description = "not_found：附的對話不存在或不是自己的", body = crate::error::ErrorBody),
        (status = 429, description = "complaint_rate_limited", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn submit(
    cu: CurrentUser,
    State(state): State<AppState>,
    Json(body): Json<NewComplaint>,
) -> Result<StatusCode, ApiError> {
    // 只有學生與教師：尚未開通的帳號與純管理者都不能送
    if !cu.roles.student && !cu.roles.teacher {
        return Err(if cu.roles.admin {
            ApiError::no_permission()
        } else {
            ApiError::forbidden("not_enrolled", "尚未開通")
        });
    }
    if !CATEGORIES.contains(&body.category.as_str()) {
        return Err(ApiError::bad_request("invalid_category", "類別不正確"));
    }
    let description = body.description.trim();
    // NUL 字元存不進 Postgres 的 text 欄位，寫入會失敗變成 500，所以在這裡就拒絕
    if description.is_empty()
        || description.chars().count() > MAX_DESCRIPTION_CHARS
        || description.contains('\0')
    {
        return Err(ApiError::bad_request(
            "invalid_description",
            "描述不可為空、不可含控制字元 NUL，且最多 2000 字",
        ));
    }
    let role = if cu.roles.teacher {
        "teacher"
    } else {
        "student"
    };

    let mut tx = state.pool.begin().await?;
    if let Some(conversation) = body.conversation_id {
        let owned: Option<i32> =
            sqlx::query_scalar("SELECT 1 FROM conversations WHERE id = $1 AND user_id = $2")
                .bind(conversation)
                .bind(cu.user.id)
                .fetch_optional(&mut *tx)
                .await?;
        if owned.is_none() {
            return Err(ApiError::not_found());
        }
    }
    // 同一個人的兩個同時送出不能一起越過上限：以交易層級的建議鎖序列化
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))")
        .bind(cu.user.id)
        .execute(&mut *tx)
        .await?;
    let (last_hour, last_day): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE created_at > now() - interval '1 hour'), count(*)
         FROM complaints WHERE user_id = $1 AND created_at > now() - interval '24 hours'",
    )
    .bind(cu.user.id)
    .fetch_one(&mut *tx)
    .await?;
    if last_hour >= MAX_PER_HOUR || last_day >= MAX_PER_DAY {
        return Err(RATE_LIMITED);
    }
    let (id, started): (Uuid, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO complaints (user_id, category, description, conversation_id, submitter_role, mail_send_started_at)
         VALUES ($1, $2, $3, $4, $5, clock_timestamp()) RETURNING id, mail_send_started_at",
    )
    .bind(cu.user.id)
    .bind(&body.category)
    .bind(description)
    .bind(body.conversation_id)
    .bind(role)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    // 背景寄信：不讓提交者等 SMTP，失敗也不回錯給提交者
    let state = state.clone();
    tokio::spawn(crate::observability::diagnostics::inherit_request(
        async move {
            deliver(&state, id, started).await;
        },
    ));
    Ok(StatusCode::NO_CONTENT)
}

/// 管理介面的一則客訴。描述是原文（S-17.2）；不含提交者的學號與電子郵件。
#[derive(Serialize, FromRow, utoipa::ToSchema)]
pub(crate) struct ComplaintView {
    id: Uuid,
    category: String,
    description: String,
    conversation_id: Option<Uuid>,
    /// 提交者內部識別碼，供管理員跳轉診斷紀錄（不含個資）
    user_id: Uuid,
    /// 若附有對話編號則帶出所屬教室內部識別碼
    classroom_id: Option<Uuid>,
    created_at: DateTime<Utc>,
    /// `open` 或 `resolved`
    status: String,
    /// `pending`、`sent`、`failed` 或 `skipped`
    mail_status: String,
    submitter_name: Option<String>,
    /// `student` 或 `teacher`
    submitter_role: String,
    /// 只在附了對話編號時才有
    classroom_name: Option<String>,
}

/// 編譯期拼成靜態 SQL（sqlx 不收執行期組出來的字串）。
macro_rules! view_select {
    ($tail:literal) => {
        concat!(
            "SELECT c.id, c.category, c.description, c.conversation_id, c.user_id, cv.classroom_id,
                    c.created_at, c.status, c.mail_status,
                    ",
            display_name_sql!("u"),
            " AS submitter_name, c.submitter_role, cl.name AS classroom_name
             FROM complaints c
             JOIN users u ON u.id = c.user_id
             LEFT JOIN conversations cv ON cv.id = c.conversation_id
             LEFT JOIN classrooms cl ON cl.id = cv.classroom_id ",
            $tail
        )
    };
}

#[derive(Deserialize, utoipa::IntoParams)]
pub(crate) struct ListQuery {
    /// 只看 `open` 或 `resolved`；不給就是全部
    status: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/admin/complaints",
    tag = "complaints",
    summary = "客訴清單（管理者）",
    description = "新的在前，最多 200 則。描述顯示原文（S-02.2 的例外）。",
    params(ListQuery),
    responses(
        (status = 200, body = [ComplaintView]),
        (status = 400, description = "invalid_status", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn list(
    _: RequireAdmin,
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<ComplaintView>>, ApiError> {
    if q.status.as_deref().is_some_and(|s| !STATUSES.contains(&s)) {
        return Err(ApiError::bad_request("invalid_status", "處理狀態不正確"));
    }
    let rows = sqlx::query_as(view_select!(
        "WHERE ($1::text IS NULL OR c.status = $1) ORDER BY c.created_at DESC, c.id LIMIT $2"
    ))
    .bind(q.status)
    .bind(LIST_LIMIT)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatusBody {
    /// `open` 或 `resolved`
    status: String,
}

#[utoipa::path(
    patch,
    path = "/api/admin/complaints/{id}",
    tag = "complaints",
    summary = "標記客訴的處理狀態（管理者）",
    description = "狀態有變更時寫稽核紀錄（操作者、時間、客訴編號；不含描述）。",
    params(("id" = Uuid, Path)),
    request_body = StatusBody,
    responses(
        (status = 200, body = ComplaintView),
        (status = 400, description = "invalid_status", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn update(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<StatusBody>,
) -> Result<Json<ComplaintView>, ApiError> {
    if !STATUSES.contains(&body.status.as_str()) {
        return Err(ApiError::bad_request("invalid_status", "處理狀態不正確"));
    }
    let mut tx = state.pool.begin().await?;
    let current: String =
        sqlx::query_scalar("SELECT status FROM complaints WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(ApiError::not_found)?;
    if current != body.status {
        sqlx::query("UPDATE complaints SET status = $2 WHERE id = $1")
            .bind(id)
            .bind(&body.status)
            .execute(&mut *tx)
            .await?;
        let action = if body.status == "resolved" {
            AuditAction::ComplaintResolved
        } else {
            AuditAction::ComplaintReopened
        };
        // 稽核只記操作者與客訴編號，不記描述
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, action, &id.to_string()),
        )
        .await?;
    }
    tx.commit().await?;
    let view = sqlx::query_as(view_select!("WHERE c.id = $1"))
        .bind(id)
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(view))
}

#[utoipa::path(
    post,
    path = "/api/admin/complaints/{id}/resend",
    tag = "complaints",
    summary = "重寄客訴通知信（管理者）",
    description = "寄信狀態先回到 `pending`，在背景重寄；結果看清單裡的 `mail_status`。沒有設定 SMTP 時結果是 `skipped`。已經在寄（`pending` 且未逾時 5 分鐘）時不會再寄第二封，同樣回 204。",
    params(("id" = Uuid, Path)),
    responses((status = 204, description = "已排入重寄"))
)]
pub(crate) async fn resend(
    _: RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if let Some(started) = claim_send(&state, id).await? {
        let state = state.clone();
        tokio::spawn(crate::observability::diagnostics::inherit_request(
            async move {
                deliver(&state, id, started).await;
            },
        ));
    } else {
        // 沒搶到：不是不存在，就是已經有寄信在進行（連點），這次不再寄第二封
        let exists: Option<i32> = sqlx::query_scalar("SELECT 1 FROM complaints WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
        if exists.is_none() {
            return Err(ApiError::not_found());
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// 寄信進行超過這麼久還是 `pending`，就當作中斷了（寄信本身 30 秒逾時），可以重新寄。
const STALE_PENDING_MINUTES: i32 = 5;

/// 以條件式 UPDATE 搶下寄信的資格：只有不在 `pending`、或 `pending` 已逾時的客訴才搶得到。
async fn claim_send(state: &AppState, id: Uuid) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE complaints SET mail_status = 'pending', mail_send_started_at = clock_timestamp()
         WHERE id = $1 AND (mail_status <> 'pending' OR mail_send_started_at IS NULL
                            OR mail_send_started_at < now() - make_interval(mins => $2))
         RETURNING mail_send_started_at",
    )
    .bind(id)
    .bind(STALE_PENDING_MINUTES)
    .fetch_optional(&state.pool)
    .await
}

/// 啟動時還沒滿五分鐘的工作，之後也要能回收。只處理逾時的 pending，failed 留給管理者。
pub fn spawn_recovery(state: &AppState) {
    let state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            if state.pool.is_closed() {
                break;
            }
            let count = requeue_stale(&state).await;
            if count > 0 {
                tracing::warn!(count, "requeued stale complaint mails");
            }
        }
    });
}

/// 啟動及定期回收共用同一個條件更新，多個實例只會有一個取得該次寄送。
pub async fn requeue_stale(state: &AppState) -> u64 {
    let attempts: Vec<(Uuid, DateTime<Utc>)> = match sqlx::query_as(
        "UPDATE complaints SET mail_send_started_at = clock_timestamp()
         WHERE mail_status = 'pending' AND (mail_send_started_at IS NULL
               OR mail_send_started_at < now() - make_interval(mins => $1))
         RETURNING id, mail_send_started_at",
    )
    .bind(STALE_PENDING_MINUTES)
    .fetch_all(&state.pool)
    .await
    {
        Ok(ids) => ids,
        Err(e) => {
            tracing::error!(class = %crate::error::db_error_class(&e), "failed to requeue stale complaint mails");
            return 0;
        }
    };
    let count = attempts.len() as u64;
    for (id, started) in attempts {
        let state = state.clone();
        tokio::spawn(async move { deliver(&state, id, started).await });
    }
    count
}

#[derive(FromRow)]
struct MailRow {
    id: Uuid,
    category: String,
    description: String,
    created_at: DateTime<Utc>,
    conversation_id: Option<Uuid>,
    submitter_name: Option<String>,
    submitter_role: String,
    classroom_name: Option<String>,
}

// 用資料庫回傳的開始時間識別本次寄送。暫時寫入失敗只重試狀態，不重寄 SMTP。
async fn set_mail_status(state: &AppState, id: Uuid, started: DateTime<Utc>, status: &str) {
    for attempt in 1..=3 {
        match sqlx::query(
            "UPDATE complaints SET mail_status = $2 WHERE id = $1
                           AND mail_status = 'pending' AND mail_send_started_at = $3",
        )
        .bind(id)
        .bind(status)
        .bind(started)
        .execute(&state.pool)
        .await
        {
            Ok(_) => return,
            Err(e) => {
                tracing::warn!(complaint_id = %id, attempt, class = %crate::error::db_error_class(&e), "failed to save complaint mail status")
            }
        }
        if attempt < 3 {
            tokio::time::sleep(std::time::Duration::from_secs(attempt)).await;
        }
    }
}

/// 寄出一則客訴的通知信並記下結果（`sent`／`failed`／`skipped`）。
/// 日誌只有客訴編號與結果的類別：不記描述、收件信箱或 SMTP 憑證。
async fn deliver(state: &AppState, id: Uuid, started: DateTime<Utc>) {
    crate::observability::telemetry::in_component_span("mail", "complaint_deliver", async {
        let job_metric = state.metrics.track_background_job("complaint_mail");
        let Some(config) = state.config.smtp.as_ref() else {
            set_mail_status(state, id, started, "skipped").await;
            state.metrics.record_complaint_mail("skipped");
            tracing::info!(complaint_id = %id, result = "skipped", "complaint mail not sent");
            job_metric.finish("skipped");
            return;
        };
        let row: Option<MailRow> = match sqlx::query_as(concat!(
            "SELECT c.id, c.category, c.description, c.created_at, c.conversation_id, ",
            display_name_sql!("u"),
            " AS submitter_name, c.submitter_role, cl.name AS classroom_name
             FROM complaints c
             JOIN users u ON u.id = c.user_id
             LEFT JOIN conversations cv ON cv.id = c.conversation_id
             LEFT JOIN classrooms cl ON cl.id = cv.classroom_id
             WHERE c.id = $1 AND c.mail_status = 'pending' AND c.mail_send_started_at = $2"
        ))
        .bind(id)
        .bind(started)
        .fetch_optional(&state.pool)
        .await
        {
            Ok(row) => row,
            Err(e) => {
                tracing::warn!(complaint_id = %id, class = %crate::error::db_error_class(&e), "failed to load complaint for mail");
                set_mail_status(state, id, started, "failed").await;
                state.metrics.record_complaint_mail("failed");
                job_metric.finish("failed");
                return;
            }
        };
        // 客訴在寄出前已被刪除（帳號刪除）：沒有東西可寄
        let Some(row) = row else {
            job_metric.finish("skipped");
            return;
        };
        let mail = ComplaintMail {
            id: row.id,
            category: row.category,
            description: row.description,
            created_at: row.created_at,
            conversation_id: row.conversation_id,
            submitter_name: row.submitter_name,
            submitter_role: row.submitter_role,
            classroom_name: row.classroom_name,
        };
        match mail::send(config, &mail).await {
            Ok(()) => {
                set_mail_status(state, id, started, "sent").await;
                state.metrics.record_complaint_mail("sent");
                tracing::info!(complaint_id = %id, result = "sent", "complaint mail sent");
                job_metric.finish("ok");
            }
            Err(failure) => {
                set_mail_status(state, id, started, "failed").await;
                state.metrics.record_complaint_mail("failed");
                tracing::warn!(complaint_id = %id, result = "failed", class = failure.class(), "complaint mail failed");
                job_metric.finish("failed");
            }
        }
    })
    .await;
}

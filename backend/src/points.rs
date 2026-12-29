//! 帳本只新增；同一事件（使用者、來源類型、來源 ID）只入帳一次，由資料庫的 UNIQUE 約束保證。
//! 入帳函式接受連線而非連線池，讓呼叫端把入帳與觸發它的事件放在同一個交易內。

use std::num::{NonZeroI32, NonZeroU32};

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use crate::{
    AppState,
    auth::RequireStudent,
    error::ApiError,
    pagination::{self, Page, Pagination},
};

pub(crate) mod admin;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/points", get(mine))
        .route("/api/points/history", get(history))
        .route("/api/points/daily", get(daily))
        .merge(admin::routes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// 完成對話發點；來源 ID 為對話 ID
    Conversation,
    /// 解鎖成就發點；來源 ID 為成就 ID
    Achievement,
    /// 任務領取；來源 ID 為 `<task_id>:<period_start>`
    Task,
    /// 部件解鎖／兌換扣點；來源 ID 為部件 ID
    Purchase,
    /// 管理者手動調整；來源 ID 為該次調整的唯一 ID
    AdminAdjustment,
}

impl Source {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Achievement => "achievement",
            Self::Task => "task",
            Self::Purchase => "purchase",
            Self::AdminAdjustment => "admin_adjustment",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry<'a> {
    user_id: Uuid,
    delta: i32,
    reason: &'a str,
    source: Source,
    source_id: &'a str,
    /// 只有扣除時記錄當下價格
    unit_price: Option<i32>,
}

impl<'a> Entry<'a> {
    /// 入帳：完成對話、解鎖成就、任務領取。delta 為正，不記錄價格。
    ///
    /// # Panics
    ///
    /// `source` 不是入帳來源（`Conversation`、`Achievement`、`Task`）時 panic；扣點請用 [`Entry::purchase`]，
    /// 調整請用 [`Entry::adjustment`]。
    pub fn award(
        user_id: Uuid,
        points: NonZeroU32,
        reason: &'a str,
        source: Source,
        source_id: &'a str,
    ) -> Self {
        assert!(
            matches!(
                source,
                Source::Conversation | Source::Achievement | Source::Task
            ),
            "award 只接受入帳來源，收到 {}",
            source.as_str()
        );
        Self {
            user_id,
            delta: to_delta(points.get()),
            reason,
            source,
            source_id,
            unit_price: None,
        }
    }

    /// 部件解鎖／兌換扣點。扣的點數等於當下價格；免費部件（`price` 為 0）寫入 `delta = 0`。
    pub fn purchase(user_id: Uuid, reason: &'a str, part_id: &'a str, price: u32) -> Self {
        let price = to_delta(price);
        Self {
            user_id,
            delta: -price,
            reason,
            source: Source::Purchase,
            source_id: part_id,
            unit_price: Some(price),
        }
    }

    /// 管理者手動調整。delta 可正可負，不記錄價格。
    pub fn adjustment(
        user_id: Uuid,
        delta: NonZeroI32,
        reason: &'a str,
        adjustment_id: &'a str,
    ) -> Self {
        Self {
            user_id,
            delta: delta.get(),
            reason,
            source: Source::AdminAdjustment,
            source_id: adjustment_id,
            unit_price: None,
        }
    }
}

fn to_delta(points: u32) -> i32 {
    i32::try_from(points).expect("點數超出 i32 範圍")
}

/// 寫入一筆帳本紀錄；回傳是否真的寫入。
///
/// 同一事件已入帳時不寫入、也不回錯誤（冪等），並行送出時同樣只有一筆成功。
/// 同一人先取得與購買相同的鎖再配號，避免較小的序號晚提交，改變已經翻頁的紀錄。
/// 不檢查餘額：扣點的餘額檢查與鎖定由購買流程負責。
pub async fn record(conn: &mut PgConnection, entry: &Entry<'_>) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "INSERT INTO point_ledger (user_id, delta, reason, source_type, source_id, unit_price)
         SELECT id, $2, $3, $4, $5, $6 FROM users WHERE id = $1 FOR NO KEY UPDATE
         ON CONFLICT (user_id, source_type, source_id) DO NOTHING",
    )
    .bind(entry.user_id)
    .bind(entry.delta)
    .bind(entry.reason)
    .bind(entry.source.as_str())
    .bind(entry.source_id)
    .bind(entry.unit_price)
    .execute(conn)
    .await?;
    Ok(r.rows_affected() == 1)
}

pub async fn balance(conn: &mut PgConnection, user_id: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE(sum(delta), 0)::bigint FROM point_ledger WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(conn)
    .await
}

/// 學生的點數餘額；明細見 [`history`]。
#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Points {
    /// 帳本 delta 的加總
    balance: i64,
}

/// 學生查看自己的餘額。沒有查詢他人點數的路徑，教師與管理者也不能讀（S-07.2 2.5）。
#[utoipa::path(
    get,
    path = "/api/points",
    tag = "points",
    summary = "我的點數餘額",
    responses((status = 200, description = "餘額", body = Points))
)]
pub(crate) async fn mine(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
) -> Result<Json<Points>, ApiError> {
    let mut conn = state.pool.acquire().await?;
    let balance = balance(&mut conn, cu.user.id).await?;
    Ok(Json(Points { balance }))
}

#[derive(Deserialize)]
pub(crate) struct HistoryQuery {
    #[serde(flatten)]
    page: Pagination,
    direction: Option<String>,
}

/// 一筆點數紀錄。不含帳本 ID、來源 ID 與 `reason`（S-07.2 2.5）。
#[derive(FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct PointsEntry {
    created_at: DateTime<Utc>,
    /// `conversation`、`achievement`、`task`、`purchase` 或 `admin_adjustment`
    source: String,
    /// 任務的週期 `daily` 或 `weekly`；其他來源與已移除的任務為 null
    task_period: Option<String>,
    /// 正為獲得、負為花費
    delta: i32,
    /// 這一筆之後的餘額
    balance_after: i64,
    /// 本人帳本由舊到新的序號，只用來產生游標
    #[serde(skip)]
    seq: i64,
}

/// 序號由舊到新編，帳本只新增，所以新紀錄不影響已發出的游標，游標也不必帶出帳本 ID。
/// 餘額與序號先對整本帳算好才篩選，篩選後仍是當時的真實餘額。點數沒有變動的免費部件不列出。
#[utoipa::path(
    get,
    path = "/api/points/history",
    tag = "points",
    summary = "我的點數紀錄（由新到舊）",
    params(
        ("limit" = Option<u16>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前頁 next_cursor；只對產生它時的 direction 有效，換篩選要從第一頁開始"),
        ("direction" = Option<String>, Query, description = "earned 只列獲得、spent 只列花費；沒帶代表全部"),
    ),
    responses(
        (status = 200, description = "點數紀錄分頁", body = Page<PointsEntry>),
        (status = 400, description = "invalid_limit / invalid_cursor / invalid_filter", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn history(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Page<PointsEntry>>, ApiError> {
    let limit = query.page.limit()?;
    // delta 的正負號；0 代表不篩選
    let sign = match query.direction.as_deref() {
        None => 0,
        Some("earned") => 1,
        Some("spent") => -1,
        Some(_) => return Err(ApiError::invalid_filter()),
    };
    let cursor: Option<(i64, i32)> = query.page.cursor("points")?;
    if cursor.is_some_and(|(_, s)| s != sign) {
        return Err(ApiError::invalid_cursor());
    }
    let rows: Vec<PointsEntry> = sqlx::query_as(
        "SELECT l.created_at, l.source_type AS source, t.period AS task_period,
                l.delta, l.balance_after, l.seq
         FROM (
             SELECT created_at, source_type, source_id, delta,
                    (sum(delta) OVER w)::bigint AS balance_after, row_number() OVER w AS seq
             FROM point_ledger WHERE user_id = $1
             WINDOW w AS (ORDER BY posting_order NULLS FIRST, created_at, id)
         ) l
         LEFT JOIN tasks t ON l.source_type = 'task' AND t.id = split_part(l.source_id, ':', 1)
         WHERE l.delta <> 0
           AND ($2 = 0 OR sign(l.delta) = $2)
           AND ($3::bigint IS NULL OR l.seq < $3)
         ORDER BY l.seq DESC
         LIMIT $4",
    )
    .bind(cu.user.id)
    .bind(sign)
    .bind(cursor.map(|(seq, _)| seq))
    .bind((limit + 1) as i64)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(pagination::page(rows, limit, "points", |row| {
        (row.seq, sign)
    })?))
}

/// 一天的點數合計，日期以 Asia/Taipei 計。
#[derive(FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct DailyPoints {
    date: NaiveDate,
    earned: i64,
    /// 花費的點數，以正數表示
    spent: i64,
}

#[utoipa::path(
    get,
    path = "/api/points/daily",
    tag = "points",
    summary = "我近七天每日獲得與花費的點數",
    responses((status = 200, description = "固定 7 筆，由舊到新，最後一筆是今天（Asia/Taipei）；沒有紀錄的日子為 0", body = [DailyPoints]), crate::error::CommonErrors)
)]
pub(crate) async fn daily(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
) -> Result<Json<Vec<DailyPoints>>, ApiError> {
    Ok(Json(
        sqlx::query_as(
            "SELECT d.date,
                    COALESCE(sum(l.delta) FILTER (WHERE l.delta > 0), 0)::bigint AS earned,
                    COALESCE(-sum(l.delta) FILTER (WHERE l.delta < 0), 0)::bigint AS spent
             FROM (SELECT (now() AT TIME ZONE 'Asia/Taipei')::date - n AS date
                   FROM generate_series(0, 6) n) d
             LEFT JOIN point_ledger l
               ON l.user_id = $1
              AND l.created_at >= (d.date::timestamp AT TIME ZONE 'Asia/Taipei')
              AND l.created_at < ((d.date + 1)::timestamp AT TIME ZONE 'Asia/Taipei')
             GROUP BY d.date
             ORDER BY d.date",
        )
        .bind(cu.user.id)
        .fetch_all(&state.pool)
        .await?,
    ))
}

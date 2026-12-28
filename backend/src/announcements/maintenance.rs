use std::{
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::RequireAdmin,
    error::ApiError,
    mutex::lock,
};

/// 維護旗標在記憶體的快取時間：切換後同一個程序立即生效，其他程序最多慢這麼久。
const MAINTENANCE_CACHE: Duration = Duration::from_secs(2);

pub const MAINTENANCE_ERROR: ApiError = ApiError::new(
    StatusCode::SERVICE_UNAVAILABLE,
    "maintenance",
    "系統維護中，請稍後再試",
);

static MAINTENANCE_EPOCH: OnceLock<Instant> = OnceLock::new();

#[inline]
fn monotonic_ms() -> u64 {
    let epoch = *MAINTENANCE_EPOCH.get_or_init(Instant::now);
    u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX / 4) + 1
}

#[inline]
fn pack_flag(on: bool, expires_ms: u64) -> u64 {
    (expires_ms << 1) | u64::from(on)
}

/// 維護模式旗標的記憶體快取。資料庫是唯一的真相：快取過期就重讀，讀取失敗時沿用上一次的值。
/// 熱路徑以單一 `AtomicU64` 無鎖讀取，避免每個 API 請求在多核心間爭搶同一把互斥鎖。
#[derive(Default)]
pub struct MaintenanceFlag {
    /// bit 0: 目前維護狀態；bits 1..63: 到期時間（相對於 `MAINTENANCE_EPOCH` 的毫秒數，0 代表尚未初始化）。
    fast: AtomicU64,
    state: Mutex<FlagState>,
}

#[derive(Default)]
struct FlagState {
    on: bool,
    checked: Option<Instant>,
    /// 每次 `set()` 加一。讀取開始前記下版本，回來時版本變了代表期間有較新的寫入，丟棄這次讀到的舊值。
    version: u64,
}

impl MaintenanceFlag {
    /// 讀取快取中的維護模式狀態（不觸發資料庫查詢，供指標抓取使用）。
    pub(crate) fn cached_is_on(&self) -> bool {
        (self.fast.load(Ordering::Acquire) & 1) != 0
    }

    pub(crate) async fn is_on(&self, pool: &PgPool) -> bool {
        let now_ms = monotonic_ms();
        let packed = self.fast.load(Ordering::Acquire);
        if (packed >> 1) > now_ms {
            return (packed & 1) != 0;
        }
        self.is_on_slow(pool).await
    }

    #[cold]
    async fn is_on_slow(&self, pool: &PgPool) -> bool {
        self.is_on_with(|| async {
            // 最多等 1 秒，不讓資料庫故障拖慢每個請求
            match tokio::time::timeout(
                Duration::from_secs(1),
                sqlx::query_scalar::<_, bool>("SELECT enabled FROM maintenance_mode")
                    .fetch_one(pool),
            )
            .await
            {
                Ok(Ok(v)) => Some(v),
                Ok(Err(e)) => {
                    tracing::warn!(class = %crate::error::db_error_class(&e), "failed to read maintenance flag");
                    None
                }
                Err(_) => {
                    tracing::warn!("timed out reading maintenance flag");
                    None
                }
            }
        })
        .await
    }

    /// `read` 回 `None` 表示讀取失敗，沿用上一個值。
    #[doc(hidden)]
    pub async fn is_on_with<F, Fut>(&self, read: F) -> bool
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Option<bool>>,
    {
        let now_ms = monotonic_ms();
        let packed = self.fast.load(Ordering::Acquire);
        if (packed >> 1) > now_ms {
            return (packed & 1) != 0;
        }
        let cache_ms = u64::try_from(MAINTENANCE_CACHE.as_millis()).unwrap_or(2000);
        let started_version = {
            let mut st = lock(&self.state);
            if st
                .checked
                .is_some_and(|at| at.elapsed() < MAINTENANCE_CACHE)
            {
                return st.on;
            }
            // 先記下檢查時間：資料庫讀不到時也只每 MAINTENANCE_CACHE 才再試一次；讀不到就沿用上一個值
            st.checked = Some(Instant::now());
            self.fast.store(
                pack_flag(st.on, monotonic_ms() + cache_ms),
                Ordering::Release,
            );
            st.version
        };
        let value = read().await;
        let mut st = lock(&self.state);
        if let Some(v) = value
            && st.version == started_version
        {
            st.on = v;
            st.checked = Some(Instant::now());
            st.version += 1;
            self.fast
                .store(pack_flag(v, monotonic_ms() + cache_ms), Ordering::Release);
        }
        st.on
    }

    #[doc(hidden)]
    pub fn set(&self, value: bool) {
        let cache_ms = u64::try_from(MAINTENANCE_CACHE.as_millis()).unwrap_or(2000);
        let mut st = lock(&self.state);
        st.on = value;
        st.checked = Some(Instant::now());
        st.version += 1;
        self.fast.store(
            pack_flag(value, monotonic_ms() + cache_ms),
            Ordering::Release,
        );
    }
}

pub(crate) async fn blocks_login(state: &AppState, user_id: Uuid) -> Result<bool, sqlx::Error> {
    if !state.maintenance.is_on(&state.pool).await {
        return Ok(false);
    }
    let is_admin: bool = sqlx::query_scalar("SELECT is_admin FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.pool)
        .await?;
    Ok(!is_admin)
}

#[derive(Serialize, Deserialize, utoipa::ToSchema)]
pub(crate) struct MaintenanceState {
    enabled: bool,
}

#[utoipa::path(
    get,
    path = "/api/admin/maintenance",
    tag = "announcements",
    summary = "維護模式目前是否開啟（管理者）",
    responses((status = 200, description = "目前狀態", body = MaintenanceState))
)]
pub(crate) async fn get_maintenance(
    _: RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<MaintenanceState>, ApiError> {
    let enabled: bool = sqlx::query_scalar("SELECT enabled FROM maintenance_mode")
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(MaintenanceState { enabled }))
}

#[utoipa::path(
    put,
    path = "/api/admin/maintenance",
    tag = "announcements",
    summary = "開啟或關閉維護模式（管理者）",
    description = "開啟後非管理者的請求回 503 `maintenance`（健康檢查、就緒檢查、公告端點、登入與登出例外）；進行中的回覆讓它完成。狀態改變時寫入稽核日誌。",
    request_body = MaintenanceState,
    responses(
        (status = 200, description = "目前狀態", body = MaintenanceState),
        (status = 400, description = "invalid_request", body = crate::error::ErrorBody)
    )
)]
pub(crate) async fn set_maintenance(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    body: Result<Json<MaintenanceState>, JsonRejection>,
) -> Result<Json<MaintenanceState>, ApiError> {
    let Json(b) = body.map_err(ApiError::invalid_request_body)?;
    let mut tx = state.pool.begin().await?;
    let changed = sqlx::query(
        "UPDATE maintenance_mode SET enabled = $1, updated_at = now(), updated_by = $2
         WHERE enabled <> $1",
    )
    .bind(b.enabled)
    .bind(cu.user.id)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        > 0;
    if changed {
        let action = if b.enabled {
            AuditAction::MaintenanceEnabled
        } else {
            AuditAction::MaintenanceDisabled
        };
        audit::record(&mut tx, AuditEntry::new(cu.user.id, action, "maintenance")).await?;
    }
    tx.commit().await?;
    state.maintenance.set(b.enabled);
    Ok(Json(MaintenanceState { enabled: b.enabled }))
}

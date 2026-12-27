use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    AppState, achievements,
    audit::{self, AuditAction, AuditEntry},
    auth::{RequireAdmin, RequireStudent},
    error::ApiError,
    points::{self, Entry},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/parts", get(list))
        .route("/api/parts/{id}/purchase", post(buy))
        .route("/api/admin/parts", get(admin_list))
        .route("/api/admin/parts/{id}", patch(update))
}

/// 同類排序為 1 的部件免費，所有學生預設擁有；不寫帳本，所以不算解鎖（S-07.1）。
const FREE_SORT_ORDER: i32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub(crate) enum PartCategory {
    Clothes,
    Shoes,
    Accessory,
    Hat,
}

#[derive(Clone, Debug, FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct Part {
    /// 前端以識別碼對應縮圖與 3D 部件
    id: String,
    category: PartCategory,
    /// 同類中的固定順序，從 1 開始；1 是所有學生預設擁有的免費部件
    sort_order: i32,
    name_zh_tw: String,
    name_en: String,
    name_es: String,
    price: i32,
    enabled: bool,
}

#[derive(FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct PartView {
    /// 前端以識別碼對應縮圖與 3D 部件
    pub(crate) id: String,
    pub(crate) category: PartCategory,
    /// 同類中的固定順序，從 1 開始；1 是所有學生預設擁有的免費部件
    sort_order: i32,
    name_zh_tw: String,
    name_en: String,
    name_es: String,
    price: i32,
    enabled: bool,
    pub(crate) owned: bool,
}

/// 部件價格上限（點）。
const MAX_PART_PRICE: i32 = 10_000;

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PartUpdate {
    #[schema(minimum = 0, maximum = 10000)]
    price: i32,
    enabled: bool,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PurchaseRequest {
    /// 學生在確認視窗同意的價格（點數）
    #[schema(minimum = 0)]
    expected_price: i32,
}

/// 全部部件與這位學生是否擁有，含已停用的；擁有的判定只寫在這裡。
pub(crate) async fn parts_for(pool: &PgPool, user_id: Uuid) -> Result<Vec<PartView>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.*, p.sort_order=$2 OR EXISTS (
             SELECT 1 FROM point_ledger l WHERE l.user_id=$1 AND l.source_type='purchase' AND l.source_id=p.id
         ) AS owned
         FROM store_parts p
         ORDER BY array_position(ARRAY['clothes', 'shoes', 'accessory', 'hat'], category), sort_order",
    )
    .bind(user_id)
    .bind(FREE_SORT_ORDER)
    .fetch_all(pool)
    .await
}

#[utoipa::path(get, path = "/api/parts", tag = "parts", summary = "可兌換及已擁有的部件", description = "依類別（衣服、鞋子、配件、帽子）與同類排序列出。每類第一件免費，所有學生預設擁有。", responses((status = 200, body = [PartView])))]
pub(crate) async fn list(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
) -> Result<Json<Vec<PartView>>, ApiError> {
    let mut rows = parts_for(&state.pool, cu.user.id).await?;
    rows.retain(|part| part.enabled || part.owned);
    Ok(Json(rows))
}

/// 只有本文是空的才算沒有確認價格。不用 `Option<Json<_>>`：
/// 它在缺少 Content-Type 時會略過本文，照新價格扣點。
fn confirmed_price(body: &[u8]) -> Result<Option<i32>, ApiError> {
    if body.is_empty() {
        return Ok(None);
    }
    match Json::<PurchaseRequest>::from_bytes(body) {
        Ok(Json(request)) => Ok(Some(request.expected_price)),
        Err(JsonRejection::JsonDataError(_)) => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_body",
            "請求內容不符合格式",
        )),
        Err(_) => Err(ApiError::bad_request("bad_request", "請求格式不正確")),
    }
}

#[utoipa::path(post, path = "/api/parts/{id}/purchase", tag = "parts", summary = "購買部件", description = "本文帶學生確認的價格；與目前價格不同時回 `price_changed`，不扣點。過渡期可以不送本文（送 `null` 會回 422），此時照目前價格扣點；商店前端改為送出後，本文改為必填（#1038）。", params(("id" = String, Path)), request_body = Option<PurchaseRequest>, responses((status = 200, body = PartView), (status = 400, description = "invalid_request：確認的價格為負數；bad_request：本文不是合法的 JSON", body = crate::error::ErrorBody), (status = 409, description = "part_owned：已擁有；price_changed：價格與學生確認的不同；insufficient_points：點數不足", body = crate::error::ErrorBody), (status = 422, description = "invalid_body：有本文但缺少 expected_price，或不是整數", body = crate::error::ErrorBody)))]
pub(crate) async fn buy(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Json<PartView>, ApiError> {
    let expected_price = confirmed_price(&body)?;
    if expected_price.is_some_and(|price| price < 0) {
        return Err(ApiError::bad_request("invalid_request", "價格不可為負"));
    }
    let mut tx = state.pool.begin().await?;
    achievements::lock_catalog_for_event(&mut tx).await?;
    // 鎖定學生，讓並行購買無法花費同一筆餘額；鎖定商品，確保價格與啟用狀態一致。
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR NO KEY UPDATE")
        .bind(cu.user.id)
        .execute(&mut *tx)
        .await?;
    let part: Part = sqlx::query_as("SELECT * FROM store_parts WHERE id=$1 FOR SHARE")
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !part.enabled {
        return Err(ApiError::not_found());
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM point_ledger WHERE user_id=$1 AND source_type='purchase' AND source_id=$2)")
        .bind(cu.user.id).bind(&id).fetch_one(&mut *tx).await?;
    if exists || part.sort_order == FREE_SORT_ORDER {
        return Err(ApiError::conflict("part_owned", "已擁有此部件"));
    }
    // 先於點數檢查：漲價到買不起時，學生要知道的是價格變了
    if expected_price.is_some_and(|price| price != part.price) {
        return Err(ApiError::conflict("price_changed", "部件價格已變更"));
    }
    if points::balance(&mut tx, cu.user.id).await? < i64::from(part.price) {
        return Err(ApiError::conflict("insufficient_points", "點數不足"));
    }
    let entry = Entry::purchase(cu.user.id, "part_purchase", &part.id, part.price as u32);
    if !points::record(&mut tx, &entry).await? {
        return Err(ApiError::conflict("part_owned", "已擁有此部件"));
    }
    achievements::record_part_purchase_in_tx(&mut tx, cu.user.id).await?;
    tx.commit().await?;
    Ok(Json(PartView {
        id: part.id,
        category: part.category,
        sort_order: part.sort_order,
        name_zh_tw: part.name_zh_tw,
        name_en: part.name_en,
        name_es: part.name_es,
        price: part.price,
        enabled: part.enabled,
        owned: true,
    }))
}

#[utoipa::path(get, path = "/api/admin/parts", tag = "parts", summary = "部件設定（管理者）", responses((status = 200, body = [Part])))]
pub(crate) async fn admin_list(
    RequireAdmin(_): RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<Vec<Part>>, ApiError> {
    Ok(Json(
        sqlx::query_as(
            "SELECT * FROM store_parts
             ORDER BY array_position(ARRAY['clothes', 'shoes', 'accessory', 'hat'], category), sort_order",
        )
        .fetch_all(&state.pool)
        .await?,
    ))
}

#[utoipa::path(patch, path = "/api/admin/parts/{id}", tag = "parts", summary = "修改部件價格與狀態（管理者）", params(("id" = String, Path)), request_body = PartUpdate, responses((status = 200, body = Part), (status = 400, body = crate::error::ErrorBody), (status = 422, description = "invalid_body：價格必須為整數，且啟用狀態必須為布林值", body = crate::error::ErrorBody)))]
pub(crate) async fn update(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PartUpdate>,
) -> Result<Json<Part>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let old: Part = sqlx::query_as("SELECT * FROM store_parts WHERE id=$1 FOR UPDATE")
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if body.price != old.price && !(0..=MAX_PART_PRICE).contains(&body.price) {
        return Err(ApiError::bad_request(
            "invalid_part_price",
            "價格必須介於 0 到 10,000",
        ));
    }
    let new: Part =
        sqlx::query_as("UPDATE store_parts SET price=$2, enabled=$3 WHERE id=$1 RETURNING *")
            .bind(&id)
            .bind(body.price)
            .bind(body.enabled)
            .fetch_one(&mut *tx)
            .await?;
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::PartUpdated, &id).values(Some(&old), &new),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(new))
}

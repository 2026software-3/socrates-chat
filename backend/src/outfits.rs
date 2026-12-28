//! 學生的三套造型（F-17.3、S-07.1）：只存各類穿戴的部件識別碼，其中一套是目前使用中。

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{
    AppState,
    auth::RequireStudent,
    error::ApiError,
    purchase::{self, PartCategory, PartView},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/outfits", get(list))
        .route("/api/outfits/{number}", put(save))
        .route("/api/outfits/{number}/active", put(set_active))
}

const NUMBERS: std::ops::RangeInclusive<i16> = 1..=3;

#[derive(Debug, FromRow, Serialize, utoipa::ToSchema)]
pub(crate) struct OutfitView {
    /// 第幾套造型
    #[schema(minimum = 1, maximum = 3)]
    number: i16,
    /// 目前使用中的造型；三套裡固定有一套
    #[sqlx(default)]
    active: bool,
    /// 衣服的部件識別碼；`null` 是不穿戴，以下相同
    #[schema(required)]
    clothes: Option<String>,
    #[schema(required)]
    shoes: Option<String>,
    #[schema(required)]
    accessory: Option<String>,
    #[schema(required)]
    hat: Option<String>,
}

impl OutfitView {
    /// 還沒儲存過的造型：古典長袍與涼鞋，配件與帽子留空（S-07.1）。
    fn default_look(number: i16) -> Self {
        Self {
            number,
            active: false,
            clothes: Some("robe_classic".into()),
            shoes: Some("sandals".into()),
            accessory: None,
            hat: None,
        }
    }

    /// 已儲存的部件後來不能用時，該類留空，其他類不變。
    fn keep_wearable(mut self, parts: &[PartView]) -> Self {
        for (category, slot) in [
            (PartCategory::Clothes, &mut self.clothes),
            (PartCategory::Shoes, &mut self.shoes),
            (PartCategory::Accessory, &mut self.accessory),
            (PartCategory::Hat, &mut self.hat),
        ] {
            slot.take_if(|id| check(parts, category, id).is_err());
        }
        self
    }
}

/// 四類都必填，不穿戴要明確給 `null`：少一類不能被當成卸下。
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutfitUpdate {
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required)]
    clothes: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required)]
    shoes: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required)]
    accessory: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[schema(required)]
    hat: Option<String>,
}

/// 部件要存在、放在自己的類別，而且學生已擁有；已停用但擁有的仍可穿戴（S-07.4）。
fn check(parts: &[PartView], category: PartCategory, id: &str) -> Result<(), ApiError> {
    let part = parts
        .iter()
        .find(|part| part.id == id && part.category == category)
        .ok_or_else(|| ApiError::bad_request("invalid_part", "沒有這個部件，或類別不符"))?;
    if part.owned {
        Ok(())
    } else {
        Err(ApiError::conflict("part_not_owned", "尚未擁有此部件"))
    }
}

#[utoipa::path(get, path = "/api/outfits", tag = "parts", summary = "我的三套造型", description = "固定回三套，依編號排列，其中一套是使用中（從沒選過的是造型 1）。還沒儲存過的是預設造型（古典長袍與涼鞋）；已儲存的部件後來不能用時，該類為 `null`。", responses((status = 200, body = [OutfitView])))]
pub(crate) async fn list(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
) -> Result<Json<Vec<OutfitView>>, ApiError> {
    let mut saved: Vec<OutfitView> = sqlx::query_as(
        "SELECT number, clothes, shoes, accessory, hat FROM student_outfits WHERE user_id=$1",
    )
    .bind(cu.user.id)
    .fetch_all(&state.pool)
    .await?;
    let active: i16 = sqlx::query_scalar("SELECT active_outfit FROM users WHERE id=$1")
        .bind(cu.user.id)
        .fetch_one(&state.pool)
        .await?;
    let parts = purchase::parts_for(&state.pool, cu.user.id).await?;
    let outfits = NUMBERS.map(|number| {
        let outfit = saved
            .iter()
            .position(|outfit| outfit.number == number)
            .map_or_else(
                || OutfitView::default_look(number),
                |index| saved.swap_remove(index).keep_wearable(&parts),
            );
        OutfitView {
            active: number == active,
            ..outfit
        }
    });
    Ok(Json(outfits.collect()))
}

#[utoipa::path(put, path = "/api/outfits/{number}", tag = "parts", summary = "儲存一套造型", description = "整套取代，只能穿戴已擁有的部件；儲存後這一套就是使用中。被拒絕時原造型與使用中的都不變。", params(("number" = i16, Path, description = "第幾套造型（1 到 3）")), request_body = OutfitUpdate, responses((status = 200, body = OutfitView), (status = 400, description = "invalid_part：部件不存在或類別不符", body = crate::error::ErrorBody), (status = 409, description = "part_not_owned：尚未擁有部件", body = crate::error::ErrorBody), (status = 422, description = "invalid_body：四類都要提供，不穿戴的給 null", body = crate::error::ErrorBody)))]
pub(crate) async fn save(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(number): Path<i16>,
    Json(body): Json<OutfitUpdate>,
) -> Result<Json<OutfitView>, ApiError> {
    if !NUMBERS.contains(&number) {
        return Err(ApiError::not_found());
    }
    let parts = purchase::parts_for(&state.pool, cu.user.id).await?;
    for (category, id) in [
        (PartCategory::Clothes, &body.clothes),
        (PartCategory::Shoes, &body.shoes),
        (PartCategory::Accessory, &body.accessory),
        (PartCategory::Hat, &body.hat),
    ] {
        if let Some(id) = id {
            check(&parts, category, id)?;
        }
    }
    let saved = sqlx::query_as(
        "WITH worn AS (UPDATE users SET active_outfit=$2 WHERE id=$1)
         INSERT INTO student_outfits (user_id, number, clothes, shoes, accessory, hat)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (user_id, number) DO UPDATE
         SET clothes=EXCLUDED.clothes, shoes=EXCLUDED.shoes, accessory=EXCLUDED.accessory,
             hat=EXCLUDED.hat, updated_at=now()
         RETURNING number, true AS active, clothes, shoes, accessory, hat",
    )
    .bind(cu.user.id)
    .bind(number)
    .bind(body.clothes)
    .bind(body.shoes)
    .bind(body.accessory)
    .bind(body.hat)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(saved))
}

#[utoipa::path(put, path = "/api/outfits/{number}/active", tag = "parts", summary = "設定使用中的造型", description = "原本使用中的那套同時取消；還沒儲存過的造型也可以設定，重複設定結果不變。", params(("number" = i16, Path, description = "第幾套造型（1 到 3）")), responses((status = 204, description = "已設定"), (status = 400, description = "bad_request：編號不是數字", body = crate::error::ErrorBody)))]
pub(crate) async fn set_active(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Path(number): Path<i16>,
) -> Result<StatusCode, ApiError> {
    if !NUMBERS.contains(&number) {
        return Err(ApiError::not_found());
    }
    sqlx::query("UPDATE users SET active_outfit=$2 WHERE id=$1")
        .bind(cu.user.id)
        .bind(number)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

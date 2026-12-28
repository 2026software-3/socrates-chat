mod handlers;
mod translation;

use std::collections::BTreeMap;

use axum::{
    Router,
    routing::{get, patch},
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Postgres, Transaction};
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub(crate) use handlers::{__path_create, __path_list, __path_update, create, list, update};

const CONDITION_TYPES: [&str; 9] = [
    "completed_conversations",
    "consecutive_days",
    "dimension_score",
    "first_task_claim",
    "first_purchase",
    "distinct_topics",
    "all_dimensions_score",
    "task_claims",
    "part_purchases",
];
const MAX_NAME_CHARS: usize = 100;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_THRESHOLD: i64 = 100_000;
const MAX_POINTS: i64 = 100_000;
const MAX_LEVELS: usize = 10;
const DEFAULT_POINTS: i64 = 10;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/achievements", get(list).post(create))
        .route("/api/admin/achievements/{id}", patch(update))
}

/// 三語文字。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub(crate) struct Localized {
    pub(crate) zh_tw: String,
    pub(crate) en: String,
    pub(crate) es: String,
}

/// 相容既有呼叫端的三語輸入。
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewLocalized {
    zh_tw: String,
    en: String,
    es: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(untagged)]
pub(crate) enum NewText {
    Single(String),
    Localized(NewLocalized),
}

/// 修改時只送要改的語言。
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocalizedPatch {
    zh_tw: Option<String>,
    en: Option<String>,
    es: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub(crate) struct LevelView {
    level: i32,
    threshold: i32,
    /// 解鎖該級發放的點數；修改只影響之後的解鎖
    points: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub(crate) struct AchievementView {
    id: String,
    /// `completed_conversations`、`consecutive_days`、`dimension_score`、`first_task_claim`、`first_purchase`、
    /// `distinct_topics`、`all_dimensions_score`、`task_claims`、`part_purchases`
    condition_type: String,
    enabled: bool,
    sort_order: i32,
    /// 單語建立時管理者使用的語言
    source_language: Option<String>,
    /// 尚待管理者完成翻譯的語言；同次修改該語言的名稱與說明後移除
    pending_languages: Vec<String>,
    name: Localized,
    description: Localized,
    levels: Vec<LevelView>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AchievementResult {
    achievement: AchievementView,
    /// 這次異動追溯解鎖的筆數（新增、降低門檻、重新啟用時才可能大於 0）
    retroactive_unlocks: i64,
    /// 有待補譯的語言時，背景補譯工作的 ID（`GET /api/ai-jobs/{id}`，S-20）
    #[serde(skip_serializing_if = "Option::is_none")]
    job_id: Option<Uuid>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewLevel {
    threshold: i64,
    points: Option<i64>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct Translation {
    name: String,
    description: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewAchievement {
    /// 語言中立的識別碼：小寫英文字母開頭，其後為小寫英文字母、數字或底線，最長 64 字元
    id: String,
    /// `completed_conversations`、`consecutive_days`、`dimension_score`、`first_task_claim`、`first_purchase`、
    /// `distinct_topics`、`all_dimensions_score`、`task_claims`、`part_purchases`
    condition_type: String,
    /// 門檻；首次領取任務獎勵與首次解鎖部件沒有參數，省略或填 1
    threshold: Option<i64>,
    /// 解鎖點數，預設 10
    points: Option<i64>,
    /// 各級門檻與點數；不可與單級 threshold、points 一起使用
    #[schema(max_items = 10)]
    levels: Option<Vec<NewLevel>>,
    /// 單語輸入時指定 zh-TW、en 或 es
    source_language: Option<String>,
    name: NewText,
    description: NewText,
    /// 單語輸入時可附上瀏覽器已翻譯的語言；缺少的語言由後端翻譯
    #[serde(default)]
    browser_translations: BTreeMap<String, Translation>,
    /// 顯示排序，預設排在最後
    sort_order: Option<i32>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LevelPatch {
    level: i32,
    threshold: Option<i64>,
    points: Option<i64>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AchievementPatch {
    name: Option<LocalizedPatch>,
    description: Option<LocalizedPatch>,
    enabled: Option<bool>,
    sort_order: Option<i32>,
    levels: Option<Vec<LevelPatch>>,
}

#[derive(FromRow)]
struct Row {
    id: String,
    level: i32,
    condition_type: String,
    threshold: i32,
    points: i32,
    name_zh_tw: String,
    name_en: String,
    name_es: String,
    description_zh_tw: String,
    description_en: String,
    description_es: String,
    enabled: bool,
    sort_order: i32,
    pending_languages: Vec<String>,
    source_language: Option<String>,
}

macro_rules! select_rows {
    ($tail:literal) => {
        concat!(
            "SELECT id, level, condition_type, threshold, points, name_zh_tw, name_en, name_es,
             description_zh_tw, description_en, description_es, enabled, sort_order, pending_languages, source_language
             FROM achievements ",
            $tail
        )
    };
}
use select_rows;

/// 把同一個成就的各級資料列合成一個檢視；`rows` 需已依成就、等級排序。
fn fold(rows: Vec<Row>) -> Vec<AchievementView> {
    let mut by_id: BTreeMap<String, AchievementView> = BTreeMap::new();
    for r in rows {
        let level = LevelView {
            level: r.level,
            threshold: r.threshold,
            points: r.points,
        };
        by_id
            .entry(r.id.clone())
            .and_modify(|v| {
                v.sort_order = v.sort_order.min(r.sort_order);
                v.levels.push(level.clone());
            })
            .or_insert_with(|| AchievementView {
                id: r.id,
                condition_type: r.condition_type,
                enabled: r.enabled,
                sort_order: r.sort_order,
                pending_languages: r.pending_languages,
                source_language: r.source_language,
                name: Localized {
                    zh_tw: r.name_zh_tw,
                    en: r.name_en,
                    es: r.name_es,
                },
                description: Localized {
                    zh_tw: r.description_zh_tw,
                    en: r.description_en,
                    es: r.description_es,
                },
                levels: vec![level],
            });
    }
    let mut views: Vec<_> = by_id.into_values().collect();
    views.sort_by(|a, b| (a.sort_order, &a.id).cmp(&(b.sort_order, &b.id)));
    views
}

async fn load(
    tx: &mut Transaction<'_, Postgres>,
    id: &str,
    lock: bool,
) -> Result<Option<AchievementView>, sqlx::Error> {
    let query = if lock {
        sqlx::query_as(select_rows!("WHERE id = $1 ORDER BY level FOR UPDATE"))
    } else {
        sqlx::query_as(select_rows!("WHERE id = $1 ORDER BY level"))
    };
    let rows: Vec<Row> = query.bind(id).fetch_all(&mut **tx).await?;
    Ok(fold(rows).into_iter().next())
}

fn clean_text(raw: &str, max: usize, code: &'static str) -> Result<String, ApiError> {
    let text = raw.trim();
    if text.is_empty() || text.chars().count() > max {
        let message = if code == "invalid_name" {
            "名稱不可為空，且最長 100 字元"
        } else {
            "說明不可為空，且最長 500 字元"
        };
        return Err(ApiError::bad_request(code, message));
    }
    Ok(text.to_string())
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    id.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn takes_no_parameter(kind: &str) -> bool {
    matches!(kind, "first_task_claim" | "first_purchase")
}

fn checked_threshold(kind: &str, value: i64) -> Result<i32, ApiError> {
    let ok = match kind {
        "dimension_score" | "all_dimensions_score" => (0..=5).contains(&value),
        k if takes_no_parameter(k) => value == 1,
        _ => (1..=MAX_THRESHOLD).contains(&value),
    };
    if !ok {
        return Err(ApiError::bad_request(
            "invalid_threshold",
            "門檻不符合條件型別：維度分數為 0 到 5，首次領取任務與首次解鎖部件固定為 1，其餘為正整數",
        ));
    }
    Ok(value as i32)
}

fn checked_points(value: i64) -> Result<i32, ApiError> {
    if !(0..=MAX_POINTS).contains(&value) {
        return Err(ApiError::bad_request(
            "invalid_points",
            "點數必須是非負整數",
        ));
    }
    Ok(value as i32)
}

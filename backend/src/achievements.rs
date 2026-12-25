pub mod admin;

use std::{collections::HashMap, num::NonZeroU32};

use axum::{Json, Router, extract::State, routing::get};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    AppState,
    achievements::admin::Localized,
    auth::RequireStudent,
    error::ApiError,
    points::{self, Entry, Source},
    radar::store::Scores,
};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/achievements", get(list))
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq, Eq)]
pub struct Unlock {
    pub achievement_id: String,
    pub level: i32,
    pub points: i32,
}

/// Record a summarized conversation exactly once, then award every newly met
/// completion-count, Taipei-streak or distinct-topic level atomically with its points.
pub async fn record_completed_conversation(
    pool: &PgPool,
    user_id: Uuid,
    conversation_id: Uuid,
    completed_at: DateTime<Utc>,
) -> Result<Vec<Unlock>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let unlocked =
        record_completed_conversation_in_tx(&mut tx, user_id, conversation_id, completed_at)
            .await?;
    tx.commit().await?;
    Ok(unlocked)
}

/// Variant for callers that must commit completion and awards atomically.
pub async fn record_completed_conversation_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    conversation_id: Uuid,
    completed_at: DateTime<Utc>,
) -> Result<Vec<Unlock>, sqlx::Error> {
    lock_catalog_for_event(tx).await?;
    lock_user(tx, user_id).await?;
    let inserted = sqlx::query(
        "INSERT INTO achievement_completion_events
            (user_id, conversation_id, completed_at, is_practice, topic_id)
         VALUES ($1, $2, $3,
            (SELECT activity_id IS NULL FROM conversations WHERE id = $2),
            (SELECT topic_id FROM conversations WHERE id = $2))
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(conversation_id)
    .bind(completed_at)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1;
    if !inserted {
        return Ok(vec![]);
    }

    let count = completion_count(tx, user_id).await?;
    let streak = longest_streak(tx, user_id).await?;
    let mut unlocked = Vec::new();
    unlocked.extend(unlock_matching(tx, user_id, "completed_conversations", count, None).await?);
    unlocked.extend(unlock_matching(tx, user_id, "consecutive_days", streak, None).await?);
    let topics = distinct_topics(tx, user_id).await?;
    unlocked.extend(unlock_matching(tx, user_id, "distinct_topics", topics, None).await?);
    Ok(unlocked)
}

/// Call after the six persisted radar scores are available.
pub async fn record_dimension_score(
    pool: &PgPool,
    user_id: Uuid,
    scores: &[i32],
) -> Result<Vec<Unlock>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let unlocked = record_dimension_score_in_tx(&mut tx, user_id, scores).await?;
    tx.commit().await?;
    Ok(unlocked)
}

/// Transaction-aware score hook. Incomplete or invalid score sets do not qualify.
pub async fn record_dimension_score_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    scores: &[i32],
) -> Result<Vec<Unlock>, sqlx::Error> {
    let Some((lowest, best)) = score_range(scores) else {
        return Ok(vec![]);
    };
    lock_catalog_for_event(tx).await?;
    let mut unlocked = unlock_matching(tx, user_id, "dimension_score", best, None).await?;
    unlocked.extend(unlock_matching(tx, user_id, "all_dimensions_score", lowest, None).await?);
    Ok(unlocked)
}

/// Lowest and best dimension of one conversation, or None when its score set cannot qualify.
fn score_range(scores: &[i32]) -> Option<(i64, i64)> {
    if scores.len() != 6 || scores.iter().any(|score| !(0..=5).contains(score)) {
        return None;
    }
    let lowest = scores.iter().min().copied().map(i64::from)?;
    let best = scores.iter().max().copied().map(i64::from)?;
    Some((lowest, best))
}

/// Call only after a task reward has successfully been claimed.
pub async fn record_task_reward(pool: &PgPool, user_id: Uuid) -> Result<Vec<Unlock>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let unlocked = record_task_reward_in_tx(&mut tx, user_id).await?;
    tx.commit().await?;
    Ok(unlocked)
}

/// Transaction-aware task hook. If the caller locks the user row, it must lock
/// the catalog for the event first.
pub async fn record_task_reward_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<Vec<Unlock>, sqlx::Error> {
    lock_catalog_for_event(tx).await?;
    lock_user(tx, user_id).await?;
    let mut unlocked = unlock_matching(tx, user_id, "first_task_claim", 1, None).await?;
    let claims = task_claims(tx, user_id).await?;
    unlocked.extend(unlock_matching(tx, user_id, "task_claims", claims, None).await?);
    Ok(unlocked)
}

/// Call only after a character part purchase has committed successfully.
pub async fn record_part_purchase(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<Unlock>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let unlocked = record_part_purchase_in_tx(&mut tx, user_id).await?;
    tx.commit().await?;
    Ok(unlocked)
}

/// Transaction-aware purchase hook; call only after the purchase succeeded,
/// inside the transaction that commits the purchase. If the caller locks the
/// user row, it must lock the catalog for the event first.
pub async fn record_part_purchase_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<Vec<Unlock>, sqlx::Error> {
    lock_catalog_for_event(tx).await?;
    lock_user(tx, user_id).await?;
    let mut unlocked = unlock_matching(tx, user_id, "first_purchase", 1, None).await?;
    let parts = part_purchases(tx, user_id).await?;
    unlocked.extend(unlock_matching(tx, user_id, "part_purchases", parts, None).await?);
    Ok(unlocked)
}

/// Events can run concurrently, but a catalog change and its backfill must
/// see either all or none of each event transaction. Lock the catalog before
/// taking any user-row lock so events and backfills use the same lock order.
pub(crate) async fn lock_catalog_for_event(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), sqlx::Error> {
    sqlx::query("LOCK TABLE achievements IN ROW EXCLUSIVE MODE")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) async fn lock_catalog_for_update(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), sqlx::Error> {
    sqlx::query("LOCK TABLE achievements IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Serialize a student's progress evaluation so concurrent completions
/// cannot both observe a stale count and skip a threshold permanently.
async fn lock_user(tx: &mut Transaction<'_, Postgres>, user_id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")
        .bind(user_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn completion_count(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM achievement_completion_events WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(&mut **tx)
        .await
}

/// Different topics among all completions. Events without a known topic do not count.
async fn distinct_topics(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(DISTINCT topic_id) FROM achievement_completion_events WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(&mut **tx)
    .await
}

async fn task_claims(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger WHERE user_id = $1 AND source_type = 'task'",
    )
    .bind(user_id)
    .fetch_one(&mut **tx)
    .await
}

/// Parts bought with points; free parts do not count (S-07.3 3.2).
async fn part_purchases(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) FROM point_ledger
         WHERE user_id = $1 AND source_type = 'purchase' AND unit_price > 0",
    )
    .bind(user_id)
    .fetch_one(&mut **tx)
    .await
}

/// Longest run of adjacent Asia/Taipei calendar days with at least one completion.
async fn longest_streak(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "WITH days AS (
            SELECT DISTINCT (completed_at AT TIME ZONE 'Asia/Taipei')::date AS d
            FROM achievement_completion_events WHERE user_id = $1
         ), ordered AS (
            SELECT d, d - (row_number() OVER (ORDER BY d))::int AS grp FROM days
         )
         SELECT COALESCE(max(n), 0)::bigint FROM (
            SELECT count(*) AS n FROM ordered GROUP BY grp
         ) streaks",
    )
    .bind(user_id)
    .fetch_one(&mut **tx)
    .await
}

/// Best "lowest dimension" and best "best dimension" over the conversations that still exist
/// (S-07.3 5.4), or None without a qualifying one. Stance radars measure agreement, not
/// ability, and never award, so they are left out here as well.
async fn best_score_range(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
) -> Result<Option<(i64, i64)>, sqlx::Error> {
    let results: Vec<sqlx::types::Json<Scores>> = sqlx::query_scalar(
        "SELECT r.scores FROM conversation_radar_results r
         JOIN conversations c ON c.id = r.conversation_id
         WHERE c.user_id = $1 AND r.status = 'ready' AND r.rules_version NOT LIKE 'radar-stance-%'",
    )
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(results
        .iter()
        .filter_map(|scores| {
            let values: Vec<i32> = scores.values().map(|score| i32::from(*score)).collect();
            score_range(&values)
        })
        .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1))))
}

async fn has_ledger_entry(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    source_type: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM point_ledger WHERE user_id = $1 AND source_type = $2)",
    )
    .bind(user_id)
    .bind(source_type)
    .fetch_one(&mut **tx)
    .await
}

/// The value a condition type compares with its thresholds, for one student right now.
/// None when nothing can be judged yet, which must not reach even a threshold of 0.
async fn current_value(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    kind: &str,
) -> Result<Option<i64>, sqlx::Error> {
    let value = match kind {
        "completed_conversations" => completion_count(tx, user_id).await?,
        "consecutive_days" => longest_streak(tx, user_id).await?,
        "distinct_topics" => distinct_topics(tx, user_id).await?,
        "dimension_score" => {
            return Ok(best_score_range(tx, user_id).await?.map(|(_, best)| best));
        }
        "all_dimensions_score" => {
            return Ok(best_score_range(tx, user_id)
                .await?
                .map(|(lowest, _)| lowest));
        }
        "first_task_claim" => i64::from(has_ledger_entry(tx, user_id, "task").await?),
        "first_purchase" => i64::from(has_ledger_entry(tx, user_id, "purchase").await?),
        "task_claims" => task_claims(tx, user_id).await?,
        "part_purchases" => part_purchases(tx, user_id).await?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}

/// Unlock every enabled, unlocked-not-yet level of `kind` whose threshold `value` reaches.
/// `only` restricts the evaluation to one achievement (used by retroactive runs).
async fn unlock_matching(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    kind: &str,
    value: i64,
    only: Option<&str>,
) -> Result<Vec<Unlock>, sqlx::Error> {
    let eligible: Vec<Unlock> = sqlx::query_as(
        "SELECT id AS achievement_id, level, points FROM achievements
         WHERE enabled AND condition_type = $1 AND threshold <= $2
           AND ($4::text IS NULL OR id = $4)
           AND NOT EXISTS (
               SELECT 1 FROM achievement_unlocks u
               WHERE u.user_id = $3 AND u.achievement_id = achievements.id
                 AND u.level = achievements.level)
         ORDER BY sort_order, level",
    )
    .bind(kind)
    .bind(value)
    .bind(user_id)
    .bind(only)
    .fetch_all(&mut **tx)
    .await?;
    let mut new_unlocks = Vec::new();
    for item in eligible {
        let inserted = sqlx::query(
            "INSERT INTO achievement_unlocks (user_id, achievement_id, level)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(user_id)
        .bind(&item.achievement_id)
        .bind(item.level)
        .execute(&mut **tx)
        .await?
        .rows_affected()
            == 1;
        if inserted {
            if let Some(points) = NonZeroU32::new(item.points as u32) {
                let reason = format!("Achievement {} level {}", item.achievement_id, item.level);
                let source_id = format!("{}:{}", item.achievement_id, item.level);
                let entry = Entry::award(user_id, points, &reason, Source::Achievement, &source_id);
                points::record(tx, &entry).await?;
            }
            new_unlocks.push(item);
        }
    }
    Ok(new_unlocks)
}

/// One-time retroactive evaluation of a single achievement for every student (S-07.3 5.4).
///
/// Call it in the transaction that created, lowered the threshold of, or re-enabled the
/// achievement. Students are locked one at a time in id order, so it is safe next to live
/// completions, and a rerun finds nothing left to unlock.
pub async fn backfill_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    achievement_id: &str,
) -> Result<Vec<Unlock>, sqlx::Error> {
    lock_catalog_for_update(tx).await?;
    let kind: Option<String> =
        sqlx::query_scalar("SELECT condition_type FROM achievements WHERE id = $1 LIMIT 1")
            .bind(achievement_id)
            .fetch_optional(&mut **tx)
            .await?;
    let Some(kind) = kind else {
        return Ok(vec![]);
    };
    let candidates_sql = match kind.as_str() {
        "completed_conversations" | "consecutive_days" | "distinct_topics" => {
            "SELECT DISTINCT user_id FROM achievement_completion_events ORDER BY user_id"
        }
        "first_task_claim" | "task_claims" => {
            "SELECT DISTINCT user_id FROM point_ledger WHERE source_type = 'task' ORDER BY user_id"
        }
        "first_purchase" | "part_purchases" => {
            "SELECT DISTINCT user_id FROM point_ledger WHERE source_type = 'purchase' ORDER BY user_id"
        }
        // Same scope as `best_score_range`: conversations that still exist, stance excluded.
        "dimension_score" | "all_dimensions_score" => {
            "SELECT DISTINCT c.user_id FROM conversation_radar_results r
             JOIN conversations c ON c.id = r.conversation_id
             WHERE r.status = 'ready' AND r.rules_version NOT LIKE 'radar-stance-%'
             ORDER BY c.user_id"
        }
        _ => return Ok(vec![]),
    };
    let candidates: Vec<Uuid> = sqlx::query_scalar(candidates_sql)
        .fetch_all(&mut **tx)
        .await?;
    let mut unlocked = Vec::new();
    for user_id in candidates {
        lock_user(tx, user_id).await?;
        let Some(value) = current_value(tx, user_id, &kind).await? else {
            continue;
        };
        unlocked.extend(unlock_matching(tx, user_id, &kind, value, Some(achievement_id)).await?);
    }
    Ok(unlocked)
}

pub async fn backfill(pool: &PgPool, achievement_id: &str) -> Result<Vec<Unlock>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let unlocked = backfill_in_tx(&mut tx, achievement_id).await?;
    tx.commit().await?;
    Ok(unlocked)
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct StudentAchievementLevel {
    level: i32,
    threshold: i32,
    /// 該級目前設定的點數；管理者修改後，不等於先前解鎖時實際入帳的點數
    points: i32,
    /// 本人解鎖這一級的時間；`null` 表示尚未解鎖
    unlocked_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct StudentAchievement {
    id: String,
    /// `completed_conversations`、`consecutive_days`、`dimension_score`、`first_task_claim`、`first_purchase`、
    /// `distinct_topics`、`all_dimensions_score`、`task_claims`、`part_purchases`
    condition_type: String,
    /// `false` 表示已停用；只有本人解鎖過才會出現，且 `levels` 只含已解鎖的等級
    enabled: bool,
    /// 翻譯待完成的語言會是管理者輸入的原文
    name: Localized,
    /// `{n}` 以該級的 `threshold` 代入
    description: Localized,
    /// 與各級 `threshold` 比較的目前數值：累積場數、最長連續天數、最高維度分數、首次類的 0／1、
    /// 不同題目數、單場最低維度分數的最高值、累積領取次數，或用點數解鎖的部件數。
    /// 是否解鎖以 `unlocked_at` 為準，門檻調高或對話刪除後，進度可能低於已解鎖的門檻
    progress: i64,
    levels: Vec<StudentAchievementLevel>,
}

#[derive(sqlx::FromRow)]
struct CatalogRow {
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
    unlocked_at: Option<DateTime<Utc>>,
}

/// 學生讀取成就圖鑑與自己的解鎖狀態（S-07.3 第 6 節）。
#[utoipa::path(
    get,
    path = "/api/achievements",
    tag = "achievements",
    summary = "我的成就",
    responses((status = 200, description = "啟用中的成就，以及已停用但本人已解鎖的成就；依顯示排序", body = [StudentAchievement]))
)]
pub(crate) async fn list(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
) -> Result<Json<Vec<StudentAchievement>>, ApiError> {
    let mut tx = state.pool.begin().await?;
    let rows: Vec<CatalogRow> = sqlx::query_as(
        "SELECT a.id, a.level, a.condition_type, a.threshold, a.points,
                a.name_zh_tw, a.name_en, a.name_es,
                a.description_zh_tw, a.description_en, a.description_es,
                a.enabled, u.unlocked_at
         FROM achievements a
         LEFT JOIN achievement_unlocks u
           ON u.achievement_id = a.id AND u.level = a.level AND u.user_id = $1
         WHERE a.enabled OR u.user_id IS NOT NULL
         ORDER BY (SELECT min(b.sort_order) FROM achievements b WHERE b.id = a.id), a.id, a.level",
    )
    .bind(cu.user.id)
    .fetch_all(&mut *tx)
    .await?;
    let mut values: HashMap<String, i64> = HashMap::new();
    let mut views: Vec<StudentAchievement> = Vec::new();
    for row in rows {
        let level = StudentAchievementLevel {
            level: row.level,
            threshold: row.threshold,
            points: row.points,
            unlocked_at: row.unlocked_at,
        };
        // Rows are ordered by the achievement's smallest sort_order (as `achievement_admin::fold`),
        // so all levels of one achievement are adjacent even when their own orders interleave.
        if let Some(last) = views.last_mut()
            && last.id == row.id
        {
            last.levels.push(level);
            continue;
        }
        let progress = match values.get(&row.condition_type) {
            Some(value) => *value,
            None => {
                let value = current_value(&mut tx, cu.user.id, &row.condition_type)
                    .await?
                    .unwrap_or(0);
                values.insert(row.condition_type.clone(), value);
                value
            }
        };
        views.push(StudentAchievement {
            id: row.id,
            condition_type: row.condition_type,
            enabled: row.enabled,
            name: Localized {
                zh_tw: row.name_zh_tw,
                en: row.name_en,
                es: row.name_es,
            },
            description: Localized {
                zh_tw: row.description_zh_tw,
                en: row.description_en,
                es: row.description_es,
            },
            progress,
            levels: vec![level],
        });
    }
    tx.commit().await?;
    Ok(Json(views))
}
